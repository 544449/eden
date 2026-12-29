#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code over a synthesised table"
)]

use super::*;
use crate::composite::PieceDye;
use crate::composite::appearance::Appearance;
use crate::composite::layout::{COMPOSITE_TYPES, TexBlitId};

/// A one-race composite data file with no id lists and the given records,
/// in the on-disk shape `CompositeData::parse` reads.
fn data(records: &[(u32, &[u32])]) -> CompositeData {
    let mut out = vec![1_u8];
    out.resize(1 + 11 * COMPOSITE_TYPES * 2, 0);
    for (flags, fields) in records {
        out.extend_from_slice(&flags.to_le_bytes());
        for field in *fields {
            out.extend_from_slice(&field.to_le_bytes());
        }
    }
    CompositeData::parse(&out).expect("synthesised file parses")
}

/// The composite type in bits 31..22, the sex-0 field set present.
const fn typed(ty: u32) -> u32 {
    (ty << 22) | 0x1f
}

/// A synthesised appearance: male Warrior, race 0, skin 2, hair 3.
fn appearance() -> Appearance {
    Appearance::from_word((2 << 5) | (3 << 10) | (1 << 20)).unwrap()
}

fn part(
    item_id: u16,
    composite_type: Option<u32>,
    component: u8,
    dye: Option<PieceDye>,
) -> ModelPart {
    ModelPart {
        composite_type,
        component: Component::new(component),
        item_id,
        geometry: 1,
        keeps_base_part: false,
        dye,
    }
}

/// Items: 1 = base legs (type 6), 2 = worn legs (type 18), 3 = face (type 11),
/// 4 = hair (type 13); components 6, 6, 0, 2 by the made-up table. Colour images are
/// `100 + id` (pair A) and `200 + id` (pair B); only the worn piece ships
/// masks.
fn fixture() -> (CompositeData, ResolvedModel) {
    let d = data(&[
        (0, &[]),
        (typed(6), &[1, 101, 0, 201, 0]),
        (typed(18), &[2, 102, 302, 202, 402]),
        (typed(11), &[3, 103, 0, 203, 0]),
        (typed(13), &[4, 104, 0, 204, 0]),
    ]);
    let red = Some(PieceDye {
        color: 5,
        material: 1,
    });
    let model = ResolvedModel {
        appearance: appearance(),
        skeleton: part(0, Some(1), 0, None),
        // Worn legs listed before the face, and the replaced base legs in
        // `blit_only` — the order the resolver produces.
        parts: vec![
            part(3, Some(11), 0, None),
            part(4, Some(13), 2, None),
            part(2, None, 6, red),
        ],
        blit_only: vec![part(1, Some(6), 6, None)],
        unresolved: vec![],
    };
    (d, model)
}

/// The composite player's update blits the base component before the item
/// component, component by component. The replaced base legs must land
/// **under** the worn legs, not over them.
#[test]
fn a_replaced_base_part_blits_before_the_piece_that_replaced_it() {
    crate::composite::layout::use_test_components();
    let (d, model) = fixture();
    let order: Vec<(u8, bool, u16)> = blit_order(&d, &model)
        .iter()
        .map(|p| (p.component.index(), p.worn, p.part.item_id))
        .collect();
    assert_eq!(
        order,
        vec![(0, false, 3), (2, false, 4), (6, false, 1), (6, true, 2)]
    );

    let armour: Vec<u32> = plan_model(&d, &model, CompositeRes::Full, BodyColours::default())
        .iter()
        .filter(|b| b.slot == TexBlitId::Armour && b.component.index() == 6)
        .map(|b| b.colour_file_id)
        .collect();
    assert_eq!(armour, vec![101, 102], "base legs first, worn legs last");
}

/// Base parts take the character's skin and hair, per component; worn parts
/// take their dye on both pairs. The two colours are distinct stand-ins: the
/// rule under test is where each lands, not what it is.
#[test]
fn base_parts_take_body_colours_and_worn_parts_their_dye() {
    crate::composite::layout::use_test_components();
    crate::composite::use_test_item_colours();
    let (d, model) = fixture();
    let skin = Some(ColorShift::prop_tint(1));
    let hair = Some(ColorShift::prop_tint(2));
    assert_ne!(skin, hair);
    let red = PieceDye {
        color: 5,
        material: 1,
    }
    .shift();
    assert!(red.is_some(), "the dye decodes");

    let plan = plan_model(&d, &model, CompositeRes::Full, BodyColours { skin, hair });
    let colour_of = |file: u32| {
        plan.iter()
            .find(|b| b.colour_file_id == file)
            .unwrap()
            .colour
    };
    // Face: pair A hair, pair B skin -- both maskless, type < 14.
    assert_eq!(colour_of(103), hair);
    assert_eq!(colour_of(203), skin);
    // Hair: pair A hair; pair B nothing.
    assert_eq!(colour_of(104), hair);
    assert_eq!(colour_of(204), None);
    // Base legs: skin on pair B only.
    assert_eq!(colour_of(101), None);
    assert_eq!(colour_of(201), skin);
    // Worn legs: the dye, both pairs.
    assert_eq!(colour_of(102), red);
    assert_eq!(colour_of(202), red);
}
