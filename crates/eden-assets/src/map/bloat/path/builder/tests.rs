#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use super::*;
use crate::map::bloat::path::{Flood, NO_PORTAL, PortalBuild, build_plane};

fn seg(a: [f64; 2], b: [f64; 2]) -> Segment {
    Segment::between(a, b, 0, NO_PORTAL)
}

/// The square `[0, 10]²`, each side from its higher end.
fn square() -> Vec<Segment> {
    vec![
        seg([0.0, 10.0], [0.0, 0.0]),
        seg([10.0, 10.0], [10.0, 0.0]),
        seg([10.0, 10.0], [0.0, 10.0]),
        seg([10.0, 0.0], [0.0, 0.0]),
    ]
}

fn flood(x: f64, y: f64) -> Flood {
    Flood { p: [x, y], map: 0 }
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("word"))
}

fn float(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().expect("float"))
}

/// One plane built and exported: the header words and the records.
fn plane(segs: &[Segment], floods: &[Flood], portals: &[PortalBuild]) -> Option<Vec<u8>> {
    let mut state = BuildState::default();
    let mut out = Vec::new();
    build_plane(0, segs, portals, floods, &mut state, &mut out)
        .expect("the plane builds")
        .then_some(out)
}

#[test]
fn the_snap_truncates_toward_zero() {
    assert_eq!(snap([0.019, -0.019]), [0.01, -0.01]);
    assert_eq!(snap([10.0, -10.0]), [10.0, -10.0]);
    assert_eq!(snap([0.009, -0.009]), [0.0, 0.0]);
}

#[test]
fn near_is_within_a_hundredth_inclusive() {
    assert!(near(1.0, 1.01 - 1e-12));
    assert!(near(0.0, NEAR));
    assert!(!near(1.0, 1.0101));
    assert!(!near(f64::NAN, 1.0));
}

#[test]
fn x_at_y_returns_the_ends_exactly_and_refuses_a_horizontal_segment() {
    let s = seg([3.0, 9.0], [1.0, 1.0]);
    assert_eq!(x_at_y(&s, 9.0), Ok(3.0));
    assert_eq!(x_at_y(&s, 1.0), Ok(1.0));
    assert_eq!(x_at_y(&s, 5.0), Ok(2.0));
    assert_eq!(
        x_at_y(&seg([3.0, 1.0], [1.0, 1.0]), 1.0),
        Err(PathBloatError::Build {
            reason: "a horizontal segment has no x at a height"
        })
    );
}

#[test]
fn a_point_on_a_y_node_goes_above_unless_it_is_left_of_it() {
    let mut state = BuildState::default();
    let mut b = Builder::new(0, &mut state, 1);
    let root = 0;
    let up = b.split([0.0, 0.0], root).expect("split");
    let down = b.trap(up).expect("upper").lo[0].expect("lower");
    assert_eq!(b.locate([1.0, 0.0]), Ok(Some(up)));
    assert_eq!(b.locate([0.0, 0.0]), Ok(Some(up)));
    assert_eq!(b.locate([-1.0, 0.0]), Ok(Some(down)));
    assert_eq!(b.locate([-1.0, 0.5]), Ok(Some(up)));
}

#[test]
fn a_flooded_square_exports_one_trapezoid() {
    let out = plane(&square(), &[flood(5.0, 5.0)], &[]).expect("built");
    // Header record: tag 0, size 32, the eight words.
    assert_eq!((out[0], word(&out, 1)), (0, 32));
    let words: Vec<u32> = (0..8).map(|i| word(&out, 5 + 4 * i)).collect();
    assert_eq!(words[0], 1, "one flood point");
    assert_eq!(words[1], 4, "four corner vertices");
    assert_eq!(words[2], 1, "one trapezoid survives the pruning");
    assert_eq!((words[6], words[7]), (0, 0), "no portals");
    // Floods: declared 16 bytes each, written 8.
    let at = 5 + 32;
    assert_eq!((out[at], word(&out, at + 1)), (11, 16));
    assert_eq!((float(&out, at + 5), float(&out, at + 9)), (5.0, 5.0));
    // Vertices in first-insertion order.
    let at = at + 5 + 8;
    assert_eq!((out[at], word(&out, at + 1)), (1, 32));
    let v: Vec<f32> = (0..8).map(|i| float(&out, at + 5 + 4 * i)).collect();
    assert_eq!(v, vec![0.0, 10.0, 0.0, 0.0, 10.0, 10.0, 10.0, 0.0]);
    // The trapezoid: no neighbours, no portals, the square's bounds.
    let at = at + 5 + 32;
    assert_eq!((out[at], word(&out, at + 1)), (2, 44));
    let t = at + 5;
    assert_eq!(
        (0..4).map(|i| word(&out, t + 4 * i)).collect::<Vec<_>>(),
        vec![u32::MAX; 4]
    );
    assert_eq!(word(&out, t + 16), 0xFFFF_FFFF, "both portal halves 0xFFFF");
    let f: Vec<f32> = (0..6).map(|i| float(&out, t + 20 + 4 * i)).collect();
    assert_eq!(f, vec![10.0, 0.0, 0.0, 10.0, 0.0, 10.0]);
}

/// A portal side's run is compared before it is narrowed to its `u16` field, and a
/// run start past `u16` is refused. The client's portal exporter stores the low
/// word and then compares it, so a run of `0x1_0001` passes there as 1; Eden
/// refuses it (malformed-only: no retail plane comes near). The bound itself,
/// `0x3ff`, is asserted at its largest valid value and one past.
///
/// Fails when `n as u16` runs before the compare, or with `start as u16`.
#[test]
fn a_portal_run_past_its_field_is_refused_not_narrowed() {
    let export = |n: u32, start: u32| {
        let mut state = BuildState::default();
        let mut b = Builder::new(0, &mut state, 1);
        b.portals.push(Portal {
            n: [n, 0],
            start: [start, 0],
            ..Portal::default()
        });
        export::export_portals(&b, &mut Vec::new())
    };
    assert_eq!(export(0x3ff, 0), Ok([0, 1]));
    assert_eq!(
        export(0x400, 0),
        Err(PathBloatError::Build {
            reason: "a portal's trapezoid run is too long"
        })
    );
    assert_eq!(
        export(0x1_0001, 0),
        Err(PathBloatError::Build {
            reason: "a portal's trapezoid run is too long"
        })
    );
    assert_eq!(export(1, 0xffff), Ok([0, 1]));
    assert_eq!(
        export(1, 0x1_0000),
        Err(PathBloatError::FieldWidth { bits: 16 })
    );
}

#[test]
fn an_unflooded_square_keeps_the_infinite_outside_and_fails() {
    // The flood point sits outside: the outside survives, unbounded.
    assert_eq!(plane(&square(), &[flood(20.0, 5.0)], &[]), None);
}

#[test]
fn a_zero_height_trapezoid_is_pruned_as_a_sliver() {
    let mut state = BuildState::default();
    let mut b = Builder::new(0, &mut state, 4);
    b.build_segments(&square()).expect("segments");
    // The trapezoid under the square: an X node's sink child, all live.
    let t = b.locate([5.0, 5.0]).expect("locate").expect("inside");
    let tr = b.trap_mut(t).expect("trap");
    tr.bottom[1] = tr.top[1];
    tr.lo = [None; 2];
    tr.up[1] = None;
    assert!(b.prune_slivers().expect("prune"));
    assert!(!b.traps[t].alive);
    // The horizontal sides' own zero-height trapezoids went with it; a second
    // pass finds none.
    assert!(!b.prune_slivers().expect("prune"));
}

#[test]
fn a_flat_trapezoid_beside_a_portal_is_not_a_sliver() {
    let mut state = BuildState::default();
    let mut b = Builder::new(0, &mut state, 4);
    let mut sides = square();
    sides[0].portal = 0;
    b.build_segments(&sides).expect("segments");
    let t = b.locate([5.0, 5.0]).expect("locate").expect("inside");
    let tr = b.trap_mut(t).expect("trap");
    tr.bottom[1] = tr.top[1];
    tr.lo = [None; 2];
    tr.up[1] = None;
    while b.prune_slivers().expect("prune") {}
    assert!(b.traps[t].alive);
}

#[test]
fn marking_evaluates_both_children_of_a_failing_node() {
    let mut state = BuildState::default();
    let mut b = Builder::new(0, &mut state, 4);
    b.build_segments(&square()).expect("segments");
    b.floods = vec![[5.0, 5.0]];
    b.mark_trapezoids().expect("mark");
    b.mark_query_nodes().expect("query");
    // The root's subtree holds the flooded inside, so the root is kept; every
    // unflooded sink is still marked removable.
    let flooded = |n: &Node| n.flags & FLAG_FLOODED != 0;
    assert_eq!(b.nodes[b.root].flags & FLAG_REMOVABLE, 0);
    let sinks: Vec<&Node> = b
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.kind, Kind::Sink { trap } if b.traps[trap].alive))
        .collect();
    assert!(sinks.iter().any(|n| flooded(n)));
    for n in sinks {
        assert_eq!(n.flags & FLAG_REMOVABLE != 0, !flooded(n));
    }
}
