#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects
)]

use super::{
    CONSIDER_ENEMY, GADGET_ITEM_COLOUR, LAYER_ALPHA_PULSE, LAYER_ROTATE, LAYER_SCALE_PULSE,
    PUSH_FLOATS, RingClock, RingFrame, RingGround, RingState, RingSubject, SelectArt,
    SelectionRing, layer_rows, pulsed_alpha, push_block, scale_pulse, select_colour,
};
use crate::terrain::pass::CameraRelative;
use crate::terrain::{GridPlacement, HeightGrid, TerrainMesh, build};

/// A flat `side x side`-vertex ground from the origin, 96 apart, `y` south.
fn flat_ground(side: u32) -> TerrainMesh {
    let heights = vec![0.0_f32; (side * side) as usize];
    let grid = HeightGrid::new(&heights, side, side).expect("a grid");
    let placement = GridPlacement::new(
        [0.0, 0.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a placement");
    build(&grid, &placement, 4).expect("a mesh")
}

fn ring(art: SelectArt) -> SelectionRing {
    SelectionRing {
        centre: [480.0, -480.0],
        radius: 50.0,
        facing: [1.0, 0.0],
        colour_argb: 0xC0FF_0000,
        art,
        plane: 0,
    }
}

/// The selection colours: a selected enemy is `0xC0FF0000`, hover is `0x60`,
/// gadgets and items are green at `0xFF` / `0x60`.
#[test]
fn the_select_colours_are_the_overrides() {
    let enemy = RingSubject::Living {
        consider: CONSIDER_ENEMY,
    };
    assert_eq!(select_colour(enemy, RingState::Selected), 0xC0FF_0000);
    assert_eq!(select_colour(enemy, RingState::Hovered), 0x60FF_0000);
    assert_eq!(
        select_colour(RingSubject::GadgetOrItem, RingState::Selected),
        GADGET_ITEM_COLOUR
    );
    assert_eq!(
        select_colour(RingSubject::GadgetOrItem, RingState::Hovered),
        0x6000_FF00
    );
}

/// The two art-1 layers are in exact antiphase: at `t = 0` layer 0 is at its
/// largest `k` (the smallest ring, `4/3`) and layer 1 at `1`; 1.5 s later they
/// have swapped; each repeats every 3 s.
#[test]
fn the_pulse_layers_breathe_in_antiphase() {
    let art = SelectArt::Pulse.art();
    let [l0, l1] = art.layers;
    let close = |a: f32, b: f32| (a - b).abs() < 1.0e-4;
    assert!(close(scale_pulse(&l0, 0.0), 4.0 / 3.0));
    assert!(close(scale_pulse(&l1, 0.0), 1.0));
    assert!(close(scale_pulse(&l0, 1.5), 1.0));
    assert!(close(scale_pulse(&l1, 1.5), 4.0 / 3.0));
    assert!(close(scale_pulse(&l0, 3.0), scale_pulse(&l0, 0.0)));
    for step in 0..30 {
        let t = step as f32 * 0.1;
        let (k0, k1) = (scale_pulse(&l0, t), scale_pulse(&l1, t));
        assert!((1.0..=4.0 / 3.0 + 1.0e-4).contains(&k0), "k0 {k0} at {t}");
        assert!(!(k0 > 1.3 && k1 > 1.3), "both small at {t}");
    }
}

/// A layer that does not pulse or rotate maps the circle's edge to the
/// image's edge along the facing basis: `d = (radius, 0)` lands on `v = 1`.
#[test]
fn a_static_layer_spans_one_image_across_the_diameter() {
    let r = ring(SelectArt::Static);
    let rows = layer_rows(&r, &SelectArt::Static.art().layers[0], 7.0);
    let s = 0.5 / r.radius;
    assert_eq!(rows, [0.0, -s, s, 0.0]);
    let (u, v) = (0.5 + rows[0] * r.radius, 0.5 + rows[2] * r.radius);
    assert_eq!((u, v), (0.5, 1.0));
    // Radius below the floor is clamped.
    let tiny = SelectionRing { radius: 0.25, ..r };
    assert_eq!(
        layer_rows(&tiny, &SelectArt::Static.art().layers[0], 0.0)[2],
        0.5
    );
}

/// A rotating layer ignores the facing and turns with the clock.
#[test]
fn a_rotating_layer_turns_with_the_clock() {
    let r = ring(SelectArt::Spin);
    let layer = SelectArt::Spin.art().layers[0];
    assert_ne!(layer.flags & LAYER_ROTATE, 0);
    assert_eq!(layer.flags & LAYER_SCALE_PULSE, 0);
    let quarter = layer_rows(&r, &layer, 2.0);
    let s = 0.5 / r.radius;
    // π/4 · 2 s = π/2: (cos, sin) = (0, 1).
    assert!((quarter[0] - s).abs() < 1.0e-6 && quarter[1].abs() < 1.0e-6);
}

/// No selection art pulses its alpha, so the colour's alpha goes through; an
/// art that did would scale it.
#[test]
fn the_alpha_pulse_is_off_for_every_art_and_works_when_on() {
    for art in [SelectArt::Spin, SelectArt::Pulse, SelectArt::Static] {
        let art = art.art();
        assert!(art.layers.iter().all(|l| l.flags & LAYER_ALPHA_PULSE == 0));
        assert_eq!(pulsed_alpha(&art, 0xC0FF_0000, 1.0), 192.0 / 255.0);
    }
    let mut art = SelectArt::Static.art();
    art.layers[0].flags |= LAYER_ALPHA_PULSE;
    // t = 0: cos 0 = 1, a = (1 - 0.5 * 0.5 * 2) * base = 0.5 * base.
    assert_eq!(pulsed_alpha(&art, 0xFF00_0000, 0.0), 0.5);
}

/// The clock: accumulates, and resets while no overlay exists.
#[test]
fn the_clock_accumulates_and_resets_when_no_overlay_exists() {
    let mut clock = RingClock::default();
    clock.advance(0.25, true);
    clock.advance(0.5, true);
    assert_eq!(clock.seconds(), 0.75);
    clock.advance(0.5, false);
    assert_eq!(clock.seconds(), 0.0);
}

/// The push block is the layout both stages declare: matrix, eye + layer
/// count, centre + radius, layer 0's rows, layer 1's rows.
#[test]
fn the_push_block_is_the_layout_both_shader_stages_declare() {
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (i, v) in view_proj.iter_mut().flatten().enumerate() {
        *v = i as f32;
    }
    let frame = RingFrame::new(
        CameraRelative::new(view_proj, [100.0, 200.0, 300.0]),
        0.0,
        &crate::light::TerrainEnv::UNLIT,
    );
    let r = ring(SelectArt::Pulse);
    let block = push_block(&r, &frame);
    assert_eq!(block.len(), PUSH_FLOATS);
    assert_eq!(
        block[..16],
        (0..16).map(|i| i as f32).collect::<Vec<_>>()[..]
    );
    assert_eq!(block[16..20], [100.0, 200.0, 300.0, 2.0]);
    assert_eq!(block[20..24], [480.0, -480.0, 50.0, 0.0]);
    let art = SelectArt::Pulse.art();
    assert_eq!(block[24..28], layer_rows(&r, &art.layers[0], 0.0));
    assert_eq!(block[28..32], layer_rows(&r, &art.layers[1], 0.0));
    assert_ne!(block[24..28], block[28..32], "the layers differ at t = 0");
    // A one-layer art repeats layer 0 and says one.
    let single = push_block(&ring(SelectArt::Static), &frame);
    assert_eq!(single[19], 1.0);
    assert_eq!(single[24..28], single[28..32]);
}

/// The ground hands back the triangles under the footprint and none outside
/// the map; a malformed footprint (NaN, negative, infinite) takes nothing
/// rather than everything.
#[test]
fn the_ground_query_takes_the_triangles_under_the_footprint() {
    let (ground, stats) = RingGround::from_terrain(&flat_ground(17));
    assert_eq!(stats.patches, 16);
    assert_eq!(stats.triangles, 16 * 16 * 2);
    assert_eq!((stats.dropped_patches, stats.dropped_triangles), (0, 0));

    let mut out = Vec::new();
    // Inside one cell: that cell's two triangles.
    assert_eq!(
        ground.query([480.0 + 48.0, -480.0 - 48.0], 10.0, &mut out),
        2
    );
    assert_eq!(out.len(), 6);
    assert!(out.iter().all(|p| p[2] == 0.0));
    // A cell corner: the four cells around it (eight triangles).
    out.clear();
    assert_eq!(ground.query([480.0, -480.0], 10.0, &mut out), 8);
    out.clear();
    assert_eq!(ground.query([-5000.0, 5000.0], 50.0, &mut out), 0);
    for (centre, radius) in [
        ([480.0, -480.0], f32::NAN),
        ([480.0, -480.0], -50.0),
        ([f32::NAN, -480.0], 50.0),
        ([f32::INFINITY, -480.0], 50.0),
    ] {
        out.clear();
        assert_eq!(
            ground.query(centre, radius, &mut out),
            0,
            "{centre:?} {radius}"
        );
    }
    assert!(RingGround::default().is_empty());
}

/// A ring on a prop plane takes that plane's triangles alone
/// (plane `!= 0` → the prop geometry, never the terrain); a plane with none
/// takes nothing; a terrain reload keeps the planes; a trailing partial
/// triangle is dropped.
///
/// Fails when `query_plane` reads the terrain: the deck's height is lost.
#[test]
fn a_prop_plane_ring_takes_the_planes_triangles_alone() {
    const DECK: f32 = -120.0;
    let (mut ground, _) = RingGround::from_terrain(&flat_ground(17));
    let deck = vec![
        [400.0, -400.0, DECK],
        [600.0, -400.0, DECK],
        [600.0, -600.0, DECK],
        [400.0, -400.0, DECK],
        [600.0, -600.0, DECK],
        [400.0, -600.0, DECK],
        // A trailing partial triangle.
        [0.0, 0.0, DECK],
    ];
    assert_eq!(ground.set_planes(vec![(7, deck)]), 2);
    let mut out = Vec::new();
    assert_eq!(ground.query_plane(7, [500.0, -500.0], 10.0, &mut out), 2);
    assert!(out.iter().all(|p| p[2] == DECK), "{out:?}");
    out.clear();
    assert_eq!(ground.query_plane(8, [500.0, -500.0], 10.0, &mut out), 0);
    assert_eq!(ground.query_plane(7, [-5000.0, 5000.0], 10.0, &mut out), 0);
    // The terrain under the same point is still the terrain's.
    assert_eq!(
        ground.query([480.0 + 48.0, -480.0 - 48.0], 10.0, &mut out),
        2
    );
    assert!(out.iter().all(|p| p[2] == 0.0));
    // A terrain reload keeps the planes.
    let (reloaded, _) = RingGround::from_terrain(&flat_ground(17));
    let ground = reloaded.with_planes_of(ground);
    out.clear();
    assert_eq!(ground.query_plane(7, [500.0, -500.0], 10.0, &mut out), 2);
}

/// **The ring's pipeline culls CCW**, the client's default for the overlay's
/// material flags `0x40`: back faces under D3D9's clockwise front face. Fails
/// on `CullMode::None`, on `Cw`, or on a counter-clockwise front face.
#[test]
fn the_ring_pipeline_culls_ccw_like_the_overlay_material() {
    use vulkano::pipeline::graphics::rasterization::{CullMode, FrontFace};
    assert_eq!(super::RING_CULL, crate::FaceCull::Ccw);
    let Some(device) = crate::gpu_tests::device_or_skip("the ring pipeline's cull") else {
        return;
    };
    let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target with depth");
    let ring = super::SelectRingPass::new(&device, target.subpass()).expect("the ring builds");
    let state = ring.pipeline().rasterization_state();
    assert_eq!(state.cull_mode, CullMode::Back);
    assert_eq!(state.front_face, FrontFace::Clockwise);
}
