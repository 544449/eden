//! GWToolbox's Door Monitor rules
//! (`Windows/DoorMonitorWindow.{h,cpp}`, `upstream/dev`): every door the
//! server animates in an explorable (`270 PropAnimation`,
//! `ManipulateMapObject`), when it was first sent, first and last opened and
//! closed, and its state; the row's button cycles the door's animation
//! locally.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`DoorMonitor::enter`] | the `InstanceLoadInfo` callback: an explorable clears the doors and starts watching; anything else stops |
//! | [`DoorMonitor::animation`] | `DoorObject::DoorAnimation`: type 16 opens, 3 closes, any other is ignored; the first message of a door is its load (`initial_state` = the stage) |
//! | [`DoorMonitor::cycle`] | the row's button: `ManipulateMapObject {stage 3, type 3 → 9 → 16 → 3}` emulated |
//! | [`hms`] | `strftime("%H:%M:%S", localtime)`; `-` for none |
//!
//! Times are `FILETIME`s (UTC, 100 ns); the caller turns them local
//! (`crate::qol::clock::local_filetime`).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `DoorMonitorWindow.{h,cpp}` (`upstream/dev`).

use std::collections::BTreeMap;

/// `animation_type` 16: the door opens.
pub const OPEN: u32 = 16;
/// `animation_type` 3: the door closes.
pub const CLOSE: u32 = 3;
/// The button's middle step (GWToolbox's 3 → 9 → 16 cycle).
pub const MIDDLE: u32 = 9;
/// The stage the button sends (`packet.animation_stage = 3`).
pub const BUTTON_STAGE: u32 = 3;

/// `DoorObject`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Door {
    /// `initial_state`: the first message's stage (0: none yet).
    pub initial_state: u32,
    /// `animation_type`.
    pub animation_type: u32,
    /// `is_open` (GWToolbox starts it `true`).
    pub is_open: bool,
    /// `first_load`.
    pub first_load: Option<u64>,
    /// `first_open`.
    pub first_open: Option<u64>,
    /// `last_open`.
    pub last_open: Option<u64>,
    /// `first_close`.
    pub first_close: Option<u64>,
    /// `last_close`.
    pub last_close: Option<u64>,
}

/// The doors of the current explorable, by object id.
#[derive(Clone, Debug, Default)]
pub struct DoorMonitor {
    /// `in_zone`.
    pub in_zone: bool,
    /// `doors`.
    pub doors: BTreeMap<u32, Door>,
}

impl DoorMonitor {
    /// A map was entered: an explorable clears the doors and watches.
    pub fn enter(&mut self, explorable: bool) {
        self.in_zone = explorable;
        if explorable {
            self.doors.clear();
        }
    }

    /// `DoorAnimation` at `now`; `true` when a door changed.
    pub fn animation(&mut self, object: u32, kind: u32, stage: u32, now: u64) -> bool {
        if !self.in_zone || (kind != OPEN && kind != CLOSE) {
            return false;
        }
        let d = self.doors.entry(object).or_insert(Door {
            is_open: true,
            ..Door::default()
        });
        d.animation_type = kind;
        d.is_open = kind == OPEN;
        if d.initial_state == 0 {
            d.initial_state = stage;
            d.first_load = Some(now);
            return true;
        }
        let (first, last) = if d.is_open {
            (&mut d.first_open, &mut d.last_open)
        } else {
            (&mut d.first_close, &mut d.last_close)
        };
        if first.is_none() {
            *first = Some(now);
        } else {
            *last = Some(now);
        }
        true
    }

    /// The button: the next animation type of `object` (3 → 9 → 16 → 3,
    /// else unchanged), kept as the door's; `None` for an unknown door.
    pub fn cycle(&mut self, object: u32) -> Option<u32> {
        let d = self.doors.get_mut(&object)?;
        d.animation_type = match d.animation_type {
            CLOSE => MIDDLE,
            MIDDLE => OPEN,
            OPEN => CLOSE,
            other => other,
        };
        Some(d.animation_type)
    }
}

/// `%H:%M:%S` of a local `FILETIME`; `-` for none.
#[must_use]
pub fn hms(local: Option<u64>) -> String {
    local.map_or_else(
        || "-".to_owned(),
        |t| {
            let (h, m, s) = crate::qol::clock::time_of_day(t);
            format!("{h:02}:{m:02}:{s:02}")
        },
    )
}

/// The button's label: `"Open (16)"` / `"Closed (3)"`.
#[must_use]
pub fn state_label(d: &Door) -> String {
    format!(
        "{} ({})",
        if d.is_open { "Open" } else { "Closed" },
        d.animation_type
    )
}
