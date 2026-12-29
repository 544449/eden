//! The upkeep monitor: the `SkillUpkeep` window, drawing one icon per
//! maintained buff.
//!
//! ```text
//! SkillUpkeep (UpkeepFrame)      one frame; draws every icon of its UpkeepList
//! ```
//!
//! The view model is `eden_client::buffs::UpkeepList` (order, grid, anchor,
//! pop, hit test, the click); this module draws it and routes the tree's
//! presses to it. Each icon is drawn as the skill bar's: the skill icon and the
//! PLAIN border cell (0, or 1 elite) — `skillbar/slot.rs`'s `draw_icon` — and
//! **no timer** (an upkeep has no duration).
//!
//! **Input.** The tree decides the double click for the whole window
//! (`Tree::double_click`, "whatever frame it lands on") — the OS's rule, which
//! is what makes a double click on an icon hold. A primary press over an icon is queued
//! with that flag; [`UpkeepUi::take_actions`] resolves the queue with the link
//! modifier and the agent validation the composition root supplies. Nothing is sent.
//!
//! **The pop**: the icon's scale runs `0.25` → `4.0` at 0.2 s → `1.0` at 0.3 s,
//! its alpha `0` → `1` over 0.2 s ([`pop_scale`], [`pop_alpha`]). The frame
//! drains the list's pops itself and animates on its tick. A span eases as the
//! key that ends it says (`f³` or `f^(1/3)`). The pop is centred on the icon
//! and, while it plays, stands in for it.
//!
//! **The upkeep tooltip** (skill name, target name or string `0x2C0`, string
//! `0x45A`) is drawn by the frame for the icon under the pointer
//! ([`UpkeepFrame::tip_lines`]); the host names the targets
//! ([`UpkeepUi::name_targets`]).

use std::collections::BTreeMap;

use eden_client::buffs::{
    AgentId, BuffBroadcast, BuffId, BuffStore, UpkeepAction, UpkeepIcon, UpkeepList,
};
use eden_client::skill::{SkillData, SkillFlags};
use eden_client::skillbar::SkillRows;
use eden_client::ui_strings::StringKey;

use super::skillbar::slot::{SlotModel, draw_skill_icon};
use super::tree::{
    FrameId, Tree, control::Control, control::FrameView, input::ButtonEvent, input::MouseButton,
    input::Notify, spec::FrameSpec,
};
use super::widgets::tooltip;
use super::{DrawList, Rect, Resources, Unit};

/// The tooltip's line 1 for a target that is not a character.
pub const TIP_NOT_A_CHARACTER: u32 = 0x2c0;
/// The tooltip's line 2, the same for every upkeep.
pub const TIP_FIXED_LINE: u32 = 0x45a;
/// The tooltip's line 0 (the skill name) colour, `0xFFFFFF80`, as `[r, g, b,
/// a]`.
pub const TIP_NAME_COLOUR: [u8; 4] = [0xff, 0xff, 0x80, 0xff];

/// A pop key's easing, for the span that ENDS on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ease {
    /// The span holds the earlier key's value.
    Hold,
    /// `a + (b − a)·f³`.
    Cubic,
    /// `a + (b − a)·f^(1/3)` (`powf(f, 0.33333334)`).
    CubeRoot,
}

/// The monitor icons' pop scale keys: `(seconds, ease, scale)`.
const POP_SCALE_KEYS: [(f32, Ease, f32); 3] = [
    (0.0, Ease::Hold, 0.25),
    (0.2, Ease::CubeRoot, 4.0),
    (0.3, Ease::Cubic, 1.0),
];
/// The pop's scale keys for the icons of an upkeep row inside another panel (a
/// pet panel's): the same track peaking at `1.6`.
const POP_SCALE_KEYS_NESTED: [(f32, Ease, f32); 3] = [
    (0.0, Ease::Hold, 0.25),
    (0.2, Ease::CubeRoot, 1.6),
    (0.3, Ease::Cubic, 1.0),
];
/// The pop's alpha keys.
const POP_ALPHA_KEYS: [(f32, Ease, f32); 2] = [(0.0, Ease::Hold, 0.0), (0.2, Ease::CubeRoot, 1.0)];
/// The pop's length (its last key).
pub const POP_SECONDS: f32 = 0.3;

/// The track tween over `keys` at `t`: the first
/// key's value before it, the last one's after.
fn tween(keys: &[(f32, Ease, f32)], t: f32) -> f32 {
    let Some(&(t0, _, v0)) = keys.first() else {
        return 1.0;
    };
    if t <= t0 {
        return v0;
    }
    let mut prev = (t0, v0);
    for &(tk, ease, vk) in keys.iter().skip(1) {
        if t < tk {
            let span = tk - prev.0;
            let f = if span > 0.0 { (t - prev.0) / span } else { 1.0 };
            let (a, b) = (prev.1, vk);
            return match ease {
                Ease::Hold => a,
                Ease::Cubic => f * f * (b - a) * f + a,
                Ease::CubeRoot => (b - a) * f.powf(0.333_333_34) + a,
            };
        }
        prev = (tk, vk);
    }
    prev.1
}

/// The pop's icon scale `t` seconds in.
#[must_use]
pub fn pop_scale(t: f32) -> f32 {
    tween(&POP_SCALE_KEYS, t)
}

/// [`pop_scale`] for a nested row's icons.
#[must_use]
pub fn pop_scale_nested(t: f32) -> f32 {
    tween(&POP_SCALE_KEYS_NESTED, t)
}

/// The pop's alpha `t` seconds in.
#[must_use]
pub fn pop_alpha(t: f32) -> f32 {
    tween(&POP_ALPHA_KEYS, t)
}

/// The `SkillUpkeep` window's frame.
#[derive(Debug)]
pub struct UpkeepFrame {
    /// Icons popping, and how far in (seconds).
    pops: BTreeMap<BuffId, f32>,
    list: UpkeepList,
    skills: SkillData,
    hd_ui: bool,
    tame_content: bool,
    /// Primary presses over an icon, with their double-click flag.
    pending: Vec<(UpkeepIcon, bool)>,
    /// The upkeep targets' names (the agent's name), as the host knows them.
    names: BTreeMap<AgentId, StringKey>,
    /// A row inside another panel, whose icons pop smaller
    /// ([`pop_scale_nested`]).
    nested: bool,
}

impl UpkeepFrame {
    /// An unbound list drawing icons from `skills`.
    #[must_use]
    pub fn new(skills: SkillData) -> Self {
        Self {
            pops: BTreeMap::new(),
            list: UpkeepList::new(),
            skills,
            hd_ui: false,
            tame_content: false,
            pending: Vec::new(),
            names: BTreeMap::new(),
            nested: false,
        }
    }

    /// The tooltip's three lines for `icon`: the skill's name, the target's
    /// name or `0x2C0`, and `0x45A`. The client shows the name of a target that
    /// is a character. Assumed: a target with no name known is not a character
    /// (Eden has no agent type here).
    #[must_use]
    pub fn tip_lines(&self, icon: &UpkeepIcon) -> [StringKey; 3] {
        let skill = self
            .skills
            .row(icon.skill)
            .map_or(StringKey::Id(0), |r| StringKey::Id(r.name));
        let target = self
            .names
            .get(&icon.target)
            .copied()
            .unwrap_or(StringKey::Id(TIP_NOT_A_CHARACTER));
        [skill, target, StringKey::Id(TIP_FIXED_LINE)]
    }

    /// The tip for the icon under `pointer` (absolute units): a text tip
    /// (`tooltip::SKIN`, `BORDER`) placed from the list's anchor bits as
    /// every effect icon places its tip ([`super::effects::tip_placement`]). It
    /// is drawn by this frame after its icons, not as a popup, so a frame drawn
    /// later covers it. The lines stack with no gap: default text style 0. Line
    /// 0's colour is pale yellow ([`TIP_NAME_COLOUR`]); lines 1–2 keep the
    /// text's white.
    fn draw_tip(
        &self,
        view: &FrameView<'_>,
        pointer: [Unit; 2],
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let local = [pointer[0] - view.rect.x, pointer[1] - view.rect.y];
        let Some(icon) = self.list.hit(local) else {
            return;
        };
        let Some(index) = self.list.icons().iter().position(|i| std::ptr::eq(i, icon)) else {
            return;
        };
        let Some(origin) = self.list.icon_origins().get(index).copied() else {
            return;
        };
        let cell = self.list.cell();
        let owner = Rect::new(view.rect.x + origin[0], view.rect.y + origin[1], cell, cell);
        let [name, target, fixed] = self.tip_lines(icon);
        let [w, h] = self.list.size();
        let placement = super::effects::tip_placement(self.list.anchor(), w < h);
        tooltip::draw_line_tip_coloured(
            out,
            res,
            view.scale,
            owner,
            &placement,
            &[(name, Some(TIP_NAME_COLOUR)), (target, None), (fixed, None)],
        );
    }
}

impl UpkeepFrame {
    /// The view model.
    #[must_use]
    pub const fn list(&self) -> &UpkeepList {
        &self.list
    }

    /// What one icon draws: the skill icon file id (the empty-skill art for a
    /// skill outside the table) in border cell 0, or 1 when elite.
    #[must_use]
    pub fn icon_model(&self, icon: &UpkeepIcon) -> SlotModel {
        SlotModel {
            icon: self
                .skills
                .icon_file_id(icon.skill, self.hd_ui, self.tame_content),
            border_cell: u32::from(
                self.skills
                    .get(icon.skill)
                    .is_some_and(|r| r.flags.has(SkillFlags::ELITE)),
            ),
            ..SlotModel::default()
        }
    }
}

impl Control for UpkeepFrame {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let cell = self.list.cell();
        for (icon, o) in self.list.icons().iter().zip(self.list.icon_origins()) {
            // A popping icon: the floater (scaled about the centre, faded in)
            // stands in for it.
            let pop = self.pops.get(&icon.buff_id).copied();
            let s = pop.map_or(1.0, |t| {
                if self.nested {
                    pop_scale_nested(t)
                } else {
                    pop_scale(t)
                }
            });
            let side = cell * s;
            let r = Rect::new(
                view.rect.x + o[0] + (cell - side) * 0.5,
                view.rect.y + o[1] + (cell - side) * 0.5,
                side,
                side,
            );
            let m = self.icon_model(icon);
            let alpha = pop.map_or(1.0, pop_alpha).clamp(0.0, 1.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=255"
            )]
            let a = (alpha * 255.0) as u8;
            draw_skill_icon(
                m.icon,
                m.border_cell,
                r,
                [0xff, 0xff, 0xff, a],
                out,
                res,
                view.scale,
            );
        }
        if let Some(pointer) = view.pointer {
            self.draw_tip(view, pointer, out, res);
        }
    }

    /// The pops: new ones start, running ones advance and end at
    /// [`POP_SECONDS`].
    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        for buff in self.list.take_pops() {
            self.pops.insert(buff, 0.0);
        }
        let dt = dt.max(0.0);
        self.pops.retain(|_, t| {
            *t += dt;
            *t < POP_SECONDS
        });
        None
    }

    fn next_tick(&self) -> Option<f32> {
        (!self.pops.is_empty() || self.list.has_pops()).then_some(0.0)
    }

    /// Only an icon takes the pointer: the list's empty rest lets a press
    /// reach the world.
    fn hit_test(&self, local: [Unit; 2], _size: [Unit; 2]) -> bool {
        self.list.hit(local).is_some()
    }

    /// A primary press over an icon, queued with the
    /// tree's double-click flag.
    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.pressed
            && ev.inside
            && ev.button == MouseButton::Primary
            && let Some(icon) = self.list.hit(ev.pos)
        {
            self.pending.push((*icon, ev.double));
        }
        None
    }

    fn kind(&self) -> &'static str {
        "SkillUpkeep"
    }
}

/// The `SkillUpkeep` window in a tree.
#[derive(Debug)]
pub struct UpkeepUi {
    /// The window's frame.
    pub frame: FrameId,
}

impl UpkeepUi {
    /// The window at `rect` (parent-relative), unbound.
    pub fn open(tree: &mut Tree, parent: FrameId, rect: Rect, skills: SkillData) -> Self {
        let frame = tree.add(
            parent,
            FrameSpec::new(rect, Box::new(UpkeepFrame::new(skills))),
        );
        tree.set_identity(frame, None, Some("SkillUpkeep"));
        let ui = Self { frame };
        ui.relayout(tree);
        ui
    }

    /// An upkeep row inside another frame: no rect until its owner lays it out,
    /// icons of side `icon`, the nested icons' pop.
    pub fn open_nested(tree: &mut Tree, parent: FrameId, icon: Unit, skills: SkillData) -> Self {
        let mut frame = UpkeepFrame::new(skills);
        frame.nested = true;
        frame.list.set_icon_size(icon);
        let frame = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(frame)));
        Self { frame }
    }

    /// A nested row's icon side (its owner sets it on a size).
    pub fn set_icon_size(&self, tree: &mut Tree, icon: Unit) {
        self.with(tree, |f| f.list.set_icon_size(icon));
    }

    /// The skill tables its icons and tips read (an owner opened before the
    /// tables were there).
    pub fn set_skills(&self, tree: &mut Tree, skills: SkillData) {
        self.with(tree, |f| f.skills = skills);
    }

    /// How many icons it shows.
    pub fn len(&self, tree: &mut Tree) -> usize {
        self.with(tree, |f| f.list.icons().len()).unwrap_or(0)
    }

    /// Binds to `agent` (the same agent keeps its icons) and
    /// brings the icons level with `store` ([`UpkeepList::sync`]).
    pub fn sync(&self, tree: &mut Tree, agent: Option<AgentId>, store: &BuffStore) {
        self.with(tree, |f| {
            f.list.set_agent(agent, store);
            f.list.sync(store);
        });
    }

    fn with<R>(&self, tree: &mut Tree, f: impl FnOnce(&mut UpkeepFrame) -> R) -> Option<R> {
        tree.control_mut::<UpkeepFrame>(self.frame).map(f)
    }

    /// The window's rect and the screen's size into the list's grid and
    /// anchor. Call after a move, a resize or a screen change.
    pub fn relayout(&self, tree: &mut Tree) {
        let (Some(r), Some(root)) = (tree.abs_rect(self.frame), tree.rect(tree.root())) else {
            return;
        };
        self.with(tree, |f| {
            f.list.set_rect([r.x, r.y], [r.w, r.h], [root.w, root.h]);
        });
    }

    /// Binds to `agent`, rebuilding from `store`.
    pub fn set_agent(&self, tree: &mut Tree, agent: Option<AgentId>, store: &BuffStore) {
        self.with(tree, |f| f.list.set_agent(agent, store));
    }

    /// A store broadcast.
    pub fn on_broadcast(&self, tree: &mut Tree, b: &BuffBroadcast) {
        self.with(tree, |f| f.list.on_broadcast(b));
    }

    /// The `HdUi` preference and the tame-content flag for the icon art.
    pub fn set_art_flags(&self, tree: &mut Tree, hd_ui: bool, tame_content: bool) {
        self.with(tree, |f| {
            f.hd_ui = hd_ui;
            f.tame_content = tame_content;
        });
    }

    /// The tip's target names: `name` answers each listed upkeep's target
    /// (the agent's name), `None` when it is not known.
    pub fn name_targets(&self, tree: &mut Tree, name: impl Fn(AgentId) -> Option<StringKey>) {
        self.with(tree, |f| {
            let names = f
                .list
                .icons()
                .iter()
                .filter_map(|i| Some((i.target, name(i.target)?)))
                .collect();
            f.names = names;
        });
    }

    /// Icon `index`'s absolute rect (list order), if it exists.
    pub fn icon_rect(&self, tree: &mut Tree, index: usize) -> Option<Rect> {
        let at = tree.abs_rect(self.frame)?;
        self.with(tree, |f| {
            let o = f.list.icon_origins().get(index).copied()?;
            let cell = f.list.cell();
            Some(Rect::new(at.x + o[0], at.y + o[1], cell, cell))
        })
        .flatten()
    }

    /// The icons whose pop started since the last call.
    pub fn take_pops(&self, tree: &mut Tree) -> Vec<BuffId> {
        self.with(tree, |f| f.list.take_pops()).unwrap_or_default()
    }

    /// The actions of the presses since the last call, in order. `alert` is
    /// the link modifier now; `valid` is the agent validation.
    pub fn take_actions(
        &self,
        tree: &mut Tree,
        alert: bool,
        valid: impl Fn(AgentId) -> bool,
    ) -> Vec<UpkeepAction> {
        let pending = self
            .with(tree, |f| std::mem::take(&mut f.pending))
            .unwrap_or_default();
        pending
            .into_iter()
            .flat_map(|(icon, double)| icon.click(double, alert, &valid))
            .collect()
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests;
