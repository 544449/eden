//! The Skills and Attributes window's host (`K`): the bound action `0x8f` toggles `eden_ui::game::skills_window` for
//! the controlled agent; the posse row picks whose
//! `eden_client::skills_window::CharacterSheet` it shows.
//!
//! Each sheet is the offline demo's mock (`CharacterSheet::mock`, **OURS**,
//! with the party feed's professions) until the link's `219 SkillInventory`
//! replaces the player's learned set, and `56`–`59` its attributes and
//! points ([`SkillsHost::pump_attrib`]: a live sheet shows and
//! changes only the server's attributes). The window's own bar shows the sheet's
//! bar, and a `217` / `218` for the sheet's agent moves it.
//!
//! **The drag**: a press on a list entry or a filled slot of the window's bar
//! begins the drag at once — no movement threshold — and its icon follows the
//! pointer at the bar's slot size, centred.
//! **Releasing the left button ends it**: over a slot that accepts it, the
//! drop — a slot of the window's bar or of the HUD bar
//! (`crate::skill_feed::SkillHost::slot_at`); over the world; over anything
//! else, nothing. A click is a drag released where it began: the source refuses
//! its own skill, so nothing happens. Esc ends it. While it hovers a slot that
//! accepts it, the slot shows the drop highlight and a slot-sourced drag's
//! cursor is art 9075, else the arrow under the refusal's sign.
//!
//! **The outpost rule** (the join's instance type): the list drags only in an outpost
//! and a slot refuses a list skill elsewhere; a press on a filled slot of the
//! window's bar drags that skill in any map, and a drop on another slot swaps
//! the two (the hotkey swap, no gate). Dropping a slot's skill on the world in
//! an outpost (removal) clears the slot (`CtoS 92 {agent, hotKey, 0, 0}`); a
//! list skill dropped there ends the drag and nothing else. A list skill
//! already on the bar moves: its old slot is cleared first (`92 {old, 0, 0}`).
//! Every edit is also written into the HUD bar's state
//! (`crate::skill_feed::SkillHost::mirror`), as the client's one state is.
//!
//! The raise / lower buttons, the secondary profession and a drop change the
//! sheet and come out as `eden_client::skills_window::SkillsWindowCommand`s;
//! they, the bar swaps (`94` / `95`) and the world drop's `92` are **sent**
//! through the world's UI (`CtoS 15 / 14 / 92 /
//! 65`), one log line each.
//!
//! The list's order is the group sort, then ascending name: the resolved names
//! are compared; a name still in flight sorts after the resolved ones, by id,
//! until it lands.
//!
//! Eden-original glue; the rules are `eden_client::skills_window`'s.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use eden_client::game_order::GameOrder;
use eden_client::keybinds::names::{KeyLabel, KeyNames};
use eden_client::keybinds::{KeyAction, KeyBinds};
use eden_client::player_stats::STATS as STATS_COUNT;
use eden_client::skill::{DescribeContext, SkillData};
use eden_client::skillbar::edit::FROM_SKILL_LIST;
use eden_client::skillbar::view::MissionFacts;
use eden_client::skillbar::{HotKeyState, MapKind, SkillId};
use eden_client::skills_window::{
    CharacterSheet, GroupMemory, SLOTS, SkillsWindowCommand, TOGGLE_ACTION,
};
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, WireText};
use eden_client::world::AgentId;
use eden_ui::game::hero_window::{HeroWindow, HeroWindowNotify, TOGGLE_ACTION as HERO_TOGGLE};
use eden_ui::game::skills_window::{SkillsWindow, SkillsWindowNotify, ViewMode};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::widgets::skill_tooltip::SkillTipLayer;
use eden_ui::game::{Notify, Resources, Tree};

use crate::world_request::WorldRequest;

mod agent_names;
mod drag;
mod link;
mod posse_dolls;
mod sheet_templates;
mod shot;
mod templates;
#[cfg(test)]
mod tests;
mod tips;
mod view;

pub use templates::{EquipmentView, spec_entry};

pub use posse_dolls::PosseDolls;
pub use sheet_templates::code_icons_in;

/// The window's map (`world_ui::VIEWER_MAP`: explorable).
const MAP: MapKind = MapKind::Explorable;

/// The instance type before a join names one (the offline shot and
/// viewer): an outpost, so the build stays editable (**OURS**, by
/// choice). A join's instance type replaces it ([`SkillsHost::set_mission_map`]).
const OFFLINE_MAP: MapKind = MapKind::Outpost;

/// The sheet's agent while the party feed names no controlled agent (the
/// mock world's player, `MOCK_PLAYER_AGENT`).
const MOCK_AGENT: u32 = 11;

/// The mock's professions when the party feed has none for an agent.
const MOCK_PROFESSIONS: (u8, u8) = eden_client::session::flow::mock::MOCK_PLAYER_PROFESSIONS;

/// The chat channel of the window's own lines.
const LINE_COMM: u8 = 10;

/// No agent (the client's id 0): the player before the posse names one.
const NO_PLAYER: u32 = 0;

/// A skill picked up from the list or from a slot of the window's bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Carry {
    skill: SkillId,
    /// The picking press is still down.
    held: bool,
    /// The source slot, or `FROM_SKILL_LIST` for the list.
    from: u8,
}

/// The window, its sheets and the bar state.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent host latches")]
pub struct SkillsHost {
    window: Option<SkillsWindow>,
    /// One sheet per agent the posse shows.
    pub sheets: BTreeMap<u32, CharacterSheet>,
    /// The agent the window shows.
    pub shown: Option<u32>,
    pub data: Option<SkillData>,
    /// The window bar's state: the shown sheet's bar as one `218`.
    state: HotKeyState,
    /// The (agent, bar) last applied to [`Self::state`].
    applied: Option<(u32, [SkillId; SLOTS])>,
    /// What the map allows ([`SkillsHost::set_place`]).
    place: MissionFacts,
    /// In a sealed mission: the whole pool is listed, not only what the
    /// character can equip (until the window closes).
    whole_pool: bool,
    /// Pref `0xb` (session memory; the options file has no flags yet).
    attributes_closed: bool,
    /// Pref `0xc` cleared: the described bar instead of the list and the
    /// bar (the grip flips it; session memory as `0xb`).
    skills_closed: bool,
    /// The open list groups (session memory): each agent's group-open memory;
    /// assumed closed at first.
    groups_open: BTreeMap<u32, GroupMemory>,
    view_mode: ViewMode,
    /// Skill list sort (pref `0x11`). Assumed: method 0 at first.
    sort_method: u32,
    tips: SkillTipLayer,
    /// The skill the mobile page describes, and the agent it was chosen for.
    about: Option<(u32, SkillId)>,
    /// The learned set a `219` sent before the player's sheet existed.
    learned: Option<Vec<SkillId>>,
    /// Copies `220` / `221` gave before the player's sheet
    /// existed.
    copies: BTreeMap<SkillId, u32>,
    /// GWToolbox's `limit_signets_of_capture` (on).
    limit_signets: bool,
    /// Agent → its bar as the link's `218` / `217` left it, kept whether or
    /// not a sheet exists: the `218` of the join arrives long before the
    /// window first opens (else the window shows the mock's bar, not the
    /// HUD's). With each slot's copy.
    bars: BTreeMap<u32, ([SkillId; SLOTS], [u32; SLOTS])>,
    /// Agents whose learned set is the link's (`219`), not the mock's.
    linked: BTreeSet<u32>,
    /// The controlled agent, then its heroes (the posse).
    posse: Vec<u32>,
    /// Another instance began and named no player yet
    /// ([`Self::instance_changed`]): an open window keeps its picture and
    /// orders nothing.
    waiting: bool,
    /// Agent → professions, from the party feed.
    professions: BTreeMap<u32, (u8, u8)>,
    /// Agent → the composed caption and list title (`0xca3c`, `0xac80`).
    titles: BTreeMap<u32, (StringKey, StringKey)>,
    carry: Option<Carry>,
    /// The join's instance type; `None` before a join
    /// ([`OFFLINE_MAP`]).
    mission_map: Option<u32>,
    /// `409 MapData`'s seventh field
    /// (`eden_client::skills_window::mission_shares_elites`).
    mission_shares_elites: bool,
    /// The list shows `PvP` versions on this map
    /// (`eden_client::skills_window::lists_pvp_versions`).
    pvp_versions: bool,
    /// The Hero window (`H`, `eden_ui::game::hero_window`).
    hero: Option<HeroWindow>,
    /// Agent → its coded name (the Hero window's name line), from the tags.
    names: BTreeMap<u32, StringKey>,
    /// The Hero window's stats pane and Factions page input.
    hero_stats: eden_ui::game::hero_window::HeroStats,
    /// The Hero window's account page: `StoC 48`–`50`'s name (literal
    /// units) and words, and the composed name line's wire.
    account_name: Option<Vec<u16>>,
    account_stats: Option<[u32; 6]>,
    account_wire: Option<(eden_client::ui_strings::WireHandle, StringKey)>,
    account_dirty: bool,
    /// The view must be rebuilt (a change, or names still in flight).
    pub dirty: bool,
    /// What every description reads besides the skill (pref flag `0x32`,
    /// the costume-mission test): the tips, the HUD tip and the
    /// described bar all take the pref (only the
    /// concise-text offer forces it). [`Self::set_describe_context`].
    describe: DescribeContext,
    /// The rank each of the player's titles gives its skills
    /// ([`Self::set_title_ranks`]).
    title_ranks: BTreeMap<u32, u32>,
    /// Pref `HdUi` ([`Self::set_hd_ui`]): the bar, list, described bar and
    /// carried icons draw the skill's HD file.
    hd_ui: bool,
    /// The shot page's carry is still to be set up.
    shot_carry: bool,
    /// The window's orders, for the world's UI to send
    /// ([`SkillsHost::take_requests`]).
    orders: Vec<WorldRequest>,
    /// The window's own chat lines (coded) ([`SkillsHost::take_lines`]).
    lines: Vec<Vec<u16>>,
    /// The `skills_menu` shot page: open the sort menu on the next frame.
    shot_menu: bool,
    /// The template dialogs (`templates`).
    templates: templates::TemplatesHost,
    /// Agent → its coded name (the `CanApply` message's `%str3%`).
    wires: BTreeMap<u32, WireText>,
    /// The prebuilt flag ([`Self::set_prebuilt`]).
    prebuilt: bool,
    /// The observer flag ([`Self::set_observer`]).
    observer: bool,
    /// A composed group name or header (coded units) → its wire key
    /// ([`Self::compose_groups`]). Bounded by the groups' names and counts;
    /// kept for the session.
    group_wires: BTreeMap<Vec<u16>, StringKey>,
    /// The last view was made with a string still pending: the string
    /// store's landings then, and the frames since. It is made again only
    /// once a string landed or [`UNSETTLED_RETRY`] frames passed, not every
    /// frame ([`Self::sync_view`]).
    unsettled: Option<(u64, u32)>,
}

impl std::fmt::Debug for SkillsHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsHost")
            .field("open", &self.window.is_some())
            .finish_non_exhaustive()
    }
}

impl SkillsHost {
    /// Another instance: its agents have other ids, or the same ids name
    /// others, so what is kept per agent goes, and the new `219` waits for the
    /// new player ([`Self::adopt_learned`]). An open window moves to that
    /// player ([`Self::set_posse`]), whose list groups stay as they were; a
    /// template dialog, made for one of the old agents, closes.
    pub fn instance_changed(&mut self, tree: &mut Tree) {
        self.templates.close(tree);
        let player = self.posse.first().copied().unwrap_or(NO_PLAYER);
        let groups = self.groups_open.remove(&player);
        self.groups_open.clear();
        if let Some(groups) = groups {
            self.groups_open.insert(NO_PLAYER, groups);
        }
        self.posse.clear();
        self.sheets.clear();
        self.bars.clear();
        self.linked.clear();
        self.professions.clear();
        self.learned = None;
        self.copies.clear();
        self.shown = None;
        self.about = None;
        self.carry = None;
        self.applied = None;
        self.waiting = true;
    }

    /// The posse (the controlled agent and the player's
    /// heroes) and the party feed's professions, each frame.
    pub fn set_posse(
        &mut self,
        controlled: Option<u32>,
        heroes: Vec<u32>,
        professions: impl Fn(u32) -> Option<(u8, u8)>,
    ) {
        let posse: Vec<u32> = controlled.into_iter().chain(heroes).collect();
        let mut changed = Vec::new();
        for &agent in &posse {
            if let Some(p) = professions(agent)
                && self.professions.insert(agent, p) != Some(p)
            {
                changed.push(agent);
            }
        }
        if posse != self.posse {
            self.posse = posse;
            self.dirty = true;
            self.adopt_learned();
        }
        if self.waiting
            && let Some(player) = controlled
        {
            self.waiting = false;
            if let Some(groups) = self.groups_open.remove(&NO_PLAYER) {
                self.groups_open.insert(player, groups);
            }
            if self.window.is_some() {
                self.shown = Some(player);
                let _ = self.sheet_for(player);
                self.adopt_learned();
            }
        }
        self.follow_professions(&changed);
    }

    /// Reads the skill table while there is none: the window, the tips and the
    /// template dialogs all work by it, whichever opens first.
    pub fn read_table(&mut self, data: impl FnOnce() -> Option<SkillData>) {
        if self.data.is_none() {
            self.data = data();
            self.remake_mock_learned();
        }
    }

    /// The skill table, once read.
    pub fn skill_data(&self) -> Option<SkillData> {
        self.data.clone()
    }

    /// The descriptions' context from the Options prefs; a change re-keys
    /// every description (a new `DescriptionKey`), so the window rebuilds.
    pub fn set_describe_context(&mut self, ctx: DescribeContext) {
        if self.describe != ctx {
            self.describe = ctx;
            self.dirty = true;
        }
    }

    /// The player's title ranks (`eden_client::titles::TitleBook::skill_ranks`):
    /// a change re-makes the described bar, as the client's title update does;
    /// a tip reads them each time it is drawn.
    pub fn set_title_ranks(&mut self, ranks: BTreeMap<u32, u32>) {
        if self.title_ranks != ranks {
            self.title_ranks = ranks;
            self.dirty = true;
        }
    }

    /// The rank `title` gives `agent`'s skills: only the player has titles, a
    /// hero's title-scaled skills are at 0.
    fn title_rank(&self, agent: u32, title: u8) -> u32 {
        let player = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        if agent != player {
            return 0;
        }
        let title = u32::from(title);
        self.title_ranks.get(&title).copied().unwrap_or(0)
    }

    /// Pref `HdUi`: the window's skill images ask for the HD icon as the
    /// client's skill image does; a change re-picks every icon at once.
    pub fn set_hd_ui(&mut self, on: bool) {
        if self.hd_ui != on {
            self.hd_ui = on;
            self.dirty = true;
            self.applied = None;
        }
    }

    /// GWToolbox's hidden skill descriptions on every skill tip
    /// (`eden_client::qol::QolPrefs::hides_skill_description`).
    pub fn set_hide_descriptions(&mut self, hide: bool) {
        self.tips.set_hide_body(hide);
    }

    /// The player's stats (`233`/`238`, the HUD's `PlayerStats`), for the
    /// Hero window. `None` (no `233` yet) keeps the last.
    pub fn set_player_stats(&mut self, values: Option<[i32; STATS_COUNT]>) {
        if let Some(values) = values {
            self.hero_stats.values = values;
        }
    }

    /// `234`–`237`: a faction's bar maximum.
    pub fn set_faction_max(&mut self, faction: usize, max: u32) {
        if let Some(slot) = self.hero_stats.faction_max.get_mut(faction) {
            *slot = max;
        }
    }

    /// The sheet for `agent`, made on first sight.
    pub fn sheet_for(&mut self, agent: u32) -> &mut CharacterSheet {
        let table = self.data.clone().unwrap_or_default();
        let known = self.professions.get(&agent).copied();
        if known.is_none() && !self.sheets.contains_key(&agent) {
            tracing::info!(
                agent,
                "skills window: no professions from the link (166/183) yet; the mock pair \
                 until they arrive"
            );
        }
        let (primary, secondary) = known.unwrap_or(MOCK_PROFESSIONS);
        let learned = &mut self.learned;
        let copies = &mut self.copies;
        let linked = &mut self.linked;
        let bar = self.bars.get(&agent).copied();
        let player = self.posse.first().copied().unwrap_or(NO_PLAYER);
        let pvp_versions = self.pvp_versions;
        let all_attributes = self.mission_shares_elites;
        self.sheets.entry(agent).or_insert_with(|| {
            let mut sheet = CharacterSheet::mock(&table, agent, primary, secondary);
            if agent == player {
                if let Some(l) = learned.take() {
                    sheet.set_learned(l);
                    linked.insert(agent);
                }
                for (skill, count) in std::mem::take(copies) {
                    sheet.set_copies(skill, count);
                }
            }
            // The link's bar, as the HUD shows it.
            if let Some((skills, copies)) = bar {
                sheet.bar = skills;
                sheet.bar_copies = copies;
            }
            sheet.pvp_versions = pvp_versions;
            sheet.all_attributes = all_attributes;
            sheet
        })
    }

    /// A changed pair from the party feed (`166` / `183`) onto the agents'
    /// sheets (a sheet made before the pair was known kept
    /// [`MOCK_PROFESSIONS`]): the list's profession filter and the attribute
    /// rows follow. Only a change applies, so the drop list's own pick holds
    /// until the server's answer. A mock learned set is re-made for the new
    /// pair (**OURS**).
    fn follow_professions(&mut self, changed: &[u32]) {
        if changed.is_empty() {
            return;
        }
        let table = self.data.clone().unwrap_or_default();
        for &agent in changed {
            let (Some(sheet), Some(&(primary, secondary))) =
                (self.sheets.get_mut(&agent), self.professions.get(&agent))
            else {
                continue;
            };
            if (sheet.primary, sheet.secondary) == (primary, secondary) {
                continue;
            }
            sheet.primary = primary;
            sheet.secondary = secondary;
            if !self.linked.contains(&agent) {
                sheet.learned = sheet.profession_skills(&table);
            }
            self.dirty = true;
        }
    }

    /// The table arrived (the window's first open): a sheet a `58` made
    /// before it holds the empty table's mock set, so every sheet not the
    /// link's re-makes it (**OURS**, as the mock).
    fn remake_mock_learned(&mut self) {
        let Some(table) = self.data.clone() else {
            return;
        };
        for (agent, sheet) in &mut self.sheets {
            if !self.linked.contains(agent) {
                sheet.learned = sheet.profession_skills(&table);
            }
        }
    }

    /// The level-up button: the window opens for `controlled` when closed;
    /// open, it stays (Eden does not raise it).
    pub fn show(
        &mut self,
        tree: &mut Tree,
        controlled: Option<u32>,
        open: SkillsOpen<'_>,
        data: impl FnOnce() -> Option<SkillData>,
    ) {
        if self.window.is_none() {
            self.key(tree, TOGGLE_ACTION, controlled, open, data);
        }
    }

    /// The bound action `0x8f`: the window opens for `controlled` or closes.
    /// `true` when it was the toggle. `pinning` is pref `0x67`; `binds` name the
    /// key for the caption.
    pub fn key(
        &mut self,
        tree: &mut Tree,
        action: u16,
        controlled: Option<u32>,
        open: SkillsOpen<'_>,
        data: impl FnOnce() -> Option<SkillData>,
    ) -> bool {
        let hero = action == HERO_TOGGLE;
        if hero && !tree.is_mobile() {
            self.toggle_hero(tree, open);
            return true;
        }
        // The mobile interface has both in the one window.
        if action != TOGGLE_ACTION && !hero {
            return false;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
            self.carry = None;
            return true;
        }
        // No player to show yet.
        if self.waiting {
            return true;
        }
        self.read_table(data);
        let agent = controlled.unwrap_or(MOCK_AGENT);
        if self.posse.is_empty() {
            self.posse.push(agent);
        }
        self.shown = Some(agent);
        let _ = self.sheet_for(agent);
        self.adopt_learned();
        let w = SkillsWindow::open(tree, AgentId(agent), MAP, open.pinning);
        w.set_hotkey(
            tree,
            open.binds.and_then(|b| hotkey_label(b, TOGGLE_ACTION)),
        );
        self.window = Some(w);
        self.applied = None;
        self.whole_pool = false;
        if self.place.sealed && self.place.deck.is_some() {
            self.lines.extend(eden_client::guild_window::coded(
                eden_client::skills_window::text::SEALED_NOTE,
                &[],
            ));
        }
        self.dirty = true;
        eden_base::report::ui_demo_report(&format_args!(
            "skills window: opened for agent {agent} (table {})",
            if self.data.is_some() {
                "read"
            } else {
                "missing"
            }
        ));
        true
    }

    /// A notify for the window; `Some` hands it back.
    #[allow(
        clippy::too_many_lines,
        clippy::single_match_else,
        reason = "one arm per window notify; the carry/no-carry arms are documented"
    )]
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<Notify> {
        let notify = self.template_notify(tree, notify)?;
        let notify = match self.hero.as_mut().map(|h| h.notify(tree, notify)) {
            None | Some(HeroWindowNotify::Pass(_)) => notify,
            Some(HeroWindowNotify::Consumed) => return None,
            Some(HeroWindowNotify::Closed) => {
                if let Some(h) = self.hero.take() {
                    h.close(tree);
                }
                return None;
            }
        };
        // Closed: every notify is the next host's (a `?` here swallowed the
        // chat's, the party's and the inventory's clicks).
        let Some(w) = self.window.as_mut() else {
            return Some(notify);
        };
        let table = self.data.clone().unwrap_or_default();
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let command = match w.notify(tree, notify) {
            n if self.waiting
                && !matches!(n, SkillsWindowNotify::Pass(_) | SkillsWindowNotify::Closed) =>
            {
                None
            }
            SkillsWindowNotify::Pass(n) => return Some(n),
            SkillsWindowNotify::Consumed => None,
            SkillsWindowNotify::Closed => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                self.carry = None;
                return None;
            }
            SkillsWindowNotify::ToggleAttributes => {
                self.attributes_closed = !self.attributes_closed;
                None
            }
            SkillsWindowNotify::Raise(attribute) => self.sheet_for(agent).raise(&table, attribute),
            SkillsWindowNotify::Lower(attribute) => self.sheet_for(agent).lower(&table, attribute),
            SkillsWindowNotify::Pick(skill) => {
                // A list drag only in an outpost (the instance type is 0).
                if matches!(self.map(), MapKind::Outpost) {
                    self.carry = Some(Carry {
                        skill,
                        held: true,
                        from: FROM_SKILL_LIST,
                    });
                }
                None
            }
            SkillsWindowNotify::Slot(slot) => {
                match self.carry.take() {
                    // Only the shot's carry outlives its press: a press on a
                    // slot drops it there (refused: it ends).
                    Some(c) => {
                        let _ = self.drop_carry(c, slot);
                    }
                    // The window's bar drags in any map, on the press, with no
                    // movement threshold.
                    None => {
                        let skill = self
                            .sheet_for(agent)
                            .bar
                            .get(usize::from(slot))
                            .copied()
                            .unwrap_or(SkillId::NONE);
                        if !skill.is_none() {
                            self.carry = Some(Carry {
                                skill,
                                held: true,
                                from: slot,
                            });
                        }
                    }
                }
                None
            }
            SkillsWindowNotify::Posse(member) => {
                if self.shown != Some(member) {
                    self.shown = Some(member);
                    self.carry = None;
                    let _ = self.sheet_for(member);
                    self.applied = None;
                }
                None
            }
            SkillsWindowNotify::Profession(index) => {
                let sheet = self.sheet_for(agent);
                let choice = sheet.secondary_choices().get(index).copied();
                choice.and_then(|p| self.pick_secondary(&table, agent, p))
            }
            SkillsWindowNotify::ToggleGroup(key) => {
                self.groups_open.entry(agent).or_default().toggle(key);
                None
            }
            SkillsWindowNotify::ViewPicked(mode) => {
                // The client sets the view mode (pref `0x12`, not written).
                self.view_mode = mode;
                None
            }
            SkillsWindowNotify::SortPicked(method) => {
                // The sort method is set: the button, the mark and the list's
                // grouping (`skills_window::grouping`) follow; pref `0x11` is
                // session memory (the options file has no values yet).
                self.sort_method = method;
                eden_base::report::ui_demo_report(&format_args!(
                    "skills window: sort method {method} picked"
                ));
                None
            }
            SkillsWindowNotify::SealedPicked(all) => {
                self.whole_pool = all;
                None
            }
            SkillsWindowNotify::TemplatePicked(value) => {
                // The template dialogs (`templates`).
                self.open_templates(tree, value, eden_ui::game::templates::TYPE_SKILL);
                None
            }
            SkillsWindowNotify::PaneToggle => {
                self.skills_closed = !self.skills_closed;
                eden_base::report::ui_demo_report(&format_args!(
                    "skills window: pane toggle: {}",
                    if self.skills_closed {
                        "the described bar"
                    } else {
                        "the list"
                    }
                ));
                None
            }
        };
        if let Some(c) = command {
            self.send(c);
        }
        self.dirty = true;
        None
    }

    /// The join's instance type (`crate::maps_hud::MapsHud::mission_map`);
    /// `None` before a join.
    pub fn set_mission_map(&mut self, map: Option<u32>) {
        if self.mission_map != map {
            self.mission_map = map;
            self.dirty = true;
        }
    }

    /// `409 MapData`'s seventh field, each join: the player's bar may hold
    /// several elites while it is set.
    /// The same bit opens every profession's attributes (every sheet,
    /// heroes' too: the rule reads no agent).
    pub fn set_mission_tail(&mut self, tail: Option<u8>) {
        let on = eden_client::skills_window::mission_shares_elites(tail);
        self.mission_shares_elites = on;
        for sheet in self.sheets.values_mut() {
            if sheet.all_attributes != on {
                sheet.all_attributes = on;
                self.dirty = true;
            }
        }
    }

    /// The map's mission type and flags (the instance's map type,
    /// the mission flags; `None` before the session names the map):
    /// whether the list shows `PvP` versions, for every sheet.
    pub fn set_mission_row(&mut self, row: Option<(u32, u32)>) {
        let pvp = eden_client::skills_window::lists_pvp_versions(row);
        if self.pvp_versions != pvp {
            self.pvp_versions = pvp;
            self.templates.set_pvp_versions(pvp);
            for sheet in self.sheets.values_mut() {
                sheet.pvp_versions = pvp;
            }
            self.dirty = true;
        }
    }

    /// What the map and the account allow (`SkillHost::set_place`): the
    /// window's bar covers the same skills as the HUD's.
    pub fn set_place(&mut self, place: MissionFacts) {
        if self.place != place {
            self.place = place;
            self.applied = None;
            self.dirty = true;
        }
    }

    /// The session's map, for the templates' preview.
    pub fn set_mission(&mut self, mission: Option<u32>) {
        self.templates.set_mission(mission);
    }

    /// The instance type as the edit rules read it.
    fn map(&self) -> MapKind {
        self.mission_map.map_or(OFFLINE_MAP, MapKind::from_wire)
    }

    /// Whether a Skills window is up (the HUD's picker slots darken).
    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// A window order on the item path.
    fn send(&mut self, c: SkillsWindowCommand) {
        let order = window_order(c);
        self.orders.push(WorldRequest::game(order));
    }

    /// The open Hero window's Titles page body (`crate::world_ui`'s titles).
    pub fn hero_titles_body(&self) -> Option<eden_ui::game::FrameId> {
        match self.hero.as_ref() {
            Some(h) => h.titles_body(),
            None => self.window.as_ref()?.titles_body(),
        }
    }

    /// The orders since the last call, oldest first.
    pub fn take_requests(&mut self) -> Vec<WorldRequest> {
        let mut out = std::mem::take(&mut self.orders);
        out.extend(self.templates.take_requests());
        out
    }

    /// The template dialogs' Send to chat texts.
    pub fn take_chat_texts(&mut self) -> Vec<Vec<u16>> {
        self.templates.take_chat_texts()
    }

    /// The prebuilt flag: the played character is a `PvP` one.
    pub fn set_prebuilt(&mut self, prebuilt: bool) {
        self.prebuilt = prebuilt;
    }

    /// The observer flag: a template applies to nobody then.
    pub fn set_observer(&mut self, observer: bool) {
        self.observer = observer;
    }

    /// After a frame's input: the drag's release and hover rules, then the
    /// window follows the shown sheet (sorted by the names that have landed).
    /// `hud` is the HUD bar's agent and its slot under the pointer
    /// (`crate::skill_feed::SkillHost::slot_at`); the answer is the HUD slot
    /// to highlight as the drop target.
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        hud: Option<(u32, u8)>,
    ) -> Option<u8> {
        let own = self.hero.is_some();
        let joined = self.window.as_mut().and_then(SkillsWindow::hero);
        if let Some(h) = self.hero.as_mut().or(joined) {
            let player = self.posse.first().copied().unwrap_or(MOCK_AGENT);
            h.set_name(tree, self.names.get(&player).copied());
            h.set_profession(tree, self.professions.get(&player).copied());
            h.set_stats(tree, &self.hero_stats);
            h.set_account(
                tree,
                &eden_ui::game::hero_window::account::AccountView {
                    name: self.account_wire.map(|w| w.1),
                    stats: self.account_stats,
                },
            );
            if own {
                h.layout(tree, Some(res));
            }
        }
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
        let hud_slot = self.drag_frame(tree, hud);
        if self.shot_carry {
            self.shot_carry(tree);
        }
        self.sync_view(tree, res);
        self.about_frame(tree, res);
        if let Some(w) = self.window.as_ref() {
            w.layout_tabs(tree, res);
        }
        hud_slot
    }

    /// The window follows a resize (each frame; it lays out only on a
    /// change, `SkillsWindow::follow`).
    pub fn relayout(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.as_mut() {
            w.follow(tree);
        }
        if let Some(h) = self.hero.as_ref() {
            h.layout(tree, None);
        }
    }

    /// The bound action `0x8a` (`OpenHero`, `H`): the Hero window opens or
    /// closes (assumed: a toggle, as `K`'s).
    fn toggle_hero(&mut self, tree: &mut Tree, open: SkillsOpen<'_>) {
        if let Some(h) = self.hero.take() {
            h.close(tree);
            return;
        }
        let h = HeroWindow::open(tree, open.pinning);
        h.set_hotkey(tree, open.binds.and_then(|b| hotkey_label(b, HERO_TOGGLE)));
        self.hero = Some(h);
        eden_base::report::ui_demo_report(&format_args!("hero window: opened"));
    }

    /// The open Hero window's page `i` (the shots).
    pub fn select_hero_page(&mut self, tree: &mut Tree, i: usize) {
        let joined = self.window.as_mut().and_then(SkillsWindow::hero);
        if let Some(h) = self.hero.as_mut().or(joined) {
            h.select(tree, i);
            self.shot_carry = false;
        }
    }

    /// The mobile page's description: the skill under the pointer, else the
    /// last one that was, at first the bar's first.
    fn about_frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        if !self.window.as_ref().is_some_and(SkillsWindow::is_mobile) {
            return;
        }
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let first = || {
            let bar = &self.sheets.get(&agent)?.bar;
            bar.iter().copied().find(|s| !s.is_none())
        };
        let hovered = self.hovered_tip_owner(tree).map(|(skill, ..)| skill);
        let last = self.about.filter(|(a, _)| *a == agent).map(|(_, s)| s);
        let Some(skill) = hovered.or(last).or_else(first) else {
            return;
        };
        self.about = Some((agent, skill));
        let Some(tip) = self.tip_of(skill) else {
            return;
        };
        let scale = *tree.scale();
        if let Some(w) = self.window.as_mut()
            && let Some(width) = w.about_width(tree, skill)
            && let Some(text) = self.tips.for_panel(tip, width, res, &scale)
        {
            w.show_about(tree, text);
        }
    }

    /// The windows close when the mobile interface is switched, as they are
    /// another window there; its rows take their places from `forms`.
    pub fn set_forms(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if let Some(h) = self.hero.take_if(|_| tree.is_mobile()) {
            h.close(tree);
        }
        let Some(w) = self.window.as_mut() else {
            return;
        };
        if w.is_mobile() != tree.is_mobile() {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            self.carry = None;
        } else if let Some(forms) = forms {
            w.set_row_form(tree, forms);
        }
    }

    /// Closes the window (a reset).
    pub fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        if let Some(h) = self.hero.take() {
            h.close(tree);
        }
        self.carry = None;
    }
}

/// What opening the window reads from the world UI.
#[derive(Clone, Copy, Debug)]
pub struct SkillsOpen<'a> {
    /// Pref `0x67` `DialogPinning`.
    pub pinning: bool,
    /// The binds: the caption names the toggle's first key.
    pub binds: Option<&'a KeyBinds>,
}

/// The keys bound to `action`, then the key's coded name: the first key bound
/// to the toggle, a printable key as its character, any other by its name in
/// the client's key table.
pub fn hotkey_label(binds: &KeyBinds, action: u16) -> Option<LabelText> {
    static NAMES: LazyLock<KeyNames> = LazyLock::new(KeyNames::client);
    let slot = binds.keys_for(KeyAction(action)).next()?;
    match NAMES.key_name(slot)? {
        KeyLabel::Char(c) => Some(LabelText::Authored(RichText {
            runs: vec![TextRun {
                content: RunContent::Text(vec![c]),
                style: RunStyle::default(),
                break_before: Break::None,
                indent: 0,
                bullet: false,
            }],
            anchors: Vec::new(),
        })),
        KeyLabel::Text(key) => Some(LabelText::Client(TextSlot::new(key))),
    }
}

/// A window order as the link's, with its log
/// line. An attribute change carries the sequence the sheet gave it
/// (`eden_client::skills_window::attrib_mods`).
fn window_order(c: SkillsWindowCommand) -> GameOrder {
    tracing::info!(?c, "skills window: order sent");
    eden_base::report::ui_demo_report(&format_args!("skills window: {c:?} sent"));
    match c {
        SkillsWindowCommand::AttribInc {
            agent,
            attribute,
            sequence,
        } => GameOrder::AttribInc {
            agent,
            id: sequence,
            attribute: u32::from(attribute),
        },
        SkillsWindowCommand::AttribDec {
            agent,
            attribute,
            sequence,
        } => GameOrder::AttribDec {
            agent,
            id: sequence,
            attribute: u32::from(attribute),
        },
        SkillsWindowCommand::SetHotKey {
            agent,
            slot,
            skill,
            copy,
        } => GameOrder::SkillSetHotKey {
            agent,
            hot_key: slot,
            skill: skill.0,
            copy,
        },
        SkillsWindowCommand::SetSecondary { agent, profession } => {
            GameOrder::SetProfessionSecondary { agent, profession }
        }
    }
}

impl PosseDolls {}
