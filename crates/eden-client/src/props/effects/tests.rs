use eden_assets::model::PoseMatrix;
use eden_particles::MsvcRand;

use super::{EffectInstance, Footprint};
use crate::agent_model::clouds::CloudSims;
use crate::props::animation::tests::archive_source;

fn at(x: f32, y: f32, keep: Option<f32>) -> EffectInstance {
    let mut root = PoseMatrix::IDENTITY;
    root.rows[0][3] = x;
    root.rows[1][3] = y;
    root.rows[2][3] = -500.0;
    EffectInstance {
        model: 0,
        model_id: 0,
        prop_index: 0,
        root,
        playback: None,
        flags: eden_assets::model::PROP_DEFAULT_FLAGS,
        clouds: CloudSims::new(&[], 0),
        bolts: Vec::new(),
        rng: MsvcRand::new(1),
        cloths: Vec::new(),
        keep,
        live: keep.is_none(),
        chunk: None,
        boxes: Vec::new(),
        shown: keep.is_none(),
        pose: None,
        off: 0,
        clouds_off: 0,
        bolts_off: 0,
        sequence: 0,
        sound_windows: Vec::new(),
        ambient_started: false,
        cloth_steps: 0,
        cloth_fed: None,
        held_dry: false,
    }
}

/// **A steady clock steps every instance by the frame's own
/// `dt`; a map's steps by the props' jitter.** Over seven frames (the
/// jitter table's length) and three prop indices, the steady step is
/// always `seconds_to_ticks(dt)` and the default one is `frame_ticks`,
/// which differs from it on some frame. Fails under: `ticks` ignoring
/// `steady` (the jittered step), or the map path losing its jitter.
#[test]
fn a_steady_clock_steps_unjittered_and_a_maps_keeps_its_jitter() {
    use super::PropEffects;
    use crate::props::animation::frame_ticks;
    use eden_particles::clock::seconds_to_ticks;
    let dt = 1.0 / 60.0;
    let plain = i32::try_from(seconds_to_ticks(dt)).expect("a frame's ticks");
    let steady = PropEffects::default().with_steady_clock();
    let map = PropEffects::default();
    let mut jittered = false;
    for frame in 0..7_u64 {
        for prop in [0_usize, 3, 11] {
            assert_eq!(
                steady.ticks(dt, frame, prop),
                plain,
                "frame {frame} prop {prop}"
            );
            let map_ticks = map.ticks(dt, frame, prop);
            assert_eq!(map_ticks, frame_ticks(dt, frame, prop));
            jittered |= map_ticks != plain;
        }
    }
    assert!(jittered, "the map path keeps its jitter");
}

/// **A KIND SWITCHES PER PROP AND FOR EVERY PROP** — `set_prop_effect` sets
/// only that prop's instances (0 for a prop with none); `set_kind` flips the
/// viewer-wide switch and back; nothing is switched off by default. Fails on a
/// switch leaking to another prop or kind, or a default that hides.
#[test]
fn a_kind_switches_per_prop_and_for_every_prop() {
    use super::{EffectKind, PropEffects};
    let mut effects = PropEffects::default();
    effects.instances.push(at(0.0, 0.0, None));
    assert!(effects.kind_on(EffectKind::Particles) && effects.kind_on(EffectKind::Bolts));
    assert_eq!(effects.set_prop_effect(0, EffectKind::Bolts, false), 1);
    assert_eq!(effects.set_prop_effect(7, EffectKind::Bolts, false), 0);
    assert_eq!(effects.instances[0].off, EffectKind::Bolts.bit());
    assert_eq!(effects.set_prop_effect(0, EffectKind::Bolts, true), 1);
    assert_eq!(effects.instances[0].off, 0);
    effects.set_kind(EffectKind::Particles, false);
    assert!(!effects.kind_on(EffectKind::Particles) && effects.kind_on(EffectKind::Bolts));
    effects.set_kind(EffectKind::Particles, true);
    assert!(effects.kind_on(EffectKind::Particles));
}

/// **A PROP'S SOUNDS SWITCH AS ONE** -- the sounds kind has its own bit;
/// `set_prop_effect(.., Sounds, ..)` sets only it and back; a per-item switch
/// of sounds sets nothing; `take_sounds` of an instance whose model is missing
/// starts nothing. Fails on the sounds bit shared with another kind, or an item
/// mask written for sounds.
#[test]
fn a_props_sounds_switch_as_one() {
    use super::{EffectKind, PropEffects};
    let mut effects = PropEffects::default();
    effects.instances.push(at(0.0, 0.0, None));
    let bits = [EffectKind::Particles, EffectKind::Bolts, EffectKind::Sounds].map(EffectKind::bit);
    assert_eq!(bits[0] & bits[2], 0);
    assert_eq!(bits[1] & bits[2], 0);
    assert_eq!(effects.set_prop_effect(0, EffectKind::Sounds, false), 1);
    assert_eq!(effects.instances[0].off, EffectKind::Sounds.bit());
    assert_eq!(
        effects.set_prop_effect_item(0, (EffectKind::Sounds, 0), false),
        0
    );
    assert_eq!(
        effects.instances[0].clouds_off | effects.instances[0].bolts_off,
        0
    );
    assert_eq!(effects.set_prop_effect(0, EffectKind::Sounds, true), 1);
    assert_eq!(effects.instances[0].off, 0);
    effects.set_kind(EffectKind::Sounds, false);
    assert!(!effects.kind_on(EffectKind::Sounds) && effects.kind_on(EffectKind::Particles));
    effects.set_kind(EffectKind::Sounds, true);
    let sounds = effects.take_sounds(&[(0, 0, 0, 1_000)], |_| true, |_| true);
    assert!(sounds.is_empty(), "{sounds:?}");
}

/// **ONE ITEM SWITCHES ALONE** -- `set_prop_effect_item` sets only that item's
/// bit of that kind's mask on that prop's instances (0 for another prop, 0 for
/// an index past 63) and back; `item_on` reads it, every item on by default.
/// Fails on a bit leaking to the other kind or a neighbour index, or an index
/// past the mask wrapping.
#[test]
fn one_item_switches_alone() {
    use super::{EffectKind, PropEffects, item_on};
    let mut effects = PropEffects::default();
    effects.instances.push(at(0.0, 0.0, None));
    assert!((0..64).all(|i| item_on(0, i)) && item_on(0, 64));
    assert_eq!(
        effects.set_prop_effect_item(0, (EffectKind::Bolts, 3), false),
        1
    );
    assert_eq!(
        effects.set_prop_effect_item(7, (EffectKind::Bolts, 3), false),
        0
    );
    assert_eq!(
        effects.set_prop_effect_item(0, (EffectKind::Bolts, 64), false),
        0
    );
    assert_eq!(effects.instances[0].bolts_off, 1 << 3);
    assert_eq!(effects.instances[0].clouds_off, 0);
    assert!(!item_on(effects.instances[0].bolts_off, 3));
    assert!(item_on(effects.instances[0].bolts_off, 2));
    assert_eq!(
        effects.set_prop_effect_item(0, (EffectKind::Particles, 0), false),
        1
    );
    assert_eq!(effects.instances[0].clouds_off, 1);
    assert_eq!(
        effects.set_prop_effect_item(0, (EffectKind::Bolts, 3), true),
        1
    );
    assert_eq!(effects.instances[0].bolts_off, 0);
    assert_eq!(effects.instances[0].off, 0);
}

/// Whether an emitter at `(300, 300)` filed under `chunk`, with no
/// particles, is in a view whose footprint is the triangle
/// `(0, 0) (1000, 0) (0, 1000)`.
fn in_triangle(chunk: Option<[f32; 4]>) -> bool {
    let mut instance = at(300.0, 300.0, Some(1500.0));
    instance.chunk = chunk;
    let view = Footprint::from_points(vec![[0.0, 0.0], [1000.0, 0.0], [0.0, 1000.0]]);
    instance.in_view(Some(&view))
}

/// **A SCATTERED EMITTER IS IN VIEW BY ITS CHUNK**, not by its placement point:
/// a chunk that meets the footprint is in even with the point outside it, one
/// beside it is out though the point is inside; a placed prop (no chunk), and
/// any instance with no view, is in. **Fails if** the point is tested, the
/// chunk is ignored, or a placed prop is culled.
#[test]
fn a_scattered_emitter_is_in_view_by_its_chunk() {
    assert!(
        in_triangle(Some([900.0, -100.0, 1100.0, 100.0])),
        "chunk meets"
    );
    assert!(
        !in_triangle(Some([600.0, 600.0, 800.0, 800.0])),
        "chunk beside"
    );
    assert!(
        !in_triangle(Some([-300.0, -300.0, -100.0, -100.0])),
        "chunk behind"
    );
    assert!(in_triangle(None), "a placed prop");
    let mut instance = at(300.0, 300.0, Some(1500.0));
    instance.chunk = Some([-300.0, -300.0, -100.0, -100.0]);
    assert!(instance.in_view(None), "no view");
}

/// A scattered emitter exists only inside its keep radius, measured in
/// x and y (the game's up is -Z, so height never takes it out); a placed prop
/// (no keep) always, and every instance before an eye is set.
/// **Fails if** the distance is 3-D, the comparison is inverted or takes the
/// radius itself, a zero or negative keep holds one, or a placed prop is culled.
#[test]
fn a_scattered_emitter_exists_only_inside_its_keep_radius() {
    let kept = at(1000.0, 0.0, Some(1500.0));
    assert!(
        kept.kept(Some([0.0, 0.0, -9000.0])),
        "height does not count"
    );
    assert!(!kept.kept(Some([-600.0, 0.0, 0.0])), "1600 away");
    assert!(kept.kept(None), "no eye yet");
    assert!(at(1e6, 0.0, None).kept(Some([0.0; 3])), "a placed prop");
    // 900 x 1200 is 1500 away: on the radius is out, as `hypot(..) < keep` was.
    assert!(
        !at(900.0, 1200.0, Some(1500.0)).kept(Some([0.0; 3])),
        "on the radius"
    );
    assert!(
        at(900.0, 1199.0, Some(1500.0)).kept(Some([0.0; 3])),
        "just inside"
    );
    assert!(
        !at(0.0, 0.0, Some(0.0)).kept(Some([0.0; 3])),
        "keep 0: never"
    );
    assert!(
        !at(0.0, 0.0, Some(-5.0)).kept(Some([0.0; 3])),
        "negative keep: never"
    );
}

/// The triage map (Gadd's): placed effect props and scattered emitters.
const TRIAGE_MAP: u32 = 287_493;
/// The view's orbit focus over Gadd's,
/// 1536 units from its eye: the keep radii are measured about it.
const TRIAGE_EYE: [f32; 3] = [-9_612.115, -19_262.91, -2_760.249_3];
/// Frames advanced, and every how many the draws are compared.
const FRAMES: usize = 240;
const COMPARE_EVERY: usize = 30;

/// **Retail: a static-pose model's kept pose draws the same bits as
/// composing it every frame** (`pose_is_static`, `InstancePose`). Gadd's
/// placed effect props and scattered emitters advance 240 frames twice,
/// once with the kept pose and once with every model treated as moving;
/// every 30th frame's sprites and ribbons must print identically (`{:?}`
/// round-trips an `f32`). Fails if a kept pose differs from the composed one
/// (another root or tick, a palette dropped), if one model's vis tracks reach
/// another's instances, or if no static model is near the eye, so the
/// comparison measured nothing. Not caught here: a moving model judged
/// static. Skipped without the archive unless `EDEN_REQUIRE_GAME_DAT=1`.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
fn retail_a_kept_static_pose_draws_the_bits_a_composed_one_does() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let Some(source) = archive_source() else {
        return;
    };
    let props = crate::map_content::geometry::load_props(
        &source,
        TRIAGE_MAP,
        crate::map_content::geometry::PropPolicy::default(),
    );
    let Some(tables) = crate::map_content::foliage::tables_beside(&path) else {
        crate::retail_dat::skip("no foliage tables in the Gw.exe beside the archive");
        return;
    };
    let foliage = crate::map_content::foliage::draw::load_map_foliage_models(
        &source,
        TRIAGE_MAP,
        crate::map_content::foliage::draw::FoliagePolicy::default(),
        Some(&tables),
    );
    let mut kept = props.effects().clone();
    kept.extend(foliage.effects().clone());
    let static_shown = kept
        .instances
        .iter()
        .filter(|i| kept.static_pose.get(i.model).copied().unwrap_or(false))
        .filter(|i| i.kept(Some(TRIAGE_EYE)))
        .count();
    println!(
        "{} instances, {} models ({} static), {static_shown} static instances in keep",
        kept.instance_count(),
        kept.models.len(),
        kept.static_pose.iter().filter(|s| **s).count()
    );
    assert!(static_shown > 0, "no static-pose instance near the eye");
    let mut composed = kept.clone();
    composed.static_pose.fill(false);
    for effects in [&mut kept, &mut composed] {
        effects.set_eye(TRIAGE_EYE);
    }
    for frame in 1..=FRAMES {
        let dt = 1.0 / 60.0;
        kept.advance(dt);
        composed.advance(dt);
        if frame % COMPARE_EVERY == 0 {
            assert_eq!(
                format!("{:?}", kept.draws(TRIAGE_EYE)),
                format!("{:?}", composed.draws(TRIAGE_EYE)),
                "frame {frame}"
            );
        }
    }
}

/// **[`super::PropEffects::for_each_item`] visits exactly
/// the items [`super::PropEffects::draws`] lists, in its order**: the
/// triage map's props (clouds, scatter and lightning) advanced 240
/// frames, compared every 30, each item as (model, kind, index, its
/// sprites or ribbons). From the second comparison one drawing prop has
/// its particles off, another its first drawn cloud, and a third is
/// hidden (`shown` false), so every filter decides something.
///
/// Fails when the visitor's instance, kind or item filters drift from
/// `draws`' (a hidden instance, a switched-off kind or item, an empty item
/// kept), when its order does (bolts before clouds), or if no cloud sprite
/// was ever drawn, so the comparison measured nothing. Skipped without the
/// archive unless `EDEN_REQUIRE_GAME_DAT=1`.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
fn retail_the_visitor_visits_what_draws_lists() {
    let Some(source) = archive_source() else {
        return;
    };
    let props = crate::map_content::geometry::load_props(
        &source,
        TRIAGE_MAP,
        crate::map_content::geometry::PropPolicy::default(),
    );
    let mut effects = props.effects().clone();
    effects.set_eye(TRIAGE_EYE);
    let (mut sprites, mut ribbons) = (0_usize, 0_usize);
    let mut hidden = None;
    for frame in 1..=FRAMES {
        effects.advance(1.0 / 60.0);
        if frame % COMPARE_EVERY != 0 {
            continue;
        }
        if frame == 2 * COMPARE_EVERY {
            let drawing: Vec<(usize, usize)> = effects
                .draws(TRIAGE_EYE)
                .iter()
                .filter_map(|draw| Some((draw.prop_index, draw.clouds.first()?.cloud)))
                .collect();
            let mut props: Vec<(usize, usize)> = Vec::new();
            for entry in drawing {
                if props.iter().all(|(prop, _)| *prop != entry.0) {
                    props.push(entry);
                }
            }
            let [(off, _), (item, cloud), (hide, _), ..] = props[..] else {
                panic!("fewer than three props draw clouds: {props:?}");
            };
            assert!(effects.set_prop_effect(off, super::EffectKind::Particles, false) > 0);
            assert!(
                effects.set_prop_effect_item(item, (super::EffectKind::Particles, cloud), false)
                    > 0
            );
            hidden = Some(hide);
        }
        for instance in &mut effects.instances {
            if Some(instance.prop_index) == hidden {
                instance.shown = false;
            }
        }
        let listed: Vec<String> = effects
            .draws(TRIAGE_EYE)
            .iter()
            .flat_map(|draw| {
                let clouds = draw.clouds.iter().map(|cloud| {
                    format!("{} cloud {} {:?}", draw.model, cloud.cloud, cloud.sprites)
                });
                let bolts = draw.bolts.iter().map(|(index, triangles)| {
                    format!("{} bolts {index} {triangles:?}", draw.model)
                });
                clouds.chain(bolts).collect::<Vec<_>>()
            })
            .collect();
        let mut visited = Vec::new();
        effects.for_each_item(TRIAGE_EYE, &mut |item| match item {
            super::EffectItem::Cloud {
                model,
                cloud,
                sprites: drawn,
                ..
            } => {
                let drawn: Vec<_> = drawn.collect();
                sprites += drawn.len();
                visited.push(format!("{model} cloud {cloud} {drawn:?}"));
            }
            super::EffectItem::Bolts {
                model,
                lightning,
                triangles,
            } => {
                ribbons += triangles.len();
                visited.push(format!("{model} bolts {lightning} {triangles:?}"));
            }
        });
        assert_eq!(visited, listed, "frame {frame}");
    }
    println!("{sprites} sprites, {ribbons} ribbon vertices compared");
    assert!(sprites > 0, "no cloud sprite drawn: nothing compared");
}

/// The visitor says of each cloud whether the map scatters it, and how far it
/// reaches.
///
/// Fails when `keep.is_none()` stands for `keep.is_some()`.
#[test]
fn the_visitor_tells_scattered_clouds_from_placed_ones() {
    use super::{EffectItem, PropEffects};
    let source = crate::agent_model::clouds::tests::one_cloud();
    let model = crate::agent_model::AgentModel::of_clouds(vec![source]);
    let burning = |keep| {
        let mut instance = at(100.0, 200.0, keep);
        instance.clouds = CloudSims::new(model.clouds(), 1);
        for _ in 0..10 {
            instance
                .clouds
                .advance(model.clouds(), None, (0.05, None), &[]);
        }
        instance.shown = true;
        instance
    };
    let instances = vec![burning(None), burning(Some(1500.0))];
    let effects = PropEffects {
        instances,
        models: vec![std::sync::Arc::new(model)],
        ..PropEffects::default()
    };
    let mut seen = Vec::new();
    effects.for_each_item([0.0; 3], &mut |item| {
        if let EffectItem::Cloud {
            scattered,
            reach,
            mut sprites,
            ..
        } = item
        {
            assert!(sprites.next().is_some(), "live particles");
            seen.push((scattered, reach.to_bits()));
        }
    });
    let reach = 1.5_f32.to_bits();
    assert_eq!(seen, [(false, reach), (true, reach)]);
}

/// **A SCATTERED CLOUD'S KEPT BOX IS ITS PARTICLES' OWN, STEPPED OR PAUSED**:
/// after every frame it equals the box walked afresh, a paused emitter's
/// particles stay as they were, and what the visitor hands out holds each
/// sprite out to 1.5 sizes. One whose chunk is out of view but whose sprites
/// are in it keeps running. A placed prop has no box.
///
/// Fails when `keep_boxes` is not called, or is called before the step.
#[test]
fn a_scattered_clouds_box_is_kept_while_it_pauses() {
    use super::{EffectItem, PropEffects};
    let source = crate::agent_model::clouds::tests::one_cloud();
    let model = std::sync::Arc::new(crate::agent_model::AgentModel::of_clouds(vec![source]));
    let emitter = |keep, chunk| {
        let mut instance = at(0.0, 0.0, keep);
        instance.clouds = CloudSims::new(model.clouds(), 1);
        instance.chunk = chunk;
        instance
    };
    let away = Some([5000.0, 5000.0, 5100.0, 5100.0]);
    let mut effects = PropEffects {
        instances: vec![
            emitter(Some(1.0e6), Some([-10.0, -10.0, 10.0, 10.0])),
            emitter(None, None),
        ],
        static_pose: vec![false],
        models: vec![std::sync::Arc::clone(&model)],
        ..PropEffects::default()
    };
    effects.set_eye([0.0; 3]);
    let around = |x: f32| {
        Footprint::from_points(vec![
            [x - 100.0, -100.0],
            [x + 100.0, -100.0],
            [x + 100.0, 100.0],
            [x - 100.0, 100.0],
        ])
    };
    let (here, elsewhere) = (around(0.0), around(3000.0));
    let mut alive = 0;
    let mut step = |effects: &mut PropEffects, view: &Footprint, shown: bool| {
        effects.advance_in(0.05, Some(view), &|_| true);
        let instance = &effects.instances[0];
        assert_eq!(instance.shown, shown);
        assert_eq!(
            instance.boxes,
            [instance.clouds.cloud_bounds(model.clouds(), 0)]
        );
        alive = instance.clouds.particle_count();
        alive
    };
    for _ in 0..10 {
        step(&mut effects, &here, true);
    }
    let count = step(&mut effects, &here, true);
    assert!(count > 0, "live particles");
    for _ in 0..3 {
        assert_eq!(step(&mut effects, &elsewhere, false), count, "paused");
    }
    // Its chunk away, its sprites in view.
    effects.instances[0].chunk = away;
    step(&mut effects, &here, true);
    let mut boxes = Vec::new();
    effects.for_each_item([0.0; 3], &mut |item| {
        let EffectItem::Cloud {
            scattered,
            bounds,
            sprites,
            ..
        } = item
        else {
            return;
        };
        if let Some((low, high)) = bounds {
            for sprite in sprites {
                let reach = 1.5 * sprite.size.abs();
                for ((c, l), h) in sprite.centre.iter().zip(low).zip(high) {
                    assert!(l <= c - reach && c + reach <= h, "{sprite:?}");
                }
            }
        }
        boxes.push((scattered, bounds.is_some()));
    });
    assert_eq!(boxes, [(true, true), (false, false)]);
}

/// Shared wind: off, the cloth force is the map's own bit for bit, frame after
/// frame; on at cross-fade 1 it runs along the heading while the map's own
/// clock keeps advancing underneath, so turning the weather off resumes the
/// client's wobble exactly where it would have been. Fails on the off path
/// recomputed through `cloth_force`, or the map's clock paused while on.
#[test]
fn the_cloth_takes_the_shared_wind_only_while_the_weather_shows_one() {
    use super::PropEffects;
    use crate::map_content::wind::MapWind;
    use crate::weather::wind::WindClock;
    use crate::weather::{WeatherFrame, Wind};
    let record = eden_assets::map::sky::WindRecord {
        azimuth: 1.0,
        elevation: 0.2,
        blend: 0.3,
        force: 200.0,
    };
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    let dt = 1.0 / 60.0;
    let mut reference = MapWind::new(Some(record));
    let mut effects = PropEffects {
        wind: MapWind::new(Some(record)),
        ..PropEffects::default()
    };
    effects.set_eye([100.0, 200.0, 0.0]);
    for _ in 0..5 {
        effects.advance(dt);
        assert_eq!(bits(effects.wind_force()), bits(reference.advance(dt)));
    }
    let frame = WeatherFrame {
        condition: Some(0),
        intensity: 1.0,
        wind: Wind {
            heading_degrees: 30.0,
            camera_relative: false,
            strength: 1.0,
        },
        ..WeatherFrame::CLEAR
    };
    let shared = WindClock::default()
        .step(0.0, &frame, effects.client_wind())
        .expect("a condition shows");
    effects.set_shared_wind(Some(shared));
    for _ in 0..5 {
        effects.advance(dt);
        reference.advance(dt);
    }
    let f = effects.wind_force();
    let cross = f[0] * shared.dir[1] - f[1] * shared.dir[0];
    let along = f[0] * shared.dir[0] + f[1] * shared.dir[1];
    assert!(cross.abs() < 1e-2 && along > 200.0, "{f:?}");
    effects.set_shared_wind(None);
    effects.advance(dt);
    assert_eq!(bits(effects.wind_force()), bits(reference.advance(dt)));
}

/// A bone-less skeleton chunk with two sequences and two placed sounds: name
/// 0 at time 0 of sequence 0, and name 1 filed past the last sequence (an
/// ambient one) at `(10, 20, -30)` with radius word 700.
pub(crate) fn ambient_skeleton() -> Vec<u8> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..0x1c].copy_from_slice(&2_u32.to_le_bytes());
    c[0x40..0x44].copy_from_slice(&2_u32.to_le_bytes());
    for (id, start, end) in [(1_u32, 0_i32, 1000_i32), (2, 2000, 3000)] {
        c.push(0);
        c.extend_from_slice(&id.to_le_bytes());
        c.extend_from_slice(&start.to_le_bytes());
        c.extend_from_slice(&end.to_le_bytes());
        c.extend_from_slice(&[0, 0]);
        c.extend_from_slice(&0_u32.to_le_bytes());
        c.extend_from_slice(&0.0_f32.to_le_bytes());
    }
    for sequence in [0_u32, 0x1_0000] {
        c.extend_from_slice(&sequence.to_le_bytes());
    }
    for (name, param, position) in [(0_u32, 0.0_f32, [0_i16; 3]), (1, 700.0, [10, 20, -30])] {
        c.extend_from_slice(&0_i32.to_le_bytes());
        c.extend_from_slice(&name.to_le_bytes());
        c.extend_from_slice(&param.to_le_bytes());
        for v in position {
            c.extend_from_slice(&v.to_le_bytes());
        }
    }
    c
}

/// **A PLACED PROP'S AMBIENT SOUNDS START ONCE, LOOPING, IN VIEW OR NOT** -- a
/// prop whose model files a sound past its last sequence hands it out on the
/// first `start_ambient_sounds` with flags `0x811`, its file, radius word and
/// position under the prop's root, though the prop is out of view and no clock
/// moved; never again after, nor among the sequence sounds; a scattered prop
/// (keep radius) starts none; a prop with its sounds switched off starts it
/// once switched on. Fails on: Ambient sounds dropped (filed under no sequence
/// the clock plays), replayed every frame, gated on view, or played with the
/// sequence sounds' flags.
#[test]
fn a_placed_props_ambient_sounds_start_once_looping_in_view_or_not() {
    use super::{AMBIENT_SOUND_FLAGS, EffectKind, PropEffects};
    let model = crate::agent_model::AgentModel::skeleton_with_sounds(
        ambient_skeleton().into(),
        vec![Some(500), Some(777)],
    );
    assert!(model.has_placed_sounds());
    let mut effects = PropEffects::default();
    effects.models.push(std::sync::Arc::new(model));
    let mut placed = at(100.0, 200.0, None);
    placed.shown = false;
    let mut scattered = at(0.0, 0.0, Some(1500.0));
    scattered.prop_index = 1;
    scattered.shown = true;
    let mut off = at(-100.0, 0.0, None);
    off.prop_index = 2;
    off.shown = false;
    effects.instances.extend([placed, scattered, off]);
    assert_eq!(effects.set_prop_effect(2, EffectKind::Sounds, false), 1);
    let (sounds, stops) = effects.start_ambient_sounds();
    assert_eq!(sounds.len(), 1, "{sounds:?}");
    assert_eq!(stops, []);
    let s = sounds[0];
    assert_eq!(
        (s.prop_index, s.file, s.flags),
        (0, 777, AMBIENT_SOUND_FLAGS)
    );
    assert_eq!(s.param.to_bits(), 700.0_f32.to_bits());
    assert_eq!(
        s.position.map(f32::to_bits),
        [110.0_f32, 220.0, -530.0].map(f32::to_bits)
    );
    assert_eq!(
        effects.start_ambient_sounds(),
        (Vec::new(), Vec::new()),
        "once"
    );
    assert!(
        effects.take_sounds(&[], |_| false, |_| false).is_empty(),
        "not a sequence's"
    );
    assert_eq!(effects.set_prop_effect(2, EffectKind::Sounds, true), 1);
    let (later, _) = effects.start_ambient_sounds();
    assert_eq!(
        later
            .iter()
            .map(|s| (s.prop_index, s.file))
            .collect::<Vec<_>>(),
        [(2, 777)]
    );
}

/// **SWITCHING A PROP'S SOUNDS OFF STOPS ITS RUNNING LOOPS**: a started
/// prop switched off is named once among the stops (and starts nothing);
/// switched on again, its loops start anew; one never started is never named.
/// Fails on a switch-off that leaves the loop running, names it every frame, or
/// never restarts it.
#[test]
fn switching_a_props_sounds_off_stops_its_running_loops() {
    use super::{EffectKind, PropEffects};
    let model = crate::agent_model::AgentModel::skeleton_with_sounds(
        ambient_skeleton().into(),
        vec![Some(500), Some(777)],
    );
    let mut effects = PropEffects::default();
    effects.models.push(std::sync::Arc::new(model));
    let mut never = at(0.0, 0.0, None);
    never.prop_index = 1;
    effects.instances.extend([at(100.0, 200.0, None), never]);
    assert_eq!(effects.set_prop_effect(1, EffectKind::Sounds, false), 1);
    let (started, _) = effects.start_ambient_sounds();
    assert_eq!(
        started.iter().map(|s| s.prop_index).collect::<Vec<_>>(),
        [0]
    );
    assert_eq!(effects.set_prop_effect(0, EffectKind::Sounds, false), 1);
    assert_eq!(
        effects.start_ambient_sounds(),
        (Vec::new(), vec![0]),
        "stopped"
    );
    assert_eq!(
        effects.start_ambient_sounds(),
        (Vec::new(), Vec::new()),
        "once"
    );
    assert_eq!(effects.set_prop_effect(0, EffectKind::Sounds, true), 1);
    let (again, stops) = effects.start_ambient_sounds();
    assert_eq!(
        again
            .iter()
            .map(|s| (s.prop_index, s.file))
            .collect::<Vec<_>>(),
        [(0, 777)]
    );
    assert_eq!(stops, []);
}

/// A skeleton chunk of one transform that owns an action point 50 beside it,
/// and turns about z from `turns[0]` at tick 0 to `turns[1]` at tick 1000.
fn turning_skeleton(turns: [f32; 2]) -> std::sync::Arc<[u8]> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    // One sequence, one transform, one action point.
    for at in [0x18, 0x2c, 0x34] {
        c[at..][..4].copy_from_slice(&1_u32.to_le_bytes());
    }
    let floats = |c: &mut Vec<u8>, values: &[f32]| {
        for v in values {
            c.extend_from_slice(&v.to_le_bytes());
        }
    };
    // The point: its id, its place, its unread tail.
    c.extend_from_slice(&0_u32.to_le_bytes());
    floats(&mut c, &[50.0, 0.0, 0.0]);
    c.extend_from_slice(&[0; 8]);
    // The transform: its rest place and its flags, the count of its points.
    floats(&mut c, &[0.0; 3]);
    c.extend_from_slice(
        &(1_u32 << eden_assets::model::action_points::TRANSFORM_ACTION_POINT_SHIFT).to_le_bytes(),
    );
    // Its tracks: no position, two rotations, no scale.
    for keys in [0_u16, 2, 0] {
        c.extend_from_slice(&keys.to_le_bytes());
    }
    for tick in [0_i32, 1000] {
        c.extend_from_slice(&tick.to_le_bytes());
    }
    for turn in turns {
        let (sin, cos) = (turn * 0.5).sin_cos();
        floats(&mut c, &[0.0, 0.0, sin, cos]);
    }
    c.extend_from_slice(&[0; eden_assets::model::SEQUENCE_RECORD_LEN]);
    c.into()
}

/// **WHAT IS IN THE AIR SWINGS WITH A SLOT THAT MOVES**: a cloud drawn under a
/// transform that turns a quarter carries its live particles and its box
/// around by a quarter, though no time passes. A slot that stands still is
/// ridden, too; a cloud under no transform at all is not, and stays in world
/// space.
///
/// Fails when `clouds_ride` holds for a moving slot only.
#[test]
fn particles_in_the_air_ride_a_slot_that_moves() {
    use super::{InstancePose, StepShared, step_instance};
    use crate::agent_model::AgentModel;
    const QUARTER: f32 = std::f32::consts::FRAC_PI_2;
    let model = |slot: i32, turns: [f32; 2]| {
        let mut source = crate::agent_model::clouds::tests::one_cloud();
        source.table.clouds[0].transform_index = slot;
        AgentModel::of_clouds_on(vec![source], Some(turning_skeleton(turns)))
    };
    let turning = model(0, [0.0, QUARTER]);
    assert!(turning.clouds_ride());
    assert!(
        model(0, [0.3, 0.3]).clouds_ride(),
        "a slot that stands still"
    );
    assert!(!model(-1, [0.0, QUARTER]).clouds_ride(), "in world space");

    let run = |model: &AgentModel, ride: bool| {
        let mut instance = at(1000.0, 200.0, Some(1.0e6));
        instance.chunk = Some([0.0; 4]);
        instance.clouds = CloudSims::new(model.clouds(), 1);
        let shared = StepShared {
            is_static: false,
            ride,
            tracks: None,
            cloth_off: 0,
            wind: [0.0; 3],
        };
        let mut seen = Vec::new();
        for (steps, seconds, tick) in [(10, 0.05, 0), (1, 0.0, 1000)] {
            for _ in 0..steps {
                step_instance(model, &mut instance, (seconds, Some(tick)), shared);
            }
            let centres: Vec<[f32; 3]> = instance
                .clouds
                .draws(model.clouds())
                .iter()
                .flat_map(|draw| draw.sprites.iter().map(|sprite| sprite.centre))
                .collect();
            assert!(!centres.is_empty(), "live particles");
            seen.push((centres, instance.boxes.clone()));
        }
        seen
    };
    let ridden = run(&turning, true);
    // The rows a key `(x, y, z, w)` turns column vectors by begin
    // `1 - 2(yy + zz), 2(xy + zw)` and `2(xy - zw), 1 - 2(xx + zz)`; here
    // x = y = 0. Written out, so that the pose module is not its own witness.
    let (z, w) = (QUARTER * 0.5).sin_cos();
    let (cos, sin) = (1.0 - 2.0 * z * z, 2.0 * z * w);
    for (before, after) in ridden[0].0.iter().zip(&ridden[1].0) {
        let (x, y) = (before[0] - 1000.0, before[1] - 200.0);
        let want = [
            1000.0 + cos * x + sin * y,
            200.0 - sin * x + cos * y,
            before[2],
        ];
        for (got, want) in after.iter().zip(want) {
            assert!((got - want).abs() < 0.01, "{before:?} to {after:?}");
        }
    }
    let (low, high) = ridden[1].1[0].expect("a box in the world");
    for centre in &ridden[1].0 {
        for ((c, l), h) in centre.iter().zip(low).zip(high) {
            assert!(l <= *c && *c <= h, "{centre:?} outside its box");
        }
    }
    let left = run(&turning, false);
    assert_eq!(left[0], left[1], "in world space nothing moves");
    // The points are the same out of either pose.
    let root = at(1000.0, 200.0, None).root;
    let pose = |ride| InstancePose::at(&turning, Some(300), root, ride);
    assert_eq!(pose(true).points, pose(false).points);
    assert!(pose(true).frames.is_some() && pose(false).frames.is_none());
}

/// **A PROP'S SIZE AND TURN ARE ITS FLAME'S**: the clouds of a prop that
/// stands still, placed at half size and turned a quarter, are those of the
/// same prop placed plainly, their places halved and turned around it, their
/// sprites half as large. A cloud under no transform keeps its sprites' size.
///
/// Fails when `clouds_ride` holds for a moving slot only: the sprites keep
/// their size.
#[test]
fn clouds_scale_and_turn_with_a_prop_that_stands_still() {
    use super::PropEffects;
    use crate::agent_model::AgentModel;
    let run = |slot: i32, rows: [[f32; 2]; 2]| {
        let mut source = crate::agent_model::clouds::tests::one_cloud();
        source.table.clouds[0].transform_index = slot;
        let model = AgentModel::of_clouds_on(vec![source], Some(turning_skeleton([0.0; 2])));
        let mut instance = at(1000.0, 200.0, None);
        for (row, linear) in instance.root.rows.iter_mut().zip(rows) {
            row[..2].copy_from_slice(&linear);
        }
        // The placement's scale along z, too.
        instance.root.rows[2][2] = rows[0][0].hypot(rows[0][1]);
        instance.clouds = CloudSims::new(model.clouds(), 1);
        let mut effects = PropEffects::default();
        effects.static_pose.push(super::pose_is_static(&model));
        effects.clouds_ride.push(model.clouds_ride());
        effects.models.push(std::sync::Arc::new(model));
        effects.instances.push(instance);
        for _ in 0..12 {
            effects.advance(0.05);
        }
        let draws = effects.draws([0.0; 3]);
        let sprites: Vec<([f32; 3], f32)> = draws
            .iter()
            .flat_map(|d| &d.clouds)
            .flat_map(|d| d.sprites.iter().map(|s| (s.centre, s.size)))
            .collect();
        assert!(sprites.len() > 3, "live particles");
        sprites
    };
    let plain = [[1.0, 0.0], [0.0, 1.0]];
    let half_turned = [[0.0, -0.5], [0.5, 0.0]];
    let (whole, half) = (run(0, plain), run(0, half_turned));
    assert_eq!(whole.len(), half.len());
    for ((w, size), (h, half_size)) in whole.iter().zip(&half) {
        let [x, y, z] = [w[0] - 1000.0, w[1] - 200.0, w[2] + 500.0];
        let want = [1000.0 - 0.5 * y, 200.0 + 0.5 * x, -500.0 + 0.5 * z];
        for (got, want) in h.iter().zip(want) {
            assert!((got - want).abs() < 0.01, "{w:?} to {h:?}");
        }
        assert!((half_size - 0.5 * size).abs() < 1e-4);
    }
    let (world, world_half) = (run(-1, plain), run(-1, half_turned));
    for ((_, size), (_, half_size)) in world.iter().zip(&world_half) {
        assert!((half_size - size).abs() < 1e-4, "in world space");
    }
}

/// **THE MAP'S OWN RAIN AND SNOW STOP WHILE HIDDEN, AND NOTHING ELSE DOES**:
/// a raindrop, a snowflake and another cloud side by side, the last two added
/// by [`super::PropEffects::extend`] as a map's scattered emitters are.
/// Hidden, the first two hold no particle and hand out nothing from the
/// first advance on, and the third's sprites are those of the same map never
/// hidden, bit for bit. Shown again, they start anew. Never hidden, all
/// three draw.
///
/// Fails when every model is taken for weather, `extend` does not carry the
/// mark, the particles are kept, or the emitters are not muted.
#[test]
fn the_maps_own_rain_and_snow_stop_while_hidden() {
    use super::{EffectItem, PropEffects, RAINDROP_TEXTURE, SNOWFLAKE_TEXTURE};
    let map_of = |files: &[u32]| {
        let models: Vec<_> = files
            .iter()
            .map(|&file| {
                let source = crate::agent_model::clouds::tests::one_cloud_of(file);
                std::sync::Arc::new(crate::agent_model::AgentModel::of_clouds(vec![source]))
            })
            .collect();
        PropEffects {
            instances: models
                .iter()
                .enumerate()
                .map(|(index, model)| {
                    let mut instance = at(0.0, 0.0, None);
                    instance.model = index;
                    instance.clouds = CloudSims::new(model.clouds(), 0);
                    instance
                })
                .collect(),
            static_pose: vec![false; models.len()],
            clouds_ride: vec![false; models.len()],
            map_weather: models.iter().map(|m| super::falls_as_weather(m)).collect(),
            models,
            ..PropEffects::default()
        }
    };
    let whole = || {
        let mut map = map_of(&[RAINDROP_TEXTURE]);
        map.extend(map_of(&[SNOWFLAKE_TEXTURE, 7]));
        map
    };
    // Per instance, its particles and what it hands out.
    let look = |map: &PropEffects| {
        let mut sprites = vec![Vec::new(); 3];
        map.for_each_item([0.0; 3], &mut |item| {
            if let EffectItem::Cloud {
                instance,
                sprites: drawn,
                ..
            } = item
            {
                sprites[instance].extend(drawn.map(|s| format!("{s:?}")));
            }
        });
        let held: Vec<usize> = map
            .instances
            .iter()
            .map(|i| i.clouds.particle_count())
            .collect();
        (held, sprites)
    };
    let (mut hidden, mut never) = (whole(), whole());
    let mut step = |hidden: &mut PropEffects, frames: usize| {
        for _ in 0..frames {
            hidden.advance(0.05);
            never.advance(0.05);
        }
        (look(hidden), look(&never))
    };
    let (a, b) = step(&mut hidden, 10);
    assert_eq!(a, b, "not hidden: the same picture");
    assert!(a.0.iter().all(|&n| n > 0), "all three fall: {:?}", a.0);
    hidden.set_map_weather_hidden(true);
    for frames in [1, 40] {
        let (a, b) = step(&mut hidden, frames);
        assert_eq!(a.0[..2], [0, 0], "no rain, no snow");
        assert!(a.1[0].is_empty() && a.1[1].is_empty());
        assert!(a.0[2] > 0, "the other goes on");
        assert_eq!(a.1[2], b.1[2], "the other cloud untouched");
        assert!(b.0.iter().all(|&n| n > 0));
    }
    hidden.set_map_weather_hidden(false);
    let (first, _) = step(&mut hidden, 1);
    let (later, never) = step(&mut hidden, 40);
    assert!(first.0[0] < later.0[0], "from none: {first:?}");
    assert!(later.0[..2].iter().all(|&n| n > 0), "they fall again");
    assert_eq!(later.1[2], never.1[2]);
}
