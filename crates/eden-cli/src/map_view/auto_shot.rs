//! GWToolbox's automatic screenshots
//! (`GameSettings.cpp` 2076–2079: `GW::UI::Screenshot()` 250 ms after a
//! completion) through Eden's capture path: the world UI says one is due
//! (`WorldUi::take_screenshot_request`), the next frame is read back
//! (`Renderer::request_screenshot`, as the triage capture does) and written
//! as a PNG. GWToolbox's title-bar camera (`ToolboxSettings.cpp`) takes the
//! same path, the frame cut to its window (`WorldUi::take_window_shot`).
//!
//! **OURS**: where it goes. The client writes `Screens\gw<n>.jpg` under the
//! player's documents; Eden writes `eden_<unix ms>.png` into the launcher's
//! "Captures folder" (`[paths] captures`), by
//! default the profile's `captures`, the folder the launcher shows (on
//! Android the shared folder's, [`shots_dir`]). A triage capture in flight
//! takes precedence; the screenshot then waits.
//!
//! Source: GWToolbox++ `GameSettings.cpp`
//! (`origin/dev` `090f4ef59`).

use super::MapView;

/// The captures folder's name in the local data folder (the launcher's
/// default captures folder, `ProfileFacts::defaults`).
pub(crate) const SHOTS_DIR: &str = "captures";

/// The captures folder (OURS): on Android [`SHOTS_DIR`] in the shared
/// files folder, where the user can take them off the phone; else the
/// launcher's "Captures folder" (`[paths] captures`), else [`SHOTS_DIR`] in
/// the profile. `None` without a profile.
pub(crate) fn shots_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(shared) = crate::android_shared_dir() {
        return Some(shared.join(SHOTS_DIR));
    }
    crate::launcher::profile::setting_dir(
        eden_client::setup::settings::PathKey::Captures,
        SHOTS_DIR,
    )
}

impl MapView {
    /// After a frame: writes a requested readback that landed, then asks
    /// for the next frame's when the world UI has one due.
    pub(super) fn auto_screenshot(&mut self, presented: bool) {
        if self.auto_shot && presented {
            self.auto_shot = false;
            let window = self.window_shot.take();
            let shot = self
                .renderer
                .as_mut()
                .and_then(eden_render::WindowUi::take_screenshot);
            let shot = match &window {
                Some(w) => shot.and_then(|s| crop(&s, w.rect)),
                None => shot,
            };
            let name = window.map(|w| w.slug);
            match shot.map(|s| write(s, name.as_deref())) {
                Some(Ok(path)) => {
                    // The full path only at DEBUG.
                    tracing::info!("auto screenshot handed to its worker");
                    tracing::debug!(path = %path.display(), "auto screenshot");
                }
                Some(Err(error)) => tracing::warn!(%error, "auto screenshot not written"),
                None => tracing::warn!("auto screenshot: no frame was read back"),
            }
        }
        if self.auto_shot || self.triage.is_some() {
            return;
        }
        let due = self
            .world_ui(|ui, _, _| ui.take_screenshot_request())
            .unwrap_or(false);
        // GWToolbox's title-bar camera: one window's rect of the frame.
        let window = if due {
            None
        } else {
            self.world_ui(|ui, _, _| ui.take_window_shot()).flatten()
        };
        if (due || window.is_some())
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.request_screenshot();
            self.auto_shot = true;
            self.window_shot = window;
        }
    }
}

/// `shot` cut to `rect` (x, y, width, height, px; clamped to the frame,
/// as GWToolbox's `SaveBackbufferRectToFile`); `None` when nothing is left.
fn crop(shot: &eden_render::Screenshot, rect: [u32; 4]) -> Option<eden_render::Screenshot> {
    let [fw, fh] = shot.extent;
    let [x, y, w, h] = rect;
    let (x0, y0) = (x.min(fw), y.min(fh));
    let (x1, y1) = (x.saturating_add(w).min(fw), y.saturating_add(h).min(fh));
    let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    if cw == 0 || ch == 0 {
        return None;
    }
    let to = |v: u32| usize::try_from(v).unwrap_or(0);
    let mut rgba = Vec::with_capacity(to(cw).saturating_mul(to(ch)).saturating_mul(4));
    for row in y0..y1 {
        let start = to(row)
            .saturating_mul(to(fw))
            .saturating_add(to(x0))
            .saturating_mul(4);
        let end = start.saturating_add(to(cw).saturating_mul(4));
        rgba.extend_from_slice(shot.rgba.get(start..end)?);
    }
    Some(eden_render::Screenshot {
        extent: [cw, ch],
        rgba,
    })
}

/// Names `shot`'s file in the screenshots folder (`window`: a toolbox
/// window's slug in the name) and hands its encode and write to a worker
/// (off the frame thread, `triage::write_png_on_worker`).
fn write(
    shot: eden_render::Screenshot,
    window: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let dir = shots_dir().ok_or_else(|| "no local data folder".to_owned())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = match window {
        Some(slug) => dir.join(format!("eden_{slug}_{ms}.png")),
        None => dir.join(format!("eden_{ms}.png")),
    };
    crate::triage::write_png_on_worker(path.clone(), shot, "auto screenshot");
    Ok(path)
}
