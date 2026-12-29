#![allow(
    clippy::float_cmp,
    reason = "every value below is a small dyadic fraction, exact in f32"
)]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use super::{TEX_ANIM_GLOBAL_CLOCK, TEX_ANIM_V_FLIP, TexAnim, UV_IDENTITY, parse_section};
use crate::animation::Vec3Key;

const fn key(tick: u32, value: [f32; 3]) -> Vec3Key {
    Vec3Key { tick, value }
}

fn channel(flags: u32, translate: Vec<Vec3Key>, scale: Vec<Vec3Key>) -> TexAnim {
    TexAnim {
        base: [0.0; 3],
        flags,
        id: 0,
        translate,
        scale,
    }
}

/// **THE PRODUCER'S ORDER: translate, scale, pivot, each appended.** Scale 2
/// and translate 0.25 give `u' = 2 (u - 0.5) + 0.25`; the prepended order would
/// give `2 (u + 0.25) - 0.5`. Fails on the calls applied in the other order,
/// the pivot dropped, the base not added.
#[test]
fn the_matrix_composes_in_the_producers_order() {
    let mut anim = channel(
        0,
        vec![key(0, [0.25, 0.0, 0.0])],
        vec![key(0, [2.0, 2.0, 1.0])],
    );
    anim.base = [0.0, 0.125, 0.0];
    assert_eq!(anim.affine(0), [2.0, 0.0, -0.75, 0.0, 2.0, -0.875]);
}

/// **BIT 29 FLIPS V INSIDE THE CHANNEL'S MATRIX**: `(.5,.5)` then `(.5,-.5)`
/// are applied to the coordinate before the channel's own terms. Fails on the
/// flip appended before the scale, or its sign lost.
#[test]
fn the_v_flip_applies_to_the_coordinate_first() {
    let anim = channel(
        TEX_ANIM_V_FLIP,
        vec![key(0, [0.25, 0.0, 0.0])],
        vec![key(0, [2.0, 2.0, 1.0])],
    );
    assert_eq!(anim.affine(0), [1.0, 0.0, 0.25, 0.0, -1.0, 0.0]);
}

/// A channel with no keys is the pivot alone; keys interpolate linearly and
/// clamp at both ends. Fails on a clamp missing (extrapolation), the bracket
/// off by one.
#[test]
fn keys_interpolate_and_clamp() {
    let none = channel(0, vec![], vec![]);
    assert_eq!(none.affine(7), [1.0, 0.0, -0.5, 0.0, 1.0, -0.5]);
    let scroll = channel(
        0,
        vec![
            key(100, [0.0, 0.0, 0.0]),
            key(200, [1.0, -2.0, 0.0]),
            key(400, [2.0, -2.0, 0.0]),
        ],
        vec![],
    );
    let t = |m: [f32; 6]| [m[2], m[5]];
    assert_eq!(t(scroll.affine(0)), [-0.5, -0.5], "before the first key");
    assert_eq!(t(scroll.affine(150)), [0.0, -1.5]);
    assert_eq!(t(scroll.affine(300)), [1.0, -2.5]);
    assert_eq!(t(scroll.affine(9_999)), [1.5, -2.5], "after the last key");
    assert_ne!(scroll.affine(150), UV_IDENTITY);
}

/// The period is the larger last key time of the two streams, and the phase
/// wraps on it. Fails on the translate stream's period alone; no wrap.
#[test]
fn the_phase_wraps_on_the_longer_stream() {
    let anim = channel(
        TEX_ANIM_GLOBAL_CLOCK,
        vec![key(0, [0.0; 3]), key(300, [1.0, 0.0, 0.0])],
        vec![key(0, [1.0; 3]), key(500, [1.0; 3])],
    );
    assert!(anim.is_global_clock());
    assert_eq!(anim.period(), 500);
    assert_eq!(anim.phase(1_250), 250);
    assert_eq!(channel(0, vec![], vec![]).phase(1_250), 0);
}

/// **Bit 27 picks the clock**: a global channel wraps the model clock on its
/// period and ignores the sequence time; a sequence channel reads the
/// instance's sequence time as it stands, unwrapped (the keys clamp it). Fails
/// on: Both on one clock; the sequence time wrapped on the channel period.
#[test]
fn bit_27_picks_the_global_clock_else_the_sequence_time() {
    let keys = vec![key(0, [0.0; 3]), key(500, [1.0, 0.0, 0.0])];
    let global = channel(TEX_ANIM_GLOBAL_CLOCK, keys.clone(), vec![]);
    let sequence = channel(0, keys, vec![]);
    assert_eq!(global.time(1_250, 77), 250);
    assert_eq!(global.time(1_250, 400), 250);
    assert_eq!(sequence.time(1_250, 77), 77);
    assert_eq!(sequence.time(0, 900), 900, "not wrapped");
}

/// A channel as the fixture writes it: base, flags, translate, scale keys.
type Record<'a> = ([f32; 3], u32, &'a [Vec3Key], &'a [Vec3Key]);

fn section(records: &[Record<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    for (base, flags, _, _) in records {
        for f in base {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
    }
    for (_, _, translate, scale) in records {
        for keys in [translate, scale] {
            out.extend_from_slice(&u16::try_from(keys.len()).unwrap_or(0).to_le_bytes());
        }
        for keys in [translate, scale] {
            for k in *keys {
                out.extend_from_slice(&k.tick.to_le_bytes());
            }
            for k in *keys {
                for f in k.value {
                    out.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
    }
    out
}

/// The section decodes records then key blocks, and refuses truncated or
/// over-long bytes. Fails on: Blocks read interleaved with records; a count
/// trusted past the bytes; trailing bytes ignored.
#[test]
fn the_section_decodes_and_refuses_bad_lengths() {
    let t = [key(0, [0.0; 3]), key(1_000, [1.0, 0.5, 0.0])];
    let s = [key(0, [2.0, 3.0, 1.0])];
    let bytes = section(&[
        ([0.5, 0.0, 0.0], 0x0800_0000, &t, &s),
        ([0.0; 3], 0, &[], &[]),
    ]);
    let anims = parse_section(2, &bytes).expect("two channels");
    assert_eq!(anims.len(), 2);
    assert_eq!(anims[0].base, [0.5, 0.0, 0.0]);
    assert!(anims[0].is_global_clock());
    assert_eq!(anims[0].translate, t);
    assert_eq!(anims[0].scale, s);
    assert!(anims[1].translate.is_empty() && anims[1].scale.is_empty());
    assert!(parse_section(2, &bytes[..bytes.len().saturating_sub(1)]).is_none());
    let mut long = bytes.clone();
    long.push(0);
    assert!(parse_section(2, &long).is_none());
    assert!(parse_section(3, &bytes).is_none());
    assert_eq!(parse_section(0, &[]), Some(vec![]));
}
