//! The client's skill tome window on the world UI
//! (`eden_ui::game::vendor::skill_tome`, rules
//! `eden_client::skills_window::tome`).
//!
//! - **Opens** on `340 LearnSkill {item, profession, elite}` (the item feed;
//!   a new one replaces the open window), titled with the tome's coded name
//!   (the inventory's name of the item, else none).
//! - **The list**: the account's unlocked skills (`29`, then `28`'s) of the
//!   tome's profession and elite-ness, known ones flagged (the player's
//!   learned set, `219` / `220` / `222`); GWToolbox's `hide_known_skills`
//!   (`EdenPref::HideKnownSkills`, off) leaves them out (the tome half).
//!   Only chapters in the PvM chapter mask
//!   (`380`'s mask; before a `380` the client derives it from the content
//!   bits' chapter masks, not in Eden: every chapter).
//! - **Learn** (enabled for a selected unknown row) **sends** `CtoS 109
//!   OrderLearnSkill {item, skill}` (one tracing line) and closes; Cancel and
//!   the close box close; the controlled agent's professions changing to
//!   neither the tome's closes it.
//!
//! Eden-original glue; the rules are the modules named above.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeSet;

use eden_client::game_order::GameOrder;
use eden_client::skill::{SkillData, SkillId};
use eden_client::skillbar::data::SkillRows;
use eden_client::skills_window::tome::{
    self, PendingTome, TomeBegin, TomeRow, TomeUseStage, TomeUseStep,
};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{ItemMessage, MiscMessage, SkillMessage};
use eden_ui::game::dlg_msg::{self, MsgBox};
use eden_ui::game::vendor::skill_tome::{SkillTomeNotify, SkillTomeView, SkillTomeWindow};
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;
use super::skill_capture::{NoRows, row_view};

/// The shot page: a Monk's tome over a few unlocked skills.
pub const SHOT_PAGE: &str = "hud_skill_tome";

/// The tome window and its inputs.
#[derive(Debug, Default)]
pub(crate) struct SkillTomeHost {
    tome: Option<TomeBegin>,
    window: Option<SkillTomeWindow>,
    /// The account's unlocked skills (`29`, `28`).
    unlocked: BTreeSet<SkillId>,
    selected: Option<u32>,
    /// The rows last shown.
    rows: Vec<TomeRow>,
    orders: Vec<GameOrder>,
    /// The view changed.
    dirty: bool,
    /// A new tome came: the open window goes first.
    reopen: bool,
    /// The title's coded name.
    title: Option<WireHandle>,
    /// Handles to release at the next frame.
    stale: Vec<WireHandle>,
    /// The shot page is shown.
    shot: bool,
    /// The screen the shot page's window was placed for.
    shot_screen: Option<[f32; 2]>,
    /// `ChangeSecondaryForTome`: a held tome use.
    pending: Option<PendingTome>,
    /// Its prompt.
    prompt: Option<MsgBox>,
    /// A use the prompt let go: not held again.
    approved: Option<u32>,
    /// The tome prompt's next step (the prompt's answer, the waiting), for the frame.
    steps: Vec<TomeUseStep>,
    /// The player's unlocked professions (the unlocked professions).
    unlocked_professions: Option<u32>,
    /// The item uses the tome prompt let go, for the world's requests.
    uses: Vec<u32>,
    last_tick: Option<std::time::Instant>,
}

/// The prompt: OK (`0x17`) in slot 6, Cancel (`0x18`) in slot 4
/// (GWToolbox's "OK" / "Cancel" buttons).
const PROMPT_BUTTONS: [(u32, u32); 2] = [(dlg_msg::SLOT_YES, 0x17), (dlg_msg::SLOT_NO, 0x18)];

impl SkillTomeHost {
    /// The window's list row under the pointer (its skill
    /// tip, `crate::world_ui::WorldUi::paint_over`).
    pub(crate) fn hovered_skill(&self, tree: &Tree) -> Option<(SkillId, eden_ui::game::FrameId)> {
        self.window.as_ref()?.hovered_skill(tree)
    }

    /// The prompt's buttons: OK goes on with the tome use, Cancel / the close box
    /// drop the use. `true` when taken.
    fn prompt_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(b) = self.prompt.as_ref() else {
            return false;
        };
        if !b.owns(n) {
            return false;
        }
        let ok = b.pressed(n) == Some(dlg_msg::SLOT_YES);
        if let Some(b) = self.prompt.take() {
            b.close(tree);
        }
        match (ok, self.pending.as_mut()) {
            (true, Some(p)) => {
                let unlocked = self.unlocked_professions.is_some_and(|bits| {
                    bits.checked_shr(u32::from(p.profession)).unwrap_or(0) & 1 != 0
                });
                self.steps.push(p.confirm(unlocked));
            }
            _ => self.steps.push(TomeUseStep::Cancel),
        }
        true
    }
    /// The account's unlocked skills (`29` / `28`; the Completion
    /// window's "Hide unlocked skills").
    pub(crate) const fn unlocked(&self) -> &BTreeSet<SkillId> {
        &self.unlocked
    }

    /// `29` / `28`: the account's unlocked set.
    pub(crate) fn pump_skills(&mut self, messages: &[SkillMessage]) {
        for m in messages {
            if let SkillMessage::AccountUnlocked(bits) = m {
                self.unlocked = bits.skills().map(|s| SkillId(s.0)).collect();
                self.dirty = true;
            }
        }
    }

    /// A notify for the window: `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if self.prompt_notify(tree, n) {
            return true;
        }
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        match w.notify(tree, n) {
            SkillTomeNotify::Pass(_) => false,
            SkillTomeNotify::Consumed => true,
            SkillTomeNotify::Row(skill) => {
                self.selected = Some(skill);
                self.dirty = true;
                true
            }
            SkillTomeNotify::Learn => {
                if let (Some(t), Some(skill)) = (self.tome, self.selected) {
                    tracing::info!(skill, "skill tome: Learn (CtoS 109)");
                    self.orders.push(GameOrder::LearnSkill {
                        item: t.item,
                        skill,
                    });
                }
                self.close(tree);
                true
            }
            SkillTomeNotify::Cancel => {
                self.close(tree);
                true
            }
        }
    }

    fn close(&mut self, tree: &mut Tree) {
        self.tome = None;
        self.selected = None;
        self.rows.clear();
        self.stale.extend(self.title.take());
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The help's wrapped height and the layout (each frame).
    pub(crate) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The shot page asked.
    pub(crate) const fn want_shot(&mut self) {
        self.shot = true;
    }

    /// The shot page's window closed (the page's end).
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot) {
            self.shot_screen = None;
            self.close(tree);
        }
    }

    /// Whether the window is open (a probe).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The rows shown (a probe).
    #[cfg(test)]
    pub(super) fn shown(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.skill.0).collect()
    }
}

/// The frame's inputs.
pub(crate) struct TomeInputs<'a> {
    /// The skill table's rows.
    pub table: Option<&'a dyn SkillRows>,
    /// The skill table (the energy costs).
    pub rows: Option<&'a SkillData>,
    /// The player's learned skills.
    pub learned: BTreeSet<SkillId>,
    /// The controlled agent's professions.
    pub professions: Option<(u8, u8)>,
    /// GWToolbox's `hide_known_skills`.
    pub hide_known: bool,
    /// The PvM chapter mask
    /// (`super::skill_capture::SkillCaptureHost::pvm_chapters`).
    pub chapters: Option<u32>,
}

impl WorldUi {
    /// One item message: `340` opens the window, `28` adds an unlock.
    pub(in crate::world_ui) fn skill_tome_item(&mut self, m: &ItemMessage) {
        let host = &mut self.hud.skill_tome;
        match m {
            ItemMessage::Account(MiscMessage::LearnSkill { value, bytes }) => {
                let Some(t) = TomeBegin::from_wire(*value, bytes[0], bytes[1]) else {
                    return;
                };
                tracing::info!(
                    profession = t.profession,
                    elite = t.elite,
                    "StoC 340 skill tome"
                );
                host.tome = Some(t);
                host.reopen = true;
                host.stale.extend(host.title.take());
                host.dirty = true;
            }
            ItemMessage::Account(MiscMessage::SkillUnlocked { skill, .. }) => {
                host.unlocked.insert(SkillId(u32::from(*skill)));
                host.dirty = true;
            }
            _ => {}
        }
    }

    /// Each frame: the window follows the tome, the lists and the
    /// professions; its orders go out. The title is the tome's coded name
    /// (the item's coded name).
    pub fn skill_tome_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.skill_tome;
        release_all(service, host.stale.drain(..));
        if let Some(t) = host.tome
            && host.title.is_none()
            && let Some(name) = self.inventory_host.item_name(t.item, 0)
        {
            host.title = Some(service.submit_wire(name));
            host.dirty = true;
        }
        let rows = self.skill_host.data();
        let learned = self.learned_skills();
        let professions = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a));
        let hide_known = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::HideKnownSkills,
        )) != 0;
        let table = rows.as_ref().map(|d| -> &dyn SkillRows { d });
        let inputs = TomeInputs {
            table,
            rows: rows.as_ref(),
            learned,
            professions,
            hide_known,
            chapters: self.hud.skill_capture.pvm_chapters,
        };
        self.hud.skill_tome.frame(tree, res, &inputs);
        // The prompt and its follow-ups.
        self.hud.skill_tome.unlocked_professions = self.skills.player_unlocked_professions();
        let controlled = self.party_host.controlled();
        let secondary = professions.map_or(0, |(_, s)| s);
        self.hud
            .skill_tome
            .prompt_frame(tree, controlled, secondary);
        let orders = self.hud.skill_tome.take_orders();
        self.requests
            .extend(super::super::WorldRequest::games(orders));
        for item in self.hud.skill_tome.take_uses() {
            self.requests.push(super::super::WorldRequest::Item(
                eden_client::inventory::ItemOrder::Use { item },
            ));
        }
    }

    /// GWToolbox's `change_secondary_for_tome` (on): an item use of a
    /// profession tome the character has neither profession of is held for
    /// the prompt (`InventoryManager.cpp` `OnUseItem`).
    pub(in crate::world_ui) fn skill_tome_hold_uses(&mut self) {
        let on = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::ChangeSecondaryForTome,
        )) != 0;
        let Some(professions) = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a))
        else {
            return;
        };
        if !on {
            return;
        }
        let inventory = &self.inventory_host;
        let host = &mut self.hud.skill_tome;
        self.requests.retain(|r| {
            let super::super::WorldRequest::Item(eden_client::inventory::ItemOrder::Use { item }) =
                *r
            else {
                return true;
            };
            let Some(model) = inventory
                .item(item)
                .and_then(|i| i.high.as_ref())
                .map(|h| h.model_id)
            else {
                return true;
            };
            !host.hold_use(item, model, professions)
        });
    }
}

impl SkillTomeHost {
    /// GWToolbox's tome prompt each frame (`DrawPendingTomeUsage`): the prompt for a
    /// held use, the prompt's answer, the wait for the secondary; a step that
    /// sends puts its order in [`Self::take_orders`] or its use in
    /// [`Self::take_uses`].
    pub(crate) fn prompt_frame(&mut self, tree: &mut Tree, controlled: Option<u32>, secondary: u8) {
        let now = std::time::Instant::now();
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let Some(p) = self.pending.as_mut() else {
            return;
        };
        if p.stage() == TomeUseStage::Prompt && self.prompt.is_none() && self.steps.is_empty() {
            self.prompt = Some(MsgBox::open(
                tree,
                "TomeSecondaryPrompt",
                StringKey::Eden {
                    text: eden_client::eden_text::EdenText::TomeSecondaryPrompt,
                    num: None,
                },
                &PROMPT_BUTTONS,
            ));
        }
        let mut steps = std::mem::take(&mut self.steps);
        steps.push(p.advance(dt, secondary));
        for step in steps {
            match step {
                TomeUseStep::Prompt | TomeUseStep::Wait => {}
                TomeUseStep::SetSecondary(profession) => {
                    if let Some(agent) = controlled {
                        tracing::info!(profession, "tome: secondary change (CtoS 65)");
                        self.orders
                            .push(GameOrder::SetProfessionSecondary { agent, profession });
                    }
                }
                TomeUseStep::Use(item) => {
                    tracing::info!("tome: used");
                    self.approved = Some(item);
                    self.uses.push(item);
                    self.pending = None;
                    break;
                }
                TomeUseStep::Cancel => {
                    tracing::info!("tome: the use dropped");
                    self.pending = None;
                    if let Some(b) = self.prompt.take() {
                        b.close(tree);
                    }
                    break;
                }
            }
        }
    }

    /// `OnUseItem`: holds `item`'s use (`model`) when `ChangeSecondaryForTome` applies; `true`
    /// when held. A use the prompt let go passes once.
    pub(crate) fn hold_use(&mut self, item: u32, model: u32, professions: (u8, u8)) -> bool {
        if self.approved == Some(item) {
            self.approved = None;
            return false;
        }
        if self.pending.is_some() {
            return false;
        }
        let Some(p) = PendingTome::intercept(item, model, professions.0, professions.1) else {
            return false;
        };
        tracing::info!(profession = p.profession, "tome: a use held for the prompt");
        self.pending = Some(p);
        true
    }

    /// The item uses the tome prompt let go since the last call.
    pub(crate) fn take_uses(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.uses)
    }

    /// The window follows the tome and its inputs.
    pub(crate) fn frame(&mut self, tree: &mut Tree, res: &mut Resources, inputs: &TomeInputs<'_>) {
        if self.shot && self.tome.is_none() {
            // OURS: a Monk's plain tome for the shot page.
            self.tome = TomeBegin::from_wire(1, 3, 0);
            if let Some(data) = inputs.table {
                self.unlocked = (1..400)
                    .map(SkillId)
                    .filter(|&s| data.row(s).is_some_and(|r| r.profession == 3))
                    .take(8)
                    .collect();
            }
            self.dirty = true;
        }
        let Some(t) = self.tome else {
            return;
        };
        // The shot page's passes change the interface size: the window is
        // placed again at each (OURS).
        let screen = tree.scale().screen;
        if self.shot && self.shot_screen.replace(screen) != Some(screen) {
            self.reopen = true;
            self.dirty = true;
        }
        if std::mem::take(&mut self.reopen) {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            self.selected = None;
            self.rows.clear();
        }
        if let Some((primary, secondary)) = inputs.professions
            && tome::closes_on_professions(&t, primary, secondary)
            && !self.shot
        {
            tracing::info!("skill tome: neither profession is the tome's; closed");
            self.close(tree);
            return;
        }
        let data: &dyn SkillRows = inputs.table.unwrap_or(&NoRows);
        let rows = tome::tome_rows(
            &t,
            data,
            &self.unlocked,
            &inputs.learned,
            inputs.chapters,
            inputs.hide_known,
        );
        if rows != self.rows {
            self.rows = rows;
            self.dirty = true;
        }
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            if let Some(w) = self.window.as_mut() {
                w.measure(tree, res);
            }
            return;
        }
        if self
            .selected
            .is_some_and(|s| !self.rows.iter().any(|r| r.skill.0 == s))
        {
            self.selected = None;
        }
        let selected_row = self.rows.iter().find(|r| Some(r.skill.0) == self.selected);
        let view = SkillTomeView {
            title: self.title.map_or(
                StringKey::Id(eden_client::vendor::unlock_skill::text::BLANK),
                StringKey::Wire,
            ),
            list_title: eden_client::profession_string_id(t.profession)
                .and_then(|name| StringKey::nested(tome::list_title(&t), &[name]))
                .unwrap_or(StringKey::Id(
                    eden_client::vendor::unlock_skill::text::BLANK,
                )),
            rows: self
                .rows
                .iter()
                .map(|r| {
                    let selected = Some(r.skill.0) == self.selected;
                    row_view(r.skill, selected, data, inputs.rows)
                })
                .collect(),
            learn_enabled: tome::learn_enabled(selected_row),
        };
        match self.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(SkillTomeWindow::open(tree, &view)),
        }
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::skill::SkillId;
    use eden_client::skillbar::data::{SkillRow, SkillRows};
    use eden_link::game::{ItemMessage, MiscMessage};
    use eden_ui::game::{Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{SkillTomeHost, TomeInputs};
    use crate::world_ui::WorldUi;
    use eden_ui::game::test_support::stepped_resources as res;

    /// The tome half and the window: `340` opens it over the unlocked
    /// skills of its profession; with `hide_known_skills` on the known one
    /// is left out; a row and Learn send `109 {item, skill}` and close it.
    /// Fails when the switch is not passed.
    #[test]
    fn a_tome_lists_learns_and_hides_known_skills() {
        let mut res = res();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        ui.skill_tome_item(&ItemMessage::Account(MiscMessage::LearnSkill {
            value: 77,
            bytes: [3, 0],
        }));
        let host: &mut SkillTomeHost = &mut ui.hud.skill_tome;
        host.unlocked = [SkillId(10), SkillId(11), SkillId(12)].into();
        let mut inputs = TomeInputs {
            table: Some(&Monks),
            rows: None,
            learned: [SkillId(11)].into(),
            professions: Some((3, 0)),
            hide_known: false,
            chapters: None,
        };
        host.frame(&mut tree, &mut res, &inputs);
        assert!(host.is_open());
        assert_eq!(host.shown(), [10, 11, 12]);
        // `380`'s PvM mask, core only: skill 12 (Factions,
        // `Monks`' chapter 2) is not listed.
        inputs.chapters = Some(0b1);
        host.frame(&mut tree, &mut res, &inputs);
        assert_eq!(host.shown(), [10, 11], "a chapter not owned");
        inputs.chapters = None;
        inputs.hide_known = true;
        host.frame(&mut tree, &mut res, &inputs);
        assert_eq!(host.shown(), [10, 12], "the known one hidden");
        // Learn: the selection's order, then closed.
        host.selected = Some(12);
        let learn = host
            .window
            .as_ref()
            .map(eden_ui::game::vendor::skill_tome::SkillTomeWindow::learn_button)
            .expect("learn");
        tree.set_enabled(learn, true);
        assert!(host.on_notify(&mut tree, Notify::Activated(learn)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::LearnSkill {
                item: 77,
                skill: 12
            }]
        );
        assert!(!host.is_open());
        assert!(host.shown().is_empty(), "expected none");
    }

    /// `ChangeSecondaryForTome` on the host: a Monk tome's use by a Warrior/Ranger is held, the
    /// prompt opens; OK sends the secondary change (`65`), and once the
    /// secondary is the Monk the use goes out once (not held again).
    /// Fails when OK's step is not run.
    #[test]
    fn a_tome_use_is_held_for_the_prompt() {
        use eden_ui::game::dlg_msg;
        let res = res();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut host = SkillTomeHost::default();
        assert!(!host.hold_use(5, 21_790, (3, 0)), "a monk's own tome");
        assert!(host.hold_use(5, 21_790, (1, 2)), "held");
        host.prompt_frame(&mut tree, Some(9), 2);
        let ok = host
            .prompt
            .as_ref()
            .and_then(|b| b.button(dlg_msg::SLOT_YES))
            .expect("the prompt's OK");
        host.unlocked_professions = Some(1 << 3);
        assert!(host.on_notify(&mut tree, Notify::Activated(ok)));
        host.prompt_frame(&mut tree, Some(9), 2);
        assert_eq!(
            host.take_orders(),
            [GameOrder::SetProfessionSecondary {
                agent: 9,
                profession: 3
            }]
        );
        assert!(host.take_uses().is_empty(), "waits for the secondary");
        host.prompt_frame(&mut tree, Some(9), 3);
        assert_eq!(host.take_uses(), [5]);
        assert!(
            !host.hold_use(5, 21_790, (1, 2)),
            "the let-go use passes once"
        );
    }

    struct Monks;

    impl SkillRows for Monks {
        /// Skill 12 is Factions' (chapter 2), the rest core.
        fn row(&self, skill: SkillId) -> Option<SkillRow> {
            Some(SkillRow {
                profession: 3,
                campaign: if skill.0 == 12 { 2 } else { 0 },
                ..SkillRow::default()
            })
        }

        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }
}
