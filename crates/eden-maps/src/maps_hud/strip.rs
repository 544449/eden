//! A strip on the ground as wide as a line's width in game units
//! (`GenericPolyRenderable`'s `thickness`): the playbooks' outlines
//! ([`super::ground_shapes`]) and the quest line ([`super::ribbon`]).
//! Flat triangles round the line ([`strip_triangles`]), so it narrows with
//! distance as the ground does; where it is under a pixel wide a centre line
//! one pixel wide fades in as much as the strip falls short (`min_line` in
//! the pixel shader).
//!
//! Cut along the terrain's triangles, so that it does not sink into uneven
//! ground between its corners. Level across unless it is wide
//! ([`drape_strip`]; GWToolbox gives each edge its own ground's height).
//!
//! Source: GWToolbox++ `GameWorldRenderer.cpp` (`Prepare`, `Draw`),
//! `game_world_renderer_dotted_ps.hlsl`.

use std::collections::HashMap;

use eden_client::maps::ground_shapes::strip_triangles;
use eden_client::pick::MapPick;
use eden_client::quest_path::drape::{self, Lattice, LineStyle, LineView};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

/// A draped strip.
#[derive(Debug)]
pub(super) struct Strip {
    /// Its width, game units.
    pub(super) width: f32,
    /// Triangle-list corners.
    pub(super) corners: Vec<[f32; 3]>,
    /// The centre line, drawn where the strip is under a pixel wide.
    centre: Vec<[f32; 3]>,
}

impl Strip {
    /// This frame's triangles in `colour`, faded, and with `style.dotted`
    /// dashed, by the distance from the view's target; the centre line where
    /// the strip is under a pixel wide.
    pub(super) fn push(
        &self,
        out: &mut Vec<ParticleVertex>,
        colour: [u8; 4],
        (view, style): (&LineView, &LineStyle),
    ) {
        out.extend(
            drape::shown_triangles(&self.corners, view.target, style)
                .into_iter()
                .map(|(position, f)| ParticleVertex {
                    position,
                    colour: faded(colour, f),
                    uv: [0.0, 0.0],
                }),
        );
        let pixel_wide = LineStyle {
            thickness_px: 1.0,
            ..*style
        };
        let share = |p| centre_share(p, self.width, view);
        for pair in self.centre.windows(2) {
            if pair.iter().all(|&p| share(p) <= 0.0) {
                continue;
            }
            out.extend(
                drape::line_triangles(pair, view, &pixel_wide)
                    .into_iter()
                    .map(|(position, f)| ParticleVertex {
                        position,
                        colour: faded_alpha(faded(colour, f), share(position)),
                        uv: [0.0, 0.0],
                    }),
            );
        }
    }
}

/// `0xAARRGGBB` as RGBA bytes.
pub(super) const fn rgba_bytes(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// `colour` times `f` (0..=1).
pub(super) fn faded(colour: [u8; 4], f: f32) -> [u8; 4] {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a byte times a factor in 0..=1"
    )]
    colour.map(|c| (f32::from(c) * f).round() as u8)
}

/// `colour` with its alpha times `f` (0..=1).
pub(super) fn faded_alpha(colour: [u8; 4], f: f32) -> [u8; 4] {
    let [red, green, blue, _] = colour;
    let [.., alpha] = faded(colour, f);
    [red, green, blue, alpha]
}

/// The lifted centre line over one segment of the path.
struct CentreHeights<'a> {
    from: [f32; 2],
    along: [f32; 2],
    line: &'a [[f32; 3]],
}

impl<'a> CentreHeights<'a> {
    /// The part of the centre line `ahead` over the segment `a..b`, which is taken off it (its
    /// last point begins the next one).
    fn cut(ahead: &mut &'a [[f32; 3]], a: [f32; 2], b: [f32; 2]) -> Self {
        let bits = b.map(f32::to_bits);
        let end = ahead
            .iter()
            .skip(1)
            .position(|p| [p[0].to_bits(), p[1].to_bits()] == bits)
            .map_or(ahead.len(), |i| i.saturating_add(1));
        let line = ahead.get(..=end).unwrap_or(ahead);
        *ahead = ahead.get(end..).unwrap_or_default();
        Self {
            from: a,
            along: [b[0] - a[0], b[1] - a[1]],
            line,
        }
    }

    /// The centre's height beside `p`, and how far `p` is from it.
    fn at(&self, p: [f32; 2]) -> (f32, f32) {
        let [dx, dy] = self.along;
        let length = dx.hypot(dy).max(f32::MIN_POSITIVE);
        let reach = |q: [f32; 2]| {
            (dx / length).mul_add(q[0] - self.from[0], dy / length * (q[1] - self.from[1]))
        };
        let along = reach(p);
        // The joints reach past the segment's ends.
        let past = (along - along.clamp(0.0, length)).abs();
        let aside = (dx / length)
            .mul_add(p[1] - self.from[1], -(dy / length * (p[0] - self.from[0])))
            .hypot(past);
        let mut height = self.line.first().map_or(0.0, |q| q[2]);
        for pair in self.line.windows(2) {
            let &[q, r] = pair else {
                continue;
            };
            let (start, end) = (reach([q[0], q[1]]), reach([r[0], r[1]]));
            if along <= start {
                break;
            }
            let share = ((along - start) / (end - start).max(f32::MIN_POSITIVE)).min(1.0);
            height = (r[2] - q[2]).mul_add(share, q[2]);
        }
        (height, aside)
    }
}

/// The line `points` (each on its plane in `planes`, the terrain's when
/// missing) as a strip `width` wide (`Prepare`'s thick outline), its heights
/// from `seed`, else the first point's own plane: the centre in steps along
/// each edge, the strip round it cut along the terrain's triangles, `lift`
/// above the ground.
///
/// Across, a strip no wider than twice the lift is level at its centre's
/// height. A wider one follows the ground, each corner on the walkable surface
/// nearest the centre's height and no steeper than 45 degrees from it.
/// Otherwise, on steep ground or with one edge off the walkable area (no
/// height there), the strip would stand on its side and look thicker.
pub(super) fn drape_strip(
    (points, planes): (&[[f32; 2]], &[u32]),
    width: f32,
    (seed, lift, steps): (Option<f32>, f32, u32),
    (pick, map): (&MapPick, Option<&PathMap>),
) -> Strip {
    let lattice = super::ribbon::lattice(pick);
    let mut alt = |p, prev| super::ribbon::surface(map, pick, p, prev);
    let centre = drape::centre_line_lifted(points, planes, (lattice, seed, lift, steps), &mut alt);
    let path: Vec<[f32; 2]> = drape::samples_stepped(points, &[], None, steps)
        .iter()
        .map(|s| s.at)
        .collect();
    let segments = if width > 0.0 {
        strip_triangles(&path, width)
    } else {
        Vec::new()
    };
    // A strip over more cells than a fill may cover keeps its own triangles.
    let length: f32 = path
        .windows(2)
        .map(|w| match w {
            &[a, b] => (b[0] - a[0]).hypot(b[1] - a[1]),
            _ => 0.0,
        })
        .sum();
    let cells = length * width / (drape::CELL * drape::CELL);
    let lattice: Option<Lattice> = lattice.filter(|_| cells <= drape::MAX_FILL_CELLS);
    let plane = planes.first().copied().unwrap_or(0);
    // Inside the lift a strip clears any slope it is on lying level.
    let level = width * 0.5 <= lift;
    let mut corners = Vec::new();
    let mut hops = path.windows(2);
    let mut ahead = centre.as_slice();
    for segment in segments {
        let Some(&[a, b]) = hops.next() else {
            break;
        };
        let ground = CentreHeights::cut(&mut ahead, a, b);
        let tris = match lattice {
            Some(lattice) => drape::clip_to_lattice(&segment, lattice),
            None => segment.to_vec(),
        };
        // Pieces share corners inside a segment only: a path may pass over itself.
        let mut known: HashMap<[u32; 2], f32> = HashMap::new();
        for p in tris.into_iter().flatten() {
            let height = *known.entry(p.map(f32::to_bits)).or_insert_with(|| {
                let (lifted, aside) = ground.at(p);
                if level {
                    return lifted;
                }
                let middle = lifted + lift;
                let own = alt(MapPoint::new(p[0], p[1], plane), Some(middle)).unwrap_or(middle);
                own.clamp(middle - aside, middle + aside) - lift
            });
            corners.push([p[0], p[1], height]);
        }
    }
    // No height known anywhere: nothing to lie on.
    if centre.is_empty() {
        corners.clear();
    }
    Strip {
        width,
        corners,
        centre,
    }
}

/// How much of the centre line shows at `p`: as much as a strip `width` wide
/// is narrower than a pixel there (`saturate(1 - strip_pixels)`).
fn centre_share(p: [f32; 3], width: f32, view: &LineView) -> f32 {
    let e = view.eye;
    let distance = ((p[0] - e[0]).powi(2) + (p[1] - e[1]).powi(2) + (p[2] - e[2]).powi(2)).sqrt();
    let pixel = distance.max(1.0) * view.px_per_distance;
    if pixel > 0.0 {
        (1.0 - width / pixel).clamp(0.0, 1.0)
    } else {
        0.0
    }
}
