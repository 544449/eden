#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use super::*;
use crate::map::bloat::props::PathPoint;

/// A stage-1 path chunk: the header, `starts`, the server checksum.
fn stage1(starts: &[[f32; 2]], server: u32) -> Vec<u8> {
    let mut b = MAGIC.to_le_bytes().to_vec();
    b.push(VERSION);
    b.extend_from_slice(&7_u32.to_le_bytes());
    b.push(TAG_STARTS);
    b.extend_from_slice(&u16::try_from(starts.len()).expect("count").to_le_bytes());
    for s in starts {
        b.extend_from_slice(&s[0].to_le_bytes());
        b.extend_from_slice(&s[1].to_le_bytes());
    }
    b.push(TAG_CHECKSUM);
    b.extend_from_slice(&server.to_le_bytes());
    b.push(0);
    b.push(TAG_END);
    b
}

/// A flat 4×4 terrain over `[0, 384]²`.
fn flat() -> ((u32, u32), Vec<f32>) {
    ((4, 4), vec![0.0; 16])
}

fn rect() -> WorldRect {
    WorldRect {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 384.0,
        max_y: 384.0,
    }
}

fn run(data: &[u8], terrain: Option<((u32, u32), Vec<f32>)>) -> Result<Vec<u8>, PathBloatError> {
    let props = PropsPath::default();
    let inputs = PathInputs {
        rect: rect(),
        flags: 0x0100_0000,
        terrain,
        props: Some(&props),
        places: &[],
    };
    let mut out = Records::default();
    bloat_path(
        data,
        &inputs,
        &BloatLimits::default(),
        IntensityRounding::HalfAway,
        &mut out,
    )?;
    Ok(out.bytes)
}

/// The stage-2 records after the 12-byte header: `(tag, payload)`.
fn records(b: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 12;
    while at + 5 <= b.len() {
        let size = u32::from_le_bytes(b[at + 1..at + 5].try_into().expect("size")) as usize;
        out.push((b[at], b[at + 5..at + 5 + size].to_vec()));
        at += 5 + size;
    }
    out
}

#[test]
fn a_flat_map_rebuilds_its_records_in_the_clients_order() {
    let out = run(&stage1(&[[100.0, 100.0]], 0), Some(flat())).expect("bloat");
    assert_eq!(&out[..4], &MAGIC.to_le_bytes());
    assert_eq!(word(&out, 4), 12);
    assert_eq!(word(&out, 8), 7, "the sequence copied");
    let r = records(&out);
    let tags: Vec<u8> = r.iter().map(|(t, _)| *t).collect();
    assert_eq!(tags, vec![7, 8, 12, 13, 14, 0xFF]);
    assert_eq!(word(&r[1].1, 0), 1, "one plane: the terrain");
    assert_eq!(r[2].1, vec![0, 0], "no pathable props");
    assert_eq!(r[3].1.len(), 6 + 3, "a 1×1 obstacle grid, empty");
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("word"))
}

#[test]
fn the_checksum_flag_is_set_unless_the_server_crc_matches() {
    let out = run(&stage1(&[[100.0, 100.0]], 0), Some(flat())).expect("bloat");
    let r = records(&out);
    let crc = crc32(&r[1].1) ^ crc32(&r[3].1);
    assert_eq!(
        r[4].1,
        [&0_u32.to_le_bytes()[..], &[u8::from(crc != 0)]].concat()
    );
    let out = run(&stage1(&[[100.0, 100.0]], crc), Some(flat())).expect("bloat");
    let r = records(&out);
    assert_eq!(r[4].1, [&crc.to_le_bytes()[..], &[0]].concat());
}

#[test]
fn a_bad_header_or_a_missing_record_is_refused() {
    let good = stage1(&[[100.0, 100.0]], 0);
    let mut bad = good.clone();
    bad[0] ^= 1;
    assert_eq!(run(&bad, Some(flat())), Err(PathBloatError::Header));
    let mut bad = good.clone();
    bad[4] = 11;
    assert_eq!(run(&bad, Some(flat())), Err(PathBloatError::Header));
    assert_eq!(run(&good[..8], Some(flat())), Err(PathBloatError::Header));
    let mut bad = good.clone();
    bad[9] = 6;
    assert_eq!(
        run(&bad, Some(flat())),
        Err(PathBloatError::Tag {
            expected: TAG_STARTS,
            found: Some(6)
        })
    );
    let end = good.len();
    assert_eq!(
        run(&good[..end - 1], Some(flat())),
        Err(PathBloatError::Tag {
            expected: TAG_END,
            found: None
        })
    );
}

/// The fast-save sequence `0xFFFF_FFFF` is refused at the header: copied
/// through, it would make a stage-2 record the Path parser refuses. One below
/// it bloats and reads back.
///
/// Fails when the header check is dropped.
#[test]
fn the_fast_save_sequence_is_refused_at_the_header() {
    let with = |sequence: u32| {
        let mut b = stage1(&[[100.0, 100.0]], 0);
        b[SEQUENCE_AT..HEADER_LEN].copy_from_slice(&sequence.to_le_bytes());
        run(&b, Some(flat()))
    };
    assert_eq!(with(0xFFFF_FFFF), Err(PathBloatError::FastSaveSequence));
    let out = with(0xFFFF_FFFE).expect("one below the sentinel bloats");
    let chunk = crate::map::PathChunk::parse(&out).expect("and parses back");
    assert_eq!(chunk.sequence, 0xFFFF_FFFE);
}

#[test]
fn a_truncated_start_list_is_refused() {
    let good = stage1(&[[100.0, 100.0]], 0);
    // Count 2, one point present.
    let mut bad = good[..12].to_vec();
    bad[10] = 2;
    bad.extend_from_slice(&good[12..20]);
    assert_eq!(run(&bad, Some(flat())), Err(PathBloatError::Truncated));
}

#[test]
fn the_path_needs_the_terrain() {
    assert_eq!(
        run(&stage1(&[[100.0, 100.0]], 0), None),
        Err(PathBloatError::Inputs)
    );
}

#[test]
fn a_start_point_outside_the_limit_is_refused() {
    let r = run(
        &stage1(&[[100.0, 100.0], [131_071.0, 0.0]], 0),
        Some(flat()),
    );
    assert_eq!(r, Err(PathBloatError::StartRange));
}

#[test]
fn start_points_quantise_to_4_rounding_then_toward_zero() {
    let q = |v: f32, r| start_flood([v, 0.0], r).expect("in range").p[0];
    assert_eq!(q(5.0, IntensityRounding::HalfAway), 4.0);
    assert_eq!(q(-5.0, IntensityRounding::HalfAway), -4.0);
    assert_eq!(q(7.5, IntensityRounding::HalfAway), 8.0);
    assert_eq!(q(6.5, IntensityRounding::HalfAway), 4.0);
    assert_eq!(q(6.5, IntensityRounding::HalfEven), 4.0);
    assert_eq!(q(7.5, IntensityRounding::HalfEven), 8.0);
    assert_eq!(q(-7.4, IntensityRounding::HalfAway), -4.0);
}

fn pt(x: f32, y: f32, material: u32, flags: u32) -> PathPoint {
    PathPoint {
        position: [x, y, 0.0],
        material,
        flags,
        portal: 0,
        portal_material: 0,
    }
}

#[test]
fn prop_points_make_walls_floods_and_portals() {
    let mut p = vec![
        pt(0.0, 0.0, 1, 0),
        pt(0.0, 10.0, 1, POINT_PORTAL | POINT_PORTAL_LEFT),
        pt(10.0, 10.0, 1, POINT_BREAK),
        pt(5.0, 5.0, 1, POINT_FLOOD),
        pt(3.0, 3.0, 2, 0),
        pt(3.0, 3.0, 2, POINT_BREAK),
    ];
    p[1].portal = 7;
    p[1].portal_material = 3;
    let (mut segs, mut portals, mut floods) = (Vec::new(), Vec::new(), Vec::new());
    create_segments(&p, &mut segs, &mut portals, &mut floods).expect("segments");
    // (0,0)→(0,10): the second point is higher, so A = it; no portal.
    // (0,10)→(10,10): a portal, A = (10,10) (equal y, larger x: "up").
    // (3,3)→(3,3): degenerate, dropped.
    assert_eq!(segs.len(), 2);
    assert_eq!(
        (segs[0].a, segs[0].b, segs[0].portal),
        ([0.0, 10.0], [0.0, 0.0], NO_PORTAL)
    );
    assert_eq!(
        (segs[1].a, segs[1].b, segs[1].portal),
        ([10.0, 10.0], [0.0, 10.0], 0)
    );
    assert_eq!(segs[1].map, 1);
    assert_eq!(
        portals,
        vec![PortalBuild {
            map: 1,
            other: 3,
            id: 7,
            side: 2
        }]
    );
    assert_eq!(
        floods,
        vec![Flood {
            p: [5.0, 5.0],
            map: 1
        }]
    );
}

#[test]
fn a_wall_from_the_last_point_is_refused() {
    let p = vec![pt(0.0, 0.0, 1, 0)];
    let (mut segs, mut portals, mut floods) = (Vec::new(), Vec::new(), Vec::new());
    assert_eq!(
        create_segments(&p, &mut segs, &mut portals, &mut floods),
        Err(PathBloatError::PropPointAtEnd)
    );
}

/// The square `[0, 10]²` on plane `map`, each side from its higher end.
fn square(map: u16) -> Vec<Segment> {
    let s = |a, b| Segment::between(a, b, map, NO_PORTAL);
    vec![
        s([0.0, 10.0], [0.0, 0.0]),
        s([10.0, 10.0], [10.0, 0.0]),
        s([10.0, 10.0], [0.0, 10.0]),
        s([10.0, 0.0], [0.0, 0.0]),
    ]
}

#[test]
fn planes_must_follow_each_other() {
    let inside = |map| Flood { p: [5.0, 5.0], map };
    let limits = BloatLimits::default();
    let two = [square(0), square(1)].concat();
    let out = build_maps(&two, &[], &[inside(0), inside(1)], 2, &limits).expect("two planes");
    assert_eq!(word(&out, 0), 2);
    let gap = [square(0), square(2)].concat();
    assert_eq!(
        build_maps(&gap, &[], &[inside(0), inside(2)], 0, &limits),
        Err(PathBloatError::PlaneOrder)
    );
    // Fewer planes than pathable props.
    assert_eq!(
        build_maps(&square(0), &[], &[inside(0)], 2, &limits),
        Err(PathBloatError::Planes)
    );
}

/// [`run`] with the props and the map parameters' `flags` given.
fn run_with(
    data: &[u8],
    props: &PropsPath,
    flags: u32,
    terrain: ((u32, u32), Vec<f32>),
) -> Result<Vec<u8>, PathBloatError> {
    let inputs = PathInputs {
        rect: rect(),
        flags,
        terrain: Some(terrain),
        props: Some(props),
        places: &[],
    };
    let mut out = Records::default();
    bloat_path(
        data,
        &inputs,
        &BloatLimits::default(),
        IntensityRounding::HalfAway,
        &mut out,
    )?;
    Ok(out.bytes)
}

/// **Tag 12 is the pathable props' count, then their map indices.** Fails on a
/// count one short or indices out of order.
#[test]
fn the_prop_map_record_is_its_count_then_the_indices() {
    let props = PropsPath {
        points: vec![
            pt(100.0, 100.0, 1, 0),
            pt(100.0, 200.0, 1, 0),
            pt(200.0, 200.0, 1, 0),
            pt(200.0, 100.0, 1, 0),
            pt(100.0, 100.0, 1, POINT_BREAK),
            pt(150.0, 150.0, 1, POINT_FLOOD),
        ],
        map_indices: vec![3, 9],
        portals: Vec::new(),
    };
    let out = run_with(&stage1(&[[50.0, 50.0]], 0), &props, 0x0100_0000, flat()).expect("bloat");
    let r = records(&out);
    assert_eq!(r[2].0, TAG_PROP_MAPS);
    assert_eq!(r[2].1, vec![2, 0, 3, 0, 9, 0]);
    assert_eq!(word(&r[1].1, 0), 2, "the terrain plane and the prop's");
}

/// **A plane's portals are numbered from 0** (the base resets at every material
/// change). Fails when the base is never reset.
#[test]
fn each_plane_numbers_its_portals_from_zero() {
    let p = vec![
        pt(0.0, 0.0, 1, POINT_PORTAL),
        pt(0.0, 10.0, 1, POINT_BREAK),
        pt(0.0, 0.0, 2, POINT_PORTAL),
        pt(0.0, 10.0, 2, POINT_BREAK),
    ];
    let (mut segs, mut portals, mut floods) = (Vec::new(), Vec::new(), Vec::new());
    create_segments(&p, &mut segs, &mut portals, &mut floods).expect("segments");
    assert_eq!(
        segs.iter().map(|s| (s.map, s.portal)).collect::<Vec<_>>(),
        [(1, 0), (2, 0)]
    );
    assert_eq!(portals.len(), 2);
}

/// **The slope angles are the level's, `flags >> 24`**: a 37°
/// slope is a wall under the gentle angles (levels 0–1, wall 35°) and
/// walkable under the steep ones (level 2, walk 40°), so the two levels
/// bloat differently. Fails when the level is ignored or taken from the wrong
/// bits.
#[test]
fn the_flood_angles_are_the_levels() {
    // tan 37° ≈ 0.7536: 72.3 per 96-unit cell along x.
    let slope = || {
        let h: Vec<f32> = (0..16_u16).map(|i| f32::from(i % 4) * 72.3).collect();
        ((4, 4), h)
    };
    let props = PropsPath::default();
    let data = stage1(&[[150.0, 150.0]], 0);
    let gentle = run_with(&data, &props, 0x0100_0000, slope());
    let steep = run_with(&data, &props, 0x0200_0000, slope());
    assert_ne!(gentle, steep);
    // The low byte is the water bit, not the level.
    assert_eq!(gentle, run_with(&data, &props, 0x0100_0000 | 0x80, slope()));
}

/// **`obstacle_map` against hand-computed cells**: a circle's box
/// is `p ± (r + 100)` clamped to the map, rows counted from the top; each
/// covered cell lists it once, cells row-major; a zero radius is skipped; a
/// box wholly past the map is refused, as is a negative radius. Fails on a
/// margin of 0, rows counted from the bottom or the `u8`/`u16` fields in the
/// wrong order.
#[test]
fn obstacles_fill_the_cells_their_boxes_cover() {
    let rect = [0.0, 0.0, 3000.0, 2048.0];
    let at = |x: f32, y: f32, radius: f32| Placement { x, y, radius };
    let places = [
        at(1000.0, 1500.0, 10.0),
        at(2900.0, 100.0, 10.0),
        at(5.0, 5.0, 0.0),
    ];
    let grid = obstacles::obstacle_map(rect, &places, 1 << 10).expect("grid");
    let u16s = |v: &[u16]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let mut want = u16s(&[3, 2, 3]);
    // Row 0 (the top): columns 0 and 1 hold the first circle.
    for (count, first) in [(1, 0), (1, 1), (0, 2), (0, 2), (0, 2), (1, 2)] {
        want.push(count);
        want.extend_from_slice(&u16::to_le_bytes(first));
    }
    for c in [
        [1000.0_f32, 1500.0, 10.0],
        [1000.0, 1500.0, 10.0],
        [2900.0, 100.0, 10.0],
    ] {
        for v in c {
            want.extend_from_slice(&v.to_le_bytes());
        }
    }
    assert_eq!(grid, want);
    assert_eq!(
        obstacles::obstacle_map(rect, &[at(3200.0, 100.0, 10.0)], 1 << 10),
        Err(PathBloatError::Obstacle)
    );
    assert_eq!(
        obstacles::obstacle_map(rect, &[at(100.0, 100.0, -1.0)], 1 << 10),
        Err(PathBloatError::Obstacle)
    );
}

/// A count wider than its tag-13 field is refused, not truncated. Each bound is
/// asserted at its largest valid value and one past: a cell's `u8` circle count
/// (255 / 256 circles on one spot), the `u16` circle-copy total (one circle
/// over 65,535 / 65,536 cells, under the default 1 << 20 cap) and the `u16`
/// width (65,535 / 65,536 cells across).
///
/// Fails with `as u8` / `as u16`: each "one past" wraps and exports a record
/// that names the wrong circles or will not parse.
#[test]
fn obstacle_counts_past_their_fields_are_refused() {
    let cap = BloatLimits::default().max_obstacle_cells;
    let at = |x: f32, y: f32, radius: f32| Placement { x, y, radius };
    let header =
        |grid: &[u8]| -> [u16; 3] { [0, 2, 4].map(|i| u16::from_le_bytes([grid[i], grid[i + 1]])) };

    let one_cell = [0.0, 0.0, 1000.0, 1000.0];
    let pile = |n: usize| vec![at(500.0, 500.0, 10.0); n];
    let grid = obstacles::obstacle_map(one_cell, &pile(255), cap).expect("255 fit a u8");
    assert_eq!((header(&grid), grid[6]), ([1, 1, 255], 255));
    assert_eq!(
        obstacles::obstacle_map(one_cell, &pile(256), cap),
        Err(PathBloatError::FieldWidth { bits: 8 })
    );

    // One circle as wide as the map lists itself in every cell.
    let everywhere = [at(0.0, 0.0, 1.0e9)];
    let row = [0.0, 0.0, 1024.0 * 65_535.0, 1024.0];
    let grid = obstacles::obstacle_map(row, &everywhere, cap).expect("65,535 copies fit a u16");
    assert_eq!(header(&grid), [65_535, 1, 65_535]);
    let square = [0.0, 0.0, 1024.0 * 256.0, 1024.0 * 256.0];
    assert_eq!(
        obstacles::obstacle_map(square, &everywhere, cap),
        Err(PathBloatError::TooManyObstacles {
            cap: usize::from(u16::MAX)
        })
    );

    let too_wide = [0.0, 0.0, 1024.0 * 65_536.0, 1024.0];
    assert_eq!(
        obstacles::obstacle_map(too_wide, &[], cap),
        Err(PathBloatError::FieldWidth { bits: 16 })
    );
}

#[test]
fn a_plane_over_the_segment_cap_is_refused() {
    let limits = BloatLimits {
        max_path_segments: 3,
        ..BloatLimits::default()
    };
    assert_eq!(
        build_maps(&square(0), &[], &[], 0, &limits),
        Err(PathBloatError::TooManySegments { cap: 3 })
    );
}

/// Whatever the bloat writes, the Path parser reads back. Two prop planes on
/// top of the terrain plane (a square and a pentagon-ish loop), several flood
/// seeds: the record parses, the parser consumes exactly the bytes written, the
/// plane count, the sequence and the obstacle grid are the writer's, and each
/// prop plane's cells span exactly its loop.
///
/// Fails on an off-by-one in a writer count (`words[WORD_SINKS]` one more than
/// written) or in the plane-count word: the parse refuses or the consumed
/// length differs.
#[test]
fn a_bloated_path_parses_back_as_the_planes_it_built() {
    let loop_of = |material, pts: &[(f32, f32)]| {
        let mut v: Vec<PathPoint> = pts.iter().map(|&(x, y)| pt(x, y, material, 0)).collect();
        v.push(pt(pts[0].0, pts[0].1, material, POINT_BREAK));
        let (cx, cy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let n = f32::from(u8::try_from(pts.len()).expect("few"));
        v.push(pt(cx / n, cy / n, material, POINT_FLOOD));
        v
    };
    let square = [
        (100.0, 100.0),
        (100.0, 200.0),
        (200.0, 200.0),
        (200.0, 100.0),
    ];
    let shape = [
        (250.0, 100.0),
        (240.0, 180.0),
        (290.0, 230.0),
        (340.0, 180.0),
        (330.0, 100.0),
    ];
    let props = PropsPath {
        points: [loop_of(1, &square), loop_of(2, &shape)].concat(),
        map_indices: vec![3, 9],
        portals: Vec::new(),
    };
    let out = run_with(&stage1(&[[50.0, 50.0]], 0), &props, 0x0100_0000, flat()).expect("bloat");
    let chunk = crate::map::PathChunk::parse(&out).expect("a bloated record parses");
    assert_eq!(chunk.consumed_bytes, out.len());
    assert_eq!(chunk.sequence, 7);
    assert_eq!(chunk.planes.len(), 3, "terrain plus two props");
    assert_eq!((chunk.obstacles.width, chunk.obstacles.height), (1, 1));
    let span = |i: usize| {
        let cells = &chunk.planes[i].trapezoids;
        assert_ne!(cells.as_slice(), []);
        let f = |g: fn(&crate::map::Trapezoid) -> f32, lo: bool| {
            cells
                .iter()
                .map(g)
                .fold(if lo { f32::MAX } else { f32::MIN }, |a, b| {
                    if lo { a.min(b) } else { a.max(b) }
                })
        };
        (
            f(|t| t.x_bottom_left.min(t.x_top_left), true),
            f(|t| t.x_bottom_right.max(t.x_top_right), false),
            f(|t| t.y_bottom, true),
            f(|t| t.y_top, false),
        )
    };
    assert_eq!(span(1), (100.0, 200.0, 100.0, 200.0));
    assert_eq!(span(2), (240.0, 340.0, 100.0, 230.0));
}
