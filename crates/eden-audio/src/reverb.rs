//! The listener reverb and the global occlusion cap: the sound system's EAX
//! listener half.
//!
//! **The reverb follows the ambience scripts, not the map geometry.** A
//! sound script's `SET_EAX_PRESET` (`eden_assets::sound::vm`) stores a
//! preset index in its context; after the run the scheduler registers the
//! script's sound as a reverb source ([`ListenerReverb::register`]): it goes
//! to the tail of the source list (a second set moves it there again), and
//! it leaves the list when the sound is gone.
//!
//! **The blend** ([`blend`]), at each listener update: the first
//! [`MAX_SOURCES`] sources of the list, each weighted by its sound's play
//! volume as a range (`10^(mB/2000)`; the map ambience selectors set it to
//! the area's share), each field `base + Σ w·(preset − base)` from the
//! field's minimum (millibels from -10000, each term truncated to an
//! integer; decay times and ratios from 0.1, pans from -1, echo time from
//! 0.075, modulation time from 0.04, air absorption from -100; the rest
//! from 0). The weights are not normalised: two full-volume sources
//! overshoot and the listener clamp (`Reverb::clamped`) bounds them. The
//! result goes to the device only when it differs from the last, and only
//! with EAX on. **With no source the listener keeps what it had.**
//!
//! **EAX on / off** installs the default listener (`Reverb::DEFAULT`), or
//! with EAX off the room at -10000 (`Reverb::OFF`), and pushes it.
//!
//! **The global occlusion cap**: the script's `EAX_OCCLUSION` (`pct`, `ms`)
//! ramps a volume scale to `pct` over `ms`; every voice's occlusion is
//! `min(cap, its own)` in millibels (`crate::occlusion`). Reverb init sets
//! it to 1 (no cap).

use eden_assets::sound::reverb::{Reverb, ReverbTable};

use crate::engine::SoundHandle;
use crate::mixer::{VolumeScale, millibels_to_range};

/// The sources one listener update blends.
pub const MAX_SOURCES: usize = 4;

/// The client's millibel base.
const MB_BASE: i32 = -10_000;

/// `presets` blended by `(preset, play volume mB)`, in list order; only the
/// first [`MAX_SOURCES`] count. Clamped. See the module docs.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "the client's float-to-int truncation of each millibel term"
)]
pub fn blend<'a>(sources: impl IntoIterator<Item = (&'a Reverb, i32)>) -> Reverb {
    let mut out = Reverb {
        room: MB_BASE,
        room_hf: MB_BASE,
        room_lf: MB_BASE,
        room_rolloff: 0.0,
        decay_time: 0.1,
        decay_hf_ratio: 0.1,
        decay_lf_ratio: 0.1,
        reflections: MB_BASE,
        reflections_delay: 0.0,
        reflections_pan: [-1.0; 3],
        echo_time: 0.075,
        echo_depth: 0.0,
        modulation_time: 0.04,
        modulation_depth: 0.0,
        reverb: MB_BASE,
        reverb_delay: 0.0,
        reverb_pan: [-1.0; 3],
        diffusion: 0.0,
        air_absorption_hf: -100.0,
    };
    for (p, mb) in sources.into_iter().take(MAX_SOURCES) {
        let w = millibels_to_range(mb);
        let int = |acc: &mut i32, v: i32| {
            let term = w * v.wrapping_sub(MB_BASE) as f32;
            *acc = acc.wrapping_add(term as i32);
        };
        int(&mut out.room, p.room);
        int(&mut out.room_hf, p.room_hf);
        int(&mut out.room_lf, p.room_lf);
        int(&mut out.reflections, p.reflections);
        int(&mut out.reverb, p.reverb);
        let float = |acc: &mut f32, v: f32, base: f32| *acc += w * (v - base);
        float(&mut out.room_rolloff, p.room_rolloff, 0.0);
        float(&mut out.decay_time, p.decay_time, 0.1);
        float(&mut out.decay_hf_ratio, p.decay_hf_ratio, 0.1);
        float(&mut out.decay_lf_ratio, p.decay_lf_ratio, 0.1);
        float(&mut out.reflections_delay, p.reflections_delay, 0.0);
        float(&mut out.echo_time, p.echo_time, 0.075);
        float(&mut out.echo_depth, p.echo_depth, 0.0);
        float(&mut out.modulation_time, p.modulation_time, 0.04);
        float(&mut out.modulation_depth, p.modulation_depth, 0.0);
        float(&mut out.reverb_delay, p.reverb_delay, 0.0);
        float(&mut out.diffusion, p.diffusion, 0.0);
        float(&mut out.air_absorption_hf, p.air_absorption_hf, -100.0);
        for (acc, v) in out.reflections_pan.iter_mut().zip(p.reflections_pan) {
            float(acc, v, -1.0);
        }
        for (acc, v) in out.reverb_pan.iter_mut().zip(p.reverb_pan) {
            float(acc, v, -1.0);
        }
    }
    out.clamped()
}

/// The listener reverb's state. See the module docs.
#[derive(Debug)]
pub struct ListenerReverb {
    presets: ReverbTable,
    /// The registered sources, oldest first.
    sources: Vec<SoundHandle>,
    /// The listener last computed (and pushed with EAX on).
    current: Reverb,
    /// EAX as last installed; `None` before the first update.
    eax: Option<bool>,
    /// The global occlusion cap.
    global_occlusion: VolumeScale,
}

impl ListenerReverb {
    /// The reverb over `presets`, EAX not yet installed, no cap.
    #[must_use]
    pub const fn new(presets: ReverbTable) -> Self {
        Self {
            presets,
            sources: Vec::new(),
            current: Reverb::OFF,
            eax: None,
            global_occlusion: VolumeScale::new(),
        }
    }

    /// The preset table, once its file is read.
    pub(crate) fn set_presets(&mut self, presets: ReverbTable) {
        self.presets = presets;
    }

    /// The preset table.
    #[must_use]
    pub const fn presets(&self) -> &ReverbTable {
        &self.presets
    }

    /// The listener last computed: the one on the device with EAX on. With
    /// EAX off the device holds [`Reverb::OFF`] while the blend still runs.
    #[must_use]
    pub const fn current(&self) -> &Reverb {
        &self.current
    }

    /// The registered sources, oldest first.
    #[must_use]
    pub fn sources(&self) -> &[SoundHandle] {
        &self.sources
    }

    /// A script set a preset: its sound goes to the tail of the list.
    pub fn register(&mut self, sound: SoundHandle) {
        self.sources.retain(|&s| s != sound);
        self.sources.push(sound);
    }

    /// The script's `EAX_OCCLUSION`: the cap ramps to `scale` over `ms`.
    pub fn scale_global_occlusion(&mut self, scale: f32, ms: u32, now: u32) {
        self.global_occlusion.scale_to(scale, ms, now);
    }

    /// The cap's step, once per voice-effects update.
    pub fn update_global_occlusion(&mut self, now: u32) {
        self.global_occlusion.update(now);
    }

    /// The cap, mB (`0` = none).
    #[must_use]
    pub fn global_occlusion_millibels(&self) -> i32 {
        self.global_occlusion.millibels()
    }

    /// One listener update. `eax`: EAX on; `source`: a registered sound's
    /// `(preset index, play volume mB)`, `None` once it is gone (it leaves
    /// the list). A source whose index names no preset is passed over.
    /// Returns the listener to push to the device: EAX newly on or off, or
    /// with EAX on a blend that changed.
    pub fn update(
        &mut self,
        eax: bool,
        mut source: impl FnMut(SoundHandle) -> Option<(Option<i32>, i32)>,
    ) -> Option<Reverb> {
        let mut push = None;
        if self.eax != Some(eax) {
            self.eax = Some(eax);
            self.current = if eax { Reverb::DEFAULT } else { Reverb::OFF };
            push = Some(self.current);
        }
        let mut live = Vec::with_capacity(MAX_SOURCES);
        self.sources.retain(|&s| {
            let Some((preset, mb)) = source(s) else {
                return false;
            };
            if live.len() < MAX_SOURCES
                && let Some(p) = preset
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| self.presets.get(i))
            {
                live.push((*p, mb));
            }
            true
        });
        if live.is_empty() {
            return push;
        }
        let blended = blend(live.iter().map(|(p, mb)| (p, *mb)));
        if blended != self.current {
            self.current = blended;
            if eax {
                push = Some(blended);
            }
        }
        push
    }
}

impl Default for ListenerReverb {
    fn default() -> Self {
        Self::new(ReverbTable::default())
    }
}

#[cfg(test)]
mod tests;
