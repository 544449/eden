//! The synthetic placeholder subject the window draws when no character
//! decoded: a closed prism standing on the origin.

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::{Scene, types::PartAppearance, types::PartGeometry, types::Subject};
use crate::{error::RenderError, light::PART_COLOURS, mesh::Transform};

impl Scene {
    /// Loads the synthetic placeholder subject.
    ///
    /// The fallback the composition root draws when no character decoded. It is
    /// a *caller* of [`Scene::load`], not a special case inside it.
    ///
    /// # Errors
    ///
    /// As [`Scene::load`].
    pub fn load_placeholder(&mut self) -> Result<(), RenderError> {
        let (desc, vertices, indices) = placeholder_prism();
        self.load(
            Subject::Character,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: PLACEHOLDER_MIN,
                max: PLACEHOLDER_MAX,
            },
            // The prism's vertices are authored in world space at the position
            // `PLACEHOLDER_MIN`/`PLACEHOLDER_MAX` describe, so there is nothing
            // to place. Written rather than defaulted, as everywhere else.
            Transform::IDENTITY,
            PartAppearance {
                // The first diagnostic hue. The placeholder is the one part in
                // the tree with no material behind it at all, so a diagnostic
                // colour is the honest answer rather than a fallback.
                base_colour: PART_COLOURS[0],
                // No atlas, and not a degradation: the prism is a synthetic
                // mesh with no material and no texcoord, so it has nothing to
                // sample.
                atlas: None,
                // Opaque, and no alpha test: the prism is a synthetic mesh with
                // no material at all, so there is no op to resolve.
                blend: None,
                alpha_test: None,
            },
        )
        // The handle is dropped: the placeholder is a synthetic prism with no
        // skeleton, so nothing will ever pose it. Dropped explicitly rather
        // than by a `#[must_use]`-free return, so the choice is visible.
        .map(|_id| ())
    }
}

/// The placeholder's bounding box, in game world space.
///
/// The game's up is `−Z`, so this is a box 50 units on a side standing 150 units tall with its foot
/// at the origin — a stand-in with a *vertical* long axis, which is what makes an upside-down or
/// sideways camera visible in the window rather than merely plausible.
pub(super) const PLACEHOLDER_MIN: [f32; 3] = [-25.0, -25.0, -150.0];
/// The other corner. See [`PLACEHOLDER_MIN`].
pub(super) const PLACEHOLDER_MAX: [f32; 3] = [25.0, 25.0, 0.0];

/// Bytes between one placeholder vertex and the next: `position` then
/// `normal`, both three `f32`.
pub(super) const PLACEHOLDER_STRIDE: u16 = 24;

/// Where the normal sits inside a placeholder vertex: straight after the
/// three-`f32` position.
pub(super) const PLACEHOLDER_NORMAL_OFFSET: u16 = 12;

/// The eight corners, as a low/high face selection per axis. `false` picks
/// [`PLACEHOLDER_MIN`] on that axis, `true` picks [`PLACEHOLDER_MAX`].
///
/// Written out rather than derived from the corner number's bits. The bit
/// form is `corner & (1 << axis)`, which is a shift and a mask over an index
/// -- and the whole reason this table is here is that the index list below
/// refers to these corners **by number**, so a reader has to be able to check
/// which corner is which by eye rather than by evaluating an expression.
pub(super) const PLACEHOLDER_CORNER_SIDES: [[bool; 3]; 8] = [
    [false, false, false], // 0
    [true, false, false],  // 1
    [false, true, false],  // 2
    [true, true, false],   // 3
    [false, false, true],  // 4
    [true, false, true],   // 5
    [false, true, true],   // 6
    [true, true, true],    // 7
];

/// The placeholder's geometry and the descriptor that reads it.
///
/// Eight corners with **cube-corner normals** and twelve triangles. Corner
/// normals rather than face normals for the reason `mesh_picture_tests`'s fixture
/// gives: eight shared vertices cannot carry six face directions, and a
/// cube-corner normal has no zero component, so a misread cannot land on a
/// plausible small value.
///
/// A single closed box is enough to make the **depth attachment** load-bearing
/// rather than decorative: the pass culls nothing (`mesh.rs`, `CullMode::None`
/// under the game's world axes), so without a depth test the far faces draw over the
/// near ones in index order and the shading is visibly wrong.
///
/// The counts in the descriptor are taken from the arrays that were just
/// built, never from a literal beside them, so a corner or a triangle added
/// here cannot be validated against a stale number and silently dropped.
pub(super) fn placeholder_prism() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let corners = placeholder_corners();

    #[rustfmt::skip]
    let indices: [u16; 36] = [
        0, 1, 3, 0, 3, 2, // -z
        4, 6, 7, 4, 7, 5, // +z
        0, 4, 5, 0, 5, 1, // -y
        2, 3, 7, 2, 7, 6, // +y
        0, 2, 6, 0, 6, 4, // -x
        1, 5, 7, 1, 7, 3, // +x
    ];

    let desc = MeshDesc {
        vertex_count: u32::try_from(corners.len()).unwrap_or(0),
        // `unwrap_or(MAX)` on a non-zero literal, which cannot be taken.
        // `NonZeroU16::new` is not a const fn call site here, and a zero
        // stride would in any case be refused by `MeshPass::upload_mesh`
        // rather than divided by.
        stride: NonZeroU16::new(PLACEHOLDER_STRIDE).unwrap_or(NonZeroU16::MAX),
        position_offset: 0,
        group_offset: None,
        normal_offset: NonZeroU16::new(PLACEHOLDER_NORMAL_OFFSET),
        // The placeholder box is position + normal and carries no texcoord,
        // so it draws untextured — `mesh.frag`'s `has_texcoord` path.
        texcoord0_offset: None,
        // Forced by `MeshDesc` gaining the terrain blend's texcoord sets 1 and
        // 2. `None` is this geometry's format, not an
        // omission -- nothing here is terrain.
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

    let mut vertex_bytes = Vec::new();
    for (position, normal) in corners {
        for value in position.into_iter().chain(normal) {
            vertex_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let index_bytes = indices
        .iter()
        .flat_map(|index| index.to_le_bytes())
        .collect();

    (desc, vertex_bytes, index_bytes)
}

/// The eight corners of [`PLACEHOLDER_MIN`]..[`PLACEHOLDER_MAX`], each with the
/// unit vector pointing out of the box's centre through it.
pub(super) fn placeholder_corners() -> [([f32; 3], [f32; 3]); 8] {
    // Every component of a cube-corner normal is +-1/sqrt(3): no zero
    // component, so a misread cannot land on a plausible small value.
    let unit = 1.0 / 3.0_f32.sqrt();
    let mut corners = [([0.0_f32; 3], [0.0_f32; 3]); 8];

    for (sides, (position, normal)) in PLACEHOLDER_CORNER_SIDES.into_iter().zip(corners.iter_mut())
    {
        for (((low, high), high_side), (out_position, out_normal)) in PLACEHOLDER_MIN
            .into_iter()
            .zip(PLACEHOLDER_MAX)
            .zip(sides)
            .zip(position.iter_mut().zip(normal.iter_mut()))
        {
            *out_position = if high_side { high } else { low };
            *out_normal = if high_side { unit } else { -unit };
        }
    }
    corners
}
