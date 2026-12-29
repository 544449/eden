use super::*;
use crate::world_ui::test_support::plain_1280x800 as tree;
use eden_client::feat_board::FeatRow;
use eden_link::kinds::EncodedText;

fn answer(feat: u32) -> ItemMessage {
    ItemMessage::InteractUi {
        agent: 5,
        kind: INTERACT_FEAT,
        flags: feat,
    }
}

/// `402` for `(feat, cycle 0)` slot `index`: a literal-coded name.
fn entry(feat: u16, index: u8) -> ItemMessage {
    let mut name = vec![0x108, 0x107];
    name.extend("Team".encode_utf16());
    name.push(0x1);
    ItemMessage::Mission(MissionMessage::FeatEntry {
        feat,
        bytes: [0, 0, index],
        value: 100_u32.saturating_sub(u32::from(index)),
        name: EncodedText(name),
        entries: Vec::new(),
    })
}

/// Kind 2 opens the board on its feat and asks for cycle 0 (`CtoS 141`);
/// the batch and its finalize fill the page; a tab press asks for its cycle;
/// the close box shuts it.
///
/// Fails without the request on open.
#[test]
fn kind_2_opens_the_board_and_asks_for_the_active_cycle() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut host = FeatBoardHost::default();
    host.pump(&answer(3));
    host.frame(&mut tree, &mut service);
    assert!(host.is_open());
    assert_eq!(
        host.take_orders(),
        [GameOrder::FeatRequest { feat: 3, cycle: 0 }]
    );
    for i in 0..4 {
        host.pump(&entry(3, i));
    }
    host.pump(&ItemMessage::Mission(MissionMessage::FeatFinalize {
        feat: 3,
        flag: 0,
    }));
    host.frame(&mut tree, &mut service);
    let w = host.window.as_ref().expect("open");
    assert_eq!(w.row_frames(0).len(), 4, "the batch fills cycle 0");
    // Another feat's batch leaves the board alone.
    host.pump(&entry(4, 0));
    host.pump(&ItemMessage::Mission(MissionMessage::FeatFinalize {
        feat: 4,
        flag: 0,
    }));
    host.frame(&mut tree, &mut service);
    let w = host.window.as_ref().expect("open");
    assert_eq!(w.row_frames(0).len(), 4);
    let (window, tab) = (w.window, w.tab(1).expect("tab 1"));
    assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
    assert!(host.on_notify(&mut tree, Notify::Activated(tab)));
    assert_eq!(
        host.take_orders(),
        [GameOrder::FeatRequest { feat: 3, cycle: 1 }],
        "a tab change asks for its cycle"
    );
    assert!(host.on_notify(&mut tree, Notify::CloseClicked(window)));
    assert!(!host.is_open());
    host.frame(&mut tree, &mut service);
    assert_eq!(service.wires(), 0, "the names' handles go with the board");
}

/// A fresh batch is shown again without asking (`now − time ≤ 59999`); a
/// map load closes the board (the game view's children go) and clears the
/// table, so the next answer asks.
/// Fails when a map load does not close the board.
#[test]
fn a_fresh_batch_is_not_asked_again_and_a_map_load_clears_it() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut host = FeatBoardHost::default();
    host.pump(&entry(3, 0));
    host.pump(&ItemMessage::Mission(MissionMessage::FeatFinalize {
        feat: 3,
        flag: 0,
    }));
    host.pump(&answer(3));
    host.frame(&mut tree, &mut service);
    assert!(host.take_orders().is_empty(), "cached: nothing sent");
    assert_eq!(host.window.as_ref().expect("open").row_frames(0).len(), 1);
    host.map_loaded();
    host.frame(&mut tree, &mut service);
    assert!(!host.is_open(), "a map load closes the board");
    host.pump(&answer(3));
    host.frame(&mut tree, &mut service);
    assert_eq!(
        host.take_orders(),
        [GameOrder::FeatRequest { feat: 3, cycle: 0 }]
    );
}

/// A feat past the client's list opens nothing.
#[test]
fn a_feat_past_the_list_opens_nothing() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut host = FeatBoardHost::default();
    host.pump(&answer(13));
    host.frame(&mut tree, &mut service);
    assert!(!host.is_open());
    assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
}

/// A row of type ≠ 0 carries the detail frame's tip: the summary
/// (`0x84f2` over the cycle's name, the rank text and the score) and its
/// members as literals; a type 0 row has none.
///
/// Fails when every row gets a tip (no `kind != 0` test).
#[test]
fn a_party_row_carries_its_member_tip() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut host = FeatBoardHost::default();
    host.set_mission_name(Some(0x100));
    host.pump(&entry(3, 0));
    let member = |s: &str| EncodedText(s.encode_utf16().collect());
    host.pump(&ItemMessage::Mission(MissionMessage::FeatEntry {
        feat: 3,
        bytes: [1, 0, 1],
        value: 50,
        name: EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
        entries: vec![member("A"), member("B")],
    }));
    host.pump(&ItemMessage::Mission(MissionMessage::FeatFinalize {
        feat: 3,
        flag: 0,
    }));
    host.pump(&answer(3));
    host.frame(&mut tree, &mut service);
    let w = host.window.as_ref().expect("open");
    let frames = w.row_frames(0);
    let tip = |tree: &mut Tree, i: usize| {
        let row = frames[i][0].expect("row");
        tree.control_mut::<eden_ui::game::feat_board::FeatRowFrame>(row)
            .expect("row frame")
            .tip
            .clone()
    };
    assert!(tip(&mut tree, 0).is_none(), "type 0: no tip");
    let t = tip(&mut tree, 1).expect("type 1: a tip");
    assert_eq!(t.mission, Some(StringKey::Id(0x100)));
    assert!(matches!(t.summary, StringKey::Wire(_)));
    assert_eq!(t.members.len(), 2);
    let (summary, members) = tip_texts(
        0,
        1,
        &FeatRow {
            kind: 1,
            score: 50,
            name: Vec::new(),
            members: vec![vec![0x41]],
        },
    )
    .expect("encodes");
    assert_eq!(members.len(), 1);
    assert_ne!(summary.redacted_words(), "");
}

/// The shot page lists its invented rows from the cache.
#[test]
fn the_feat_shot_page_lists_its_rows() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut host = FeatBoardHost::default();
    host.open_shot();
    host.frame(&mut tree, &mut service);
    assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
    assert_eq!(
        host.window.as_ref().expect("open").row_frames(0).len(),
        usize::from(SHOT_ROWS)
    );
    host.close_shot(&mut tree);
    host.frame(&mut tree, &mut service);
    assert_eq!(service.wires(), 0);
}
