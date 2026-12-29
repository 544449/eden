//! The Hero Builds team editor on the world UI
//! (`eden_ui::game::hero_team_editor`, model `eden_client::qol::builds::edit`).
//!
//! - **Open**: a Hero Builds team row's name (GWToolbox's `edit_open` toggle,
//!   `HeroBuildsWindow.cpp` `draw_teambuild_row`); the same name again, or
//!   the editor's Close, closes it.
//! - **Edits**: the edited row's boxes' text goes into the team each frame;
//!   the buttons are the model's (`edit::add_player_slot`, `edit::move_build`
//!   …); the hero list is `SortedHeroIDs` (`EdenHeroBuildsSortProfession`).
//! - A row's Send and Load are the Hero Builds
//!   panel's (`qol_send_one`, `qol_load_one`); its Load icon shows while the
//!   build loads on its target (`builds::can_load`).
//! - The build menu's View opens the
//!   templates Code dialog on the build (`SkillsFeed::view_template`), its
//!   Copy puts `GetChatBuildCode` on the OS clipboard; the player's edited
//!   row toggles the build's pcons (the Pcons window's order;
//!   each pcon's item image, `Pcon::model_file_id`).
//! - "Send Teambuild code in chat" sends the team's
//!   name and `[TB;code]` through the team queue, "Copy Teambuild code"
//!   puts `[TB;code]` on the OS clipboard (`builds::team_code`).
//! - A row's Load on a player build of
//!   another profession is GWToolbox's reroll (`TeamBuild.cpp` d67747b9b
//!   983-1012): the roster's first card of the build's primary
//!   (`reroll::character_for`), rerolled to with the build loaded after
//!   (`WorldUi::reroll_and_load`, `hero_reroll_load`).
//! - **Save**: after each button and on Close, Eden's own `herobuilds.json`
//!   (`save::hero_builds_json`, the file's groups kept); not over a file that
//!   does not read.
//!
//! Eden-original glue; the rules are the modules named above.

use std::collections::BTreeMap;

use eden_client::eden_text::{EdenText, resolve_words, template};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::builds::{self, NO_HERO, TeamBuild, edit, team_code};
use eden_client::skill::SkillData;
use eden_client::timers::objectives::month_name;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::hero_team_editor::{
    EditorAction, EditorView, HeroTeamEditor, RerollTo, SlotView,
};
use eden_ui::game::pcons::{PconCell, model_icon};
use eden_ui::game::{Notify, Tree};

use super::{HERO_BUILDS_FILE, read, store};

/// The open editor: its team (index in the Hero Builds panel), the hero
/// list's order (`HeroID`s), and its notifies waiting for the frame.
#[derive(Debug, Default)]
pub(in crate::world_ui) struct EditorHost {
    open: Option<(usize, HeroTeamEditor)>,
    order: Vec<u32>,
    pending: Vec<Notify>,
    /// The list by profession
    /// (`EdenHeroBuildsSortProfession` when the editor opened).
    by_profession: bool,
    /// The list was sorted with every hero's name.
    named: bool,
    /// The mercenaries' primaries when the editor opened
    /// ([`hero_profession`]).
    mercs: BTreeMap<u32, u8>,
}

impl EditorHost {
    /// A notify on the editor, kept for the frame.
    pub(super) fn on_notify(&mut self, n: Notify) -> bool {
        if self.open.as_ref().is_some_and(|(_, e)| e.owns(n)) {
            self.pending.push(n);
            return true;
        }
        false
    }

    /// The open editor's text buttons and menu, measured; the
    /// hero list sorted by name once the names land ([`Self::sort_named`]).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if self.open.is_some() && !self.named {
            self.sort_named(res);
        }
        if let Some((_, e)) = self.open.as_mut() {
            e.measure(tree, res);
        }
    }
}

impl EditorHost {
    /// `SortedHeroIDs` (`TeamBuild.cpp`
    /// 281-309) sorts by the decoded names and sorts again until every name
    /// decoded: once every hero's client name landed, the list by name, or
    /// by profession then name; the next frame's view takes the order. A
    /// failed name sorts as empty; without the exe's name table, the id
    /// order stays.
    fn sort_named(&mut self, res: &mut eden_ui::game::Resources) {
        use eden_ui::game::strings::{StringState, plain_text};
        let Some(ids) = crate::world_ui::completion::hero_names() else {
            self.named = true;
            return;
        };
        let mut names = BTreeMap::new();
        for &h in &builds::heroes::HEROES {
            let Some(&id) = ids.get(usize::try_from(h).unwrap_or(usize::MAX)) else {
                continue;
            };
            match res.strings().get(StringKey::Id(id)) {
                StringState::Ready(t) => {
                    names.insert(h, plain_text(&t));
                }
                StringState::Pending => return,
                StringState::Failed(_) => {}
            }
        }
        self.order = hero_order(self.by_profession, &names, &self.mercs);
        self.named = true;
    }
}

/// The hero list's order: [`builds::heroes::sorted_heroes`] over
/// `names` and [`hero_profession`].
fn hero_order(
    by_profession: bool,
    names: &BTreeMap<u32, String>,
    mercs: &BTreeMap<u32, u8>,
) -> Vec<u32> {
    builds::heroes::sorted_heroes(
        by_profession,
        |h| names.get(&h).cloned(),
        |h| hero_profession(h, mercs),
    )
}

/// Hero `h`'s profession: GWCA's `HeroProfs`, else (a mercenary) its
/// primary in `mercs` (`Resources::GetHeroProfession` 1227-1238: the
/// mercenary's `HeroInfo::primary`), else 0, none.
fn hero_profession(h: u32, mercs: &BTreeMap<u32, u8>) -> u8 {
    match builds::heroes::DEFAULT_PROFESSIONS
        .get(usize::try_from(h).unwrap_or(usize::MAX))
        .copied()
        .unwrap_or(0)
    {
        0 => mercs.get(&h).copied().unwrap_or(0),
        p => p,
    }
}

/// A code's bar as the skills popup's icons (`SkillsHost::code_icons`).
type Icons<'a> = &'a dyn Fn(&str) -> [Option<(Option<u32>, bool)>; 8];

/// `Build::Decode`'s primary profession, when the code decodes.
fn decoded_primary(data: Option<&SkillData>, code: &str) -> Option<u32> {
    let units: Vec<u16> = code.encode_utf16().collect();
    data.and_then(|d| eden_client::template::decode_skill(&units, d).ok())
        .map(|s| s.primary)
}

/// Each of `team`'s builds' [`decoded_primary`]: the panel's entry for it.
fn decode_team(data: Option<&SkillData>, team: &TeamBuild) -> Vec<Option<u32>> {
    team.builds
        .iter()
        .map(|b| decoded_primary(data, &b.code))
        .collect()
}

/// Whether a build's Load shows.
type Loadable<'a> = &'a dyn Fn(&builds::Build) -> bool;

/// A pcons row cell, its icon GWToolbox's (`Pcon::
/// GetTexture`): the image of the pcon's item model file from the archive.
fn pcon_cell(pcon: eden_client::pcons::Pcon) -> PconCell {
    PconCell {
        pcon: pcon.into(),
        enabled: false,
        count: None,
        icon: Some(model_icon(pcon)),
        threshold: 0,
        storage: None,
    }
}

/// The team as the editor shows it (`order`: the hero list's `HeroID`s;
/// `icons`: a code's bar; `loadable`: its Load shows; `pcons`: the Pcons
/// window's cells, the player's row's pcons row).
fn view(
    team: &TeamBuild,
    order: &[u32],
    names: Option<&[u32]>,
    icons: Icons<'_>,
    loadable: Loadable<'_>,
    pcons: &[PconCell],
) -> EditorView {
    let player = edit::player_slot(team);
    let heroes = order
        .iter()
        .map(|&h| {
            names
                .and_then(|n| n.get(usize::try_from(h).unwrap_or(usize::MAX)))
                .map_or(StringKey::Plain(0), |&id| StringKey::Id(id))
        })
        .collect();
    let slots = team
        .builds
        .iter()
        .enumerate()
        .map(|(i, b)| SlotView {
            name: b.name.clone(),
            code: b.code.clone(),
            hero: (Some(i) != player).then(|| {
                order
                    .iter()
                    .position(|&h| h == b.hero)
                    .map_or(0, |p| p.saturating_add(1))
            }),
            panel: b.show_panel,
            behavior: b.behavior,
            disabled: b.disabled_skills,
            skills: icons(&b.code),
            load: loadable(b),
            reroll: None,
            pcons: if Some(i) == player {
                pcons
                    .iter()
                    .map(|c| PconCell {
                        enabled: b.pcons.iter().any(|k| k == c.pcon.key()),
                        ..c.clone()
                    })
                    .collect()
            } else {
                Vec::new()
            },
        })
        .collect();
    EditorView {
        team: team.name.clone(),
        group: team.group.clone(),
        mode: team.mode,
        heroes,
        // Set by the host (the mercenaries' names).
        hero_texts: Vec::new(),
        professions: order
            .iter()
            .map(|&h| hero_profession(h, &BTreeMap::new()))
            .collect(),
        slots,
        add_player: player.is_none() && team.builds.len() < edit::MAX_SLOTS,
        add_hero: team.builds.len() < edit::MAX_SLOTS,
        // Set by the host (the skill table).
        code_too_long: false,
    }
}

/// Applies one button to `team`; `true` when the editor closes. (Send and
/// Load are the host's: no change.)
fn apply(team: &mut TeamBuild, order: &[u32], action: EditorAction) -> bool {
    match action {
        EditorAction::Hero(i, chosen) => {
            if let Some(b) = team.builds.get_mut(i) {
                b.hero = chosen
                    .checked_sub(1)
                    .and_then(|k| order.get(k).copied())
                    .unwrap_or(NO_HERO);
            }
        }
        EditorAction::Panel(i) => {
            if let Some(b) = team.builds.get_mut(i) {
                edit::toggle_panel(b);
            }
        }
        EditorAction::Behavior(i) => {
            if let Some(b) = team.builds.get_mut(i) {
                edit::cycle_behavior(b);
            }
        }
        EditorAction::Delete(i) => edit::delete_build(team, i),
        EditorAction::MoveUp(i) => {
            let _ = edit::move_build(team, i, true);
        }
        EditorAction::MoveDown(i) => {
            let _ = edit::move_build(team, i, false);
        }
        // The Mode list.
        EditorAction::Mode(m) => team.mode = m,
        // `build.pcons.emplace` / `erase`.
        EditorAction::Pcon(i, pcon) => {
            if let Some(b) = team.builds.get_mut(i) {
                let key = pcon.key();
                if let Some(k) = b.pcons.iter().position(|p| p == key) {
                    b.pcons.remove(k);
                } else {
                    b.pcons.push(key.to_owned());
                }
            }
        }
        EditorAction::Send(_)
        | EditorAction::Load(_)
        | EditorAction::View(_)
        | EditorAction::Copy(_)
        | EditorAction::TeamUp
        | EditorAction::TeamDown
        | EditorAction::Duplicate
        | EditorAction::DeleteTeam
        | EditorAction::SendAll
        | EditorAction::SendCode
        | EditorAction::CopyCode => {}
        // The skills popup's press.
        EditorAction::Skill(i, k) => {
            if let (Some(b), Ok(k)) = (team.builds.get_mut(i), u8::try_from(k)) {
                edit::toggle_skill(b, k);
            }
        }
        EditorAction::AddPlayer => {
            let _ = edit::add_player_slot(team);
        }
        EditorAction::AddHero => {
            let _ = edit::add_hero_slot(team);
        }
        EditorAction::Close => return true,
    }
    false
}

/// Where the editor goes after a team-level
/// action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TeamMove {
    /// It stays open on the team, now at this index.
    Stay(usize),
    /// It closes and opens on this team (Duplicate: `edit_open` moves to
    /// the copy).
    Reopen(usize),
    /// It closes (the team was deleted).
    Close,
}

/// Up / Down (`SwapWithNeighbour` on the team
/// list), Duplicate (the copy appended, with the next `ui_id`) and Delete on the
/// team at `at`; `decoded` follows `teams`. `None`: not a team move.
fn team_action(
    teams: &mut Vec<TeamBuild>,
    decoded: &mut Vec<Vec<Option<u32>>>,
    at: usize,
    action: EditorAction,
) -> Option<TeamMove> {
    match action {
        EditorAction::TeamUp | EditorAction::TeamDown => {
            let up = action == EditorAction::TeamUp;
            if !edit::swap_neighbour(teams, at, up) {
                return Some(TeamMove::Stay(at));
            }
            let _ = edit::swap_neighbour(decoded, at, up);
            let to = if up {
                at.checked_sub(1)
            } else {
                at.checked_add(1)
            };
            Some(TeamMove::Stay(to.unwrap_or(at)))
        }
        EditorAction::Duplicate => {
            let copy = edit::duplicate(teams.get(at)?, next_ui_id(teams));
            decoded.push(decoded.get(at).cloned().unwrap_or_default());
            teams.push(copy);
            Some(TeamMove::Reopen(teams.len().saturating_sub(1)))
        }
        EditorAction::DeleteTeam => {
            if at < teams.len() {
                teams.remove(at);
            }
            if at < decoded.len() {
                decoded.remove(at);
            }
            Some(TeamMove::Close)
        }
        _ => None,
    }
}

/// `HeroBuildsWindow::SaveToFile` into Eden's own `herobuilds.json`, the
/// file's groups kept.
fn save(teams: &[TeamBuild]) {
    let Some(path) = store(HERO_BUILDS_FILE) else {
        return;
    };
    let groups = match read(Some(&path)) {
        None if path.exists() => return,
        None => Vec::new(),
        Some(text) => match builds::save::parse_groups(&text) {
            Ok(groups) => groups,
            Err(error) => {
                eden_base::report(&format_args!("{HERO_BUILDS_FILE}: not saved ({error})"));
                return;
            }
        },
    };
    let text = builds::save::hero_builds_json(teams, &groups);
    // Through a synced temp file renamed over it: an interrupted write
    // leaves the old teams, not a truncated file.
    if let Err(error) = eden_client::setup::settings::write_atomic(&path, text.as_bytes()) {
        eden_base::report(&format_args!("{HERO_BUILDS_FILE}: not saved ({error})"));
    }
}

/// `GetFormattedDateTime`'s `"%b %d, %Y %I:%M %p"` for `secs` since 1970
/// (UTC; GWToolbox's is local time) in `language`'s order, outside English with
/// a 24-hour clock; `months` as [`month_name`] takes them.
#[allow(
    clippy::integer_division,
    reason = "a day, an hour and a minute of seconds: whole-number splits of a u64"
)]
fn date_time(secs: u64, months: &[String], language: Language) -> String {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = eden_base::log_file::civil_from_days(days);
    let (hour, minute) = (rest / 3_600, rest % 3_600 / 60);
    let time = if language == Language::ENGLISH {
        let half = if hour < 12 { "AM" } else { "PM" };
        let hour12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{hour12:02}:{minute:02} {half}")
    } else {
        format!("{hour:02}:{minute:02}")
    };
    let month = month_name(months, u32::try_from(month).unwrap_or(1));
    template(EdenText::HeroBuildsDate, language)
        .replace("%num1%", &format!("{day:02}"))
        .replace("%num2%", &year.to_string())
        .replace("%str1%", month)
        .replace("%str2%", &time)
}

/// The next `ui_id`: one past the teams' largest.
fn next_ui_id(teams: &[TeamBuild]) -> String {
    let last = teams
        .iter()
        .filter_map(|t| t.ui_id.parse::<u32>().ok())
        .max();
    last.map_or(1, |l| l.saturating_add(1)).to_string()
}

impl super::super::super::WorldUi {
    /// The roster card a player build's Load rerolls
    /// to (`TeamBuild.cpp` d67747b9b 991-1001): the build's primary is not
    /// the player's (or the player's is not known), and
    /// `FindAvailableCharForProfession` finds a card of it
    /// (`reroll::character_for`); `None` for a hero build or a code that
    /// does not decode.
    pub(in crate::world_ui) fn hero_reroll_slot(
        &self,
        build: &builds::Build,
        decoded: Option<u32>,
    ) -> Option<usize> {
        use eden_client::qol::reroll;
        if !build.is_player() {
            return None;
        }
        let profession = u8::try_from(decoded?).ok()?;
        let mine = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a))
            .map_or(0, |(p, _)| p);
        if mine != 0 && mine == profession {
            return None;
        }
        let choice = &self.hud.reroll.choice.1;
        let played = self.hud.reroll.roster.as_ref()?;
        let characters = played.roster.characters();
        let cards: Vec<reroll::Card<'_>> = characters
            .iter()
            .map(|c| reroll::Card {
                primary: c.primary_profession,
                name: &c.name,
            })
            .collect();
        // `FindAvailableCharForProfession`: the preferred one first.
        choice.preferred(&cards, profession).or_else(|| {
            reroll::character_for(characters.iter().map(|c| c.primary_profession), profession)
        })
    }

    /// `Build::Update`'s pending reroll load, each
    /// frame: dropped 10 s after the press, or after the last
    /// map load, which it waits out (the loading screen up, or no own agent
    /// yet: the quests' rule); once the reroll's follow-ups are over, loaded
    /// as the row's Load (`qol_load_one`) as soon as the build loads on the
    /// player (assumed: GWToolbox's `Load` queues it and its queue waits for
    /// the character).
    pub(in crate::world_ui) fn hero_reroll_load(&mut self) {
        use eden_client::qol::reroll::LoadDue;
        let loading = self.loading.phase().is_some() || self.own_hud_agent().is_none();
        let rerolling = self.hud.reroll.rerolling();
        let Some(load) = self.hud.reroll.load.as_mut() else {
            return;
        };
        match load.due(rerolling, loading, std::time::Instant::now()) {
            LoadDue::Wait => {}
            LoadDue::Drop => {
                tracing::info!("hero builds: the reroll's build load dropped (10 s)");
                self.hud.reroll.load = None;
            }
            LoadDue::Load => {
                let build = load.build.clone();
                let data = self.skill_host.data();
                let decoded = decoded_primary(data.as_ref(), &build.code);
                if self.qol_build_target(&build, decoded).is_some() {
                    self.hud.reroll.load = None;
                    self.qol_load_one(&build, decoded);
                }
            }
        }
    }

    /// "Add Teambuild" (`HeroBuildsWindow.cpp` 518,
    /// `FromCurrentTeam` 184-213): a team from the party's first eight
    /// members (each bar's code, a player's slot without a hero), saved,
    /// its editor open. **Not read**: a hero's flag behaviour (Guard) and the
    /// bar's disabled skills (none).
    pub(super) fn hero_add_team(&mut self, tree: &mut Tree) {
        let members = self.party_host.party_members();
        let party: Vec<edit::PartySlot> = members
            .iter()
            .take(edit::MAX_SLOTS)
            .map(|&agent| edit::PartySlot {
                code: self.skills.template_code(agent),
                hero: self.party_host.client_hero(agent).unwrap_or(NO_HERO),
                behavior: builds::DEFAULT_BEHAVIOR,
                disabled_skills: 0,
            })
            .collect();
        let player = self
            .account_inv
            .character()
            .map_or_else(String::new, String::from_utf16_lossy);
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let language = self.chat_language();
        let made = date_time(secs, self.hud.timers.month_names(language), language);
        let words = [player.as_str(), made.as_str()];
        let name = resolve_words(EdenText::HeroBuildsTeamName, [], words, language);
        let data = self.skill_host.data();
        let p = &mut self.hud.builds.heroes;
        let team = edit::from_party(name, next_ui_id(&p.teams), &party);
        p.decoded.push(decode_team(data.as_ref(), &team));
        p.teams.push(team);
        save(&p.teams);
        let index = p.teams.len().saturating_sub(1);
        if self
            .hud
            .builds
            .editor
            .open
            .as_ref()
            .is_some_and(|(t, _)| *t == index)
        {
            return;
        }
        self.hero_editor_toggle(tree, index);
    }

    /// A Hero Builds team name's press: the editor for that team, or closed
    /// when it shows that team.
    pub(super) fn hero_editor_toggle(&mut self, tree: &mut Tree, team: usize) {
        let host = &mut self.hud.builds.editor;
        if let Some((shown, e)) = host.open.take() {
            e.close(tree);
            if shown == team {
                return;
            }
        }
        let by_profession = self
            .options
            .pref(PrefId::Eden(EdenPref::HeroBuildsSortProfession))
            != 0;
        // Sorted again by name once the names land (`measure`).
        let mercs = self.merc_professions();
        let order = hero_order(by_profession, &BTreeMap::new(), &mercs);
        let Some(t) = self.hud.builds.heroes.teams.get(team) else {
            return;
        };
        let t = t.clone();
        let v = self.hero_editor_view(&t, &order);
        let host = &mut self.hud.builds.editor;
        host.open = Some((team, HeroTeamEditor::open(tree, &v)));
        host.order = order;
        host.by_profession = by_profession;
        host.named = false;
        host.mercs = mercs;
    }

    /// The mercenaries' primaries as the server sent them: `116
    /// HeroDataAddMercenary`'s row (GWCA's `HeroInfo::primary`,
    /// `PartyHost::hero_primary`); a mercenary not sent is left out (none).
    /// GWToolbox reads them only in a loaded outpost (its `WorldContext` read);
    /// Eden keeps the last rows it was sent.
    fn merc_professions(&self) -> BTreeMap<u32, u8> {
        builds::heroes::HEROES
            .iter()
            .filter(|&&h| hero_profession(h, &BTreeMap::new()) == 0)
            .filter_map(|&h| Some((h, self.party_host.hero_primary(h)?)))
            .filter(|&(_, p)| p != 0)
            .collect()
    }

    /// The editor closed with its window (its text saved).
    pub(in crate::world_ui) fn hero_editor_close(&mut self, tree: &mut Tree) {
        self.hero_editor_frame(tree);
        let host = &mut self.hud.builds;
        if let Some((_, e)) = host.editor.open.take() {
            save(&host.heroes.teams);
            e.close(tree);
        }
    }

    /// The editor's view of `team`: each code's icons and its Load.
    fn hero_editor_view(&mut self, team: &TeamBuild, order: &[u32]) -> EditorView {
        let pcons = self.hero_editor_pcons();
        let data = self.skill_host.data();
        let skills = &self.skills;
        let loadable = |b: &builds::Build| {
            let decoded = decoded_primary(data.as_ref(), &b.code);
            b.is_loadable() && self.qol_build_target(b, decoded).is_some()
        };
        let names = crate::world_ui::completion::hero_names();
        let mut v = view(
            team,
            order,
            names,
            &|c| skills.code_icons(c),
            &loadable,
            &pcons,
        );
        // The mercenaries' profession icons.
        let mercs = self.merc_professions();
        v.professions = order.iter().map(|&h| hero_profession(h, &mercs)).collect();
        // A mercenary's own name in the list (`GetMercDisplayName`: the
        // hero data's name, else the client's).
        v.hero_texts = order
            .iter()
            .map(|&h| self.party_host.merc_name(h).map(str::to_owned))
            .collect();
        // `ChatCodeTooLong`.
        v.code_too_long = data
            .as_ref()
            .and_then(|d| team_code::team_code(team, d, false))
            .is_some_and(|c| team_code::too_long(&c));
        // The card a Load that cannot load rerolls to.
        let roster = self.hud.reroll.roster.as_ref().map(|p| &p.roster);
        for (s, b) in v.slots.iter_mut().zip(&team.builds) {
            let decoded = decoded_primary(data.as_ref(), &b.code);
            s.reroll = roster
                .zip(self.hero_reroll_slot(b, decoded))
                .map(|(r, slot)| RerollTo {
                    roster: std::sync::Arc::clone(r),
                    slot,
                });
        }
        v
    }

    /// The pcons row's cells in the Pcons window's order, none enabled.
    fn hero_editor_pcons(&mut self) -> Vec<PconCell> {
        self.qol_pcon_order().into_iter().map(pcon_cell).collect()
    }

    /// Each frame: the edited row's text into the team, the waiting
    /// buttons, the save, the editor following the team.
    #[allow(
        clippy::too_many_lines,
        reason = "one frame's pass over the editor's actions"
    )]
    pub(super) fn hero_editor_frame(&mut self, tree: &mut Tree) {
        let pending = std::mem::take(&mut self.hud.builds.editor.pending);
        let host = &mut self.hud.builds;
        let Some((team_at, editor)) = host.editor.open.as_mut() else {
            return;
        };
        let team_at = *team_at;
        let Some(team) = host.heroes.teams.get_mut(team_at) else {
            return;
        };
        // A changed code or build list re-decodes the team's primaries, which
        // its Load and the profession filter read.
        let mut redecode = false;
        if let Some((i, name, code)) = editor.edited(tree)
            && let Some(b) = team.builds.get_mut(i)
        {
            redecode |= b.code != code;
            b.name = name;
            b.code = code;
        }
        // The name and group boxes.
        if let Some((name, group)) = editor.team_texts(tree) {
            team.name = name;
            team.group = group;
        }
        let mut changed = false;
        let mut close = false;
        let mut sends = Vec::new();
        let mut loads = Vec::new();
        let mut views = Vec::new();
        let mut copies: Vec<builds::Build> = Vec::new();
        let mut team_actions = Vec::new();
        let mut send_all = false;
        let mut team_codes = Vec::new();
        for n in pending {
            match editor.action(tree, n) {
                Some(EditorAction::Send(i)) => sends.extend(team.builds.get(i).cloned()),
                Some(EditorAction::Load(i)) => loads.extend(team.builds.get(i).cloned()),
                Some(EditorAction::View(i)) => views.extend(team.builds.get(i).cloned()),
                Some(EditorAction::Copy(i)) => copies.extend(team.builds.get(i).cloned()),
                Some(EditorAction::SendAll) => send_all = true,
                Some(a @ (EditorAction::SendCode | EditorAction::CopyCode)) => {
                    team_codes.push((a, team.clone()));
                }
                Some(
                    a @ (EditorAction::TeamUp
                    | EditorAction::TeamDown
                    | EditorAction::Duplicate
                    | EditorAction::DeleteTeam),
                ) => team_actions.push(a),
                Some(action) => {
                    changed = true;
                    redecode = true;
                    close |= apply(team, &host.editor.order, action);
                }
                None => {}
            }
        }
        let all_lines = send_all.then(|| edit::send_all_lines(team));
        let mut at = team_at;
        let mut reopen = None;
        for a in team_actions {
            changed = true;
            match team_action(&mut host.heroes.teams, &mut host.heroes.decoded, at, a) {
                Some(TeamMove::Stay(i)) => at = i,
                Some(TeamMove::Reopen(i)) => {
                    reopen = Some(i);
                    break;
                }
                Some(TeamMove::Close) => {
                    close = true;
                    break;
                }
                None => {}
            }
        }
        // The edited team, where the moves left it, and a copy made of it.
        if redecode {
            let data = self.skill_host.data();
            for i in [Some(at), reopen].into_iter().flatten() {
                if let (Some(t), Some(d)) =
                    (host.heroes.teams.get(i), host.heroes.decoded.get_mut(i))
                {
                    *d = decode_team(data.as_ref(), t);
                }
            }
        }
        if let Some((t, _)) = host.editor.open.as_mut() {
            *t = at;
        }
        if changed {
            save(&host.heroes.teams);
        }
        if (close || reopen.is_some())
            && let Some((_, e)) = host.editor.open.take()
        {
            e.close(tree);
        }
        if let Some(i) = reopen {
            self.hero_editor_toggle(tree, i);
        }
        // "Send all builds in chat": each line through the team queue
        // (`Build::EnqueueSend`).
        for line in all_lines.unwrap_or_default() {
            self.team_send(line);
        }
        // `TeamBuild::Send(false)` (the name, then
        // `[TB;code]`, through the team queue) and `TeamBuild::Copy`.
        // Assumed: the Western table always (`GetEncodedMagic` reads the server
        // region, not at hand here).
        let data = self.skill_host.data();
        for (action, t) in team_codes {
            let Some(code) = data
                .as_ref()
                .and_then(|d| team_code::team_code(&t, d, false))
            else {
                continue;
            };
            let line = team_code::team_line(&code);
            if action == EditorAction::CopyCode {
                eden_platform::Clipboard::write(&mut eden_platform::SystemClipboard::new(), line);
                continue;
            }
            if !t.name.is_empty() {
                self.team_send(t.name.clone());
            }
            self.team_send(line);
        }
        for b in &sends {
            self.qol_send_one(tree, b);
        }
        let data = self.skill_host.data();
        for b in &loads {
            let decoded = decoded_primary(data.as_ref(), &b.code);
            if self.qol_build_target(b, decoded).is_some() {
                self.qol_load_one(b, decoded);
            } else if let Some(slot) = self.hero_reroll_slot(b, decoded) {
                // `Build::RerollAndLoad`.
                self.reroll_and_load(slot, b.clone());
            }
        }
        // `Build::View` (the client's template
        // window on the code and name) and `Build::Copy`.
        for b in &views {
            self.skills.view_template(tree, &b.code, &b.name);
        }
        for b in &copies {
            let text = b.chat_code(&b.name);
            if !text.is_empty() {
                eden_platform::Clipboard::write(&mut eden_platform::SystemClipboard::new(), text);
            }
        }
        let host = &self.hud.builds;
        let Some(team) = host
            .editor
            .open
            .as_ref()
            .and_then(|(t, _)| host.heroes.teams.get(*t))
            .cloned()
        else {
            return;
        };
        let order = host.editor.order.clone();
        let v = self.hero_editor_view(&team, &order);
        if let Some((_, editor)) = self.hud.builds.editor.open.as_mut() {
            editor.update(tree, &v);
        }
    }
}

/// The `hud_qol_hero_editor` shot: the editor on an
/// invented team (the player and two heroes, one panel shown, one skill
/// disabled), the hero list in `HeroID` order with the client's names.
/// The bars' icons from `data` (the exe's skill
/// table), every Load shown, the last row edited.
/// `player`: the player's row edited instead (its
/// pcons row, three enabled) and the first hero's build menu open.
pub(super) fn shot_window(
    tree: &mut Tree,
    data: Option<&SkillData>,
    player: bool,
    reroll: bool,
) -> HeroTeamEditor {
    let order: Vec<u32> = (1..40).collect();
    shot_window_in(tree, data, player, reroll, &order)
}

/// The `hud_qol_hero_editor_heroes` shot: the
/// hero row edited with its hero list open, sorted by profession (the
/// names' order within one waits for the names, as in the game), each
/// hero's profession icon.
pub(super) fn shot_heroes_window(tree: &mut Tree, data: Option<&SkillData>) -> HeroTeamEditor {
    let order = hero_order(true, &BTreeMap::new(), &BTreeMap::new());
    let mut editor = shot_window_in(tree, data, false, false, &order);
    editor.show_hero_list(tree);
    editor
}

/// [`shot_window`] with the hero list in `order`.
fn shot_window_in(
    tree: &mut Tree,
    data: Option<&SkillData>,
    player: bool,
    reroll: bool,
    order: &[u32],
) -> HeroTeamEditor {
    let slot = |name: &str, hero: u32| builds::Build {
        name: name.to_owned(),
        code: "OgkjYxXYpS8Weh/GDZ8G0GbGCAA".to_owned(),
        hero,
        behavior: 1,
        ..builds::Build::default()
    };
    let team = TeamBuild {
        name: "Speed clear".to_owned(),
        hero_slots: true,
        builds: vec![
            builds::Build {
                pcons: ["essence", "grail", "armor"].map(String::from).to_vec(),
                ..slot("Me", NO_HERO)
            },
            builds::Build {
                show_panel: true,
                ..slot("Healer", 1)
            },
            builds::Build {
                disabled_skills: 0b100,
                ..slot("Spiker", 14)
            },
        ],
        ..TeamBuild::default()
    };
    let names = crate::world_ui::completion::hero_names();
    let icons = |code: &str| {
        data.map_or([None; 8], |d| {
            eden_feeds::skills_feed::code_icons_in(d, code)
        })
    };
    let pcons: Vec<PconCell> = eden_client::pcons::Pcon::ALL
        .into_iter()
        .map(pcon_cell)
        .collect();
    let mut v = view(&team, order, names, &icons, &|_| true, &pcons);
    if reroll {
        // The player's build rerolls to an invented
        // card (its Load hidden), the icon hovered.
        if let Some(s) = v.slots.first_mut() {
            s.load = false;
            s.reroll = Some(RerollTo {
                roster: std::sync::Arc::new(eden_ui::demo::demo_characters()),
                slot: 1,
            });
        }
        let editor = HeroTeamEditor::open(tree, &v);
        if let Some(r) = editor.reroll_icon(0).and_then(|id| tree.abs_rect(id)) {
            let k = tree.scale().px_per_unit;
            let _ = tree.input(eden_ui::game::GameInput::PointerMoved([
                (r.x + r.w * 0.5) * k,
                (r.y + r.h * 0.5) * k,
            ]));
        }
        return editor;
    }
    let mut editor = HeroTeamEditor::open(tree, &v);
    if player {
        editor.set_editing(tree, Some(0));
        editor.open_menu(tree, 1);
    } else {
        editor.set_editing(tree, Some(2));
    }
    editor
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::qol::builds::Build;

    /// With the names, the list is by name
    /// (case-insensitive), or by profession (GWCA's numbers) then name, the
    /// heroes without one (the mercenaries) last. **Fails if** the names
    /// are dropped again (the id order).
    #[test]
    fn the_hero_list_sorts_by_name_or_profession_then_name() {
        // GWCA `HeroID`s with their client names; 30 is a mercenary (no
        // profession read).
        let names: BTreeMap<u32, String> = [
            (1, "Norgu"),
            (2, "goren"),
            (3, "Tahlkora"),
            (4, "Dunkoro"),
            (30, "Aaa"),
        ]
        .into_iter()
        .map(|(h, n)| (h, n.to_owned()))
        .collect();
        let pick = |order: Vec<u32>| -> Vec<u32> {
            order
                .into_iter()
                .filter(|h| names.contains_key(h))
                .collect()
        };
        let none = BTreeMap::new();
        assert_eq!(pick(hero_order(false, &names, &none)), [30, 4, 2, 1, 3]);
        let by_prof = pick(hero_order(true, &names, &none));
        let prof = |h: u32| {
            let i = usize::try_from(h).unwrap_or(usize::MAX);
            builds::heroes::DEFAULT_PROFESSIONS
                .get(i)
                .copied()
                .unwrap_or(0)
        };
        let ranks: Vec<u8> = by_prof
            .iter()
            .map(|&h| match prof(h) {
                0 => u8::MAX,
                p => p,
            })
            .collect();
        assert!(ranks.is_sorted(), "{by_prof:?}");
        assert_eq!(by_prof.last(), Some(&30), "none last");
        // A mercenary the server sent (`116`, a Warrior here) sorts
        // with its profession and shows its icon.
        let mercs: BTreeMap<u32, u8> = [(30, 1)].into_iter().collect();
        let with_merc = pick(hero_order(true, &names, &mercs));
        assert_eq!(with_merc.first(), Some(&30), "{with_merc:?}");
        assert_eq!(hero_profession(30, &mercs), 1);
        assert_eq!(hero_profession(30, &none), 0);
    }

    /// A row cell's icon is its pcon's item model
    /// file, held or not. Fails when the cell has no icon.
    #[test]
    fn a_pcons_row_cell_shows_its_item_image() {
        use eden_client::pcons::Pcon;
        for pcon in Pcon::ALL {
            let cell = pcon_cell(pcon);
            assert_eq!(cell.icon.map(|i| i.file_id), Some(pcon.model_file_id()));
            assert!(!cell.enabled);
        }
    }

    /// "Add Teambuild"'s name parts: `GetFormattedDateTime`'s format (a
    /// 12-hour clock, midnight 12 AM; another language's order, its month name
    /// and 24 hours) and the next `ui_id` past the largest.
    #[test]
    fn a_new_team_gets_its_date_and_ui_id() {
        // 2026-11-26 00:05 and 13:30 UTC.
        let english = |secs| date_time(secs, &[], Language::ENGLISH);
        assert_eq!(english(1_795_651_500), "Nov 26, 2026 12:05 AM");
        assert_eq!(english(1_795_699_800), "Nov 26, 2026 01:30 PM");
        let mut months = vec![String::new(); 10];
        months.push("11月".to_owned());
        assert_eq!(
            date_time(1_795_699_800, &months, Language(8)),
            "2026年11月26日 13:30"
        );
        let team = |id: &str| TeamBuild {
            ui_id: id.to_owned(),
            ..TeamBuild::default()
        };
        assert_eq!(next_ui_id(&[]), "1");
        assert_eq!(next_ui_id(&[team("3"), team("x"), team("7")]), "8");
    }

    /// The view: the player's slot without a hero list, a hero's at its
    /// place in the order (+1 for "Choose Hero"); a pick sets the hero, the
    /// buttons go through the model. Fails when the "+1" is dropped.
    #[test]
    fn the_editor_view_and_its_buttons_follow_the_model() {
        let order = [6, 2, 18];
        let mut team = TeamBuild {
            name: "t".to_owned(),
            builds: vec![
                Build::default(),
                Build {
                    hero: 2,
                    behavior: 1,
                    ..Build::default()
                },
            ],
            ..TeamBuild::default()
        };
        let v = view(&team, &order, None, &|_| [None; 8], &|b| b.hero == 2, &[]);
        assert_eq!(v.slots[0].hero, None, "the player's slot");
        assert_eq!(
            v.slots.iter().map(|s| s.load).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(v.slots[1].hero, Some(2), "hero 2 is the second entry");
        assert!(!v.add_player && v.add_hero);
        assert!(!apply(&mut team, &order, EditorAction::Hero(1, 3)));
        assert_eq!(team.builds[1].hero, 18);
        apply(&mut team, &order, EditorAction::Behavior(1));
        assert_eq!(team.builds[1].behavior, 2);
        apply(&mut team, &order, EditorAction::AddHero);
        assert_eq!(team.builds.len(), 3);
        // The new slot has no hero yet, so it would count as the player's
        // (GWToolbox's `player_idx`: the first `NoHero`): give it one.
        apply(&mut team, &order, EditorAction::Hero(2, 1));
        assert_eq!(team.builds[2].hero, 6);
        // The menu's moves go through `edit::move_build`; Send and
        // Load change nothing.
        let before = team.clone();
        assert!(!apply(&mut team, &order, EditorAction::Send(1)));
        assert!(!apply(&mut team, &order, EditorAction::Load(1)));
        assert_eq!(team, before);
        apply(&mut team, &order, EditorAction::MoveUp(2));
        assert_eq!(team.builds[1].hero, 6);
        apply(&mut team, &order, EditorAction::MoveDown(1));
        assert_eq!(team.builds[2].hero, 6);
        apply(&mut team, &order, EditorAction::Delete(0));
        assert!(
            view(&team, &order, None, &|_| [None; 8], &|_| false, &[]).add_player,
            "no player slot left"
        );
        assert!(apply(&mut team, &order, EditorAction::Close));
    }

    /// The player's slot alone carries the
    /// pcons row, each cell enabled when the build names it; a press
    /// toggles the name in `build.pcons` (emplace, then erase); View and
    /// Copy change nothing. Fails when `enabled` stays false.
    #[test]
    fn the_player_slot_toggles_its_pcons() {
        use eden_client::pcons::Pcon;
        let order = [2];
        let mut team = TeamBuild {
            builds: vec![
                Build {
                    pcons: vec!["grail".to_owned()],
                    ..Build::default()
                },
                Build {
                    hero: 2,
                    ..Build::default()
                },
            ],
            ..TeamBuild::default()
        };
        let cell = |pcon: Pcon| PconCell {
            pcon: pcon.into(),
            enabled: false,
            count: None,
            icon: None,
            threshold: 0,
            storage: None,
        };
        let cells = [cell(Pcon::Essence), cell(Pcon::Grail)];
        let shown = |team: &TeamBuild| {
            view(team, &order, None, &|_| [None; 8], &|_| false, &cells)
                .slots
                .iter()
                .map(|s| s.pcons.iter().map(|c| c.enabled).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&team), [vec![false, true], vec![]]);
        let before = team.clone();
        assert!(!apply(&mut team, &order, EditorAction::View(0)));
        assert!(!apply(&mut team, &order, EditorAction::Copy(0)));
        assert_eq!(team, before);
        apply(&mut team, &order, EditorAction::Pcon(0, Pcon::Essence));
        assert_eq!(team.builds[0].pcons, ["grail", "essence"]);
        assert_eq!(shown(&team), [vec![true, true], vec![]]);
        apply(&mut team, &order, EditorAction::Pcon(0, Pcon::Grail));
        assert_eq!(team.builds[0].pcons, ["essence"]);
    }

    /// Up / Down move the team and the
    /// editor's index with its decoded row; Duplicate appends a renamed copy
    /// with the next `ui_id` and reopens on it; Delete closes. Fails when
    /// `decoded` is left unswapped.
    #[test]
    fn team_moves_keep_the_editor_on_its_team() {
        let team = |n: &str, id: &str| TeamBuild {
            name: n.to_owned(),
            ui_id: id.to_owned(),
            ..TeamBuild::default()
        };
        let mut teams = vec![team("a", "1"), team("b", "2")];
        let mut decoded = vec![vec![Some(1)], vec![Some(2)]];
        assert_eq!(
            team_action(&mut teams, &mut decoded, 1, EditorAction::TeamUp),
            Some(TeamMove::Stay(0))
        );
        assert_eq!((teams[0].name.as_str(), decoded[0][0]), ("b", Some(2)));
        assert_eq!(
            team_action(&mut teams, &mut decoded, 0, EditorAction::TeamUp),
            Some(TeamMove::Stay(0)),
            "the top stays"
        );
        assert_eq!(
            team_action(&mut teams, &mut decoded, 0, EditorAction::Duplicate),
            Some(TeamMove::Reopen(2))
        );
        assert_eq!(
            (teams[2].name.as_str(), teams[2].ui_id.as_str()),
            ("b (Copy)", "3")
        );
        assert_eq!(decoded.len(), 3);
        assert_eq!(
            team_action(&mut teams, &mut decoded, 1, EditorAction::DeleteTeam),
            Some(TeamMove::Close)
        );
        assert_eq!(teams.len(), 2);
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            team_action(&mut teams, &mut decoded, 0, EditorAction::SendAll),
            None
        );
    }

    /// "Add Teambuild" beside another player: each bar stands with its own
    /// hero. **Fails if** the hero is taken by the member's place less one,
    /// which only fits one player.
    #[test]
    fn a_team_with_a_second_player_keeps_each_hero_s_own_bar() {
        use eden_client::session::flow::mock::{MOCK_HEROES, MOCK_PARTY};
        use eden_link::game::{CharacterMisc, PartyEvent, PartyMessage};

        use crate::world_ui::WorldUi;
        use eden_feeds::party_feed::PartyFeedItem;

        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        let mut party = eden_feeds::party_feed::mock_party(7);
        party.extend([
            PartyFeedItem::PlayerAgent {
                player: 2,
                agent: 8,
            },
            PartyFeedItem::Event(PartyEvent::Message(PartyMessage::MemberAdd {
                party: MOCK_PARTY,
                player: 2,
                flags: 0,
            })),
        ]);
        ui.pump_party(party, None, &mut tree);
        // Mine and my heroes' bars are known, the other player's is not.
        for agent in std::iter::once(7).chain(MOCK_HEROES.map(|h| h.0)) {
            ui.skills.pump_attrib(&CharacterMisc::Attribs {
                agent,
                words: Vec::new(),
            });
        }
        ui.hero_add_team(&mut tree);
        let team = ui.hud.builds.heroes.teams.last().expect("added");
        let heroes: Vec<u32> = team.builds.iter().map(|b| b.hero).collect();
        let own = MOCK_HEROES.iter().map(|h| u32::from(h.1)).take(6);
        let want: Vec<u32> = [NO_HERO, NO_HERO].into_iter().chain(own).collect();
        assert_eq!(heroes, want);
    }

    /// A team added while Hero Builds is open, its player build's code
    /// typed in the editor: the team's Load gets the code's primary, so the
    /// build loads. **Fails if** the panel's decoded primaries do not follow
    /// an added or edited team, or leaving the world loses the last typing.
    #[test]
    fn a_new_team_s_typed_code_reaches_its_load() {
        use eden_client::agent_text::filter::MissionMap;
        use eden_client::skill::SkillRecord;
        use eden_client::template::{SkillTemplate, encode_skill};
        use eden_ui::game::builds::{BuildsAction, Kind};
        use eden_ui::game::widgets::edit_box::EditBox;
        use eden_ui::game::{FrameId, ScaleInputs, UiScale, UiScaleLevel};

        use crate::world_ui::WorldUi;

        let res = eden_ui::game::test_support::stepped_resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        // Skills 0..10, each templatable.
        let records = (0..10)
            .map(|id| SkillRecord {
                id: eden_client::skillbar::SkillId(id),
                equip_type: 1,
                ..SkillRecord::default()
            })
            .collect();
        ui.skill_host.set_data(SkillData::from_parts(
            records,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ));
        ui.name_context.map = Some(MissionMap::Outpost);
        ui.hud.builds.set_teams(Kind::HeroBuilds, Vec::new());
        ui.set_option_pref(PrefId::Eden(EdenPref::HeroBuildsWindow), 1);
        ui.qol_builds(&mut tree);
        let press = |ui: &mut WorldUi, tree: &mut Tree, action: BuildsAction| {
            let w = ui.hud.builds.window(Kind::HeroBuilds).expect("shown");
            let id = w
                .pressable()
                .iter()
                .find(|&&(_, a)| a == action)
                .expect("pressable")
                .0;
            assert!(ui.hud.builds.on_notify(Notify::Activated(id)));
            ui.qol_builds(tree);
        };
        press(&mut ui, &mut tree, BuildsAction::AddTeam);
        // Type the code into the player row's code box.
        let code: String = char::decode_utf16(encode_skill(&SkillTemplate {
            primary: 1,
            skills: [5, 9, 0, 0, 0, 0, 0, 0],
            ..SkillTemplate::default()
        }))
        .map(|c| c.expect("ASCII code"))
        .collect();
        let (_, editor) = ui.hud.builds.editor.open.as_mut().expect("editor open");
        editor.set_editing(&mut tree, Some(0));
        let mut boxes = Vec::new();
        let mut stack: Vec<FrameId> = vec![editor.window];
        while let Some(id) = stack.pop() {
            if tree.control_mut::<EditBox>(id).is_some() {
                boxes.push(id);
            }
            stack.extend(tree.children(id).iter().copied());
        }
        let typed = boxes.into_iter().any(|id| {
            tree.set_key_focus(Some(id));
            for ch in code.chars() {
                let _ = tree.text(ch);
            }
            if editor.edited(&mut tree).is_some_and(|(_, _, c)| c == code) {
                return true;
            }
            if let Some(e) = tree.control_mut::<EditBox>(id) {
                e.clear();
            }
            false
        });
        assert!(typed, "the code box took the code");
        ui.qol_builds(&mut tree);
        assert_eq!(ui.hud.builds.heroes.teams[0].builds[0].code, code);
        // What the team's Load hands each build: the player build is judged
        // by its own code's primary.
        assert_eq!(
            ui.hud.builds.heroes.decoded[0].first().copied().flatten(),
            Some(1)
        );
        // Typed in the world's last frame: leaving takes it and closes the
        // editor, whose close writes the teams.
        let _ = tree.text('A');
        ui.leaving(&mut tree);
        assert_eq!(
            ui.hud.builds.heroes.teams[0].builds[0].code,
            format!("{code}A")
        );
        assert!(ui.hud.builds.editor.open.is_none(), "closed");
    }
}
