// Test scaffolding: literal float comparisons against values this file also
// derives, and indexing into fixed-size arrays it built.
#![allow(
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::indexing_slicing
)]

//! Tests for the foliage draw join.

use eden_foliage::{LayerId, ScatteredProp, ZoneId};

use super::{FoliageModelNames, calc_transform, foliage_rotation};

/// `Rotation * v`, columns convention.
fn apply(r: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2],
        r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2],
        r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2],
    ]
}

fn det(r: [[f32; 3]; 3]) -> f32 {
    r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[1][0] * (r[0][1] * r[2][2] - r[0][2] * r[2][1])
        + r[2][0] * (r[0][1] * r[1][2] - r[0][2] * r[1][1])
}

/// **The rest orientation is the identity, and the reason this file exists.**
///
/// Columns `(U, T, n)` instead of `(-U, T, -n)` agree on the determinant, on
/// the plant being axis-aligned at rest and on the *size* of the bounding box,
/// so nothing structural separates the two. **They differ by `diag(-1, 1, -1)`
/// — a half turn about Y** — which stands every plant on its head, and which is
/// invisible on a vertically symmetric card.
///
/// The rest pose of a prop is the **identity**. This asserts the same of the
/// foliage path, which is what pins the signs and the axis assignment
/// together.
#[test]
fn the_rest_orientation_is_the_identity_and_not_a_half_turn() {
    let r = foliage_rotation(calc_transform(0.0, 0, None));
    assert_eq!(
        r,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        "at yaw 0 with no lean flag an unrotated plant must be the identity, \
         which is what prop_rotation gives over the retail props"
    );
}

/// A yaw must be a rotation about world up and nothing else: it may not tilt
/// the plant and it may not mirror it.
///
/// Without the sign flips the second half of this fails at every yaw: the
/// third column is `n`, so the model's up axis lands on world **down**.
#[test]
fn a_yaw_keeps_the_plant_upright_and_right_handed() {
    // Up is -Z, and the rest identity sends the model's own up to (0, 0, -1)
    // unchanged, so the third column must stay +Z throughout.
    for step in 0..16 {
        let yaw = core::f32::consts::TAU * (step as f32) / 16.0;
        let r = foliage_rotation(calc_transform(yaw, 0, None));
        assert!(
            (det(r) - 1.0).abs() < 1e-5,
            "yaw {yaw} produced determinant {} -- a reflection, not a rotation",
            det(r)
        );
        let up = apply(r, [0.0, 0.0, 1.0]);
        assert!(
            (up[2] - 1.0).abs() < 1e-5 && up[0].abs() < 1e-5 && up[1].abs() < 1e-5,
            "yaw {yaw} tilted the plant: model up landed at {up:?}"
        );
    }
}

/// The `0x4` arm must actually lean, and lean **onto** the normal.
///
/// A plant on a 45-degree slope with the full-lean flag has its own up axis
/// along the surface normal. Getting the cross-product order backwards
/// produces a plant leaning the wrong way by twice the slope, which on gentle
/// retail ground is a few degrees and invisible.
#[test]
fn the_full_lean_arm_puts_the_plants_up_axis_on_the_terrain_normal() {
    // A normal tilted 45 degrees in x, still pointing up (-Z).
    let s = core::f32::consts::FRAC_1_SQRT_2;
    let n = [s, 0.0, -s];
    let r = foliage_rotation(calc_transform(0.7, 0x4, Some(n)));
    let down = apply(r, [0.0, 0.0, 1.0]);
    // The model's up is -Z in its own space, so (0,0,1) maps to the plant's
    // DOWN and must land opposite the normal.
    for axis in 0..3 {
        assert!(
            (down[axis] + n[axis]).abs() < 1e-4,
            "full lean put the plant's down at {down:?} against a normal of {n:?}"
        );
    }
    assert!((det(r) - 1.0).abs() < 1e-4, "lean must stay a rotation");
}

/// The `0x20` arm leans **less** than the `0x4` arm on the same ground.
///
/// `n' = normalize(0.35*n + (0,0,-0.65))` biases toward straight up, so the
/// partial lean must sit strictly between the flat default and the full lean.
/// Dropping the bias term -- the obvious simplification -- makes the two arms
/// identical, and no picture would show it.
#[test]
fn the_partial_lean_leans_less_than_the_full_lean() {
    let s = core::f32::consts::FRAC_1_SQRT_2;
    let n = [s, 0.0, -s];
    let tilt = |flags: u32| -> f32 {
        let r = foliage_rotation(calc_transform(0.7, flags, Some(n)));
        // Angle between the plant's up (-Z in model space) and world up.
        (-apply(r, [0.0, 0.0, -1.0])[2]).clamp(-1.0, 1.0).acos()
    };
    let flat = tilt(0);
    let partial = tilt(0x20);
    let full = tilt(0x4);
    assert!(
        flat < partial && partial < full,
        "expected flat {flat} < partial {partial} < full {full}"
    );
}

/// The branch order is `0x8` then `0x4` then `0x20`, so a model carrying more
/// than one lean bit takes the FIRST.
///
/// Written as an `else if` chain it is easy to reorder without noticing, and
/// retail flag words are not guaranteed single-bit.
#[test]
fn the_branch_order_is_upright_then_full_then_partial() {
    let s = core::f32::consts::FRAC_1_SQRT_2;
    let n = [s, 0.0, -s];
    assert_eq!(
        calc_transform(0.7, 0x8 | 0x4 | 0x20, Some(n)),
        calc_transform(0.7, 0x8, Some(n)),
        "0x8 must win over both lean bits"
    );
    assert_eq!(
        calc_transform(0.7, 0x4 | 0x20, Some(n)),
        calc_transform(0.7, 0x4, Some(n)),
        "0x4 must win over 0x20"
    );
}

/// A degenerate normal falls back to the flat default rather than producing a
/// zero basis.
///
/// A vertical normal makes the `0x8` arm's `(n.x, n.y, 0)` a zero vector.
#[test]
fn a_degenerate_lean_falls_back_to_flat() {
    let vertical = [0.0, 0.0, -1.0];
    assert_eq!(
        calc_transform(0.7, 0x8, Some(vertical)),
        calc_transform(0.7, 0, None),
        "a vertical normal leaves the upright arm nothing to take a yaw from"
    );
    assert_eq!(
        calc_transform(0.7, 0x4, Some([f32::NAN, 0.0, -1.0])),
        calc_transform(0.7, 0, None),
        "a non-finite normal must not reach the cross products"
    );
}

/// The name table is encoded ids, not text, and an entry that is not exactly
/// two code units resolves to nothing.
///
/// The failure this rules out is a decoder that takes the first two units of a
/// longer string: retail entries are two units, so a three-unit entry is a
/// table this code does not understand and must refuse rather than truncate
/// into a plausible wrong id.
#[test]
fn a_name_that_is_not_an_encoded_pair_resolves_to_nothing() {
    let two = String::from_utf16(&[0x1234, 0x5678]).unwrap();
    let three = String::from_utf16(&[0x1234, 0x5678, 0x9abc]).unwrap();
    let low = String::from_utf16(&[0x0041, 0x5678]).unwrap();
    let table = FoliageModelNames::from_names(&[two, three, low, String::new()]);
    assert_eq!(table.len(), 4);
    assert!(table.id(0).is_some(), "a valid pair must resolve");
    assert_eq!(table.id(1), None, "three units is not an encoded id");
    assert_eq!(
        table.id(2),
        None,
        "a unit below the 0xff encoding floor is refused by the path-to-file-id step"
    );
    assert_eq!(table.id(3), None, "an empty name is not an id");
    assert_eq!(table.id(9), None, "out of range");
}

/// **A scattered plant carries its model's alpha test, and `part` hands it
/// on.**
///
/// This is the population the cut-out exists for: a plant is crossed quads
/// whose shape is entirely in its texture's alpha, so a bake that drops this
/// draws every fern as a stack of rectangles. It cannot be seen in the
/// counters either — `parts`, `parts_textured` and the bounds are all
/// identical with and without it.
///
/// Fails on a `bake_one` that omits the field; one that hardcodes a test (the
/// `opaque` half below); one that reads it off the *placement* rather than the
/// model, which would make one instance of a fern cut out and the next not; and
/// a `MapFoliage::part` that returns the geometry and not the seventh value,
/// which is the state this test guards against.
#[test]
fn a_scattered_plant_carries_the_alpha_test_its_own_model_asks_for() {
    let placement = |position, scale| placement_at(position, scale, 1);
    // Op 1 is the cut-out row: `ONE/ZERO` plus `GEQUAL 0x80`.
    let leafy = model(Some(1));
    let cut = Some((true, 128.0 / 255.0));
    let here = bake_one(&leafy, &placement([10.0, 20.0, 30.0], 1.0), IDENTITY);
    let there = bake_one(&leafy, &placement([-90.0, 4.0, 0.0], 3.0), IDENTITY);
    assert_eq!(here.alpha_test, cut);
    assert_eq!(
        there.alpha_test, cut,
        "scattering one fern twice cannot change what a fern is shaped like"
    );

    // Beside it, a plant whose material asks for nothing, so the field is not
    // a constant.
    let opaque = bake_one(&model(Some(0)), &placement([0.0; 3], 1.0), IDENTITY);
    assert_eq!(opaque.alpha_test, None);

    // And the accessor forwards it. Built by hand rather than through
    // `load_map_foliage`, which needs an archive and a terrain: the join under
    // test is `FoliagePart` -> `FoliagePartRef`.
    let foliage = super::MapFoliage {
        templates: vec![here, opaque],
        parts: vec![placed(0), placed(1)],
        origins: Vec::new(),
        textures: Vec::new(),
        outcome: None,
        min: [0.0; 3],
        max: [0.0; 3],
        effects: crate::props::effects::PropEffects::default(),
        lod_sizes: std::collections::BTreeMap::new(),
    };
    assert_eq!(
        foliage.part(0).map(|part| part.6),
        Some(cut),
        "the seventh value of `part()` is the cut-out, and dropping it draws a \
         plant as a stack of rectangles"
    );
    assert_eq!(foliage.part(1).map(|part| part.6), Some(None));
    assert_eq!(foliage.part(2), None, "past the end");

    // Which plant: model, placement, geoset, op.
    let mut foliage = super::MapFoliage::default();
    let mut fern = model(Some(1));
    fern.geoset = 2;
    foliage
        .templates
        .push(bake_one(&fern, &placement([0.0; 3], 1.0), IDENTITY));
    super::add_instance(&mut foliage, placed(0), (900, 41, &fern));
    assert_eq!(
        foliage.part_origin(0),
        Some(crate::map_content::geometry::PartOrigin {
            model_id: 900,
            instance: 41,
            geoset: 2,
            op: Some(1),
        })
    );
    assert_eq!(foliage.part_origin(1), None);
}

/// The grass is the mip-0 population, and the default policy must scatter it.
///
/// A grass plant draws in the grass material's state, whatever its model's
/// own material says: op 7 (`GEQUAL 0x01`, `SRCALPHA/INVSRCALPHA`), band 10,
/// depth written, two-sided. A mip-1 plant of the same model keeps its model's
/// op and cull.
#[test]
fn the_grass_is_scattered_and_draws_in_the_cluster_material() {
    assert_eq!(super::FoliagePolicy::default().min_mip, super::GROUND_MIP);

    let mut leafy = model(Some(1));
    leafy.blend.cull = eden_assets::material::Cull::Cw;
    let grass = bake_one(&leafy, &placement_at([1.0, 2.0, 3.0], 1.0, 0), IDENTITY);
    assert_eq!(grass.alpha_test, Some((true, 1.0 / 255.0)));
    assert!(!grass.op_unread);
    assert_eq!(
        grass.state,
        crate::map_content::geometry::PartDrawState {
            // D3DBLEND_SRCALPHA, D3DBLEND_INVSRCALPHA.
            blend: Some((5, 6)),
            depth_write: true,
            band: 10,
            cull: eden_assets::material::Cull::None,
            see_through: false,
        }
    );

    let bush = bake_one(&leafy, &placement_at([1.0, 2.0, 3.0], 1.0, 1), IDENTITY);
    assert_eq!(bush.alpha_test, Some((true, 128.0 / 255.0)));
    assert_eq!(bush.state.band, 2);
    assert_eq!(bush.state.cull, eden_assets::material::Cull::Cw);
}

/// **every geoset of a placement carries its occluder**
/// (the fade tests all of a prop's models), and `part_occluder`
/// forwards it; a placement baked without one has none. **Fails if**
/// `bake_plant` drops the occluder (`place`'s `None` kept), or only the first
/// geoset takes it.
#[test]
fn every_geoset_of_a_placement_carries_its_occluder() {
    let occluder = crate::props::occlusion::FoliageOccluder {
        radius: 40.0,
        mip: 3,
        model: crate::props::occlusion::FoliageModelDef {
            top: 120.0,
            never: false,
        },
    };
    let mut second = model(Some(0));
    second.geoset = 1;
    let mut foliage = super::MapFoliage::default();
    let mut templates = std::collections::BTreeMap::new();
    super::bake_plant(
        (&mut foliage, &mut templates),
        &[model(Some(1)), second],
        (
            &placement_at([5.0, 6.0, 0.0], 1.0, 3),
            IDENTITY,
            false,
            0,
            Some(occluder),
        ),
        (900, 7),
    );
    super::bake_plant(
        (&mut foliage, &mut templates),
        &[model(Some(1))],
        (
            &placement_at([9.0, 6.0, 0.0], 1.0, 1),
            IDENTITY,
            false,
            0,
            None,
        ),
        (901, 8),
    );
    assert_eq!(foliage.len(), 3);
    assert_eq!(foliage.part_occluder(0), Some(occluder));
    assert_eq!(
        foliage.part_occluder(1),
        Some(occluder),
        "the second geoset"
    );
    assert_eq!(foliage.part_occluder(2), None, "a mip-1 placement");
    assert_eq!(foliage.part_occluder(3), None, "past the end");
}

/// A zones chunk of one def with two layers, of mip 2 and 3, each naming one
/// model.
fn two_layers() -> eden_assets::map::zones::ZonesChunk {
    // (impostor class, radius, radius_secondary, density, scale variance,
    // distribution); each layer names one model, cdf 1.0, flags 0.
    let layers: [(u32, f32, f32, f32, f32, u8); 2] = [
        (1, 23.75, 17.5, 0.75, 0.125, 1),
        (2, 61.125, 44.25, 0.5, 0.0, 0),
    ];
    let mut record = Vec::new();
    record.extend_from_slice(&1_u32.to_le_bytes()); // def id
    record.extend_from_slice(&2_u32.to_le_bytes()); // layer count
    record.extend_from_slice(&2_u32.to_le_bytes()); // model count
    for l in layers {
        record.extend_from_slice(&l.0.to_le_bytes());
    }
    for l in layers {
        record.extend_from_slice(&l.1.to_le_bytes());
    }
    for l in layers {
        record.extend_from_slice(&l.2.to_le_bytes());
    }
    for l in layers {
        record.extend_from_slice(&l.3.to_le_bytes());
    }
    for l in layers {
        record.extend_from_slice(&l.4.to_le_bytes());
    }
    for l in layers {
        record.push(l.5);
    }
    for _ in layers {
        record.extend_from_slice(&1_u32.to_le_bytes()); // models in this layer
    }
    for _ in layers {
        record.extend_from_slice(&1.0_f32.to_le_bytes()); // cdf
    }
    for _ in layers {
        record.extend_from_slice(&0_u32.to_le_bytes()); // flags
    }
    let mut payload = eden_assets::map::zones::ZONES_MAGIC.to_le_bytes().to_vec();
    payload.extend_from_slice(&eden_assets::map::zones::ZONES_VERSION.to_le_bytes());
    payload.push(1); // tag 1, the def table; its size covers the count word
    payload.extend_from_slice(
        &u32::try_from(record.len().saturating_add(4))
            .expect("a small record")
            .to_le_bytes(),
    );
    payload.extend_from_slice(&1_u32.to_le_bytes()); // one def
    payload.extend_from_slice(&record);
    eden_assets::map::zones::ZonesChunk::parse(&payload).expect("the fixture parses")
}

/// **the draw path gives each placement ITS OWN LAYER's
/// radius**, through `bake_placements` itself rather than through a hand-built
/// occluder, which is why the test above cannot see the draw site.
///
/// The fixture is two layers of one def, each with a radius nothing else in
/// the bake carries (23.75 and 61.125: not 5, 0 or 1, not a scale, a
/// position, a mip, a model bound or a fade distance) and a `radius_secondary`
/// that differs from it, and one placement on each.
///
/// **Fails if** the occluder's radius is a constant, is `radius_secondary`
/// (often equal to the radius in retail layers, so a retail-only check mostly
/// misses it), or is read from another layer.
#[test]
fn the_draw_path_gives_each_placement_its_own_layers_radius() {
    use crate::geometry::tests::{FakeSource, model_file};

    let chunk = two_layers();
    let zones = super::MapZones::from_chunk(&chunk);

    // Fixture preconditions, not the claim: the layers are what was written.
    let first = zones.layer(LayerId(0)).expect("layer 0");
    let second = zones.layer(LayerId(1)).expect("layer 1");
    assert_eq!((first.radius, first.radius_secondary), (23.75, 17.5));
    assert_eq!((second.radius, second.radius_secondary), (61.125, 44.25));
    assert_eq!((first.mip(), second.mip()), (2, 3));

    // Both name-table entries (`model_name_base` 0 and 1) encode one model,
    // served as this crate's known-good one-geoset file.
    let pair = String::from_utf16(&[0x0200, 0x0101]).expect("two units");
    let table = FoliageModelNames::from_names(&[pair.clone(), pair]);
    let model_id = table.id(0).expect("an encoded pair");
    let source = FakeSource::default().with(model_id, model_file());

    let terrain = one_cell_terrain();
    let on = |layer: u32, mip: u32, position: [f32; 3]| ScatteredProp {
        layer: LayerId(layer),
        ..placement_at(position, 1.0, mip)
    };
    let placements = [on(0, 2, [10.0, 20.0, 0.0]), on(1, 3, [50.0, 70.0, 0.0])];

    let progress = crate::load_progress::LoadProgress::new();
    let foliage = super::bake_placements(
        &source,
        1,
        &terrain,
        &zones,
        &table,
        &placements,
        super::BakeRun {
            policy: super::FoliagePolicy::default(),
            progress: &progress,
        },
    );

    assert_eq!(foliage.len(), 2, "one geoset per placement, both baked");
    assert_eq!(
        foliage.part_occluder(0).map(|o| (o.radius, o.mip)),
        Some((23.75, 2)),
        "the layer-0 placement carries layer 0's layer record +0x0C"
    );
    assert_eq!(
        foliage.part_occluder(1).map(|o| (o.radius, o.mip)),
        Some((61.125, 3)),
        "the layer-1 placement carries layer 1's layer record +0x0C"
    );
}

/// One flat, dry 96-unit cell at the origin.
fn one_cell_terrain() -> super::FoliageTerrain {
    super::FoliageTerrain {
        rect: eden_assets::map::WorldRect {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 96.0,
            max_y: 96.0,
        },
        dim_x: 1,
        dim_y: 1,
        heights: vec![0.0; 4],
        tile_flags: vec![0; 1],
        has_water: false,
    }
}

/// Model `model_id` out of `source` placed once at each of `mips`.
fn baked_at(
    source: &dyn eden_store::AssetSource,
    model_id: u32,
    mips: &[u32],
) -> super::MapFoliage {
    let chunk = two_layers();
    let zones = super::MapZones::from_chunk(&chunk);
    let table = FoliageModelNames {
        ids: vec![Some(model_id); 2],
    };
    let terrain = one_cell_terrain();
    let placements: Vec<ScatteredProp> = mips
        .iter()
        .map(|&mip| placement_at([10.0, 20.0, 0.0], 1.0, mip))
        .collect();
    super::bake_placements(
        source,
        1,
        &terrain,
        &zones,
        &table,
        &placements,
        super::BakeRun {
            policy: super::FoliagePolicy::default(),
            progress: &crate::load_progress::LoadProgress::new(),
        },
    )
}

/// `(parts, placements emitted, placements drawn, models refused)`.
fn counts(foliage: &super::MapFoliage) -> (usize, usize, usize, usize) {
    let outcome = foliage.outcome().expect("an outcome");
    (
        foliage.len(),
        outcome.placements_emitted,
        outcome.placements_drawn,
        outcome.models_refused,
    )
}

/// A model with a cloud and no geoset is placed as an emitter at mip 1..4 and
/// not at mip 0; one that draws a geoset is baked at every mip.
///
/// Fails when the mip or the parts are not asked.
#[test]
fn a_scattered_cloud_without_a_geoset_is_not_baked() {
    use crate::geometry::tests::{FakeSource, model_file_with_cloud};
    let source = FakeSource::default()
        .with(500, model_file_with_cloud(false))
        .with(501, model_file_with_cloud(true));
    assert_eq!(counts(&baked_at(&source, 500, &[4, 1, 0])), (0, 2, 1, 0));
    assert_eq!(counts(&baked_at(&source, 501, &[2, 0])), (2, 0, 2, 0));
}

/// The snow (zone model 85206) has a geoset that its default state hides: it
/// loads without an error and without a part, and must still snow. A plant of
/// Ascalon City (10429: 4 parts, 12 clouds) is baked and emits too, except at
/// mip 0. Retail-gated (`EDEN_GAME_DAT`;
/// `EDEN_REQUIRE_GAME_DAT=1` turns a missing archive into a failure).
///
/// Fails when clouds are asked for only where the load fails, or only of a
/// model without a part.
#[test]
fn a_scattered_model_emits_with_its_geosets_drawn_or_hidden() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
        .expect("the archive opens");
    let foliage = baked_at(&source, 85_206, &[3, 2]);
    assert_eq!(counts(&foliage), (0, 2, 0, 0));
    assert_eq!(foliage.effects().instance_count(), 2);
    let plant = baked_at(&source, 10_429, &[3, 0]);
    assert_eq!(counts(&plant), (8, 0, 2, 0));
    assert_eq!(plant.effects().instance_count(), 1);
}

/// A geoset with stored LODs: a mip 1..4 template keeps its whole block and
/// hands LOD 0 to `part()`, its ranges and placement to `part_lods()`; a
/// mip-0 template (the grass's) keeps LOD 0 alone.
#[test]
fn a_mip_1_plant_keeps_its_lods_and_a_mip_0_plant_lod_0() {
    let source = crate::geometry::GeometryPart {
        desc: eden_assets::model::MeshDesc {
            index_count: 9,
            ..model(None).desc
        },
        indices: (0_u16..9).flat_map(u16::to_le_bytes).collect(),
        lods: Some([(0, 6), (6, 3), (6, 0)]),
        ..model(None)
    };
    let tree = bake_one(&source, &placement_at([5.0, 6.0, 7.0], 1.0, 1), IDENTITY);
    let grass = bake_one(&source, &placement_at([0.0; 3], 1.0, 0), IDENTITY);
    assert_eq!(
        (grass.desc.index_count, grass.indices.len(), grass.lods),
        (6, 12, None)
    );
    let mut tree_at = placed(0);
    tree_at.transform[0][3] = 5.0;
    tree_at.transform[1][3] = 6.0;
    tree_at.transform[2][3] = 7.0;
    let foliage = super::MapFoliage {
        templates: vec![tree, grass],
        parts: vec![tree_at, placed(1)],
        origins: vec![crate::map_content::geometry::PartOrigin::of(42, 0, &source); 2],
        lod_sizes: std::iter::once((42, (36.0, 72.0))).collect(),
        ..super::MapFoliage::default()
    };
    let (desc, _, indices, ..) = foliage.part(0).expect("part 0");
    assert_eq!(
        (desc.index_count, indices.len()),
        (6, 12),
        "part() is LOD 0"
    );
    let ((whole, block), windows, at, size) = foliage.part_lods(0).expect("part 0 has LODs");
    assert_eq!(
        (whole.index_count, block.len()),
        (9, 18),
        "the whole block uploads"
    );
    assert_eq!(windows, [(0, 6), (6, 3), (6, 0)]);
    assert_eq!((at, size), (Some([5.0, 6.0, 7.0]), (36.0, 72.0)));
    assert!(foliage.part_lods(1).is_none(), "a mip-0 plant has none");
}

/// A geoset's template for `prop`'s mip.
fn bake_one(
    source: &crate::geometry::GeometryPart,
    prop: &ScatteredProp,
    _rotation: [[f32; 3]; 3],
) -> super::FoliageTemplate {
    super::template_of(source, prop, false)
}

/// One placement of template `template`, at the origin.
fn placed(template: usize) -> super::FoliagePart {
    super::FoliagePart {
        template,
        transform: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        min: [0.0; 3],
        max: [0.0; 3],
        sway_origin: None,
        prop_fade: None,
        occluder: None,
    }
}

/// One vertex at the origin, position at 0 and normal at 12: these tests
/// read none of the geometry.
fn model(op: Option<u32>) -> crate::geometry::GeometryPart {
    crate::geometry::GeometryPart {
        desc: eden_assets::model::MeshDesc {
            normal_offset: std::num::NonZeroU16::new(12),
            ..eden_assets::model::MeshDesc::bare(
                1,
                std::num::NonZeroU16::new(24).expect("24 is not zero"),
                0,
            )
        },
        geoset: 0,
        atlas_slot: None,
        base_texture: None,
        blend: crate::geometry::BlendInputs {
            op,
            ..crate::geometry::BlendInputs::OPAQUE
        },
        stages: crate::part_stages::MaterialStages::default(),
        palette: None,
        vertices: vec![0_u8; 24],
        seams: Vec::new(),
        indices: Vec::new(),
        lods: None,
        min: [0.0; 3],
        max: [0.0; 3],
    }
}

fn placement_at(position: [f32; 3], scale: f32, mip: u32) -> ScatteredProp {
    ScatteredProp {
        position,
        yaw: 0.0,
        scale,
        model_index: 0,
        zone: ZoneId(1),
        layer: LayerId(1),
        model_flags: 0,
        mip,
        slot: 0,
    }
}

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The keep radius per mip at maximum detail (the grass's own is 7968), and
/// with it off (zone detail 1): the same expression, the grass's shift gone.
/// Fails when the off state keeps the doubled radii or the grass's `<< 1`.
#[test]
fn the_keep_radius_is_the_clients_per_mip_table_and_halves_without_maximum_detail() {
    let radii: Vec<Option<u32>> = (0..6).map(super::keep_radius).collect();
    let max = [7968, 8832, 14592, 24576, 30720].map(Some);
    assert_eq!(radii, [max.as_slice(), &[None]].concat());
    let radii: Vec<Option<u32>> = (0..5).map(|mip| super::keep_radius_at(mip, 1)).collect();
    assert_eq!(radii, [2208, 4416, 7296, 12288, 15360].map(Some));
    // Fade start: max(v / 2, v - margin), v = KEEP_A[1] = 4416, class 0.
    assert_eq!(super::prop_fade_start_at(1, 0, 1), Some(3916));
    assert_eq!(
        super::keep_radius_at(3, 2),
        super::keep_radius(3),
        "the default is maximum detail"
    );
}

/// A superseded map load (its progress cancelled) keeps nothing of its bake:
/// no texture decode, no emitters, and the result says why.
#[test]
fn a_cancelled_bake_loads_nothing_more_and_says_so() {
    use eden_assets::map::zones::{ZONES_MAGIC, ZONES_VERSION, ZonesChunk};

    let mut payload = ZONES_MAGIC.to_le_bytes().to_vec();
    payload.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    let chunk = ZonesChunk::parse(&payload).expect("an empty zones chunk");
    let zones = super::MapZones::from_chunk(&chunk);
    let table = FoliageModelNames::from_names(&[]);
    let terrain = one_cell_terrain();
    let progress = crate::load_progress::LoadProgress::new();
    progress.cancel();
    let foliage = super::bake_placements(
        &crate::geometry::tests::FakeSource::default(),
        1,
        &terrain,
        &zones,
        &table,
        &[],
        super::BakeRun {
            policy: super::FoliagePolicy::default(),
            progress: &progress,
        },
    );
    assert_eq!(foliage.outcome.and_then(|o| o.skipped), Some("cancelled"));
}

/// **What a plant's model says beside its geosets comes from its decode**: the
/// sway flag, the never-fade flag and the last kind-1 cylinder's top.
///
/// Fails when either flag is read as the other, or the skeleton is left out.
#[test]
fn a_models_traits_come_from_its_rig() {
    let mut skeleton = vec![0_u8; 0x58];
    skeleton[0x14..0x18].copy_from_slice(&1_u32.to_le_bytes());
    for word in [1_u32, 5.0_f32.to_bits(), 120.0_f32.to_bits(), 0] {
        skeleton.extend_from_slice(&word.to_le_bytes());
    }
    let traits = |geometry_flags, skeleton| {
        let (sways, def) = super::model_traits(&crate::props::animation::ModelRig {
            skeleton,
            geometry_flags,
            ..Default::default()
        });
        (sways, def.never, def.top.to_bits())
    };
    let top = 120.0_f32.to_bits();
    let (sway, never) = (super::CLUSTER_SWAY_FLAG, 0x40);
    assert_eq!(
        traits(Some(sway), Some(skeleton.clone())),
        (true, false, top)
    );
    assert_eq!(traits(Some(never), Some(skeleton)), (false, true, top));
    assert_eq!(traits(None, None), (false, false, 0));
}
