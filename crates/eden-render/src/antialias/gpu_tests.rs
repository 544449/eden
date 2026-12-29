#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]
use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::{AntiAlias, MsaaLevel, samples_for, subpass_samples};
use crate::gpu_tests::device_or_skip;
use crate::light::rig_uniform;
use crate::mesh::Transform;
use crate::{
    DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry, PartId, RenderDevice, Scene,
    SceneCamera, Subject,
};

const EXTENT: [u32; 2] = [48, 48];
/// The triangle's flat colour (red channel), and the clear's.
const LIT: u8 = 255;
const CLEAR: u8 = 0;

const LEVELS: [MsaaLevel; 3] = [MsaaLevel::X2, MsaaLevel::X4, MsaaLevel::X8];

fn framing() -> SceneCamera {
    SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    }
}

/// A white right triangle in the `y = 0` plane, its hypotenuse a diagonal
/// across the view; position only, so `mesh.frag` draws it flat.
fn triangle() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let corners: [[f32; 3]; 4] = [
        [-50.0, 0.0, -50.0],
        [50.0, 0.0, -50.0],
        [-50.0, 0.0, 50.0],
        // Unused by the indices: it stretches the framed box to a square.
        [50.0, 0.0, 50.0],
    ];
    let vertices = corners
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let indices = [0_u16, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
    let desc = MeshDesc::bare(4, NonZeroU16::new(12).unwrap_or(NonZeroU16::MAX), 3);
    (desc, vertices, indices)
}

/// The triangle drawn into a target under `mode`; the red channel.
fn shot(device: &RenderDevice, mode: AntiAlias) -> Vec<u8> {
    shot_breaking(device, mode, false)
}

/// [`shot`], and with `breaks` an empty untracked run executed through
/// the target's twin phase after the triangle (the pass ends and resumes
/// in its LOAD twin).
fn shot_breaking(device: &RenderDevice, mode: AntiAlias, breaks: bool) -> Vec<u8> {
    let target = OffscreenTarget::with_depth_aa(device, EXTENT, mode).expect("a target");
    let (mut scene, _) = triangle_scene(device, &target, Subject::Character);
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("the pass begins");
    scene
        .record(&mut builder, EXTENT)
        .expect("the scene records");
    if breaks {
        use crate::oit::OitPhase as _;
        let mut phase = target
            .untracked_phase(None)
            .expect("an MSAA target has a twin");
        #[allow(clippy::cast_precision_loss, reason = "a small constant extent")]
        let viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [EXTENT[0] as f32, EXTENT[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let run = crate::untracked::Recorder::new(device, phase.untracked_subpass(), viewport)
            .expect("a recorder")
            .finish()
            .expect("an empty run");
        phase
            .execute_untracked(&mut builder, run)
            .expect("the pass breaks and resumes");
    }
    red_channel(&target.finish(builder).expect("read back"))
}

/// A scene built for `target` holding the white triangle as a part of
/// `subject`.
fn triangle_scene(
    device: &RenderDevice,
    target: &OffscreenTarget,
    subject: Subject,
) -> (Scene, PartId) {
    let depth = DepthAttachment::new(device).expect("a depth format");
    let mut scene =
        Scene::new(device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let (desc, vertices, indices) = triangle();
    let part = scene
        .load(
            subject,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-50.0, -1.0, -50.0],
                max: [50.0, 1.0, 50.0],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the triangle loads");
    (scene, part)
}

/// One frame of `scene` recorded into `target` over black: the RGBA8 pixels.
fn record(target: &OffscreenTarget, scene: &mut Scene) -> Vec<u8> {
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("the pass begins");
    scene
        .record(&mut builder, target.world_extent())
        .expect("the scene records");
    target.finish(builder).expect("read back")
}

/// Each pixel's red channel.
fn red_channel(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
}

/// The pixels lit in each of red, green and blue.
fn lit_per_channel(rgba: &[u8]) -> [usize; 3] {
    let mut lit = [0; 3];
    for p in rgba.as_chunks::<4>().0 {
        for (n, c) in lit.iter_mut().zip(p) {
            *n += usize::from(*c == LIT);
        }
    }
    lit
}

/// `mov r0, c0` (`ps_1_1`) with `c0` green, drawn
/// by `dx9s.vert` with no stage and no texture.
fn green_material() -> crate::dx9s::draw::Dx9sMaterial {
    coloured_material([0.0, 1.0, 0.0, 1.0], crate::FogTarget::Haze)
}

/// [`green_material`] with `c0` `colour`, fogged toward `fog` (another
/// target is another module, so another pipeline).
fn coloured_material(colour: [f32; 4], fog: crate::FogTarget) -> crate::dx9s::draw::Dx9sMaterial {
    use crate::dx9s::draw::Dx9sMaterial;
    use crate::dx9s::vertex::{VertexInputs, VertexUniform};
    use crate::dx9s::{
        Dest, Dialect, File, Instruction, Modifier, Op, Options, PassState, Program, Reg, Source,
        TexForm, Version, translate,
    };
    let program = Program {
        version: Version { major: 1, minor: 1 },
        instructions: vec![Instruction {
            op: Op::Mov,
            dst: Dest {
                reg: Reg {
                    file: File::Temp,
                    index: 0,
                },
                mask: 0b1111,
                saturate: false,
                shift: 0,
            },
            src: vec![Source {
                reg: Reg {
                    file: File::Const,
                    index: 0,
                },
                swizzle: [0, 1, 2, 3],
                modifier: Modifier::None,
            }],
            co_issue: false,
            tex: TexForm::Plain,
        }],
        defs: Vec::new(),
        samplers: Vec::new(),
    };
    let state = PassState {
        blend: None,
        alpha_test: None,
        fog,
        samplers: Vec::new(),
    };
    let translated = translate(
        &program,
        &Options {
            dialect: Dialect::D3d9,
            projected: 0,
            epilogue: state.epilogue(),
            plates: 0,
            sun: 0,
            ao: false,
            surface: false,
            air: false,
            painted: false,
            glow: false,
        },
    )
    .expect("translates");
    let vertex = VertexUniform::new(
        &[],
        0,
        translated.colours,
        &VertexInputs {
            uv_sets: 0,
            has_normal: false,
            has_frame: false,
            directional: 2,
            tex_trans: [[[0.0; 4]; 2]; 8],
        },
    )
    .expect("no stage");
    let mut constants = [[0.0; 4]; 32];
    constants[0] = colour;
    Dx9sMaterial {
        translated,
        vertex,
        authored: None,
        post: false,
        constants,
        model_colour: 0,
        state,
        textures: Vec::new(),
        cubes: Vec::new(),
        cull: crate::FaceCull::None,
        depth: crate::DepthRule::OPAQUE,
        air: true,
        pass_flags: 0,
        output_alpha: Err(crate::dx9s::caster::AlphaRefusal::Unresolved),
    }
}

/// Agents blinked when first hovered: **a part re-staged onto translated
/// passes that are not built yet keeps drawing its old ones, and passes
/// asked for ahead are there on the frame they are set**. Fixture: the
/// triangle on its green pass, the scene building on workers as the
/// window's does. Red (another module) is set: the very next frame still
/// shows the green triangle, and red once its pipeline is built. Blue is
/// asked for ahead (`build_dx9s_later`) and, once built, shows on the
/// first frame after it is set.
///
/// Fails on: `set_dx9s` clearing the part's passes while the new ones build:
/// the frame after the red is set has no triangle.
#[test]
fn a_restaged_translated_part_never_misses_a_frame() {
    let Some(device) = device_or_skip("a translated part re-staged") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let (mut scene, part) = triangle_scene(&device, &target, Subject::Character);
    assert!(
        scene
            .set_dx9s(part, vec![green_material()])
            .expect("the pass prepares")
    );
    let frame = |scene: &mut Scene| lit_per_channel(&record(&target, scene));
    let [_, green, _] = frame(&mut scene);
    assert!(green > 0, "the green triangle");
    scene.set_async_pipelines(true);
    let red = coloured_material([1.0, 0.0, 0.0, 1.0], crate::FogTarget::Black);
    let blue = coloured_material([0.0, 0.0, 1.0, 1.0], crate::FogTarget::White);
    scene
        .build_dx9s_later(part, std::slice::from_ref(&blue))
        .expect("a worker starts");
    assert!(scene.set_dx9s(part, vec![red]).expect("set"));
    let [r, g, _] = frame(&mut scene);
    assert_eq!(
        r + g,
        green,
        "the triangle draws on the frame it is re-staged"
    );
    let wait = std::time::Duration::from_millis(20);
    let mut shown = [0; 3];
    for _ in 0..1000 {
        shown = frame(&mut scene);
        assert_eq!(shown[0] + shown[1], green, "never a frame without it");
        if shown[0] > 0 {
            break;
        }
        std::thread::sleep(wait);
    }
    assert_eq!(shown[0], green, "the red pass once built");
    for _ in 0..1000 {
        if scene.dx9s_built(part, std::slice::from_ref(&blue)) {
            break;
        }
        std::thread::sleep(wait);
    }
    assert!(scene.set_dx9s(part, vec![blue]).expect("set"));
    let [_, _, b] = frame(&mut scene);
    assert_eq!(b, green, "a pass asked for ahead shows on its first frame");
}

/// The device of the tests of builds made beside the frames.
fn aside_device() -> Option<RenderDevice> {
    device_or_skip("translated passes built beside the frames")
}

/// The white triangle in a scene that builds on workers, as the window's does.
fn aside(device: &RenderDevice) -> (OffscreenTarget, Scene, PartId) {
    let target = OffscreenTarget::with_depth_aa(device, EXTENT, AntiAlias::None).expect("a target");
    let (mut scene, part) = triangle_scene(device, &target, Subject::Props);
    scene.set_async_pipelines(true);
    (target, scene, part)
}

/// One recorded frame's lit pixels: white ones (the stage path) and green.
fn white_and_green(target: &OffscreenTarget, scene: &mut Scene) -> (usize, usize) {
    let rgba = record(target, scene);
    let count = |of: [u8; 3]| {
        let pixels = rgba.as_chunks::<4>().0.iter();
        pixels.filter(|p| p.starts_with(&of)).count()
    };
    (count([LIT, LIT, LIT]), count([CLEAR, LIT, CLEAR]))
}

/// **A prop whose passes are not built yet is not there at all, and then
/// there with its shadow**: never in the stage path's colours, and no shadow
/// before it.
///
/// Fails when a waiting part is left in the caster lists, or the lists are not
/// built again when it comes in.
#[test]
fn a_waiting_prop_comes_in_with_its_shadow() {
    let Some(device) = aside_device() else {
        return;
    };
    let (target, mut scene, part) = aside(&device);
    assert!(scene.set_dx9s(part, vec![green_material()]).expect("set"));
    assert_eq!(scene.dx9s_waiting(), 1);
    assert!(
        scene.shadow_casters().is_empty(),
        "a shadow without its prop"
    );
    let mut green = 0;
    for _ in 0..1000 {
        let (white, now) = white_and_green(&target, &mut scene);
        assert_eq!(white, 0, "the stage path's colours");
        green = now;
        if green > 0 {
            break;
        }
        assert!(scene.shadow_casters().is_empty());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(green > 0, "it came in");
    assert_eq!(scene.dx9s_waiting(), 0);
    assert_eq!(scene.shadow_casters().len(), 1);
}

/// **A build that fails hides no prop for good**: it draws by the stage path,
/// as one refused at once; but a prop that bends the scene behind it stays
/// hidden, and neither is waited for.
///
/// Fails when a failed build is still waited for, or a bending prop takes the
/// stage path.
#[test]
fn a_failed_build_leaves_a_prop_its_stage_path() {
    let Some(device) = aside_device() else {
        return;
    };
    let (target, mut scene, part) = aside(&device);
    for post in [true, false] {
        // A module of its own for each: nothing of it is built.
        let fog = if post {
            crate::FogTarget::Black
        } else {
            crate::FogTarget::White
        };
        let mut material = coloured_material([0.0, 1.0, 0.0, 1.0], fog);
        material.post = post;
        scene.fail_dx9s(part, &material);
        assert!(scene.set_dx9s(part, vec![material]).expect("set"));
        // The stage path's own pipeline is built beside the frames too.
        let _keys = scene.prepare_pipelines().expect("the pipelines");
        let (white, green) = white_and_green(&target, &mut scene);
        assert_eq!(green, 0);
        assert_eq!(white > 0, !post, "bends the scene: {post}");
        assert_eq!(scene.dx9s_waiting(), 0);
        assert_eq!(scene.shadow_casters().len(), usize::from(!post));
    }
}

/// **A map shown while its pipelines are built never shows half a part**: a
/// part of two passes is hidden, without a shadow, until both are there; and
/// the record it comes in with counts it.
///
/// Fails when a part is drawn while it waits, or its later pass is not waited
/// for.
#[test]
fn a_part_comes_in_with_all_its_passes() {
    let Some(device) = aside_device() else {
        return;
    };
    let (target, mut scene, part) = aside(&device);
    let glow = crate::LaterPass {
        stages: crate::StageMaterial {
            program: crate::StageProgram::LEGACY,
            textures: std::array::from_fn(|_| None),
            tfactor: crate::StageMaterial::WHITE,
            uv_transforms: crate::StageMaterial::NO_UV_TRANSFORMS,
        },
        blend: Some(crate::Blend::DEPTH_ONLY),
        alpha_test: None,
        depth_func: crate::DepthFunc::Equal,
        biased: false,
    };
    assert!(scene.set_later_passes(part, vec![glow]));
    let _asked = scene
        .queue_pipelines(None)
        .expect("the builds are asked for");
    assert_eq!(scene.stage_waits_of(part), Some(2), "both passes");
    assert_eq!(scene.parts_waiting(), 1);
    assert!(
        scene.shadow_casters().is_empty(),
        "a shadow without its part"
    );
    let mut white = 0;
    for _ in 0..1000 {
        (white, _) = white_and_green(&target, &mut scene);
        assert_eq!(white > 0, scene.parts_waiting() == 0, "hidden or whole");
        assert_eq!(scene.parts_came_in(), usize::from(white > 0));
        if white > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(white > 0, "it came in");
    assert_eq!(scene.shadow_casters().len(), 1);
    let _again = white_and_green(&target, &mut scene);
    assert_eq!(scene.parts_came_in(), 0, "once");
}

/// **Nothing is waited for that cannot come**: neither a part that was removed
/// while it waited, for either kind of pass, nor one whose build failed, which
/// stays hidden.
///
/// Fails when the parts are not counted again as a subject goes, or a failed
/// build is waited for.
#[test]
fn a_part_that_cannot_come_is_not_waited_for() {
    let Some(device) = aside_device() else {
        return;
    };
    let (_target, mut scene, part) = aside(&device);
    assert!(scene.set_dx9s(part, vec![green_material()]).expect("set"));
    assert_eq!(scene.dx9s_waiting(), 1);
    scene.clear_subject(Subject::Props);
    assert_eq!(scene.parts_waiting(), 0, "its translated passes");

    // The same device: nothing has asked it for a stage pipeline yet.
    let (_target, mut scene, _part) = aside(&device);
    let _asked = scene
        .queue_pipelines(None)
        .expect("the builds are asked for");
    assert_eq!(scene.parts_waiting(), 1);
    scene.clear_subject(Subject::Props);
    assert_eq!(scene.parts_waiting(), 0, "its stage passes");

    // A device of its own: a stage pipeline already built is not waited for.
    let Some(device) = aside_device() else {
        return;
    };
    let (target, mut scene, part) = aside(&device);
    let _asked = scene
        .queue_pipelines(None)
        .expect("the builds are asked for");
    scene.fail_stage(part);
    let (white, _) = white_and_green(&target, &mut scene);
    assert_eq!((white, scene.parts_waiting()), (0, 0), "a failed build");
}

/// **A stage part and a translated part of one agent (one box, so one
/// distance) in a band drawn back to front go in the order of their own
/// bounds, whichever program draws them**, and one without a bound goes
/// before them. Fixture: two triangles on one another without a depth test, so
/// the last drawn shows; red by the stage program, green by a translated
/// pass. Parts drawn on their own (props) go by the nearest point too, of
/// their sort bound or else of their box: a light shaft round the eye draws
/// over the waterfall in it, wherever the shaft's centre is.
///
/// Fails on the splice placed by the box distance alone (a tie: green always
/// last), an unkeyed part keyed as the nearest, or a box taken by its centre.
#[test]
fn siblings_take_their_own_bounds_order_whatever_draws_them() {
    let Some(device) = device_or_skip("siblings by their own bounds") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let (desc, vertices, indices) = triangle();
    let mut load = |base_colour| {
        let part = scene
            .load(
                Subject::Character,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [-50.0, -1.0, -50.0],
                    max: [50.0, 1.0, 50.0],
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour,
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("the triangle loads");
        let untested = crate::DepthRule {
            test: false,
            write: false,
            ..crate::DepthRule::OPAQUE
        };
        let band = crate::DrawBand::new(11).expect("a band");
        assert!(scene.set_draw_state(part, untested, band));
        part
    };
    let red = load([1.0, 0.0, 0.0]);
    let green = load([1.0, 1.0, 1.0]);
    assert!(
        scene
            .set_dx9s(green, vec![green_material()])
            .expect("the pass prepares")
    );
    // The eye looks along +y: a bound at y -10 is nearer than one at 10.
    let near = Some(([0.0, -10.0, 0.0], 1.0));
    let far = Some(([0.0, 10.0, 0.0], 1.0));
    // Around the far centre, but reaching nearer than `near` does.
    let wide = Some(([0.0, 10.0, 0.0], 30.0));
    let shows_green = |scene: &mut Scene| {
        let rgba = record(&target, scene);
        let count = |k: usize| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[k] == LIT)
                .count()
        };
        let (r, g) = (count(0), count(1));
        assert!((r > 0) != (g > 0), "one of them shows: {r} red, {g} green");
        g > 0
    };
    let mut green_shows = |red_bound, green_bound| {
        assert!(scene.set_sibling_bound(red, red_bound));
        assert!(scene.set_sibling_bound(green, green_bound));
        shows_green(&mut scene)
    };
    assert!(green_shows(far, near), "the nearer translated part is last");
    assert!(!green_shows(near, far), "the nearer stage part is last");
    assert!(!green_shows(wide, near), "the nearest point counts");
    assert!(green_shows(None, far), "an unkeyed part goes first");
    assert!(!green_shows(near, None), "a translated one too");
    assert!(green_shows(None, None), "a tie of the boxes");
    // Parts on their own, by their boxes: red's reaches nearer, round a
    // farther centre.
    for (part, y) in [(red, [-80.0, 100.0]), (green, [-11.0, -9.0])] {
        let (min, max) = ([-50.0, y[0], -50.0], [50.0, y[1], 50.0]);
        assert!(scene.set_transform(part, Transform::IDENTITY, min, max));
    }
    assert!(!shows_green(&mut scene), "the nearest point of the box");
    assert!(scene.set_sort_bound(red, far) && scene.set_sort_bound(green, near));
    assert!(shows_green(&mut scene), "the sort bound over the box");
    assert!(scene.set_sort_bound(red, wide));
    assert!(!shows_green(&mut scene), "the nearest point of the bound");
}

/// **A see-through translated part is drawn before the first draw of the late
/// pass where the queue has it there**: a waterfall behind a light shaft stays
/// lit when a soft edge anywhere in the frame turns the pair on. Fixture: a
/// green over layer, a red additive one nearer in its band, and beside them a
/// black rim for the pair (one behind them would write its depth first in the
/// late pass); both colours show. The order without the rim is the
/// reference. With the eye inside both bounds they tie, and the light still
/// goes last. Seen from behind it goes after a haze, not after a cut-out.
///
/// Fails when the splices due at a run that begins a pass are left until the
/// run after it, or a tie is left to the depth behind the eye (green covers the
/// red); when every tied light goes last (red shows over the cut-out); or when
/// ties go by load order (the farther part covers the nearer).
#[test]
#[expect(clippy::too_many_lines, reason = "one scene, every order of its parts")]
fn a_layer_due_before_the_first_late_draw_is_under_it() {
    use crate::{Blend, BlendFactor, DepthRule, DrawBand, SoftAlpha};
    let Some(device) = device_or_skip("a layer before the first late draw") else {
        return;
    };
    let mut map =
        crate::offscreen_map::OffscreenMap::new(&device, EXTENT, framing(), rig_uniform())
            .expect("a map");
    let (desc, _, indices) = triangle();
    let over = Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::InvSrcAlpha,
    };
    let add = Blend {
        dst: BlendFactor::One,
        ..over
    };
    let mut load = |base_colour, [x, y]: [f32; 2], (blend, write, band)| {
        let vertices: Vec<u8> = [
            [x, y, -50.0],
            [x + 100.0, y, -50.0],
            [x, y, 50.0],
            [50.0; 3],
        ]
        .iter()
        .flatten()
        .flat_map(|v: &f32| v.to_le_bytes())
        .collect();
        let scene = map.scene();
        let part = scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [x, y, -50.0],
                    max: [x + 100.0, y, 50.0],
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour,
                    atlas: None,
                    blend: Some(blend),
                    alpha_test: None,
                },
            )
            .expect("the triangle loads");
        let depth = DepthRule {
            write,
            ..DepthRule::OPAQUE
        };
        let band = DrawBand::new(band).expect("a band");
        assert!(scene.set_draw_state(part, depth, band));
        part
    };
    let rim = load([0.0; 3], [60.0, 20.0], (over, true, 10));
    let layer = load([1.0; 3], [-50.0, 0.0], (over, true, 11));
    let shaft = load([1.0, 0.0, 0.0], [-50.0, -20.0], (add, false, 11));
    let sheet = load([1.0, 0.0, 0.0], [-50.0, -20.0], (over, false, 11));
    let mut material = green_material();
    material.state.blend = Some(over);
    let scene = map.scene();
    assert!(
        scene
            .set_dx9s(layer, vec![material])
            .expect("the pass prepares")
    );
    assert!(scene.set_soft_alpha(layer, SoftAlpha::Whole));
    assert!(scene.set_soft_alpha(rim, SoftAlpha::Rim));
    scene.set_pose(Some(crate::ScenePose {
        eye: [0.0, -400.0, 0.0],
        target: [0.0; 3],
    }));
    assert!(scene.set_hidden(sheet, true));
    // Then with the eye in both bounds, the layer's reaching farther behind it.
    let round = (Some(([0.0; 3], 2000.0)), Some(([0.0, -20.0, 0.0], 1000.0)));
    for (hidden, (behind, light)) in [
        (true, (None, None)),
        (false, (None, None)),
        (true, round),
        (false, round),
    ] {
        let scene = map.scene();
        assert!(scene.set_hidden(rim, hidden));
        assert!(scene.set_sort_bound(layer, behind) && scene.set_sort_bound(shaft, light));
        let rgba = map.render([0.0, 0.0, 0.0, 1.0]).expect("renders");
        let pixels = rgba.as_chunks::<4>().0;
        let both = pixels.iter().filter(|p| p[0] > 200 && p[1] > 200).count();
        let green = pixels.iter().filter(|p| p[0] < 50 && p[1] > 200).count();
        assert!(
            both > 200,
            "pair {}, bounds {behind:?} {light:?}: {both} both, {green} green",
            !hidden
        );
    }
    // From the other side the light is the farther one and still goes after a
    // haze, but before a cut-out, whose soft edge covers it.
    let scene = map.scene();
    scene.set_pose(Some(crate::ScenePose {
        eye: [0.0, 400.0, 0.0],
        target: [0.0; 3],
    }));
    let untested = DepthRule {
        test: false,
        write: false,
        ..DepthRule::OPAQUE
    };
    assert!(scene.set_draw_state(shaft, untested, DrawBand::new(11).expect("a band")));
    assert!(scene.set_hidden(rim, true));
    for (soft, over_it) in [(SoftAlpha::Whole, true), (SoftAlpha::Rim, false)] {
        assert!(map.scene().set_soft_alpha(layer, soft));
        let rgba = map.render([0.0, 0.0, 0.0, 1.0]).expect("renders");
        let pixels = rgba.as_chunks::<4>().0;
        let both = pixels.iter().filter(|p| p[0] > 200 && p[1] > 200).count();
        let green = pixels.iter().filter(|p| p[0] < 50 && p[1] > 200).count();
        assert_eq!(both > 200, over_it, "{soft:?}: {both} both, {green} green");
        assert!(both + green > 200, "{soft:?}: the layer shows");
    }
    // Two tied parts that both cover: the farther first, whatever the load order.
    let scene = map.scene();
    assert!(scene.set_hidden(shaft, true) && scene.set_hidden(sheet, false));
    assert!(scene.set_draw_state(sheet, untested, DrawBand::new(11).expect("a band")));
    assert!(scene.set_sort_bound(sheet, round.1));
    for part in [layer, sheet] {
        assert!(scene.set_soft_alpha(part, SoftAlpha::Whole));
    }
    for (y, k) in [(400.0, 1), (-400.0, 0)] {
        map.scene().set_pose(Some(crate::ScenePose {
            eye: [0.0, y, 0.0],
            target: [0.0; 3],
        }));
        let rgba = map.render([0.0, 0.0, 0.0, 1.0]).expect("renders");
        let pixels = rgba.as_chunks::<4>().0;
        let near = pixels
            .iter()
            .filter(|p| p[k] > 200 && p[1 - k] < 50)
            .count();
        assert!(near > 200, "eye {y}: {near} of the nearer part");
    }
}

/// **A recoloured pass taken back from the colour cache draws the part's
/// current LOD**, not the index window it was cached at. Fixture: the square
/// as two triangles, LOD 0 both and LOD 1 the first; red is cached at LOD 0,
/// the part moves to LOD 1 under green, and red comes back from the cache.
///
/// Fails on the cache hit restoring the pass's old index window: red covers the
/// whole square again at LOD 1.
#[test]
fn a_cached_recolour_follows_the_current_lod() {
    let Some(device) = device_or_skip("a recoloured pass after a LOD change") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let (desc, vertices, _) = triangle();
    let indices: Vec<u8> = [0_u16, 1, 2, 1, 3, 2]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let part = scene
        .load(
            Subject::Character,
            PartGeometry {
                desc: MeshDesc {
                    index_count: 6,
                    ..desc
                },
                vertices: &vertices,
                indices: &indices,
                min: [-50.0, -1.0, -50.0],
                max: [50.0, 1.0, 50.0],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the square loads");
    assert!(scene.set_lod_windows(part, [(0, 6), (0, 3), (0, 3)]));
    let mut material = coloured_material([1.0, 1.0, 1.0, 1.0], crate::FogTarget::Haze);
    // `c0` is the model colour.
    material.model_colour = 1;
    assert!(
        scene
            .set_dx9s(part, vec![material])
            .expect("the pass prepares")
    );
    // Pixels lit red and not green: the red pass's coverage.
    let red_lit = |scene: &mut Scene| -> usize {
        record(&target, scene)
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] == LIT && p[1] == CLEAR)
            .count()
    };
    let red = [1.0, 0.0, 0.0, 1.0];
    assert!(scene.set_dx9s_model_colour(part, red));
    let whole = red_lit(&mut scene);
    assert!(scene.set_dx9s_model_colour(part, [0.0, 1.0, 0.0, 1.0]));
    assert!(scene.set_part_lod(part, 1));
    // Red again: the cached pass.
    assert!(scene.set_dx9s_model_colour(part, red));
    let half = red_lit(&mut scene);
    assert!(
        half > 0 && half < whole,
        "red covers {half} of the square's {whole}"
    );
}

/// The load cost (the per-pixel surface code cost seconds of every
/// DX9S-heavy map's load): **a translated part carries the weather's
/// surface code only once the weather's surfaces are on**. Fixture: the
/// triangle on its green pass, translated without the surfaces. Its
/// module stays plain until the pass's receiver has the surfaces on;
/// the next record moves it onto its surface twin, and the picture is
/// the same (no weather level: the twin returns the pass's own colour).
/// A pass set while they are on is on its twin at once.
///
/// Fails on the caller linking the surface code at translate time (the part is
/// on a surface module before any weather), or the scene never taking the twin.
#[test]
fn a_translated_part_takes_the_surface_code_only_once_weather_starts() {
    let Some(device) = device_or_skip("a translated part's surface twin") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let (mut scene, part) = triangle_scene(&device, &target, Subject::Character);
    let green = green_material();
    assert!(!green.translated.takes_surface(), "translated plain");
    assert!(
        scene
            .set_dx9s(part, vec![green])
            .expect("the pass prepares")
    );
    let frame = |scene: &mut Scene| lit_per_channel(&record(&target, scene));
    let [_, dry, _] = frame(&mut scene);
    assert!(dry > 0, "the green triangle");
    assert!(
        !scene.dx9s_takes_surface(part),
        "no weather: the plain module"
    );

    let mut receiver =
        crate::shadow::receiver::ShadowReceiver::placeholder(&device).expect("a receiver");
    receiver.surface.on = true;
    scene
        .set_dx9s_receiver(&receiver)
        .expect("the receiver binds");
    let [_, wet, _] = frame(&mut scene);
    assert!(scene.dx9s_takes_surface(part), "the surfaces on: its twin");
    assert_eq!(wet, dry, "no weather level: the same picture");

    let blue = coloured_material([0.0, 0.0, 1.0, 1.0], crate::FogTarget::White);
    assert!(scene.set_dx9s(part, vec![blue]).expect("set"));
    assert!(scene.dx9s_takes_surface(part), "set while on: on its twin");
    let [_, _, b] = frame(&mut scene);
    assert_eq!(b, dry, "and drawn");
}

/// A world-view freeze (MSAA 8x -> None froze the world view,
/// `VUID-vkCmdDrawIndexed-renderPass-02684` every frame): **a translated part
/// draws on after the sample count changes**, 8 -> 1 -> 4 -> 8 (the counts the
/// device takes): each record succeeds and shows the part's green. Fails on the
/// part's prepared passes keeping the old render pass's pipelines (the record
/// refused at the first change).
#[test]
fn a_translated_part_draws_on_after_the_sample_count_changes() {
    let Some(device) = device_or_skip("the translated part across AA changes") else {
        return;
    };
    let modes = [
        AntiAlias::Msaa(MsaaLevel::X8),
        AntiAlias::None,
        AntiAlias::Msaa(MsaaLevel::X4),
        AntiAlias::Msaa(MsaaLevel::X8),
    ];
    let first = OffscreenTarget::with_depth_aa(&device, EXTENT, modes[0]).expect("a target");
    let (mut scene, part) = triangle_scene(&device, &first, Subject::Character);
    assert!(
        scene
            .set_dx9s(part, vec![green_material()])
            .expect("the pass prepares")
    );
    for (n, mode) in modes.into_iter().enumerate() {
        let target = OffscreenTarget::with_depth_aa(&device, EXTENT, mode).expect("a target");
        if n > 0 {
            scene.set_subpass(target.subpass());
        }
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("the pass begins");
        scene
            .record(&mut builder, EXTENT)
            .unwrap_or_else(|e| panic!("{mode:?} records: {e:?}"));
        let rgba = target.finish(builder).expect("read back");
        let green = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] == LIT && p[0] == CLEAR)
            .count();
        println!("{mode:?}: {green} green pixels");
        assert!(green > 0, "{mode:?}: the translated part shows");
    }
}

/// **A TRANSLATED PART TAKES A PROP'S COLOUR COPY**
/// (`Scene::swap_dx9s_texture`, the `271` recolour): the pass naming the
/// model's texture is prepared again on the copy, a texture it does not name
/// changes nothing, the revert swaps back, and the part still draws. Fails on
/// the translated passes keeping the model's texture (the obelisk's banners
/// stayed red under a `271`).
#[test]
fn a_translated_part_takes_a_props_colour_copy() {
    let Some(device) = device_or_skip("the translated part's colour copy") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let (mut scene, part) = triangle_scene(&device, &target, Subject::Character);
    let texel = [255_u8; 4];
    let model = scene
        .upload_atlas(1, 1, &texel)
        .expect("the model's texture");
    let copy = scene.upload_atlas(1, 1, &texel).expect("the colour copy");
    let other = scene.upload_atlas(1, 1, &texel).expect("another texture");
    let mut material = green_material();
    material.textures = vec![Some(model)];
    assert!(
        scene
            .set_dx9s(part, vec![material])
            .expect("the pass prepares")
    );
    assert_eq!(scene.swap_dx9s_texture(part, (other, copy)), 0, "not named");
    assert_eq!(
        scene.swap_dx9s_texture(part, (model, copy)),
        1,
        "recoloured"
    );
    assert_eq!(scene.swap_dx9s_texture(part, (model, copy)), 0, "already");
    assert_eq!(scene.swap_dx9s_texture(part, (copy, model)), 1, "reverted");
    let rgba = record(&target, &mut scene);
    let green = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] == LIT && p[0] == CLEAR)
        .count();
    assert!(green > 0, "the part still draws");
}

/// **an MSAA target keeps its samples across an untracked run**
/// (`SampleOps::Kept`, its `Resumed` twin): the triangle drawn before the break
/// resolves as without one, edge pixels and all; one sample has no twin. Fails
/// on the twin clearing (no clear value: the break fails) or the world pass
/// dropping its samples (the resolve then reads what the twin loaded).
#[test]
fn an_msaa_target_keeps_its_samples_across_an_untracked_run() {
    let Some(device) = device_or_skip("the MSAA twin") else {
        return;
    };
    let mode = AntiAlias::Msaa(MsaaLevel::X4);
    let plain = shot(&device, mode);
    let broken = shot_breaking(&device, mode, true);
    assert!(between(&broken) > 0, "still resolved");
    assert_eq!(broken, plain, "the break changes nothing");
    let one = OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    // One sample has a twin too (a frame without the pair).
    assert!(one.untracked_phase(None).is_some(), "one sample: a twin");
}

/// **A frame copies its colour for the refraction passes**, under MSAA and on
/// one sample without the pair (`EDEN_OIT=0`): a twin given its resolve and
/// the scene copy runs the frame's refraction splices (`PhaseTrack::finish`),
/// over a copy of what the pass drew: the copy holds the shot, edge pixels and
/// all under MSAA. Fails on the twin frame skipping the copy splices (no pair,
/// no copy), copying the multisampled image, or one sample with no twin.
#[test]
fn a_frame_copies_its_colour_for_the_refraction_passes() {
    let Some(device) = device_or_skip("the refraction copy") else {
        return;
    };
    for mode in [AntiAlias::Msaa(MsaaLevel::X4), AntiAlias::None] {
        let (shot, copied) = refraction_copy(&device, mode);
        assert!(shot.contains(&LIT), "{mode:?}: the triangle is in view");
        assert!(
            mode == AntiAlias::None || between(&copied) > 0,
            "{mode:?}: the copy is of the resolve"
        );
        assert_eq!(copied, shot, "{mode:?}: the scene copy is the frame");
    }
}

/// `VUID-vkCmdDrawIndexedIndirect-None-07831` under MSAA after a prop program
/// group: **a twin resumes its pass with the viewport set**, so the record's
/// next run draws without setting it again. A draw with a dynamic viewport
/// right after `execute_untracked` (and after `refresh_copy`) records. Fails on
/// the resume without its `set_viewport` (vulkano: "`DynamicState::Viewport`...
/// not set").
#[test]
fn a_twin_resumes_with_the_viewport_set() {
    use crate::oit::OitPhase as _;
    let Some(device) = device_or_skip("the twin's resumed viewport") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let mut fxaa = crate::fxaa::FxaaPass::new(&device, target.subpass()).expect("FXAA");
    let source = vulkano::image::view::ImageView::new_default(
        vulkano::image::Image::new(
            device.memory_allocator(),
            vulkano::image::ImageCreateInfo {
                format: OffscreenTarget::colour_format(),
                extent: [EXTENT[0], EXTENT[1], 1],
                usage: vulkano::image::ImageUsage::SAMPLED
                    | vulkano::image::ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            vulkano::memory::allocator::AllocationCreateInfo::default(),
        )
        .expect("an image"),
    )
    .expect("a view");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    builder
        .clear_color_image(vulkano::command_buffer::ClearColorImageInfo::image(
            std::sync::Arc::clone(source.image()),
        ))
        .expect("clear the source");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("the pass begins");
    let mut phase = target.untracked_phase(None).expect("a twin");
    #[allow(clippy::cast_precision_loss, reason = "a small constant extent")]
    let viewport = vulkano::pipeline::graphics::viewport::Viewport {
        offset: [0.0, 0.0],
        extent: [EXTENT[0] as f32, EXTENT[1] as f32],
        depth_range: 0.0..=1.0,
    };
    let run = crate::untracked::Recorder::new(&device, phase.untracked_subpass(), viewport)
        .expect("a recorder")
        .finish()
        .expect("an empty run");
    phase
        .execute_untracked(&mut builder, run)
        .expect("the pass breaks and resumes");
    fxaa.draw(&mut builder, &source)
        .expect("the resumed pass has a viewport");
    target.finish(builder).expect("read back");
}

/// **A kept run is executed again while the last frame's primary still holds
/// it** (`untracked::Reuse::take`): the window records the next frame before
/// the last one has finished. Fails on: Recorded again every frame.
#[test]
fn a_kept_run_is_reused_while_the_last_frame_holds_it() {
    use crate::oit::OitPhase as _;
    let Some(device) = device_or_skip("a kept run's reuse") else {
        return;
    };
    let target =
        OffscreenTarget::with_depth_aa(&device, EXTENT, AntiAlias::None).expect("a target");
    let phase = target.untracked_phase(None).expect("a twin");
    #[allow(clippy::cast_precision_loss, reason = "a small constant extent")]
    let viewport = vulkano::pipeline::graphics::viewport::Viewport {
        offset: [0.0, 0.0],
        extent: [EXTENT[0] as f32, EXTENT[1] as f32],
        depth_range: 0.0..=1.0,
    };
    let subpass = phase.untracked_subpass();
    let key = || crate::untracked::Key::new(subpass, &viewport);
    let mut reuse = crate::untracked::Reuse::default();
    reuse.begin_frame();
    let waited = device.frame_gate().waited().expect("the gate");
    let run =
        crate::untracked::Recorder::with_waited(waited, &device, subpass, viewport.clone(), true)
            .expect("a recorder")
            .finish()
            .expect("an empty run");
    reuse.keep(key(), &run);
    // `run` stands for the last frame's primary, still pending.
    reuse.begin_frame();
    let kept = reuse.take(&key()).expect("the kept run");
    assert!(std::sync::Arc::ptr_eq(&kept, &run));
    assert_eq!((reuse.hits, reuse.misses), (1, 0));
}

/// The triangle under `mode` with one refraction splice run through the
/// target's twin over a scene copy: the shot's red channel and the
/// copy's (the splice must have run).
fn refraction_copy(device: &RenderDevice, mode: AntiAlias) -> (Vec<u8>, Vec<u8>) {
    use vulkano::command_buffer::CopyImageToBufferInfo;
    use vulkano::sync::GpuFuture as _;
    let target = OffscreenTarget::with_depth_aa(device, EXTENT, mode).expect("a target");
    let (mut scene, _) = triangle_scene(device, &target, Subject::Character);
    let image = |usage| {
        vulkano::image::Image::new(
            device.memory_allocator(),
            vulkano::image::ImageCreateInfo {
                format: OffscreenTarget::colour_format(),
                extent: [EXTENT[0], EXTENT[1], 1],
                usage,
                ..Default::default()
            },
            vulkano::memory::allocator::AllocationCreateInfo::default(),
        )
        .expect("an image")
    };
    let copy = image(
        vulkano::image::ImageUsage::TRANSFER_DST
            | vulkano::image::ImageUsage::TRANSFER_SRC
            | vulkano::image::ImageUsage::SAMPLED,
    );
    let copy_view =
        vulkano::image::view::ImageView::new_default(std::sync::Arc::clone(&copy)).expect("a view");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("the pass begins");
    scene
        .record(&mut builder, EXTENT)
        .expect("the scene records");
    let mut phase = target
        .untracked_phase(Some(copy_view))
        .expect("the target has a twin");
    let ran = std::cell::Cell::new(false);
    {
        let mut splices = [crate::world_order::Splice::post(
            crate::mesh::DrawBand::OPAQUE,
            |_| {
                ran.set(true);
                Ok(())
            },
        )];
        crate::oit::PhaseTrack::new(false, true)
            .finish(Some(&mut phase), &mut splices, &mut builder)
            .expect("the frame finishes");
    }
    let shot = red_channel(&target.finish(builder).expect("read back"));
    assert!(ran.get(), "the refraction splice ran in the twin frame");
    let buffer = vulkano::buffer::Buffer::from_iter(
        device.memory_allocator(),
        vulkano::buffer::BufferCreateInfo {
            usage: vulkano::buffer::BufferUsage::TRANSFER_DST,
            ..Default::default()
        },
        vulkano::memory::allocator::AllocationCreateInfo {
            memory_type_filter: vulkano::memory::allocator::MemoryTypeFilter::PREFER_HOST
                | vulkano::memory::allocator::MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
        std::iter::repeat_n(0u8, shot.len() * 4),
    )
    .expect("a readback buffer");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    builder
        .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(copy, buffer.clone()))
        .expect("the copy's readback");
    let command_buffer = builder.build().expect("build");
    vulkano::sync::now(std::sync::Arc::clone(device.device()))
        .then_execute(std::sync::Arc::clone(device.queue()), command_buffer)
        .expect("submit")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
    let copied = red_channel(&buffer.read().expect("map"));
    (shot, copied)
}

/// OURS: **the render scale supersamples the world**. At 150 % and 200 %, alone
/// and under MSAA 4x, the shot is the frame's size, the diagonal leaves pixels
/// between the two colours (the box downsample) and only edge pixels differ
/// from the one-sample shot. Fails on the downsample skipped (all black), the
/// world drawn at the frame's viewport into the bigger image (the triangle
/// shrinks into a corner: most pixels change), or a 1:1 copy (no edge pixels).
#[test]
fn the_render_scale_supersamples_the_world_into_the_frame() {
    use crate::render_scale::RenderScale;
    let Some(device) = device_or_skip("the render scale") else {
        return;
    };
    let none = shot(&device, AntiAlias::None);
    for mode in [AntiAlias::None, AntiAlias::Msaa(MsaaLevel::X4)] {
        for scale in [RenderScale::X150, RenderScale::X200] {
            let red = shot_scaled(&device, mode, scale);
            assert_eq!(
                red.len(),
                none.len(),
                "{mode:?} {scale:?}: the frame's size"
            );
            assert!(
                red.contains(&LIT) && red.contains(&CLEAR),
                "{mode:?} {scale:?}"
            );
            assert!(between(&red) > 0, "{mode:?} {scale:?}: the edge is boxed");
            let changed = red.iter().zip(&none).filter(|(a, b)| a != b).count();
            assert!(
                changed < red.len() / 10,
                "{mode:?} {scale:?}: only edge pixels change: {changed} of {}",
                red.len()
            );
        }
    }
}

/// The triangle's red channel through a target under `mode` at `scale`.
fn shot_scaled(
    device: &RenderDevice,
    mode: AntiAlias,
    scale: crate::render_scale::RenderScale,
) -> Vec<u8> {
    let target =
        OffscreenTarget::with_depth_aa_scaled(device, EXTENT, mode, scale).expect("a target");
    assert_eq!(target.extent(), EXTENT, "{mode:?} {scale:?}");
    let world = scale.world_extent(EXTENT, 4096);
    assert_eq!(target.world_extent(), world, "{mode:?} {scale:?}");
    let (mut scene, _) = triangle_scene(device, &target, Subject::Character);
    red_channel(&record(&target, &mut scene))
}

/// **The client's FXAA blends the hard diagonal, also under a render scale**,
/// there at the world's extent before the downsample: at 200 % the shot differs
/// from the scaled shot without it, on edge pixels only. Fails when
/// `finish_after` returns before `OffscreenFxaa::record` (the world image is
/// then never read into the target), or the post pass is dropped under a scale
/// (the shots are equal).
#[test]
fn the_fxaa_pass_blends_a_hard_edge_at_each_render_scale() {
    use crate::render_scale::RenderScale;
    let Some(device) = device_or_skip("the FXAA pass") else {
        return;
    };
    let red = shot(&device, AntiAlias::Fxaa);
    assert!(red.contains(&LIT), "the triangle survives the pass");
    assert!(
        between(&red) > 0,
        "FXAA leaves the edge between the two colours"
    );
    let plain = shot_scaled(&device, AntiAlias::None, RenderScale::X200);
    let red = shot_scaled(&device, AntiAlias::Fxaa, RenderScale::X200);
    let changed = red.iter().zip(&plain).filter(|(a, b)| a != b).count();
    assert!(changed > 0, "the post pass ran under a scale");
    assert!(
        changed < red.len() / 10,
        "only edge pixels change: {changed} of {}",
        red.len()
    );
}

/// Pixels strictly between the clear and the triangle.
fn between(red: &[u8]) -> usize {
    red.iter().filter(|&&r| r > CLEAR && r < LIT).count()
}

/// The control and the rule: one sample draws only the two colours; each
/// MSAA count the device takes leaves edge pixels between them (the
/// resolve). Fails when `samples_for` returns `Sample1` (the 4x shot is then
/// the control's).
#[test]
fn the_resolve_leaves_edge_pixels_between_the_two_colours() {
    let Some(device) = device_or_skip("the MSAA resolve") else {
        return;
    };
    let none = shot(&device, AntiAlias::None);
    assert!(none.contains(&LIT), "the triangle is in view");
    assert_eq!(between(&none), 0, "one sample: only the two colours");
    for level in LEVELS {
        let mode = AntiAlias::Msaa(level);
        // Every device takes 4x (`framebufferColorSampleCounts` and
        // `framebufferDepthSampleCounts` must hold it); 2x and 8x may not.
        if level != MsaaLevel::X4 && samples_for(&device, mode) != level.sample_count() {
            continue;
        }
        let red = shot(&device, mode);
        assert!(
            between(&red) > 0,
            "{level:?}: the diagonal's pixels are partly covered"
        );
    }
}

/// Every world pass the window owns builds against an MSAA world
/// subpass at each count the device takes, and rebuilds for another
/// (`compose::aa`'s change of the row). Without the multisample override in
/// `WorldPipeline::new` (or `multisample`'s count) the first N-sample build is
/// refused.
#[test]
fn the_world_passes_build_at_each_sample_count() {
    let Some(device) = device_or_skip("the world passes at N samples") else {
        return;
    };
    let one = OffscreenTarget::with_depth(&device, EXTENT).expect("a one-sample target");
    let colour = OffscreenTarget::colour_format();
    let depth_format = one.depth_format().expect("a depth format");
    for level in LEVELS {
        let mode = AntiAlias::Msaa(level);
        if samples_for(&device, mode) != level.sample_count() {
            continue;
        }
        let target = OffscreenTarget::with_depth_aa(&device, EXTENT, mode).expect("a target");
        let subpass = target.subpass();
        assert_eq!(subpass_samples(subpass), level.sample_count());
        let depth = DepthAttachment::new(&device).expect("a depth format");
        let mut scene = Scene::new(&device, subpass, depth, framing(), rig_uniform())
            .expect("the scene builds");
        scene.load_placeholder().expect("the prism loads");
        let mut ring =
            crate::select_ring::SelectRingPass::new(&device, subpass).expect("the ring builds");
        let mut prints =
            crate::footprints::FootprintPass::new(&device, subpass).expect("the prints build");
        let mut markers = crate::agent_markers::AgentMarkerPass::new(&device, subpass)
            .expect("the markers build");
        crate::post::PostPass::new(&device, subpass).expect("the post quad builds");
        let mut reflect =
            crate::water::reflect::WaterReflect::new(&device, colour, depth_format, subpass)
                .expect("the reflection builds");
        // The prism's pipeline at N, recorded.
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("the pass begins");
        scene
            .record(&mut builder, EXTENT)
            .expect("the scene records at N");
        target.finish(builder).expect("read back");
        // And back to one sample: the row turned off.
        scene.set_subpass(one.subpass());
        ring.set_subpass(one.subpass()).expect("the ring rebuilds");
        prints
            .set_subpass(one.subpass())
            .expect("the prints rebuild");
        markers
            .set_subpass(one.subpass())
            .expect("the markers rebuild");
        reflect
            .set_subpass(one.subpass())
            .expect("the reflection rebuilds");
        let mut builder = one.begin_command_buffer().expect("a command buffer");
        one.begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("the pass begins");
        scene
            .record(&mut builder, EXTENT)
            .expect("the scene records at one sample");
        one.finish(builder).expect("read back");
    }
}

/// **MSAA colour resolved by a copy** (`RESOLVE_COPY_SWITCH`, Adreno's
/// default): the resolve pass then holds only the depth (no colour attachment),
/// resolves it into the pick's image, and the copy writes the one-sample
/// colour: both read back as the kept pass cleared them. Fails on the copy
/// skipped (the colour stays black), the pass keeping a colour resolve, or the
/// depth resolve's attachment index off (the framebuffer refuses).
#[test]
fn a_copied_colour_resolve_leaves_the_depth_to_the_pass() {
    use std::sync::Arc;
    use vulkano::command_buffer::{
        AutoCommandBufferBuilder, CommandBufferUsage, CopyImageToBufferInfo, RenderPassBeginInfo,
        SubpassBeginInfo, SubpassEndInfo,
    };
    use vulkano::format::ClearValue;
    use vulkano::image::{ImageUsage, SampleCount};
    use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo};

    use super::{SampleOps, resolving_pass_copying};
    let Some(device) = device_or_skip("the copied MSAA resolve") else {
        return;
    };
    let samples = samples_for(&device, AntiAlias::Msaa(MsaaLevel::X4));
    if samples == SampleCount::Sample1 || !super::resolves_depth(&device) {
        eprintln!("SKIPPED -- NOT A PASS: no MSAA depth resolve on this device");
        return;
    }
    let mut pick = crate::depth_pick::DepthPick::new(&device).expect("a depth pick");
    let formats = (OffscreenTarget::colour_format(), pick.format());
    let kept = resolving_pass_copying(&device, formats, samples, (SampleOps::Kept, None), true)
        .expect("the kept pass");
    let resolve = resolving_pass_copying(
        &device,
        formats,
        samples,
        (SampleOps::Resumed, Some(true)),
        true,
    )
    .expect("the depth-only resolve pass");
    assert_depth_only(&resolve);
    let view = |format, samples, usage| extent_view(&device, format, samples, usage);
    let colour_samples = view(
        formats.0,
        samples,
        ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
    );
    let depth_samples = view(formats.1, samples, ImageUsage::DEPTH_STENCIL_ATTACHMENT);
    let colour = view(
        formats.0,
        SampleCount::Sample1,
        ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC | ImageUsage::TRANSFER_DST,
    );
    let depth = pick.view_for(EXTENT).expect("the pick's depth");
    let framebuffer = Framebuffer::new(
        kept,
        FramebufferCreateInfo {
            attachments: vec![Arc::clone(&colour_samples), Arc::clone(&depth_samples)],
            ..Default::default()
        },
    )
    .expect("the kept framebuffer");
    let sample_resolve = crate::untracked::SampleResolve::new(
        &resolve,
        [&colour_samples, &depth_samples],
        &colour,
        Some(&depth),
    )
    .expect("the resolve");
    let buffer = readback_buffer(&device);
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    builder
        .begin_render_pass(
            RenderPassBeginInfo {
                clear_values: vec![
                    Some(ClearValue::Float([1.0, 0.0, 0.0, 1.0])),
                    Some(ClearValue::Depth(0.25)),
                ],
                ..RenderPassBeginInfo::framebuffer(framebuffer)
            },
            SubpassBeginInfo::default(),
        )
        .expect("begin")
        .end_render_pass(SubpassEndInfo::default())
        .expect("end");
    crate::untracked::resolve_samples(&mut builder, Some(&sample_resolve)).expect("the resolve");
    builder
        .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(
            Arc::clone(colour.image()),
            buffer.clone(),
        ))
        .expect("the colour's readback");
    pick.request([3, 5]);
    pick.record_scaled(&mut builder, [EXTENT, EXTENT])
        .expect("the depth's readback");
    submit_and_wait(&device, builder);
    assert_cleared_reads(&buffer, &mut pick);
}

/// The copied colour reads back as the kept pass's red clear and the
/// pick's depth as its 0.25 clear.
fn assert_cleared_reads(
    buffer: &vulkano::buffer::Subbuffer<[u8]>,
    pick: &mut crate::depth_pick::DepthPick,
) {
    let read = buffer.read().expect("map");
    assert!(
        read.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == LIT && p[1] == 0),
        "the copy resolved the cleared colour"
    );
    match pick.poll() {
        Some(sample) => assert!(
            (sample.depth - 0.25).abs() < 1e-3,
            "the pass resolved the depth: read {}",
            sample.depth
        ),
        None => eprintln!("SKIPPED depth -- NOT A PASS: the pick cannot read this format"),
    }
}

/// `resolve`'s one subpass resolves the depth and holds no colour.
fn assert_depth_only(resolve: &vulkano::render_pass::RenderPass) {
    let subpass = resolve.subpasses().first().expect("a subpass");
    assert!(
        subpass.color_attachments.is_empty(),
        "no colour in the resolve pass"
    );
    assert!(subpass.color_resolve_attachments.is_empty());
    assert!(subpass.depth_stencil_resolve_attachment.is_some());
}

/// An image of `EXTENT` and its view.
fn extent_view(
    device: &RenderDevice,
    format: vulkano::format::Format,
    samples: vulkano::image::SampleCount,
    usage: vulkano::image::ImageUsage,
) -> std::sync::Arc<vulkano::image::view::ImageView> {
    use vulkano::image::{Image, ImageCreateInfo};
    vulkano::image::view::ImageView::new_default(
        Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                format,
                extent: [EXTENT[0], EXTENT[1], 1],
                samples,
                usage,
                ..Default::default()
            },
            vulkano::memory::allocator::AllocationCreateInfo::default(),
        )
        .expect("an image"),
    )
    .expect("a view")
}

/// A host-readable buffer for one RGBA8 image of `EXTENT`.
fn readback_buffer(device: &RenderDevice) -> vulkano::buffer::Subbuffer<[u8]> {
    use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
    vulkano::buffer::Buffer::from_iter(
        device.memory_allocator(),
        vulkano::buffer::BufferCreateInfo {
            usage: vulkano::buffer::BufferUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
        std::iter::repeat_n(0u8, (EXTENT[0] * EXTENT[1] * 4) as usize),
    )
    .expect("a readback buffer")
}

/// Builds `builder`, submits it and waits for it.
fn submit_and_wait(
    device: &RenderDevice,
    builder: vulkano::command_buffer::AutoCommandBufferBuilder<
        vulkano::command_buffer::PrimaryAutoCommandBuffer,
    >,
) {
    use vulkano::sync::GpuFuture as _;
    let command_buffer = builder.build().expect("build");
    vulkano::sync::now(std::sync::Arc::clone(device.device()))
        .then_execute(std::sync::Arc::clone(device.queue()), command_buffer)
        .expect("submit")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
}
