//! GWToolbox's "read NPC dialogs aloud"
//! (`Modules/TextToSpeechModule.cpp`, `origin/dev` `090f4ef59`): which dialog
//! texts are spoken, how a text is cut for speech, and when speech stops.
//! The voice is GWToolbox's provider's (`web_feeds::tts`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`prepare`] | `PreprocessTextForTTS` (712–737): links and tags dropped, a break as ". ", the first sentence (`ExtractFirstSentence` 657–701) when `only_use_first_sentence`, runs of `.`/`!`/`?` folded, `(…)` and `[…]` dropped, spaces folded, at most 512 units (`max_text_length` 446) cut at a late space with "...", nothing when only punctuation is left |
//! | [`NpcSpeech::dialog`] | `OnPreUIMessage` `kDialogBody` (896–909): the same speaker's dialog while one is open is "already open"; that agent's speech is cancelled; with `only_use_first_dialog` an already-open speaker's next dialog is not spoken |
//! | [`NpcSpeech::closed`] | `OnNPCDialogClosed` (830–845): `stop_speech_when_dialog_closed` stops it |
//! | [`NpcSpeech::map_changed`] | `kMapChange` / `kMapLoaded` → `ClearSounds` (938–941) |
//! | [`Gates::check`], [`Bail`] | `GenerateVoice`'s bails in order (1300–1324) |
//! | [`VoiceLog`] | `VoiceLog` (371–385): "Recent Activity" |
//! | [`Switches::voices`] | `GetVoiceProfile`'s `play_speech_from_non_friendly_npcs` (844) |
//! | [`NpcSpeech::bubble`] | `OnAgentSpeechBubble_UICallback` (1433–1463) |
//! | [`NpcSpeech::goodbye`] | `OnNPCDialogClosed` (925–940): near, English audio only |
//! | [`NpcSpeech::dialogue_line`] | `kDialogueMessageUpdated` (977–992) |
//! | [`NpcSpeech::vendor_window`] | `kVendorWindow` (1003–1043) |
//! | [`trader_type`], [`greeting`] | `GetTraderType` (417–430), `merchant_greetings` |
//!
//! GWToolbox's switches and defaults (`TextToSpeechModule.h` 20–32):
//! `only_use_first_sentence` on, `only_use_first_dialog` off,
//! `stop_speech_when_dialog_closed` off, `play_tts_in_outposts` on,
//! `play_tts_in_explorable_areas` on, `play_goodbye_messages` on, bubbles
//! in outposts on / explorables off / from party members off,
//! `play_speech_from_non_friendly_npcs` on, the range `Earshot`. Eden adds
//! a master switch, default **off**.
//!
//! **Voices per agent** (`playing_audio_map`, 494–496): each order names its
//! speaker. A new line stops only that speaker's line (`Play`, 574–610;
//! `CancelDialogSpeech`, 615–626); other speakers keep talking. A bubble's
//! line plays at the speaker (`SoundFlags_Dialog | SoundFlags_Positional`),
//! a dialog window's line does not (593). A map change stops every line.
//!
//! A speech bubble is spoken while a dialog is open too.
//!
//! Source: behaviour from GWToolbox++ `TextToSpeechModule.cpp`.

use crate::web_feeds::tts::{Gender, Race};

/// `max_text_length`: the most characters spoken.
pub const MAX_TEXT_LENGTH: usize = 512;
/// `ExtractFirstSentence`'s endings.
const SENTENCE_ENDS: [char; 5] = ['.', '!', '?', ';', ':'];
/// The two letters before a `.` that do not end a sentence.
const ABBREVIATIONS: [&str; 6] = ["Mr", "Dr", "Ms", "St", "Mt", "vs"];

/// `ExtractFirstSentence(text)`.
#[must_use]
pub fn first_sentence(text: &str) -> String {
    let trimmed: Vec<char> = text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .chars()
        .collect();
    if trimmed.is_empty() {
        return String::new();
    }
    let ends_at = |pos: usize, c: char| -> bool {
        if c != '.' || pos == 0 {
            return true;
        }
        if let Some(two) = pos.checked_sub(2).and_then(|at| trimmed.get(at..pos)) {
            let before: String = two.iter().collect();
            if ABBREVIATIONS.contains(&before.as_str()) {
                return false;
            }
        }
        let next = pos.checked_add(1).and_then(|at| trimmed.get(at)).copied();
        let Some(&prev) = pos.checked_sub(1).and_then(|at| trimmed.get(at)) else {
            return true;
        };
        if next == Some(' ') && prev != ' ' && prev.is_uppercase() {
            return false;
        }
        !(prev.is_ascii_digit() && next.is_some_and(|n| n.is_ascii_digit()))
    };
    // The earliest first occurrence of each ending that ends a sentence.
    let min_pos = SENTENCE_ENDS
        .iter()
        .filter_map(|&e| {
            let pos = trimmed.iter().position(|&c| c == e)?;
            ends_at(pos, e).then_some(pos)
        })
        .min();
    let Some(min_pos) = min_pos else {
        let mut out: String = trimmed.iter().collect();
        if trimmed.len() > MAX_TEXT_LENGTH {
            out = cut(&trimmed, 7);
        }
        return out;
    };
    let sentence: String = trimmed.get(..=min_pos).unwrap_or_default().iter().collect();
    sentence
        .trim_end_matches([' ', '\t', '\n', '\r'])
        .to_owned()
}

/// `text` cut to [`MAX_TEXT_LENGTH`] at a space past `tenths`/10 of it,
/// then "..." (the first sentence's rule: 0.7, always the dots).
fn cut(text: &[char], tenths: usize) -> String {
    let head = text
        .get(..MAX_TEXT_LENGTH.min(text.len()))
        .unwrap_or_default();
    let late = MAX_TEXT_LENGTH
        .saturating_mul(tenths)
        .checked_div(10)
        .unwrap_or(0);
    let at = head.iter().rposition(|&c| c == ' ').filter(|&p| p > late);
    let mut out: String = head
        .get(..at.unwrap_or(head.len()))
        .unwrap_or_default()
        .iter()
        .collect();
    out.push_str("...");
    out
}

/// `text` with every `open…close` span (the shortest) removed.
fn drop_spans(text: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        let body = start.saturating_add(open.len_utf8());
        let Some(len) = rest.get(body..).and_then(|r| r.find(close)) else {
            break;
        };
        out.push_str(rest.get(..start).unwrap_or_default());
        let after = body.saturating_add(len).saturating_add(close.len_utf8());
        rest = rest.get(after..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// Runs of `c` folded to one.
fn fold(text: &str, c: char) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = None;
    for ch in text.chars() {
        if !(ch == c && last == Some(c)) {
            out.push(ch);
        }
        last = Some(ch);
    }
    out
}

/// `PreprocessTextForTTS(text)`; `None` when nothing is left to say.
#[must_use]
pub fn prepare(text: &str, only_first_sentence: bool) -> Option<String> {
    let mut s = text
        .replace("<br>", ". ")
        .replace("<brx>", ". ")
        .replace("<p>", ". ");
    // Eden's plain text carries a break as a newline (`<br>` in GWToolbox's).
    s = s.replace('\n', ". ");
    s = drop_spans(&s, '<', '>');
    if only_first_sentence {
        s = first_sentence(&s);
    }
    if s.is_empty() {
        return None;
    }
    for c in ['.', '!', '?'] {
        s = fold(&s, c);
    }
    s = drop_spans(&s, '(', ')');
    s = drop_spans(&s, '[', ']');
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = s.chars().collect();
    if chars.len() > MAX_TEXT_LENGTH {
        let late = MAX_TEXT_LENGTH
            .saturating_mul(8)
            .checked_div(10)
            .unwrap_or(0);
        let head = chars.get(..MAX_TEXT_LENGTH).unwrap_or_default();
        s = match head.iter().rposition(|&c| c == ' ').filter(|&p| p > late) {
            Some(p) => {
                let mut out: String = head.get(..p).unwrap_or_default().iter().collect();
                out.push_str("...");
                out
            }
            None => head.iter().collect(),
        };
    }
    s.chars().any(|c| !c.is_ascii_punctuation()).then_some(s)
}

/// `generic_goodbye_messages` (363-366): one is said when a dialog closes.
pub const GOODBYES: [&str; 20] = [
    "Farewell, traveler.",
    "Safe travels on your journey.",
    "May your path be clear.",
    "Until we meet again.",
    "Go well, adventurer.",
    "Good luck on your quest.",
    "May fortune favor you.",
    "Travel safely, friend.",
    "Goodbye, and take care.",
    "Fare thee well.",
    "May the gods watch over you.",
    "Be safe out there.",
    "Good journey to you.",
    "May your travels be swift.",
    "Walk in safety.",
    "Go with my blessing.",
    "May peace be with you.",
    "Safe passage, hero.",
    "Good fortune on your travels.",
    "May your way be protected.",
];
mod greetings;

/// `TraderType` (362): what a vendor sells, from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraderType {
    /// "merchant".
    Merchant,
    /// "rune".
    RuneTrader,
    /// "armor".
    ArmorCrafter,
    /// "weapon".
    WeaponCustomizer,
    /// "rare mat" (GWToolbox's own pairing).
    MaterialTrader,
    /// "material" (GWToolbox's own pairing).
    RareMaterialTrader,
    /// "dye".
    DyeTrader,
    /// None of the others.
    OtherItemCrafter,
    /// "skill".
    SkillTrainer,
}

/// `GetTraderType` (417–430): the first of GWToolbox's words found in the
/// vendor's decoded name, any case.
#[must_use]
pub fn trader_type(name: &str) -> TraderType {
    const WORDS: [(&str, TraderType); 8] = [
        ("merchant", TraderType::Merchant),
        ("rune", TraderType::RuneTrader),
        ("armor", TraderType::ArmorCrafter),
        ("weapon", TraderType::WeaponCustomizer),
        ("rare mat", TraderType::MaterialTrader),
        ("material", TraderType::RareMaterialTrader),
        ("dye", TraderType::DyeTrader),
        ("skill", TraderType::SkillTrainer),
    ];
    let name = name.to_ascii_lowercase();
    WORDS
        .iter()
        .find(|(word, _)| name.contains(word))
        .map_or(TraderType::OtherItemCrafter, |&(_, kind)| kind)
}

/// `merchant_greetings[{region, kind}]`: the greeting of a `kind` vendor in
/// a map of `region` (`GW::Region`, the map's area row), if GWToolbox has
/// one.
#[must_use]
pub fn greeting(region: u32, kind: TraderType) -> Option<&'static str> {
    greetings::GREETINGS
        .iter()
        .rev()
        .find(|&&(r, k, _)| r == region && k == kind)
        .map(|&(_, _, text)| text)
        .filter(|text| !text.is_empty())
}

/// A vendor window's transaction type (`GW::Merchant::TransactionType`,
/// Eden's vendor service).
pub mod transaction {
    /// `MerchantBuy`.
    pub const MERCHANT_BUY: u8 = 1;
    /// `CollectorBuy`.
    pub const COLLECTOR_BUY: u8 = 2;
    /// `CrafterBuy`.
    pub const CRAFTER_BUY: u8 = 3;
    /// `WeaponsmithCustomize`.
    pub const WEAPONSMITH_CUSTOMIZE: u8 = 4;
    /// `DonateFaction`.
    pub const DONATE_FACTION: u8 = 6;
    /// `SkillTrainer`.
    pub const SKILL_TRAINER: u8 = 10;
    /// `TraderBuy`.
    pub const TRADER_BUY: u8 = 12;
}

/// What a vendor window's opening says (`OnPostUIMessage` `kVendorWindow`,
/// 1003–1043).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorLine {
    /// The collector's text (the Vendor frame's dialog label).
    Collector,
    /// The faction donation's NPC dialog text.
    Faction,
    /// The greeting for the vendor's name ([`trader_type`], [`greeting`]).
    Greeting,
}

/// How near two dialogue-panel lines from one speaker may come and both be
/// spoken (`kDialogueMessageUpdated`'s 2000 ms).
pub const DIALOGUE_REPEAT: std::time::Duration = std::time::Duration::from_millis(2000);

/// `Range::Adjacent`: a goodbye only from a speaker this near
/// (`OnNPCDialogClosed`).
pub const ADJACENT: f32 = 166.0;
/// `Range::Earshot`: `npc_speech_bubble_range`'s default (a float, game
/// units).
pub const EARSHOT: f32 = 1012.0;
/// `npc_speech_bubble_range`'s clamp (`DrawSettingsInternal` 1958–1960,
/// 0..=2500).
pub const MAX_BUBBLE_RANGE: f32 = 2500.0;

/// The range pref's word: the float's bits (a non-negative float's bits
/// order as the float does, so the pref's `0..=bits(2500)` is the clamp).
#[must_use]
pub const fn range_word(range: f32) -> u32 {
    range.to_bits()
}

/// The range from the pref's word.
#[must_use]
pub const fn range_of(word: u32) -> f32 {
    f32::from_bits(word)
}

/// The switches (`Settings`, plus Eden's master).
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's switches and the master"
)]
pub struct Switches {
    /// Eden's master switch (off).
    pub on: bool,
    /// `only_use_first_sentence` (on).
    pub first_sentence: bool,
    /// `only_use_first_dialog` (off).
    pub first_dialog: bool,
    /// `stop_speech_when_dialog_closed` (off).
    pub stop_on_close: bool,
    /// `play_tts_in_outposts` (on).
    pub outposts: bool,
    /// `play_tts_in_explorable_areas` (on).
    pub explorable: bool,
    /// `play_goodbye_messages` (on).
    pub goodbyes: bool,
    /// `play_speech_bubbles_in_outpost` (on).
    pub bubbles_outpost: bool,
    /// `play_speech_bubbles_in_explorable` (off).
    pub bubbles_explorable: bool,
    /// `play_speech_bubbles_from_party_members` (off).
    pub bubbles_party: bool,
    /// `play_speech_from_non_friendly_npcs` (on).
    pub non_friendly: bool,
    /// `npc_speech_bubble_range` ([`EARSHOT`]; 0 none).
    pub bubble_range: f32,
    /// `play_speech_from_race`, by `Race::ALL`'s order (all on).
    pub races: [bool; 7],
    /// `play_speech_from_vendors` (on).
    pub vendors: bool,
}

impl Default for Switches {
    fn default() -> Self {
        Self {
            on: false,
            first_sentence: true,
            first_dialog: false,
            stop_on_close: false,
            outposts: true,
            explorable: true,
            goodbyes: true,
            bubbles_outpost: true,
            bubbles_explorable: false,
            bubbles_party: false,
            non_friendly: true,
            bubble_range: EARSHOT,
            races: [true; 7],
            vendors: true,
        }
    }
}

impl Switches {
    /// `GetVoiceProfile`'s allegiance check: an enemy speaks only with
    /// `play_speech_from_non_friendly_npcs`.
    #[must_use]
    pub const fn voices(self, enemy: bool) -> bool {
        self.non_friendly || !enemy
    }
}

/// A speech bubble's speaker (`OnAgentSpeechBubble_UICallback`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BubbleSpeaker {
    /// An enemy (`Allegiance::Enemy`).
    pub enemy: bool,
    /// In the player's party (`IsAgentInParty`).
    pub party: bool,
    /// Its distance from the player, game units.
    pub distance: f32,
    /// Where the player is.
    pub instance: Instance,
}

/// Where the player is (`GetInstanceType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance {
    /// An outpost.
    Outpost,
    /// An explorable.
    Explorable,
    /// Loading (nothing is spoken).
    Loading,
}

/// `GenerateVoice`'s checks at the moment of speaking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gates {
    /// The game window is focused.
    pub focused: bool,
    /// Where the player is.
    pub instance: Instance,
    /// The dialog volume times the master, 0..=100.
    pub volume: u8,
    /// The speaker's race and gender (`GetRaceByFileId`, `GetAgentGender`).
    pub speaker: (Race, Gender),
    /// The line may be voiced: the speaker has a voice profile
    /// (`GetVoiceProfile`), or the line is a vendor's greeting, which needs
    /// none (`GenerateVoiceFromDecodedString`, 1032). Without it the line
    /// is dropped unlogged (`GenerateVoiceFromEncodedString` 892, the
    /// goodbye's 937).
    pub voiced: bool,
}

/// Why `GenerateVoice` dropped a line (1300–1324), each with its voice-log
/// message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bail {
    /// "Game not in focus".
    Focus,
    /// "Unknown Gender".
    Gender,
    /// "Blocked race %s".
    Race(Race),
    /// "Blocked TTS in outposts".
    Outposts,
    /// "Blocked TTS in explorable areas".
    Explorable,
    /// "Dialog volume is 0".
    Volume,
}

impl Bail {
    /// The voice log's line.
    #[must_use]
    pub fn message(self) -> String {
        match self {
            Self::Focus => "Game not in focus".to_owned(),
            Self::Gender => "Unknown Gender".to_owned(),
            Self::Race(race) => format!("Blocked race {}", race.name()),
            Self::Outposts => "Blocked TTS in outposts".to_owned(),
            Self::Explorable => "Blocked TTS in explorable areas".to_owned(),
            Self::Volume => "Dialog volume is 0".to_owned(),
        }
    }
}

impl Gates {
    /// `GenerateVoice`'s checks in its order: `Ok` when `switches` let the
    /// line be spoken here, else the bail (`None`: off, loading or no
    /// profile, nothing logged).
    ///
    /// # Errors
    ///
    /// The first check that fails, as its [`Bail`], or `None` when nothing is
    /// logged.
    pub fn check(self, switches: Switches) -> Result<(), Option<Bail>> {
        let (race, gender) = self.speaker;
        let race_on = Race::ALL
            .iter()
            .position(|&r| r == race)
            .and_then(|i| switches.races.get(i))
            .copied()
            .unwrap_or(false);
        let bail = if !switches.on || self.instance == Instance::Loading || !self.voiced {
            return Err(None);
        } else if !self.focused {
            Bail::Focus
        } else if gender == Gender::Unknown {
            Bail::Gender
        } else if !race_on {
            Bail::Race(race)
        } else if self.instance == Instance::Outpost && !switches.outposts {
            Bail::Outposts
        } else if self.instance == Instance::Explorable && !switches.explorable {
            Bail::Explorable
        } else if self.volume == 0 {
            Bail::Volume
        } else {
            return Ok(());
        };
        Err(Some(bail))
    }
}

/// `VoiceLog`'s lines kept (`MAX_LOG_MESSAGES`, 372).
pub const VOICE_LOG_LINES: usize = 5;
/// `VoiceLog`'s buffer: a line is cut to this many bytes less one.
const VOICE_LOG_BUFFER: usize = 512;

/// The voice log (`voice_log_messages`, 371–385): the newest
/// [`VOICE_LOG_LINES`] lines, newest first, as "Recent Activity" shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceLog(std::collections::VecDeque<String>);

impl VoiceLog {
    /// Adds `line` (cut as `vsnprintf` into 512 bytes cuts it).
    pub fn push(&mut self, line: impl Into<String>) {
        let mut line = line.into();
        let mut end = VOICE_LOG_BUFFER.saturating_sub(1).min(line.len());
        while !line.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        line.truncate(end);
        self.0.push_front(line);
        self.0.truncate(VOICE_LOG_LINES);
    }

    /// The lines, newest first.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

/// What the voice does. Each order is one speaker's
/// (`playing_audio_map`'s key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechOrder {
    /// `agent` says this, stopping only its own line.
    Say {
        /// The speaker.
        agent: u32,
        /// The text.
        text: String,
        /// 0..=100.
        volume: u8,
        /// Played at the speaker (a bubble's line); a dialog window's line
        /// is not.
        positional: bool,
    },
    /// Stop `Some(agent)`'s line (`CancelDialogSpeech`), or every line
    /// (`None`: `ClearSounds`).
    Stop {
        /// The speaker, or every one.
        agent: Option<u32>,
    },
    /// `agent`'s line was dropped by `bail` (for the voice log).
    Blocked {
        /// The speaker.
        agent: u32,
        /// Why.
        bail: Bail,
    },
}

/// The dialog speech state (`last_dialog_agent_id`, the lines in play).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NpcSpeech {
    /// The last dialog's speaker.
    last_agent: Option<u32>,
    /// A dialog is open.
    open: bool,
    /// The agents with a line speaking (or waiting for its text).
    speaking: std::collections::BTreeSet<u32>,
    /// The last dialogue-panel line spoken: its speaker and when.
    last_dialogue: Option<(u32, std::time::Instant)>,
}

impl NpcSpeech {
    /// A dialog body from `agent` arrived: `true` when its text is to be
    /// spoken once decoded ([`Self::say`]); that speaker's line is stopped
    /// either way, no one else's.
    pub fn dialog(&mut self, agent: u32, switches: Switches, out: &mut Vec<SpeechOrder>) -> bool {
        let already_open = self.open && self.last_agent == Some(agent);
        self.last_agent = Some(agent);
        self.open = true;
        if self.speaking.remove(&agent) {
            out.push(SpeechOrder::Stop { agent: Some(agent) });
        }
        if !switches.on || (switches.first_dialog && already_open) {
            return false;
        }
        self.speaking.insert(agent);
        true
    }

    /// `agent`'s decoded dialog line (or goodbye): the line to say, when it
    /// is still current and the gates allow; not positional (593).
    pub fn say(
        &mut self,
        agent: u32,
        text: &str,
        switches: Switches,
        gates: Gates,
        out: &mut Vec<SpeechOrder>,
    ) {
        self.say_line(agent, text, false, (switches, gates), out);
    }

    /// [`Self::say`], played at the speaker or not.
    fn say_line(
        &self,
        agent: u32,
        text: &str,
        positional: bool,
        (switches, gates): (Switches, Gates),
        out: &mut Vec<SpeechOrder>,
    ) {
        // An empty text never reaches the checks (`GenerateVoiceFromDecodedString`).
        let Some(text) = prepare(text, switches.first_sentence) else {
            return;
        };
        if !self.speaking.contains(&agent) {
            return;
        }
        match gates.check(switches) {
            Ok(()) => out.push(SpeechOrder::Say {
                agent,
                text,
                volume: gates.volume,
                positional,
            }),
            Err(Some(bail)) => out.push(SpeechOrder::Blocked { agent, bail }),
            Err(None) => {}
        }
    }

    /// The agents with a line in play, for the voice's positions.
    pub fn speakers(&self) -> impl Iterator<Item = u32> + '_ {
        self.speaking.iter().copied()
    }

    /// A speech bubble over `agent` was shown: `true` when its text is to be
    /// spoken once decoded ([`Self::say_bubble`]): the instance's bubble
    /// switch, a party member only with its switch, within the range
    /// (`OnAgentSpeechBubble_UICallback`), not an enemy unless allowed.
    #[must_use]
    pub fn bubble(&self, speaker: BubbleSpeaker, switches: Switches) -> bool {
        let here = match speaker.instance {
            Instance::Outpost => switches.bubbles_outpost,
            Instance::Explorable => switches.bubbles_explorable,
            Instance::Loading => false,
        };
        switches.on
            && here
            && switches.voices(speaker.enemy)
            && (switches.bubbles_party || !speaker.party)
            && speaker.distance <= switches.bubble_range
    }

    /// A bubble's decoded text: said at the speaker, a dialog open or not.
    pub fn say_bubble(
        &mut self,
        agent: u32,
        text: &str,
        switches: Switches,
        gates: Gates,
        out: &mut Vec<SpeechOrder>,
    ) {
        self.speaking.insert(agent);
        self.say_line(agent, text, true, (switches, gates), out);
    }

    /// The speaker of the last dialog.
    #[must_use]
    pub const fn last_agent(&self) -> Option<u32> {
        self.last_agent
    }

    /// The dialogue panel (`NpcDialogue1`) shows `agent`'s line at `now`
    /// (`kDialogueMessageUpdated`, 977–992): `true` when its text is to be
    /// spoken once decoded ([`Self::say`]); not the same speaker within
    /// [`DIALOGUE_REPEAT`] of its last one; that speaker's line is stopped.
    pub fn dialogue_line(
        &mut self,
        agent: u32,
        now: std::time::Instant,
        switches: Switches,
        out: &mut Vec<SpeechOrder>,
    ) -> bool {
        if !switches.on {
            return false;
        }
        let recent = |(a, at): (u32, std::time::Instant)| {
            a == agent && now.saturating_duration_since(at) < DIALOGUE_REPEAT
        };
        if self.last_dialogue.is_some_and(recent) {
            return false;
        }
        if self.speaking.remove(&agent) {
            out.push(SpeechOrder::Stop { agent: Some(agent) });
        }
        self.speaking.insert(agent);
        self.last_dialogue = Some((agent, now));
        true
    }

    /// `agent`'s vendor window opened on transaction `service`
    /// (`kVendorWindow`, 1003–1043): it becomes the last dialog's speaker,
    /// and the line to say once its text is known, if any: a collector's
    /// or faction donation's text, or (English audio, `vendors` on) a
    /// buying, crafting, customizing or training vendor's greeting.
    pub fn vendor_window(
        &mut self,
        agent: u32,
        service: u8,
        english: bool,
        switches: Switches,
    ) -> Option<VendorLine> {
        use transaction as t;
        self.last_agent = Some(agent);
        let line = match service {
            t::COLLECTOR_BUY => VendorLine::Collector,
            t::DONATE_FACTION => VendorLine::Faction,
            t::SKILL_TRAINER
            | t::MERCHANT_BUY
            | t::CRAFTER_BUY
            | t::WEAPONSMITH_CUSTOMIZE
            | t::TRADER_BUY
                if english && switches.vendors =>
            {
                VendorLine::Greeting
            }
            _ => return None,
        };
        if !switches.on {
            return None;
        }
        self.speaking.insert(agent);
        Some(line)
    }

    /// `OnNPCDialogClosed`'s goodbye: with `play_goodbye_messages`, the
    /// speaker `near` ([`ADJACENT`]) and the audio language English, line
    /// `pick` (mod 20) of [`GOODBYES`], to be said as the speaker's line
    /// ([`Self::say`]). Call after [`Self::closed`].
    pub fn goodbye(
        &mut self,
        near: bool,
        english: bool,
        enemy: bool,
        switches: Switches,
        pick: usize,
    ) -> Option<&'static str> {
        let agent = self.last_agent?;
        if !(switches.on && switches.goodbyes && near && english && switches.voices(enemy)) {
            return None;
        }
        self.speaking.insert(agent);
        GOODBYES.get(pick.checked_rem(GOODBYES.len())?).copied()
    }

    /// The dialog closed: with `stop_speech_when_dialog_closed`, the last
    /// dialog speaker's line stops (`CancelDialogSpeech(last_dialog_agent_id)`).
    pub fn closed(&mut self, switches: Switches, out: &mut Vec<SpeechOrder>) {
        self.open = false;
        if let Some(agent) = self.last_agent
            && switches.stop_on_close
            && self.speaking.remove(&agent)
        {
            out.push(SpeechOrder::Stop { agent: Some(agent) });
        }
    }

    /// A map change: every line stops.
    pub fn map_changed(&mut self, out: &mut Vec<SpeechOrder>) {
        self.open = false;
        if !self.speaking.is_empty() {
            self.speaking.clear();
            out.push(SpeechOrder::Stop { agent: None });
        }
    }
}

#[cfg(test)]
mod tests;
