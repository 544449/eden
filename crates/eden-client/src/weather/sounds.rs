//! The showing condition's own sounds ([`Condition::sounds`]), one at random
//! every `sound_interval` seconds. Audio-neutral: [`ConditionSounds::step`]
//! hands back what to play; the caller plays it (`eden-cli` `audio`).
//!
//! | here | GWToolbox `9b38451aa` (`origin/dev`), `Modules/WeatherModule.cpp` |
//! |---|---|
//! | [`ConditionSounds::step`] | `UpdateSounds` 472–493 |
//! | when it runs | `SyncWeather` 1039: only while a condition is active and `ready` (no loading screen, no world map); the world map pauses the countdown |
//! | the reset | a condition swap clears `active_particles` (967), its `sound_timer` with it (−1: unscheduled); so does a loading screen (`reset`, 960–970) |
//!
//! The schedule: a condition with no sounds, or a max interval of 0, plays
//! nothing. Its first active step schedules `sound_interval.0..=.1` seconds
//! and plays nothing. Each later step counts down; at 0 one sound is drawn
//! (`min(len − 1, ⌊frand(0, len)⌋)`). A `sound_3d` condition also draws a
//! position 200–1500 units out at a random angle and up to 1000 units
//! above the focus (`cz − frand(0, 1000)`, up is `−Z`). A file id of 0 is
//! skipped. The next interval is drawn either way. **The cross-fade does
//! not gate it:** GWToolbox plays at volume 1 whatever the intensity, a
//! fading-out condition included. GWToolbox's presets: only Heavy and Light
//! Rain have sounds (the two thunderclap files, every 6–60 s), all 2-D.
//!
//! **Deterministic:** the draws are the caller's ([`WeatherRng`]). GWToolbox
//! shares one `frand` with the schedule and the particles; Eden gives the
//! sounds their own, as it does the thunder, so the other draws are as
//! before.
//!
//! Source: the schedule transcribed from GWToolbox++ (
//! `GWToolboxdll/Modules/WeatherModule.cpp`,
//! `9b38451aa`).

use super::condition::Condition;
use super::rng::WeatherRng;

/// The nearest and farthest a `sound_3d` sound is placed from the focus,
/// world units (`frand(200.f, 1500.f)`).
pub const SOUND_3D_DISTANCE: (f32, f32) = (200.0, 1500.0);
/// The most a `sound_3d` sound is placed above the focus, world units
/// (`cz - frand(0.f, 1000.f)`).
pub const SOUND_3D_HEIGHT: f32 = 1000.0;

/// One sound to play now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConditionSound {
    /// The archive sound file id.
    pub file: u32,
    /// A `sound_3d` condition's position, relative to the weather's focus
    /// (world units, up is `−Z`); `None`: a 2-D play.
    pub offset: Option<[f32; 3]>,
    /// The focus is the camera itself, not its target (the condition's
    /// `center_on_camera`, as the particles' volume: `SyncWeather` 992).
    pub from_eye: bool,
}

/// What the showing condition is doing this step.
#[derive(Clone, Copy, Debug)]
pub enum SoundGate<'a> {
    /// Weather off, a loading screen, a map that takes no weather: the
    /// schedule is cleared (GWToolbox's `reset`).
    Reset,
    /// The world map covers the view: the countdown pauses.
    Hidden,
    /// No condition is shown: the schedule is cleared (the swap to none).
    None,
    /// Condition `index` shows (at any intensity).
    Shown(usize, &'a Condition),
}

/// The countdown to the next sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ConditionSounds {
    /// The condition it counts for.
    index: Option<usize>,
    /// Seconds to the next sound; `None`: not scheduled (the next active step
    /// schedules).
    timer: Option<f32>,
}

impl ConditionSounds {
    /// One step of `dt` seconds under `gate`; the sound to play now, if one
    /// is due.
    pub fn step(
        &mut self,
        dt: f32,
        gate: SoundGate<'_>,
        rng: &mut impl WeatherRng,
    ) -> Option<ConditionSound> {
        let (index, c) = match gate {
            SoundGate::Reset | SoundGate::None => {
                *self = Self::default();
                return None;
            }
            SoundGate::Hidden => return None,
            SoundGate::Shown(index, c) => (index, c),
        };
        if self.index != Some(index) {
            // A swap: the new condition starts unscheduled.
            *self = Self {
                index: Some(index),
                timer: None,
            };
        }
        let (lo, hi) = c.sound_interval;
        if c.sounds.is_empty() || hi <= 0.0 {
            return None;
        }
        let Some(timer) = self.timer.as_mut() else {
            self.timer = Some(rng.range(lo, hi));
            return None;
        };
        *timer -= dt.max(0.0);
        if *timer > 0.0 {
            return None;
        }
        let last = c.sounds.len().saturating_sub(1);
        #[allow(clippy::cast_precision_loss, reason = "a short sound list")]
        let count = c.sounds.len() as f32;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a draw in 0..len, floored as GWToolbox's size_t cast"
        )]
        let pick = (rng.range(0.0, count) as usize).min(last);
        let file = c.sounds.get(pick).copied().unwrap_or(0);
        let offset = (file != 0 && c.sound_3d).then(|| {
            let angle = rng.range(0.0, std::f32::consts::TAU);
            let distance = rng.range(SOUND_3D_DISTANCE.0, SOUND_3D_DISTANCE.1);
            let up = rng.range(0.0, SOUND_3D_HEIGHT);
            [distance * angle.cos(), distance * angle.sin(), -up]
        });
        self.timer = Some(rng.range(lo, hi));
        (file != 0).then_some(ConditionSound {
            file,
            offset,
            from_eye: c.center_on_camera,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::condition::default_conditions;
    use crate::weather::rng::Lcg;

    fn heavy_rain() -> Condition {
        default_conditions()
            .into_iter()
            .find(|c| c.name == "Heavy Rain")
            .expect("a preset")
    }

    /// The schedule (`UpdateSounds`): the first active step schedules and
    /// plays nothing; then every play comes `sound_interval` (6–60 s for
    /// Heavy Rain) after the last, picks one of the condition's files, and
    /// is 2-D. Nothing plays while the weather is reset (off, loading) or no
    /// condition shows; the world map pauses the countdown; a swap starts
    /// the new condition unscheduled.
    ///
    /// Fails when the first active step plays.
    #[test]
    fn sounds_come_within_the_interval_after_a_silent_first_step() {
        let rain = heavy_rain();
        let (lo, hi) = rain.sound_interval;
        assert_eq!((lo, hi), (6.0, 60.0));
        let mut s = ConditionSounds::default();
        let mut rng = Lcg::default();
        let shown = SoundGate::Shown(0, &rain);
        assert_eq!(
            s.step(0.1, shown, &mut rng),
            None,
            "the first step schedules only"
        );
        let dt = 0.05_f32;
        let (mut since, mut plays) = (0.0_f32, 0);
        for _ in 0..40_000 {
            since += dt;
            if let Some(play) = s.step(dt, shown, &mut rng) {
                assert!(
                    since >= lo - dt && since <= hi + dt,
                    "{since} s after the last"
                );
                assert!(rain.sounds.contains(&play.file), "{:#x}", play.file);
                assert_eq!(play.offset, None, "2-D");
                since = 0.0;
                plays += 1;
            }
        }
        assert!(plays > 20, "{plays} plays in 2000 s");

        // Off, or nothing showing: nothing, and the schedule starts again.
        for gate in [SoundGate::Reset, SoundGate::None] {
            let mut s = ConditionSounds::default();
            s.step(0.1, shown, &mut rng);
            for _ in 0..2000 {
                assert_eq!(s.step(dt, gate, &mut rng), None);
            }
            assert_eq!(s.step(100.0, shown, &mut rng), None, "unscheduled after it");
        }
        // The world map pauses: the countdown resumes where it was.
        let mut s = ConditionSounds::default();
        s.step(0.1, shown, &mut rng);
        let held = s;
        assert_eq!(s.step(100.0, SoundGate::Hidden, &mut rng), None);
        assert_eq!(s, held);
        // A swap: the new condition schedules first.
        let mut light = rain.clone();
        light.name = "Light Rain".to_owned();
        assert!(
            s.step(100.0, SoundGate::Shown(1, &light), &mut rng)
                .is_none()
        );
        assert!(
            s.step(100.0, SoundGate::Shown(1, &light), &mut rng)
                .is_some()
        );
    }

    /// No sounds, or a max interval of 0: never a play, and no draw.
    ///
    /// Fails when the `hi <= 0` test is dropped.
    #[test]
    fn a_condition_without_sounds_plays_nothing_and_draws_nothing() {
        let mut quiet = heavy_rain();
        quiet.sounds.clear();
        let mut zero = heavy_rain();
        zero.sound_interval = (0.0, 0.0);
        for c in [&quiet, &zero] {
            let mut s = ConditionSounds::default();
            let mut rng = Lcg::default();
            for _ in 0..100 {
                assert_eq!(s.step(1.0, SoundGate::Shown(0, c), &mut rng), None);
            }
            assert_eq!(rng, Lcg::default(), "no draw");
        }
    }

    /// A `sound_3d` condition places each sound 200–1500 units out and up
    /// to 1000 above the focus (up is `−Z`).
    ///
    /// Fails when the sound is placed below the focus.
    #[test]
    #[allow(clippy::many_single_char_names, reason = "the placement's coordinates")]
    fn a_3d_sound_is_placed_around_and_above_the_focus() {
        let mut rain = heavy_rain();
        rain.sound_3d = true;
        rain.sound_interval = (1.0, 1.0);
        let mut s = ConditionSounds::default();
        let mut rng = Lcg::default();
        s.step(0.1, SoundGate::Shown(0, &rain), &mut rng);
        for _ in 0..50 {
            let play = s
                .step(1.0, SoundGate::Shown(0, &rain), &mut rng)
                .expect("one a second");
            let [x, y, z] = play.offset.expect("3-D");
            let r = x.hypot(y);
            assert!((199.9..=1500.1).contains(&r), "{r}");
            assert!((-1000.0..=0.0).contains(&z), "{z}");
        }
    }
}
