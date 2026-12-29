//! GWToolbox's Builds and Hero Builds windows
//! (`eden_client::qol::builds`, `eden_ui::game::builds`).
//!
//! A window opens with its switch and reads its file then
//! (GWToolbox's `LoadFromFile` when the window becomes visible): Eden's
//! copy of GWToolbox's `builds.json` / `herobuilds.json` in its data
//! folder. A team row's name opens its builds under it. A build's Load is
//! the client's own template load (`SkillsHost::load_skill_code`: the
//! Templates window's `CtoS 65`/`16`/`93`), only on the player's press and
//! only when it may load (`builds::can_load`); its Send puts
//! `GetChatBuildCode`'s `[name;code]` into the chat line (the client's
//! "Send to chat": the player sends it). The close box turns the switch off.
//! The preferred skill orders list is saved into that `builds.json` on each
//! change (GWToolbox's format, `eden_client::qol::builds::save`; never into
//! GWToolbox's own folder) and, at start, an empty list takes the file's codes.
//!
//! A Hero Builds team's name opens its editor
//! ([`hero_editor`]) instead of its builds under the row (GWToolbox's
//! `edit_open`).
//!
//! **Not built**: the Builds editor, the Hero
//! Builds "Add Teambuild" from the party, the Hero Builds team Load
//! (`KickAllHeroes`, `SetHardMode`, `AddHero`), a hero not in the party,
//! hero behaviour / disabled skills / panel, pcons, `/loadbuild`, the elite-name fallback and hero names in labels.
//!
//! Source: GWToolbox++ `BuildsWindow.cpp`,
//! `HeroBuildsWindow.cpp`, `TeamBuild.cpp`, `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`).

use std::collections::BTreeSet;

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::QolPrefs;
use eden_client::qol::builds::{self, LoadTarget, TeamBuild};
use eden_ui::game::builds::{BuildsAction, BuildsView, BuildsWindow, Kind, Row};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The Builds file's name in the local data folder: GWToolbox's
/// `JSON_FILENAME` (`BuildsWindow.cpp` 49).
const BUILDS_FILE: &str = "builds.json";
/// GWToolbox's `HeroBuildsWindow` file.
const HERO_BUILDS_FILE: &str = "herobuilds.json";
/// What a row stands for: a team, or one of its builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RowRef {
    team: usize,
    build: Option<usize>,
}

/// One window's state.
#[derive(Debug, Default)]
struct Panel {
    window: Option<BuildsWindow>,
    teams: Vec<TeamBuild>,
    /// Each build's decoded primary, by team (`Build::Decode`).
    decoded: Vec<Vec<Option<u32>>>,
    /// The teams whose builds show (`edit_open`).
    open: BTreeSet<usize>,
    rows: Vec<RowRef>,
    actions: Vec<BuildsAction>,
    /// A test's teams: the file is not read.
    injected: bool,
    /// The teams were read sorted by name (`order_by_name`).
    by_name: bool,
}

/// The two windows' state.
#[derive(Debug, Default)]
pub(super) struct BuildsHost {
    builds: Panel,
    heroes: Panel,
    /// The map kind last seen (`last_instance_type`).
    instance: Option<eden_client::agent_text::filter::MissionMap>,
    /// The lists' revision whose preferred
    /// orders the skills host holds.
    preferred_rev: Option<u64>,
    /// The Hero Builds team editor.
    editor: hero_editor::EditorHost,
    /// A Hero Builds team's Load queue.
    team_load: team_load::TeamLoad,
}

impl BuildsHost {
    /// A press on either window, kept for the next frame.
    pub(super) fn on_notify(&mut self, n: Notify) -> bool {
        if self.editor.on_notify(n) {
            return true;
        }
        for p in [&mut self.builds, &mut self.heroes] {
            if let Some(a) = p.window.as_ref().and_then(|w| w.action(n)) {
                p.actions.push(a);
                return true;
            }
        }
        false
    }

    /// Each frame with the resources: the open windows' buttons (and
    /// the team editor's).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        for p in [&mut self.builds, &mut self.heroes] {
            if let Some(w) = p.window.as_mut() {
                w.measure(tree, res);
            }
        }
        self.editor.measure(tree, res);
    }

    /// A test's or shot page's teams for `kind` (no file is read).
    pub(super) fn set_teams(&mut self, kind: Kind, teams: Vec<TeamBuild>) {
        let p = self.panel(kind);
        p.teams = teams;
        p.injected = true;
    }

    /// The window of `kind` (tests).
    #[cfg(test)]
    pub(super) fn window(&self, kind: Kind) -> Option<&BuildsWindow> {
        match kind {
            Kind::Builds => self.builds.window.as_ref(),
            Kind::HeroBuilds => self.heroes.window.as_ref(),
        }
    }

    fn panel(&mut self, kind: Kind) -> &mut Panel {
        match kind {
            Kind::Builds => &mut self.builds,
            Kind::HeroBuilds => &mut self.heroes,
        }
    }
}

/// A file in the local data folder; none in a test build (a test never
/// touches the user's files).
pub(super) fn store(name: &str) -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(name)
    }
}

/// The file's text, at most `builds::json::MAX_INPUT` bytes; `None` without
/// one.
pub(super) fn read(path: Option<&std::path::Path>) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path?)
        .and_then(|f| {
            f.take(builds::json::MAX_INPUT as u64)
                .read_to_end(&mut bytes)
        })
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// `BuildsWindow::SaveToFile` into Eden's own
/// `builds.json` (GWToolbox's format, Eden's folder, never
/// GWToolbox's): the teams the file holds and `preferred`. Nothing is
/// written over a file that does not read as a build file.
fn save_preferred(preferred: &[String]) {
    let Some(path) = store(BUILDS_FILE) else {
        return;
    };
    let teams = match read(Some(&path)) {
        None if path.exists() => return,
        None => Vec::new(),
        Some(text) => match builds::parse_builds(&text) {
            Ok(teams) => teams,
            Err(error) => {
                eden_base::report(&format_args!("{BUILDS_FILE}: not saved ({error})"));
                return;
            }
        },
    };
    let text = builds::save::builds_json(preferred, &teams);
    // Through a synced temp file renamed over it: an interrupted write
    // leaves the old teams, not a truncated file.
    if let Err(error) = eden_client::setup::settings::write_atomic(&path, text.as_bytes()) {
        eden_base::report(&format_args!("{BUILDS_FILE}: not saved ({error})"));
    }
}

/// `#n name` (`DrawPlayerBuildsContent`'s `"#%zu"` and the name).
fn label(index: usize, build: &builds::Build) -> String {
    format!("#{} {}", index.saturating_add(1), build.name)
}

/// The `hud_qol_builds` shot: the Builds window with an invented team open
/// (one build loadable, one of another profession) and a closed one.
pub(super) fn shot_window(tree: &mut Tree) -> BuildsWindow {
    let build = |i: usize, name: &str, load: bool| Row::Build {
        label: format!("#{} {name}", i.saturating_add(1)),
        load,
        send: true,
    };
    let view = BuildsView {
        rows: vec![
            Row::Team {
                name: "Speed clear".into(),
                action: false,
            },
            build(0, "Tank", true),
            build(1, "Spiker", false),
            build(2, "Healer", false),
            Row::Team {
                name: "Hard mode farm".into(),
                action: false,
            },
        ],
    };
    BuildsWindow::open(tree, Kind::Builds, &view)
}

/// The `hud_qol_hero_editor` shot's editor (`player`, the `_player`
/// page's).
pub(super) fn hero_editor_shot(
    tree: &mut Tree,
    data: Option<&eden_client::skill::SkillData>,
    player: bool,
    reroll: bool,
) -> eden_ui::game::hero_team_editor::HeroTeamEditor {
    hero_editor::shot_window(tree, data, player, reroll)
}

/// The `hud_qol_hero_editor_heroes` shot.
pub(super) fn hero_editor_heroes_shot(
    tree: &mut Tree,
    data: Option<&eden_client::skill::SkillData>,
) -> eden_ui::game::hero_team_editor::HeroTeamEditor {
    hero_editor::shot_heroes_window(tree, data)
}

impl WorldUi {
    /// A shot page's hero teams (no file is read).
    pub(in crate::world_ui) fn set_hero_shot_teams(&mut self, teams: Vec<TeamBuild>) {
        self.hud.builds.set_teams(Kind::HeroBuilds, teams);
    }

    /// `codes` (read from `builds.json` at start) into the
    /// empty Options preferred skill orders list, a row each; the revision
    /// they make is taken as seen (nothing to save back).
    fn qol_preferred_import(&mut self, tree: &mut Tree, codes: &[String]) {
        if codes.is_empty() {
            return;
        }
        for code in codes {
            self.options.add_list_row(
                tree,
                eden_client::qol::lists::ListId::PreferredSkillOrders,
                vec![code.clone()],
            );
        }
        self.hud.builds.preferred_rev = Some(self.options.lists_revision());
    }

    /// Each frame: both windows follow their switches; their presses.
    pub(in crate::world_ui) fn qol_builds(&mut self, tree: &mut Tree) {
        // `hide_when_entering_explorable` (`Draw` 786–797 of
        // both windows): entering an explorable area closes the open teams
        // and hides the window.
        let instance = self
            .name_context
            .map
            .unwrap_or(eden_base::world_types::VIEWER_MAP);
        if self.hud.builds.instance != Some(instance) {
            self.hud.builds.instance = Some(instance);
            if instance == eden_client::agent_text::filter::MissionMap::Explorable {
                for (kind, hide, window) in [
                    (
                        Kind::Builds,
                        EdenPref::BuildsHideExplorable,
                        EdenPref::BuildsWindow,
                    ),
                    (
                        Kind::HeroBuilds,
                        EdenPref::HeroBuildsHideExplorable,
                        EdenPref::HeroBuildsWindow,
                    ),
                ] {
                    if self.options.pref(PrefId::Eden(hide)) != 0 {
                        self.hud.builds.panel(kind).open.clear();
                        self.options.set_pref(PrefId::Eden(window), 0);
                    }
                }
            }
        }
        // The Options list's codes to the
        // template loads (`kSendLoadSkillTemplate`), when the lists changed.
        let rev = self.options.lists_revision();
        if self.hud.builds.preferred_rev != Some(rev) {
            let first = self.hud.builds.preferred_rev.is_none();
            self.hud.builds.preferred_rev = Some(rev);
            let mut codes: Vec<String> = self
                .options
                .lists()
                .get(eden_client::qol::lists::ListId::PreferredSkillOrders)
                .iter()
                .map(|r| eden_client::qol::lists::text_at(r, 0).to_owned())
                .collect();
            // At start, an empty list takes the
            // codes Eden's `builds.json` holds (`LoadFromJson`), shown in
            // the Options list too; a later change of the
            // list is saved into it (`SaveToFile`).
            if first && codes.is_empty() {
                codes = read(store(BUILDS_FILE).as_deref())
                    .and_then(|text| builds::save::parse_preferred(&text).ok())
                    .unwrap_or_default();
                self.qol_preferred_import(tree, &codes);
            } else if !first {
                save_preferred(&codes);
            }
            self.skills
                .set_preferred_orders(codes.iter().map(|c| c.encode_utf16().collect()).collect());
        }
        let prefs = QolPrefs::from_prefs(self.options.prefs());
        self.qol_builds_panel(tree, Kind::Builds, prefs.builds_window);
        self.qol_builds_panel(tree, Kind::HeroBuilds, prefs.hero_builds_window);
        // A team's Load goes on whether or not Hero Builds still shows.
        self.hero_team_load_frame();
    }

    fn qol_builds_panel(&mut self, tree: &mut Tree, kind: Kind, shown: bool) {
        let actions = std::mem::take(&mut self.hud.builds.panel(kind).actions);
        let one_team = self.options.pref(PrefId::Eden(match kind {
            Kind::Builds => EdenPref::BuildsOneTeam,
            Kind::HeroBuilds => EdenPref::HeroBuildsOneTeam,
        })) != 0;
        let mut closed = false;
        for a in actions {
            match a {
                // A Hero Builds team's name opens its
                // editor (GWToolbox's `edit_open`).
                BuildsAction::Toggle(row) if kind == Kind::HeroBuilds => {
                    let team = self.hud.builds.heroes.rows.get(row).map(|r| r.team);
                    if let Some(team) = team {
                        self.hero_editor_toggle(tree, team);
                    }
                }
                BuildsAction::Toggle(row) => {
                    let p = self.hud.builds.panel(kind);
                    if let Some(r) = p.rows.get(row).copied()
                        && !p.open.remove(&r.team)
                    {
                        // `one_teambuild_at_a_time` (`Draw` 807–811).
                        if one_team {
                            p.open.clear();
                        }
                        p.open.insert(r.team);
                    }
                }
                BuildsAction::Load(row) => self.qol_build_load(kind, row),
                BuildsAction::Send(row) => self.qol_build_send(tree, kind, row),
                // Not built (module docs): the row's button is disabled.
                // The Builds team row's Send
                // (`Send(tbuild)`); the Hero Builds team Load is not built.
                BuildsAction::Team(row) if kind == Kind::Builds => self.qol_team_send(row),
                // A Hero Builds team's Load.
                BuildsAction::Team(row) => {
                    let p = &self.hud.builds.heroes;
                    let at = p.rows.get(row).map(|r| r.team);
                    let team = at.and_then(|t| p.teams.get(t)).cloned();
                    let decoded = at
                        .and_then(|t| p.decoded.get(t))
                        .cloned()
                        .unwrap_or_default();
                    if let Some(team) = team {
                        self.hero_team_load(&team, &decoded);
                    }
                }
                BuildsAction::AddTeam => self.hero_add_team(tree),
                BuildsAction::Close => closed = true,
            }
        }
        if closed || !shown {
            if kind == Kind::HeroBuilds {
                self.hero_editor_close(tree);
            }
            let p = self.hud.builds.panel(kind);
            if let Some(w) = p.window.take() {
                w.close(tree);
            }
            if !p.injected {
                *p = Panel::default();
            }
            if closed {
                let pref = match kind {
                    Kind::Builds => EdenPref::BuildsWindow,
                    Kind::HeroBuilds => EdenPref::HeroBuildsWindow,
                };
                self.options.set_pref(PrefId::Eden(pref), 0);
            }
            return;
        }
        // `order_by_name` (Builds only): read again in the new
        // order when it turns (the open teams are by index: closed).
        let by_name = kind == Kind::Builds
            && self.options.pref(PrefId::Eden(EdenPref::BuildsOrderByName)) != 0;
        let p = self.hud.builds.panel(kind);
        let reorder = p.window.is_some() && p.by_name != by_name;
        if p.window.is_none() || reorder {
            if reorder {
                p.open.clear();
            }
            self.qol_builds_read(kind);
        }
        let view = self.qol_builds_view(kind);
        let p = self.hud.builds.panel(kind);
        match &mut p.window {
            Some(w) => w.update(tree, &view),
            None => p.window = Some(BuildsWindow::open(tree, kind, &view)),
        }
        // The team editor, while Hero Builds is open.
        if kind == Kind::HeroBuilds {
            self.hero_editor_frame(tree);
        }
    }

    /// `LoadFromFile`: the teams and their builds' decoded primaries.
    fn qol_builds_read(&mut self, kind: Kind) {
        let injected = self.hud.builds.panel(kind).injected;
        let by_name = kind == Kind::Builds
            && self.options.pref(PrefId::Eden(EdenPref::BuildsOrderByName)) != 0;
        let mut teams = if injected {
            std::mem::take(&mut self.hud.builds.panel(kind).teams)
        } else {
            let file = match kind {
                Kind::Builds => BUILDS_FILE,
                Kind::HeroBuilds => HERO_BUILDS_FILE,
            };
            let text = read(store(file).as_deref()).unwrap_or_default();
            let parsed = match kind {
                Kind::Builds => builds::parse_builds(&text),
                Kind::HeroBuilds => builds::parse_hero_builds(&text),
            };
            parsed.unwrap_or_else(|error| {
                if !text.is_empty() {
                    eden_base::report(&format_args!("{file}: not read ({error})"));
                }
                Vec::new()
            })
        };
        if by_name {
            builds::order_by_name(&mut teams);
        }
        let data = self.skill_host.data();
        let decoded = teams
            .iter()
            .map(|t| {
                t.builds
                    .iter()
                    .map(|b| {
                        let units: Vec<u16> = b.code.encode_utf16().collect();
                        data.as_ref()
                            .and_then(|d| eden_client::template::decode_skill(&units, d).ok())
                            .map(|s| s.primary)
                    })
                    .collect()
            })
            .collect();
        let p = self.hud.builds.panel(kind);
        p.teams = teams;
        p.decoded = decoded;
        p.by_name = by_name;
    }

    /// The player's primary and a hero build's agent (a hero of mine in the
    /// party, by `EHero`).
    fn qol_build_target(&self, build: &builds::Build, decoded: Option<u32>) -> Option<LoadTarget> {
        let me = self.party_host.controlled();
        let primary = me
            .and_then(|a| self.party_host.professions_of(a))
            .map_or(0, |(p, _)| u32::from(p));
        let hero_agent = (!build.is_player())
            .then(|| {
                self.party_host.my_heroes().into_iter().find(|&a| {
                    self.inventory_host
                        .hero_of(a)
                        .is_some_and(|h| u32::from(h) == build.hero)
                })
            })
            .flatten();
        builds::can_load(build, decoded, primary, hero_agent)
    }

    fn qol_builds_view(&mut self, kind: Kind) -> BuildsView {
        let (teams, decoded, open) = {
            let p = self.hud.builds.panel(kind);
            (
                std::mem::take(&mut p.teams),
                std::mem::take(&mut p.decoded),
                p.open.clone(),
            )
        };
        // Hero Builds' `filter_by_profession`.
        let filter = kind == Kind::HeroBuilds
            && self
                .options
                .pref(PrefId::Eden(EdenPref::HeroBuildsFilterProfession))
                != 0;
        let player_primary = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a))
            .map_or(0, |(p, _)| u32::from(p));
        let mut rows = Vec::new();
        let mut refs = Vec::new();
        for (ti, team) in teams.iter().enumerate() {
            let first = decoded.get(ti).and_then(|v| v.first()).copied().flatten();
            if !builds::shown_by_profession(filter, first, player_primary) {
                continue;
            }
            // Hero Builds' team Load is pressable
            // (Builds' row unchanged).
            rows.push(Row::Team {
                name: team.name.clone(),
                action: kind == Kind::HeroBuilds,
            });
            refs.push(RowRef {
                team: ti,
                build: None,
            });
            if !open.contains(&ti) {
                continue;
            }
            for (bi, build) in team.builds.iter().enumerate() {
                let d = decoded.get(ti).and_then(|v| v.get(bi)).copied().flatten();
                rows.push(Row::Build {
                    label: label(bi, build),
                    load: build.is_loadable() && self.qol_build_target(build, d).is_some(),
                    send: !build.chat_code(&build.name).is_empty(),
                });
                refs.push(RowRef {
                    team: ti,
                    build: Some(bi),
                });
            }
        }
        // "Add Teambuild" under the teams.
        if kind == Kind::HeroBuilds {
            rows.push(Row::Add);
        }
        let p = self.hud.builds.panel(kind);
        p.teams = teams;
        p.decoded = decoded;
        p.rows = refs;
        BuildsView { rows }
    }

    /// The build behind `row`, and its decoded primary.
    fn qol_build_at(&mut self, kind: Kind, row: usize) -> Option<(builds::Build, Option<u32>)> {
        let p = self.hud.builds.panel(kind);
        let r = p.rows.get(row)?;
        let b = r.build?;
        let build = p.teams.get(r.team)?.builds.get(b)?.clone();
        let decoded = p
            .decoded
            .get(r.team)
            .and_then(|v| v.get(b))
            .copied()
            .flatten();
        Some((build, decoded))
    }

    /// A build's Load: `Build::Load` → `LoadSkillTemplate` on the player or
    /// the hero, as [`builds::can_load`] allows.
    fn qol_build_load(&mut self, kind: Kind, row: usize) {
        let Some((build, decoded)) = self.qol_build_at(kind, row) else {
            return;
        };
        self.qol_load_one(&build, decoded);
    }

    /// `build`'s load onto its target ([`builds::can_load`]), if any.
    fn qol_load_one(&mut self, build: &builds::Build, decoded: Option<u32>) {
        let target = self.qol_build_target(build, decoded);
        let agent = match target {
            Some(LoadTarget::Player) => self.party_host.controlled(),
            Some(LoadTarget::Hero(agent)) => Some(agent),
            None => None,
        };
        let Some(agent) = agent else {
            return;
        };
        let units: Vec<u16> = build.code.encode_utf16().collect();
        if self.skills.load_skill_code(agent, &units) {
            eden_base::report::ui_demo_report(&format_args!(
                "builds: build loaded on agent {agent} (the template load's CtoS 65/16/93)"
            ));
            // `PendingBuildLoad::Process`'s `LoadPcons`
            // after a player build, under `auto_load_pcons` (on; GWToolbox
            // loads them whatever the box says; Eden's box counts).
            if target == Some(LoadTarget::Player)
                && self
                    .options
                    .pref(PrefId::Eden(EdenPref::BuildsAutoLoadPcons))
                    != 0
                && let Some(mask) = build.pcons_mask()
            {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::PconsEnabled), mask);
            }
        }
    }

    /// A Builds team row's Send (`Send(tbuild)`): the
    /// team's lines through the team queue (600 ms apart, a map load clears
    /// it; `ctrl_prints`), the pcons lines with `EdenBuildsSendPcons`. The
    /// player's own press: sent.
    fn qol_team_send(&mut self, row: usize) {
        let p = self.hud.builds.panel(Kind::Builds);
        let Some(team) = p
            .rows
            .get(row)
            .filter(|r| r.build.is_none())
            .and_then(|r| p.teams.get(r.team))
            .cloned()
        else {
            return;
        };
        let pcons = self.options.pref(PrefId::Eden(EdenPref::BuildsSendPcons)) != 0;
        let order = self.qol_pcon_order();
        let lines = builds::team_lines(&team, pcons, &order);
        tracing::info!(lines = lines.len(), "builds: team sent to team chat");
        for line in lines {
            self.team_send(line);
        }
    }

    /// The pcons in the Pcons window's order (`PconsWindow::pcons`).
    fn qol_pcon_order(&mut self) -> Vec<eden_client::pcons::Pcon> {
        let rows = self
            .options
            .lists()
            .get(eden_client::qol::lists::ListId::Pcons);
        eden_client::pcons::order_from_rows(rows)
            .into_iter()
            .map(|(pcon, _)| pcon)
            .collect()
    }

    /// A build's Send: `GetChatBuildCode` into the chat line.
    fn qol_build_send(&mut self, tree: &mut Tree, kind: Kind, row: usize) {
        let Some((build, _)) = self.qol_build_at(kind, row) else {
            return;
        };
        self.qol_send_one(tree, &build);
    }

    /// `build`'s Send (the Hero Builds editor's chat icon too).
    fn qol_send_one(&mut self, tree: &mut Tree, build: &builds::Build) {
        let text = build.chat_code(&build.name);
        if text.is_empty() {
            return;
        }
        // With `auto_send_pcons` (Eden's
        // `EdenBuildsSendPcons`, off: an automatic send) the build line is
        // **sent** through the team queue (`Build::EnqueueSend`) and its
        // pcons line follows (`SendPcons`); off, the chat line takes the code
        // for the player to send.
        if self.options.pref(PrefId::Eden(EdenPref::BuildsSendPcons)) != 0 {
            let order = self.qol_pcon_order();
            let pcons = build.pcons_line(&order);
            self.team_send(text);
            if let Some(line) = pcons {
                self.team_send(line);
            }
            return;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        self.chat.add_text(tree, &units);
    }
}

// The Hero Builds team editor.
mod hero_editor;
// A Hero Builds team's Load.
mod team_load;
#[cfg(test)]
mod tests;
