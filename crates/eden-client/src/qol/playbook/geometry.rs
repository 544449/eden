//! GWToolbox's playbook shape geometry (`Utils/ShapeGeometry.cpp`,
//! `Windows/Playbooks/PlaybookGeometry.cpp`): an entry's outline path and its
//! direction arrows, game units, shared by the map overlays, the ground and
//! the editor's map.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `PlaybookFile::IsDrawn` | [`is_drawn`] |
//! | `PlaybookGeometry::CardOutline` | [`outline`] |
//! | `PlaybookGeometry::CardArrows` (`HasArrows`, the default size) | [`arrows`] |
//! | `ShapeGeometry::Arrows`, `AppendArrow` | [`arrow_triangles`] |
//!
//! **OURS**: at most [`MAX_ARROWS`] arrows per path, so a file's tiny
//! spacing on a long path cannot make an unbounded list.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `Utils/ShapeGeometry.cpp`, `Windows/Playbooks/PlaybookGeometry.cpp` (MIT).

use super::{Card, EntryKind};
use crate::maps::overlay::ring_points;

/// `arrow_length_per_thickness`: an arrow's size when `arrow_size` is 0.
pub const ARROW_PER_THICKNESS: f32 = 3.0;
/// The most arrows one path gets (module docs).
pub const MAX_ARROWS: usize = 4096;
/// A segment shorter than this has no direction (`1e-3f`).
const MIN_SEGMENT: f32 = 1e-3;

/// One filled triangle, game units.
pub type Triangle = [[f32; 2]; 3];

/// `IsDrawn`: the file's `draw`, else everything but instructions.
#[must_use]
pub fn is_drawn(card: &Card) -> bool {
    card.draw.unwrap_or(card.kind != EntryKind::Instruction)
}

/// `CardOutline`: a line's first two points; a polygon's corners (three or
/// more), closed only when filled; a circle's or instruction's ring, closed.
#[must_use]
pub fn outline(card: &Card) -> Option<Vec<[f32; 2]>> {
    let mut path = match card.kind {
        EntryKind::Line => {
            return match card.points[..] {
                [a, b, ..] => Some(vec![a, b]),
                _ => None,
            };
        }
        EntryKind::Polygon => {
            if card.points.len() < 3 {
                return None;
            }
            card.points.clone()
        }
        EntryKind::Circle | EntryKind::Instruction => ring_points(card.location, card.radius),
    };
    if card.kind != EntryKind::Polygon || card.filled {
        path.extend(path.first().copied());
    }
    Some(path)
}

/// `CardArrows`: a directional, unfilled line or polygon's arrows along its
/// outline, `arrow_size` long (0: [`ARROW_PER_THICKNESS`] times the
/// thickness), `arrow_spacing` apart (0: one per segment).
#[must_use]
pub fn arrows(card: &Card) -> Vec<Triangle> {
    let has =
        card.direction && !card.filled && matches!(card.kind, EntryKind::Line | EntryKind::Polygon);
    let Some(path) = outline(card).filter(|_| has) else {
        return Vec::new();
    };
    #[allow(clippy::cast_precision_loss, reason = "a thickness of a few hundred")]
    let size = if card.arrow_size > 0.0 {
        card.arrow_size
    } else {
        card.thickness as f32 * ARROW_PER_THICKNESS
    };
    arrow_triangles(&path, size, card.arrow_spacing)
}

/// `ShapeGeometry::Arrows`: with `spacing` 0 (or less) one arrow at each
/// segment's middle; else one every `spacing` along the path, the first
/// half a spacing in. Each points from a corner toward the next.
#[must_use]
pub fn arrow_triangles(path: &[[f32; 2]], size: f32, spacing: f32) -> Vec<Triangle> {
    let mut out = Vec::new();
    if path.len() < 2 || size.is_nan() || size <= 0.0 {
        return out;
    }
    if spacing.is_nan() || spacing <= 0.0 {
        for w in path.windows(2).take(MAX_ARROWS) {
            if let &[a, b] = w {
                let mid = [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])];
                push_arrow(&mut out, (a, b), mid, size);
            }
        }
        return out;
    }
    let mut travelled = 0.0_f32;
    let mut next = spacing * 0.5;
    for w in path.windows(2) {
        let &[a, b] = w else {
            continue;
        };
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if length < MIN_SEGMENT {
            continue;
        }
        while next <= travelled + length && out.len() < MAX_ARROWS {
            let t = (next - travelled) / length;
            let at = [
                (b[0] - a[0]).mul_add(t, a[0]),
                (b[1] - a[1]).mul_add(t, a[1]),
            ];
            push_arrow(&mut out, (a, b), at, size);
            next += spacing;
        }
        travelled += length;
    }
    out
}

/// `AppendArrow`: a triangle at `at` pointing along `from → to`, its tip
/// `size` ahead, its base `size` behind and `size` wide.
fn push_arrow(out: &mut Vec<Triangle>, (from, to): ([f32; 2], [f32; 2]), at: [f32; 2], size: f32) {
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    if length < MIN_SEGMENT {
        return;
    }
    let (ux, uy) = ((to[0] - from[0]) / length, (to[1] - from[1]) / length);
    let half = size * 0.5;
    let tip = [ux.mul_add(size, at[0]), uy.mul_add(size, at[1])];
    let base = [(-ux).mul_add(size, at[0]), (-uy).mul_add(size, at[1])];
    let left = [(-uy).mul_add(half, base[0]), ux.mul_add(half, base[1])];
    let right = [uy.mul_add(half, base[0]), (-ux).mul_add(half, base[1])];
    out.push([tip, left, right]);
}
