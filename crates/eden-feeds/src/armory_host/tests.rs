//! The game-UI Armory's host: its filters, its dye picks and the preview
//! requests (never a packet: the host has no link to send on).

use eden_client::armory::{Campaign, DyeColor, EQUIP_SLOTS, EquipSlot, PieceKind};
use eden_client::eden_text::EdenText;
use eden_client::inventory::ItemData;
use eden_client::ui_strings::StringKey;
use eden_ui::game::armory::DyeTarget;

use super::{ArmoryHost, ArmoryRequest, CATEGORIES, Catalog};
use eden_session::session_world::ArmoryView;

/// profession Warrior, and a Prophecies Warrior's word.
const WARRIOR: u8 = 1;
const WARRIOR_WORD: u32 = 0x10_0000;

fn host(slots: [Option<ItemData>; EQUIP_SLOTS]) -> ArmoryHost {
    let mut h = ArmoryHost {
        catalog: Some(Catalog::labelled().expect("the labels parse")),
        subject: Some(ArmoryView {
            profession: WARRIOR,
            appearance: WARRIOR_WORD,
            slots,
            previewing: false,
            sex: 0,
        }),
        ..ArmoryHost::default()
    };
    h.filter();
    h
}

fn section(kind: PieceKind) -> usize {
    CATEGORIES
        .iter()
        .position(|&k| k == kind)
        .expect("a section")
}

/// Every section lists its kind for the subject's profession (no other
/// profession's helms), narrowed by the campaign and the search; guessed
/// weapon kinds are listed apart; armour trees start open, weapon trees only
/// while searching. Catches another profession's helms, a filter that does not
/// narrow, guessed pieces among the known.
#[test]
fn the_sections_follow_the_filters() {
    let mut h = host([None; EQUIP_SLOTS]);
    let head = section(PieceKind::Head);
    let axe = section(PieceKind::Axe);
    let catalog = h.catalog.clone().expect("loaded");
    let pieces = |h: &ArmoryHost, s: usize| {
        h.shown[s]
            .known
            .iter()
            .filter_map(|&i| catalog.pieces().get(i).cloned())
            .collect::<Vec<_>>()
    };
    let all = h.shown[head].known.len();
    assert!(all > 0);
    assert!(
        pieces(&h, head)
            .iter()
            .all(|p| p.kind == PieceKind::Head && (p.profession == WARRIOR || p.profession == 0))
    );
    assert!(h.section_open(head) && !h.section_open(axe));
    assert!(pieces(&h, axe).iter().all(|p| !catalog.type_guessed(p)));
    assert!(
        h.shown[axe]
            .guessed
            .iter()
            .all(|&i| catalog.type_guessed(&catalog.pieces()[i]))
    );
    h.campaign = 3;
    h.filter();
    assert!(h.shown[head].known.len() < all);
    assert!(
        pieces(&h, head)
            .iter()
            .all(|p| p.campaign == Campaign::Factions)
    );
    h.campaign = 0;
    h.search = "obsidian".to_owned();
    h.filter();
    assert!(h.section_open(axe), "a search opens the weapon trees");
    assert!(
        pieces(&h, head)
            .iter()
            .all(|p| p.caption().to_lowercase().contains("obsidian"))
    );
}

/// A tile previews its piece in the section's dyes; a dye pick is kept for
/// that slot; "None" empties the slot. Only `ArmoryRequest`s come out. Catches
/// a pick lost on the next view and a tile previewed undyed.
#[test]
fn picks_become_preview_requests() {
    let mut h = host([None; EQUIP_SLOTS]);
    let head = section(PieceKind::Head);
    h.pick_dye(DyeTarget::Section(head, 1), DyeColor::Red.value());
    assert_eq!(
        h.dyes(PieceKind::Head),
        [
            DyeColor::None,
            DyeColor::Red,
            DyeColor::None,
            DyeColor::None
        ]
    );
    assert_eq!(h.view().sections[head].dyes, [0, 5, 0, 0]);
    assert_eq!(h.dyes(PieceKind::Chest), [DyeColor::None; 4], "per slot");
    h.preview_piece(head, super::PieceList::Known, 0);
    let piece = h.piece(h.shown[head].known[0]).cloned().expect("a helm");
    let [ArmoryRequest::Apply(data)] = h.take_requests()[..] else {
        panic!("one apply");
    };
    assert_eq!(data.file_id, piece.model);
    assert_eq!(
        data.color,
        eden_client::armory::dye_word(h.dyes(PieceKind::Head))
    );
}

/// Without a subject the status says why; the profession line names the
/// subject's, "Profession: Warrior" from the client's strings
/// (`0x98a {0x15d, 0x7f9}`); the campaigns are the client's chapter names
/// after Eden's "All". Catches no notice without a character, or a literal back
/// in the view.
#[test]
fn without_a_subject_the_status_says_why() {
    let mut h = host([None; EQUIP_SLOTS]);
    let view = h.view();
    assert_eq!(view.profession, StringKey::nested(0x98a, &[0x15d, 0x7f9]));
    assert_eq!(view.status, None);
    let all = StringKey::Eden {
        text: EdenText::ArmoryCampaignAll,
        num: None,
    };
    assert_eq!(view.campaigns.first(), Some(&all));
    assert_eq!(
        view.campaigns.get(1),
        Some(&StringKey::Id(0xa374)),
        "Core Set"
    );
    h.subject = None;
    let status = StringKey::Eden {
        text: EdenText::ArmoryNoSubject,
        num: None,
    };
    assert_eq!(h.view().status, Some(status));
    assert_eq!(
        h.view().profession,
        StringKey::nested(0x98a, &[0x15d, 0x7f8]),
        "(none)"
    );
}

/// The worn piece's tile is marked and its dyes are the section's until a
/// pick. Catches the worn piece matched on the wrong field.
#[test]
fn the_worn_piece_is_marked() {
    let probe = host([None; EQUIP_SLOTS]);
    let head = section(PieceKind::Head);
    let piece = probe
        .piece(probe.shown[head].known[0])
        .cloned()
        .expect("a helm");
    let mut slots = [None; EQUIP_SLOTS];
    slots[EquipSlot::Head.index()] = Some(ItemData {
        color: 0x0005,
        ..eden_client::armory::piece_data(&piece, [DyeColor::None; 4])
    });
    let h = host(slots);
    let v = h.view();
    assert!(v.sections[head].tiles.first().is_some_and(|t| t.worn));
    assert_eq!(v.sections[head].dyes, [5, 0, 0, 0]);
}

/// The appearance column shows the drawn word as the creation screen does,
/// and its rows become restyle requests (never a packet): a face → that
/// option's stored value, the profession → that profession; a press on a
/// collapsed pick only expands it. Open, the expanded pick's faces are one
/// creation doll per option, each the word with that option at the
/// thumbnails' height. Catches a UI index sent as the stored value, a face doll
/// of the wrong property.
#[test]
fn the_appearance_rows_restyle() {
    use eden_client::armory::style::{StyleChange, pick, style_view};
    use eden_client::ui_creation::AppearanceProperty;
    use eden_ui::game::armory::style::StyleNotify;
    use eden_ui::game::screens::char_create::DollKind;
    /// profession Monk.
    const MONK: u8 = 3;
    let mut h = host([None; EQUIP_SLOTS]);
    let rows = h.view().style.expect("a word");
    let view = style_view(WARRIOR_WORD).expect("unpacks");
    assert_eq!(rows.picks[0], (view.picks[0].count, view.picks[0].selected));
    h.restyle(StyleNotify::Pick { pick: 0, index: 2 });
    h.restyle(StyleNotify::Profession(MONK));
    h.restyle(StyleNotify::Expand(2));
    assert_eq!(
        h.take_requests(),
        [
            ArmoryRequest::Restyle(
                pick(WARRIOR_WORD, AppearanceProperty::HairStyle, 2).expect("an option")
            ),
            ArmoryRequest::Restyle(StyleChange::Profession(MONK)),
        ]
    );
    assert_eq!(h.view().style.map(|s| s.expanded), Some(2));
    let mut tree = eden_ui::game::test_support::tree([1280, 800]);
    let mut res = eden_ui::game::test_support::resources();
    h.toggle(&mut tree, &mut res);
    let dolls = h.face_dolls();
    assert_eq!(dolls.len(), usize::from(view.picks[2].count));
    for (i, d) in dolls.iter().enumerate() {
        let d = d.expect("a look");
        assert_eq!(d.kind, DollKind::Face(AppearanceProperty::Face));
        let look = style_view(d.look.appearance).expect("unpacks");
        assert_eq!(look.picks[2].selected, u8::try_from(i).ok());
        assert_eq!(look.height, -1);
    }
}

/// While closed the host hands every notify back: a closed Armory must not
/// swallow the logout dialog's keys or the chat's tabs. Catches `None` for "no
/// window".
#[test]
fn a_closed_window_passes_notifies_on() {
    use eden_ui::game::{FrameId, Notify};
    let mut tree = eden_ui::game::test_support::tree([1024, 768]);
    let mut h = ArmoryHost::default();
    let n = Notify::Activated(FrameId(7));
    assert_eq!(h.on_notify(&mut tree, n), Some(n));
}

/// A global dye pick under "same colour" re-previews every worn dyeable piece
/// in its new dyes at once; an undyeable piece (material 0) is left alone.
#[test]
fn a_global_dye_redyes_the_worn_pieces() {
    let mut slots = [None; EQUIP_SLOTS];
    let chest = ItemData {
        file_id: 7,
        item_type: PieceKind::Chest.item_type(),
        material: 1,
        color: 0,
        value: 0,
        flags: 0,
    };
    let plain_head = ItemData {
        file_id: 8,
        item_type: PieceKind::Head.item_type(),
        material: 0,
        ..chest
    };
    slots[EquipSlot::Chest.index()] = Some(chest);
    slots[EquipSlot::Head.index()] = Some(plain_head);
    let mut h = host(slots);
    h.same_colour = true;
    let _ = h.take_requests();
    h.pick_dye(DyeTarget::Global(0), DyeColor::Red.value());
    let applies: Vec<ItemData> = h
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            ArmoryRequest::Apply(d) => Some(d),
            _ => None,
        })
        .collect();
    assert_eq!(applies.len(), 1, "the chest only: {applies:?}");
    assert_eq!(applies[0].file_id, 7);
    assert_eq!(applies[0].color, eden_client::armory::dye_word(h.global));
}
