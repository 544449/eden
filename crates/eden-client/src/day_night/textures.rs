//! The sky's four textures, made by code.
//!
//! | texture | size | red | green | blue | alpha |
//! |---|---|---|---|---|---|
//! | [`SkyTexture::Clouds`] | 1024 x 1024 | cumulus | altostratus | cirrus | thin air |
//! | [`SkyTexture::CloudVariants`] | 1024 x 1024 | stratus | altocumulus | lenticular | cumulonimbus |
//! | [`SkyTexture::Stars`] | 2048 x 2048 | Milky Way | Milky Way | Milky Way | 0 |
//! | [`SkyTexture::Aurora`] | 2048 x 512 | near curtain, low | near, high | far curtain, low | far, high |
//!
//! All are plain numbers (no sRGB curve), one mip level. The clouds repeat in both
//! directions, the aurora around the horizon only; the Milky Way fills the disc in
//! the square (the dome seen from below), the corners stay 0.
//!
//! The source stores blue first; here red is first, so [`FAMILY_CHANNELS`]
//! differs from its table by the same swap.
//!
//! Source: GWToolbox++ `Windows/GwForever/SkyTextures.cpp` (MIT).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::integer_division,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "texel arithmetic on fixed image sizes of at most 2048 a side; the source's names"
)]

mod aurora;
mod clouds;
mod stars;

/// The cloud families a sky is mixed from.
pub const CLOUD_FAMILIES: usize = 7;

/// Each family's `(sheet, channel)`: sheet 0 is [`SkyTexture::Clouds`], 1 is
/// [`SkyTexture::CloudVariants`]. In order: cumulus, cirrus, stratus,
/// altocumulus, lenticular, cumulonimbus, altostratus.
pub const FAMILY_CHANNELS: [(usize, usize); CLOUD_FAMILIES] =
    [(0, 0), (0, 2), (1, 0), (1, 1), (1, 2), (1, 3), (0, 1)];

/// The side of a [`CloudMass`] sheet.
const MASS_SIZE: usize = 256;

/// One RGBA8 image, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Texels a row.
    pub width: usize,
    /// Rows.
    pub height: usize,
    /// `4 * width * height` bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// An all-zero image.
    fn blank(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; 4 * width * height],
        }
    }
}

/// One of the four textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyTexture {
    /// Cumulus, altostratus, cirrus.
    Clouds,
    /// The other four families.
    CloudVariants,
    /// The night dome: the Milky Way.
    Stars,
    /// The northern lights' two curtains.
    Aurora,
}

impl SkyTexture {
    /// All four, in the order of their discriminants.
    pub const ALL: [Self; 4] = [Self::Clouds, Self::CloudVariants, Self::Stars, Self::Aurora];

    /// `(width, height)`.
    #[must_use]
    pub const fn size(self) -> (usize, usize) {
        match self {
            Self::Clouds | Self::CloudVariants => (1024, 1024),
            Self::Stars => (2048, 2048),
            Self::Aurora => (2048, 512),
        }
    }

    /// Makes the texture: seconds of work, so never on the frame's thread.
    #[must_use]
    pub fn bake(self) -> Image {
        self.bake_sized(self.size())
    }

    /// [`Self::bake`] at another size (powers of two; the first three square).
    fn bake_sized(self, (width, height): (usize, usize)) -> Image {
        let mut image = Image::blank(width, height);
        match self {
            Self::Clouds => clouds::bake(&mut image, false),
            Self::CloudVariants => clouds::bake(&mut image, true),
            Self::Stars => stars::bake(&mut image),
            Self::Aurora => aurora::bake(&mut image),
        }
        image
    }
}

/// The two cloud textures averaged down to 256 x 256, read on the CPU for the
/// light that comes through the clouds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudMass {
    sheets: [Vec<u8>; 2],
}

impl CloudMass {
    /// The averages of [`SkyTexture::Clouds`] and [`SkyTexture::CloudVariants`];
    /// `None` when an image is not a square of a multiple of 256.
    #[must_use]
    pub fn new(clouds: &Image, variants: &Image) -> Option<Self> {
        Some(Self {
            sheets: [shrink(clouds)?, shrink(variants)?],
        })
    }

    /// The cloud mass at `(u, v)` (repeating, bilinear): each family's
    /// texel, 0 to 1, times its weight, summed.
    #[must_use]
    pub fn sample(&self, families: &[f32; CLOUD_FAMILIES], u: f32, v: f32) -> f32 {
        let x = u * MASS_SIZE as f32 - 0.5;
        let y = v * MASS_SIZE as f32 - 0.5;
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (s, t) = (x - i as f32, y - j as f32);
        let mut mass = 0.0;
        for (&weight, (sheet, channel)) in families.iter().zip(FAMILY_CHANNELS) {
            if weight <= 0.0 {
                continue;
            }
            let read = |a: i32, b: i32| {
                let row = wrap(b, MASS_SIZE as i32) as usize;
                let column = wrap(a, MASS_SIZE as i32) as usize;
                f32::from(self.sheets[sheet][4 * (row * MASS_SIZE + column) + channel]) / 255.0
            };
            mass += weight
                * lerp(
                    lerp(read(i, j), read(i + 1, j), s),
                    lerp(read(i, j + 1), read(i + 1, j + 1), s),
                    t,
                );
        }
        mass
    }
}

/// `image` averaged to [`MASS_SIZE`] squared, rounded down.
fn shrink(image: &Image) -> Option<Vec<u8>> {
    let ratio = image.width / MASS_SIZE;
    if ratio == 0
        || image.width != ratio * MASS_SIZE
        || image.height != image.width
        || image.rgba.len() != 4 * image.width * image.height
    {
        return None;
    }
    let mut out = Vec::with_capacity(4 * MASS_SIZE * MASS_SIZE);
    for y in 0..MASS_SIZE {
        for x in 0..MASS_SIZE {
            for channel in 0..4 {
                let mut sum = 0;
                for n in 0..ratio {
                    let row = (y * ratio + n) * image.width;
                    for m in 0..ratio {
                        sum += usize::from(image.rgba[4 * (row + x * ratio + m) + channel]);
                    }
                }
                out.push((sum / (ratio * ratio)) as u8);
            }
        }
    }
    Some(out)
}

/// 0 to 1 as a byte, rounded.
fn pack(value: f32) -> u8 {
    (255.0 * value.clamp(0.0, 1.0) + 0.5) as u8
}

fn square(value: f32) -> f32 {
    value * value
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + t * (b - a)
}

/// `value` modulo `count`, never negative.
fn wrap(value: i32, count: i32) -> i32 {
    value.rem_euclid(count)
}

/// The bakers' integer hash.
fn scramble(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^ (value >> 16)
}

/// The hash's top 24 bits as 0 to 1 (1 excluded).
fn to_unit(value: u32) -> f32 {
    (value >> 8) as f32 / 16_777_216.0
}

#[cfg(test)]
mod tests;
