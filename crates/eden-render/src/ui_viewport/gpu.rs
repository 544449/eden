#![allow(clippy::integer_division, reason = "test arithmetic on small fixtures")]
use super::*;
use crate::{
    gpu_tests::{device_or_skip, texel},
    light::rig_uniform,
    offscreen::OffscreenTarget,
    ui::{UiBlend, UiMesh, UiTextureId, UiTextureUpload, UiVertex},
};

const EXTENT: [u32; 2] = [64, 64];
const WHITE_TEX: UiTextureId = UiTextureId(1);
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const GREY: [u8; 4] = [128, 128, 128, 255];
const SCENE: u32 = 7;

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> UiRect {
    UiRect {
        min: [x0, y0],
        max: [x1, y1],
    }
}

/// One solid quad: four vertices and six indices.
fn quad(r: UiRect, colour: [u8; 4]) -> ([UiVertex; 4], [u32; 6]) {
    let v = |x: f32, y: f32| UiVertex {
        position: [x, y],
        tex_coord: [0.5, 0.5],
        color: colour,
    };
    (
        [
            v(r.min[0], r.min[1]),
            v(r.max[0], r.min[1]),
            v(r.max[0], r.max[1]),
            v(r.min[0], r.max[1]),
        ],
        [0, 1, 2, 2, 3, 0],
    )
}

fn mesh(q: &([UiVertex; 4], [u32; 6]), blend: UiBlend) -> UiMesh<'_> {
    UiMesh {
        texture: WHITE_TEX,
        clip_rect: UiRect::covering(EXTENT),
        vertices: &q.0,
        indices: &q.1,
        blend,
    }
}

struct Rig {
    target: OffscreenTarget,
    pass: UiPass,
    viewports: UiViewports,
    /// `prepare_slots_at`'s mode, where `compose` calls
    /// `prepare_slots`; `None`: not called.
    slots: Option<(
        vulkano::image::SampleCount,
        crate::render_scale::RenderScale,
    )>,
    /// The next frame's, after the white texel.
    uploads: Vec<UiTextureUpload<'static>>,
    /// The next frame is recorded and never submitted.
    fails: bool,
}

fn rig(what: &str) -> Option<Rig> {
    let device = device_or_skip(what)?;
    // With its LOAD twin, as `compose` has one.
    let one = crate::antialias::AntiAlias::None;
    let target = OffscreenTarget::with_depth_aa(&device, EXTENT, one).expect("a target");
    let pass = UiPass::new(&device, target.subpass()).expect("the UI pass");
    let viewports = UiViewports::new(&device, target.subpass()).expect("the viewports");
    Some(Rig {
        target,
        pass,
        viewports,
        slots: None,
        uploads: Vec::new(),
        fails: false,
    })
}

impl Rig {
    fn render(&mut self, segments: &[UiSegment<'_>]) -> Vec<u8> {
        let mut builder = self.target.begin_command_buffer().expect("begin");
        self.pass
            .upload_texture(
                &mut builder,
                &UiTextureUpload {
                    id: WHITE_TEX,
                    offset: [0, 0],
                    size: [1, 1],
                    whole: true,
                    nearest: false,
                    pixels: &[255; 4],
                },
            )
            .expect("upload");
        for upload in self.uploads.drain(..) {
            self.pass
                .upload_texture(&mut builder, &upload)
                .expect("upload");
        }
        // Where `compose` calls them: after the uploads, before the UI pass.
        self.pass
            .prepare_layers(&mut builder, segments)
            .expect("render the layers");
        self.viewports
            .prepare_targets(&mut self.pass, &mut builder)
            .expect("render the targets");
        if let Some(mode) = self.slots {
            self.viewports
                .prepare_slots_at(&mut self.pass, &mut builder, (EXTENT, segments), mode)
                .expect("render the offscreen slots");
        }
        self.target
            .begin(&mut builder, [0.0, 0.0, 1.0, 1.0])
            .expect("begin the pass");
        record_segments(
            &self.pass,
            Some(&mut self.viewports),
            (&mut builder, self.target.untracked_phase(None)),
            EXTENT,
            segments,
        )
        .expect("record");
        if std::mem::take(&mut self.fails) {
            return Vec::new();
        }
        let pixels = self.target.finish(builder).expect("submit and read back");
        // Where `compose` calls them.
        self.pass.frame_submitted();
        self.viewports.frame_submitted();
        pixels
    }
}

fn inside(r: UiRect, x: u32, y: u32) -> bool {
    let (x, y) = (
        f32::from(u16::try_from(x).unwrap_or(u16::MAX)),
        f32::from(u16::try_from(y).unwrap_or(u16::MAX)),
    );
    x >= r.min[0] && x < r.max[0] && y >= r.min[1] && y < r.max[1]
}

/// Every texel is `want(x, y)`.
fn assert_picture(pixels: &[u8], want: impl Fn(u32, u32) -> [u8; 4]) {
    for y in 0..EXTENT[1] {
        for x in 0..EXTENT[0] {
            assert_eq!(texel(pixels, EXTENT, x, y), want(x, y), "texel ({x}, {y})");
        }
    }
}

/// The part of the rect outside its window's clip is absent.
#[test]
fn a_scene_is_clipped_by_its_window() {
    let Some(mut r) = rig("a UI viewport's clip") else {
        return;
    };
    r.viewports.set_solid(SCENE, [1.0, 0.0, 0.0, 1.0]);
    let v = rect(10.0, 12.0, 30.0, 41.0);
    let clip = rect(10.0, 20.0, 22.0, 41.0);
    let pixels = r.render(&[UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip,
    }]);
    assert_picture(&pixels, |x, y| if inside(clip, x, y) { RED } else { BLUE });
}

/// A later window covers the scene; a scene in a later window covers the
/// earlier window's UI.
#[test]
fn paint_order_decides_overlap_both_ways() {
    let Some(mut r) = rig("a UI viewport's paint order") else {
        return;
    };
    r.viewports.set_solid(SCENE, [1.0, 0.0, 0.0, 1.0]);
    let v = rect(10.0, 10.0, 30.0, 30.0);
    let later = rect(20.0, 20.0, 50.0, 50.0);
    let q = quad(later, GREEN);
    let over = [mesh(&q, UiBlend::Opaque)];
    let pixels = r.render(&[
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        },
        UiSegment::Meshes(&over),
    ]);
    assert_picture(&pixels, |x, y| {
        if inside(later, x, y) {
            GREEN
        } else if inside(v, x, y) {
            RED
        } else {
            BLUE
        }
    });

    let earlier = [mesh(&q, UiBlend::Alpha)];
    let pixels = r.render(&[
        UiSegment::Meshes(&earlier),
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        },
    ]);
    assert_picture(&pixels, |x, y| {
        if inside(v, x, y) {
            RED
        } else if inside(later, x, y) {
            GREEN
        } else {
            BLUE
        }
    });
}

/// egui, recorded last with its premultiplied blend, stays on top.
#[test]
fn egui_stays_on_top_of_a_scene() {
    let Some(mut r) = rig("egui over a UI viewport") else {
        return;
    };
    r.viewports.set_solid(SCENE, [1.0, 0.0, 0.0, 1.0]);
    let v = rect(0.0, 0.0, 64.0, 64.0);
    let panel = rect(40.0, 0.0, 64.0, 64.0);
    let q = quad(panel, GREY);
    let egui = [mesh(&q, UiBlend::Premultiplied)];
    let pixels = r.render(&[
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        },
        UiSegment::Meshes(&egui),
    ]);
    assert_picture(&pixels, |x, y| if inside(panel, x, y) { GREY } else { RED });
}

/// A real scene (the placeholder prism) inks inside the slot and touches
/// nothing outside it; clipping the right half away removes exactly the
/// ink it had there.
#[test]
fn a_real_scene_stays_inside_its_clip() {
    let Some(mut r) = rig("a mesh scene in a UI viewport") else {
        return;
    };
    let scene = r
        .viewports
        .add_scene(
            SCENE,
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
        .expect("a scene");
    scene.load_placeholder().expect("the prism");
    scene.frame_on(None);
    let back = quad(rect(0.0, 0.0, 64.0, 64.0), GREY);
    let ui = [mesh(&back, UiBlend::Opaque)];
    let v = rect(8.0, 8.0, 56.0, 56.0);
    let left = rect(8.0, 8.0, 32.0, 56.0);
    let right = rect(32.0, 8.0, 56.0, 56.0);
    let inked = |pixels: &[u8], area: UiRect| {
        (0..EXTENT[1])
            .flat_map(|y| (0..EXTENT[0]).map(move |x| (x, y)))
            .filter(|&(x, y)| inside(area, x, y) && texel(pixels, EXTENT, x, y) != GREY)
            .count()
    };

    let whole = r.render(&[
        UiSegment::Meshes(&ui),
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        },
    ]);
    assert!(
        inked(&whole, left) > 0 && inked(&whole, right) > 0,
        "the prism spans both halves"
    );
    assert_picture(&whole, |x, y| {
        if inside(v, x, y) {
            texel(&whole, EXTENT, x, y)
        } else {
            GREY
        }
    });

    let clipped = r.render(&[
        UiSegment::Meshes(&ui),
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: left,
        },
    ]);
    assert_eq!(inked(&clipped, right), 0, "clipped away");
    assert_picture(&clipped, |x, y| {
        if inside(left, x, y) {
            texel(&whole, EXTENT, x, y)
        } else {
            GREY
        }
    });
}

/// A slot scene loaded on another thread ([`SceneBuilder`]) and shown
/// draws exactly what the same scene loaded in place does.
#[test]
fn a_scene_built_on_another_thread_draws_as_one_built_in_place() {
    let Some(mut r) = rig("a UI viewport scene built off the frame") else {
        return;
    };
    let framing = SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    let scene = r
        .viewports
        .add_scene(SCENE, framing, rig_uniform())
        .expect("a scene");
    scene.load_placeholder().expect("the prism");
    scene.frame_on(None);
    let back = quad(rect(0.0, 0.0, 64.0, 64.0), GREY);
    let ui = [mesh(&back, UiBlend::Opaque)];
    let v = rect(8.0, 8.0, 56.0, 56.0);
    let segments = [
        UiSegment::Meshes(&ui),
        UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        },
    ];
    let in_place = r.render(&segments);
    assert!(
        in_place.as_chunks::<4>().0.iter().any(|t| *t != GREY),
        "the prism inks"
    );

    let builder = r.viewports.scene_builder();
    let built = std::thread::spawn(move || {
        builder.scene(framing, rig_uniform(), |scene| {
            scene.load_placeholder()?;
            scene.frame_on(None);
            scene.prepare_pipelines().map(drop)
        })
    })
    .join()
    .expect("the builder thread")
    .expect("a built scene");
    assert!(r.viewports.remove(SCENE));
    r.viewports.show_scene(SCENE, built);
    assert_eq!(r.render(&segments), in_place);
}

/// The depth attachment the viewports need changes no UI texel: the same
/// meshes on the colour-only and the depth-capable pass are byte-identical,
/// and a scene slot on the colour-only pass is refused, not dropped.
#[test]
fn a_depth_capable_ui_pass_draws_the_ui_byte_identically() {
    if device_or_skip("the depth-capable UI pass").is_none() {
        return;
    }
    let mut plain = crate::OffscreenUi::headless(EXTENT).expect("colour-only");
    let mut deep = crate::OffscreenUi::headless_with_viewports(EXTENT).expect("with depth");
    assert!(plain.viewports().is_none() && deep.viewports().is_some());
    let a = quad(rect(3.5, 7.25, 40.0, 50.0), [200, 100, 50, 128]);
    let b = quad(rect(20.0, 1.0, 63.0, 30.0), [10, 220, 90, 77]);
    let meshes = [mesh(&a, UiBlend::Alpha), mesh(&b, UiBlend::Premultiplied)];
    let upload = UiTextureUpload {
        id: WHITE_TEX,
        offset: [0, 0],
        size: [1, 1],
        whole: true,
        nearest: false,
        pixels: &[255; 4],
    };
    let clear = [0.1, 0.2, 0.3, 1.0];
    let want = plain
        .render(clear, &[upload], &meshes)
        .expect("colour-only render");
    let got = deep
        .render_segments(clear, &[upload], &[UiSegment::Meshes(&meshes)])
        .expect("depth-capable render");
    assert!(
        want == got,
        "the UI's texels changed with a depth attachment"
    );

    let v = rect(0.0, 0.0, 8.0, 8.0);
    let slot = [UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip: v,
    }];
    assert!(matches!(
        plain.render_segments(clear, &[], &slot),
        Err(RenderError::NoDepthAttachment)
    ));
}

const CARD_TEX: UiTextureId = UiTextureId(0x8000_0000_0000_0042);
const CARD: u32 = 0x200;
const CARD_EXTENT: [u32; 2] = [128, 128];

/// A white-vertex quad over `r` sampling all of `texture`.
fn textured(r: UiRect) -> ([UiVertex; 4], [u32; 6]) {
    let v = |x: f32, y: f32, u: f32, w: f32| UiVertex {
        position: [x, y],
        tex_coord: [u, w],
        color: [255; 4],
    };
    (
        [
            v(r.min[0], r.min[1], 0.0, 0.0),
            v(r.max[0], r.min[1], 1.0, 0.0),
            v(r.max[0], r.max[1], 1.0, 1.0),
            v(r.min[0], r.max[1], 0.0, 1.0),
        ],
        [0, 1, 2, 2, 3, 0],
    )
}

fn card_mesh(q: &([UiVertex; 4], [u32; 6])) -> UiMesh<'_> {
    UiMesh {
        texture: CARD_TEX,
        clip_rect: UiRect::covering(EXTENT),
        vertices: &q.0,
        indices: &q.1,
        blend: UiBlend::Opaque,
    }
}

/// A dummy scene rendered into its 128² target shows through a UI quad sampling
/// it, a later window covers that quad, and the texels outlive the frame that
/// rendered them (the next frame renders nothing into the target and still
/// shows them).
#[test]
fn a_target_shows_in_a_ui_quad_under_a_later_window_across_frames() {
    let Some(mut r) = rig("a UI render target") else {
        return;
    };
    r.viewports
        .set_target_solid(CARD, CARD_TEX, CARD_EXTENT, [1.0, 0.0, 0.0, 1.0])
        .expect("a solid target");
    let card = rect(8.0, 8.0, 40.0, 40.0);
    let later = rect(30.0, 30.0, 60.0, 60.0);
    let q = textured(card);
    let g = quad(later, GREEN);
    let meshes = [card_mesh(&q), mesh(&g, UiBlend::Opaque)];
    let want = |x: u32, y: u32| {
        if inside(later, x, y) {
            GREEN
        } else if inside(card, x, y) {
            RED
        } else {
            BLUE
        }
    };
    let first = r.render(&[UiSegment::Meshes(&meshes)]);
    assert_picture(&first, want);
    assert!(
        !r.viewports.targets.values().any(|t| t.body.dirty),
        "rendered once"
    );
    let second = r.render(&[UiSegment::Meshes(&meshes)]);
    assert_picture(&second, want);
}

/// A frame that fails after its layers and targets were recorded drew none
/// of them: the next frame does, and the one after draws neither again.
/// Fails if either counts as drawn when it is recorded.
#[test]
fn a_failed_frame_leaves_its_layer_and_target_to_the_next() {
    const LAYER_TEX: UiTextureId = UiTextureId(0x8000_0000_0000_0044);
    if device_or_skip("a failed UI frame").is_none() {
        return;
    }
    let mut ui = crate::OffscreenUi::headless_with_viewports(EXTENT).expect("with depth");
    let clear = [0.0, 0.0, 1.0, 1.0];
    let white = UiTextureUpload {
        id: WHITE_TEX,
        offset: [0, 0],
        size: [1, 1],
        whole: true,
        nearest: false,
        pixels: &[255; 4],
    };
    let left = rect(0.0, 0.0, 32.0, 64.0);
    let right = rect(32.0, 0.0, 64.0, 64.0);
    let card = textured(right);
    let cards = [card_mesh(&card)];
    let (red, green) = (quad(left, RED), quad(left, GREEN));
    let runs = [
        [mesh(&red, UiBlend::Opaque)],
        [mesh(&green, UiBlend::Opaque)],
    ];
    let layer = |generation: u64, meshes| UiSegment::Layer {
        id: LAYER_TEX,
        generation,
        origin: [0, 0],
        size: [32, 64],
        clip: left,
        alpha: 255,
        meshes,
    };
    let target = |ui: &mut crate::OffscreenUi, rgba| {
        ui.viewports()
            .expect("viewports")
            .set_target_solid(CARD, CARD_TEX, CARD_EXTENT, rgba)
            .expect("a solid target");
    };
    let renders = |ui: &mut crate::OffscreenUi| {
        let viewports = ui.viewports().expect("viewports");
        viewports.targets.get(&CARD).map(|t| t.body.renders)
    };
    let want =
        |l: [u8; 4], r: [u8; 4]| move |x: u32, y: u32| if inside(left, x, y) { l } else { r };

    target(&mut ui, [1.0, 0.0, 0.0, 1.0]);
    let first = [layer(1, &runs[0]), UiSegment::Meshes(&cards)];
    let pixels = ui
        .render_segments(clear, &[white], &first)
        .expect("the first frame");
    assert_picture(&pixels, want(RED, RED));

    // Both change in a frame whose last mesh names no texture.
    target(&mut ui, [0.0, 1.0, 0.0, 1.0]);
    let unknown = [UiMesh {
        texture: UiTextureId(99),
        ..mesh(&red, UiBlend::Opaque)
    }];
    let second = [layer(2, &runs[1]), UiSegment::Meshes(&cards)];
    let failing = [second[0], second[1], UiSegment::Meshes(&unknown)];
    assert!(matches!(
        ui.render_segments(clear, &[], &failing),
        Err(RenderError::UnknownUiTexture(99))
    ));

    let pixels = ui
        .render_segments(clear, &[], &second)
        .expect("the next frame");
    assert_picture(&pixels, want(GREEN, GREEN));
    assert_eq!(renders(&mut ui), Some(2), "the failed frame's and the next");
    // Generation 2 is held now: another run under it is not drawn.
    let third = [layer(2, &runs[0]), UiSegment::Meshes(&cards)];
    let pixels = ui
        .render_segments(clear, &[], &third)
        .expect("a steady frame");
    assert_picture(&pixels, want(GREEN, GREEN));
    assert_eq!(renders(&mut ui), Some(2), "not again");
}

/// A freed binding is re-bound and re-rendered, not sampled as unknown.
#[test]
fn a_freed_target_binding_comes_back() {
    let Some(mut r) = rig("a re-bound UI render target") else {
        return;
    };
    r.viewports
        .set_target_solid(CARD, CARD_TEX, CARD_EXTENT, [0.0, 1.0, 0.0, 1.0])
        .expect("a solid target");
    let card = rect(0.0, 0.0, 64.0, 64.0);
    let q = textured(card);
    let meshes = [card_mesh(&q)];
    assert_picture(&r.render(&[UiSegment::Meshes(&meshes)]), |_, _| GREEN);
    r.pass.free_texture(CARD_TEX);
    assert_picture(&r.render(&[UiSegment::Meshes(&meshes)]), |_, _| GREEN);
    // A new target under the same texture id replaces the old image.
    r.viewports
        .set_target_solid(CARD, CARD_TEX, CARD_EXTENT, [1.0, 0.0, 0.0, 1.0])
        .expect("a replacement");
    assert_picture(&r.render(&[UiSegment::Meshes(&meshes)]), |_, _| RED);
    assert!(r.viewports.remove_target(CARD));
    assert!(!r.viewports.remove_target(CARD), "held once");
}

/// A real scene in a target: the prism inks the card over the clear
/// colour, and touching the scene re-renders it (a new clear shows).
#[test]
fn a_scene_target_renders_the_prism_over_its_background() {
    let Some(mut r) = rig("a mesh scene in a UI render target") else {
        return;
    };
    let background = [0.5, 0.5, 0.5, 1.0];
    let scene = r
        .viewports
        .add_target_scene(
            CARD,
            CARD_TEX,
            CARD_EXTENT,
            TargetBackground::Colour(background),
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
        .expect("a target scene");
    scene.load_placeholder().expect("the prism");
    scene.frame_on(None);
    let q = textured(rect(0.0, 0.0, 64.0, 64.0));
    let meshes = [card_mesh(&q)];
    let pixels = r.render(&[UiSegment::Meshes(&meshes)]);
    let grey = |p: [u8; 4]| p[0].abs_diff(128) <= 1 && p[1].abs_diff(128) <= 1;
    let inked = (0..EXTENT[1])
        .flat_map(|y| (0..EXTENT[0]).map(move |x| (x, y)))
        .filter(|&(x, y)| !grey(texel(&pixels, EXTENT, x, y)))
        .count();
    assert!(inked > 50, "the prism draws: {inked} texels");
    assert!(
        grey(texel(&pixels, EXTENT, 0, 0)),
        "the corner is background"
    );
    assert!(r.viewports.target_scene(CARD).is_some(), "touched");
    assert_eq!(r.viewports.target_texture(CARD), Some(CARD_TEX));
}

/// A target built and rendered on another thread shows without rendering
/// again; taken out, its old id freed, and shown under a new id, it keeps
/// its texels and still does not render.
#[test]
fn a_target_built_off_the_frame_shows_and_keeps_its_texels_across_ids() {
    const OTHER_TEX: UiTextureId = UiTextureId(0x8000_0000_0000_0043);
    let Some(mut r) = rig("a UI render target built off the frame") else {
        return;
    };
    let builder = r.viewports.target_builder();
    let built = std::thread::spawn(move || {
        builder.scene(
            EXTENT,
            TargetBackground::Colour([0.5, 0.5, 0.5, 1.0]),
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
            |scene| {
                scene.load_placeholder()?;
                scene.frame_on(None);
                Ok(())
            },
        )
    })
    .join()
    .expect("the builder thread")
    .expect("a built target");
    assert_eq!(built.0.renders, 1, "rendered where it was built");
    r.viewports.show_target(CARD, CARD_TEX, built);
    let q = textured(rect(0.0, 0.0, 64.0, 64.0));
    let first = r.render(&[UiSegment::Meshes(&[card_mesh(&q)])]);
    let grey = |p: [u8; 4]| p[0].abs_diff(128) <= 1 && p[1].abs_diff(128) <= 1;
    let inked = (0..EXTENT[1])
        .flat_map(|y| (0..EXTENT[0]).map(move |x| (x, y)))
        .filter(|&(x, y)| !grey(texel(&first, EXTENT, x, y)))
        .count();
    assert!(inked > 50, "the prism shows: {inked} texels");

    let taken = r.viewports.take_target(CARD).expect("held");
    assert_eq!(r.viewports.target_texture(CARD), None, "taken out");
    r.pass.free_texture(CARD_TEX);
    r.viewports.show_target(CARD, OTHER_TEX, taken);
    let other = UiMesh {
        texture: OTHER_TEX,
        ..card_mesh(&q)
    };
    let again = r.render(&[UiSegment::Meshes(&[other])]);
    assert!(again == first, "the same texels under the new id");
    let renders = r.viewports.targets.get(&CARD).map(|t| t.body.renders);
    assert_eq!(renders, Some(1), "never rendered on the frame");
}

/// A built target whose scene is dropped shows the texels it was built
/// with, exactly those of the same target keeping its scene, and is
/// never rendered again.
#[test]
fn a_target_whose_scene_is_dropped_keeps_its_texels() {
    let Some(mut r) = rig("a UI render target without its scene") else {
        return;
    };
    let build = |r: &Rig| {
        r.viewports
            .target_builder()
            .scene(
                EXTENT,
                TargetBackground::Colour([0.5, 0.5, 0.5, 1.0]),
                SceneCamera {
                    up: [0.0, 0.0, -1.0],
                    axis: [0.0, -1.0, 0.0],
                    fov_y_radians: std::f32::consts::FRAC_PI_6,
                },
                rig_uniform(),
                |scene| {
                    scene.load_placeholder()?;
                    scene.frame_on(None);
                    Ok(())
                },
            )
            .expect("a built target")
    };
    let q = textured(rect(0.0, 0.0, 64.0, 64.0));
    r.viewports.show_target(CARD, CARD_TEX, build(&r));
    let kept = r.render(&[UiSegment::Meshes(&[card_mesh(&q)])]);
    let grey = |p: [u8; 4]| p[0].abs_diff(128) <= 1 && p[1].abs_diff(128) <= 1;
    let inked = (0..EXTENT[1])
        .flat_map(|y| (0..EXTENT[0]).map(move |x| (x, y)))
        .filter(|&(x, y)| !grey(texel(&kept, EXTENT, x, y)))
        .count();
    assert!(inked > 50, "the prism shows: {inked} texels");

    let mut dropped = build(&r);
    dropped.drop_scene();
    assert!(matches!(dropped.0.content, TargetContent::Solid), "freed");
    r.viewports.show_target(CARD, CARD_TEX, dropped);
    let shown = r.render(&[UiSegment::Meshes(&[card_mesh(&q)])]);
    assert!(shown == kept, "the same texels without the scene");
    let renders = r.viewports.targets.get(&CARD).map(|t| t.body.renders);
    assert_eq!(renders, Some(1), "never rendered on the frame");
}

/// An image background is copied into the target texel for texel: a
/// 64² target drawn 1:1 over the 64² frame reproduces it exactly, and the
/// scene (here empty) draws over it.
#[test]
fn an_image_background_fills_the_target_exactly() {
    let Some(mut r) = rig("a UI render target's image background") else {
        return;
    };
    let texel_at = |x: u32, y: u32| -> [u8; 4] {
        let (x, y) = (
            u8::try_from(x * 4).unwrap_or(u8::MAX),
            u8::try_from(y * 4).unwrap_or(u8::MAX),
        );
        [x, y, 255 - x, 255]
    };
    let image: Vec<u8> = (0..EXTENT[1])
        .flat_map(|y| (0..EXTENT[0]).flat_map(move |x| texel_at(x, y)))
        .collect();
    r.viewports
        .add_target_scene(
            CARD,
            CARD_TEX,
            EXTENT,
            TargetBackground::Image(&image),
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
        .expect("a target over an image");
    let q = textured(rect(0.0, 0.0, 64.0, 64.0));
    let meshes = [card_mesh(&q)];
    assert_picture(&r.render(&[UiSegment::Meshes(&meshes)]), texel_at);
    assert!(matches!(
        r.viewports.add_target_scene(
            CARD,
            CARD_TEX,
            CARD_EXTENT,
            TargetBackground::Image(&image),
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: 0.5,
            },
            rig_uniform(),
        ),
        Err(RenderError::TextureSizeMismatch { .. })
    ));
}

/// The pregame world's slot clears its visible rect to the chapter colour
/// under a scene that draws nothing, and nowhere else.
#[test]
fn a_slot_clear_fills_only_the_visible_rect() {
    let Some(mut r) = rig("a UI viewport's colour clear") else {
        return;
    };
    r.viewports
        .add_scene(
            SCENE,
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
        .expect("an empty scene");
    r.viewports
        .set_slot_clear(SCENE, Some([1.0, 0.0, 0.0, 1.0]));
    let v = rect(10.0, 12.0, 30.0, 41.0);
    let clip = rect(10.0, 20.0, 22.0, 41.0);
    let slot = [UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip,
    }];
    assert_picture(&r.render(&slot), |x, y| {
        if inside(clip, x, y) { RED } else { BLUE }
    });
    r.viewports.set_slot_clear(SCENE, None);
    assert_picture(&r.render(&slot), |_, _| BLUE);
}

#[test]
fn a_zero_target_extent_is_refused() {
    let Some(mut r) = rig("a UI render target's extent") else {
        return;
    };
    assert!(
        r.viewports
            .set_target_solid(CARD, CARD_TEX, [0, 128], [0.0; 4])
            .is_err()
    );
    assert!(
        r.viewports
            .set_target_solid(CARD, CARD_TEX, [1 << 20, 1], [0.0; 4])
            .is_err()
    );
    assert_eq!(r.viewports.target_texture(CARD), None);
}

#[test]
fn a_scene_twice_in_one_frame_is_refused() {
    let Some(mut r) = rig("a UI viewport's one-slot rule") else {
        return;
    };
    r.viewports.set_solid(SCENE, [1.0, 0.0, 0.0, 1.0]);
    let v = rect(0.0, 0.0, 8.0, 8.0);
    let slot = UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip: v,
    };
    let mut builder = r.target.begin_command_buffer().expect("begin");
    r.target
        .begin(&mut builder, [0.0; 4])
        .expect("begin the pass");
    let got = record_segments(
        &r.pass,
        Some(&mut r.viewports),
        (&mut builder, None),
        EXTENT,
        &[slot, slot],
    );
    assert!(matches!(got, Err(RenderError::Vulkan { .. })), "{got:?}");
}

/// The pregame backdrop's slot (a clear, set offscreen) at 4x
/// MSAA and at a 200 % render scale draws the in-pass picture with its
/// edges changed, never outside its clip; back at one sample and 100 %
/// it is the in-pass picture exactly, recorded in the UI pass again.
#[test]
fn an_offscreen_slot_draws_the_in_pass_picture_antialiased() {
    use crate::render_scale::RenderScale;
    use vulkano::image::SampleCount;
    const SLOT_TEX: UiTextureId = UiTextureId(1 << 61);
    let Some(mut r) = rig("a UI viewport slot drawn offscreen") else {
        return;
    };
    let scene = r
        .viewports
        .add_scene(
            SCENE,
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
        .expect("a scene");
    scene.load_placeholder().expect("the prism");
    scene.frame_on(None);
    r.viewports
        .set_slot_clear(SCENE, Some([1.0, 0.0, 0.0, 1.0]));
    r.viewports.set_slot_offscreen(SCENE, Some(SLOT_TEX));
    let v = rect(8.0, 8.0, 56.0, 56.0);
    let clip = rect(8.0, 8.0, 40.0, 56.0);
    let slot = [UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip,
    }];
    let differing = |a: &[u8], b: &[u8]| {
        (0..EXTENT[1])
            .flat_map(|y| (0..EXTENT[0]).map(move |x| (x, y)))
            .filter(|&(x, y)| texel(a, EXTENT, x, y) != texel(b, EXTENT, x, y))
            .count()
    };
    let in_pass = r.render(&slot);
    assert!(
        (0..EXTENT[1])
            .any(|y| (0..EXTENT[0])
                .any(|x| inside(clip, x, y) && texel(&in_pass, EXTENT, x, y) != RED)),
        "the prism draws"
    );
    let whole = EXTENT[0] * EXTENT[1];
    for mode in [
        (SampleCount::Sample4, RenderScale::Off),
        (SampleCount::Sample1, RenderScale::X200),
        (SampleCount::Sample4, RenderScale::X200),
    ] {
        r.slots = Some(mode);
        let drawn = r.render(&slot);
        assert_eq!(r.viewports.slot_texture(SCENE), Some(SLOT_TEX), "{mode:?}");
        let changed = differing(&drawn, &in_pass);
        assert!(changed > 0, "{mode:?}: the edges change");
        assert!(
            u32::try_from(changed).unwrap_or(u32::MAX) < whole / 8,
            "{mode:?}: the same picture ({changed} texels differ)"
        );
        assert_picture(&drawn, |x, y| {
            if inside(clip, x, y) {
                texel(&drawn, EXTENT, x, y)
            } else {
                BLUE
            }
        });
    }
    r.slots = Some((SampleCount::Sample1, RenderScale::Off));
    let plain = r.render(&slot);
    assert_eq!(r.viewports.slot_texture(SCENE), None);
    assert_eq!(differing(&plain, &in_pass), 0, "back in the UI pass");
}

/// A scene's water draws on the scene's camera inside its rect:
/// the half below the horizon is water, the half above keeps the slot's
/// clear, and outside the rect the UI's clear shows (the water's own
/// viewport at the slot's origin, clipped as the scene is). Without the
/// water the whole rect is the clear.
///
/// Fixture: an empty scene posed level 100 units above the plane `z = 0`
/// (the game's up is -Z; the nearest water in view lies past the near plane),
/// a rect off the target's origin, the pregame's 28072
/// disc, a solid pattern.
#[test]
fn a_scene_water_draws_below_the_horizon_inside_its_rect() {
    use crate::{
        ScenePose,
        ui_viewport::scene_water::{SceneWaterDesc, SceneWaterParams},
        water::WaterShading,
        water::disc::{PlanePlacement, build_water_disc},
    };
    let Some(mut r) = rig("a UI viewport scene's water") else {
        return;
    };
    let framing = SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_3,
    };
    r.viewports
        .add_scene(SCENE, framing, rig_uniform())
        .expect("a scene")
        .set_pose(Some(ScenePose {
            eye: [0.0, -200.0, -100.0],
            target: [0.0, 0.0, -100.0],
        }));
    r.viewports
        .set_slot_clear(SCENE, Some([0.0, 1.0, 0.0, 1.0]));
    let v = rect(8.0, 8.0, 56.0, 56.0);
    let segments = [UiSegment::Scene {
        id: SCENE,
        viewport: v,
        clip: v,
    }];
    let disc = build_water_disc(28_072.0, &PlanePlacement::game_water(0.0).expect("a plane"))
        .expect("a disc");
    let white = [255_u8; 4];
    let water = SceneWaterDesc {
        disc: &disc,
        shading: WaterShading::new([1.0, 0.0, 0.0, 0.5], [0.0, 0.0, 1.0, 0.75]),
        pattern: Some((1, 1, &white)),
        perturb: None,
        params: SceneWaterParams {
            plane_z: 0.0,
            flow: [0.707, 0.707],
            pattern_scroll_speed: 1.0,
            pattern_uv_scale: 1.0,
            fresnel_const: 0.1,
            perturb_uv_scale: 1.0,
            perturb_scroll_speed: 1.0,
            bump_env_scale: 1.0,
            technique: 4.0,
        },
    };
    r.viewports
        .set_scene_water(SCENE, Some(&water))
        .expect("the water");
    // In the UI pass, then offscreen at 4x MSAA, where the reflection draws
    // the scene in passes of its own.
    let scale = crate::render_scale::RenderScale::Off;
    for slots in [None, Some((vulkano::image::SampleCount::Sample4, scale))] {
        let texture = slots.map(|_| UiTextureId(1 << 61));
        r.viewports.set_slot_offscreen(SCENE, texture);
        r.slots = slots;
        let pixels = r.render(&segments);
        assert_eq!(r.viewports.slot_texture(SCENE), texture);
        let mut wet = 0;
        for y in 0..EXTENT[1] {
            for x in 0..EXTENT[0] {
                let t = texel(&pixels, EXTENT, x, y);
                if !inside(v, x, y) {
                    assert_eq!(t, BLUE, "{slots:?}: outside the rect at ({x}, {y})");
                } else if y < 30 {
                    assert_eq!(t, GREEN, "{slots:?}: above the horizon at ({x}, {y})");
                } else if y > 34 {
                    assert_ne!(t, GREEN, "{slots:?}: below the horizon at ({x}, {y})");
                    wet += 1;
                }
            }
        }
        assert!(wet > 0, "{slots:?}");
    }
    r.viewports.set_slot_offscreen(SCENE, None);
    r.slots = None;

    r.viewports.set_scene_water(SCENE, None).expect("no water");
    let pixels = r.render(&segments);
    assert_picture(&pixels, |x, y| if inside(v, x, y) { GREEN } else { BLUE });

    // The reflection draws the scene's parts with the slot's pipelines: an
    // MSAA slot's pass must fit the reflection's (else the draw is refused).
    r.viewports
        .set_scene_water(SCENE, Some(&water))
        .expect("the water");
    let scene = r.viewports.scene(SCENE).expect("the scene");
    scene.load_placeholder().expect("the prism");
    r.viewports
        .set_slot_offscreen(SCENE, Some(UiTextureId(1 << 61)));
    r.slots = Some((vulkano::image::SampleCount::Sample4, scale));
    r.render(&segments);
}

/// More meshes in one call than `UiPass` records inline: the picture is the
/// one of the same meshes a few a call, over several breaks in one frame with a
/// slot and a layer between them, with textures uploaded and patched in the
/// frame that draws them or one before, and with a render target.
///
/// A texture uploaded in a frame that does not sample it still needs its barrier
/// in the first that does (`UiPass::record_in`); no picture shows that here, so
/// the pass's own list is looked at.
#[test]
fn many_meshes_in_one_call_draw_as_a_few_a_call() {
    const PAINT: UiTextureId = UiTextureId(2);
    const TARGET: UiTextureId = UiTextureId(3);
    let at = |v: usize| f32::from(u16::try_from(v).expect("small"));
    let quads: Vec<_> = (0..100_usize)
        .map(|n| {
            let [x, y] = [at(n * 7 % 50), at(n * 11 % 50)];
            let c = u8::try_from(n).expect("small");
            quad(rect(x, y, x + 14.0, y + 14.0), [c * 2, 255 - c, 90, 200])
        })
        .collect();
    let many: Vec<UiMesh<'_>> = quads
        .iter()
        .enumerate()
        .map(|(n, q)| UiMesh {
            texture: [WHITE_TEX, PAINT, TARGET][n % 3],
            clip_rect: rect(at(n % 5), 0.0, 60.0, at(64 - n % 7)),
            ..mesh(q, UiBlend::ALL[n % UiBlend::ALL.len()])
        })
        .collect();
    let upload = |pixels: &'static [u8], size, whole| UiTextureUpload {
        id: PAINT,
        offset: [0, 0],
        size,
        pixels,
        whole,
        nearest: false,
    };
    let whole = upload(&[200, 40, 90, 255, 30, 220, 70, 128], [2, 1], true);
    let patches = [[90, 200, 10, 255], [10, 60, 230, 200]];
    let [first, second] = [0, 1].map(|n: usize| {
        let pixels: &'static [u8] = Box::leak(Box::new(patches[n]));
        upload(pixels, [1, 1], false)
    });

    let mut pictures = Vec::new();
    for a_call in [many.len(), 10] {
        let Some(mut r) = rig("many UI meshes in one call") else {
            return;
        };
        r.viewports.set_solid(SCENE, [1.0, 0.0, 0.0, 1.0]);
        r.viewports
            .set_target_solid(9, TARGET, [2, 2], [0.8, 0.1, 0.9, 1.0])
            .expect("a target");
        let v = rect(10.0, 10.0, 40.0, 40.0);
        let slot = UiSegment::Scene {
            id: SCENE,
            viewport: v,
            clip: v,
        };
        let layer = UiSegment::Layer {
            id: UiTextureId(4),
            generation: 1,
            origin: [20, 20],
            size: [40, 40],
            clip: rect(20.0, 20.0, 60.0, 60.0),
            alpha: 200,
            meshes: &many,
        };
        let pieces = || many.chunks(a_call).map(UiSegment::Meshes);
        let all: Vec<UiSegment<'_>> = pieces()
            .chain([slot])
            .chain(pieces())
            .chain([layer])
            .chain(pieces())
            .collect();
        let breaks = a_call == many.len();
        for early in [Some(whole), None, Some(first), None] {
            // Uploaded, not sampled; then sampled in the next frame.
            if let Some(early) = early {
                r.uploads.push(early);
                r.render(&[]);
                // A failed frame that sampled it does not count.
                r.fails = true;
                r.render(&all);
                r.render(&[]);
                assert!(r.pass.uploaded.contains(&PAINT));
            } else {
                pictures.push(r.render(&all));
                assert_eq!(r.pass.uploaded.contains(&PAINT), !breaks);
            }
        }
        r.uploads.push(second);
        pictures.push(r.render(&all));
    }
    let (breaks, inline) = pictures.split_at(3);
    assert!(breaks == inline, "the pictures differ");
    assert!(
        breaks[0] != breaks[1] && breaks[1] != breaks[2],
        "a patch shows"
    );
}
