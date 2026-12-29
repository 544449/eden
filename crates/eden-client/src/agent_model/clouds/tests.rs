#![allow(
    clippy::float_cmp,
    reason = "exact binary fractions in, exact values out"
)]
#![allow(
    clippy::too_many_lines,
    clippy::integer_division,
    reason = "one scene walked frame by frame; fixture halves"
)]

use eden_assets::animation::cloud_scale::CloudScaleAnim;
use eden_assets::animation::color_anim::ColorAnim;
use eden_assets::animation::vis::VisObjectLists;
use eden_assets::particles::{
    CloudRecord, EmitterOrder, EmitterRecord, EmitterShape, ParticleClouds, Range2f as FileRange,
};

use super::{CloudEdit, CloudLook, CloudSims, CloudSource, FlipCells, ModelCloud, Ramps, resample};
use crate::map_content::geometry::PartDrawState;
use crate::part_stages::MaterialStages;

/// Linear keys resample onto the uniform grid: two keys over one second at
/// 4 entries per second read the line.
/// One space case: the frames a cloud is advanced with, whether it moves, the expected x.
type CloudCase<'f> = (&'f dyn Fn(f32) -> super::CloudFrames, bool, f32);

#[test]
fn resample_reads_the_line_between_keys() {
    let out = resample(&[0.0, 1.0], &[0.0_f32, 4.0], 5, 4.0, |a, b, w| {
        a * (1.0 - w) + b * w
    });
    assert_eq!(out, vec![0.0, 1.0, 2.0, 3.0, 4.0]);
}

/// Past the last key the table holds it.
#[test]
fn resample_holds_the_last_key() {
    let out = resample(&[0.0, 0.5], &[2.0_f32, 4.0], 3, 2.0, |a, b, w| {
        a * (1.0 - w) + b * w
    });
    assert_eq!(out, vec![2.0, 4.0, 4.0]);
}

/// A one-second life gets 61 entries at 60 per second; the scale ramp's
/// base is its largest key, and the colour table is the scale table's
/// length.
#[test]
fn a_scale_ramp_sets_the_count_and_the_base() {
    let scale = CloudScaleAnim {
        id: 1,
        times: vec![0.0, 1.0],
        scales: vec![2.0, 8.0],
    };
    let ramps = Ramps::build(1.0, 5.0, Some(&scale), None);
    assert_eq!(ramps.scales.len(), 61);
    assert_eq!(ramps.colours.len(), 61);
    assert_eq!(ramps.base_scale, 8.0);
    assert_eq!(ramps.time_scale, 60.0);
    // The grid's time is a running sum of 1/60, as the client's.
    assert!((ramps.at(0.5).1 - 5.0).abs() < 1e-5);
    assert!((ramps.at(10.0).1 - 8.0).abs() < 1e-5);
}

/// A colour ramp reads `b, g, r, a` keys as RGBA; without one the cloud
/// draws white.
#[test]
fn a_colour_ramp_is_rgba() {
    let colour = ColorAnim {
        id: 3,
        ticks: vec![0, 100_000],
        colours: vec![[10, 20, 30, 40], [10, 20, 30, 40]],
    };
    let ramps = Ramps::build(1.0, 1.0, None, Some(&colour));
    assert_eq!(ramps.at(0.25).0, [30, 20, 10, 40]);
    assert_eq!(Ramps::build(1.0, 1.0, None, None).at(0.25).0, [255; 4]);
}

/// The writers' index rounds to nearest, halves away from zero: `age * scale`
/// 1.5 reads entry 2 (not 1), for the colour and the size alike, clamped to
/// the last colour; with no size ramp the base size is the size.
#[test]
fn the_ramp_index_rounds_halves_up_for_colour_and_size() {
    let ramps = Ramps {
        colours: vec![[0; 4], [1; 4], [2; 4]],
        scales: vec![10.0, 20.0, 30.0],
        base_scale: 99.0,
        time_scale: 1.0,
    };
    assert_eq!(ramps.at(1.5), ([2; 4], 30.0));
    assert_eq!(ramps.at(1.49), ([1; 4], 20.0));
    assert_eq!(ramps.at(0.5), ([1; 4], 20.0));
    assert_eq!(ramps.at(40.0), ([2; 4], 30.0), "clamped to the last colour");
    let base = Ramps {
        scales: Vec::new(),
        ..ramps
    };
    assert_eq!(base.at(1.5), ([2; 4], 99.0), "no size ramp: the base size");
}

/// A sprite's size is its space's row length times the ramp's size: a row
/// `(3, 4, 0)` is length 5.
#[test]
fn the_sprite_size_scale_is_the_row_length() {
    let space = [
        [3.0, 4.0, 0.0, 7.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let (place, scale) = super::placing(Some(&space));
    assert_eq!(scale, 5.0);
    assert_eq!(place([1.0, 0.0, 0.0]), [10.0, 0.0, 0.0]);
    assert_eq!(super::placing(None).1, 1.0, "world space: 1");
}

/// The flip-book cell: `(age * fps rounded + start) % count`, then `start`
/// added again for the sheet cell. A count of `u32::MAX` must be read without
/// collecting its cells, a zero count is the plain quad, and on a 3x5 sheet the
/// cell's width comes from the columns and its height from the rows.
#[test]
fn a_flipbook_cell_rounds_wraps_and_adds_the_start_twice() {
    const LOWER_LEFT: [[f32; 2]; 4] = [[0.0, 0.5], [0.5, 0.5], [0.5, 1.0], [0.0, 1.0]];
    let (du, dv) = (1.0_f32 / 3.0, 1.0_f32 / 5.0);
    let (u, v) = (du * 2.0, dv * 2.0);
    let third_cell = [[u, v], [u + du, v], [u + du, v + dv], [u, v + dv]];
    // (columns, rows, start, count, age at 1 fps, texcoords)
    for (cols, rows, start, count, age, uvs) in [
        (2, 2, 0, 4, 1.5, LOWER_LEFT),
        (2, 2, 1, 3, 0.0, LOWER_LEFT),
        (2, 2, 1, u32::MAX, 0.0, LOWER_LEFT),
        (
            2,
            2,
            1,
            u32::MAX,
            3.0,
            [[0.5, 1.0], [1.0, 1.0], [1.0, 1.5], [0.5, 1.5]],
        ),
        (
            2,
            2,
            1,
            3,
            2.0,
            [[0.5, 0.0], [1.0, 0.0], [1.0, 0.5], [0.5, 0.5]],
        ),
        (2, 2, 1, 0, 5.0, super::QUAD_UVS),
        (3, 5, 1, 14, 6.0, third_cell),
    ] {
        let flip = FlipCells::new(cols, rows, start, count, 1.0);
        assert_eq!(
            flip.map(|f| f.at(age)),
            Some(uvs),
            "{cols}x{rows} from {start} of {count} at {age}"
        );
    }
}

/// Under flag `0x2000` the colour word is halved per channel:
/// `0xFF80FE02` (ARGB) becomes `0x7F407F01`.
#[test]
fn a_halved_sprite_halves_every_channel() {
    let sprite = super::Sprite {
        centre: [0.0; 3],
        size: 1.0,
        colour: [0x80, 0xFE, 0x02, 0xFF],
        uvs: super::QUAD_UVS,
        shape: super::SpriteShape::Triangle,
    };
    let halved = sprite.halved();
    assert_eq!(halved.colour, [0x40, 0x7F, 0x01, 0x7F]);
    let [r, g, b, a] = halved.colour.map(u32::from);
    assert_eq!(a << 24 | r << 16 | g << 8 | b, 0x7F40_7F01);
    assert_eq!(halved.size, sprite.size);
}

fn valid_cloud() -> CloudRecord {
    CloudRecord {
        flags: 0,
        transform_index: -1,
        material_index: 0,
        scale_anim_id: 0,
        scale: 1.0,
        unknown_14: 0,
        drag: 0.0,
        accel_a: [0.0; 3],
        accel_b: [0.0, 0.0, -1.0],
        lifetime: FileRange { min: 1.0, max: 1.0 },
        flipbook: None,
        emitter_count: 1,
        obstacle_count: 0,
    }
}

fn valid_emitter() -> EmitterRecord {
    let unit = FileRange { min: 1.0, max: 1.0 };
    EmitterRecord {
        unknown_00: [0; 16],
        action_point_index: 0,
        shape: EmitterShape::Sphere,
        raw_shape: 0,
        period: 0.1,
        spread: unit,
        base_velocity: [0.0; 3],
        emitter_velocity_scale: unit,
        speed: unit,
        random_velocity: unit,
        particle_mass: unit,
    }
}

fn source(cloud: CloudRecord, emitter: EmitterRecord) -> CloudSource {
    CloudSource {
        table: ParticleClouds {
            clouds: vec![cloud],
            emitters: vec![emitter],
            emitter_order: vec![EmitterOrder { cloud: 0, slot: 0 }],
            obstacles: Vec::new(),
        },
        looks: vec![CloudLook {
            state: PartDrawState::OPAQUE,
            stages: MaterialStages::default(),
            alpha_test: None,
            ramp_id: None,
        }],
        vis: VisObjectLists::default(),
    }
}

/// A cloud of one emitter that gives off ten particles a second.
pub(crate) fn one_cloud() -> CloudSource {
    source(valid_cloud(), valid_emitter())
}

/// [`one_cloud`] whose material's one texture is `file`.
pub(crate) fn one_cloud_of(file: u32) -> CloudSource {
    let mut source = one_cloud();
    source.looks[0].stages = MaterialStages::of_plain(crate::part_stages::PartStages {
        stages: Vec::new(),
        textures: vec![Some(file)],
        multi_pass: false,
        tfactor_halved: false,
        uv_anims: None,
        tfactor_track: None,
        later: Vec::new(),
    });
    source
}

fn built(source: &CloudSource, colours: &[ColorAnim]) -> usize {
    ModelCloud::build_all(std::slice::from_ref(source), colours, &[]).len()
}

fn bad_emitter(edit: impl FnOnce(&mut EmitterRecord)) -> CloudSource {
    let mut emitter = valid_emitter();
    edit(&mut emitter);
    source(valid_cloud(), emitter)
}

fn bad_cloud(edit: impl FnOnce(&mut CloudRecord)) -> CloudSource {
    let mut cloud = valid_cloud();
    edit(&mut cloud);
    source(cloud, valid_emitter())
}

/// The emitter add: `period > 0`. NaN fails the predicate too (the
/// client's `<= 0` lets it through; Eden refuses it).
#[test]
fn a_non_positive_or_nan_period_is_refused() {
    for period in [0.0, -0.5, f32::NAN] {
        assert_eq!(
            built(&bad_emitter(|e| e.period = period), &[]),
            0,
            "{period}"
        );
    }
}

/// A positive period too small to move the step's accumulator
/// (`0.1 - 1e-10 == 0.1` in f32) spawned forever; at `1e-9` about 8.6
/// million particles in one frame. Eden refuses `lifetime.max / period`
/// past its cap; the retail maximum (10 s over 1 ms) is accepted. Asserted on
/// the refusal, not by running the step.
///
/// Fails if the cap check is dropped.
#[test]
fn a_period_too_short_for_its_lifetime_is_refused() {
    let why = |lifetime_max: f32, period: f32| {
        let mut cloud = valid_cloud();
        cloud.lifetime.max = lifetime_max;
        let mut emitter = valid_emitter();
        emitter.period = period;
        super::refusal(&cloud, std::iter::once(&emitter), None)
    };
    let too_short = Some("emitter period too short for its lifetime");
    assert_eq!(why(1.0, 1e-10), too_short, "1e-10");
    assert_eq!(why(1.0, 1e-9), too_short, "1e-9");
    assert_eq!(why(10.0, 0.001), None, "the retail maximum");
}

/// The emitter add: particle mass `min > 0` (the reciprocal is the
/// particle's `inv_mass`).
#[test]
fn a_non_positive_or_nan_mass_is_refused() {
    for min in [0.0, -1.0, f32::NAN] {
        let source = bad_emitter(|e| e.particle_mass.min = min);
        assert_eq!(built(&source, &[]), 0, "{min}");
    }
}

/// Creating a cloud: lifetime `min > 0`; Eden also refuses a non-finite float
/// in either slot (the client lets NaN and +inf through).
#[test]
fn a_non_positive_or_non_finite_lifetime_is_refused() {
    for min in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let source = bad_cloud(|c| c.lifetime.min = min);
        assert_eq!(built(&source, &[]), 0, "{min}");
    }
    // The second float is the file's max: +inf would make particles immortal.
    for max in [f32::INFINITY, f32::NAN] {
        let source = bad_cloud(|c| c.lifetime.max = max);
        assert_eq!(built(&source, &[]), 0, "{max}");
    }
}

/// The model build: cloud `scale >= 0`; zero is allowed.
#[test]
fn a_negative_or_nan_cloud_scale_is_refused() {
    for scale in [-0.1, f32::NAN] {
        assert_eq!(built(&bad_cloud(|c| c.scale = scale), &[]), 0, "{scale}");
    }
    assert_eq!(built(&bad_cloud(|c| c.scale = 0.0), &[]), 1);
}

/// `Range2f` `max >= min` on the file's `{min, max}` pair, on every emitter
/// range and on the lifetime. The fixtures are chosen against a `max >= 0`
/// reading: `{2, 1}` is refused, `{-2, -1}` is accepted.
#[test]
fn a_range_with_max_below_min_is_refused() {
    let edits: [fn(&mut CloudRecord, &mut EmitterRecord, FileRange); 6] = [
        |_, e, r| e.spread = r,
        |_, e, r| e.emitter_velocity_scale = r,
        |_, e, r| e.speed = r,
        |_, e, r| e.random_velocity = r,
        |_, e, r| e.particle_mass = r,
        |c, _, r| c.lifetime = r,
    ];
    let case = |edit: fn(&mut CloudRecord, &mut EmitterRecord, FileRange), r| {
        let (mut c, mut e) = (valid_cloud(), valid_emitter());
        edit(&mut c, &mut e, r);
        built(&source(c, e), &[])
    };
    for (i, edit) in edits.into_iter().enumerate() {
        let r = |min, max| FileRange { min, max };
        // Mass and lifetime need `min > 0`; use a positive pair for them.
        let (below, equal) = (r(2.0, 1.0), r(2.0, 2.0));
        assert_eq!(case(edit, below), 0, "range {i} {{2, 1}}");
        assert_eq!(case(edit, r(2.0, f32::NAN)), 0, "range {i} NaN max");
        assert_eq!(case(edit, equal), 1, "range {i} {{2, 2}}");
        if i < 4 {
            assert_eq!(case(edit, r(-2.0, -1.0)), 1, "range {i} {{-2, -1}}");
        }
    }
}

/// The colour ramp requires at least one key: a linked ramp of 0 keys refuses
/// the cloud. One key is the client's single-colour path and builds.
#[test]
fn a_linked_colour_ramp_with_no_keys_is_refused() {
    let mut s = source(valid_cloud(), valid_emitter());
    s.looks[0].ramp_id = Some(3);
    let ramp = |keys: usize| ColorAnim {
        id: 3,
        ticks: vec![0; keys],
        colours: vec![[1, 2, 3, 4]; keys],
    };
    assert_eq!(built(&s, &[ramp(0)]), 0, "0 keys");
    assert_eq!(built(&s, &[ramp(1)]), 1, "1 key");
    assert_eq!(built(&s, &[ramp(2)]), 1, "2 keys");
    // An id that matches no ramp is the client's logged warning, not a refusal.
    assert_eq!(built(&s, &[]), 1);
}

/// The file stores the lifetime as `{min, max}`; the shipped path hands the
/// simulation `{min, max - min}` (`from_min_max`), so `{1.5, 2.0}` is a
/// width of 0.5, not 2.0.
#[test]
fn the_file_max_reaches_the_simulation_as_a_width() {
    let source = bad_cloud(|c| {
        c.lifetime = FileRange { min: 1.5, max: 2.0 };
    });
    let model = ModelCloud::build_all(&[source], &[], &[]);
    let lifetime = model.first().map(|m| m.params.lifetime);
    assert_eq!(
        lifetime,
        Some(eden_particles::Range2f {
            min: 1.5,
            range: 0.5
        })
    );
}

/// A viewer's mute holds an emitter off (no particle, reported off); the
/// curves sample the life evenly from age 0.
#[test]
fn a_muted_emitter_spawns_nothing_and_the_curves_span_the_life() {
    let model = ModelCloud::build_all(&[source(valid_cloud(), valid_emitter())], &[], &[]);
    let mut sims = CloudSims::new(&model, 1);
    sims.set_muted(&[true]);
    for _ in 0..10 {
        sims.advance(&model, None, (0.05, None), &[]);
    }
    assert_eq!(sims.particle_count(), 0);
    assert_eq!(sims.emitting(), [false]);
    sims.set_muted(&[]);
    for _ in 0..10 {
        sims.advance(&model, None, (0.05, None), &[]);
    }
    assert_ne!(sims.particle_count(), 0);
    assert_eq!(sims.emitting(), [true]);
    let cloud = model.first().expect("a cloud");
    assert_eq!(cloud.emitter_count(), 1);
    let curves = cloud.curves(8);
    assert_eq!((curves.colours.len(), curves.sizes.len()), (8, 8));
    let life = cloud.params.lifetime.min + cloud.params.lifetime.range;
    assert_eq!(curves.life, life);
}

/// A live edit: more rate spawns more, a bigger size draws bigger sprites,
/// life and drag reach the sim; no edit puts the authored values back.
#[test]
fn a_live_edit_changes_the_cloud_and_none_restores_it() {
    let model = ModelCloud::build_all(&[source(valid_cloud(), valid_emitter())], &[], &[]);
    let run = |edit: Option<CloudEdit>| {
        let mut sims = CloudSims::new(&model, 1);
        for _ in 0..10 {
            sims.apply_edits(&model, &[edit]);
            sims.advance(&model, None, (0.05, None), &[]);
        }
        sims
    };
    let plain = run(None);
    let edit = CloudEdit {
        life: 2.0,
        size: 3.0,
        rate: 4.0,
        spread: 1.0,
        drag: Some(0.25),
    };
    let edited = run(Some(edit));
    assert!(edited.particle_count() > plain.particle_count());
    let size = |s: &CloudSims| {
        let draws = s.draws(&model);
        draws
            .first()
            .and_then(|d| d.sprites.first())
            .map(|p| p.size)
    };
    let (a, b) = (
        size(&plain).expect("a sprite"),
        size(&edited).expect("a sprite"),
    );
    assert!((b - 3.0 * a).abs() < 1e-3 * a.abs().max(1.0), "{a} {b}");
    let (drag, (lo, hi)) = model.first().expect("a cloud").authored();
    let sim = edited.clouds.first().expect("a sim");
    assert_eq!(sim.params.drag, 0.25);
    assert_eq!(sim.params.lifetime.min, lo * 2.0);
    assert_eq!(
        sim.params.lifetime.min + sim.params.lifetime.range,
        hi * 2.0
    );
    let mut back = edited;
    back.apply_edits(&model, &[]);
    let sim = back.clouds.first().expect("a sim");
    assert_eq!((sim.params.drag, sim.params.lifetime.min), (drag, lo));
    assert!(CloudEdit::NONE.is_none() && !edit.is_none());
}

/// **THE CLOUD'S BOX HOLDS EVERY SPRITE IT DRAWS** (`CloudSims::bounds`, the
/// box a paused scattered emitter is tested by): each drawn sprite's centre,
/// grown by its size, lies inside, and an empty cloud has none. **Fails if**
/// the size is not added or a particle is skipped.
#[test]
fn the_cloud_box_holds_every_sprite() {
    let model = ModelCloud::build_all(&[source(valid_cloud(), valid_emitter())], &[], &[]);
    let mut sims = CloudSims::new(&model, 1);
    assert_eq!(sims.bounds(&model), None, "no particle yet");
    for _ in 0..10 {
        sims.advance(&model, None, (0.05, None), &[]);
    }
    let (lo, hi) = sims.bounds(&model).expect("particles spawned");
    let sprites: Vec<_> = sims
        .draws(&model)
        .into_iter()
        .flat_map(|d| d.sprites)
        .collect();
    assert_ne!(sprites.len(), 0, "sprites drawn");
    for s in sprites {
        for axis in 0..3 {
            assert!(
                lo[axis] <= s.centre[axis] - s.size.abs(),
                "{s:?} below {lo:?}"
            );
            assert!(
                hi[axis] >= s.centre[axis] + s.size.abs(),
                "{s:?} above {hi:?}"
            );
        }
    }
}

/// A cloud's reach is 1.5 times the LARGEST size of its ramp, whatever the
/// age of its particles, scaled as they are drawn: by its space and by a
/// viewer's edit.
///
/// Fails if the ramp's first size is taken for its largest, or the space's
/// scale is left out.
#[test]
fn a_cloud_reaches_one_and_a_half_times_its_largest_size() {
    let mut cloud = valid_cloud();
    cloud.scale_anim_id = 4;
    let ramp = CloudScaleAnim {
        id: 4,
        times: vec![0.0, 0.5, 1.0],
        scales: vec![2.0, 8.0, 4.0],
    };
    let model = ModelCloud::build_all(&[source(cloud, valid_emitter())], &[], &[ramp]);
    let mut sims = CloudSims::new(&model, 1);
    assert_eq!(sims.reach(&model, 0), 12.0, "in the world");
    assert_eq!(sims.reach(&model, 1), 0.0, "no such cloud");

    let twice = [
        [2.0, 0.0, 0.0, 100.0],
        [0.0, 2.0, 0.0, 0.0],
        [0.0, 0.0, 2.0, 0.0],
    ];
    let frames = super::CloudFrames {
        emitters: vec![vec![Some(eden_particles::EmitterTransform::IDENTITY)]],
        spaces: vec![Some(twice)],
    };
    for _ in 0..10 {
        sims.advance_framed(&model, None, (0.05, None), &frames);
    }
    let reach = |sims: &CloudSims| sims.draws(&model).first().map(|draw| draw.reach);
    assert_eq!(reach(&sims), Some(24.0), "in a space twice as large");
    let edit = CloudEdit {
        size: 3.0,
        ..CloudEdit::NONE
    };
    sims.apply_edits(&model, &[Some(edit)]);
    assert_eq!(reach(&sims), Some(72.0), "edited");
}

/// `motion(prev, now)` takes a point placed under `prev` to the same model
/// point placed under `now`, through the closed form (yaw times a uniform
/// scale) and the cofactor path (a shear). Catches a transposed inverse or a
/// dropped translation.
#[test]
fn motion_carries_a_placed_point_to_its_new_place() {
    let place = |m: &[[f32; 4]; 3], p: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
    };
    let yaw = |a: f32, s: f32, t: [f32; 3]| {
        let (sn, cs) = a.sin_cos();
        [
            [s * cs, -s * sn, 0.0, t[0]],
            [s * sn, s * cs, 0.0, t[1]],
            [0.0, 0.0, s, t[2]],
        ]
    };
    let sheared = [
        [1.0, 0.5, 0.0, 3.0],
        [0.0, 2.0, 0.0, -1.0],
        [0.0, 0.0, 1.5, 4.0],
    ];
    for (prev, now) in [
        (
            yaw(0.3, 1.05, [10.0, -4.0, 2.0]),
            yaw(1.2, 1.05, [40.0, 7.0, -3.0]),
        ),
        (sheared, yaw(-0.7, 0.9, [1.0, 2.0, 3.0])),
    ] {
        let m = super::motion(&prev, &now).expect("moved");
        let model = [1.5, -2.0, 0.75];
        let carried = place(&m.rows, place(&prev, model));
        let want = place(&now, model);
        for (c, w) in carried.iter().zip(want) {
            assert!((c - w).abs() < 1e-3, "{carried:?} vs {want:?}");
        }
    }
    let still = yaw(0.3, 1.0, [1.0, 1.0, 1.0]);
    assert!(
        super::motion(&still, &still).is_none(),
        "no motion, no carry"
    );
}

/// An emitter record's first 16 bytes: transform 5, local `(1, 2, -3)`.
fn anchored_emitter() -> EmitterRecord {
    let mut emitter = valid_emitter();
    let mut head = [0_u8; 16];
    head[..4].copy_from_slice(&5_u32.to_le_bytes());
    head[4..8].copy_from_slice(&1.0_f32.to_le_bytes());
    head[8..12].copy_from_slice(&2.0_f32.to_le_bytes());
    head[12..].copy_from_slice(&(-3.0_f32).to_le_bytes());
    emitter.unknown_00 = head;
    emitter
}

/// **A COMPOSITE'S EMITTER IS FRAMED BY ITS OWN POINT** (the combine's
/// cloud create): each part file's emitter takes the next
/// point after the skeleton's, in order across files, and its particles
/// spawn there, not at the skeleton point its file index names. **Fails
/// if** the binding is dropped (the particles spawn at point 0, the
/// origin) or the anchor is misread.
#[test]
fn a_composite_emitter_rides_its_own_point() {
    let files = [
        source(valid_cloud(), anchored_emitter()),
        source(valid_cloud(), anchored_emitter()),
    ];
    let mut model = ModelCloud::build_all(&files, &[], &[]);
    assert_eq!(
        model.iter().map(|c| c.frames.clone()).collect::<Vec<_>>(),
        [[0], [0]],
        "a model of one file keeps the file's index"
    );
    let points = ModelCloud::bind_own_points(&mut model, 3);
    assert_eq!(
        points,
        [super::EmitterAnchor {
            transform: 5,
            local: [1.0, 2.0, -3.0]
        }; 2]
    );
    assert_eq!(
        model.iter().map(|c| c.frames.clone()).collect::<Vec<_>>(),
        [[3], [4]]
    );
    // The skeleton's three points at the origin, then the two own points
    // far out on +x.
    let far = |x: f32| eden_particles::EmitterTransform {
        rows: [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    };
    let frames = [far(0.0), far(0.0), far(0.0), far(1000.0), far(2000.0)];
    let mut sims = CloudSims::new(&model, 1);
    for _ in 0..10 {
        sims.advance(&model, None, (0.05, None), &frames);
    }
    let draws = sims.draws(&model);
    assert_eq!(draws.len(), 2, "both clouds spawned");
    for draw in draws {
        let want = if draw.cloud == 0 { 1000.0 } else { 2000.0 };
        for sprite in draw.sprites {
            assert!(
                (sprite.centre[0] - want).abs() < 100.0,
                "cloud {} at {:?}",
                draw.cloud,
                sprite.centre
            );
        }
    }
}

/// A rotation about +z by `angle`, then a move to `at`.
fn turned(angle: f32, at: [f32; 3]) -> [[f32; 4]; 3] {
    let (s, c) = angle.sin_cos();
    [
        [c, -s, 0.0, at[0]],
        [s, c, 0.0, at[1]],
        [0.0, 0.0, 1.0, at[2]],
    ]
}

/// **THE SLOT RULE** (the cloud build, the action points):
/// a non-negative transform index draws under that slot and frames the emitter
/// against slot 0; a negative one uses the default slot for both. **Fails if**
/// the two slots are swapped or the negative case keeps slot 0.
#[test]
fn a_cloud_draws_under_its_index_and_restores_slot_zero() {
    let mut cloud = valid_cloud();
    cloud.transform_index = 1;
    let model = ModelCloud::build_all(&[source(cloud, valid_emitter())], &[], &[]);
    assert_eq!(
        model[0].slots(3),
        super::CloudSlots {
            draw: 1,
            restore: 0
        }
    );
    let model = ModelCloud::build_all(&[source(valid_cloud(), valid_emitter())], &[], &[]);
    assert_eq!(
        model[0].slots(3),
        super::CloudSlots {
            draw: 3,
            restore: 3
        }
    );
}

/// **THE TRANSFORM CHAIN** of a linked weapon's emitter: the emitter holds
/// `slot⁻¹ · bone · point`, and the cloud is drawn under its draw slot. Link
/// frame `L` (slot 0 before the bone loop), bone 0 turned by `θ` (`S0`), point
/// `(0, 10, 0)` on bone 0:
/// - draw slot 0 (index 0, written after the point): `L·S0 · L⁻¹ · L·S0·p` =
///   the point turned twice;
/// - draw slot 1 with a still bone 1 (`L·I`): `L · L⁻¹ · L·S0·p` = on the
///   point;
/// - draw = restore (a negative index): on the point.
///
/// **Fails if** the inverse is dropped (the link frame applied twice: the
/// emitter lands 100 units off along x) or the product order is swapped.
#[test]
fn the_emitter_is_drawn_at_draw_times_restore_inverse_times_point() {
    use eden_particles::EmitterTransform;
    let quarter = std::f32::consts::FRAC_PI_2;
    let link = turned(quarter, [100.0, 0.0, 0.0]);
    let bone = turned(quarter, [0.0; 3]);
    let local = turned(0.0, [0.0, 10.0, 0.0]);
    let point = EmitterTransform {
        rows: super::compose(&link, &super::compose(&bone, &local)),
    };
    let at = |m: EmitterTransform| [m.rows[0][3], m.rows[1][3], m.rows[2][3]];
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
    // On the point: link turns +y to -x, the bone once more to -y.
    assert!(near(at(point), [100.0, -10.0, 0.0]), "{:?}", at(point));

    let slot0 = super::compose(&link, &bone);
    let twice = super::emitter_in_slots(&slot0, &link, point);
    // A third quarter turn: -y to +x.
    assert!(near(at(twice), [110.0, 0.0, 0.0]), "{:?}", at(twice));

    let still = super::emitter_in_slots(&link, &link, point);
    assert!(near(at(still), at(point)), "{:?}", at(still));

    let same = super::emitter_in_slots(&slot0, &slot0, point);
    assert!(near(at(same), at(point)), "{:?}", at(same));
}

/// The bone loop has written a transform's slots before it, its
/// own after its points; an ancestor-only transform (bit 28) writes none.
/// **Fails if** a transform counts its own slot as written.
#[test]
fn a_transform_reaches_the_slots_written_before_it() {
    assert_eq!(
        super::slots_written_before([false, true, false, false]),
        [0, 1, 1, 2]
    );
}

/// **WHICH MATRIX IS `R`** (the action points),
/// over a two-slot palette with the root `L` in `slot_zero`, bone 0 turned
/// (`palette[0]`) and a still bone 1 (`palette[1]`):
/// - index 0, a point of transform 0 (no slot written yet): `R` = `L`;
/// - the same, a point of transform 1 (slot 0 written): `R` = `palette[0]`;
/// - index -1 (draw = restore = 2, past the palette): on the point;
/// - index 7, past the palette: still slot 0, `L⁻¹ · P`;
/// - shape 2: `world[draw] · R⁻¹ · P`.
///
/// **Fails if** `R` is always `slot_zero`, a past-palette draw slot puts a
/// non-negative cloud's emitter on its point, or shape 2 drops its space.
#[test]
fn the_restore_slot_is_the_root_until_written_and_slot_zero_past_the_palette() {
    use eden_particles::EmitterTransform;
    let quarter = std::f32::consts::FRAC_PI_2;
    let root = turned(0.0, [100.0, 0.0, 0.0]);
    let bone0 = turned(quarter, [100.0, 0.0, 0.0]);
    let bone1 = turned(0.0, [100.0, 50.0, 0.0]);
    let palette = [bone0, bone1];
    let point = EmitterTransform {
        rows: turned(0.0, [110.0, 0.0, 0.0]),
    };
    let at = |m: EmitterTransform| [m.rows[0][3], m.rows[1][3], m.rows[2][3]];
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
    let framed = |draw, restore, reached, vertices| {
        at(super::framed_emitter(
            point,
            super::CloudSlots { draw, restore },
            reached,
            &palette,
            &root,
            vertices,
        ))
    };
    // `L⁻¹ · P`: 10 along x.
    assert!(near(framed(0, 0, 0, false), [10.0, 0.0, 0.0]), "root");
    // `palette[0]⁻¹ · P`: x 10 turned back a quarter, -y.
    let written = framed(0, 0, 1, false);
    assert!(near(written, [0.0, -10.0, 0.0]), "written: {written:?}");
    assert!(
        near(framed(2, 2, 1, false), at(point)),
        "negative transform index"
    );
    let past = framed(7, 0, 0, false);
    assert!(near(past, [10.0, 0.0, 0.0]), "past the palette: {past:?}");
    // Shape 2 in `palette[1]`'s space: `bone1 · L⁻¹ · P`.
    let vertices = framed(1, 0, 0, true);
    assert!(near(vertices, [110.0, 50.0, 0.0]), "{vertices:?}");
}

/// **PARTICLES LIVE IN THEIR CLOUD'S SPACE** (the emitter transform
/// gets `R⁻¹ · point`, the particles are drawn under `world[draw]`): a cloud
/// whose space moves takes its live particles along; one in world space (a draw
/// slot no bone writes) leaves them where they were emitted. **Fails if** the
/// draw ignores the space (the sprites sit at the origin) or a world cloud is
/// carried (they jump to x≈5000).
#[test]
fn particles_move_with_their_cloud_space_and_world_ones_stay() {
    use super::CloudFrames;
    let model = ModelCloud::build_all(&[source(valid_cloud(), valid_emitter())], &[], &[]);
    let at = |x: f32| turned(0.0, [x, 0.0, 0.0]);
    let origin = eden_particles::EmitterTransform { rows: at(0.0) };
    let in_space = |x: f32| CloudFrames {
        emitters: vec![vec![Some(origin)]],
        spaces: vec![Some(at(x))],
    };
    let in_world = |x: f32| CloudFrames {
        emitters: vec![vec![Some(eden_particles::EmitterTransform { rows: at(x) })]],
        spaces: vec![None],
    };
    let centres = |sims: &CloudSims| -> Vec<f32> {
        sims.draws(&model)
            .iter()
            .flat_map(|d| d.sprites.iter().map(|s| s.centre[0]))
            .collect()
    };
    let cases: [CloudCase<'_>; 2] = [(&in_space, true, 5000.0), (&in_world, false, 1000.0)];
    for (frames, moved, want) in cases {
        let mut sims = CloudSims::new(&model, 1);
        for _ in 0..10 {
            sims.advance_framed(&model, None, (0.05, None), &frames(1000.0));
        }
        assert!(!centres(&sims).is_empty(), "spawned");
        // The space (or the emitter) jumps; no time passes.
        sims.advance_framed(&model, None, (0.0, None), &frames(5000.0));
        for x in centres(&sims) {
            assert!((x - want).abs() < 100.0, "moved {moved}: {x}");
        }
    }
}

/// **WHAT A CLOUD THAT TRAILS WOULD BE AT REST**: only one in world space has
/// its emitters' place told, wherever its particles are; its size at rest is
/// that of its box while it stands still, with sprites that grow.
///
/// Fails if `left_behind` answers for every cloud, or `size_at_rest` uses the
/// file's scale instead of the grown sprite's.
#[test]
fn a_trailing_cloud_tells_where_it_is_and_how_large_at_rest() {
    let mut cloud = valid_cloud();
    cloud.scale_anim_id = 1;
    let grows = CloudScaleAnim {
        id: 1,
        times: vec![0.0, 1.0],
        scales: vec![2.0, 8.0],
    };
    let model = ModelCloud::build_all(&[source(cloud, valid_emitter())], &[], &[grows]);
    let frames = |x: f32, space: Option<[[f32; 4]; 3]>| super::CloudFrames {
        emitters: vec![vec![Some(eden_particles::EmitterTransform {
            rows: turned(0.0, [x, 0.0, 0.0]),
        })]],
        spaces: vec![space],
    };
    let mut sims = CloudSims::new(&model, 1);
    let (mut sum, mut looks) = (0.0, 0.0);
    for step in 0..60 {
        sims.advance_framed(&model, None, (0.05, None), &frames(1000.0, None));
        if step >= 30 {
            let draws = sims.draws(&model);
            let centres = draws[0].sprites.iter().map(|s| s.centre);
            let (low, high) = super::box_of(centres).expect("particles");
            let side = |i: usize| high[i] - low[i] + 2.0 * draws[0].reach;
            sum += 0.5 * eden_math::v3::length([side(0), side(1), side(2)]);
            looks += 1.0;
        }
    }
    let (seen, told) = (sum / looks, model[0].size_at_rest());
    assert!(seen > 12.0 * 3.0_f32.sqrt(), "the largest sprite: {seen}");
    assert!((told / seen - 1.0).abs() < 0.05, "{told}, seen {seen}");

    sims.advance_framed(&model, None, (0.05, None), &frames(1500.0, None));
    let here = [1500.0, 0.0, 0.0];
    assert_eq!(sims.left_behind(&model, 0), Some((here, here)));
    let space = Some(turned(0.0, [0.0; 3]));
    sims.advance_framed(&model, None, (0.05, None), &frames(1500.0, space));
    assert_eq!(sims.left_behind(&model, 0), None, "it comes along");
}

/// **SLOT 0 NO BONE WRITES HOLDS THE ROOT**
/// (the model's world transform writes it before the bone loop): a
/// model whose every transform is ancestor-only draws its clouds under its
/// placement, not at the world origin; a later unwritten slot stays `None`.
///
/// Fails if `world_slot` answers the palette only.
#[test]
fn slot_zero_no_bone_writes_holds_the_root() {
    let root = [
        [1.0, 0.0, 0.0, 1000.0],
        [0.0, 1.0, 0.0, 2000.0],
        [0.0, 0.0, 1.0, 3000.0],
    ];
    assert_eq!(super::world_slot(0, &[], &root), Some(&root));
    assert_eq!(super::world_slot(1, &[], &root), None);
    let bone = [
        [1.0, 0.0, 0.0, 5.0],
        [0.0, 1.0, 0.0, 6.0],
        [0.0, 0.0, 1.0, 7.0],
    ];
    assert_eq!(super::world_slot(0, &[bone], &root), Some(&bone));
    // A shape-2 cloud's emitter goes to world through the same slot.
    let point = super::EmitterTransform { rows: root };
    let slots = super::CloudSlots {
        draw: 0,
        restore: 0,
    };
    let world = super::framed_emitter(point, slots, 0, &[], &root, true);
    assert_eq!(
        [world.rows[0][3], world.rows[1][3], world.rows[2][3]],
        [1000.0, 2000.0, 3000.0]
    );
}

/// Retail: the emitter-only condition auras (aura table row 23,
/// 24, 26, 27, 28) and the drop sparkle (23098), every transform
/// ancestor-only or not, draw their clouds in a space at their placement;
/// a geoset-less model's -1 cloud is drawn under slot 1, which no bone
/// writes (world space), and its emitters move with the placement.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored emitter_only_effects_draw_at_their_placement
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn emitter_only_effects_draw_at_their_placement() {
    use crate::agent_model::{AgentKind, AgentModel};
    use eden_assets::model::PoseMatrix;
    let Some((source, _archive)) = crate::agent_model::survey::open() else {
        return;
    };
    let root = PoseMatrix {
        rows: [
            [1.0, 0.0, 0.0, 1000.0],
            [0.0, 1.0, 0.0, 2000.0],
            [0.0, 0.0, 1.0, 3000.0],
        ],
    };
    for file in [15262_u32, 8393, 8398, 8403, 8406, 23098] {
        let model = AgentModel::load(
            &source,
            &AgentKind::Npc {
                model_file_id: file,
            },
        )
        .expect("loads");
        let frames = model
            .cloud_frames_at(0, root, &root.rows)
            .expect("cloud frames");
        let origin = PoseMatrix::IDENTITY;
        let at_origin = model
            .cloud_frames_at(0, origin, &origin.rows)
            .expect("cloud frames");
        assert!(!frames.spaces.is_empty(), "{file}: clouds");
        let clouds = frames.spaces.iter().zip(&frames.emitters);
        for (cloud, (space, emitters)) in clouds.enumerate() {
            let Some(m) = space else {
                // World space: each emitter sits where the placement moved it.
                let pairs = emitters.iter().zip(&at_origin.emitters[cloud]);
                let mut checked = 0_usize;
                for (here, there) in pairs {
                    let (Some(here), Some(there)) = (here, there) else {
                        continue;
                    };
                    for (r, want) in [1000.0_f32, 2000.0, 3000.0].into_iter().enumerate() {
                        let moved = here.rows[r][3] - there.rows[r][3];
                        assert!((moved - want).abs() < 0.01, "{file}: {moved} vs {want}");
                    }
                    checked += 1;
                }
                assert!(checked > 0, "{file}: a world-space cloud with no emitter");
                continue;
            };
            assert_eq!(
                [m[0][3], m[1][3], m[2][3]],
                [1000.0, 2000.0, 3000.0],
                "{file}"
            );
        }
    }
}

/// **a model with no cloud still latches its kind-3 points**
/// (the visibility-track animate runs on any instance with tracks; the lightning animate
/// reads the latch). Instances with no clouds are given one lightning file's
/// lists: a track hiding point 2 turns it off and only it, and the next
/// segment turns it back on. **Fails if** the gates are sized by cloud files
/// only (the point stays on), or another point is touched.
#[test]
fn a_model_with_no_cloud_still_latches_its_points() {
    use eden_assets::animation::vis::{VisObject, VisTracks};
    // Gate 1, parity 0, keys [0, 1000]: segment 0 hides, segment 1 shows.
    // Gate 1's latch bit stays set (there is no track 1). A track gated by
    // its own bit (gate 0 here) never shows again once hidden:
    // the track animate tests `latch >> gate & 1` first.
    let mut bytes = 1u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&1000i32.to_le_bytes());
    let tracks = VisTracks::parse(&bytes, 1).expect("parses");
    let lists = [VisObjectLists {
        lists: vec![vec![VisObject {
            raw_kind: 3,
            index: 2,
        }]],
    }];
    let mut sims = CloudSims::new(&[], 7);
    assert!(sims.point_enabled(2), "built enabled");
    let at = |tick| super::VisFrame {
        tracks: &tracks,
        lists: &lists,
        tick,
    };
    sims.advance(&[], Some(at(0)), (0.01, None), &[]);
    assert!(!sims.point_enabled(2), "hidden in segment 0");
    assert!(sims.point_enabled(1), "another point untouched");
    sims.advance(&[], Some(at(1000)), (0.01, None), &[]);
    assert!(sims.point_enabled(2), "shown in segment 1");
}
