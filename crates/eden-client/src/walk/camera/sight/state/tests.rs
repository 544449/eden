//! The sight state update from `StoC 273`, read
//! through the camera's query on a hand-built `Sight` chunk.
//!
//! The fixture is picked against the property: a door's two gated hulls
//! and a plain wall on one segment, so a hit names which hull stood (the
//! entry fraction is each box's west face) and "nothing gated blocks" is a
//! hit on the wall, never a silent `None` a broken query would also give.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "fixture offsets of a few hundred bytes"
)]

use eden_assets::map::{Hull, SightChunk};

use super::super::{SIGHT_MASK_CAMERA, sight_intersect};
use super::{SightRecords, SightState};

/// `SGHT` (`eden_assets` `SIGHT_MAGIC`; not re-exported).
const MAGIC: u32 = 0x5347_4854;
/// The one version the client accepts.
const VERSION: u32 = 2;
/// `0xFFFF_FFFF`: no id.
const NO_ID: u32 = u32::MAX;

/// The door's "open" hull's prop tag.
const OPEN_TAG: u16 = 0x11;
/// The "closed" hull's prop tag.
const CLOSED_TAG: u16 = 0x22;
/// A tag no instance carries.
const UNKNOWN_TAG: u16 = 0x77;

/// The segment every query casts: along `+x` at `y = z = 0`.
const FROM: [f32; 3] = [0.0, 0.0, 0.0];
const TO: [f32; 3] = [1000.0, 0.0, 0.0];

/// One instance: its hull's flags, the hull's `x` extent (world space, the
/// identity matrix), and its id.
struct Inst {
    flags: u32,
    x: [f32; 2],
    id: u32,
}

fn le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn lef(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32_of(n: usize) -> u32 {
    u32::try_from(n).expect("a small fixture")
}

/// A record `{u8 tag, u32 size, bytes}`.
fn record(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
    out.push(tag);
    le(out, u32_of(bytes.len()));
    out.extend_from_slice(bytes);
}

/// A `Sight` chunk: one k-d node (no children) naming every instance; each
/// instance its own one-hull list, the hull the box `x0 ≤ x ≤ x1`,
/// `|y|, |z| ≤ 5000` (`n·p + d ≤ 0` inside).
fn chunk(boxes: &[Inst]) -> SightChunk {
    const HULL_LEN: usize = 8 + 6 * 16;
    let n = boxes.len();
    let mut pool = Vec::new();
    for i in 0..n {
        le(&mut pool, 1);
        le(&mut pool, u32_of(8 * n + i * HULL_LEN));
    }
    for b in boxes {
        le(&mut pool, b.flags);
        le(&mut pool, 6);
        let [x0, x1] = b.x;
        for (normal, d) in [
            ([-1.0, 0.0, 0.0], x0),
            ([1.0, 0.0, 0.0], -x1),
            ([0.0, -1.0, 0.0], -5000.0),
            ([0.0, 1.0, 0.0], -5000.0),
            ([0.0, 0.0, -1.0], -5000.0),
            ([0.0, 0.0, 1.0], -5000.0),
        ] {
            for v in normal {
                lef(&mut pool, v);
            }
            lef(&mut pool, d);
        }
    }
    let mut instances = Vec::new();
    for (i, b) in boxes.iter().enumerate() {
        le(&mut instances, u32_of(8 * i));
        for row in [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ] {
            for v in row {
                lef(&mut instances, v);
            }
        }
        le(&mut instances, b.id);
    }
    let mut kd = Vec::new();
    le(&mut kd, 0);
    le(&mut kd, 0);
    lef(&mut kd, 0.0);
    le(&mut kd, u32_of(n));
    for i in 0..n {
        le(&mut kd, u32_of(i));
    }
    let mut bytes = Vec::new();
    le(&mut bytes, MAGIC);
    le(&mut bytes, VERSION);
    record(&mut bytes, 0, &kd);
    record(&mut bytes, 1, &instances);
    record(&mut bytes, 2, &pool);
    record(&mut bytes, 0xFF, &[]);
    SightChunk::parse(&bytes).expect("the fixture parses")
}

/// Class A plus a state gate.
const OPEN_HULL: u32 = Hull::FLAG_CLASS_A | Hull::FLAG_STATE_1;
const CLOSED_HULL: u32 = Hull::FLAG_CLASS_A | Hull::FLAG_STATE_2;

/// Instance 0: the "open" hull at x 100..200 (entry 0.1); instance 1: the
/// "closed" hull at 300..400 (0.3); instance 2: an ungated wall at 700..800
/// (0.7), no id.
fn door() -> SightChunk {
    chunk(&[
        Inst {
            flags: OPEN_HULL,
            x: [100.0, 200.0],
            id: u32::from(OPEN_TAG),
        },
        Inst {
            flags: CLOSED_HULL,
            x: [300.0, 400.0],
            id: u32::from(CLOSED_TAG),
        },
        Inst {
            flags: Hull::FLAG_CLASS_A,
            x: [700.0, 800.0],
            id: NO_ID,
        },
    ])
}

/// Which box the camera's query stops at.
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    Open,
    Closed,
    Wall,
    Nothing,
    /// An entry no box has (its bits).
    Elsewhere(u32),
}

fn stop(chunk: &SightChunk, state: &SightState) -> Stop {
    match sight_intersect(chunk, state.states(), FROM, TO, SIGHT_MASK_CAMERA) {
        None => Stop::Nothing,
        Some(f) if (f - 0.1).abs() < 1e-3 => Stop::Open,
        Some(f) if (f - 0.3).abs() < 1e-3 => Stop::Closed,
        Some(f) if (f - 0.7).abs() < 1e-3 => Stop::Wall,
        Some(f) => Stop::Elsewhere(f.to_bits()),
    }
}

/// `{tag, state, changed}` applied, then the state re-read.
fn after(chunk: &SightChunk, records: &[(u16, u32, u32)]) -> SightState {
    let mut kept = SightRecords::default();
    for &(tag, state, changed) in records {
        kept.apply(tag, state, changed);
    }
    let mut state = SightState::new(chunk);
    state.sync(&kept);
    state
}

/// A `0x1` hull stands only while its instance is open (`1`, the bit
/// clear), a `0x2` hull only while closed (`2`, the bit set); each record
/// replaces the last.
#[test]
fn an_open_hull_stands_only_while_open_and_a_closed_hull_only_while_closed() {
    let chunk = door();
    let bit = 1;
    assert_eq!(
        stop(&chunk, &after(&chunk, &[(OPEN_TAG, 0, bit)])),
        Stop::Open
    );
    assert_eq!(
        stop(
            &chunk,
            &after(&chunk, &[(OPEN_TAG, 0, bit), (OPEN_TAG, bit, bit)])
        ),
        Stop::Wall,
        "closed: the open hull is gone"
    );
    assert_eq!(
        stop(&chunk, &after(&chunk, &[(CLOSED_TAG, bit, bit)])),
        Stop::Closed
    );
    assert_eq!(
        stop(
            &chunk,
            &after(&chunk, &[(CLOSED_TAG, bit, bit), (CLOSED_TAG, 0, bit)])
        ),
        Stop::Wall,
        "opened: the closed hull is gone"
    );
}

/// One record with several changed bits: the client writes once per bit,
/// low to high, so the highest changed bit decides — not bit 0, not the
/// lowest changed bit, not the highest set bit of `state`. `changed =
/// 0b1010`: with `state = 0b0010` the last write is bit 3's (clear) → `1`;
/// with `state = 0b1000` it is bit 3's (set) → `2`.
#[test]
fn the_highest_changed_bit_decides_a_record() {
    let chunk = door();
    let open_last = after(&chunk, &[(OPEN_TAG, 0b0010, 0b1010)]);
    assert_eq!(open_last.states(), [1, 0, 0]);
    assert_eq!(stop(&chunk, &open_last), Stop::Open);
    let closed_last = after(&chunk, &[(CLOSED_TAG, 0b1000, 0b1010)]);
    assert_eq!(closed_last.states(), [0, 2, 0]);
    assert_eq!(stop(&chunk, &closed_last), Stop::Closed);
}

/// At load every instance is `0`, one per instance, and neither gated hull
/// stands: the query stops at the wall. A record with `changedMask == 0`
/// (each prop's load-time `273 {tag, 0, 0}`) writes
/// nothing.
#[test]
fn every_state_is_zero_at_load_and_neither_gated_hull_blocks() {
    let chunk = door();
    let loaded = SightState::new(&chunk);
    assert_eq!(loaded.states(), [0, 0, 0]);
    assert_eq!(stop(&chunk, &loaded), Stop::Wall);
    let mut kept = SightRecords::default();
    kept.apply(OPEN_TAG, 0, 0);
    kept.apply(CLOSED_TAG, 0, 0);
    assert!(kept.states().is_empty(), "{kept:?}");
    let mut state = SightState::new(&chunk);
    state.sync(&kept);
    assert_eq!(state.states(), [0, 0, 0]);
    assert_eq!(stop(&chunk, &state), Stop::Wall);
}

/// A map load zeroes every state again, in a state already synced to the
/// records before it.
#[test]
fn a_map_load_resets_every_state_to_zero() {
    let chunk = door();
    let mut kept = SightRecords::default();
    kept.apply(OPEN_TAG, 0, 1);
    let mut state = SightState::new(&chunk);
    state.sync(&kept);
    assert_eq!(stop(&chunk, &state), Stop::Open);
    kept.reset();
    state.sync(&kept);
    assert_eq!(state.states(), [0, 0, 0]);
    assert_eq!(stop(&chunk, &state), Stop::Wall);
}

/// A tag no instance carries writes nothing, and the known tags around it
/// still land. The unknown record closes, after (by tag order) the open
/// one, so a writer that sent it to index 0 would close the door.
#[test]
fn an_unknown_tag_is_ignored() {
    let chunk = door();
    let state = after(&chunk, &[(OPEN_TAG, 0, 1), (UNKNOWN_TAG, 1, 1)]);
    assert_eq!(state.states(), [1, 0, 0]);
    assert_eq!(stop(&chunk, &state), Stop::Open);
}

/// Two instances with one id: the client's hash appends
/// and its find stops at the first match,
/// so the lower index takes the state and the other stays `0`.
#[test]
fn the_first_instance_of_a_repeated_id_takes_the_state() {
    let id = u32::from(OPEN_TAG);
    let chunk = chunk(&[
        Inst {
            flags: OPEN_HULL,
            x: [100.0, 200.0],
            id,
        },
        Inst {
            flags: OPEN_HULL,
            x: [300.0, 400.0],
            id,
        },
    ]);
    let state = after(&chunk, &[(OPEN_TAG, 0, 1)]);
    assert_eq!(state.states(), [1, 0]);
}

/// Records kept before the map's `Sight` loads reach the state built after
/// them, at its first sync (the viewer loads its pick beside the session's
/// `273`s, not before them).
#[test]
fn records_before_the_sight_loads_apply_when_it_does() {
    let mut kept = SightRecords::default();
    kept.apply(OPEN_TAG, 0, 1);
    kept.apply(CLOSED_TAG, 1, 1);
    let chunk = door();
    let mut state = SightState::new(&chunk);
    state.sync(&kept);
    assert_eq!(state.states(), [1, 2, 0]);
    assert_eq!(stop(&chunk, &state), Stop::Open);
}

/// The camera reads the state it is handed: the follow camera 400 behind a
/// player at x = 960 facing east, a `0x1` slab across x 700..800 between
/// them. Open, the eye is pulled in to the slab's east face (x ≈ 800);
/// state `0`, it stays out at about x = 560.
#[test]
fn the_follow_camera_is_pulled_in_by_an_open_door() {
    use eden_compat::intersect::HeightGrid;

    use super::super::super::{
        CameraGround, FollowCamera, FollowTarget, sight::CameraSight, tests::Player,
    };
    const RECT: [f32; 4] = [0.0, 0.0, 1920.0, 1920.0];
    let heights = vec![0.0_f32; 21 * 21];
    let slab = chunk(&[Inst {
        flags: OPEN_HULL,
        x: [700.0, 800.0],
        id: u32::from(OPEN_TAG),
    }]);
    let target = FollowTarget {
        position: [960.0, 960.0, 0.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    let settled = |state: &SightState| {
        let ground = CameraGround {
            grid: HeightGrid::new(&heights, 21, 21, RECT, false).expect("a grid"),
            map_rect: RECT,
            sight: Some(CameraSight {
                chunk: &slab,
                state: state.states(),
            }),
        };
        let mut camera = FollowCamera::new(0.86);
        let mut player = Player(None);
        for _ in 0..600 {
            camera.advance_on(1.0 / 60.0, Some(&target), &mut player, Some(&ground));
        }
        camera.get().0
    };
    let shut = settled(&SightState::new(&slab));
    assert!(shut[0] < 700.0, "state 0: not pulled in: {shut:?}");
    let open = settled(&after(&slab, &[(OPEN_TAG, 0, 1)]));
    assert!((open[0] - 800.0).abs() < 5.0, "open: at the slab: {open:?}");
}
