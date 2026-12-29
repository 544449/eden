//! The authoring view's data: per cloud of the playing effect its colour and
//! size over life, its texture as a small swatch and its emitter count; per
//! emitter when it emitted on the viewer's clock (bands); and the window's solo
//! / mute, held on the emitters every frame; and its live edits (`CloudEdit`),
//! held on each cloud every frame on top of the model's own values (never
//! written back; another file drops them).
//!
//! Emitters are numbered flat: ghost by ghost, cloud by cloud, emitter by
//! emitter; the mute is a bit per emitter, so only the first
//! [`MAX_EMITTERS`] can be held off.

use std::sync::Arc;

use eden_client::agent_model::clouds::{CloudCurves, CloudEdit};
use eden_client::agent_model::{AgentLoader, AgentModel};

use super::{Inner, Live};

/// Samples per curve.
pub const SAMPLES: usize = 32;
/// The swatch's longest side, texels.
pub const SWATCH: usize = 64;
/// Emitters the mute reaches (bits of a `u64`).
pub const MAX_EMITTERS: usize = 64;
/// The gap, seconds, past which an emitter's next on step opens a new band.
const BAND_GAP: f32 = 0.1;

/// A texture shrunk for the window, RGBA8 rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Swatch {
    /// Width and height, texels.
    pub size: [usize; 2],
    /// The texels.
    pub rgba: Arc<[u8]>,
}

/// One cloud of the playing effect.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudView {
    /// Its ghost's place in the play and its index in that model.
    pub ghost: usize,
    pub cloud: usize,
    /// Colour and size over life.
    pub curves: CloudCurves,
    /// Its emitters' count; its first emitter's flat number.
    pub emitters: usize,
    pub first: usize,
    /// Its material's first texture file and the swatch of it.
    pub texture: Option<u32>,
    pub swatch: Option<Swatch>,
    /// As authored: drag, lifetime `(min, max)`, and the first emitter's
    /// spawns per second and spread `(min, max)`.
    pub drag: f32,
    pub life: (f32, f32),
    pub emitter: Option<(f32, (f32, f32))>,
}

/// The playing effect's clouds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Authoring {
    /// The model file it was read from.
    pub file: Option<u32>,
    /// Its ghosts' count when read (a later ghost reads it again).
    pub ghosts: usize,
    /// The clouds.
    pub clouds: Vec<CloudView>,
}

impl Authoring {
    /// The emitters over every cloud.
    pub fn emitters(&self) -> usize {
        self.clouds.iter().map(|c| c.emitters).sum()
    }
}

/// What the window reads each frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AuthoringFrame {
    /// The playing effect's clouds.
    pub view: Option<Arc<Authoring>>,
    /// Per flat emitter, the spans it emitted in.
    pub spans: Vec<Vec<(f32, f32)>>,
}

/// Per flat emitter, the spans of the play it emitted in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bands {
    /// `(from, to)` seconds, in order.
    pub spans: Vec<Vec<(f32, f32)>>,
    /// The last time recorded.
    last: f32,
}

impl Bands {
    /// Records the emitters `on` at play time `at`; a time before the last
    /// (a new play, a seek) starts over.
    pub fn record(&mut self, at: f32, on: &[bool]) {
        if at + 1e-4 < self.last {
            self.spans.clear();
        }
        self.last = at;
        if self.spans.len() < on.len() {
            self.spans.resize_with(on.len(), Vec::new);
        }
        for (spans, &on) in self.spans.iter_mut().zip(on) {
            if !on {
                continue;
            }
            match spans.last_mut() {
                Some(span) if at - span.1 <= BAND_GAP && at >= span.1 => span.1 = at,
                _ => spans.push((at, at)),
            }
        }
    }
}

/// Parses [`super::EFFECT_EDIT_ENV`]: `<cloud>:<name>=<value>,...` with
/// names `life`, `size`, `rate`, `spread` (multipliers) and `drag`.
pub fn parse_edit(text: &str) -> Result<(usize, CloudEdit), String> {
    let bad = || {
        let env = super::EFFECT_EDIT_ENV;
        format!("{env}: want <cloud>:life=x,size=x,rate=x,spread=x,drag=x; got {text:?}")
    };
    let (cloud, list) = text.trim().split_once(':').ok_or_else(bad)?;
    let cloud = cloud.trim().parse().map_err(|_| bad())?;
    let mut edit = CloudEdit::NONE;
    for pair in list.split(',').filter(|p| !p.trim().is_empty()) {
        let (name, value) = pair.split_once('=').ok_or_else(bad)?;
        let value: f32 = value.trim().parse().map_err(|_| bad())?;
        if !value.is_finite() || value < 0.0 {
            return Err(bad());
        }
        match name.trim() {
            "life" => edit.life = value,
            "size" => edit.size = value,
            "rate" => edit.rate = value,
            "spread" => edit.spread = value,
            "drag" => edit.drag = Some(value),
            _ => return Err(bad()),
        }
    }
    Ok((cloud, edit))
}

/// `edits` with cloud `cloud`'s set to `edit` (`None`, or no change: as
/// authored), grown as needed.
pub fn set_edit(edits: &mut Vec<Option<CloudEdit>>, cloud: usize, edit: Option<CloudEdit>) {
    let edit = edit.filter(|e| !e.is_none());
    if edits.len() <= cloud {
        if edit.is_none() {
            return;
        }
        edits.resize(cloud.saturating_add(1), None);
    }
    if let Some(slot) = edits.get_mut(cloud) {
        *slot = edit;
    }
}

/// `pixels` (`width` x `height` RGBA8) shrunk to at most [`SWATCH`] a side
/// by picking texels.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "sizes checked at entry"
)]
pub fn shrink(width: usize, height: usize, pixels: &[u8]) -> Option<Swatch> {
    if width == 0 || height == 0 || pixels.len() < width * height * 4 {
        return None;
    }
    let step = width.max(height).div_ceil(SWATCH).max(1);
    let size = [width.div_ceil(step), height.div_ceil(step)];
    let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let at = ((y * step) * width + x * step) * 4;
            rgba.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    Some(Swatch {
        size,
        rgba: rgba.into(),
    })
}

/// The mute bits `bits` for emitters `first..first + count`.
pub fn mask(bits: u64, first: usize, count: usize) -> Vec<bool> {
    (first..first.saturating_add(count))
        .map(|k| k < MAX_EMITTERS && bits & (1_u64 << k) != 0)
        .collect()
}

/// `model`'s clouds as ghost `ghost`'s, its emitters numbered from `first`
/// (moved past them), the swatches read through `loader`.
pub fn cloud_views(
    model: &AgentModel,
    (ghost, first): (usize, &mut usize),
    loader: &AgentLoader,
    out: &mut Vec<CloudView>,
) {
    for (cloud, c) in model.clouds().iter().enumerate() {
        let texture = c.texture();
        let swatch = texture.and_then(|t| loader.load_texture(t)).and_then(|t| {
            let size = [t.width(), t.height()].map(|v| usize::try_from(v).unwrap_or(0));
            shrink(size[0], size[1], t.pixels())
        });
        let (drag, life) = c.authored();
        out.push(CloudView {
            ghost,
            cloud,
            curves: c.curves(SAMPLES),
            emitters: c.emitter_count(),
            first: *first,
            texture,
            swatch,
            drag,
            life,
            emitter: c.first_emitter(),
        });
        *first = first.saturating_add(c.emitter_count());
    }
}

/// Model `file`'s authoring view read headless (the window's shot): its
/// clouds and the bands of a run of `seconds` with no visibility tracks
/// (every emitter on unless a cloud refuses).
pub fn headless(loader: &AgentLoader, file: u32, seconds: f32) -> AuthoringFrame {
    use eden_client::agent_model::AgentKind;
    use eden_client::agent_model::clouds::CloudSims;
    let Ok(model) = loader.load(&AgentKind::Npc {
        model_file_id: file,
    }) else {
        return AuthoringFrame::default();
    };
    let mut clouds = Vec::new();
    cloud_views(&model, (0, &mut 0), loader, &mut clouds);
    let mut sims = CloudSims::new(model.clouds(), 1);
    let mut bands = Bands::default();
    let step = 1.0 / 30.0;
    let mut at = 0.0;
    while at <= seconds {
        sims.advance(model.clouds(), None, (step, None), &[]);
        bands.record(at, sims.emitting());
        at += step;
    }
    AuthoringFrame {
        view: Some(Arc::new(Authoring {
            file: Some(file),
            ghosts: 1,
            clouds,
        })),
        spans: bands.spans,
    }
}

impl Live {
    /// The authoring view's frame: read the playing effect's clouds when it
    /// (or a new ghost of it) is placed, hold the mute on its emitters and
    /// record which emitted.
    #[allow(clippy::redundant_closure_for_method_calls, reason = "reads clearer")]
    pub(super) fn viewer_authoring_frame(&mut self, inner: &Inner) {
        let Some(current) = self.viewer.current.as_ref().filter(|c| c.placed) else {
            return;
        };
        let (file, elapsed) = (current.file, current.elapsed);
        // A/B: the B ghosts take the edit, the A ghosts play as authored.
        let b_ids: Vec<u32> = current
            .b_ghosts
            .iter()
            .filter(|&&g| self.ghosts.get(g).is_some())
            .map(|&g| super::super::ghost_agent_id(g))
            .collect();
        let ids: Vec<u32> = current
            .ghosts
            .iter()
            .filter(|&&g| self.ghosts.get(g).is_some())
            .map(|&g| super::super::ghost_agent_id(g))
            .filter(|&id| self.world.agent_model(id).is_some())
            .collect();
        // Read again when another ghost's model is in (a ghost joins the
        // world a frame or more after it is placed).
        let stale = self
            .viewer
            .authoring
            .as_ref()
            .is_none_or(|a| a.file != file || a.ghosts != ids.len());
        if stale && !ids.is_empty() {
            if self
                .viewer
                .authoring
                .as_ref()
                .is_some_and(|a| a.file != file)
            {
                self.viewer.edits.clear();
            }
            let mut clouds = Vec::new();
            let mut first = 0;
            for (ghost, &id) in ids.iter().enumerate() {
                if let Some(model) = self.world.agent_model(id) {
                    cloud_views(model, (ghost, &mut first), &inner.loader, &mut clouds);
                }
            }
            eden_base::report(&format_args!(
                "viewer: authoring file {file:?}: {} clouds, {} emitters, mute {:#x}",
                clouds.len(),
                clouds.iter().map(|c| c.emitters).sum::<usize>(),
                self.viewer.mute
            ));
            self.viewer.authoring = Some(Arc::new(Authoring {
                file,
                ghosts: ids.len(),
                clouds,
            }));
        }
        let mut on = Vec::new();
        let (mut first, mut cloud) = (0, 0);
        for (at, &id) in ids.iter().enumerate() {
            let (count, clouds) = self.world.agent_model(id).map_or((0, 0), |m| {
                let count = m.clouds().iter().map(|c| c.emitter_count()).sum();
                (count, m.clouds().len())
            });
            let muted = mask(self.viewer.mute, first, count);
            self.world.set_emitters_muted(id, &muted);
            let edits = self.viewer.edits.get(cloud..).unwrap_or_default();
            let edits = edits.get(..clouds).unwrap_or(edits);
            match b_ids.get(at) {
                Some(&b) => {
                    self.world.set_emitters_muted(b, &muted);
                    self.world.set_cloud_edits(b, edits);
                    self.world.set_cloud_edits(id, &[]);
                }
                None => self.world.set_cloud_edits(id, edits),
            }
            on.extend_from_slice(self.world.emitters_on(id));
            first = first.saturating_add(count);
            cloud = cloud.saturating_add(clouds);
        }
        self.viewer.bands.record(elapsed, &on);
    }
}
