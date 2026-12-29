//! What a press on the upkeep window does.
//!
//! Two parts, as in the client:
//!
//! 1. [`DoubleClick`] — the OS. Windows decides a double click for the client's one window:
//!    the same button again within the double-click time and rectangle of the previous press,
//!    **wherever either press landed**. It is fed EVERY press in the window, not only the ones
//!    on icons.
//! 2. [`UpkeepIcon::click`](super::UpkeepIcon::click) — the icon's stateless press, run for the
//!    icon under the pointer.
//!
//! That split is the mechanism of the press-twice case: a first press on an empty
//! cell, the icon arriving under the pointer, and a second press on it still
//! drops it, because the double-click memory is the window's, not the icon's.
//!
//! The rule matches `eden-ui`'s `Tree::double_click` (`DOUBLE_CLICK_TIME`,
//! `DOUBLE_CLICK_SLOP`, both inclusive; a double click does not start
//! another). The eden-ui widget takes the tree's flag; this one is for a
//! headless caller and the tests. Positions are screen units, which are device
//! pixels at UI scale 1.

use super::upkeep::{MouseDown, UpkeepList};
use super::{AgentId, BuffId};

/// Windows' default double-click time, seconds. The OS setting is not read.
pub const DOUBLE_CLICK_TIME: f64 = 0.5;
/// Half of Windows' default `SM_CXDOUBLECLK` / `SM_CYDOUBLECLK` (4, centred):
/// the most a second press may move on each axis. The OS setting is not read.
pub const DOUBLE_CLICK_SLOP: f32 = 2.0;

/// What a press on an upkeep icon asks for. Nothing is sent here (the root
/// sends it); each names the `CtoS` the client sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpkeepAction {
    /// The manual selection of the target: `CtoS 193 AgentSelection` when the
    /// selection changes.
    SelectTarget(AgentId),
    /// `CtoS 41 OrderCancelBuff {u32 buffId}`, sent only while a game
    /// connection exists. The icon stays until `StoC` 64 removes it (not
    /// predicted).
    Drop(BuffId),
    /// `CtoS 33 OrderAlertBuffSource {agent, u32 buffId}`: a single click with
    /// the link modifier.
    Alert {
        /// The list's agent.
        caster: AgentId,
        /// The buff.
        buff_id: BuffId,
    },
}

/// The OS's double-click memory for one window.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoubleClick {
    /// The press that could start a double click: button, position, time.
    last: Option<(u8, [f32; 2], f64)>,
}

impl DoubleClick {
    /// Records a press and says whether it is the second of a double click.
    pub fn press(&mut self, button: u8, pos: [f32; 2], time: f64) -> bool {
        let double = self.last.is_some_and(|(b, at, t)| {
            b == button
                && (pos[0] - at[0]).abs() <= DOUBLE_CLICK_SLOP
                && (pos[1] - at[1]).abs() <= DOUBLE_CLICK_SLOP
                && time - t <= DOUBLE_CLICK_TIME
        });
        self.last = if double {
            None
        } else {
            Some((button, pos, time))
        };
        double
    }
}

/// One button press anywhere in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// Seconds, on any monotonic clock.
    pub time: f64,
    /// Screen units, y down.
    pub pos: [f32; 2],
    /// 0 left, 1 middle, 2 right.
    pub button: u8,
    /// The link modifier is held.
    pub alert: bool,
}

/// The window's double-click memory plus the upkeep list's click rule.
#[derive(Clone, Copy, Debug, Default)]
pub struct UpkeepInput {
    clicks: DoubleClick,
}

impl UpkeepInput {
    /// A fresh window: no press remembered.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// One press anywhere in the window, against the icons as they are NOW.
    /// `valid` says whether an agent is live.
    pub fn press(
        &mut self,
        p: Press,
        list: &UpkeepList,
        valid: impl Fn(AgentId) -> bool,
    ) -> Vec<UpkeepAction> {
        let double = self.clicks.press(p.button, p.pos, p.time);
        let o = list.origin();
        list.mouse_down(
            MouseDown {
                pos: [p.pos[0] - o[0], p.pos[1] - o[1]],
                button: p.button,
                double,
                alert: p.alert,
            },
            valid,
        )
    }
}
