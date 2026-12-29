use eden_math::v3::length;

use super::{
    CLEAR_COLOUR, DIAGNOSTIC_AMBIENT, DirSense, DirectionalLight, FILL, KEY, LightRig,
    OMNI_ATTENUATION_REFERENCE_DIVISOR, OmniLight, PART_COLOURS, RIG_DIRECTIONAL_SLOTS,
    RIG_OMNI_SLOTS, TerrainEnv, TerrainLight, brightest_shaded, darkest_shaded, rig_uniform,
    rig_uniform_from_scene, rig_uniform_from_scene_with_omni,
    rig_uniform_from_scene_with_omni_at_base, rig_uniform_with_ambient, terrain_light,
    to_light_under,
};

/// A rig row keeps the stored words bit for bit and reverses its colour
/// bytes: `stored` neither rounds the scale nor touches the direction.
#[test]
fn a_stored_rig_row_keeps_its_words_and_reverses_its_bytes() {
    let words = [0x3e60_bb6f, 0xbf58_8909, 0x3ef7_f738];
    let light = DirectionalLight::stored([255, 0, 51], 0x3eb1_a9fc, words);
    let rgb = [0.2_f32, 0.0, 1.0].map(f32::to_bits);
    assert_eq!(light.colour.map(f32::to_bits), rgb);
    assert_eq!(light.intensity.to_bits(), 0x3eb1_a9fc);
    assert_eq!(light.direction.map(f32::to_bits), words);
}

/// The lit sum is the client's two roundings, `(sun / 255) * scale` to f32 and
/// then `+ base` to f32, bit for bit, on inputs where a fused multiply-add
/// would answer otherwise. Fails on a `mul_add` there.
#[test]
#[allow(
    clippy::suboptimal_flops,
    reason = "the client's unfused product and sum"
)]
fn the_lit_sum_rounds_the_product_before_the_add() {
    let (intensity, elevation, ambient) = (0.3_f32, 0.7_f32, 0.2_f32);
    let scale = intensity * elevation;
    let mut differing = 0;
    for sun_byte in 1..=255_u8 {
        for ambient_byte in [1_u8, 37, 128, 254] {
            let sun = f32::from(sun_byte) / 255.0;
            let base = ambient * (f32::from(ambient_byte) / 255.0);
            let unfused = sun * scale + base;
            if unfused.to_bits() == sun.mul_add(scale, base).to_bits() {
                continue;
            }
            differing += 1;
            let light = terrain_light(
                [0, 0, sun_byte],
                intensity,
                [0, 0, ambient_byte],
                ambient,
                [0.0, 0.0, elevation],
            );
            assert_eq!(
                light.diffuse_plus_ambient[0].to_bits(),
                unfused.to_bits(),
                "sun byte {sun_byte}, ambient byte {ambient_byte}"
            );
        }
    }
    assert!(differing > 0, "no input where the two roundings differ");
}

/// Only `sun_direction[2]` reaches the **two-constant lerp's** pair.
///
/// Swept over x and y: the lerp multiplies by `dir.z` alone, so a `dot(N, L)`
/// or a vector length creeping into *those two fields* shows up as a
/// difference here. A single sample would not distinguish them.
///
/// Not `assert_eq!` on the whole struct: it also carries the sun vector for the
/// `N·L` composite, which changes with x and y. The claim is about the pair.
#[test]
fn only_the_z_component_of_the_sun_direction_reaches_the_lerp_constants() {
    let reference = terrain_light([255, 255, 255], 1.0, [0, 0, 0], 0.0, [0.0, 0.0, 0.25]);
    for x in [-1.0_f32, 0.0, 0.5, 7.0] {
        for y in [-3.0_f32, 0.0, 2.0] {
            let other = terrain_light([255, 255, 255], 1.0, [0, 0, 0], 0.0, [x, y, 0.25]);
            assert_eq!(
                bits(other.ambient),
                bits(reference.ambient),
                "changing x or y changed lightAmbient; only dir.z is read"
            );
            assert_eq!(
                bits(other.diffuse_plus_ambient),
                bits(reference.diffuse_plus_ambient),
                "changing x or y changed lightDiffusePlusAmbient; only dir.z is read"
            );
        }
    }
}

/// The `N·L` composite's sun colour is the intensity times the colour and
/// **nothing else** — no elevation scale, no clamp.
///
/// The subject is chosen so that each candidate defect lands on its own
/// number: `dir.z` is `0.5` and the intensity `3.0`, so folding the
/// elevation in gives `1.5`, a stray `saturate` gives `1.0`, and only the
/// client's own quantity gives `3.0`.
#[test]
fn the_n_dot_l_sun_colour_takes_the_intensity_but_not_the_elevation() {
    let light = terrain_light([0, 0, 255], 3.0, [0, 0, 0], 0.0, [0.0, 0.0, 0.5]);
    assert!(
        (light.sun_colour[0] - 3.0).abs() < f32::EPSILON,
        "red must be intensity x 1.0 = 3.0, found {}. 1.5 means the \
         elevation was folded in; 1.0 means it was clamped",
        light.sun_colour[0]
    );
    // The BGR reversal, on the same subject: byte 2 is 255 and byte 0 is 0.
    assert!(
        light.sun_colour[2].abs() < f32::EPSILON,
        "blue must be 0: byte 0 is 0, found {}. Non-zero here is a missing \
         BGR reversal",
        light.sun_colour[2]
    );
    // And the lerp's constant on the same call really is the clamped one, so
    // the assertion above is not passing because nothing clamps anywhere.
    assert!(
        (light.diffuse_plus_ambient[0] - 1.0).abs() < f32::EPSILON,
        "the lerp's sum still saturates, found {}",
        light.diffuse_plus_ambient[0]
    );
}

/// The sun's direction is carried whole and **unflipped**.
///
/// The client does not negate `x` and `z` for a sun below the horizon, and Eden
/// carries the client's vector. A negative `z` going in must come out negative.
#[test]
fn the_sun_direction_is_carried_unflipped() {
    let down = terrain_light([255, 255, 255], 1.0, [0, 0, 0], 0.0, [0.6, 0.0, -0.8]);
    assert_eq!(
        bits(down.sun_direction),
        bits([0.6, 0.0, -0.8]),
        "the vector is carried verbatim; a flip here is an inference, not the \
         client's"
    );
}

/// `UNLIT` leaves the albedo alone under **both** composites.
///
/// The two-constant lerp is the white pair. The `N·L` composite is
/// `saturate(m2x · albedo · (saturate(sun · ndl) + saturate(ambient)))`, which
/// is `albedo` only because the sun is black — a white sun would add to a white
/// ambient and blow out. This evaluates that composite here rather than
/// trusting the reasoning, because the constant is what a scene with no map
/// draws with.
#[test]
fn the_unlit_terrain_light_is_the_identity_under_both_composites() {
    let unlit = TerrainLight::UNLIT;
    // Half-lit albedo, so a doubled light term cannot hide behind the outer
    // saturate the way it would at albedo 1.0.
    let albedo = 0.5_f32;
    for channel in 0..3 {
        assert!(
            (unlit.diffuse_plus_ambient[channel] - 1.0).abs() < f32::EPSILON,
            "lerp channel {channel} is not 1.0"
        );
        // ndl = 1: the sun points straight up and flat ground faces it.
        let sun = (unlit.sun_colour[channel] * 1.0_f32).clamp(0.0, 1.0);
        let ambient = unlit.ambient[channel].clamp(0.0, 1.0);
        let n_dot_l = (albedo * (sun + ambient).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        assert!(
            (n_dot_l - albedo).abs() < f32::EPSILON,
            "N.L composite channel {channel} turns an albedo of {albedo} into \
             {n_dot_l}. A white `sun_colour` beside the white ambient doubles \
             the light term, which is not an identity"
        );
    }
}

/// The block is eight `vec4`s, 128 bytes, and every field is a `vec4`.
///
/// **This is a Vulkan contract, not a tidiness check.** `TerrainEnv` is
/// written into a `Subbuffer<TerrainEnv>` that the terrain shaders read as a
/// std140 uniform block, so a member at the wrong offset silently shifts every
/// field after it (inserting one member that way breaks the foliage sway).
///
/// **What is checked is the SIZE and every FIELD OFFSET**, not "every member is
/// spelled `[f32; 4]`" — the latter is not observable from `size_of` and
/// `align_of`.
#[test]
fn the_terrain_environment_block_is_eight_vec4s() {
    assert_eq!(
        core::mem::size_of::<TerrainEnv>(),
        8 * 16,
        "TerrainEnv is not eight vec4s. If a member was added, both              `terrain.vert` and `terrain.frag` must declare it too, and the              `.spv` files must be rebuilt"
    );
    // **EVERY FIELD'S OFFSET, because size and alignment cannot see field
    // shape.** Every `[f32; N]` has align 4, so splitting one `[f32; 4]` into
    // two `[f32; 2]` keeps both numbers and breaks std140. Offsets are what
    // std140 cares about and they see the split.
    let offsets = [
        core::mem::offset_of!(TerrainEnv, light_ambient),
        core::mem::offset_of!(TerrainEnv, light_diffuse_plus_ambient),
        core::mem::offset_of!(TerrainEnv, fog_params),
        core::mem::offset_of!(TerrainEnv, fog_colour),
        core::mem::offset_of!(TerrainEnv, lightmap_placement),
        core::mem::offset_of!(TerrainEnv, lightmap_grid),
        core::mem::offset_of!(TerrainEnv, sun_colour),
        core::mem::offset_of!(TerrainEnv, sun_direction),
    ];
    for (index, offset) in offsets.iter().enumerate() {
        let want = index.saturating_mul(16);
        assert_eq!(
            *offset, want,
            "field {index} is at byte {offset}, not {want}. Both shader stages                  declare this block in one order; a field that moved shifts every                  one after it with no compile error",
        );
    }
}

/// `with_mod2x` writes the sun colour's `w` and nothing else.
#[test]
fn the_mod2x_scale_rides_in_the_sun_colours_w() {
    let base = TerrainEnv::UNLIT;
    assert!(
        (base.sun_colour[3] - 1.0).abs() < f32::EPSILON,
        "the default is 1.0, the identity of the multiply and of the > 1.5 \
         predicate -- not 0.0 as `unset`"
    );
    let doubled = base.with_mod2x(true);
    assert!((doubled.sun_colour[3] - 2.0).abs() < f32::EPSILON);
    assert!((base.with_mod2x(false).sun_colour[3] - 1.0).abs() < f32::EPSILON);
    // Nothing else moved: compare the whole struct with w put back.
    let mut restored = doubled;
    restored.sun_colour[3] = base.sun_colour[3];
    assert_eq!(restored, base, "with_mod2x touched a second field");
}

/// The map's sun reaches the block, through both constructors.
///
/// `unfogged` and `new` are separate code paths and each fills these two
/// fields itself, so a value carried by one and dropped by the other is a
/// real defect — and it would be invisible until the step that reads them.
#[test]
fn both_terrain_env_constructors_carry_the_sun() {
    let light = terrain_light([10, 20, 30], 0.75, [40, 50, 60], 0.5, [0.6, 0.0, 0.8]);
    for (name, env) in [
        ("unfogged", TerrainEnv::unfogged(light)),
        (
            "new",
            TerrainEnv::new(light, [0.0, 1.0, 0.0, 0.0], [0.0; 3]),
        ),
    ] {
        assert_eq!(
            bits([env.sun_colour[0], env.sun_colour[1], env.sun_colour[2]]),
            bits(light.sun_colour),
            "{name} dropped the sun colour"
        );
        assert_eq!(
            bits([
                env.sun_direction[0],
                env.sun_direction[1],
                env.sun_direction[2]
            ]),
            bits(light.sun_direction),
            "{name} dropped the sun direction"
        );
        assert!(
            (env.sun_colour[3] - 1.0).abs() < f32::EPSILON,
            "{name} must default mod2x to 1.0"
        );
        assert!(
            env.sun_direction[3].abs() < f32::EPSILON,
            "{name} must write the unused w as 0.0"
        );
    }
}

/// The sum saturates at 1.0 and the ambient does not.
///
/// Both directions matter: clamping the ambient too would silently cap a
/// bright authored ambient, and clamping neither would let terrain go
/// above white where the client does not.
#[test]
fn only_the_summed_constant_saturates() {
    // Ambient alone at 4x white: unclamped, so it must exceed 1.
    let light = terrain_light([0, 0, 0], 0.0, [255, 255, 255], 4.0, [0.0, 0.0, 0.0]);
    assert!(
        light.ambient[0] > 3.9,
        "the ambient constant is not clamped, found {}",
        light.ambient[0]
    );
    assert!(
        (light.diffuse_plus_ambient[0] - 1.0).abs() < f32::EPSILON,
        "the sum saturates at 1.0, found {}",
        light.diffuse_plus_ambient[0]
    );
}

/// With the sun at zero elevation the two constants agree channel for
/// channel — the sun contributes nothing at `dir.z == 0`.
#[test]
fn a_sun_at_zero_elevation_leaves_the_ambient_alone() {
    let light = terrain_light([255, 200, 100], 1.0, [40, 50, 60], 0.5, [1.0, 0.0, 0.0]);
    for channel in 0..3 {
        assert!(
            (light.ambient[channel] - light.diffuse_plus_ambient[channel]).abs() < f32::EPSILON,
            "channel {channel} differs with no sun elevation"
        );
    }
}

/// The arithmetic, spelled out against the client's own association. The
/// colour triple is REVERSED: constant component 0 comes from `Color3b` byte 2.
#[test]
fn the_terrain_constants_reproduce_the_clients_expression() {
    let (si, ai, dz) = (0.75_f32, 0.5_f32, 0.25_f32);
    let light = terrain_light([10, 20, 30], si, [40, 50, 60], ai, [0.0, 0.0, dz]);
    // Component 0 is RED, which is byte 2 of each BGR triple.
    let base = ai * (60.0 / 255.0);
    let lit = (30.0_f32 / 255.0).mul_add(si * dz, base);
    assert!((light.ambient[0] - base).abs() < f32::EPSILON);
    assert!((light.diffuse_plus_ambient[0] - lit).abs() < f32::EPSILON);
    assert!(
        (light.ambient[3] - 1.0).abs() < f32::EPSILON,
        "w is written 1.0 explicitly"
    );
}

/// The client's own pregame ambient, bytes `(112, 98, 98)` (B, G, R) `x
/// 1.0`, as RGB, restated here
/// as the tests' subject. **This is the only place in `eden-render` the
/// number appears**, and it appears in a test rather than in a constant
/// precisely because the value belongs to the scene: production reads it
/// from `eden_assets::pregame`, and a renderer constant would be a second
/// copy to drift.
const CLIENT_AMBIENT: [f32; 3] = [98.0 / 255.0, 98.0 / 255.0, 112.0 / 255.0];

/// The ink threshold the picture tests use, restated here so this test
/// reads the same number they do.
const INK_THRESHOLD: f32 = 32.0;

/// Exact equality for float arrays, as bit patterns.
///
/// `to_bits` is how this repo spells an exact float comparison without
/// tripping `clippy::float_cmp` (`eden_assets::animation::bloat` says so in
/// as many words), and it is the comparison these tests want: "carried
/// verbatim" and "unchanged by x and y" are bit-identity claims, so an
/// epsilon would weaken them rather than express them.
fn bits<const N: usize>(v: [f32; N]) -> [u32; N] {
    v.map(f32::to_bits)
}

/// Fails on a mistyped component in either stored direction — the client's own
/// predicate is `|len − 1.0| < 0.01`, so a single wrong digit fires.
#[test]
fn the_stored_light_directions_are_unit_to_the_clients_own_tolerance() {
    for (name, light) in [("key", KEY), ("fill", FILL)] {
        let len = length(light.direction);
        assert!(
            (len - 1.0).abs() < 1e-2,
            "{name}: |dir| = {len}, outside the client's own predicate"
        );
    }
}

/// The sense constant is load-bearing rather than decorative: the two
/// senses must produce **opposite** vectors.
///
/// Fails on a [`to_light_under`] that ignores its `sense` argument — which is
/// exactly how a convention silently stops being a convention.
///
/// It does not assert which sense is right: under `abs(dot(N, L))` that
/// is unobservable, and asserting it would be inventing an answer the client
/// does not carry.
#[test]
fn the_direction_sense_constant_changes_the_shading_input() {
    let from = to_light_under(DirSense::FromLight, KEY.direction);
    let toward = to_light_under(DirSense::TowardLight, KEY.direction);
    assert!(
        from.iter()
            .zip(toward.iter())
            .any(|(a, b)| (a - b).abs() > 1e-6),
        "the two senses must differ: {from:?} vs {toward:?}"
    );
    for axis in 0..3 {
        assert!(
            (from[axis] + toward[axis]).abs() < 1e-6,
            "axis {axis}: {} and {} are not opposite",
            from[axis],
            toward[axis]
        );
    }
}

/// Fails on: Lowering [`DIAGNOSTIC_AMBIENT`] or darkening a [`PART_COLOURS`]
/// entry until an unlit face stops counting as ink — which would silently turn
/// every ink assertion in the picture tests into a shading assertion.
///
/// Swept over **both** ambients, and over every channel rather than an
/// average: the client's is a colour, so its dimmest channel is the one
/// that has to clear the threshold. The client's is brighter than Eden's
/// in every channel, so this could only ever fail on the diagnostic one —
/// which is the point of keeping the diagnostic in the sweep.
#[test]
fn the_ambient_floor_keeps_the_darkest_pixel_above_the_ink_threshold() {
    for ambient in [DIAGNOSTIC_AMBIENT, CLIENT_AMBIENT] {
        for colour in PART_COLOURS {
            let darkest = darkest_shaded(colour, ambient)
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            assert!(
                darkest * 255.0 > INK_THRESHOLD,
                "under ambient {ambient:?} an unlit {colour:?} renders at \
                 {}/255, at or below the ink threshold {INK_THRESHOLD}",
                darkest * 255.0
            );
        }
    }
}

/// **The shape decision, as an assertion rather than as a paragraph.**
///
/// The client's ambient is not grey: bytes `(112, 98, 98)`, B, G, R, give
/// a blue channel `0.055` above the other two. Any scalar reduction — luminance, mean,
/// maximum — collapses that, and a `LightRig` that carried the ambient as
/// one `f32` could not represent what the client sets.
///
/// Fails the day the ambient is narrowed back to a scalar, or the day it is
/// written into `key_colour.w` again.
#[test]
fn the_ambient_is_a_colour_and_no_scalar_can_carry_it() {
    assert!(
        (CLIENT_AMBIENT[2] - CLIENT_AMBIENT[1]).abs() > 0.05,
        "the client's ambient is not grey: {CLIENT_AMBIENT:?}"
    );
    let rig = rig_uniform_with_ambient(CLIENT_AMBIENT);
    for (axis, (got, want)) in rig
        .ambient_colour
        .iter()
        .zip(CLIENT_AMBIENT.iter())
        .enumerate()
    {
        assert!(
            (got - want).abs() < f32::EPSILON,
            "channel {axis} did not survive the trip through the rig"
        );
    }
    assert!(
        (rig.key_colour[3] - 0.0).abs() < f32::EPSILON,
        "the old scalar home must stay dead, or the two will drift"
    );
}

/// *"Nothing drew"* must be a **hue**, not a darkness: the clear colour's
/// green channel is zero and no achievable shaded colour's is.
///
/// Fails on a clear colour the shader could produce — at which point a blank
/// frame and a dim render become indistinguishable, and the black-frame
/// ambiguity the ambient floor was added to remove comes back by another route.
#[test]
fn the_clear_colour_is_unreachable_by_the_shader() {
    assert!(
        CLEAR_COLOUR[1].abs() < f32::EPSILON,
        "the clear colour must have no green, and it has {}",
        CLEAR_COLOUR[1]
    );
    assert!(
        CLEAR_COLOUR[0].max(CLEAR_COLOUR[2]) * 255.0 < INK_THRESHOLD,
        "the clear colour must not itself count as ink"
    );
    for ambient in [DIAGNOSTIC_AMBIENT, CLIENT_AMBIENT] {
        for colour in PART_COLOURS {
            assert!(
                darkest_shaded(colour, ambient)[1] > 0.0
                    && brightest_shaded(colour, ambient)[1] > 0.0,
                "{colour:?} can render with a zero green channel under \
                 ambient {ambient:?}"
            );
        }
    }
}

/// A scene light, distinguishable from both [`KEY`] and [`FILL`] in every
/// channel so that "did the scene's light actually reach the rig?" is a
/// question the assertions can answer.
fn scene_light(nth: f32) -> DirectionalLight {
    DirectionalLight {
        colour: [0.10 * nth, 0.20 * nth, 0.30 * nth],
        intensity: 0.5 * nth,
        // Unnormalised on purpose: the client's own stored directions are
        // not unit either, and the rig must normalise.
        direction: [3.0 * nth, -4.0 * nth, 0.0],
    }
}

/// Fails the day the scene's lights stop reaching the rig — the exact failure
/// that leaves the whole decode wired up and the picture still lit by the
/// pregame doll's two constants, which looks like success. Also fails if the
/// lights past the second are not the ones dropped: the rule is file order, the
/// client's.
#[test]
fn scene_lights_replace_the_character_rig_rather_than_sitting_beside_it() {
    assert_eq!(RIG_DIRECTIONAL_SLOTS, 2);
    let lights = [scene_light(1.0), scene_light(2.0), scene_light(3.0)];
    let rig = rig_uniform_from_scene(&lights, DIAGNOSTIC_AMBIENT);

    assert!(
        (rig.key_dir_intensity[3] - lights[0].intensity).abs() < f32::EPSILON,
        "slot 0 must carry the scene's first light, not KEY"
    );
    assert!(
        (rig.fill_dir_intensity[3] - lights[1].intensity).abs() < f32::EPSILON,
        "slot 1 must carry the scene's second light, not FILL"
    );
    for axis in 0..3 {
        assert!(
            (rig.key_colour[axis] - KEY.colour[axis]).abs() > 1e-6,
            "channel {axis} still holds the character rig's KEY colour"
        );
        assert!(
            (rig.fill_colour[axis] - FILL.colour[axis]).abs() > 1e-6,
            "channel {axis} still holds the character rig's FILL colour"
        );
    }
}

/// The stored direction is not unit length, so the rig must normalise it —
/// the same obligation [`to_light_under`] carries for the two constants,
/// now over data.
///
/// Fails on a scene light fed to the shader unnormalised, which scales its
/// contribution by `|dir|` and makes brightness depend on how the artist
/// happened to author a vector.
#[test]
fn a_scene_lights_direction_is_normalised_before_it_reaches_the_shader() {
    let rig = rig_uniform_from_scene(&[scene_light(1.0)], DIAGNOSTIC_AMBIENT);
    let len = length([
        rig.key_dir_intensity[0],
        rig.key_dir_intensity[1],
        rig.key_dir_intensity[2],
    ]);
    assert!((len - 1.0).abs() < 1e-6, "|dir| = {len} in the rig");
}

/// Fails if a missing second scene light silently falls back to the character
/// rig's [`FILL`] — a blend of one scene light and one pregame-doll light,
/// which exists nowhere in the client and would be invisible as an error
/// because the frame is still plausibly lit.
#[test]
fn a_single_scene_light_leaves_the_second_slot_dark_rather_than_borrowing_fill() {
    let rig = rig_uniform_from_scene(&[scene_light(1.0)], DIAGNOSTIC_AMBIENT);
    assert!(
        rig.fill_dir_intensity[3].abs() < f32::EPSILON,
        "the unused slot must contribute nothing"
    );
    for (axis, c) in rig.fill_colour.iter().take(3).enumerate() {
        assert!(
            c.abs() < f32::EPSILON,
            "channel {axis} of the unused slot is not dark"
        );
    }
    // And the dark slot must still hold a finite, unit direction, so it
    // can never put a NaN into the shader's dot product.
    let len = length([
        rig.fill_dir_intensity[0],
        rig.fill_dir_intensity[1],
        rig.fill_dir_intensity[2],
    ]);
    assert!((len - 1.0).abs() < 1e-6, "|dir| = {len} in the dark slot");
}

/// Fails if the empty case stops being the character rig — a scene declaring no
/// lights of its own would then render black, which reads as a decode failure
/// rather than as the absence of data it is.
#[test]
fn a_scene_with_no_lights_of_its_own_is_still_the_character_rig() {
    let ambient = CLIENT_AMBIENT;
    let scene = rig_uniform_from_scene(&[], ambient);
    let character = rig_uniform_with_ambient(ambient);
    assert!((scene.key_dir_intensity[3] - character.key_dir_intensity[3]).abs() < f32::EPSILON);
    assert!((scene.fill_dir_intensity[3] - character.fill_dir_intensity[3]).abs() < f32::EPSILON);
    for axis in 0..4 {
        assert!(
            (scene.ambient_colour[axis] - character.ambient_colour[axis]).abs() < f32::EPSILON,
            "the ambient must survive the empty-scene fallback unchanged"
        );
    }
}

/// Fails on an `f32` where a `[f32; 4]` belongs, or a member inserted rather
/// than appended — either makes the Rust struct disagree with the shader's
/// std140 block, which is a wrong picture and not an error.
///
/// **Every append so far, asserted by OFFSET rather than by size.** The
/// four rig vectors keep `0 / 16 / 32 / 48` so `mesh.frag`'s key/fill
/// pairing is untouched; the ambient landed at `64`; the omni count at
/// `80` and its two arrays at `96` and `224`. A size that happens to be
/// right says nothing about where the members sit, which is the failure
/// this test exists to catch — so the size is checked *and* every member
/// is located.
#[test]
fn the_rig_uniform_grows_only_by_pure_append() {
    let rig = rig_uniform();
    // 5 scalars * 16 + 2 arrays * 8 * 16 + the character zone's 5 * 16.
    assert_eq!(size_of_val(&rig), 464);

    assert_eq!(core::mem::offset_of!(LightRig, key_dir_intensity), 0);
    assert_eq!(core::mem::offset_of!(LightRig, key_colour), 16);
    assert_eq!(core::mem::offset_of!(LightRig, fill_dir_intensity), 32);
    assert_eq!(core::mem::offset_of!(LightRig, fill_colour), 48);
    assert_eq!(
        core::mem::offset_of!(LightRig, ambient_colour),
        64,
        "the ambient must be APPENDED, or the pairing above shifts"
    );
    assert_eq!(
        core::mem::offset_of!(LightRig, omni_count),
        80,
        "the omni block must be APPENDED after the ambient"
    );
    assert_eq!(core::mem::offset_of!(LightRig, omni_pos_far), 96);
    assert_eq!(core::mem::offset_of!(LightRig, omni_colour_ref), 224);
    assert_eq!(core::mem::offset_of!(LightRig, zone_key_dir), 352);
    assert_eq!(core::mem::offset_of!(LightRig, zone_key_colour), 368);
    assert_eq!(core::mem::offset_of!(LightRig, zone_fill_dir), 384);
    assert_eq!(core::mem::offset_of!(LightRig, zone_fill_colour), 400);
    assert_eq!(core::mem::offset_of!(LightRig, zone_ambient), 416);
    assert_eq!(core::mem::offset_of!(LightRig, constant_sun), 432);
    assert_eq!(core::mem::offset_of!(LightRig, painted_light), 448);
}

/// Fails on a zone direction passed through un-negated (the zone lights the
/// character's far side under `max`), a colour not premultiplied by its
/// intensity, the wrap flag dropped, a third light taking a slot, or a missing
/// second light borrowing the first's.
#[test]
fn the_character_zone_is_written_to_light_premultiplied_and_flagged() {
    let key = DirectionalLight {
        colour: [0.8, 0.4, 0.2],
        intensity: 0.5,
        direction: [0.0, 0.0, 2.0],
    };
    let fill = DirectionalLight {
        colour: [0.2, 0.2, 0.4],
        intensity: 0.25,
        direction: [3.0, 0.0, 0.0],
    };
    let third = DirectionalLight {
        colour: [1.0; 3],
        intensity: 1.0,
        direction: [0.0, 1.0, 0.0],
    };
    let mut rig = rig_uniform();
    let before = rig;
    rig.set_character_zone(&[key, fill, third], [0.1, 0.2, 0.3], true);
    assert_eq!(rig.zone_key_dir, [0.0, 0.0, -1.0, 0.0]);
    assert_eq!(rig.zone_key_colour, [0.4, 0.2, 0.1, 0.0]);
    assert_eq!(rig.zone_fill_dir, [-1.0, 0.0, 0.0, 0.0]);
    assert_eq!(rig.zone_fill_colour, [0.05, 0.05, 0.1, 0.0]);
    assert_eq!(rig.zone_ambient, [0.1, 0.2, 0.3, 1.0]);
    // The scene's half is untouched.
    assert_eq!(rig.key_dir_intensity, before.key_dir_intensity);
    assert_eq!(rig.ambient_colour, before.ambient_colour);

    rig.set_character_zone(&[key], [0.0; 3], false);
    assert_eq!(rig.zone_fill_dir, [0.0; 4], "a missing light is dark");
    assert_eq!(rig.zone_fill_colour, [0.0; 4]);
    assert!(rig.zone_ambient[3].abs() < f32::EPSILON, "no wrap");
    assert_eq!(rig_uniform().zone_ambient, [0.0; 4], "off by default");
}

/// A scene omni light, distinguishable per index so a slot mix-up is
/// visible.
fn omni(nth: f32) -> OmniLight {
    OmniLight {
        position: [nth, 2.0 * nth, 3.0 * nth],
        colour: [0.1 * nth, 0.2 * nth, 0.3 * nth],
        intensity: 0.5,
        far: Some(100.0 * nth),
    }
}

/// Fails if the omni lights stop reaching the block, or reach it in the wrong
/// slot — the failure that renders a plausible but wrong picture, since a light
/// in the wrong slot still lights something.
#[test]
fn scene_omni_lights_reach_their_slots_in_order() {
    let lights = [omni(1.0), omni(2.0)];
    let rig = rig_uniform_from_scene_with_omni(&[], &lights, DIAGNOSTIC_AMBIENT);

    assert!((rig.omni_count[0] - 2.0).abs() < f32::EPSILON);
    for (slot, light) in lights.iter().enumerate() {
        for axis in 0..3 {
            assert!(
                (rig.omni_pos_far[slot][axis] - light.position[axis]).abs() < f32::EPSILON,
                "slot {slot} axis {axis}: position did not survive"
            );
        }
        assert!(
            (rig.omni_pos_far[slot][3] - light.far.expect("bounded")).abs() < f32::EPSILON,
            "slot {slot}: cutoff did not survive"
        );
        // The radiance is colour * intensity, which is what the engine
        // stores -- not the raw colour.
        assert!(
            (rig.omni_colour_ref[slot][0] - light.colour[0] * light.intensity).abs() < f32::EPSILON,
            "slot {slot}: the shader must receive colour * intensity"
        );
    }
}

/// Fails if a ninth light silently overruns the array — which in a `[[f32; 4];
/// 8]` is a panic in debug and a wrong picture with a corrupted neighbouring
/// member in release. The cap is the client's own loop bound, not a budget.
#[test]
fn a_ninth_omni_light_is_dropped_rather_than_overrunning_the_block() {
    assert_eq!(RIG_OMNI_SLOTS, 8);
    let lights: Vec<OmniLight> = (0..9u8).map(|i| omni(f32::from(i) + 1.0)).collect();
    let rig = rig_uniform_from_scene_with_omni(&[], &lights, DIAGNOSTIC_AMBIENT);
    assert!(
        (rig.omni_count[0] - 8.0).abs() < f32::EPSILON,
        "the count must be clamped to the slots that exist"
    );
    // File order, so the FIRST eight survive.
    assert!((rig.omni_pos_far[0][0] - lights[0].position[0]).abs() < f32::EPSILON);
    assert!((rig.omni_pos_far[7][0] - lights[7].position[0]).abs() < f32::EPSILON);
}

/// The unbounded light must reach the shader as **finite** numbers.
///
/// Fails if `far: None` is ever resolved to `f32::INFINITY`. That looks
/// harmless and is not: the shader computes `reference / max(d, reference)`,
/// and `INF / INF` is a `NaN`, which is a pixel the driver may fill with
/// anything.
#[test]
fn an_unbounded_omni_light_reaches_the_shader_as_finite_numbers() {
    let light = OmniLight {
        far: None,
        ..omni(1.0)
    };
    let (cutoff, reference) = light.cutoff_and_reference();
    assert!(cutoff.is_finite(), "cutoff {cutoff} is not finite");
    assert!(reference.is_finite(), "reference {reference} is not finite");
    // And the attenuation the shader would compute is exactly 1.0 at any
    // distance a scene actually contains.
    for d in [0.5f32, 1.0, 1_000.0, 100_000.0] {
        let atten = reference / d.max(reference);
        assert!(
            (atten - 1.0).abs() < f32::EPSILON,
            "at d = {d} an unbounded light attenuated to {atten}"
        );
    }
}

/// The reference distance is `far / 32`, and the attenuation curve it
/// defines is the one the shader implements.
///
/// Fails if [`OMNI_ATTENUATION_REFERENCE_DIVISOR`] is changed without the
/// shader changing with it — the two have to agree or every omni light is the
/// wrong brightness at every distance.
#[test]
fn the_attenuation_reference_is_a_thirty_second_of_the_cutoff() {
    let light = OmniLight {
        far: Some(320.0),
        ..omni(1.0)
    };
    let (cutoff, reference) = light.cutoff_and_reference();
    assert!((cutoff - 320.0).abs() < f32::EPSILON);
    assert!(
        (reference - 10.0).abs() < f32::EPSILON,
        "320 / {OMNI_ATTENUATION_REFERENCE_DIVISOR} should be 10, got {reference}"
    );
    // Inside the reference: capped at 1.0 (Eden's near clamp).
    assert!((reference / 5.0f32.max(reference) - 1.0).abs() < f32::EPSILON);
    // Outside: the client's 1/d curve, scaled by the reference.
    assert!((reference / 20.0f32.max(reference) - 0.5).abs() < f32::EPSILON);
}

/// Fails if a constructor that has no omni lights starts leaving the appended
/// block uninitialised or non-zero — a stale count would make the shader read
/// slots that were never written.
#[test]
fn a_rig_with_no_omni_lights_declares_none() {
    for rig in [
        rig_uniform(),
        rig_uniform_with_ambient(CLIENT_AMBIENT),
        rig_uniform_from_scene(&[], CLIENT_AMBIENT),
        rig_uniform_from_scene_with_omni(&[], &[], CLIENT_AMBIENT),
    ] {
        assert!(
            rig.omni_count[0].abs() < f32::EPSILON,
            "an omni-free rig must declare zero omni lights"
        );
    }
}

/// Every float of a rig, in declaration order, as raw bits — so
/// *"unchanged"* below is an integer comparison and not a tolerance that
/// could absorb a small wrong scale.
fn rig_bits(rig: &LightRig) -> Vec<u32> {
    let mut out = Vec::new();
    for vector in [
        rig.key_dir_intensity,
        rig.key_colour,
        rig.fill_dir_intensity,
        rig.fill_colour,
        rig.ambient_colour,
        rig.omni_count,
    ] {
        out.extend(vector.iter().map(|value| value.to_bits()));
    }
    for vector in rig.omni_pos_far.iter().chain(rig.omni_colour_ref.iter()) {
        out.extend(vector.iter().map(|value| value.to_bits()));
    }
    out
}

/// Fails on a base that never reaches the rig — which lights the character at
/// **double** the client's intensity: a bright, plausible picture rather than a
/// visible error. A base applied to the *colour* as well as the intensity,
/// which squares it. A base applied to the ambient, which is the other half of
/// `character_rig_base`'s doc and belongs to a quantity this block does not
/// hold — see [`rig_uniform_from_scene_with_omni_at_base`].
#[test]
fn the_character_rig_base_scales_both_intensities_and_nothing_else() {
    let full = rig_uniform_from_scene_with_omni_at_base(&[], &[], CLIENT_AMBIENT, 1.0);
    let half = rig_uniform_from_scene_with_omni_at_base(&[], &[], CLIENT_AMBIENT, 0.5);

    assert!(
        (half.key_dir_intensity[3] - KEY.intensity * 0.5).abs() < f32::EPSILON,
        "the key must carry `base * row.intensity`, and carries {}",
        half.key_dir_intensity[3]
    );
    assert!(
        (half.fill_dir_intensity[3] - FILL.intensity * 0.5).abs() < f32::EPSILON,
        "the fill must carry `base * row.intensity`, and carries {}",
        half.fill_dir_intensity[3]
    );

    // Everything else is bit-identical: the client multiplies the create
    // colour by `base * scale`, and the intensity is where that product
    // lives. A base that also touched the colours would apply twice.
    for axis in 0..4 {
        assert_eq!(
            half.key_colour[axis].to_bits(),
            full.key_colour[axis].to_bits(),
            "the key colour moved on axis {axis}"
        );
        assert_eq!(
            half.fill_colour[axis].to_bits(),
            full.fill_colour[axis].to_bits(),
            "the fill colour moved on axis {axis}"
        );
        assert_eq!(
            half.ambient_colour[axis].to_bits(),
            full.ambient_colour[axis].to_bits(),
            "the CHAPTER's ambient moved on axis {axis}; the base belongs \
             to the rig's own `rgbB`, which this block does not hold"
        );
    }
    for axis in 0..3 {
        assert_eq!(
            half.key_dir_intensity[axis].to_bits(),
            full.key_dir_intensity[axis].to_bits(),
            "the key DIRECTION moved on axis {axis}: it is a unit vector \
             and the scale is not its business"
        );
    }
}

/// Fails if the base leaks onto a scene's own directional lights. Those come
/// from the **global** zone, which the character rig never touches, so halving
/// them would dim a light the client leaves alone — and the error would be
/// invisible, because a dimmer scene is still a scene.
#[test]
fn the_base_leaves_a_scenes_own_directional_lights_alone() {
    let lights = [scene_light(1.0), scene_light(2.0)];
    let plain = rig_uniform_from_scene_with_omni(&lights, &[], CLIENT_AMBIENT);
    let scaled = rig_uniform_from_scene_with_omni_at_base(&lights, &[], CLIENT_AMBIENT, 0.5);
    assert_eq!(
        rig_bits(&scaled),
        rig_bits(&plain),
        "the character rig's base scaled a light the character rig does \
         not own"
    );
}

/// A part loaded at any hour fills its light constant with the same sun, and
/// without one named, with the key as it is.
///
/// Fails when the key is always returned.
#[test]
fn light_constants_hold_the_named_sun() {
    let sun = DirectionalLight {
        colour: [0.8, 0.6, 0.4],
        intensity: 0.5,
        direction: [0.0, 0.0, 1.0],
    };
    let rig = rig_uniform_from_scene(&[sun], [0.1; 3]);
    assert_eq!(rig.sun_constant(), [0.4, 0.3, 0.2, 0.0]);
    let named = rig.with_constant_sun([0.9, 0.8, 0.7]);
    assert_eq!(named.sun_constant(), [0.9, 0.8, 0.7, 0.0]);
    assert_eq!(named.key_colour, rig.key_colour);
}

/// The horizon comes back out of the fog colour's `w` to the byte, black and
/// white too; without one the fog has its own colour.
#[test]
fn the_horizon_travels_in_the_fog_colours_w() {
    for bytes in [
        [0_u8, 0, 0],
        [255, 255, 255],
        [1, 254, 128],
        [255, 0, 1],
        [0, 1, 255],
    ] {
        let colour = bytes.map(|b| f32::from(b) / 255.0);
        let word = super::horizon_word(colour);
        assert!(word >= 1.0, "{bytes:?} reads as no horizon");
        assert_eq!(super::far_haze([0.3, 0.2, 0.1, word]), colour, "{bytes:?}");
    }
    assert_eq!(super::far_haze([0.3, 0.2, 0.1, 0.0]), [0.3, 0.2, 0.1]);
}
