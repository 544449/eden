//! GWToolbox's trade feed in the world. Each frame the prefs, the trade
//! channel's visibility and the place go to the live session's driver
//! (`eden_session::web_feeds::host`), and what it says to print lands in the
//! trade channel, as GWToolbox's `WriteChat(CHANNEL_TRADE, message, sender)`
//! (`TradeWindow.cpp` 429-437).
//!
//! - **Switches.** `EdenTradeFeedKamadan` and `EdenTradeFeedAscalon`, both off
//!   (GWToolbox's defaults). With both off and no search pending, the feed
//!   wants no socket, so nothing connects.
//! - **Trade channel.** It is "shown" while its chat filter flag
//!   (`CommType::Trade.filter_flag()`, flag 10) is clear. GWToolbox reads
//!   `GetPreference(ChannelTrade) == 0` (Assumed: the same flag).
//! - **Not ported.** GWToolbox also skips senders on the ignore list or
//!   blocked by the chat filter (421-423).
//!
//! The sender and the message are personal data: never logged.

use eden_client::chat::{ChatUnits, CommType, Incoming, Sender};
use eden_client::options::{EdenPref, PrefId};
use eden_client::web_feeds::FeedMessage;
use eden_client::web_feeds::trade::{Place, TradeOutput, TradePrefs};

use eden_client::web_feeds::livesplit::{LiveSplitFormat, LiveSplitPrefs, RunView};

use super::super::WorldUi;
use eden_session::web_feeds::host::TradeFrame;

use eden_client::qol::party_search::{Here, MapPlayer};
use eden_client::web_feeds::party_broadcast::{
    Advertisement, DEFAULT_LEVEL, District, PartyPlayer, Snapshot,
};
use eden_client::web_feeds::server_location::GeoPrefs;
use eden_session::web_feeds::host::WebFeeds;

/// `LiveSplit`'s prefs from Eden's (`EdenLiveSplit`,
/// `EdenLiveSplitPort`, `EdenLiveSplitFormat`; GWToolbox's `websocket_mode`
/// and `websocket_server_port`).
pub(crate) fn livesplit_prefs(get: impl Fn(EdenPref) -> u32) -> LiveSplitPrefs {
    LiveSplitPrefs {
        enabled: get(EdenPref::LiveSplit) != 0,
        port: u16::try_from(get(EdenPref::LiveSplitPort)).unwrap_or(0),
        format: if get(EdenPref::LiveSplitFormat) == 0 {
            LiveSplitFormat::OneJson
        } else {
            LiveSplitFormat::ServerCommand
        },
    }
}

/// The longest literal sender name the chat takes (`wstr[32]`, less its
/// terminator).
const MAX_SENDER_UNITS: usize = 31;
/// The literal segment's opening units and its end (`0x108 0x107 … 0x1`).
const LITERAL_OPEN: [u16; 2] = [0x108, 0x107];

/// `text` as UTF-16 with control characters made spaces (a literal may
/// hold none).
fn plain_units(text: &str) -> Vec<u16> {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .encode_utf16()
        .collect()
}

/// A feed message as a trade channel line: an outside sender (`96`) and a
/// literal body.
pub(crate) fn trade_line(message: &FeedMessage) -> Incoming {
    let mut name = plain_units(&message.sender);
    name.truncate(MAX_SENDER_UNITS);
    let mut body = LITERAL_OPEN.to_vec();
    body.extend(plain_units(&message.message));
    body.push(eden_client::ui_strings::TERM_INTERMEDIATE);
    Incoming {
        channel: CommType::Trade.wire(),
        sender: Sender::External {
            name: ChatUnits::from_wire(name),
            guild_tag: ChatUnits::from_wire(Vec::new()),
        },
        text: ChatUnits::from_wire(body),
    }
}

/// The feed's prefs from Eden's (the alert filter's two
/// switches too; Kamadan's feed unless only Ascalon's prints).
pub(crate) fn trade_prefs(on: impl Fn(EdenPref) -> bool) -> TradePrefs {
    TradePrefs {
        print_game_chat: on(EdenPref::TradeFeedKamadan),
        print_game_chat_asc: on(EdenPref::TradeFeedAscalon),
        filter_alerts: on(EdenPref::TradeFilterAlerts),
        filter_local_trade: on(EdenPref::TradeFilterLocal),
        is_kamadan_chat: !on(EdenPref::TradeFeedAscalon) || on(EdenPref::TradeFeedKamadan),
    }
}

/// The trade alerts list as GWToolbox's `alert_buf` (one
/// pattern per line).
pub(crate) fn trade_alerts_text(rows: &[eden_client::qol::lists::Row]) -> String {
    rows.iter()
        .map(|r| eden_client::qol::lists::text_at(r, 0))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The once-told notices' file in Eden's local data: one line per notice already shown.
const NOTICES_FILE: &str = "eden-notices.txt";
/// The Party Broadcast notice's line in [`NOTICES_FILE`].
const BROADCAST_NOTICE: &str = "party-broadcast";

/// The Party Broadcast notice, a chat line the first time the broadcast is
/// active in a profile (it is on by default and sends names), so the user
/// learns it exists and which option turns it off.
#[derive(Debug, Default)]
pub(crate) struct BroadcastNotice {
    /// Asked this run (shown or found shown).
    asked: bool,
}

impl BroadcastNotice {
    /// Whether to show it now: once per run, and only when the profile's
    /// notices file does not record it yet; recording it. Without a file
    /// (no profile, a test build) it shows once per run.
    fn take(&mut self) -> bool {
        if std::mem::replace(&mut self.asked, true) {
            return false;
        }
        let path = if cfg!(any(test, feature = "test-support")) {
            None
        } else {
            eden_base::profile::data_file(NOTICES_FILE)
        };
        let Some(path) = path else {
            return true;
        };
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.lines().any(|l| l.trim() == BROADCAST_NOTICE) {
            return false;
        }
        text.push_str(BROADCAST_NOTICE);
        text.push('\n');
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, text));
        if let Err(e) = written {
            eden_base::report(&format_args!("{}: {e}", path.display()));
        }
        true
    }
}

impl WorldUi {
    /// The live session's web-feed drivers, lent while this world
    /// shows (`Shell::show_world`).
    pub fn set_web_feeds(&mut self, feeds: WebFeeds) {
        self.web_feeds = feeds;
    }

    /// The session's web-feed drivers, for the map view's speech
    /// (`map_view::frame`).
    pub const fn web_feeds(&mut self) -> &mut WebFeeds {
        &mut self.web_feeds
    }

    /// The drivers back, for the session to keep while no world
    /// shows (`Shell::drop_hosted`); this world keeps none.
    pub fn take_web_feeds(&mut self) -> WebFeeds {
        std::mem::take(&mut self.web_feeds)
    }

    /// One frame of `LiveSplit`, fed the objective timer's
    /// newest run (`run`).
    pub fn livesplit_frame(&mut self, run: Option<RunView>) {
        let prefs = self.options.prefs();
        let ls = livesplit_prefs(|p| prefs.get(PrefId::Eden(p)));
        let _ = self.web_feeds.livesplit_frame(ls, run);
    }

    /// One frame of the server location lookup while the
    /// Server Info widget is shown (`server_info`; GWToolbox's lookup starts
    /// from the widget's `Draw`, `ServerInfoWidget.cpp` 136-146), and the
    /// widget's `"city, country"` line once known (151). The lookup's own
    /// switch is `EdenServerLocation` (off); the key is
    /// GWToolbox's (no key row is built).
    pub fn qol_server_location(&mut self, server_info: bool) -> Option<String> {
        let prefs = self.options.prefs();
        let geo = GeoPrefs {
            enabled: server_info && prefs.get(PrefId::Eden(EdenPref::ServerLocation)) != 0,
            api_key: String::new(),
        };
        let ip = self
            .hud
            .qol
            .server_host
            .filter(|_| server_info)
            .map(eden_client::qol::server_info::ServerHost::line);
        self.web_feeds.server_location_frame(&geo, ip.as_deref())
    }

    /// One frame of GWToolbox's Party Broadcast: active
    /// while `EdenPartyBroadcast` is on in an outpost; the
    /// outpost's snapshot built from the party search table.
    fn party_broadcast_frame(&mut self, mission: Option<u32>, district: Option<Here>) {
        let active = self.party_broadcast_active();
        if active && self.hud.broadcast_notice.take() {
            self.cmd_line(eden_client::eden_text::EdenText::PartyBroadcastNotice);
        }
        let snapshot = active
            .then(|| self.party_broadcast_snapshot(mission, district))
            .flatten();
        let _ = self.web_feeds.party_broadcast_frame(active, snapshot);
    }

    /// This frame's speech (`take_speech_lines`), each `Say` with its voice
    /// job (the line and the chosen provider's request), and whether NPC
    /// speech is on (`EdenTtsDialogs`). `kind_of` is an agent's model (the
    /// player's gender is its appearance's sex, male when unknown), `npc_of`
    /// an NPC's voice words and `read` a `.dat` file's bytes (the death sound,
    /// `GetDescriptiveModelFileId`), which give each speaker's race, gender
    /// and voice profile (`GetVoiceProfile`: its custom voice, else the
    /// matrix's row for the map's region) for `GenerateVoice`'s checks (a
    /// dropped line is a `Blocked` order, for the voice log).
    pub fn take_voice_lines(
        &mut self,
        focused: bool,
        kind_of: impl Fn(u32) -> Option<eden_client::agent_model::AgentKind>,
        npc_of: impl Fn(u32) -> Option<eden_base::world_types::VoiceNpc>,
        read: impl FnMut(u32) -> Option<Vec<u8>>,
    ) -> (
        bool,
        Vec<(
            eden_client::npc_speech::SpeechOrder,
            Option<eden_session::web_feeds::tts::VoiceJob>,
        )>,
    ) {
        use eden_client::agent_model::AgentKind;
        use eden_client::npc_speech::SpeechOrder;
        use eden_client::web_feeds::tts::{
            Gender, VoiceRequest, agent_gender, race_by_file_id, special_voice, voice_profile,
        };
        let on = self.options.prefs().get(PrefId::Eden(EdenPref::TtsDialogs)) != 0;
        let provider = self.speech_provider();
        let keys = self.options.lists().tts_keys(provider);
        let voices = self.options.lists().tts_voices();
        // `GetRegionFromMapID`.
        let region = self
            .alcohol
            .mission()
            .and_then(|m| u16::try_from(m).ok())
            .and_then(|m| eden_base::game_tables::exe_tables().0.region(m));
        let player_gender = match self.party_host.controlled().and_then(&kind_of) {
            Some(AgentKind::Player { appearance, .. })
                if eden_client::ui_creation::appearance_sex(appearance) != 0 =>
            {
                Gender::Female
            }
            _ => Gender::Male,
        };
        let speakers = self.speech_speakers(npc_of, read);
        let words = |agent: u32| speakers.get(&agent).copied().unwrap_or_default();
        let profile_of = |agent: u32| {
            let w = words(agent);
            let speaker = (
                race_by_file_id(w.file_id),
                agent_gender(w.file_id, w.appearance),
            );
            let profile = w.npc_id.and_then(|id| {
                voice_profile(special_voice(&voices, id), speaker.0, speaker.1, region)
            });
            (speaker, profile)
        };
        let speaker_of = |agent| {
            let (speaker, profile) = profile_of(agent);
            (speaker, profile.is_some())
        };
        let mut lines = Vec::new();
        for (order, source) in self.take_speech_lines(focused, speaker_of) {
            let SpeechOrder::Say {
                agent, ref text, ..
            } = order
            else {
                lines.push((order, None));
                continue;
            };
            let w = words(agent);
            let name = self.name_context.names.get(&agent);
            let job = source.map(|(_, body, language)| {
                let request = VoiceRequest::dialog(
                    (body.as_ref(), name),
                    text,
                    w.file_id,
                    w.appearance,
                    player_gender,
                    language,
                );
                let post = request.provider_request(provider, &keys, profile_of(agent).1.as_ref());
                eden_session::web_feeds::tts::VoiceJob { request, post }
            });
            lines.push((order, job));
        }
        (on, lines)
    }

    /// `send_anonymous_gameplay_info && Outpost` (`Update`, 335), the switch
    /// being Eden's own `EdenPartyBroadcast`.
    fn party_broadcast_active(&self) -> bool {
        self.options
            .prefs()
            .get(PrefId::Eden(EdenPref::PartyBroadcast))
            != 0
            && self.qol_outpost() == Some(true)
    }

    /// `collect_party_searches` (`PartyBroadcastModule.cpp` 159–217): the
    /// search table's listings, then each map player in a party of two or
    /// more whose agent is a living agent here (GWToolbox: "the party size
    /// depends on the agent being in compass range"). `None` while no map
    /// or district is known. A listing's level is not decoded yet: 20.
    fn party_broadcast_snapshot(
        &self,
        mission: Option<u32>,
        district: Option<Here>,
    ) -> Option<Snapshot> {
        let (map_id, here) = mission.zip(district)?;
        let (listings, sizes) = self.hud.party_search.broadcast_parts();
        let listings = listings
            .map(|l| Advertisement::from_listing(l, DEFAULT_LEVEL))
            .collect();
        let players = sizes
            .iter()
            .filter(|&(_, &size)| size > 1)
            .filter_map(|(&player_number, &party_size)| {
                let agent = self.party_host.agent_of(u32::from(player_number))?;
                let living = self
                    .name_context
                    .identities
                    .get(&agent)
                    .is_some_and(|i| i.kind == eden_client::world::AgentKind::Living);
                if !living {
                    return None;
                }
                let name = self.hud.obfuscator.player_name(player_number)?.to_vec();
                let professions = self
                    .party_host
                    .professions_of(agent)
                    .map_or([0, 0], |(p, s)| [p, s]);
                let level = self
                    .party_host
                    .stats()
                    .get(agent)
                    .and_then(|h| u8::try_from(h.level).ok())
                    .unwrap_or(0);
                Some(PartyPlayer {
                    player: MapPlayer {
                        name,
                        professions,
                        party_size,
                    },
                    player_number,
                    level,
                })
            })
            .collect();
        Some(Snapshot {
            district: District {
                map_id,
                region: here.region,
                language: here.language,
                district: here.district,
            },
            listings,
            players,
        })
    }

    /// One frame of the trade feed: `mission` and `district` are where the
    /// player is (`None` while no map is loaded).
    pub fn trade_feed_frame(
        &mut self,
        mission: Option<u32>,
        district: Option<eden_client::qol::party_search::Here>,
    ) {
        // The Party Broadcast rides the same frame.
        self.party_broadcast_frame(mission, district);
        // The Trade window's Seek Party row reads the map.
        if !self.hud.trade_window.shot {
            self.hud.trade_window.mission = mission;
        }
        let prefs = self.options.prefs();
        let trade = trade_prefs(|p| prefs.get(PrefId::Eden(p)) != 0);
        let trade_channel_on = CommType::Trade
            .filter_flag()
            .is_none_or(|flag| u8::try_from(flag).is_ok_and(|f| prefs.get(PrefId::Flag(f)) == 0));
        let place = match (mission, district) {
            (Some(m), Some(d)) => Place::at(m, d.region, u32::from(d.district)),
            _ => Place::default(),
        };
        let frame = TradeFrame {
            // The Trade window shown: `visible && !collapsed`.
            window_shown: prefs.get(PrefId::Eden(EdenPref::TradeWindow)) != 0,
            trade_channel_on,
            map_loaded: mission.is_some() && self.party_host.controlled().is_some(),
            place,
        };
        let alerts = trade_alerts_text(
            self.options
                .lists()
                .get(eden_client::qol::lists::ListId::TradeAlerts),
        );
        for output in self.web_feeds.trade_frame(trade, frame, &alerts) {
            match output {
                TradeOutput::PrintLive(m) | TradeOutput::PrintResult(m) => {
                    self.chat.push_incoming(trade_line(&m));
                }
                // `/pc` found nothing: "No results found for %s" (377).
                TradeOutput::NoResults(query) => self.pc_no_results(&query),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A feed message becomes a trade line from an outside sender with a
    /// literal body; control characters are spaces; the name is cut to the
    /// chat's 31 units.
    ///
    /// Fails when the literal is left unterminated.
    #[test]
    fn a_feed_message_is_a_trade_line() {
        let m = FeedMessage {
            sender: "A".repeat(40),
            message: "WTS\u{1}ecto".to_owned(),
            timestamp: 1,
            stamp_ms: 1000,
        };
        let line = trade_line(&m);
        assert_eq!(line.channel, CommType::Trade.wire());
        let Sender::External { name, guild_tag } = &line.sender else {
            panic!("an outside sender");
        };
        assert_eq!(
            *name,
            ChatUnits::from_wire("A".repeat(31).encode_utf16().collect())
        );
        assert_eq!(*guild_tag, ChatUnits::from_wire(Vec::new()));
        let mut want = vec![0x108, 0x107];
        want.extend("WTS ecto".encode_utf16());
        want.push(0x1);
        assert_eq!(line.text, ChatUnits::from_wire(want));
    }

    /// GWToolbox's defaults: both switches off; Kamadan's feed unless only
    /// Ascalon's is on.
    /// `LiveSplit`'s prefs follow Eden's rows: off and 9001
    /// `LiveSplit` One by default (the rows' defaults), on, port, the server
    /// commands format.
    ///
    /// Fails when the format is read the other way round.
    #[test]
    fn the_livesplit_prefs_follow_the_rows() {
        let off = livesplit_prefs(|p| match p {
            EdenPref::LiveSplitPort => 9001,
            _ => 0,
        });
        assert_eq!(off, LiveSplitPrefs::default());
        let on = livesplit_prefs(|p| match p {
            EdenPref::LiveSplit | EdenPref::LiveSplitFormat => 1,
            EdenPref::LiveSplitPort => 16834,
            _ => 0,
        });
        assert_eq!(
            (on.enabled, on.port, on.format),
            (true, 16834, LiveSplitFormat::ServerCommand)
        );
    }

    #[test]
    fn the_trade_prefs_follow_the_switches() {
        let off = trade_prefs(|_| false);
        assert_eq!(off, TradePrefs::default());
        let asc = trade_prefs(|p| p == EdenPref::TradeFeedAscalon);
        assert!(asc.print_game_chat_asc && !asc.is_kamadan_chat);
        let both = trade_prefs(|_| true);
        assert!(both.is_kamadan_chat, "Kamadan's when both are on");
        // The alert filter's switches.
        let alerts = trade_prefs(|p| p == EdenPref::TradeFilterAlerts);
        assert!(alerts.filter_alerts && !alerts.filter_local_trade);
        let local = trade_prefs(|p| p == EdenPref::TradeFilterLocal);
        assert!(local.filter_local_trade && !local.filter_alerts);
        let rows = vec![vec!["ecto".to_owned()], vec!["/^wtb/".to_owned()]];
        assert_eq!(trade_alerts_text(&rows), "ecto\n/^wtb/");
    }

    /// The Party Broadcast is active only with
    /// `EdenPartyBroadcast` on in an outpost (on by default), and its
    /// snapshot carries the party search table's listings in the player's
    /// district (`collect_party_searches`).
    #[test]
    fn the_party_broadcast_follows_its_switch_and_sends_the_outposts_listings() {
        use eden_client::agent_text::filter::MissionMap;
        use eden_link::game::{ItemMessage, MiscMessage};
        use eden_network::game::typed::{EncodedText, SearchParty};
        let u = |s: &str| EncodedText(s.encode_utf16().collect());
        let mut ui = WorldUi::default();
        let context = |map| eden_base::world_types::NameContext {
            map: Some(map),
            ..eden_base::world_types::NameContext::default()
        };
        ui.set_name_context(context(MissionMap::Outpost));
        ui.hud
            .party_search
            .pump(&ItemMessage::PartySearch(MiscMessage::SearchParty(
                SearchParty {
                    id: 7,
                    district: 1,
                    language: 3,
                    party_size: 2,
                    hero_count: 0,
                    mode: 1,
                    hard_mode: 0,
                    message: u("text"),
                    leader: u("Leader One"),
                    professions: [1, 0],
                    level: 20,
                    timestamp: 0,
                },
            )));
        ui.set_option_pref(PrefId::Eden(EdenPref::PartyBroadcast), 0);
        assert!(!ui.party_broadcast_active(), "off: nothing");
        ui.set_option_pref(PrefId::Eden(EdenPref::PartyBroadcast), 1);
        assert!(ui.party_broadcast_active(), "on in an outpost");
        let here = Here {
            region: 2,
            language: 3,
            district: 1,
            max_party_size: 8,
        };
        let snap = ui
            .party_broadcast_snapshot(Some(194), Some(here))
            .expect("a snapshot");
        assert_eq!(
            snap.district,
            District {
                map_id: 194,
                region: 2,
                language: 3,
                district: 1
            }
        );
        let ads = snap.collect();
        assert_eq!(ads.len(), 1);
        assert_eq!(
            (ads[0].party_id, ads[0].search_type, ads[0].sender.as_str()),
            (7, 1, "Leader One")
        );
        assert_eq!(
            ui.party_broadcast_snapshot(None, Some(here)),
            None,
            "no map: held"
        );
        ui.set_name_context(context(MissionMap::Explorable));
        assert!(!ui.party_broadcast_active(), "never outside an outpost");
    }

    /// The Party Broadcast's notice: one local chat line the first frame the
    /// broadcast is active, none before (off, or outside an outpost) and none
    /// after; its text names the option and the site. Catches the notice
    /// missing, shown every frame, or shown while off.
    #[test]
    fn the_party_broadcast_notice_is_one_line_the_first_time_it_is_active() {
        use eden_client::agent_text::filter::MissionMap;
        let mut ui = WorldUi::default();
        let context = |map| eden_base::world_types::NameContext {
            map: Some(map),
            ..eden_base::world_types::NameContext::default()
        };
        ui.set_name_context(context(MissionMap::Explorable));
        let before = ui.chat.queued();
        ui.party_broadcast_frame(None, None);
        assert_eq!(ui.chat.queued(), before, "not in an outpost: no line");
        ui.set_name_context(context(MissionMap::Outpost));
        ui.set_option_pref(PrefId::Eden(EdenPref::PartyBroadcast), 0);
        ui.party_broadcast_frame(None, None);
        assert_eq!(ui.chat.queued(), before, "off: no line");
        ui.set_option_pref(PrefId::Eden(EdenPref::PartyBroadcast), 1);
        ui.party_broadcast_frame(None, None);
        ui.party_broadcast_frame(None, None);
        assert_eq!(ui.chat.queued(), before + 1, "one line, once");
        let text = eden_client::eden_text::template(
            eden_client::eden_text::EdenText::PartyBroadcastNotice,
            eden_client::ui_strings::Language(0),
        );
        assert!(text.contains("party.gwtoolbox.com") && text.contains("\"Party Broadcast\""));
    }
}
