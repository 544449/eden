//! A texture's texels in the picture.

use eden_assets::model::MeshDesc;

use super::{
    EXTENT, FOV, GAME_UP, VIEW_AXIS, depth_target_and_pass, is_ink, measure, opaque_draw,
    pack_indices, render,
};
use crate::camera::{Camera, frame_bounding_box};
use crate::gpu_tests::{device_or_skip, write_bmp};
use crate::light::{CLEAR_COLOUR, DirectionalLight, PART_COLOURS, rig_uniform_from_scene};
use crate::mesh::{GpuMesh, MeshDraw, MeshPass};
use crate::offscreen::OffscreenTarget;

/// A quad facing the camera in the `x` / `-z` plane, with a normal and one
/// texcoord set that runs from 0 to `repeats`. Position at 0, normal at 12,
/// texcoord at 24: an OFFSET layout, so an attribute wired to a hardcoded 12 or
/// 16 fails.
fn textured_quad(pass: &MeshPass, repeats: f32) -> GpuMesh {
    const STRIDE: u16 = 32;
    let corners: [([f32; 3], [f32; 3], [f32; 2]); 4] = [
        ([-50.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, repeats]),
        ([50.0, 0.0, 0.0], [0.0, -1.0, 0.0], [repeats, repeats]),
        ([-50.0, 0.0, -100.0], [0.0, -1.0, 0.0], [0.0, 0.0]),
        ([50.0, 0.0, -100.0], [0.0, -1.0, 0.0], [repeats, 0.0]),
    ];
    let mut vertex_bytes = Vec::new();
    for (position, normal, uv) in corners {
        for value in position.into_iter().chain(normal).chain(uv) {
            vertex_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    assert_eq!(vertex_bytes.len(), 4 * usize::from(STRIDE));
    let desc = MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        ..MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("32 is not zero"),
            6,
        )
    };
    let mesh = pass
        .upload_mesh(desc, &vertex_bytes, &pack_indices(&[0, 1, 2, 2, 1, 3]))
        .expect("the textured quad uploads");
    assert!(mesh.has_texcoord(), "the descriptor names a texcoord at 24");
    mesh
}

/// The camera that frames [`textured_quad`].
fn quad_camera() -> Camera {
    frame_bounding_box(
        [-50.0, 0.0, -100.0],
        [50.0, 0.0, 0.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("the quad frames")
}

/// **The texture path, without the archive.** A quad with real texcoords,
/// an atlas of four distinct texels, and an assertion that the frame holds
/// the atlas's colours and NOT the base colour.
///
/// This is the half of texturing that CI would run if CI had a device: the
/// vertex attribute at `texcoord0_offset`, the descriptor at set 0 binding 1,
/// the sampler, and the fragment shader's flag. It runs on a workstation and
/// skips loudly without one.
///
/// Fails on a texcoord attribute wired to the wrong offset, an atlas bound to
/// the wrong binding, a `texture_flag` that never reaches the shader, and a
/// fragment shader that multiplies the texel by the base colour instead of
/// replacing it.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: upload, draw, compare, measure"
)]
fn a_textured_quad_samples_its_atlas_and_not_its_base_colour() {
    // A 2x2 atlas: four saturated, mutually distinguishable texels, none of
    // which is the base colour and none of which the rig can turn into
    // another.
    const ATLAS: [[u8; 4]; 4] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 0, 255],
    ];

    let Some(device) = device_or_skip("the mesh synthetic texture path") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);
    let texels: Vec<u8> = ATLAS.iter().flatten().copied().collect();

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    let atlas = pass
        .upload_atlas(&mut builder, 2, 2, &texels)
        .expect("the atlas uploads");

    let mesh = textured_quad(&pass, 1.0);
    let camera = quad_camera();

    let base_colour = PART_COLOURS[0];
    let draws = [MeshDraw {
        atlas: Some(atlas),
        ..opaque_draw(&mesh, base_colour)
    }];

    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), &camera, &draws)
        .expect("record the textured draw");
    let pixels = target.finish(builder).expect("submit and read back");
    let path = write_bmp(&pixels, EXTENT, "mesh-textured-quad");
    println!("BMP: {}", path.display());

    // The control. The same quad, the same rig, the same camera, drawn with no
    // atlas: everything downstream of the texture is held fixed, so the
    // difference between the two frames is the texture and nothing else. That
    // is worth more than a computed expectation, because it needs no second
    // copy of the shading arithmetic to compare against.
    let flat_draws = [opaque_draw(&mesh, base_colour)];
    let flat = render(&target, &mut pass, &camera, &flat_draws);
    write_bmp(&flat, EXTENT, "mesh-textured-quad-untextured");

    // The quad's normal is constant, so every drawn texel takes the SAME
    // shade -- which is what lets the assertion be about the atlas alone.
    // Collect the drawn hues and check they came from the atlas.
    let mut saw_red = false;
    let mut saw_green = false;
    let mut saw_blue = false;
    let mut saw_yellow = false;
    for texel in pixels.as_chunks::<4>().0 {
        if !is_ink([texel[0], texel[1], texel[2], texel[3]]) {
            continue;
        }
        let (r, g, b) = (
            u16::from(texel[0]),
            u16::from(texel[1]),
            u16::from(texel[2]),
        );
        // Hue by which channel dominates. Deliberately coarse: the rig
        // scales all three, and the point is WHICH texel was sampled, not
        // what the shading multiplied it by.
        if r > g + 40 && r > b + 40 {
            saw_red = true;
        } else if g > r + 40 && g > b + 40 {
            saw_green = true;
        } else if b > r + 40 && b > g + 40 {
            saw_blue = true;
        } else if r > b + 40 && g > b + 40 {
            saw_yellow = true;
        }
    }

    assert!(
        saw_red && saw_green && saw_blue && saw_yellow,
        "the frame does not hold all four atlas texels (red {saw_red}, green \
         {saw_green}, blue {saw_blue}, yellow {saw_yellow}). All four missing \
         means the atlas never bound; a subset means the texcoords are wrong \
         or the sampler is clamping where it should wrap"
    );

    // And the base colour must be REPLACED, not tinted. `PART_COLOURS[0]` is
    // a near-neutral pale grey, so the control frame is overwhelmingly
    // low-saturation and the textured one must not be. Both fractions come from
    // the same predicate over the same geometry, which is what makes the
    // comparison mean *"the texture replaced the base"* rather than *"these
    // numbers looked right"*.
    //
    // **The textured frame is NOT expected to be 0 % neutral, and the bound
    // says so.** The atlas is 2x2 under `Filter::Linear`, so its interior
    // bilinearly blends all four texels and the mean of red, green, blue and
    // yellow is a grey. That is correct filtering, not a leak of the base
    // colour — measured at 5.4 % — and a bound of zero would fail on a
    // correct render.
    let base_spread = base_colour
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max)
        - base_colour.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(
        base_spread < 0.10,
        "this assertion needs a near-neutral base colour and PART_COLOURS[0] \
         has a spread of {base_spread}"
    );

    // "Near-neutral" is measured against the control frame's own mean colour,
    // not against grey: the rig tints the pale base (the game's fill is
    // cool), so an absolute saturation bound measured the rig's hue rather than
    // whether the base reached the frame.
    let inked_of = |frame: &[u8]| -> Vec<[u8; 4]> {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .filter(|t| is_ink(*t))
            .collect()
    };
    let flat_inked = inked_of(&flat);
    let flat_mean: [f32; 3] = std::array::from_fn(|c| {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a sum and a count bounded by the frame"
        )]
        {
            flat_inked.iter().map(|t| f32::from(t[c])).sum::<f32>() / flat_inked.len().max(1) as f32
        }
    });
    let neutral_fraction = |frame: &[u8]| {
        let inked = inked_of(frame);
        let neutral = inked
            .iter()
            .filter(|t| (0..3).all(|c| (f32::from(t[c]) - flat_mean[c]).abs() < 26.0))
            .count();
        #[allow(
            clippy::cast_precision_loss,
            reason = "two counts bounded by the frame"
        )]
        {
            neutral as f64 / inked.len().max(1) as f64
        }
    };

    let flat_neutral = neutral_fraction(&flat);
    let textured_neutral = neutral_fraction(&pixels);
    println!("neutral fraction: flat {flat_neutral:.4}, textured {textured_neutral:.4}");
    assert!(
        flat_neutral > 0.95,
        "the untextured frame is only {flat_neutral:.4} near its own mean {flat_mean:?}: one \
            base colour on a flat quad must be almost uniform"
    );
    assert!(
        textured_neutral < 0.25,
        "{textured_neutral:.4} of the textured frame is near-neutral against \
         {flat_neutral:.4} of the untextured frame, so the base colour is reaching \
         the frame: the fragment shader is blending the texel with \
         `base_and_flag.rgb` instead of replacing it, or the texture flag \
         never arrived"
    );
}

/// **The point of the mip chain, drawn rather than argued: a texture minified
/// far below its texel density resolves to its own average instead of to an
/// arbitrary texel.**
///
/// The fixture is chosen so the expected image is *exact* rather than
/// *smoother*, because "smoother" is not a predicate anything can assert
/// safely. A one-texel checkerboard of 64 and 190 averages to **exactly 127**,
/// and a 2:1 linear blit of a 2x2 block of it is exactly that average with no
/// rounding — 64 + 190 is even, and every level below the first is a uniform
/// 127 averaging to 127 again. So **every level from 1 down is a flat grey**,
/// and the quad's normal is constant, so a correct minified draw of it is
/// **one colour**, not a range.
///
/// The quad is drawn face-on at a constant depth, so the minification is
/// uniform across it: 33 repeats of a 256-texel atlas is 8448 texels over a
/// quad a few hundred pixels wide, which is a LOD near 4 everywhere and nowhere
/// near the level-0 blend at LOD < 1.
///
/// Fails on: `mip_levels` left at 1; the sampler left at vulkano's default
/// `lod: 0.0..=0.0`, which pins every sample to level 0 however many levels the
/// image has — **that half alone reproduces the whole defect and no level-count
/// assertion can see it**; a `mipmap_mode` left at `Nearest` while the blits
/// fill garbage; a chain whose lower levels were never written, which samples
/// undefined memory rather than 127.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: build the checkerboard, upload, draw, measure"
)]
fn a_minified_texture_resolves_to_its_average_and_not_to_one_texel() {
    /// The two checkerboard values. Their mean is exactly 127, and both are far
    /// enough above the ink threshold that a correct render inks every pixel of
    /// the quad — so the assertion is over the whole quad and not over whichever
    /// half survived a threshold.
    const DARK: u8 = 64;
    const LIGHT: u8 = 190;
    /// The atlas edge, and the repeat count across the quad. 33 rather than a
    /// power of two on purpose: with an even integer number of texels per
    /// screen pixel, a *mipless* bilinear tap lands on the same texel parity at
    /// every pixel and averages to 127 as well — which would make this test
    /// pass with the defect still in place.
    const ATLAS_EDGE: u32 = 256;
    const REPEATS: f32 = 33.0;
    /// Luminance is the plain sum of three channels, so this is two levels per
    /// channel.
    const SPREAD_TOLERANCE: u16 = 6;
    /// Larger than the other pictures: `REPEATS` is chosen for this width.
    const WIDE: [u32; 2] = [512, 512];

    let Some(device) = device_or_skip("the mipmap minification case") else {
        return;
    };
    if !device.can_generate_rgba8_mipmaps() {
        println!(
            "SKIPPED -- NOT A PASS: {} cannot blit R8G8B8A8_UNORM with a linear \
             filter, so there is no chain to sample.",
            device.device_name()
        );
        return;
    }

    let mut texels = Vec::with_capacity((ATLAS_EDGE * ATLAS_EDGE * 4) as usize);
    for y in 0..ATLAS_EDGE {
        for x in 0..ATLAS_EDGE {
            let value = if (x + y) % 2 == 0 { DARK } else { LIGHT };
            texels.extend_from_slice(&[value, value, value, 255]);
        }
    }

    let target = OffscreenTarget::with_depth(&device, WIDE).expect("a target with depth");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    let atlas = pass
        .upload_atlas(&mut builder, ATLAS_EDGE, ATLAS_EDGE, &texels)
        .expect("the checkerboard atlas uploads");

    // The same quad the textured-atlas test uses, with the UVs multiplied out
    // so the atlas repeats across it far below one texel per pixel.
    let mesh = textured_quad(&pass, REPEATS);
    let camera = quad_camera();
    let draws = [MeshDraw {
        atlas: Some(atlas),
        ..opaque_draw(&mesh, PART_COLOURS[0])
    }];

    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), &camera, &draws)
        .expect("record the minified draw");
    let pixels = target.finish(builder).expect("submit and read back");
    let path = write_bmp(&pixels, WIDE, "mesh-minified-checkerboard");
    println!("BMP: {}", path.display());

    let ink = measure(&pixels, WIDE);
    let spread = ink.max_luminance.saturating_sub(ink.min_luminance);
    println!(
        "minified: inked {:.4} luminance {}..{} spread {spread} distinct {}",
        ink.fraction(),
        ink.min_luminance,
        ink.max_luminance,
        ink.distinct_luminance
    );

    // The instrument before the thing it measures: an empty frame would make
    // the spread trivially zero, so "nothing drew" must not read as a pass.
    assert!(
        ink.fraction() > 0.10,
        "only {:.4} of the frame is inked, so the quad did not draw and the \
         spread below would be a measurement of the clear colour",
        ink.fraction()
    );
    assert!(
        spread <= SPREAD_TOLERANCE,
        "the minified quad spans {spread} luminance ({}..{}) over {} distinct \
         values. Every mip level below 0 is a uniform grey and the quad has one \
         normal, so a correct draw is one colour: this is a level-0 sample, \
         which means either the image has one level or the sampler's LOD range \
         is pinned to 0",
        ink.min_luminance,
        ink.max_luminance,
        ink.distinct_luminance
    );
}

/// **THE COLOUR-SPACE CONTRACT: a texel reaches the frame multiplied by the
/// light and by NOTHING ELSE — no transfer function on the way in, and none on
/// the way out.**
///
/// This is not a claim that Eden's shading is *physically* right. It is a claim
/// that it gives **the game's picture**, and the two are different things:
/// `mesh.frag` multiplies **encoded** texels by the light values and writes the
/// product out unconverted, with no `pow`, no sRGB encode and no gamma.
///
/// # Why this test exists rather than a paragraph
///
/// The modern-renderer instinct — *sample sRGB, light linear, encode on
/// output* — is correct for a renderer that is not imitating a 2005 D3D9
/// title, and it is what a reader arrives with. Without an assertion on the
/// colour space, that change would pass and ship a picture that is **brighter
/// and flatter in the midtones than retail**. A decision that only a module
/// comment defends is a decision the next reader overturns by accident.
///
/// # What the numbers are, and why they discriminate
///
/// The rig is ambient-only — one directional light at zero colour and zero
/// intensity, which `rig_uniform_from_scene`'s own second-light rule turns into
/// a fully dark pair — so `lit` is exactly the ambient and the frame is
/// `texel × ambient`, with no `N·L`, no omni term and no falloff in it. Each
/// texel is measured under **two** lights, and the pair is the point:
///
/// | ambient | texel 128 → shipped | → `_SRGB`, no encode | → `_SRGB` + encode |
/// |---|---|---|---|
/// | **1.0** — the round trip | **128** | **55** | **128** |
/// | **0.5** — the discriminator | **64** | **28** | **92** |
///
/// **The `1.0` row is a control, not the evidence, and reading it as the
/// evidence is the trap this table exists to close.** A round trip — a known
/// value in, sampled and re-encoded, out again — is the obvious cheap check for
/// a colour-space change, and at unit light it is the **identity in both
/// spaces**: `encode(decode(v) × 1)` is `v`. So it passes the shipped build and
/// the full sRGB proposal *identically*, and cannot tell them apart. What it
/// does buy is real but narrower: it proves the sampler, the filter, the target
/// and the readback are not mangling a value, so a failure in the `0.5` row is
/// about the transfer function and nothing else.
///
/// **Only a light below 1.0 separates the spaces**, because that is where
/// `encode(decode(v) × k)` and `v × k` stop agreeing. The `0.5` row is where
/// this test earns its keep, and the `_SRGB` + encode column is the dangerous
/// one: 92 against 64 is a picture nobody would call broken, which is why a
/// *number* is asserted here rather than an appearance.
///
/// Fails on an atlas created in any `_SRGB` format (the sampler then decodes on
/// every fetch); a linear→sRGB encode added to `mesh.frag`'s output; a `pow` on
/// the sampled albedo; an `_SRGB` render target under this pass. Each moves
/// every row of the table at once.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: build the rig, the quad, then one render per texel"
)]
fn a_texel_reaches_the_frame_with_no_transfer_function_applied() {
    /// The two lights, and **only the second one discriminates** -- see the
    /// round-trip paragraph in the doc comment. `1.0` is the identity, so it
    /// measures that nothing between the atlas and the readback mangles a
    /// value. `0.5` is exact in `UNORM` for every even texel below, so the
    /// expected byte needs no rounding rule, and it is where the two spaces
    /// separate.
    const AMBIENTS: [(f32, &str); 2] = [(1.0, "round trip"), (0.5, "discriminator")];
    /// All even, and none of them 0 or 255: the endpoints are fixed points of
    /// the sRGB transfer function in both directions, so a texel of 0 or 255
    /// comes back identical under all three states and would make this test
    /// pass with either defect in place.
    const TEXELS: [u8; 5] = [32, 64, 128, 192, 240];
    /// `UNORM` rounding only. The arithmetic is exact; this absorbs the one
    /// unit either way that a driver's round-to-nearest may differ on.
    const TOLERANCE: i32 = 2;

    let Some(device) = device_or_skip("the colour-space contract") else {
        return;
    };

    // An ambient-only rig. One directional light with zero colour and zero
    // intensity: `rig_uniform_from_scene` fills the second slot from its own
    // `dark` fallback rather than from the character doll's fill, so both
    // directional terms are exactly zero and `lit == ambient` in every channel.
    // Passing an EMPTY slice would do the opposite -- the documented empty case
    // is the pregame doll's KEY and FILL, which is a rig, not an absence.
    let rig_for = |ambient: f32| {
        rig_uniform_from_scene(
            &[DirectionalLight {
                colour: [0.0; 3],
                intensity: 0.0,
                direction: [0.0, -1.0, 0.0],
            }],
            [ambient; 3],
        )
    };

    let rig = rig_for(AMBIENTS[0].0);
    assert_eq!(
        rig.key_colour[..3],
        [0.0; 3],
        "the rig must carry no directional light, or `lit` is not the ambient"
    );
    assert_eq!(rig.fill_colour[..3], [0.0; 3]);
    // `< 0.5` and not `== 0.0`: the count is a non-negative integral float, so
    // the two are the same claim and only one of them is a float equality.
    assert!(
        rig.omni_count[0] < 0.5,
        "an omni light would add a term the expected value below does not carry"
    );

    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut pass =
        MeshPass::with_rig(&device, target.subpass(), rig).expect("the mesh pass builds");

    // At UV 0..1 the uniform atlas covers the quad once and magnification
    // cannot pull in a neighbour.
    let mesh = textured_quad(&pass, 1.0);
    let camera = quad_camera();

    for (ambient, role) in AMBIENTS {
        // Rewritten through the buffer the pass already holds, so every
        // `AtlasId` stays valid and only the rig changes between the two
        // sweeps. The previous frame was submitted and waited on, so there is
        // no work in flight for this to conflict with.
        pass.set_rig(rig_for(ambient)).expect("rewrite the rig");

        for texel_value in TEXELS {
            // Uniform, so linear filtering and every mip level return the same
            // value and the measurement is about the transfer function alone.
            let texels: Vec<u8> =
                std::iter::repeat_n([texel_value, texel_value, texel_value, 255], 4)
                    .flatten()
                    .collect();

            let mut builder = target
                .begin_command_buffer()
                .expect("begin the command buffer");
            let atlas = pass
                .upload_atlas(&mut builder, 2, 2, &texels)
                .expect("the uniform atlas uploads");
            target
                .begin(&mut builder, CLEAR_COLOUR)
                .expect("begin the render pass");
            pass.record(
                &mut builder,
                target.extent(),
                &camera,
                &[MeshDraw {
                    atlas: Some(atlas),
                    ..opaque_draw(&mesh, PART_COLOURS[0])
                }],
            )
            .expect("record the draw");
            let pixels = target.finish(builder).expect("submit and read back");

            let centre = crate::gpu_tests::texel(&pixels, EXTENT, EXTENT[0] / 2, EXTENT[1] / 2);
            // `texel_value / 255 * ambient * 255`. At an ambient of 1.0 this is
            // the texel itself; at one half and an even texel it is exact.
            let expected = (f32::from(texel_value) * ambient).round() as i32;
            let decode_only =
                (srgb_to_linear(f32::from(texel_value) / 255.0) * ambient * 255.0).round() as i32;
            let decode_encode =
                (linear_to_srgb(srgb_to_linear(f32::from(texel_value) / 255.0) * ambient) * 255.0)
                    .round() as i32;
            println!(
                "colour space [{role}, ambient {ambient}]: texel {texel_value:3} -> {centre:?}  \
                 expected {expected}  (decode only {decode_only}, decode+encode {decode_encode})"
            );

            for (channel, value) in centre[..3].iter().enumerate() {
                assert!(
                    (i32::from(*value) - expected).abs() <= TOLERANCE,
                    "texel {texel_value} under an ambient of {ambient} came back \
                     as {centre:?}; channel {channel} is {value} against an \
                     expected {expected}. The client applies NO transfer \
                     function: a texel goes through the texture combine, \
                     alpha test, depth test, fog, and nothing else, \
                     so {decode_only} means the atlas is an `_SRGB` format \
                     decoding on every fetch, and {decode_encode} means \
                     something is encoding on output.",
                );
            }
            assert_eq!(centre[3], 255, "the pass writes an opaque alpha");
        }
    }
}

/// The sRGB electro-optical transfer function, **for the diagnostic line in
/// the test above and for nothing else**.
///
/// It is deliberately not used by any rendering path: it exists so a failure
/// message can name the two wrong answers by their values rather than
/// describing them, which is what makes a failing run legible. IEC 61966-2-1's
/// own piecewise form.
fn srgb_to_linear(encoded: f32) -> f32 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// The inverse of [`srgb_to_linear`], on the same terms.
fn linear_to_srgb(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}
