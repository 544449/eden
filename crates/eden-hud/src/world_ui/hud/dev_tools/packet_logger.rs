//! GWToolbox's Packet Logger on the world UI (`Windows/PacketLoggerWindow.cpp`),
//! opened and closed by its Options switch (hidden by default), its close box
//! turning the switch off: the live journal's game-link entries
//! (`eden_base::packet_tap`) through `eden_client::qol::packet_logger`, named and
//! numbered by `eden_link::opcode_names`, drawn by
//! `eden_ui::game::packet_logger_window`. The four in-window switches are the
//! session's (GWToolbox saves none of them); the ignore list is saved as
//! GWToolbox's bit string under [`IGNORED_KEY`] in the prefs store. The lines
//! live in the window only.
//!
//! "Log NPC Dialogs" (`OnMessagePacket`): while on, the coded string of an
//! NPC's dialog body (`128`) and option (`126`), a speech bubble (`165`),
//! a dialogue line (`158`), a goal's text (`187`, `189`), the zone's text
//! (`431`, GWToolbox's `DoACompleteZone`) and an agent's chat line (`95`,
//! its accumulated text) is queued, decoded in the current language
//! (`AsyncDecodeStr`, the string service), and the first decoded one is
//! logged each frame (`Update`). A string that decodes to nothing or fails is
//! dropped (GWToolbox's waits forever).
//!
//! Source: GWToolbox++ `Windows/PacketLoggerWindow.cpp` (`upstream/dev`).

use eden_feeds::wire_release::release_all;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::packet_logger::{
    Packet, PacketLogger, TimestampSettings, TimestampType, stamp,
};
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_core::journal::{JournalDirection, JournalEntry, JournalLink};
use eden_link::game::{
    ChatSender, InteractMessage, InteractSource, ItemMessage, MiscMessage, MissionMessage,
    NEWEST_KNOWN_BUILD,
};
use eden_link::opcode_names;
use eden_ui::game::packet_logger_window::{
    List, LoggerState, PacketLoggerAction, PacketLoggerWindow, Words,
};
use eden_ui::game::{Notify, Tree};

use crate::world_ui::WorldUi;

/// The ignore list's key in the prefs store (GWToolbox's `ignored_packets`).
const IGNORED_KEY: &str = "EdenPacketLoggerIgnored";
/// The fewest seconds between two saves of the ignore list.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// `FILETIME` ticks per millisecond.
const TICKS_PER_MS: u64 = 10_000;
/// Milliseconds per day.
const MS_PER_DAY: u64 = 86_400_000;

/// The most dialog strings in the string service at once; the oldest goes.
const DECODING_MAX: usize = 256;

/// The page that shows the window with two invented dialog lines.
pub const SHOT_PAGE: &str = "dev_packet_logger";

/// One dialog string in the string service (`ForTranslation`).
#[derive(Debug)]
struct Decoding {
    handle: WireHandle,
    language: Language,
    units: Vec<u16>,
    /// The decoded text once landed (`None`: waiting).
    text: Option<String>,
}

/// The Packet Logger's state between frames.
#[derive(Debug)]
pub struct PacketLoggerHost {
    logger: PacketLogger,
    /// "Log NPC Dialogs": strings queued since the last frame.
    dialogs: VecDeque<Vec<u16>>,
    /// And those in the string service (`pending_translation`).
    decoding: Vec<Decoding>,
    /// The shot page shows the window whatever its switch.
    shot: bool,
    window: Option<PacketLoggerWindow>,
    /// The prefs store (none in a test build).
    store: Option<PathBuf>,
    /// The ignore list changed since it was saved.
    unsaved: bool,
    saved_at: Option<Instant>,
    /// The Filter box's text and a count of its changes
    /// (part of the lines' generation), and a Copy to serve.
    filter: String,
    filter_changes: u32,
    copy: bool,
}

impl PacketLoggerHost {
    /// The host, its ignore list read from `store`.
    pub fn with_store(store: Option<PathBuf>) -> Self {
        let mut logger = PacketLogger::default();
        if let Some(text) = store
            .as_deref()
            .and_then(eden_feeds::chat_feed::prefs::read_text)
        {
            for line in text.lines().map(str::trim) {
                if let Some((IGNORED_KEY, value)) = line.split_once(' ') {
                    logger.set_ignored_bits(value);
                }
            }
        }
        Self {
            logger,
            dialogs: VecDeque::new(),
            decoding: Vec::new(),
            shot: false,
            window: None,
            store,
            unsaved: false,
            saved_at: None,
            filter: String::new(),
            filter_changes: 0,
            copy: false,
        }
    }

    /// The window at its size, as [`WorldUi::packet_logger_frame`] lays it
    /// each frame (a shot page has no such frame).
    pub fn relayout(&self, tree: &mut Tree) {
        if let Some(w) = self.window.as_ref() {
            w.relayout(tree);
        }
    }

    /// A notify on the Packet Logger; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some(action) = self.window.as_mut().and_then(|w| w.on_notify(tree, notify)) else {
            return false;
        };
        let Some(action) = action else {
            return true;
        };
        let count = handler_count();
        let blocks = eden_base::packet_tap::block_list();
        let canonical = |h: u16| opcode_names::stoc_canonical(live_build(), h);
        match action {
            PacketLoggerAction::Switch { index: 0, on } => self.logger.enabled = on,
            PacketLoggerAction::Switch { index: 1, on } => self.logger.content = on,
            PacketLoggerAction::Switch { index: 2, on } => self.logger.auto_ignore = on,
            // 3, "Log NPC Dialogs".
            PacketLoggerAction::Switch { on, .. } => self.logger.npc_dialogs = on,
            PacketLoggerAction::Toggle {
                list: List::Ignored,
                header,
                on,
            } => {
                self.logger.set_ignored(header, on);
                self.unsaved = true;
            }
            PacketLoggerAction::Toggle {
                list: List::Blocked,
                header,
                on,
            } => {
                if let Some(c) = canonical(header) {
                    blocks.set_stoc(c, on);
                }
            }
            PacketLoggerAction::Toggle {
                list: List::BlockedOut,
                header,
                on,
            } => blocks.set_ctos(header, on),
            PacketLoggerAction::All(List::Ignored, on) => {
                self.logger.set_all(count, on);
                self.unsaved = true;
            }
            PacketLoggerAction::All(List::Blocked, on) => {
                for c in (0..count).filter_map(canonical) {
                    blocks.set_stoc(c, on);
                }
            }
            PacketLoggerAction::All(List::BlockedOut, on) => {
                for h in 0..opcode_names::ctos_count() {
                    blocks.set_ctos(h, on);
                }
            }
            PacketLoggerAction::Pause(on) => self.logger.paused = on,
            PacketLoggerAction::Clear => self.logger.clear(),
            PacketLoggerAction::Copy => self.copy = true,
        }
        true
    }

    /// Writes the ignore list into the prefs store, at most every
    /// [`SAVE_EVERY`] unless `now_anyway`.
    fn save(&mut self, now_anyway: bool) {
        if !self.unsaved {
            return;
        }
        let due = self.saved_at.is_none_or(|t| t.elapsed() >= SAVE_EVERY);
        if !(due || now_anyway) {
            return;
        }
        if let Some(path) = self.store.as_deref() {
            eden_feeds::chat_feed::prefs::write_key(path, IGNORED_KEY, &self.logger.ignored_bits());
        }
        self.unsaved = false;
        self.saved_at = Some(Instant::now());
    }
}

/// The live link's build id (the newest known build's while there is none).
fn live_build() -> u32 {
    eden_base::packet_tap::build_id().unwrap_or(NEWEST_KNOWN_BUILD)
}

/// The live link's `StoC` opcode count.
fn handler_count() -> u16 {
    opcode_names::stoc_count(live_build()).unwrap_or(0)
}

/// Whether a list's box is on: the ignore list, or the block list by the
/// header's canonical opcode (`eden_link::block_list`).
fn list_on(logger: &PacketLogger, list: List, h: u16) -> bool {
    let blocks = eden_base::packet_tap::block_list();
    match list {
        List::Ignored => logger.is_ignored(h),
        List::Blocked => {
            opcode_names::stoc_canonical(live_build(), h).is_some_and(|c| blocks.stoc(c))
        }
        List::BlockedOut => blocks.ctos(h),
    }
}

/// An entry's header (the `StoC` wire number) and name.
fn header_of(build: Option<u32>, entry: &JournalEntry) -> (u16, Option<&'static str>) {
    match entry.direction {
        JournalDirection::In => build
            .and_then(|b| opcode_names::stoc(b, entry.opcode))
            .map_or((entry.opcode, None), |(wire, name)| (wire, Some(name))),
        JournalDirection::Out => (entry.opcode, opcode_names::ctos(entry.opcode)),
    }
}

impl WorldUi {
    /// Each frame: the journal's entries since the last frame into the
    /// logger, then the window open (by its switch) with its lines, or
    /// closed. `instance_ms`: `GetInstanceTime()` now (`None` offline).
    pub fn packet_logger_frame(&mut self, tree: &mut Tree, instance_ms: Option<u32>) {
        let get = |p: EdenPref| self.options.prefs().get(PrefId::Eden(p));
        let settings = TimestampSettings {
            kind: TimestampType::from_pref(get(EdenPref::PacketLoggerTimestamp)),
            hours: get(EdenPref::PacketLoggerShowHours) != 0,
            minutes: get(EdenPref::PacketLoggerShowMinutes) != 0,
            seconds: get(EdenPref::PacketLoggerShowSeconds) != 0,
            millis: get(EdenPref::PacketLoggerShowMillis) != 0,
        };
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        let host = &mut self.hud.dev_tools.packet_logger;
        let shown = get(EdenPref::PacketLoggerWindow) != 0 || host.shot;
        eden_base::packet_tap::arm(host.logger.enabled);
        host.log_entries(settings, instance_ms);
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
                host.save(true);
            }
            return;
        }
        let logger = &host.logger;
        let on = |list: List, h: u16| list_on(logger, list, h);
        let state = LoggerState {
            switches: [
                logger.enabled,
                logger.content,
                logger.auto_ignore,
                logger.npc_dialogs,
            ],
            paused: logger.paused,
            counts: [handler_count(), handler_count(), opcode_names::ctos_count()],
            on: &on,
        };
        if host.window.is_none() {
            let title = resolve(EdenText::OptionsPacketLoggerWindow, None, language);
            // GWToolbox's own words (English, as its window); "Blocked CtoS",
            // Filter, Pause, Clear and Copy are Eden's.
            let words = Words {
                title: &title,
                checks: [
                    "Enable Packet Logging",
                    "Log Packet Content",
                    "Auto ignore incoming packets",
                    "Log NPC Dialogs",
                ],
                lists: ["Ignored Packets", "Blocked Packets", "Blocked CtoS"],
                buttons: ["Select All", "Deselect All"],
                log: ["Filter", "Pause", "Clear", "Copy"],
            };
            host.window = Some(PacketLoggerWindow::open(tree, words, &state));
        }
        let closed = host.window.as_ref().is_some_and(|w| {
            let filter = w.filter(tree);
            if filter != host.filter {
                host.filter = filter;
                host.filter_changes = host.filter_changes.wrapping_add(1);
            }
            let generation = logger
                .generation()
                .wrapping_add(host.filter_changes.wrapping_mul(0x9e37_79b9));
            w.set_lines(
                tree,
                logger.shown(&host.filter).map(|l| (l.text.as_str(), l.out)),
                generation,
            );
            w.relayout(tree);
            w.sync(tree, &state);
            w.take_closed(tree)
        });
        // Copy, the shown lines to the OS clipboard.
        if std::mem::take(&mut host.copy) {
            let text: Vec<&str> = host
                .logger
                .shown(&host.filter)
                .map(|l| l.text.as_str())
                .collect();
            eden_platform::Clipboard::write(
                &mut eden_platform::SystemClipboard::new(),
                text.join("\n"),
            );
        }
        host.save(closed);
        if closed {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::PacketLoggerWindow), 0);
        }
    }
}

impl PacketLoggerHost {
    /// [`WorldUi::packet_logger_frame`]'s journal half: the game-link entries
    /// since the last frame into the logger, each stamped by `settings`.
    fn log_entries(&mut self, settings: TimestampSettings, instance_ms: Option<u32>) {
        let entries = eden_base::packet_tap::drain();
        if entries.is_empty() {
            return;
        }
        let build = eden_base::packet_tap::build_id();
        let count = handler_count();
        let now = eden_client::player_stats::filetime_now();
        let offset = eden_platform::utc_offset_seconds(now).unwrap_or(0);
        let auto = self.logger.auto_ignore;
        for (at, entry) in &entries {
            if entry.link != JournalLink::Game {
                continue;
            }
            let ms = match settings.kind {
                TimestampType::Local => {
                    eden_client::qol::clock::local_filetime(*at, offset).div_euclid(TICKS_PER_MS)
                        % MS_PER_DAY
                }
                // `GetInstanceTime()` when the message passed: now's,
                // less the message's age.
                _ => u64::from(instance_ms.unwrap_or(0))
                    .saturating_sub(now.saturating_sub(*at).div_euclid(TICKS_PER_MS)),
            };
            let (header, name) = header_of(build, entry);
            let prefix = stamp(settings, ms);
            let was = self.logger.is_ignored(header);
            self.logger.log(
                Packet {
                    entry,
                    header,
                    name,
                    stamp: &prefix,
                },
                count,
            );
            self.unsaved |= auto && was != self.logger.is_ignored(header);
        }
    }

    /// `AddMessageLog`: `units` queued while "Log NPC Dialogs" is on.
    fn queue_dialog(&mut self, units: &[u16]) {
        if self.logger.npc_dialogs && !units.is_empty() {
            self.dialogs.push_back(units.to_vec());
        }
    }

    /// `Update`: a string that decoded to nothing goes; the first decoded
    /// one is logged. The handles done with, to release.
    fn log_decoded(&mut self) -> Vec<WireHandle> {
        let mut done = Vec::new();
        self.decoding.retain(|d| {
            let empty = d.text.as_deref() == Some("");
            if empty {
                done.push(d.handle);
            }
            !empty
        });
        if let Some(i) = self.decoding.iter().position(|d| d.text.is_some()) {
            let d = self.decoding.remove(i);
            self.logger
                .log_dialog(&d.units, d.text.as_deref().unwrap_or_default());
            done.push(d.handle);
        }
        done
    }
}

/// `OnMessagePacket`'s string for `m` (its `string_offset`), if it logs one.
fn dialog_units(m: &ItemMessage) -> Option<&[u16]> {
    match m {
        ItemMessage::Interact(
            InteractMessage::Data {
                source: InteractSource::Npc,
                text,
                ..
            }
            | InteractMessage::Button {
                source: InteractSource::Npc,
                text,
                ..
            },
        )
        | ItemMessage::Monolog { text, .. }
        | ItemMessage::Dialogue { line: text, .. }
        | ItemMessage::Mission(
            MissionMessage::GoalAdd { text, .. } | MissionMessage::GoalUpdate { text, .. },
        )
        | ItemMessage::MissionText(MiscMessage::MissionTextData { text }) => Some(&text.0),
        _ => None,
    }
}

impl WorldUi {
    /// "Log NPC Dialogs" over the link's item messages.
    pub fn packet_logger_item(&mut self, m: &ItemMessage) {
        if let Some(units) = dialog_units(m) {
            self.hud.dev_tools.packet_logger.queue_dialog(units);
        }
    }

    /// "Log NPC Dialogs" over the chat: an agent's line (`95`).
    pub fn packet_logger_chat(&mut self, messages: &[eden_feeds::chat_feed::ChatFeedItem]) {
        let host = &mut self.hud.dev_tools.packet_logger;
        for m in messages {
            if let eden_feeds::chat_feed::ChatFeedItem::Message(m) = m
                && matches!(m.sender, ChatSender::Agent { .. })
            {
                host.queue_dialog(&m.text.0);
            }
        }
    }

    /// Each frame: the queued dialog strings into the string service in its
    /// language (`AsyncDecodeStr`), the landed ones read, one logged.
    pub fn packet_logger_dialogs(&mut self, service: &mut StringService) {
        let host = &mut self.hud.dev_tools.packet_logger;
        let language = service.language();
        for units in std::mem::take(&mut host.dialogs) {
            let handle =
                service.submit_wire(eden_client::qol::string_decoder::wire_of(units.clone()));
            if !service.request_in(StringKey::Wire(handle), language) {
                service.release(handle);
                continue;
            }
            if host.decoding.len() >= DECODING_MAX {
                let old = host.decoding.remove(0);
                service.release(old.handle);
            }
            host.decoding.push(Decoding {
                handle,
                language,
                units,
                text: None,
            });
        }
        if host.decoding.is_empty() {
            return;
        }
        let waiting = |l: Language, k: StringKey| {
            host.decoding
                .iter()
                .any(|d| d.text.is_none() && d.language == l && StringKey::Wire(d.handle) == k)
        };
        let landed = service.poll_in(waiting);
        for (l, landed) in landed {
            if let Some(d) = host
                .decoding
                .iter_mut()
                .find(|d| d.language == l && StringKey::Wire(d.handle) == landed.key)
            {
                d.text = Some(
                    landed
                        .result
                        .as_ref()
                        .map_or_default(|t| eden_ui::game::strings::plain_text(t)),
                );
            }
        }
        release_all(service, host.log_decoded());
    }

    /// Its shot page: the window with "Log NPC Dialogs" on and one
    /// invented string logged.
    pub fn open_packet_logger_shot(&mut self, tree: &mut Tree) {
        let host = &mut self.hud.dev_tools.packet_logger;
        host.shot = true;
        host.logger.npc_dialogs = true;
        let text = "Welcome, traveller.";
        let mut units = vec![0x108, 0x107];
        units.extend(text.encode_utf16());
        units.push(0x1);
        host.logger.log_dialog(&units, text);
        self.packet_logger_frame(tree, None);
    }

    /// Its shot page closed.
    pub fn close_packet_logger_shot(&mut self, tree: &mut Tree) {
        let host = &mut self.hud.dev_tools.packet_logger;
        if !std::mem::take(&mut host.shot) {
            return;
        }
        host.logger.npc_dialogs = false;
        host.logger.clear();
        self.packet_logger_frame(tree, None);
    }
}

#[cfg(test)]
mod tests;
