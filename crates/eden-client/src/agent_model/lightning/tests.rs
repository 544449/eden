use eden_assets::model::lightning_record::{
    EndpointRange, LightningRecord, LightningSource, LightningTarget,
};
use eden_particles::{EmitterTransform, MsvcRand};

use super::{LightningSim, MAX_SPAWNS_PER_ADVANCE, ModelLightning, count_mask, displace_all};
use crate::agent_model::clouds::CloudLook;

fn record(segments: u32) -> LightningRecord {
    let range = EndpointRange {
        min: 0.0,
        span: 0.0,
    };
    LightningRecord {
        flags: 0,
        material_index: 0,
        lifetime: (1.0, 1.0),
        jitter_hz: 10.0,
        segments,
        u_scroll_hz: 0.0,
        u_tile: 10.0,
        half_width: 2.0,
        amplitude: 0.1,
        sources: vec![LightningSource {
            action_point: 0,
            shape: 0,
            period: 0.25,
            range,
            target_mask: 1,
        }],
        targets: vec![LightningTarget {
            action_point: 1,
            shape: 0,
            range,
        }],
    }
}

fn look() -> CloudLook {
    CloudLook {
        state: crate::map_content::geometry::PartDrawState::OPAQUE,
        alpha_test: None,
        stages: crate::part_stages::MaterialStages::default(),
        ramp_id: None,
    }
}

fn at(x: f32) -> EmitterTransform {
    EmitterTransform {
        rows: [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    }
}

/// The low bits of a mask; 32 and more is all of them.
#[test]
fn count_mask_keeps_the_low_bits() {
    assert_eq!(count_mask(0), 0);
    assert_eq!(count_mask(3), 0b111);
    assert_eq!(count_mask(32), u32::MAX);
}

/// The displaced offsets keep both ends at zero and stay within the
/// amplitude's sum over the levels.
#[test]
fn displacement_pins_the_ends() {
    let rec = record(8);
    let mut offsets = vec![[1.0; 2]; 10];
    displace_all(
        &mut offsets,
        &rec,
        &mut MsvcRand::new(MsvcRand::INITIAL_STATE),
    );
    assert_eq!(offsets.first(), Some(&[0.0; 2]));
    assert_eq!(offsets.last(), Some(&[0.0; 2]));
    assert!(offsets.iter().flatten().all(|v| v.abs() < 1.0));
}

/// A second at a 0.25 s period spawns bolts between the two points, and
/// each ribbon is `6 * segments` vertices.
#[test]
fn a_source_spawns_ribbons_of_six_per_segment() {
    let model = ModelLightning::new(record(4), look(), &[]);
    let mut sim = LightningSim::new(&model);
    let mut rng = MsvcRand::new(MsvcRand::INITIAL_STATE);
    sim.advance(&model, 0.6, &[at(0.0), at(100.0)], &mut rng);
    assert_eq!(sim.bolts.len(), 2);
    let tris = sim.triangles(&model, [50.0, 0.0, -100.0]);
    assert_eq!(tris.len(), 2 * 6 * 4);
    assert!(sim.bolts.iter().all(|b| (b.dst[0] - 100.0).abs() < 1e-3));
}

/// A source whose period is far below anything retail ships, given a full
/// one-second step, stops at [`MAX_SPAWNS_PER_ADVANCE`] bolts. **Fails if**
/// the spawn loop runs `step / period` times (a million bolts here, an endless
/// loop for a period of `1e-30`).
#[test]
fn one_advance_spawns_at_most_the_cap_per_source() {
    let mut rec = record(4);
    rec.sources[0].period = 1.0e-6;
    let model = ModelLightning::new(rec, look(), &[]);
    let mut sim = LightningSim::new(&model);
    let mut rng = MsvcRand::new(MsvcRand::INITIAL_STATE);
    sim.advance(&model, 10.0, &[at(0.0), at(100.0)], &mut rng);
    assert!(
        sim.bolts.len() <= MAX_SPAWNS_PER_ADVANCE,
        "{} bolts in one advance",
        sim.bolts.len()
    );
}

/// The lightning animate's masks: with the source's or the
/// target's action point off, the same second spawns nothing. Fails if the
/// masks are ignored (a prop's lightning keeps striking after its sequence hid
/// the points).
#[test]
fn a_disabled_source_or_target_spawns_no_bolt() {
    let model = ModelLightning::new(record(4), look(), &[]);
    let source = model.record.sources[0].action_point;
    let target = model.record.targets[0].action_point;
    for off in [source, target] {
        let mut sim = LightningSim::new(&model);
        let mut rng = MsvcRand::new(MsvcRand::INITIAL_STATE);
        sim.advance_gated(&model, 0.6, &[at(0.0), at(100.0)], &mut rng, &|p| p != off);
        assert!(sim.bolts.is_empty(), "point {off} off");
    }
}
