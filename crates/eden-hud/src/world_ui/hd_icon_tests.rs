//! The skill icons of Eden's own windows follow the pref `HdUi`.

use eden_client::options::{EdenPref, PrefId, flag};
use eden_client::skill::{SkillData, SkillId, SkillRecord};
use eden_client::ui_strings::StringService;
use eden_link::game::{BuffAgentId, BuffMessage, HOT_KEYS, HotKeyBar, SkillMessage};
use eden_ui::game::{Resources, Tree};

use super::WorldUi;
use eden_feeds::chat_feed::Sinks;

/// An invented controlled agent.
const AGENT: u32 = 11;
/// A bond of the Bonds widget (Balthazar's Spirit).
const BOND: u32 = 242;
const SKILLS: u32 = 3500;
/// A skill's icon file is its id past these.
const PLAIN: u32 = 10_000_000;
const HD: u32 = 20_000_000;

/// The Codex Arena's pool: the number the server sends is kept in the options
/// (its battles are other maps), and the pool drawn from it, with the
/// player's profession, is what the skill rules get, but only in a sealed
/// mission. Fails if the number is not kept or the pool leaks to other maps.
#[test]
fn the_servers_number_opens_the_pool_in_a_sealed_mission() {
    use eden_client::options::value::SEALED_SEED;
    use eden_client::skillbar::view::MissionFacts;
    const SEED: u32 = 0x1234;
    let mut tree = eden_ui::game::test_support::tree([1280, 960]);
    let mut ui = WorldUi::default();
    let seal = SkillMessage::InventorySetSeal {
        agent: BuffAgentId(AGENT),
        seed: SEED,
    };
    ui.pump_skills(vec![seal], &mut tree);
    assert_eq!(ui.options.prefs().get(PrefId::Value(SEALED_SEED)), SEED);
    let deck: eden_client::skillbar::sealed::SealedDeck = [SkillId(5)].into_iter().collect();
    ui.sealed = Some((SEED, Some(std::sync::Arc::new(deck))));
    assert_eq!(ui.skill_facts().deck, None, "another map");
    ui.set_skill_place(MissionFacts {
        sealed: true,
        ..MissionFacts::default()
    });
    let drawn = ui.skill_facts().deck.expect("the pool");
    assert!(drawn.contains(SkillId(5)) && !drawn.contains(SkillId(6)));
}

type Step = fn(&mut WorldUi, &mut Tree, &mut Resources);

fn on(ui: &mut WorldUi, pref: EdenPref) {
    ui.options.set_pref(PrefId::Eden(pref), 1);
}

fn open_bonds(ui: &mut WorldUi, tree: &mut Tree, _: &mut Resources) {
    on(ui, EdenPref::Bonds);
    // Over the bars, so on the screen wherever the party window opens.
    on(ui, EdenPref::BondsOverlayParty);
    ui.party_host
        .pump(tree, eden_feeds::party_feed::mock_party(AGENT));
    let mut skills = [0; HOT_KEYS];
    skills[0] = BOND;
    let bar = HotKeyBar::full(BuffAgentId(AGENT), skills, [0; HOT_KEYS], 1);
    ui.skill_host.pump(tree, vec![SkillMessage::HotKeys(bar)]);
    let bond = BuffMessage::SourceAdd {
        agent: BuffAgentId(AGENT),
        target: BuffAgentId(AGENT),
        skill: u16::try_from(BOND).expect("small"),
        value: 0,
        buff_id: 1,
    };
    ui.effect_host
        .pump_upkeep(tree, None, ui.skill_host.data(), &[bond]);
    assert!(ui.party_host.bar_rects(tree).iter().any(|b| b.0 == AGENT));
    assert!(ui.skill_host.bar_skill_ids(AGENT).contains(&BOND));
    assert_ne!(ui.effect_host.buffs_of(AGENT), []);
}

fn bonds(ui: &mut WorldUi, tree: &mut Tree, res: &mut Resources) {
    let mut service = StringService::unavailable();
    let mut sink = Sinks {
        service: &mut service,
        strings: res.strings(),
    };
    ui.qol_lists(tree, &mut sink, None);
}

fn open_picker(ui: &mut WorldUi, tree: &mut Tree, _: &mut Resources) {
    let folder = std::env::temp_dir().join(format!("eden-hd-icons-{}", std::process::id()));
    ui.pick_test_skills(tree, folder);
}

/// The Skill List, the Bonds widget and a playbook's skill picker draw the HD
/// icons while `HdUi` is on and the plain ones while it is off, also when it
/// changes with the window open. The Completion window's test is its own.
///
/// Fails when one of them calls `icon_file_id(.., false, ..)`, or leaves its
/// open window as it was.
#[test]
fn edens_own_windows_follow_the_hd_icon_pref() {
    let records = (0..SKILLS)
        .map(|id| SkillRecord {
            id: SkillId(id),
            profession: 1,
            icon_file_id: PLAIN + id,
            icon_file_id_hd: HD + id,
            ..SkillRecord::default()
        })
        .collect();
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    let windows: [(&str, Step, Step); 3] = [
        (
            "skill list",
            |ui, _, _| on(ui, EdenPref::SkillListWindow),
            |ui, tree, _| ui.skill_list_frame(tree),
        ),
        ("bonds", open_bonds, bonds),
        ("skill picker", open_picker, |ui, tree, _| {
            ui.playbook_frame(tree);
        }),
    ];
    for (name, open, frame) in windows {
        let mut tree = eden_ui::game::test_support::tree([1280, 960]);
        let mut ui = WorldUi::default();
        ui.skill_host.set_data(data.clone());
        open(
            &mut ui,
            &mut tree,
            &mut eden_ui::game::test_support::resources(),
        );
        for hd in [true, false, true] {
            ui.options
                .set_pref(PrefId::Flag(flag::HD_UI), u32::from(hd));
            let mut res = eden_ui::game::test_support::resources();
            frame(&mut ui, &mut tree, &mut res);
            let _ = tree.paint_text_inks(&mut res);
            let drawn = |base| (0..SKILLS).any(|id| res.image_registered(base + id));
            assert_eq!([drawn(PLAIN), drawn(HD)], [!hd, hd], "{name}, HD {hd}");
        }
    }
}
