//! The client's foliage scatter: the generator that stands in for the
//! instance list a map file does not contain.
//!
//! # Why a generator at all
//!
//! The map chunks split in a way that makes this
//! module necessary. **Props** (`baseId 4`) are an explicit authored instance
//! list. **Foliage** (`baseId 3`) is not: there is no instance list anywhere in
//! the map file. What ships is zone polygons, per-layer density parameters and
//! **one authored seed byte per zone**, and the client generates every plant at
//! load from them.
//!
//! So Eden cannot read where foliage goes. It must reproduce the generator,
//! and reproduce it exactly: two clients standing in the same field must see
//! the same field. Positions, model choice and yaw all come off one
//! [`ClientRandom`] stream, so a divergence anywhere -- in the generator, in the
//! seed mix, or in the *order* the draws are consumed -- relocates every
//! plant after that point.
//!
//! # The draw order is the specification
//!
//! [`place_props`] mirrors the client's prop placement step for step because
//! the sequence in which draws are taken *is* the algorithm. A correct RNG
//! consumed in the wrong order produces a wrong field, and one that still looks
//! like grass. In particular:
//!
//! - The density value costs **one draw for [`Distribution::Uniform`] and
//!   none for the other four** -- the noise distributions are pure functions
//!   of the cell, not of the stream.
//! - Rejection is **early**: a candidate refused by the density gate consumes
//!   no further draws, so rejections shift the stream for every later
//!   candidate in the same cell.
//! - The two sub-cell offsets are drawn `x` then `y`, and **not at all** for
//!   [`Distribution::Flat`].
//! - The model pick, the yaw and the scale are three separate draws taken in
//!   that order, and the scale draw happens **only** when the layer is not a
//!   ground layer *and* varies scale.
//!
//! # What this crate does and does not own
//!
//! It owns everything that touches the RNG, plus the two constant tables.
//! It does **not** own terrain, the zone polygon test or the coarser-mip
//! occupancy set -- those are the caller's, behind [`ScatterEnv`], because
//! they need a heightfield and a spatial index that this crate has no business
//! holding. Each [`ScatterEnv`] method names the client step it stands for so
//! the split cannot blur.

// This crate reproduces client arithmetic exactly, which is the whole point of it: the
// casts are the client's integer/float conversions, the wrapping is 32-bit
// wraparound, the float comparisons are the client's own exact tests (`scale_range ==
// 0.0` decides whether a *draw* happens, so an epsilon there would be a stream-position
// bug), and every index is masked or bounded by the surrounding arithmetic in ways these
// lints cannot see. Silenced once here with the reason, rather than at thirty call
// sites, matching the precedent set in eden-compat's `table_math.rs`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::integer_division,
    clippy::similar_names
)]

mod tables;

pub use tables::FoliageTables;

use eden_compat::client_random::ClientRandom;

/// How many candidate slots the client offers per cell, per mip.
///
/// A cell has five slots, shared by every layer visiting it: once a layer
/// places into a slot, later layers skip it.
pub const CANDIDATE_SLOTS: usize = 5;

/// `2π` as an `f32`, as the client uses it (`yaw = draw * 6.2831855`).
const TAU_F32: f32 = 6.283_185_5;

/// Which of the client's five density distributions a layer uses.
///
/// The client defines no sixth value, so [`Distribution::from_u32`] returns
/// `None` for one.
///
/// Only [`Distribution::Uniform`] consumes a draw. The other four are pure
/// functions of the cell coordinates, which is what makes foliage *patchy*
/// rather than uniformly thinned: a noise value above `1.0` refuses the whole
/// cell before the density gate is even reached.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Distribution {
    /// `0` -- one [`ClientRandom`] draw.
    Uniform,
    /// `1` -- `noise(0.5) + noise(0.125)`, two octaves. Can exceed `1.0`.
    TwoOctave,
    /// `2` -- `2.0 * noise(0.5)`. Can exceed `1.0`.
    DoubleNoise,
    /// `3` -- `2.5 * noise(0.5)`. Can exceed `1.0`.
    ScaledNoise,
    /// `4` -- constant `1.0`, and additionally suppresses the sub-cell
    /// offset draws: the candidate sits at the slot's exact stratified
    /// position plus `radius + span`.
    Flat,
}

impl Distribution {
    /// Decodes a zone layer's distribution. `None` for any value the client
    /// does not define.
    #[must_use]
    pub const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Uniform),
            1 => Some(Self::TwoOctave),
            2 => Some(Self::DoubleNoise),
            3 => Some(Self::ScaledNoise),
            4 => Some(Self::Flat),
            _ => None,
        }
    }
}

/// One scatter layer's parameters, as the client reads them from
/// its zone layer.
///
/// Borrowed rather than owned: a layer's per-model arrays live in the zone
/// definition and are read many times per map, so copying them per cell would
/// dominate the cost of the scatter.
#[derive(Clone, Copy, Debug)]
pub struct ScatterLayer<'a> {
    /// Size tier. `0` is the ground layer (dense grass), which alone keeps
    /// scale `1.0` and never takes the scale draw.
    pub mip: u32,
    /// Placement radius: the circle tested for zone containment and the
    /// footprint half-width the place-flags gate uses.
    pub radius: f32,
    /// Density, multiplied by the distribution value to form the acceptance
    /// probability.
    pub density: f32,
    /// Scale variation. `0.0` pins scale to `1.0` **and skips the scale draw**,
    /// which is a stream-position difference, not just a value.
    pub scale_range: f32,
    /// The density distribution.
    pub distribution: Distribution,
    /// Cumulative weights, one per model, ascending. Selected by the first
    /// entry the pick draw does not exceed.
    pub model_cdf: &'a [f32],
    /// Per-model place flags. Indexed by the same pick. Bit `0x40` pins the
    /// prop's `z` to the zone plane; bit `0x800` halves the scale draw's range.
    pub model_flags: &'a [u32],
}

/// Which zone an entry belongs to, as far as this crate is concerned.
///
/// **Opaque on purpose.** The zone circle test needs a zone, but this crate has
/// no business holding zone geometry -- see the module docs --
/// so what crosses the seam is an identity the caller assigns and can map back
/// to a polygon. An index into the caller's own zone list is the obvious one.
///
/// # Why this is a distinct type and not a bare `u32`
///
/// Because the bug it exists to prevent was **exactly** reaching for the wrong
/// `u32`. [`ScatterEntry::zone_seed`] looks like an identity and is not: it is
/// a single authored byte (`0` stands for `0x075BD924`), and most retail zones
/// have seed `0`, many of them in one map. A newtype makes that confusion a
/// compile error rather than a field access that reads correctly.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ZoneId(pub u32);

impl ZoneId {
    /// The identity the caller assigned.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Which layer an entry came from, as far as this crate is concerned.
///
/// The sibling of [`ZoneId`] and opaque for the same reason: this crate holds
/// only the numbers read out of a layer record.
///
/// # What it is for, and why [`ScatterLayer`] cannot serve
///
/// A placement names its model as [`ScatteredProp::model_index`], which indexes
/// **that layer's** [`ScatterLayer::model_cdf`] and nothing else. So a caller
/// holding a finished `Vec<ScatteredProp>` cannot say which plant any of them
/// is: the same `model_index` means a different model in every layer, and the
/// borrowed slices are gone by then. Carrying the caller's own layer identity
/// through the scatter is what makes a placement resolvable into geometry —
/// see `eden_client::map_content::foliage::draw`, which maps it back to a
/// `model_name_base` and from there to a `.dat` file id.
///
/// **`ZoneId` does not substitute.** One zone has many layers, and a layer is
/// shared by every zone selecting the same definition; neither determines the
/// other.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct LayerId(pub u32);

impl LayerId {
    /// The identity the caller assigned.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// One `(zone, layer)` pair visiting a cell, as the prop placement receives it.
#[derive(Clone, Copy, Debug)]
pub struct ScatterEntry<'a> {
    /// Which zone this entry belongs to.
    ///
    /// **Load-bearing, and it is not [`ScatterEntry::zone_seed`].** The client
    /// passes its zone circle test the zone; without an identity here an
    /// implementer of [`ScatterEnv`] cannot know which polygon to test, and
    /// with same-seed zones drawing identical streams and identical candidate
    /// points, the first entry takes every slot and every later zone
    /// contributes nothing. See [`ZoneId`].
    pub zone: ZoneId,
    /// **The authored seed**, a single byte in the map file. Everything
    /// downstream of this value is determined by it.
    ///
    /// ⚠ **Not an identity.** Two zones in one map very often share it; see
    /// [`ZoneId`] for what to use instead.
    pub zone_seed: u32,
    /// The zone's reference plane. Doubles as the height reference for the
    /// place-flags gate and as the literal `z` of any prop whose model flags
    /// carry `0x40`.
    pub place_param: f32,
    /// The client's zone-chunk classification of this zone
    /// against this chunk. **`3` means the zone wholly contains the chunk**,
    /// and is the only value for which the client skips the per-candidate
    /// containment test. Any other value runs it.
    pub chunk_class: u32,
    /// Which layer this entry is scattering, as the caller identifies it.
    ///
    /// Carried through untouched onto [`ScatteredProp::layer`]. Nothing in this
    /// crate reads it; see [`LayerId`] for why it has to travel anyway.
    pub layer_id: LayerId,
    /// The layer being scattered.
    pub layer: ScatterLayer<'a>,
}

/// The gates the scatter asks of the world outside this crate.
///
/// Every method is one client step. None of them consume randomness -- that is
/// why they can live outside the bit-exact boundary: their *verdicts* steer the
/// stream, but their internals do not draw from it.
pub trait ScatterEnv {
    /// The client's zone circle test: is the
    /// whole circle of `radius` about `point` inside the zone?
    ///
    /// The answer is "the centre is inside and no boundary line is nearer than
    /// `radius`".
    /// Skipped entirely when [`ScatterEntry::chunk_class`] is `3`.
    ///
    /// `zone` is the entry's own [`ZoneId`] and says **which** polygon to
    /// test. One cell's `entries` slice may hold several zones -- that is what
    /// `chunk_class` being per-entry means -- so an implementation that
    /// ignores it answers for the wrong zone as soon as a second one reaches
    /// the same cell.
    fn zone_contains_circle(&self, zone: ZoneId, point: [f32; 2], radius: f32) -> bool;

    /// The client's higher-mip overlap test:
    /// does this candidate overlap a prop already placed at
    /// a coarser mip?
    ///
    /// Called only for `mip < 4`, because mip 4 is placed first and has
    /// nothing coarser to test against. The caller must walk mips **4 down
    /// to 0** for this to mean anything.
    fn intersects_coarser_mip(
        &self,
        point: [f32; 2],
        radius: f32,
        mip: u32,
        chunk: [i32; 2],
    ) -> bool;

    /// The client's place-flag query: the
    /// terrain gate -- map rect, water and place-class tile flags, three
    /// mutually exclusive height arms, and two slope arms.
    ///
    /// Returns a flag word: bit `1` is "shadowed", bit `2` is **reject**. The
    /// caller places iff `verdict & 2 == 0`. The full predicate is the
    /// client's, for whoever owns the heightfield to implement.
    fn place_flags(&self, point: [f32; 2], radius: f32, place_param: f32, model_flags: u32) -> u32;

    /// The client's undecimated altitude query: ground height
    /// at `point`, or `None` over a hole or off-map.
    ///
    /// Consulted only when the chosen model's flags **lack** bit `0x40`;
    /// a `0x40` model takes [`ScatterEntry::place_param`] as its `z`
    /// instead and never queries terrain.
    fn ground_altitude(&self, point: [f32; 2]) -> Option<f32>;
}

/// One generated foliage instance.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ScatteredProp {
    /// World position. `z` is either the terrain altitude or, for a `0x40`
    /// model, the zone plane.
    pub position: [f32; 3],
    /// Rotation about the up axis, radians, in `(0, 2π)`.
    pub yaw: f32,
    /// Uniform scale. Exactly `1.0` for every ground-layer (`mip == 0`) prop
    /// and for any layer with `scale_range == 0.0`.
    pub scale: f32,
    /// Index into the layer's per-model arrays -- the client's own identity
    /// for the chosen model.
    ///
    /// ⚠ **Meaningless without [`ScatteredProp::layer`].** It indexes one
    /// layer's arrays, and the same number names a different plant in the next
    /// layer.
    pub model_index: u32,
    /// Which zone placed this prop -- [`ScatterEntry::zone`], carried through.
    pub zone: ZoneId,
    /// Which layer placed this prop -- [`ScatterEntry::layer_id`], carried
    /// through. Pairs with [`ScatteredProp::model_index`] to name a model.
    pub layer: LayerId,
    /// The chosen model's place flags, carried so the caller can orient and
    /// classify the prop without re-indexing the layer.
    pub model_flags: u32,
    /// The layer's size tier.
    pub mip: u32,
    /// Which of the five cell slots this prop took.
    pub slot: u8,
}

/// The per-cell RNG seed: `zone_seed ^ (mip << 12) ^ (chunk.x << 24) ^
/// (chunk.y << 20)`.
///
/// The client reseeds **once per `(zone, layer)` pair per cell**, immediately
/// before the five-candidate loop.
///
/// The shifts overlap deliberately -- `mip << 12` and `chunk.y << 20` are far
/// apart but `chunk.x << 24` and `chunk.y << 20` are not -- so this is a
/// cheap decorrelator, not an injective encoding. Reproducing it exactly
/// matters more than it being well designed.
#[must_use]
pub const fn cell_seed(zone_seed: u32, mip: u32, chunk: [i32; 2]) -> u32 {
    let cx = chunk[0] as u32;
    let cy = chunk[1] as u32;
    zone_seed ^ (mip << 12) ^ (cx << 24) ^ (cy << 20)
}

/// The client's bilinear value noise over `tables.noise`, wrapping the
/// 16×16 table on both axes.
///
/// The integer floor is the client's float-to-int floor. The lattice
/// coordinates are the *integers* `zone_seed ^ chunk.x` and `zone_seed ^
/// chunk.y` scaled by `scale` -- so the pattern is anchored to the zone and the
/// chunk grid, not to world space.
#[must_use]
pub fn value_noise(tables: &FoliageTables, ix: i32, iy: i32, scale: f32) -> f32 {
    let fx = ix as f32 * scale;
    let fy = iy as f32 * scale;
    let cx = fx.floor();
    let cy = fy.floor();
    let frx = fx - cx;
    let fry = fy - cy;

    let x0 = (cx as i32) & 15;
    let x1 = (cx as i32).wrapping_add(1) & 15;
    let y0 = (cy as i32) & 15;
    let y1 = (cy as i32).wrapping_add(1) & 15;

    let at = |x: i32, y: i32| -> f32 {
        // Both indices are masked to 0..=15 above, so the product is in
        // 0..=255 and cannot be out of range.
        tables.noise[((y * 16) + x) as usize]
    };

    let a = at(x0, y0);
    let b = at(x1, y0);
    let c = at(x0, y1);
    let d = at(x1, y1);

    let bottom = (b - a) * frx + a;
    let top = (d - c) * frx + c;
    (top - bottom) * fry + bottom
}

/// The density value for a cell. Consumes **one** draw for
/// [`Distribution::Uniform`] and none otherwise.
///
/// The result is not clamped: values above `1.0` are how the noise
/// distributions refuse a whole cell, which is the mechanism that makes
/// foliage form patches with bare ground between them.
#[must_use]
pub fn distribution_value(
    tables: &FoliageTables,
    distribution: Distribution,
    lattice: [i32; 2],
    rng: &mut ClientRandom,
) -> f32 {
    let [ix, iy] = lattice;
    match distribution {
        Distribution::Uniform => rng.next_f32(),
        Distribution::TwoOctave => {
            value_noise(tables, ix, iy, 0.5) + value_noise(tables, ix, iy, 0.125)
        }
        Distribution::DoubleNoise => 2.0 * value_noise(tables, ix, iy, 0.5),
        Distribution::ScaledNoise => 2.5 * value_noise(tables, ix, iy, 0.5),
        Distribution::Flat => 1.0,
    }
}

/// Scatters one cell, for one mip, over every `(zone, layer)` pair that
/// reaches it -- the client's prop placement.
///
/// `cell_rect` is `[x0, y0, x1, y1]`; the client derives the cell extent as
/// `x1 - x0` and assumes square cells (`(1 << mip) * 96` world units,
/// anchored at the world origin).
///
/// Appends to `out` and returns how many props were placed. The five
/// candidate slots are shared across `entries` in the order given: once a
/// slot is taken, later entries skip it, so **the order of `entries` is part
/// of the output**. The client's order is that of the zone layer list built for
/// the chunk.
///
/// Mips must be walked **4 down to 0** by the caller, because
/// [`ScatterEnv::intersects_coarser_mip`] tests against props already placed.
pub fn place_props<E: ScatterEnv>(
    tables: &FoliageTables,
    mip: u32,
    chunk: [i32; 2],
    cell_rect: [f32; 4],
    entries: &[ScatterEntry<'_>],
    env: &E,
    out: &mut Vec<ScatteredProp>,
) -> usize {
    let [rect_x0, rect_y0, rect_x1, _] = cell_rect;
    let extent = rect_x1 - rect_x0;
    let quarter_span = extent * 0.4;

    // One "taken" flag per candidate slot, zeroed once per cell (not per entry)
    // and shared by every entry.
    let mut taken = [false; CANDIDATE_SLOTS];
    let placed_before = out.len();

    for entry in entries {
        let layer = &entry.layer;
        let radius = layer.radius;

        // Reseeded per (zone, layer) pair, per cell.
        let mut rng = ClientRandom::new(cell_seed(entry.zone_seed, mip, chunk));

        // The noise lattice coordinates, fixed for the whole cell.
        let lattice = [
            (entry.zone_seed ^ chunk[0] as u32) as i32,
            (entry.zone_seed ^ chunk[1] as u32) as i32,
        ];

        let span = quarter_span - (radius + radius);
        let flat_offset = radius + span;

        for slot in 0..CANDIDATE_SLOTS {
            if taken[slot] {
                continue;
            }

            // --- draw 1 (Uniform only): the density value ---
            let n = distribution_value(tables, layer.distribution, lattice, &mut rng);
            if n > 1.0 {
                continue;
            }

            // --- draw 2: the Bernoulli acceptance ---
            if n * layer.density < rng.next_f32() {
                continue;
            }

            // --- draws 3 and 4 (skipped for Flat): the sub-cell offset ---
            let (ox, oy) = if matches!(layer.distribution, Distribution::Flat) {
                (flat_offset, flat_offset)
            } else {
                let x = rng.next_f32() * span + radius;
                let y = rng.next_f32() * span + radius;
                (x, y)
            };

            // The order of the additions matters for the bits: `x` folds the
            // rect origin in before the jitter term, `y` after it.
            let jitter = tables.jitter[slot];
            let px = (ox + rect_x0) + jitter[0] * extent;
            let py = (oy + jitter[1] * extent) + rect_y0;
            let point = [px, py];

            // --- gates, none of which draw ---
            if entry.chunk_class != 3 && !env.zone_contains_circle(entry.zone, point, radius) {
                continue;
            }
            if mip < 4 && env.intersects_coarser_mip(point, radius, mip, chunk) {
                continue;
            }

            // --- draw 5: the weighted model pick ---
            let pick = rng.next_f32();
            let model_index = select_model(pick, layer.model_cdf);
            let model_flags = layer.model_flags.get(model_index).copied().unwrap_or(0);

            if env.place_flags(point, radius, entry.place_param, model_flags) & 2 != 0 {
                continue;
            }

            // Height is decided before any further draw: a `0x40` model sits
            // on the zone plane and never asks the terrain.
            let z = if model_flags & 0x40 == 0 {
                match env.ground_altitude(point) {
                    Some(z) => z,
                    None => continue,
                }
            } else {
                entry.place_param
            };

            // --- draw 6: yaw, always ---
            let yaw = rng.next_f32() * TAU_F32;

            // --- draw 7: scale, only off the ground layer and only when the
            //     layer varies it ---
            let scale = if mip == 0 || layer.scale_range == 0.0 {
                1.0
            } else {
                let mut u = rng.next_f32();
                if model_flags & 0x800 == 0 {
                    u = u + u;
                }
                quantise_scale(layer.scale_range, u)
            };

            out.push(ScatteredProp {
                position: [px, py, z],
                yaw,
                scale,
                model_index: model_index as u32,
                zone: entry.zone,
                layer: entry.layer_id,
                model_flags,
                mip,
                slot: slot as u8,
            });
            taken[slot] = true;
        }
    }

    out.len() - placed_before
}

/// The client's weighted CDF pick: the first entry the draw does not exceed,
/// clamped to the last entry when the weights do not reach the draw.
///
/// The walk is ascending and stops at `pick <= cdf[i]`; falling off the end
/// yields `count - 1`. An empty array (only a malformed zone definition has
/// one) yields `0`.
#[must_use]
fn select_model(pick: f32, cdf: &[f32]) -> usize {
    for (i, &edge) in cdf.iter().enumerate() {
        if pick <= edge {
            return i;
        }
    }
    cdf.len().saturating_sub(1)
}

/// `round((scale_range * (u - 1) + 1) * 250) * 0.004` -- the client's scale
/// quantisation.
///
/// The rounding is to the nearest integer, half **away from zero**, which is
/// exactly `f32::round`. Not `floor(x + 0.5)`: the two agree for positive
/// arguments and differ for negative ones, which a large `scale_range` can
/// reach.
///
/// The `× 250 … × 0.004` pair quantises scale to 1/250ths.
#[must_use]
fn quantise_scale(scale_range: f32, u: f32) -> f32 {
    let raw = (scale_range * (u - 1.0) + 1.0) * 250.0;
    (raw.round() as i32) as f32 * 0.004
}

/// [`value_noise`] as the client runs it at map load, in double precision: the
/// lattice point `f32(f32(i) · s)` and the fractions `f32(p − floor p)` are
/// rounded to `f32`, and each bilinear row `f32(a + (b − a) · f)` and the final
/// blend are one `f64` expression rounded once. `floor` is the client's.
#[must_use]
pub fn value_noise_f64(tables: &FoliageTables, ix: i32, iy: i32, scale: f32) -> f32 {
    let wide = f64::from(scale);
    let fx = (f64::from(ix as f32) * wide) as f32;
    let fy = (wide * f64::from(iy as f32)) as f32;
    let cx = eden_compat::table_math::f32_to_i32_floor(fx);
    let cy = eden_compat::table_math::f32_to_i32_floor(fy);
    let frx = f64::from((f64::from(fx) - f64::from(cx as f32)) as f32);
    let fry = f64::from((f64::from(fy) - f64::from(cy as f32)) as f32);
    let at = |x: i32, y: i32| f64::from(tables.noise[(((y & 15) * 16) + (x & 15)) as usize]);
    let (n00, n10) = (at(cx, cy), at(cx.wrapping_add(1), cy));
    let (n01, n11) = (
        at(cx, cy.wrapping_add(1)),
        at(cx.wrapping_add(1), cy.wrapping_add(1)),
    );
    let bottom = f64::from(((n10 - n00) * frx + n00) as f32);
    let top = f64::from(((n11 - n01) * frx + n01) as f32);
    ((top - bottom) * fry + bottom) as f32
}

/// [`distribution_value`] in double precision: the two-octave sum and the `×
/// 2.5` are one `f64` operation rounded to `f32`, which rounds as the `f32`
/// operation does; only the noise differs.
#[must_use]
pub fn distribution_value_f64(
    tables: &FoliageTables,
    distribution: Distribution,
    lattice: [i32; 2],
    rng: &mut ClientRandom,
) -> f32 {
    let [ix, iy] = lattice;
    match distribution {
        Distribution::Uniform => rng.next_f32(),
        Distribution::TwoOctave => {
            value_noise_f64(tables, ix, iy, 0.5) + value_noise_f64(tables, ix, iy, 0.125)
        }
        Distribution::DoubleNoise => 2.0 * value_noise_f64(tables, ix, iy, 0.5),
        Distribution::ScaledNoise => 2.5 * value_noise_f64(tables, ix, iy, 0.5),
        Distribution::Flat => 1.0,
    }
}

#[cfg(test)]
mod tests;
