//! GWToolbox's Target Info window
//! (`Windows/TargetInfoWindow.{h,cpp}`, `upstream/dev`), hidden by default
//! (`EdenTargetInfoWindow`), its close box turning its switch off. The
//! wiki's rules are `eden_client::qol::target_info`'s; the fetch is
//! `eden_session::web_feeds::target_info`'s, on while the window shows.
//!
//! | here | GWToolbox |
//! |---|---|
//! | the target's name handed to [`TargetInfo::set_target`] | `OnUIMessage(kChangeTarget)`: a living NPC's or a gadget's encoded name |
//! | a new controlled agent → [`TargetInfo::map_loaded`] | `kMapLoaded` (**OURS**: Eden's world UI has no map-loaded call; a new instance gives a new controlled agent) |
//! | [`SkillNames`] | `DecodeSkillNames`: every skill's name in English, the first skill id per name |
//! | hidden while no living NPC is targeted (`EdenTargetInfoAutoHide`, on) | `auto_hide` collapses the window then (**OURS**: hidden, not collapsed to its title bar; shown for a player whose equipment is known) |
//! | [`rows`] | `Draw`: "No target info", "Target info pending...", the name, the infobox rows, "Skills Used:", "Skills Offered:", "Armor Ratings:", "Items Dropped:", "Notes:" |
//! | [`Lines::links`] | a click on a skill opens its wiki page, on a damage type its page, on an item the wiki's search |
//! | `EdenText::TargetInfoViewMore`'s button | "View More on Guild Wars Wiki": the wiki's search for the target's name |
//!
//! The words are GWToolbox's own, in the UI's language (**OURS**:
//! GWToolbox's are English); the wiki's rows stay the English wiki's. The
//! title is the Options row's text. **OURS:** the rows after the name that Eden holds
//! itself (agent id, model id, level, professions, allegiance), shown with
//! or without the wiki; one text line per row (GWToolbox's two-column
//! skill / item / armour tables are one column); the name is the client's
//! language (GWToolbox decodes it in English; Eden's coded names resolve in
//! the current language only); the equipment of a player, a hero or a
//! henchman ([`equipment`]); the rows are made again only when something in
//! them changes ([`Made`]). **OURS:** a name someone typed (a mercenary
//! hero's, a pet's) is never handed over, so no such name is searched on the
//! wiki; a player's never is, there as here. **Not built:** the infobox
//! image, the skill, item and damage-type icons and the skills' description
//! tooltips.
//!
//! Source: GWToolbox++
//! `TargetInfoWindow.{h,cpp}` (`upstream/dev`).

use std::collections::{BTreeMap, HashMap};

use eden_client::agent_text::filter::Relation;
use eden_client::armory::EquipSlot;
use eden_client::eden_text::{EdenText, resolve};
use eden_client::inventory::census::without_literals;
use eden_client::inventory::naming::readout::{Readout, TableRow, WornSlot};
use eden_client::inventory::naming::{ItemTables, NoTables};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::target_info::{State, TargetInfo, WikiPage};
use eden_client::quest_path::qol::{page_url, search_url, skill_url};
use eden_client::skill::{SkillData, SkillId};
use eden_client::target_bar::{MODEL_TAG_MASK, MODEL_TAG_PLAYER};
use eden_client::ui_art::RunContent;
use eden_client::ui_strings::{Language, StringKey, StringService, UiText, WireText};
use eden_client::world::AgentKind;
use eden_ui::game::list_window::{ListRow, ListWindow, Piece};
use eden_ui::game::{Notify, Rect, Resources, Tree};

use super::super::WorldUi;
use eden_world::agent_view::hud::Identity;

mod equipment;
mod items_shot;

/// The window's frame name.
const FRAME_NAME: &str = "QolTargetInfo";
/// A heading row's colour (**OURS**: the list's name colour, as the
/// Observer windows').
const HEADING: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];
/// A plain row's colour.
const TEXT: [u8; 4] = [0xff; 4];

/// The window, the infos and what they follow.
#[derive(Debug, Default)]
pub(super) struct TargetInfoHost {
    window: Option<ListWindow>,
    info: TargetInfo,
    /// The target last seen.
    target: Option<u32>,
    /// Its name has been handed over (or it has none to hand).
    named: bool,
    /// The controlled agent last seen.
    controlled: Option<u32>,
    skills: SkillNames,
    /// What the target wears.
    equipment: equipment::Equipment,
    /// What the shown rows were made from; `None`: none are shown.
    made: Option<Made>,
    /// The shown rows' wiki pages ([`Lines::links`]).
    links: Vec<(usize, String)>,
    /// The shown "Advanced" row ([`Lines::advanced`]).
    advanced: Option<usize>,
}

/// What the rows are made from: they are made again when one of these is
/// another.
#[derive(Debug, PartialEq)]
struct Made {
    local: Option<Local>,
    /// The wiki's answer: where it is and its search word.
    wiki: Option<(State, String)>,
    /// [`SkillNames::ready`].
    skills: bool,
    /// [`equipment::Equipment::turn`].
    equipment: u32,
}

/// The window's rows, and the ones a click opens the wiki on.
#[derive(Debug, Default)]
pub(super) struct Lines {
    /// The rows, top first.
    pub(super) rows: Vec<ListRow>,
    /// A row's index and its wiki URL.
    pub(super) links: Vec<(usize, String)>,
    /// The "Advanced" row's index: a click opens or closes the raw values.
    advanced: Option<usize>,
}

impl TargetInfoHost {
    /// Puts `lines` in the window, its wiki button shown with `more`.
    fn show(&mut self, tree: &mut Tree, lines: Lines, more: bool) {
        self.links = lines.links;
        self.advanced = lines.advanced;
        let Some(w) = self.window.as_mut() else {
            return;
        };
        let wiki = self.links.iter().map(|&(i, _)| i);
        w.set_links(tree, wiki.chain(self.advanced).collect());
        w.set_expander(tree, self.advanced.map(|at| (at, self.equipment.advanced)));
        w.show_button(tree, more);
        w.set(tree, lines.rows);
    }
}

impl Lines {
    fn push(&mut self, row: ListRow) {
        self.rows.push(row);
    }

    /// A row that opens `url` (a plain one without).
    fn push_link(&mut self, row: ListRow, url: Option<String>) {
        if let Some(url) = url {
            self.links.push((self.rows.len(), url));
        }
        self.rows.push(row);
    }
}

/// `DecodeSkillNames`: every skill's name in English, asked of the string
/// service ([`StringService::request_in`]).
#[derive(Debug, Default)]
struct SkillNames {
    /// The epoch the names were asked under (`None`: not asked).
    asked: Option<u32>,
    /// The install has no English row: no skill is matched.
    unavailable: bool,
    /// Name id → the first skill id with it.
    ids: BTreeMap<u32, u32>,
    /// Name id → its English text, as landed.
    landed: BTreeMap<u32, String>,
    /// English name → name id (the first skill's), once all have landed.
    by_name: Option<HashMap<String, u32>>,
}

impl SkillNames {
    /// The names are known (or never will be).
    fn ready(&self) -> bool {
        self.unavailable || self.by_name.is_some()
    }

    /// One frame: the names asked (again, at a new epoch), the landed ones
    /// taken, the map built once all are in.
    fn feed(&mut self, service: &mut StringService, data: Option<&SkillData>) {
        if self.unavailable {
            return;
        }
        if self.asked != Some(service.epoch()) {
            let Some(data) = data else {
                return;
            };
            self.asked = Some(service.epoch());
            self.ids.clear();
            self.landed.clear();
            self.by_name = None;
            for skill in (0..data.len()).filter_map(|i| u32::try_from(i).ok()) {
                if let Some(r) = data.get(SkillId(skill)).filter(|r| r.name_id != 0) {
                    self.ids.entry(r.name_id).or_insert(skill);
                }
            }
            for &name in self.ids.keys() {
                if !service.request_in(StringKey::Id(name), Language::ENGLISH) {
                    self.unavailable = true;
                    tracing::info!("target info: the install has no English text row; no skills");
                    return;
                }
            }
        }
        if self.by_name.is_some() {
            return;
        }
        let ids = &self.ids;
        let ours = |language: Language, key: StringKey| {
            language == Language::ENGLISH && matches!(key, StringKey::Id(n) if ids.contains_key(&n))
        };
        for (_, landed) in service.poll_in(ours) {
            if let StringKey::Id(name) = landed.key {
                let text = landed.result.map_or_default(|t| plain_text(&t));
                self.landed.insert(name, text);
            }
        }
        if self.landed.len() < self.ids.len() {
            return;
        }
        // "Only match the first of this name to the id": by skill id.
        let mut firsts: Vec<(u32, u32)> = self.ids.iter().map(|(&n, &s)| (s, n)).collect();
        firsts.sort_unstable();
        let mut by_name = HashMap::new();
        for (_, name) in firsts {
            if let Some(text) = self.landed.get(&name).filter(|t| !t.is_empty()) {
                by_name.entry(text.clone()).or_insert(name);
            }
        }
        self.by_name = Some(by_name);
    }

    /// `skill_ids_by_name` over `names`: the known ones' name ids, each
    /// once.
    fn keys(&self, names: &[String]) -> Vec<u32> {
        let Some(by_name) = self.by_name.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for id in names.iter().filter_map(|n| by_name.get(n)) {
            if !out.contains(id) {
                out.push(*id);
            }
        }
        out
    }
}

/// A resolved string's text runs.
fn plain_text(text: &UiText) -> String {
    text.rich()
        .runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(t) => Some(t.as_slice()),
            RunContent::Slot(_) => None,
        })
        .flatten()
        .collect()
}

/// Whether a living agent is a player's character; `None`: not living.
fn is_player(identity: &Identity) -> Option<bool> {
    let living = !matches!(identity.kind, AgentKind::Item | AgentKind::Gadget(_));
    living.then_some(identity.model_id & MODEL_TAG_MASK == MODEL_TAG_PLAYER)
}

/// Someone typed (part of) `name`: a player's character's, a mercenary
/// hero's or a pet's.
fn is_typed(name: &WireText) -> bool {
    without_literals(name).as_ref() != Some(name)
}

/// GWCA's `Allegiance` names (as `Relation`'s), in the UI's language.
const fn relation_name(relation: Relation) -> EdenText {
    match relation {
        Relation::Ally => EdenText::TargetInfoAlly,
        Relation::Neutral => EdenText::TargetInfoNeutral,
        Relation::Enemy => EdenText::TargetInfoEnemy,
        Relation::SpiritPet => EdenText::TargetInfoSpiritPet,
        Relation::Minion => EdenText::TargetInfoMinion,
        Relation::Npc => EdenText::TargetInfoNpc,
    }
}

/// Eden's string `text`, `%num1%` = `num`.
const fn eden(text: EdenText, num: Option<u32>) -> Piece {
    Piece::Key(StringKey::Eden { text, num })
}

/// A row of Eden's string `text` (`%num1%` = `num`).
fn says(text: EdenText, num: Option<u32>) -> ListRow {
    line(vec![eden(text, num)], TEXT)
}

fn line(text: Vec<Piece>, colour: [u8; 4]) -> ListRow {
    ListRow {
        agent: None,
        selected: false,
        bar: None,
        health: None,
        text,
        colour,
        pips: 0,
        columns: Default::default(),
    }
}

fn plain(text: impl Into<String>) -> ListRow {
    line(vec![Piece::Plain(text.into())], TEXT)
}

fn heading(text: EdenText) -> ListRow {
    line(vec![eden(text, None)], HEADING)
}

/// What Eden holds of the target itself (**OURS**).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Local {
    /// The agent id.
    pub(super) agent: u32,
    /// Its coded name.
    pub(super) name: Option<StringKey>,
    /// Its untagged model id.
    pub(super) model: Option<u32>,
    /// Its level (0: unknown).
    pub(super) level: u32,
    /// Its professions' names.
    pub(super) professions: Vec<u32>,
    /// Its relation to the player.
    pub(super) relation: Option<Relation>,
}

/// `Draw`'s body: the target Eden holds (`local`), what it wears (`worn`:
/// [`equipment::Equipment::rows`]), then the wiki's part of `info` with skill
/// names matched by `skills`.
fn rows(
    local: Option<&Local>,
    worn: Option<(Vec<ListRow>, usize)>,
    info: &TargetInfo,
    skills: &SkillNames,
) -> Lines {
    let mut rows = Lines::default();
    if let Some(l) = local {
        let mut name = line(
            vec![l.name.map_or_else(
                || eden(EdenText::TargetInfoAgent, Some(l.agent)),
                Piece::Key,
            )],
            HEADING,
        );
        name.agent = Some(l.agent);
        rows.push(name);
        rows.push(says(EdenText::TargetInfoAgentId, Some(l.agent)));
        if let Some(model) = l.model {
            rows.push(says(EdenText::TargetInfoModelId, Some(model)));
        }
        if l.level != 0 {
            rows.push(says(EdenText::TargetInfoLevel, Some(l.level)));
        }
        if !l.professions.is_empty() {
            let mut text = vec![
                eden(EdenText::TargetInfoProfession, None),
                Piece::Plain(" ".into()),
            ];
            for (i, &p) in l.professions.iter().enumerate() {
                if i > 0 {
                    text.push(Piece::Plain("/".into()));
                }
                text.push(Piece::Key(StringKey::Id(p)));
            }
            rows.push(line(text, TEXT));
        }
        if let Some(r) = l.relation {
            let text = vec![
                eden(EdenText::TargetInfoAllegiance, None),
                Piece::Plain(" ".into()),
                eden(relation_name(r), None),
            ];
            rows.push(line(text, TEXT));
        }
        rows.push(plain(""));
    }
    let wears = worn.is_some();
    if let Some((worn, advanced)) = worn {
        rows.advanced = Some(rows.rows.len().saturating_add(advanced));
        rows.rows.extend(worn);
    }
    let Some(entry) = info.current() else {
        if !wears {
            rows.push(says(EdenText::TargetInfoNone, None));
        }
        return rows;
    };
    if wears {
        rows.push(plain(""));
    }
    if entry.state != State::Done || !skills.ready() {
        rows.push(says(EdenText::TargetInfoPending, None));
        return rows;
    }
    wiki_rows(&mut rows, &entry.page, skills);
    rows
}

/// The wiki's part of `Draw`.
fn wiki_rows(rows: &mut Lines, page: &WikiPage, skills: &SkillNames) {
    for (key, value) in &page.infobox {
        rows.push(plain(format!("{key}: {value}")));
    }
    for (title, names) in [
        (EdenText::TargetInfoSkillsUsed, &page.skills),
        (EdenText::TargetInfoSkillsOffered, &page.skills_offered),
    ] {
        let keys = skills.keys(names);
        if keys.is_empty() {
            continue;
        }
        rows.push(heading(title));
        for k in keys {
            let url = skills.ids.get(&k).map(|&skill| skill_url(skill));
            rows.push_link(line(vec![Piece::Key(StringKey::Id(k))], TEXT), url);
        }
    }
    if !page.armor_ratings.is_empty() {
        rows.push(heading(EdenText::TargetInfoArmorRatings));
        for (damage_type, rating) in &page.armor_ratings {
            let url = (!damage_type.is_empty()).then(|| page_url(damage_type));
            rows.push_link(plain(format!("{damage_type}: {rating}")), url);
        }
    }
    if !page.items_dropped.is_empty() {
        rows.push(heading(EdenText::TargetInfoItemsDropped));
        for item in &page.items_dropped {
            rows.push_link(plain(item), search_url(item));
        }
    }
    if !page.notes.is_empty() {
        rows.push(heading(EdenText::TargetInfoNotes));
        for note in &page.notes {
            rows.push(plain(note));
        }
    }
}

/// The button's wiki search: the target's name once its info is in
/// (`wiki_search_term`).
fn more_url(info: &TargetInfo, skills: &SkillNames) -> Option<String> {
    let entry = info.current()?;
    (entry.state == State::Done && skills.ready())
        .then(|| search_url(&entry.term))
        .flatten()
}

/// Opens the window titled `title`, its button hidden.
fn open_window(tree: &mut Tree, title: &str) -> ListWindow {
    let mut w = ListWindow::open(
        tree,
        title,
        FRAME_NAME,
        eden_ui::game::toolbox::key::TARGET_INFO,
    );
    w.add_button(
        tree,
        StringKey::Eden {
            text: EdenText::TargetInfoViewMore,
            num: None,
        },
    );
    w
}

/// The shot page: an **invented** foe's info, its wiki rows linked and the
/// button shown.
pub(super) fn shot_window(tree: &mut Tree, title: &str, local: &Local) -> ListWindow {
    let mut info = TargetInfo::default();
    info.set_target(Some("Invented Foe"));
    info.fail_waiting();
    let mut lines = rows(Some(local), None, &info, &SkillNames::default());
    let page = WikiPage {
        infobox: vec![("Type".into(), "Invented".into())],
        armor_ratings: vec![("Blunt".into(), "60".into()), ("Cold".into(), "80".into())],
        items_dropped: vec!["Invented Claw".into()],
        ..WikiPage::default()
    };
    lines.rows.pop();
    wiki_rows(&mut lines, &page, &SkillNames::default());
    let mut w = open_window(tree, title);
    tree.set_rect(w.window, SHOT_RECT);
    w.set_links(tree, lines.links.iter().map(|&(i, _)| i).collect());
    w.show_button(tree, true);
    w.set(tree, lines.rows);
    w
}

/// The shot page's window, tall enough for every row and the button.
const SHOT_RECT: Rect = Rect::new(120.0, 10.0, 300.0, 370.0);

impl WorldUi {
    /// Whose worn items a readout shows: the selected agent (`true`), else
    /// the player's own character.
    pub fn readout_agent(&self) -> Option<(u32, bool)> {
        let selected = self.party_host.selected();
        let agent = selected.or_else(|| self.party_host.controlled())?;
        Some((agent, selected.is_some()))
    }

    /// The readout of `held`, the item ids by `EquipSlot` index
    /// (`SessionWorld::equipment_ids`), in the order the server sends the
    /// slots; a slot past `held` was never sent and is left out.
    pub fn worn_readout(&mut self, held: &[u32]) -> Readout {
        let slots: Vec<(EquipSlot, u32, Option<TableRow>)> = EquipSlot::BY_CHAR_SLOT
            .into_iter()
            .filter_map(|slot| {
                let id = *held.get(slot.index())?;
                Some((slot, id, self.inventory_host.pvp_table_row(id)))
            })
            .collect();
        let data = self.skill_host.data();
        let tables: &dyn ItemTables = data.as_ref().map_or(&NoTables, |d| d);
        let worn: Vec<WornSlot<'_>> = slots
            .into_iter()
            .map(|(slot, id, table)| WornSlot {
                slot,
                id,
                item: self.inventory_host.item(id),
                table,
            })
            .collect();
        Readout::of(&worn, tables)
    }

    /// A notify on the window: a linked row's press or the button's opens
    /// its wiki page, the "Advanced" row's opens or closes the raw values.
    pub(in crate::world_ui) fn target_info_notify(&mut self, n: Notify) -> bool {
        let host = &mut self.hud.target_info;
        let Some(w) = host.window.as_ref() else {
            return false;
        };
        let url = if let Some(row) = w.link_clicked(n) {
            if host.advanced == Some(row) {
                host.equipment.toggle_advanced();
                return true;
            }
            host.links
                .iter()
                .find(|&&(i, _)| i == row)
                .map(|(_, url)| url.clone())
        } else if w.button_pressed(n) {
            more_url(&host.info, &host.skills)
        } else {
            return false;
        };
        if let Some(url) = url {
            self.web.open_wiki(url);
        }
        true
    }

    /// What Eden holds of the target `agent`, named `name`.
    fn target_local(&self, agent: u32, name: Option<StringKey>, i: &Identity) -> Local {
        let own = self.name_context.own.as_ref().map(|o| o.team_token);
        Local {
            agent,
            name,
            model: (!matches!(i.kind, AgentKind::Item)).then_some(i.model_id & !MODEL_TAG_MASK),
            level: self.party_host.stats().get(agent).map_or(0, |h| h.level),
            professions: self
                .party_host
                .professions_of(agent)
                .map_or_default(|(a, b)| {
                    [a, b]
                        .into_iter()
                        .filter(|&p| p != 0)
                        .filter_map(eden_client::profession_string_id)
                        .collect()
                }),
            relation: (!matches!(i.kind, AgentKind::Item | AgentKind::Gadget(_)))
                .then_some(own)
                .flatten()
                .map(|own| {
                    eden_client::target_bar::relation(i.team_token, own, i.model_id, i.class_flags)
                }),
        }
    }

    /// One frame of the Target Info window: open or closed by its switch,
    /// hidden while no living NPC and no player with known equipment is
    /// targeted (`auto_hide`), the target's info and equipment followed, the
    /// wiki fetched while it shows. `worn_by` is an agent's item ids
    /// (`SessionWorld::equipment_ids`).
    pub fn target_info_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        worn_by: &dyn Fn(u32) -> Option<Vec<u32>>,
    ) {
        let get = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
        let on = get(EdenPref::TargetInfoWindow);
        let auto_hide = get(EdenPref::TargetInfoAutoHide);
        let controlled = self.party_host.controlled();
        let target = self.party_host.selected();
        let identity = target.and_then(|t| self.name_identity(t));
        let player = identity.as_ref().and_then(is_player);
        // `GetIsLivingType() && IsNPC()`.
        let npc = player == Some(false);
        let gadget = identity
            .as_ref()
            .is_some_and(|i| matches!(i.kind, AgentKind::Gadget(_)));
        let name = target.and_then(|t| self.party_host.name_of(t));
        let worn = target
            .filter(|t| {
                on && (player == Some(true) || (npc && self.party_host.party_members().contains(t)))
            })
            .and_then(|t| Some((t, worn_by(t)?)));
        let data = if on { self.skill_host.data() } else { None };
        let host = &mut self.hud.target_info;
        if controlled != host.controlled {
            host.controlled = controlled;
            host.info.map_loaded();
            host.target = None;
        }
        // `kChangeTarget`: the name once it has landed.
        if target != host.target {
            host.target = target;
            host.named = false;
            host.info.set_target(None);
        }
        if !host.named {
            let names = &self.name_context.names;
            let typed = target.and_then(|t| names.get(&t)).is_some_and(is_typed);
            if typed || !(npc || gadget) {
                host.named = true;
            } else if let Some(text) = name.and_then(|k| super::travel::text_of(res, k)) {
                host.info.set_target(Some(&String::from_iter(text)));
                host.named = true;
            }
        }
        let shown = on && (!auto_hide || npc || worn.is_some());
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            if !self.web_feeds.target_info_frame(false, &mut host.info) {
                host.info.fail_waiting();
            }
            self.follow_equipment(res, service, None);
            return;
        }
        host.skills.feed(service, data.as_ref());
        if !self
            .web_feeds
            .target_info_frame(host.skills.ready(), &mut host.info)
        {
            host.info.fail_waiting();
        }
        self.follow_equipment(res, service, worn);
        let local = target
            .zip(identity.as_ref())
            .map(|(agent, i)| self.target_local(agent, name, i));
        let host = &mut self.hud.target_info;
        if host.window.is_none() {
            let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
            let title = resolve(EdenText::OptionsTargetInfoWindow, None, language);
            host.window = Some(open_window(tree, &title));
            host.made = None;
        }
        let made = Made {
            local,
            wiki: host.info.current().map(|e| (e.state, e.term.clone())),
            skills: host.skills.ready(),
            equipment: host.equipment.turn(),
        };
        if host.made.as_ref() == Some(&made) {
            if let Some(w) = host.window.as_ref() {
                w.fit(tree);
            }
        } else {
            let worn = host.equipment.rows();
            let lines = rows(made.local.as_ref(), worn, &host.info, &host.skills);
            let more = more_url(&host.info, &host.skills).is_some();
            host.show(tree, lines, more);
            host.made = Some(made);
        }
        let closed = host.window.as_ref().is_some_and(|w| w.take_closed(tree));
        if closed {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::TargetInfoWindow), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::quest_path::qol::is_wiki_url;
    use eden_ui::game::test_support;

    use super::*;

    /// A skill row opens `Game_link:Skill_<id>` of its first skill, a damage
    /// type its page, an item the wiki's search; the headings and the notes
    /// are no links; the button searches for the target's name. Catches a link
    /// on the wrong row, the name id taken for the skill's, and an address the
    /// opener refuses.
    #[test]
    fn the_wiki_rows_and_the_button_open_their_pages() {
        let skills = SkillNames {
            ids: BTreeMap::from([(900, 7)]),
            by_name: Some(HashMap::from([("Flare".to_owned(), 900)])),
            ..SkillNames::default()
        };
        let page = WikiPage {
            skills: vec!["Flare".into()],
            armor_ratings: vec![("Cold damage".into(), "60".into())],
            items_dropped: vec!["Fang Husk".into()],
            notes: vec!["A note".into()],
            ..WikiPage::default()
        };
        let mut lines = Lines::default();
        wiki_rows(&mut lines, &page, &skills);
        let url = |tail: &str| format!("https://wiki.guildwars.com/wiki/{tail}");
        let want = [
            (1, url("Game_link:Skill_7")),
            (3, url("Cold_damage")),
            (5, url("?search=Fang+Husk")),
        ];
        assert_eq!(lines.links, want);
        assert!(lines.links.iter().all(|(_, u)| is_wiki_url(u)));

        let mut tree = test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        let host = &mut ui.hud.target_info;
        host.skills = skills;
        host.links = lines.links;
        host.info.set_target(Some("Skree [12]"));
        let mut w = open_window(&mut tree, "Target Info");
        w.set(&mut tree, lines.rows);
        let list = w.list;
        host.window = Some(w);
        assert_eq!(more_url(&host.info, &host.skills), None, "still fetching");
        host.info.fail_waiting();
        assert_eq!(
            more_url(&host.info, &host.skills),
            Some(url("?search=Skree"))
        );
        assert!(ui.target_info_notify(Notify::Selected { id: list, index: 3 }));
        assert_eq!(ui.web.take_wiki_urls(), [url("Cold_damage")]);
        assert!(!ui.target_info_notify(Notify::Activated(list)));
    }

    /// The window's frame over made-up agents: its switch on, its auto-hide
    /// at its default (on).
    struct Session {
        tree: Tree,
        res: Resources,
        service: StringService,
        ui: WorldUi,
    }

    impl Session {
        fn new() -> Self {
            let mut tree = test_support::tree([1280, 800]);
            let mut ui = WorldUi::default();
            ui.options
                .set_pref(PrefId::Eden(EdenPref::TargetInfoWindow), 1);
            ui.pump_items(items_shot::items(), &mut tree);
            Self {
                tree,
                res: test_support::resources(),
                service: StringService::unavailable(),
                ui,
            }
        }

        /// Agent `id`, no player's character, named `name`.
        fn npc(&mut self, id: u32, name: &WireText) {
            self.ui.seed_invented_player(id, &mut self.service);
            let context = &mut self.ui.name_context;
            if let Some(i) = std::rc::Rc::make_mut(&mut context.identities).get_mut(&id) {
                i.model_id = 0x2000_0000 | 0x11d7;
            }
            std::sync::Arc::make_mut(&mut context.names).insert(id, name.clone());
            let _ = self.ui.party_host.name_agent(id, name, &mut self.service);
        }

        /// One frame with `agent` targeted, which was sent `held`.
        fn frame(&mut self, agent: u32, held: Option<&[u32]>) {
            self.ui
                .party_host
                .set_selected(&mut self.tree, Some(agent), 0);
            self.ui
                .target_info_frame(&mut self.tree, &mut self.res, &mut self.service, &|a| {
                    held.filter(|_| a == agent).map(<[u32]>::to_vec)
                });
        }

        fn land(&mut self, key: StringKey, text: &str) {
            let strings = self.res.strings();
            let _ = strings.get(key);
            let epoch = strings.epoch();
            let rich = eden_client::ui_art::RichText::from_text(text);
            strings.land(eden_client::ui_strings::Landed {
                key,
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(rich))),
            });
        }

        /// Whether the window shows Eden's string `text`; `None`: hidden.
        fn says(&mut self, text: EdenText) -> Option<bool> {
            let rows = self.rows()?;
            let mut pieces = rows.iter().flat_map(|r| &r.text);
            Some(pieces.any(|p| *p == eden(text, None)))
        }

        /// The shown rows; `None`: hidden.
        fn rows(&mut self) -> Option<Vec<ListRow>> {
            let w = self.ui.hud.target_info.window.as_ref()?;
            Some(w.rows(&mut self.tree))
        }

        /// The word the wiki is searched for.
        fn term(&self) -> Option<String> {
            Some(self.ui.hud.target_info.info.current()?.term.clone())
        }
    }

    /// With auto-hide on the window shows for a player whose equipment is
    /// known and not for one whose is not; a hero's shows too, a foe's does
    /// not. The wiki is asked for a foe's name, and never for a player's or
    /// for one someone typed (a mercenary hero's). Catches the window hidden
    /// over a player, and a player's name sent to a web site.
    #[test]
    fn a_players_equipment_shows_and_no_players_name_goes_to_the_wiki() {
        use eden_client::session::flow::mock::MOCK_HEROES;
        const FOE: u32 = 9040;
        const MERCENARY: u32 = 9041;
        let mut s = Session::new();
        let held = items_shot::held();
        s.ui.seed_invented_player(items_shot::PLAYER, &mut s.service);
        let name = s.ui.party_host.name_of(items_shot::PLAYER);
        s.land(name.expect("a name"), "Invented Player");
        s.frame(items_shot::PLAYER, None);
        assert_eq!(s.says(EdenText::TargetInfoEquipment), None, "not known");
        for _ in 0..2 {
            s.frame(items_shot::PLAYER, Some(&held));
            assert_eq!(s.says(EdenText::TargetInfoEquipment), Some(true));
            assert_eq!(s.says(EdenText::TargetInfoNone), Some(false));
            assert_eq!(s.term(), None, "a player's name");
            let host = &mut s.ui.hud.target_info;
            assert_eq!(host.info.take_fetch(), None);
            assert_eq!(more_url(&host.info, &host.skills), None);
        }

        let coded = eden_client::guild_window::seal(vec![0x279d, 0]).expect("a name");
        let typed: Vec<u16> = "Invented Hero".encode_utf16().collect();
        let typed = eden_client::agent_text::names::player_name(&typed).expect("a name");
        for (id, name, text, term) in [
            (FOE, &coded, "Invented Foe", Some("Invented Foe")),
            (MERCENARY, &typed, "Invented Hero", None),
        ] {
            s.npc(id, name);
            let key = s.ui.party_host.name_of(id).expect("a name");
            s.land(key, text);
            s.frame(id, Some(&held));
            assert_eq!(s.says(EdenText::TargetInfoEquipment), Some(false), "{text}");
            assert_eq!(s.term().as_deref(), term, "{text}");
        }

        s.ui.party_host
            .pump(&mut s.tree, eden_feeds::party_feed::mock_party(7));
        let hero = MOCK_HEROES[0].0;
        s.npc(hero, &coded);
        s.frame(hero, Some(&held));
        assert_eq!(s.says(EdenText::TargetInfoEquipment), Some(true));
    }

    /// The rows are made when the target, a slot, an item, a text or
    /// "Advanced" changes, and by no other frame: an emptied window stays
    /// empty. The strings go back when the window hides. Catches rows built
    /// each frame, a change that is not shown, and strings kept for good.
    #[test]
    fn the_rows_are_made_again_only_on_a_change() {
        const OTHER: u32 = 9038;
        /// Whether a frame made the rows, the window emptied before it.
        fn made(s: &mut Session, agent: u32, held: &[u32]) -> bool {
            if let Some(w) = s.ui.hud.target_info.window.as_mut() {
                w.set(&mut s.tree, Vec::new());
            }
            s.frame(agent, Some(held));
            !s.rows().expect("shown").is_empty()
        }
        let mut s = Session::new();
        for id in [items_shot::PLAYER, OTHER] {
            s.ui.seed_invented_player(id, &mut s.service);
        }
        let names = s.service.wires();
        let mut held = items_shot::held();
        let player = items_shot::PLAYER;
        assert!(made(&mut s, player, &held), "opened");
        assert!(!made(&mut s, player, &held) && !made(&mut s, player, &held));

        let key = s.ui.hud.target_info.equipment.keys();
        s.land(*key.first().expect("its texts"), "text");
        assert!(made(&mut s, player, &held), "a text came");
        assert!(!made(&mut s, player, &held));

        s.ui.pump_items(
            vec![eden_link::game::ItemMessage::Profession {
                item: items_shot::FEET,
                profession: 3,
            }],
            &mut s.tree,
        );
        assert!(made(&mut s, player, &held), "an item changed");
        assert!(!made(&mut s, player, &held));

        held[EquipSlot::RightHand.index()] = 0;
        assert!(made(&mut s, player, &held), "a slot changed");
        assert!(!made(&mut s, player, &held));

        assert!(made(&mut s, OTHER, &held), "another target");
        let closed = s.rows().expect("shown").len();
        assert!(!made(&mut s, OTHER, &held));

        let host = &s.ui.hud.target_info;
        let row = u32::try_from(host.advanced.expect("its row")).expect("a row");
        let id = host.window.as_ref().expect("shown").list;
        let press = Notify::Selected { id, index: row };
        assert!(s.ui.target_info_notify(press));
        assert!(made(&mut s, OTHER, &held), "Advanced opened");
        assert!(s.rows().expect("shown").len() > closed, "the raw values");
        assert!(!made(&mut s, OTHER, &held));
        assert!(s.ui.web.take_wiki_urls().is_empty(), "no wiki page");

        s.frame(OTHER, None);
        assert!(s.rows().is_none(), "hidden");
        assert_eq!(s.service.wires(), names, "its strings given back");
    }

    /// Each item stands in the slot the equipment messages set: leg armor
    /// sent for the left hand stays there, a later single-slot message
    /// changes that slot alone, a slot whose item has no detail says so, and
    /// a monster shows its two hands alone. Catches an item moved to the slot
    /// of its type, and the wire's slot order taken for Eden's.
    #[test]
    fn worn_items_are_read_from_the_slots_the_server_set() {
        use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage};
        use eden_session::session_world::SessionWorld;

        const AGENT: u32 = 37;
        const MONSTER: u32 = 40;
        const SWORD: u32 = 1090;
        const LEGS: u32 = 1091;
        const FEET: u32 = 1092;
        const HEAD: u32 = 1094;
        let low = |item, file_id, item_type, flags| ItemDetailLow {
            item,
            file_id,
            item_type,
            material: 9,
            field_22: 9,
            formula: 0,
            salvageable: 0,
            flags,
            value: 0,
        };
        let sword = ItemDetailHigh {
            field_28: 18114,
            field_2c: 1,
            name: vec![0x279d],
            codes: vec![0x2768_009e],
        };
        let mut tree = test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.pump_items(
            vec![
                ItemMessage::DetailAll(low(SWORD, 9454, 27, 0x2200_0000), sword),
                ItemMessage::DetailLow(low(LEGS, 425, 19, 0x2000_0006)),
                ItemMessage::DetailLow(low(FEET, 418, 16, 0x2000_0006)),
                ItemMessage::Profession {
                    item: FEET,
                    profession: 5,
                },
            ],
            &mut tree,
        );
        let world = SessionWorld::default();
        assert_eq!(world.equipment_ids(AGENT), None);
        world.equip(AGENT, &[SWORD, LEGS, 0, 0, 0, 0, 0, 0, 0]);
        world.equip_slot(AGENT, 3, FEET);
        world.equip_slot(AGENT, 6, HEAD);
        world.equip_monster(MONSTER, [SWORD, 0]);
        let mut rows = |agent| -> Vec<String> {
            let held = world.equipment_ids(agent).expect("its messages came");
            let lines = ui.worn_readout(&held).lines(&|_| Some("text".to_owned()));
            lines
                .iter()
                .filter(|l| l.contains(" | "))
                .skip(1)
                .map(|l| l.split(" | ").take(7).collect::<Vec<_>>().join(" | "))
                .collect()
        };
        assert_eq!(
            rows(AGENT),
            [
                "1090 | 0 right hand | text | common | 27 text | not sent (0xb) | 9454 (0x24EE)",
                "1091 | 1 left hand | an item sent without a name | common | 19 text | \
                 not sent (0xb) | 425 (0x1A9)",
                "0 | 2 chest | empty",
                "1092 | 3 feet | an item sent without a name | common | 16 text | text (5) | \
                 418 (0x1A2)",
                "0 | 4 legs | empty",
                "0 | 5 hands | empty",
                "1094 | 6 head | no item data sent",
                "0 | 7 costume | empty",
                "0 | 8 costume head | empty",
            ]
        );
        assert_eq!(
            rows(MONSTER),
            [
                "1090 | 0 right hand | text | common | 27 text | not sent (0xb) | 9454 (0x24EE)",
                "0 | 1 left hand | empty",
            ]
        );
    }
}
