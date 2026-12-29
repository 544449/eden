//! The Help window's host (`eden_ui::game::help_window`, the rules
//! `eden_client::help_guide`): opened by the Start menu, its key and
//! `/help`; its links from the quest log, the map, the player's skill bar,
//! the skills met and maps visited lately ([`KeptHelp`]) and the guild
//! table. A click or a search opens the browser; nothing is sent to the
//! server, and neither the search text nor a guild's name is ever logged.
//!
//! A skill is met as an effect on the player but a condition, in a use by the
//! target, and in a hit on the player.

use std::collections::BTreeSet;

use eden_client::agent_text::filter::Relation;
use eden_client::casting::SkillUsage;
use eden_client::help_guide::{self, FIXED_LINKS, GuildName, HelpLink, Location};
use eden_client::help_recent::Recent;
use eden_client::skill::SkillType;
use eden_client::skillbar::SkillId;
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::help_window::{
    HelpGroup, HelpNotify, HelpView, HelpWindow, LinkAt, TOGGLE_ACTION,
};
use eden_ui::game::text::LabelText;
use eden_ui::game::ui_art::RichText;
use eden_ui::game::widgets::tooltip::{TipPlacement, draw_label_tip_in};
use eden_ui::game::{DrawList, GameInput, Notify, Rect, Resources, Tree};

use super::WorldUi;
use super::hud::literal;

/// The shot page's name.
pub(crate) const SHOT_PAGE: &str = "help_window";
/// The shot page at its least width: a wrapped link under the pointer, its
/// tip, and two shut groups.
pub(crate) const SHOT_NARROW_PAGE: &str = "help_window_narrow";
/// The narrow page's width.
const SHOT_NARROW_W: f32 = eden_ui::game::help_window::MIN_SIZE[0];
/// The narrow page's hovered link: the longest of the fixed ones.
const SHOT_HOVERED: LinkAt = (None, 4);
/// The shot page's quest rows: client strings standing in for names.
const SHOT_QUESTS: [u32; 3] = [0x11213, 0x10de3, 0x10de5];
/// The shot page's skills.
const SHOT_SKILLS: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
/// The shot page's recent skills.
const SHOT_RECENT: [u32; 3] = [20, 21, 22];
/// The shot page's recent locations: the name, the type, the outpost side.
const SHOT_PLACES: [(u32, u32, bool); 2] = [(0x10de3, 13, true), (0x10de5, 2, false)];
/// The shot page's guild.
const SHOT_GUILD: &str = "Eden Shot Guild";
/// The shot page's professions.
const SHOT_PROFESSIONS: (u8, u8) = (1, 3);

/// The group "Quests": its id and header.
const QUESTS: (u8, u32) = (0, 0x10de7);
/// The group "Your Skills".
const YOUR_SKILLS: (u8, u32) = (4, 0x11212);
/// The group "Recently Encountered Skills".
const RECENT_SKILLS: (u8, u32) = (3, 0x11211);
/// The group "Recently Visited Locations".
const RECENT_LOCATIONS: (u8, u32) = (2, 0x11210);
/// The group "Guilds".
const GUILDS: (u8, u32) = (1, 0x1120f);

/// One row: its text and what it opens.
type Row = (StringKey, HelpLink);

/// What outlives the world: a map change keeps it, the login screen drops it.
#[derive(Debug, Default)]
pub struct KeptHelp {
    /// The groups shut by their headers.
    shut: BTreeSet<u8>,
    recent: Recent,
}

/// What the shot page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shot {
    /// Invented rows.
    Full,
    /// [`SHOT_NARROW_PAGE`].
    Narrow,
}

/// The window, while open, and what its rows open.
#[derive(Debug, Default)]
pub(crate) struct HelpHost {
    window: Option<HelpWindow>,
    kept: KeptHelp,
    /// The map last marked as visited.
    marked: Option<u32>,
    /// Each group's id and links, as the window last showed them.
    links: Vec<(u8, Vec<HelpLink>)>,
    /// The text language, for the fixed links' addresses.
    language: u32,
    /// The shot page.
    shot: Option<Shot>,
}

impl HelpHost {
    /// The player is on `map`, `place` in the list: marked once per arrival.
    fn mark(&mut self, map: u32, place: Location) {
        if self.marked != Some(map) {
            self.marked = Some(map);
            self.kept.recent.mark_location(place);
        }
    }

    /// What the row at `at` opens.
    fn link(&self, (group, i): LinkAt) -> Option<HelpLink> {
        match group {
            None => FIXED_LINKS.get(i).map(|&(_, page)| HelpLink::Page(page)),
            Some(id) => {
                let links = &self.links.iter().find(|g| g.0 == id)?.1;
                links.get(i).cloned()
            }
        }
    }

    /// A skill was met.
    pub(crate) fn met_skill(&mut self, skill: SkillId) {
        self.kept.recent.mark_skill(skill.0);
    }

    /// One of the cast feed's uses: met when the target's.
    pub(crate) fn met_usage(&mut self, usage: SkillUsage, target: Option<u32>) {
        let (SkillUsage::Warmup { agent, skill, .. }
        | SkillUsage::Executed { agent, skill }
        | SkillUsage::Used { agent, skill }
        | SkillUsage::Interrupted { agent, skill }) = usage;
        if Some(agent) == target {
            self.met_skill(skill);
        }
    }

    /// The open window's frames placed for its size.
    pub(super) fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = &self.window {
            w.layout(tree, res);
        }
    }

    /// Closes the window.
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        self.shot = None;
    }
}

impl WorldUi {
    /// What the next world takes over ([`Self::help_restore`]).
    pub fn help_keep(&mut self) -> KeptHelp {
        std::mem::take(&mut self.help.kept)
    }

    /// The last world's keep.
    pub fn help_restore(&mut self, kept: KeptHelp) {
        self.help.kept = kept;
    }

    /// The effects the player's monitor took since the last call: met, but
    /// the conditions.
    pub(super) fn help_effects(&mut self) {
        let rows = self.skill_host.table();
        for skill in self.effect_host.take_met() {
            let kind = rows.row(skill).map(|r| r.kind);
            if kind != Some(SkillType::CONDITION.0) {
                self.help.met_skill(skill);
            }
        }
    }

    /// The skills of the hits since the last call: met when the player, or
    /// an agent known as no enemy, took the hit. The same hits feed the
    /// damage monitor.
    pub(super) fn help_hits(&mut self) {
        let own = self.party_host.controlled();
        for hit in self.floats.take_hits() {
            let relation = self
                .agent_types
                .get(&hit.victim)
                .and_then(|t| t.ty.relation);
            let enemy = relation == Some(Relation::Enemy);
            if Some(hit.victim) == own || relation.is_some_and(|r| r != Relation::Enemy) {
                self.help.met_skill(SkillId(hit.skill));
            }
            if eden_client::damage_monitor::raises(hit.points, hit.heal, enemy) {
                self.hud.damage_hit(hit.points.saturating_neg(), hit.skill);
            }
        }
    }

    /// Opens the window; an open one stays (`/help`).
    pub(super) fn help_open(&mut self, tree: &mut Tree) {
        if self.help.window.is_some() {
            return;
        }
        let window = HelpWindow::open(tree);
        let key = self
            .binds
            .as_ref()
            .and_then(|binds| eden_feeds::skills_feed::hotkey_label(binds, TOGGLE_ACTION));
        window.set_hotkey(tree, key);
        let pinning = self
            .options
            .prefs()
            .flag(eden_client::options::flag::DIALOG_PINNING);
        eden_ui::game::widgets::window_frame::show_pin(tree, window.window, pinning);
        self.help.window = Some(window);
    }

    /// Opens or closes the window (the Start menu's item and the key).
    pub(super) fn help_toggle(&mut self, tree: &mut Tree) {
        if self.help.window.is_some() {
            self.help.close(tree);
        } else {
            self.help_open(tree);
        }
    }

    /// The shot page, or its narrow one: the window open over invented rows.
    pub(super) fn help_shot(&mut self, tree: &mut Tree, narrow: bool) {
        self.help_open(tree);
        self.help.kept = KeptHelp::default();
        self.help.shot = Some(if narrow { Shot::Narrow } else { Shot::Full });
        let window = self.help.window.as_ref().map(|w| w.window);
        if narrow
            && let Some(window) = window
            && let Some(r) = tree.rect(window)
        {
            self.help.kept.shut = [QUESTS.0, YOUR_SKILLS.0].into();
            tree.set_rect(window, Rect::new(r.x, r.y, SHOT_NARROW_W, r.h));
        }
    }

    /// The open window's rows and layout, each frame.
    pub(super) fn help_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if let Some((map, _)) = self.hud.quests.here()
            && let Some(place) = self.help_here()
        {
            self.help.mark(map, place);
        }
        if self.help.window.is_none() {
            return;
        }
        self.help.language = u32::from(service.language().0);
        let groups = [
            (QUESTS, true, self.help_quests(service)),
            (YOUR_SKILLS, false, self.help_skills()),
            (RECENT_SKILLS, false, self.help_recent_skills()),
            (RECENT_LOCATIONS, false, self.help_locations()),
            (GUILDS, true, self.help_guilds(service)),
        ];
        let mut view = HelpView {
            fixed: FIXED_LINKS.map(|(text, _)| StringKey::Id(text)).to_vec(),
            groups: Vec::new(),
        };
        self.help.links.clear();
        for ((id, header), sorted, rows) in groups {
            let (texts, links) = rows.into_iter().unzip();
            view.groups.push(HelpGroup {
                id,
                header: StringKey::Id(header),
                open: !self.help.kept.shut.contains(&id),
                sorted,
                links: texts,
            });
            self.help.links.push((id, links));
        }
        if let Some(w) = self.help.window.as_mut() {
            w.update(tree, res, view);
            // The narrow page's pointer, for its tip.
            if self.help.shot == Some(Shot::Narrow)
                && let Some(r) = w.link_rect(tree, SHOT_HOVERED)
            {
                let k = tree.scale().px_per_unit;
                let at = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
                let _ = tree.input(GameInput::PointerMoved(at));
            }
        }
    }

    /// "Quests": the log's quests, then the map while its mission has goals.
    fn help_quests(&mut self, service: &mut StringService) -> Vec<Row> {
        if self.help.shot.is_some() {
            return SHOT_QUESTS
                .map(|id| (StringKey::Id(id), HelpLink::Quest(id)))
                .to_vec();
        }
        let (quests, mission) = (&self.hud.quests, &mut self.hud.mission);
        let mut rows: Vec<Row> = quests
            .log()
            .quests()
            .iter()
            .filter_map(|q| Some((mission.key(&q.name, service)?, HelpLink::Quest(q.id))))
            .collect();
        if !mission.goals().all().is_empty() {
            rows.extend(self.help_here().and_then(location_row));
        }
        rows
    }

    /// The current map.
    fn help_here(&self) -> Option<Location> {
        let (kind, _) = self.party_host.mission_row()?;
        Location::at(self.hud.quests.here()?, kind, self.name_context.map?)
    }

    /// "Recently Encountered Skills": those not on the player's bar.
    fn help_recent_skills(&mut self) -> Vec<Row> {
        if self.help.shot.is_some() {
            return self.help_skill_rows(SHOT_RECENT);
        }
        let bar = self.party_host.controlled();
        let bar = bar.map_or_default(|me| self.skill_host.bar_skill_ids(me));
        let met: Vec<u32> = self.help.kept.recent.shown_skills(&bar).collect();
        self.help_skill_rows(met)
    }

    /// "Recently Visited Locations".
    fn help_locations(&self) -> Vec<Row> {
        if self.help.shot.is_some() {
            let place = |(name, kind, outpost)| Location {
                mission: 1,
                name,
                kind,
                outpost,
            };
            return SHOT_PLACES
                .into_iter()
                .filter_map(|p| location_row(place(p)))
                .collect();
        }
        let places = self.help.kept.recent.locations().iter();
        places.copied().filter_map(location_row).collect()
    }

    /// "Guilds": the alliance's, then those that sent an invitation.
    fn help_guilds(&mut self, service: &mut StringService) -> Vec<Row> {
        let names = if self.help.shot.is_some() {
            vec![SHOT_GUILD.encode_utf16().collect()]
        } else {
            self.hud.guild.known_names()
        };
        let mission = &mut self.hud.mission;
        names
            .into_iter()
            .filter_map(|name| {
                let key = mission.key(&literal(&name)?, service)?;
                let name = GuildName(String::from_utf16_lossy(&name));
                Some((key, HelpLink::Guild(name)))
            })
            .collect()
    }

    /// "Your Skills": all of the primary and the secondary profession's,
    /// then the bar's.
    fn help_skills(&mut self) -> Vec<Row> {
        let ((primary, secondary), bar) = if self.help.shot.is_some() {
            (SHOT_PROFESSIONS, SHOT_SKILLS.to_vec())
        } else {
            let Some(me) = self.party_host.controlled() else {
                return Vec::new();
            };
            let professions = self.party_host.professions_of(me);
            (
                professions.unwrap_or_default(),
                self.skill_host.bar_skill_ids(me),
            )
        };
        let mut rows: Vec<Row> = [primary, secondary]
            .into_iter()
            .filter_map(|p| Some((help_guide::all_skills_text(p)?, HelpLink::Profession(p))))
            .collect();
        rows.extend(self.help_skill_rows(bar.into_iter().filter(|&id| id != 0)));
        rows
    }

    /// The skills' rows.
    fn help_skill_rows(&mut self, ids: impl IntoIterator<Item = u32>) -> Vec<Row> {
        let table = self.skill_host.table();
        ids.into_iter()
            .filter_map(|id| {
                let name = table.row(SkillId(id))?.name;
                Some((StringKey::Id(name), HelpLink::Skill(id)))
            })
            .collect()
    }

    /// The window's clicks.
    pub(super) fn help_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(window) = self.help.window.as_ref() else {
            return false;
        };
        let Some(asked) = window.notify(n) else {
            return false;
        };
        match asked {
            HelpNotify::Closed => self.help.close(tree),
            HelpNotify::Search => {
                let page = help_guide::wiki_search(&window.search_text(tree));
                self.web.open_wiki(page);
            }
            HelpNotify::Toggle(id) => {
                if !self.help.kept.shut.remove(&id) {
                    self.help.kept.shut.insert(id);
                }
            }
            HelpNotify::Link(at) => {
                let link = self.help.link(at);
                let url = link.and_then(|l| Some((l.url(self.help.language)?, l)));
                match url {
                    Some((url, HelpLink::Page(_))) => self.web.open(url),
                    Some((url, _)) => self.web.open_wiki(url),
                    None => {}
                }
            }
        }
        true
    }

    /// The hovered link's tip: the host its page is on, no more.
    pub(super) fn help_paint_tip(&self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        let Some((at, owner)) = self.help.window.as_ref().and_then(|w| w.hovered_link(tree)) else {
            return;
        };
        let Some(url) = self
            .help
            .link(at)
            .and_then(|link| link.url(self.help.language))
        else {
            return;
        };
        let scale = tree.scale();
        let tip = LabelText::Authored(RichText::from_text(help_guide::host(&url)));
        draw_label_tip_in(
            out,
            res,
            scale,
            owner,
            &TipPlacement::default(),
            Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]),
            &[tip],
        );
    }
}

/// `place`'s row.
fn location_row(place: Location) -> Option<Row> {
    let text = help_guide::location_text(place)?;
    Some((text, HelpLink::Location(place)))
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_ui::game::test_support::{resources, tree};

    use super::*;

    /// The frame of child `code` under the window.
    fn part(tree: &Tree, window: &HelpWindow, code: u32) -> eden_ui::game::FrameId {
        let mut parts = tree.children(window.window).iter().copied();
        parts
            .find(|&id| tree.code(id) == Some(code))
            .expect("a part")
    }

    /// The interface lives through travel: each map joins the list, once.
    #[test]
    fn every_map_of_a_run_is_marked_as_visited() {
        use eden_client::agent_text::filter::MissionMap;
        let place = |id| Location::at((id, 1), 0, MissionMap::Outpost).expect("a place");
        let mut host = HelpHost::default();
        for id in [28, 28, 30, 30, 28] {
            host.mark(id, place(id));
        }
        assert_eq!(host.kept.recent.locations(), [place(28), place(30)]);
    }

    /// The key and the Start menu's item open the window and close it again;
    /// a search with no text opens the wiki's main page, from the button and
    /// from Enter alike; a fixed link goes to the client pages' opener and a
    /// skill's to the wiki's; a header's click shuts its group and the next
    /// opening keeps it shut. **Fails if** the key only opens, Enter differs
    /// from the button, or the two openers are swapped.
    #[test]
    fn the_help_window_opens_its_pages() {
        let mut tree = tree([1280, 800]);
        let mut res = resources();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        assert!(ui.key_action(&mut tree, TOGGLE_ACTION, false, false));
        assert!(ui.help.window.is_some());
        assert!(ui.key_action(&mut tree, TOGGLE_ACTION, true, false));
        assert!(ui.help.window.is_some(), "a held key toggles once");
        assert!(ui.key_action(&mut tree, TOGGLE_ACTION, false, false));
        assert!(ui.help.window.is_none());
        let item = eden_client::start_menu::Item::new(6).expect("Help");
        ui.run_start_menu_item(&mut tree, &mut res, item);
        ui.help_open(&mut tree);
        assert!(ui.help.window.is_some(), "/help keeps it open");

        ui.help.shot = Some(Shot::Full);
        ui.help_frame(&mut tree, &mut res, &mut service);
        for code in [0, 1] {
            let id = part(&tree, ui.help.window.as_ref().expect("open"), code);
            assert!(ui.help_notify(&mut tree, Notify::Activated(id)));
            let main = "https://wiki.guildwars.com/wiki/Main_Page".to_owned();
            assert_eq!(ui.web.take_wiki_urls(), [main]);
        }
        // The two headings, the five fixed links, "Quests", its links.
        let topics = part(&tree, ui.help.window.as_ref().expect("open"), 3);
        let rows = tree.children(topics).to_vec();
        assert!(ui.help_notify(&mut tree, Notify::Activated(rows[2])));
        assert_eq!(ui.web.take_urls(), ["http://www.guildwars.com/en"]);
        assert_eq!(ui.web.take_wiki_urls(), Vec::<String>::new());
        assert!(ui.help_notify(&mut tree, Notify::Activated(rows[8])));
        let quest = eden_client::quest_path::qol::wiki_url(SHOT_QUESTS[0]);
        assert_eq!(ui.web.take_wiki_urls(), [quest]);
        assert_eq!(ui.web.take_urls(), Vec::<String>::new());
        assert_eq!(
            ui.help.link((Some(YOUR_SKILLS.0), 0)),
            Some(HelpLink::Profession(SHOT_PROFESSIONS.0)),
            "the primary profession first"
        );

        assert!(ui.help_notify(&mut tree, Notify::Activated(rows[7])));
        ui.help_toggle(&mut tree);
        ui.help_open(&mut tree);
        ui.help.shot = Some(Shot::Full);
        ui.help_frame(&mut tree, &mut res, &mut service);
        let topics = part(&tree, ui.help.window.as_ref().expect("open"), 3);
        let rows = tree.children(topics).to_vec();
        assert!(tree.visible(rows[7]), "the header stays");
        assert!(!tree.visible(rows[8]), "its links are still hidden");
    }

    /// The skills met: an effect on the player but not a condition, a hit on
    /// the player, a use by the target; not another agent's effect, the
    /// player's hit on a foe or a bystander's use. The next world keeps them
    /// and the shut groups; what the bar holds is left out. **Fails if** a
    /// mark is lost or too many are made, or the keep drops a part.
    #[test]
    fn the_recent_skills_and_the_shut_groups_reach_the_next_world() {
        use eden_client::floaters::notify::{DAMAGE, LATCH_SKILL};
        use eden_client::skill::{SkillData, SkillRecord};
        use eden_link::game::{BuffAgentId, BuffMessage, ItemMessage, PartyEvent};
        const OWN: u32 = 5;
        const FOE: u32 = 9;
        const CONDITION: u32 = 12;
        let table = || {
            let record = |id| SkillRecord {
                id: SkillId(id),
                name_id: 1000 + id,
                skill_type: if id == CONDITION {
                    SkillType::CONDITION
                } else {
                    SkillType::SPELL
                },
                ..SkillRecord::default()
            };
            let records = (0..30).map(record).collect();
            SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new())
        };
        let mut tree = tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.skill_host.set_data(table());
        let own = eden_feeds::party_feed::PartyFeedItem::Event(PartyEvent::Controlled(OWN));
        ui.pump_party(vec![own], None, &mut tree);
        let effect = |agent, skill| BuffMessage::TargetAddTimed {
            agent: BuffAgentId(agent),
            skill,
            level: 0,
            buff_id: u32::from(skill),
            duration: 9.0,
        };
        ui.pump_buffs(
            &[effect(OWN, 11), effect(OWN, 12), effect(FOE, 13)],
            &mut tree,
        );
        let hit = |victim, src, skill| {
            let notify = |id, value, float| ItemMessage::AgentNotify {
                id,
                agent: victim,
                src,
                value,
                float,
            };
            [
                notify(LATCH_SKILL, skill, false),
                notify(DAMAGE[0], (-0.25f32).to_bits(), true),
            ]
        };
        let hits = [hit(OWN, FOE, 14), hit(FOE, OWN, 15)].concat();
        ui.pump_items(hits, &mut tree);
        for (agent, skill) in [(FOE, 16), (FOE + 1, 17)] {
            let skill = SkillId(skill);
            let used = SkillUsage::Used { agent, skill };
            ui.help.met_usage(used, Some(FOE));
        }
        let links = |ui: &mut WorldUi| -> Vec<HelpLink> {
            let rows = ui.help_recent_skills();
            rows.into_iter().map(|(_, link)| link).collect()
        };
        let met = [16, 14, 11].map(HelpLink::Skill);
        assert_eq!(links(&mut ui), met);

        ui.help.kept.shut.insert(QUESTS.0);
        let kept = ui.help_keep();
        let mut next = WorldUi::default();
        next.skill_host.set_data(table());
        next.help_restore(kept);
        assert_eq!(links(&mut next), met);
        assert!(next.help.kept.shut.contains(&QUESTS.0));
    }
}
