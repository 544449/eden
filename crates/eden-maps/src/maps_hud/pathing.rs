//! The pathing map's host: the drawn map's [`PathingOverlay`], built on a worker
//! while a pathing row is on; its style for this frame ([`PathingStyle`]: the
//! height gradient's ramp image, registered here, and the live closed planes);
//! and the compass's frame of it (`eden_client::maps::compass::pathing`). The
//! mission map and the world map read the overlay and the style. With every row
//! off it holds nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eden_client::maps::compass::pathing::{PathingMode, on_compass};
use eden_client::maps::compass::{CompassBasis, GamePos};
use eden_client::maps::pathing_overlay::draw::{DrawStyle, PathingDraw};
use eden_client::maps::pathing_overlay::{PathingOverlay, PathingOverlayBuild};
use eden_ui::game::{Resources, TextureRef};

/// The pathing rows' look (`EdenPref::PathingMap*`; the switches off, the
/// colours GWToolbox's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathingLook {
    /// The height gradient.
    pub gradient: bool,
    /// Its contour lines.
    pub contours: bool,
    /// Closed planes dimmed (else drawn as open).
    pub dim_blocked: bool,
    /// The fill, shadow and outline, `0xAARRGGBB`.
    pub colours: [u32; 3],
    /// The contour interval, world units.
    pub contour_step: u32,
}

impl Default for PathingLook {
    fn default() -> Self {
        let style = DrawStyle::default();
        Self {
            gradient: false,
            contours: false,
            dim_blocked: false,
            colours: [style.fill, style.shadow, style.outline],
            contour_step: eden_client::options::PATHING_CONTOUR_STEP.0,
        }
    }
}

/// The frame's drawing style, owned.
#[derive(Clone, Debug, Default)]
pub struct PathingStyle {
    gradient: bool,
    colours: [u32; 3],
    blocked: Option<BTreeSet<u32>>,
    /// Grows on every change: the surfaces' projection caches key on it.
    pub generation: u64,
    /// The ground's ramp image while the gradient is on.
    pub ramp: Option<TextureRef>,
}

impl PathingStyle {
    /// The helper's view of it.
    pub fn draw(&self) -> DrawStyle<'_> {
        let [fill, shadow, outline] = self.colours;
        DrawStyle {
            gradient: self.gradient,
            blocked: self.blocked.as_ref(),
            fill,
            shadow,
            outline,
        }
    }
}

/// What the style was made from: the overlay, the look, the prop states'
/// version.
type StyleKey = (usize, PathingLook, u64);

/// The drawn map's overlay, built or building.
#[derive(Debug, Default)]
pub(crate) struct PathingHost {
    /// The map the overlay is for (or being built for).
    file: Option<u32>,
    build: Option<PathingOverlayBuild>,
    overlay: Option<Arc<PathingOverlay>>,
    /// The map whose build failed (not retried).
    failed: Option<u32>,
    style: PathingStyle,
    style_key: Option<StyleKey>,
    /// The registered ramp, by overlay and contour interval (0: none).
    ramp_key: Option<(usize, u32)>,
    /// Textures to free at the next frame (a reset has no `Resources`).
    freed: Vec<TextureRef>,
}

impl PathingHost {
    /// The drawn map's file, each frame: starts its build on `source` when
    /// `on` and the file is new; off drops everything.
    pub(crate) fn set_map(
        &mut self,
        file: Option<u32>,
        on: bool,
        source: &dyn Fn() -> eden_client::maps::cartography::bake::Source,
    ) {
        if !on {
            let mut freed = std::mem::take(&mut self.freed);
            freed.extend(self.style.ramp.take());
            *self = Self {
                freed,
                ..Self::default()
            };
            return;
        }
        if self.file == file {
            return;
        }
        self.file = file;
        self.overlay = None;
        self.build = file
            .filter(|&f| self.failed != Some(f))
            .map(|f| PathingOverlayBuild::start(source(), f));
    }

    /// Takes a finished build.
    fn poll(&mut self) {
        let Some(build) = self.build.take() else {
            return;
        };
        match build.poll() {
            None => self.build = Some(build),
            Some(Ok(overlay)) => {
                tracing::info!(map = overlay.map, "{}", overlay.stats.line());
                self.landed(Arc::new(overlay));
            }
            Some(Err(why)) => {
                tracing::warn!(
                    map = build.map(),
                    why,
                    "pathing map: the overlay did not build"
                );
                self.failed = Some(build.map());
            }
        }
    }

    /// A built overlay lands: the style and the ramp are made again for it
    /// (the old ramp freed at the next frame), whatever its address, since a
    /// new overlay can sit where a freed one was.
    fn landed(&mut self, overlay: Arc<PathingOverlay>) {
        self.style_key = None;
        self.ramp_key = None;
        self.freed.extend(self.style.ramp.take());
        self.overlay = Some(overlay);
    }

    /// Once a frame: takes a finished build, then remakes the style when
    /// the overlay, `look` or the prop states (`version`) changed: the
    /// closed planes from `states` (`StoC 273`'s bits by tag) and the ramp
    /// image.
    pub(crate) fn frame(
        &mut self,
        res: &mut Resources,
        look: PathingLook,
        states: &BTreeMap<u16, u32>,
        version: u64,
    ) {
        for texture in self.freed.drain(..) {
            res.free(texture);
        }
        self.poll();
        let Some(overlay) = self.overlay.clone() else {
            return;
        };
        let id = Arc::as_ptr(&overlay).addr();
        let key = (id, look, version);
        if self.style_key == Some(key) {
            return;
        }
        self.style_key = Some(key);
        let step = if look.contours { look.contour_step } else { 0 };
        let ramp_key = (look.gradient && overlay.ground.is_some()).then_some((id, step));
        if self.ramp_key != ramp_key {
            if let Some(old) = self.style.ramp.take() {
                res.free(old);
            }
            self.ramp_key = ramp_key;
            self.style.ramp = overlay
                .ground
                .as_ref()
                .filter(|_| ramp_key.is_some())
                .map(|g| {
                    #[allow(clippy::cast_precision_loss, reason = "a small pref value")]
                    let contours = (step > 0).then_some(step as f32);
                    let (size, rgba) = g.image(overlay.range, contours);
                    res.register(size, rgba.into())
                });
        }
        self.style.gradient = look.gradient;
        self.style.colours = look.colours;
        self.style.blocked = look.dim_blocked.then(|| overlay.blocked_planes(states));
        self.style.generation = self.style.generation.wrapping_add(1);
    }

    /// The built overlay, if any.
    pub(crate) fn overlay(&self) -> Option<&PathingOverlay> {
        self.overlay.as_deref()
    }

    /// The built overlay, shared (the world map keeps it across frames).
    pub(crate) fn shared(&self) -> Option<Arc<PathingOverlay>> {
        self.overlay.clone()
    }

    /// The frame's style.
    pub(crate) const fn style(&self) -> &PathingStyle {
        &self.style
    }

    /// The compass's pathing map this frame and its ramp image, `None`
    /// while off or building.
    pub(crate) fn on_compass(
        &self,
        mode: PathingMode,
        origin: GamePos,
        basis: CompassBasis,
    ) -> Option<(PathingDraw, Option<TextureRef>)> {
        if mode == PathingMode::Off {
            return None;
        }
        let overlay = self.overlay.as_ref()?;
        Some((
            on_compass(overlay, origin, basis, self.style.draw()),
            self.style.ramp,
        ))
    }
}

#[cfg(test)]
mod landed_tests {
    use std::sync::Arc;

    use eden_client::maps::pathing_overlay::{HeightRange, PathingOverlay};
    use eden_ui::game::TextureRef;

    use super::{PathingHost, PathingLook};

    fn overlay(map: u32) -> Arc<PathingOverlay> {
        Arc::new(PathingOverlay {
            map,
            planes: Vec::new(),
            bounds: None,
            columns: 0,
            rows: 0,
            bins: Vec::new(),
            stats: eden_client::maps::pathing_overlay::OverlayStats::default(),
            ground: None,
            range: HeightRange::default(),
            tags: std::collections::BTreeMap::new(),
        })
    }

    /// A newly landed overlay clears the style and ramp keys and frees the
    /// old ramp, so both are made again for it even at a reused address.
    /// **Fails if** the keys survive a landing (an overlay at the old
    /// address keeps the old style and ramp).
    #[test]
    fn a_landed_overlay_remakes_its_style_and_ramp() {
        let mut host = PathingHost::default();
        host.landed(overlay(1));
        let id = Arc::as_ptr(host.overlay.as_ref().expect("landed")).addr();
        host.style_key = Some((id, PathingLook::default(), 0));
        host.ramp_key = Some((id, 0));
        host.style.ramp = Some(TextureRef(7));
        host.landed(overlay(2));
        assert_eq!((host.style_key, host.ramp_key), (None, None));
        assert_eq!(host.style.ramp, None);
        assert_eq!(host.freed, [TextureRef(7)], "freed once, at the next frame");
        assert_eq!(host.overlay().map(|o| o.map), Some(2));
    }
}
