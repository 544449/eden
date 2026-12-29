//! The map's sound: ambience and music chosen by where the camera
//! looks.
//!
//! Each map frame, sound updates first, with the **camera target** and 2-D
//! squared distances.
//!
//! - **Ambience**: every region with an ambience name and `d² ≤ r2²`
//!   contributes 1 inside `r0`, else `(r2² − d²)/(r2² − r0²)`; the map's global
//!   ambience takes `1 − Σ` when `Σ < 1`.
//! - **Music**: one region with a music name is `best` — inside `r0` beats the
//!   fade zone beats beyond `r1`; nearer wins within a class; a tie goes to the
//!   later entry. No best → the global music at 1. With `d² ≤ r1²`: best at 1
//!   inside `r0`, else `(r1² − d²)/(r1² − r0²)`. Otherwise the global music at
//!   `(d² − r1²)/(r2² − r1²)`, clamped to 1 (**Eden's clamp**; the formula
//!   exceeds 1 past `r2`).
//! - **The selector's update**: sort by (frame stamp, weight) descending, keep at most
//!   4 current entries; any other or stale one is stopped over 1000 ms; a kept entry
//!   with no handle that has not failed is played (type 0 ambience, 3 music); a null
//!   result marks it failed; then its volume is set to `w / max(1, Σw)`.
//! - Assumed: two regions naming one script share one entry, their weights
//!   summed (the select is keyed by name).
//!
//! Eden-original structure over those rules.

use crate::engine::{SoundEngine, SoundHandle};
use crate::mixer::SoundType;

/// Entries one selector keeps playing.
pub const MAX_SELECTED: usize = 4;

/// The stop fade for an entry that drops out, ms.
pub const DROP_FADE_MS: u32 = 1000;

/// The fade when a selector is switched off, ms.
pub const DISABLE_FADE_MS: u32 = 500;

/// One emitter region, its names resolved to file ids.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Region {
    /// Ambience script.
    pub ambience: Option<u32>,
    /// Music director script.
    pub music: Option<u32>,
    /// World X.
    pub x: f32,
    /// World Y.
    pub y: f32,
    /// `r0²`.
    pub r0_sq: f32,
    /// `r1²`.
    pub r1_sq: f32,
    /// `r2²`.
    pub r2_sq: f32,
}

/// A map's sound data.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MapSoundData {
    /// The global ambience.
    pub ambience: Option<u32>,
    /// The global music.
    pub music: Option<u32>,
    /// The regions.
    pub regions: Vec<Region>,
}

/// One sound-selector entry.
#[derive(Clone, Copy, Debug)]
struct Entry {
    failed: bool,
    frame: u32,
    file: u32,
    handle: Option<SoundHandle>,
    weight: f32,
}

/// One sound selector.
#[derive(Debug)]
struct Select {
    ty: SoundType,
    entries: Vec<Entry>,
}

impl Select {
    const fn new(ty: SoundType) -> Self {
        Self {
            ty,
            entries: Vec::new(),
        }
    }

    fn update(&mut self, engine: &mut SoundEngine, frame: u32, candidates: &[(u32, f32)]) {
        for &(file, weight) in candidates {
            if weight <= 0.0 {
                continue;
            }
            match self.entries.iter_mut().find(|e| e.file == file) {
                Some(e) if e.frame == frame => e.weight += weight,
                Some(e) => {
                    e.frame = frame;
                    e.weight = weight;
                }
                None => self.entries.push(Entry {
                    failed: false,
                    frame,
                    file,
                    handle: None,
                    weight,
                }),
            }
        }
        self.entries
            .sort_by(|a, b| b.frame.cmp(&a.frame).then(b.weight.total_cmp(&a.weight)));
        let mut kept = 0;
        let mut i = 0;
        while i < self.entries.len() {
            let entry = self.entries.get(i).copied();
            let Some(entry) = entry else { break };
            if entry.frame == frame && kept < MAX_SELECTED {
                kept = kept.saturating_add(1);
                i = i.saturating_add(1);
            } else {
                if let Some(h) = entry.handle {
                    engine.stop(h, DROP_FADE_MS);
                }
                self.entries.remove(i);
            }
        }
        let ty = self.ty as u32;
        for entry in &mut self.entries {
            if entry.handle.is_none() && !entry.failed {
                entry.handle = engine.play(entry.file, ty);
                entry.failed = entry.handle.is_none();
            }
        }
        let total: f32 = self.entries.iter().map(|e| e.weight).sum::<f32>().max(1.0);
        for entry in &self.entries {
            if let Some(h) = entry.handle {
                engine.set_sound_volume(h, entry.weight / total);
            }
        }
    }

    fn stop(&mut self, engine: &mut SoundEngine, ms: u32) {
        for entry in self.entries.drain(..) {
            if let Some(h) = entry.handle {
                engine.stop(h, ms);
            }
        }
    }
}

/// A map's ambience and music selectors. See the module docs.
#[derive(Debug)]
pub struct MapSound {
    data: MapSoundData,
    ambience: Select,
    music: Select,
    frame: u32,
    ambience_on: bool,
    music_on: bool,
    /// This frame's candidates, a kept scratch buffer.
    weights: Vec<(u32, f32)>,
}

impl MapSound {
    /// The selectors over `data`, both on.
    #[must_use]
    pub const fn new(data: MapSoundData) -> Self {
        Self {
            data,
            ambience: Select::new(SoundType::Background),
            music: Select::new(SoundType::Music),
            frame: 0,
            ambience_on: true,
            music_on: true,
            weights: Vec::new(),
        }
    }

    /// One frame at the camera target.
    pub fn update(&mut self, engine: &mut SoundEngine, target_x: f32, target_y: f32) {
        self.frame = self.frame.wrapping_add(1);
        if self.ambience_on {
            ambience_weights(&self.data, target_x, target_y, &mut self.weights);
            self.ambience.update(engine, self.frame, &self.weights);
        }
        if self.music_on {
            music_weights(&self.data, target_x, target_y, &mut self.weights);
            self.music.update(engine, self.frame, &self.weights);
        }
    }

    /// A selector switched off stops its sounds over 500 ms (cinematics).
    pub fn enable(&mut self, engine: &mut SoundEngine, music: bool, ambience: bool) {
        if !music && self.music_on {
            self.music.stop(engine, DISABLE_FADE_MS);
        }
        if !ambience && self.ambience_on {
            self.ambience.stop(engine, DISABLE_FADE_MS);
        }
        self.music_on = music;
        self.ambience_on = ambience;
    }
}

fn dist_sq(r: &Region, x: f32, y: f32) -> f32 {
    let dx = r.x - x;
    let dy = r.y - y;
    dx * dx + dy * dy
}

/// The ambience weights, into `out` (cleared first).
fn ambience_weights(data: &MapSoundData, x: f32, y: f32, out: &mut Vec<(u32, f32)>) {
    out.clear();
    let mut sum = 0.0;
    for r in &data.regions {
        let Some(file) = r.ambience else { continue };
        let d = dist_sq(r, x, y);
        if d > r.r2_sq {
            continue;
        }
        let w = if d <= r.r0_sq || r.r2_sq <= r.r0_sq {
            1.0
        } else {
            (r.r2_sq - d) / (r.r2_sq - r.r0_sq)
        };
        sum += w;
        out.push((file, w));
    }
    if sum < 1.0
        && let Some(global) = data.ambience
    {
        out.push((global, 1.0 - sum));
    }
}

/// The music weights, into `out` (cleared first).
#[allow(
    clippy::many_single_char_names,
    reason = "x, y, d², region, weight as in the ambience half"
)]
fn music_weights(data: &MapSoundData, x: f32, y: f32, out: &mut Vec<(u32, f32)>) {
    out.clear();
    // (class, d², region): class 0 inside r0, 1 in the fade zone, 2 beyond r1.
    let mut best: Option<(u8, f32, &Region)> = None;
    for r in &data.regions {
        if r.music.is_none() {
            continue;
        }
        let d = dist_sq(r, x, y);
        let class = if d <= r.r0_sq {
            0
        } else if d <= r.r1_sq {
            1
        } else {
            2
        };
        let better = match best {
            None => true,
            Some((bc, bd, _)) => class < bc || (class == bc && d <= bd),
        };
        if better {
            best = Some((class, d, r));
        }
    }
    let Some((_, d, r)) = best else {
        out.extend(data.music.map(|m| (m, 1.0)));
        return;
    };
    if d <= r.r1_sq {
        let w = if d <= r.r0_sq || r.r1_sq <= r.r0_sq {
            1.0
        } else {
            (r.r1_sq - d) / (r.r1_sq - r.r0_sq)
        };
        if let Some(m) = r.music {
            out.push((m, w));
        }
    } else if let Some(global) = data.music {
        let w = if r.r2_sq <= r.r1_sq {
            1.0
        } else {
            ((d - r.r1_sq) / (r.r2_sq - r.r1_sq)).min(1.0)
        };
        out.push((global, w));
    }
}
