//! The overhead cloud sheets a frame draws (the client's cloud update): which clouds, at
//! what weight, and each one's alpha.
//!
//! The drawn set is the map's cloud list with weights: each environment
//! volume of the camera's position adds its weight under its own key when it
//! carries its own cloud, else under the defaults' key (the same select-add
//! rule as the sky's, [`super::SkyBlend::skies`]). The key is the VOLUME, not
//! the cloud record: two volumes naming one record stay two entries. A total
//! `T` below 1 adds the defaults at `1 - T`; from 1 up every weight is scaled
//! by `1 / T`, so the list sums to 1. With two or more entries the list is
//! sorted heaviest first; with more than two only the two heaviest are kept,
//! their weights scaled to sum 1. The sheet scrolls at `sum(weight * speed)`
//! over the kept clouds.
//!
//! Terrain cuts ([`cut_altitudes`]): at most [`MAX_CUTS`], keyed by altitude
//! alone. The defaults' environment and then each volume, in record order,
//! registers its own cloud's altitude when that cloud has a texture and a
//! non-zero cut band; an altitude already held is skipped, a sixth distinct
//! one is dropped. Every drawn cloud at a registered altitude uses that cut.
//!
//! Each kept cloud draws in order with the alpha byte
//! `trunc(fade^2 * opacity * weight * 255)`, `fade = min(|eye alt - alt| /
//! 500, 1)`; a zero alpha stops the loop: the clouds after it are not drawn
//! that frame either.

use eden_assets::map::sky::EnvironmentChunk;

use super::ZoneShape;

/// The camera-altitude fade distance.
pub const SHEET_FADE_DISTANCE: f32 = 500.0;

/// The most terrain cuts a map keeps.
pub const MAX_CUTS: usize = 5;

/// What a drawn-set entry is keyed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudKey {
    /// The defaults' cloud: the defaults' own share and every volume without
    /// its own cloud.
    Defaults,
    /// A volume carrying its own cloud, by its index in the volume list.
    Volume(u16),
}

/// One drawn cloud: its key, its record, and its weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudPick {
    /// The entry's key.
    pub key: CloudKey,
    /// The cloud record's index in the map's cloud list.
    pub record: u16,
    /// Its weight in the drawn set.
    pub weight: f32,
}

/// The map's clouds as the environment volumes select them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CloudZones {
    /// The defaults' cloud record, `None` on a map with none.
    defaults: Option<u16>,
    /// Each volume's shape and its own cloud (`None`: it adds the defaults').
    volumes: Vec<(ZoneShape, Option<u16>)>,
    /// Each record's scroll speed, by index.
    speeds: Vec<f32>,
    /// The cloud records offered for a terrain cut, in order: the defaults'
    /// when it carries its own cloud, then each volume's own.
    cut_sources: Vec<u16>,
}

impl CloudZones {
    /// The clouds of `env`: the defaults' and each volume's own.
    #[must_use]
    pub fn new(env: &EnvironmentChunk) -> Self {
        let defaults = env.defaults.selectors.cloud;
        if env.clouds.get(usize::from(defaults)).is_none() {
            return Self::default();
        }
        let volumes = env
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| {
                let own = env.zone_cloud(zone).map(|_| zone.selectors.cloud);
                (ZoneShape::of(env, index), own)
            })
            .collect::<Vec<_>>();
        let cut_sources = (defaults != 0)
            .then_some(defaults)
            .into_iter()
            .chain(volumes.iter().filter_map(|(_, own)| *own))
            .collect();
        Self {
            defaults: Some(defaults),
            volumes,
            speeds: env.clouds.iter().map(|c| c.scroll_rate).collect(),
            cut_sources,
        }
    }

    /// Zones offering `cut_sources` for a terrain cut and selecting nothing.
    #[cfg(test)]
    pub(super) fn with_cut_sources(cut_sources: Vec<u16>) -> Self {
        Self {
            cut_sources,
            ..Self::default()
        }
    }

    /// The cloud records offered for a terrain cut, in registration order.
    #[must_use]
    pub fn cut_sources(&self) -> &[u16] {
        &self.cut_sources
    }

    /// The drawn set at world `at` (x, y), heaviest first; empty slots are
    /// `None`. Nothing on a map with no cloud.
    #[must_use]
    pub fn at(&self, at: [f32; 2]) -> [Option<CloudPick>; 2] {
        let Some(defaults) = self.defaults else {
            return [None; 2];
        };
        let mut picks: Vec<CloudPick> = Vec::new();
        let mut add = |key: CloudKey, record: u16, weight: f32| {
            if let Some(pick) = picks.iter_mut().find(|p| p.key == key) {
                pick.weight += weight;
            } else {
                picks.push(CloudPick {
                    key,
                    record,
                    weight,
                });
            }
        };
        let mut total = 0.0_f32;
        for (index, (shape, own)) in self.volumes.iter().enumerate() {
            let Some(w) = shape.weight(at) else {
                continue;
            };
            match (own, u16::try_from(index)) {
                (Some(record), Ok(index)) => add(CloudKey::Volume(index), *record, w),
                _ => add(CloudKey::Defaults, defaults, w),
            }
            total += w;
        }
        if total < 1.0 {
            add(CloudKey::Defaults, defaults, 1.0 - total);
        } else {
            let scale = 1.0 / total;
            for pick in &mut picks {
                pick.weight *= scale;
            }
        }
        rank(picks)
    }

    /// The sheet's scroll rate for `picks`: `sum(weight * speed)`.
    #[must_use]
    pub fn scroll_rate(&self, picks: &[Option<CloudPick>; 2]) -> f32 {
        picks
            .iter()
            .flatten()
            .map(|p| {
                p.weight
                    * self
                        .speeds
                        .get(usize::from(p.record))
                        .copied()
                        .unwrap_or(0.0)
            })
            .sum()
    }
}

/// The registered terrain cuts, `(altitude, record)` in slot order: each of
/// `sources` (a cloud record, [`CloudZones::cut_sources`]) whose `cloud`
/// lookup gives `(altitude, band)` (it has a texture) with a non-zero band
/// registers its altitude, unless a slot already holds it; at most
/// [`MAX_CUTS`]. The cut is built from the registering cloud.
#[must_use]
#[allow(
    clippy::float_cmp,
    reason = "altitudes match exactly, as the client compares them"
)]
pub fn cut_altitudes(
    sources: &[u16],
    cloud: &dyn Fn(u16) -> Option<(f32, f32)>,
) -> Vec<(f32, u16)> {
    let mut slots: Vec<(f32, u16)> = Vec::new();
    for &record in sources {
        let Some((altitude, band)) = cloud(record) else {
            continue;
        };
        if band == 0.0 || slots.iter().any(|&(held, _)| held == altitude) {
            continue;
        }
        if slots.len() == MAX_CUTS {
            // The client only logs a sixth distinct altitude.
            continue;
        }
        slots.push((altitude, record));
    }
    slots
}

/// Heaviest first (equal weights keep their order); past two, the two
/// heaviest scaled to sum 1.
#[must_use]
pub fn rank(mut picks: Vec<CloudPick>) -> [Option<CloudPick>; 2] {
    picks.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    if picks.len() > 2 {
        picks.truncate(2);
        let sum: f32 = picks.iter().map(|p| p.weight).sum();
        if sum > 0.0 {
            for p in &mut picks {
                p.weight /= sum;
            }
        }
    }
    let mut out = [None; 2];
    for (slot, pick) in out.iter_mut().zip(picks) {
        *slot = Some(pick);
    }
    out
}

/// A cloud's camera-altitude fade for an eye at raw world `eye_z` (up is
/// `-Z`): `min(|-eye_z - altitude| / 500, 1)`.
#[must_use]
pub fn fade(eye_z: f32, altitude: f32) -> f32 {
    ((-eye_z - altitude).abs() / SHEET_FADE_DISTANCE).min(1.0)
}

/// The alpha byte: `trunc(fade^2 * opacity * weight * 255)`, clamped to a
/// byte.
#[must_use]
pub fn alpha_byte(fade: f32, opacity: f32, weight: f32) -> u8 {
    let a = (fade * fade * opacity * weight * 255.0).clamp(0.0, 255.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255; the cast truncates, as the client's"
    )]
    let byte = a as u8;
    byte
}

#[cfg(test)]
mod tests;
