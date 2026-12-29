#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::many_single_char_names,
    reason = "hand-built fixtures: every value is a small literal, compared exactly; the client's a, b, t"
)]

use super::super::model_collision::{CollisionCylinder, CollisionPoint, ModelCollision};
use super::super::{BloatLimits, IntensityRounding, Records};
use super::{Gatherer, ModelSource, PathPoint, Placement, PropsBloatError, merge, orientation};

/// The smallest valid stage-1 props chunk: header, no
/// instances, no tags, terminator.
pub(in crate::map::bloat) fn minimal_props() -> Vec<u8> {
    Fixture::default().bytes()
}

/// One stage-1 prop instance.
#[derive(Clone)]
struct Prop {
    name: u16,
    position: [f32; 3],
    euler: [u8; 3],
    scale: u8,
    flags: u8,
    footprint: Vec<[i16; 2]>,
}

impl Default for Prop {
    fn default() -> Self {
        Self {
            name: 0,
            position: [100.5, 200.25, -5.0],
            euler: [0; 3],
            scale: 128,
            flags: 0x10,
            footprint: Vec::new(),
        }
    }
}

/// A stage-1 props chunk.
#[derive(Clone)]
struct Fixture {
    version: u8,
    props: Vec<Prop>,
    tags: Vec<[u8; 4]>,
    /// Section 6's pad byte and entries; `None` omits it.
    light: Option<(u8, Vec<[u8; 4]>)>,
    trailing: Vec<u8>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            version: 0x11,
            props: Vec::new(),
            tags: Vec::new(),
            light: None,
            trailing: Vec::new(),
        }
    }
}

impl Fixture {
    fn bytes(&self) -> Vec<u8> {
        let mut b = 0x3958_3392_u32.to_le_bytes().to_vec();
        b.push(self.version);
        b.push(0);
        b.extend_from_slice(&(self.props.len() as u16).to_le_bytes());
        for p in &self.props {
            b.extend_from_slice(&p.name.to_le_bytes());
            for v in p.position {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&p.euler);
            b.extend_from_slice(&[p.scale, p.flags, p.footprint.len() as u8]);
            for [dx, dy] in &p.footprint {
                b.extend_from_slice(&dx.to_le_bytes());
                b.extend_from_slice(&dy.to_le_bytes());
            }
        }
        b.push(4);
        b.extend_from_slice(&(self.tags.len() as u16).to_le_bytes());
        b.extend(self.tags.iter().flatten());
        if let Some((pad, entries)) = &self.light {
            b.extend_from_slice(&[6, *pad]);
            b.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            b.extend(entries.iter().flatten());
        }
        b.push(0xFF);
        b.extend_from_slice(&self.trailing);
        b
    }
}

/// A path table, as the driver exports it, naming file ids by
/// The path-to-id conversion's two-unit encoding (`[0x100 + id - 1, 0x100]`).
fn table(ids: &[u32]) -> Vec<u8> {
    let mut b = 0x2993_9830_u32.to_le_bytes().to_vec();
    b.push(1);
    for id in ids {
        for unit in [0x100 + *id as u16 - 1, 0x100, 0] {
            b.extend_from_slice(&unit.to_le_bytes());
        }
    }
    b
}

/// The props filter as the reference client runs it: the output bytes and
/// the model ids not served.
fn run(
    data: &[u8],
    table: Option<&[u8]>,
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
) -> Result<(Vec<u8>, Vec<u32>), PropsBloatError> {
    let mut out = Records::default();
    let mut missing = Vec::new();
    super::bloat_props(
        data,
        table,
        models,
        limits,
        IntensityRounding::HalfAway,
        &mut out,
        &mut missing,
    )?;
    Ok((out.bytes, missing))
}

/// `(tag, payload)` of each output section after the 5-byte header.
fn sections(out: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut at = 5;
    let mut v = Vec::new();
    while at < out.len() {
        let size = u32::from_le_bytes(out[at + 1..at + 5].try_into().expect("4")) as usize;
        v.push((out[at], out[at + 5..at + 5 + size].to_vec()));
        at += 5 + size;
    }
    v
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().expect("4"))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4"))
}

/// A model with one kind-0 cylinder of `radius` and `points`.
fn model(radius: f32, points: Vec<CollisionPoint>) -> ModelCollision {
    ModelCollision {
        points,
        cylinders: vec![CollisionCylinder {
            kind: 0,
            radius,
            top: 1.0,
            bottom: 0.0,
        }],
        solids: Vec::new(),
    }
}

/// A collision point at `(x, y, 0)` with no material, flags or portal.
fn point(x: f32, y: f32) -> CollisionPoint {
    CollisionPoint {
        material: 0,
        flags: 0,
        portal: 0,
        portal_material: 0,
        position: [x, y, 0.0],
    }
}

/// A gatherer with no points yet.
fn gatherer(rounding: IntensityRounding) -> Gatherer {
    Gatherer {
        plain: Vec::new(),
        material: Vec::new(),
        map_indices: Vec::new(),
        material_base: 0,
        portal_base: 0,
        cap: 1000,
        rounding,
    }
}

/// The identity placement: `D = (0, 1)`, scale 1, at the origin.
const IDENTITY: Placement = Placement {
    position: [0.0; 3],
    basis_xy: (0.0, 1.0),
    scale: 1.0,
};

fn xyz(points: &[PathPoint]) -> Vec<[f32; 3]> {
    points.iter().map(|p| p.position).collect()
}

/// **The minimal chunk bloats to 51 bytes**:
/// header with version `0x11`, empty sections 0–4, no section 6, `FF`.
/// Version `0x12` is accepted and written as `0x11`; trailing bytes after
/// `FF` are ignored. Fails when the input version is copied, a section is
/// skipped when empty, or the trailing bytes are read.
#[test]
fn the_minimal_chunk_bloats_to_51_bytes() {
    let mut want = 0x3958_3392_u32.to_le_bytes().to_vec();
    want.push(0x11);
    for (tag, payload) in [
        (0_u8, &[0_u8, 0][..]),
        (1, &[0; 4]),
        (2, &[0; 4]),
        (3, &[0; 4]),
        (4, &[0, 0]),
        (0xFF, &[]),
    ] {
        want.push(tag);
        want.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        want.extend_from_slice(payload);
    }
    assert_eq!(want.len(), 51);
    let limits = BloatLimits::default();
    let (out, _) = run(&minimal_props(), None, &mut |_| None, &limits).expect("bloats");
    assert_eq!(out, want);
    let twelve = Fixture {
        version: 0x12,
        trailing: vec![1, 2, 3],
        ..Fixture::default()
    };
    let (out, _) = run(&twelve.bytes(), None, &mut |_| None, &limits).expect("bloats");
    assert_eq!(out, want);
}

/// **The header refusals**: a short header, another signature, or a version
/// other than `0x11`/`0x12`. Fails when any of them bloats.
#[test]
fn the_header_refusals() {
    let limits = BloatLimits::default();
    let refuse = |bytes: &[u8]| run(bytes, None, &mut |_| None, &limits).err();
    let good = minimal_props();
    assert_eq!(refuse(&good[..4]), Some(PropsBloatError::Header));
    let mut signature = good.clone();
    signature[0] ^= 1;
    assert_eq!(refuse(&signature), Some(PropsBloatError::Header));
    for version in [0x10, 0x13] {
        let mut v = good.clone();
        v[4] = version;
        assert_eq!(refuse(&v), Some(PropsBloatError::Header), "{version:#x}");
    }
}

/// **An instance dequantises to the client's 48-byte record**: name and
/// position copied, the basis from the Euler bytes, scale
/// `(255·s + 256) / 32768`, `+0x2A = scale × radius`, flags and vertex count
/// copied, the footprint made absolute; the footprint vertices are the first
/// path points, the last flagged 2. Fails on any field misplaced, the scale
/// formula off by its `1/128`, the radius not multiplied, the footprint left
/// relative, or the end flag on the first vertex.
#[test]
fn an_instance_dequantises_to_the_clients_record() {
    let prop = Prop {
        footprint: vec![[1, -2], [3, 4]],
        ..Prop::default()
    };
    let fixture = Fixture {
        props: vec![prop],
        ..Fixture::default()
    };
    let (out, missing) = run(
        &fixture.bytes(),
        Some(&table(&[7])),
        &mut |id| (id == 7).then(|| model(4.0, Vec::new())),
        &BloatLimits::default(),
    )
    .expect("bloats");
    assert_eq!(missing, []);
    let s = sections(&out);
    let rec = &s[0].1[2..];
    assert_eq!(rec.len(), 48 + 16);
    assert_eq!(&rec[0..2], &[0, 0]);
    assert_eq!(
        [f32_at(rec, 2), f32_at(rec, 6), f32_at(rec, 10)],
        [100.5, 200.25, -5.0]
    );
    let (b, a) = orientation([0.0; 3]);
    assert_eq!([f32_at(rec, 0x0E), f32_at(rec, 0x12), f32_at(rec, 0x16)], a);
    assert_eq!([f32_at(rec, 0x1A), f32_at(rec, 0x1E), f32_at(rec, 0x22)], b);
    assert_eq!((b, a), ([0.0, 1.0, 0.0], [0.0, 0.0, -1.0]));
    let scale = (255.0 * 128.0 + 256.0) / 32768.0;
    assert_eq!(f32_at(rec, 0x26), scale);
    assert_eq!(f32_at(rec, 0x2A), scale * 4.0);
    assert_eq!(&rec[0x2E..0x30], &[0x10, 2]);
    assert_eq!(
        [
            f32_at(rec, 48),
            f32_at(rec, 52),
            f32_at(rec, 56),
            f32_at(rec, 60)
        ],
        [101.5, 198.25, 103.5, 204.25]
    );
    let points = &s[1].1;
    assert_eq!(u32_at(points, 0), 2);
    assert_eq!(
        [f32_at(points, 4), f32_at(points, 8), f32_at(points, 12)],
        [101.5, 198.25, 0.0]
    );
    // Material at +0x0C, flags at +0x10 of each 24-byte point.
    assert_eq!([u32_at(points, 4 + 12), u32_at(points, 4 + 16)], [0, 0]);
    assert_eq!([u32_at(points, 28 + 12), u32_at(points, 28 + 16)], [0, 2]);
}

/// The two Euler-angle forms of the prop orientation the test compares.
fn orientation_in(e: [f32; 3], wide: bool) -> ([f32; 3], [f32; 3]) {
    let [x, y, z] = e.map(f64::from);
    let (ca, sa, cb, sb, cc, sc) = (x.cos(), x.sin(), y.cos(), y.sin(), z.cos(), z.sin());
    if wide {
        let t = sa * cc;
        (
            [
                (sc * cb - t * sb) as f32,
                (ca * cc) as f32,
                (-sc * sb - t * cb) as f32,
            ],
            [(-ca * sb) as f32, -sa as f32, (-ca * cb) as f32],
        )
    } else {
        let n = |v: f64| v as f32;
        let (ca, sa, cb, sb, cc, sc) = (n(ca), n(sa), n(cb), n(sb), n(cc), n(sc));
        let t = sa * cc;
        (
            [sc * cb - t * sb, ca * cc, -sc * sb - t * cb],
            [-ca * sb, -sa, -ca * cb],
        )
    }
}

/// **The prop orientation keeps its products in `f64`**: `f64` sines and
/// cosines, each component evaluated in `f64` and stored once — for every Euler
/// byte on each axis — and the `f32` form differs. Fails when products or the
/// sines are rounded to `f32` first. Retail stream 1 matches the `f64` form on
/// every prop of 356 maps (`tests/real_map_bloat.rs`).
#[test]
fn the_orientation_is_evaluated_in_f64() {
    let step = f32::from_bits(0x3CC9_0FDB);
    let angle = |b: u32| (f64::from(b) * f64::from(step)) as f32;
    let mut narrow_differs = 0;
    for b in 0..256 {
        for e in [
            [angle(b), angle(37), angle(201)],
            [angle(90), angle(b), angle(13)],
            [angle(250), angle(77), angle(b)],
        ] {
            assert_eq!(orientation(e), orientation_in(e, true), "{e:?}");
            narrow_differs += usize::from(orientation(e) != orientation_in(e, false));
        }
    }
    assert!(narrow_differs > 0, "the f32 form never differs: no proof");
}

/// **The collinear merge drops a point closer than 2 to the line from the
/// run's anchor to the point after it**, keeps one at exactly 2, keeps a NaN
/// distance (`!(|d| < 2)`), and measures every later point from the same
/// anchor. Fails on `<=`, the NaN dropped, or the anchor moved to the kept
/// point.
#[test]
fn the_merge_drops_points_closer_than_2() {
    let positions = |pts: &[CollisionPoint]| -> Vec<[f32; 2]> {
        merge(pts)
            .iter()
            .map(|p| [p.position[0], p.position[1]])
            .collect()
    };
    let line = |y: f32| positions(&[point(0.0, 0.0), point(5.0, y), point(10.0, 0.0)]);
    assert_eq!(line(1.5), [[0.0, 0.0], [10.0, 0.0]]);
    assert_eq!(line(-1.9), [[0.0, 0.0], [10.0, 0.0]]);
    assert_eq!(line(2.5), [[0.0, 0.0], [5.0, 2.5], [10.0, 0.0]]);
    assert_eq!(line(f32::NAN).len(), 3);
    // The client's inverse square root is a table: on the unit line (0, 0) → (1, 0) the distance
    // of `(0.5, y)` is `f32(y · k)`, `k` the table's inverse square root of 1. At the `y` where
    // that is exactly 2 the point is kept; one ULP below, dropped.
    let k = f64::from(eden_compat::table_math::table_inv_sqrt(1.0));
    let start = (2.0 / k) as f32;
    let exact = (-4_i32..=4)
        .map(|ulps| f32::from_bits(start.to_bits().wrapping_add_signed(ulps)))
        .find(|&y| (f64::from(y) * k) as f32 == 2.0)
        .expect("a y at exactly distance 2");
    let unit = |y: f32| merge(&[point(0.0, 0.0), point(0.5, y), point(1.0, 0.0)]).len();
    assert_eq!(unit(exact), 3);
    assert_eq!(unit(f32::from_bits(exact.to_bits() - 1)), 2);
    // Both middle points within 2 of the line from (0, 0): both dropped.
    assert_eq!(
        positions(&[
            point(0.0, 0.0),
            point(3.0, 1.0),
            point(6.0, 1.5),
            point(9.0, 0.0),
        ]),
        [[0.0, 0.0], [9.0, 0.0]]
    );
    // (10, 1) is 2.79 off the line (0, 0) → (15, 6), but only 1.71 off
    // (5, 0) → (15, 6): from the anchor it stays, from the dropped point it
    // would go.
    assert_eq!(
        positions(&[
            point(0.0, 0.0),
            point(5.0, 0.0),
            point(10.0, 1.0),
            point(15.0, 6.0),
        ]),
        [[0.0, 0.0], [10.0, 1.0], [15.0, 6.0]]
    );
}

/// **A run merges only while flags, material and portal match its anchor,
/// and never from an anchor with flag bits 0–1.** Fails when any of the three
/// compares is dropped, or the anchor's no-merge bits are ignored.
#[test]
fn the_merge_respects_the_run_rules() {
    let with = |f: fn(&mut CollisionPoint), on_anchor: bool| {
        let mut pts = [point(0.0, 0.0), point(5.0, 1.0), point(10.0, 0.0)];
        f(&mut pts[usize::from(!on_anchor)]);
        merge(&pts).len()
    };
    assert_eq!(with(|_| {}, false), 2);
    // Flag bit 0 on the anchor and the point alike: they agree, but the
    // anchor's no-merge bits keep the point.
    let mut both = [point(0.0, 0.0), point(5.0, 1.0), point(10.0, 0.0)];
    both[0].flags = 1;
    both[1].flags = 1;
    assert_eq!(merge(&both).len(), 3);
    assert_eq!(with(|p| p.flags = 2, true), 3);
    assert_eq!(with(|p| p.flags = 0x10, false), 3);
    assert_eq!(with(|p| p.material = 1, false), 3);
    assert_eq!(with(|p| p.portal = 1, false), 3);
}

/// **the point transform places a model point by the basis's `(x, y)`, the
/// scale and the position, and rounds `X`, `Y` to integers** (`roundf`,
/// half away; half even for the older writer), `Z` not. Fails on the basis
/// components swapped, the scale left out of `Z`, `X`/`Y` truncated, or one
/// rounding for both generations.
#[test]
fn transform_places_and_rounds() {
    let mut g = gatherer(IntensityRounding::HalfAway);
    let mut q = point(5.0, 1.0);
    q.position[2] = 0.25;
    let at = Placement {
        position: [10.0, 20.0, 30.0],
        basis_xy: (0.6, 0.8),
        scale: 2.0,
    };
    g.transform(0, &[q], &at).expect("fits");
    // X = (0.8·5 + 0.6·1)·2 + 10 = 19.2, Y = (0.8·1 − 0.6·5)·2 + 20 = 15.6.
    assert_eq!(xyz(&g.plain), [[19.0, 16.0, 30.5]]);
    for (rounding, want) in [
        (IntensityRounding::HalfAway, [[3.0, -3.0, 0.0]]),
        (IntensityRounding::HalfEven, [[2.0, -2.0, 0.0]]),
    ] {
        let mut g = gatherer(rounding);
        g.transform(0, &[point(2.5, -2.5)], &IDENTITY)
            .expect("fits");
        assert_eq!(xyz(&g.plain), want, "{rounding:?}");
    }
}

/// **Each of `X`, `Y`, `Z` is evaluated in `f64` and stored once** — the client
/// rounds no intermediate: `16777215 · 3 + 1.9` rounds to `50331648` as one
/// tree and to `50331644` with the product stored first. Fails when any
/// intermediate is stored to `f32`.
#[test]
fn transform_is_one_tree_per_coordinate() {
    let mut g = gatherer(IntensityRounding::HalfAway);
    let mut q = point(16_777_215.0, 16_777_215.0);
    q.position[2] = 16_777_215.0;
    let at = Placement {
        position: [1.9, 1.9, 1.9],
        basis_xy: (0.0, 1.0),
        scale: 3.0,
    };
    g.transform(0, &[q], &at).expect("fits");
    assert_eq!(xyz(&g.plain), [[50_331_648.0; 3]]);
}

/// **A point that lands where the previous one did, with the same material,
/// is dropped — unless the previous point broke the run.** Fails when the
/// duplicate is kept, or the break bit ignored.
#[test]
fn a_repeated_point_is_dropped_unless_the_run_broke() {
    let run = |first_flags: u8| {
        let mut g = gatherer(IntensityRounding::HalfAway);
        let mut a = point(1.2, 0.0);
        a.flags = first_flags;
        g.transform(0, &[a, point(1.3, 0.0)], &IDENTITY)
            .expect("fits");
        g.plain.len()
    };
    assert_eq!(run(0), 1);
    assert_eq!(run(2), 2);
}

/// **Material points go to the second list, numbered past the material base,
/// and the map gives each new material its prop**; entry 0 stays 0 and the
/// base grows by the model's largest material. Portals are numbered past the
/// portal base and their material past the material base, and flag 4.
/// Fails on material points kept in the plain list, the map filled from 0, the
/// bases not advanced, or a portal's number left raw.
#[test]
fn materials_and_portals_are_renumbered_per_prop() {
    let mut g = gatherer(IntensityRounding::HalfAway);
    let mut m2 = point(5.0, 0.0);
    m2.material = 2;
    let mut m1 = point(9.0, 0.0);
    m1.material = 1;
    let mut portal = point(20.0, 0.0);
    portal.portal = 3;
    portal.portal_material = 1;
    let pts = [point(0.0, 0.0), m2, m1, portal, point(30.0, 0.0)];
    g.transform(3, &pts, &IDENTITY).expect("fits");
    assert_eq!(g.map_indices, [0, 3, 3]);
    assert_eq!((g.material_base, g.portal_base), (2, 3));
    g.transform(7, &pts, &IDENTITY).expect("fits");
    assert_eq!(g.map_indices, [0, 3, 3, 7, 7]);
    assert_eq!((g.material_base, g.portal_base), (4, 6));
    let materials: Vec<u32> = g.material.iter().map(|p| p.material).collect();
    assert_eq!(materials, [2, 1, 4, 3]);
    let portals: Vec<(u16, u16, u32)> = g
        .plain
        .iter()
        .filter(|p| p.portal != 0)
        .map(|p| (p.portal, p.portal_material, p.flags))
        .collect();
    assert_eq!(portals, [(3, 1, 4), (6, 3, 4)]);
    let gathered = g.collect().expect("pairs");
    assert_eq!(
        gathered.portals,
        [[20.0, 0.0], [30.0, 0.0], [20.0, 0.0], [30.0, 0.0]]
    );
    // Six plain points, then the four material points.
    assert_eq!(gathered.points.len(), 10);
    assert_eq!(gathered.points[6].material, 2);
    assert_eq!(gathered.points[8].material, 4);
}

/// **A portal on the last plain point has no pair** (the client reads past
/// its array): refused. A portal on a material point is not collected.
/// Fails on a stale or zero pair written, or material portals collected.
#[test]
fn a_portal_needs_a_following_point() {
    let mut portal = point(20.0, 0.0);
    portal.portal = 1;
    let mut g = gatherer(IntensityRounding::HalfAway);
    g.transform(0, &[point(0.0, 0.0), portal], &IDENTITY)
        .expect("fits");
    assert!(matches!(g.collect(), Err(PropsBloatError::PortalAtEnd)));
    let mut g = gatherer(IntensityRounding::HalfAway);
    portal.material = 1;
    g.transform(0, &[portal, point(0.0, 0.0)], &IDENTITY)
        .expect("fits");
    assert_eq!(
        g.collect().expect("no pairs").portals,
        <[[f32; 2]; 0]>::default()
    );
}

/// **The model a prop names is asked for once per file id**: a model the
/// source cannot serve reads as no points and radius 0 and is reported once;
/// a name that is not an encoded file id is never asked for; flag 1 keeps a
/// prop's radius but gathers none of its points. Fails on a model asked for per
/// instance, a missing one reported twice, a path asked for, or flag 1 ignored.
#[test]
fn models_are_looked_up_once_and_may_be_missing() {
    let prop = |name, flags| Prop {
        name,
        flags,
        ..Prop::default()
    };
    let fixture = Fixture {
        props: vec![prop(0, 0), prop(0, 0), prop(1, 0), prop(2, 0), prop(1, 1)],
        ..Fixture::default()
    };
    let mut names = table(&[5, 6]);
    names.extend_from_slice(&[b'a', 0, b'b', 0, 0, 0]);
    let mut asked = Vec::new();
    let (out, missing) = run(
        &fixture.bytes(),
        Some(&names),
        &mut |id| {
            asked.push(id);
            (id == 6).then(|| model(2.0, vec![point(0.0, 0.0), point(40.0, 0.0)]))
        },
        &BloatLimits::default(),
    )
    .expect("bloats");
    assert_eq!(asked, [5, 6]);
    assert_eq!(missing, [5]);
    let s = sections(&out);
    let radius = |i: usize| f32_at(&s[0].1, 2 + 48 * i + 0x2A);
    let scale = (255.0 * 128.0 + 256.0) / 32768.0;
    assert_eq!(
        [radius(0), radius(1), radius(2), radius(3), radius(4)],
        [0.0, 0.0, scale * 2.0, 0.0, scale * 2.0]
    );
    assert_eq!(u32_at(&s[1].1, 0), 2, "only prop 2's points");
}

/// **The chunk-level refusals**: instances with no path table, a name index
/// past the table, a cut record, a missing section 4 or `FF`, a light-map pad
/// byte other than 0, and more gathered points than the cap. Section 6 is
/// optional and re-framed with its pad byte. Fails when any refusal bloats, or
/// section 6 is written without its pad.
#[test]
fn the_chunk_refusals_and_section_6() {
    let limits = BloatLimits::default();
    let mut none = |_: u32| None;
    let one = Fixture {
        props: vec![Prop::default()],
        ..Fixture::default()
    };
    assert_eq!(
        run(&one.bytes(), None, &mut none, &limits).err(),
        Some(PropsBloatError::NoPathTable { count: 1 })
    );
    let far = Fixture {
        props: vec![Prop {
            name: 1,
            ..Prop::default()
        }],
        ..Fixture::default()
    };
    assert_eq!(
        run(&far.bytes(), Some(&table(&[3])), &mut none, &limits).err(),
        Some(PropsBloatError::NameIndex {
            prop: 0,
            index: 1,
            names: 1
        })
    );
    let mut cut = one.bytes();
    cut.truncate(5 + 1 + 2 + 19);
    assert_eq!(
        run(&cut, Some(&table(&[3])), &mut none, &limits).err(),
        Some(PropsBloatError::Truncated { section: 0 })
    );
    let mut no_tags = minimal_props();
    no_tags[8] = 5;
    assert_eq!(
        run(&no_tags, None, &mut none, &limits).err(),
        Some(PropsBloatError::Tag {
            expected: 4,
            found: Some(5)
        })
    );
    let mut open = minimal_props();
    open.pop();
    assert_eq!(
        run(&open, None, &mut none, &limits).err(),
        Some(PropsBloatError::Tag {
            expected: 0xFF,
            found: None
        })
    );
    let light = |pad| Fixture {
        tags: vec![[1, 2, 3, 4]],
        light: Some((pad, vec![[5, 6, 7, 8]])),
        ..Fixture::default()
    };
    assert_eq!(
        run(&light(1).bytes(), None, &mut none, &limits).err(),
        Some(PropsBloatError::LightMapPad { found: 1 })
    );
    let (out, _) = run(&light(0).bytes(), None, &mut none, &limits).expect("bloats");
    let s = sections(&out);
    assert_eq!(s[4], (4, vec![1, 0, 1, 2, 3, 4]));
    assert_eq!(s[5], (6, vec![0, 1, 0, 5, 6, 7, 8]));
    assert_eq!(s[6], (0xFF, Vec::new()));
    let wide = Fixture {
        props: vec![Prop {
            footprint: vec![[0, 0], [1, 1]],
            ..Prop::default()
        }],
        ..Fixture::default()
    };
    let tight = BloatLimits {
        max_path_points: 1,
        ..BloatLimits::default()
    };
    assert_eq!(
        run(&wide.bytes(), Some(&table(&[3])), &mut none, &tight).err(),
        Some(PropsBloatError::TooManyPoints { cap: 1 })
    );
}
