//! The HUD bar's press gate (the slot use by map) and the window edits'
//! mirror into its state.

use eden_client::skillbar::SkillbarCommand;
use eden_client::world::AgentId;
use eden_link::game::{BuffAgentId, HOT_KEYS, HotKeyBar, SkillMessage};
use eden_ui::game::{FaceHeights, Notify, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::{BarPress, SkillHost};
use crate::world_request::WorldRequest;

const AGENT: u32 = 11;
const SKILLS: [u32; HOT_KEYS] = [1, 2, 3, 4, 5, 6, 7, 8];

fn tree() -> Tree {
    let res = Resources::synthetic(FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    });
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

/// The controlled agent's bar up on `map` (the instance type).
fn host(tree: &mut Tree, map: Option<u32>) -> SkillHost {
    let mut host = SkillHost::default();
    host.set_mission_map(map);
    host.set_controlled(tree, Some(AGENT));
    let bar = HotKeyBar::full(BuffAgentId(AGENT), SKILLS, [0; HOT_KEYS], 1);
    host.pump(tree, vec![SkillMessage::HotKeys(bar)]);
    host
}

fn press(host: &mut SkillHost, tree: &mut Tree, hot_key: usize) -> BarPress {
    let slot = host.bar.as_ref().expect("the bar is up").slots[hot_key];
    host.on_notify(tree, Notify::Activated(slot), None)
        .expect("a slot press")
}

/// In an outpost a slot press opens the Skills window and sends nothing; a
/// skill key sends nothing either.
#[test]
fn an_outpost_press_opens_the_skills_window_and_sends_no_cast() {
    let mut tree = tree();
    let mut host = host(&mut tree, Some(0));
    for hot_key in 0..HOT_KEYS {
        assert_eq!(
            press(&mut host, &mut tree, hot_key),
            BarPress::ToggleSkillsWindow(AGENT)
        );
    }
    // `UseSkill1` (`0xA4`): the skill order's map gate.
    assert_eq!(host.key(&mut tree, 0xA4, false, None, &[]), None);
}

/// Ctrl + press in an outpost: the alert `35 {9, agent}`, no cast.
#[test]
fn an_outpost_alert_press_sends_the_slot_alert() {
    let mut tree = tree();
    let mut host = host(&mut tree, Some(0));
    host.set_alert(true);
    assert_eq!(
        press(&mut host, &mut tree, 2),
        BarPress::Send(SkillbarCommand::AlertSimple {
            alert: 9,
            agent: AgentId(AGENT),
        })
    );
}

/// In an explorable area the press is the cast's (sent when the table
/// allows it), never the window.
#[test]
fn an_explorable_press_never_opens_the_window() {
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    let pressed = press(&mut host, &mut tree, 0);
    assert!(
        matches!(
            pressed,
            BarPress::Nothing
                | BarPress::Send(
                    SkillbarCommand::OrderSkill { .. } | SkillbarCommand::OrderAttackSkill { .. }
                )
        ),
        "{pressed:?}"
    );
}

/// A hero's `218` (sent before its `114`) makes the hero's bar in the same
/// state the HUD bar reads, whoever is controlled: the hero panel's bar syncs
/// from it. A `218` with flag 0 and no bar makes none.
#[test]
fn a_heros_bar_reaches_the_skill_host() {
    const HERO: u32 = 23;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    assert_eq!(host.bar_skills(HERO), None);
    let empty = HotKeyBar::full(BuffAgentId(HERO), SKILLS, [0; HOT_KEYS], 0);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(empty)]);
    assert_eq!(host.bar_skills(HERO), None, "flag 0 creates no bar");
    let bar = HotKeyBar::full(BuffAgentId(HERO), SKILLS, [0; HOT_KEYS], 1);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    assert_eq!(host.bar_skills(HERO), Some(HOT_KEYS));
    assert_eq!(host.bar_skills(AGENT), Some(HOT_KEYS), "the HUD bar's own");
}

/// A press on a hero's bar in an explorable area orders the slot's skill and
/// copy first, on the selected target, and the same slot's press after the
/// server's answer clears it; another slot's press moves it. In an outpost
/// it opens the Skills window for the hero, and an empty slot does nothing.
/// Catches a send by slot number, a local mark before the answer, and a
/// prioritise sent from an outpost.
#[test]
fn a_heros_slot_press_toggles_its_priority() {
    use eden_client::skillbar::SkillId;
    use eden_link::game::SkillKey;
    const HERO: u32 = 23;
    const TARGET: u32 = 40;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    let mut skills = SKILLS;
    skills[7] = 0;
    let bar = HotKeyBar::full(BuffAgentId(HERO), skills, [5; HOT_KEYS], 1);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    let agent = AgentId(HERO);
    let prioritize = |skill, target| {
        BarPress::Send(SkillbarCommand::HeroPrioritize {
            agent,
            skill: SkillId(skill),
            copy: 5,
            target: AgentId(target),
        })
    };
    let first = prioritize(SKILLS[2], TARGET);
    assert_eq!(host.press_hero(HERO, 2, Some(TARGET)), first);
    assert_eq!(
        host.press_hero(HERO, 2, Some(TARGET)),
        first,
        "no answer yet"
    );
    host.pump(
        &mut tree,
        vec![SkillMessage::Prioritize {
            agent: BuffAgentId(HERO),
            key: SkillKey {
                skill: eden_link::game::SkillId(SKILLS[2]),
                copy: 5,
            },
        }],
    );
    assert_eq!(
        host.press_hero(HERO, 2, Some(TARGET)),
        BarPress::Send(SkillbarCommand::HeroUnprioritize {
            agent,
            skill: SkillId(SKILLS[2]),
            copy: 5,
        })
    );
    assert_eq!(host.press_hero(HERO, 3, None), prioritize(SKILLS[3], 0));
    assert_eq!(host.press_hero(HERO, 7, None), BarPress::Nothing);
    host.set_mission_map(Some(0));
    assert_eq!(
        host.press_hero(HERO, 2, Some(TARGET)),
        BarPress::ToggleSkillsWindow(HERO)
    );
}

/// With the suppress-actions key held a press on a hero's filled slot, and
/// that slot's own key, switch the skill for the hero's own use: in an
/// outpost too, and before the alert. An empty slot does not.
/// Catches the held key ignored, the outpost's window opening instead, and an
/// order for an empty slot.
#[test]
fn the_suppress_key_switches_a_heros_skill() {
    const HERO: u32 = 23;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    let mut skills = SKILLS;
    skills[7] = 0;
    let bar = HotKeyBar::full(BuffAgentId(HERO), skills, [5; HOT_KEYS], 1);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    host.set_suppress(true);
    host.set_alert(true);
    let switch = SkillbarCommand::HeroDisableAi {
        agent: AgentId(HERO),
        hot_key: 2,
    };
    for map in [1, 0] {
        host.set_mission_map(Some(map));
        assert_eq!(host.press_hero(HERO, 2, None), BarPress::Send(switch));
        assert_eq!(
            host.key(&mut tree, 0xE7, false, None, &[HERO]),
            Some(switch)
        );
        assert_eq!(host.key(&mut tree, 0xEC, false, None, &[HERO]), None);
    }
    host.set_suppress(false);
    assert_eq!(
        host.press_hero(HERO, 2, None),
        BarPress::Send(SkillbarCommand::AlertSimple {
            alert: 9,
            agent: AgentId(HERO),
        })
    );
}

/// A hero's skill key orders the N-th own hero's slot first in an explorable
/// area; a repeat, a hero who is not there and an outpost send nothing.
/// Catches a key that reaches the wrong hero, and one that opens the Skills
/// window.
#[test]
fn a_heros_skill_key_toggles_its_priority() {
    const FIRST: u32 = 23;
    const SECOND: u32 = 24;
    const TARGET: u32 = 40;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    for hero in [FIRST, SECOND] {
        let bar = HotKeyBar::full(BuffAgentId(hero), SKILLS, [5; HOT_KEYS], 1);
        host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    }
    let heroes = [FIRST, SECOND];
    let order = |agent, slot: usize| {
        Some(SkillbarCommand::HeroPrioritize {
            agent: AgentId(agent),
            skill: eden_client::skillbar::SkillId(SKILLS[slot]),
            copy: 5,
            target: AgentId(TARGET),
        })
    };
    let mut key = |host: &mut SkillHost, action, repeat| {
        host.key(&mut tree, action, repeat, Some(TARGET), &heroes)
    };
    assert_eq!(key(&mut host, 0xE5, false), order(FIRST, 0));
    assert_eq!(key(&mut host, 0xEF, false), order(SECOND, 2));
    assert_eq!(key(&mut host, 0xE5, true), None, "a repeat");
    assert_eq!(key(&mut host, 0xF5, false), None, "no third hero");
    host.set_mission_map(Some(0));
    assert_eq!(key(&mut host, 0xE5, false), None, "an outpost");
}

/// The window's `92` (a removal) and `95` (a move into the emptied slot)
/// write the HUD bar as the client's one state does.
#[test]
fn the_window_edits_reach_the_hud_bar() {
    use eden_client::skillbar::SkillId;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(0));
    let agent = AgentId(AGENT);
    host.mirror(
        &mut tree,
        &[
            WorldRequest::Skill(SkillbarCommand::SetHotKey {
                agent,
                hot_key: 4,
                skill: SkillId::NONE,
                copy: 0,
            }),
            WorldRequest::Skill(SkillbarCommand::SwapHotKeysBlank {
                agent,
                skill: SkillId(1),
                copy: 0,
                empty_hot_key: 4,
            }),
        ],
    );
    let bar = host.state.bar(agent).expect("the bar");
    let skill = |i: usize| bar.slot(i).map(|s| s.skill);
    assert_eq!(skill(0), Some(SkillId::NONE));
    assert_eq!(skill(4), Some(SkillId(1)));
}

/// A skill row's tip takes the HUD bar's record, so for one owner rect it lands
/// where the bar's does; without a bar, the default record.
#[test]
fn skill_rows_take_the_bars_tip_record() {
    let mut tree = tree();
    let host = host(&mut tree, Some(0));
    let bar = host.bar.as_ref().expect("the bar is up");
    assert_eq!(host.tip_placement(), bar.tip_placement());
    let owner = eden_ui::game::Rect::new(300.0, 40.0, 200.0, 20.0);
    let size = [180.0, 90.0];
    let scale = *tree.scale();
    let place = |p| eden_ui::game::widgets::tooltip::place_on_screen(owner, size, &p, &scale);
    assert_eq!(place(host.tip_placement()), place(bar.tip_placement()));
    assert_eq!(
        SkillHost::default().tip_placement(),
        eden_ui::game::widgets::tooltip::TipPlacement::default()
    );
}

/// Catches the skill table asked only when an archive is set: a run with no
/// game install (Eden's own container) must still read the container's game
/// executable; and a missing exe must say why.
#[test]
fn the_skill_table_is_read_without_a_game_dat() {
    let container = std::path::PathBuf::from("eden-data/Gw-1.exe");
    let got = super::table_from(
        None,
        |dat| dat.is_none().then(|| container.clone()),
        |exe| Ok(exe.to_path_buf()),
    );
    assert_eq!(got, Ok(container));
    let missing = super::table_from(None, |_| None, |_| Ok(()));
    assert!(missing.is_err_and(|why| why.contains("no Gw.exe")));
}

/// With no controlled agent (an observer) the skill messages' broadcasts are
/// not kept: they have no bar to reach, and would otherwise grow for the
/// whole observed match. **Fails if** `sync` returns early leaving them.
#[test]
fn an_observer_keeps_no_skill_broadcasts() {
    const OTHER: u32 = 23;
    let mut tree = tree();
    let mut host = SkillHost::default();
    host.set_mission_map(Some(1));
    for _ in 0..3 {
        let bar = HotKeyBar::full(BuffAgentId(OTHER), SKILLS, [0; HOT_KEYS], 1);
        host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    }
    assert!(host.events.is_empty(), "{} kept", host.events.len());
}

/// Pref `HdUi` on: the HUD bar draws each skill's HD icon file; off, or a
/// skill with no HD file, the plain one.
#[test]
fn the_hd_icon_pref_picks_the_hd_icon_files() {
    use eden_client::skill::{SkillData, SkillRecord};
    use eden_client::skillbar::SkillId;
    use eden_ui::game::skillbar::slot::SkillSlot;
    let records = (0..10)
        .map(|id| SkillRecord {
            id: SkillId(id),
            icon_file_id: 1000 + id,
            // Skill 2 has no HD file.
            icon_file_id_hd: if id == 2 { 0 } else { 2000 + id },
            ..SkillRecord::default()
        })
        .collect();
    let mut tree = tree();
    let mut host = SkillHost::default();
    host.set_data(SkillData::from_parts(
        records,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ));
    host.set_mission_map(Some(0));
    host.set_controlled(&mut tree, Some(AGENT));
    let bar = HotKeyBar::full(BuffAgentId(AGENT), SKILLS, [0; HOT_KEYS], 1);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(bar)]);
    let icons = |host: &SkillHost, tree: &mut Tree| -> Vec<Option<u32>> {
        let slots = host.bar.as_ref().expect("the bar is up").slots;
        slots
            .iter()
            .map(|&f| {
                tree.control_mut::<SkillSlot>(f)
                    .and_then(|s| s.model().icon)
            })
            .take(2)
            .collect()
    };
    assert_eq!(icons(&host, &mut tree), [Some(1001), Some(1002)], "off");
    host.set_hd_ui(&mut tree, true);
    assert_eq!(icons(&host, &mut tree), [Some(2001), Some(1002)], "on");
    host.set_hd_ui(&mut tree, false);
    assert_eq!(
        icons(&host, &mut tree),
        [Some(1001), Some(1002)],
        "off again"
    );
}

/// The HUD slots carry the badge of the key bound to their skill use, empty
/// or not: `1`-`8` are cells 0-7; a slot whose skill use has no badgeable
/// key has none, and no binds give none. A rebind shows at once.
#[test]
fn the_hud_slots_carry_their_keys_badges() {
    use eden_client::keybinds::{KeyBinds, KeySlot, USE_SKILL_FIRST};
    use eden_ui::game::skillbar::slot::SkillSlot;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    let badges = |host: &SkillHost, tree: &mut Tree| -> Vec<Option<u32>> {
        let slots = host.bar.as_ref().expect("the bar is up").slots;
        slots
            .iter()
            .map(|&f| {
                tree.control_mut::<SkillSlot>(f)
                    .and_then(|s| s.model().key_badge)
            })
            .collect()
    };
    assert_eq!(badges(&host, &mut tree), [None; 8], "no binds");
    let mut binds = KeyBinds::unbound();
    for i in 0..7_u8 {
        let slot = KeySlot::new(0x31 + i).expect("a key");
        binds.set(slot, USE_SKILL_FIRST + u16::from(i));
    }
    host.set_key_badges(&mut tree, Some(&binds));
    let want: Vec<Option<u32>> = (0..7).map(Some).chain([None]).collect();
    assert_eq!(badges(&host, &mut tree), want, "8 has no key");
    binds.set(KeySlot::new(0x38).expect("a key"), USE_SKILL_FIRST + 7);
    host.set_key_badges(&mut tree, Some(&binds));
    assert_eq!(badges(&host, &mut tree)[7], Some(7), "the rebind");
}

/// The mobile interface turned on over an open bar: the same agent's slots
/// stand in the action cluster, and stay there on the next map type; a slot
/// press does what the HUD bar's does.
///
/// Fails when `set_cluster` keeps the old bar (no cluster).
#[test]
fn the_action_cluster_takes_the_bars_place() {
    use eden_client::ui_forms::UiForms;
    use eden_ui::game::mobile_hud::thumbs::ClusterForm;
    let mut text = String::from("[GmMobileActionCluster]\nDefSize=200, 125\n");
    for name in [
        "Skill1",
        "Skill2",
        "Skill3",
        "Skill4",
        "Skill5",
        "Skill6",
        "Skill7",
        "Skill8",
        "ActionButton",
        "SelectLeft",
        "SelectClosest",
        "SelectRight",
        "TapGutter1",
        "TapGutter2",
        "TapGutter3",
    ] {
        text += name;
        text += "=10, 10, 20, 20\n";
    }
    let form = ClusterForm::read(&UiForms::parse(text.as_bytes()).expect("parses"));
    let mut tree = tree();
    let mut host = host(&mut tree, Some(0));
    host.set_cluster(&mut tree, form.expect("whole"));
    for map in [0, 1, 0] {
        host.set_mission_map(Some(map));
        host.sync(&mut tree);
        let bar = host.bar.as_ref().expect("the bar is up");
        assert!(bar.cluster().is_some(), "map {map}");
        assert_eq!(bar.agent, AgentId(AGENT));
    }
    assert_eq!(
        press(&mut host, &mut tree, 3),
        BarPress::ToggleSkillsWindow(AGENT)
    );
}

/// Another instance: every bar of the last one goes, a hero's too, and the
/// new `218` opens the player's again on the same agent id. **Fails if** the
/// old state (its recharges) lives on under the new bar.
#[test]
fn a_new_instance_drops_every_bar() {
    const HERO: u32 = 23;
    let mut tree = tree();
    let mut host = host(&mut tree, Some(1));
    let full = |agent| HotKeyBar::full(BuffAgentId(agent), SKILLS, [0; HOT_KEYS], 1);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(full(HERO))]);
    host.instance_changed(&mut tree);
    assert!(host.bar.is_none());
    assert_eq!(host.bar_skills(HERO), None);
    assert_eq!(host.bar_skills(AGENT), None);
    host.pump(&mut tree, vec![SkillMessage::HotKeys(full(AGENT))]);
    assert!(host.bar.is_some(), "the new instance's bar");
    assert_eq!(host.bar_skills(HERO), None);
}
