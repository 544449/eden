//! The numbers marked "the source's" were printed by the source's own code
//! for the same input.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "places and colours, number by number"
)]
#![allow(
    clippy::float_cmp,
    reason = "a light that is all there, gone or unmoved is so to the bit"
)]

use std::num::NonZeroU16;

use super::*;
use crate::part_stages::{PartArg, PartArgRef, PartChannel, PartStage, PartTexCoord, StageAddress};
use crate::scene::geometry::TextureBlocks;

const ADDS: DrawKind = DrawKind {
    blend: Some((BlendFactor::SrcAlpha, BlendFactor::One)),
    depth_write: false,
    alpha_test: false,
    bones: false,
};
const COVERS: DrawKind = DrawKind {
    blend: Some((BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha)),
    ..ADDS
};
const EYE: [f32; 3] = [0.0, 0.0, -300.0];

/// An 8 x 8 texture: `colour` in eight steps from black, clearer where it is
/// brighter.
fn ramp(colour: [u16; 3]) -> Emission {
    let mut texels = Vec::new();
    for at in 0..64_u16 {
        let step = (at % 8 * 5 + at / 8 * 3) % 8;
        texels.extend(colour.map(|v| u8::try_from(v * step / 7).unwrap()));
        texels.push(u8::try_from(255 - 20 * step).unwrap());
    }
    Emission::measure(Texels::Rgba(&texels), [8, 8]).expect("a texture")
}

fn fire() -> Emission {
    ramp([255, 140, 40])
}

fn blue() -> Emission {
    ramp([60, 120, 250])
}

fn violet() -> Emission {
    ramp([200, 40, 220])
}

fn day() -> DayState {
    DayState {
        cycle: true,
        map_id: 638,
        night: 0.6,
        dawn: 0.1,
        dusk: 0.05,
        cloud_cover: 0.45,
        ..DayState::default()
    }
}

fn view() -> Option<View> {
    View::new(EYE, [900.0, 100.0, -100.0], 1.0, 1.6)
}

fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn particles(position: [f32; 3], size: f32, carried: Option<u64>) -> FlameSource {
    FlameSource {
        position,
        size,
        to_middle: 0.0,
        particles: true,
        carried,
        burner: None,
        share: 1.0,
        borne: false,
    }
}

fn draw(kind: DrawKind, texture: &Emission) -> FlameDraw {
    FlameDraw {
        kind,
        triangles: 8,
        sample: texture.sample(kind.uses_alpha()),
        factor_alpha: 0x80,
    }
}

fn close(got: &[f32], want: &[f32]) -> bool {
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .all(|(g, w)| (g - w).abs() <= 2e-5 * w.abs().max(1.0))
}

/// The four kinds of texel, from the same made-up bytes.
///
/// Fails with a DXT3 block's alpha over 256 instead of 240.
#[test]
fn a_texture_is_measured_as_the_source_does() {
    let noise = |len: usize| {
        let mut state = 7_u32;
        let mut next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            state.to_le_bytes()[2]
        };
        (0..len).map(|_| next()).collect::<Vec<u8>>()
    };
    let numbers = |s: TextureSample| {
        let ([a, b, c], [d, e, f]) = (s.mean, s.bright);
        [a, b, c, d, e, f, s.bright_weight, s.lit_strength]
    };
    let plain = [
        0.466_230, 0.496_156, 0.500_252, 0.484_490, 0.520_442, 0.527_800, 41.769_07, 0.685_739,
    ];
    let (bc1, bc2, bc3) = (noise(64 * 32 / 2), noise(32 * 32), noise(16 * 64));
    // The source's bytes, blue first.
    let mut rgba = noise(16 * 8 * 4);
    for texel in rgba.as_chunks_mut::<4>().0 {
        texel.swap(0, 2);
    }
    for (texels, size, by_alpha, opaque) in [
        (
            Texels::Blocks(TextureBlocks::Bc1, &bc1),
            [64, 32],
            plain,
            plain,
        ),
        (
            Texels::Blocks(TextureBlocks::Bc2, &bc2),
            [32, 32],
            [
                0.237_746, 0.252_489, 0.251_145, 0.487_564, 0.522_834, 0.523_027, 21.185_38,
                0.357_661,
            ],
            plain,
        ),
        (
            Texels::Blocks(TextureBlocks::Bc3, &bc3),
            [16, 64],
            [
                0.290_263, 0.273_170, 0.245_951, 0.564_871, 0.530_749, 0.484_042, 22.868_65,
                0.432_882,
            ],
            [
                0.523_689, 0.482_391, 0.470_262, 0.544_559, 0.500_020, 0.499_258, 41.901_69,
                0.685_706,
            ],
        ),
        (
            Texels::Rgba(&rgba),
            [16, 8],
            [
                0.263_050, 0.272_392, 0.283_703, 0.554_298, 0.556_494, 0.595_989, 25.342_93,
                0.557_473,
            ],
            [
                0.497_304, 0.512_806, 0.540_931, 0.538_564, 0.537_763, 0.583_002, 48.462_75,
                0.811_239,
            ],
        ),
    ] {
        let emission = Emission::measure(texels, size).expect("a texture");
        for (uses_alpha, want) in [(true, by_alpha), (false, opaque)] {
            let got = numbers(emission.sample(uses_alpha));
            assert!(
                close(&got, &want),
                "{size:?} {uses_alpha}: {got:?} {want:?}"
            );
        }
    }
    let got = numbers(violet().sample(true));
    assert!(close(&got[6..], &[16.711_73, 0.330_782]), "{got:?}");
}

/// Fails when any size is taken.
#[test]
fn a_texture_cut_short_or_of_an_odd_size_is_no_light() {
    let bytes = [255_u8; 8 * 8 * 4];
    let measure = |len: usize, size| Emission::measure(Texels::Rgba(&bytes[..len]), size);
    assert!(measure(256, [8, 8]).is_some());
    assert_eq!(measure(200, [8, 8]), None);
    assert_eq!(measure(256, [2, 8]), None);
    assert_eq!(measure(256, [8, 2048]), None);
    for kind in [TextureBlocks::Bc1, TextureBlocks::Bc2, TextureBlocks::Bc3] {
        let blocks = |len: usize| Emission::measure(Texels::Blocks(kind, &bytes[..len]), [32, 32]);
        assert_eq!(blocks(64), None, "{kind:?}");
        assert_eq!(blocks(0), None, "{kind:?}");
    }
}

/// A frame of the scene that was put through the source: flames that move,
/// spread, stand far off or behind the eye, one that is carried, a sparkle,
/// smoke, three effects and two glowing parts.
fn show(lights: &mut Lights, frame: u8, settings: &LightSettings) {
    let t = f32::from(frame);
    lights.begin(
        settings,
        &day(),
        view(),
        at(100_000 + 100 * u64::from(frame)),
    );
    let (fire, blue, violet) = (fire(), blue(), violet());
    let mesh = |position, size, to_middle| FlameSource {
        to_middle,
        particles: false,
        ..particles(position, size, None)
    };
    let carried = |x, size, key: u64| particles([x + t, 0.0, -90.0], size, Some((7 << 32) | key));
    for (texture, source) in [
        (
            &fire,
            particles([500.0 + 3.0 * t, 40.0, -50.0], 90.0 + 2.0 * t, None),
        ),
        (&blue, particles([800.0, -200.0, -80.0], 70.0, None)),
        (&blue, mesh([600.0, 700.0, -80.0], 70.0, 0.0)),
        (&fire, mesh([2150.0, 100.0, -60.0], 100.0, 0.0)),
        (&fire, particles([-300.0, 100.0, -60.0], 40.0, None)),
        (&fire, carried(100.0, 30.0 + t, 3)),
        (&blue, carried(120.0, 30.0, 4)),
    ] {
        lights.see_flame(&draw(ADDS, texture), &source);
    }
    let sparkle = mesh([900.0, 300.0, -60.0], 50.0, 25.0);
    lights.see_flame(&draw(COVERS, &violet), &sparkle);
    let smoke = particles([700.0, 100.0, -60.0], 50.0, None);
    lights.see_flame(&draw(COVERS, &ramp([200, 190, 180])), &smoke);

    let twice = FactorUse::of(&stage(5)).expect("a stage");
    let once = FactorUse::of(&stage(4)).expect("a stage");
    for (effect, texture, factor, colour, centre, radius) in [
        (
            11,
            &blue,
            twice,
            [0xFF, 0x80, 0x40, 0xC0],
            [400.0, 150.0, -100.0],
            60.0,
        ),
        (
            11,
            &violet,
            once,
            [0x80, 0xFF, 0xFF, 0xFF],
            [440.0, 170.0, -60.0],
            45.0,
        ),
        (12, &blue, once, [4; 4], [200.0, 150.0, -100.0], 60.0),
        (13, &violet, once, [255; 4], [1000.0, 300.0, -60.0], 90.0),
    ] {
        lights.see_effect(EffectPart {
            effect,
            // Effect 11 has one of each radius.
            part: usize::from(radius < 50.0),
            sample: texture.sample(ADDS.uses_alpha()),
            tint: factor.tint(ADDS, colour),
            centre,
            radius,
            fill: 1.0,
        });
    }
    let bright = violet.sample(true);
    lights.see_glow(&Glow {
        position: [1030.0, 310.0, -60.0],
        size: 80.0,
        sample: TextureSample {
            lit_strength: 2.0 * bright.lit_strength,
            ..bright
        },
        ..lamp(0, 1030.0, 0.0)
    });
    lights.see_glow(&Glow {
        position: [250.0, -100.0, -70.0],
        size: 12.0,
        sample: fire.sample(false),
        fixed: false,
        ..lamp(0, 250.0, 0.0)
    });
}

/// A stage of colour operation `op` on the texture and the part's colour.
fn stage(op: u32) -> PartStage {
    let arg = |source| PartArgRef {
        source,
        complement: false,
    };
    let channel = PartChannel {
        d3d_op: op,
        arg1: arg(PartArg::Texture),
        arg2: arg(PartArg::TFactor),
    };
    PartStage {
        colour: channel,
        alpha: channel,
        slot: Some(0),
        tex_coord: PartTexCoord::Uv(0),
        plate: false,
        blit: None,
        transform: None,
        matrix: false,
        address: StageAddress::WRAP,
    }
}

/// The source's lights for [`show`]'s frame 14: place, radius, colour, gain,
/// wrap, fixed. The first three of the best are the same with a limit of 3.
/// OURS: the two effects, the third and the eighth, have .35 of the source's
/// gain, and the eighth is not one with the glow beside it.
#[rustfmt::skip]
const LIGHTS: [[f32; 10]; 10] = [
    [250.0, -100.0, -70.0, 60.0, 1.0, 0.550_639, 0.154_376, 3.538_246, 2.0, 0.0],
    [521.1768, 40.0, -50.0, 416.4713, 1.0, 0.550_305, 0.154_886, 1.847_056, 0.4, 1.0],
    [427.9779, 163.989,-72.0221, 240.0000, 0.603_325, 0.412_412, 1.0, 1.556_696, 0.4, 0.0],
    [114.0, 0.0, -90.0, 148.2357, 1.0, 0.550_305, 0.154_886, 1.783_471, 2.0, 0.0],
    [800.0, -200.0, -80.0, 280.0, 0.238_019, 0.478_269, 1.0, 1.864_397, 0.4, 1.0],
    [-300.0, 100.0, -60.0, 160.0, 1.0, 0.550_305, 0.154_886, 1.975_11, 0.4, 1.0],
    [1030.0, 310.0, -60.0, 320.0, 0.908_860, 0.178_415, 1.0, 3.280_283, 0.4, 1.0],
    [1000.0, 300.0, -60.0, 360.0, 0.908_860, 0.178_415, 1.0, 0.574_049, 0.4, 0.0],
    [900.0, 300.0, -35.0, 200.0, 0.908_653, 0.179_594, 1.0, 0.823_287, 0.4, 1.0],
    [2150.0, 100.0, -60.0, 400.0, 1.0, 0.550_305, 0.154_886, 0.955_543, 0.4, 1.0],
];

/// Fifteen frames of one scene, then nothing more of it.
///
/// Fails with an easing of .2 instead of .1.
#[test]
fn the_lights_of_a_scene_are_the_sources() {
    let settings = LightSettings::default();
    let few = LightSettings {
        count: 3,
        ..settings
    };
    let player = Some([300.0, 50.0, -10.0]);
    let numbers = |light: &PointLight| {
        let ([x, y, z], [r, g, b]) = (light.position, light.colour);
        let fixed = f32::from(u8::from(light.fixed));
        [
            x,
            y,
            z,
            light.radius,
            r,
            g,
            b,
            light.gain,
            light.wrap,
            fixed,
        ]
    };
    let mut lights = Lights::default();
    for frame in 0..14 {
        show(&mut lights, frame, &settings);
        // Nine tenths of a second: the map's flames are not lights yet.
        if frame == 8 {
            assert_eq!(lights.fires(), 0);
            assert_eq!(lights.collect(player).len(), 5);
        }
    }
    for (settings, count) in [(settings, 10), (few, 3)] {
        let mut lights = lights.clone();
        show(&mut lights, 14, &settings);
        assert_eq!(lights.fires(), 5);
        let got = lights.collect(player);
        assert_eq!(got.len(), count, "{got:#?}");
        for (light, want) in got.iter().zip(&LIGHTS) {
            let got = numbers(light);
            assert!(close(&got, want), "{got:?}\n{want:?}");
        }
        a_report_has(&lights, &got);
    }

    // Unseen after frame 14: the carried one and the glows go within .3 s,
    // those in view after 4 s, the one behind the eye after 30.
    show(&mut lights, 14, &settings);
    for ms in [100, 200, 300] {
        lights.begin(&settings, &day(), view(), at(101_400 + ms));
    }
    assert_eq!(lights.collect(player).len(), 5);
    for (seconds, fires) in [(1, 5), (5, 1), (31, 0)] {
        lights.begin(&settings, &day(), view(), at(101_400 + 1000 * seconds));
        assert_eq!(lights.fires(), fires, "{seconds}");
        assert_eq!(lights.collect(player).len(), fires, "{seconds}");
    }
}

/// Of the frame that gave `drawn`, a report has the same lights first, to the
/// bit, then those left out, all with what gives them.
///
/// Fails when the listed level is not taken, or a kind has no origin.
fn a_report_has(lights: &Lights, drawn: &[PointLight]) {
    let known = lights.known();
    let (first, left) = known.split_at(drawn.len());
    let first: Vec<_> = first.iter().map(|l| (l.drawn, l.light)).collect();
    let want: Vec<_> = drawn.iter().map(|&light| (true, light)).collect();
    assert_eq!(first, want);
    assert!(left.iter().all(|light| !light.drawn));
    assert_eq!(known.len(), 10);
    let count = |of: fn(&Origin) -> bool| known.iter().filter(|l| of(&l.origin)).count();
    let kinds = [
        count(|of| matches!(of, Origin::Place | Origin::Burner(_))),
        count(|of| matches!(of, Origin::Carried(_))),
        count(|of| matches!(of, Origin::Glow(_))),
        count(|of| matches!(of, Origin::Effect(_))),
    ];
    // Flames, the carried fire, glowing parts, effects.
    assert_eq!(kinds, [5, 1, 2, 2]);
}

/// One warm flame shown twelve times, 100 ms apart, `step` apart.
fn after_twelve(step: f32) -> Lights {
    let mut lights = Lights::default();
    let texture = fire();
    for i in 0..12_u8 {
        let now = at(100 * u64::from(i));
        lights.begin(&LightSettings::default(), &day(), view(), now);
        let place = [400.0 + step * f32::from(i), 0.0, -50.0];
        lights.see_flame(&draw(ADDS, &texture), &particles(place, 40.0, None));
    }
    lights
}

/// What a draw is, by its blend and its texture. Smoke and a painted flame are
/// no light and need not be shown; a coloured glow is no fire; and a mesh that
/// only glows is no flame, though the same texture on particles is one.
///
/// Fails when `gives_light` leaves out the draw's kind, when any light is a
/// fire's, or when `mesh_gives_light` does not ask `is_fire`.
#[test]
fn only_what_glows_is_a_light_and_only_a_fire_is_a_flame() {
    let solid = DrawKind {
        blend: None,
        depth_write: true,
        ..ADDS
    };
    let smoke = ramp([200, 190, 180]);
    // (kind, texture, gives light, is a fire, a mesh of it gives light)
    for (case, kind, texture, light, is_fire, mesh) in [
        ("an added fire", ADDS, fire(), true, true, true),
        ("an added blue", ADDS, blue(), true, false, false),
        ("a violet that covers", COVERS, violet(), true, false, true),
        ("smoke", COVERS, smoke, false, false, false),
        ("a painted flame", solid, fire(), false, true, false),
    ] {
        let drawn = draw(kind, &texture);
        assert_eq!(drawn.gives_light(), light, "{case}: gives light");
        assert_eq!(drawn.is_fire(), is_fire, "{case}: is a fire");
        assert_eq!(drawn.mesh_gives_light(), mesh, "{case}: as a mesh");
    }
}

/// A sea plant that bones sway covers what is behind it and has a bright
/// texture: no light. The same plant without bones is one, as a portal's
/// sparkle is, and so is a swaying thing that adds, as a crystal does.
///
/// Fails when `of_mesh` leaves the bones out.
#[test]
fn a_plant_swayed_by_bones_gives_no_light_unless_it_adds() {
    let mesh = |bones: bool, destination: BlendFactor| {
        let desc = MeshDesc {
            group_offset: NonZeroU16::new(12).filter(|_| bones),
            normal_offset: NonZeroU16::new(16),
            texcoord0_offset: NonZeroU16::new(28),
            ..MeshDesc::bare(207, NonZeroU16::new(36).unwrap(), 660)
        };
        let state = PartDrawState {
            blend: Some((BlendFactor::SrcAlpha.d3d_value(), destination.d3d_value())),
            depth_write: false,
            ..PartDrawState::OPAQUE
        };
        let draw = draw(DrawKind::of_mesh(&desc, state, false), &fire());
        // Shown for longer than a fire needs to become a light.
        let mut lights = Lights::default();
        for i in 0..12 {
            lights.begin(&LightSettings::default(), &day(), view(), at(100 * i));
            let plant = FlameSource::mesh([400.0, 0.0, -90.0], [460.0, 60.0, -10.0]);
            lights.see_flame(&draw, &plant);
        }
        (draw.mesh_gives_light(), lights.collect(None).len())
    };
    let (covers, adds) = (BlendFactor::InvSrcAlpha, BlendFactor::One);
    assert_eq!(mesh(true, covers), (false, 0), "the sea plant");
    assert_eq!(mesh(false, covers), (true, 1), "without bones");
    assert_eq!(mesh(true, adds), (true, 1), "one that adds");
}

/// What the view does not reach is no light, though it is shown; a mesh
/// burns above its middle, and the nearer of the two may count.
///
/// Fails when `reaches` leaves out the middle.
#[test]
fn what_is_too_far_away_need_not_be_shown() {
    let view = view().expect("a view");
    let [x, y, z] = EYE;
    let ahead = |far: f32| particles([x + far, y, z], 40.0, None);
    assert!(view.reaches(&ahead(DRAW_DISTANCE - 1.0)));
    assert!(!view.reaches(&ahead(DRAW_DISTANCE + 1.0)));
    let above = FlameSource {
        position: [x, y, z - DRAW_DISTANCE - 10.0],
        to_middle: 20.0,
        particles: false,
        ..ahead(0.0)
    };
    assert!(view.reaches(&above), "its middle is near enough");
}

/// **NO LIGHT JUMPS ON AS THE EYE COMES NEAR**: a glowing part, an effect and
/// a carried fire, walked up to from out of reach, come on as evenly as a
/// flame of the map does, and are full where it is.
///
/// Fails when `fade` is left out of `see_glow`, the effects or the carried, or
/// `share` is always 1.
#[test]
fn every_light_comes_on_by_and_by() {
    const STEP: u16 = 10;
    let [x, y, z] = EYE;
    let sample = blue().sample(true);
    let gains = |show: &dyn Fn(&mut Lights, [f32; 3])| -> Vec<f32> {
        let found: Vec<(f32, f32)> = (0..=70_u16)
            .map(|i| {
                let place = [x + 2500.0 - f32::from(i * STEP), y, z];
                let mut lights = Lights::default();
                // A flame of the map is a light after a second, and full a
                // fifth of one later.
                for look in 0..14 {
                    let steady = LightSettings {
                        flicker: false,
                        ..LightSettings::default()
                    };
                    lights.begin(&steady, &day(), view(), at(100 * look));
                    show(&mut lights, place);
                }
                let lights = lights.collect(None);
                lights
                    .first()
                    .map_or((0.0, 0.0), |light| (light.gain, light.share))
            })
            .collect();
        // It says how far it is in.
        let (full, whole) = found.last().copied().unwrap_or_default();
        for (gain, share) in &found {
            assert!((gain / full - share / whole).abs() < 1e-3, "{found:?}");
        }
        found.into_iter().map(|(gain, _)| gain).collect()
    };
    let flame = |carried| {
        gains(&move |lights, place| {
            lights.see_flame(&draw(ADDS, &fire()), &particles(place, 40.0, carried));
        })
    };
    let glow = gains(&|lights, position| {
        lights.see_glow(&Glow {
            position,
            sample,
            ..lamp(0, 0.0, 0.0)
        });
    });
    let effect = gains(&|lights, centre| {
        lights.see_effect(EffectPart {
            effect: 1,
            part: 0,
            sample,
            tint: [1.0; 3],
            centre,
            radius: 40.0,
            fill: 1.0,
        });
    });
    // The largest step, as a share of the full light.
    let largest = |gains: &[f32]| {
        let full = gains.last().copied().unwrap_or(0.0);
        assert!(full > 0.1 && gains[0] == 0.0, "{gains:?}");
        let steps = gains.windows(2).map(|pair| (pair[1] - pair[0]) / full);
        steps.fold(0.0, f32::max)
    };
    let map = largest(&flame(None));
    assert!(map < 0.03, "{map}");
    // As a share of what an effect would give without the light of the screen.
    let effect = 0.35 * largest(&effect);
    let others = [largest(&glow), effect, largest(&flame(Some(7)))];
    assert!(
        others.iter().all(|&step| step <= map + 1e-4),
        "a glow's, an effect's, a carried fire's step: {others:?}, a flame's {map}"
    );
}

/// A faint glow that is carried still gives light, until it cannot be seen;
/// one of the map as faint gives none.
///
/// Fails with one floor for both.
#[test]
fn a_faint_glow_on_a_weapon_still_lights() {
    let lit = |lit_strength: f32, fixed: bool| {
        let mut lights = Lights::default();
        lights.begin(&LightSettings::default(), &day(), view(), at(0));
        lights.see_glow(&Glow {
            position: [250.0, -100.0, -70.0],
            size: 10.0,
            fixed,
            ..lamp(0, 250.0, lit_strength)
        });
        lights.collect(None).len()
    };
    assert_eq!([lit(0.01, false), lit(0.004, false)], [1, 0], "carried");
    assert_eq!([lit(0.05, true), lit(0.01, true)], [1, 0], "the map's");
}

/// A part of effect 1 with a texture that is mostly dark, tinted by `tint`.
fn dim_part(part: usize, x: f32, radius: f32, tint: f32) -> EffectPart {
    EffectPart {
        effect: 1,
        part,
        sample: TextureSample {
            mean: [0.05, 0.03, 0.01],
            lit_strength: 0.6,
            ..TextureSample::default()
        },
        tint: [tint; 3],
        centre: [x, 0.0, -70.0],
        radius,
        fill: 1.0,
    }
}

/// **A thin ring is no disc**: an effect gives light by how much of its disc
/// glows, all parts together, and reaches a little less far with it. It gives
/// the same share however large it has grown. What of it is a light of the list
/// is taken from the light of the screen, and the rest is left to it.
///
/// Fails when the share is left at 1, asked of each part alone, or taken before
/// the cap on the strength; with `level` 1, at the light of the list.
#[test]
fn an_effect_gives_light_by_what_glows_of_it() {
    let light = |parts: &[(f32, f32)], tint: f32| {
        let parts = parts.iter().enumerate().map(|(part, &(radius, fill))| {
            let part = dim_part(part, 400.0, radius, tint);
            EffectPart { fill, ..part }
        });
        let lights = super::effects::emitters(parts, [0.0; 3]);
        let [light] = lights.as_slice() else {
            panic!("one light: {lights:?}");
        };
        (light.strength, light.size)
    };
    let near = |got: f32, want: f32| assert!((got / want - 1.0).abs() < 1e-3, "{got}, not {want}");
    let whole = light(&[(60.0, 1.0)], 1.0);
    near(whole.0, 0.35 * 0.6);
    near(whole.1, 60.0);
    assert_eq!(light(&[(60.0, 0.15)], 1.0), whole, "full enough");
    let thin = light(&[(60.0, 0.05)], 1.0);
    near(thin.0 / whole.0, 0.4387);
    near(thin.1, 50.89);
    let grown = light(&[(600.0, 0.05)], 1.0);
    near(grown.0, thin.0);
    // Two thin ones fill it together.
    let two = light(&[(60.0, 0.08), (60.0, 0.08)], 1.0);
    near(two.0, 2.0 * whole.0);
    // Far above the cap.
    let (full, dimmed) = (light(&[(60.0, 1.0)], 9.0), light(&[(60.0, 0.05)], 9.0));
    near(dimmed.0 / full.0, 0.4387);

    let mut lights = Lights::default();
    lights.begin(&LightSettings::default(), &day(), view(), at(0));
    lights.see_effect(dim_part(0, 400.0, 60.0, 1.0));
    let listed = lights.collect(None)[0];
    assert!(listed.narrow, "{listed:?}");
    near(listed.share, 0.35);
}

/// **An effect that pulses takes its light along, without a jump**: its colour
/// swept from dark to full and back, no step of the gain is larger than the
/// colour's own, and the reach and the place take several; alone, with a part
/// that stays, and over a weapon that glows, whose own light stays as it is.
///
/// Fails with the source's cut (`weight < 0.01`) alone; with an effect's radius
/// that of its largest part, with a part that stays; with effects merged with
/// what glows, over the weapon.
#[test]
fn a_pulsing_effect_makes_no_light_jump() {
    const STEPS: u16 = 100;
    let sweep = |stays: bool, weapon: Option<f32>| -> Vec<PointLight> {
        let mut lights = Lights::default();
        let (mut found, mut own) = (Vec::new(), None);
        for step in 0..=2 * STEPS {
            let tint = f32::from(STEPS.abs_diff(step)) / f32::from(STEPS);
            let now = at(1000 + 16 * u64::from(step));
            lights.begin(&LightSettings::default(), &day(), view(), now);
            lights.see_effect(dim_part(0, 400.0, 60.0, tint));
            if stays {
                lights.see_effect(dim_part(1, 420.0, 30.0, 0.5));
            }
            if let Some(lit_strength) = weapon {
                lights.see_glow(&Glow {
                    size: 25.0,
                    sample: TextureSample {
                        mean: [0.1, 0.2, 0.4],
                        lit_strength,
                        ..TextureSample::default()
                    },
                    fixed: false,
                    ..lamp(0, 410.0, lit_strength)
                });
            }
            let (effects, others): (Vec<_>, Vec<_>) = lights
                .collect(None)
                .into_iter()
                .partition(|light| light.narrow);
            assert!(effects.len() <= 1, "one light: {effects:?}");
            found.extend(effects);
            assert_eq!(others.len(), usize::from(weapon.is_some()), "{others:?}");
            let first = own.get_or_insert_with(|| others.clone());
            assert_eq!(&others, first, "the weapon's own");
        }
        found
    };
    let full = LightSettings::default().intensity * GAIN * 0.35 * 0.6 * level(&day());
    for (stays, weapon) in [
        (false, None),
        (true, None),
        (false, Some(0.1)),
        (false, Some(0.5)),
    ] {
        let found = sweep(stays, weapon);
        let largest = |of: fn(&PointLight) -> f32| {
            let steps = found.windows(2).map(|w| (of(&w[1]) - of(&w[0])).abs());
            steps.fold(0.0, f32::max)
        };
        let gain = largest(|light| light.gain) / full;
        let reach = largest(|light| light.radius);
        let place = largest(|light| light.position[0]);
        let what = format!("{stays} {weapon:?}: gain {gain}, reach {reach}, place {place}");
        assert!(gain < 0.0101, "{what}");
        assert!(reach < 35.0 && place < 1.5, "{what}");
        // It goes down to what cannot be seen, or to what stays.
        let least = found.iter().map(|light| light.gain / full);
        let least = least.fold(f32::INFINITY, f32::min);
        let rest = if stays { 0.5 } else { 0.0 };
        assert!((least - rest).abs() < 0.04, "{what}: {least}");
    }
}

/// **An effect that ends goes out over a fifth of a second**, where it was
/// last; it starts at once, so a flash stays a flash. Another map, or a time
/// that stands, has none of it.
///
/// Fails when `begin` empties `parts`, or keeps them while the time stands.
#[test]
fn an_effect_that_ends_goes_out_by_and_by() {
    let settings = LightSettings::default();
    let mut lights = Lights::default();
    lights.begin(&settings, &day(), view(), at(1000));
    lights.see_effect(dim_part(0, 400.0, 60.0, 1.0));
    let full = lights.collect(None)[0];
    let after = |ms: u64, day: &DayState| {
        let mut lights = lights.clone();
        lights.begin(&settings, day, view(), at(1000 + ms));
        lights.collect(None)
    };
    for (ms, left) in [(20, 0.9), (100, 0.5), (180, 0.1)] {
        let light = after(ms, &day())[0];
        assert!((light.gain / full.gain - left).abs() < 1e-3, "{light:?}");
        assert!(close(&light.position, &full.position), "{light:?}");
    }
    assert_eq!(after(200, &day()), []);
    assert_eq!(after(0, &day()), []);
    let there = DayState {
        map_id: 449,
        ..day()
    };
    assert_eq!(after(20, &there), []);
}

/// **A FLAME'S LIGHT COMES AND GOES BY AND BY**, the map's and a carried one:
/// from its first light to its last no frame changes it by more than the
/// frame's own share of a fifth of a second. A cloud without a particle for
/// two frames, and a frame that takes a second, put no torch out.
///
/// Fails with `level` 1 from the start or a flame dropped once it is gone; with
/// the gap taken by this frame's time and not the last's, after the long frame.
#[test]
fn a_flame_comes_and_goes_by_and_by() {
    const FRAME: u64 = 16;
    let steady = LightSettings {
        flicker: false,
        ..LightSettings::default()
    };
    // The gain of each frame of a flame that is seen while `seen` says so.
    let gains = |carried, frames: u64, seen: &dyn Fn(u64) -> bool, late: u64| {
        let mut lights = Lights::default();
        let mut found = Vec::new();
        for frame in 0..frames {
            let long = if late > 0 && frame >= late { 1000 } else { 0 };
            lights.begin(&steady, &day(), view(), at(FRAME * frame + long));
            if seen(frame) {
                let source = particles([400.0, 0.0, -50.0], 40.0, carried);
                lights.see_flame(&draw(ADDS, &fire()), &source);
            }
            let light = lights.collect(None);
            found.push(light.first().map_or(0.0, |light| light.gain));
        }
        found
    };
    // The map's settles after a second and is gone 4 s after it ended.
    for (carried, end, frames) in [(None, 120, 400), (Some(7), 30, 60)] {
        let found = gains(carried, frames, &|frame| frame < end, 0);
        let full = found.iter().copied().fold(0.0, f32::max);
        assert!(full > 0.1 && found[0] == 0.0, "{carried:?}: {found:?}");
        assert_eq!(found.last(), Some(&0.0), "{carried:?}");
        let steps = found.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        let largest = steps.fold(0.0, f32::max) / full;
        assert!(largest < 0.081, "{carried:?}: {largest}");
    }
    let on = |frame| !(30..32).contains(&frame);
    for late in [0, 40] {
        let found = gains(Some(7), 60, &on, late);
        let full = found.iter().copied().fold(0.0, f32::max);
        assert!(
            found[20..].iter().all(|&gain| gain > 0.999 * full),
            "{late}: {found:?}"
        );
    }
}

/// **A burning mesh that is hidden goes out at once and comes back with it**;
/// one that is only not shown burns on, and so does what else burns at its
/// place: a mesh that is drawn, or particles, seen before or not now.
///
/// Fails when `hidden` is not looked at or not taken back at the next sighting;
/// with `mesh` always true, for the particles.
#[test]
fn a_hidden_mesh_gives_no_light() {
    const FRAME: u64 = 16;
    let steady = LightSettings {
        flicker: false,
        ..LightSettings::default()
    };
    let place = [400.0, 0.0, -50.0];
    let mesh = FlameSource {
        particles: false,
        ..particles(place, 40.0, None)
    };
    let burns = draw(ADDS, &fire());
    // The share of the light 20 frames after the mesh was hidden, and 20 after
    // it is back: under a second, so it need not settle again.
    let shares = |hides: bool, before: Option<&FlameSource>, beside: Option<&FlameSource>| {
        let mut lights = Lights::default();
        let mut found = Vec::new();
        for frame in 0..160 {
            lights.begin(&steady, &day(), view(), at(FRAME * frame));
            let away = (100..125).contains(&frame);
            if away && hides {
                lights.hide_flame(&burns, &mesh);
            }
            let first = if away { None } else { Some(&mesh) };
            let early = before.filter(|_| frame < 100);
            for source in [first, early, beside].into_iter().flatten() {
                lights.see_flame(&burns, source);
            }
            let light = lights.collect(None);
            found.push(light.first().map_or(0.0, |light| light.gain));
        }
        assert!(found[99] > 0.1, "{found:?}");
        [found[120] / found[99], found[145] / found[99]]
    };
    let cloud = particles(place, 40.0, None);
    let [away, back] = shares(true, None, None);
    assert!(away == 0.0 && back > 0.999, "{away} {back}");
    for (what, [away, _]) in [
        ("not shown", shares(false, None, None)),
        ("another mesh", shares(true, None, Some(&mesh))),
        ("particles not shown", shares(true, Some(&cloud), None)),
    ] {
        assert!(away > 0.999, "{what}: {away}");
    }
}

/// **WHAT BURNS IS ONE LIGHT, WHEREVER ITS PARTICLES ARE**: it moves along
/// with them evenly. Where they are suddenly farther away than it is large, it
/// goes out where it was and comes on there, both by and by, and lights nothing
/// between; one that never stays is no light; a fire beside it that stays burns on.
///
/// Fails when a burner's flame is never looked for, is followed however far, is
/// not put out where it was, is dark until it has stayed in the new place, or
/// is lit there though it had not stayed in the old one.
#[test]
fn a_wandering_fire_is_one_light() {
    const HOP: u64 = 220;
    let steady = LightSettings {
        flicker: false,
        ..LightSettings::default()
    };
    // The place and the gain of each light, by frame.
    let lights = |place: &dyn Fn(u64) -> f32, beside: Option<f32>| -> Vec<Vec<[f32; 2]>> {
        let mut lights = Lights::default();
        let mut found = Vec::new();
        for frame in 0..300_u64 {
            lights.begin(&steady, &day(), view(), at(1000 + 16 * frame));
            let of =
                |x: f32, cloud| particles([x, 0.0, -50.0], 200.0, None).of(Burner::Cloud(0, cloud));
            lights.see_flame(&draw(ADDS, &fire()), &of(place(frame), 0));
            if let Some(x) = beside {
                lights.see_flame(&draw(ADDS, &fire()), &of(x, 1));
            }
            let all = lights.collect(None);
            found.push(all.iter().map(|l| [l.position[0], l.gain]).collect());
        }
        found
    };

    let wanders = |frame: u64| 700.0 + if frame % 60 < 30 { 90.0 } else { -90.0 };
    let found = lights(&wanders, None);
    assert!(found[80..].iter().all(|all| all.len() == 1), "{found:?}");
    for pair in found[80..].windows(2) {
        assert!((pair[1][0][0] - pair[0][0][0]).abs() < 19.0, "{pair:?}");
    }

    let hops = |frame: u64| if frame < HOP { 500.0 } else { 1200.0 };
    let found = lights(&hops, None);
    let gain = |all: &[[f32; 2]], x: f32| {
        let here = all.iter().find(|[at, _]| (at - x).abs() < 1.0);
        here.map_or(0.0, |[_, gain]| *gain)
    };
    let hop = usize::try_from(HOP).expect("a frame");
    let full = gain(&found[hop - 1], 500.0);
    assert!(full > 0.1);
    for all in &found[hop..] {
        let known = [500.0, 1200.0].map(|x| gain(all, x));
        assert_eq!(all.len(), known.iter().filter(|&&g| g > 0.0).count());
    }
    for pair in found[hop - 1..].windows(2) {
        for x in [500.0, 1200.0] {
            let step = (gain(&pair[1], x) - gain(&pair[0], x)).abs();
            assert!(step < 0.09 * full, "{x}: {pair:?}");
        }
    }
    let after = &found[hop + 15];
    assert!(gain(after, 500.0) <= 0.0 && gain(after, 1200.0) > 0.99 * full);

    let restless = |frame: u64| (0..frame / 50).fold(300.0, |x, _| x + 450.0);
    let found = lights(&restless, None);
    assert!(found.iter().all(Vec::is_empty), "{found:?}");

    let found = lights(&hops, Some(500.0));
    let stays = found[hop..].iter().map(|all| gain(all, 500.0));
    assert!(stays.fold(full, f32::min) > 0.9 * full, "{found:?}");
}

/// A glowing part of the map at `x`, `lit_strength` strong.
fn lamp(key: u64, x: f32, lit_strength: f32) -> Glow {
    Glow {
        key,
        position: [x, 0.0, -70.0],
        size: 40.0,
        sample: TextureSample {
            mean: [0.5; 3],
            lit_strength,
            ..TextureSample::default()
        },
        fixed: true,
        bearer: Bearer::Nobody,
        worn: false,
    }
}

/// **A glowing part that is taken out, or put away, comes and goes by and
/// by**, and takes the light on the screen along (`share`); what a new map
/// shows first is in at once.
///
/// Fails when a new glow is in at once, a glow is dropped when it is not shown,
/// or `shown` is always 1.
#[test]
fn a_glow_comes_and_goes_by_and_by() {
    let settings = LightSettings::default();
    let mut lights = Lights::default();
    let mut found = Vec::new();
    for frame in 0..60_u64 {
        lights.begin(&settings, &day(), view(), at(1000 + 20 * frame));
        lights.see_glow(&lamp(0, 400.0, 0.5));
        if (10..40).contains(&frame) {
            lights.see_glow(&lamp(1, 900.0, 0.5));
        }
        let all = lights.collect(None);
        let of = |x: f32| all.iter().find(|light| light.position[0] == x);
        assert!(of(400.0).is_some_and(|light| light.share == 1.0), "{frame}");
        found.push(of(900.0).map_or((0.0, 0.0), |light| (light.gain, light.share)));
    }
    let full = found[30].0;
    assert!(full > 0.1 && found[30].1 == 1.0 && found[59].0 == 0.0);
    for pair in found.windows(2) {
        let [(gain, share), (next, next_share)] = [pair[0], pair[1]];
        assert!((next - gain).abs() < 0.101 * full, "{found:?}");
        assert!((next_share - share).abs() < 0.2, "{found:?}");
    }
}

/// **At the limit two lights change places by and by**: with one light
/// allowed, a lamp that grows past another takes over in a fifth of a second,
/// and of two that are nearly equal the one that is in stays.
///
/// Fails with `STAY` 1, with `level` left out of the gain, or with no light
/// beside the chosen ones.
#[test]
fn lights_at_the_limit_change_places_by_and_by() {
    let settings = LightSettings {
        count: 1,
        ..LightSettings::default()
    };
    // The gains of the two, of equal places seen from the character.
    let gains = |second: &dyn Fn(u64) -> f32| -> Vec<[f32; 2]> {
        let mut lights = Lights::default();
        let frame = |frame: u64| {
            lights.begin(&settings, &day(), view(), at(1000 + 20 * frame));
            lights.see_glow(&lamp(0, 400.0, 0.5));
            lights.see_glow(&lamp(1, 800.0, second(frame)));
            let all = lights.collect(Some([600.0, 0.0, -70.0]));
            [400.0, 800.0].map(|x| {
                let light = all.iter().find(|light| light.position[0] == x);
                light.map_or(0.0, |light| light.gain)
            })
        };
        (0..60).map(frame).collect()
    };
    let flutter = gains(&|frame| if frame % 2 == 0 { 0.49 } else { 0.51 });
    let first = flutter[0][0];
    assert!(first > 0.1);
    assert!(
        flutter.iter().all(|&gains| gains == [first, 0.0]),
        "{flutter:?}"
    );

    let grown = gains(&|frame| if frame < 20 { 0.4 } else { 0.6 });
    assert!(grown[19][0] == first && grown[19][1] == 0.0, "{grown:?}");
    assert!(grown[59][0] == 0.0 && grown[59][1] > first, "{grown:?}");
    for pair in grown.windows(2) {
        for (before, after) in pair[0].iter().zip(pair[1]) {
            assert!((after - before).abs() < 0.101 * grown[59][1], "{grown:?}");
        }
    }
}

/// **A FIRE BESIDE THE CHARACTER HAS A PLACE**, though a hundred farther ones
/// were seen first; and as the character walks past them all, each comes and
/// goes by and by.
///
/// Fails with `MAX_WATCHED` 48 or `MAX_RANKED` 16.
#[test]
fn the_nearest_of_many_fires_are_the_lights() {
    let settings = LightSettings {
        flicker: false,
        ..LightSettings::default()
    };
    let mut places: Vec<[f32; 3]> = (0..100_u8)
        .map(|i| [f32::from(i % 20), f32::from(i / 20), 0.0])
        .map(|[x, y, z]| [100.0 * x, 300.0 + 100.0 * y, z])
        .collect();
    places.push([0.0; 3]);
    let mut lights = Lights::default();
    let mut frame = |frame: u16, x: f32| {
        let now = at(1000 + 20 * u64::from(frame));
        lights.begin(&settings, &day(), view(), now);
        for place in &places {
            lights.see_flame(&draw(ADDS, &fire()), &particles(*place, 30.0, None));
        }
        lights.collect(Some([x, 0.0, 0.0]))
    };
    let mut before = Vec::new();
    for i in 0..100 {
        before = frame(i, 0.0);
    }
    assert_eq!(before.len(), settings.count);
    assert_eq!(before[0].position, [0.0; 3], "{before:?}");

    let gain = |all: &[PointLight], place: [f32; 3]| {
        let light = all.iter().find(|light| light.position == place);
        light.map_or(0.0, |light| light.gain)
    };
    let full = before[0].gain;
    let mut changed = 0;
    for i in 0..200_u16 {
        let now = frame(100 + i, 10.0 * f32::from(i));
        for place in &places {
            let step = (gain(&now, *place) - gain(&before, *place)).abs();
            assert!(step < 0.101 * full, "{place:?} at {i}: {step} of {full}");
            changed += u32::from(step > 0.0);
        }
        before = now;
    }
    assert!(changed > 100, "{changed}");
}

/// **A FULL LIST KEEPS ITS LAMPS**: as many effects as lamps, as near the
/// character and as strong before their share, leave every lamp in and as it was.
///
/// Fails with the whole light of an effect in the list.
#[test]
fn effects_push_no_lamp_out() {
    let settings = LightSettings::default();
    let count = u16::try_from(settings.count).expect("few");
    let lit = |effects: bool| {
        let mut lights = Lights::default();
        lights.begin(&settings, &day(), view(), at(0));
        for key in 0..count {
            let around = |step: f32| {
                let angle = std::f32::consts::TAU * (f32::from(key) + step) / f32::from(count);
                let [x, y, _] = EYE;
                [x + 800.0 * angle.cos(), y + 800.0 * angle.sin(), -70.0]
            };
            lights.see_glow(&Glow {
                position: around(0.0),
                size: 60.0,
                ..lamp(key.into(), 0.0, 0.6)
            });
            if effects {
                lights.see_effect(EffectPart {
                    effect: key.into(),
                    centre: around(0.5),
                    ..dim_part(0, 0.0, 60.0, 1.0)
                });
            }
        }
        lights.collect(None)
    };
    let lamps = lit(false);
    assert_eq!(lamps.len(), settings.count);
    assert_eq!(lit(true), lamps);
}

/// Fails when flames merge at any distance.
#[test]
fn a_moving_torch_never_settles() {
    assert_eq!(after_twelve(0.0).fires(), 1);
    assert_eq!(after_twelve(100.0).fires(), 0);
}

/// Fails when `begin` keeps the flames.
#[test]
fn another_map_has_its_own_fires() {
    let mut lights = after_twelve(0.0);
    let there = DayState {
        map_id: 449,
        ..day()
    };
    lights.begin(&LightSettings::default(), &there, view(), at(1200));
    assert_eq!(lights.fires(), 0);
}

/// Fails when `begin` leaves out `enabled`.
#[test]
fn what_is_switched_off_gives_no_light() {
    let on = LightSettings::default();
    let count = |settings: &LightSettings| {
        let mut lights = Lights::default();
        // The carried flame comes on after its first frame.
        for frame in 0..2 {
            show(&mut lights, frame, settings);
        }
        lights.collect(None).len()
    };
    // A carried flame, two effects and two glowing parts.
    assert_eq!(count(&on), 5);
    let off = LightSettings {
        enabled: false,
        ..on
    };
    assert_eq!(count(&off), 0);
    let no_effects = LightSettings {
        effects: false,
        ..on
    };
    assert_eq!(count(&no_effects), 3);
    let no_glows = LightSettings {
        glowing: false,
        ..on
    };
    assert_eq!(count(&no_glows), 3);
    // No camera, no light.
    let mut lights = Lights::default();
    lights.begin(&on, &day(), None, at(0));
    assert_eq!(lights.collect(None), []);
}

/// By day a shiny part catches the sun, warm and as far as it is up; at night
/// the moon, blue, its strength full from a gain of a half on.
///
/// Fails at dusk when `night` is left out of the sun's share.
#[test]
fn a_highlight_is_the_suns_by_day_and_the_moons_at_night() {
    let highlight = |night, light_share, moon_gain| {
        sun_highlight(&DayState {
            night,
            light_share,
            moon_gain,
            ..DayState::default()
        })
    };
    assert!(close(&highlight(0.0, 0.8, 0.0), &[0.8, 0.76, 0.68]));
    assert!(close(&highlight(1.0, 1.0, 0.25), &[0.275, 0.36, 0.5]));
    assert!(close(&highlight(1.0, 1.0, 0.9), &[0.55, 0.72, 1.0]));
    assert!(close(&highlight(0.5, 1.0, 0.0), &[0.25, 0.2375, 0.2125]));
    assert!(close(&sun_highlight(&DayState::default()), &[0.0; 3]));
}

/// Fails with a quarter up from the bottom.
#[test]
fn a_mesh_burns_near_its_top_and_a_camera_needs_a_direction() {
    let flame = FlameSource::mesh([0.0, 0.0, -100.0], [30.0, 40.0, -20.0]);
    let [x, y, z] = flame.position;
    let half = 0.5 * (30.0_f32 * 30.0 + 40.0 * 40.0 + 80.0 * 80.0).sqrt();
    assert!(close(
        &[x, y, z, flame.to_middle, flame.size],
        &[15.0, 20.0, -80.0, 20.0, half]
    ));
    assert_eq!(View::new(EYE, EYE, 1.0, 1.6), None);
    let below = [0.0, 0.0, 100.0];
    assert_eq!(View::new(EYE, below, 1.0, 1.6), None);
}

/// The sparks at `centres`, each `size` large, in the colour `tint`.
fn burst(centres: &[[f32; 3]], size: f32, tint: [u8; 3]) -> Sparks {
    let white = TextureSample {
        mean: [0.5; 3],
        lit_strength: 0.6,
        ..TextureSample::default()
    };
    let draw = FlameDraw {
        kind: ADDS,
        triangles: 2,
        sample: white,
        factor_alpha: 255,
    };
    let mut sparks = Sparks::default();
    for &centre in centres {
        sparks.see(&draw, (centre, size), (tint, 255));
    }
    sparks
}

/// The corners of a cube of the half side `half` around `x`, 200 up.
fn cube(x: f32, half: f32) -> Vec<[f32; 3]> {
    let side = |low: bool| if low { -half } else { half };
    let corner = |i: u8| {
        [
            x + side(i & 1 == 0),
            side(i & 2 == 0),
            -200.0 + side(i & 4 == 0),
        ]
    };
    (0..8).map(corner).collect()
}

/// **A BURST IS ONE LIGHT**, in the middle of its sparks and in their colour,
/// however many there are. A stray spark far away hardly moves it and does not
/// blow it up, and a burst far from the map's middle is as large as one near.
///
/// Fails with the size that of the box of all; far away, with `apart` the sum
/// of the squares of the places.
#[test]
fn a_burst_is_one_light_in_the_middle_of_its_sparks() {
    let lit = |view: Option<View>, sparks: &Sparks| {
        let mut lights = Lights::default();
        lights.begin(&LightSettings::default(), &day(), view, at(1000));
        lights.see_sparks(7, sparks);
        lights.collect(None)
    };
    let sparks = burst(&cube(400.0, 40.0), 20.0, [255, 0, 0]);
    let found = lit(view(), &sparks);
    let [light] = found.as_slice() else {
        panic!("one light: {found:?}");
    };
    assert!(close(&light.position, &[400.0, 0.0, -200.0]), "{light:?}");
    assert!(close(&light.colour, &[1.0, 0.0, 0.0]), "{light:?}");
    // The corners are 40 times the root of 3 from the middle.
    let size = 2.5 * 40.0 * 3.0_f32.sqrt() + 10.0;
    assert!((light.size - size).abs() < 0.1, "{light:?}, not {size}");

    let mut many: Vec<_> = (0..25).flat_map(|_| cube(400.0, 40.0)).collect();
    many.push([1400.0, 0.0, -200.0]);
    let stray = lit(view(), &burst(&many, 20.0, [255, 0, 0]))[0];
    assert!(stray.size < 1.5 * size, "{stray:?}");
    assert!((stray.position[0] - 400.0).abs() < 6.0, "{stray:?}");

    let eye = [60_000.0, 0.0, -300.0];
    let there = View::new(eye, [60_900.0, 100.0, -100.0], 1.0, 1.6);
    let far = lit(there, &burst(&cube(60_400.0, 40.0), 20.0, [255, 0, 0]))[0];
    assert!((far.size - size).abs() < 0.5, "{far:?}, not {size}");
}

/// **A BURST IS LIT AS A LIGHT ON A BODY IS**, so that it does not blot out the
/// ground right under it, and a lamp that it bursts beside stays what it is.
///
/// Fails with `attached` false or the bursts merged with the glows.
#[test]
fn a_burst_leaves_the_ground_and_the_lamp_beside_it_alone() {
    let lit = |with: bool| {
        let mut lights = Lights::default();
        lights.begin(&LightSettings::default(), &day(), view(), at(1000));
        lights.see_glow(&Glow {
            position: [410.0, 0.0, -200.0],
            size: 60.0,
            sample: TextureSample {
                mean: [0.4, 0.3, 0.1],
                lit_strength: 0.9,
                ..TextureSample::default()
            },
            ..lamp(0, 410.0, 0.9)
        });
        if with {
            lights.see_sparks(7, &burst(&cube(400.0, 40.0), 20.0, [255; 3]));
        }
        lights.collect(None)
    };
    let lamp = lit(false)[0];
    let both = lit(true);
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.contains(&lamp), "{both:?}");
    assert!(both.iter().any(|light| light.wrap > 1.0 && !light.fixed));
}

/// **A BURST COMES AND GOES BY AND BY, AND ITS LIGHT KEEPS UP**: no frame
/// changes its strength by more than the share of a fifth of a second, neither
/// as it bursts nor as its last spark dies; the light of a rocket stays within
/// a twentieth of a second of it. While the time stands it is in at once, and
/// gone after a frame without it.
///
/// Fails with `STRENGTH_TIME` a millisecond or `PLACE_TIME` a fifth of a
/// second.
#[test]
fn a_burst_comes_and_goes_by_and_by() {
    const FRAME: u64 = 33;
    let settings = LightSettings::default();
    let mut lights = Lights::default();
    lights.begin(&settings, &day(), view(), at(1000));
    let whole = {
        let mut lights = lights.clone();
        lights.see_sparks(7, &burst(&cube(100.0, 20.0), 20.0, [255; 3]));
        lights.collect(None)[0].gain
    };
    let (mut before, mut top, mut last) = (0.0_f32, 0.0_f32, 0.0_f32);
    for frame in 1..60_u16 {
        let now = 1000 + FRAME * u64::from(frame);
        lights.begin(&settings, &day(), view(), at(now));
        // It flies 60 in a frame.
        let x = 100.0 + 60.0 * f32::from(frame);
        if frame < 30 {
            lights.see_sparks(7, &burst(&cube(x, 20.0), 20.0, [255; 3]));
        }
        let light = lights.collect(None).first().copied();
        if let Some(light) = light.filter(|_| (10..30).contains(&frame)) {
            let behind = x - light.position[0];
            assert!((0.0..100.0).contains(&behind), "{frame}: {behind}");
        }
        last = light.map_or(0.0, |light| light.gain);
        assert!((last - before).abs() < 0.16 * whole, "{frame}: {last}");
        before = last;
        top = top.max(last);
    }
    assert!(
        top > 0.95 * whole && last <= 0.0,
        "{top} of {whole}, {last}"
    );

    // The time stands.
    let frame = |lights: &mut Lights, seen: bool| {
        lights.begin(&settings, &day(), view(), at(9000));
        if seen {
            lights.see_sparks(8, &burst(&cube(400.0, 20.0), 20.0, [255; 3]));
        }
        lights.collect(None).len()
    };
    frame(&mut lights, false);
    assert_eq!(
        [true, false, false].map(|seen| frame(&mut lights, seen)),
        [1, 1, 0]
    );
}

/// **FAINT SPARKS GIVE NO LIGHT**, nor do ten tiny ones that glow as much as a
/// torch, and between faint and strong enough it
/// comes without a step. A small burst gives less than a large one that glows as
/// much.
///
/// Fails with `counts` 1, a cut at the middle, `BURST_GLOW` a torch's, or `WHOLE_SIZE` 1.
#[test]
fn faint_sparks_take_no_lamps_place() {
    let gain = |strength: f32, half: f32| {
        let mut lights = Lights::default();
        lights.begin(&LightSettings::default(), &day(), view(), at(1000));
        // Of eight sparks: their glow is the light's share of .6.
        let glow = strength / 0.6 * 1000.0;
        let sparks = burst(&cube(400.0, half), (glow / 4.0).sqrt(), [255; 3]);
        lights.see_sparks(7, &sparks);
        let light = lights.collect(None).first().copied();
        light.map_or(0.0, |light| light.gain)
    };
    let of_one = 0.35 * LightSettings::default().intensity * GAIN * level(&day());
    assert!(gain(0.09, 100.0) <= 0.0);
    // Its size: 2.5 times its spread, and half a spark.
    let size = 2.5 * 20.0 * 3.0_f32.sqrt() + 0.5 * 250.0_f32.sqrt();
    let small = 0.6 * size / 200.0 * of_one;
    assert!((gain(0.6, 20.0) - small).abs() < 1e-3 * of_one);
    let feet: Vec<_> = (0..5_u8)
        .flat_map(|i| [[400.0 + f32::from(i), 9.0, -6.0]; 2])
        .collect();
    let mut lights = Lights::default();
    lights.begin(&LightSettings::default(), &day(), view(), at(1000));
    lights.see_sparks(7, &burst(&feet, 5.0, [255; 3]));
    assert_eq!(lights.collect(None), []);
    assert!((gain(0.15, 100.0) - 0.075 * of_one).abs() < 1e-3 * of_one);
    assert!((gain(0.25, 100.0) - 0.25 * of_one).abs() < 1e-3 * of_one);
}

/// **A CARRIED GLOW IS NO LAMP**: a weapon's light has .4 of what the same
/// glow gives where it stands, stays near it, and leaves the rest to the light
/// of the screen; a lamp it is held into stays as it was.
///
/// Fails with the share not in `level`, or carried and other glows merged.
#[test]
fn a_carried_glow_lights_less_and_near_itself() {
    let lit = |glows: &[Glow]| {
        let mut lights = Lights::default();
        lights.begin(&LightSettings::default(), &day(), view(), at(0));
        for glow in glows {
            lights.see_glow(glow);
        }
        lights.collect(None)
    };
    let stands = Glow {
        fixed: false,
        ..lamp(0, 400.0, 0.6)
    };
    let weapon = Glow {
        bearer: Bearer::Other,
        ..stands
    };
    let (alone, whole) = (lit(&[weapon])[0], lit(&[stands])[0]);
    assert!(alone.narrow && !whole.narrow);
    assert!((alone.gain - 0.4 * whole.gain).abs() < 1e-5, "{alone:?}");
    assert!((alone.share - 0.4 * whole.share).abs() < 1e-5, "{alone:?}");
    assert_eq!((alone.radius, alone.colour), (whole.radius, whole.colour));
    let post = lamp(0, 410.0, 0.5);
    let both = lit(&[post, weapon]);
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.contains(&lit(&[post])[0]) && both.contains(&alone));
}

/// **A CARRIED FLAME LIGHTS AS A GLOWING WEAPON DOES**: .6 of its light, most
/// of it near itself. One that a gadget holds and the map's fires keep all of
/// theirs.
///
/// Fails when `emitters` does not ask `borne`.
#[test]
fn a_carried_flame_lights_as_a_glowing_weapon() {
    let lit = |sources: &[FlameSource]| {
        let settings = LightSettings {
            flicker: false,
            ..LightSettings::default()
        };
        let mut lights = Lights::default();
        for look in 0..15 {
            lights.begin(&settings, &day(), view(), at(1000 + 100 * look));
            for source in sources {
                lights.see_flame(&draw(ADDS, &fire()), source);
            }
        }
        lights.collect(None)
    };
    let place = [400.0, 0.0, -50.0];
    let held = particles(place, 40.0, Some(7));
    let borne = FlameSource {
        borne: true,
        ..held
    };
    let one = |source| match lit(&[source]).as_slice() {
        [light] => *light,
        other => panic!("{other:?}"),
    };
    let (held, borne) = (one(held), one(borne));
    let of_the_map = one(particles(place, 40.0, None));
    assert!((borne.gain - 0.6 * held.gain).abs() < 1e-5, "{borne:?}");
    assert!((borne.share - 0.6 * held.share).abs() < 1e-5, "{borne:?}");
    assert!(borne.narrow, "{borne:?}");
    assert_eq!(held.gain, of_the_map.gain);
    for light in [held, of_the_map] {
        assert!(!light.narrow, "{light:?}");
    }
}

impl Lights {
    /// The first frame that shows `glows`, around the map's middle.
    fn shown(mut self, settings: &LightSettings, glows: &[Glow]) -> Vec<PointLight> {
        self.begin(settings, &day(), view(), at(0));
        for glow in glows {
            self.see_glow(glow);
        }
        self.collect(Some([0.0; 3]))
    }
}

/// **A CROWD WITH GLOWING WEAPONS PUTS OUT NO LAMP**: however near they are,
/// they get the places the lamps leave, the nearest first; and nothing jumps
/// when a lamp comes on and takes one. The player's own keeps its place among
/// the lamps, by how much it matters.
///
/// Fails when `by_rank` goes by what matters alone, or the player's own count
/// as the others'.
#[test]
fn a_crowd_with_glowing_weapons_puts_out_no_lamp() {
    let settings = LightSettings {
        count: 4,
        ..LightSettings::default()
    };
    let weapon = |key: u8| Glow {
        fixed: false,
        bearer: Bearer::Other,
        ..lamp(key.into(), 100.0 + 110.0 * f32::from(key), 0.6)
    };
    let posts = [lamp(0, 2000.0, 0.4), lamp(1, 1900.0, 0.4)];
    let mut lights = Lights::default();
    let mut seen = |ms, posts: &[Glow]| {
        lights.begin(&settings, &day(), view(), at(ms));
        for glow in posts {
            lights.see_glow(glow);
        }
        // More than are followed at all.
        for key in 0..60 {
            lights.see_glow(&Glow {
                key: key.into(),
                ..weapon(key % 12)
            });
        }
        let drawn = lights.collect(Some([0.0; 3]));
        // Also of those that come and go at the limit.
        let known = lights.known().into_iter().filter(|light| light.drawn);
        let known: Vec<_> = known.map(|light| light.light).collect();
        assert_eq!(known, drawn, "{ms}");
        drawn
    };
    let places = |lights: &[PointLight]| -> Vec<f32> {
        let mut places: Vec<_> = lights.iter().map(|light| light.position[0]).collect();
        places.sort_by(f32::total_cmp);
        places
    };
    let mut last = seen(0, &posts[..1]);
    assert_eq!(places(&last), [100.0, 210.0, 320.0, 2000.0]);
    let most = last.iter().map(|light| light.gain).fold(0.0, f32::max);
    for ms in (20..1000).step_by(20) {
        let now = seen(ms, &posts);
        for light in &last {
            let same = now.iter().find(|new| new.position == light.position);
            let gain = same.map_or(0.0, |new| new.gain);
            // Coming on and getting a place are a tenth a frame each.
            assert!(
                (light.gain - gain).abs() <= 0.2 * most,
                "{ms}: {light:?}, {gain}"
            );
        }
        last = now;
    }
    assert_eq!(places(&last), [100.0, 210.0, 1900.0, 2000.0]);

    // Lamps for all places: the player's own weapon is one still.
    let full: Vec<Glow> = (0..5_u8)
        .map(|key| lamp(key.into(), 1500.0 + 100.0 * f32::from(key), 0.4))
        .collect();
    let own = Glow {
        key: 100,
        bearer: Bearer::Player,
        ..weapon(0)
    };
    let all = |own: &[Glow]| places(&Lights::default().shown(&settings, &[&full, own].concat()));
    assert_eq!(all(&[weapon(0)]), [1500.0, 1600.0, 1700.0, 1800.0]);
    assert_eq!(all(&[own]), [100.0, 1500.0, 1600.0, 1700.0]);
}

/// **WHAT IS WORN KEEPS ITS LIGHT UP TO A LIMIT**, near itself for the most part. Two
/// who wear such gloves have a light each however near they stand, a weapon in
/// the wearer's hand keeps its own, and others' gloves take no lamp's place.
///
/// Fails with any of: worn as carried; no limit, or one for all glows; worn glows merged; `others`
/// not set by the bearer.
#[test]
fn a_worn_glow_keeps_its_light_and_stays_its_own() {
    let settings = LightSettings::default();
    let lit = |settings: &LightSettings, glows: &[Glow]| Lights::default().shown(settings, glows);
    let stands = Glow {
        fixed: false,
        ..lamp(0, 400.0, 0.2)
    };
    let dyed = |key, x: f32, strength| Glow {
        bearer: Bearer::Other,
        worn: true,
        fixed: false,
        ..lamp(key, x, strength)
    };
    let gloves = |key, x: f32| dyed(key, x, 0.2);
    let (alone, whole) = (
        lit(&settings, &[gloves(1, 400.0)])[0],
        lit(&settings, &[stands])[0],
    );
    assert!(alone.narrow && !whole.narrow);
    assert_eq!((alone.gain, alone.share), (whole.gain, whole.share));
    assert_eq!(alone.radius, whole.radius);
    let gain = |glow| lit(&settings, &[glow])[0].gain;
    let most = gain(dyed(1, 400.0, WORN_MOST));
    assert_eq!(gain(dyed(1, 400.0, 0.6)), most);
    let lantern = Glow {
        fixed: false,
        ..lamp(0, 400.0, 0.6)
    };
    assert!(alone.gain < most && most < gain(lantern), "{most}");

    let pair = lit(&settings, &[gloves(1, 400.0), gloves(2, 401.0)]);
    assert_eq!(pair.len(), 2, "{pair:?}");
    let weapon = Glow {
        bearer: Bearer::Other,
        ..stands
    };
    let armed = lit(&settings, &[weapon, gloves(1, 401.0)]);
    assert_eq!(armed.len(), 2, "{armed:?}");
    assert!(armed.contains(&lit(&settings, &[weapon])[0]), "{armed:?}");

    let few = LightSettings {
        count: 2,
        ..settings
    };
    let crowd = [
        gloves(1, 100.0),
        gloves(2, 150.0),
        gloves(3, 200.0),
        lamp(0, 2000.0, 0.4),
    ];
    let mut places: Vec<_> = (lit(&few, &crowd).iter())
        .map(|light| light.position[0])
        .collect();
    places.sort_by(f32::total_cmp);
    assert_eq!(places, [100.0, 2000.0]);
}

/// **A glove glows as its own texels do**, not as the whole texture its wearer
/// has: by the area each place stands for, over the texture's edge as well.
///
/// Fails when every place is counted alike, or without `rem_euclid`.
#[test]
fn a_mesh_glows_as_the_texels_it_shows() {
    // 4 x 4, dark but for the right column: white above, red and clear below.
    let mut texels = [[0, 0, 0, 255]; 16];
    texels[3] = [255; 4];
    texels[7] = [255; 4];
    texels[11] = [255, 0, 0, 0];
    texels[15] = [255, 0, 0, 0];
    let of = |places: &[([f32; 2], f32)]| Emission::of_mesh(texels.as_flattened(), 4, places);
    let (white, red) = ([0.9, 0.1], [-0.1, 1.6]);
    let glove = of(&[(white, 3.0), (red, 1.0)]).expect("a sample");
    let sample = glove.sample(false);
    for (got, want) in sample.mean.into_iter().zip([1.0, 0.75, 0.75]) {
        assert!((got - want).abs() < 1e-5, "{sample:?}");
    }
    assert!((sample.lit_strength - 1.0).abs() < 1e-5, "{sample:?}");
    let clear = of(&[(red, 1.0)]).expect("a sample");
    assert_eq!(clear.sample(true).lit_strength, 0.0);
    let dark = of(&[([0.1, 0.1], 2.0)]).expect("a sample");
    assert_eq!(dark.sample(false), TextureSample::default());
    assert_eq!((of(&[]), of(&[(white, 0.0)])), (None, None));
    assert_eq!(Emission::of_mesh(&[], 4, &[(white, 1.0)]), None);
    assert_eq!(Emission::of_mesh(&[255; 16], 0, &[(white, 1.0)]), None);
}
