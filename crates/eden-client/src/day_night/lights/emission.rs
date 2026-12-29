//! How strongly a texture shines, and in which hue: 8 x 8 samples of its
//! largest level, taken once.
//!
//! Source: GWToolbox++ `Windows/GwForever/TextureEmission.cpp` (MIT). It
//! reads a block's two end colours, not its texels, and so does this.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel addresses in a texture of at most 1024 a side; the reads are checked"
)]

use super::{Rgb, peak};
use crate::SceneTexture;
use crate::scene::geometry::TextureBlocks;

/// Samples a side.
const SIDE: usize = 8;
/// All samples.
const SAMPLES: f32 = 64.0;
/// The sides a texture that is measured may have.
const SIDES: std::ops::RangeInclusive<usize> = 4..=1024;
/// A sample this dark says nothing about the hue.
const DARK: f32 = 0.03;

/// The texels of a texture's largest level.
#[derive(Clone, Copy, Debug)]
pub enum Texels<'a> {
    /// Red, green, blue, alpha, a byte each.
    Rgba(&'a [u8]),
    /// Blocks of 4 x 4 texels.
    Blocks(TextureBlocks, &'a [u8]),
}

impl Texels<'_> {
    /// Sample `(x, y)` of the 8 x 8: its colour and its alpha. `None` past
    /// the end of the data.
    fn sample(self, [width, height]: [usize; 2], x: usize, y: usize) -> Option<(Rgb, f32)> {
        let at = |across: usize, down: usize| {
            (
                (2 * x + 1) * across / (2 * SIDE),
                (2 * y + 1) * down / (2 * SIDE),
            )
        };
        match self {
            Self::Rgba(bytes) => {
                let (column, row) = at(width, height);
                let start = (row * width + column) * 4;
                let texel = *bytes.get(start..)?.first_chunk::<4>()?;
                let [red, green, blue, alpha] = texel.map(|v| f32::from(v) / 255.0);
                Some(([red, green, blue], alpha))
            }
            Self::Blocks(kind, bytes) => {
                let (column, row) = at(width / 4, height / 4);
                let index = row * width.div_ceil(4) + column;
                let (alpha, colours) = if kind == TextureBlocks::Bc1 {
                    (1.0, bytes.get(index * 8..)?.first_chunk::<4>()?)
                } else {
                    let block = bytes.get(index * 16..)?.first_chunk::<16>()?;
                    let alpha = block.first_chunk::<8>()?;
                    (block_alpha(kind, *alpha), block.get(8..)?.first_chunk()?)
                };
                let [low, high, next_low, next_high] = *colours;
                let ends = [[low, high], [next_low, next_high]].map(u16::from_le_bytes);
                let colour = ends.map(|end| {
                    [
                        f32::from((end >> 11) & 31) / 62.0,
                        f32::from((end >> 5) & 63) / 126.0,
                        f32::from(end & 31) / 62.0,
                    ]
                });
                let [first, second] = colour;
                Some((eden_math::v3::add(first, second), alpha))
            }
        }
    }
}

/// A block's alpha: the mean of its texels or of its two ends.
fn block_alpha(kind: TextureBlocks, bytes: [u8; 8]) -> f32 {
    match kind {
        TextureBlocks::Bc1 => 1.0,
        TextureBlocks::Bc2 => {
            let total: u16 = bytes
                .iter()
                .map(|&b| u16::from(b & 15) + u16::from(b >> 4))
                .sum();
            f32::from(total) / 240.0
        }
        TextureBlocks::Bc3 => {
            let [first, second, ..] = bytes;
            (f32::from(first) + f32::from(second)) / 510.0
        }
    }
}

/// What a texture gives off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextureSample {
    /// The mean colour.
    pub mean: Rgb,
    /// The mean colour, the bright texels counting for more.
    pub bright: Rgb,
    /// How much of the texture is bright: the bright texels' sum.
    pub bright_weight: f32,
    /// How bright the bright texels are, `0..=1`. The clear ones between them
    /// do not dim it.
    pub lit_strength: f32,
}

/// The sums of one [`TextureSample`].
#[derive(Default)]
struct Sums {
    total: Rgb,
    bright: Rgb,
    bright_weight: f32,
    lit: f32,
    lit_squared: f32,
}

impl Sums {
    /// Adds a sample that counts as `count` of the [`SAMPLES`].
    fn add(&mut self, colour: Rgb, alpha: f32, count: f32) {
        let add = |sum: &mut Rgb, share: f32| {
            *sum = eden_math::v3::add(*sum, colour.map(|v| v * share));
        };
        add(&mut self.total, alpha * count);
        let weight = alpha * peak(colour);
        self.lit += weight * count;
        self.lit_squared += weight * weight * count;
        if weight > DARK {
            add(&mut self.bright, weight * count);
            self.bright_weight += weight * count;
        }
    }

    fn finish(self) -> TextureSample {
        let over = |sum: f32, weight: f32| if weight > 0.0 { sum / weight } else { 0.0 };
        TextureSample {
            mean: self.total.map(|v| v / SAMPLES),
            bright: self.bright.map(|v| over(v, self.bright_weight)),
            bright_weight: self.bright_weight,
            lit_strength: over(self.lit_squared, self.lit),
        }
    }
}

/// A texture's two samples. Many models keep a gloss mask in the alpha, so it
/// only counts where the draw blends or tests with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Emission {
    by_alpha: TextureSample,
    opaque: TextureSample,
}

impl Emission {
    /// Measures `texels` of a texture of `size` (across, down); `None` for a
    /// size under 4 or over 1024, or too little data.
    #[must_use]
    pub fn measure(texels: Texels<'_>, size: [usize; 2]) -> Option<Self> {
        if !size.iter().all(|side| SIDES.contains(side)) {
            return None;
        }
        let (mut by_alpha, mut opaque) = (Sums::default(), Sums::default());
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (colour, alpha) = texels.sample(size, x, y)?;
                by_alpha.add(colour, alpha, 1.0);
                opaque.add(colour, 1.0, 1.0);
            }
        }
        Some(Self {
            by_alpha: by_alpha.finish(),
            opaque: opaque.finish(),
        })
    }

    /// Measures what a mesh shows of a texture `width` across, `rgba` its
    /// texels: at `places` on it, each with the area it stands for. `None`
    /// without an area or a texel.
    ///
    /// OURS: the source measures whole textures. A character's holds all it
    /// wears, and only a small part of it is the glove that glows.
    #[must_use]
    pub fn of_mesh(rgba: &[u8], width: usize, places: &[([f32; 2], f32)]) -> Option<Self> {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a share of a texture's side"
        )]
        let texel = |share: f32, side: usize| {
            ((share.rem_euclid(1.0) * side as f32) as usize).min(side.saturating_sub(1))
        };
        let (texels, _) = rgba.as_chunks::<4>();
        let height = texels.len().checked_div(width)?;
        let area: f32 = places.iter().map(|&(_, area)| area).sum();
        if height == 0 || area <= 0.0 {
            return None;
        }
        let (mut by_alpha, mut opaque) = (Sums::default(), Sums::default());
        for &([u, v], share) in places {
            let at = texels.get(texel(v, height) * width + texel(u, width))?;
            let [red, green, blue, alpha] = at.map(|v| f32::from(v) / 255.0);
            let count = SAMPLES * share / area;
            by_alpha.add([red, green, blue], alpha, count);
            opaque.add([red, green, blue], 1.0, count);
        }
        Some(Self {
            by_alpha: by_alpha.finish(),
            opaque: opaque.finish(),
        })
    }

    /// Measures a loaded texture.
    #[must_use]
    pub fn of(texture: &SceneTexture) -> Option<Self> {
        let size = [texture.width(), texture.height()]
            .map(|side| usize::try_from(side).unwrap_or(usize::MAX));
        match texture.blocks() {
            Some((kind, levels)) => Self::measure(Texels::Blocks(kind, levels.first()?), size),
            None => Self::measure(Texels::Rgba(texture.pixels()), size),
        }
    }

    /// The sample for a draw that uses the texture's alpha, or does not
    /// ([`super::DrawKind::uses_alpha`]).
    #[must_use]
    pub const fn sample(&self, uses_alpha: bool) -> TextureSample {
        if uses_alpha {
            self.by_alpha
        } else {
            self.opaque
        }
    }
}
