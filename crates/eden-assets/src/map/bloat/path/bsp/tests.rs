#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use super::*;
use crate::map::bloat::path::NO_PORTAL;

fn seg(a: [f64; 2], b: [f64; 2]) -> Segment {
    Segment::between(a, b, 0, NO_PORTAL)
}

/// A BSP holding the vertical `(0, 10) → (0, −10)`.
fn spine() -> Bsp {
    let mut bsp = Bsp::default();
    bsp.insert(&seg([0.0, 10.0], [0.0, -10.0])).expect("first");
    bsp
}

fn splits(list: &[Split]) -> Vec<(f64, bool)> {
    list.iter().map(|s| (s.t, s.vertex)).collect()
}

#[test]
fn the_first_segment_is_kept_whole() {
    let mut bsp = Bsp::default();
    let s = seg([0.0, 10.0], [0.0, 0.0]);
    let (t, list) = bsp.insert(&s).expect("kept");
    assert_eq!(t, s);
    assert_eq!(splits(&list), vec![(0.0, true), (1.0, true)]);
}

#[test]
fn a_proper_crossing_adds_a_vertex() {
    let mut bsp = spine();
    let s = seg([5.0, 0.0], [-5.0, 0.0]);
    let (t, list) = bsp.insert(&s).expect("kept");
    assert_eq!(t, s);
    assert_eq!(splits(&list), vec![(0.0, true), (0.5, true), (1.0, true)]);
}

#[test]
fn an_earlier_end_on_the_segment_splits_it_without_a_vertex() {
    let mut bsp = spine();
    // The spine's top end (0, 10) lies inside this segment: u = 0.
    let (_, list) = bsp.insert(&seg([5.0, 10.0], [-5.0, 10.0])).expect("kept");
    assert_eq!(splits(&list), vec![(0.0, true), (0.5, false), (1.0, true)]);
}

#[test]
fn a_shared_end_drops_that_ends_vertex() {
    let mut bsp = Bsp::default();
    bsp.insert(&seg([0.0, 10.0], [0.0, 0.0])).expect("first");
    let (_, list) = bsp.insert(&seg([0.0, 0.0], [-5.0, -5.0])).expect("kept");
    assert_eq!(splits(&list), vec![(0.0, false), (1.0, true)]);
}

#[test]
fn a_collinear_segment_inside_an_earlier_one_is_dropped() {
    let mut bsp = spine();
    assert_eq!(bsp.insert(&seg([0.0, 5.0], [0.0, -5.0])), None);
    // An exact duplicate covers `[0, 1]` itself: its ends are not strictly
    // inside, so only the full-cover test drops it.
    assert_eq!(bsp.insert(&seg([0.0, 10.0], [0.0, -10.0])), None);
}

#[test]
fn a_collinear_overlap_is_trimmed_off() {
    let mut bsp = spine();
    let (t, list) = bsp.insert(&seg([0.0, 15.0], [0.0, 5.0])).expect("kept");
    assert_eq!(splits(&list), vec![(0.0, true), (0.5, false)]);
    assert_eq!((t.a, t.b, t.d), ([0.0, 15.0], [0.0, 10.0], [0.0, -5.0]));
}

#[test]
fn touching_ranges_merge_into_one() {
    let mut r = Ranges::default();
    r.add(0.0, 0.5);
    r.add(0.5, 1.0);
    r.add(2.0, 3.0);
    r.add(-1.0, -0.5);
    assert_eq!(r.list, vec![(-1.0, -0.5), (0.0, 1.0), (2.0, 3.0)]);
    r.add(0.9, 2.5);
    assert_eq!(r.list, vec![(-1.0, -0.5), (0.0, 3.0)]);
}
