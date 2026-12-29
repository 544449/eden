//! What the headless pictures of a map share: the run under a runtime, the
//! map chain, the opening camera, egui's passes, the map frame under them and
//! the PNG.
//!
//! Eden-original; no reference-project provenance.

use std::path::Path;
use std::process::ExitCode;

use eden_render::ui::{UiBlend, UiSegment};
use eden_render::{OffscreenUi, UiMesh, UiRect, UiTextureId, UiTextureUpload, UiVertex};

use crate::epaint_adapter::UiTextures;

/// The map frame's texture id, clear of egui's.
const BACKDROP_TEXTURE: UiTextureId = UiTextureId(1 << 62);
/// The backdrop quad's triangles.
const BACKDROP_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// `shoot` under the loading runtime; its error is reported and fails the
/// program.
pub(crate) fn run(shoot: impl FnOnce() -> Result<(), String>) -> ExitCode {
    let Some(runtime) = crate::pregame_runtime() else {
        return ExitCode::from(crate::EXIT_FAILED);
    };
    let entered = runtime.enter();
    let outcome = shoot();
    drop(entered);
    drop(runtime);
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crate::report(&format_args!("{message}"));
            ExitCode::from(crate::EXIT_FAILED)
        }
    }
}

/// The frame's size as egui takes it.
pub(crate) fn egui_size(extent: [u32; 2]) -> egui::Vec2 {
    egui::vec2(
        crate::map_controls::pixels(extent[0]),
        crate::map_controls::pixels(extent[1]),
    )
}

/// `passes` passes of `build` on a screen of `size`: the last pass's output
/// (`None` for no pass) and every pass's texture work.
pub(crate) fn egui_passes(
    ctx: &egui::Context,
    size: egui::Vec2,
    passes: usize,
    mut build: impl FnMut(&mut egui::Ui),
) -> (Option<egui::FullOutput>, UiTextures) {
    let mut textures = UiTextures::default();
    let mut output = None;
    for _ in 0..passes {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..egui::RawInput::default()
        };
        let mut pass = ctx.run_ui(input, &mut build);
        textures.append(UiTextures::from_delta(std::mem::take(
            &mut pass.textures_delta,
        )));
        output = Some(pass);
    }
    (output, textures)
}

/// The map frame as one full-frame quad of `extent` pixels.
fn backdrop_vertices(extent: [u32; 2]) -> [UiVertex; 4] {
    let UiRect { max: [w, h], .. } = UiRect::covering(extent);
    let vertex = |position: [f32; 2], tex_coord: [f32; 2]| UiVertex {
        position,
        tex_coord,
        color: [u8::MAX; 4],
    };
    [
        vertex([0.0, 0.0], [0.0, 0.0]),
        vertex([w, 0.0], [1.0, 0.0]),
        vertex([w, h], [1.0, 1.0]),
        vertex([0.0, h], [0.0, 1.0]),
    ]
}

/// `segments` drawn over `clear`, with `map` (one frame of `extent` pixels)
/// under them when given; `textures`' uploads before and its frees after.
pub(crate) fn render(
    ui: &mut OffscreenUi,
    clear: [f32; 4],
    map: Option<(&[u8], [u32; 2])>,
    segments: Vec<UiSegment<'_>>,
    textures: &UiTextures,
) -> Result<Vec<u8>, eden_render::RenderError> {
    let vertices = map.map(|(_, extent)| (backdrop_vertices(extent), UiRect::covering(extent)));
    let backdrop: Vec<UiMesh<'_>> = vertices
        .iter()
        .map(|(vertices, clip_rect)| UiMesh {
            texture: BACKDROP_TEXTURE,
            clip_rect: *clip_rect,
            vertices,
            indices: &BACKDROP_INDICES,
            blend: UiBlend::Opaque,
        })
        .collect();
    let mut uploads: Vec<UiTextureUpload<'_>> = map
        .iter()
        .map(|&(pixels, size)| UiTextureUpload {
            id: BACKDROP_TEXTURE,
            offset: [0, 0],
            size,
            pixels,
            whole: true,
            nearest: false,
        })
        .collect();
    uploads.extend(textures.uploads());
    let under = (!backdrop.is_empty()).then(|| UiSegment::Meshes(&backdrop));
    let all: Vec<UiSegment<'_>> = under.into_iter().chain(segments).collect();
    let pixels = ui.render_segments(clear, &uploads, &all)?;
    for id in textures.frees() {
        ui.free_texture(*id);
    }
    Ok(pixels)
}

/// The picture, opaque, to `path`.
pub(crate) fn write_png(path: &Path, pixels: Vec<u8>, extent: [u32; 2]) -> Result<(), String> {
    let png = eden_render::png::rgba8_to_png(&crate::map_shot::opaque(pixels), extent)
        .map_err(|e| e.to_string())?;
    std::fs::write(path, &png).map_err(|e| format!("{}: {e}", path.display()))
}
