//! The terrain lightmap plate: the client's per-chunk light-map bake.
//!
//! One chunk of terrain becomes one `(32 * texels_per_cell)` square plate of
//! bytes. Each cell contributes a `texels_per_cell` square block that is
//! either a constant (the cell is shadowed) or an integer bilinear
//! interpolation of the four **intensity** bytes at its corners.
//!
//! This module reproduces the client; it is not a design of Eden's.
//!
//! # What this module is NOT
//!
//! **It is not a lighting model.** The plate carries **occlusion**, the light rig carries **colour**, and the
//! two multiply at the shader. Sun and ambient reach terrain as two device
//! constants (`eden_render::water::disc`)
//! and never enter this bake. Nothing here reads a light, a camera or a frame.
//!
//! **It is not the whole of the client's light-map shade.** The client runs one more stage
//! per cell that this module does not — see [`bake_chunk`]'s "What is missing"
//! — and that stage only touches a cell's border texels.
//!
//! The arithmetic is the client's: the level-0 per-cell kernel and the two off-diagonal quadrants.
//!
//! # Why the arithmetic is integer and stays integer
//!
//! The client computes `(corner * 8 + 4) >> 3` and walks the interpolation as
//! running integer sums. **The `+ 4` is round-to-nearest and the `>> 3` is a
//! floor**, so a float `lerp` followed by a truncating cast disagrees on
//! roughly half the texels — every texel whose exact value has a fractional
//! part in `[0.5, 1)`. That is a difference of one, invisible in a picture and
//! permanent in a plate. Reproduce the integers.

use crate::error::RenderError;

/// Cells along one side of a terrain chunk.
///
/// The same 32 as `terrain::texture::CHUNK_CELLS`; restated rather than
/// imported so this module can be read on its own, and asserted equal in the
/// tests so the two cannot drift.
pub const CHUNK_CELLS: u32 = 32;

/// Bytes of shadow bits per chunk: `32 * 32 / 8`.
///
/// This is tag 7's `TerrainBlock::shadow` length exactly. ⚠ **Tag 7's
/// `shadow` is the one *bit* per cell; tag 9's `intensity` is the one *byte*
/// per cell.** See `eden_assets::map::terrain`'s `TAG_INTENSITY`.
pub const SHADOW_BYTES_PER_CHUNK: usize = 128;

/// The highest LOD level the client's dispatch table has an entry for.
///
/// The client has levels 0 to 3.
pub const MAX_LEVEL: u8 = 3;

/// Corners along one side of a chunk: one more than the cells.
pub const CHUNK_CORNERS: u32 = CHUNK_CELLS + 1;

/// Intensity bytes one chunk's bake reads: `33 * 33`.
pub const CORNER_BYTES_PER_CHUNK: usize = (CHUNK_CORNERS as usize) * (CHUNK_CORNERS as usize);

/// The byte written into every texel of a **shadowed** cell.
///
/// The client fills a shadowed cell's block with `0`.
///
/// **The byte is an INTENSITY**: 0 means no light.
///
/// The apparent contradiction — that the client's own shader reads the plate's
/// alpha as *"0 = lit, 1 = fully shadowed"*, which would want `255` here — is
/// resolved by a stage between the two: the client's luminance block
/// compressor writes the DXT5 alpha endpoints as `0xff - max` and
/// `0xff - min`. **The compressor carries the inversion; the bake carries
/// none.** So intensity `0` complements to an alpha of `255`, which is
/// "fully shadowed".
///
/// ⚠ Eden does not compress, so **the inversion has to happen at the point of
/// use instead** — that is [`LightmapPlate::occlusion`], and it is the only
/// place it may happen. Applying it twice cancels.
pub const SHADOWED_FILL: u8 = 0;

/// Texels along one side of a cell's block at `level`: `8 >> level`.
///
/// Returns `None` above [`MAX_LEVEL`], where the client has no level.
#[must_use]
pub const fn texels_per_cell(level: u8) -> Option<u32> {
    if level > MAX_LEVEL {
        return None;
    }
    Some(8_u32 >> level)
}

/// One chunk's baked plate.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LightmapPlate {
    level: u8,
    side: u32,
    texels: Vec<u8>,
}

impl LightmapPlate {
    /// The LOD this plate was baked at.
    #[must_use]
    pub const fn level(&self) -> u8 {
        self.level
    }

    /// Texels along one side. `256` at level 0.
    #[must_use]
    pub const fn side(&self) -> u32 {
        self.side
    }

    /// The plate, row-major, `side * side` bytes.
    #[must_use]
    pub fn texels(&self) -> &[u8] {
        &self.texels
    }

    /// One texel, or `None` outside the plate.
    #[must_use]
    pub fn texel(&self, x: u32, y: u32) -> Option<u8> {
        if x >= self.side || y >= self.side {
            return None;
        }
        let offset = u64::from(y)
            .checked_mul(u64::from(self.side))?
            .checked_add(u64::from(x))
            .and_then(|n| usize::try_from(n).ok())?;
        self.texels.get(offset).copied()
    }

    /// The occlusion scalar at a texel, `0.0` lit to `1.0` fully occluded.
    ///
    /// **The single place the plate's polarity is applied**, and the reason it
    /// is a method rather than something a caller writes inline: the composite
    /// the client's terrain shader performs is
    /// `albedo * ((1 - occlusion) * sun + ambient)`, so a caller that inverts
    /// this by hand in one place and not another gets a picture that is lit
    /// where it should be dark and no test that can see it.
    ///
    /// This **is** the client's inversion, moved from the compressor to the
    /// sampler. The luminance compressor complements every DXT5 alpha endpoint so
    /// that the shader's `.a` is occlusion; Eden stores the uncompressed
    /// intensity instead and complements here. Same arithmetic, one stage later,
    /// and it is why Eden needs no DXT5 encoder.
    ///
    /// ⚠ **Exactly one inversion may exist in the chain.** A caller that also
    /// flips in its shader gets a map lit where it should be dark, and no test
    /// in this module can see it. The CPU polarity is pinned against literals
    /// by
    /// `eden_render::terrain::lightmap::tests::a_shadowed_texel_is_the_literal_zero_and_occlusion_is_its_one_inversion`;
    /// a second inversion on the GPU is outside what that test reaches.
    #[must_use]
    pub fn occlusion(&self, x: u32, y: u32) -> Option<f32> {
        self.texel(x, y)
            .map(|v| 1.0 - f32::from(v) / f32::from(u8::MAX))
    }
}

/// Bakes one chunk's plate at level 0.
///
/// `corners` is the chunk's `33 * 33` intensity bytes, row-major — the
/// **bordered** read, so corner `(cx, cy)` for `cx, cy` in `0..=32`. A caller
/// holding a parsed map gets these from
/// `eden_assets::map::terrain::TerrainChunk::intensity_bordered`, offset by
/// the chunk's origin; the `+1` at the far edge lands on the client's
/// replicated ring rather than off the map.
///
/// `shadow` is the chunk's [`SHADOW_BYTES_PER_CHUNK`] bytes of shadow bits —
/// tag 7's `TerrainBlock::shadow`, **most significant bit first**.
///
/// # The bit order, and why the row question does not arise
///
/// The client walks a rotating mask starting at `0x80` and advances the byte
/// pointer every eighth cell. A chunk row is 32 cells, which is a whole number
/// of bytes, so **"does the mask reset at each row?" has the same answer
/// either way** — the two readings cannot be distinguished and neither can be
/// wrong. This is worth stating because it is the kind of question that
/// otherwise gets an assumption instead of an answer.
///
/// # The feather is a second pass
///
/// The client runs one further stage per interpolated cell,
/// which blends [`SHADOWED_FILL`] into every texel by tag 7's fine one-bit
/// mask. That is [`feather_map`], run over
/// the baked array; a plate from this function alone is the per-cell picture.
///
/// # Errors
///
/// [`RenderError::LightmapExtent`] if `corners` is not
/// [`CORNER_BYTES_PER_CHUNK`] or `shadow` is not [`SHADOW_BYTES_PER_CHUNK`].
/// Both are refused rather than clamped: a short `corners` would bake a plate
/// whose far edge silently repeats, which looks like terrain.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::integer_division,
    clippy::indexing_slicing,
    reason = "The client's integer arithmetic, kept exact. Every term is an i32 over \
              bytes in 0..=255 with at most a factor of 8 and three added \
              deltas, so the widest intermediate is under 2^12 and i32 cannot \
              overflow -- a checked form here would obscure the one thing this \
              function is, which is that exact arithmetic. The \
              truncating casts wrap a byte as the client does and are load-bearing. \
              Indexing is into slices whose length this function has just \
              refused to proceed without. The sign lints go with the \
              truncation for one reason: every interpolated value is a convex \
              combination of four bytes and cannot leave 0..=255, and the \
              shifts are the client's arithmetic shifts, so a checked \
              conversion here would be either dead code or a behaviour change."
)]
pub fn bake_chunk(corners: &[u8], shadow: &[u8]) -> Result<LightmapPlate, RenderError> {
    if corners.len() != CORNER_BYTES_PER_CHUNK || shadow.len() != SHADOW_BYTES_PER_CHUNK {
        return Err(RenderError::LightmapExtent {
            corners: corners.len(),
            shadow: shadow.len(),
            expected_corners: CORNER_BYTES_PER_CHUNK,
            expected_shadow: SHADOW_BYTES_PER_CHUNK,
        });
    }
    let per_cell = 8_usize;
    let side = (CHUNK_CELLS as usize) * per_cell;
    let mut texels = vec![0_u8; side * side];

    for cy in 0..CHUNK_CELLS as usize {
        for cx in 0..CHUNK_CELLS as usize {
            let cell = cy * (CHUNK_CELLS as usize) + cx;
            let at = cy * per_cell * side + cx * per_cell;

            // MSB first: cell `i` is bit `0x80 >> (i % 8)` of byte `i / 8`.
            let shadowed = shadow[cell / 8] & (0x80_u8 >> (cell % 8)) != 0;
            if shadowed {
                for row in 0..per_cell {
                    for column in 0..per_cell {
                        texels[at + row * side + column] = SHADOWED_FILL;
                    }
                }
                continue;
            }

            let corner = |dx: usize, dy: usize| -> i32 {
                i32::from(corners[(cy + dy) * (CHUNK_CORNERS as usize) + cx + dx])
            };
            shade_cell_level0(
                [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)],
                &mut texels,
                at,
                side,
            );
        }
    }

    Ok(LightmapPlate {
        level: 0,
        side: side as u32,
        texels,
    })
}

/// One cell's 8x8 block, from four corner bytes. The client's kernel.
///
/// `corners` is `[c0, c1, c2, c3]` = `[(x,y), (x+1,y), (x,y+1), (x+1,y+1)]`.
///
/// **The cell is split on the ANTI-diagonal, not the main diagonal**, and this
/// is the structural fact a reader is most likely to get wrong: the top-left
/// 4x4 lies wholly in the plane through `c0` with gradients toward `c1` and
/// `c2`; the bottom-right 4x4 lies wholly in the plane through `c3` with
/// gradients toward `c2` and `c1`; and the two **off-diagonal** quadrants
/// straddle the seam, which is why they need [`shade_quadrant`] and its two
/// plane arguments rather than a third copy of this loop.
///
/// The quadrant fill is not an edge/seam pass along two borders: it fills a
/// quarter of every cell.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::integer_division,
    clippy::indexing_slicing,
    reason = "See `bake_chunk`: this is the same exact arithmetic over \
              the same bounded terms, into a buffer sized by the caller."
)]
fn shade_cell_level0(corners: [i32; 4], out: &mut [u8], at: usize, stride: usize) {
    let [c0, c1, c2, c3] = corners;

    // Plane A, through c0: `d_col` toward c1 (+x), `d_row` toward c2 (+y).
    let d_col = c1 - c0;
    let d_row = c2 - c0;
    // Plane B, through c3: `e_col` toward c2 (-x), `e_row` toward c1 (-y).
    let e_col = c3 - c2;
    let e_row = c3 - c1;

    // Top-left 4x4, plane A. `acc = c0 * 8 + 4` is the fixed point: multiply
    // by the 8-texel span, add 4 to round to nearest, shift back by 3.
    let mut acc = c0 * 8 + 4;
    for row in 0..4 {
        for column in 0..4 {
            out[at + row * stride + column] = ((acc + column as i32 * d_col) >> 3) as u8;
        }
        acc += d_row;
    }

    // Bottom-right 4x4, plane B, walking backwards from the far corner.
    let mut acc = c3 * 8 + 4 - 2 * e_col;
    for step in 0..4 {
        let row = 7 - step;
        acc -= e_row;
        for offset in 0..4_i32 {
            let column = (4 + offset) as usize;
            out[at + row * stride + column] = ((acc + (offset - 2) * e_col) >> 3) as u8;
        }
    }

    // The two straddling quadrants. Base values are plane A evaluated at the
    // quadrant's own origin, which is what makes these continuations of the
    // loop above rather than a separate interpolation.
    let base_a = (c0 + c1) * 4 + 4; // plane A at (4, 0)
    let base_b = (c1 + c3) * 4 + 4; // plane B's matching entry
    shade_quadrant(
        base_a,
        d_col,
        d_row,
        base_b,
        e_col,
        e_row,
        out,
        at + 4,
        stride,
    );
    shade_quadrant(
        base_a + (d_row - d_col) * 4,
        d_col,
        d_row,
        base_b + (e_row - e_col) * 4,
        e_col,
        e_row,
        out,
        at + 4 * stride,
        stride,
    );
}

/// One straddling 4x4 quadrant. The client's quadrant fill with its shift fixed at 3.
///
/// Rows 0 and 1 are wholly plane A. Row 2's last column and row 3's last two
/// come from plane B: the anti-diagonal seam crosses this quadrant, and the
/// three texels beyond it are the client's, written in the client's order.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::integer_division,
    clippy::too_many_arguments,
    reason = "Nine arguments, kept as nine so the two call sites stay \
              easy to compare term by term. Bundling them into a struct would \
              hide which value goes where."
)]
fn shade_quadrant(
    base_a: i32,
    d_col: i32,
    d_row: i32,
    base_b: i32,
    e_col: i32,
    e_row: i32,
    out: &mut [u8],
    at: usize,
    stride: usize,
) {
    let mut a = base_a;
    // Rows 0 and 1: plane A across all four columns.
    for row in 0..2 {
        for column in 0..4_i32 {
            out[at + row * stride + column as usize] = ((a + column * d_col) >> 3) as u8;
        }
        a += d_row;
    }
    // Row 2: plane A for columns 0..3, plane B for column 3.
    let b = base_b - 2 * e_row;
    for column in 0..3_i32 {
        out[at + 2 * stride + column as usize] = ((a + column * d_col) >> 3) as u8;
    }
    out[at + 2 * stride + 3] = ((b - e_col) >> 3) as u8;
    // Row 3: plane A for columns 0..2, plane B for columns 2 and 3.
    let a = a + d_row;
    let b = b + e_row;
    for column in 0..2_i32 {
        out[at + 3 * stride + column as usize] = ((a + column * d_col) >> 3) as u8;
    }
    out[at + 3 * stride + 2] = ((b - 2 * e_col) >> 3) as u8;
    out[at + 3 * stride + 3] = ((b - e_col) >> 3) as u8;
}

// ---------------------------------------------------------------------------
// The whole map's plates, as one array
// ---------------------------------------------------------------------------

/// Every chunk's plate, baked, as one slice per chunk.
///
/// # One slice per chunk is the CLIENT's shape, and it is also the only one
/// that fits
///
/// The client binds a plate **per chunk**, into that chunk's own material's
/// texture slot 3, with mesh texcoord set 3 carrying chunk-local UVs.
///
/// A single whole-map image was the obvious alternative and is **refused on a
/// measurement**: Riverside is 24 x 12 chunks, so at the client's 256 texels a
/// chunk it would be 6,144 x 3,072 — past the **4,096** `maxImageDimension2D`
/// a conforming floor device guarantees, which is the class
/// [`crate::CapabilityProfile::floor`] exists to keep Eden inside. An array of
/// 288 slices at 256 x 256 is the same bytes, needs `maxImageArrayLayers` of
/// 288 against a guaranteed 2,048, and is what the client does anyway.
///
/// # What Eden still does differently, stated rather than implied
///
/// The client has one *material* per chunk and Eden has one *draw* per patch —
/// a renderer-side subdivision that does not line up with the format's 32x32
/// chunks (Riverside: 72 patches over 288 chunks). So the slice cannot be
/// selected per draw; `terrain.frag` computes it from world position, the same
/// way it already selects a tile slice. That is a **selection** difference, not
/// a sampling one: the texel read is the byte [`bake_chunk`] produced for that
/// world position either way.
///
/// It also means no fourth texcoord set: the client's
/// `u = (X - chunkX0)/3072`, `v = (chunkY1 - Y)/3072` becomes two multiply-adds
/// on a position the vertex shader already has, so the vertex layout is
/// untouched.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LightmapArray {
    side: u32,
    chunks: [u32; 2],
    texels: Vec<u8>,
}

impl LightmapArray {
    /// Texels along one side of a slice: `32 * texels_per_cell(0)` = 256.
    #[must_use]
    pub const fn side(&self) -> u32 {
        self.side
    }

    /// Chunks across and down. The slice for chunk `(cx, cy)` is
    /// `cy * chunks[0] + cx`.
    #[must_use]
    pub const fn chunks(&self) -> [u32; 2] {
        self.chunks
    }

    /// How many slices the array holds: `chunks[0] * chunks[1]`.
    #[must_use]
    pub fn slice_count(&self) -> u32 {
        self.chunks[0].saturating_mul(self.chunks[1])
    }

    /// Every slice's texels end to end, slice-major then row-major —
    /// `slice_count * side * side` bytes, directly uploadable.
    ///
    /// **These are INTENSITY, not occlusion** — the plate as [`bake_chunk`]
    /// stores it, before the single inversion the chain is allowed.
    /// [`LightmapPlate::occlusion`] is where that inversion lives on the CPU
    /// path. `terrain.frag` spends it differently and deliberately: it mixes
    /// with this value directly and **swaps the operands**, so there is no
    /// `1 - x` on the GPU path at all and the two paths cannot both apply one.
    #[must_use]
    pub fn texels(&self) -> &[u8] {
        &self.texels
    }

    /// A 1x1 single-slice array at **full intensity**: the "no plate bound"
    /// value.
    ///
    /// 255 rather than 0, and the direction matters: `terrain.frag` mixes with
    /// intensity directly, so 255 selects `lightDiffusePlusAmbient` — the lit
    /// end of the client's own lerp — and terrain with no plate draws exactly
    /// what it drew before lightmaps existed. `0` is *fully shadowed* and
    /// would ink every map, which reads as a broken terrain decoder rather
    /// than as an unbound texture.
    #[must_use]
    pub fn fully_lit() -> Self {
        Self {
            side: 1,
            chunks: [1, 1],
            texels: vec![u8::MAX],
        }
    }

    /// One slice's texels, or `None` outside the array.
    #[must_use]
    pub fn slice(&self, index: u32) -> Option<&[u8]> {
        let stride = (self.side as usize).checked_mul(self.side as usize)?;
        let start = (index as usize).checked_mul(stride)?;
        self.texels.get(start..start.checked_add(stride)?)
    }

    /// The client's terrain shadow query: whether the terrain shadow at world
    /// `point` is FULL, as the client asks for a scattered plant. `placement`
    /// is
    /// [`crate::light::TerrainEnv::lightmap_placement`]: the origin and the
    /// per-unit scale `1/3072` of the client's own `(X - min.x) / 3072`,
    /// `(max.y - Y) / 3072`.
    ///
    /// The client's steps:
    ///
    /// * A point off the plate, or a chunk with no slice, is `false`.
    /// * The chunk's light texture is sampled at **mip 2**: the client takes
    ///   `mip = 2 - level`, 64 texels a chunk for every level it samples.
    ///   Assumed: this plate is level 0 (the hi-res bake), the chunk's tier
    ///   while the camera is near it, which is where a plant populates.
    /// * Each mip is the previous one's 2x2 average, truncated
    ///   (`(a+b+c+d) >> 2`).
    /// * The texel is a point sample at `floor(u * (64 - 1))`, `floor(v *
    ///   (64 - 1))`: `dims - 1`, so the
    ///   last texel row and column are reached only at `u = 1`.
    /// * The alpha is the DXT5 decode of that texel's 4x4 block, which
    ///   the luminance compressor encodes with `alpha0 = 255 - min`, `alpha1 = 255 -
    ///   max` and index `table[((v - min) * (0x70000 / (max - min)) +
    ///   0x8000) >> 16]` (`0x70000 / 0` is `0`, and index `0` maps to code
    ///   `0`). So the alpha is `0xFF`, the query's test, exactly when the
    ///   block's darkest texel is `0` and this texel rounds onto it.
    #[must_use]
    pub fn shadow_query(&self, placement: [f32; 4], point: [f32; 2]) -> bool {
        let [origin_x, origin_y, per_x, per_y] = placement;
        let u = (point[0] - origin_x) * per_x;
        let v = (point[1] - origin_y) * per_y;
        if !(u >= 0.0 && v >= 0.0) {
            return false;
        }
        let (cu, cv) = (u.floor(), v.floor());
        let [chunks_x, chunks_y] = self.chunks;
        #[expect(
            clippy::cast_precision_loss,
            reason = "at most 1024 chunks a side: exact in f32"
        )]
        let grid = (chunks_x as f32, chunks_y as f32);
        if cu >= grid.0 || cv >= grid.1 {
            return false;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "both are non-negative and below the grid, checked just above"
        )]
        let (cx, cy) = (cu as u32, cv as u32);
        let Some(slice) = cy
            .checked_mul(chunks_x)
            .and_then(|row| row.checked_add(cx))
            .and_then(|index| self.slice(index))
        else {
            return false;
        };
        let dims = self.side >> SHADOW_QUERY_MIP;
        if dims < 4 {
            return false;
        }
        let last = dims.saturating_sub(1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "the local coordinate is in [0, 1) and dims is at most 64"
        )]
        let texel = |local: f32| ((local * last as f32).floor().max(0.0) as u32).min(last);
        let (tx, ty) = (texel(u - cu), texel(v - cv));
        let side = self.side;
        let level0 = |x: u32, y: u32| -> u32 {
            let at = (y as usize)
                .checked_mul(side as usize)
                .and_then(|row| row.checked_add(x as usize));
            at.and_then(|at| slice.get(at)).map_or(0, |b| u32::from(*b))
        };
        let quad = |x: u32, y: u32, read: &dyn Fn(u32, u32) -> u32| -> u32 {
            let (x, y) = (x.saturating_mul(2), y.saturating_mul(2));
            let sum = read(x, y)
                .saturating_add(read(x.saturating_add(1), y))
                .saturating_add(read(x, y.saturating_add(1)))
                .saturating_add(read(x.saturating_add(1), y.saturating_add(1)));
            sum >> 2
        };
        let mip1 = |x: u32, y: u32| quad(x, y, &level0);
        let mip2 = |x: u32, y: u32| quad(x, y, &mip1);
        let (bx, by) = (tx & !3, ty & !3);
        let (mut lo, mut hi) = (u32::MAX, 0_u32);
        for y in by..by.saturating_add(4) {
            for x in bx..bx.saturating_add(4) {
                let value = mip2(x, y);
                lo = lo.min(value);
                hi = hi.max(value);
            }
        }
        if lo != 0 {
            return false;
        }
        let range = hi.saturating_sub(lo);
        let reciprocal = 0x7_0000_u32.checked_div(range).unwrap_or(0);
        let value = mip2(tx, ty).saturating_sub(lo);
        value.saturating_mul(reciprocal).saturating_add(0x8000) >> 16 == 0
    }
}

/// [`LightmapArray::shadow_query`]'s mip: `2 - level` at level 0.
const SHADOW_QUERY_MIP: u32 = 2;

/// One chunk's two input records, as plain bytes.
///
/// Plain slices rather than an `eden-assets` type: a lightmap is not in the
/// declared seam set, and `eden_client::map_content::geometry::MapTerrain` hands these
/// over naming nothing.
#[derive(Clone, Copy, Debug)]
pub struct ChunkBake<'a> {
    /// The chunk's `33 * 33` bordered intensity bytes, row-major.
    pub corners: &'a [u8],
    /// The chunk's `128` bytes of shadow bits, most significant bit first.
    pub shadow: &'a [u8],
}

/// Bakes every chunk into one array slice.
///
/// `chunks` is `chunks_x * chunks_y` entries in **row-major chunk order** — the
/// order [`crate::terrain::GridPlacement`]'s rows run in — so chunk `(cx, cy)`
/// is at index `cy * chunks_x + cx`, and that is the slice index the shader
/// computes from world position. Getting that order wrong scrambles the relief
/// across the map in a way that still looks like terrain, which is why
/// `eden_render::terrain::lightmap::tests::the_slice_index_follows_the_world_grid`
/// asserts it over a 3 x 2 grid whose plates differ per chunk. That test pins
/// this function's layout only; the shader's matching index is not tested.
///
/// # Errors
///
/// [`RenderError::LightmapExtent`] from [`bake_chunk`] for a chunk whose
/// records are the wrong length, and [`RenderError::TextureSizeMismatch`] if
/// `chunks` is not `chunks_x * chunks_y` long or the array would need more
/// slices than [`MAX_LIGHTMAP_SLICES`].
pub fn bake_map(
    chunks_x: u32,
    chunks_y: u32,
    chunks: &[ChunkBake<'_>],
) -> Result<LightmapArray, RenderError> {
    let expected = (chunks_x as usize).saturating_mul(chunks_y as usize);
    let mismatch = |actual: usize| RenderError::TextureSizeMismatch {
        width: chunks_x,
        height: chunks_y,
        expected,
        actual,
    };
    if chunks.len() != expected || expected == 0 {
        return Err(mismatch(chunks.len()));
    }
    if expected > MAX_LIGHTMAP_SLICES as usize {
        return Err(mismatch(MAX_LIGHTMAP_SLICES as usize));
    }

    let side = texels_per_cell(0)
        .and_then(|per| per.checked_mul(CHUNK_CELLS))
        .ok_or_else(|| mismatch(0))?;
    let stride = (side as usize)
        .checked_mul(side as usize)
        .ok_or_else(|| mismatch(0))?;
    let mut texels = Vec::with_capacity(stride.checked_mul(expected).ok_or_else(|| mismatch(0))?);

    // The chunks bake side by side (~150 ms of a map load in one thread)
    // and join in order.
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = chunks.len().div_ceil(threads).max(1);
    let plates: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = chunks
            .chunks(per_thread)
            .map(|run| {
                scope.spawn(move || {
                    run.iter()
                        .map(|chunk| bake_chunk(chunk.corners, chunk.shadow))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    for plate in plates {
        let plate = plate?;
        // `bake_chunk` at level 0 produces exactly `side * side`; the length
        // is re-checked rather than assumed, because a short slice would shift
        // every chunk after it and read as a scrambled map.
        if plate.texels().len() != stride {
            return Err(mismatch(plate.texels().len()));
        }
        texels.extend_from_slice(plate.texels());
    }

    Ok(LightmapArray {
        side,
        chunks: [chunks_x, chunks_y],
        texels,
    })
}

/// The most slices [`bake_map`] will produce.
///
/// **2,048 is a floor device's guaranteed `maxImageArrayLayers`.** The largest
/// retail map measured is 24 x 12 chunks = 288, so this is seven doublings of
/// headroom and still refuses a hostile dimension pair before anything is
/// allocated.
pub const MAX_LIGHTMAP_SLICES: u32 = 2048;

/// The fine shadow mask's side, texels: a 256-texel level-0 plate with an
/// 8-texel border each side.
pub const SHADOW_MASK_SIDE: usize = 272;

/// The fine shadow mask's row stride, bytes: one bit per texel (`0x22`).
pub const SHADOW_MASK_ROW_BYTES: usize = SHADOW_MASK_SIDE.div_ceil(8);

/// Decodes one block's tag-7 `data[len]` into the [`SHADOW_MASK_SIDE`]²
/// one-bit mask, [`SHADOW_MASK_ROW_BYTES`] a row, most significant bit first.
///
/// Each row is runs: the
/// first run is clear; a byte `n` emits `min(n, 254)` bits of the current
/// value, then flips it unless `n == 255` (a run longer than 254 continues).
/// The source carries over from row to row; a row whose runs do not sum to
/// exactly its width fails the block.
///
/// `None` where the client fails the block and zeroes the mask.
///
/// The consumer is the bake's per-cell pass: each
/// of a cell's 8x8 texels blends toward [`SHADOWED_FILL`] by the mask's 3x3
/// `[1 2 1] x [1 2 1]` sum around it (`out = ((16 - w) * out + w * fill) >> 4`).
/// See [`feather_map`].
#[must_use]
#[allow(clippy::integer_division, reason = "a bit index to its byte")]
pub fn decode_shadow_mask(data: &[u8]) -> Option<Vec<u8>> {
    let mut mask = vec![0_u8; SHADOW_MASK_ROW_BYTES * SHADOW_MASK_SIDE];
    let mut src = data.iter();
    for row in mask.as_chunks_mut::<SHADOW_MASK_ROW_BYTES>().0 {
        let mut written = 0_usize;
        let mut set = false;
        while written < SHADOW_MASK_SIDE {
            let &n = src.next()?;
            let run = usize::from(n.min(0xFE));
            if set {
                for bit in written..written.saturating_add(run).min(SHADOW_MASK_SIDE) {
                    if let Some(byte) = row.get_mut(bit / 8) {
                        *byte |= 0x80_u8 >> (bit % 8);
                    }
                }
            }
            written = written.saturating_add(run);
            if n != 0xFF {
                set = !set;
            }
        }
        if written != SHADOW_MASK_SIDE {
            return None;
        }
    }
    Some(mask)
}

/// The mask's border, texels: cell `(cx, cy)`'s top-left texel is mask texel
/// `(8 + 8 cx, 8 + 8 cy)`.
const SHADOW_MASK_BORDER: usize = 8;

/// Blends every slice of `array` toward [`SHADOWED_FILL`] by its chunk's fine
/// mask (`masks[i]` for slice `i`, `None`: left as baked): the per-cell pass,
/// which the level-0 kernel runs on each cell it
/// interpolates. Each texel's weight is the 3x3 `[1 2 1] x [1 2 1]` sum of the
/// mask bits around it, `0..=16`, and the texel becomes
/// `((16 - w) * texel + w * fill) >> 4`. A fill cell is left alone by the
/// client and unchanged here (its texels are the fill already).
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if `masks` is not one entry per slice
/// or a mask is not [`SHADOW_MASK_ROW_BYTES`] x [`SHADOW_MASK_SIDE`].
pub fn feather_map(array: &mut LightmapArray, masks: &[Option<&[u8]>]) -> Result<(), RenderError> {
    let side = array.side as usize;
    let slices = (array.chunks[0] as usize).saturating_mul(array.chunks[1] as usize);
    let mismatch = |actual: usize| RenderError::TextureSizeMismatch {
        width: array.chunks[0],
        height: array.chunks[1],
        expected: slices,
        actual,
    };
    if masks.len() != slices {
        return Err(mismatch(masks.len()));
    }
    if let Some(bad) = masks
        .iter()
        .flatten()
        .find(|mask| mask.len() != SHADOW_MASK_ROW_BYTES * SHADOW_MASK_SIDE)
    {
        return Err(mismatch(bad.len()));
    }
    let stride = side.saturating_mul(side);
    // The slices feather side by side; each touches only its own texels.
    let mut slices: Vec<(&mut [u8], Option<&[u8]>)> = array
        .texels
        .chunks_exact_mut(stride)
        .zip(masks.iter().copied())
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = slices.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for run in slices.chunks_mut(per_thread) {
            scope.spawn(move || {
                for (plate, mask) in run.iter_mut() {
                    if let Some(mask) = mask {
                        feather_slice(plate, mask, side);
                    }
                }
            });
        }
    });
    Ok(())
}

/// [`feather_map`] on one slice, `mask` already length-checked.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel indices inside the bordered mask (x, y ≥ 0, ± 1 within SHADOW_MASK_BORDER); 3 × 3 weights ≤ 16"
)]
fn feather_slice(plate: &mut [u8], mask: &[u8], side: usize) {
    let bit = |x: usize, y: usize| -> i32 {
        mask.get(y * SHADOW_MASK_ROW_BYTES + x / 8)
            .map_or(0, |&byte| i32::from((byte >> (7 - x % 8)) & 1))
    };
    let fill = i32::from(SHADOWED_FILL);
    for (y, row) in plate.chunks_exact_mut(side).enumerate() {
        let my = y + SHADOW_MASK_BORDER;
        for (x, texel) in row.iter_mut().enumerate() {
            let mx = x + SHADOW_MASK_BORDER;
            let line = |yy: usize| bit(mx - 1, yy) + 2 * bit(mx, yy) + bit(mx + 1, yy);
            let w = line(my - 1) + 2 * line(my) + line(my + 1);
            let blended = ((16 - w) * i32::from(*texel) + w * fill) >> 4;
            *texel = u8::try_from(blended.clamp(0, i32::from(u8::MAX))).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests;
