//! The `SkillUpkeep` window's view model: one upkeep icon per maintained buff.
//!
//! - **Keys and order**: one icon per `buffId`; a new icon is appended at the end: live adds in
//!   arrival order, a rebuild in the store's `buffId` order. Every created icon plays the pop
//!   ([`UpkeepList::take_pops`]).
//! - **Removal** by `buffId` alone (the agent is not looked at).
//! - **No timer**: an upkeep icon has no duration.
//! - **The grid**: square cells, wrap only with two or more lines, filling away from the
//!   nearest screen corner. Positions here are list-local, top-left, y DOWN.
//! - **The click** ([`UpkeepIcon::click`]).
//!
//! An add with a buff id above `0xFFFFFF`, a `buffId` already in use or skill 0 is ignored.

use super::input::UpkeepAction;
use super::store::{BuffBroadcast, BuffSource, BuffStore};
use super::{AgentId, BuffId, SkillId};

/// The default icon size.
pub const ICON_SIZE_DEFAULT: f32 = 52.0;
/// The largest `buffId` the list keys.
pub const MAX_BUFF_ID: u32 = 0x00FF_FFFF;
/// Anchor bit: the window's centre is in the right half — fill right to left.
pub const ANCHOR_RIGHT: u32 = 1;
/// Anchor bit: the window's centre is in the lower half — fill bottom up.
pub const ANCHOR_LOWER: u32 = 2;
/// Anchor bit: the window is taller than wide — fill columns.
pub const ANCHOR_VERTICAL: u32 = 4;

/// One upkeep icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpkeepIcon {
    /// The buff id — what a double click drops.
    pub buff_id: BuffId,
    /// The skill (the icon art).
    pub skill: SkillId,
    /// The agent the buff is maintained on — what a click selects.
    pub target: AgentId,
    /// The list's agent, the caster — what the alert names.
    pub caster: AgentId,
}

impl UpkeepIcon {
    /// A left press over this icon. `double` is the press's double-click flag (decided by the
    /// OS, never by the icon);
    /// `alert` is the link modifier;
    /// `valid` says whether an agent is live.
    ///
    /// - double → `Drop(buff_id)` and nothing else;
    /// - else, with a live `target` → `SelectTarget(target)`, then
    ///   `Alert { caster, buff_id }` when `alert`;
    /// - else nothing.
    pub fn click(
        &self,
        double: bool,
        alert: bool,
        valid: impl Fn(AgentId) -> bool,
    ) -> Vec<UpkeepAction> {
        if double {
            return vec![UpkeepAction::Drop(self.buff_id)];
        }
        if self.target.0 == 0 || !valid(self.target) {
            return Vec::new();
        }
        let mut out = vec![UpkeepAction::SelectTarget(self.target)];
        if alert {
            out.push(UpkeepAction::Alert {
                caster: self.caster,
                buff_id: self.buff_id,
            });
        }
        out
    }
}

/// A press on the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseDown {
    /// List-local position, units, y down.
    pub pos: [f32; 2],
    /// The button: 0 left, 1 middle, 2 right.
    pub button: u8,
    /// The OS called it a double click.
    pub double: bool,
    /// The link modifier is held.
    pub alert: bool,
}

/// The upkeep list.
#[derive(Clone, Debug)]
pub struct UpkeepList {
    agent: Option<AgentId>,
    /// Display order (the last is on top).
    icons: Vec<UpkeepIcon>,
    pops: Vec<BuffId>,
    icon_size: f32,
    orientation: u32,
    origin: [f32; 2],
    size: [f32; 2],
    screen: [f32; 2],
}

impl Default for UpkeepList {
    fn default() -> Self {
        Self::new()
    }
}

impl UpkeepList {
    /// An unbound list (no agent, no icons) with the default icon size and no
    /// rect yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            agent: None,
            icons: Vec::new(),
            pops: Vec::new(),
            icon_size: ICON_SIZE_DEFAULT,
            orientation: 0,
            origin: [0.0; 2],
            size: [0.0; 2],
            screen: [0.0; 2],
        }
    }

    /// The bound agent.
    #[must_use]
    pub const fn agent(&self) -> Option<AgentId> {
        self.agent
    }

    /// Binds to `agent` (or none). A change destroys every icon and rebuilds from the store;
    /// the same agent is a no-op.
    pub fn set_agent(&mut self, agent: Option<AgentId>, store: &BuffStore) {
        if agent == self.agent {
            return;
        }
        self.agent = agent;
        self.icons.clear();
        if let Some(a) = agent {
            for s in store.sources(a) {
                self.create(a, s);
            }
        }
    }

    /// The bound agent's icons brought level with `store`: an icon whose buff
    /// left goes, a new buff appends and pops, as the broadcasts would have
    /// done (for a host that reads the store rather than its broadcasts).
    pub fn sync(&mut self, store: &BuffStore) {
        let Some(a) = self.agent else {
            return;
        };
        let sources = store.sources(a);
        self.icons
            .retain(|i| sources.iter().any(|s| s.buff_id == i.buff_id));
        for s in sources {
            self.create(a, s);
        }
    }

    /// One store change: an add for this list's agent adds an icon; a remove takes the icon
    /// with that `buffId`, whatever the agent.
    pub fn on_broadcast(&mut self, b: &BuffBroadcast) {
        match *b {
            BuffBroadcast::SourceAdded { agent, buff } => {
                if self.agent == Some(agent) {
                    self.create(agent, &buff);
                }
            }
            BuffBroadcast::SourceRemoved { buff_id, .. } => {
                self.icons.retain(|i| i.buff_id != buff_id);
            }
        }
    }

    /// Appends, and pops.
    fn create(&mut self, caster: AgentId, s: &BuffSource) {
        if s.buff_id.0 > MAX_BUFF_ID
            || s.skill.0 == 0
            || self.icons.iter().any(|i| i.buff_id == s.buff_id)
        {
            return;
        }
        self.icons.push(UpkeepIcon {
            buff_id: s.buff_id,
            skill: s.skill,
            target: s.target,
            caster,
        });
        self.pops.push(s.buff_id);
    }

    /// The icons in display order.
    #[must_use]
    pub fn icons(&self) -> &[UpkeepIcon] {
        &self.icons
    }

    /// The icons whose pop started since the last call, in order.
    pub fn take_pops(&mut self) -> Vec<BuffId> {
        std::mem::take(&mut self.pops)
    }

    /// Whether a pop started that [`Self::take_pops`] has not taken.
    #[must_use]
    pub fn has_pops(&self) -> bool {
        !self.pops.is_empty()
    }

    /// Sets the icon size.
    pub fn set_icon_size(&mut self, size: f32) {
        self.icon_size = size;
    }

    /// The window's rect (`origin` top-left, `size`) on a `screen` of that
    /// size, all in screen units, y down.
    pub fn set_rect(&mut self, origin: [f32; 2], size: [f32; 2], screen: [f32; 2]) {
        self.origin = origin;
        self.size = size;
        self.screen = screen;
    }

    /// The window's top-left, screen units.
    #[must_use]
    pub const fn origin(&self) -> [f32; 2] {
        self.origin
    }

    /// The window's size.
    #[must_use]
    pub const fn size(&self) -> [f32; 2] {
        self.size
    }

    /// The anchor bits ([`ANCHOR_RIGHT`] | [`ANCHOR_LOWER`] |
    /// [`ANCHOR_VERTICAL`]) after the orientation override.
    #[must_use]
    pub fn anchor(&self) -> u32 {
        let [w, h] = self.size;
        let centre = [self.origin[0] + w * 0.5, self.origin[1] + h * 0.5];
        let mut a = 0;
        if self.screen[0] * 0.5 <= centre[0] {
            a |= ANCHOR_RIGHT;
        }
        // y-up `centre < screen/2` is y-down `centre > screen/2`.
        if centre[1] > self.screen[1] * 0.5 {
            a |= ANCHOR_LOWER;
        }
        if w < h {
            a |= ANCHOR_VERTICAL;
        }
        let axis = if a & ANCHOR_VERTICAL == 0 {
            ANCHOR_RIGHT
        } else {
            ANCHOR_LOWER
        };
        match self.orientation {
            1 => a & !axis,
            2 => a | axis,
            _ => a,
        }
    }

    /// The square cell side: `max(min(w, h, iconSize), 1)`.
    #[must_use]
    pub fn cell(&self) -> f32 {
        let [w, h] = self.size;
        let mut c = if w < h { w } else { h };
        if self.icon_size < c {
            c = self.icon_size;
        }
        if c < 1.0 { 1.0 } else { c }
    }

    /// Each icon's top-left, list-local, y down, in [`Self::icons`] order.
    /// Icons past the window's capacity are placed past its rect, as the client does.
    #[must_use]
    pub fn icon_origins(&self) -> Vec<[f32; 2]> {
        let [w, h] = self.size;
        let cell = self.cell();
        let anchor = self.anchor();
        let (x0, dx) = if anchor & ANCHOR_RIGHT == 0 {
            (0.0, cell)
        } else {
            (w - cell, -cell)
        };
        // A clear LOWER bit starts at the top (computed y-up).
        let (y0, dy) = if anchor & ANCHOR_LOWER == 0 {
            (h - cell, -cell)
        } else {
            (0.0, cell)
        };
        let vertical = w < h;
        let (per_line, lines) = if vertical {
            (trunc(h / cell), trunc(w / cell))
        } else {
            (trunc(w / cell), trunc(h / cell))
        };
        // The primary axis fills a line, the secondary steps between lines.
        let (start, step, line_start, line_step) = if vertical {
            (y0, dy, x0, dx)
        } else {
            (x0, dx, y0, dy)
        };
        let (mut along, mut across, mut count) = (start, line_start, 0_u32);
        let mut out = Vec::with_capacity(self.icons.len());
        for _ in &self.icons {
            let (left, y_up) = if vertical {
                (across, along)
            } else {
                (along, across)
            };
            out.push([left, h - cell - y_up]);
            if lines < 2 {
                along += step;
                continue;
            }
            count = count.saturating_add(1);
            if count == per_line {
                count = 0;
                along = start;
                across += line_step;
            } else {
                along += step;
            }
        }
        out
    }

    /// The icon under list-local `pos` (y down), if any. Only inside the
    /// window's rect; the topmost (newest) of overlapping icons.
    #[must_use]
    pub fn hit(&self, pos: [f32; 2]) -> Option<&UpkeepIcon> {
        let [w, h] = self.size;
        let [x, y] = pos;
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return None;
        }
        let cell = self.cell();
        self.icons
            .iter()
            .zip(self.icon_origins())
            .rev()
            .find(|(_, o)| (o[0]..o[0] + cell).contains(&x) && (o[1]..o[1] + cell).contains(&y))
            .map(|(i, _)| i)
    }

    /// A press on the list: the icon under it takes a left press ([`UpkeepIcon::click`]);
    /// anything else does nothing here.
    pub fn mouse_down(
        &self,
        down: MouseDown,
        valid: impl Fn(AgentId) -> bool,
    ) -> Vec<UpkeepAction> {
        if down.button != 0 {
            return Vec::new();
        }
        self.hit(down.pos)
            .map_or_default(|icon| icon.click(down.double, down.alert, valid))
    }
}

/// Float to unsigned truncation.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a ratio of a size to a cell of at least 1; negative or NaN saturates to 0"
)]
fn trunc(x: f32) -> u32 {
    x as u32
}
