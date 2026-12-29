//! A flat-shaded upright cylinder: the explorer Effect viewer's dummy
//! (**OURS**: the client draws nothing like it). Authored with its foot at
//! the origin and its top at `−height` (the game's up is `−Z`); placed with
//! [`Cylinder::transform_at`], moved with [`Scene::set_transform`].

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::{Scene, types::PartAppearance, types::PartGeometry, types::PartId, types::Subject};
use crate::{error::RenderError, mesh::Transform};

/// Bytes per vertex: position then normal, three `f32` each.
const STRIDE: u16 = 24;
/// The normal's offset in a vertex.
const NORMAL_OFFSET: u16 = 12;

/// The cylinder's shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cylinder {
    /// World units.
    pub radius: f32,
    /// World units, foot to top.
    pub height: f32,
    /// Sides around (3 to [`MAX_SIDES`]).
    pub sides: u16,
}

/// The most sides a cylinder draws: `3 × sides + 4` vertices fit `u16` indices.
pub const MAX_SIDES: u16 = 1024;

impl Cylinder {
    /// The model-to-world transform standing its foot at `at`.
    #[must_use]
    pub const fn transform_at(at: [f32; 3]) -> Transform {
        let [x, y, z] = at;
        Transform::from_rows([[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]])
    }

    /// Its world box standing at `at`.
    #[must_use]
    pub fn bounds_at(&self, at: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let [x, y, z] = at;
        let r = self.radius;
        ([x - r, y - r, z - self.height], [x + r, y + r, z])
    }

    /// The side and top-cap geometry and its descriptor: the side's two
    /// rings with outward normals, then the top cap's centre and ring with
    /// the up normal (`−Z`). No bottom: it stands on the ground.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "sides <= MAX_SIDES, so every index fits a u16"
    )]
    pub fn mesh(&self) -> (MeshDesc, Vec<u8>, Vec<u8>) {
        let sides = self.sides.clamp(3, MAX_SIDES);
        let mut vertices: Vec<([f32; 3], [f32; 3])> = Vec::new();
        let ring = |i: u16| {
            let a = f32::from(i) * std::f32::consts::TAU / f32::from(sides);
            (a.cos(), a.sin())
        };
        for i in 0..=sides {
            let (c, s) = ring(i);
            let (x, y) = (c * self.radius, s * self.radius);
            vertices.push(([x, y, 0.0], [c, s, 0.0]));
            vertices.push(([x, y, -self.height], [c, s, 0.0]));
        }
        let mut indices: Vec<u16> = Vec::new();
        for i in 0..sides {
            let a = i * 2;
            indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
        }
        let centre = u16::try_from(vertices.len()).unwrap_or(u16::MAX);
        vertices.push(([0.0, 0.0, -self.height], [0.0, 0.0, -1.0]));
        for i in 0..=sides {
            let (c, s) = ring(i);
            vertices.push((
                [c * self.radius, s * self.radius, -self.height],
                [0.0, 0.0, -1.0],
            ));
        }
        for i in 0..sides {
            let a = centre + 1 + i;
            indices.extend_from_slice(&[centre, a, a + 1]);
        }
        let desc = MeshDesc {
            vertex_count: u32::try_from(vertices.len()).unwrap_or(0),
            stride: NonZeroU16::new(STRIDE).unwrap_or(NonZeroU16::MAX),
            position_offset: 0,
            group_offset: None,
            normal_offset: NonZeroU16::new(NORMAL_OFFSET),
            texcoord0_offset: None,
            texcoord1_offset: None,
            texcoord2_offset: None,
            texcoord3_offset: None,
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count: u32::try_from(indices.len()).unwrap_or(0),
            index_width: 2,
        };
        let vertex_bytes = vertices
            .iter()
            .flat_map(|(p, n)| p.iter().chain(n).flat_map(|v| v.to_le_bytes()))
            .collect();
        let index_bytes = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        (desc, vertex_bytes, index_bytes)
    }
}

impl Scene {
    /// Loads `cylinder` standing at `at` as one part of `subject`.
    ///
    /// # Errors
    ///
    /// As [`Scene::load`].
    pub fn load_cylinder(
        &mut self,
        subject: Subject,
        cylinder: Cylinder,
        at: [f32; 3],
        appearance: PartAppearance,
    ) -> Result<PartId, RenderError> {
        let (desc, vertices, indices) = cylinder.mesh();
        let (min, max) = cylinder.bounds_at(at);
        self.load(
            subject,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min,
                max,
            },
            Cylinder::transform_at(at),
            appearance,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cylinder_mesh_is_closed_on_top_and_stands_on_its_foot() {
        let cylinder = Cylinder {
            radius: 12.0,
            height: 72.0,
            sides: 8,
        };
        let (desc, vertices, indices) = cylinder.mesh();
        // Side: 2 x 9 ring vertices; cap: centre + 9.
        assert_eq!(desc.vertex_count, 28);
        assert_eq!(vertices.len(), 28 * usize::from(STRIDE));
        // Side: 8 quads; cap: 8 triangles.
        assert_eq!(desc.index_count, 8 * 6 + 8 * 3);
        assert_eq!(indices.len(), (8 * 6 + 8 * 3) * 2);
        let max = indices
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .max();
        assert_eq!(max, Some(27));
        let word = |vertex: usize, at: usize| {
            let o = vertex * usize::from(STRIDE) + at * 4;
            f32::from_le_bytes([
                vertices[o],
                vertices[o + 1],
                vertices[o + 2],
                vertices[o + 3],
            ])
        };
        // Vertex 0 on the ground at +x, normal +x; vertex 1 above it.
        assert_eq!([word(0, 0), word(0, 2), word(0, 3)], [12.0, 0.0, 1.0]);
        assert_eq!(word(1, 2), -72.0);
        // The cap's normal is up (−Z).
        assert_eq!(word(18, 5), -1.0);
        assert_eq!(
            cylinder.bounds_at([100.0, 50.0, -10.0]),
            ([88.0, 38.0, -82.0], [112.0, 62.0, -10.0])
        );
        assert_eq!(
            Cylinder::transform_at([1.0, 2.0, 3.0]).apply([0.0, 0.0, -72.0]),
            [1.0, 2.0, -69.0]
        );
    }
}
