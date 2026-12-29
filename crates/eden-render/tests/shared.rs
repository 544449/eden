//! Helpers that several of the files here use.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use eden_container::legacy::{Compression, RawStream};
use eden_render::camera;
use eden_render::terrain::pass::{CameraRelative, TileLevels};

/// The client's camera from `eye` along `toward`, as the host spells it for a
/// pass: a rotation-only matrix, the eye beside.
pub(crate) fn host_view(
    eye: [f32; 3],
    toward: [f32; 3],
    up: [f32; 3],
    fov: f32,
    aspect: f32,
    [near, far]: [f32; 2],
) -> CameraRelative {
    let cam = camera::camera([0.0; 3], toward, up, fov, aspect, near, far).expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, eye)
}

/// The pixel `[x, y]` of a frame of `extent` that shows `world` to `camera`.
pub(crate) fn pixel_at(camera: &CameraRelative, world: [f32; 3], extent: [u32; 2]) -> [u32; 2] {
    let v = [
        world[0] - camera.camera_pos[0],
        world[1] - camera.camera_pos[1],
        world[2] - camera.camera_pos[2],
        1.0,
    ];
    let mut clip = [0.0_f32; 4];
    for (i, slot) in clip.iter_mut().enumerate() {
        *slot = (0..4).map(|j| camera.view_proj[j][i] * v[j]).sum();
    }
    let x = (clip[0] / clip[3] * 0.5 + 0.5) * extent[0] as f32;
    let y = (clip[1] / clip[3] * 0.5 + 0.5) * extent[1] as f32;
    [x as u32, y as u32]
}

/// A white terrain tile with its levels.
pub(crate) fn one_tile() -> TileLevels {
    let mut levels = Vec::with_capacity(9);
    let mut side = 256_u32;
    for _ in 0..9 {
        levels.push(vec![255_u8; (side * side * 4) as usize]);
        side = (side >> 1).max(1);
    }
    TileLevels::new(levels).expect("a tile")
}

/// An archive record's bytes, decompressed.
pub(crate) fn plaintext(raw: RawStream) -> Option<Vec<u8>> {
    const MAX_PLAIN: u64 = 0x3f0_0000;
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The trailer record is not compressed data.
            let (body, declared) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(declared) >= MAX_PLAIN {
                return None;
            }
            let mut out = vec![0u8; usize::try_from(declared).ok()?];
            eden_compress::decompress_into(body, &mut out, None).ok()?;
            Some(out)
        }
    }
}

/// Position and normal, four corners.
pub(crate) fn quad_desc() -> eden_assets::model::MeshDesc {
    eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(24).expect("24"), 6)
    }
}

/// A prop floor at `z` 0 (up is `-Z`) under a low sun, and where its shadows
/// are looked for.
pub(crate) mod prop_shadow {
    use eden_render::camera;
    use eden_render::light::{TerrainEnv, TerrainLight};
    use eden_render::terrain::pass::CameraRelative;

    pub(crate) const EXTENT: [u32; 2] = [320, 240];
    /// The sun travels this way, so a shadow from 200 up is thrown 150 east.
    pub(crate) const SUN: [f32; 3] = [0.6, 0.0, 0.8];
    pub(crate) const FOV: f32 = std::f32::consts::FRAC_PI_3;
    pub(crate) const UP: [f32; 3] = [0.0, 0.0, -1.0];
    /// In the thrown shadow and clear of the caster from the eye.
    pub(crate) const SHADOWED: [f32; 3] = [320.0, 0.0, 0.0];
    pub(crate) const OPEN: [f32; 3] = [620.0, 250.0, 0.0];
    pub(crate) const EYE: [f32; 3] = [320.0, -600.0, -1500.0];

    /// A horizontal square, normal up, `(vertex bytes, index bytes)`.
    pub(crate) fn square(half: f32, z: f32) -> (Vec<u8>, Vec<u8>) {
        let mut vertices = Vec::new();
        for (x, y) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
            for v in [x, y, z, 0.0, 0.0, -1.0] {
                vertices.extend_from_slice(&f32::to_le_bytes(v));
            }
        }
        let mut indices = Vec::new();
        for i in [0_u16, 1, 2, 0, 2, 3] {
            indices.extend_from_slice(&i.to_le_bytes());
        }
        (vertices, indices)
    }

    /// Ambient 0.2 and a sun of 1.0 at N.L 0.8: the lit floor is white, the
    /// shadowed one keeps the ambient alone.
    pub(crate) fn env() -> TerrainEnv {
        TerrainEnv::unfogged(TerrainLight {
            ambient: [0.2, 0.2, 0.2, 1.0],
            diffuse_plus_ambient: [1.0, 1.0, 1.0, 1.0],
            sun_colour: [1.0, 1.0, 1.0],
            sun_direction: SUN,
        })
    }

    pub(crate) fn view() -> CameraRelative {
        let toward = [
            SHADOWED[0] - EYE[0],
            SHADOWED[1] - EYE[1],
            SHADOWED[2] - EYE[2],
        ];
        super::host_view(
            EYE,
            toward,
            UP,
            FOV,
            EXTENT[0] as f32 / EXTENT[1] as f32,
            camera::CLIENT_NEAR_FAR,
        )
    }

    /// The byte offset of the pixel that shows `world`.
    pub(crate) fn pixel_of(camera: &CameraRelative, world: [f32; 3]) -> usize {
        let [x, y] = super::pixel_at(camera, world, EXTENT);
        (y * EXTENT[0] + x) as usize * 4
    }
}
