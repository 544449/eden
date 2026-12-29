// The float comparisons are exact on purpose: every value asserted is a
// literal this module also produced, or an exactly-representable quotient
// of one, so an epsilon would hide a transcription error rather than
// tolerate a rounding difference.
#![allow(clippy::float_cmp)]

use eden_assets::map::sky::{
    EffectRecord, GlobalRecord, HazeRecord, LightRecord, Selectors, SkyRecord,
};

use super::light_zone_tests::chunk;
use super::{
    MAX_DETAIL_HAZE_MULTIPLIER, MapSky, SHELL_RADIUS, SUN_SIZE_SCALE, SkyTexture, global_post,
    global_sky, post_grey,
};

/// **A `DXTL` sky layer reaches the atmosphere and shell programs as the
/// D3D9 device holds it — `(r, g, b, L)` unmultiplied — and every other
/// consumer keeps the fold** (`sky_format`; map 388989's `DXTL`
/// cloud `167538` drew opaque and darkened). Fixture: one 4x4 block, its
/// `L` half constant 128, its colour constant magenta (RGB565 `0xF81F`),
/// so the fold and the raw texel differ in every channel but green.
/// Fails when `sky_format` returns the format unchanged (the cloud folded,
/// alpha 255) or maps the `Other` layers too.
#[test]
fn a_dxtl_sky_layer_keeps_its_l_in_alpha_for_the_sky_programs() {
    use eden_assets::texture::{TextureFormat, expand_into};

    let mut block = [0_u8; 16];
    block[..2].copy_from_slice(&[128, 128]);
    block[8..12].copy_from_slice(&[0x1F, 0xF8, 0x1F, 0xF8]);
    let texel = |layer: super::Layer| {
        let mut rgba = [0_u8; 64];
        expand_into(
            super::sky_format(TextureFormat::Dxtl, layer),
            4,
            4,
            &block,
            &mut rgba,
        )
        .expect("one block expands");
        [rgba[0], rgba[1], rgba[2], rgba[3]]
    };
    assert_eq!(
        texel(super::Layer::Shell),
        [255, 0, 255, 128],
        "raw colour, L in alpha"
    );
    assert_eq!(
        texel(super::Layer::Other),
        [128, 0, 128, 255],
        "the CPU blitter's fold"
    );
    assert_eq!(
        super::sky_format(TextureFormat::Dxt5, super::Layer::Shell),
        TextureFormat::Dxt5,
        "only DXTL changes",
    );
}

/// **The grey is the client's floored byte**: bloom 0.4258 gives grey 155
/// (x1.2157), 0.3359 gives 149 (x1.1686), and map 449's 0.5547 gives 163. Fails
/// on rounding instead of flooring (bloom 200/256, 177.80, and the Chapter 1
/// case, 138.74, carry that), the 0.125 scale on the map path, no clamp, or a
/// quad drawn at bloom 0.
#[test]
fn the_post_grey_is_the_clients_floored_byte() {
    assert_eq!(post_grey(109.0 / 256.0, false), Some(155));
    assert_eq!(post_grey(86.0 / 256.0, false), Some(149));
    assert_eq!(post_grey(142.0 / 256.0, false), Some(163));
    assert_eq!(post_grey(200.0 / 256.0, false), Some(177));
    assert_eq!(post_grey(0.337, true), Some(138));
    assert_eq!(post_grey(4.0, false), Some(255), "clamped");
    assert_eq!(post_grey(0.0, false), None, "no quad at bloom 0");
    assert_eq!(post_grey(f32::NAN, false), None);
    let env = environment(Vec::new(), Vec::new(), 0, 0);
    let post = global_post(&env).expect("the defaults select effect 0");
    assert_eq!(post.grey, Some(155));
}

/// A sun straight up the elevation axis — angle byte 64, a quarter turn.
/// Distinguishable from the `[0.0; 3]` a dropped argument would leave.
const SUN_UP: [f32; 3] = [0.0, 0.0, 1.0];

fn sky_record() -> SkyRecord {
    SkyRecord {
        cloud_shell_scale: 0.5,
        haze_bias: 0.25,
        haze_height: 0.5,
        ramp_texture: None,
        cloud_texture_0: None,
        cloud_texture_1: None,
        cloud_scroll_0: 0.125,
        cloud_scroll_1: -0.0625,
        sun_size: 0.0,
        sun_texture: None,
    }
}

fn haze_record() -> HazeRecord {
    HazeRecord {
        // ON DISK, so B, G, R: blue 51, green 102, RED 204.
        color_bgr: [51, 102, 204],
        start: 1000.0,
        end: 20000.0,
        // Armed (height_0 > height_1), so the height operands are live
        // and a `MapSky` that dropped `zw` shows.
        height_0: 0.0,
        height_1: -530.0,
    }
}

fn environment(
    skies: Vec<SkyRecord>,
    hazes: Vec<HazeRecord>,
    sky: u16,
    haze: u16,
) -> eden_assets::map::sky::EnvironmentChunk {
    eden_assets::map::sky::EnvironmentChunk {
        skies,
        hazes,
        effects: vec![EffectRecord {
            bloom: 109.0 / 256.0,
            tint_b: 255.0 / 256.0,
            tint_a: 0.0,
            tint_colour_bgr: [61, 206, 255],
        }],
        defaults: GlobalRecord {
            selectors: Selectors {
                sky,
                haze,
                ..Selectors::default()
            },
            sun_angle_raw: 0,
        },
        ..chunk(Vec::new())
    }
}

#[test]
fn the_shell_bytes_match_the_descriptor_they_travel_with() {
    // The seam's whole contract: `SkyPass::upload` validates the bytes
    // against this descriptor and refuses a mismatch, so if these three
    // ever disagree the sky stops drawing rather than draws wrongly.
    let sky = MapSky::new(sky_record(), haze_record(), SUN_UP, SHELL_RADIUS);
    assert_eq!(sky.desc.vertex_count, 264);
    assert_eq!(sky.desc.index_count, 1380);
    assert_eq!(sky.desc.index_width, 2);
    assert_eq!(
        sky.vertices.len(),
        sky.desc.vertex_count as usize * usize::from(sky.desc.stride.get())
    );
    assert_eq!(sky.indices.len(), sky.desc.index_count as usize * 2);
    // The renderer reads the diffuse at a fixed offset the descriptor has
    // no field for, so the two must agree by construction.
    assert_eq!(
        eden_assets::map::sky_shell::DIFFUSE_OFFSET,
        0x0c,
        "eden_render::sky::SHELL_DIFFUSE_OFFSET is the same number"
    );
}

#[test]
fn the_haze_colour_is_the_authored_bytes_over_255() {
    let sky = MapSky::new(sky_record(), haze_record(), SUN_UP, SHELL_RADIUS);
    // REVERSED: byte 2 (204) is red and byte 0 (51) is blue. The fixture's
    // three bytes are all different so the reversal cannot cancel.
    assert_eq!(sky.haze_color, [204.0 / 255.0, 102.0 / 255.0, 51.0 / 255.0]);
    // The two scroll rates are different numbers in the fixture on
    // purpose: layer 1's rate is the one the atmosphere shell uses, and
    // taking layer 2's would be invisible in any picture that has no
    // cloud texture to move.
    assert_eq!(sky.cloud_scroll_rate, 0.125);
    assert_eq!(sky.radius, SHELL_RADIUS);
}

/// **THE FOG OPERANDS ARE THE HAZE RECORD'S OWN, AND FOG IS ON.**
///
/// Fails when `MapSky::new` writes a constant pair, or takes the pair from
/// `haze_scale`, the other pair in the same record. The fixture's start (1000)
/// is not zero and its end (20000) is not a round multiple that would make a
/// swapped pair coincide: the operands are `-1/(e - 1000)` and `e/(e - 1000)`
/// with `e = 20000 * 1.55`. Also fails when the maximum-detail multiplier is
/// dropped (the client passes `1.55 * end` to the graphics device's haze
/// setting): the operands would be `-1/19000` and `20000/19000`. The expected
/// value is `HazeRecord::fog_params`' own formula over the fixture's literals,
/// written out with the multiplier, and `MapSky` is documented as carrying it.
#[test]
fn the_fog_params_are_the_haze_records_own_operands() {
    let sky = MapSky::new(sky_record(), haze_record(), SUN_UP, SHELL_RADIUS);
    let end = 20_000.0 * MAX_DETAIL_HAZE_MULTIPLIER;
    assert!((end - 31_000.0).abs() < 0.01, "end {end}");
    assert_eq!(
        sky.fog_params,
        [
            -1.0 / (end - 1000.0),
            end / (end - 1000.0),
            1.0 / 530.0,
            1.0
        ]
    );
    assert_ne!(sky.fog_params, haze_record().fog_params(), "multiplied");
    assert_ne!(
        sky.fog_params,
        [0.0, 1.0, 0.0, 0.0],
        "fog is on for this record"
    );
}

#[test]
fn a_zero_haze_height_is_the_clear_sky_switch_and_not_an_infinity() {
    let mut record = sky_record();
    record.haze_height = 0.0;
    let sky = MapSky::new(record, haze_record(), SUN_UP, SHELL_RADIUS);
    assert_eq!(sky.haze_scale[0], 1e8, "the client's own substitution");
    assert!(sky.haze_scale[0].is_finite(), "1 / (0 * 0) would be +inf");
    // And the ordinary case, so the assertion above is not merely about a
    // special case that always fires: hazeHeight 0.5 gives 1 / 0.25 = 4.
    let ordinary = MapSky::new(sky_record(), haze_record(), SUN_UP, SHELL_RADIUS);
    assert_eq!(ordinary.haze_scale, [4.0, -0.25]);
}

#[test]
fn the_global_sky_is_the_record_the_defaults_select_including_index_zero() {
    let a = sky_record();
    let mut b = sky_record();
    b.haze_height = 0.25;
    let env = environment(vec![a, b], vec![haze_record()], 1, 0);
    let (chosen, _) = global_sky(&env).expect("a global sky");
    assert_eq!(chosen.haze_height, 0.25, "selector 1 selects skies[1]");

    // Selector 0 is a real record for the DEFAULTS, unlike for a zone.
    let env = environment(vec![a, b], vec![haze_record()], 0, 0);
    let (chosen, _) = global_sky(&env).expect("skies[0] is the map's global sky");
    assert_eq!(chosen.haze_height, 0.5);
}

/// The terrain light is the record the **defaults selector** names, paired
/// with the map's **own** sun angle — not `lights[0]` and not a constant
/// direction.
///
/// Fails on indexing the light array with anything but
/// `defaults.selectors.light`, which is the shape that renders every map under
/// its neighbour's sun and looks entirely plausible; and hardcoding or dropping
/// the angle, which is the shape that renders every map under one sun. Both
/// fixtures below differ from the wrong answer in the value, not merely in the
/// shape.
///
/// The sun's size is the authored byte times [`SUN_SIZE_SCALE`], and the no-sun
/// switch is the client's two-part gate.
///
/// Fails on dropping the `* 25000.0` — which yields a sprite roughly 25,000
/// times too small, i.e. an invisible one, which looks exactly like *"the
/// sprite pass does not work"*; and a `draws_sun` that tests only one of the
/// two switches, which draws a zero-area quad or a textureless one on the maps
/// that author neither.
///
/// The `SkyTexture` is a 1×1 stand-in for *"a name that resolved"*, which is
/// the only property `draws_sun` reads.
#[test]
fn the_sun_is_sized_by_the_clients_scale_and_gated_by_both_switches() {
    let mut record = sky_record();
    // 128/256 = 0.5 exactly, so `0.5 * 25000` is exact in f32 and an
    // epsilon would only hide a wrong constant.
    record.sun_size = 0.5;
    let mut sky = MapSky::new(record, haze_record(), SUN_UP, SHELL_RADIUS);
    assert_eq!(sky.sun_half_extent, 0.5 * SUN_SIZE_SCALE);
    assert_eq!(sky.sun_half_extent, 12_500.0, "the scale is 25000, not 1");
    assert_eq!(sky.sun_direction, SUN_UP, "the angle is not the record's");

    // Both switches, each on its own: a size with no texture and a texture
    // with no size must each refuse.
    assert!(!sky.draws_sun(), "no texture resolved, so no sprite");
    sky.sun = Some(SkyTexture {
        width: 1,
        height: 1,
        rgba: vec![255, 255, 255, 255],
    });
    assert!(sky.draws_sun(), "a size and a texture is a sun");
    sky.sun_half_extent = 0.0;
    assert!(
        !sky.draws_sun(),
        "a zero size is the authored no-sun switch"
    );

    // And the sprite sits at MINUS the direction, at the shell radius --
    // the one relationship a renderer must not invert. Asserted here as
    // arithmetic rather than trusted to `sky.rs`, because a sun on the
    // wrong side of the sky is a picture nobody reads as a sign error.
    let centre = [
        -sky.sun_direction[0] * sky.radius,
        -sky.sun_direction[1] * sky.radius,
        -sky.sun_direction[2] * sky.radius,
    ];
    assert_eq!(centre, [0.0, 0.0, -SHELL_RADIUS]);
}

#[test]
fn the_map_light_reaching_the_shader_is_the_map_s_own() {
    // Selector 1, so a decode that took `lights[0]` gets the neutral slot
    // and fails on every channel rather than on a rounding difference.
    let neutral = LightRecord {
        ambient_bgr: [0, 0, 0],
        ambient_intensity: 0.0,
        color_bgr: [0, 0, 0],
        intensity: 0.0,
    };
    let authored = LightRecord {
        // BGR ON DISK: blue 10, green 20, red 30.
        ambient_bgr: [10, 20, 30],
        ambient_intensity: 64.0 / 256.0,
        color_bgr: [40, 50, 60],
        intensity: 192.0 / 256.0,
    };
    // Byte 64 is a quarter turn, so the sun is straight up the elevation
    // axis: `(cos, 0, sin) = (0, 0, 1)`. Chosen because it is the one
    // angle at which `dir.z` is 1 and a dropped angle -- byte 0, giving
    // `dir.z == 0` -- makes the sun contribute NOTHING, which is a
    // difference no rounding can produce.
    let mut env = environment(vec![sky_record()], vec![haze_record()], 0, 0);
    env.lights = vec![neutral, authored];
    env.defaults.selectors.light = 1;
    env.defaults.sun_angle_raw = 64;

    let light = super::global_terrain_light(&env).expect("a global terrain light");
    assert_eq!(light.sun_bgr, [40, 50, 60], "the selector chose lights[1]");
    assert_eq!(light.ambient_bgr, [10, 20, 30]);
    assert_eq!(light.sun_intensity, 192.0 / 256.0);
    assert_eq!(light.ambient_intensity, 64.0 / 256.0);
    // `(cos(pi/2), 0, sin(pi/2))`, to the tolerance a quarter turn's
    // cosine has in f32 -- it is not exactly zero.
    assert!(light.sun_direction[0].abs() < 1e-6);
    assert_eq!(light.sun_direction[1], 0.0);
    assert!((light.sun_direction[2] - 1.0).abs() < 1e-6);

    // And the angle really is read per map: the same records at byte 0
    // put the sun on the horizon, where `dir.z == 0` and the client's
    // `sun_intensity * dir.z` scalar is zero.
    env.defaults.sun_angle_raw = 0;
    let flat = super::global_terrain_light(&env).expect("a global terrain light");
    assert_eq!(flat.sun_direction[2], 0.0, "byte 0 is +X exactly");
    assert_eq!(
        flat.sun_bgr, light.sun_bgr,
        "only the direction moved; the record did not"
    );
}

#[test]
fn a_map_with_no_sky_record_has_no_sky() {
    let env = environment(Vec::new(), vec![haze_record()], 0, 0);
    assert!(global_sky(&env).is_none());
    // And with no haze either: the sky's horizon has nothing to fade into,
    // so there is no sky to draw rather than a black-rimmed one.
    let env = environment(vec![sky_record()], Vec::new(), 0, 0);
    assert!(global_sky(&env).is_none());
}

fn cloud_sheet(record: u16, altitude: f32, cut_band: f32) -> super::MapCloudSheet {
    super::MapCloudSheet {
        record,
        altitude,
        max_opacity: 1.0,
        cut_band,
        uv_scale: 1.0,
        scroll_rate: 0.0,
        texture: SkyTexture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        },
        cut: None,
        cut_rect: [0.0; 4],
    }
}

/// A cut is keyed by altitude: a band-0 cloud at a registered altitude takes
/// the cut (the three-stage form), built from the registering cloud; a cloud
/// at an unregistered altitude, or a sixth distinct one, has none.
#[test]
fn every_cloud_at_a_registered_altitude_takes_that_cut() {
    let mut sky = MapSky::new(sky_record(), haze_record(), SUN_UP, SHELL_RADIUS);
    // Records 1..=6 register altitudes 1000..=6000; 7 shares 1000 with band 0;
    // 8 sits at 9000 and never registered.
    sky.sheets = (1..=6_u16)
        .map(|r| cloud_sheet(r, f32::from(r) * 1000.0, 0.25))
        .chain([cloud_sheet(7, 1000.0, 0.0), cloud_sheet(8, 9000.0, 0.5)])
        .collect();
    sky.cloud_zones = super::CloudZones::with_cut_sources((1..=7).collect());
    // The built cut records the band it was built with in its one texel.
    sky.assign_cuts(&|altitude, band| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=255"
        )]
        let b = (band * 100.0) as u8;
        Some((
            SkyTexture {
                width: 1,
                height: 1,
                rgba: vec![b, 0, 0, 0],
            },
            [altitude, 0.0, 1.0, 1.0],
        ))
    });
    let cut = |record: u16| {
        let (_, sheet) = sky.sheet(record).expect("sheet");
        sheet.cut.as_ref().map(|c| (c.rgba[0], sheet.cut_rect[0]))
    };
    assert_eq!(cut(1), Some((25, 1000.0)));
    assert_eq!(
        cut(7),
        Some((25, 1000.0)),
        "band 0, same altitude: record 1's cut"
    );
    assert_eq!(cut(5), Some((25, 5000.0)));
    assert_eq!(cut(6), None, "the sixth distinct altitude");
    assert_eq!(cut(8), None, "never registered");
}
