//! What the tests of the offscreen frame share: the scenes they shoot, and what stands in them.

mod bars;
mod finish;
mod fire_shadows;
mod glow;
mod kept;
mod prepared;
mod screen_light;

use super::OffscreenMap;
use crate::WorldFrame as _;
use crate::day_finish::DayFinish;
use crate::shadow::{ShadowMap, settings::ShadowMode};

/// [`glowing_scene`] with a flame at `y`.
fn glowing(
    device: &crate::RenderDevice,
    y: Option<f32>,
    strength: Option<f32>,
) -> (Vec<u8>, Option<Vec<[u8; 4]>>) {
    glowing_scene(device, strength, |scene| flame(scene, y))
}

/// A flame 200 units wide at `y`.
fn flame(scene: &mut crate::Scene, y: Option<f32>) {
    flame_of(scene, y.map(|y| [0.0, y]), 200.0);
}

/// A flame `size` units wide at `place`.
fn flame_of(scene: &mut crate::Scene, place: Option<[f32; 2]>, size: f32) {
    let flame = place.map(|place| (place, size, [204, 102, 51]));
    flames_of(scene, flame.as_slice(), false);
}

/// Where a flame is, how wide, and its colour.
type Flame = ([f32; 2], f32, [u8; 3]);

/// All that burns, `soft` or as even squares.
fn flames_of(scene: &mut crate::Scene, flames: &[Flame], soft: bool) {
    use crate::scene::particles::{ParticleBatch, SlotClamp, Sprite, SpriteShape};
    // Dark at the rim, as a flame's picture is.
    let away = |at: i32| at.saturating_mul(2).saturating_sub(15).saturating_pow(2);
    let picture = (0..16).flat_map(|y| (0..16).map(move |x| (x, y)));
    let picture: Vec<u8> = picture
        .flat_map(|(x, y)| {
            let dark = if soft {
                away(x).saturating_add(away(y)).min(225)
            } else {
                0
            };
            let gone = dark.saturating_mul(255).div_euclid(225);
            [u8::try_from(255_i32.saturating_sub(gone)).expect("a byte"); 4]
        })
        .collect();
    let atlas = scene.upload_atlas(16, 16, &picture).expect("an atlas");
    let flame = |&([x, y], size, [red, green, blue]): &Flame| ParticleBatch {
        material: textured(atlas),
        clamp: SlotClamp::WRAP,
        blend: crate::Blend::from_d3d(2, 2),
        depth_write: false,
        depth_test: true,
        alpha_test: None,
        band: crate::DrawBand::new(11).expect("a band"),
        sprites: vec![Sprite {
            centre: [x, y, -75.0],
            size,
            colour: [red, green, blue, 255],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            shape: SpriteShape::Billboard,
        }],
        triangles: Vec::new(),
        under: None,
    };
    scene.set_prop_particles(flames.iter().map(flame).collect());
}

/// The colour of a 128 wide frame at `[x, y]`.
fn pixel(frame: &[u8], [x, y]: [usize; 2]) -> [u8; 3] {
    let at = y.saturating_mul(128).saturating_add(x);
    let [red, green, blue, _] = frame.as_chunks::<4>().0[at];
    [red, green, blue]
}

/// Whether two colours are the same but for rounding.
fn alike(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// `atlas` times the vertex colour.
fn textured(atlas: crate::AtlasId) -> crate::StageMaterial {
    crate::StageMaterial {
        program: crate::StageProgram::LEGACY,
        textures: std::array::from_fn(|slot| (slot == 0).then_some(atlas)),
        tfactor: crate::StageMaterial::WHITE,
        uv_transforms: crate::StageMaterial::NO_UV_TRANSFORMS,
    }
}

/// One frame of a dark box and what `add` puts beside it, seen from -y,
/// finished with nothing but a glow of `strength` (`None`: no finish):
/// the frame, and the unblurred glow's 32 x 24 texels.
fn glowing_scene(
    device: &crate::RenderDevice,
    strength: Option<f32>,
    add: impl FnOnce(&mut crate::Scene),
) -> (Vec<u8>, Option<Vec<[u8; 4]>>) {
    let finish = strength.map(|glow| DayFinish { glow, ..BARE });
    let mut map = box_scene(device, finish, add);
    let pixels = frame(&mut map);
    let prepass = map.world.shadow.as_ref().and_then(ShadowMap::fog_depth);
    let held = [map.world.glow.is_some(), prepass.is_some()];
    let on = strength.is_some_and(|strength| strength > 0.0);
    assert_eq!(held, [on; 2], "off holds nothing");
    let frame = map.world.glow.as_ref().and_then(|glow| glow.frame.as_ref());
    let texels = frame.map(|glow| {
        let quarter = [32, 24];
        let copy = crate::OffscreenTarget::new(device, quarter).expect("a target");
        let mut builder = copy.begin_command_buffer().expect("a command buffer");
        copy.begin(&mut builder, [0.0; 4]).expect("the copy");
        crate::render_scale::DownsamplePass::new(device, copy.subpass())
            .expect("a copy pass")
            .record(&mut builder, quarter, &glow.alone)
            .expect("the copy records");
        let texels = copy.finish(builder).expect("submit and read back");
        texels.as_chunks::<4>().0.to_vec()
    });
    (pixels, texels)
}

/// A map of 128 x 96 pixels with a dark box and what `add` puts beside
/// it, seen from -y, under `finish`.
fn box_scene(
    device: &crate::RenderDevice,
    finish: Option<DayFinish>,
    add: impl FnOnce(&mut crate::Scene),
) -> OffscreenMap {
    let mode = crate::antialias::AntiAlias::requested();
    box_scene_in(device, mode, finish, add)
}

/// [`box_scene`] in that mode.
fn box_scene_in(
    device: &crate::RenderDevice,
    mode: crate::antialias::AntiAlias,
    finish: Option<DayFinish>,
    add: impl FnOnce(&mut crate::Scene),
) -> OffscreenMap {
    box_scene_of(device, [128, 96], mode, finish, add)
}

/// [`box_scene_in`] in a picture of `extent` pixels.
fn box_scene_of(
    device: &crate::RenderDevice,
    extent: [u32; 2],
    mode: crate::antialias::AntiAlias,
    finish: Option<DayFinish>,
    add: impl FnOnce(&mut crate::Scene),
) -> OffscreenMap {
    let scale = crate::render_scale::RenderScale::requested();
    box_scene_at(device, extent, (mode, scale), finish, add)
}

/// [`box_scene_of`] with its world drawn at `scale`.
fn box_scene_at(
    device: &crate::RenderDevice,
    extent: [u32; 2],
    (mode, scale): (
        crate::antialias::AntiAlias,
        crate::render_scale::RenderScale,
    ),
    finish: Option<DayFinish>,
    add: impl FnOnce(&mut crate::Scene),
) -> OffscreenMap {
    let framing = crate::scene::tests::framing();
    let rig = crate::light::rig_uniform();
    let target = crate::OffscreenTarget::with_depth_aa_scaled(device, extent, mode, scale)
        .expect("a target");
    let mut map = OffscreenMap::over(device, target, framing, &rig).expect("a map");
    // Neither shadows nor the ambient occlusion ask for the camera
    // prepass: the finish and the glow alone do.
    map.set_shadow_mode(ShadowMode::Off).expect("no shadows");
    let shadow = map.world.shadow.as_mut().expect("a shadow map");
    shadow.drop_contact();
    map.set_day_finish(finish);
    map.scene().load_placeholder().expect("the box");
    aim(&mut map, 0.0);
    add(map.scene());
    map
}

/// Turns the camera of [`box_scene`] `right` radians from the box.
fn aim(map: &mut OffscreenMap, right: f32) {
    let toward = [600.0 * right.sin(), 600.0 * right.cos(), 0.0];
    look(map, [0.0, -600.0, -75.0], toward);
}

/// Sets the camera at `eye`, looking `toward`.
fn look(map: &mut OffscreenMap, eye: [f32; 3], toward: [f32; 3]) {
    let framing = crate::scene::tests::framing();
    let target = [eye[0] + toward[0], eye[1] + toward[1], eye[2]];
    let [near, far] = crate::camera::CLIENT_NEAR_FAR;
    let (up, fov) = (framing.up, framing.fov_y_radians);
    let camera =
        crate::camera::camera([0.0; 3], toward, up, fov, 4.0 / 3.0, near, far).expect("a camera");
    let view_proj = camera.to_col_major_array();
    let columns = view_proj.as_chunks::<4>().0;
    let view = crate::terrain::pass::CameraRelative::new(
        std::array::from_fn(|column| columns[column]),
        eye,
    );
    map.set_terrain_view(view, [1.0, 1.0, 0.0, 0.0]);
    map.scene().set_pose(Some(crate::ScenePose { eye, target }));
}

/// A finish with nothing on.
const BARE: DayFinish = DayFinish {
    sharpen: 0.0,
    grade: None,
    paint: None,
    air: None,
    glow: 0.0,
    light: 0.0,
};

/// A clear colour unlike anything a finish makes of it.
const SKY: [f32; 4] = [0.6, 0.3, 0.15, 1.0];

/// `map`'s next frame, on black.
fn frame(map: &mut OffscreenMap) -> Vec<u8> {
    map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame")
}

/// A map of `extent` pixels with an empty scene.
fn empty_map(device: &crate::RenderDevice, extent: [u32; 2]) -> OffscreenMap {
    let framing = crate::scene::tests::framing();
    let rig = crate::light::rig_uniform();
    OffscreenMap::new(device, extent, framing, rig).expect("a map")
}

/// A light strong enough that a small flame's is many of a byte's steps.
const STRONG: f32 = 8.0;
/// One weak enough that twice as much of it looks twice as bright: a
/// [`STRONG`] one is held under white.
const WEAK: f32 = 2.0;

/// A wall 200 units wide at y 60, dark enough to be seen lit.
fn dark_wall(scene: &mut crate::Scene) -> crate::PartId {
    let grey = scene.upload_atlas(1, 1, &[48, 48, 48, 255]);
    let atlas = Some(grey.expect("an atlas"));
    quad_at(scene, (crate::Subject::Props, None, atlas), (60.0, true))
}

/// The red of a whole picture.
fn red(frame: &[u8]) -> f32 {
    let texels = frame.as_chunks::<4>().0.iter();
    texels.map(|texel| f32::from(texel[0])).sum()
}

/// The quad with a normal toward the eye: without one a part takes no light
/// of a fire.
fn facing_quad() -> (eden_assets::model::MeshDesc, Vec<u8>, Vec<u8>) {
    let (mut desc, plain, indices) = crate::dx9s::draw::tests::quad();
    let toward: Vec<u8> = [0.0_f32, -1.0, 0.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let vertices = plain
        .as_chunks::<20>()
        .0
        .iter()
        .flat_map(|v| [&v[..12], &toward, &v[12..]].concat())
        .collect();
    desc.stride = std::num::NonZeroU16::new(32).expect("not zero");
    desc.normal_offset = std::num::NonZeroU16::new(12);
    desc.texcoord0_offset = std::num::NonZeroU16::new(24);
    (desc, vertices, indices)
}

/// A finish with nothing in it but the light of what glows, at `light`.
fn lit_alone(light: f32) -> DayFinish {
    DayFinish {
        paint: Some([[1.0; 4], [0.0; 4], [10.0; 4]]),
        light,
        ..BARE
    }
}

/// Flat ground under the box, 9216 units wide.
fn ground(map: &mut OffscreenMap) {
    ground_of(map, [255; 4]);
}

/// [`ground`] of that colour.
fn ground_of(map: &mut OffscreenMap, colour: [u8; 4]) {
    use crate::terrain::pass::TileLevels;
    use crate::terrain::texture::{TerrainSurface, TerrainTextureLayout};
    use crate::terrain::{GridPlacement, HeightGrid, build_textured};
    let heights = vec![0.0_f32; 97 * 97];
    let grid = HeightGrid::new(&heights, 97, 97).expect("a grid");
    let place = GridPlacement::new(
        [-4608.0, 4608.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    );
    let layout = TerrainTextureLayout::new(&[1], &[0]).expect("a layout");
    let cells = 96 * 96;
    let surface =
        TerrainSurface::new(layout, &vec![0; cells], &vec![1; cells], 96, 96).expect("a surface");
    let mesh = build_textured(&grid, &place.expect("a placement"), &surface, 32);
    let levels = [256_usize, 128, 64, 32, 16, 8, 4, 2, 1];
    let levels = levels.map(|side| vec![colour; side.pow(2)].concat());
    let tile = TileLevels::new(levels.into()).expect("a tile");
    map.load_terrain(&mesh.expect("a mesh"), &[tile])
        .expect("the ground");
}

/// The passes of [`card`].
#[derive(Debug, Clone, Copy, PartialEq)]
enum Card {
    /// One stage pass that adds.
    Stage,
    /// One translated pass that adds.
    Translated,
    /// A covering pass and one behind it that adds: at an equal depth, or
    /// `biased` at the same or a nearer one.
    Later { biased: bool },
    /// As `Later`, behind the covering translated pass.
    TranslatedLater,
}

/// A card 200 units wide at `y`, a part of `subject` whose pass 0 writes
/// depth when `write`.
fn card(
    scene: &mut crate::Scene,
    (card, subject): (Card, crate::Subject),
    (y, write): (f32, bool),
) -> crate::PartId {
    use crate::dx9s::draw::tests::texel_material;
    let adds = crate::Blend::from_d3d(2, 2);
    let alone = matches!(card, Card::Stage | Card::Translated);
    let part = quad_at(
        scene,
        (subject, if alone { adds } else { None }, None),
        (y, write),
    );
    let flame = scene
        .upload_atlas(1, 1, &[204, 102, 51, 255])
        .expect("an atlas");
    let later = |biased| crate::LaterPass {
        stages: textured(flame),
        blend: adds,
        alpha_test: None,
        depth_func: if biased {
            crate::DepthFunc::LessOrEqual
        } else {
            crate::DepthFunc::Equal
        },
        biased,
    };
    assert!(scene.set_stages(part, Some(textured(flame))));
    match card {
        Card::Stage => {}
        Card::Translated => {
            let mut material = texel_material(flame);
            material.state.blend = adds;
            assert!(scene.set_dx9s(part, vec![material]).expect("prepares"));
        }
        Card::Later { biased } => {
            assert!(scene.set_later_passes(part, vec![later(biased)]));
        }
        Card::TranslatedLater => {
            let covers = texel_material(flame);
            assert!(scene.set_dx9s(part, vec![covers]).expect("prepares"));
            assert!(scene.set_translated_later_passes(part, vec![later(false)]));
        }
    }
    part
}

/// A quad 200 units wide at `y`, a part of the subject with the blend and
/// the base texture given; it writes depth when `write`.
fn quad_at(
    scene: &mut crate::Scene,
    (subject, blend, atlas): (crate::Subject, Option<crate::Blend>, Option<crate::AtlasId>),
    (y, write): (f32, bool),
) -> crate::PartId {
    let (desc, vertices, indices) = crate::dx9s::draw::tests::quad();
    let part = scene
        .load(
            subject,
            crate::PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-100.0, y - 1.0, -175.0],
                max: [100.0, y + 1.0, 25.0],
            },
            crate::Transform::from_rows([
                [2.0, 0.0, 0.0, 0.0],
                [0.0, 2.0, 0.0, y],
                [0.0, 0.0, 2.0, -75.0],
            ]),
            crate::PartAppearance {
                base_colour: [1.0; 3],
                atlas,
                blend,
                alpha_test: None,
            },
        )
        .expect("the card uploads");
    let depth = crate::DepthRule {
        write,
        ..crate::DepthRule::OPAQUE
    };
    let band = crate::DrawBand::new(if blend.is_some() { 11 } else { 2 }).expect("a band");
    assert!(scene.set_draw_state(part, depth, band));
    part
}

/// See-through cloth 200 units wide at `y`, `alpha` of 255 opaque, drawn
/// by a stage pass or a `translated` one.
fn cloth(
    scene: &mut crate::Scene,
    (subject, alpha, translated): (crate::Subject, u8, bool),
    (y, write): (f32, bool),
) {
    let over = crate::Blend::from_d3d(5, 6);
    assert!(over.is_some(), "it blends");
    let atlas = scene
        .upload_atlas(1, 1, &[204, 102, 51, alpha])
        .expect("an atlas");
    let part = quad_at(scene, (subject, over, Some(atlas)), (y, write));
    assert!(scene.set_stages(part, Some(textured(atlas))));
    if translated {
        use crate::dx9s::caster::{ALPHA_CHANNEL, OutputAlpha, TexelAlpha, TexelSource};
        let mut material = crate::dx9s::draw::tests::texel_material(atlas);
        material.state.blend = over;
        // As a program that draws the texel's alpha doubled.
        material.output_alpha = Ok(OutputAlpha::Texel(TexelAlpha {
            source: TexelSource {
                sampler: 0,
                uv_set: 0,
                channel: ALPHA_CHANNEL,
            },
            scale: 2.0,
            bias: 0.0,
            low: 0.0,
            high: 1.0,
        }));
        assert!(scene.set_dx9s(part, vec![material]).expect("prepares"));
    }
}
