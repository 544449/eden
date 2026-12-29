//! Android: the launcher's frame through the Vulkan UI renderer
//! (`eden_platform::FramePresenter`). The CPU path would connect the one native
//! window as a CPU producer, which the game's swapchain cannot take over; a
//! Vulkan swapchain lets go when it is dropped.

use std::sync::Arc;

use eden_platform::{FramePresenter, LauncherFrame, WindowTarget};
use eden_render::ui::UiBlend;
use eden_render::{Frame, UiMesh, UiRect, UiTextureId, UiTextureUpload, UiVertex, WindowUi};

/// The clear under everything (`#D4D0C8`, the button face); the stripes
/// cover it wherever they are drawn.
const FILL: [f32; 4] = [212.0 / 255.0, 208.0 / 255.0, 200.0 / 255.0, 1.0];

/// The launcher's whole frame, replaced each present.
const FRAME_TEXTURE: UiTextureId = UiTextureId(1);

/// The frame's stripes continued over the whole screen
/// (`eden_ui::canvas::screen_stripes`), one texel per stripe.
const STRIPES_TEXTURE: UiTextureId = UiTextureId(2);

pub(crate) struct GpuLauncher {
    ui: WindowUi,
    extent: [u32; 2],
}

impl GpuLauncher {
    pub(crate) fn new(window: Arc<WindowTarget>, extent: [u32; 2]) -> Result<Self, String> {
        WindowUi::new(window, extent)
            .map(|ui| Self { ui, extent })
            .map_err(|error| format!("the launcher's renderer: {error}"))
    }
}

impl FramePresenter for GpuLauncher {
    fn present(
        &mut self,
        frame: LauncherFrame<'_>,
        extent: [u32; 2],
        [x, y, w, h]: [f32; 4],
    ) -> Result<(), String> {
        if extent != self.extent {
            self.ui.resize(extent).map_err(|e| e.to_string())?;
            self.extent = extent;
        }
        #[allow(clippy::cast_precision_loss, reason = "window pixels")]
        let (sw, sh) = (extent[0] as f32, extent[1] as f32);
        let stripes = eden_ui::canvas::screen_stripes(sw, x, w, [frame.width, frame.height]);
        let mut uploads = Vec::with_capacity(2);
        if let Some(s) = &stripes {
            uploads.push(UiTextureUpload {
                id: STRIPES_TEXTURE,
                offset: [0, 0],
                size: [s.width, 1],
                pixels: &s.texels,
                whole: true,
                nearest: true,
            });
        }
        uploads.push(UiTextureUpload {
            id: FRAME_TEXTURE,
            offset: [0, 0],
            size: [frame.width, frame.height],
            pixels: frame.rgba,
            whole: true,
            nearest: false,
        });
        let corner = |px: f32, py: f32, u: f32, v: f32| UiVertex {
            position: [px, py],
            tex_coord: [u, v],
            color: [255; 4],
        };
        let quad = |[x0, y0, x1, y1]: [f32; 4], [u0, u1]: [f32; 2]| {
            [
                corner(x0, y0, u0, 0.0),
                corner(x1, y0, u1, 0.0),
                corner(x1, y1, u1, 1.0),
                corner(x0, y1, u0, 1.0),
            ]
        };
        let screen = stripes.as_ref().map(|s| quad([0.0, 0.0, sw, sh], s.u));
        let vertices = quad([x, y, x + w, y + h], [0.0, 1.0]);
        let indices = [0, 1, 2, 0, 2, 3];
        let mut meshes = Vec::with_capacity(2);
        if let Some(screen) = &screen {
            meshes.push(UiMesh {
                texture: STRIPES_TEXTURE,
                clip_rect: UiRect::covering(extent),
                vertices: screen,
                indices: &indices,
                blend: UiBlend::Opaque,
            });
        }
        meshes.push(UiMesh {
            texture: FRAME_TEXTURE,
            clip_rect: UiRect::covering(extent),
            vertices: &vertices,
            indices: &indices,
            blend: UiBlend::Opaque,
        });
        match self.ui.render(FILL, &uploads, &meshes, || {}) {
            Ok(Frame::Presented) => Ok(()),
            Ok(Frame::SkippedNeedsResize) => {
                self.ui.resize(extent).map_err(|e| e.to_string())?;
                Err("the swapchain was out of date; resized".to_owned())
            }
            Err(error) => Err(error.to_string()),
        }
    }
}
