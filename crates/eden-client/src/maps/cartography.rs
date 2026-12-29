//! The exploration bits (fog of war), receive side: the per-continent grid of 32-unit cells
//! the server streams at load (`139 MapInitStart`, `138 MapInit` × N, then decompressed) and
//! updates as the player explores (`140 MapUpdate`), and the alpha the map surfaces draw with (the
//! 3 × 3 bit block and the
//! corner averages). Nothing is ever sent.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | `bit = dims.x·y + x`, packed 32 per `u32`, LSB first; `dims.x % 32 == 0` | | |
//! | Staging: `139` sets the dims and the byte count (0 → decompress now); `138` appends `4·count` bytes clamped to what remains; decompress when full | | |
//! | The decompress: `dims.y / 16` bands, each a `u16` byte length then a two-state RLE (runs alternate from **zeros**; a run is the sum of bytes up to the first `!= 0xFF`; **runs after the first add 1**), LSB-first over `dims.x · 16` bits | | |
//! | `140`: clamp the radius; clip the span to the zone rect `>> 5`; within Chebyshev 1 of the centre a bit is set **unconditionally** | | The outer rings' ground mask is **not built**: Eden marks only the unconditional 3 × 3, exact for every reveal of radius 1 |
//! | Which zone rect clips: rect A | | Assumed: the safer default |
//! | The 3 × 3 bit block: nine bits row-major, centre bit 4, out of grid = 0; corner = mean of the 2 × 2 at it | | |
//!
//! **Bounds** (untrusted input): dims are refused past
//! [`MAX_DIM`] cells per axis or with `x % 32 != 0`; the staging buffer is
//! the announced byte count, at most [`MAX_BLOB`]; a band whose length or
//! runs overrun stop at its end. Truncation leaves the rest zero
//! (unexplored).

// Bit arithmetic on indices bounded by `MAX_DIM²` and the blob by `MAX_BLOB`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::many_single_char_names,
    reason = "bit indices bounded by MAX_DIM; the client's own arithmetic"
)]

// The Cartographer's continent bake.
pub mod bake;

/// The most cells per axis Eden accepts (Tyria is 256 × 288).
pub const MAX_DIM: u32 = 2048;
/// The largest compressed blob Eden stages.
pub const MAX_BLOB: u32 = 1 << 20;
/// Scanlines per band.
const BAND_ROWS: u32 = 16;
/// A cell's side in world-map units.
pub const CELL: u32 = 32;

/// Why a message was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CartographyError {
    /// `dims.x % 32 != 0` (the client refuses it) or a dimension past [`MAX_DIM`].
    #[error("map dims {0:?} refused")]
    Dims([u32; 2]),
    /// A blob past [`MAX_BLOB`].
    #[error("map blob of {0} bytes refused")]
    Blob(u32),
}

/// The exploration grid of the current continent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cartography {
    dims: [u32; 2],
    bits: Vec<u32>,
    staging: Option<Staging>,
    /// Bumped on every change.
    generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Staging {
    dims: [u32; 2],
    expected: usize,
    data: Vec<u8>,
}

impl Cartography {
    /// The grid size in cells.
    #[must_use]
    pub const fn dims(&self) -> [u32; 2] {
        self.dims
    }

    /// Whether a grid has arrived.
    #[must_use]
    pub fn has_grid(&self) -> bool {
        !self.bits.is_empty()
    }

    /// Bumped on every change ("cartography changed").
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// `139 MapInitStart`.
    ///
    /// # Errors
    ///
    /// [`CartographyError`] for dims or a size Eden refuses (the grid is
    /// left as it was).
    pub fn init_start(&mut self, dims: [u32; 2], bytes: u32) -> Result<(), CartographyError> {
        if !dims[0].is_multiple_of(32) || dims[0] > MAX_DIM || dims[1] > MAX_DIM {
            return Err(CartographyError::Dims(dims));
        }
        if bytes > MAX_BLOB {
            return Err(CartographyError::Blob(bytes));
        }
        let expected = usize::try_from(bytes).map_err(|_| CartographyError::Blob(bytes))?;
        self.staging = Some(Staging {
            dims,
            expected,
            data: Vec::with_capacity(expected),
        });
        if expected == 0 {
            self.decompress();
        }
        Ok(())
    }

    /// `138 MapInit`: appends `words` (clamped to what remains); decompresses
    /// once the announced size is in. Without a `139` first it is ignored.
    pub fn init(&mut self, words: &[u32]) {
        let Some(staging) = self.staging.as_mut() else {
            return;
        };
        for word in words {
            for byte in word.to_le_bytes() {
                if staging.data.len() < staging.expected {
                    staging.data.push(byte);
                }
            }
        }
        if staging.data.len() >= staging.expected {
            self.decompress();
        }
    }

    /// Decompresses the staged blob (module docs).
    fn decompress(&mut self) {
        let Some(staging) = self.staging.take() else {
            return;
        };
        let [w, h] = staging.dims;
        let total = u64::from(w) * u64::from(h);
        self.dims = staging.dims;
        self.bits = vec![0; usize::try_from(total / 32).unwrap_or(0)];
        let mut at = 0usize;
        let src = &staging.data;
        for band in 0..h / BAND_ROWS {
            let Some(len) = src
                .get(at..at.saturating_add(2))
                .and_then(|b| <[u8; 2]>::try_from(b).ok())
                .map(u16::from_le_bytes)
            else {
                break;
            };
            at = at.saturating_add(2);
            let end = at.saturating_add(usize::from(len)).min(src.len());
            let body = src.get(at..end).unwrap_or(&[]);
            at = end;
            let first = u64::from(band) * u64::from(w) * u64::from(BAND_ROWS);
            let limit = first + u64::from(w) * u64::from(BAND_ROWS);
            let mut bit = first;
            let mut ones = false;
            let mut i = 0usize;
            let mut seeded = 0u64;
            while i < body.len() && bit < limit {
                let mut run = seeded;
                while let Some(&b) = body.get(i) {
                    i += 1;
                    run += u64::from(b);
                    if b != 0xFF {
                        break;
                    }
                }
                let stop = (bit + run).min(limit);
                if ones {
                    for k in bit..stop {
                        self.set_bit(k);
                    }
                }
                bit = stop;
                ones = !ones;
                seeded = 1;
            }
        }
        self.generation = self.generation.wrapping_add(1);
    }

    fn set_bit(&mut self, k: u64) {
        if let Some(word) = usize::try_from(k / 32)
            .ok()
            .and_then(|i| self.bits.get_mut(i))
        {
            *word |= 1 << (k % 32);
        }
    }

    /// Whether cell `(x, y)` is explored (out of grid: no).
    #[must_use]
    pub fn explored(&self, x: i64, y: i64) -> bool {
        let [w, h] = self.dims.map(i64::from);
        if x < 0 || y < 0 || x >= w || y >= h {
            return false;
        }
        let k = w * y + x;
        usize::try_from(k / 32)
            .ok()
            .and_then(|i| self.bits.get(i))
            .is_some_and(|word| (word >> (k % 32)) & 1 != 0)
    }

    /// `140 MapUpdate` with the zone rect (world-map units): the unconditional
    /// 3 × 3 around `cell`, clipped to the rect `>> 5` and the grid. Returns
    /// whether anything was set.
    pub fn update(&mut self, cell: [u32; 2], radius: u8, zone: [u32; 4]) -> bool {
        if self.bits.is_empty() {
            return false;
        }
        let [w, h] = self.dims;
        let r = u32::from(radius).min(w.max(h));
        let [cx, cy] = cell;
        let mut x0 = cx - cx.min(r);
        let mut y0 = cy - cy.min(r);
        let mut x1 = cx.saturating_add(1).saturating_add(r).min(w);
        let mut y1 = cy.saturating_add(r).min(h.saturating_sub(1));
        let rect = zone.map(|v| v >> 5);
        x0 = x0.max(rect[0]);
        y0 = y0.max(rect[1]);
        x1 = x1.min(rect[2]);
        y1 = y1.min(rect[3].saturating_sub(1));
        let mut changed = false;
        for y in y0..=y1 {
            if y > y1 || x0 >= x1 {
                break;
            }
            for x in x0..x1 {
                // Only the unconditional clause: the ground mask is not built.
                if x.abs_diff(cx) < 2 && y.abs_diff(cy) < 2 {
                    let k = u64::from(w) * u64::from(y) + u64::from(x);
                    let before = self.explored(i64::from(x), i64::from(y));
                    self.set_bit(k);
                    changed |= !before;
                }
            }
        }
        // Every update counts as a change.
        self.generation = self.generation.wrapping_add(1);
        changed
    }

    /// The 3 × 3 bit block at `(x, y)`: bit `3·dy + dx` of the neighbourhood.
    #[must_use]
    pub fn block(&self, x: i64, y: i64) -> u16 {
        let mut out = 0u16;
        for (i, (dx, dy)) in (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
            .enumerate()
        {
            if self.explored(x + dx, y + dy) {
                out |= 1 << i;
            }
        }
        out
    }

    /// The explored fraction at the **corner** `(x, y)` of the cell grid (the corner between cells
    /// `x − 1, x` and `y − 1, y`): the mean of the 2 × 2 cells meeting there.
    #[must_use]
    pub fn corner(&self, x: i64, y: i64) -> f32 {
        let n = [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)]
            .iter()
            .filter(|&&(a, b)| self.explored(a, b))
            .count();
        #[allow(clippy::cast_precision_loss, reason = "0..=4")]
        let f = n as f32 / 4.0;
        f
    }
}

impl Cartography {
    /// The corner alphas over a world-map rect `[x0, y0, x1, y1]` (whole cells, as tiles and chunks
    /// are): `(cells, alpha)` with `(cells.x + 1)·(cells.y + 1)` bytes, top row first, each
    /// corner's mean ×255, which Eden interpolates per vertex.
    #[must_use]
    pub fn alpha_grid(&self, wm: [f32; 4]) -> ([u32; 2], Vec<u8>) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "cell indices; CELL is 32"
        )]
        let cell = |v: f32| (v / CELL as f32).round() as i64;
        let (cx0, cy0, cx1, cy1) = (cell(wm[0]), cell(wm[1]), cell(wm[2]), cell(wm[3]));
        let nx = u32::try_from((cx1 - cx0).max(1)).unwrap_or(1);
        let ny = u32::try_from((cy1 - cy0).max(1)).unwrap_or(1);
        let mut alpha = Vec::new();
        for j in 0..=i64::from(ny) {
            for i in 0..=i64::from(nx) {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "0..=255"
                )]
                alpha.push((self.corner(cx0 + i, cy0 + j) * 255.0) as u8);
            }
        }
        ([nx, ny], alpha)
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "quarters")]
mod tests {
    use super::*;

    /// A `139`/`138` pair: 64 × 128 cells, 26 bytes; the first band's runs fill
    /// exactly 1024 bits only with the `+1` bias, leaving three 3-cell explored
    /// runs.
    #[test]
    fn the_sample_blob_decompresses() {
        let mut c = Cartography::default();
        c.init_start([64, 128], 26).expect("dims");
        let bytes: [u8; 28] = [
            0x0a, 0x00, 0xff, 0xff, 0x54, 0x02, 0x3c, 0x02, 0x3c, 0x02, 0xff, 0x2b, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0xcc, 0xcc, 0, 0,
        ];
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .take(7)
            .collect();
        c.init(&words);
        assert!(c.has_grid());
        // 594 zeros, then 3 ones: bits 594..597 = row 9, x 18..21.
        let explored: Vec<(i64, i64)> = (0..128)
            .flat_map(|y| (0..64).map(move |x| (x, y)))
            .filter(|&(x, y)| c.explored(x, y))
            .collect();
        assert_eq!(explored.len(), 9);
        assert_eq!(explored[0], (594 % 64, 594 / 64));
        assert!(c.explored(18, 9) && c.explored(20, 9) && !c.explored(21, 9));
    }

    #[test]
    fn a_reveal_marks_the_three_by_three_inside_the_zone() {
        let mut c = Cartography::default();
        c.init_start([64, 64], 0).expect("dims");
        let zone = [0, 0, 64 * 32, 64 * 32];
        assert!(c.update([10, 10], 1, zone));
        for y in 9..=11 {
            for x in 9..=11 {
                assert!(c.explored(x, y), "({x}, {y})");
            }
        }
        assert!(!c.explored(12, 10));
        // Clipped to the zone: x < 10 is outside.
        let mut d = Cartography::default();
        d.init_start([64, 64], 0).expect("dims");
        d.update([10, 10], 1, [10 * 32, 0, 64 * 32, 64 * 32]);
        assert!(!d.explored(9, 10) && d.explored(10, 10));
    }

    #[test]
    fn bad_dims_are_refused_and_corners_average() {
        let mut c = Cartography::default();
        assert!(c.init_start([33, 4], 0).is_err());
        c.init_start([32, 32], 0).expect("dims");
        c.update([5, 5], 1, [0, 0, 1024, 1024]);
        assert_eq!(c.corner(5, 5), 1.0);
        assert_eq!(c.corner(4, 4), 0.25);
        assert_eq!(c.block(5, 5), 0x1ff);
    }
}
