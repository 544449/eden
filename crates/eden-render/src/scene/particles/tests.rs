#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use super::{
    DrawBand, GROUND_TABLE, ParticleBatch, RECORD_STRIDE, SlotClamp, Sprite, SpriteShape,
    StageMaterial, sprite_record,
};

/// The bytes the last prepare wrote for its draws.
fn written(particles: &super::ParticlePass) -> Vec<u8> {
    let drawn: u32 = particles.frame.iter().map(|draw| draw.count).sum();
    let size = usize::try_from(drawn * RECORD_STRIDE).expect("a size");
    particles.vertices.as_ref().map_or_else(Vec::new, |held| {
        let bytes = held.read().expect("the records read");
        bytes.get(..size).expect("the drawn records").to_vec()
    })
}

/// A sprite of any shape is one record.
#[test]
fn a_sprite_is_one_record() {
    let mut bytes = Vec::new();
    let push_sprite = |bytes: &mut Vec<u8>, sprite: &Sprite| {
        bytes.extend_from_slice(sprite_record(sprite).as_flattened());
    };
    let sprite = Sprite {
        centre: [0.0; 3],
        size: 2.0,
        colour: [255; 4],
        uvs: [[0.0; 2]; 4],
        shape: SpriteShape::Billboard,
    };
    push_sprite(&mut bytes, &sprite);
    let stride = usize::try_from(RECORD_STRIDE).unwrap_or(0);
    assert_eq!(bytes.len(), stride);
    push_sprite(
        &mut bytes,
        &Sprite {
            shape: SpriteShape::Ground(5),
            ..sprite
        },
    );
    assert_eq!(bytes.len(), 2 * stride);
    assert_eq!(
        bytes.get(stride + 60..stride + 62),
        Some(&[1, 5][..]),
        "rule 1, step 5"
    );
}

/// **The shader's ground table is generated from [`GROUND_TABLE`]**:
/// `ground_table.glsl` is the generator's output and `particle.vert`
/// includes it. **Fails if** the include is edited by hand or goes stale.
#[test]
fn the_shader_includes_the_generated_ground_table() {
    let include = include_str!("../../../shaders/ground_table.glsl");
    assert_eq!(include.replace("\r\n", "\n"), super::ground_table_glsl());
    let vert = include_str!("../../../shaders/particle.vert");
    assert!(vert.contains("#include \"ground_table.glsl\""));
    assert!(!vert.contains("uint[32]("), "no second copy in the shader");
}

/// Every step is half a unit long (within `1e-4`); step 0 is `(+0.5, 0)`,
/// step 4 `(-0, -0.5)` and step 8 `(-0.5, 0)`.
#[test]
#[allow(clippy::float_cmp, reason = "exact bits")]
fn every_ground_step_is_half_a_unit() {
    for (k, step) in GROUND_TABLE.iter().enumerate() {
        let [x, y] = step.map(f32::from_bits);
        assert!((x.hypot(y) - 0.5).abs() < 1e-4, "step {k}: ({x}, {y})");
    }
    let at = |k: usize| GROUND_TABLE.get(k).map(|s| s.map(f32::from_bits));
    assert_eq!(at(0), Some([0.5, 0.0]));
    assert_eq!(
        at(4).map(|[x, y]| [x.to_bits(), y.to_bits()]),
        Some([0x8000_0000, 0xbf00_0000])
    );
    assert_eq!(at(8), Some([-0.5, 0.0]));
}

/// **The ground table is the client's bit patterns, not a computed circle**: step 1's
/// x is `0x3EEC8366` where `0.5 * cos 22.5°` rounds to `0x3EEC835E`, and step
/// 14's x (`0x3EB50508`) is not its y (`0x3EB504E6`).
#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the f64 value rounded to f32"
)]
fn the_ground_table_keeps_the_clients_words() {
    let rounded = (0.5 * 22.5_f64.to_radians().cos()) as f32;
    assert_eq!(rounded.to_bits(), 0x3EEC_835E);
    assert_eq!(GROUND_TABLE[1], [0x3EEC_8366, 0xBE43_EF28]);
    assert_eq!(GROUND_TABLE[14], [0x3EB5_0508, 0x3EB5_04E6]);
    assert_eq!(GROUND_TABLE[2], [0x3EB5_04E6, 0xBEB5_04E6]);
}

/// A triangle sprite of size 2 has its corners at `(0, 3)`, `(2, -1)`,
/// `(-2, -1)` in (right, up) and uvs `(0.5, -1)`, `(1.5, 1)`, `(-0.5, 1)`.
#[test]
#[allow(clippy::float_cmp, reason = "exact products of small binary values")]
fn a_size_2_triangle_has_the_clients_corners() {
    let sprite = Sprite {
        centre: [0.0; 3],
        size: 2.0,
        colour: [255; 4],
        uvs: [[0.0; 2]; 4],
        shape: SpriteShape::Triangle,
    };
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let placed = placed_on_the_cpu(&sprite, axes);
    let corners: Vec<[f32; 3]> = placed.iter().map(|v| v.position).collect();
    assert_eq!(
        corners,
        [[0.0, 3.0, 0.0], [2.0, -1.0, 0.0], [-2.0, -1.0, 0.0]]
    );
    let uvs: Vec<[f32; 2]> = placed.iter().map(|v| v.uv).collect();
    assert_eq!(uvs, [[0.5, -1.0], [1.5, 1.0], [-0.5, 1.0]]);
    let vert = include_str!("../../../shaders/particle.vert");
    assert!(vert.contains(
        "TRIANGLE_CORNERS[3] = vec2[3](vec2(0.0, 1.5), vec2(1.0, -0.5), vec2(-1.0, -0.5));"
    ));
    assert!(
        vert.contains(
            "TRIANGLE_UVS[3] = vec2[3](vec2(0.5, -1.0), vec2(1.5, 1.0), vec2(-0.5, 1.0));"
        )
    );
}

/// The CPU placement `ParticlePass::prepare` made before
/// (the quad order `0 1 3, 3 1 2` over the billboard's corners or the ground
/// table's steps, and the triangle order), as
/// ready-placed vertices: the reference the shader's corners are held to.
fn placed_on_the_cpu(
    sprite: &Sprite,
    [right, up, forward]: [[f32; 3]; 3],
) -> Vec<super::ParticleVertex> {
    const QUAD: [usize; 6] = [0, 1, 3, 3, 1, 2];
    const BILLBOARD: [[f32; 2]; 4] = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
    const TRIANGLE: [([f32; 2], [f32; 2]); 3] = [
        ([0.0, 1.5], [0.5, -1.0]),
        ([1.0, -0.5], [1.5, 1.0]),
        ([-1.0, -0.5], [-0.5, 1.0]),
    ];
    let c = sprite.centre;
    let along =
        |r: f32, u: f32| -> [f32; 3] { std::array::from_fn(|k| c[k] + (right[k] * r + up[k] * u)) };
    let vertex = |position, uv| super::ParticleVertex {
        position,
        colour: sprite.colour,
        uv,
    };
    let quad = |corners: [[f32; 3]; 4]| -> Vec<super::ParticleVertex> {
        QUAD.iter()
            .map(|&i| vertex(corners[i], sprite.uvs[i]))
            .collect()
    };
    match sprite.shape {
        SpriteShape::Billboard => {
            let half = 0.5 * sprite.size;
            quad(BILLBOARD.map(|[r, u]| along(r * half, u * half)))
        }
        SpriteShape::Ground(step) => quad([0_u8, 4, 8, 12].map(|k| {
            let [x, y] = GROUND_TABLE[usize::from(step.wrapping_add(k)) % 16].map(f32::from_bits);
            [c[0] + x * sprite.size, c[1] + y * sprite.size, c[2] + 0.0]
        })),
        SpriteShape::Triangle => TRIANGLE
            .iter()
            .map(|&([r, u], uv)| vertex(along(r * sprite.size, u * sprite.size), uv))
            .collect(),
        // Across = normalize(axis x forward), else right.
        SpriteShape::Streak(axis) => {
            let [ax, ay, az] = axis;
            let [fx, fy, fz] = forward;
            let cross = [ay * fz - az * fy, az * fx - ax * fz, ax * fy - ay * fx];
            let len = cross.iter().map(|v| v * v).sum::<f32>().sqrt();
            let across = if len > 1e-6 {
                cross.map(|v| v / len)
            } else {
                right
            };
            let half = 0.5 * sprite.size;
            quad(BILLBOARD.map(|[r, u]| {
                std::array::from_fn(|k| c[k] + (across[k] * (r * half) + axis[k] * u))
            }))
        }
    }
}

/// `sprites` under an oblique camera, placed by `particle.vert` from their
/// records and by [`placed_on_the_cpu`]: how many texels the CPU's ink, and
/// how many differ between the two pictures.
fn by_shader_and_cpu(device: &crate::RenderDevice, sprites: Vec<Sprite>) -> [usize; 2] {
    let extent = [512, 512];
    let target =
        crate::offscreen::OffscreenTarget::with_depth(device, extent).expect("a target with depth");
    let depth = crate::DepthAttachment::new(device).expect("a depth format");
    let framing = crate::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    let mut scene = crate::Scene::new(
        device,
        target.subpass(),
        depth,
        framing,
        crate::light::rig_uniform(),
    )
    .expect("a scene");
    scene.load_placeholder().expect("the placeholder");
    let pose = crate::ScenePose {
        eye: [137.3, -611.9, -233.7],
        target: [3.1, 7.7, -41.3],
    };
    scene.set_pose(Some(pose));
    let camera = scene
        .chosen_pose_camera(pose, 1.0)
        .expect("the pose's camera");
    let rows = camera.view_rows().map(|[x, y, z, _]| [x, y, z]);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    let batch = |sprites: Vec<Sprite>, triangles: Vec<super::ParticleVertex>| ParticleBatch {
        sprites,
        triangles,
        ..one_sprite(&material)
    };
    let mut frame = |batch: ParticleBatch| -> Vec<u8> {
        scene.particles.set_batches(vec![batch]);
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("begin the pass");
        scene
            .record(&mut builder, extent)
            .expect("record the scene");
        target.finish(builder).expect("submit and read back")
    };
    let bare = frame(batch(Vec::new(), Vec::new()));
    let placed: Vec<super::ParticleVertex> = sprites
        .iter()
        .flat_map(|sprite| placed_on_the_cpu(sprite, rows))
        .collect();
    let by_shader = frame(batch(sprites, Vec::new()));
    let by_cpu = frame(batch(Vec::new(), placed));
    let changed = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(x, y)| x != y)
            .count()
    };
    [changed(&by_cpu, &bare), changed(&by_shader, &by_cpu)]
}

/// **`particle.vert` places a sprite's corners where the CPU
/// placed them**: billboards, ground sprites and triangle sprites of
/// assorted sizes, colours and UVs under an oblique camera (its right and
/// up rows not exact in binary), drawn once from their records and once
/// as the CPU's ready-placed triangles ([`placed_on_the_cpu`]): the two
/// pictures are byte-identical, and the sprites ink the frame.
///
/// Fails when a corner, UV or step is out of place, or right and up are taken
/// from another camera. Not seen here: a sum re-associated or contracted (a
/// corner one ulp off) — on the Arc 140V the rasterizer's sub-texel snap
/// absorbs it, so that guarantee rests on `precise`.
#[test]
fn the_shader_places_the_corners_the_cpu_placed() {
    let Some(device) = crate::gpu_tests::device_or_skip("particle corners") else {
        return;
    };
    // Many small sprites: each corner a few chances for a sub-texel
    // shift to move an edge texel.
    let sprites: Vec<Sprite> = (0..3_000_u16)
        .map(|i| {
            let (f, g) = (f32::from(i % 60), f32::from(i.div_euclid(60)));
            let tint = u8::try_from(i % 200).unwrap_or(0);
            Sprite {
                centre: [-180.0 + 6.13 * f, 23.0 - 2.71 * g, -150.0 + 5.97 * g],
                size: 2.3 + 0.0173 * f32::from(i % 97),
                colour: [40 + tint, 250 - tint, tint, 255],
                uvs: [[0.1, 0.2], [0.9, 0.15], [0.85, 0.95], [0.05, 0.8]],
                shape: match i % 3 {
                    0 => SpriteShape::Billboard,
                    1 => SpriteShape::Ground(u8::try_from(i % 16).unwrap_or(0)),
                    _ => SpriteShape::Triangle,
                },
            }
        })
        .collect();
    let [inked, differing] = by_shader_and_cpu(&device, sprites);
    assert!(inked > 2_000, "the sprites ink the frame: {inked} texels");
    assert_eq!(differing, 0, "texels the shader's corners moved");
}

/// An untinted legacy material sampling `atlas` in its first slot.
fn white(atlas: crate::mesh::AtlasId) -> StageMaterial {
    StageMaterial {
        program: crate::StageProgram::LEGACY,
        textures: std::array::from_fn(|slot| (slot == 0).then_some(atlas)),
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    }
}

/// At `(x, -10, 0)` looking along `+y`, 30 degrees, square.
fn from(x: f32) -> crate::camera::Camera {
    crate::camera::camera(
        [x, -10.0, 0.0],
        [x, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        std::f32::consts::FRAC_PI_6,
        1.0,
        1.0,
        100.0,
    )
    .expect("a camera")
}

/// One unblended billboard batch of `material` at the origin.
fn one_sprite(material: &StageMaterial) -> ParticleBatch {
    ParticleBatch {
        material: *material,
        clamp: SlotClamp::WRAP,
        blend: None,
        depth_write: true,
        depth_test: true,
        alpha_test: None,
        band: DrawBand::OPAQUE,
        sprites: vec![Sprite {
            centre: [0.0; 3],
            size: 1.0,
            colour: [255; 4],
            uvs: [[0.0; 2]; 4],
            shape: SpriteShape::Billboard,
        }],
        triangles: Vec::new(),
        under: None,
    }
}

/// **a batch wholly outside the view writes no vertex**; one in view, or
/// reaching into it by its sprites' reach, writes its quad. Camera at `(0, -10,
/// 0)` looking at the origin, 30 degrees. Fails on no cull (three quads), or a
/// box without the reach (the edge-straddling sprite dropped).
#[test]
fn a_batch_outside_the_view_writes_no_vertex() {
    let Some(device) = crate::gpu_tests::device_or_skip("particle cull") else {
        return;
    };
    let mut scene = small_scene(&device);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    let at = |x: f32, size: f32| {
        let mut batch = one_sprite(&material);
        if let Some(sprite) = batch.sprites.first_mut() {
            sprite.centre = [x, 0.0, 0.0];
            sprite.size = size;
        }
        batch
    };
    // Half the view's width at the origin: 10 * tan(15 degrees) = 2.68;
    // the third's centre is outside, its quad (2.5..3.5) straddles it.
    scene
        .particles
        .set_batches(vec![at(0.0, 1.0), at(100.0, 1.0), at(3.0, 1.0)]);
    let camera = from(0.0);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("the batches prepare");
    let count: u32 = scene.particles.frame.iter().map(|draw| draw.count).sum();
    assert_eq!(
        count, 2,
        "the origin's quad and the edge's, not the far one"
    );
}

/// A scene on a 64x64 target.
fn small_scene(device: &crate::RenderDevice) -> crate::Scene {
    let target = crate::offscreen::OffscreenTarget::with_depth(device, [64, 64])
        .expect("a target with depth");
    let depth = crate::DepthAttachment::new(device).expect("a depth format");
    let framing = crate::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    crate::Scene::new(
        device,
        target.subpass(),
        depth,
        framing,
        crate::light::rig_uniform(),
    )
    .expect("a scene")
}

/// **A run of batches with one material is one draw, and the run's
/// state is resolved again after another material or a refusal**
/// (`ParticlePass::prepare`'s `Resolved`). Batches A A X A B A X, where
/// B differs from A only in its TFACTOR and X names a texture this pass
/// has no view of: draws `[A x3, B, A]` over records 0..3, 3..4, 4..5,
/// and two refusals. **Fails if** A's state (its stage words)
/// carries over to B, the draws merge across B, or a refusal after a
/// resolved run is skipped.
#[test]
fn a_run_of_one_material_is_one_draw() {
    let Some(device) = crate::gpu_tests::device_or_skip("particle runs") else {
        return;
    };
    let mut scene = small_scene(&device);
    let mut elsewhere = small_scene(&device);
    let texel = [255; 4];
    let atlas = scene.upload_atlas(1, 1, &texel).expect("an atlas");
    let foreign = elsewhere.upload_atlas(1, 1, &texel).expect("an atlas");
    let material = |atlas, tfactor| StageMaterial {
        tfactor,
        ..white(atlas)
    };
    let a = one_sprite(&material(atlas, StageMaterial::WHITE));
    let b = one_sprite(&material(atlas, [128, 128, 128, 255]));
    let x = one_sprite(&material(foreign, StageMaterial::WHITE));
    scene
        .particles
        .set_batches(vec![a.clone(), a.clone(), x.clone(), a.clone(), b, a, x]);
    let camera = from(0.0);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("the batches prepare");
    let runs: Vec<(u32, u32)> = scene
        .particles
        .frame
        .iter()
        .map(|draw| (draw.first, draw.count))
        .collect();
    assert_eq!(runs, [(0, 3), (3, 1), (4, 1)], "A x3, B, A");
    assert_eq!(scene.particles.refused(), 2, "each X is refused");
    let [first, second, _] = [0, 1, 2].map(|k| &scene.particles.frame[k]);
    assert_ne!(first.record, second.record, "B's own stage words");
}

/// **A slot's clamp bits pick its address modes**: bit `k` of `u` / `v` clamps
/// slot `k`'s U / V, every other slot repeats. Fails on the masks ignored, U
/// and V crossed, or the bit shifted by one.
#[test]
fn a_slots_clamp_bits_pick_its_address_modes() {
    use vulkano::image::sampler::SamplerAddressMode::{ClampToEdge, Repeat};
    let clamp = SlotClamp {
        u: 0b100,
        v: 0b110,
        ..SlotClamp::WRAP
    };
    assert_eq!(clamp.modes(0), [Repeat, Repeat]);
    assert_eq!(clamp.modes(1), [Repeat, ClampToEdge]);
    assert_eq!(clamp.modes(2), [ClampToEdge, ClampToEdge]);
    assert_eq!(SlotClamp::WRAP.modes(2), [Repeat, Repeat]);
    assert_eq!(clamp.modes(9), [Repeat, Repeat], "past the mask");
}

/// **A clamped batch samples through a clamping sampler, a wrapping one
/// through the mesh pass's** (a triangle sprite's texcoords
/// run to -1 and 1.5, so a repeating sampler draws the texture again above
/// and beside the particle). Two batches of one material, one clamped:
/// two draws on two sets, and one clamping sampler built, U and V clamped.
/// **Fails if** the clamp bits never reach the sampler.
#[test]
fn a_clamped_batch_samples_through_a_clamping_sampler() {
    use vulkano::image::sampler::SamplerAddressMode::{ClampToEdge, Repeat};
    let Some(device) = crate::gpu_tests::device_or_skip("particle clamp") else {
        return;
    };
    let mut scene = small_scene(&device);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    let wrapped = one_sprite(&material);
    let clamped = ParticleBatch {
        clamp: SlotClamp {
            u: 1,
            v: 1,
            ..SlotClamp::WRAP
        },
        ..wrapped.clone()
    };
    scene.particles.set_batches(vec![wrapped, clamped]);
    let camera = from(0.0);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("the batches prepare");
    assert_eq!(scene.particles.frame.len(), 2, "one draw per set");
    let modes: Vec<_> = scene
        .particles
        .samplers
        .values()
        .map(|sampler| sampler.address_mode())
        .collect();
    assert_eq!(modes, [[ClampToEdge, ClampToEdge, Repeat]]);
}

/// **A small triangle sprite of a one-level texture keeps its round shape**:
/// a white dot with a clear border, 32x32, drawn as a clamped triangle whose
/// unit quad is under 3 pixels. Read at level 0 no pixel outside the quad is
/// inked. With its mip chain the same sprite reads a level whose border is no
/// longer clear, and the triangle's corners show.
/// **Fails if** the one-level bit does not reach the sampler, or the sampler
/// still reads the chain (the second half shows the picture can tell).
#[test]
fn a_far_one_level_sprite_inks_no_triangle() {
    const SIDE: u16 = 32;
    const EXTENT: u16 = 64;
    let Some(device) = crate::gpu_tests::device_or_skip("one-level particle") else {
        return;
    };
    let extent = [u32::from(EXTENT); 2];
    let target = crate::offscreen::OffscreenTarget::with_depth(&device, extent)
        .expect("a target with depth");
    let mut scene = small_scene(&device);
    scene.load_placeholder().expect("the placeholder");
    // The placeholder is behind the eye.
    let pose = crate::ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, -2000.0, 0.0],
    };
    scene.set_pose(Some(pose));
    let texels: Vec<u8> = (0..SIDE * SIDE)
        .flat_map(|i| {
            let [x, y] = [i % SIDE, i / SIDE].map(|v| f32::from(v) - 15.5);
            let inside = x.hypot(y) < 10.0;
            [255, 255, 255, if inside { 255 } else { 0 }]
        })
        .collect();
    let atlas = scene
        .upload_atlas(u32::from(SIDE), u32::from(SIDE), &texels)
        .expect("an atlas");
    let material = white(atlas);
    // 64 pixels over 2 * 1000 * tan(15 degrees) = 535.9 units.
    let unit = 2.0 * 1000.0 * (std::f32::consts::FRAC_PI_6 / 2.0).tan() / 64.0;
    let size = 2.8 * unit;
    let mut frame = |one_level: u8| -> Vec<u8> {
        let mut batch = one_sprite(&material);
        batch.clamp = SlotClamp {
            u: 1,
            v: 1,
            one_level,
        };
        batch.blend = crate::Blend::from_d3d(5, 6);
        batch.depth_write = false;
        if let Some(sprite) = batch.sprites.first_mut() {
            sprite.centre = [0.0, -2000.0, 0.0];
            sprite.size = size;
            sprite.shape = SpriteShape::Triangle;
        }
        scene.particles.set_batches(vec![batch]);
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("begin the pass");
        scene
            .record(&mut builder, extent)
            .expect("record the scene");
        target.finish(builder).expect("submit and read back")
    };
    // Inked pixels inside the unit quad (and half a pixel round it), and
    // outside it.
    let inked = |pixels: &[u8]| -> [usize; 2] {
        let mut out = [0_usize; 2];
        for (i, texel) in (0..EXTENT * EXTENT).zip(pixels.as_chunks::<4>().0) {
            let [x, y] = [i % EXTENT, i / EXTENT].map(|v| f32::from(v) + 0.5 - 32.0);
            let outside = x.abs().max(y.abs()) > 1.9;
            if texel[0] > 8 {
                out[usize::from(outside)] += 1;
            }
        }
        out
    };
    let [dot, corners] = inked(&frame(1));
    assert!(dot > 0, "the dot shows");
    assert_eq!(corners, 0, "pixels inked outside the dot's quad");
    let [_, chain_corners] = inked(&frame(0));
    assert!(chain_corners > 0, "the chain paints the triangle's corners");
}

/// **A kind of particles named ahead is built with the load**, once however
/// many batches have it, and the record of such a batch builds nothing.
///
/// Fails if the scene's prepare does not ask the particles: the record builds.
#[test]
fn a_named_kind_is_built_before_its_first_record() {
    let Some(device) = crate::gpu_tests::device_or_skip("a particle's pipeline") else {
        return;
    };
    let extent = [64; 2];
    let target = crate::offscreen::OffscreenTarget::with_depth(&device, extent)
        .expect("a target with depth");
    let mut scene = small_scene(&device);
    scene.load_placeholder().expect("the placeholder");
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    let batch = one_sprite(&material);
    let named = ParticleBatch {
        sprites: Vec::new(),
        ..batch.clone()
    };
    let without = scene.prepare_pipelines().expect("the scene's own");
    scene.set_particle_kinds([&named, &named].into_iter());
    let with = scene.prepare_pipelines().expect("the particles' too");
    assert_eq!(with, without + 1, "one kind");
    let before = device.pipeline_stats().in_record;
    scene.particles.set_batches(vec![batch]);
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("begin the pass");
    scene
        .record(&mut builder, extent)
        .expect("record the scene");
    target.finish(builder).expect("submit and read back");
    assert_eq!(scene.particles.frame.len(), 1, "the sprite is drawn");
    assert_eq!(device.pipeline_stats().in_record, before);
}

/// **A streak's record carries its axis** in the
/// record's last three floats (`particle.vert`'s f[12..15]) under shape
/// word 4, and every other shape keeps zeros there (its bytes as before).
/// **Fails if** the axis is not written, or a billboard's spare floats
/// change.
#[test]
#[allow(clippy::float_cmp, reason = "the bytes written")]
fn a_streak_record_carries_its_axis() {
    let floats = |bytes: &[u8], at: usize| -> [f32; 3] {
        std::array::from_fn(|k| {
            let o = at + 48 + 4 * k;
            bytes
                .get(o..o + 4)
                .and_then(|b| <[u8; 4]>::try_from(b).ok())
                .map_or(f32::NAN, f32::from_le_bytes)
        })
    };
    let sprite = Sprite {
        centre: [1.0, 2.0, 3.0],
        size: 0.5,
        colour: [255; 4],
        uvs: [[0.0; 2]; 4],
        shape: SpriteShape::Streak([0.25, -0.5, 4.0]),
    };
    let square = Sprite {
        shape: SpriteShape::Billboard,
        ..sprite
    };
    let bytes = [sprite, square]
        .map(|sprite| sprite_record(&sprite))
        .as_flattened()
        .as_flattened()
        .to_vec();
    let stride = usize::try_from(RECORD_STRIDE).unwrap_or(0);
    assert_eq!(bytes.len(), 2 * stride);
    assert_eq!(floats(&bytes, 0), [0.25, -0.5, 4.0]);
    assert_eq!(bytes.get(60), Some(&4), "shape word 4");
    assert_eq!(floats(&bytes, stride), [0.0; 3]);
}

/// **The weather's list draws its sprites in the order
/// given**, where the agents' list painter-sorts a blended batch far to
/// near; an empty weather list writes nothing. Camera at `(0, -10, 0)`
/// looking at the origin: sprites at y = 0, 2, 4 are near to far.
/// **Fails if** the weather's blended batch is sorted too.
#[test]
fn the_weather_list_draws_in_the_order_given() {
    let Some(device) = crate::gpu_tests::device_or_skip("weather particles") else {
        return;
    };
    let mut scene = small_scene(&device);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    let mut batch = one_sprite(&material);
    batch.blend = crate::Blend::from_d3d(5, 6);
    batch.depth_write = false;
    let template = batch.sprites.first().copied().expect("a sprite");
    batch.sprites = [0.0, 2.0, 4.0]
        .map(|y| Sprite {
            centre: [0.0, y, 0.0],
            ..template
        })
        .to_vec();
    let camera = from(0.0);
    let ys = |bytes: &[u8]| -> Vec<f32> {
        let stride = usize::try_from(RECORD_STRIDE).unwrap_or(1);
        bytes
            .chunks(stride)
            .filter_map(|r| r.get(4..8).and_then(|b| <[u8; 4]>::try_from(b).ok()))
            .map(f32::from_le_bytes)
            .collect()
    };
    scene.particles.set_weather_batches(Vec::new());
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("prepare");
    assert!(
        written(&scene.particles).is_empty(),
        "no weather, no record"
    );
    scene.particles.set_batches(vec![batch.clone()]);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("prepare");
    assert_eq!(
        ys(&written(&scene.particles)),
        [4.0, 2.0, 0.0],
        "agents: far to near"
    );
    scene.particles.set_batches(Vec::new());
    scene.particles.set_weather_batches(vec![batch]);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("prepare");
    assert_eq!(
        ys(&written(&scene.particles)),
        [0.0, 2.0, 4.0],
        "weather: as given"
    );
}

/// **`particle.vert` places a streak where the CPU
/// would**: `size` wide across `axis × forward`, `±axis` along, for
/// streaks leaning every way under an oblique camera (rain with wind,
/// and the splashes' upright ones). The cross product and its
/// normalisation are not `precise` in the shader, so a few edge texels
/// may move: at most 2 % of the inked ones.
///
/// Fails when the axis is ignored (a camera-facing square, the billboard) or
/// `across` is taken from the view's right (no turn about the axis): thousands
/// of texels.
#[test]
fn the_shader_places_a_streak_along_its_axis() {
    let Some(device) = crate::gpu_tests::device_or_skip("particle streaks") else {
        return;
    };
    let sprites: Vec<Sprite> = (0..600_u16)
        .map(|i| {
            let (f, g) = (f32::from(i % 30), f32::from(i.div_euclid(30)));
            // Every heading in the ground plane, half of them steep:
            // rain leaning with any wind.
            let (sin, cos) = (0.37 * f32::from(i)).sin_cos();
            let steep = if i % 2 == 0 { 6.0 } else { 1.0 };
            Sprite {
                centre: [-170.0 + 11.3 * f, 20.0 - 4.1 * g, -150.0 + 11.7 * g],
                size: 2.0 + 0.05 * f32::from(i % 13),
                colour: [200, 220, 255, 255],
                uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                shape: SpriteShape::Streak([6.0 * cos, 6.0 * sin, steep]),
            }
        })
        .collect();
    let [inked, differing] = by_shader_and_cpu(&device, sprites);
    assert!(inked > 1_000, "the streaks ink the frame: {inked} texels");
    assert!(
        differing * 50 <= inked,
        "texels the shader's streaks moved: {differing} of {inked}"
    );
}
/// [`glow_of_a_flame`]'s colour.
const FLAME: [u8; 4] = [204, 102, 51, 255];

/// The unblurred glow of a scene's one additive sprite, drawn with the
/// particles' pipeline for a world of `mode`, before that world's pass in the
/// same commands. A wall stands everywhere, `behind` units behind the sprite.
/// 32 x 24 texels, the sprite 8.4 of them wide in the middle.
fn glow_of_a_flame(
    device: &crate::RenderDevice,
    mode: crate::antialias::AntiAlias,
    behind: f32,
) -> Vec<[u8; 4]> {
    use vulkano::command_buffer::{ClearDepthStencilImageInfo, SubpassEndInfo};
    use vulkano::image::{Image, ImageCreateInfo, ImageUsage, view::ImageView};
    let (extent, quarter) = ([128, 96], [32, 24]);
    let world = crate::OffscreenTarget::with_depth_aa(device, extent, mode).expect("a world");
    let framing = crate::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    let mut scene = crate::Scene::new(
        device,
        world.subpass(),
        crate::DepthAttachment::new(device).expect("a depth format"),
        framing,
        crate::light::rig_uniform(),
    )
    .expect("a scene");
    scene.load_placeholder().expect("the placeholder");
    let pose = crate::ScenePose {
        eye: [137.3, -611.9, -233.7],
        target: [3.1, 7.7, -41.3],
    };
    scene.set_pose(Some(pose));
    let camera = scene
        .chosen_pose_camera(pose, 4.0 / 3.0)
        .expect("the pose's camera");
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let mut batch = one_sprite(&white(atlas));
    (batch.blend, batch.depth_write) = (crate::Blend::from_d3d(2, 2), false);
    let sprite = batch.sprites.first_mut().expect("a sprite");
    (sprite.centre, sprite.size, sprite.colour) = (pose.target, 124.0, FLAME);
    scene.particles.set_batches(vec![batch]);
    scene
        .particles
        .prepare(&scene.pass, &camera)
        .expect("the batch prepares");

    // The wall's clip depth, all over a prepass.
    let view_proj = camera.to_col_major_array();
    let [_, _, [x, y, z, _]] = camera.view_rows();
    let [x, y, z]: [f32; 3] = std::array::from_fn(|k| [x, y, z][k].mul_add(behind, pose.target[k]));
    let row = |k: usize| {
        view_proj[k] * x + view_proj[k + 4] * y + view_proj[k + 8] * z + view_proj[k + 12]
    };
    let target = crate::OffscreenTarget::new(device, quarter).expect("a target");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let wall = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            format: super::Format::D32_SFLOAT,
            extent: [128, 96, 1],
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        vulkano::memory::allocator::AllocationCreateInfo::default(),
    )
    .expect("a prepass");
    let mut clear = ClearDepthStencilImageInfo::image(std::sync::Arc::clone(&wall));
    clear.clear_value.depth = row(2) / row(3);
    builder.clear_depth_stencil_image(clear).expect("the wall");
    let wall = ImageView::new_default(wall).expect("a view");

    let colour = crate::OffscreenTarget::colour_format();
    let depth = world.depth_format().expect("a depth format");
    let mut pass = crate::glow::GlowPass::new(device, colour, depth, world.subpass(), false)
        .expect("the glow");
    let particles = &scene.particles;
    let vertices = particles.vertices.as_ref().expect("a sprite's record");
    let glow = pass
        .record(
            &mut builder,
            (extent, 1.0),
            ([&wall; 2], [128.0, 96.0]),
            |builder, extent| {
                let view = (([0.0; 2], extent), view_proj);
                particles.record(builder, view, vertices, &particles.frame, None)
            },
        )
        .expect("the glow records");

    world.begin(&mut builder, [0.0; 4]).expect("the world");
    scene
        .record(&mut builder, extent)
        .expect("the world records");
    builder
        .end_render_pass(SubpassEndInfo::default())
        .expect("the world ends");
    target.begin(&mut builder, [0.0; 4]).expect("the copy");
    crate::render_scale::DownsamplePass::new(device, target.subpass())
        .expect("a copy pass")
        .record(&mut builder, quarter, &glow.alone)
        .expect("the copy records");
    let pixels = target.finish(builder).expect("submit and read back");
    pixels.as_chunks::<4>().0.to_vec()
}

/// **The particles' own pipelines draw in the glow, ahead of the frame's
/// world pass, and a wall hides them**: one unit in front of the sprite it
/// leaves the glow black, one unit behind it the sprite is there whole, at
/// every sample count.
///
/// Fails for a glow without the wall's depth, or with no world pass after it
/// (nothing writes the camera's block).
#[test]
fn a_flame_behind_a_wall_does_not_glow() {
    use crate::antialias::{AntiAlias, MsaaLevel};
    let Some(device) = crate::gpu_tests::device_or_skip("a particle's glow") else {
        return;
    };
    for mode in [AntiAlias::Msaa(MsaaLevel::X4), AntiAlias::None] {
        let hidden = glow_of_a_flame(&device, mode, -1.0);
        assert!(hidden.iter().all(|p| p[..3] == [0; 3]), "{mode:?}: hidden");
        let seen = glow_of_a_flame(&device, mode, 1.0);
        for (i, texel) in seen.iter().enumerate() {
            let (x, y) = (i % 32, i / 32);
            // The texels its edge crosses are left out.
            let want = match (x, y) {
                (12..=19, 8..=15) => &FLAME[..3],
                (11..=20, 7..=16) => continue,
                _ => &[0; 3],
            };
            assert_eq!(&texel[..3], want, "{mode:?}: {x}, {y}");
        }
    }
}

/// **The record that follows takes what the glow prepared, and only that
/// record**: from another camera, with another soft depth or after new
/// batches it prepares its own. The weather never glows.
///
/// Fails when it is taken whatever it was prepared for, or never taken.
#[test]
fn a_record_takes_what_the_glow_prepared() {
    let Some(device) = crate::gpu_tests::device_or_skip("the glow's prepare") else {
        return;
    };
    let mut scene = small_scene(&device);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let mut flame = one_sprite(&white(atlas));
    (flame.blend, flame.depth_write) = (crate::Blend::from_d3d(2, 2), false);
    let (mesh, particles) = (&scene.pass, &mut scene.particles);
    let drawn = |particles: &super::ParticlePass| {
        let count: u32 = particles.frame.iter().map(|draw| draw.count).sum();
        (count, particles.vertices.clone())
    };

    particles.set_weather_batches(vec![flame.clone()]);
    let glows = particles.prepare_glow(mesh, &from(0.0), false);
    assert!(!glows.expect("prepares"), "the weather does not glow");

    particles.set_batches(vec![flame.clone()]);
    let again = |particles: &mut super::ParticlePass, camera: f32, soft: bool| {
        let glows = particles.prepare_glow(mesh, &from(0.0), false);
        assert!(glows.expect("prepares"), "the flame glows");
        let (count, before) = drawn(particles);
        assert_eq!(count, 2, "the flame and the weather's");
        particles.soft_on = soft;
        particles.prepare(mesh, &from(camera)).expect("prepares");
        let (count, after) = drawn(particles);
        (count, before == after)
    };
    assert_eq!(again(particles, 0.0, false), (2, true), "the same record");
    assert_eq!(again(particles, 0.0, true), (2, false), "a soft depth");
    assert_eq!(again(particles, 100.0, false).0, 0, "another camera");

    let glows = particles.prepare_glow(mesh, &from(0.0), false);
    assert!(glows.expect("prepares"));
    particles.set_batches(Vec::new());
    particles.prepare(mesh, &from(0.0)).expect("prepares");
    assert_eq!(drawn(particles).0, 1, "the weather's alone");
}

/// **SORTED KEYS RUN FAR TO NEAR, EQUAL DEPTHS IN THE CLOUD'S ORDER**: the
/// order of `f32::total_cmp` on the depths, then of the indices, also for
/// depths behind the eye, both zeros, the infinities and NaN.
///
/// Fails if a negative depth's bits are not turned over, or the near come
/// first.
#[test]
fn sorted_keys_run_far_to_near() {
    let mut depths = vec![
        0.0,
        -0.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -f32::NAN,
        f32::MIN_POSITIVE,
        -1.0,
        1.0,
    ];
    let mut bits = 0x1234_5678_u32;
    for _ in 0..500 {
        bits = bits.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        depths.push(f32::from_bits(bits));
        depths.push(f32::from((bits >> 24) as u8) - 100.0);
    }
    let mut wanted: Vec<usize> = (0..depths.len()).collect();
    wanted.sort_by(|&a, &b| depths[b].total_cmp(&depths[a]).then(a.cmp(&b)));
    let mut keys: Vec<u64> = depths
        .iter()
        .enumerate()
        .map(|(at, &depth)| super::far_first(depth, at))
        .collect();
    keys.sort_unstable();
    let order: Vec<usize> = keys.into_iter().map(super::sorted_index).collect();
    assert_eq!(order, wanted);
}

/// **A cloud that stands in a light does not darken it**: a dark covering
/// sprite of band 15 in front of a prism that adds light in band 11. Named as
/// under the prism it is drawn before it, so the middle texel keeps all the
/// light. **Fails if** the sprite is drawn after its band all the same, or if
/// a cloud beside it in the order, in no light, keeps it back or goes along.
#[test]
fn a_cloud_in_a_light_is_drawn_before_it() {
    use crate::scene::placeholder::{PLACEHOLDER_MAX, PLACEHOLDER_MIN, placeholder_prism};
    let Some(device) = crate::gpu_tests::device_or_skip("a cloud in a light") else {
        return;
    };
    let extent = [64, 64];
    let target = crate::offscreen::OffscreenTarget::with_depth(&device, extent)
        .expect("a target with depth");
    let mut scene = small_scene(&device);
    let (desc, vertices, indices) = placeholder_prism();
    let covers = crate::Blend::from_d3d(5, 6);
    let light = scene
        .load(
            crate::Subject::Props,
            crate::PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: PLACEHOLDER_MIN,
                max: PLACEHOLDER_MAX,
            },
            crate::Transform::IDENTITY,
            crate::PartAppearance {
                base_colour: [0.4; 3],
                atlas: None,
                blend: crate::Blend::from_d3d(5, 2),
                alpha_test: None,
            },
        )
        .expect("the light");
    let depth = crate::DepthRule {
        test: true,
        write: false,
        func: crate::DepthFunc::LessOrEqual,
    };
    let band = |n| DrawBand::new(n).expect("a band");
    assert!(scene.set_draw_state(light, depth, band(11)));
    let pose = crate::ScenePose {
        eye: [0.0, -600.0, -75.0],
        target: [0.0, 0.0, -75.0],
    };
    scene.set_pose(Some(pose));
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = white(atlas);
    // The middle texel, and one of the prism over the other cloud, which is
    // farther and in no light.
    let mut shot = |at: u8, under: bool, other: bool| -> [u8; 2] {
        let mut cloud = one_sprite(&material);
        (cloud.blend, cloud.depth_write, cloud.band) = (covers, false, band(at));
        cloud.under = under.then(|| [light].into());
        let sprite = cloud.sprites.first_mut().expect("a sprite");
        (sprite.centre, sprite.size) = ([0.0, -60.0, -75.0], 100.0);
        sprite.colour = [0, 0, 0, 200];
        let mut far = cloud.clone();
        far.under = None;
        let sprite = far.sprites.first_mut().expect("a sprite");
        (sprite.centre, sprite.size) = ([0.0, -40.0, -135.0], 20.0);
        let clouds = if other { vec![far, cloud] } else { vec![cloud] };
        scene.particles.set_batches(clouds);
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("begin the pass");
        scene.record(&mut builder, extent).expect("the scene");
        let frame = target.finish(builder).expect("submit and read back");
        // 5 units a texel: the other cloud's middle is 12 texels higher.
        [32, 20].map(|y| frame.as_chunks::<4>().0[y * 64 + 32][0])
    };
    let [bare, clear] = shot(15, true, false);
    let [beside, dark] = shot(15, true, true);
    assert_eq!(beside, bare, "the other cloud keeps it back");
    assert!(2 * dark < clear, "the other goes along: {dark} of {clear}");
    let mut middle = |at, under| shot(at, under, false)[0];
    let (over, under) = (middle(15, false), middle(15, true));
    assert!(over > 0 && under > 2 * over, "over {over}, under {under}");
    assert_eq!(middle(10, false), under, "before its light as it is");

    // A light somewhere in band 13, or before the air fog.
    let place = |scene: &mut crate::Scene, at: u8, light: u8| {
        let mut cloud = one_sprite(&material);
        (cloud.blend, cloud.depth_write, cloud.band) = (covers, false, band(at));
        cloud.under = Some([].into());
        scene.particles.set_batches(vec![cloud]);
        let camera = scene.chosen_pose_camera(pose, 1.0).expect("a camera");
        let prepared = scene.particles.prepare(&scene.pass, &camera);
        prepared.expect("it prepares");
        let light = super::QueueAt {
            band: band(light),
            rank: 2,
        };
        let view = ([0.0; 2], extent);
        let splices = scene.particles.splices(&camera, view, &|_| Some(light));
        let [splice] = splices.as_slice() else {
            panic!("one run");
        };
        (splice.at().band.get(), splice.at().rank)
    };
    assert_eq!(place(&mut scene, 15, 13), (13, 2), "before its light");
    assert_eq!(place(&mut scene, 11, 13), (12, 0), "before it already");
    assert_eq!(place(&mut scene, 15, 3), (16, 0), "the fog's side is kept");
}
