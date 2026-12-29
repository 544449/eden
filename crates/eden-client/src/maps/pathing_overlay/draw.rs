//! The pathing map on a surface: one
//! helper for every surface. The caller hands its projection (world `x, y`
//! to its own units), the world area to cull by and its clip, a convex
//! polygon in its units ([`ConvexClip`]); the triangles and the outline come
//! back projected and cut on the CPU, in GWToolbox's `PmapRenderer::Render`
//! pass order: the whole mesh as the shadow, moved by the caller's drop,
//! then as the fill. The upper planes' borders go over both (OURS). With
//! the height gradient ([`DrawStyle`]) the ground is white under the ramp
//! image and the upper planes take their heights' grey (`super::ramp`).
//!
//! | GWToolbox (`upstream/dev`) | here |
//! |---|---|
//! | `Minimap.cpp :96-97` fill `0xFF999999`, shadow `0xFF120808` | [`FILL_COLOUR`], [`SHADOW_COLOUR`] |
//! | `PmapRenderer::Render`: shadow pass (view translated), then fill pass, one buffer | [`PathingDraw::shadow`], [`PathingDraw::fill`] |
//!
//! Source: colours and pass order from GWToolbox++
//! `Widgets/Minimap/{PmapRenderer.cpp, Minimap.cpp}`.

use std::collections::BTreeSet;

use super::PathingOverlay;

/// GWToolbox's pathing map fill, `0xAARRGGBB`.
pub const FILL_COLOUR: u32 = 0xFF99_9999;
/// GWToolbox's pathing map shadow, `0xAARRGGBB`.
pub const SHADOW_COLOUR: u32 = 0xFF12_0808;
/// The upper planes' borders (OURS), `0xAARRGGBB`.
pub const OUTLINE_COLOUR: u32 = 0xFF40_4040;
/// A closed plane's alpha while blocked planes are dimmed (OURS, 30 %).
pub const BLOCKED_ALPHA: u8 = 0x4D;

/// How the map is coloured (OURS beyond GWToolbox's flat grey).
/// The default is GWToolbox's look: its colours, no gradient.
#[derive(Clone, Copy, Debug)]
pub struct DrawStyle<'a> {
    /// The height gradient (`super::ramp`); off: the flat [`Self::fill`].
    pub gradient: bool,
    /// The closed planes to dim ([`BLOCKED_ALPHA`]); `None`: drawn as open.
    pub blocked: Option<&'a BTreeSet<u32>>,
    /// The fill, `0xAARRGGBB` ([`FILL_COLOUR`]).
    pub fill: u32,
    /// The shadow ([`SHADOW_COLOUR`]).
    pub shadow: u32,
    /// The upper planes' borders ([`OUTLINE_COLOUR`]).
    pub outline: u32,
}

impl Default for DrawStyle<'_> {
    fn default() -> Self {
        Self {
            gradient: false,
            blocked: None,
            fill: FILL_COLOUR,
            shadow: SHADOW_COLOUR,
            outline: OUTLINE_COLOUR,
        }
    }
}

/// `0xAARRGGBB` to straight RGBA bytes.
#[must_use]
pub const fn rgba(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// One surface's pathing map, in the surface's units, already clipped. Each
/// list has its per-vertex colour (straight RGBA) beside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathingDraw {
    /// The shadow pass: a triangle list, moved by the caller's drop.
    pub shadow: Vec<[f32; 2]>,
    /// [`Self::shadow`]'s colours.
    pub shadow_rgba: Vec<[u8; 4]>,
    /// The fill pass: a triangle list, the ground then the upper planes by
    /// ascending height.
    pub fill: Vec<[f32; 2]>,
    /// [`Self::fill`]'s colours: with the gradient the ground's are white
    /// (the ramp image gives the grey) and an upper plane's its height's
    /// grey.
    pub fill_rgba: Vec<[u8; 4]>,
    /// `fill[..ground_len]` is the ground (plane 0).
    pub ground_len: usize,
    /// The style's flat fill, straight RGBA: the gradient's ground until its
    /// ramp image is registered.
    pub flat: [u8; 4],
    /// With the gradient, each ground vertex's place in the ramp image
    /// (`super::GroundHeights::uv`); empty otherwise.
    pub ground_uv: Vec<[f32; 2]>,
    /// The upper planes' boundary edges.
    pub outline: Vec<[[f32; 2]; 2]>,
    /// Each edge's colour.
    pub outline_rgba: Vec<[u8; 4]>,
}

/// A convex clip as half-planes `n · p <= d`, in a surface's units. The
/// default has no sides: nothing is cut.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConvexClip {
    sides: Vec<([f32; 2], f32)>,
}

impl ConvexClip {
    /// The regular `segments`-gon of `radius` around `centre` whose vertex
    /// `k` is at angle `k · τ / segments` (the graphics circle build's disc): side `k`'s
    /// outward normal at `(k + ½) · τ / segments`, at the inradius.
    #[must_use]
    pub fn polygon(centre: [f32; 2], radius: f32, segments: u16) -> Self {
        let n = segments.max(3);
        let step = std::f32::consts::TAU / f32::from(n);
        let inradius = radius * (step * 0.5).cos();
        let sides = (0..n)
            .map(|k| {
                let (sin, cos) = (step * (f32::from(k) + 0.5)).sin_cos();
                ([cos, sin], inradius + cos * centre[0] + sin * centre[1])
            })
            .collect();
        Self { sides }
    }

    /// The rectangle `[x0, y0, x1, y1]`.
    #[must_use]
    pub fn rect(r: [f32; 4]) -> Self {
        Self {
            sides: vec![
                ([-1.0, 0.0], -r[0]),
                ([0.0, -1.0], -r[1]),
                ([1.0, 0.0], r[2]),
                ([0.0, 1.0], r[3]),
            ],
        }
    }

    /// `p` is inside, `slack` units of float error allowed.
    #[must_use]
    pub fn contains(&self, p: [f32; 2], slack: f32) -> bool {
        self.sides
            .iter()
            .all(|&(n, d)| n[0] * p[0] + n[1] * p[1] <= d + slack)
    }
}

/// A clipped vertex: the surface's `x, y`, then the world `x, y` and `z`
/// it came from (interpolated along a cut).
type Vertex = [f32; 5];

/// `overlay`'s trapezoids overlapping world `area` (`[x0, y0, x1, y1]`),
/// through `project`, cut at `clip`, coloured by `style`; the shadow moved
/// by `drop` (the surface's units). The planes draw in [`draw_order`].
#[must_use]
pub fn draw(
    overlay: &PathingOverlay,
    area: [f32; 4],
    project: &dyn Fn([f32; 2]) -> [f32; 2],
    clip: &ConvexClip,
    drop: [f32; 2],
    style: DrawStyle<'_>,
) -> PathingDraw {
    let ranges = overlay.ranges_in(area);
    let mut out = PathingDraw {
        flat: rgba(style.fill),
        ..PathingDraw::default()
    };
    let mut scratch = Cut::default();
    let mut cut: Vec<Vertex> = Vec::new();
    // A colour's own alpha times a closed plane's dimming.
    let times = |c: [u8; 4], alpha: u8| {
        let a = u16::from(c[3])
            .saturating_mul(u16::from(alpha))
            .div_euclid(0xff);
        [c[0], c[1], c[2], u8::try_from(a).unwrap_or(0xff)]
    };
    let (shadow, fill, outline) = (rgba(style.shadow), rgba(style.fill), rgba(style.outline));
    for plane in draw_order(overlay) {
        let Some(mesh) = overlay.planes.get(plane) else {
            continue;
        };
        let closed = style.blocked.is_some_and(|b| b.contains(&mesh.plane));
        let alpha = if closed { BLOCKED_ALPHA } else { 0xff };
        let ground = plane == 0;
        let colour = |z: f32| match (style.gradient, ground) {
            (false, _) => times(fill, alpha),
            (true, true) => times([0xff, 0xff, 0xff, fill[3]], alpha),
            (true, false) => {
                let g = overlay.range.grey(z);
                times([g, g, g, fill[3]], alpha)
            }
        };
        let ramp = overlay.ground.as_ref().filter(|_| ground && style.gradient);
        // `ranges_in` sorts by plane.
        let id = u32::try_from(plane).unwrap_or(u32::MAX);
        let from = ranges.partition_point(|r| r.plane < id);
        let to = ranges.partition_point(|r| r.plane <= id);
        for range in ranges.get(from..to).unwrap_or_default() {
            for tri in mesh.indices_of(*range).as_chunks::<3>().0 {
                let corner = |i: u32| {
                    let v = mesh.vertices.get(usize::try_from(i).ok()?)?;
                    let [x, y] = project([v[0], v[1]]);
                    Some([x, y, v[0], v[1], v[2]])
                };
                let (Some(a), Some(b), Some(c)) = (corner(tri[0]), corner(tri[1]), corner(tri[2]))
                else {
                    continue;
                };
                cut.clear();
                scratch.triangle([a, b, c], clip, &mut cut);
                for v in &cut {
                    out.fill.push([v[0], v[1]]);
                    out.fill_rgba.push(colour(v[4]));
                    if let Some(g) = ramp {
                        out.ground_uv.push(g.uv([v[2], v[3]]));
                    }
                }
                let moved = |v: Vertex| [v[0] + drop[0], v[1] + drop[1], v[2], v[3], v[4]];
                cut.clear();
                scratch.triangle([moved(a), moved(b), moved(c)], clip, &mut cut);
                out.shadow.extend(cut.iter().map(|v| [v[0], v[1]]));
                out.shadow_rgba
                    .extend(std::iter::repeat_n(times(shadow, alpha), cut.len()));
            }
            if ground {
                continue;
            }
            for [a, b] in mesh.outline_of(*range) {
                let a = project([a[0], a[1]]);
                let b = project([b[0], b[1]]);
                if let Some(segment) = clip_segment([a, b], clip) {
                    out.outline.push(segment);
                    out.outline_rgba.push(times(outline, alpha));
                }
            }
        }
        if ground {
            out.ground_len = out.fill.len();
        }
    }
    out
}

/// The planes' draw order: the ground, then the upper planes by
/// ascending mean height (the game's up is `-z`: the largest mean `z` first).
#[must_use]
pub fn draw_order(overlay: &PathingOverlay) -> Vec<usize> {
    let mut order: Vec<usize> = (0..overlay.planes.len()).collect();
    order.sort_by(|&a, &b| {
        let key = |i: usize| overlay.planes.get(i).map_or(0.0, |p| p.mean_height);
        (a != 0).cmp(&(b != 0)).then(key(b).total_cmp(&key(a)))
    });
    order
}

/// The polygon cut's two buffers, kept across triangles.
#[derive(Default)]
struct Cut {
    a: Vec<Vertex>,
    b: Vec<Vertex>,
}

impl Cut {
    /// `tri` cut at `clip` (Sutherland-Hodgman on the first two components,
    /// the rest interpolated), appended to `out` as a fan.
    fn triangle(&mut self, tri: [Vertex; 3], clip: &ConvexClip, out: &mut Vec<Vertex>) {
        let mut whole = true;
        for &(n, d) in &clip.sides {
            let outside = tri.map(|p| n[0] * p[0] + n[1] * p[1] > d);
            if outside.iter().all(|&o| o) {
                return;
            }
            whole &= !outside.iter().any(|&o| o);
        }
        if whole {
            out.extend(tri);
            return;
        }
        self.a.clear();
        self.a.extend(tri);
        for &(n, d) in &clip.sides {
            self.b.clear();
            let side = |p: &Vertex| n[0] * p[0] + n[1] * p[1] - d;
            for (p, q) in self.a.iter().zip(self.a.iter().cycle().skip(1)) {
                let (dp, dq) = (side(p), side(q));
                if dp <= 0.0 {
                    self.b.push(*p);
                }
                if (dp <= 0.0) != (dq <= 0.0) {
                    let t = dp / (dp - dq);
                    let mut v = *p;
                    for (k, value) in v.iter_mut().enumerate() {
                        if let (Some(pk), Some(qk)) = (p.get(k), q.get(k)) {
                            *value = pk + (qk - pk) * t;
                        }
                    }
                    self.b.push(v);
                }
            }
            std::mem::swap(&mut self.a, &mut self.b);
            if self.a.len() < 3 {
                return;
            }
        }
        let Some((&first, rest)) = self.a.split_first() else {
            return;
        };
        for pair in rest.windows(2) {
            if let &[p, q] = pair {
                out.extend([first, p, q]);
            }
        }
    }
}

/// `[a, b]` cut at `clip` (Cyrus-Beck); `None` when none of it is inside.
fn clip_segment([a, b]: [[f32; 2]; 2], clip: &ConvexClip) -> Option<[[f32; 2]; 2]> {
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for &(n, d) in &clip.sides {
        let da = n[0] * a[0] + n[1] * a[1] - d;
        let db = n[0] * b[0] + n[1] * b[1] - d;
        if da > 0.0 && db > 0.0 {
            return None;
        }
        if da > 0.0 {
            t0 = t0.max(da / (da - db));
        } else if db > 0.0 {
            t1 = t1.min(da / (da - db));
        }
        if t0 > t1 {
            return None;
        }
    }
    let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    Some([at(t0), at(t1)])
}

/// `d` cut at `clip`: its triangle lists (shadow, ground with its `ground_uv`,
/// the rest) and outline segments, a cut triangle's colour its first
/// vertex's (the layers this cuts are flat per triangle). The Vanquish
/// overlay's static layer on the compass disc.
#[must_use]
pub fn clip_draw(d: &PathingDraw, clip: &ConvexClip) -> PathingDraw {
    let mut out = PathingDraw {
        flat: d.flat,
        ..PathingDraw::default()
    };
    let mut cut = Cut::default();
    let mut verts: Vec<Vertex> = Vec::new();
    let tris = |points: &[[f32; 2]]| points.as_chunks::<3>().0.to_vec();
    for (k, tri) in tris(&d.shadow).iter().enumerate() {
        verts.clear();
        cut.triangle(tri.map(|p| [p[0], p[1], 0.0, 0.0, 0.0]), clip, &mut verts);
        let colour = d
            .shadow_rgba
            .get(k.saturating_mul(3))
            .copied()
            .unwrap_or([0; 4]);
        out.shadow.extend(verts.iter().map(|v| [v[0], v[1]]));
        out.shadow_rgba
            .extend(std::iter::repeat_n(colour, verts.len()));
    }
    let ground = d.ground_len.min(d.fill.len());
    for (k, tri) in tris(&d.fill).iter().enumerate() {
        let first = k.saturating_mul(3);
        let in_ground = first < ground;
        let uv = |i: usize| {
            d.ground_uv
                .get(first.saturating_add(i))
                .copied()
                .unwrap_or([0.0; 2])
        };
        let vertex = |i: usize| {
            let p = tri.get(i).copied().unwrap_or([0.0; 2]);
            let [u, v] = if in_ground { uv(i) } else { [0.0; 2] };
            [p[0], p[1], u, v, 0.0]
        };
        verts.clear();
        cut.triangle([vertex(0), vertex(1), vertex(2)], clip, &mut verts);
        let colour = d.fill_rgba.get(first).copied().unwrap_or([0; 4]);
        for v in &verts {
            out.fill.push([v[0], v[1]]);
            out.fill_rgba.push(colour);
            if in_ground && !d.ground_uv.is_empty() {
                out.ground_uv.push([v[2], v[3]]);
            }
        }
        if in_ground {
            out.ground_len = out.fill.len();
        }
    }
    for (seg, colour) in d.outline.iter().zip(&d.outline_rgba) {
        if let Some(s) = clip_segment(*seg, clip) {
            out.outline.push(s);
            out.outline_rgba.push(*colour);
        }
    }
    out
}
