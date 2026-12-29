#![allow(clippy::float_cmp, reason = "the fixture's edges are exact")]

use eden_pathing::testing::{map, plane, rect, two_planes};

use super::*;

fn walls(e: &[Edge]) -> Vec<&Edge> {
    e.iter().filter(|e| e.wall).collect()
}

fn links(e: &[Edge]) -> Vec<&Edge> {
    e.iter().filter(|e| !e.wall).collect()
}

#[test]
fn stacked_cells_share_one_connection() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 100.0, 100.0, 200.0)],
        &[],
    )]);
    let e = edges(&m);
    assert_eq!(walls(&e).len(), 6, "{e:?}");
    let l = links(&e);
    assert_eq!(l.len(), 1);
    assert_eq!((l[0].a, l[0].b), ([0.0, 100.0], [100.0, 100.0]));
}

#[test]
fn an_edge_partly_met_is_wall_where_nothing_meets_it() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(20.0, 60.0, 100.0, 200.0)],
        &[],
    )]);
    let e = edges(&m);
    let on_seam = |wall: bool| -> Vec<([f32; 2], [f32; 2])> {
        e.iter()
            .filter(|x| x.wall == wall && x.a[1] == 100.0 && x.b[1] == 100.0)
            .map(|x| (x.a, x.b))
            .collect()
    };
    assert_eq!(
        on_seam(true),
        vec![
            ([0.0, 100.0], [20.0, 100.0]),
            ([60.0, 100.0], [100.0, 100.0])
        ]
    );
    assert_eq!(on_seam(false), vec![([20.0, 100.0], [60.0, 100.0])]);
}

#[test]
fn side_by_side_cells_share_their_side_once() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(100.0, 200.0, 0.0, 100.0)],
        &[],
    )]);
    let e = edges(&m);
    let l = links(&e);
    assert_eq!(l.len(), 1, "{e:?}");
    assert_eq!((l[0].a, l[0].b), ([100.0, 0.0], [100.0, 100.0]));
    assert_eq!(walls(&e).len(), 6);
}

#[test]
fn a_paired_portal_is_one_connection_from_the_lower_plane() {
    let e = edges(&two_planes(0));
    let l = links(&e);
    assert_eq!(l.len(), 1, "{e:?}");
    assert_eq!(l[0].plane, 0);
    assert_eq!(l[0].a[0], 100.0);
    // Plane 1's own three outer sides stay walls, in its "other planes" colour.
    let prefs = NavmeshOverlayPrefs::default();
    let hi: Vec<u32> = e
        .iter()
        .filter(|x| x.plane == 1)
        .map(|x| prefs.argb(x))
        .collect();
    assert_eq!(hi, vec![WALL_HI_DEFAULT; 3]);
    assert_eq!(prefs.argb(l[0]), CONNECTION_DEFAULT);
}

#[test]
fn edges_are_kept_near_their_first_end() {
    let e = [
        Edge {
            a: [0.0, 0.0],
            b: [9000.0, 0.0],
            plane: 0,
            wall: true,
        },
        Edge {
            a: [700.0, 0.0],
            b: [0.0, 0.0],
            plane: 0,
            wall: true,
        },
    ];
    let kept: Vec<_> = near(&e, [0.0, 0.0], 600.0).collect();
    assert_eq!(kept, vec![&e[0]]);
}

#[test]
fn samples_one_every_spacing_units() {
    assert_eq!(sample_count(100.0, 5), 20);
    assert_eq!(sample_count(3.0, 5), 1);
    assert_eq!(sample_count(100.0, 0), 100);
    assert_eq!(sample_count(f32::NAN, 5), 0);
}
