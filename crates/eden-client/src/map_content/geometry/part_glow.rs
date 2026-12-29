//! Which parts of the map's models glow, and where.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT): `MeasureGlow`.

use std::collections::BTreeMap;

use eden_assets::material::BlendFactor;
use eden_assets::model::PoseMatrix;

use crate::agent_model::part_bound::Sphere;
use crate::geometry::GeometryPart;

/// A part that adds to the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartGlow {
    /// The middle and half the extent of its largest transform group, as the
    /// model stands at rest.
    pub sphere: Sphere,
}

impl PartGlow {
    /// `part`'s, in the model's space; `None`: it adds nothing.
    pub(super) fn of(part: &GeometryPart) -> Option<Self> {
        let state = super::draw_state_of(part.blend);
        let one = BlendFactor::One.d3d_value();
        if state.blend.is_none_or(|(_, to)| to != one) {
            return None;
        }
        Some(Self {
            sphere: largest_group(part)?,
        })
    }

    /// This one of a model placed by `root`.
    #[must_use]
    pub fn placed(self, root: &PoseMatrix) -> Self {
        let (middle, half) = self.sphere;
        let scale = root.rows.iter().map(|[x, ..]| x * x).sum::<f32>().sqrt();
        Self {
            sphere: (root.transform_point(middle), half * scale),
        }
    }
}

/// The middle and half the extent of the box around the transform group with
/// the most vertices.
fn largest_group(part: &GeometryPart) -> Option<Sphere> {
    let at = usize::from(part.desc.position_offset);
    let group_at = part.desc.group_offset.map(|o| usize::from(o.get()));
    let mut groups: BTreeMap<u32, (usize, [f32; 3], [f32; 3])> = BTreeMap::new();
    for vertex in part
        .vertices
        .chunks_exact(usize::from(part.desc.stride.get()))
    {
        let group = group_at
            .and_then(|at| vertex.get(at..)?.first_chunk())
            .map_or(0, |bytes| u32::from_le_bytes(*bytes));
        let place = super::read_vec3(vertex.get(at..)?);
        let (count, low, high) = groups.entry(group).or_insert((0, place, place));
        *count = count.saturating_add(1);
        for ((low, high), v) in low.iter_mut().zip(high).zip(place) {
            *low = low.min(v);
            *high = high.max(v);
        }
    }
    let (_, low, high) = groups.into_values().max_by_key(|&(count, ..)| count)?;
    let half = eden_math::v3::scale(eden_math::v3::sub(high, low), 0.5);
    Some((eden_math::v3::add(low, half), eden_math::v3::length(half)))
}

#[cfg(test)]
mod tests {
    use super::super::bake_instance;
    use super::super::tests::{geoset, instance};
    use super::*;

    /// A baked part that adds glows from its middle, as large as the model's
    /// own box and not the turned one's; one that covers does not glow.
    ///
    /// Fails when the baked box is used in place of the model's, or its scale
    /// is left out.
    #[test]
    fn a_part_glows_where_it_stands() {
        // Its box is 8 x 4 x 6 around (1, 2, 3).
        let corners = [[-3.0, 0.0, 0.0], [5.0, 0.0, 6.0], [1.0, 4.0, 0.0]];
        let mut part = geoset(&corners, &[[0.0; 3]; 3]);
        let turned = std::f32::consts::FRAC_1_SQRT_2;
        let basis = [[0.0, 0.0, -1.0], [turned, turned, 0.0]];
        let prop = instance(basis, [100.0, 200.0, 300.0], 2.0);
        assert_eq!(bake_instance(&part, &prop).glow, None, "opaque");
        for (op, glows) in [(3, true), (4, true), (7, false)] {
            part.blend.op = Some(op);
            let baked = bake_instance(&part, &prop);
            assert_eq!(baked.glow.is_some(), glows, "op {op}");
            let Some(PartGlow { sphere }) = baked.glow else {
                continue;
            };
            let (middle, half) = sphere;
            let expected = [100.0 + 6.0 * turned, 200.0 + 2.0 * turned, 306.0];
            let off = eden_math::v3::length(eden_math::v3::sub(middle, expected));
            assert!(off < 1e-3, "{middle:?}, not {expected:?}");
            assert!((half - 116.0_f32.sqrt()).abs() < 1e-3, "{half}");
        }
    }

    /// Fails with the box of all groups.
    #[test]
    fn the_largest_group_is_what_glows() {
        let corners = [[0.0; 3], [0.0, 8.0, 0.0], [0.0, 4.0, 0.0], [90.0, 0.0, 0.0]];
        let mut part = geoset(&corners, &[[0.0; 3]; 4]);
        part.blend.op = Some(3);
        // The first word of the normals is the group.
        part.desc.group_offset = part.desc.normal_offset.take();
        let last = part.vertices.len() - 12;
        part.vertices[last..last + 4].copy_from_slice(&1_u32.to_le_bytes());
        let glow = PartGlow::of(&part).expect("it adds");
        assert_eq!(glow.sphere, ([0.0, 4.0, 0.0], 4.0));
    }
}
