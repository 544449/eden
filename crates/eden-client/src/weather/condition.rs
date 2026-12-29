//! GWToolbox's weather conditions: the data model (`WeatherModule.cpp`
//! 40–89), the derived values (144–179) and the seven presets
//! (`DefaultConditions` 181–211), plus Eden's deposit (OURS).
//!
//! Colours are GWToolbox's packed `0xAARRGGBB`: its `imconfig.h` 54 defines
//! `IMGUI_USE_BGRA_PACKED_COLOR`, so an `ImU32` holds alpha, red, green, blue
//! from the high byte down.
//!
//! **Divergence:** GWToolbox keeps a runtime `active` flag in every
//! condition and enforces "one active" wherever it is set; Eden keeps the one
//! active index in [`super::WeatherPrefs::active`], so two cannot be active.
//! `wind_dir_min` / `wind_dir_max` are not carried: GWToolbox keeps them
//! "retained but unused" (70–71), and the heading is always rolled over the
//! full circle.

use crate::day_night::settings::CloudKind;

/// The falling particle (`kTypeRain` / `kTypeSnow`, 41–43).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Precip {
    /// Rain: falls straight, splashes.
    Rain,
    /// Snow: floats sideways, settles.
    Snow,
}

/// What each impact leaves on the ground (`kDecalNone` … `kDecalSettle`,
/// 45–48).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloorDecal {
    /// Nothing.
    None,
    /// A water splash.
    Splash,
    /// A settled flake or patch.
    Settle,
}

/// **OURS**: what a condition leaves on surfaces over time ([`super::cover`]).
/// GWToolbox has no such field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Deposit {
    /// Nothing accumulates.
    None,
    /// Wetness.
    Water,
    /// Snow cover.
    Snow,
    /// Dust or ash cover.
    Dust,
}

/// GWToolbox's `CloudCover` (52–60): a soft band of puffs above the focus;
/// on when `top > base`. Eden hands it on as the frame's fog band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudCover {
    /// Bottom of the band, gwinch above the focus.
    pub base: f32,
    /// Top of the band.
    pub top: f32,
    /// Colour and opacity, `0xAARRGGBB`.
    pub tint: u32,
    /// Puff-count driver, percent.
    pub density: u8,
    /// Puff size.
    pub size: f32,
    /// Horizontal drift speed; the direction follows the wind.
    pub speed: f32,
    /// Horizontal radius of the band.
    pub radius: f32,
}

impl Default for CloudCover {
    fn default() -> Self {
        Self {
            base: 0.0,
            top: 0.0,
            tint: 0x8080_8080,
            density: 20,
            size: 600.0,
            speed: 0.0,
            radius: DEFAULT_RADIUS,
        }
    }
}

impl CloudCover {
    /// Whether the band is on (`top > base`, 1030).
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.top > self.base
    }
}

/// `kMaxRadius` (121): the Spirit range, 2500 gwinch, the volume's largest
/// radius.
pub const MAX_RADIUS: f32 = 2500.0;
/// The default volume and band radius (`spread_radius`, `CloudCover::radius`).
const DEFAULT_RADIUS: f32 = 2500.0;
/// The smallest volume radius `OnSettingsLoaded` allows (1335).
pub const MIN_RADIUS: f32 = 250.0;
/// `column_height_max` (127): the Spirit range.
pub const COLUMN_HEIGHT_MAX: f32 = 2500.0;
/// `particle_area_full` (124): gwinch² each particle covers at 100 %.
pub const PARTICLE_AREA_FULL: f32 = 500.0;
/// `max_particles` (126): the FPS guard on a condition's count.
pub const MAX_PARTICLES: u32 = 30_000;
/// `snow_sway_amp` (135): snow's default drift, gwinch/s.
pub const SNOW_SWAY_AMP: f32 = 120.0;
/// The overcast tint GWToolbox defaults a condition to (80).
pub const DEFAULT_OVERCAST_TINT: u32 = 0xFFA0_9078;
/// White: an untinted particle.
pub const WHITE: u32 = 0xFFFF_FFFF;

/// One weather condition (`WeatherCondition`, 62–88) and Eden's deposit.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the condition's independent switches"
)]
pub struct Condition {
    /// Its name; climate entries name conditions by it.
    pub name: String,
    /// The falling particle.
    pub precip: Precip,
    /// Particle density, percent (0 = a cloud-cover-only condition).
    pub density: u8,
    /// Particle size.
    pub drop_size: f32,
    /// Fall speed, gwinch/s.
    pub fall_speed: f32,
    /// Radius of the volume around the focus.
    pub spread_radius: f32,
    /// Tilt of the fall from straight down, degrees (0..=90).
    pub wind_tilt: f32,
    /// Chance (0..=1) a landing particle leaves its floor decal.
    pub splash_chance: f32,
    /// The archive sound file ids played at random while active.
    pub sounds: Vec<u32>,
    /// Seconds between sounds, `(min, max)`.
    pub sound_interval: (f32, f32),
    /// Play each sound from a random nearby position.
    pub sound_3d: bool,
    /// Overcast this condition contributes (0..=1).
    pub ambient: f32,
    /// Particle tint, `0xAARRGGBB`.
    pub tint: u32,
    /// The colour the scene dims toward, `0xAARRGGBB`.
    pub overcast_tint: u32,
    /// The floor decal; `None` = from the particle (`kDecalAuto`).
    pub floor_decal: Option<FloorDecal>,
    /// Lateral float, gwinch/s; `None` = from the particle (`kDriftAuto`).
    pub drift: Option<f32>,
    /// The wind heading is relative to the camera.
    pub wind_camera_relative: bool,
    /// The volume is centred on the camera, not its target.
    pub center_on_camera: bool,
    /// Height of the falling column above the focus.
    pub column_height: f32,
    /// The cloud-cover band.
    pub cloud: CloudCover,
    /// Offered to manual picks and automatic rolls.
    pub enabled: bool,
    /// **OURS**: what it leaves on surfaces.
    pub deposit: Deposit,
    /// **OURS**: the cover level it builds toward (0..=1) at full intensity.
    pub deposit_level: f32,
    /// GWToolbox `d897bbceb` (reverted): lightning strikes at random
    /// intervals ([`super::thunder`]).
    pub thunder: bool,
    /// Seconds between strikes, `min..max` (GWToolbox's 15-60).
    pub thunder_interval: (f32, f32),
}

impl Default for Condition {
    /// GWToolbox's member defaults (63–87), Eden's deposit none.
    fn default() -> Self {
        Self {
            name: "Rain".to_owned(),
            precip: Precip::Rain,
            density: 30,
            drop_size: 8.0,
            fall_speed: 2000.0,
            spread_radius: DEFAULT_RADIUS,
            wind_tilt: 0.0,
            splash_chance: 1.0,
            sounds: Vec::new(),
            sound_interval: (8.0, 25.0),
            sound_3d: false,
            ambient: 0.0,
            tint: WHITE,
            overcast_tint: DEFAULT_OVERCAST_TINT,
            floor_decal: None,
            drift: None,
            wind_camera_relative: false,
            center_on_camera: false,
            column_height: DEFAULT_RADIUS,
            cloud: CloudCover::default(),
            enabled: true,
            deposit: Deposit::None,
            deposit_level: 0.0,
            thunder: false,
            thunder_interval: (15.0, 60.0),
        }
    }
}

impl Condition {
    /// `EffectiveDecal` (144–147): rain splashes, snow settles, unless set.
    #[must_use]
    pub fn effective_decal(&self) -> FloorDecal {
        self.floor_decal.unwrap_or(match self.precip {
            Precip::Snow => FloorDecal::Settle,
            Precip::Rain => FloorDecal::Splash,
        })
    }

    /// **OURS**: the kind of cloud in Day and Night's sky while it is on, from
    /// what it does, as conditions can be changed and added: towers with
    /// thunder, a high sheet over blown sand and light snow, a low one over
    /// all else.
    #[must_use]
    pub fn cloud_kind(&self) -> CloudKind {
        let dust = self.deposit == Deposit::Dust;
        let high = match self.precip {
            Precip::Rain => dust,
            Precip::Snow => !dust && self.density < 50,
        };
        if self.thunder {
            CloudKind::Cumulonimbus
        } else if high {
            CloudKind::Altostratus
        } else {
            CloudKind::Stratus
        }
    }

    /// `EffectiveDrift` (149–152): snow floats, rain does not, unless set.
    #[must_use]
    pub fn effective_drift(&self) -> f32 {
        self.drift.unwrap_or(match self.precip {
            Precip::Snow => SNOW_SWAY_AMP,
            Precip::Rain => 0.0,
        })
    }

    /// `ColumnHeight` (154–157).
    #[must_use]
    pub fn column(&self) -> f32 {
        self.column_height.clamp(1.0, COLUMN_HEIGHT_MAX)
    }

    /// `DropCount` (160–169): one particle per `PARTICLE_AREA_FULL × 100 /
    /// density` gwinch² of the volume's disk, scaled by the column's share of
    /// the radius, capped.
    #[must_use]
    pub fn drop_count(&self) -> u32 {
        if self.density == 0 {
            return 0;
        }
        let disk = std::f32::consts::PI * self.spread_radius * self.spread_radius;
        let per_particle = PARTICLE_AREA_FULL * 100.0 / f32::from(self.density.min(100));
        let height_fraction = self.column() / self.spread_radius;
        count(disk / per_particle * height_fraction)
    }

    /// `CloudCount` (173–179): the band's puffs over its own disk.
    #[must_use]
    pub fn cloud_count(&self) -> u32 {
        if !self.cloud.is_on() || self.cloud.density == 0 {
            return 0;
        }
        let disk = std::f32::consts::PI * self.cloud.radius * self.cloud.radius;
        let per_particle = PARTICLE_AREA_FULL * 100.0 / f32::from(self.cloud.density.min(100));
        count(disk / per_particle)
    }

    /// `OnSettingsLoaded`'s per-condition clamps (1329–1339) and the same
    /// clamps on Eden's deposit level.
    pub fn sanitize(&mut self) {
        self.wind_tilt = self.wind_tilt.clamp(0.0, 90.0);
        self.density = self.density.min(100);
        self.spread_radius = self.spread_radius.clamp(MIN_RADIUS, MAX_RADIUS);
        // OURS: a drop that does not fall never lands (nor is recycled), and
        // an overflowing cloud radius makes every puff NaN.
        self.fall_speed = self.fall_speed.max(MIN_FALL_SPEED);
        #[expect(
            clippy::manual_clamp,
            reason = "max then min maps a NaN radius to 1.0; clamp would keep the NaN"
        )]
        let radius = self.cloud.radius.max(1.0).min(MAX_RADIUS);
        self.cloud.radius = radius;
        self.splash_chance = self.splash_chance.clamp(0.0, 1.0);
        let min = self.sound_interval.0.max(0.0);
        self.sound_interval = (min, interval_max(self.sound_interval.1, min));
        self.ambient = self.ambient.clamp(0.0, 1.0);
        if let Some(drift) = self.drift {
            self.drift = Some(drift.max(0.0));
        }
        self.cloud.density = self.cloud.density.min(100);
        self.deposit_level = self.deposit_level.clamp(0.0, 1.0);
        let min = self.thunder_interval.0.max(0.0);
        self.thunder_interval = (min, interval_max(self.thunder_interval.1, min));
    }
}

/// Eden's lowest fall speed, units a second (the presets' slowest is 100).
pub const MIN_FALL_SPEED: f32 = 1.0;
/// Eden's shortest longest-interval of a sound or a strike, seconds: a
/// smaller one would play one every tick (`0` stays off).
pub const MIN_INTERVAL: f32 = 1.0;

/// An interval's maximum: at least its minimum, and, when on (`> 0`), at
/// least [`MIN_INTERVAL`].
fn interval_max(max: f32, min: f32) -> f32 {
    let max = max.max(min);
    if max > 0.0 {
        max.max(MIN_INTERVAL)
    } else {
        max
    }
}

/// A float count, truncated as the C++ `static_cast<int>` and capped at
/// [`MAX_PARTICLES`].
fn count(n: f32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "clamped to 0..=MAX_PARTICLES first; truncation is GWToolbox's static_cast<int>"
    )]
    let n = n.clamp(0.0, MAX_PARTICLES as f32) as u32;
    n
}

/// GWToolbox's Heavy Rain sounds (186–187), the archive file ids.
const RAIN_SOUNDS: [u32; 2] = [0x20ed0, 0x20ed1];

/// `DefaultConditions` (181–211), in GWToolbox's order, with Eden's
/// deposits (OURS: rain and fog wet, snow and blizzard cover, ash and sand
/// dust; the levels are Eden's).
#[must_use]
#[allow(clippy::too_many_lines, reason = "seven presets, one block each")]
pub fn default_conditions() -> Vec<Condition> {
    let base = Condition::default();
    vec![
        Condition {
            name: "Heavy Rain".to_owned(),
            precip: Precip::Rain,
            density: 70,
            drop_size: 10.0,
            fall_speed: 500.0,
            spread_radius: 2500.0,
            wind_tilt: 0.0,
            splash_chance: 0.30,
            sounds: RAIN_SOUNDS.to_vec(),
            sound_interval: (6.0, 60.0),
            ambient: 1.0,
            cloud: CloudCover {
                base: 1000.0,
                top: 1500.0,
                tint: 0xB030_3840,
                density: 25,
                size: 700.0,
                speed: 60.0,
                radius: DEFAULT_RADIUS,
            },
            deposit: Deposit::Water,
            deposit_level: 1.0,
            // Thunder on Heavy Rain only by default (tunable; GWToolbox shipped
            // it off everywhere).
            thunder: true,
            ..base.clone()
        },
        Condition {
            name: "Light Rain".to_owned(),
            precip: Precip::Rain,
            density: 5,
            drop_size: 10.0,
            fall_speed: 500.0,
            spread_radius: 1500.0,
            wind_tilt: 10.0,
            splash_chance: 1.0,
            sounds: RAIN_SOUNDS.to_vec(),
            sound_interval: (6.0, 60.0),
            ambient: 0.40,
            column_height: 1500.0,
            cloud: CloudCover {
                base: 1000.0,
                top: 1500.0,
                tint: 0x7040_4850,
                density: 15,
                size: 700.0,
                speed: 20.0,
                radius: DEFAULT_RADIUS,
            },
            deposit: Deposit::Water,
            deposit_level: 0.4,
            ..base.clone()
        },
        Condition {
            name: "Snow".to_owned(),
            precip: Precip::Snow,
            density: 20,
            drop_size: 8.0,
            fall_speed: 100.0,
            spread_radius: 1500.0,
            wind_tilt: 10.0,
            splash_chance: 0.15,
            sound_interval: (10.0, 30.0),
            ambient: 0.40,
            tint: WHITE,
            overcast_tint: 0xFF98_E4FF,
            column_height: 1500.0,
            cloud: CloudCover {
                base: 1000.0,
                top: 1500.0,
                tint: 0xFDC6_C6C6,
                density: 20,
                size: 500.0,
                speed: 20.0,
                radius: DEFAULT_RADIUS,
            },
            deposit: Deposit::Snow,
            deposit_level: 0.6,
            ..base.clone()
        },
        Condition {
            name: "Ashfall".to_owned(),
            precip: Precip::Snow,
            density: 10,
            drop_size: 9.0,
            fall_speed: 350.0,
            spread_radius: 2500.0,
            wind_tilt: 8.0,
            splash_chance: 0.0,
            sound_interval: (12.0, 35.0),
            ambient: 0.45,
            tint: 0xFF42_464A,
            overcast_tint: DEFAULT_OVERCAST_TINT,
            floor_decal: Some(FloorDecal::None),
            deposit: Deposit::Dust,
            deposit_level: 0.5,
            ..base.clone()
        },
        Condition {
            name: "Fog".to_owned(),
            precip: Precip::Rain,
            density: 2,
            drop_size: 10.0,
            fall_speed: 300.0,
            spread_radius: 1500.0,
            wind_tilt: 0.0,
            splash_chance: 1.0,
            sound_interval: (10.0, 30.0),
            ambient: 0.0,
            tint: WHITE,
            overcast_tint: WHITE,
            column_height: 1500.0,
            cloud: CloudCover {
                base: -500.0,
                top: 100.0,
                tint: 0x11C8_C8D0,
                density: 10,
                size: 800.0,
                speed: 10.0,
                radius: 1500.0,
            },
            // 208: "quite invasive to gameplay (obscures vision), so off by default".
            enabled: false,
            deposit: Deposit::Water,
            deposit_level: 0.1,
            ..base.clone()
        },
        Condition {
            name: "Sandstorm".to_owned(),
            precip: Precip::Rain,
            density: 10,
            drop_size: 4.0,
            fall_speed: 500.0,
            spread_radius: 1000.0,
            wind_tilt: 85.0,
            splash_chance: 0.0,
            sound_interval: (10.0, 30.0),
            ambient: 0.0,
            tint: 0xFFC8_B080,
            overcast_tint: DEFAULT_OVERCAST_TINT,
            floor_decal: Some(FloorDecal::None),
            column_height: 60.0,
            cloud: CloudCover {
                base: -400.0,
                top: 60.0,
                tint: 0x38C8_B080,
                density: 10,
                size: 500.0,
                speed: 700.0,
                radius: 600.0,
            },
            // 209: off by default, as Fog.
            enabled: false,
            deposit: Deposit::Dust,
            deposit_level: 1.0,
            ..base.clone()
        },
        Condition {
            name: "Blizzard".to_owned(),
            precip: Precip::Snow,
            density: 85,
            drop_size: 6.0,
            fall_speed: 700.0,
            spread_radius: 1500.0,
            wind_tilt: 39.0,
            splash_chance: 0.0,
            sound_interval: (10.0, 30.0),
            ambient: 0.55,
            tint: WHITE,
            overcast_tint: DEFAULT_OVERCAST_TINT,
            drift: Some(23.0),
            column_height: 1000.0,
            cloud: CloudCover {
                base: 0.0,
                top: 1000.0,
                tint: 0x2ED0_D8E0,
                density: 3,
                size: 800.0,
                speed: 0.0,
                radius: 1500.0,
            },
            deposit: Deposit::Snow,
            deposit_level: 1.0,
            ..base
        },
    ]
}
