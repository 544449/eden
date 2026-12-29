//! What light the glowing meshes of the Armory's pieces and of a Repair Kit
//! give, by their textures alone and by [`Look::carried`].

use eden_client::agent_model::dress::dressed_pieces;
use eden_client::agent_model::{AgentKind, AgentLoader, AgentModel};
use eden_client::armory::{Catalog, CostumeSets, DyeColor, EquipSlot, Piece};
use eden_client::day_night::lights::{Bearer, GLOW_CURVE, SHEEN_GLOW};
use eden_client::inventory::ItemData;

use super::glows_of;
use crate::day_lights::{carried_fires, lit_at_night};

/// A model at rest.
const REST: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// Both rings of an aura of signs are thin: so little of their disc shines.
/// The light of the aura fades with its first ring, whose shader program
/// scales by the alpha of a moving colour, also on a map that doubles its
/// models. The second ring has no moving colour and stays.
///
/// Fails when the disc is not that of the part at rest, or the program's fade
/// is not asked.
#[test]
fn an_auras_thin_rings_fade_with_the_first() {
    const RINGS: u32 = 299_447;
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(&path).expect("the archive opens");
    let kind = AgentKind::Npc {
        model_file_id: RINGS,
    };
    let model = AgentModel::load(&source, &kind).expect("the aura");
    let parts = glows_of(&model, true);
    assert_eq!(parts.len(), 2);
    for part in &parts {
        let look = &part.look;
        let mean = look.emission.sample(look.kind.uses_alpha()).mean;
        let fill = look.area * mean.into_iter().fold(0.0, f32::max) / look.disc;
        println!("fill {fill:.3}");
        assert!((0.01..0.1).contains(&fill), "{fill}");
    }
    for mod2x in [false, true] {
        let parts = glows_of(&model, mod2x);
        let light = |part: &super::GlowPart, alpha| {
            let factor = part.look.factor.expect("it gives light");
            factor.tint(part.look.kind, [0, 0, 0, alpha])[0]
        };
        let [first, second] = parts.as_slice() else {
            panic!("two rings");
        };
        assert!(light(first, 0) <= 0.0, "faded, doubled {mod2x}");
        assert!((light(first, 128) - 0.5).abs() < 0.01);
        assert!((light(first, 255) - 1.0).abs() < 0.01);
        assert!(light(second, 0) >= 1.0);
    }
}

/// Every pair of glowing gloves is one light of its wearer, dressed as the
/// server dresses another player, on both bodies and in each dye: about as
/// strong on all of them, in the hue of the dye. Only a monk's in black are
/// dark. A crown with a sheen on it gives none.
///
/// Fails when a sheen is not left out, or every worn part is a light.
#[test]
fn glowing_gloves_give_light_and_a_sheen_gives_none() {
    const MONK: u8 = 3;
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    // One loader: the pieces share their skeletons, bodies and images.
    let loader = AgentLoader::open_legacy_archive(&path).expect("the archive opens");
    let catalog = Catalog::labelled().expect("the catalogue");
    let parts = |piece: &Piece, slot: EquipSlot, (sex, dye): (u32, DyeColor)| {
        let mut slots = vec![None; 9];
        slots[slot.index()] = Some(ItemData {
            file_id: piece.model,
            item_type: 0,
            material: piece.material,
            color: u16::from(dye.value()),
            value: 0,
            flags: piece.flags,
        });
        let worn = dressed_pieces(&slots, piece.profession, &CostumeSets::default());
        assert_eq!(worn.len(), 1, "{}", piece.model);
        let kind = AgentKind::Player {
            appearance: u32::from(piece.profession.max(1)) << 20 | sex,
            worn,
        };
        glows_of(&loader.load(&kind).expect("the piece"), true)
    };
    let named = |name: &str| {
        let pieces = catalog.pieces().iter();
        let found: Vec<_> = pieces.filter(|p| p.command_name() == name).collect();
        assert!(!found.is_empty(), "{name}");
        found
    };
    for (piece, sex) in named("Chaos Gloves")
        .into_iter()
        .flat_map(|p| [(p, 0), (p, 1)])
    {
        let mut green = Vec::new();
        for (dye, least) in [
            (DyeColor::None, 0.35),
            (DyeColor::White, 0.35),
            (DyeColor::Purple, 0.2),
            (DyeColor::Green, 0.2),
            (DyeColor::Pink, 0.2),
            (DyeColor::Black, 0.2),
        ] {
            let of = format!("{} on body {sex} in {dye:?}", piece.model);
            let found = parts(piece, EquipSlot::Gloves, (sex, dye));
            if piece.profession == MONK && dye == DyeColor::Black {
                assert!(found.is_empty(), "{of}: {found:?}");
                continue;
            }
            let [gloves] = found.as_slice() else {
                panic!("{of}: {found:?}");
            };
            let look = &gloves.look;
            assert!(look.worn && look.strength() > least, "{of}: {look:?}");
            let sphere = gloves.rest.posed(&[REST]).expect("a bound");
            // Between the hands of one who stands straight.
            assert!(sphere.0[0].abs() < 5.0, "{of}: {sphere:?}");
            let mean = look.emission.sample(false).mean;
            green.push(mean[1] / mean.into_iter().fold(0.0, f32::max));
        }
        // White against purple; a mesmer's claws hardly take the dye.
        assert!(green[1] > green[2], "{}: {green:?}", piece.model);
    }
    for piece in named("Wreath Crown") {
        let found = parts(piece, EquipSlot::Head, (0, DyeColor::None));
        assert!(found.is_empty(), "{}: {found:?}", piece.model);
    }
}

/// **A TORCH'S FLAME IS WEAKER THAN A CHAOS AXE**, whose blade is all glow, and
/// so is each of a pair of burning daggers; they reach further, for the ground
/// to take a colour that is hard to see at night. What the flames count for
/// beside the axe is what is seen of them in a picture and a little more, by
/// one factor.
///
/// Fails when `FLAME_SEEN` is 1.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn a_torchs_flame_is_weaker_than_a_chaos_axe() {
    const TORCH: u32 = 23_940;
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(&path).expect("the archive opens");
    let catalog = Catalog::labelled().expect("the catalogue");
    let load = |model_file_id| {
        AgentModel::load(&source, &AgentKind::Npc { model_file_id }).expect("a model")
    };
    let named = |name: &str| {
        let mut pieces = catalog.pieces().iter();
        let piece = pieces.find(|p| p.command_name().starts_with(name));
        load(piece.expect(name).model)
    };
    let axe = glows_of(&named("Chaos Axe"), true);
    let whole = |look: &super::Look| {
        let mean = look.emission.sample(look.kind.fades_by_alpha()).mean;
        look.area * mean.into_iter().fold(0.0, f32::max)
    };
    let glow: f32 = axe.iter().map(|part| whole(&part.look)).sum();
    let lights = lit_at_night(|shown| {
        for part in &axe {
            let sphere = part.rest.posed(&[REST]).expect("a bound");
            let on = (1, part.index);
            part.look
                .show(shown, on, sphere, [u8::MAX; 4], Bearer::Player);
        }
    });
    let blade = lights.iter().map(|light| light.gain).fold(0.0, f32::max);

    // The hands that hold one, and the share of the axe's lit pixels, their
    // number times their brightness, that was counted from two sides.
    for (name, model, hands, seen) in [
        ("torch", load(TORCH), 1.0, 0.60),
        ("daggers", named("Decade Daggers"), 2.0, 1.22),
    ] {
        let (lights, shares) = carried_fires(&model);
        assert!(!lights.is_empty(), "{name}");
        for light in &lights {
            println!("{name}: {:.2} of {blade:.2}", light.gain);
            assert!(light.gain < blade, "{name}: {light:?}, {blade}");
        }
        // Back from the light to the glow.
        let glows = shares.iter().map(|share| share.powf(1.0 / GLOW_CURVE));
        let counts = hands * glows.sum::<f32>() * SHEEN_GLOW / glow;
        println!("{name}: counts {counts:.2}, seen {seen}");
        assert!((1.0..1.4).contains(&(counts / seen)), "{name}: {counts}");
    }
}
