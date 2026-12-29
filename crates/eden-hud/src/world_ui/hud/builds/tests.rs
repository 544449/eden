//! The Builds windows on a world UI with no session (synthetic builds
//! only).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::builds::{Build, TeamBuild};
use eden_ui::game::builds::{BuildsAction, Kind, Row};
use eden_ui::game::{Notify, Tree};

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::stepped_1280x800 as tree;

fn on(ui: &mut WorldUi, pref: EdenPref, value: bool) {
    ui.set_option_pref(PrefId::Eden(pref), u32::from(value));
}

fn team() -> TeamBuild {
    let build = |name: &str, code: &str| Build {
        name: name.into(),
        code: code.into(),
        ..Build::default()
    };
    TeamBuild {
        name: "Speed clear".into(),
        builds: vec![build("Tank", "OQAA"), build("", "")],
        ..TeamBuild::default()
    }
}

/// The Builds window is hidden by default; shown, it lists the team;
/// its name opens the builds under it (Load disabled for a code that does
/// not decode, Send for a build with no name and no code); the close box
/// turns the switch off. Fails when `EdenBuildsWindow` defaults to 1, or Toggle
/// never opens.
#[test]
fn the_builds_window_follows_its_switch_and_opens_a_team() {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.hud.builds.set_teams(Kind::Builds, vec![team()]);
    ui.qol_builds(&mut tree);
    assert!(
        ui.hud.builds.window(Kind::Builds).is_none(),
        "off by default"
    );
    on(&mut ui, EdenPref::BuildsWindow, true);
    ui.qol_builds(&mut tree);
    let w = ui.hud.builds.window(Kind::Builds).expect("shown");
    assert_eq!(
        w.view().rows,
        [Row::Team {
            name: "Speed clear".into(),
            action: false
        }]
    );
    let toggle = w.pressable()[0].0;
    assert!(ui.hud.builds.on_notify(Notify::Activated(toggle)));
    ui.qol_builds(&mut tree);
    let w = ui.hud.builds.window(Kind::Builds).expect("shown");
    assert_eq!(
        w.view().rows[1..],
        [
            Row::Build {
                label: "#1 Tank".into(),
                load: false,
                send: true
            },
            Row::Build {
                label: "#2 ".into(),
                load: false,
                send: false
            }
        ]
    );
    assert!(
        w.pressable()
            .contains(&(w.pressable()[2].0, BuildsAction::Load(1)))
    );
    let window = w.window;
    assert!(ui.hud.builds.on_notify(Notify::CloseClicked(window)));
    ui.qol_builds(&mut tree);
    assert!(ui.hud.builds.window(Kind::Builds).is_none());
    assert!(!eden_client::qol::QolPrefs::from_prefs(ui.options.prefs()).builds_window);
}

/// "Only show one teambuild window at a time" closes the other
/// open team; "Order team builds by name" lists them by name (read again
/// when it turns); "Hide Build windows when entering
/// explorable area" closes the window on entering one, not in an outpost.
/// Fails without `one_team`, `order_by_name` or the hide on the explorable.
#[test]
fn the_builds_window_settings_reach_it() {
    use eden_client::agent_text::filter::MissionMap;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.name_context.map = Some(MissionMap::Outpost);
    let named = |n: &str| TeamBuild {
        name: n.into(),
        ..team()
    };
    ui.hud
        .builds
        .set_teams(Kind::Builds, vec![named("zeta"), named("Alpha")]);
    on(&mut ui, EdenPref::BuildsWindow, true);
    on(&mut ui, EdenPref::BuildsOneTeam, true);
    ui.qol_builds(&mut tree);
    let teams = |ui: &WorldUi| -> Vec<String> {
        ui.hud
            .builds
            .window(Kind::Builds)
            .expect("shown")
            .view()
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Team { name, .. } => Some(name.clone()),
                Row::Build { .. } | Row::Add => None,
            })
            .collect()
    };
    assert_eq!(teams(&ui), ["zeta", "Alpha"], "by index");
    let press_team = |ui: &mut WorldUi, tree: &mut Tree, name: &str| {
        let w = ui.hud.builds.window(Kind::Builds).expect("shown");
        let i = w
            .view()
            .rows
            .iter()
            .position(|r| matches!(r, Row::Team { name: n, .. } if n == name))
            .expect("listed");
        let id = w
            .pressable()
            .iter()
            .find(|&&(_, a)| a == BuildsAction::Toggle(i))
            .expect("pressable")
            .0;
        assert!(ui.hud.builds.on_notify(Notify::Activated(id)));
        ui.qol_builds(tree);
    };
    press_team(&mut ui, &mut tree, "zeta");
    press_team(&mut ui, &mut tree, "Alpha");
    let builds = |ui: &WorldUi| {
        ui.hud
            .builds
            .window(Kind::Builds)
            .expect("shown")
            .view()
            .rows
            .iter()
            .filter(|r| matches!(r, Row::Build { .. }))
            .count()
    };
    assert_eq!(builds(&ui), 2, "one team open: Alpha's two builds");
    on(&mut ui, EdenPref::BuildsOrderByName, true);
    ui.qol_builds(&mut tree);
    assert_eq!(teams(&ui), ["Alpha", "zeta"], "by name");
    on(&mut ui, EdenPref::BuildsHideExplorable, true);
    ui.qol_builds(&mut tree);
    assert!(ui.hud.builds.window(Kind::Builds).is_some(), "an outpost");
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.qol_builds(&mut tree);
    assert!(ui.hud.builds.window(Kind::Builds).is_none(), "hidden");
    assert_eq!(ui.options.pref(PrefId::Eden(EdenPref::BuildsWindow)), 0);
}

/// The codes `builds.json` holds at start fill the empty
/// Options preferred skill orders list, a row each, and that revision is
/// taken as seen (no save back). Fails when the rows are not added or the
/// revision is left unseen.
#[test]
fn builds_json_codes_fill_the_empty_preferred_orders_list() {
    use eden_client::qol::lists::{ListId, text_at};
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let codes = [
        "OQhkAqCalIPvQLDBbSXjHOgbNA".to_owned(),
        "OwAT043A5gjwzEAAAAAAAA".to_owned(),
    ];
    ui.qol_preferred_import(&mut tree, &codes);
    let rows: Vec<String> = ui
        .options
        .lists()
        .get(ListId::PreferredSkillOrders)
        .iter()
        .map(|r| text_at(r, 0).to_owned())
        .collect();
    assert_eq!(rows, codes);
    let rev = ui.options.lists_revision();
    assert_eq!(ui.hud.builds.preferred_rev, Some(rev));
}

/// A team's Load queue goes on while the Hero Builds window is hidden.
/// Fails if only the shown window runs it: the build waits for the window
/// to open again.
#[test]
fn a_team_load_goes_on_with_its_window_hidden() {
    use eden_client::agent_text::filter::MissionMap;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    on(&mut ui, EdenPref::HeroBuildsWindow, false);
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.hero_team_load(&team(), &[]);
    assert_eq!(super::team_load::queued(&ui.hud.builds.team_load).len(), 1);
    ui.qol_builds(&mut tree);
    assert_eq!(super::team_load::queued(&ui.hud.builds.team_load), []);
}

/// `TeamBuild::Load` only in an outpost; with hero
/// slots it kicks every hero first, a mode of 2 asks for hard mode, and
/// every build with a code or a hero is queued (the empty one skipped).
/// Fails when the outpost check is dropped.
#[test]
fn a_hero_team_load_kicks_and_queues_its_builds() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::qol::builds::NO_HERO;
    use eden_client::session::flow::PartyCommand;
    use eden_client::session::flow::transport::ALL_HEROES;

    use eden_feeds::world_request::WorldRequest;

    let mut ui = WorldUi::default();
    let mut t = team();
    t.hero_slots = true;
    t.mode = 2;
    t.builds.push(Build {
        code: "OQ".into(),
        hero: 5,
        ..Build::default()
    });
    ui.hero_team_load(&t, &[]);
    assert!(ui.take_requests().is_empty(), "not in an outpost");
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.hero_team_load(&t, &[]);
    assert_eq!(
        ui.take_requests(),
        [
            WorldRequest::Party(PartyCommand::HeroDeactivate(ALL_HEROES)),
            WorldRequest::Party(PartyCommand::HardMode(true)),
        ]
    );
    assert_eq!(
        super::team_load::queued(&ui.hud.builds.team_load),
        [NO_HERO, 5]
    );
}
