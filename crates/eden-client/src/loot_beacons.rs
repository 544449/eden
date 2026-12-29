//!GWToolbox's Loot Beacons module. A drop picked by a name rule (text, or a
//!slash-wrapped regular expression, with the rarities it applies to), by its
//!trader price (two gold tiers, each in its own colour) or by its rarity,
//!stands in a vertical beam of light in its rarity's name colour (a rule's or a
//!tier's own colour), with two textured rings pulsing on the ground under it; a
//!drop reserved for another party member is shown only with "Show beacons on
//!items reserved for other party members", dimmed. The rules and the geometry
//!are here and pure; the host gathers the drops, drapes and draws (`eden-cli
//!maps_hud/loot_beacons.rs`).
//!
//! | Here | GWToolbox `LootBeaconsModule.cpp` (d67747b9b) |
//! |---|---|
//! | [`classify`] | `Classify` (the name rules first, then by gold value, then by rarity) |
//! | [`ValueTier`], [`VALUE_LOW`], [`VALUE_HIGH`] | `ValueBeacon`, `value_low`, `value_high` |
//! | [`rarity_argb`] | `RarityBeaconColor` (GWCA `Chat::TextColor::ColorItem*`, alpha [`RARITY_ALPHA`]) |
//! | [`name_rules`] | `CompileNameBeacons` (`TextUtils::SearchPattern` = [`SearchPattern`]) |
//! | [`beam`] | `EmitBeamQuad` |
//! | [`camera_right`] | `GetCameraRight` |
//! | [`ring_radii`] | `DrawInWorld`'s pulse (`kPulseInterval`, `kRingSpacing`, `kRingDiameter`) |
//! | [`Drape`] | `Beacon::field`, `BuildDrape`, `SampleDrape`, `EmitDrapedRing`, `EmitCachedRing` |
//! | [`LootBeaconPrefs`] | its settings (`RegisterSettings`, `DrawSettingsInternal`) |
//!
//! The gold-value rule prices a drop with the price checker's quotes
//! (`crate::qol::trader_quotes::TraderQuotes::loot_value`); GWToolbox's
//! pre-searing price sheet is not built (as for the price checker).
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Modules/LootBeaconsModule.cpp` (d67747b9b). The colours are
//! the client's `@Item*` colours (`eden_text::markup::NAMED_COLOURS`, pinned
//! by `client_ids`); GWCA names are labels only.

use crate::drop_filter::Rarity;
use crate::web_feeds::SearchPattern;

/// `beam_height` (225).
pub const BEAM_HEIGHT_DEFAULT: u32 = 225;
/// Its `DragFloat` range, 10..2000.
pub const BEAM_HEIGHT_RANGE: (u32, u32) = (10, 2000);
/// `kMaxBuildsPerFrame`: drapes resolved per frame.
pub const MAX_BUILDS_PER_FRAME: usize = 4;
/// `kDrapeGrid`: the heightfield's cells across a beacon's footprint.
pub const DRAPE_GRID: usize = 16;
/// `kRingDivs`: a ring quad's subdivisions.
pub const RING_DIVS: usize = 16;
/// `kRingTextureFileId`: the pulsing ring sprite in the archive.
pub const RING_TEXTURE_FILE_ID: u32 = 0x2381;
/// `kRingSpacing`: how far the rings start from the true radius.
pub const RING_SPACING: f32 = 4.0;
/// `kRingDiameter`: the true diameter the rings pulse about.
pub const RING_DIAMETER: f32 = 90.0;
/// `kTrueRingRadius`.
pub const TRUE_RING_RADIUS: f32 = RING_DIAMETER * 0.5;
/// `kFieldRadius`: the footprint's half extent, the largest ring's radius.
pub const FIELD_RADIUS: f32 = TRUE_RING_RADIUS + RING_SPACING;
/// `kBeamWidth`.
pub const BEAM_WIDTH: f32 = 35.0;
/// `kBeamSolidFraction`: the beam's bottom share drawn solid before fading.
pub const BEAM_SOLID_FRACTION: f32 = 0.25;
/// `kPulseInterval`: seconds from the rings apart to the rings met.
pub const PULSE_INTERVAL_S: f32 = 0.85;
/// `kRarityBeaconAlpha`.
pub const RARITY_ALPHA: u8 = 170;
/// The beam's and the rings' opacity on a drop reserved for another
/// (`beacon.dimmed`: `kBeamOpacity * 0.4f`, `WithAlpha(color, 0.4f)`).
pub const DIMMED: f32 = 0.4;
/// `GW::Constants::Range::Compass`: beacons farther from the camera's
/// look-at target are not drawn.
pub const COMPASS_RANGE: f32 = 5000.0;

/// One "Beacon by gold value" tier (`ValueBeacon`): a drop whose trader
/// price is at least `threshold` gold takes `argb`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValueTier {
    /// Its box (`enabled`).
    pub enabled: bool,
    /// Gold (`threshold`); 0 is off.
    pub threshold: u32,
    /// `0xAARRGGBB` (`color`).
    pub argb: u32,
}

/// `value_low`: on, 1000 gold, orange at alpha 50.
pub const VALUE_LOW: ValueTier = ValueTier {
    enabled: true,
    threshold: 1000,
    argb: 0x32FF_8C00,
};
/// `value_high`: on, 15000 gold, orange at alpha 170.
pub const VALUE_HIGH: ValueTier = ValueTier {
    enabled: true,
    threshold: 15_000,
    argb: 0xAAFF_8C00,
};
/// The threshold's `DragInt` range, 0..1000000 gold.
pub const VALUE_THRESHOLD_RANGE: (u32, u32) = (0, 1_000_000);

/// One ground item, as the session sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LootDrop {
    /// The item agent.
    pub agent: u32,
    /// Its position.
    pub pos: [f32; 2],
    /// Its plane (`pos.zplane`).
    pub plane: u32,
    /// Its height (`AgentItem::z`; the game's up is −z).
    pub z: f32,
    /// `GW::Items::GetRarity` (`crate::drop_filter::Rarity::of`).
    pub rarity: Rarity,
    /// Unreserved or reserved for the player (`!owner || owner ==
    /// GetControlledCharacterId`).
    pub mine: bool,
    /// What its trader price is looked up by (its high detail), if any.
    pub quote: Option<crate::qol::trader_quotes::QuoteKey>,
}

/// The module's settings (`EdenPref::LootBeacons*`,
/// `OptionsPrefs::loot_beacons`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LootBeaconPrefs {
    /// The module on (GWToolbox's optional module, off by default).
    pub enabled: bool,
    /// "Beacon by rarity", by [`rarity_index`]: White, Blue, Purple, Gold,
    /// Green (`rarity_*.enabled`: off, off, on, on, on).
    pub rarities: [bool; 5],
    /// `show_reserved_for_others` (off).
    pub show_reserved: bool,
    /// `beam_height`, game units.
    pub beam_height: u32,
    /// "Beacon by gold value": `value_low`, `value_high`.
    pub values: [ValueTier; 2],
}

impl LootBeaconPrefs {
    /// Whether the gold-value rule wants trader prices: the module on and a
    /// tier on with a threshold.
    #[must_use]
    pub fn prices_wanted(&self) -> bool {
        self.enabled && self.values.iter().any(|t| t.enabled && t.threshold > 0)
    }

    /// The gold-value tier `price` reaches: the higher threshold of the
    /// enabled tiers it meets (the first on a tie).
    #[must_use]
    pub fn value_tier(&self, price: u32) -> Option<&ValueTier> {
        self.values
            .iter()
            .filter(|t| t.enabled && t.threshold > 0 && price >= t.threshold)
            .fold(None, |best: Option<&ValueTier>, t| match best {
                Some(b) if b.threshold >= t.threshold => Some(b),
                _ => Some(t),
            })
    }
}

/// `GW::Constants::Rarity`'s value (`White` 0 … `Green` 4): the bit of a
/// name rule's `rarities` and the index of [`LootBeaconPrefs::rarities`].
#[must_use]
pub const fn rarity_index(rarity: Rarity) -> usize {
    match rarity {
        Rarity::White => 0,
        Rarity::Blue => 1,
        Rarity::Purple => 2,
        Rarity::Gold => 3,
        Rarity::Green => 4,
    }
}

/// `RarityBeaconColor`: the hue the client paints the item's name in
/// (`ColorItemCommon` … `ColorItemUnique`), at [`RARITY_ALPHA`].
#[must_use]
pub const fn rarity_argb(rarity: Rarity) -> u32 {
    let rgb = match rarity {
        Rarity::White => 0x00FF_FFFF,
        Rarity::Blue => 0x00A0_F5F8,
        Rarity::Purple => 0x00B3_8AEC,
        Rarity::Gold => 0x00FF_D24F,
        Rarity::Green => 0x0000_FF00,
    };
    ((RARITY_ALPHA as u32) << 24) | rgb
}

/// One compiled name rule (`CompiledNameBeacon`).
#[derive(Clone, Debug)]
pub struct NameRule {
    /// The text or expression.
    pub pattern: SearchPattern,
    /// Its colour, `0xAARRGGBB`; alpha 0 is the rarity's.
    pub argb: u32,
    /// The rarities it applies to, bit [`rarity_index`].
    pub rarities: u8,
}

/// `CompileNameBeacons` over the list's rows (`ListId::LootBeacons`: on,
/// text, colour, then the rarities' bits): the enabled rows with text, in
/// order, and the indices of the rows whose expression did not compile.
#[must_use]
pub fn name_rules(rows: &[Vec<String>]) -> (Vec<NameRule>, Vec<usize>) {
    let mut rules = Vec::new();
    let mut invalid = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let [on, text, colour, rarities, ..] = row.as_slice() else {
            continue;
        };
        if on != "1" || text.is_empty() {
            continue;
        }
        let pattern = SearchPattern::new(text);
        if !pattern.is_valid() {
            invalid.push(i);
            continue;
        }
        let rarities = crate::qol::lists::parse_int(rarities)
            .and_then(|v| u8::try_from(v & 0x1f).ok())
            .unwrap_or(0);
        rules.push(NameRule {
            pattern,
            argb: crate::qol::colour::parse_hex(colour).unwrap_or(0),
            rarities,
        });
    }
    (rules, invalid)
}

/// What a drop shows (`Beacon::color` / `dimmed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beacon {
    /// `0xAARRGGBB`.
    pub argb: u32,
    /// Reserved for another party member.
    pub dimmed: bool,
}

/// `Classify`: `drop`'s beacon, or `None`. Not the player's (reserved for
/// another): only with `show_reserved`. The name rules first, once the name
/// is decoded (`name`): the first rule whose rarities hold the drop's and
/// whose pattern matches, in its colour (the rarity's when transparent);
/// then by its trader `price` ([`LootBeaconPrefs::value_tier`]), in the
/// tier's colour; then by rarity, when that rarity is on.
#[must_use]
pub fn classify(
    prefs: &LootBeaconPrefs,
    rules: &[NameRule],
    drop: &LootDrop,
    (name, price): (Option<&str>, Option<u32>),
) -> Option<Beacon> {
    let dimmed = !drop.mine;
    if dimmed && !prefs.show_reserved {
        return None;
    }
    let bit = 1u8 << rarity_index(drop.rarity);
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        let hit = rules
            .iter()
            .find(|r| r.rarities & bit != 0 && r.pattern.matches(name));
        if let Some(rule) = hit {
            let argb = if rule.argb >> 24 != 0 {
                rule.argb
            } else {
                rarity_argb(drop.rarity)
            };
            return Some(Beacon { argb, dimmed });
        }
    }
    if let Some(tier) = price.and_then(|p| prefs.value_tier(p)) {
        return Some(Beacon {
            argb: tier.argb,
            dimmed,
        });
    }
    (prefs.rarities.get(rarity_index(drop.rarity)) == Some(&true)).then(|| Beacon {
        argb: rarity_argb(drop.rarity),
        dimmed,
    })
}

/// `WithAlpha`: `argb`'s alpha times `factor`, as RGBA bytes.
#[must_use]
pub fn with_alpha(argb: u32, factor: f32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a byte"
    )]
    let a = (f32::from(a) * factor).clamp(0.0, 255.0) as u8;
    [r, g, b, a]
}

/// `GetCameraRight`: the horizontal axis across the view, for an upright
/// billboard (the game's up is −z: `(fwd.y, −fwd.x)`); `(1, 0)` without a heading.
#[must_use]
pub fn camera_right(eye: [f32; 3], target: [f32; 3]) -> [f32; 2] {
    let (fx, fy) = (target[0] - eye[0], target[1] - eye[1]);
    let len = fx.hypot(fy);
    if len < 0.0001 {
        return [1.0, 0.0];
    }
    [fy / len, -fx / len]
}

/// `EmitBeamQuad`: the beam at `pos` from `ground_z` up `height`, facing
/// across `right`, as a triangle list: three columns (edge, centre, edge),
/// only the centre coloured, solid for the bottom [`BEAM_SOLID_FRACTION`],
/// fading to nothing at the top. `alpha` scales `argb`'s alpha.
#[must_use]
pub fn beam(
    pos: [f32; 2],
    ground_z: f32,
    right: [f32; 2],
    (argb, alpha): (u32, f32),
    height: f32,
) -> Vec<([f32; 3], [u8; 4])> {
    let half = BEAM_WIDTH * 0.5;
    let z_solid = height.mul_add(-BEAM_SOLID_FRACTION, ground_z);
    let z_top = ground_z - height;
    let (full, zero) = (with_alpha(argb, alpha), with_alpha(argb, 0.0));
    let at = |t: f32, z: f32, c: [u8; 4]| {
        (
            [
                (right[0] * half).mul_add(t, pos[0]),
                (right[1] * half).mul_add(t, pos[1]),
                z,
            ],
            c,
        )
    };
    let base = [
        at(-1.0, ground_z, zero),
        at(0.0, ground_z, full),
        at(1.0, ground_z, zero),
    ];
    let solid = [
        at(-1.0, z_solid, zero),
        at(0.0, z_solid, full),
        at(1.0, z_solid, zero),
    ];
    let top = [
        at(-1.0, z_top, zero),
        at(0.0, z_top, zero),
        at(1.0, z_top, zero),
    ];
    let mut out = Vec::with_capacity(24);
    for (a, b) in [(&base, &solid), (&solid, &top)] {
        for (wa, wb) in a.windows(2).zip(b.windows(2)) {
            if let (&[a0, a1], &[b0, b1]) = (wa, wb) {
                out.extend([a0, a1, b1, a0, b1, b0]);
            }
        }
    }
    out
}

/// The pulse at `now_ms`: the outer and the inner ring's radii, each
/// swinging between the true radius ∓ [`RING_SPACING`] over
/// `4 * kPulseInterval`, in opposite phase.
#[must_use]
pub fn ring_radii(now_ms: u64) -> (f32, f32) {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "3400"
    )]
    let period = (4.0 * PULSE_INTERVAL_S * 1000.0) as u64;
    #[allow(clippy::cast_precision_loss, reason = "under the period")]
    let cycle = now_ms.rem_euclid(period) as f32 * (std::f32::consts::TAU / period as f32);
    let osc = 0.5f32.mul_add(-cycle.cos(), 0.5);
    let r_min = (TRUE_RING_RADIUS - RING_SPACING).max(1.0);
    let r_max = TRUE_RING_RADIUS + RING_SPACING;
    let lerp = |a: f32, b: f32| (b - a).mul_add(osc, a);
    (lerp(r_max, r_min), lerp(r_min, r_max))
}

/// A ring vertex: world position and texture coordinate.
pub type RingVertex = ([f32; 3], [f32; 2]);

/// A beacon's heightfield (`Beacon::field`): the surface over its footprint
/// (± [`FIELD_RADIUS`]), sampled once (items do not move), and its ring at
/// the true radius, draped on it (`ring_outer` / `ring_inner` share it).
#[derive(Clone, Debug, PartialEq)]
pub struct Drape {
    /// The beacon's position.
    pub pos: [f32; 2],
    /// The item's own height.
    pub z: f32,
    field: Vec<[f32; DRAPE_GRID + 1]>,
    ring: Vec<RingVertex>,
}

impl Drape {
    /// `BuildDrape` and `BuildRingCache`: `surface` at each grid point (the
    /// item's own `z` where it has none).
    pub fn build(pos: [f32; 2], z: f32, mut surface: impl FnMut([f32; 2]) -> Option<f32>) -> Self {
        let mut field = vec![[0.0; DRAPE_GRID + 1]; DRAPE_GRID + 1];
        for (i, col) in field.iter_mut().enumerate() {
            let wx = grid_at(pos[0], i, DRAPE_GRID, FIELD_RADIUS);
            for (j, cell) in col.iter_mut().enumerate() {
                let wy = grid_at(pos[1], j, DRAPE_GRID, FIELD_RADIUS);
                *cell = surface([wx, wy]).filter(|h| *h != 0.0).unwrap_or(z);
            }
        }
        let mut drape = Self {
            pos,
            z,
            field,
            ring: Vec::new(),
        };
        drape.ring = drape.draped_ring(TRUE_RING_RADIUS);
        drape
    }

    /// `SampleDrape`: the field bilinearly at `(wx, wy)`, clamped to its
    /// edge outside.
    #[must_use]
    pub fn sample(&self, wx: f32, wy: f32) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "16")]
        let grid = DRAPE_GRID as f32;
        let cell =
            |w: f32, p: f32| (((w - p) / FIELD_RADIUS).mul_add(0.5, 0.5) * grid).clamp(0.0, grid);
        let (fx, fy) = (cell(wx, self.pos[0]), cell(wy, self.pos[1]));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=16"
        )]
        let (x0, y0) = (
            (fx as usize).min(DRAPE_GRID - 1),
            (fy as usize).min(DRAPE_GRID - 1),
        );
        #[allow(clippy::cast_precision_loss, reason = "0..16")]
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let (x1, y1) = (x0.saturating_add(1), y0.saturating_add(1));
        let at = |x: usize, y: usize| {
            self.field
                .get(x)
                .and_then(|col| col.get(y))
                .copied()
                .unwrap_or(self.z)
        };
        let lerp = |a: f32, b: f32, t: f32| (b - a).mul_add(t, a);
        let z0 = lerp(at(x0, y0), at(x1, y0), tx);
        let z1 = lerp(at(x0, y1), at(x1, y1), tx);
        lerp(z0, z1, ty)
    }

    /// `EmitDrapedRing`: the ring sprite's quad of `radius`, a
    /// [`RING_DIVS`]² grid each point on the field, as a triangle list.
    fn draped_ring(&self, radius: f32) -> Vec<RingVertex> {
        let radius = radius.max(1.0);
        let mut grid = vec![[([0.0; 3], [0.0; 2]); RING_DIVS + 1]; RING_DIVS + 1];
        for (ix, col) in grid.iter_mut().enumerate() {
            let wx = grid_at(self.pos[0], ix, RING_DIVS, radius);
            #[allow(clippy::cast_precision_loss, reason = "0..=16")]
            let u = ix as f32 / RING_DIVS as f32;
            for (iy, cell) in col.iter_mut().enumerate() {
                let wy = grid_at(self.pos[1], iy, RING_DIVS, radius);
                #[allow(clippy::cast_precision_loss, reason = "0..=16")]
                let v = iy as f32 / RING_DIVS as f32;
                *cell = ([wx, wy, self.sample(wx, wy)], [u, 1.0 - v]);
            }
        }
        let mut out = Vec::with_capacity(RING_DIVS * RING_DIVS * 6);
        for (col0, col1) in grid.iter().zip(grid.iter().skip(1)) {
            for (w0, w1) in col0.windows(2).zip(col1.windows(2)) {
                if let (&[a, d], &[b, c]) = (w0, w1) {
                    out.extend([a, b, c, a, c, d]);
                }
            }
        }
        out
    }

    /// `EmitCachedRing`: the cached ring scaled about the beacon (its
    /// height too) to `radius`.
    pub fn ring(&self, radius: f32) -> impl Iterator<Item = RingVertex> + '_ {
        let k = radius / TRUE_RING_RADIUS;
        let [px, py] = self.pos;
        self.ring.iter().map(move |&([x, y, z], uv)| {
            (
                [
                    (x - px).mul_add(k, px),
                    (y - py).mul_add(k, py),
                    (z - self.z).mul_add(k, self.z),
                ],
                uv,
            )
        })
    }
}

/// Point `i` of a grid of `divs` cells across `centre ± half`.
fn grid_at(centre: f32, i: usize, divs: usize, half: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "0..=16")]
    let t = i as f32 / divs as f32;
    t.mul_add(2.0, -1.0).mul_add(half, centre)
}

#[cfg(test)]
mod tests;
