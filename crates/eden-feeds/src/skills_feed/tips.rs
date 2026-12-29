//! The skill tips, over the window and over the HUD.

use eden_client::skill::SkillData;
use eden_client::skillbar::{SkillId, SkillRows, slot_tip_description};
use eden_client::ui_strings::StringKey;
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::widgets::skill_tooltip::{SkillTip, SkillTipLayer, stats_for};
use eden_ui::game::widgets::tooltip::TipPlacement;
use eden_ui::game::{DrawList, FrameId, Rect, Resources, Tree};

use super::{MOCK_AGENT, SkillsHost};

impl SkillsHost {
    /// The skill whose tip [`Self::paint_over`]
    /// shows (the hovered entry, else the hovered bar slot's skill); none
    /// while a skill is carried.
    pub fn hovered(&self, tree: &Tree) -> Option<SkillId> {
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let (Some(w), Some(sheet), None) =
            (self.window.as_ref(), self.sheets.get(&agent), self.carry)
        else {
            return None;
        };
        w.hovered_skill(tree).map(|(skill, _)| skill).or_else(|| {
            let slot = w.bar.hovered_slot(tree)?;
            let skill = *sheet.bar.get(usize::from(slot))?;
            (!skill.is_none()).then_some(skill)
        })
    }

    /// Over the tree's popups: the carried skill's icon under the pointer,
    /// else the skill tip over the hovered entry or bar slot (at the sheet's
    /// rank in effect of the skill's attribute).
    pub fn paint_over(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        let (Some(w), Some(table)) = (self.window.as_ref(), self.data.as_ref()) else {
            return;
        };
        let scale = *tree.scale();
        if let Some(carry) = self.carry {
            let Some([x, y]) = tree.pointer() else {
                return;
            };
            let side = w.carry_side(tree);
            let rect = Rect::new(x - side * 0.5, y - side * 0.5, side, side);
            if let Some(view) = self.skill_view(table, carry.skill) {
                view.draw_icon(rect, out, res, &scale);
            }
            return;
        }
        // The mobile page describes it in its own box ([`Self::about_frame`]).
        if w.is_mobile() {
            return;
        }
        let Some((skill, frame, placement)) = self.hovered_tip_owner(tree) else {
            return;
        };
        let (Some(tip), Some(owner)) = (self.tip_of(skill), tree.abs_rect(frame)) else {
            return;
        };
        self.tips.paint(&tip, owner, &placement, out, res, &scale);
    }

    /// The window's skill under the pointer, its frame and where its tip
    /// goes.
    pub(super) fn hovered_tip_owner(
        &self,
        tree: &Tree,
    ) -> Option<(SkillId, FrameId, TipPlacement)> {
        let w = self.window.as_ref()?;
        let sheet = self.sheets.get(&self.shown.unwrap_or(MOCK_AGENT))?;
        // A list entry's tip takes the default placement (its bottom-left on
        // the row's top-right); a bar slot's follows the bar's edge (above a
        // bar in the lower half of its parent, 18 clear).
        let entry = w
            .hovered_skill(tree)
            .map(|(skill, frame)| (skill, frame, TipPlacement::default()));
        entry.or_else(|| {
            let slot = w.bar.hovered_slot(tree)?;
            let skill = *sheet.bar.get(usize::from(slot))?;
            let frame = *w.bar.slots.get(usize::from(slot))?;
            (!skill.is_none()).then_some((skill, frame, w.bar.tip_placement()))
        })
    }

    /// `skill`'s tip at the shown agent's attributes and titles.
    pub fn tip_of(&self, skill: SkillId) -> Option<SkillTip> {
        let sheet = self.sheets.get(&self.shown.unwrap_or(MOCK_AGENT))?;
        let table = self.data.as_ref()?;
        let row = table.row(skill)?;
        let level = |attribute: u8| i32::try_from(sheet.effective(attribute)).unwrap_or(0);
        let title = |title: u8| self.title_rank(sheet.agent, title);
        let body = slot_tip_description(table, skill, level, title, self.describe)
            .map(|key| LabelText::Client(TextSlot::new(StringKey::Description(key))));
        Some(SkillTip {
            name: LabelText::client(row.name),
            body,
            stats: stats_for(&row, table.energy_cost(skill).unwrap_or(0)),
        })
    }

    /// The HUD bar's tip (`hovered`: `SkillHost::hovered_tip`), unless a
    /// skill is carried: at the ranks of the controlled agent's sheet and titles;
    /// without a sheet the range (a stand-in: Eden has no ranks for it yet). `data`
    /// reads the table once, when the window never did. The owner is a rect (absolute;
    /// a Skill List row, one frame drawing every row).
    pub fn paint_hud_tip(
        &mut self,
        tree: &Tree,
        hovered: Option<(SkillId, eden_ui::game::Rect, TipPlacement)>,
        data: impl FnOnce() -> Option<SkillData>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some((skill, owner, placement)) = hovered.filter(|_| self.carry.is_none()) else {
            return;
        };
        self.read_table(data);
        let Some(table) = self.data.as_ref() else {
            return;
        };
        let Some(row) = table.row(skill) else {
            return;
        };
        let sheet = self.posse.first().and_then(|a| self.sheets.get(a));
        let key = match sheet {
            Some(sheet) => {
                let level = |attribute: u8| i32::try_from(sheet.effective(attribute)).unwrap_or(0);
                let title = |title: u8| self.title_rank(sheet.agent, title);
                slot_tip_description(table, skill, level, title, self.describe)
            }
            None => Some(eden_client::skill::DescriptionKey {
                skill,
                kind: eden_client::skill::DescriptionKind::Range,
                ctx: self.describe,
            }),
        };
        let tip = SkillTip {
            name: LabelText::client(row.name),
            body: key.map(|key| LabelText::Client(TextSlot::new(StringKey::Description(key)))),
            stats: stats_for(&row, table.energy_cost(skill).unwrap_or(0)),
        };
        let scale = *tree.scale();
        self.tips.paint(&tip, owner, &placement, out, res, &scale);
    }

    /// An effect icon's tip (`eden_ui::game::effects::HoveredEffect::Skill`):
    /// The description at the effect's rank, against `owner` (the icon's cell) at
    /// `placement`; nothing while a skill is carried. `data` reads the table once,
    /// when the window never did.
    #[allow(
        clippy::too_many_arguments,
        reason = "the tip's inputs, as the HUD tip's"
    )]
    pub fn paint_rank_tip(
        &mut self,
        tree: &Tree,
        (skill, rank): (SkillId, i32),
        owner: Rect,
        placement: &TipPlacement,
        data: impl FnOnce() -> Option<SkillData>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let kind = eden_client::skill::DescriptionKind::AtRank(u32::try_from(rank).unwrap_or(0));
        self.paint_kind_tip(tree, (skill, kind), owner, placement, data, out, res);
    }

    /// A context-free surface's tip: the range text — the skill monitor's rows.
    #[allow(
        clippy::too_many_arguments,
        reason = "the tip's inputs, as the HUD tip's"
    )]
    pub fn paint_range_tip(
        &mut self,
        tree: &Tree,
        skill: SkillId,
        owner: Rect,
        placement: &TipPlacement,
        data: impl FnOnce() -> Option<SkillData>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let kind = eden_client::skill::DescriptionKind::Range;
        self.paint_kind_tip(tree, (skill, kind), owner, placement, data, out, res);
    }

    /// `skill`'s tip texts at a panel's `width` (the skill place dialog's): the
    /// context-free range description, as the monitor's rows; `None` until the
    /// name lands.
    pub fn panel_tip(
        &mut self,
        skill: SkillId,
        width: eden_ui::game::Unit,
        data: impl FnOnce() -> Option<SkillData>,
        res: &mut Resources,
        scale: &eden_ui::game::UiScale,
    ) -> Option<eden_ui::game::widgets::skill_tooltip::SkillTipText> {
        self.read_table(data);
        let table = self.data.as_ref()?;
        let row = table.row(skill)?;
        let key = eden_client::skill::DescriptionKey {
            skill,
            kind: eden_client::skill::DescriptionKind::Range,
            ctx: self.describe,
        };
        let tip = SkillTip {
            name: LabelText::client(row.name),
            body: Some(LabelText::Client(TextSlot::new(StringKey::Description(
                key,
            )))),
            stats: stats_for(&row, table.energy_cost(skill).unwrap_or(0)),
        };
        let mut layer = SkillTipLayer::default();
        layer.for_panel(tip, width, res, scale)
    }

    /// The skill tip for `skill` with the description `kind`.
    #[allow(
        clippy::too_many_arguments,
        reason = "the tip's inputs, as the HUD tip's"
    )]
    fn paint_kind_tip(
        &mut self,
        tree: &Tree,
        (skill, kind): (SkillId, eden_client::skill::DescriptionKind),
        owner: Rect,
        placement: &TipPlacement,
        data: impl FnOnce() -> Option<SkillData>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        if self.carry.is_some() {
            return;
        }
        self.read_table(data);
        let Some(table) = self.data.as_ref() else {
            return;
        };
        let Some(row) = table.row(skill) else {
            return;
        };
        let key = eden_client::skill::DescriptionKey {
            skill,
            kind,
            ctx: self.describe,
        };
        let tip = SkillTip {
            name: LabelText::client(row.name),
            body: Some(LabelText::Client(TextSlot::new(StringKey::Description(
                key,
            )))),
            stats: stats_for(&row, table.energy_cost(skill).unwrap_or(0)),
        };
        let scale = *tree.scale();
        self.tips.paint(&tip, owner, placement, out, res, &scale);
    }
}
