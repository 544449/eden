//! **OURS**: each condition showing keeps its own thunder and its own sounds
//! through a switch, played at its share of the cross-fade.
//!
//! One [`Thunder`] and one [`ConditionSounds`] following the frame's
//! condition would hand them to the incoming one at a switch's first tick:
//! Heavy Rain's thunder would stop the moment Snow began to fade in, and
//! every clap and sound would play at full volume whatever the cross-fade.
//!
//! Instead, a voice per condition ([`WeatherVoices::step`], keyed by its index):
//! - the outgoing one keeps its schedule and its claps on their way, and
//!   everything it plays carries its share ([`super::Outgoing::intensity`]);
//! - the incoming one starts as GWToolbox starts a condition (the first step
//!   schedules) and plays at its share ([`super::WeatherFrame::intensity`]);
//! - a voice whose condition no longer shows (its share reached 0) is
//!   dropped, with whatever was still on its way (silent by then);
//! - the flash is each voice's at its share, summed (at most
//!   [`super::thunder::FLASH_PEAK`]).
//!
//! The shares are the cross-fade's own ([`super::onset`], the 2 s
//! smoothstep), so a voice comes in and goes out with its picture and
//! nothing pops at either end. A settled condition's share is 1: what it
//! plays is unchanged. **OURS:** GWToolbox plays every sound at volume 1
//! whatever the intensity (`UpdateSounds`, `sounds.rs`), and has no
//! switch-long thunder.
//!
//! Deterministic: the draws are the caller's ([`WeatherRng`]), shared by the
//! voices in index order.

use super::condition::Condition;
use super::rng::WeatherRng;
use super::sounds::{ConditionSound, ConditionSounds, SoundGate};
use super::thunder::{FLASH_PEAK, Strike, Thunder};

/// One condition showing this tick: its index, its share of the cross-fade
/// (`0..=1`) and its settings.
#[derive(Clone, Copy, Debug)]
pub struct VoiceLayer<'a> {
    /// The condition (an index into the prefs' list).
    pub condition: usize,
    /// Its share of the cross-fade.
    pub share: f32,
    /// Its settings.
    pub settings: &'a Condition,
}

/// What the sounds may do this tick ([`SoundGate`]'s cases for the whole
/// weather).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceGate {
    /// Weather off, a loading screen, a map that takes no weather: every
    /// voice's sound schedule is cleared.
    Reset,
    /// The world map covers the view: the sound countdowns pause.
    Hidden,
    /// The view is live.
    Live,
}

/// One condition's thunder and sounds.
#[derive(Clone, Debug, Default, PartialEq)]
struct Voice {
    condition: usize,
    /// Its last share: what its claps, sounds and flash carry.
    share: f32,
    thunder: Thunder,
    sounds: ConditionSounds,
}

/// What one [`WeatherVoices::step`] produced: each item with the gain it
/// plays at (its condition's share, `0..=1`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoicesStep {
    /// Strikes this tick (their flashes have started).
    pub strikes: Vec<(Strike, f32)>,
    /// Claps arriving this tick.
    pub claps: Vec<(Strike, f32)>,
    /// Condition sounds due this tick.
    pub sounds: Vec<(ConditionSound, f32)>,
}

/// Every showing condition's voice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherVoices {
    voices: Vec<Voice>,
}

impl WeatherVoices {
    /// One tick of `dt` seconds over the conditions showing (`layers`: the
    /// frame's own, then the outgoing one's during a switch). Thunder
    /// strikes only for a condition with thunder; a clap on its way arrives
    /// while its condition still shows.
    pub fn step(
        &mut self,
        dt: f32,
        layers: &[VoiceLayer<'_>],
        gate: VoiceGate,
        (thunder_rng, sound_rng): (&mut impl WeatherRng, &mut impl WeatherRng),
    ) -> VoicesStep {
        self.voices.retain(|v| {
            layers
                .iter()
                .any(|l| l.condition == v.condition && l.share > 0.0)
        });
        let mut out = VoicesStep::default();
        for layer in layers.iter().filter(|l| l.share > 0.0) {
            if !self.voices.iter().any(|v| v.condition == layer.condition) {
                self.voices.push(Voice {
                    condition: layer.condition,
                    ..Voice::default()
                });
            }
            let Some(voice) = self
                .voices
                .iter_mut()
                .find(|v| v.condition == layer.condition)
            else {
                continue;
            };
            let share = layer.share.clamp(0.0, 1.0);
            voice.share = share;
            let c = layer.settings;
            let interval = c.thunder.then_some(c.thunder_interval);
            let step = voice.thunder.step(dt, interval, thunder_rng);
            out.strikes.extend(step.strike.map(|s| (s, share)));
            out.claps.extend(step.claps.into_iter().map(|s| (s, share)));
            let sound_gate = match gate {
                VoiceGate::Reset => SoundGate::Reset,
                VoiceGate::Hidden => SoundGate::Hidden,
                VoiceGate::Live => SoundGate::Shown(layer.condition, c),
            };
            out.sounds.extend(
                voice
                    .sounds
                    .step(dt, sound_gate, sound_rng)
                    .map(|s| (s, share)),
            );
        }
        out
    }

    /// The flash now: each voice's at its share, summed, at most
    /// [`FLASH_PEAK`].
    #[must_use]
    pub fn flash(&self) -> f32 {
        self.voices
            .iter()
            .map(|v| v.thunder.flash() * v.share)
            .sum::<f32>()
            .min(FLASH_PEAK)
    }
}

#[cfg(test)]
mod tests;
