use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::types::{PartAppearance, PartGeometry, SceneCamera, Subject};
use super::{DepthAttachment, Scene, Transform};
use crate::light::{CLEAR_COLOUR, rig_uniform};
use crate::{gpu_tests::device_or_skip, offscreen::OffscreenTarget};

mod casters;
mod cells;
mod fades;
mod frame;
mod order;
mod palettes;
mod subjects;
mod textures;

/// Bytes the packed placeholder occupies: 8 corners x 24 bytes.
///
/// A literal rather than `vertex_count * stride`, because a product of two
/// numbers taken from the thing under test agrees with it by construction
/// and would check nothing.
const PACKED_VERTEX_BYTES: usize = 192;
/// Bytes the placeholder's index list occupies: 36 indices x 2 bytes.
const PACKED_INDEX_BYTES: usize = 72;

/// One screen-facing quad in game world space, with a texcoord: the
/// descriptor, its vertex bytes and its indices.
///
/// `x` spans `low..high` so two of these can be laid side by side and
/// each read out of its own half of the frame. Position at `0`, normal at
/// `12`, texcoord at `24` — an **offset** layout, so an attribute wired to
/// a hardcoded offset misses.
pub(crate) fn textured_quad(low: f32, high: f32) -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let corners: [([f32; 3], [f32; 3], [f32; 2]); 4] = [
        ([low, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0]),
        ([high, 0.0, 0.0], [0.0, -1.0, 0.0], [1.0, 1.0]),
        ([low, 0.0, -100.0], [0.0, -1.0, 0.0], [0.0, 0.0]),
        ([high, 0.0, -100.0], [0.0, -1.0, 0.0], [1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, normal, uv) in corners {
        for value in position.into_iter().chain(normal).chain(uv) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let desc = MeshDesc {
        // `None` is this geometry's format, not an omission: the 32-byte
        // vertex written above is position, normal and one texcoord set,
        // and sets 1 and 2 exist on `MeshDesc` for the terrain blend,
        // which this pass does not draw.
        normal_offset: NonZeroU16::new(12),
        texcoord0_offset: NonZeroU16::new(24),
        ..MeshDesc::bare(4, NonZeroU16::new(32).expect("32 is not zero"), 6)
    };
    (desc, vertices, indices)
}

/// Renders `scene` into `target` and returns the fraction of texels with
/// green in them.
///
/// The green channel is the discriminator, not a brightness: `light.rs`'s
/// clear colour has **zero green** and the rig cannot produce a shaded
/// pixel without any, so "nothing drew" is a hue rather than a darkness and
/// cannot be confused with a dim render.
fn inked_fraction(target: &OffscreenTarget, scene: &mut Scene, extent: [u32; 2]) -> f64 {
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    scene
        .record(&mut builder, extent)
        .expect("record the scene draws");
    let pixels = target.finish(builder).expect("submit and read back");
    let inked = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|texel| texel[1] > 32)
        .count();
    inked as f64 / (pixels.len() / 4) as f64
}

/// The framing the two tests above share: level, looking north, game up.
pub(crate) fn framing() -> SceneCamera {
    SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    }
}

/// The client's own pregame ambient, bytes `(112, 98, 98)` (B, G, R) `x
/// 1.0`, as RGB (`eden_assets::pregame::device_rgb`).
///
/// The client sets it on Chapters 1 and 2. Restated in a test rather than held
/// as a renderer constant for the reason `light.rs` gives: the value belongs to
/// the scene, and a renderer constant would be a second copy to drift.
const CLIENT_AMBIENT: [f32; 3] = [98.0 / 255.0, 98.0 / 255.0, 112.0 / 255.0];

/// Renders `scene` once through the production [`Scene::record`] path and
/// returns the read-back `R8G8B8A8` texels.
///
/// The submit inside [`OffscreenTarget::finish`] waits for the GPU, so a
/// caller may write a uniform between two of these — which is what makes
/// the [`Scene::set_rig`] measurement below a pair of frames of one scene
/// rather than two scenes.
fn frame_pixels(target: &OffscreenTarget, scene: &mut Scene, extent: [u32; 2]) -> Vec<u8> {
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    scene
        .record(&mut builder, extent)
        .expect("record the scene draws");
    target.finish(builder).expect("submit and read back")
}

// ---------------------------------------------------------------------
// Per-part transform, per-part colour, and the props subject
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Skinning through the scene path
// ---------------------------------------------------------------------

// `scene::cells` (the ground cells) and `record::SortedGroups`
// (the instanced parts' kept far-to-near lists).

/// The half side of [`facing_quad`].
const QUAD_HALF: f32 = 40.0;

/// A quad in the XZ plane (x `-h..h`, z `-2h..0`, up is `-Z`), normal toward
/// an eye south of it.
fn facing_quad() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let h = QUAD_HALF;
    let mut vertices = Vec::new();
    for (x, z) in [(-h, 0.0), (h, 0.0), (h, -2.0 * h), (-h, -2.0 * h)] {
        for v in [x, 0.0, z, 0.0, -1.0, 0.0] {
            vertices.extend_from_slice(&f32::to_le_bytes(v));
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    let desc = MeshDesc {
        normal_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(4, NonZeroU16::new(24).expect("24"), 6)
    };
    (desc, vertices, indices)
}

/// [`facing_quad`] moved to `(x, y)`: its transform and world box.
fn quad_at(x: f32, y: f32) -> (Transform, super::Bounds) {
    let h = QUAD_HALF;
    (
        Transform::from_rows([[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, 0.0]]),
        ([x - h, y, -2.0 * h], [x + h, y, 0.0]),
    )
}

/// Loads `mesh` into `subject` with the box `min..max`, untransformed,
/// opaque and without an alpha test.
fn load(
    scene: &mut Scene,
    subject: Subject,
    (desc, vertices, indices): (MeshDesc, &[u8], &[u8]),
    (min, max): ([f32; 3], [f32; 3]),
    base_colour: [f32; 3],
    atlas: Option<crate::mesh::AtlasId>,
) -> super::types::PartId {
    scene
        .load(
            subject,
            PartGeometry {
                desc,
                vertices,
                indices,
                min,
                max,
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour,
                atlas,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the part uploads")
}

/// Loads [`facing_quad`] at `(x, y)` in `colour` into `subject`.
fn load_quad(
    scene: &mut Scene,
    subject: Subject,
    (x, y): (f32, f32),
    colour: [f32; 3],
) -> super::types::PartId {
    let (desc, vertices, indices) = facing_quad();
    let (transform, (min, max)) = quad_at(x, y);
    scene
        .load(
            subject,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min,
                max,
            },
            transform,
            PartAppearance {
                base_colour: colour,
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the quad uploads")
}

/// A scene with a 320x240 target (nothing loaded), or `None` after a skip.
fn quad_scene(what: &str) -> Option<(OffscreenTarget, Scene)> {
    let device = device_or_skip(what)?;
    let target = OffscreenTarget::with_depth(&device, [320, 240]).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    Some((target, scene))
}
