//! What decides the shadows of the day's sun and moon: how strong they are,
//! their colour, how they soften, how far they reach and where the light
//! stands.
//!
//! Eden draws them with its own sun shadow. Where that differs from the
//! source, and why, is said at each number.
//!
//! Source: GWToolbox++ `Windows/GwForever/SunShadows.{h,cpp}` (MIT): the
//! settings, their defaults, `ShadowStrength` and the numbers `Apply` hands
//! its shader.

use super::light::SAME_OPERAND;
use super::smoothstep;
use super::state::DayState;
use crate::lerp::lerp;

/// How far Eden's own sun shadow reaches, world units: what the default
/// [`ShadowSettings::distance`] stands for.
const OWN_REACH: f32 = 6000.0;
/// How far the source's second, coarse map reaches.
const FAR_REACH: f32 = 10_000.0;
/// The heights (the light direction's Z) over which a shadow appears.
const RISE: [f32; 2] = [0.03, 0.20];
/// The side of a shadow map without [`ShadowSettings::high_resolution`].
const COARSE_SIDE: u32 = 2048;

/// The settings of the shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one tick box of the window"
)]
pub struct ShadowSettings {
    /// The sun and the moon cast shadows.
    pub enabled: bool,
    /// How dark they are, `0..=1`.
    pub strength: f32,
    /// How far around the player they are drawn finely.
    pub distance: f32,
    /// Characters cast them too.
    pub characters: bool,
    /// How far away a character still does.
    pub character_distance: f32,
    /// They take the place of the game's own shadows.
    pub replace_game: bool,
    /// Finer shadow maps.
    pub high_resolution: bool,
    /// How far the shade takes the hour's colour, `0..=1`.
    pub shade_tint: f32,
    /// How much a shadow softens away from what casts it.
    pub contact_hardening: f32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 0.6,
            distance: 2400.0,
            characters: true,
            character_distance: 900.0,
            replace_game: true,
            high_resolution: true,
            shade_tint: 1.0,
            contact_hardening: 1.0,
        }
    }
}

impl ShadowSettings {
    /// Whether the sun's shadows are drawn anew each frame, rather than taken
    /// from the map's baked shade. `day`: the map has one.
    ///
    /// `own` is the player's choice for the game without the day, and what
    /// this returns again as soon as the day no longer asks for more.
    /// `baked_only`: this device draws the baked shade only.
    #[must_use]
    pub const fn dynamic(&self, day: bool, own: bool, baked_only: bool) -> bool {
        own || (day && self.enabled && self.replace_game && !baked_only)
    }

    /// A shadow map's side in texels, where the player's own is `own`.
    #[must_use]
    pub const fn map_side(&self, day: bool, own: u32) -> u32 {
        if day && self.enabled && !self.high_resolution && own > COARSE_SIDE {
            COARSE_SIDE
        } else {
            own
        }
    }
}

/// The shadows of one moment, from [`ShadowTerms::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowTerms {
    /// On the strength of Eden's sun shadow, `0..=1`. The source darkens the
    /// whole pixel by its strength; Eden takes away the sun and leaves the
    /// ambient light. So the source's default stands for Eden's full shadow.
    pub strength_scale: f32,
    /// On the ambient light, which in Eden is what lights the shade. The
    /// source colours the shaded pixels only.
    pub ambient: [f32; 3],
    /// The least radius of a soft edge, world units, and what it grows by per
    /// unit between the ground and what casts the shadow.
    pub penumbra: [f32; 2],
    /// How far the fine shadows reach.
    pub reach: f32,
    /// How far the last, coarse ones do.
    pub last_reach: f32,
    /// How far away a character still casts one, from the point the camera
    /// looks at; `None` for never.
    pub character_reach: Option<f32>,
}

impl ShadowTerms {
    /// The shadows of `state`; `None` where Eden's own stay as they are: on a
    /// map without a day, with the day's shadows off, or while the baked
    /// shade is drawn (`dynamic` as [`ShadowSettings::dynamic`] gave it).
    #[must_use]
    pub fn new(settings: &ShadowSettings, state: &DayState, dynamic: bool) -> Option<Self> {
        if !(state.cycle && settings.enabled && dynamic) {
            return None;
        }
        let reach = OWN_REACH * settings.distance / ShadowSettings::default().distance;
        Some(Self {
            strength_scale: (strength(settings, state) / ShadowSettings::default().strength)
                .clamp(0.0, 1.0),
            // Also while the light is too low for shadows: all is shade then,
            // and a colour that went with them would brighten it.
            ambient: tint(settings.shade_tint, state),
            penumbra: [0.3, 0.01 * settings.contact_hardening],
            reach,
            last_reach: if settings.replace_game {
                FAR_REACH.max(reach)
            } else {
                reach
            },
            character_reach: settings.characters.then_some(settings.character_distance),
        })
    }

    /// `next`, with this one's strength and colour where that is no change to
    /// the eye; and whether it is one. The first and the last bit of strength
    /// always is: without any no shadow is drawn at all.
    #[must_use]
    pub fn follow(&self, next: Self) -> (Self, bool) {
        let far = |a: f32, b: f32| (a - b).abs() > SAME_OPERAND;
        let moved = far(self.strength_scale, next.strength_scale)
            || (self.strength_scale > 0.0) != (next.strength_scale > 0.0)
            || self
                .ambient
                .into_iter()
                .zip(next.ambient)
                .any(|(a, b)| far(a, b));
        let held = Self {
            strength_scale: self.strength_scale,
            ambient: self.ambient,
            ..next
        };
        (if moved { next } else { held }, moved)
    }
}

/// 0 while the light is at the horizon, 1 once it stands well over it.
fn risen(up: f32) -> f32 {
    let [low, high] = RISE;
    smoothstep(low, high, up)
}

/// How much the source darkens a shaded pixel, by day. At night all of the
/// moonlight goes ([`DayState::shadow_gain`]), and the shade is about as deep
/// as the source's.
fn strength(settings: &ShadowSettings, state: &DayState) -> f32 {
    let [_, _, up] = state.light_direction;
    settings.strength * state.shadow_gain * risen(up)
}

/// The colour of the shade: blue by day, more so while the sun is low, less
/// at night.
fn tint(amount: f32, state: &DayState) -> [f32; 3] {
    let low_sun = state.dawn.max(state.dusk);
    let night = state.night.clamp(0.0, 1.0);
    let at = |day: f32, low: f32, moon: f32| {
        let full = lerp(lerp(day, low, low_sun), moon, night);
        1.0 - amount * (1.0 - full)
    };
    [at(0.86, 0.76, 0.92), at(0.93, 0.86, 0.95), 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::clock::{CloudTravel, Moment, set_clock};
    use crate::day_night::settings::{ClockMode, DaySettings};
    use crate::day_night::state::evaluate;

    fn near(got: &[f32], want: &[f32]) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 2e-6, "{got:?}, not {want:?}");
        }
    }

    fn noon() -> DayState {
        DayState {
            cycle: true,
            light_direction: [0.6, 0.0, 0.8],
            shadow_gain: 1.0,
            ..DayState::default()
        }
    }

    fn dusk() -> DayState {
        DayState {
            cycle: true,
            light_direction: [-0.36, 0.927, 0.11],
            shadow_gain: 0.7,
            day: 0.3,
            dusk: 0.6,
            dawn: 0.1,
            night: 0.25,
            ..DayState::default()
        }
    }

    fn night() -> DayState {
        DayState {
            cycle: true,
            light_direction: [0.5, -0.7, 0.51],
            shadow_gain: 1.0,
            moon_gain: 0.4,
            day: 0.0,
            night: 1.4,
            ..DayState::default()
        }
    }

    /// The numbers were printed by the source's own code, but for the night's
    /// strength: [`strength`] says why.
    ///
    /// Fails with any of: `moon_gain` in the strength; the higher end of [`RISE`]
    /// at .17; dusk alone for the low sun's colour; the night not clamped.
    #[test]
    fn strength_and_colour_are_gwtoolboxs() {
        let usual = ShadowSettings::default();
        let set = ShadowSettings {
            strength: 0.9,
            shade_tint: 0.4,
            contact_hardening: 1.5,
            ..usual
        };
        let dawn = DayState {
            dawn: 0.8,
            light_direction: [0.999, 0.0, 0.03],
            ..noon()
        };
        for (settings, state, dark, [r, g]) in [
            (usual, noon(), 0.6, [0.86, 0.93]),
            (usual, dusk(), 0.191_491_95, [0.83, 0.903_5]),
            (usual, night(), 0.6, [0.92, 0.95]),
            (usual, dawn, 0.0, [0.78, 0.874]),
            (set, dusk(), 0.287_237_94, [0.932, 0.961_4]),
        ] {
            near(&[strength(&settings, &state)], &[dark]);
            near(&tint(settings.shade_tint, &state), &[r, g, 1.0]);
        }
        let softening = |settings| {
            ShadowTerms::new(&settings, &noon(), true)
                .expect("a day")
                .penumbra
        };
        near(&softening(usual), &[0.3, 0.01]);
        near(&softening(set), &[0.3, 0.015]);
    }

    /// Fails when the source's strength is taken as Eden's scale.
    #[test]
    fn the_default_strength_is_edens() {
        let usual = ShadowSettings::default();
        let terms = ShadowTerms::new(&usual, &noon(), true).expect("a day");
        near(&[terms.strength_scale], &[1.0]);
        near(&terms.ambient, &[0.86, 0.93, 1.0]);
        // Stronger than Eden's full shadow there is none; weaker there is.
        let scale = |strength| {
            let settings = ShadowSettings { strength, ..usual };
            ShadowTerms::new(&settings, &noon(), true)
                .expect("a day")
                .strength_scale
        };
        near(&[scale(1.0), scale(0.3), scale(0.0)], &[1.0, 0.5, 0.0]);
    }

    /// Through a whole day of the real state: with the light at or under the
    /// horizon no shadow, and neither it nor the colour of the shade jumps.
    ///
    /// Fails when [`risen`] is left out of the strength.
    #[test]
    fn no_shadow_below_the_horizon() {
        let mut below = 0;
        let mut above = 0;
        let mut last: Option<ShadowTerms> = None;
        for minute in 0..=1440_u16 {
            let hour = (f32::from(minute) / 60.0).min(23.999);
            let mut settings = DaySettings::default();
            set_clock(&mut settings, ClockMode::Fixed, hour, 0.0);
            let now = Moment {
                utc_seconds: 900_000.0,
                local_hours: 0.0,
                map_sun: None,
            };
            let state = evaluate(&settings, 638, now, &mut CloudTravel::default(), None);
            let terms = ShadowTerms::new(&ShadowSettings::default(), &state, true).expect("a day");
            let [_, _, up] = state.light_direction;
            if up <= 0.03 {
                below += 1;
                near(&[terms.strength_scale], &[0.0]);
            } else {
                above += 1;
            }
            if let Some(last) = last {
                let step = |a: f32, b: f32| (a - b).abs();
                assert!(
                    step(last.strength_scale, terms.strength_scale) < 0.06,
                    "{hour}"
                );
                for (a, b) in last.ambient.into_iter().zip(terms.ambient) {
                    assert!(step(a, b) < 0.02, "{hour}");
                }
            }
            last = Some(terms);
        }
        assert!(below > 10 && above > 1000, "{below} below, {above} above");
    }

    /// Fails with the day's wish alone, without the player's.
    #[test]
    fn the_users_mode_comes_back() {
        let usual = ShadowSettings::default();
        let no_day = DayState::default();
        let kept = ShadowSettings {
            replace_game: false,
            ..usual
        };
        let off = ShadowSettings {
            enabled: false,
            ..usual
        };
        for own in [false, true] {
            assert!(usual.dynamic(true, own, false));
            for (settings, day) in [(usual, false), (kept, true), (off, true)] {
                assert_eq!(settings.dynamic(day, own, false), own);
            }
        }
        // Without a day, or with its shadows off, nothing of Eden's changes.
        assert_eq!(ShadowTerms::new(&usual, &no_day, true), None);
        assert_eq!(ShadowTerms::new(&off, &noon(), true), None);
    }

    /// Fails when `baked_only` is not asked.
    #[test]
    fn mobile_keeps_the_bake() {
        let usual = ShadowSettings::default();
        let dynamic = usual.dynamic(true, false, true);
        assert!(!dynamic);
        assert_eq!(ShadowTerms::new(&usual, &noon(), dynamic), None);
    }

    /// Fails when the reach is capped at Eden's own, or the last reach is
    /// always the far one.
    #[test]
    fn how_far_the_shadows_reach() {
        let usual = ShadowSettings::default();
        let of = |settings| ShadowTerms::new(&settings, &noon(), true).expect("a day");
        let reaches = |settings| {
            let t = of(settings);
            [t.reach, t.last_reach, t.character_reach.unwrap_or(-1.0)]
        };
        near(&reaches(usual), &[6000.0, 10_000.0, 900.0]);
        let near_only = ShadowSettings {
            distance: 1200.0,
            characters: false,
            replace_game: false,
            ..usual
        };
        near(&reaches(near_only), &[3000.0, 3000.0, -1.0]);
        let wide = ShadowSettings {
            distance: 4800.0,
            character_distance: 3000.0,
            ..usual
        };
        near(&reaches(wide), &[12_000.0, 12_000.0, 3000.0]);
    }

    /// The day asks for a coarser map than the player's own, never a finer.
    ///
    /// Fails when `day` is not asked.
    #[test]
    fn how_fine_the_map_is() {
        let usual = ShadowSettings::default();
        let coarse = ShadowSettings {
            high_resolution: false,
            ..usual
        };
        let off = ShadowSettings {
            enabled: false,
            ..coarse
        };
        for own in [4096, 3072, 2048] {
            assert_eq!(usual.map_side(true, own), own);
            assert_eq!(coarse.map_side(true, own), 2048);
            assert_eq!(coarse.map_side(false, own), own, "no day");
            assert_eq!(off.map_side(true, own), own);
        }
    }

    /// A step too small to see is not handed over, and small steps still add
    /// up to one that is. What else changes comes along at once.
    ///
    /// Fails when the strength is held and the answer is always "not moved".
    #[test]
    fn small_steps_add_up() {
        let settings = ShadowSettings::default();
        let first = ShadowTerms::new(&settings, &noon(), true).expect("a day");
        let step = |held: &ShadowTerms, by: f32| {
            held.follow(ShadowTerms {
                strength_scale: 1.0 - by,
                reach: 3000.0,
                ..first
            })
        };
        let (held, moved) = step(&first, 0.001);
        assert!(!moved && held.reach < 3001.0);
        near(&[held.strength_scale], &[1.0]);
        let (held, moved) = step(&held, 0.0015);
        assert!(!moved);
        let (held, moved) = step(&held, 0.0025);
        assert!(moved);
        near(&[held.strength_scale], &[0.9975]);
        let (_, moved) = held.follow(ShadowTerms {
            ambient: [0.9, 0.93, 1.0],
            ..held
        });
        assert!(moved, "the colour alone");
    }

    /// As the light goes down its last bit of strength goes too, and does not
    /// stay held above 0, where shadows nobody sees would still be drawn.
    ///
    /// Fails when only a change over `SAME_OPERAND` counts.
    #[test]
    fn the_last_bit_of_strength_goes() {
        let settings = ShadowSettings::default();
        let first = ShadowTerms::new(&settings, &noon(), true).expect("a day");
        let with = |strength_scale| ShadowTerms {
            strength_scale,
            ..first
        };
        let (down, moved) = with(0.001).follow(with(0.0));
        assert!(moved);
        near(&[down.strength_scale], &[0.0]);
        assert!(!down.follow(with(0.0)).1, "it stays down");
        let (up, moved) = down.follow(with(0.001));
        assert!(moved && up.strength_scale > 0.0);
    }
}
