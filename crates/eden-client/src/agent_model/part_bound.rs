//! A part's own bound as it stands: what the client sorts a model's parts by
//! where a queue band is drawn back to front.
//!
//! The client keeps one rest sphere per transform group (the centre of the
//! box round the group's vertices, out to its farthest vertex), carries each
//! through the group's matrix, and bounds the lot by the box round them: its
//! centre, and half its diagonal as the radius. A part of one group that is
//! only moved keeps its rest sphere.

use eden_math::v3;

use super::cloth::max_scale;
use super::emitter_vertices::read_vec3;
use super::model::AgentModel;
use crate::geometry::CharacterGeometry;
use crate::props::animation::PaletteRows;

/// A sphere: centre and radius.
pub type Sphere = ([f32; 3], f32);

/// A part's rest spheres, by transform group.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RestBound {
    groups: Vec<(usize, Sphere)>,
}

impl RestBound {
    /// Part `index` of `model` at rest; empty for a part it does not have.
    #[must_use]
    pub fn of(model: &AgentModel, index: usize) -> Self {
        model
            .part(index)
            .map_or_else(Self::default, |(desc, bytes, ..)| {
                Self::of_block(desc, bytes)
            })
    }

    /// Part `index` of the pregame character `geometry` at rest; empty for a
    /// part it does not have.
    #[must_use]
    pub fn of_character(geometry: &CharacterGeometry, index: usize) -> Self {
        geometry
            .part(index)
            .map_or_else(Self::default, |(desc, bytes, ..)| {
                Self::of_block(desc, bytes)
            })
    }

    /// The rest spheres of the vertex block `bytes` laid out as `desc`.
    #[must_use]
    pub fn of_block(desc: eden_assets::model::MeshDesc, bytes: &[u8]) -> Self {
        let position_at = usize::from(desc.position_offset);
        let group_at = desc.group_offset.map(|o| usize::from(o.get()));
        Self::of_vertices(
            bytes
                .chunks_exact(usize::from(desc.stride.get()))
                .filter_map(|vertex| {
                    let group = group_at
                        .and_then(|at| vertex.get(at..at.checked_add(4)?))
                        .and_then(|b| b.try_into().ok())
                        .map_or(0, u32::from_le_bytes);
                    Some((
                        usize::try_from(group).ok()?,
                        read_vec3(vertex, position_at)?,
                    ))
                }),
        )
    }

    /// The rest spheres of `vertices`, each with its transform group.
    fn of_vertices(vertices: impl Iterator<Item = (usize, [f32; 3])>) -> Self {
        let mut by_group: std::collections::BTreeMap<usize, Vec<[f32; 3]>> =
            std::collections::BTreeMap::new();
        for (group, at) in vertices {
            by_group.entry(group).or_default().push(at);
        }
        let groups = by_group
            .into_iter()
            .filter_map(|(group, points)| {
                let (min, max) = box_of(points.iter().map(|p| (*p, *p)))?;
                let centre = middle(min, max);
                let radius = points
                    .iter()
                    .map(|p| distance(*p, centre))
                    .fold(0.0, f32::max);
                Some((group, (centre, radius)))
            })
            .collect();
        Self { groups }
    }

    /// The bound under `palette`, a matrix per group (a group past its end
    /// takes the last, as the vertex shader does); `None` without either.
    #[must_use]
    pub fn posed(&self, palette: &[PaletteRows]) -> Option<Sphere> {
        let last = palette.last()?;
        let rows = |group: usize| palette.get(group).unwrap_or(last);
        if let [(group, (centre, radius))] = self.groups.as_slice()
            && only_moves(rows(*group))
        {
            return Some((placed(rows(*group), *centre), *radius));
        }
        let (min, max) = box_of(self.groups.iter().map(|&(group, (centre, radius))| {
            let rows = rows(group);
            let at = placed(rows, centre);
            let reach = radius * max_scale(rows);
            (at.map(|v| v - reach), at.map(|v| v + reach))
        }))?;
        Some((middle(min, max), distance(min, max) * 0.5))
    }
}

/// The area of part `index` of `model` at rest, all its triangles together;
/// 0 for a part it does not have.
#[must_use]
pub fn rest_area(model: &AgentModel, index: usize) -> f32 {
    model.part(index).map_or(0.0, |(desc, bytes, indices, ..)| {
        let stride = usize::from(desc.stride.get());
        let first = usize::from(desc.position_offset);
        area(indices, |vertex| {
            let at = vertex.checked_mul(stride)?.checked_add(first)?;
            read_vec3(bytes, at)
        })
    })
}

/// The area of the triangles `indices`, 16 bits each, whose corners are where
/// `position` has them.
fn area(indices: &[u8], position: impl Fn(usize) -> Option<[f32; 3]>) -> f32 {
    triangles(indices, position).map(area_of).sum()
}

/// The area of one triangle.
fn area_of([a, b, c]: [[f32; 3]; 3]) -> f32 {
    0.5 * v3::length(v3::cross(v3::sub(b, a), v3::sub(c, a)))
}

/// The triangles `indices`, 16 bits each, by what `corner` says of a vertex;
/// one with a vertex it does not know is left out.
fn triangles<T>(
    indices: &[u8],
    corner: impl Fn(usize) -> Option<T>,
) -> impl Iterator<Item = [T; 3]> {
    let (indices, _) = indices.as_chunks::<2>();
    let (triangles, _) = indices.as_chunks::<3>();
    triangles.iter().filter_map(move |triangle| {
        let [a, b, c] = triangle.map(|index| corner(usize::from(u16::from_le_bytes(index))));
        Some([a?, b?, c?])
    })
}

/// A place on a part's texture, and the area of the part it stands for.
pub type TexelShare = ([f32; 2], f32);

/// Where part `index` of `model` shows its texture, four places a triangle;
/// none for a part it does not have, or without texture coordinates.
#[must_use]
pub fn rest_texels(model: &AgentModel, index: usize) -> Vec<TexelShare> {
    let Some((desc, bytes, indices, ..)) = model.part(index) else {
        return Vec::new();
    };
    let Some(uv) = desc.texcoord0_offset.map(|at| usize::from(at.get())) else {
        return Vec::new();
    };
    let stride = usize::from(desc.stride.get());
    let position = usize::from(desc.position_offset);
    texels(indices, |vertex| {
        let vertex = bytes.get(vertex.checked_mul(stride)?..)?;
        let [u0, u1, u2, u3, v0, v1, v2, v3] = *vertex.get(uv..)?.first_chunk()?;
        let uv = [[u0, u1, u2, u3], [v0, v1, v2, v3]].map(f32::from_le_bytes);
        Some((read_vec3(vertex, position)?, uv))
    })
}

/// [`rest_texels`] of the triangles `indices`, with the place and the texture
/// coordinates `corner` has for a vertex.
fn texels(
    indices: &[u8],
    corner: impl Fn(usize) -> Option<([f32; 3], [f32; 2])>,
) -> Vec<TexelShare> {
    // The middles of the four triangles its sides' middles cut it into.
    const MIDDLES: [[f32; 3]; 4] = [
        [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
        [2.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0],
        [1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
        [1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0],
    ];
    triangles(indices, corner)
        .flat_map(|[(a, [ua, va]), (b, [ub, vb]), (c, [uc, vc])]| {
            let share = 0.25 * area_of([a, b, c]);
            MIDDLES.map(|[i, j, k]| {
                let at = [ua * i + ub * j + uc * k, va * i + vb * j + vc * k];
                (at, share)
            })
        })
        .collect()
}

/// The box round `boxes`, each `(min, max)`; `None` for none.
fn box_of(boxes: impl Iterator<Item = ([f32; 3], [f32; 3])>) -> Option<([f32; 3], [f32; 3])> {
    boxes.reduce(super::clouds::union)
}

/// The point halfway between `a` and `b`.
fn middle(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[0].midpoint(b[0]),
        a[1].midpoint(b[1]),
        a[2].midpoint(b[2]),
    ]
}

/// How far `a` is from `b`.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

/// `p` through `rows`.
fn placed(rows: &PaletteRows, p: [f32; 3]) -> [f32; 3] {
    rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

/// Whether `rows` neither turn nor scale.
fn only_moves(rows: &PaletteRows) -> bool {
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0_f32]];
    rows.iter().zip(identity).all(|(row, unit)| {
        row.iter()
            .zip(unit)
            .all(|(a, b)| (a - b).abs() <= f32::EPSILON)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: PaletteRows = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    fn moved(mut rows: PaletteRows, by: [f32; 3]) -> PaletteRows {
        for (row, by) in rows.iter_mut().zip(by) {
            row[3] = by;
        }
        rows
    }

    fn near(bound: Option<Sphere>, centre: [f32; 3], radius: f32) {
        let (at, r) = bound.expect("a bound");
        assert!(distance(at, centre) < 1e-4, "centre {at:?}");
        assert!((r - radius).abs() < 1e-4, "radius {r}");
    }

    /// A square of 4 by 4 out of two triangles, and one that names a vertex
    /// that is not there.
    ///
    /// Fails without the half.
    #[test]
    fn the_area_is_that_of_all_triangles() {
        let square = [
            [0.0, 0.0, 7.0],
            [4.0, 0.0, 7.0],
            [4.0, 4.0, 7.0],
            [0.0, 4.0, 7.0],
        ];
        let indices: Vec<u8> = [0_u16, 1, 2, 0, 2, 3, 0, 1, 9]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let at = |vertex: usize| square.get(vertex).copied();
        assert!((area(&indices, at) - 16.0).abs() < 1e-4);
        assert!(area(&[], at).abs() < 1e-9);
    }

    /// A part's places on its texture stand for its whole area, each triangle
    /// for its own; one with a vertex that is not there for none.
    ///
    /// Fails when every triangle counts alike.
    #[test]
    fn the_texels_stand_for_the_area_that_shows_them() {
        // A triangle of 8 on the left half of the texture, one of 2 on the right.
        let corners = [
            ([0.0, 0.0, 7.0], [0.0, 0.0]),
            ([4.0, 0.0, 7.0], [0.4, 0.0]),
            ([0.0, 4.0, 7.0], [0.0, 1.0]),
            ([9.0, 0.0, 7.0], [0.6, 0.0]),
            ([11.0, 0.0, 7.0], [1.0, 0.0]),
            ([9.0, 2.0, 7.0], [0.6, 1.0]),
        ];
        let indices: Vec<u8> = [0_u16, 1, 2, 3, 4, 5, 0, 1, 9]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let found = texels(&indices, |vertex| corners.get(vertex).copied());
        assert_eq!(found.len(), 8);
        let of = |right: bool| -> f32 {
            let here = found.iter().filter(|([u, _], _)| (*u > 0.5) == right);
            here.map(|&(_, share)| share).sum()
        };
        assert!((of(false) - 8.0).abs() < 1e-4 && (of(true) - 2.0).abs() < 1e-4);
        assert!(found.iter().all(|&([_, v], _)| v > 0.0 && v < 1.0));
    }

    /// **One group only moved keeps its rest sphere** (the farthest vertex,
    /// not the box's corner), and turned it is the box round that sphere.
    /// Fails on the half diagonal of the vertices' box as the rest radius
    /// (2.236 for 2), or the box round the sphere for a moved group.
    #[test]
    fn one_moved_group_keeps_its_rest_sphere() {
        let bound = RestBound::of_vertices(
            [
                (0, [-2.0, 0.0, 0.0]),
                (0, [2.0, 0.0, 0.0]),
                (0, [0.0, 1.0, 0.0]),
                (0, [0.0, -1.0, 0.0]),
            ]
            .into_iter(),
        );
        near(
            bound.posed(&[moved(REST, [10.0, 0.0, 5.0])]),
            [10.0, 0.0, 5.0],
            2.0,
        );
        let turned = [
            [0.0, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        near(bound.posed(&[turned]), [0.0; 3], 2.0 * 3.0_f32.sqrt());
    }

    /// **Each group goes with its own matrix, scaled with it**, and a group
    /// past the palette takes the last one. Fails on every group under the
    /// first matrix, the radius left unscaled, or the group dropped.
    #[test]
    fn every_group_is_bounded_where_its_matrix_puts_it() {
        let pair = |at: f32| [[at - 1.0, 0.0, 0.0], [at + 1.0, 0.0, 0.0]];
        let bound = RestBound::of_vertices(
            pair(0.0)
                .map(|p| (0, p))
                .into_iter()
                .chain(pair(10.0).map(|p| (3, p))),
        );
        let doubled = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0, 0.0],
            [0.0, 0.0, 2.0, 0.0],
        ];
        // Spheres of 1 at x 0 and of 2 at x 20: x -1..22, y and z -2..2.
        near(
            bound.posed(&[REST, doubled]),
            [10.5, 0.0, 0.0],
            (23.0_f32 * 23.0 + 4.0 * 4.0 + 4.0 * 4.0).sqrt() * 0.5,
        );
        assert_eq!(bound.posed(&[]), None);
        assert_eq!(RestBound::default().posed(&[REST]), None);
    }
}
