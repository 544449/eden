//! The launcher's art, read at runtime from the user's game executable
//! (nothing shipped, nothing committed), as unpacked DXT1 blocks
//! for `eden_ui::canvas::dxt1` (this crate has no drawing edge).
//!
//! # What the executable holds
//!
//! An image def is a record `{u32 w, u32 h, u32 packedLen, u32 ptr, u32 rawLen}`
//! whose packed bytes unpack to DXT1, `rawLen = w·h/2`. There are five such
//! defs: 460×136 (the logo), 512×360 (the zh-TW full-window art), 512×84, 80×64
//! (the publisher logo) and 16×16 (the folder icon).
//!
//! # How they are found
//!
//! **By value, not by address** (addresses move every build): a def is any
//! 4-aligned 20-byte record in an initialised-data section whose `w` and `h`
//! are multiples of 4 in `4..=`[`MAX_SIDE`], whose `rawLen` is exactly
//! `w·h/2`, whose `packedLen` is in `1..=rawLen`, and whose `ptr` names
//! `packedLen` bytes present in the file. An image is taken only when
//! exactly one def has its size ([`ArtError::Ambiguous`] otherwise): a
//! coincidence is refused, not guessed.
//!
//! # Bounds
//!
//! - Minimum valid input: a PE32 image (`eden_exedata::pe::PeImage`).
//! - Maximum allocation: one `rawLen`, at most [`MAX_SIDE`]²/2 = 512 KiB,
//!   checked before the unpack (which caps again, `eden_store::MAX_UNPACKED`).
//! - Truncation (`ptr` past the raw data), an oversized or non-DXT1 shape:
//!   the record is not a def; a packed stream that does not decode:
//!   [`ArtError::Unpack`].

use eden_exedata::pe::PeImage;

/// The largest side a def may have (the client's largest is 512).
pub const MAX_SIDE: u32 = 1024;

/// The dialog logo's size.
pub const LOGO_SIZE: (u32, u32) = (460, 136);
/// The folder icon's size.
pub const FOLDER_SIZE: (u32, u32) = (16, 16);
/// The choose-folder shadows' size: a 512×84 band of white bars with drop
/// shadows.
pub const SHADOWS_SIZE: (u32, u32) = (512, 84);

/// One image def found in the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageDef {
    /// Where the def is (a virtual address).
    pub at: u64,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// `packedLen`.
    pub packed_len: u32,
    /// `ptr` (a virtual address).
    pub ptr: u32,
    /// `rawLen` (= `w·h/2`).
    pub raw_len: u32,
}

/// One image, unpacked: `w × h` as DXT1 blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dxt1 {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// `w·h/2` bytes of DXT1 blocks.
    pub blocks: Vec<u8>,
}

/// Why an image was not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArtError {
    /// Not a usable PE32 image.
    #[error("Gw.exe does not read as a PE32 image: {reason}")]
    NotAnImage {
        /// The reader's reason.
        reason: String,
    },
    /// No def has that size.
    #[error("no {w}x{h} image in Gw.exe")]
    Missing {
        /// Width.
        w: u32,
        /// Height.
        h: u32,
    },
    /// More than one def has that size.
    #[error("{count} images of {w}x{h} in Gw.exe; none is taken")]
    Ambiguous {
        /// Width.
        w: u32,
        /// Height.
        h: u32,
        /// How many.
        count: usize,
    },
    /// The packed bytes did not unpack.
    #[error("the {w}x{h} image does not unpack: {reason}")]
    Unpack {
        /// Width.
        w: u32,
        /// Height.
        h: u32,
        /// The codec's reason.
        reason: String,
    },
}

/// A def's record as read, if it is one (module docs).
fn def_at(pe: &PeImage<'_>, at: u64, record: &[u8]) -> Option<ImageDef> {
    let word = |i: usize| -> Option<u32> {
        let bytes = record.get(i.checked_mul(4)?..i.checked_mul(4)?.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let (w, h, packed_len, ptr, raw_len) = (word(0)?, word(1)?, word(2)?, word(3)?, word(4)?);
    let side = |s: u32| (4..=MAX_SIDE).contains(&s) && s.trailing_zeros() >= 2;
    if !side(w) || !side(h) {
        return None;
    }
    if w.checked_mul(h)?.checked_div(2)? != raw_len || packed_len == 0 || packed_len > raw_len {
        return None;
    }
    pe.read_va(u64::from(ptr), packed_len).ok()?;
    Some(ImageDef {
        at,
        w,
        h,
        packed_len,
        ptr,
        raw_len,
    })
}

/// Every def in `pe`'s initialised-data sections, in address order.
pub fn find_defs(pe: &PeImage<'_>) -> Vec<ImageDef> {
    let mut found = Vec::new();
    for section in pe.sections() {
        if !section.initialized_data || !section.readable {
            continue;
        }
        let len = section.virtual_size.min(section.raw_size);
        let base = pe
            .image_base()
            .saturating_add(u64::from(section.virtual_address));
        let Ok(bytes) = pe.read_va(base, len) else {
            continue;
        };
        let mut offset = 0usize;
        while let Some(record) = offset
            .checked_add(20)
            .and_then(|end| bytes.get(offset..end))
        {
            let at = base.saturating_add(u64::try_from(offset).unwrap_or(u64::MAX));
            if let Some(def) = def_at(pe, at, record) {
                found.push(def);
            }
            offset = offset.saturating_add(4);
        }
    }
    found
}

/// The one def of size `(w, h)`.
///
/// # Errors
///
/// [`ArtError::Missing`], [`ArtError::Ambiguous`].
pub fn the_def(defs: &[ImageDef], (w, h): (u32, u32)) -> Result<ImageDef, ArtError> {
    let mut sized = defs.iter().filter(|d| d.w == w && d.h == h);
    match (sized.next(), sized.count()) {
        (None, _) => Err(ArtError::Missing { w, h }),
        (Some(def), 0) => Ok(*def),
        (Some(_), more) => Err(ArtError::Ambiguous {
            w,
            h,
            count: more.saturating_add(1),
        }),
    }
}

/// `def`'s image, unpacked (through `eden_store`).
///
/// # Errors
///
/// [`ArtError::Unpack`] (a `ptr` that no longer reads is one too).
pub fn unpack(pe: &PeImage<'_>, def: &ImageDef) -> Result<Dxt1, ArtError> {
    let fail = |reason: String| ArtError::Unpack {
        w: def.w,
        h: def.h,
        reason,
    };
    let packed = pe
        .read_va(u64::from(def.ptr), def.packed_len)
        .map_err(|e| fail(e.to_string()))?;
    let raw_len = usize::try_from(def.raw_len).map_err(|e| fail(e.to_string()))?;
    let blocks = eden_store::unpack_cmp(packed, raw_len).map_err(|e| fail(e.to_string()))?;
    Ok(Dxt1 {
        w: def.w,
        h: def.h,
        blocks,
    })
}

/// The launcher's images from `exe` (the file's bytes): the logo, the folder
/// icon and the choose-folder shadows, each read on its own, so one
/// missing leaves the others.
///
/// # Errors
///
/// [`ArtError::NotAnImage`] when `exe` is not a PE32 image.
pub fn launcher_art(exe: &[u8]) -> Result<LauncherArt, ArtError> {
    let pe = PeImage::parse(exe).map_err(|e| ArtError::NotAnImage {
        reason: e.to_string(),
    })?;
    let defs = find_defs(&pe);
    let image = |size| the_def(&defs, size).and_then(|def| unpack(&pe, &def));
    Ok(LauncherArt {
        logo: image(LOGO_SIZE),
        folder: image(FOLDER_SIZE),
        shadows: image(SHADOWS_SIZE),
    })
}

/// The launcher's images, each read or why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherArt {
    /// The dialog logo ([`LOGO_SIZE`]).
    pub logo: Result<Dxt1, ArtError>,
    /// The folder icon ([`FOLDER_SIZE`]).
    pub folder: Result<Dxt1, ArtError>,
    /// The choose-folder shadows
    /// ([`SHADOWS_SIZE`]).
    pub shadows: Result<Dxt1, ArtError>,
}

#[cfg(test)]
mod tests;
