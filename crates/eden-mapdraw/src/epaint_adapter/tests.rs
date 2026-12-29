use eden_render::ui::{UiBlend, UiSegment};
use eden_ui::game::{
    Blend, DeviceRect, GameDraw, GameFrame, GameUpload, GameViewport, TextureRef, ViewportId,
};
use egui::epaint::{
    ClippedPrimitive, Color32, ColorImage, ImageDelta, Mesh, Pos2, Primitive, Rect, TextureId,
    Vertex,
};
use egui::{TextureOptions, TexturesDelta};

use super::{UiFrame, UiTextures, texture_id};

/// Asserts two coordinate pairs are bit-identical.
///
/// `assert_eq!` on `[f32; 2]` trips `clippy::float_cmp`, and an epsilon
/// would be the wrong instrument here: every value below is a small integer
/// scaled by 2.0, which is exact in binary floating point, so *exactly
/// equal* is the property under test. Comparing bits says that and says it
/// without an `#[allow]`.
fn assert_exact(actual: [f32; 2], expected: [f32; 2], what: &str) {
    assert_eq!(
        [actual[0].to_bits(), actual[1].to_bits()],
        [expected[0].to_bits(), expected[1].to_bits()],
        "{what}: got {actual:?}, want {expected:?}"
    );
}

/// A 1x1 opaque image, the smallest thing a delta can carry.
fn pixel(colour: Color32) -> ColorImage {
    ColorImage::new([1, 1], vec![colour])
}

#[test]
fn every_delta_for_one_texture_is_kept_in_order() {
    // Trap 2: `TexturesDelta::set` maps one id to a `SmallVec` of deltas --
    // a whole-texture write followed by per-glyph patches. Taking the first
    // would drop glyphs; reordering would land patches on the wrong pixels.
    let mut delta = TexturesDelta::default();
    let id = TextureId::Managed(0);
    delta.push(
        id,
        ImageDelta::full(pixel(Color32::RED), TextureOptions::default()),
    );
    delta.push(
        id,
        ImageDelta::partial([0, 0], pixel(Color32::GREEN), TextureOptions::default()),
    );

    let textures = UiTextures::from_delta(delta);
    let uploads = textures.uploads();
    assert_eq!(uploads.len(), 2, "both deltas must survive");
    assert_eq!(uploads[0].pixels, Color32::RED.to_array());
    assert_eq!(uploads[1].pixels, Color32::GREEN.to_array());
}

#[test]
fn uploads_come_out_in_a_stable_order() {
    // Trap 3: `TexturesDelta::set` is a `HashMap`, whose iteration order
    // varies between runs. A frame whose command buffer is not reproducible
    // cannot be compared against a recorded one, which is the whole point
    // of the offscreen harness.
    let mut delta = TexturesDelta::default();
    for index in [9_u64, 1, 5, 3] {
        delta.push(
            TextureId::Managed(index),
            ImageDelta::full(pixel(Color32::WHITE), TextureOptions::default()),
        );
    }
    let ids: Vec<u64> = UiTextures::from_delta(delta)
        .uploads()
        .iter()
        .map(|upload| upload.id.0)
        .collect();
    assert_eq!(ids, vec![1, 3, 5, 9]);
}

#[test]
fn a_carried_frames_work_stays_ahead_of_the_new_frames() {
    // The skipped-frame path: the older frame's deltas must be applied
    // first, or a patch lands before the whole-texture write it patches.
    let mut older = TexturesDelta::default();
    older.push(
        TextureId::Managed(0),
        ImageDelta::full(pixel(Color32::RED), TextureOptions::default()),
    );
    let mut newer = TexturesDelta::default();
    newer.push(
        TextureId::Managed(0),
        ImageDelta::partial([0, 0], pixel(Color32::BLUE), TextureOptions::default()),
    );

    let mut carried = UiTextures::from_delta(older);
    carried.append(UiTextures::from_delta(newer));

    let uploads = carried.uploads();
    assert_eq!(uploads.len(), 2);
    assert_eq!(uploads[0].pixels, Color32::RED.to_array());
    assert_eq!(uploads[1].pixels, Color32::BLUE.to_array());
}

/// `work`'s upload ids and free ids, unwrapped.
fn ids(work: &UiTextures) -> (Vec<u64>, Vec<u64>) {
    (
        work.uploads().iter().map(|upload| upload.id.0).collect(),
        work.frees().iter().map(|id| id.0).collect(),
    )
}

/// A frame that uploads textures 1 and 2 and frees 2 and 7.
fn work() -> UiTextures {
    let mut delta = TexturesDelta::default();
    for index in [1, 2] {
        delta.push(
            TextureId::Managed(index),
            ImageDelta::full(pixel(Color32::RED), TextureOptions::default()),
        );
    }
    delta.free.insert(TextureId::Managed(2));
    delta.free.insert(TextureId::Managed(7));
    UiTextures::from_delta(delta)
}

/// A presented frame frees each texture once and owes nothing. **Fails if**
/// the frees are dropped (the world's texture count only rose).
#[test]
fn a_presented_frame_frees_its_textures_and_owes_nothing() {
    let mut freed = Vec::new();
    let owed = work().settle(&Ok(eden_render::Frame::Presented), |id| freed.push(id.0));
    assert_eq!(freed, [2, 7]);
    assert_eq!(ids(&owed), (vec![], vec![]));
}

/// A frame that did not present, skipped or failed, frees nothing and hands
/// its uploads and frees on, less the uploads of what it frees. **Fails if**
/// either is dropped (the uploads dropped on `Err` garbled the text).
#[test]
fn a_frame_that_did_not_present_still_owes_its_textures() {
    use eden_render::{Frame, RenderError};
    for drawn in [
        Ok(Frame::SkippedNeedsResize),
        Err(RenderError::NoDepthAttachment),
    ] {
        let owed = work().settle(&drawn, |id| panic!("{id:?} freed"));
        assert_eq!(ids(&owed), (vec![1], vec![2, 7]));
        let mut freed = Vec::new();
        let _ = owed.settle(&Ok(Frame::Presented), |id| freed.push(id.0));
        assert_eq!(freed, [2, 7], "once the next frame presents");
    }
}

#[test]
fn positions_and_clip_rects_are_scaled_into_pixels() {
    // `epaint` tessellates in POINTS; `eden-render` wants framebuffer
    // PIXELS. At a scale factor of 1.0 this is the identity, which is
    // exactly why a bug here survives every test run on a 100% display.
    let mesh = Mesh {
        indices: vec![0],
        vertices: vec![Vertex {
            pos: Pos2::new(10.0, 20.0),
            uv: Pos2::new(0.25, 0.5),
            color: Color32::WHITE,
        }],
        texture_id: TextureId::Managed(0),
    };
    let primitives = [ClippedPrimitive {
        clip_rect: Rect::from_min_max(Pos2::new(2.0, 4.0), Pos2::new(6.0, 8.0)),
        primitive: Primitive::Mesh(mesh),
    }];

    let frame = UiFrame::from_primitives(&primitives, 2.0);
    let meshes = frame.meshes();
    assert_eq!(meshes.len(), 1);
    assert_exact(meshes[0].vertices[0].position, [20.0, 40.0], "position");
    // The texture coordinate is normalised, so it must NOT be scaled.
    assert_exact(meshes[0].vertices[0].tex_coord, [0.25, 0.5], "tex_coord");
    assert_exact(meshes[0].clip_rect.min, [4.0, 8.0], "clip min");
    assert_exact(meshes[0].clip_rect.max, [12.0, 16.0], "clip max");
}

#[test]
fn a_nonsense_scale_factor_falls_back_to_one() {
    let mesh = Mesh {
        indices: vec![0],
        vertices: vec![Vertex {
            pos: Pos2::new(3.0, 4.0),
            uv: Pos2::ZERO,
            color: Color32::WHITE,
        }],
        texture_id: TextureId::Managed(0),
    };
    let primitives = [ClippedPrimitive {
        clip_rect: Rect::EVERYTHING,
        primitive: Primitive::Mesh(mesh),
    }];

    for scale in [0.0, -1.0, f32::NAN] {
        let frame = UiFrame::from_primitives(&primitives, scale);
        assert_exact(
            frame.meshes()[0].vertices[0].position,
            [3.0, 4.0],
            "an unusable scale must not move the vertex",
        );
    }
}

/// A one-vertex game draw at device pixel (10, 20), straight half-alpha red,
/// clipped to (2, 4)..(6, 8) as `to_device` hands it over: with the D3D9
/// centre bias, which [`UiFrame::from_game_ui`] takes back off the clip.
fn game_frame() -> GameFrame {
    let bias = eden_ui::game::scale::PIXEL_CENTRE_BIAS;
    let mut mesh = Mesh::with_texture(TextureId::User(3));
    mesh.indices = vec![0];
    mesh.vertices = vec![Vertex {
        pos: Pos2::new(10.0, 20.0),
        uv: Pos2::new(0.25, 0.5),
        color: Color32::from_rgba_premultiplied(255, 0, 0, 128),
    }];
    GameFrame {
        draws: vec![GameDraw {
            mesh,
            clip: DeviceRect {
                x: 2.0 + bias,
                y: 4.0 + bias,
                w: 4.0,
                h: 4.0,
            },
            blend: Blend::Mod2x,
        }],
        uploads: vec![GameUpload {
            tex: TextureRef(3),
            size: [1, 1],
            rgba: std::sync::Arc::from(vec![9_u8, 8, 7, 6]),
            nearest: false,
            patch: None,
        }],
        frees: vec![TextureRef(4)],
        ..GameFrame::default()
    }
}

/// The game arm never sees `pixels_per_point`. The composed frame is
/// run at 1.0 and at 1.5; the game mesh must come out bit-identical and in
/// the draw list's own device pixels, while the egui overlay scales.
#[test]
fn the_game_arm_is_independent_of_pixels_per_point() {
    let overlay = [ClippedPrimitive {
        clip_rect: Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(8.0, 8.0)),
        primitive: Primitive::Mesh(Mesh {
            indices: vec![0],
            vertices: vec![Vertex {
                pos: Pos2::new(4.0, 4.0),
                uv: Pos2::ZERO,
                color: Color32::WHITE,
            }],
            texture_id: TextureId::Managed(0),
        }),
    }];
    let gw = game_frame();
    let at_1 = UiFrame::game_then_egui(&gw, &overlay, 1.0);
    let at_15 = UiFrame::game_then_egui(&gw, &overlay, 1.5);
    let (one, other) = (at_1.meshes(), at_15.meshes());
    assert_eq!(one.len(), 2);

    for meshes in [&one, &other] {
        let game_mesh = &meshes[0];
        assert_exact(game_mesh.vertices[0].position, [10.0, 20.0], "GW position");
        assert_exact(game_mesh.clip_rect.min, [2.0, 4.0], "GW clip min");
        assert_exact(game_mesh.clip_rect.max, [6.0, 8.0], "GW clip max");
        assert_eq!(
            game_mesh.vertices[0].color,
            [255, 0, 0, 128],
            "straight bytes"
        );
        assert_eq!(game_mesh.blend, UiBlend::Mod2x);
        assert_eq!(game_mesh.texture, texture_id(TextureId::User(3)));
        assert_eq!(meshes[1].blend, UiBlend::Premultiplied);
    }
    // The egui half does scale, so the pair above is a real control.
    assert_exact(one[1].vertices[0].position, [4.0, 4.0], "egui at 1.0");
    assert_exact(other[1].vertices[0].position, [6.0, 6.0], "egui at 1.5");
}

/// A game frame of `draws` one-vertex draws with scene slots at `slots`.
fn with_slots(draws: usize, slots: &[(u32, usize)]) -> GameFrame {
    let draw = game_frame().draws.remove(0);
    let rect = DeviceRect {
        x: 1.0,
        y: 2.0,
        w: 3.0,
        h: 4.0,
    };
    GameFrame {
        draws: vec![draw; draws],
        viewports: slots
            .iter()
            .map(|&(id, at)| GameViewport {
                id: ViewportId(id),
                at,
                rect,
                clip: rect,
            })
            .collect(),
        ..GameFrame::default()
    }
}

/// The segments as `(meshes in the run, scene id)` pairs for comparison.
fn shape(frame: &UiFrame) -> Vec<(usize, Option<u32>)> {
    let meshes = frame.meshes();
    frame
        .segments(&meshes)
        .iter()
        .map(|segment| match segment {
            UiSegment::Meshes(run) => (run.len(), None),
            UiSegment::Scene { id, .. } => (0, Some(*id)),
            UiSegment::Layer { meshes, .. } => (meshes.len(), None),
        })
        .collect()
}

/// a scene draws BEFORE `draws[at]`; `at == len` is after all,
/// several at one index keep their order, and no empty run is emitted.
#[test]
fn scene_slots_split_the_draws_in_paint_order() {
    let frame = UiFrame::from_game_ui(&with_slots(4, &[(7, 0), (8, 2), (9, 2), (10, 4)]));
    assert_eq!(
        shape(&frame),
        [
            (0, Some(7)),
            (2, None),
            (0, Some(8)),
            (0, Some(9)),
            (2, None),
            (0, Some(10)),
        ]
    );
    let meshes = frame.meshes();
    let segments = frame.segments(&meshes);
    let UiSegment::Scene { viewport, clip, .. } = segments[0] else {
        panic!("slot 0 is a scene");
    };
    assert_exact(viewport.min, [1.0, 2.0], "viewport min");
    assert_exact(clip.max, [4.0, 6.0], "clip max");
}

/// The egui overlay appended after the game layer stays one run on top,
/// after every game scene.
#[test]
fn the_egui_overlay_stays_after_the_game_scenes() {
    let mut frame = UiFrame::from_game_ui(&with_slots(2, &[(5, 1)]));
    let overlay = UiFrame::from_game_ui(&with_slots(3, &[]));
    frame.append(overlay);
    assert_eq!(shape(&frame), [(1, None), (0, Some(5)), (4, None)]);
}

#[test]
fn a_frame_with_no_slots_is_one_run() {
    assert_eq!(
        shape(&UiFrame::from_game_ui(&with_slots(3, &[]))),
        [(3, None)]
    );
    assert_eq!(shape(&UiFrame::from_game_ui(&with_slots(0, &[]))), []);
}

#[test]
fn game_uploads_are_whole_straight_and_in_the_user_id_space() {
    let textures = UiTextures::from_game_ui(&game_frame());
    let uploads = textures.uploads();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].id, texture_id(TextureId::User(3)));
    assert_ne!(uploads[0].id, texture_id(TextureId::Managed(3)));
    assert!(uploads[0].whole);
    assert_eq!(uploads[0].pixels, [9, 8, 7, 6], "no premultiply at upload");
    assert_eq!(textures.frees(), [texture_id(TextureId::User(4))]);
}
