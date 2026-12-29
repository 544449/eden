//! GWToolbox's "read NPC dialogs aloud"
//! (`eden_client::npc_speech`) in the world; the lines go to the TTS
//! provider (`web_feeds::tts`).
//!
//! - **Each frame** ([`super::WorldUi::npc_speech_frame`]) the open NPC
//!   dialog is watched: a new dialog (its generation) goes through the
//!   rules' `dialog`, and when it is to be spoken its coded body is decoded
//!   through the string service (`kDialogBody`'s text, GWToolbox's
//!   `AsyncDecodeStr`; for a provider that is not locked down, the body
//!   without the player's name, `PreprocessEncodedTextForTTS`); a dialog
//!   that closed goes through `closed`; a load
//!   through `map_changed`; with the dialog closed, a goodbye. The dialogue
//!   panel's shown lines, a vendor window's opening (a collector's or
//!   faction donation's text, a vendor's greeting by its name and the
//!   map's region) and its close (a goodbye) go through the same rules.
//! - **Each world frame** ([`super::WorldUi::npc_speech_bubbles`]) the
//!   speech bubbles shown (`165`) go through the bubble rules, measured from
//!   the controlled agent, and are decoded; each speaker with a line in play
//!   is placed, for its voice ([`super::WorldUi::speech_position`]).
//! - **The shell's frame** (`super::WorldUi::take_speech_lines`, with the
//!   window's focus) turns decoded lines into orders under the gates (focus,
//!   the speaker's voice profile, the instance, the dialog and master
//!   volumes); `web_feeds::host` voices them.
//! - **Off by default** (`EdenTtsDialogs`): while off no body is decoded and
//!   nothing is sent. The text is never logged.
//!
//! Eden-original glue; the rules are `eden_client::npc_speech`'s.

pub use eden_base::world_types::VoiceNpc;
use eden_client::agent_text::filter::{MissionMap, Relation};
use eden_client::npc_speech::{
    ADJACENT, BubbleSpeaker, Gates, Instance, NpcSpeech, SpeechOrder, Switches, VendorLine,
};
use eden_client::options::{EdenPref, PrefId, value};
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::tts::{Gender, Race};
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

/// The speech state.
#[derive(Debug, Default)]
pub struct SpeechHost {
    speech: NpcSpeech,
    /// The dialog generation last seen (`None`: no dialog open).
    seen: Option<u32>,
    /// The body waiting for its text: its speaker and handle.
    pending: Option<(u32, WireHandle)>,
    /// Decoded lines for the shell's frame.
    ready: Vec<(u32, String)>,
    /// Orders for the shell's frame.
    orders: Vec<SpeechOrder>,
    /// The instance last seen.
    instance: Option<MissionMap>,
    /// Each speaker's last coded body (`None`: a goodbye or greeting, which
    /// has none), the language it was decoded in (the voice's request) and
    /// whether it is a vendor's greeting (voiced without a profile).
    bodies: std::collections::BTreeMap<u32, (Option<eden_client::ui_strings::WireText>, u32, bool)>,
    /// `GetDescriptiveModelFileId`'s cache: a model file's death sound
    /// (`None`: it has none), read once per model file.
    death_sounds: std::collections::BTreeMap<u32, Option<u32>>,
    /// Bubbles shown since the last frame: speaker and coded text.
    pub(super) bubbles_in: Vec<(u32, eden_client::ui_strings::WireText)>,
    /// Bubbles waiting for their text.
    bubble_pending: Vec<(u32, WireHandle)>,
    /// Decoded bubble lines for the shell's frame.
    bubble_ready: Vec<(u32, String)>,
    /// The last dialog's speaker and whether it is within `Adjacent`.
    dialog_near: Option<(u32, bool)>,
    /// Picks the goodbye line (GWToolbox's `rand()`).
    goodbyes: u32,
    /// Where each speaker with a line in play was last drawn, game space:
    /// a bubble's voice plays there (`GetAgentVec3f`).
    positions: Vec<(u32, [f32; 3])>,
    /// The dialogue panel's lines shown since the last frame: speaker and
    /// coded text (`agent_dialogue`).
    pub(super) dialogue_in: Vec<(u32, eden_client::ui_strings::WireText)>,
    /// Dialogue-panel, collector and faction lines waiting for their text.
    line_pending: Vec<(u32, WireHandle)>,
    /// Vendors' names waiting for their text (the greeting's kind), in
    /// English when asked (`GetNPCName`), else in the current language.
    greeting_pending: Vec<(u32, WireHandle, bool)>,
    /// The merchant window was open last frame.
    vendor_open: bool,
    /// "Recent Activity" (`VoiceLog`).
    log: eden_client::npc_speech::VoiceLog,
    /// The custom NPC voices last seen (`None`: not read yet), whose
    /// changes the voice log names.
    custom_voices: Option<std::collections::BTreeMap<u32, String>>,
}

/// The most bubbles kept waiting.
const MAX_BUBBLES: usize = 8;

impl SpeechHost {
    /// `OnNPCDialogClosed` (925–940): the close's stop, then the goodbye,
    /// asked of the voice as text alone (934).
    fn dialog_closed(&mut self, switches: Switches, english: bool, enemy: bool, language: u32) {
        self.speech.closed(switches, &mut self.orders);
        let last = self.speech.last_agent();
        let near = self
            .dialog_near
            .is_some_and(|(a, near)| Some(a) == last && near);
        self.goodbyes = self.goodbyes.wrapping_add(goodbye_step());
        let pick = usize::try_from(self.goodbyes).unwrap_or(0);
        if let (Some(agent), Some(line)) = (
            last,
            self.speech.goodbye(near, english, enemy, switches, pick),
        ) {
            self.bodies.insert(agent, (None, language, false));
            self.ready.push((agent, line.to_owned()));
        }
    }

    /// `GenerateVoiceFromEncodedString` for a dialog-window line: `body`
    /// kept for the voice request and sent for its text.
    fn line(
        &mut self,
        agent: u32,
        body: eden_client::ui_strings::WireText,
        language: u32,
        service: &mut StringService,
    ) {
        if self.line_pending.len() >= MAX_BUBBLES {
            let (_, h) = self.line_pending.remove(0);
            service.release(h);
        }
        self.bodies
            .insert(agent, (Some(body.clone()), language, false));
        self.line_pending.push((agent, service.submit_wire(body)));
    }
}

/// `encoded_message`: `body` without the player's name and number
/// arguments for a provider that is not locked down
/// (`PreprocessEncodedTextForTTS`), else as it came.
fn tts_body(
    body: eden_client::ui_strings::WireText,
    provider: eden_client::web_feeds::tts::Provider,
) -> eden_client::ui_strings::WireText {
    if provider.locked_down() {
        body
    } else {
        eden_client::web_feeds::tts::preprocess_wire(&body)
    }
}

/// A step for the goodbye pick (GWToolbox's `rand()`): the clock's
/// microseconds.
fn goodbye_step() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_micros())
}

/// A said line's speaker, its coded body (`None`: a goodbye or greeting)
/// and language.
pub type LineSource = (u32, Option<eden_client::ui_strings::WireText>, u32);

/// A speaker as the voice reads it ([`super::WorldUi::speech_speakers`]):
/// its descriptive file id, appearance and NPC id (`None`: not an NPC).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpeakerWords {
    /// `GetDescriptiveModelFileId` (0 for a non-NPC).
    pub file_id: u32,
    /// The appearance word.
    pub appearance: u32,
    /// The NPC id.
    pub npc_id: Option<u32>,
}

impl super::WorldUi {
    /// The chosen TTS provider (`current_tts_provider`).
    pub fn speech_provider(&self) -> eden_client::web_feeds::tts::Provider {
        let index = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::TtsProvider));
        eden_client::web_feeds::tts::Provider::from_index(index)
    }

    /// The switches from the Options.
    pub fn speech_switches(&self) -> Switches {
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        Switches {
            on: on(EdenPref::TtsDialogs),
            first_sentence: on(EdenPref::TtsFirstSentence),
            first_dialog: on(EdenPref::TtsFirstDialog),
            stop_on_close: on(EdenPref::TtsStopOnClose),
            outposts: on(EdenPref::TtsOutposts),
            explorable: on(EdenPref::TtsExplorable),
            goodbyes: on(EdenPref::TtsGoodbyes),
            bubbles_outpost: on(EdenPref::TtsBubblesOutpost),
            bubbles_explorable: on(EdenPref::TtsBubblesExplorable),
            bubbles_party: on(EdenPref::TtsBubblesParty),
            non_friendly: on(EdenPref::TtsNonFriendly),
            bubble_range: eden_client::npc_speech::range_of(
                prefs.get(PrefId::Eden(EdenPref::TtsBubbleRange)),
            ),
            // `Race::ALL`'s order.
            races: [
                EdenPref::TtsRaceHuman,
                EdenPref::TtsRaceCharr,
                EdenPref::TtsRaceNorn,
                EdenPref::TtsRaceAsura,
                EdenPref::TtsRaceTengu,
                EdenPref::TtsRaceDwarf,
                EdenPref::TtsRaceCentaur,
            ]
            .map(on),
            vendors: on(EdenPref::TtsVendors),
        }
    }

    /// `GetDescriptiveModelFileId` (252–265) for `npc`: its model file's
    /// death sound (read once through `read`, then cached), else its first
    /// piece.
    pub fn speech_file_id(
        &mut self,
        npc: VoiceNpc,
        read: impl FnMut(u32) -> Option<Vec<u8>>,
    ) -> u32 {
        use eden_client::web_feeds::tts::{death_sound, descriptive_file_id};
        let sound = *self
            .speech
            .death_sounds
            .entry(npc.model_file_id)
            .or_insert_with(|| death_sound(read, npc.model_file_id));
        descriptive_file_id(sound, npc.first_piece)
    }

    /// An enemy (`Allegiance::Enemy`), as the name tags' consider colour.
    fn speech_enemy(&self, agent: u32) -> bool {
        self.agent_types
            .get(&agent)
            .is_some_and(|t| t.ty.relation == Some(Relation::Enemy))
    }

    /// The instance as the speech rules see it.
    fn speech_instance(&self) -> Instance {
        match self.name_context.map.unwrap_or(super::VIEWER_MAP) {
            MissionMap::Outpost => Instance::Outpost,
            MissionMap::Loading => Instance::Loading,
            MissionMap::Explorable => Instance::Explorable,
        }
    }

    /// Each world frame, with the drawn agents: the bubbles shown since the
    /// last frame go through the bubble rules (a non-player's, its distance
    /// from the controlled agent) and are decoded; decoded ones wait for the
    /// shell's frame; the last dialog's speaker is measured for the goodbye.
    pub fn npc_speech_bubbles(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        agents: &[super::TagAgent],
    ) {
        let switches = self.speech_switches();
        let instance = self.speech_instance();
        let at = |id: u32| {
            agents
                .iter()
                .find(|a| a.id == id)
                .map(|a| [a.position[0], a.position[1]])
        };
        let me = self.party_host.controlled().and_then(at);
        let distance = |id: u32| match (me, at(id)) {
            (Some(m), Some(p)) => (p[0] - m[0]).hypot(p[1] - m[1]),
            _ => f32::INFINITY,
        };
        let party = self.party_host.party_members();
        let provider = self.speech_provider();
        let incoming = std::mem::take(&mut self.speech.bubbles_in);
        for (agent, body) in incoming {
            let player = agents.iter().any(|a| a.id == agent && a.player)
                || self.party_host.player_of(agent).is_some();
            let speaker = BubbleSpeaker {
                enemy: self.speech_enemy(agent),
                party: party.contains(&agent),
                distance: distance(agent),
                instance,
            };
            if player || !self.speech.speech.bubble(speaker, switches) {
                continue;
            }
            let host = &mut self.speech;
            if host.bubble_pending.len() >= MAX_BUBBLES {
                let (_, h) = host.bubble_pending.remove(0);
                service.release(h);
            }
            let body = tts_body(body, provider);
            let language = u32::from(service.language().0);
            host.bodies
                .insert(agent, (Some(body.clone()), language, false));
            host.bubble_pending.push((agent, service.submit_wire(body)));
        }
        let host = &mut self.speech;
        let strings = res.strings();
        host.bubble_pending
            .retain(|&(agent, h)| match strings.get(StringKey::Wire(h)) {
                StringState::Ready(text) => {
                    host.bubble_ready.push((agent, plain_text(&text)));
                    service.release(h);
                    false
                }
                StringState::Failed(_) => {
                    service.release(h);
                    false
                }
                StringState::Pending => true,
            });
        host.dialog_near = host
            .speech
            .last_agent()
            .map(|agent| (agent, distance(agent) < ADJACENT));
        host.positions.clear();
        for speaker in host.speech.speakers() {
            if let Some(a) = agents.iter().find(|a| a.id == speaker) {
                host.positions.push((speaker, a.position));
            }
        }
    }

    /// Where `agent` was last drawn, for its voice (`None`: not seen, or no
    /// line in play).
    pub fn speech_position(&self, agent: u32) -> Option<[f32; 3]> {
        self.speech
            .positions
            .iter()
            .find(|p| p.0 == agent)
            .map(|p| p.1)
    }

    /// Each frame (with the strings): the dialog watched, a body decoded.
    #[allow(clippy::too_many_lines, reason = "one pass over the speech queue")]
    pub fn npc_speech_frame(&mut self, res: &mut Resources, service: &mut StringService) {
        let switches = self.speech_switches();
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        let open = self
            .hud
            .npc_dialog()
            .map(|d| (d.generation, d.agent, d.body.clone()));
        // `GetVoiceProfile`: an enemy's dialog only with its switch.
        let enemy = open.as_ref().is_some_and(|o| self.speech_enemy(o.1));
        let dialog_switches = Switches {
            on: switches.on && switches.voices(enemy),
            ..switches
        };
        let last_enemy = self
            .speech
            .speech
            .last_agent()
            .is_some_and(|a| self.speech_enemy(a));
        let english = service.language() == Language::ENGLISH;
        let language = u32::from(service.language().0);
        let provider = self.speech_provider();
        // The vendor windows opened (`kVendorWindow`), each with what it
        // needs: the speaker's allegiance, its coded name (`GetNPCName`) and
        // the NPC dialog's coded text (the faction donation's).
        let region = self
            .alcohol
            .mission()
            .and_then(|m| u16::try_from(m).ok())
            .and_then(|m| eden_base::game_tables::exe_tables().0.region(m));
        let dialog_body = open.as_ref().and_then(|o| o.2.clone());
        let vendors: Vec<_> = self
            .hud
            .vendor_mut()
            .take_speech_pages()
            .into_iter()
            .map(|(service, agent, text)| {
                let name = self.name_context.names.get(&agent).cloned();
                (service, agent, text, name, self.speech_enemy(agent))
            })
            .collect();
        let vendor_open = self.hud.vendor_mut().is_open();
        let dialogue: Vec<_> = std::mem::take(&mut self.speech.dialogue_in)
            .into_iter()
            .map(|(agent, body)| (agent, body, self.speech_enemy(agent)))
            .collect();
        let host = &mut self.speech;
        if host.instance != Some(instance) {
            if instance == MissionMap::Loading {
                host.speech.map_changed(&mut host.orders);
                host.ready.clear();
                host.bodies.clear();
            }
            host.instance = Some(instance);
        }
        let dialog_closed = open.is_none() && host.seen.take().is_some();
        match open {
            Some((generation, agent, body)) if host.seen != Some(generation) => {
                host.seen = Some(generation);
                if let Some((_, h)) = host.pending.take() {
                    service.release(h);
                }
                if host.speech.dialog(agent, dialog_switches, &mut host.orders)
                    && let Some(body) = body
                {
                    // The body kept for the voice request.
                    let body = tts_body(body, provider);
                    host.bodies
                        .insert(agent, (Some(body.clone()), language, false));
                    host.pending = Some((agent, service.submit_wire(body)));
                }
            }
            _ => {}
        }
        // `OnDialogFrameDestroyed`: the `Vendor` frame's close is a dialog's.
        let vendor_closed = std::mem::replace(&mut host.vendor_open, vendor_open) && !vendor_open;
        // Both closing in one frame are one close: one goodbye.
        if dialog_closed || vendor_closed {
            host.dialog_closed(switches, english, last_enemy, language);
        }
        let now = std::time::Instant::now();
        for (agent, body, enemy) in dialogue {
            let sw = Switches {
                on: switches.on && switches.voices(enemy),
                ..switches
            };
            if host.speech.dialogue_line(agent, now, sw, &mut host.orders) {
                host.line(agent, tts_body(body, provider), language, service);
            }
        }
        for (page, agent, text, name, enemy) in vendors {
            let sw = Switches {
                on: switches.on && switches.voices(enemy),
                ..switches
            };
            match host.speech.vendor_window(agent, page, english, sw) {
                Some(VendorLine::Collector) => {
                    if let Some(text) = text {
                        host.line(agent, tts_body(text, provider), language, service);
                    }
                }
                Some(VendorLine::Faction) => {
                    if let Some(text) = dialog_body.clone() {
                        host.line(agent, tts_body(text, provider), language, service);
                    }
                }
                // `GetNPCName`: the name decoded in English.
                Some(VendorLine::Greeting) => {
                    if let (Some(name), Some(_)) = (name, region) {
                        let h = service.submit_wire(name);
                        let in_english = service.request_in(StringKey::Wire(h), Language::ENGLISH);
                        host.greeting_pending.push((agent, h, in_english));
                    }
                }
                None => {}
            }
        }
        let strings = res.strings();
        host.line_pending
            .retain(|&(agent, h)| match strings.get(StringKey::Wire(h)) {
                StringState::Ready(text) => {
                    host.ready.push((agent, plain_text(&text)));
                    service.release(h);
                    false
                }
                StringState::Failed(_) => {
                    service.release(h);
                    false
                }
                StringState::Pending => true,
            });
        // `GetNPCName`'s callback: the greeting of the vendor's kind here,
        // asked for as text alone (no voice profile needed, 1032).
        let english_names = service.poll_in(|l, k| {
            l == Language::ENGLISH
                && host
                    .greeting_pending
                    .iter()
                    .any(|&(_, h, english)| english && k == StringKey::Wire(h))
        });
        host.greeting_pending.retain(|&(agent, h, english)| {
            let name = if english {
                english_names
                    .iter()
                    .find(|(_, l)| l.key == StringKey::Wire(h))
                    .map(|(_, landed)| landed.result.as_ref().ok().map(|t| plain_text(t)))
            } else {
                match strings.get(StringKey::Wire(h)) {
                    StringState::Ready(name) => Some(Some(plain_text(&name))),
                    StringState::Failed(_) => Some(None),
                    StringState::Pending => None,
                }
            };
            let Some(name) = name else {
                return true;
            };
            let kind = name.as_deref().map(eden_client::npc_speech::trader_type);
            if let Some(line) =
                kind.and_then(|k| region.and_then(|r| eden_client::npc_speech::greeting(r, k)))
            {
                host.bodies.insert(agent, (None, language, true));
                host.ready.push((agent, line.to_owned()));
            }
            service.release(h);
            false
        });
        if let Some((agent, h)) = host.pending {
            match res.strings().get(StringKey::Wire(h)) {
                StringState::Ready(text) => {
                    host.ready.push((agent, plain_text(&text)));
                    host.pending = None;
                    service.release(h);
                }
                StringState::Failed(_) => {
                    host.pending = None;
                    service.release(h);
                }
                StringState::Pending => {}
            }
        }
    }

    /// The decoded lines under the gates (`focused`: the window's), and the
    /// orders since the last call; the shell takes them with their sources
    /// ([`Self::take_speech_lines`]), the tests here.
    #[cfg(test)]
    pub fn take_speech(&mut self, focused: bool) -> Vec<SpeechOrder> {
        self.take_speech_lines(focused, |_| ((Race::Human, Gender::Male), true))
            .into_iter()
            .map(|(order, _)| order)
            .collect()
    }

    /// Each speaker with a decoded line waiting: its descriptive file id
    /// ([`Self::speech_file_id`]; 0 for a non-NPC), appearance and NPC id,
    /// through `npc_of` and `read`.
    pub fn speech_speakers(
        &mut self,
        npc_of: impl Fn(u32) -> Option<VoiceNpc>,
        mut read: impl FnMut(u32) -> Option<Vec<u8>>,
    ) -> std::collections::BTreeMap<u32, SpeakerWords> {
        let agents: std::collections::BTreeSet<u32> = self
            .speech
            .ready
            .iter()
            .chain(&self.speech.bubble_ready)
            .map(|l| l.0)
            .collect();
        agents
            .into_iter()
            .map(|agent| {
                let npc = npc_of(agent);
                let words = SpeakerWords {
                    file_id: npc.map_or(0, |n| self.speech_file_id(n, &mut read)),
                    appearance: npc.map_or(0, |n| n.appearance),
                    npc_id: npc.map(|n| n.npc_id),
                };
                (agent, words)
            })
            .collect()
    }

    /// "Click Here to get %s API credentials" (1901–1906): the chosen
    /// provider's sign-up page opened in the browser (`kOpenWikiUrl`).
    pub(super) fn tts_signup(&mut self) {
        let url = self.speech_provider().signup_url();
        if !url.is_empty() {
            self.web.open_link(url.to_owned());
        }
    }

    /// The text-to-speech rows the chosen provider has
    /// (`DrawSettingsInternal` 1865–2027): its key list, sign-up link and
    /// note; the first-sentence box or, locked down, its note; the API
    /// credits warning; the custom voices. And the voice log's lines for a
    /// custom voice added or removed (1999, 2024).
    #[allow(clippy::too_many_lines, reason = "the page's rows in order")]
    pub fn tts_option_rows(&mut self, tree: &mut eden_ui::game::Tree) {
        use eden_client::eden_text::EdenText as T;
        use eden_client::qol::lists::ListId;
        use eden_client::web_feeds::tts::Provider;
        use eden_ui::game::options::pages::{Action, Row, Status, TtsLine};
        // `TextColored`'s yellows and `TextDisabled`'s grey.
        const NOTE: [u8; 4] = [255, 255, 0, 255];
        const WARNING: [u8; 4] = [245, 245, 0, 255];
        const DISABLED: [u8; 4] = [128, 128, 128, 255];
        let eden = |text| StringKey::Eden { text, num: None };
        let provider = self.speech_provider();
        let locked = provider.locked_down();
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        // `show_warning` (1912–1962).
        let range =
            eden_client::npc_speech::range_of(prefs.get(PrefId::Eden(EdenPref::TtsBubbleRange)));
        let warning = !locked
            && (!on(EdenPref::TtsFirstSentence)
                || !on(EdenPref::TtsFirstDialog)
                || on(EdenPref::TtsGoodbyes)
                || on(EdenPref::TtsBubblesExplorable)
                || on(EdenPref::TtsBubblesParty)
                || on(EdenPref::TtsNonFriendly)
                || range > 166.0);
        let keys = ListId::tts_keys(provider);
        let is_key = |l: ListId| {
            matches!(
                l,
                ListId::TtsKeyElevenLabs
                    | ListId::TtsKeyOpenAi
                    | ListId::TtsKeyGoogle
                    | ListId::TtsKeyPlayHt
                    | ListId::TtsKeyKokoro
            )
        };
        self.options.set_rows_shown(
            tree,
            |r| matches!(r, Row::List { list, .. } if is_key(*list) && Some(*list) != keys),
            false,
        );
        self.options.set_rows_shown(
            tree,
            |r| matches!(r, Row::List { list, .. } if Some(*list) == keys),
            true,
        );
        let unlocked = |r: &Row| {
            matches!(
                r,
                Row::Button {
                    action: Action::TtsSignup,
                    ..
                } | Row::List {
                    list: ListId::TtsNpcVoices,
                    ..
                } | Row::Check {
                    pref: PrefId::Eden(EdenPref::TtsFirstSentence),
                    ..
                }
            )
        };
        self.options.set_rows_shown(tree, unlocked, !locked);
        let name = match provider {
            Provider::GwDevHub => T::OptionsTtsProviderGwDevHub,
            Provider::ElevenLabs => T::OptionsTtsProviderElevenLabs,
            Provider::OpenAi => T::OptionsTtsProviderOpenAi,
            Provider::Google => T::OptionsTtsProviderGoogle,
            Provider::PlayHt => T::OptionsTtsProviderPlayHt,
            Provider::Kokoro => T::OptionsTtsProviderKokoro,
        };
        self.options.set_action_label(
            tree,
            Action::TtsSignup,
            StringKey::EdenArgs {
                text: T::OptionsTtsSignup,
                nums: [0; 3],
                strs: [Some(name), None],
            },
        );
        let note = match provider {
            Provider::GwDevHub => Some(T::OptionsTtsNoteGwDevHub),
            Provider::Google => Some(T::OptionsTtsNoteGoogle),
            Provider::PlayHt => Some(T::OptionsTtsNotePlayHt),
            Provider::Kokoro => Some(T::OptionsTtsNoteKokoro),
            Provider::ElevenLabs | Provider::OpenAi => None,
        };
        let lines = [
            (
                TtsLine::ProviderHeading,
                Some((T::OptionsTtsProviderHeading, None)),
            ),
            (TtsLine::ApiConfig, Some((T::OptionsTtsApiConfig, None))),
            (TtsLine::Note, note.map(|n| (n, Some(NOTE)))),
            (
                TtsLine::FirstSentenceNote,
                locked.then_some((T::OptionsTtsFirstSentenceNote, Some(DISABLED))),
            ),
            (
                TtsLine::Warning,
                warning.then_some((T::OptionsTtsWarning, Some(WARNING))),
            ),
            (
                TtsLine::VoicesHeading,
                (!locked).then_some((T::OptionsTtsVoicesHeading, None)),
            ),
            (
                TtsLine::VoicesHelp1,
                (!locked).then_some((T::OptionsTtsVoicesHelp1, None)),
            ),
            (
                TtsLine::VoicesHelp2,
                (!locked).then_some((T::OptionsTtsVoicesHelp2, None)),
            ),
        ];
        for (line, text) in lines {
            let text = text.map(|(t, colour)| (eden(t), colour));
            self.options.set_status(tree, Status::Tts(line), text);
        }
        // `special_npc_voices`' changes, as "Add Custom Voice Assignment" and
        // "Remove" log them.
        let voices: std::collections::BTreeMap<u32, String> =
            self.options.lists().tts_voices().into_iter().collect();
        if let Some(before) = self.speech.custom_voices.replace(voices.clone()) {
            for (id, voice) in &voices {
                if before.get(id) != Some(voice) {
                    self.voice_log(format!("Added custom voice assignment for NPC ID {id}"));
                }
            }
            for id in before.keys().filter(|id| !voices.contains_key(id)) {
                self.voice_log(format!("Removed custom voice assignment for NPC ID {id}"));
            }
        }
    }

    /// Adds a line to the voice log ("Recent Activity").
    pub fn voice_log(&mut self, line: impl Into<String>) {
        self.speech.log.push(line);
    }

    /// The Options' "Recent Activity:" rows (`DrawSettingsInternal`
    /// 2029–2043): the heading, then "No recent activity" drawn disabled,
    /// or the log's lines, newest first.
    pub fn voice_log_rows(&mut self, tree: &mut eden_ui::game::Tree) {
        use eden_client::eden_text::EdenText;
        use eden_ui::game::options::pages::Status;
        // ImGui's disabled text: grey at half strength.
        const DISABLED: [u8; 4] = [128, 128, 128, 255];
        let eden = |text| StringKey::Eden { text, num: None };
        self.options.set_status(
            tree,
            Status::VoiceLog(0),
            Some((eden(EdenText::OptionsTtsVoiceLog), None)),
        );
        let lines: Vec<String> = self.speech.log.lines().map(str::to_owned).collect();
        if lines.is_empty() {
            self.options.set_status(
                tree,
                Status::VoiceLog(1),
                Some((eden(EdenText::OptionsTtsVoiceLogEmpty), Some(DISABLED))),
            );
        }
        for row in 1..=eden_client::npc_speech::VOICE_LOG_LINES {
            let index = u8::try_from(row).unwrap_or(u8::MAX);
            match lines.get(row.saturating_sub(1)) {
                Some(line) => {
                    let line = Some((line.as_str(), None));
                    self.options
                        .set_status_text(tree, Status::VoiceLog(index), line);
                }
                None if row == 1 => {}
                None => self.options.set_status(tree, Status::VoiceLog(index), None),
            }
        }
    }

    /// `Self::take_speech` with each `Say`'s source (its
    /// speaker, coded body and language), for the voice; `speaker_of` is a
    /// speaker's race and gender and whether it has a voice profile
    /// (`GetVoiceProfile`; a greeting needs none).
    pub fn take_speech_lines(
        &mut self,
        focused: bool,
        speaker_of: impl Fn(u32) -> ((Race, Gender), bool),
    ) -> Vec<(SpeechOrder, Option<LineSource>)> {
        let switches = self.speech_switches();
        let prefs = self.options.prefs();
        let volume = |id| prefs.get(PrefId::Value(id)).min(100);
        let gates = Gates {
            focused,
            instance: self.speech_instance(),
            volume: u8::try_from(
                volume(value::VOL_DIALOG)
                    .saturating_mul(volume(value::VOL_MASTER))
                    .checked_div(100)
                    .unwrap_or(0),
            )
            .unwrap_or(100),
            speaker: (Race::Human, Gender::Unknown),
            voiced: true,
        };
        let host = &mut self.speech;
        let mut out: Vec<(SpeechOrder, Option<LineSource>)> = std::mem::take(&mut host.orders)
            .into_iter()
            .map(|o| (o, None))
            .collect();
        let dialogs = std::mem::take(&mut host.ready)
            .into_iter()
            .map(|line| (false, line));
        let bubbles = std::mem::take(&mut host.bubble_ready)
            .into_iter()
            .map(|line| (true, line));
        for (bubble, (agent, text)) in dialogs.chain(bubbles).collect::<Vec<_>>() {
            let (speaker, profile) = speaker_of(agent);
            let greeting = host.bodies.get(&agent).is_some_and(|b| b.2);
            let gates = Gates {
                speaker,
                voiced: profile || greeting,
                ..gates
            };
            if bubble {
                host.speech
                    .say_bubble(agent, &text, switches, gates, &mut host.orders);
            } else {
                host.speech
                    .say(agent, &text, switches, gates, &mut host.orders);
            }
            let source = host
                .bodies
                .get(&agent)
                .map(|(body, language, _)| (agent, body.clone(), *language));
            out.extend(
                std::mem::take(&mut host.orders)
                    .into_iter()
                    .map(|o| (o, source.clone())),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::npc_speech::SpeechOrder;
    use eden_client::options::{EdenPref, PrefId, value};

    use super::super::{NameContext, WorldUi};

    fn ui_at(map: MissionMap) -> WorldUi {
        let mut ui = WorldUi {
            name_context: NameContext {
                map: Some(map),
                ..NameContext::default()
            },
            ..WorldUi::default()
        };
        for id in [value::VOL_DIALOG, value::VOL_MASTER] {
            ui.options.set_pref(PrefId::Value(id), 100);
        }
        ui
    }

    fn tag(id: u32, x: f32, player: bool) -> super::super::TagAgent {
        super::super::TagAgent {
            id,
            position: [x, 0.0, 0.0],
            facing: [1.0, 0.0],
            height: 0.0,
            hovered: false,
            selected: false,
            player,
            name: None,
            plate: None,
            kind: None,
            pickable: true,
        }
    }

    /// A shown bubble reaches the speech rules and is sent for its text
    /// when the speaker is a non-player within `Earshot` of the controlled
    /// agent, with NPC speech on; never while off. Fails when the range or the
    /// player check is lost.
    #[test]
    fn a_bubble_within_earshot_is_decoded_for_speech() {
        use eden_link::game::ItemMessage;
        use eden_link::guild::EncodedText;
        const ME: u32 = 7;
        let mut res = eden_ui::game::test_support::stepped_resources();
        let mut tree = crate::world_ui::test_support::stepped_1280x800();
        let mut service = eden_client::ui_strings::StringService::unavailable();
        let mut ui = ui_at(MissionMap::Outpost);
        ui.pump_party(eden_feeds::party_feed::mock_party(ME), None, &mut tree);
        let agents = [
            tag(ME, 0.0, true),
            tag(900, 500.0, false),
            tag(901, 2000.0, false),
            tag(902, 10.0, true),
        ];
        let say = |ui: &mut WorldUi, agent| {
            ui.agent_dialogue_item(&ItemMessage::Monolog {
                agent,
                text: EncodedText(vec![0x108, 0x107, 0x48, 0x69, 0x1]),
            });
        };
        say(&mut ui, 900);
        ui.npc_speech_bubbles(&mut res, &mut service, &agents);
        assert!(ui.speech.bubble_pending.is_empty(), "off by default");
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsDialogs), 1);
        for agent in [900, 901, 902] {
            say(&mut ui, agent);
        }
        ui.npc_speech_bubbles(&mut res, &mut service, &agents);
        let speakers: Vec<u32> = ui.speech.bubble_pending.iter().map(|p| p.0).collect();
        assert_eq!(
            speakers,
            [900],
            "beyond Earshot and a player are not spoken"
        );
    }

    /// A decoded line while the master switch is off (the default) is never
    /// said; on, it is, cut to its first sentence. Fails when a line is said
    /// while off.
    #[test]
    fn nothing_is_said_while_off_and_a_line_once_on() {
        let mut ui = ui_at(MissionMap::Outpost);
        let mut orders = Vec::new();
        assert!(ui.speech.speech.dialog(
            4,
            eden_client::npc_speech::Switches {
                on: true,
                ..Default::default()
            },
            &mut orders
        ));
        ui.speech
            .ready
            .push((4, "Welcome. Stay a while.".to_owned()));
        assert!(ui.take_speech(true).is_empty(), "off by default");
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsDialogs), 1);
        ui.speech
            .ready
            .push((4, "Welcome. Stay a while.".to_owned()));
        assert_eq!(
            ui.take_speech(true),
            [SpeechOrder::Say {
                agent: 4,
                text: "Welcome.".to_owned(),
                volume: 100,
                positional: false,
            }]
        );
        ui.speech.ready.push((4, "Again.".to_owned()));
        assert_eq!(
            ui.take_speech(false),
            [SpeechOrder::Blocked {
                agent: 4,
                bail: eden_client::npc_speech::Bail::Focus
            }],
            "not focused: a log line, not a line"
        );
    }

    /// The dialogue panel's shown line is sent for its text (once within
    /// 2 s), and the merchant window's close says a goodbye as a dialog's
    /// does. Fails when either path is lost.
    #[test]
    fn dialogue_lines_and_the_vendor_close_reach_the_speech() {
        let mut res = eden_ui::game::test_support::stepped_resources();
        let mut service = eden_client::ui_strings::StringService::unavailable();
        let mut ui = ui_at(MissionMap::Outpost);
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsDialogs), 1);
        let body = eden_client::agent_text::names::wire_name(&[0x108, 0x107, 0x48, 0x69, 0x1])
            .expect("a coded line");
        ui.speech.dialogue_in.push((4, body.clone()));
        ui.speech.dialogue_in.push((4, body));
        ui.npc_speech_frame(&mut res, &mut service);
        let speakers: Vec<u32> = ui.speech.line_pending.iter().map(|p| p.0).collect();
        assert_eq!(speakers, [4], "once within 2 s");
        ui.speech.vendor_open = true;
        let english = service.language() == eden_client::ui_strings::Language::ENGLISH;
        let switches = ui.speech_switches();
        // A sell page: no line, but the speaker is the window's.
        assert_eq!(
            ui.speech.speech.vendor_window(9, 11, english, switches),
            None
        );
        ui.speech.dialog_near = Some((9, true));
        ui.npc_speech_frame(&mut res, &mut service);
        assert_eq!(
            ui.speech.ready.last().map(|r| r.0),
            english.then_some(9),
            "a goodbye on the close"
        );
    }

    /// The NPC dialog and the merchant window closing in one frame are one
    /// close: one goodbye. Fails if each close says its own: the goodbye is
    /// sent to the voice provider twice.
    #[test]
    fn a_dialog_and_a_vendor_closing_together_say_one_goodbye() {
        let mut res = eden_ui::game::test_support::stepped_resources();
        let mut service = eden_client::ui_strings::StringService::unavailable();
        let english = service.language() == eden_client::ui_strings::Language::ENGLISH;
        let mut ui = ui_at(MissionMap::Outpost);
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsDialogs), 1);
        ui.npc_speech_frame(&mut res, &mut service);
        let switches = ui.speech_switches();
        assert_eq!(
            ui.speech.speech.vendor_window(9, 11, english, switches),
            None
        );
        ui.speech.dialog_near = Some((9, true));
        ui.speech.vendor_open = true;
        ui.speech.seen = Some(1);
        let before = ui.speech.ready.len();
        ui.npc_speech_frame(&mut res, &mut service);
        assert_eq!(ui.speech.ready.len(), before + usize::from(english));
    }

    /// A line is voiced only for an NPC with a voice profile, dropped
    /// unlogged without one (`GenerateVoiceFromEncodedString`), and only
    /// when its race's box is on (`GenerateVoice`'s bails); the death sound
    /// is read once per model file. Fails when the gate is lost or the read
    /// repeated.
    #[test]
    fn only_a_known_gender_of_an_allowed_race_is_voiced() {
        use super::VoiceNpc;
        let mut ui = ui_at(MissionMap::Outpost);
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsDialogs), 1);
        // A human male's piece, no death sound.
        let npc = VoiceNpc {
            model_file_id: 50,
            first_piece: 0x13e25,
            appearance: 0,
            npc_id: 12,
        };
        let reads = std::cell::Cell::new(0);
        let said = |ui: &mut WorldUi, known: bool| {
            ui.speech
                .speech
                .dialog(4, ui.speech_switches(), &mut Vec::new());
            ui.speech.ready.push((4, "Welcome.".to_owned()));
            let (_, lines) = ui.take_voice_lines(
                true,
                |_| None,
                |_| known.then_some(npc),
                |_| {
                    reads.set(reads.get() + 1);
                    None
                },
            );
            let count = |say: bool| {
                lines
                    .iter()
                    .filter(|l| match l.0 {
                        SpeechOrder::Say { .. } => say,
                        SpeechOrder::Blocked { .. } => !say,
                        SpeechOrder::Stop { .. } => false,
                    })
                    .count()
            };
            (count(true), count(false))
        };
        assert_eq!(said(&mut ui, true), (1, 0));
        assert_eq!(said(&mut ui, false), (0, 0), "no profile: no line, no log");
        ui.options.set_pref(PrefId::Eden(EdenPref::TtsRaceHuman), 0);
        assert_eq!(said(&mut ui, true), (0, 1), "the race's box is off");
        assert_eq!(reads.get(), 1, "one read per model file");
    }
}
