#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use eden_compat::client_random::ClientRandom;

use super::super::{BloatLimits, Records};
use super::{Bsp, Input, Seg, ZonesBloatError, cross, place};
use crate::map::WorldRect;

/// The smallest valid stage-1 zones chunk: header, no
/// definitions, an empty tag-2 record, no zones, the terminator.
pub(in crate::map::bloat) fn minimal_zones() -> Vec<u8> {
    Fixture::default().bytes()
}

/// One stage-1 zone definition; its payload is `25b + 8c` bytes `0, 1, 2…`.
struct Def {
    a: u32,
    name: &'static str,
    b: u32,
    c: u32,
}

/// One stage-1 zone.
struct Zone {
    def: u32,
    seed: u8,
    q: u16,
    xy: Vec<[f32; 2]>,
}

/// A stage-1 zones chunk.
#[derive(Default)]
struct Fixture {
    defs: Vec<Def>,
    tag2: Vec<u8>,
    zones: Vec<Zone>,
}

impl Fixture {
    fn bytes(&self) -> Vec<u8> {
        let mut b = 0x5922_0320_u32.to_le_bytes().to_vec();
        b.push(10);
        b.push(1);
        b.extend_from_slice(&0xDEAD_BEEF_u32.to_le_bytes());
        b.extend_from_slice(&(self.defs.len() as u32).to_le_bytes());
        for d in &self.defs {
            b.extend_from_slice(&d.a.to_le_bytes());
            for unit in d.name.encode_utf16().chain([0]) {
                b.extend_from_slice(&unit.to_le_bytes());
            }
            b.extend_from_slice(&d.b.to_le_bytes());
            b.extend_from_slice(&d.c.to_le_bytes());
            b.extend((0..d.b * 25 + d.c * 8).map(|i| i as u8));
        }
        b.push(2);
        b.extend_from_slice(&(self.tag2.len() as u32).to_le_bytes());
        b.extend_from_slice(&self.tag2);
        b.push(3);
        b.extend_from_slice(&0xFEED_FACE_u32.to_le_bytes());
        b.extend_from_slice(&(self.zones.len() as u32).to_le_bytes());
        for z in &self.zones {
            b.extend_from_slice(&z.def.to_le_bytes());
            b.push(z.seed);
            b.extend_from_slice(&z.q.to_le_bytes());
            b.extend_from_slice(&(z.xy.len() as u32).to_le_bytes());
            for [x, y] in &z.xy {
                b.extend_from_slice(&x.to_le_bytes());
                b.extend_from_slice(&y.to_le_bytes());
            }
        }
        b.extend_from_slice(&[0xFF, 0, 0, 0, 0]);
        b
    }
}

/// A map rect wide enough for every fixture zone.
const MAP: WorldRect = WorldRect {
    min_x: -10_000.0,
    min_y: -10_000.0,
    max_x: 10_000.0,
    max_y: 10_000.0,
};

/// The square `[100, 500]²`, clockwise with y up: its inside is to the right
/// of each edge, the side the BSP calls front.
fn square() -> Vec<[f32; 2]> {
    vec![
        [100.0, 100.0],
        [100.0, 500.0],
        [500.0, 500.0],
        [500.0, 100.0],
    ]
}

fn run(data: &[u8], map: WorldRect, limits: &BloatLimits) -> Result<Vec<u8>, ZonesBloatError> {
    let mut out = Records::default();
    super::bloat_zones(data, map, limits, &mut out)?;
    Ok(out.bytes)
}

/// **A chunk's stage-2 records**: the version as a `u32`; tag 1
/// with each definition's `a, b, c` and payload and no name; tag 2 and the
/// terminator verbatim; tag 3 declaring size 4 with the zones after it, each
/// `def, seed, place, n, xy, mask offset, x0, y0, x0 + w, y1`; tag 4 the
/// bitmap. The square's 3 × 4 cells: its corners' cells partial, the middle one
/// inside, the padding column outside. Fails on a name kept, tag 3's size
/// covering its zones, a field order swapped, the bitmap's cells in another
/// order or packing.
#[test]
fn a_chunk_bloats_to_the_clients_records() {
    let fixture = Fixture {
        defs: vec![Def {
            a: 7,
            name: "ab",
            b: 1,
            c: 2,
        }],
        tag2: vec![9, 8, 7],
        zones: vec![Zone {
            def: 5,
            seed: 0x2A,
            q: 40_000,
            xy: square(),
        }],
    };
    let out = run(&fixture.bytes(), MAP, &BloatLimits::default()).expect("bloats");
    let mut want = 0x5922_0320_u32.to_le_bytes().to_vec();
    want.extend_from_slice(&10_u32.to_le_bytes());
    want.push(1);
    want.extend_from_slice(&(4 + 12 + 41_u32).to_le_bytes());
    for w in [1_u32, 7, 1, 2] {
        want.extend_from_slice(&w.to_le_bytes());
    }
    want.extend((0..41_u32).map(|i| i as u8));
    want.extend_from_slice(&[2, 3, 0, 0, 0, 9, 8, 7]);
    want.push(3);
    want.extend_from_slice(&4_u32.to_le_bytes());
    want.extend_from_slice(&1_u32.to_le_bytes());
    want.extend_from_slice(&5_u32.to_le_bytes());
    want.push(0x2A);
    // 40000 · 25000/32768 − 25000 = 5517.578125, exact in `f32`.
    want.extend_from_slice(&5_517.578_f32.to_le_bytes());
    want.extend_from_slice(&4_u32.to_le_bytes());
    for [x, y] in square() {
        want.extend_from_slice(&x.to_le_bytes());
        want.extend_from_slice(&y.to_le_bytes());
    }
    for w in [0_i32, 0, 0, 4, 3] {
        want.extend_from_slice(&w.to_le_bytes());
    }
    want.push(4);
    want.extend_from_slice(&3_u32.to_le_bytes());
    // Rows bottom to top, cells left to right, high bits first: partial
    // around, inside in the middle, the fourth (padding) column outside.
    want.extend_from_slice(&[0b01_01_01_00, 0b01_11_01_00, 0b01_01_01_00]);
    want.extend_from_slice(&[0xFF, 0, 0, 0, 0]);
    assert_eq!(out, want);
}

/// **A second zone's bitmap follows the first's**: its offset is the first's
/// length, and the cell rect is clamped to the map rect. Fails on: Offsets from
/// 0, or bounds not clamped.
#[test]
fn bitmaps_follow_each_other_and_clamp_to_the_map() {
    let zone = |xy| Zone {
        def: 0,
        seed: 0,
        q: 0,
        xy,
    };
    let fixture = Fixture {
        zones: vec![zone(square()), zone(square())],
        ..Fixture::default()
    };
    let map = WorldRect {
        min_x: 200.0,
        min_y: 0.0,
        max_x: 10_000.0,
        max_y: 10_000.0,
    };
    let out = run(&fixture.bytes(), map, &BloatLimits::default()).expect("bloats");
    // Header 8, tag 1 (5 + 4), tag 2 (5), tag 3 head (9), then the zones.
    let first = 8 + 9 + 5 + 9;
    let second = first + 33 + 32;
    let word = |at: usize| i32::from_le_bytes(out[at..at + 4].try_into().expect("4"));
    // x0 = floor(200 / 192) = 1, x1 = 3: w = 4 (rounded up from 2 + 3).
    assert_eq!(
        [first + 45, first + 49, first + 53, first + 57, first + 61].map(word),
        [0, 1, 0, 5, 3]
    );
    assert_eq!(word(second + 45), 3, "after the first zone's 3 bytes");
}

/// **`place` is `q · 0.762939453125 − 25000` in `f64`, stored once**: the test
/// counts the 29,480 of the 65,536 `q` that round differently in `f32`. Fails
/// on the product or difference in `f32`.
#[test]
fn place_is_evaluated_in_f64() {
    let step = 25_000.0_f32 / 32_768.0;
    let differ = (0..=u16::MAX)
        .filter(|&q| place(q) != f32::from(q) * step - 25_000.0)
        .count();
    assert_eq!(differ, 29_480);
    assert_eq!(place(40_000), 5_517.578);
}

/// **The BSP's cross product keeps its two products in `f64`**: `16777215 · 3 −
/// 1 · 2.9` is `50331644` as one `f64` expression and `50331640` with the
/// products rounded first. Fails on: Products rounded first.
#[test]
fn the_cross_product_is_one_f64_expression() {
    let nd = Seg {
        p: [0.0, 0.0],
        d: [2.9, 3.0],
    };
    assert_eq!(cross([16_777_215.0, 1.0], &nd), 50_331_644.0);
}

/// **A split's front piece is the one in front of the node's line**: a segment
/// starting behind it (`cross < 0`) gives its far piece as the front, one
/// starting in front its near piece; each piece is `t` of the extent, the
/// second starting where the first ends. Fails on the two outputs swapped.
#[test]
fn a_split_puts_each_piece_on_its_side() {
    let nd = Seg {
        p: [192.0, 192.0],
        d: [0.0, 384.0],
    };
    let near = Seg {
        p: [100.0, 300.0],
        d: [92.0, 0.0],
    };
    let far = Seg {
        p: [192.0, 300.0],
        d: [108.0, 0.0],
    };
    let rightward = Seg {
        p: [100.0, 300.0],
        d: [200.0, 0.0],
    };
    assert!(cross(rightward.p, &nd) < 0.0);
    assert_eq!(super::split(&rightward, &nd, 0.46), (far, near));
    let leftward = Seg {
        p: [300.0, 300.0],
        d: [-200.0, 0.0],
    };
    let (front, back) = super::split(&leftward, &nd, 0.54);
    assert_eq!((front.p, back.p), ([300.0, 300.0], [192.0, 300.0]));
}

/// **Each zone's edges are shuffled by a random draw seeded 0**: the root is
/// the edge the shuffle puts first, for 3 to 8 vertices. Fails on: Another
/// seed, the closing edge shuffled in, or the root left as edge 0.
#[test]
fn the_edges_are_shuffled_from_seed_0() {
    for n in 3_usize..=8 {
        let vertices: Vec<[f32; 2]> = (0..n).map(|i| [(i * 10) as f32, (i * i) as f32]).collect();
        let mut order: Vec<usize> = (0..n - 1).collect();
        let mut rng = ClientRandom::new(0);
        for i in 0..n - 1 {
            let j = (rng.next_u32() % (n as u32 - 1)) as usize;
            order.swap(i, j);
        }
        let first = order[0];
        let (a, b) = (vertices[first], vertices[first + 1]);
        let bsp = Bsp::build(&vertices);
        assert_eq!(
            bsp.nodes[0].seg,
            Seg {
                p: a,
                d: [b[0] - a[0], b[1] - a[1]]
            },
            "n = {n}"
        );
    }
}

/// **On a zone's edge line is outside**: for the convex square `[192, 576]²`
/// every edge's midpoint is in front of every other edge, so the BSP is a chain
/// of front children. A point on an edge is outside; a segment along an edge
/// reaches a back child (`s0 == 0` goes back whatever `s1`); one inside that
/// ends on an edge stays in front; one crossing an edge is split and reaches
/// both. Fails on: `0 <= cross` as front, or `s0 == 0` sent front.
#[test]
fn on_an_edge_line_is_outside() {
    let bsp = Bsp::build(&[
        [192.0, 192.0],
        [192.0, 576.0],
        [576.0, 576.0],
        [576.0, 192.0],
    ]);
    assert!(bsp.nodes.iter().all(|n| n.back.is_none()), "a front chain");
    assert!(bsp.contains_point([300.0, 300.0]));
    assert!(!bsp.contains_point([192.0, 192.0]));
    assert!(!bsp.contains_point([192.0, 300.0]));
    let seg = |p: [f32; 2], d: [f32; 2]| Seg { p, d };
    let along = seg([192.0, 384.0], [0.0, -192.0]);
    assert_eq!(bsp.contains_segment(along), Ok((false, false)));
    let to_edge = seg([384.0, 384.0], [0.0, -192.0]);
    assert_eq!(bsp.contains_segment(to_edge), Ok((true, true)));
    let across = seg([100.0, 300.0], [200.0, 0.0]);
    assert_eq!(bsp.contains_segment(across), Ok((true, false)));
}

/// **A circle is in a zone when it reaches no edge line from inside**: in the
/// square `[192, 576]²` a circle of 50 at the centre is in; one whose distance
/// to an edge's line is under its radius is out; a centre outside is out. Near
/// a corner the distance is to the infinite line. Fails on the distance to the
/// segment; a missing child read as inside on the straddle.
#[test]
fn a_circle_must_reach_no_edge_line() {
    let bsp = Bsp::build(&[
        [192.0, 192.0],
        [192.0, 576.0],
        [576.0, 576.0],
        [576.0, 192.0],
    ]);
    assert!(bsp.contains_circle([384.0, 384.0], 50.0));
    assert!(!bsp.contains_circle([230.0, 384.0], 50.0));
    assert!(!bsp.contains_circle([100.0, 384.0], 1.0));
    // 38 from both edges at the corner: inside both lines' reach of 40.
    assert!(!bsp.contains_circle([230.0, 230.0], 40.0));
    // Either side of the radius (the foot goes through the inverse table,
    // so the exact boundary is not reachable from a fixture).
    assert!(bsp.contains_circle([242.0, 384.0], 49.5));
    assert!(!bsp.contains_circle([242.0, 384.0], 50.5));
}

/// **The string parse with no NUL before the end leaves the cursor**; with one
/// it moves past it. Fails on the cursor moved to the end.
#[test]
fn an_unterminated_name_leaves_the_cursor() {
    let mut input = Input {
        bytes: &[0x41, 0, 0x42, 0, 7],
        at: 0,
    };
    input.skip_string();
    assert_eq!(input.at, 0);
    let mut input = Input {
        bytes: &[0x41, 0, 0, 0, 7],
        at: 0,
    };
    input.skip_string();
    assert_eq!(input.at, 4);
}

/// **The refusals**: a bad header, tag 1 missing, a definition payload that
/// ends exactly at the end (strict), a zone of 2 vertices, a zone wholly
/// outside the map (negative width), more cells than the cap, a zone cut short.
/// Fails on any of them bloating, or the payload test `>`.
#[test]
fn the_refusals() {
    let limits = BloatLimits::default();
    let refuse = |bytes: &[u8]| run(bytes, MAP, &limits).err();
    let good = minimal_zones();
    let mut header = good.clone();
    header[4] = 11;
    assert_eq!(refuse(&header), Some(ZonesBloatError::Header));
    assert_eq!(refuse(&good[..4]), Some(ZonesBloatError::Header));
    let mut no_defs = good.clone();
    no_defs[5] = 2;
    assert_eq!(
        refuse(&no_defs),
        Some(ZonesBloatError::Tag {
            expected: 1,
            found: Some(2)
        })
    );
    // One definition whose 8-byte payload ends exactly at the chunk's end.
    let mut exact = 0x5922_0320_u32.to_le_bytes().to_vec();
    exact.extend_from_slice(&[10, 1, 0, 0, 0, 0, 1, 0, 0, 0]);
    exact.extend_from_slice(&[7, 0, 0, 0, 0x61, 0, 0, 0]);
    exact.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
    exact.extend_from_slice(&[0; 8]);
    assert_eq!(refuse(&exact), Some(ZonesBloatError::DefPayload { def: 0 }));
    exact.push(0);
    assert_eq!(refuse(&exact), Some(ZonesBloatError::Truncated));
    let zone = |xy: Vec<[f32; 2]>| Fixture {
        zones: vec![Zone {
            def: 0,
            seed: 0,
            q: 0,
            xy,
        }],
        ..Fixture::default()
    };
    assert_eq!(
        refuse(&zone(vec![[0.0, 0.0], [1.0, 1.0]]).bytes()),
        Some(ZonesBloatError::TooFewVertices {
            zone: 0,
            vertices: 2
        })
    );
    let far: Vec<[f32; 2]> = square().iter().map(|[x, y]| [x + 20_000.0, *y]).collect();
    assert_eq!(
        refuse(&zone(far).bytes()),
        Some(ZonesBloatError::Extent { zone: 0 })
    );
    let tight = BloatLimits {
        max_zone_cells: 11,
        ..BloatLimits::default()
    };
    assert_eq!(
        run(&zone(square()).bytes(), MAP, &tight).err(),
        Some(ZonesBloatError::TooManyCells { cap: 11 })
    );
    assert!(
        run(
            &zone(square()).bytes(),
            MAP,
            &BloatLimits {
                max_zone_cells: 12,
                ..BloatLimits::default()
            }
        )
        .is_ok()
    );
    let mut cut = zone(square()).bytes();
    cut.truncate(cut.len() - 5 - 3);
    assert_eq!(refuse(&cut), Some(ZonesBloatError::Truncated));
}

/// A zone with more vertices than the cap is refused before its BSP is
/// built (retail zones have at most 64). **Fails if** the vertex count is
/// uncapped again.
#[test]
fn a_zone_past_the_vertex_cap_is_refused() {
    /// One past the default cap.
    const VERTICES: u32 = 1025;
    // Clockwise around (300, 300), y up.
    let xy: Vec<[f32; 2]> = (0..VERTICES)
        .map(|i| {
            let t = -std::f32::consts::TAU * i as f32 / VERTICES as f32;
            [300.0 + 200.0 * t.cos(), 300.0 + 200.0 * t.sin()]
        })
        .collect();
    let fixture = Fixture {
        zones: vec![Zone {
            def: 0,
            seed: 0,
            q: 0,
            xy,
        }],
        ..Fixture::default()
    };
    let refused = run(&fixture.bytes(), MAP, &BloatLimits::default())
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        refused.as_deref(),
        Some("zone 0 has 1025 vertices, more than 1024")
    );
}
