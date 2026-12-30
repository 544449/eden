//! The Priest of Balthazar's skill unlock page
//! (`eden_client::vendor::unlock_skill`, `eden_ui::game::vendor::unlock_skill`):
//! the first `195 ServiceBasic {14 | 15 | 16}` opens the window on its page,
//! the later ones add tabs; `224` / `225` from the skill feed fill
//! it (`WorldUi::pump_skills`); Buy and a profession click send `CtoS 59
//! InteractResponse` (**real sends**, one tracing line each, as the
//! merchant's); `204` / `198` for service 16 answer a Buy.
//!
//! The account's feature rows (`15`) and skill unlocks (`28`) come on the
//! item feed (`ItemMessage::Account`): the rows give the free uses
//! (`FeatureTable::uses`: a free cost reads the free text, gold, Buy on),
//! and an unlock not silent re-marks its row. The table outlives the page, as
//! the account context's.
//!
//! Eden-original glue; the rules are `eden_client::vendor::unlock_skill`'s.

use eden_client::game_order::GameOrder;
use eden_client::inventory::naming::ItemTables;
use eden_client::skill::SkillData;
use eden_client::skillbar::SkillId;
use eden_client::skillbar::data::SkillRows;
use eden_client::skills_window::grouping::{GroupName, Grouping};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::ui_strings::StringService;
use eden_client::ui_strings::WireHandle;
use eden_client::vendor::unlock_skill::{
    self as us, FeatureTable, SkillList, SkillListGather, UnlockSkillPage,
};
use eden_feeds::wire_release::release_all;
use eden_link::game::{MiscMessage, SkillMessage};
use eden_ui::game::skills_window::SkillView;
use eden_ui::game::skills_window::card::CardView;
use eden_ui::game::vendor::unlock_hero::UnlockHeroView;
use eden_ui::game::vendor::unlock_item::UnlockItemView;
use eden_ui::game::vendor::unlock_skill::{
    CostView, GroupRows, RowView, UnlockSkillNotify, UnlockSkillView, UnlockSkillWindow,
};

/// What the item page reads each frame.
pub(super) struct ItemInputs<'a> {
    /// Names and descriptions.
    pub(super) service: &'a mut StringService,
    /// The item store.
    pub(super) inventory: &'a eden_feeds::inventory_feed::InventoryHost,
    /// The naming tables.
    pub(super) tables: &'a dyn ItemTables,
}
use super::super::skill_capture::NoRows;
use eden_ui::game::{Notify, Resources, Tree, UiSound};

/// A row to scroll to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reveal {
    Skill(u32),
    Hero(u16),
}

/// The composed headings of the groups whose names are no plain string id
/// (energy, recharge, …), by their units.
pub(super) type HeadingWires = std::collections::BTreeMap<Vec<u16>, StringKey>;

/// `skill` as a list row or the card shows it.
pub(super) fn skill_view(data: Option<&SkillData>, skill: u32) -> SkillView {
    let rows: &dyn SkillRows = data.map_or(&NoRows, |r| r);
    SkillView {
        skill: SkillId(skill),
        row: rows.row(SkillId(skill)).unwrap_or_default(),
        energy: data
            .and_then(|d| d.energy_cost(SkillId(skill)))
            .unwrap_or(0),
        icon: rows.icon_file(SkillId(skill), false, false),
        locked: false,
    }
}

/// The skill card of the selection: its tag by the entry's flags, its
/// description the skill's range form.
pub(super) fn card_view(
    data: Option<&SkillData>,
    entries: &[us::Entry],
    selected: Option<u32>,
) -> Option<CardView> {
    let skill = selected?;
    let flags = entries
        .iter()
        .find(|e| e.skill == skill)
        .map_or(0, |e| e.flags);
    Some(CardView {
        skill: skill_view(data, skill),
        tag: us::card_tag(flags).map(StringKey::Id),
        description: StringKey::Description(eden_client::skill::DescriptionKey {
            skill: eden_client::skill::SkillId(skill),
            kind: eden_client::skill::DescriptionKind::Range,
            ctx: eden_client::skill::DescribeContext::default(),
        }),
    })
}

/// The heading of group `g` of `len` rows ("Air Magic (8 Skills)").
pub(super) fn group_heading(g: &Grouping, len: usize, wires: &HeadingWires) -> StringKey {
    let count = u32::try_from(len).unwrap_or(u32::MAX);
    let name = g.name.id();
    let heading = match g.name {
        GroupName::Id(_) => StringKey::nested_numbered(
            eden_client::skills_window::text::GROUP_HEADING,
            &[name],
            count,
        ),
        _ => g
            .name
            .heading_units(eden_client::skills_window::text::GROUP_HEADING, count)
            .and_then(|u| wires.get(&u).copied()),
    };
    heading.unwrap_or(StringKey::Id(name))
}

/// Composes `g`'s heading into `wires` when [`group_heading`] cannot name it
/// by id (the Skills window's `compose_groups`).
pub(super) fn compose_heading(
    g: &Grouping,
    len: usize,
    wires: &mut HeadingWires,
    service: &mut StringService,
) {
    if matches!(g.name, GroupName::Id(_)) {
        return;
    }
    let count = u32::try_from(len).unwrap_or(u32::MAX);
    let Some(units) = g
        .name
        .heading_units(eden_client::skills_window::text::GROUP_HEADING, count)
    else {
        return;
    };
    if wires.contains_key(&units) {
        return;
    }
    if let Some(wire) = eden_client::guild_window::seal(units.clone()) {
        let key = StringKey::Wire(service.submit_wire(wire));
        wires.insert(units, key);
    }
}

/// A dropped page's heading handles, to release.
pub(super) fn take_wires(wires: &mut HeadingWires) -> Vec<WireHandle> {
    std::mem::take(wires)
        .into_values()
        .filter_map(|k| match k {
            StringKey::Wire(h) => Some(h),
            _ => None,
        })
        .collect()
}

/// The Priest's dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Dialog {
    /// No window.
    #[default]
    Closed,
    /// Its window shows; a service offered now adds a tab.
    Open,
    /// `196` began another dialog: the window stays until that one's first
    /// page replaces it.
    Ended,
}

/// The page, its window and the skill lists gathering.
#[derive(Debug, Default)]
pub(super) struct UnlockSkillHost {
    dialog: Dialog,
    page: Option<UnlockSkillPage>,
    window: Option<UnlockSkillWindow>,
    gather: SkillListGather,
    /// This frame's list of service 16: the skill feed is pumped before the
    /// `195` that opens its page, so [`Self::open`] takes it.
    early: Option<SkillList>,
    /// The skill a Buy was sent for, while it stays selected.
    bought: Option<u32>,
    /// A skill row or hero the page selected itself, to scroll to.
    reveal: Option<Reveal>,
    /// The exe's skill table (the skill table).
    rows: Option<SkillData>,
    /// character stat 0xb.
    balance: u32,
    /// The controlled agent's primary profession.
    primary: Option<u8>,
    /// A service error for the next frame's box.
    pending_error: Option<u32>,
    /// The list's closed groups, by `(sort method, group code)`;
    /// all open by default. Kept across dialogs and per method,
    /// as the client keeps them.
    closed_groups: std::collections::BTreeSet<(u32, u32)>,
    /// The services the NPC offered since its `196`, in arrival
    /// order (each a tab of the dialog: 14, 15, 16 for the Priest).
    offers: Vec<u8>,
    dirty: bool,
    orders: Vec<GameOrder>,
    sounds: Vec<u32>,
    /// The account's feature rows: the free uses.
    features: FeatureTable,
    /// GWToolbox's `hide_known_skills`.
    hide_known: bool,
    /// The item page (service 15).
    item: super::unlock_item::UnlockItemHost,
    /// The hero page (service 14).
    hero: super::unlock_hero::UnlockHeroHost,
    /// The shown page's service (0: the skill page).
    active: u8,
    /// The list's sort method (session memory, as the Skills
    /// window's) and view mode.
    sort_method: u32,
    view_mode: eden_ui::game::skills_window::ViewMode,
    /// The composed headings of groups whose names are not a
    /// plain string id (energy, recharge, …), by their units.
    group_wires: HeadingWires,
    /// [`Self::group_wires`]' handles of a dropped page, released
    /// at the next frame that has the string service.
    stale_wires: Vec<WireHandle>,
}

impl UnlockSkillHost {
    fn rows(&self) -> &dyn SkillRows {
        self.rows.as_ref().map_or(&NoRows, |r| r)
    }

    /// `195 ServiceBasic {16}`: a page with the primary's button checked
    /// (a new session's window replaces the old).
    pub(super) fn open(&mut self) {
        tracing::info!("skill unlock page (StoC 195, service 16)");
        let mut page = UnlockSkillPage::new(self.primary);
        page.set_hide_known(self.hide_known);
        if let Some(list) = self.early.take() {
            page.on_list(&list, self.rows());
        }
        self.page = Some(page);
        self.bought = None;
        self.pending_error = None;
        self.dialog = Dialog::Open;
        if !self.has_page(self.active) {
            self.active = us::SERVICE;
        }
        self.dirty = true;
    }

    /// `196 ServiceBegin`: the next service offered opens a new dialog.
    pub(super) fn begin_offers(&mut self) {
        if self.dialog == Dialog::Open {
            self.dialog = Dialog::Ended;
        }
    }

    /// `195 ServiceBasic {14 | 15 | 16}`: the service's tab (one page per
    /// service message). The dialog's first opens the window and is the page
    /// shown (`true`); a later one only adds its tab.
    pub(super) fn offer(&mut self, service: u8) -> bool {
        let first = self.dialog != Dialog::Open;
        if first {
            self.drop_page();
            self.dialog = Dialog::Open;
            self.active = service;
        }
        if !self.offers.contains(&service) {
            self.offers.push(service);
        }
        if service == eden_client::vendor::unlock_item::SERVICE {
            self.item.offer();
        }
        if service == eden_client::vendor::unlock_hero::SERVICE {
            self.hero.offer();
        }
        self.dirty = true;
        first
    }

    /// Another page took the list the skills gather in.
    pub(super) fn drop_gathered(&mut self) {
        self.gather.drop_a();
    }

    /// `132 ItemList` for the item page.
    pub(super) fn gather_items(&mut self, ids: &[u32]) {
        self.item.gather(ids);
    }

    /// `133 ItemListFinalize {transaction}`.
    pub(super) fn finalize_items(&mut self, transaction: u8) {
        if self.item.finalize(transaction) {
            self.dirty = true;
        }
    }

    /// `206 ServiceUnlockUpdate {old, new}`.
    pub(super) fn replace_item(&mut self, old: u32, new: u32) {
        if self.item.replace(old, new) {
            self.dirty = true;
        }
    }

    /// `120 HeroList`.
    pub(super) fn hero_list(&mut self, heroes: &[eden_link::game::HeroListEntry]) {
        if self.hero.on_list(heroes) {
            self.dirty = true;
        }
    }

    /// `204` for service 14.
    pub(super) fn on_hero_success(&mut self) {
        let before = self.hero.selected();
        if self.hero.on_success() {
            let now = self
                .hero
                .selected()
                .filter(|_| self.hero.selected() != before);
            self.reveal = now.map(Reveal::Hero);
            self.dirty = true;
        }
    }

    /// `198` for service 14.
    pub(super) fn on_hero_error(&mut self, error: u32) {
        if self.hero.on_error(error) {
            self.dirty = true;
        }
    }

    /// The shot: the hero page shown, `hero` selected.
    pub(super) fn show_heroes_for_shot(&mut self, hero: u16) {
        self.active = eden_client::vendor::unlock_hero::SERVICE;
        self.hero.select_for_shot(hero);
        self.dirty = true;
    }

    /// `204` for service 15.
    pub(super) fn on_item_success(&mut self) {
        if self.item.on_success() {
            self.dirty = true;
        }
    }

    /// `198` for service 15.
    pub(super) fn on_item_error(&mut self, error: u32) {
        if self.item.on_error(error) {
            self.dirty = true;
        }
    }

    /// The item page's Unlock orders.
    pub(super) fn take_transacts(&mut self) -> Vec<eden_client::vendor::TransactCommand> {
        self.item.take_orders()
    }

    /// The services with a tab, in order.
    fn tab_services(&self) -> Vec<u8> {
        self.offers
            .iter()
            .copied()
            .filter(|&s| us::tab_caption(s).is_some())
            .collect()
    }

    /// The shown page's service.
    /// The hero card's doll while the window shows the hero page.
    pub(super) fn hero_dolls(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        if self.window.is_some()
            && self.shown_service() == eden_client::vendor::unlock_hero::SERVICE
        {
            self.hero.dolls()
        } else {
            Vec::new()
        }
    }

    /// The hero card doll's subject (see [`Self::hero_dolls`]).
    pub(super) fn hero_doll_kind(
        &self,
        viewport: eden_ui::game::ViewportId,
    ) -> Option<eden_client::agent_model::AgentKind> {
        if self.window.is_some()
            && self.shown_service() == eden_client::vendor::unlock_hero::SERVICE
        {
            self.hero.doll_kind(viewport)
        } else {
            None
        }
    }

    fn shown_service(&self) -> u8 {
        if self.has_page(self.active) {
            self.active
        } else {
            us::SERVICE
        }
    }

    /// Whether `service`'s page is built.
    fn has_page(&self, service: u8) -> bool {
        match service {
            us::SERVICE => self.page.is_some(),
            eden_client::vendor::unlock_item::SERVICE => self.item.has_page(),
            eden_client::vendor::unlock_hero::SERVICE => self.hero.has_page(),
            _ => false,
        }
    }

    /// GWToolbox's `hide_known_skills`, for the rows added from
    /// now on (as its hook blocks each add).
    pub(super) fn set_hide_known(&mut self, on: bool) {
        self.hide_known = on;
        if let Some(page) = self.page.as_mut() {
            page.set_hide_known(on);
        }
    }

    /// The window (tests).
    #[cfg(test)]
    pub(super) const fn window(&self) -> Option<&UnlockSkillWindow> {
        self.window.as_ref()
    }

    /// The item page's selection (tests).
    #[cfg(test)]
    pub(super) fn item_selected(&self) -> Option<u32> {
        self.item.selected()
    }

    /// The shot: the item page shown, `item` selected.
    pub(super) fn show_items_for_shot(&mut self, item: u32) {
        self.active = eden_client::vendor::unlock_item::SERVICE;
        self.item.select_for_shot(item);
        self.dirty = true;
    }

    /// Whether the dialog is up (tests).
    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.dialog != Dialog::Closed
    }

    /// The skill page's list (tests).
    #[cfg(test)]
    pub(super) fn skills(&self) -> Vec<u32> {
        self.page
            .iter()
            .flat_map(|p| p.entries().iter().map(|e| e.skill))
            .collect()
    }

    /// The account unlock's remaining uses for `unlock` (tests).
    #[cfg(test)]
    pub(super) fn uses(&self, unlock: u32) -> u32 {
        self.features.uses(unlock)
    }

    /// The dialog's pages go (Exit, a merchant session, world input, a new
    /// instance).
    pub(super) fn drop_page(&mut self) {
        self.dialog = Dialog::Closed;
        self.page = None;
        self.offers.clear();
        self.bought = None;
        self.reveal = None;
        self.pending_error = None;
        self.stale_wires.extend(take_wires(&mut self.group_wires));
        self.item.reset();
        self.hero.reset();
        self.active = 0;
        self.dirty = true;
    }

    /// A shot page's end: the page dropped and its window closed.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        self.drop_page();
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The skill table, the balance (stat `0xb`) and the primary, before
    /// [`Self::frame`]; a changed balance re-reads Buy.
    pub(super) fn set_inputs(
        &mut self,
        rows: Option<SkillData>,
        balance: u32,
        primary: Option<u8>,
    ) {
        if self.balance != balance || self.rows.is_none() != rows.is_none() {
            self.dirty = true;
        }
        self.rows = rows;
        self.balance = balance;
        self.primary = primary;
    }

    /// The skill feed's `224` / `225`: the lists gather, and a finalize
    /// reaches the page.
    pub(super) fn pump_skills(&mut self, messages: &[SkillMessage]) {
        for m in messages {
            match m {
                SkillMessage::List { kind, skills } => self.gather.add(*kind, skills),
                SkillMessage::ListFinalize { transaction } => {
                    let list = self.gather.finalize(*transaction);
                    tracing::trace!(
                        transaction,
                        a = list.a.len(),
                        b = list.b.len(),
                        "StoC 225 SkillListFinalize"
                    );
                    let rows = self.rows.clone();
                    let table: &dyn SkillRows = rows.as_ref().map_or(&NoRows, |r| r);
                    if let Some(page) = self.page.as_mut() {
                        page.on_list(&list, table);
                        self.dirty = true;
                    }
                    if list.transaction == us::SERVICE {
                        self.early = Some(list);
                    }
                }
                _ => {}
            }
        }
    }

    /// The feature rows.
    pub(super) const fn features(&self) -> &FeatureTable {
        &self.features
    }

    /// `15 Feature` (the cost re-reads) and `28 UnlockedSkill` (re-marks a row
    /// unless silent).
    pub(super) fn pump_account(&mut self, m: &MiscMessage) {
        match *m {
            MiscMessage::AccountFeature {
                feature,
                values: [a, b],
            } => {
                tracing::trace!(feature, a, b, "StoC 15 account feature");
                self.features
                    .set(u32::from(feature), u32::from(a), u32::from(b));
                self.dirty = true;
            }
            MiscMessage::SkillUnlocked { skill, silent } => {
                tracing::trace!(skill, silent, "StoC 28 UnlockedSkill");
                if silent == 0 {
                    self.on_unlocked(u32::from(skill));
                }
            }
            _ => {}
        }
    }

    /// The row to select after the bought skill `skill`, which is about to be
    /// marked: the next locked one of the open groups.
    fn next_after(&mut self, skill: u32) -> Option<u32> {
        self.bought.take_if(|b| *b == skill)?;
        let page = self.page.as_ref()?;
        let groups = us::skill_groups(page.entries(), self.rows.as_ref(), self.sort_method);
        let open = groups
            .iter()
            .filter(|(g, _)| !self.closed_groups.contains(&(self.sort_method, g.code)))
            .flat_map(|(_, rows)| rows)
            .map(|e| (e.skill, e.flags & us::FLAG_OWNED == 0));
        us::next_locked(open, skill)
    }

    /// An unlocked skill re-marks its row; the bought one hands the selection
    /// on ([`Self::next_after`]).
    pub(super) fn on_unlocked(&mut self, skill: u32) {
        let rows = self.rows.clone();
        let table: &dyn SkillRows = rows.as_ref().map_or(&NoRows, |r| r);
        if let Some(next) = self.next_after(us::display_id(table, skill)) {
            if let Some(p) = self.page.as_mut() {
                p.select(next);
            }
            self.reveal = Some(Reveal::Skill(next));
        }
        if self
            .page
            .as_mut()
            .is_some_and(|p| p.on_unlocked(table, skill))
        {
            self.dirty = true;
        }
    }

    /// `204` for service 16: the sound, while a Buy waits.
    pub(super) fn on_success(&mut self) {
        if let Some(sound) = self.page.as_mut().and_then(|p| p.on_success(us::SERVICE)) {
            tracing::info!("skill unlock: StoC 204 ServiceSuccess");
            self.sounds.push(sound);
            self.dirty = true;
        }
    }

    /// `198` for service 16: the box, while a Buy waits.
    pub(super) fn on_error(&mut self, error: u32) {
        if let Some(text) = self
            .page
            .as_mut()
            .and_then(|p| p.on_error(us::SERVICE, error))
        {
            tracing::warn!(error, "skill unlock: StoC 198 ServiceError");
            self.bought = None;
            self.pending_error = Some(text);
            self.dirty = true;
        }
    }

    /// The view of `page`; `item` the item page's while it shows.
    #[allow(clippy::too_many_lines, reason = "one page view, row by row")]
    fn view(
        &self,
        page: &UnlockSkillPage,
        title: StringKey,
        item: Option<UnlockItemView>,
        hero: Option<UnlockHeroView>,
    ) -> UnlockSkillView {
        let rows = self.rows();
        let uses = |u| self.features.uses(u);
        let cost = page.selection(rows).map(|s| {
            let (free, affordable) = us::can_afford(s.cost_type, s.cost, self.balance, uses);
            // Free: the free text with the unlock type's name; else the cost.
            let free_text = free
                .then(|| us::free_text(s.cost_type, uses))
                .flatten()
                .and_then(|(t, name)| StringKey::nested_numbered(t, &[name], 1));
            let cost_text =
                || us::cost_text(s.cost_type).and_then(|t| StringKey::numbered(t, &[s.cost]));
            CostView {
                text: free_text
                    .or_else(cost_text)
                    .unwrap_or(StringKey::Id(us::text::BLANK)),
                affordable,
            }
        });
        let list_title = page
            .profession()
            .and_then(eden_client::profession_string_id)
            .and_then(|name| StringKey::nested(us::text::LIST_HEADER, &[name]))
            .unwrap_or(StringKey::Id(us::text::BLANK));
        UnlockSkillView {
            title,
            balance: StringKey::numbered(us::text::BALANCE, &[self.balance])
                .unwrap_or(StringKey::Id(us::text::BLANK)),
            profession: page.profession(),
            list_title,
            // By attribute, each row's status ("(Unlocked)").
            // By the sort method.
            groups: us::skill_groups(page.entries(), self.rows.as_ref(), self.sort_method)
                .into_iter()
                .map(|(g, entries)| GroupRows {
                    key: g.code,
                    heading: group_heading(&g, entries.len(), &self.group_wires),
                    open: !self.closed_groups.contains(&(self.sort_method, g.code)),
                    rows: entries
                        .into_iter()
                        .map(|e| RowView {
                            skill: skill_view(self.rows.as_ref(), e.skill),
                            selected: page.selected() == Some(e.skill),
                            status: us::row_status(e.flags).map(StringKey::Id),
                        })
                        .collect(),
                })
                .collect(),
            card: card_view(self.rows.as_ref(), page.entries(), page.selected()),
            cost,
            buy_enabled: page.buy_enabled(rows, self.balance, uses),
            tabs: self
                .offers
                .iter()
                .filter_map(|&s| us::tab_caption(s))
                .collect(),
            active_tab: self
                .tab_services()
                .iter()
                .position(|&s| s == self.shown_service())
                .unwrap_or(0),
            item,
            hero,
            sort_method: self.sort_method,
            view_mode: self.view_mode,
        }
    }

    /// A dropped page's heading wires go back to `service`.
    fn release_stale(&mut self, service: &mut StringService) {
        release_all(service, self.stale_wires.drain(..));
    }

    /// A sort method picked: the list regroups; each method
    /// keeps its own closed groups.
    fn pick_sort(&mut self, method: u32) {
        self.sort_method = method;
    }

    /// A group header pressed: the group closes or opens under the
    /// current sort method (keyed by the method).
    fn toggle_group(&mut self, code: u32) {
        let key = (self.sort_method, code);
        if !self.closed_groups.remove(&key) {
            self.closed_groups.insert(key);
        }
    }

    /// Composes the headings `view` cannot name by id (the
    /// Skills window's `compose_groups`).
    fn compose_headings(&mut self, service: &mut StringService) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        for (g, entries) in us::skill_groups(page.entries(), self.rows.as_ref(), self.sort_method) {
            compose_heading(&g, entries.len(), &mut self.group_wires, service);
        }
    }

    /// The window follows the page; `title` is the NPC's name; the item
    /// page reads the store, names and describes through `service`.
    pub(super) fn frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        title: StringKey,
        items: Option<ItemInputs<'_>>,
    ) {
        self.early = None;
        let mut items = items;
        if let Some(i) = items.as_mut() {
            self.release_stale(i.service);
        }
        if self.dialog == Dialog::Closed {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            return;
        }
        if self.shown_service() == eden_client::vendor::unlock_item::SERVICE
            && items
                .as_ref()
                .is_some_and(|i| self.item.items_changed(i.inventory))
        {
            self.dirty = true;
        }
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            return;
        }
        if let Some(i) = items.as_mut() {
            self.compose_headings(i.service);
        }
        let item = match items {
            Some(i) if self.shown_service() == eden_client::vendor::unlock_item::SERVICE => {
                self.item.view(
                    i.service,
                    i.inventory,
                    i.tables,
                    self.balance,
                    &self.features,
                    self.primary,
                )
            }
            _ => None,
        };
        let hero = (self.shown_service() == eden_client::vendor::unlock_hero::SERVICE)
            .then(|| self.hero.view(self.balance))
            .flatten();
        let (sounds, error) = self.item.take_feedback();
        self.sounds.extend(sounds);
        if let Some(e) = error.or_else(|| self.hero.take_error()) {
            self.pending_error = Some(e);
        }
        // An NPC may offer heroes or items alone.
        let none = UnlockSkillPage::default();
        let view = self.view(self.page.as_ref().unwrap_or(&none), title, item, hero);
        match self.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(UnlockSkillWindow::open(tree, forms, &view)),
        }
        if let Some(w) = self.window.as_mut() {
            for file_id in self.sounds.drain(..) {
                w.play(tree, UiSound { file_id });
            }
            if let Some(text) = self.pending_error.take() {
                w.show_error(tree, text);
            }
            match self.reveal.take() {
                Some(Reveal::Skill(s)) => w.reveal_skill(tree, s),
                Some(Reveal::Hero(h)) => w.hero_page().reveal(tree, h),
                None => {}
            }
            if let Some(item) = self.item.take_reveal() {
                w.item_page().reveal(tree, item);
            }
        }
    }

    /// The open window measures its help.
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        let rows = self.rows.clone();
        let table: &dyn SkillRows = rows.as_ref().map_or(&NoRows, |r| r);
        let balance = self.balance;
        let features = &self.features;
        match w.notify(tree, n) {
            UnlockSkillNotify::Pass(_) => return false,
            UnlockSkillNotify::Consumed => {}
            // A tab shows its page once it is built (an
            // offered page whose `195` has not come keeps the shown one).
            UnlockSkillNotify::Tab(at) => {
                if let Some(&s) = self.tab_services().get(at)
                    && self.has_page(s)
                {
                    self.active = s;
                }
            }
            // The list regroups by the method (each method
            // keeps its own closed groups) or redraws its
            // entries in the mode.
            UnlockSkillNotify::SortPicked(method) => self.pick_sort(method),
            UnlockSkillNotify::ViewPicked(mode) => self.view_mode = mode,
            UnlockSkillNotify::Hero(h) => {
                if let Some(option) = self.hero.notify(h, balance) {
                    tracing::info!(
                        option,
                        "hero unlock: CtoS 59 InteractResponse sent (unlock)"
                    );
                    self.orders.push(GameOrder::InteractResponse { option });
                }
            }
            UnlockSkillNotify::Item(i) => {
                if let Some(option) = self.item.notify(i, balance, features) {
                    tracing::info!(option, "item unlock: CtoS 59 InteractResponse sent (type)");
                    self.orders.push(GameOrder::InteractResponse { option });
                }
            }
            // A header opens or closes its group.
            UnlockSkillNotify::ToggleGroup(key) => {
                self.toggle_group(key);
                self.dirty = true;
            }
            UnlockSkillNotify::Row(skill) => {
                if let Some(page) = self.page.as_mut() {
                    page.select(skill);
                }
                self.bought = None;
            }
            UnlockSkillNotify::Profession(p) => {
                if let Some(option) = self.page.as_mut().map(|page| page.check_profession(p)) {
                    tracing::info!(
                        option,
                        "skill unlock: CtoS 59 InteractResponse sent (profession)"
                    );
                    self.orders.push(GameOrder::InteractResponse { option });
                }
            }
            UnlockSkillNotify::Buy => {
                if let Some(option) = self
                    .page
                    .as_mut()
                    .and_then(|page| page.buy(table, balance, |u| features.uses(u)))
                {
                    tracing::info!(option, "skill unlock: CtoS 59 InteractResponse sent (buy)");
                    self.bought = self.page.as_ref().and_then(UnlockSkillPage::selected);
                    self.orders.push(GameOrder::InteractResponse { option });
                }
            }
            // Exit notifies the host; nothing is sent.
            UnlockSkillNotify::Exit => {
                self.drop_page();
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        self.dirty = true;
        true
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }
}

#[cfg(test)]
mod tests;
