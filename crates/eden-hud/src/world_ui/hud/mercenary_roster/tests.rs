//! The mercenary roster's host: kind 4 opens it, every control but Register
//! and a matching Delete sends nothing, and the switch off sends nothing at
//! all.

use eden_client::game_order::GameOrder;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_network::game::typed::{HERO_MERCENARY_WORDS, HeroData, HeroMercenary, PlayerName};
use eden_ui::game::Tree;
use eden_ui::game::mercenary_roster::MercNotify;

use super::{FIRST_MERC_HERO, INTERACT_MERC, MercHost, SLOT_FEATURES};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// A Warrior's appearance word (the Armory restyle tests').
const WARRIOR: u32 = 0x10_0000;
/// Invented names.
const MERC: &str = "Ab Cd";
const OWN: &str = "Ef Gh";

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `116` for slot 0 named [`MERC`], with the armour words `a` and `b`.
fn merc_row(a: [u32; HERO_MERCENARY_WORDS], b: [u32; HERO_MERCENARY_WORDS]) -> ItemMessage {
    let name = MERC.encode_utf16().chain([0]).collect();
    ItemMessage::HeroData(HeroData {
        hero: FIRST_MERC_HERO,
        level: 20,
        primary: 1,
        secondary: 0,
        word_14: 0,
        word_18: 0,
        skills: Vec::new(),
        byte_1c: 0,
        flag: 0,
        mercenary: Some(HeroMercenary {
            id: WARRIOR,
            a,
            b,
            name: PlayerName(name),
        }),
    })
}

/// Opened with three slots, slot 0 registered (and picked).
fn opened(live: bool) -> (Tree, MercHost) {
    let mut t = tree();
    let mut h = MercHost::new(live);
    let own = units(OWN);
    h.set_own(Some((WARRIOR, &own)));
    h.pump(&ItemMessage::Account(MiscMessage::AccountFeature {
        feature: u16::try_from(SLOT_FEATURES[0]).unwrap_or(0),
        values: [3, 0],
    }));
    h.pump(&merc_row(
        [0; HERO_MERCENARY_WORDS],
        [0; HERO_MERCENARY_WORDS],
    ));
    h.pump(&ItemMessage::InteractUi {
        agent: 7,
        kind: INTERACT_MERC,
        flags: 0,
    });
    h.frame(&mut t, None);
    (t, h)
}

fn type_text(t: &mut Tree, s: &str) {
    for ch in s.chars() {
        let _ = t.text(ch);
    }
}

/// Kind 4 opens the window; picks, both arrows, Remove's press (the box),
/// a wrong name, the box's Cancel and Cancel all send nothing.
///
/// Fails when Remove's press pushes the order.
#[test]
fn the_roster_sends_nothing_but_its_two_presses() {
    let (mut t, mut h) = opened(true);
    assert!(h.is_open(), "kind 4 opens it");
    for n in [
        MercNotify::Pick(1),
        MercNotify::Personality(true),
        MercNotify::Personality(false),
        MercNotify::Pick(0),
        MercNotify::Remove,
        MercNotify::DeleteTyped,
        MercNotify::DeleteConfirm,
        MercNotify::Remove,
        MercNotify::DeleteCancel,
        MercNotify::Close,
    ] {
        h.apply(&mut t, n);
        h.frame(&mut t, None);
        assert!(h.take_orders().is_empty(), "{n:?}");
    }
}

/// Register on a free slot sends `(28 + slot, personality + 1)` once.
#[test]
fn register_sends_the_slot_and_personality() {
    let (mut t, mut h) = opened(true);
    h.apply(&mut t, MercNotify::Pick(1));
    h.apply(&mut t, MercNotify::Personality(true));
    h.apply(&mut t, MercNotify::Register);
    assert_eq!(
        h.take_orders(),
        [GameOrder::SetMercenaryHero {
            hero: FIRST_MERC_HERO + 1,
            value: 2
        }]
    );
    // The slot now holds the player: a second press sends nothing.
    h.apply(&mut t, MercNotify::Register);
    assert_eq!(h.take_orders(), Vec::new());
}

/// Remove sends `(hero, 0)` only after the typed name matches.
///
/// Fails without the guard at Delete.
#[test]
fn remove_sends_only_after_the_typed_name() {
    let (mut t, mut h) = opened(true);
    h.apply(&mut t, MercNotify::Remove);
    type_text(&mut t, "Ab");
    h.apply(&mut t, MercNotify::DeleteConfirm);
    assert!(h.take_orders().is_empty(), "a wrong name sends nothing");
    h.apply(&mut t, MercNotify::Remove);
    type_text(&mut t, MERC);
    h.apply(&mut t, MercNotify::DeleteTyped);
    h.apply(&mut t, MercNotify::DeleteConfirm);
    assert_eq!(
        h.take_orders(),
        [GameOrder::SetMercenaryHero {
            hero: FIRST_MERC_HERO,
            value: 0
        }]
    );
}

/// With the switch off (not the mock) Register and Remove show the plain
/// message and nothing is ever sent; Remove opens no box.
///
/// Fails when the switch is ignored.
#[test]
fn switched_off_nothing_is_sent() {
    let (mut t, mut h) = opened(false);
    h.apply(&mut t, MercNotify::Pick(1));
    h.apply(&mut t, MercNotify::Register);
    assert!(h.note.is_some(), "the plain message");
    h.apply(&mut t, MercNotify::Pick(0));
    h.apply(&mut t, MercNotify::Remove);
    assert!(
        h.window.as_ref().is_some_and(|w| w.delete.is_none()),
        "no delete box"
    );
    h.remove();
    assert_eq!(h.take_orders(), Vec::new());
}

/// A registered slot's doll wears its hero row's pieces: each non-zero
/// word's low half, in its high half's material (0: `0x2b`), dyed by the
/// matching colour word; the free slot shows the player (no pieces).
///
/// Fails without the default material.
#[test]
fn a_registered_slot_wears_its_hero_row_armour() {
    use eden_client::{PieceDye, WornPiece};
    let (mut t, mut h) = opened(true);
    h.pump(&merc_row(
        [0x0005_0123, 0x0000_0456, 0, 0x0007_0789, 0],
        [1, 2, 3, 4, 5],
    ));
    h.apply(&mut t, MercNotify::Pick(1));
    assert_eq!(h.preview(), Some(None), "the free slot: the player");
    h.apply(&mut t, MercNotify::Pick(0));
    let piece = |item_id, material, color| WornPiece {
        item_id,
        dye: Some(PieceDye { color, material }),
    };
    let want = [
        piece(0x123, 5, 1),
        piece(0x456, 0x2b, 2),
        piece(0x789, 7, 4),
    ];
    assert_eq!(h.preview(), Some(Some((WARRIOR, &want[..]))));
    // The slot's face doll wears the same pieces; the free slot has none.
    let worn = [
        (0x123, 1, 5),
        (0x456, 2, 0x2b),
        (0x789, 4, 7),
        (0, 0, 0),
        (0, 0, 0),
    ];
    let faces = h.face_request();
    assert_eq!(faces.first(), Some(&Some((WARRIOR, worn))));
    assert_eq!(faces.get(1), Some(&None));
    // …and its card wears them instead of the starter clothing.
    let doll = eden_ui::game::screens::char_create::CreateDoll {
        look: eden_ui::game::screens::char_create::context::PreviewLook {
            appearance: WARRIOR,
            chapter: 1,
            dye: 0,
        },
        kind: eden_ui::game::screens::char_create::DollKind::Face(
            eden_client::ui_creation::AppearanceProperty::Face,
        ),
        worn: Some(worn),
    };
    let card = eden_figures::create_look::create_doll_card(&doll);
    assert_eq!(card.worn, [0x123, 0x456, 0x789]);
    assert_eq!(
        card.dye,
        [
            PieceDye {
                color: 1,
                material: 5
            },
            PieceDye {
                color: 2,
                material: 0x2b
            },
            PieceDye {
                color: 4,
                material: 7
            },
        ]
    );
}
