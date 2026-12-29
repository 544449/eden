//! GWToolbox's Door Monitor window on the world UI: open and
//! closed by `EdenDoorMonitorWindow` (hidden by default). The doors are
//! watched whether or not the window is open (GWToolbox registers its
//! callbacks at start): the map view hands over each `270 PropAnimation`
//! ([`WorldUi::door_monitor_animation`], beside the Objective Timer's
//! doors) and each map entered ([`WorldUi::door_monitor_map`]); the rules
//! are `eden_client::qol::door_monitor`, the window
//! `eden_ui::game::door_monitor_window`. A row's button replays the next
//! animation on the map's prop, locally ([`WorldUi::take_door_animations`],
//! GWToolbox's `EmulatePacket`): nothing is sent.
//!
//! Source: GWToolbox++ `Windows/DoorMonitorWindow.{h,cpp}`
//! (`upstream/dev`).

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::door_monitor::{self, BUTTON_STAGE, DoorMonitor};
use eden_client::ui_strings::Language;
use eden_ui::game::Tree;
use eden_ui::game::door_monitor_window::{DoorMonitorWindow, DoorRow};

use crate::world_ui::WorldUi;

/// The Door Monitor's state between frames.
#[derive(Debug, Default)]
pub(crate) struct DoorHost {
    monitor: DoorMonitor,
    window: Option<DoorMonitorWindow>,
    /// Buttons clicked since the last frame: the doors.
    pub(super) clicks: Vec<u32>,
    /// Animations to replay on the map's props: `(tag, type)`.
    replay: Vec<(u16, u8)>,
}

impl DoorHost {
    /// The open window, for a notify.
    pub(super) const fn window(&self) -> Option<&DoorMonitorWindow> {
        self.window.as_ref()
    }
}

/// The rows: each door's id, its five times local, and its state.
fn rows(m: &DoorMonitor, offset: i64) -> Vec<DoorRow> {
    let local = |t: Option<u64>| {
        door_monitor::hms(t.map(|t| eden_client::qol::clock::local_filetime(t, offset)))
    };
    m.doors
        .iter()
        .map(|(&object, d)| DoorRow {
            object,
            cells: [
                object.to_string(),
                local(d.first_load),
                local(d.first_open),
                local(d.first_close),
                local(d.last_open),
                local(d.last_close),
            ],
            state: door_monitor::state_label(d),
        })
        .collect()
}

impl WorldUi {
    /// A map was entered: `instance` is the instance type
    /// (`InstanceLoadInfo::is_explorable`).
    pub fn door_monitor_map(&mut self, instance: Option<u32>) {
        let explorable = instance == Some(eden_client::instance::EXPLORABLE);
        self.hud.dev_tools.doors.monitor.enter(explorable);
    }

    /// `270 PropAnimation {tag, type, stage}` (`ManipulateMapObject`).
    pub fn door_monitor_animation(&mut self, tag: u16, kind: u8, stage: u32) {
        let now = eden_client::player_stats::filetime_now();
        self.hud
            .dev_tools
            .doors
            .monitor
            .animation(u32::from(tag), u32::from(kind), stage, now);
    }

    /// The animations the buttons asked for since the last call: `(tag,
    /// type)`, each at [`BUTTON_STAGE`], for the map's props.
    pub fn take_door_animations(&mut self) -> Vec<(u16, u8)> {
        std::mem::take(&mut self.hud.dev_tools.doors.replay)
    }

    /// Each frame: the window open (by its switch) or closed; open, the
    /// clicks answered and the rows set.
    pub fn door_monitor_frame(&mut self, tree: &mut Tree) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::DoorMonitorWindow))
            != 0;
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        let host = &mut self.hud.dev_tools.doors;
        if !shown {
            host.clicks.clear();
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        let w = host.window.get_or_insert_with(|| {
            let title = resolve(EdenText::OptionsDoorMonitorWindow, None, language);
            // GWToolbox's own words (English, as its window).
            DoorMonitorWindow::open(
                tree,
                &title,
                [
                    "Door ID",
                    "First Load",
                    "First Open",
                    "First Close",
                    "Last Open",
                    "Last Close",
                    "Current State",
                ],
            )
        });
        for object in std::mem::take(&mut host.clicks) {
            let Some(kind) = host.monitor.cycle(object) else {
                continue;
            };
            // The emulated packet reaches GWToolbox's own callback too.
            let now = eden_client::player_stats::filetime_now();
            host.monitor.animation(object, kind, BUTTON_STAGE, now);
            if let (Ok(tag), Ok(kind)) = (u16::try_from(object), u8::try_from(kind)) {
                host.replay.push((tag, kind));
            }
        }
        let now = eden_client::player_stats::filetime_now();
        let offset = eden_platform::utc_offset_seconds(now).unwrap_or(0);
        w.set_rows(tree, rows(&host.monitor, offset));
        if w.take_closed(tree) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::DoorMonitorWindow), 0);
        }
    }

    /// Its shot page (`on`): the window on with two invented doors, one
    /// opened and closed again; off, the doors forgotten and the window
    /// closed.
    pub fn door_monitor_shot(&mut self, tree: &mut Tree, on: bool) {
        let monitor = &mut self.hud.dev_tools.doors.monitor;
        monitor.enter(true);
        if on {
            let now = eden_client::player_stats::filetime_now();
            for (object, kind) in [
                (1203, door_monitor::CLOSE),
                (1203, door_monitor::OPEN),
                (1203, door_monitor::CLOSE),
                (1207, door_monitor::OPEN),
            ] {
                let _ = monitor.animation(object, kind, 1, now);
            }
        }
        monitor.enter(false);
        self.options
            .set_pref(PrefId::Eden(EdenPref::DoorMonitorWindow), u32::from(on));
        self.door_monitor_frame(tree);
    }
}
