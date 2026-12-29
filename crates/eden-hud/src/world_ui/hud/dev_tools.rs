//! GWToolbox's dev-tool windows on the world UI, each opened
//! and closed by its Options switch (hidden by default), its close box
//! turning the switch off: one module each (the Packet Logger, the String
//! Decoder, the Performance, Skill List, Door Monitor and game
//! Preferences windows, the frame profiler); this host holds their state.

use std::path::PathBuf;

use eden_ui::game::{Notify, Tree};

// GWToolbox's Packet Logger window.
pub mod packet_logger;
// GWToolbox's String Decoder window.
pub mod string_decoder;
// GWToolbox's Performance window.
mod performance;
// GWToolbox's Skill List window.
mod skill_list;
// GWToolbox's Door Monitor window.
mod door_monitor;
// GWToolbox's game Preferences window.
mod game_prefs;
// The in-game frame profiler window.
mod profiler;
pub use packet_logger::SHOT_PAGE as PACKET_LOGGER_SHOT_PAGE;
pub use profiler::SHOT_PAGE as PROFILER_SHOT_PAGE;
pub use string_decoder::{
    SHOT_PAGE as STRING_DECODER_SHOT_PAGE, TALL_SHOT_PAGE as STRING_DECODER_TALL_SHOT_PAGE,
};

/// The dev-tool windows' state between frames.
#[derive(Debug)]
pub struct DevToolsHost {
    /// The Packet Logger window.
    packet_logger: packet_logger::PacketLoggerHost,
    /// The String Decoder window.
    string_decoder: string_decoder::StringDecoderHost,
    /// The Performance window.
    perf: performance::PerfHost,
    /// The Skill List window.
    skills: skill_list::SkillListHost,
    /// The Door Monitor window.
    doors: door_monitor::DoorHost,
    /// The game Preferences window.
    game_prefs: game_prefs::GamePrefsHost,
}

impl Default for DevToolsHost {
    fn default() -> Self {
        Self::with_store(eden_feeds::chat_feed::prefs::store())
    }
}

impl DevToolsHost {
    /// The host, the Packet Logger's ignore list read from `store`.
    pub fn with_store(store: Option<PathBuf>) -> Self {
        Self {
            packet_logger: packet_logger::PacketLoggerHost::with_store(store),
            string_decoder: string_decoder::StringDecoderHost::default(),
            perf: performance::PerfHost::default(),
            skills: skill_list::SkillListHost::default(),
            doors: door_monitor::DoorHost::default(),
            game_prefs: game_prefs::GamePrefsHost::default(),
        }
    }

    /// The Skill List's hovered row tip.
    pub fn skill_list_tip(&self) -> Option<skill_list::SkillListTip> {
        self.skills.hovered_tip()
    }

    /// A shot page's windows at their size (a resize), as their live frame
    /// lays them.
    pub fn relayout(&self, tree: &mut Tree) {
        self.packet_logger.relayout(tree);
        self.string_decoder.relayout(tree);
    }

    /// Its shot page (synthetic frames).
    pub fn open_profiler_shot(&mut self) {
        self.perf.open_shot();
    }

    /// Its shot page closed.
    pub fn close_profiler_shot(&mut self, tree: &mut Tree) {
        self.perf.close_shot(tree);
    }

    /// A notify on a dev-tool window; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if self.string_decoder.on_notify(tree, notify) {
            return true;
        }
        if let Some(a) = self.perf.window().and_then(|w| w.on_notify(tree, notify)) {
            self.perf.actions.extend(a);
            return true;
        }
        if let Some(a) = self.skills.window().and_then(|w| w.on_notify(tree, notify)) {
            self.skills.actions.extend(a);
            return true;
        }
        if let Some(door) = self.doors.window().and_then(|w| w.on_notify(notify)) {
            self.doors.clicks.push(door);
            return true;
        }
        if self
            .game_prefs
            .window()
            .is_some_and(|w| w.on_notify(notify))
        {
            self.game_prefs.refresh = true;
            return true;
        }
        self.packet_logger.on_notify(tree, notify)
    }
}
