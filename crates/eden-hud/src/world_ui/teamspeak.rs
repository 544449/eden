//! GWToolbox's Teamspeak 3 and 5 modules (`Modules/TeamspeakModule.cpp`,
//! `Modules/Teamspeak5Module.cpp`) in the world: their Options rows,
//! `/ts`, `/ts3`, `/ts5`, and the drivers (`web_feeds::teamspeak`,
//! `web_feeds::teamspeak5`). **Sends**: with "Enable Teamspeak 3
//! integration" / "Enable Teamspeak 5 integration" (both off), a socket to
//! this machine's Teamspeak; the commands send three party chat lines and
//! post the server to Teamspeak's invite service.
//!
//! - `LoadSettings` connects once at start when on (TS3 459, TS5 489); the
//!   switch turned on connects as the player's (`Connect(true)`), off
//!   disconnects.
//! - Teamspeak 3: while the Options are open the server is read every 5 s
//!   (`check_interval`, 475-477, 489).
//! - Teamspeak 5: each websocket message updates its servers
//!   (`OnWebsocketMessage`); a new API key is saved (in [`TS5_KEY_FILE`] in
//!   the profile, not GWToolbox's settings file).
//! - The rows under a switch show only while it is on.
//! - `/ts` is both modules' (each registers it); it goes to Teamspeak 5 while
//!   that is on, else to Teamspeak 3.
//!
//! Eden-original glue; the rules are the modules'.

use std::time::{Duration, Instant};

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::lists::ListId;
use eden_client::ui_strings::{Language, StringKey};
use eden_client::web_feeds::teamspeak::{CHECK_INTERVAL_MS, Server, chat_lines};
use eden_client::web_feeds::teamspeak5::Ts5;
use eden_ui::game::Tree;
use eden_ui::game::options::pages::{Action, Row, Status, Ts3Line};

use super::{WorldRequest, WorldUi};
use eden_session::web_feeds::teamspeak::TsEvent;

use eden_session::web_feeds::teamspeak::TsStatus;
use eden_session::web_feeds::teamspeak5::Ts5Event;

/// `TextDisabled`'s colour.
const DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// Teamspeak 5's saved API key (`gwtoolbox_teamspeak5_api_key`).
pub(super) const TS5_KEY_FILE: &str = "teamspeak5_api_key.txt";

/// The modules' state in the world.
#[derive(Debug, Default)]
pub(crate) struct Ts3Host {
    /// The TS3 switch last frame (`None` before the first).
    was_on: Option<bool>,
    /// The TS3 status button was pressed.
    pressed: bool,
    /// TS3's `current_server`.
    server: Option<Server>,
    /// The last read while the Options are open.
    last_check: Option<Instant>,
    /// The TS5 switch last frame.
    ts5_was_on: Option<bool>,
    /// The TS5 status button was pressed.
    ts5_pressed: bool,
    /// TS5's servers.
    ts5: Ts5,
}

/// What differs between the two modules' rows.
struct Rows {
    action: Action,
    status: fn(Ts3Line) -> Status,
    under: fn(&Row) -> bool,
    note: EdenText,
}

const TS3_ROWS: Rows = Rows {
    action: Action::Teamspeak3Status,
    status: Status::Teamspeak3,
    under: |r| {
        matches!(
            r,
            Row::Button {
                action: Action::Teamspeak3Status,
                ..
            } | Row::List {
                list: ListId::Teamspeak3ApiKey,
                ..
            }
        )
    },
    note: EdenText::OptionsTeamspeak3Note,
};

const TS5_ROWS: Rows = Rows {
    action: Action::Teamspeak5Status,
    status: Status::Teamspeak5,
    under: |r| {
        matches!(
            r,
            Row::Button {
                action: Action::Teamspeak5Status,
                ..
            }
        )
    },
    note: EdenText::OptionsTeamspeak5Note,
};

/// The profile's saved Teamspeak 5 key; `None` in a test build.
fn ts5_key_path() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(TS5_KEY_FILE)
    }
}

impl WorldUi {
    /// The Options' status buttons.
    pub(super) fn ts_pressed(&mut self, action: Action) {
        match action {
            Action::Teamspeak3Status => self.ts3.pressed = true,
            Action::Teamspeak5Status => self.ts3.ts5_pressed = true,
            _ => {}
        }
    }

    /// `/ts3`, `/ts5`, `/ts`.
    pub(super) fn cmd_teamspeak(&mut self, which: Option<u8>) {
        let ts5_on = self.options.pref(PrefId::Eden(EdenPref::Teamspeak5Enabled)) != 0;
        if which == Some(5) || (which.is_none() && ts5_on) {
            self.cmd_teamspeak5();
        } else if let Some(d) = self.web_feeds.teamspeak() {
            d.command();
        }
    }

    /// `Teamspeak5Module`'s `OnTeamspeakCommand` (226-253).
    fn cmd_teamspeak5(&mut self) {
        let connected = self
            .web_feeds
            .teamspeak5()
            .is_some_and(|d| d.status() == TsStatus::Connected);
        if !connected {
            self.ts_line(EdenText::Ts5NotConnected, None);
            return;
        }
        let Some(server) = self
            .ts3
            .ts5
            .current()
            .filter(|s| !s.host.is_empty())
            .cloned()
        else {
            self.ts_line(EdenText::Ts5NoServer, None);
            return;
        };
        for line in chat_lines(&server) {
            self.ts_event(TsEvent::Party(line));
        }
        if let Some(d) = self.web_feeds.teamspeak5() {
            d.invite(server);
        }
    }

    /// Each frame: both modules.
    pub(super) fn ts_frame(&mut self, tree: &mut Tree) {
        self.ts3_frame(tree);
        self.ts5_frame(tree);
    }

    /// Teamspeak 3: the switch, the key, the jobs' events, the rows.
    fn ts3_frame(&mut self, tree: &mut Tree) {
        let on = self.options.pref(PrefId::Eden(EdenPref::Teamspeak3Enabled)) != 0;
        let key = self
            .options
            .lists()
            .get(ListId::Teamspeak3ApiKey)
            .first()
            .and_then(|r| r.first())
            .cloned()
            .unwrap_or_default();
        let was_on = self.ts3.was_on.replace(on);
        let pressed = std::mem::take(&mut self.ts3.pressed);
        let now = Instant::now();
        let check = self.options.is_open()
            && self
                .ts3
                .last_check
                .is_none_or(|t| now.duration_since(t) > Duration::from_millis(CHECK_INTERVAL_MS));
        let Some(d) = self.web_feeds.teamspeak() else {
            return;
        };
        d.set_enabled(on);
        d.set_key(key.trim());
        let mut events = Vec::new();
        match (was_on, on) {
            (None, true) => d.connect(false),
            (Some(false), true) => d.connect(true),
            (Some(true), false) => events.push(TsEvent::Server(None)),
            _ => {}
        }
        if pressed && on {
            if d.status() == TsStatus::Connected {
                events.extend(d.disconnect());
            } else {
                d.connect(true);
            }
        }
        if on && check {
            d.refresh();
        }
        events.extend(d.frame());
        let status = d.status();
        if check {
            self.ts3.last_check = Some(now);
        }
        for e in events {
            self.ts_event(e);
        }
        let server = self.ts3.server.clone();
        self.ts_rows(tree, &TS3_ROWS, (on, status), server.as_ref());
    }

    /// Teamspeak 5: the switch, the socket's events, the rows.
    fn ts5_frame(&mut self, tree: &mut Tree) {
        let on = self.options.pref(PrefId::Eden(EdenPref::Teamspeak5Enabled)) != 0;
        let was_on = self.ts3.ts5_was_on.replace(on);
        let pressed = std::mem::take(&mut self.ts3.ts5_pressed);
        let connect = match (was_on, on) {
            (None, true) => Some(false),
            (Some(false), true) => Some(true),
            _ => None,
        };
        let wants_key = connect.is_some() || pressed;
        let key = if wants_key {
            ts5_key_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map_or_default(|k| k.trim().to_owned())
        } else {
            String::new()
        };
        let Some(d) = self.web_feeds.teamspeak5() else {
            return;
        };
        d.set_enabled(on);
        if let Some(user) = connect {
            d.connect(user, &key);
        }
        if pressed && on {
            if d.status() == TsStatus::Connected {
                d.disconnect();
            } else {
                d.connect(true, &key);
            }
        }
        let events = d.frame();
        let status = d.status();
        for e in events {
            match e {
                Ts5Event::Ts(e) => self.ts_event(e),
                Ts5Event::Message(m) => {
                    if let Some(key) = self.ts3.ts5.apply(&m)
                        && let Some(path) = ts5_key_path()
                    {
                        let _ = std::fs::write(path, key);
                    }
                }
                Ts5Event::Open | Ts5Event::Closed => {}
            }
        }
        let server = self.ts3.ts5.current().cloned();
        self.ts_rows(tree, &TS5_ROWS, (on, status), server.as_ref());
    }

    fn ts_event(&mut self, event: TsEvent) {
        match event {
            TsEvent::Line(text) => self.ts_line(text, None),
            TsEvent::InviteFailed(n) => self.ts_line(EdenText::Ts3InviteFailed, Some(n)),
            TsEvent::Party(line) => {
                let units: Vec<u16> = line.encode_utf16().collect();
                if let Some((agent, text)) = super::item_ping::party_send(&units) {
                    tracing::info!("/ts: party chat line (CtoS 100) sent");
                    self.requests.push(WorldRequest::Chat { agent, text });
                }
            }
            TsEvent::Server(server) => self.ts3.server = server,
        }
    }

    /// `Log::Flash` / `Log::Error`: a local line.
    fn ts_line(&mut self, text: EdenText, num: Option<u8>) {
        let line = resolve(text, num.map(u32::from), self.chat_language());
        self.cmd_text(&line);
    }

    /// A module's rows under its switch, its button's label and its lines.
    fn ts_rows(
        &mut self,
        tree: &mut Tree,
        rows: &Rows,
        (on, status): (bool, TsStatus),
        server: Option<&Server>,
    ) {
        self.options.set_rows_shown(tree, rows.under, on);
        let label = match status {
            TsStatus::Connected => EdenText::Ts3ConnectedButton,
            TsStatus::Connecting => EdenText::Ts3Connecting,
            TsStatus::Disconnected => EdenText::Ts3Disconnected,
        };
        let eden = |text| StringKey::Eden { text, num: None };
        self.options
            .set_action_label(tree, rows.action, eden(label));
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        let t = |text| resolve(text, None, language);
        // `IsConnected()`: the server's three lines.
        let connected = on && status == TsStatus::Connected;
        let (name, host, users) = match (connected, server) {
            (false, _) => (None, None, None),
            (true, None) => (
                Some(format!(
                    "{} {}",
                    t(EdenText::OptionsTeamspeak3Server),
                    t(EdenText::Ts3NotConnectedServer)
                )),
                None,
                None,
            ),
            (true, Some(s)) => (
                Some(format!(
                    "{} {}",
                    t(EdenText::OptionsTeamspeak3Server),
                    s.name
                )),
                Some(format!(
                    "{} {}:{}",
                    t(EdenText::OptionsTeamspeak3Host),
                    s.host,
                    s.port
                )),
                Some(format!(
                    "{} {}",
                    t(EdenText::OptionsTeamspeak3Users),
                    s.users
                )),
            ),
        };
        let note = on.then(|| t(rows.note));
        for (line, text, colour) in [
            (Ts3Line::Server, name, None),
            (Ts3Line::Host, host, None),
            (Ts3Line::Users, users, None),
            (Ts3Line::Note, note, Some(DISABLED)),
        ] {
            self.options.set_status_text(
                tree,
                (rows.status)(line),
                text.as_deref().map(|t| (t, colour)),
            );
        }
    }
}
