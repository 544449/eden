//! The Info window's sections Resign Log, Account Features, the three message
//! logs, Props within range of target, Loaded Textures by game File and Frame
//! Finder (`InfoWindow.cpp` `Draw` 1296–1298, `DrawDebugInfo` 770–1037,
//! `DrawResignlog` 489–509).
//!
//! | here | GWToolbox |
//! |---|---|
//! | Resign Log | `DrawResignlog`: `PrintResignStatus` per party player, "`i`. name - status" |
//! | Account Features | `account_unlocked_counts`: id, value 1, value 2 (Eden's feature manager rows, `StoC 15`) |
//! | UI / Event Message Log, Async Str Log | `record_*` while open, "Reset"; the rings are `eden_client::qol::message_log`'s |
//! | Props within range of target | `GetMapProps` within the area radius (312, the client's; GWToolbox/GWCA 322) of the target: model file id, distance, location |
//! | Loaded Textures by game File | `textures_created_by_file_id`: file id and hash |
//! | Frame Finder | `GetFrameByLabel(label)` then `GetChildFrame` per offset: frame id, child offset id |
//!
//! **OURS:** the logs show their newest [`LOG_ROWS`] entries (`#seq`
//! first); a UI message is an Eden notify, an event an Eden game-link item
//! message (their `Debug` text); an async string is a client string id
//! landing (a wire text, a name or chat line, is never recorded); the
//! textures are the UI images Eden has loaded by file id (not the world's),
//! listed, not drawn. **Not built:** the resign "Send" buttons, the prop
//! location buttons (compass ping), the textures' DDS export, the frame
//! highlight, "Fps limit", "Open Text Dev Window", "Open GM Start Menu?",
//! "`DownloadStringFiles`". **Not reachable:** "Game Master Mode" (GWToolbox
//! sets the client's `CharContext::player_flags` bit `0x8` in game memory;
//! Eden has no such flag and nothing on the wire carries it).
//!
//! Source: GWToolbox++ `InfoWindow.cpp`,
//! `ResignLogModule.cpp` (`upstream/dev`, MIT).

use std::collections::BTreeSet;

use eden_client::qol::message_log::Source;
use eden_client::qol::resign::Status;
use eden_ui::game::{Resources, Tree};

use super::{Items, file_hash, units_text};

/// The newest entries a log section shows (**OURS**).
pub(super) const LOG_ROWS: usize = 32;
/// The most textures listed (**OURS**).
const TEXTURE_ROWS: usize = 64;

/// `GetStatusStr`.
const fn status_text(status: Status, explorable: bool) -> &'static str {
    match status {
        Status::Unknown => "Unknown",
        Status::NotInParty => "Not in Party",
        Status::Connected if explorable => "Connected (not resigned)",
        Status::Connected => "Connected",
        Status::Resigned => "Resigned",
    }
}

impl crate::world_ui::WorldUi {
    /// Resign Log (`show_resignlog`) and Account Features, after Enemy
    /// count.
    pub(super) fn info_window_c_pre(
        &self,
        open: &BTreeSet<&'static str>,
        out: &mut Items,
        show_resign: bool,
        explorable: bool,
    ) {
        if show_resign && out.header(open, "resign", "Resign Log") {
            // Each line with its "Send" (`DrawResignlog` 502).
            for (player, line) in self.resign_lines(explorable) {
                out.button("Send", &line, ("btn:resign_send", player));
            }
        }
        if out.header(open, "features", "Account Features") {
            out.text("ID  Value 1  Value 2");
            for (id, a, b) in self.account_features() {
                out.text(format!("0x{id:x}  {a}  {b}"));
            }
        }
    }

    /// `PrintResignStatus` per party player: the player and
    /// "`i`. name - status".
    fn resign_lines(&self, explorable: bool) -> Vec<(u32, String)> {
        self.party_host
            .client_players()
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let name = self.hud.qol.name(Some(m.player))?;
                let status = status_text(self.hud.qol.resign_status(m.player), explorable);
                let line = format!(
                    "{}. {} - {status}",
                    i.saturating_add(1),
                    String::from_utf16_lossy(name)
                );
                Some((m.player, line))
            })
            .collect()
    }

    /// The resign log's "Send": the player's line to the
    /// team (`GW::Chat::SendChat('#', buf)`), as a typed `#` line.
    pub(super) fn info_resign_send(&mut self, player: u32, explorable: bool) {
        let Some((_, line)) = self
            .resign_lines(explorable)
            .into_iter()
            .find(|(p, _)| *p == player)
        else {
            return;
        };
        let sent = eden_ui::game::chat::SentLine {
            tab: eden_client::chat::ChatTab::All,
            typed: format!("#{line}").encode_utf16().collect(),
            name: Vec::new(),
        };
        if let Some((agent, text)) = eden_feeds::chat_feed::compose_line(&sent, self.selected) {
            self.requests
                .push(eden_feeds::world_request::WorldRequest::Chat { agent, text });
        }
    }

    /// The logs, props, textures and Frame Finder, after Quoted Item.
    /// `actions` are the buttons pressed since the last frame.
    pub(super) fn info_window_c_post(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        open: &BTreeSet<&'static str>,
        out: &mut Items,
        actions: &[(&'static str, u32)],
    ) {
        for (source, key, title, reset) in [
            (Source::Ui, "ui_log", "UI Message Log", "btn:reset_ui"),
            (
                Source::Event,
                "event_log",
                "Event Message Log",
                "btn:reset_event",
            ),
            (
                Source::AsyncStr,
                "str_log",
                "Async Str Log",
                "btn:reset_str",
            ),
        ] {
            let log = &mut self.hud.message_log;
            if actions.iter().any(|&(k, _)| k == reset) {
                log.clear(source);
            }
            let shown = out.header(open, key, title);
            log.set_recording(source, shown);
            if source == Source::AsyncStr {
                res.strings().record_landed(shown);
                for (id, text) in res.strings().take_landed() {
                    log.push(Source::AsyncStr, id, &text);
                }
            }
            if !shown {
                continue;
            }
            out.button("Reset", "", (reset, 0));
            let entries: Vec<_> = log.entries(source).collect();
            let skip = entries.len().saturating_sub(LOG_ROWS);
            for e in entries.into_iter().skip(skip) {
                if source == Source::AsyncStr {
                    out.field(
                        "Encoded",
                        units_text(&eden_client::npc_dialog::string_units(e.code)),
                    );
                    out.field("Decoded", e.detail.clone());
                } else {
                    out.text(format!("#{} {}", e.seq, e.detail));
                }
            }
        }
        if self.party_host.selected().is_some()
            && out.header(open, "props", "Props within range of target")
        {
            out.text("Model File ID  Distance  Location");
            for &(file, d, [x, y]) in &self.hud.info_window.props {
                out.text(format!("{file:08X}  {d:.2}  {x}, {y}"));
            }
        }
        if out.header(open, "textures", "Loaded Textures by File") {
            let ids = res.image_file_ids();
            for id in ids.iter().take(TEXTURE_ROWS) {
                let [a, b] = file_hash(*id);
                out.text(format!(
                    "File ID: 0x{id:08x}  File Hash: 0x{a:04x} 0x{b:04x}"
                ));
            }
            if ids.len() > TEXTURE_ROWS {
                out.text(format!(
                    "... {} more",
                    ids.len().saturating_sub(TEXTURE_ROWS)
                ));
            }
        }
        if out.header(open, "frames", "Frame Finder") {
            const OFFSETS: [&str; 3] = ["Child offset 0", "Child offset 1", "Child offset 2"];
            out.input("Frame label");
            out.input("Child depth");
            let host = &self.hud.info_window;
            let depth = host.typed(tree, "Child depth").unwrap_or(0).min(3);
            let mut offsets = Vec::new();
            for label in OFFSETS.iter().take(usize::try_from(depth).unwrap_or(0)) {
                out.input(label);
                offsets.push(host.typed(tree, label).unwrap_or(0));
            }
            let label = host
                .window
                .as_ref()
                .map_or_default(|w| w.input(tree, "Frame label"));
            let label = label.trim();
            let mut frame = (!label.is_empty())
                .then(|| tree.find_by_hash(eden_ui::game::tree::frame_name_hash(label)))
                .flatten();
            for o in offsets {
                frame = frame.and_then(|f| tree.child(f, o));
            }
            match frame {
                Some(f) => {
                    out.field("Frame ID", f.0.to_string());
                    out.field("Child offset ID", tree.code(f).unwrap_or(0).to_string());
                }
                None if label.is_empty() => out.text("Enter a frame label."),
                None => out.text("No frame for that label + offsets."),
            }
        }
    }

    /// The target's `x, y` while the Info window shows
    /// "Props within range of target" (the map's props are the view's).
    pub fn info_props_from(&self) -> Option<[f32; 2]> {
        let host = &self.hud.info_window;
        if host.window.is_none() || !host.open.contains("props") {
            return None;
        }
        let target = self.party_host.selected()?;
        self.targeting.facts(target).map(|f| f.position)
    }

    /// The props within the area radius (312; GWToolbox/GWCA
    /// use 322) of the target (model file id, distance, `x, y`), from the view.
    pub fn set_info_props(&mut self, props: Vec<(u32, f32, [f32; 2])>) {
        self.hud.info_window.props = props;
    }
}
