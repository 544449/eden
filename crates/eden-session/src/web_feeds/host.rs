//! The live session's web-feed drivers ([`WebFeeds`]), built by `ui_flow::live`
//! on its runtime (as `trader_quotes` is) and pumped once per frame by the
//! world UI (`world_ui::hud::trade_feed` and its neighbours). Offline, mock and
//! shot runs hold none, so nothing connects there.
//!
//! The LFG feed is not held: GWToolbox never connects it
//! (`maintain_socket = false`), so a driver would only idle.

use eden_client::web_feeds::livesplit::{LiveSplitPrefs, RunView, RunWatch};
use eden_client::web_feeds::party_broadcast::Snapshot;
use eden_client::web_feeds::server_location::GeoPrefs;
use eden_client::web_feeds::trade::{Place, TradeOutput, TradePrefs};
use tokio::runtime::Handle;

use super::TradeDriver;
use super::hero_portraits::PortraitDriver;
use super::hom::{HomDriver, HomResult};
use super::livesplit::LiveSplitDriver;
use super::market::MarketDriver;
use super::party::PartyBroadcastDriver;
use super::server_location::ServerLocationDriver;
use super::target_info::WikiDriver;
use super::teamspeak::TeamspeakDriver;
use super::teamspeak5::Ts5Driver;
use super::tts::{TtsDriver, VoiceJob};
use super::twitch::TwitchDriver;

/// The live session's web-feed drivers, owned (no globals): built
/// by `ui_flow::live` on its runtime, held by the session's `FlowHost`, lent
/// to the world UI while a world shows (`Shell::show_world`, taken back by
/// `Shell::drop_hosted`). The world UI pumps them on the frame thread only,
/// so no lock. Offline, mock and shot runs hold [`WebFeeds::default`]:
/// nothing installed, nothing connects.
#[derive(Default)]
pub struct WebFeeds {
    /// The live session's trade feed driver.
    trade: Option<TradeDriver>,
    /// The live session's `LiveSplit` server and the watch
    /// that turns the objective timer's frames into run events.
    livesplit: Option<(LiveSplitDriver, RunWatch)>,
    /// The live session's server location lookup.
    server_location: Option<ServerLocationDriver>,
    /// The live session's Party Broadcast and the outpost it
    /// last saw (a change stands for GWToolbox's watched UI messages).
    party: Option<(PartyBroadcastDriver, Option<Snapshot>)>,
    /// The live session's Market session.
    market: Option<MarketDriver>,
    /// The live session's hero portrait fetch.
    portraits: Option<PortraitDriver>,
    /// The live session's Hall of Monuments fetch.
    hom: Option<HomDriver>,
    /// The live session's Target Info wiki fetch.
    target_info: Option<WikiDriver>,
    /// The live session's TTS voice and the line it is waiting on.
    tts: Option<(TtsDriver, Option<Waiting>)>,
    teamspeak: Option<TeamspeakDriver>,
    teamspeak5: Option<Ts5Driver>,
    twitch: Option<TwitchDriver>,
}

/// Which drivers are installed (the drivers carry no `Debug`).
impl std::fmt::Debug for WebFeeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebFeeds")
            .field("trade", &self.trade.is_some())
            .field("livesplit", &self.livesplit.is_some())
            .field("server_location", &self.server_location.is_some())
            .field("party", &self.party.is_some())
            .field("market", &self.market.is_some())
            .field("portraits", &self.portraits.is_some())
            .field("hom", &self.hom.is_some())
            .field("target_info", &self.target_info.is_some())
            .field("tts", &self.tts.is_some())
            .field("teamspeak", &self.teamspeak.is_some())
            .field("teamspeak5", &self.teamspeak5.is_some())
            .field("twitch", &self.twitch.is_some())
            .finish()
    }
}

/// A line sent to the voice: its speaker, cache key and whether it plays at
/// the speaker.
#[derive(Debug)]
struct Waiting {
    agent: u32,
    key: String,
    positional: bool,
}

/// What the shell does with this frame's speech.
#[derive(Clone, PartialEq, Eq)]
pub enum Voice {
    /// `agent` says this MP3 on the dialog bus (its volumes are the bus's:
    /// dialog and master), at the agent when `positional`, stopping only
    /// that agent's line (`PendingNPCAudio::Play`).
    Mp3 {
        /// The speaker.
        agent: u32,
        /// The line's cache key (the same line already playing is kept).
        key: String,
        /// The MP3.
        mp3: Vec<u8>,
        /// Played at the speaker.
        positional: bool,
    },
    /// Stop `Some(agent)`'s MP3, or every one.
    StopMp3(Option<u32>),
    /// A voice-log line (`VoiceLog`): no dialog text.
    Log(String),
}

/// Lines and audio stay out of the logs.
impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mp3 { agent, mp3, .. } => {
                write!(f, "Voice::Mp3({agent}, {} bytes)", mp3.len())
            }
            Self::StopMp3(agent) => write!(f, "Voice::StopMp3({agent:?})"),
            Self::Log(line) => write!(f, "Voice::Log({line:?})"),
        }
    }
}

impl WebFeeds {
    /// The live session's drivers on `handle` (the live flow's runtime).
    /// Each opens nothing until a frame wants it (the trade feed: its
    /// socket). The `LiveSplit` server binds nothing until its
    /// switch is on.
    pub fn live(handle: &Handle) -> Self {
        // The cache lives under the storage root (`img/heros`, as GWToolbox's).
        let root = eden_base::profile::get().map(|p| p.root().to_path_buf());
        Self {
            trade: Some(TradeDriver::new(handle.clone())),
            livesplit: Some((LiveSplitDriver::new(handle.clone()), RunWatch::default())),
            server_location: Some(ServerLocationDriver::new(handle.clone())),
            party: Some((
                PartyBroadcastDriver::new(handle.clone(), std::time::Instant::now()),
                None,
            )),
            market: Some(MarketDriver::new(handle.clone())),
            portraits: Some(PortraitDriver::new(handle.clone(), root)),
            hom: Some(HomDriver::new(handle.clone())),
            target_info: Some(WikiDriver::new(handle.clone())),
            tts: Some((TtsDriver::new(handle.clone(), None), None)),
            teamspeak: Some(TeamspeakDriver::new(handle.clone())),
            teamspeak5: Some(Ts5Driver::new(handle.clone())),
            twitch: Some(TwitchDriver::new(handle.clone())),
        }
    }

    /// GWToolbox's Twitch module, when live.
    pub fn twitch(&mut self) -> Option<&mut TwitchDriver> {
        self.twitch.as_mut()
    }

    /// GWToolbox's Teamspeak 5 module, when live.
    pub fn teamspeak5(&mut self) -> Option<&mut Ts5Driver> {
        self.teamspeak5.as_mut()
    }

    /// GWToolbox's Teamspeak 3 module, when live.
    pub fn teamspeak(&mut self) -> Option<&mut TeamspeakDriver> {
        self.teamspeak.as_mut()
    }

    /// One frame of the Hall of Monuments fetch: `on` is
    /// `EdenCompletionHomFetch`, `wanted` the character the Completion window
    /// shows; the results that arrived. Nothing installed (offline, mock,
    /// shots): nothing.
    pub fn hom_frame(&mut self, on: bool, wanted: Option<&str>) -> Vec<HomResult> {
        self.hom.as_mut().map_or_default(|d| d.frame(on, wanted))
    }

    /// One frame of the Target Info wiki fetch: `on` is the
    /// window shown; the pages that arrived go into `info`, then its next term
    /// is fetched. Nothing installed (offline, mock, shots): `false`, and
    /// nothing is fetched.
    pub fn target_info_frame(
        &mut self,
        on: bool,
        info: &mut eden_client::qol::target_info::TargetInfo,
    ) -> bool {
        let Some(driver) = self.target_info.as_mut() else {
            return false;
        };
        driver.frame(on, info);
        true
    }

    /// One frame of speech. `on` is NPC speech's switch; each line is an
    /// order with, for a `Say`, the job to voice it. A `Say` goes to the
    /// chosen provider and its MP3 comes back as [`Voice::Mp3`]; GWToolbox
    /// has no other voice, so with no MP3 (a failure, the voice off or not
    /// installed: offline, mock, shots) nothing is said. One line is voiced
    /// at a time: a `Say` while one is in flight is dropped (`GenerateVoice`'s
    /// `generating_voice`, 1287–1289). A `Stop` stops the speaker's line and
    /// drops its line in flight, which still holds the voice until its reply
    /// (`IsPending`, 1361–1368).
    pub fn tts_frame(
        &mut self,
        on: bool,
        lines: Vec<(eden_client::npc_speech::SpeechOrder, Option<VoiceJob>)>,
    ) -> Vec<Voice> {
        use eden_client::npc_speech::SpeechOrder;
        let Some((driver, waiting)) = self.tts.as_mut() else {
            return lines
                .into_iter()
                .filter_map(|(o, _)| match o {
                    SpeechOrder::Blocked { bail, .. } => Some(Voice::Log(bail.message())),
                    SpeechOrder::Stop { agent } => Some(Voice::StopMp3(agent)),
                    SpeechOrder::Say { .. } => None,
                })
                .collect();
        };
        driver.set_enabled(on);
        let mut out = Vec::new();
        for (order, job) in lines {
            match (order, job) {
                // `generating_voice` comes before every other check: no log.
                (SpeechOrder::Say { .. }, Some(_)) | (SpeechOrder::Blocked { .. }, _)
                    if on && driver.busy() => {}
                (SpeechOrder::Blocked { bail, .. }, _) => out.push(Voice::Log(bail.message())),
                (
                    SpeechOrder::Say {
                        agent, positional, ..
                    },
                    Some(job),
                ) => {
                    if on && driver.speak(&job) {
                        *waiting = Some(Waiting {
                            agent,
                            key: job.request.cache_key(),
                            positional,
                        });
                    }
                }
                (SpeechOrder::Stop { agent }, _) => {
                    waiting.take_if(|w| agent.is_none_or(|a| a == w.agent));
                    out.push(Voice::StopMp3(agent));
                }
                (SpeechOrder::Say { .. }, None) => {}
            }
        }
        // Read before the replies: a request that finished has sent its own.
        let finished = !driver.busy();
        let mut voiced_lines = Vec::new();
        while let Some(voiced) = driver.poll() {
            voiced_lines.push(voiced);
        }
        // The source's lines (sent before its MP3); a failure only for a
        // line still wanted.
        for (key, line) in driver.take_logs() {
            if key.is_empty() || waiting.as_ref().is_some_and(|w| w.key == key) {
                out.push(Voice::Log(line));
            }
        }
        for voiced in voiced_lines {
            if let Some(w) = waiting.take_if(|w| w.key == voiced.key) {
                out.push(Voice::Mp3 {
                    agent: w.agent,
                    key: voiced.key,
                    mp3: voiced.mp3,
                    positional: w.positional,
                });
            }
        }
        // A request that ended without an MP3: nothing is said.
        if finished {
            *waiting = None;
        }
        out
    }

    /// Tests: the GWToolbox voice on a loopback client posting to `url`.
    #[cfg(test)]
    pub fn install_tts_loopback(&mut self, url: String) {
        let mut driver = TtsDriver::with_client(super::loopback::loopback_client(), None);
        driver.url_override = Some(url);
        self.tts = Some((driver, None));
    }

    /// One frame of the hero portraits: `on` is
    /// `EdenCompletionHeroPortraits`, `wanted` the heroes whose rows show; the
    /// portraits that arrived (JPEG bytes). Nothing installed: nothing.
    pub fn portraits_frame(&mut self, on: bool, wanted: &[u32]) -> Vec<(u32, Vec<u8>)> {
        self.portraits
            .as_mut()
            .map_or_default(|d| d.frame(on, wanted))
    }

    /// Tests: a portrait fetch on a loopback client asking `base`, caching
    /// under `cache`, installed.
    #[cfg(test)]
    pub fn install_portraits_loopback(&mut self, base: String, cache: Option<std::path::PathBuf>) {
        let mut driver = PortraitDriver::with_client(super::loopback::loopback_client(), cache);
        driver.base_override = Some(base);
        self.portraits = Some(driver);
    }

    /// `f` on the installed Market driver (the window
    /// frames it); `None` without one (offline, mock, shots).
    pub fn with_market<R>(&mut self, f: impl FnOnce(&mut MarketDriver) -> R) -> Option<R> {
        self.market.as_mut().map(f)
    }
}

impl WebFeeds {
    /// One frame of the Party Broadcast. `active` is the
    /// switch on and the player in an outpost (`Update`, 335); `snapshot` the
    /// outpost's listings and party players, `None` while the map loads. A
    /// snapshot unlike the last one is GWToolbox's `OnUIMessage` (map loaded, a
    /// listing created / updated / removed / renumbered, a party size): the
    /// send waits its 250 ms. Nothing installed: nothing. Returns whether a
    /// socket is open or opening.
    pub fn party_broadcast_frame(&mut self, active: bool, snapshot: Option<Snapshot>) -> bool {
        self.party_broadcast_frame_at(std::time::Instant::now(), active, snapshot)
    }

    /// [`Self::party_broadcast_frame`] at `now`.
    pub fn party_broadcast_frame_at(
        &mut self,
        now: std::time::Instant,
        active: bool,
        snapshot: Option<Snapshot>,
    ) -> bool {
        let Some((driver, last)) = self.party.as_mut() else {
            return false;
        };
        let loaded = snapshot.is_some();
        if loaded && snapshot != *last {
            driver.changed(now);
            *last = snapshot;
        }
        driver.frame(now, active, last.as_ref().filter(|_| loaded));
        driver.connected()
    }

    /// One frame of the server location lookup (asks for
    /// `server_ip` while `prefs` allow it and no country is known, GWToolbox's
    /// `ServerInfoWidget::Update`), then `"city, country"` for `server_ip` once
    /// known. Nothing installed: nothing.
    pub fn server_location_frame(
        &mut self,
        prefs: &GeoPrefs,
        server_ip: Option<&str>,
    ) -> Option<String> {
        let driver = self.server_location.as_mut()?;
        driver.frame(std::time::Instant::now(), prefs, server_ip);
        driver.line(server_ip?)
    }

    /// Tests: a lookup on a loopback client asking `base` in place of the
    /// service installed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_server_location_loopback(&mut self, base: String) {
        let mut driver = ServerLocationDriver::with_client(super::loopback::loopback_client());
        driver.base_override = Some(base);
        self.server_location = Some(driver);
    }
}

/// Tests: accept one request on `listener` and answer `reply`; its head.
#[cfg(any(test, feature = "test-support"))]
pub fn loopback_reply(listener: &std::net::TcpListener, reply: &[u8]) -> Option<String> {
    super::loopback::accept_post_reply(listener, reply).map(|(head, _)| head)
}

impl WebFeeds {
    /// One frame of `LiveSplit` — serve (or stop) by the
    /// prefs, then publish the run events the objective timer's newest run
    /// (`run`) made since the last frame (GWToolbox's `reset` / `start` /
    /// `split`). The watch follows the runs while the server is off, so turning
    /// it on mid-run sends nothing stale. Nothing installed: nothing. Returns
    /// how many events went out.
    pub fn livesplit_frame(&mut self, prefs: LiveSplitPrefs, run: Option<RunView>) -> usize {
        let Some((driver, watch)) = self.livesplit.as_mut() else {
            return 0;
        };
        driver.frame(prefs);
        let mut sent = 0_usize;
        for event in watch.observe(run) {
            if driver.send(event, prefs) > 0 {
                sent = sent.saturating_add(1);
            }
        }
        sent
    }
}

/// What the world knows this frame for the trade feed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TradeFrame {
    /// The trade feed window is shown (none is built yet: always `false`).
    pub window_shown: bool,
    /// The trade channel is shown in chat.
    pub trade_channel_on: bool,
    /// A map is loaded.
    pub map_loaded: bool,
    /// Where the player is.
    pub place: Place,
}

impl WebFeeds {
    /// One frame of the installed driver: the alert patterns (`alerts`, one
    /// per line), `maintain_socket` from its state, then its
    /// outputs. Nothing installed: nothing.
    pub fn trade_frame(
        &mut self,
        prefs: TradePrefs,
        frame: TradeFrame,
        alerts: &str,
    ) -> Vec<TradeOutput> {
        let Some(driver) = self.trade.as_mut() else {
            return Vec::new();
        };
        driver.state.set_alerts(alerts);
        let wanted = driver.state.wants_socket(
            &prefs,
            frame.window_shown,
            frame.trade_channel_on,
            frame.map_loaded,
        );
        driver.frame(prefs, wanted, frame.place)
    }

    /// `/pc <item>`: `search(item, true)` on the installed driver; `false`
    /// without one (offline, mock, shots). The pending search makes the feed
    /// want its socket until the answer comes (`maintain_socket`).
    pub fn price_check(&mut self, item: &str) -> bool {
        let Some(driver) = self.trade.as_mut() else {
            return false;
        };
        driver.state.search(item, true);
        true
    }

    /// The Trade window's search (`search(query, false)`: the results fill the
    /// window, nothing prints); `false` without a driver.
    pub fn window_search(&mut self, query: &str) -> bool {
        let Some(driver) = self.trade.as_mut() else {
            return false;
        };
        driver.state.search(query, false);
        true
    }

    /// The feed's messages, newest first, for the Trade window, when they
    /// differ from `shown` (compared in place, copied only on a change); empty
    /// without a driver.
    pub fn trade_messages_changed(
        &self,
        shown: &[eden_client::web_feeds::FeedMessage],
    ) -> Option<Vec<eden_client::web_feeds::FeedMessage>> {
        let Some(driver) = self.trade.as_ref() else {
            return (!shown.is_empty()).then(Vec::new);
        };
        let messages = &driver.state.messages;
        let same = messages.len() == shown.len() && messages.iter().zip(shown).all(|(a, b)| a == b);
        (!same).then(|| messages.iter().cloned().collect())
    }
}
