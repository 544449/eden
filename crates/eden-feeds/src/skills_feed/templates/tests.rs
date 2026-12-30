//! The skill summary's professions: which are in the error tags, and in
//! which dialog; the files Manage's two tabs act on.

use eden_client::skill::{SkillData, SkillFlags, SkillId, SkillRecord};
use eden_client::template::SkillTemplate;
use eden_client::template::apply::STORE_DIRS;
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::templates::{Entry, TYPE_EQUIPMENT, TYPE_SKILL, text};
use eden_ui::game::{
    FaceHeights, GameInput, Notify, Rect, ScaleInputs, TextSource, Tree, UiScale, UiScaleLevel,
    test_support,
};

use super::{Character, Own, TemplatesHost, skill_summary};

const WARRIOR: u8 = 1;
const RANGER: u8 = 2;
const MONK: u8 = 3;
/// A Monk's skill, and one of no profession.
const MONKS: u32 = 5;
const ANYONES: u32 = 6;
/// The Monk's skill's `PvP` version.
const MONKS_PVP: u32 = 7;
/// The Monk's skill's attribute, and none.
const HEALING: u8 = 13;
const NO_ATTRIBUTE: u8 = 0x33;
const AGENT: u32 = 11;
const HERO: u32 = 12;
const PAIR: u32 = 0x2ff;
/// The storage menu's values.
const CODE: u32 = 0;
const LOAD: u32 = 1;
const MANAGE: u32 = 2;
const SAVE: u32 = 3;

fn tree() -> Tree {
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 800],
    ))
}

fn data() -> SkillData {
    let records = (0..10)
        .map(|id| SkillRecord {
            id: SkillId(id),
            equip_type: 1,
            profession: if id == MONKS { MONK } else { 0 },
            icon_file_id: id.saturating_add(1000),
            pvp_alias: match id {
                MONKS => MONKS_PVP,
                MONKS_PVP => MONKS,
                _ => u32::MAX,
            },
            flags: SkillFlags(if id == MONKS_PVP {
                SkillFlags::PVP_ALIASED
            } else {
                0
            }),
            attribute: if id == MONKS || id == MONKS_PVP {
                HEALING
            } else {
                NO_ATTRIBUTE
            },
            ..SkillRecord::default()
        })
        .collect();
    SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new())
}

/// A Warrior / Monk template with `skill` on its bar.
fn template(skill: u32) -> SkillTemplate {
    SkillTemplate {
        primary: u32::from(WARRIOR),
        secondary: u32::from(MONK),
        skills: [skill, 0, 0, 0, 0, 0, 0, 0],
        ..SkillTemplate::default()
    }
}

/// The player in an outpost, with these secondaries unlocked.
fn who(primary: u8, secondaries: &[u8]) -> Character {
    let secondary_bits = secondaries.iter().fold(0, |bits, &p| bits | 1 << p);
    Character {
        observer: false,
        agent: AGENT,
        controlled: AGENT,
        map: 0,
        prebuilt: false,
        primary,
        secondary_bits,
        own: (primary, secondary_bits),
    }
}

fn name(profession: u8) -> u32 {
    eden_client::labels::profession_string_id(profession).expect("a profession")
}

/// Another primary and a locked secondary are in the tags, each by itself;
/// a hero's secondary is not looked at; an observer sees no tags; another
/// map alone tags nothing. **Fails if** one refusal colours both names.
#[test]
fn each_profession_is_tagged_for_its_own_refusal() {
    let data = data();
    let shown = |who, skill| skill_summary(&template(skill), &data, who);
    let pair = |warned| {
        Some(StringKey::Warned {
            id: Some(PAIR),
            strs: [name(WARRIOR), name(MONK)],
            warned,
        })
    };
    let plain = StringKey::nested(PAIR, &[name(WARRIOR), name(MONK)]);
    let ranger = who(RANGER, &[]);
    assert_eq!(shown(Some(who(WARRIOR, &[MONK])), MONKS), plain);
    assert_eq!(
        shown(Some(who(RANGER, &[MONK])), MONKS),
        pair([true, false])
    );
    assert_eq!(shown(Some(who(WARRIOR, &[])), MONKS), pair([false, true]));
    assert_eq!(shown(Some(ranger), MONKS), pair([true, true]));
    let hero = Character {
        agent: HERO,
        ..ranger
    };
    assert_eq!(shown(Some(hero), MONKS), pair([true, false]));
    let observer = Character {
        observer: true,
        ..ranger
    };
    assert_eq!(shown(Some(observer), MONKS), plain);
    let away = Character {
        map: 1,
        ..who(WARRIOR, &[MONK])
    };
    assert_eq!(shown(Some(away), MONKS), plain);
    assert_eq!(shown(None, MONKS), plain);
    // A secondary nothing needs is not named.
    let alone = |id| Some(StringKey::Id(name(id)));
    assert_eq!(shown(Some(who(WARRIOR, &[])), ANYONES), alone(WARRIOR));
    assert_eq!(
        shown(Some(ranger), ANYONES),
        Some(StringKey::Warned {
            id: None,
            strs: [name(WARRIOR); 2],
            warned: [true, false],
        })
    );
}

/// Load and Code judge for their agent; Save, Manage and a Code opened on
/// given data judge for nobody, and the next plain Code judges again.
/// **Fails if** a build looked at from a chat link turns red.
#[test]
fn only_load_and_the_agents_own_code_are_judged() {
    let mut tree = tree();
    let mut host = TemplatesHost::default();
    host.set_data(data());
    let ranger = who(RANGER, &[]);
    let mut judged = |value, own: Own<'_>| {
        host.open(&mut tree, value, TYPE_SKILL, ranger, own, None);
        host.judged(ranger).map(|w| w.agent)
    };
    let code = eden_client::template::encode_skill(&template(MONKS));
    let given = Own::Given {
        code: &code,
        name: &[],
    };
    assert_eq!(judged(CODE, given), None);
    assert_eq!(judged(CODE, Own::Agent(None)), Some(AGENT));
    assert_eq!(judged(LOAD, Own::Agent(None)), Some(AGENT));
    assert_eq!(judged(SAVE, Own::Agent(None)), None);
    assert_eq!(judged(MANAGE, Own::Agent(None)), None);
}

/// Sends `notify` to the open dialog, which takes it.
fn send(host: &mut TemplatesHost, tree: &mut Tree, notify: Notify) {
    let who = who(WARRIOR, &[]);
    let said = host.notify(tree, notify, &data(), who, &|_| None);
    assert_eq!(said, Ok(None), "{notify:?}");
}

/// Presses the button labelled `label`.
fn press(host: &mut TemplatesHost, tree: &mut Tree, label: u32) {
    let button = eden_ui::game::inspect::snapshot(tree)
        .rows
        .iter()
        .find(|r| r.text == TextSource::Authored(label))
        .map(|r| r.id)
        .expect("the button");
    send(host, tree, Notify::Activated(button));
}

/// Presses `template_type`'s tab.
fn turn(host: &mut TemplatesHost, tree: &mut Tree, template_type: u32) {
    let tab = host.dialog.as_ref().and_then(|d| d.tab(template_type));
    send(host, tree, Notify::CheckedOn(tab.expect("the tab")));
}

/// Manage's Delete and folders act on the tab shown, whichever type the
/// dialog was opened for, and each tab comes back with its own folder and
/// chosen template; a rename open over it goes with its tab. All names are
/// invented. **Fails if** an action still reads the type at the open (the
/// other type's file of the same name is deleted), or the tabs share a
/// folder.
#[test]
fn manage_acts_on_the_shown_tabs_files() {
    let root = std::env::temp_dir().join(format!("eden-template-tabs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let [skills, equipment] = STORE_DIRS.map(|dir| root.join(dir));
    for dir in [&skills, &equipment] {
        std::fs::create_dir_all(dir.join("Sub")).expect("the folders");
        for file in ["Same.txt", "Sub/Same.txt"] {
            std::fs::write(dir.join(file), b"invented").expect("a file");
        }
    }
    let there = || {
        [&skills, &equipment]
            .map(|dir| ["Same.txt", "Sub/Same.txt"].map(|file| dir.join(file).is_file()))
    };
    let entry = |name: &str, directory| Entry {
        name: name.encode_utf16().collect(),
        directory,
    };
    let same = entry("Same", false);
    let choose = |host: &mut TemplatesHost, tree: &mut Tree, e: &Entry| {
        let d = host.dialog.as_mut().expect("open");
        d.choose(tree, e);
        assert_eq!(d.chosen(), Some(e));
    };
    let chosen = |host: &TemplatesHost| host.dialog.as_ref().and_then(|d| d.chosen().cloned());

    let mut tree = tree();
    let mut host = TemplatesHost {
        root: Some(root.clone()),
        ..TemplatesHost::default()
    };
    let who = who(WARRIOR, &[]);
    let own = Own::Agent(None);
    host.open(&mut tree, MANAGE, TYPE_SKILL, who, own, None);
    assert_eq!(host.directory().as_ref(), Some(&skills));
    choose(&mut host, &mut tree, &entry("Sub", true));
    press(&mut host, &mut tree, text::OPEN);
    assert_eq!(host.directory(), Some(skills.join("Sub")));
    choose(&mut host, &mut tree, &same);
    press(&mut host, &mut tree, text::RENAME);
    assert!(host.rename.is_some());

    turn(&mut host, &mut tree, TYPE_EQUIPMENT);
    assert!(host.rename.is_none(), "the rename was the other tab's");
    assert_eq!(host.directory().as_ref(), Some(&equipment));
    assert_eq!(chosen(&host), None);
    choose(&mut host, &mut tree, &same);
    press(&mut host, &mut tree, text::DELETE);
    assert_eq!(there(), [[true, true], [false, true]]);

    turn(&mut host, &mut tree, TYPE_SKILL);
    assert_eq!(host.directory(), Some(skills.join("Sub")));
    assert_eq!(chosen(&host).as_ref(), Some(&same));
    press(&mut host, &mut tree, text::DELETE);
    assert_eq!(there(), [[true, false], [false, true]]);

    // Opened for equipment, turned to skills: the same the other way.
    host.open(&mut tree, MANAGE, TYPE_EQUIPMENT, who, own, None);
    assert_eq!(host.directory().as_ref(), Some(&equipment));
    turn(&mut host, &mut tree, TYPE_SKILL);
    assert_eq!(host.directory().as_ref(), Some(&skills), "the top folder");
    choose(&mut host, &mut tree, &same);
    press(&mut host, &mut tree, text::DELETE);
    assert_eq!(there(), [[false, false], [false, true]]);
    let _ = std::fs::remove_dir_all(&root);
}

/// A Code dialog opened on a hero loads for the player, so a Warrior's code
/// is judged by the player's own professions, not by the Monk hero's.
/// **Fails if** the hero's go along: Load is grey for it, and active for a
/// Monk's code.
#[test]
fn a_heros_code_dialog_judges_for_the_player() {
    use eden_ui::game::inspect::{self, Enabled};

    let mut tree = tree();
    let mut host = crate::skills_feed::SkillsHost {
        data: Some(data()),
        ..Default::default()
    };
    host.set_mission_map(Some(0));
    let professions = |a| Some(if a == HERO { (MONK, 0) } else { (WARRIOR, 0) });
    host.set_posse(Some(AGENT), vec![HERO], professions);
    host.shown = Some(HERO);
    let loads = |tree: &Tree| {
        inspect::snapshot(tree)
            .rows
            .iter()
            .any(|r| r.text == TextSource::Authored(text::LOAD) && r.enabled == Enabled::On)
    };
    for (primary, may) in [(WARRIOR, true), (MONK, false)] {
        let build = SkillTemplate {
            primary: u32::from(primary),
            skills: [ANYONES, 0, 0, 0, 0, 0, 0, 0],
            ..SkillTemplate::default()
        };
        host.open_templates(&mut tree, CODE, TYPE_SKILL);
        assert_eq!(host.templates.agent(), Some(HERO));
        let who = host.dialog_character();
        host.templates.skill = Some(build);
        host.templates.code_buttons(&mut tree, &data(), who);
        assert_eq!(loads(&tree), may, "profession {primary}");
        let code = eden_client::template::encode_skill(&build);
        let (loaded, change) = host.templates.load(&code, &data(), who.player());
        assert_eq!(loaded, may, "profession {primary}");
        assert_eq!(change.map(|c| c.agent), may.then_some(AGENT));
    }
}

/// The icon under the pointer: its skill at the rank the TEMPLATE gives its
/// attribute, 0 for a skill without one; nothing over an empty slot, nor
/// once the dialog is gone. **Fails if** the tip takes the character's rank,
/// or an empty slot shows one.
#[test]
fn a_hovered_icon_is_described_at_the_templates_own_rank() {
    let mut tree = tree();
    let mut res = test_support::resources();
    let mut service = StringService::unavailable();
    let mut host = TemplatesHost::default();
    host.set_data(data());
    let mut t = template(MONKS);
    t.skills[1] = ANYONES;
    t.attribute_count = 2;
    t.attributes[..2].copy_from_slice(&[17, u32::from(HEALING)]);
    t.ranks[..2].copy_from_slice(&[9, 12]);
    let own = Own::Agent(Some(t));
    host.open(&mut tree, CODE, TYPE_SKILL, who(WARRIOR, &[]), own, None);
    host.compose(&mut tree, res.strings(), &mut service);
    let window = host.dialog.as_ref().expect("open").window();
    let area = tree.abs_rect(window).expect("the window");
    // Down the window over each icon's column: what the pointer finds.
    let mut found = |x: f32, host: &mut TemplatesHost, tree: &mut Tree| {
        let mut out = Vec::new();
        let mut y = area.y;
        while y < area.bottom() {
            let p = tree.scale().to_device(Rect::new(x, y, 0.0, 0.0));
            let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
            host.compose(tree, res.strings(), &mut service);
            out.extend(host.hovered_skill());
            y += 4.0;
        }
        out.dedup();
        out
    };
    let first = found(area.x + 20.0, &mut host, &mut tree);
    let [(skill, rank, icon)] = first[..] else {
        panic!("not one icon: {first:?}");
    };
    assert_eq!((skill, rank), (SkillId(MONKS), 12));
    let second = found(icon.x + icon.w * 1.5, &mut host, &mut tree);
    let second: Vec<_> = second.iter().map(|&(s, r, _)| (s, r)).collect();
    assert_eq!(second, [(SkillId(ANYONES), 0)]);
    assert_eq!(
        found(icon.x + icon.w * 2.5, &mut host, &mut tree),
        [],
        "an empty slot"
    );
    let _ = found(icon.x + 1.0, &mut host, &mut tree);
    let p = tree
        .scale()
        .to_device(Rect::new(icon.x + 2.0, icon.y + 2.0, 0.0, 0.0));
    let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
    host.compose(&mut tree, res.strings(), &mut StringService::unavailable());
    assert!(host.hovered_skill().is_some());
    host.close(&mut tree);
    host.compose(&mut tree, res.strings(), &mut StringService::unavailable());
    assert_eq!(host.hovered_skill(), None, "closed");
}

/// On a `PvP` map the preview shows the `PvP` version, its icon too, and the
/// code and what Save keeps stay the plain skill's. **Fails if** the version
/// gets into the code.
#[test]
fn a_pvp_map_shows_the_pvp_version_and_keeps_the_code() {
    let t = template(MONKS);
    let code = eden_client::template::encode_skill(&t);
    for (pvp, want) in [(false, MONKS), (true, MONKS_PVP)] {
        let mut tree = tree();
        let mut host = TemplatesHost::default();
        host.set_data(data());
        host.set_pvp_versions(pvp);
        let own = Own::Agent(Some(t));
        host.open(&mut tree, CODE, TYPE_SKILL, who(WARRIOR, &[]), own, None);
        let shown = host.shown_skill.expect("shown").skills;
        assert_eq!(shown[..2], [want, 0], "PvP map: {pvp}");
        let icon = super::summary_bar(&shown, &data())[0].icon;
        assert_eq!(icon, Some(1000 + want));
        let d = host.dialog.as_ref().expect("open");
        assert_eq!(d.code(&mut tree), code);
        assert_eq!(host.skill, Some(t));
    }
}

/// A dialog opened on a given template shows that template's name over its bar,
/// and nothing of the player's own name, even when that comes later; a name
/// typed after the open does not change it. **Fails if** the heading is the
/// player's, or none.
#[test]
fn a_given_template_is_headed_by_its_own_name() {
    let mut tree = tree();
    let mut host = TemplatesHost::default();
    host.set_data(data());
    let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let code = eden_client::template::encode_skill(&template(ANYONES));
    let own = Own::Given {
        code: &code,
        name: &units("A Given Bar"),
    };
    let player = eden_client::agent_text::names::literal_name("Player").expect("a name");
    host.open(
        &mut tree,
        CODE,
        TYPE_SKILL,
        who(WARRIOR, &[MONK]),
        own,
        Some(&player),
    );
    host.name_agent(AGENT, &player);
    assert_eq!(host.shown(), Some((TYPE_SKILL, true, false)));
    assert!(host.pending_header.is_none() && host.pending_name.is_none());
    let d = host.dialog.as_ref().expect("the dialog");
    d.set_name(&mut tree, &units("Another"));
    host.set_data_from_code(&mut tree, &data(), who(WARRIOR, &[MONK]));
    let d = host.dialog.as_ref().expect("the dialog");
    assert_eq!(d.heading(&mut tree).as_deref(), Some("A Given Bar"));
}
