//! The window's view of a sheet: the list's groups and order, the described bar.

use eden_client::skill::{DescribeContext, SkillData};
use eden_client::skillbar::state::ApplyContext;
use eden_client::skillbar::view::{StipulationInputs, skill_is_accessible};
use eden_client::skillbar::{
    MapKind, SkillId, SkillRow, SkillRows, SkillbarEvent, slot_tip_description,
};
use eden_client::skills_window::grouping::GroupName;
use eden_client::skills_window::{
    CharacterSheet, GroupMemory, SLOTS, SealedPool, inc_enabled, text,
};
use eden_client::ui_art::RunContent;
use eden_client::ui_strings::{StringKey, StringService};
use eden_client::world::AgentId;
use eden_ui::game::inventory::posse::PosseView;
use eden_ui::game::skills_window::{AttributeView, GroupView, SkillView, SkillsWindowView};
use eden_ui::game::strings::{StringState, Strings};
use eden_ui::game::{Resources, Tree};

use super::{MAP, MOCK_AGENT, SkillsHost};

/// Frames between two re-makes of a view waiting on a string that has not
/// landed: about a second, so its keys stay asked for well inside the
/// store's sweep (`eden_ui::game::strings::SWEEP_AFTER`).
pub(super) const UNSETTLED_RETRY: u32 = 60;

/// The described bar's rows: per hotkey the skill's icon, name and description
/// at the sheet's rank, or the empty slot. `title_rank`: the agent's rank in a
/// title. `hd_ui`: the HD icon files (pref `HdUi`).
fn described_rows(
    sheet: &CharacterSheet,
    table: &SkillData,
    title_rank: impl Fn(u8) -> u32,
    ctx: DescribeContext,
    hd_ui: bool,
) -> Vec<eden_ui::game::skills_window::described::DescribedSlot> {
    use eden_ui::game::skills_window::described::DescribedSlot;
    sheet
        .bar
        .iter()
        .map(|&skill| {
            let Some(row) = (!skill.is_none()).then(|| table.row(skill)).flatten() else {
                return DescribedSlot::default();
            };
            let level = |attribute: u8| i32::try_from(sheet.effective(attribute)).unwrap_or(0);
            DescribedSlot {
                icon: table.icon_file(skill, hd_ui, false),
                elite: row.is_elite(),
                name: Some(row.name),
                description: slot_tip_description(table, skill, level, &title_rank, ctx)
                    .map(StringKey::Description),
            }
        })
        .collect()
}

fn sort_text(strings: &mut Strings, key: StringKey) -> Option<Vec<char>> {
    match strings.get(key) {
        StringState::Ready(text) => Some(
            text.rich()
                .runs
                .iter()
                .filter_map(|r| match &r.content {
                    RunContent::Text(chars) => Some(chars.iter().copied()),
                    RunContent::Slot(_) => None,
                })
                .flatten()
                .collect(),
        ),
        StringState::Failed(_) => Some(Vec::new()),
        StringState::Pending => None,
    }
}

/// The string compare on the resolved names; a pending one after every resolved one.
#[allow(
    clippy::ref_option,
    reason = "a `sort_by` comparator over the keys as stored"
)]
fn by_name(a: &Option<Vec<char>>, b: &Option<Vec<char>>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

impl SkillsHost {
    /// Each frame with the string service: the shown list's composed group
    /// names and headers (a number or a mixed number inside the name, which
    /// a [`StringKey`] cannot nest) become wire keys.
    pub fn compose_groups(&mut self, service: &mut StringService) {
        if self.window.is_none() {
            return;
        }
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let Some(sheet) = self.sheets.get(&agent) else {
            return;
        };
        let table = self.data.clone().unwrap_or_default();
        for g in sheet.groups_by(&table, self.sort_method, self.describe) {
            if matches!(g.name, GroupName::Id(_)) {
                continue;
            }
            let count = u32::try_from(g.skills.len()).unwrap_or(u32::MAX);
            let composed = [
                g.name.units(),
                g.name.heading_units(text::GROUP_HEADING, count),
            ];
            for units in composed.into_iter().flatten() {
                if self.group_wires.contains_key(&units) {
                    continue;
                }
                if let Some(wire) = eden_client::guild_window::seal(units.clone()) {
                    let key = StringKey::Wire(service.submit_wire(wire));
                    self.group_wires.insert(units, key);
                    self.dirty = true;
                }
            }
        }
    }

    /// The window follows the shown sheet.
    pub(super) fn sync_view(&mut self, tree: &mut Tree, res: &mut Resources) {
        if self.window.is_none() || self.waiting {
            return;
        }
        // Once the view settled (a later layout moving the button closes a
        // popup as stale).
        if self.shot_menu
            && !self.dirty
            && self.unsettled.is_none()
            && let Some(w) = self.window.as_mut()
        {
            self.shot_menu = false;
            w.toggle_menu(tree, eden_ui::game::skills_window::menu::MenuKind::Sort);
        }
        // A view waiting on a string is made again once one landed (or a
        // second passed), not every frame: the whole list is sorted and
        // compared each time, and a string that never lands kept it going.
        let landings = res.strings().landings();
        let retry = self.unsettled.as_mut().is_some_and(|(at, frames)| {
            *frames = frames.saturating_add(1);
            *at != landings || *frames >= UNSETTLED_RETRY
        });
        if !self.dirty && !retry {
            return;
        }
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        // The pool is the player's: a hero keeps the learned skills.
        let deck = (self.place.deck.clone())
            .filter(|_| self.place.sealed && self.posse.first() == Some(&agent));
        let all = self.whole_pool;
        let costume_mission = self.place.costume;
        let sheet = self.sheet_for(agent);
        sheet.sealed = deck.map(|deck| SealedPool { deck, all });
        sheet.costume_mission = costume_mission;
        let Some(sheet) = self.sheets.get(&agent) else {
            return;
        };
        // The skill list's attribute update: a rank's zero / non-zero flip opens
        // or closes its group.
        self.groups_open
            .entry(agent)
            .or_default()
            .sync(&sheet.levels);
        let table = self.data.clone().unwrap_or_default();
        let (view, settled) = self.view(sheet, &table, res.strings());
        self.dirty = false;
        self.unsettled = (!settled).then_some((landings, 0));
        let Some(w) = self.window.as_mut() else {
            return;
        };
        w.update(tree, &view);
        if self.applied != Some((agent, sheet.bar)) {
            let ctx = ApplyContext {
                now_ms: 0,
                player_agent: None,
                controlled: None,
                defer_latch: false,
            };
            let event = SkillbarEvent::HotKeys {
                agent: AgentId(sheet.agent),
                count: u32::try_from(SLOTS).unwrap_or(u32::MAX),
                skills: sheet.bar,
                copies: [0; SLOTS],
                flag: 1,
            };
            let mut events = Vec::new();
            // A well-formed bar: refused only past the table.
            let _ = self.state.apply(event, &ctx, &table, &mut events);
            let accessible =
                |id: SkillId, row: &SkillRow| skill_is_accessible(id, Some(row), &self.place);
            let input = eden_ui::game::skillbar::BarSync {
                state: &self.state,
                rows: &table,
                now_ms: 0,
                map: MAP,
                window_open: true,
                accessible: &accessible,
                stipulation: StipulationInputs::default(),
                tame_content: false,
                hd_ui: self.hd_ui,
                key_badges: [None; 8],
            };
            w.bar.agent = AgentId(sheet.agent);
            w.bar.sync(tree, &input, &events);
            self.applied = Some((agent, sheet.bar));
        }
    }

    /// `skill` as the window shows it, in the list and under the pointer;
    /// `None` without a record.
    pub(super) fn skill_view(&self, table: &SkillData, skill: SkillId) -> Option<SkillView> {
        let row = table.row(skill)?;
        Some(SkillView {
            skill,
            row,
            energy: table.energy_cost(skill).unwrap_or(0),
            icon: table.icon_file(skill, self.hd_ui, false),
            locked: !skill_is_accessible(skill, Some(&row), &self.place),
        })
    }

    /// The shown sheet as the window's view; `false` while a name the order
    /// depends on is still in flight.
    #[allow(clippy::too_many_lines, reason = "the window's view, field by field")]
    pub fn view(
        &self,
        sheet: &CharacterSheet,
        table: &SkillData,
        strings: &mut Strings,
    ) -> (SkillsWindowView, bool) {
        let mut settled = true;
        let avail = sheet.avail();
        let attributes = sheet
            .attribute_lines(table)
            .into_iter()
            .map(|l| AttributeView {
                attribute: l.attribute,
                name: table
                    .attribute_name_id(l.attribute)
                    .unwrap_or(text::NO_AGENT),
                level: l.level,
                effective: l.effective,
                inc: l.inc.map(|cost| (cost, inc_enabled(cost, avail, 0, 0))),
                dec: (l.level > 0).then_some(l.dec),
            })
            .collect();
        let profession_name =
            |p: u8| eden_client::labels::profession_string_id(p).unwrap_or(text::NO_AGENT);
        let choices = sheet.secondary_choices();
        let professions: Vec<StringKey> = choices
            .iter()
            .map(|&i| {
                if i == 0 {
                    StringKey::Id(profession_name(sheet.primary))
                } else {
                    StringKey::nested(
                        text::PROFESSION_PAIR,
                        &[profession_name(sheet.primary), profession_name(i)],
                    )
                    .unwrap_or(StringKey::Id(profession_name(i)))
                }
            })
            .collect();
        let profession = choices
            .iter()
            .position(|&i| i == sheet.secondary)
            .unwrap_or(0);
        // The header's slot holds the old count until this one lands
        // (`eden_ui::game::strings`' hold; it blinked).
        let points = StringKey::numbered(text::POINTS, &[avail, sheet.total])
            .unwrap_or(StringKey::Id(text::NO_AGENT));
        let (title, skills_title) = self.titles.get(&sheet.agent).copied().unwrap_or((
            StringKey::Id(text::TITLE),
            StringKey::nested(text::SKILLS_OF, &[text::NO_AGENT])
                .unwrap_or(StringKey::Id(text::NO_AGENT)),
        ));
        let costume_mission = self.place.costume;
        let title = if costume_mission {
            StringKey::Id(text::COSTUME_TITLE)
        } else {
            title
        };
        // Without the table every skill drops out of the list: say why.
        let skills_title = if self.data.is_none() {
            StringKey::Eden {
                text: eden_client::eden_text::EdenText::SkillsNoTable,
                num: None,
            }
        } else {
            skills_title
        };
        let mut groups: Vec<(u32, Option<Vec<char>>, GroupView)> = sheet
            .groups_by(table, self.sort_method, self.describe)
            .into_iter()
            .map(|g| {
                let count = u32::try_from(g.skills.len()).unwrap_or(u32::MAX);
                let (name, heading) = if let GroupName::Id(name) = g.name {
                    let heading = StringKey::nested_numbered(text::GROUP_HEADING, &[name], count)
                        .unwrap_or(StringKey::Id(name));
                    (StringKey::Id(name), heading)
                } else {
                    // Composed by `compose_groups`; the template until then.
                    let wire = |units: Option<Vec<u16>>| {
                        units.and_then(|u| self.group_wires.get(&u).copied())
                    };
                    let name = wire(g.name.units());
                    let heading = wire(g.name.heading_units(text::GROUP_HEADING, count));
                    settled &= name.is_some() && heading.is_some();
                    let fallback = StringKey::Id(g.name.id());
                    (name.unwrap_or(fallback), heading.unwrap_or(fallback))
                };
                let mut skills: Vec<(Option<Vec<char>>, SkillView)> = g
                    .skills
                    .iter()
                    .filter_map(|&skill| {
                        let view = self.skill_view(table, skill)?;
                        Some((sort_text(strings, StringKey::Id(view.row.name)), view))
                    })
                    .collect();
                settled &= skills.iter().all(|(k, _)| k.is_some());
                skills.sort_by(|a, b| by_name(&a.0, &b.0).then(a.1.skill.cmp(&b.1.skill)));
                let key = sort_text(strings, name);
                (
                    g.sort_key,
                    key,
                    GroupView {
                        key: g.key,
                        heading,
                        open: self.groups_open.get(&sheet.agent).map_or_else(
                            || GroupMemory::default().is_open(g.key),
                            |m| m.is_open(g.key),
                        ),
                        skills: skills.into_iter().map(|(_, s)| s).collect(),
                    },
                )
            })
            .collect();
        settled &= groups.iter().all(|(_, k, _)| k.is_some());
        // The client's group sort: the sort key, then the name.
        groups.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| by_name(&a.1, &b.1))
                .then(a.2.key.cmp(&b.2.key))
        });
        let in_outpost = matches!(self.map(), MapKind::Outpost);
        let view = SkillsWindowView {
            costume_mission,
            bar_help: (!in_outpost).then_some(if costume_mission {
                text::NOT_IN_COSTUME_MISSION
            } else {
                text::NOT_IN_OUTPOST
            }),
            list_help: (groups.is_empty() && self.data.is_some()).then_some(text::EMPTY_LIST),
            title,
            posse: PosseView {
                agents: self.posse.clone(),
                selected: Some(sheet.agent),
            },
            professions,
            profession,
            profession_enabled: in_outpost && choices.len() > 1,
            points,
            attributes_open: !self.attributes_closed,
            attributes,
            skills_title,
            view_mode: self.view_mode,
            sort_method: self.sort_method,
            sealed: self.place.sealed.then_some(self.whole_pool),
            mission_map: self.mission_map,
            groups: groups.into_iter().map(|(_, _, g)| g).collect(),
            skills_open: !self.skills_closed,
            described: described_rows(
                sheet,
                table,
                |title| self.title_rank(sheet.agent, title),
                self.describe,
                self.hd_ui,
            ),
        };
        (view, settled)
    }
}
