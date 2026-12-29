//! The character bar's bars and arrows (`eden_client::char_bar`) onto a
//! [`MapSurface`]: the images once, then each frame's meshes as
//! `eden_render::agent_markers` draws. `eden-render` may not name
//! `eden-client` types, so the vertices are copied field for field here.

use eden_client::char_bar::{ARROW_TEXTURE, BAR_TEXTURE, MarkerMesh};
use eden_client::scene::geometry::SceneTexture;
use eden_render::agent_markers::{MarkerDraw, MarkerTexture, MarkerVertex};

use super::MapSurface;

/// Each image and the `.dat` file it decodes from.
pub const IMAGES: [(MarkerTexture, u32); 2] = [
    (MarkerTexture::Bar, BAR_TEXTURE),
    (MarkerTexture::Arrow, ARROW_TEXTURE),
];

/// The image a mesh's `texture_file_id` names; `None` for any other id.
pub fn texture_of(file_id: u32) -> Option<MarkerTexture> {
    IMAGES
        .iter()
        .find(|&&(_, id)| id == file_id)
        .map(|&(texture, _)| texture)
}

/// Uploads both images through `load` (`AgentLoader::load_texture`); returns
/// the file ids that would not decode or upload, which draw nothing.
pub fn set_images(
    renderer: &mut impl MapSurface,
    load: impl Fn(u32) -> Option<SceneTexture>,
) -> Vec<u32> {
    let mut failed = Vec::new();
    for (image, file_id) in IMAGES {
        let uploaded = load(file_id).is_some_and(|texture| {
            renderer
                .set_marker_image(image, texture.width(), texture.height(), texture.pixels())
                .is_ok()
        });
        if !uploaded {
            failed.push(file_id);
        }
    }
    failed
}

/// One mesh's vertices in the renderer's type.
fn vertices(mesh: &MarkerMesh) -> Vec<MarkerVertex> {
    mesh.vertices
        .iter()
        .map(|v| MarkerVertex {
            position: v.position,
            uv0: v.uv0,
            uv1: v.uv1,
        })
        .collect()
}

/// The frame's meshes, in their order, as the next frame's draws; a mesh
/// naming another texture is left out and counted.
pub fn set_markers(renderer: &mut impl MapSurface, meshes: &[MarkerMesh]) -> usize {
    let kept: Vec<(MarkerTexture, &MarkerMesh, Vec<MarkerVertex>)> = meshes
        .iter()
        .filter_map(|mesh| Some((texture_of(mesh.texture_file_id)?, mesh, vertices(mesh))))
        .collect();
    let draws: Vec<MarkerDraw<'_>> = kept
        .iter()
        .map(|(texture, mesh, vertices)| MarkerDraw {
            texture: *texture,
            argb: mesh.argb,
            vertices,
            indices: &mesh.indices,
        })
        .collect();
    renderer.set_agent_markers(&draws);
    meshes.len().saturating_sub(draws.len())
}

#[cfg(test)]
mod tests;
