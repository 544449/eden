use std::sync::Arc;

use eden_client::account_inv::gather::Gather;
use eden_client::agent_text::filter::MissionMap;
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::ui_strings::StringService;
use eden_client::{CharacterCard, CharacterName, PregameCharacters};
use eden_ui::game::dlg_msg::{SLOT_NO, SLOT_YES};
use eden_ui::game::test_support::stepped_tree;
use eden_ui::game::{Notify, Tree};

use crate::ui_flow::PlayedCard;
use crate::world_ui::account_inv::gather::{BUSY_NAME, PROMPT_NAME};
use crate::world_ui::{NameContext, WorldRequest, WorldUi};

/// Two invented characters; `playing` plays.
fn roster(playing: usize) -> PlayedCard {
    let mut r = PregameCharacters::from_login(0, 0, Vec::new());
    for name in ["Synthetic Alpha", "Synthetic Bravo"] {
        r.push(CharacterCard {
            name: CharacterName::new(name.to_owned()),
            error: 0,
            last_outpost: 449,
            campaign: 1,
            level: 20,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            primary_profession: 1,
            secondary_profession: 0,
            appearance_word: 0,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
        });
    }
    PlayedCard {
        roster: Arc::new(r),
        index: playing,
    }
}

/// A world in an outpost with `playing`'s character, the window on, the
/// button's switch `on`, and `scan` handed over.
fn world(playing: usize, on: bool, scan: Option<Gather>) -> WorldUi {
    let mut ui = WorldUi::default();
    ui.account_inv.set_character("Synthetic");
    ui.name_context = NameContext {
        map: Some(MissionMap::Outpost),
        ..NameContext::default()
    };
    ui.options
        .set_pref(PrefId::Eden(EdenPref::AccountInvWindow), 1);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::AccountInvGather), u32::from(on));
    ui.set_gather(Some(roster(playing)), scan);
    ui
}

fn frame(ui: &mut WorldUi, tree: &mut Tree) {
    let mut service = StringService::unavailable();
    ui.account_inv_frame(tree, &mut service);
}

/// The world's requests: the gather's slots, and whether anything else
/// went out.
fn gathers(ui: &mut WorldUi) -> (Vec<usize>, Vec<Gather>, usize) {
    let mut slots = Vec::new();
    let mut scans = Vec::new();
    let mut other = 0_usize;
    for r in ui.take_requests() {
        match r {
            WorldRequest::Gather { slot, scan } => {
                slots.push(slot);
                scans.push(*scan);
            }
            _ => other = other.saturating_add(1),
        }
    }
    (slots, scans, other)
}

/// The yes / no box's `slot` pressed.
fn answer(ui: &mut WorldUi, tree: &Tree, slot: u32) {
    let window = tree
        .find_child_by_name(tree.root(), PROMPT_NAME)
        .expect("the box");
    let button = tree.child(window, slot).expect("the button");
    assert!(ui.account_inv_notify(Notify::Activated(button)));
}

/// The window's button pressed; `false` when it has none.
fn press(ui: &mut WorldUi) -> bool {
    let Some(button) = ui
        .account_inv
        .window
        .as_ref()
        .and_then(eden_ui::game::skill_stats::SkillStatsWindow::button)
    else {
        return false;
    };
    ui.account_inv_notify(Notify::Activated(button))
}

/// Default off: no button, nothing asked, nothing sent. On: the press asks;
/// no sends nothing; yes writes the snapshot and asks the shell for the
/// other character once. Catches the switch ignored, the confirm skipped, or a
/// reroll without the snapshot written.
#[test]
fn gather_asks_first_and_switches_once_only_when_on() {
    let mut tree = stepped_tree([1280, 800]);
    let mut ui = world(0, false, None);
    for _ in 0..3 {
        frame(&mut ui, &mut tree);
    }
    assert!(!press(&mut ui), "no button while off");
    frame(&mut ui, &mut tree);
    assert_eq!(tree.find_child_by_name(tree.root(), PROMPT_NAME), None);
    assert_eq!(gathers(&mut ui), (Vec::new(), Vec::new(), 0));

    ui.options
        .set_pref(PrefId::Eden(EdenPref::AccountInvGather), 1);
    frame(&mut ui, &mut tree);
    assert!(press(&mut ui));
    frame(&mut ui, &mut tree);
    answer(&mut ui, &tree, SLOT_NO);
    frame(&mut ui, &mut tree);
    assert_eq!(tree.find_child_by_name(tree.root(), PROMPT_NAME), None);
    assert_eq!(gathers(&mut ui).0, Vec::<usize>::new(), "no");

    assert!(press(&mut ui));
    frame(&mut ui, &mut tree);
    answer(&mut ui, &tree, SLOT_YES);
    ui.account_inv.written = None;
    frame(&mut ui, &mut tree);
    assert!(
        ui.account_inv.written.is_some(),
        "written before the switch"
    );
    let (slots, scans, other) = gathers(&mut ui);
    assert_eq!((slots, other), (vec![1], 0));
    assert_eq!(scans.len(), 1);
    for _ in 0..3 {
        frame(&mut ui, &mut tree);
    }
    assert_eq!(gathers(&mut ui).0, Vec::<usize>::new(), "once");
    assert_eq!(tree.find_child_by_name(tree.root(), BUSY_NAME), None);
}

/// The next world continues the scan: nothing before its snapshot, then
/// back to the first character; that world ends it with the line and the
/// snapshot written. The shell drops a scan whose reroll was not played.
/// Catches a switch before the snapshot, a scan that never ends, or one kept
/// without its Play.
#[test]
fn gather_the_next_worlds_continue_and_the_last_one_ends() {
    let mut tree = stepped_tree([1280, 800]);
    let mut ui = world(0, true, None);
    // The window opens, then its button.
    frame(&mut ui, &mut tree);
    frame(&mut ui, &mut tree);
    assert!(press(&mut ui));
    frame(&mut ui, &mut tree);
    answer(&mut ui, &tree, SLOT_YES);
    frame(&mut ui, &mut tree);
    let scan = gathers(&mut ui).1.pop().expect("the scan");

    assert_eq!(WorldUi::gather_hand_off(Some(scan.clone()), false), None);
    let mut tree = stepped_tree([1280, 800]);
    let mut ui = world(1, true, WorldUi::gather_hand_off(Some(scan), true));
    frame(&mut ui, &mut tree);
    assert!(
        tree.find_child_by_name(tree.root(), BUSY_NAME).is_some(),
        "the busy box"
    );
    assert_eq!(gathers(&mut ui).0, Vec::<usize>::new(), "no snapshot yet");
    ui.account_inv.gather.captures = 1;
    frame(&mut ui, &mut tree);
    frame(&mut ui, &mut tree);
    let (slots, mut scans, _) = gathers(&mut ui);
    assert_eq!(slots, [0]);

    let mut tree = stepped_tree([1280, 800]);
    let mut ui = world(0, true, scans.pop());
    ui.account_inv.gather.captures = 1;
    ui.account_inv.written = None;
    for _ in 0..3 {
        frame(&mut ui, &mut tree);
    }
    assert_eq!(gathers(&mut ui), (Vec::new(), Vec::new(), 0));
    assert_eq!(
        ui.account_inv.gather.lines,
        [EdenText::AccountInvGatherDone]
    );
    assert!(ui.account_inv.written.is_some());
    assert!(!ui.account_inv.gather.running());
    assert_eq!(tree.find_child_by_name(tree.root(), BUSY_NAME), None);
}

/// Polls the mock `host` until a stage satisfies `want` (at most 20 s).
fn until(
    host: &crate::ui_flow::FlowHost,
    want: impl Fn(&eden_client::session::flow::FlowStage) -> bool,
) -> bool {
    use eden_client::session::flow::FlowUpdate;
    let began = std::time::Instant::now();
    while began.elapsed() < std::time::Duration::from_secs(20) {
        for update in host.drain() {
            if let FlowUpdate::Stage(stage) = update
                && want(&stage)
            {
                return true;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    false
}

/// Against the offline stand-in (the mock flow and server, no dial): the
/// scan over the demo roster, each switch as the shell and the screens make
/// it (`LeaveWorld` = `CtoS 8` → character select → `Play` =
/// the net client's character select), reaches every other character's world
/// once and ends back on the first one, within the stage clock at each
/// world; nothing else is sent. Catches a switch the mock flow does not
/// complete, or a character played twice or skipped.
#[test]
fn gather_switches_every_character_on_the_mock_flow() {
    use eden_client::session::flow::{FlowStage, LoginName};
    use eden_core::Password;
    use eden_ui::game::screens::PregameModel;

    use crate::ui_flow::{FlowCommand, FlowHost, FlowMode, MOCK_PASSWORD};

    let roster = PregameModel::demo().roster;
    let cards = roster.characters().len();
    assert!(cards >= 2, "a roster to switch through");
    let host = FlowHost::start(
        FlowMode::Mock {
            otp: false,
            accounts: 1,
        },
        &roster,
        crate::ui_flow::mock_map(),
    )
    .expect("the mock flow");
    host.send(FlowCommand::SignIn(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new(MOCK_PASSWORD.to_owned()),
    ));
    assert!(until(&host, |s| *s == FlowStage::CharSelect));
    host.send(FlowCommand::Play(0));
    assert!(until(&host, |s| matches!(s, FlowStage::InWorld(_))));

    let flags = |_| None;
    let mut scan =
        Gather::begin(roster.characters(), 0, &flags, std::time::Instant::now()).expect("a scan");
    let (mut playing, mut played, mut sent) = (0, Vec::new(), Vec::new());
    loop {
        let seen = eden_client::account_inv::gather::Seen {
            ready: true,
            playing: Some(playing),
            captured: true,
        };
        match scan.step(seen, std::time::Instant::now()) {
            Some(eden_client::account_inv::gather::Step::Switch(to)) => {
                sent.push("LeaveWorld");
                host.send(FlowCommand::LeaveWorld);
                assert!(until(&host, |s| *s == FlowStage::CharSelect), "the leave");
                sent.push("Play");
                host.send(FlowCommand::Play(to));
                assert!(
                    until(&host, |s| matches!(s, FlowStage::InWorld(_))),
                    "card {to}"
                );
                scan.arrived(std::time::Instant::now());
                played.push(to);
                playing = to;
            }
            Some(eden_client::account_inv::gather::Step::Done) => break,
            Some(eden_client::account_inv::gather::Step::TimedOut) => panic!("timed out"),
            None => {}
        }
    }
    let mut want: Vec<usize> = (1..cards)
        .rev()
        .filter(|&i| !roster.characters()[i].is_pvp)
        .collect();
    assert!(!want.is_empty(), "a character to switch to");
    want.push(0);
    assert_eq!(played, want);
    assert_eq!(sent.len(), 2 * want.len());
}

/// Retail (`EDEN_GAME_DAT`): GWCA's guild hall bit on the exe's zone rows is
/// exactly the rows Eden reads as guild halls (`kind == 4`), and some rows carry the `PvP` bits.
#[test]
#[ignore = "reads the retail exe (EDEN_GAME_DAT)"]
fn retail_guild_hall_and_pvp_bits_on_the_zone_rows() {
    use eden_client::account_inv::gather::{AREA_GUILD_HALL, AREA_PVP};
    let tables = crate::maps_hud::map_tables();
    assert!(!tables.zones.is_empty(), "EDEN_GAME_DAT");
    let mut halls = Vec::new();
    let mut bit = Vec::new();
    let mut pvp = Vec::new();
    for (m, z) in tables.zones.iter().enumerate() {
        if z.is_guild_hall() {
            halls.push(m);
        }
        if z.flags & AREA_GUILD_HALL != 0 {
            bit.push((m, z.kind));
        }
        if z.flags & AREA_PVP != 0 {
            pvp.push((m, z.kind));
        }
    }
    println!("kind 4: {halls:?}");
    println!("bit 0x800000 (map, kind): {bit:?}");
    println!("PvP bits (map, kind) {}: {pvp:?}", pvp.len());
    assert!(halls.iter().all(|m| bit.iter().any(|(b, _)| b == m)));
    assert!(!pvp.is_empty(), "PvP items gathered");
}

/// The busy box's Cancel stops the scan: nothing more is asked.
/// Catches a Cancel that leaves the scan running.
#[test]
fn gather_cancel_stops_the_scan() {
    let mut tree = stepped_tree([1280, 800]);
    let scan = Gather::begin(
        roster(1).roster.characters(),
        1,
        &|_| None,
        std::time::Instant::now(),
    );
    let mut ui = world(0, true, scan);
    frame(&mut ui, &mut tree);
    let window = tree
        .find_child_by_name(tree.root(), BUSY_NAME)
        .expect("the busy box");
    let cancel = tree.child(window, SLOT_NO).expect("Cancel");
    assert!(ui.account_inv_notify(Notify::Activated(cancel)));
    ui.account_inv.gather.captures = 1;
    for _ in 0..3 {
        frame(&mut ui, &mut tree);
    }
    assert_eq!(gathers(&mut ui), (Vec::new(), Vec::new(), 0));
    assert!(!ui.account_inv.gather.running());
}
