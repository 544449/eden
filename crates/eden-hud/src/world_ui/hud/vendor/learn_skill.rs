//! The skill trainer's page (`eden_client::vendor::learn_skill`) in the
//! window of `eden_ui::game::vendor::unlock_skill`.
//!
//! The skills arrive in `224` before the page: `203 {10}` hands them over and
//! opens the window. Buy sends `CtoS 59 InteractResponse` (a **real send**
//! that spends the character's gold and a skill point), once per click, one
//! tracing line each. `220` (the skill learned) and `198 {10}` answer it.
//! Goodbye, the close box and a change of the character's professions close the
//! window; nothing is sent.
//!
//! Eden-original glue; the rules are `eden_client::vendor::learn_skill`'s.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::game_order::GameOrder;
use eden_client::player_stats::STATS;
use eden_client::skill::{SkillData, SkillId};
use eden_client::skillbar::data::SkillRows;
use eden_client::skills_window::grouping::{GroupName, Grouping};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_client::vendor::learn_skill::{self as rules, LearnSkillPage, Training};
use eden_client::vendor::unlock_skill as us;
use eden_feeds::wire_release::release_all;
use eden_ui::game::skills_window::ViewMode;
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::vendor::unlock_skill::{
    GroupRows, RowView, UnlockSkillNotify, UnlockSkillView, UnlockSkillWindow,
};
use eden_ui::game::{Notify, Resources, Tree, UiSound};

use super::super::skill_capture::NoRows;
use super::unlock_skill::{
    HeadingWires, card_view, compose_heading, group_heading, skill_view, take_wires,
};

/// What the page reads of the character.
#[derive(Clone, Debug, Default)]
pub(super) struct TrainerInputs {
    /// The exe's skill table.
    pub(super) table: Option<SkillData>,
    /// The skills the character knows.
    pub(super) known: BTreeSet<SkillId>,
    /// The character's stats.
    pub(super) stats: Option<[i32; STATS]>,
    /// Its professions, the second 0 for none.
    pub(super) professions: Option<(u8, u8)>,
    /// The map lists `PvP` versions.
    pub(super) pvp: bool,
    /// The character is in Reforged Mode.
    pub(super) reforged: bool,
}

/// The page, its window and its orders.
#[derive(Debug, Default)]
pub(super) struct LearnSkillHost {
    /// `203`'s list, until the next frame makes the page of it.
    words: Option<Vec<u32>>,
    page: Option<LearnSkillPage>,
    window: Option<UnlockSkillWindow>,
    inputs: TrainerInputs,
    /// GWToolbox's `hide_known_skills`, for the next page.
    hide_known: bool,
    /// The professions the page opened with.
    professions: Option<(u8, u8)>,
    gold: u32,
    /// A shot's gold: it keeps its own inputs.
    shot_gold: Option<u32>,
    pending_error: Option<u32>,
    sounds: Vec<u32>,
    orders: Vec<GameOrder>,
    dirty: bool,
    sort_method: u32,
    view_mode: ViewMode,
    /// The closed groups, by `(sort method, group code)`; kept across dialogs.
    closed_groups: BTreeSet<(u32, u32)>,
    group_wires: HeadingWires,
    stale_wires: Vec<WireHandle>,
    /// The rows' and groups' names by string id, to sort by.
    names: BTreeMap<u32, String>,
    /// The string store's epoch [`Self::names`] are of.
    names_epoch: u32,
}

impl LearnSkillHost {
    /// The row under the pointer: its skill and frame, for the skill tip.
    pub(super) fn hovered_skill(
        &self,
        tree: &Tree,
    ) -> Option<(eden_client::skill::SkillId, eden_ui::game::FrameId)> {
        self.window.as_ref()?.hovered_skill(tree)
    }

    fn rows(&self) -> &dyn SkillRows {
        self.inputs.table.as_ref().map_or(&NoRows, |r| r)
    }

    /// `203 ServiceLearnSkill {10}` over the gathered `words`: a new page.
    pub(super) fn open(&mut self, words: Vec<u32>) {
        tracing::info!(skills = words.len(), "skill trainer page (StoC 203)");
        self.drop_page();
        self.words = Some(words);
    }

    /// The page is up or about to be: it reads [`Self::set_inputs`].
    pub(super) const fn wants_inputs(&self) -> bool {
        (self.words.is_some() || self.page.is_some()) && self.shot_gold.is_none()
    }

    /// GWToolbox's `hide_known_skills`.
    pub(super) const fn set_hide_known(&mut self, on: bool) {
        self.hide_known = on;
    }

    /// The character, before [`Self::frame`].
    pub(super) fn set_inputs(&mut self, inputs: TrainerInputs) {
        let was = &self.inputs;
        if was.stats != inputs.stats
            || was.reforged != inputs.reforged
            || was.table.is_none() != inputs.table.is_none()
        {
            self.dirty = true;
        }
        self.inputs = inputs;
        if let (Some(was), Some(now)) = (self.professions, self.inputs.professions)
            && was != now
        {
            self.drop_page();
        }
    }

    /// Stat `at`, 0 while unknown.
    fn stat(&self, at: usize) -> u32 {
        self.inputs
            .stats
            .and_then(|s| s.get(at).copied())
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0)
    }

    /// What the next skill costs the character.
    fn cost(&self) -> Training {
        let points = self.stat(rules::POINTS_STAT);
        let total = self.stat(rules::TOTAL_POINTS_STAT);
        Training::new(
            rules::training_cost(total, points, self.inputs.reforged),
            points,
            self.gold,
        )
    }

    /// `220`: the character learned `skill`.
    pub(super) fn on_learned(&mut self, skill: u32) {
        let table = self.inputs.table.clone();
        let rows: &dyn SkillRows = table.as_ref().map_or(&NoRows, |r| r);
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if let Some(sound) = page.on_learned(rows, skill) {
            tracing::info!(skill, "skill trainer: StoC 220, the bought skill");
            self.sounds.push(sound);
        }
        self.dirty = true;
    }

    /// `198` for service 10: the box.
    pub(super) fn on_error(&mut self, error: u32) {
        if let Some(page) = self.page.as_mut() {
            tracing::warn!(error, "skill trainer: StoC 198 ServiceError");
            self.pending_error = Some(page.on_error(error));
            self.dirty = true;
        }
    }

    /// The page goes (Goodbye, another service, world input, a new instance).
    pub(super) fn drop_page(&mut self) {
        self.words = None;
        self.page = None;
        self.professions = None;
        self.pending_error = None;
        self.sounds.clear();
        self.stale_wires.extend(take_wires(&mut self.group_wires));
        self.dirty = true;
    }

    /// A shot page's end.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        self.shot_gold = None;
        self.drop_page();
        self.close_window(tree);
    }

    /// The shot: a page of `words` for an invented character with `gold`,
    /// `select` chosen.
    pub(super) fn open_shot(
        &mut self,
        words: Vec<u32>,
        inputs: TrainerInputs,
        gold: u32,
        select: Option<u32>,
    ) {
        self.open(words);
        self.inputs = inputs;
        self.shot_gold = Some(gold);
        self.build_page();
        if let (Some(page), Some(skill)) = (self.page.as_mut(), select) {
            page.select(skill);
        }
    }

    fn close_window(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The page of [`Self::words`], once.
    fn build_page(&mut self) {
        let Some(words) = self.words.take() else {
            return;
        };
        let known = |s| self.inputs.known.contains(&SkillId(s));
        self.page = Some(LearnSkillPage::new(
            &words,
            self.rows(),
            known,
            self.inputs.pvp,
            self.hide_known,
        ));
        self.professions = self.inputs.professions;
        self.dirty = true;
    }

    /// A string's text as far as it is known, for the order.
    fn name_of(&self, id: u32) -> &str {
        self.names.get(&id).map_or("", String::as_str)
    }

    /// The list: the groups by sort key, name and code, their rows by name.
    fn groups<'p>(&self, page: &'p LearnSkillPage) -> Vec<(Grouping, Vec<&'p us::Entry>)> {
        let table = self.inputs.table.as_ref();
        let mut groups = us::skill_groups(page.entries(), table, self.sort_method);
        let rows = self.rows();
        for (_, entries) in &mut groups {
            entries.sort_by_key(|e| {
                let id = rows.row(SkillId(e.skill)).map_or(0, |r| r.name);
                (self.name_of(id), e.skill)
            });
        }
        groups.sort_by_key(|(g, _)| {
            let name = match g.name {
                GroupName::Id(id) => self.name_of(id),
                // Numbers: the code orders them.
                GroupName::Numbered { .. } | GroupName::Nested { .. } | GroupName::Mixed { .. } => {
                    ""
                }
            };
            (g.sort_key, name, g.code)
        });
        groups
    }

    /// Asks for the names [`Self::groups`] sorts by; one that lands re-sorts
    /// the list.
    fn collect_names(&mut self, res: &mut Resources) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let strings = res.strings();
        let epoch = strings.epoch();
        if self.names_epoch != epoch {
            self.names_epoch = epoch;
            self.names.clear();
        }
        let rows = self.rows();
        let mut wanted: BTreeSet<u32> = page
            .entries()
            .iter()
            .filter_map(|e| rows.row(SkillId(e.skill)).map(|r| r.name))
            .collect();
        let table = self.inputs.table.as_ref();
        for (g, _) in us::skill_groups(page.entries(), table, self.sort_method) {
            if let GroupName::Id(id) = g.name {
                wanted.insert(id);
            }
        }
        for id in wanted {
            if self.names.contains_key(&id) {
                continue;
            }
            if let StringState::Ready(text) = strings.get(StringKey::Id(id)) {
                self.names.insert(id, plain_text(&text).to_lowercase());
                self.dirty = true;
            }
        }
    }

    /// The view of `page`.
    fn view(&self, page: &LearnSkillPage, title: StringKey) -> UnlockSkillView {
        let table = self.inputs.table.as_ref();
        let blank = StringKey::Id(us::text::BLANK);
        let list_title = self
            .professions
            .and_then(|(primary, secondary)| {
                let (template, names) = rules::list_title(
                    eden_client::profession_string_id(primary)?,
                    (secondary != 0)
                        .then(|| eden_client::profession_string_id(secondary))
                        .flatten(),
                );
                StringKey::nested(template, &names)
            })
            .unwrap_or(blank);
        UnlockSkillView {
            title,
            balance: blank,
            profession: None,
            list_title,
            groups: self
                .groups(page)
                .into_iter()
                .map(|(g, entries)| GroupRows {
                    key: g.code,
                    heading: group_heading(&g, entries.len(), &self.group_wires),
                    open: !self.closed_groups.contains(&(self.sort_method, g.code)),
                    rows: entries
                        .into_iter()
                        .map(|e| RowView {
                            skill: skill_view(table, e.skill),
                            selected: page.selected() == Some(e.skill),
                            status: us::card_tag(e.flags).map(StringKey::Id),
                        })
                        .collect(),
                })
                .collect(),
            card: card_view(table, page.entries(), page.selected()),
            cost: None,
            buy_enabled: page.buy_enabled(self.cost()),
            tabs: vec![rules::text::CAPTION],
            active_tab: 0,
            item: None,
            hero: None,
            sort_method: self.sort_method,
            view_mode: self.view_mode,
        }
    }

    /// The window follows the page; `title` is the NPC's name.
    pub(super) fn frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        service: &mut StringService,
        title: StringKey,
        gold: u32,
    ) {
        release_all(service, self.stale_wires.drain(..));
        let gold = self.shot_gold.unwrap_or(gold);
        if self.gold != gold {
            self.gold = gold;
            self.dirty = true;
        }
        self.build_page();
        let Some(page) = self.page.as_ref() else {
            self.close_window(tree);
            return;
        };
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            return;
        }
        let table = self.inputs.table.as_ref();
        for (g, entries) in us::skill_groups(page.entries(), table, self.sort_method) {
            compose_heading(&g, entries.len(), &mut self.group_wires, service);
        }
        let view = self.view(page, title);
        let cost = self.cost();
        let w = match self.window.take() {
            Some(mut w) => {
                w.update_trainer(tree, &view, cost);
                w
            }
            None => UnlockSkillWindow::open_trainer(tree, forms, &view, cost),
        };
        let w = self.window.insert(w);
        for file_id in self.sounds.drain(..) {
            w.play(tree, UiSound { file_id });
        }
        if let Some(text) = self.pending_error.take() {
            w.show_error(tree, text);
        }
    }

    /// The open window's sizes, and the names its list sorts by.
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
            self.collect_names(res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            UnlockSkillNotify::Pass(_) => return false,
            // The trainer's window has no such parts.
            UnlockSkillNotify::Consumed
            | UnlockSkillNotify::Profession(_)
            | UnlockSkillNotify::Tab(_)
            | UnlockSkillNotify::Item(_)
            | UnlockSkillNotify::Hero(_) => {}
            UnlockSkillNotify::Row(skill) => {
                if let Some(page) = self.page.as_mut() {
                    page.select(skill);
                }
            }
            UnlockSkillNotify::ToggleGroup(code) => {
                let key = (self.sort_method, code);
                if !self.closed_groups.remove(&key) {
                    self.closed_groups.insert(key);
                }
            }
            UnlockSkillNotify::SortPicked(method) => self.sort_method = method,
            UnlockSkillNotify::ViewPicked(mode) => self.view_mode = mode,
            UnlockSkillNotify::Buy => self.buy(),
            UnlockSkillNotify::Exit => {
                self.drop_page();
                self.close_window(tree);
            }
        }
        self.dirty = true;
        true
    }

    /// Buy: the selected skill's order, when the page allows it.
    fn buy(&mut self) {
        let cost = self.cost();
        let table = self.inputs.table.clone();
        let rows: &dyn SkillRows = table.as_ref().map_or(&NoRows, |r| r);
        if let Some(option) = self.page.as_mut().and_then(|p| p.buy(rows, cost)) {
            tracing::info!(
                option,
                gold = cost.gold,
                "skill trainer: CtoS 59 InteractResponse sent (buy)"
            );
            self.orders.push(GameOrder::InteractResponse { option });
        }
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::ItemOrder;
    use eden_client::inventory::naming::NoTables;
    use eden_client::skill::SkillRecord;
    use eden_client::vendor::service;
    use eden_feeds::inventory_feed::InventoryHost;
    use eden_link::game::{CharacterMisc, ItemMessage, SkillMessage, TransactionEvent, WordList};

    use super::super::VendorHost;
    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    /// Skills 0..8 (**invented**), named 100 and up, none aliased.
    fn table() -> SkillData {
        let records = (0..8)
            .map(|id| SkillRecord {
                id: SkillId(id),
                name_id: id.saturating_add(100),
                pvp_alias: 999,
                ..SkillRecord::default()
            })
            .collect();
        SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new())
    }

    /// A character that knows skill 5, with `points` skill points left of 6.
    fn inputs(points: i32) -> TrainerInputs {
        let mut stats = [0; STATS];
        stats[rules::POINTS_STAT] = points;
        stats[rules::TOTAL_POINTS_STAT] = 6;
        TrainerInputs {
            table: Some(table()),
            known: BTreeSet::from([SkillId(5)]),
            stats: Some(stats),
            professions: Some((1, 0)),
            ..TrainerInputs::default()
        }
    }

    fn begin() -> ItemMessage {
        ItemMessage::Service(CharacterMisc::ServiceBegin { agent: 3 })
    }

    fn event(event: TransactionEvent, transaction: u8) -> ItemMessage {
        ItemMessage::Service(CharacterMisc::Transaction { event, transaction })
    }

    fn list(skills: Vec<u32>) -> SkillMessage {
        SkillMessage::List { kind: 0, skills }
    }

    /// `196`, `224`, `203` into `host`.
    fn talk(host: &mut VendorHost) {
        host.pump(&begin());
        host.pump_skills(&[list(vec![5, 6 | rules::UNLOCKED_BIT, 7])]);
        host.pump(&event(TransactionEvent::ServiceLearnSkill, rules::SERVICE));
    }

    fn frame(tree: &mut Tree, host: &mut VendorHost) {
        host.frame(
            tree,
            None,
            &mut StringService::unavailable(),
            &InventoryHost::default(),
            |_| None,
            &NoTables,
        );
    }

    /// The trainer's messages open its page over the skills sent before it:
    /// the known one marked, the first chosen, the Priest's window closed; the
    /// next page opened gets none of them. **Fails if** `203` is dropped, the
    /// skills go to the Priest's page, or they stay for the next merchant's.
    #[test]
    fn the_trainer_s_messages_open_its_page() {
        let mut t = tree();
        let mut host = VendorHost::default();
        talk(&mut host);
        host.learn.set_inputs(inputs(1));
        frame(&mut t, &mut host);
        assert!(host.learn.window.is_some());
        assert!(!host.unlock.is_open());
        let page = host.learn.page.as_ref().expect("the page");
        let rows: Vec<_> = page.entries().iter().map(|e| (e.skill, e.flags)).collect();
        assert_eq!(
            rows,
            [(5, rules::FLAGS_KNOWN), (6, rules::FLAG_UNLOCKED), (7, 0)]
        );
        assert_eq!(page.selected(), Some(5));
        let view = host.learn.view(page, StringKey::Id(3));
        let status = |k: usize| view.groups[0].rows[k].status;
        assert_eq!(status(0), Some(StringKey::Id(0x387)));
        assert_eq!(status(1), Some(StringKey::Id(0x388)));
        assert_eq!(status(2), None);
        assert!(!view.buy_enabled, "known");

        // The Priest's list after it holds only its own skills.
        host.pump_skills(&[
            list(vec![2]),
            SkillMessage::ListFinalize {
                transaction: us::SERVICE,
            },
        ]);
        host.pump(&begin());
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: us::SERVICE,
            value: 0,
        }));
        frame(&mut t, &mut host);
        assert!(host.learn.window.is_none(), "replaced");
        assert_eq!(host.unlock.skills(), [2]);
        // The merchant's page after that has no skills in its stock.
        host.pump(&begin());
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceInventory {
            transaction: service::BUY,
            bits: 1.0_f32.to_bits(),
        }));
        assert_eq!(host.session.pages().len(), 1);
        assert!(host.session.pages().iter().all(|p| p.items.is_empty()));
    }

    /// `133` ends a list for the Priest's items: none of it is in the next
    /// merchant's stock. **Fails if** the finalize leaves the gathered ids.
    #[test]
    fn a_finalized_item_list_is_not_the_next_merchant_s() {
        let mut host = VendorHost::default();
        host.pump(&ItemMessage::Service(CharacterMisc::Words {
            list: WordList::ItemList,
            words: vec![0x51, 0x52],
        }));
        host.pump(&event(TransactionEvent::ItemListFinalize, us::UNLOCK_ITEM));
        host.pump(&begin());
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceInventory {
            transaction: service::BUY,
            bits: 1.0_f32.to_bits(),
        }));
        assert_eq!(host.session.pages().len(), 1);
        assert!(host.session.pages().iter().all(|p| p.items.is_empty()));
    }

    /// Another transaction's `203` opens nothing. **Fails if** the service is
    /// not looked at.
    #[test]
    fn a_203_for_another_service_opens_nothing() {
        let mut host = VendorHost::default();
        host.pump(&event(TransactionEvent::ServiceLearnSkill, 1));
        assert!(!host.learn.wants_inputs());
    }

    /// Buy sends `CtoS 59 {0x0a000000 | skill}` once and waits for `220`,
    /// which marks the row, or `198`; without a skill point or the gold nothing
    /// is sent. **Fails if** a second click sends again, or a character short
    /// of the cost can buy.
    #[test]
    fn buy_sends_one_order_and_waits() {
        let mut t = tree();
        let mut host = LearnSkillHost::default();
        host.open(vec![5, 6]);
        host.set_inputs(inputs(1));
        let show = |host: &mut LearnSkillHost, t: &mut Tree, gold| {
            host.frame(
                t,
                None,
                &mut StringService::unavailable(),
                StringKey::Id(3),
                gold,
            );
            host.window.as_ref().map(UnlockSkillWindow::buy_button)
        };
        let buy = show(&mut host, &mut t, 99).expect("open");
        let click = |host: &mut LearnSkillHost, t: &mut Tree| {
            host.on_notify(t, Notify::Activated(buy));
            host.take_orders()
        };
        assert!(click(&mut host, &mut t).is_empty(), "known");
        host.page.as_mut().expect("open").select(6);
        host.dirty = true;
        // Five skills bought before: 100 gold.
        show(&mut host, &mut t, 99);
        assert!(click(&mut host, &mut t).is_empty(), "a gold short");
        host.set_inputs(inputs(0));
        show(&mut host, &mut t, 1_000);
        assert!(click(&mut host, &mut t).is_empty(), "no skill point");
        host.set_inputs(inputs(1));
        show(&mut host, &mut t, 100);
        let order = GameOrder::InteractResponse {
            option: 0x0a00_0006,
        };
        assert_eq!(click(&mut host, &mut t), [order]);
        assert!(click(&mut host, &mut t).is_empty(), "waiting");
        host.on_error(1);
        show(&mut host, &mut t, 100);
        assert_eq!(click(&mut host, &mut t), [order], "after the error");
        host.on_learned(6);
        show(&mut host, &mut t, 1_000);
        assert!(click(&mut host, &mut t).is_empty(), "known now");
        assert!(host.window.is_some(), "the window stays");
    }

    /// The merchant host passes Buy's order on. **Fails if** the trainer's
    /// orders are not taken.
    #[test]
    fn the_host_hands_the_order_on() {
        let mut host = VendorHost::default();
        host.learn
            .orders
            .push(GameOrder::InteractResponse { option: 1 });
        assert!(matches!(
            host.take_orders().as_slice(),
            [ItemOrder::Game(GameOrder::InteractResponse { option: 1 })]
        ));
    }

    /// The close box and a change of professions close the window, and nothing
    /// is sent. **Fails if** the page outlives either.
    #[test]
    fn the_close_box_and_a_new_profession_close_it() {
        let mut t = tree();
        for by_box in [true, false] {
            let mut host = VendorHost::default();
            talk(&mut host);
            host.learn.set_inputs(inputs(1));
            frame(&mut t, &mut host);
            let window = host.learn.window.as_ref().map(|w| w.window).expect("open");
            if by_box {
                assert!(host.on_notify(&mut t, Notify::CloseClicked(window)));
            } else {
                host.learn.set_inputs(TrainerInputs {
                    professions: Some((1, 2)),
                    ..inputs(1)
                });
                frame(&mut t, &mut host);
            }
            assert!(host.learn.window.is_none(), "by the box: {by_box}");
            assert_eq!(host.take_orders(), []);
        }
    }

    /// Rows and groups follow their names, not their ids; an unknown name comes
    /// first. **Fails if** the list keeps the trainer's order.
    #[test]
    fn the_rows_follow_their_names() {
        let mut host = LearnSkillHost::default();
        host.open(vec![5, 6, 7]);
        host.set_inputs(inputs(1));
        host.build_page();
        host.names = [(105, "c"), (106, "a"), (107, "b")]
            .map(|(id, n)| (id, n.to_owned()))
            .into();
        let page = host.page.as_ref().expect("the page");
        let order: Vec<u32> = host
            .groups(page)
            .iter()
            .flat_map(|(_, rows)| rows.iter().map(|e| e.skill))
            .collect();
        assert_eq!(order, [6, 7, 5]);
    }
}
