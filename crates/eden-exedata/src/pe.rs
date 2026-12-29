//! The container half: PE32 headers, sections, VA translation, relocations.
//!
//! A **view** over bytes the caller owns. Nothing here allocates except
//! [`PeImage::relocations_in`], and nothing here knows what a const table is —
//! that is [`crate::idiom`]'s job.
//!
//! # `object` stops at the container, and no `object` type escapes
//!
//! `object` 0.40 (`default-features = false, features = ["read_core", "pe"]`)
//! parses the DOS/NT headers, the section table
//! and the base-relocation blocks. **No `object` type appears in any `pub`
//! item below**, and every borrowed
//! slice returned carries the *caller's* lifetime `'a`, not `&self`'s — so a
//! [`crate::idiom::ConstTable`] keeps the executable buffer alive and nothing
//! else.
//!
//! # Two questions that look like one
//!
//! *Is this address inside the section?* and *do those bytes exist in the
//! file?* are different questions with different wrong answers: `SizeOfRawData`
//! is padded up to `FileAlignment` and so usually runs **past** `VirtualSize`,
//! while a `.bss`-shaped section declares virtual space with no raw data at
//! all. [`SectionInfo`] carries both extents and [`PeImage::read_va`]
//! distinguishes the two failures, because the extent
//! check has to ask both.
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** Whatever `object`'s `PeFile32::parse` accepts:
//!    a DOS header with a valid `e_lfanew`, a `PE\0\0` signature, a PE32
//!    optional header (magic `0x10b`) long enough to hold the data-directory
//!    count, and a section table that fits in the buffer. The smallest such
//!    file is a few hundred bytes of headers with no sections at all; an exact
//!    figure would be a number nobody measured, and the useful statement is
//!    that every one of those conditions is an `Err` rather than a panic.
//! 2. **Maximum allocation.** [`PeImage::parse`], [`PeImage::read_va`],
//!    [`PeImage::sections`] and [`PeImage::cstring_va`] allocate **zero**
//!    bytes — `sections()` is an iterator precisely so no `Vec` is ever sized
//!    from the file's `u16` `NumberOfSections`. [`PeImage::relocations_in`] is
//!    the one exception and is bounded twice: by the `.reloc` data directory's
//!    recorded size, and by that directory lying inside the buffer, which
//!    `object` checks before Eden sees a byte. [`Fixup`] is 8 bytes and a
//!    relocation entry is 2, so the ceiling is `reloc_dir_size / 2 * 8` —
//!    **four times the on-disk directory**, and quoting the on-disk figure
//!    would understate it by exactly that factor.
//!
//! 3. **Truncation / unknown version / invalid offset.** Every one is an
//!    `Err`, never a panic and never a short read. A truncated header, a
//!    PE32+ or non-PE file, and a section whose raw data runs past the end of
//!    the file are all rejected by [`PeImage::parse`]. A VA outside every
//!    section is [`PeError::Unmapped`]; a VA inside a section but past its raw
//!    data is [`PeError::NotInFile`], which is a *different* error on purpose,
//!    because those bytes are zero-filled at load and reading them out of the
//!    file would return the next section's contents.

use object::LittleEndian as LE;
use object::pe::{
    IMAGE_SCN_CNT_INITIALIZED_DATA, IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
    ImageSectionHeader,
};
use object::read::pe::{ImageNtHeaders, ImageOptionalHeader, PeFile32};

/// Why a PE read failed.
///
/// Every number a diagnostic needs is a named field rather than formatted into
/// a message, so a caller can report the range it wanted
/// without re-deriving it.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeError {
    /// The buffer is not a usable PE32 image. Carries `object`'s own text.
    #[error("not a usable PE32 image: {reason}")]
    Container {
        /// What the container reader objected to.
        reason: String,
    },
    /// A section's raw data runs past the end of the file.
    #[error(
        "section {index} raw data [{pointer_to_raw_data:#x}, {end:#x}) runs past \
         the end of the {file_len:#x}-byte file"
    )]
    SectionOutsideFile {
        /// Index of the offending section in the section table.
        index: u16,
        /// The section's `PointerToRawData`.
        pointer_to_raw_data: u32,
        /// One past the section's last raw byte.
        end: u64,
        /// The buffer the image was parsed from.
        file_len: u64,
    },
    /// `[va, va + len)` is inside no section's virtual extent.
    #[error("virtual address [{va:#x}, +{len:#x}) is in no section")]
    Unmapped {
        /// Start of the requested range.
        va: u64,
        /// Length of the requested range.
        len: u32,
    },
    /// `[va, va + len)` is inside a section but past its raw data.
    #[error(
        "virtual address [{va:#x}, +{len:#x}) is inside a section but past its \
         {raw_size:#x} bytes of raw data"
    )]
    NotInFile {
        /// Start of the requested range.
        va: u64,
        /// Length of the requested range.
        len: u32,
        /// The containing section's `SizeOfRawData`.
        raw_size: u32,
    },
    /// The base-relocation directory is malformed.
    #[error("the base relocation directory is malformed: {reason}")]
    Relocations {
        /// What the relocation walk objected to.
        reason: String,
    },
}

/// One base relocation, position-independently.
///
/// A fixup is recorded as an offset into the emitted blob plus a
/// **target RVA**, never a VA. A VA is only meaningful in the process the image
/// was written for; an RVA is re-resolvable by any consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixup {
    /// Byte offset of the fixed-up field from the start of the blob.
    pub blob_offset: u32,
    /// The RVA the field points at, once the image base is subtracted.
    pub target_rva: u32,
}

/// A `Copy` snapshot of one section header.
///
/// A snapshot rather than a borrow of `object`'s `ImageSectionHeader`, which is
/// the boundary conversion: one copy per
/// section on a ~10-section image, once per scan.
///
/// `writable` is a field rather than a filter because `MEM_WRITE` is a
/// **per-table** property — some arrays live in writable `.data` — so the
/// caller decides, and `pe` never encodes which sections are acceptable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionInfo {
    /// The raw 8-byte name, NUL-padded. Not decoded: a section name is
    /// arbitrary bytes, and turning it into a `str` is the caller's problem.
    pub name: [u8; 8],
    /// RVA of the section's first byte.
    pub virtual_address: u32,
    /// Size of the section once loaded.
    pub virtual_size: u32,
    /// Size of the section's bytes in the file, padded up to `FileAlignment`.
    pub raw_size: u32,
    /// `IMAGE_SCN_MEM_WRITE`.
    pub writable: bool,
    /// `IMAGE_SCN_CNT_INITIALIZED_DATA`.
    pub initialized_data: bool,
    /// `IMAGE_SCN_MEM_READ`.
    ///
    /// Beyond the six basic fields, and needed: the one
    /// *required* residency check is `READ | INITIALIZED_DATA`. `MEM_EXECUTE`
    /// is deliberately **not** here -- the only caller that needs it is the
    /// in-crate scanner, which takes `PeImage::code_sections` instead.
    pub readable: bool,
}

impl SectionInfo {
    /// The name with its NUL padding trimmed, if it is printable ASCII.
    ///
    /// `None` when it is not, so a hostile name cannot smuggle control
    /// characters into a diagnostic.
    #[must_use]
    pub fn name_str(&self) -> Option<&str> {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(8);
        let trimmed = self.name.get(..end)?;
        if trimmed.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            core::str::from_utf8(trimmed).ok()
        } else {
            None
        }
    }

    /// Is `[rva, rva + len)` inside this section's **virtual** extent?
    #[must_use]
    pub fn contains_rva(&self, rva: u32, len: u32) -> bool {
        rva.checked_sub(self.virtual_address)
            .and_then(|offset| offset.checked_add(len))
            .is_some_and(|end| end <= self.virtual_size)
    }

    /// Is `[rva, rva + len)` backed by bytes that exist in the file?
    ///
    /// Deliberately independent of [`contains_rva`](Self::contains_rva): raw
    /// data is padded up to `FileAlignment` and so usually extends *past*
    /// `virtual_size`, which makes "inside the section" and "present in the
    /// file" two different questions. Callers that need both ask both.
    #[must_use]
    pub fn has_raw_bytes(&self, rva: u32, len: u32) -> bool {
        rva.checked_sub(self.virtual_address)
            .and_then(|offset| offset.checked_add(len))
            .is_some_and(|end| end <= self.raw_size)
    }
}

/// A parsed PE32 image over bytes the caller owns.
///
/// The whole image must already be in memory (~10 MB
/// for the retail client, resident for the
/// duration of one parse). There is no streaming mode and no partial read —
/// [`crate::idiom`] sweeps every executable section byte by byte.
pub struct PeImage<'a> {
    bytes: &'a [u8],
    file: PeFile32<'a>,
    image_base: u64,
    size_of_image: u32,
}

impl core::fmt::Debug for PeImage<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Never the bytes: this is a 10 MB buffer, and a derived `Debug` would
        // put all of it into a `tracing` field.
        f.debug_struct("PeImage")
            .field("len", &self.bytes.len())
            .field("image_base", &self.image_base)
            .field("size_of_image", &self.size_of_image)
            .finish()
    }
}

/// A section reduced to what an address translation needs.
#[derive(Clone, Copy)]
struct Mapping {
    virtual_address: u32,
    virtual_size: u32,
    raw_size: u32,
    pointer_to_raw_data: u32,
}

impl<'a> PeImage<'a> {
    /// Parses the headers and validates the section table.
    ///
    /// Beyond what `object` checks, this rejects any section whose raw data
    /// runs past the end of the buffer, which is what lets every later read
    /// slice without re-deriving the file length.
    ///
    /// # Errors
    ///
    /// [`PeError::Container`] if the buffer is not a PE32 image;
    /// [`PeError::SectionOutsideFile`] if the section table describes bytes the
    /// file does not have.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PeError> {
        let file = PeFile32::parse(bytes).map_err(|e| PeError::Container {
            reason: e.to_string(),
        })?;
        let optional = file.nt_headers().optional_header();
        let image = Self {
            bytes,
            image_base: optional.image_base(),
            size_of_image: optional.size_of_image(),
            file,
        };

        let file_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        for (index, header) in image.headers().enumerate() {
            let raw_size = header.size_of_raw_data.get(LE);
            if raw_size == 0 {
                continue;
            }
            let pointer = header.pointer_to_raw_data.get(LE);
            let end = u64::from(pointer).saturating_add(u64::from(raw_size));
            if end > file_len {
                return Err(PeError::SectionOutsideFile {
                    index: u16::try_from(index).unwrap_or(u16::MAX),
                    pointer_to_raw_data: pointer,
                    end,
                    file_len,
                });
            }
        }
        Ok(image)
    }

    /// `ImageBase` from the optional header.
    #[must_use]
    pub fn image_base(&self) -> u64 {
        self.image_base
    }

    /// Would `va` land anywhere in the loaded image?
    ///
    /// A weaker test than [`section_for_va`](Self::section_for_va): it asks
    /// only whether the address is plausible as a pointer into this image,
    /// which is what the scanner needs to reject an immediate that merely
    /// happens to look like an array base.
    #[must_use]
    pub fn contains_va(&self, va: u64) -> bool {
        va.checked_sub(self.image_base)
            .is_some_and(|rva| rva < u64::from(self.size_of_image))
    }

    /// Every section, as a `Copy` snapshot.
    ///
    /// An iterator and not `&[SectionInfo]` on purpose: `NumberOfSections` is
    /// a `u16` from the file and therefore attacker-shaped, and a `Vec` sized
    /// from it is exactly the allocation this crate refuses to make.
    pub fn sections(&self) -> impl Iterator<Item = SectionInfo> + '_ {
        self.headers().map(|header| {
            let flags = header.characteristics.get(LE).0;
            SectionInfo {
                name: header.name,
                virtual_address: header.virtual_address.get(LE),
                virtual_size: header.virtual_size.get(LE),
                raw_size: header.size_of_raw_data.get(LE),
                writable: flags & IMAGE_SCN_MEM_WRITE.0 != 0,
                initialized_data: flags & IMAGE_SCN_CNT_INITIALIZED_DATA.0 != 0,
                readable: flags & IMAGE_SCN_MEM_READ.0 != 0,
            }
        })
    }

    /// The first section whose **virtual** extent contains `[va, va + len)`.
    ///
    /// Virtual, not raw: a caller that also needs the bytes to exist in the
    /// file asks [`SectionInfo::has_raw_bytes`], which is a separate question.
    #[must_use]
    pub fn section_for_va(&self, va: u64, len: u32) -> Option<SectionInfo> {
        let rva = self.rva_of(va)?;
        self.sections().find(|s| s.contains_rva(rva, len))
    }

    /// `len` bytes at virtual address `va`, borrowed from the caller's buffer.
    ///
    /// The primitive the whole crate exists to provide. The return lifetime is
    /// `'a` and not `&self`'s: the bytes belong to the buffer passed to
    /// [`parse`](Self::parse), and `PeImage` is only a view onto them.
    ///
    /// # Errors
    ///
    /// [`PeError::Unmapped`] if the range is inside no section — refused
    /// rather than guessed, because the wrong answer here reads plausible
    /// bytes from the wrong place. [`PeError::NotInFile`] if it is inside a
    /// section but past that section's raw data.
    pub fn read_va(&self, va: u64, len: u32) -> Result<&'a [u8], PeError> {
        let offset = self.offset_of(va, len)?;
        let end = offset.saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
        self.bytes
            .get(offset..end)
            .ok_or(PeError::Unmapped { va, len })
    }

    /// Bytes up to (not including) the first NUL at `va`, at most `limit`.
    ///
    /// Returns an empty slice when the address is unreadable, so a caller
    /// probing a maybe-string immediate — which is what the assertion-operand
    /// scan does, thousands of times per image — need not guard every call. A
    /// caller that needs the distinction translates the address itself first.
    ///
    /// The window is clamped to the end of the **file**, not the end of the
    /// section. A string with no NUL in
    /// `limit` bytes is returned truncated; `_printable`'s caller is what
    /// rejects it, not this.
    #[must_use]
    pub fn cstring_va(&self, va: u64, limit: u32) -> &'a [u8] {
        let Ok(offset) = self.offset_of(va, 1) else {
            return &[];
        };
        let end = offset
            .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
            .min(self.bytes.len());
        let Some(window) = self.bytes.get(offset..end) else {
            return &[];
        };
        match window.iter().position(|&b| b == 0) {
            Some(nul) => window.get(..nul).unwrap_or(&[]),
            None => window,
        }
    }

    /// A little-endian `u32` at a virtual address.
    ///
    /// # Errors
    ///
    /// As [`read_va`](Self::read_va).
    pub fn read_u32_va(&self, va: u64) -> Result<u32, PeError> {
        let raw = self.read_va(va, 4)?;
        let mut buf = [0u8; 4];
        buf.copy_from_slice(raw.get(..4).unwrap_or(&[0; 4]));
        Ok(u32::from_le_bytes(buf))
    }

    /// Base relocations whose target falls inside `[va, va + len)`.
    ///
    /// The **only** allocating method in this module. See the module docs for
    /// the bound: `reloc_dir_size / 2 * 8` bytes, four times the on-disk
    /// directory rather than equal to it.
    ///
    /// Relocations of type `IMAGE_REL_BASED_ABSOLUTE` (0) are padding and are
    /// dropped. A fixup whose own field cannot be
    /// read is skipped rather than fatal: it is by construction outside the
    /// range being asked about, since a field inside it is inside the blob.
    ///
    /// # Errors
    ///
    /// [`PeError::Relocations`] if the directory or one of its blocks is
    /// malformed.
    pub fn relocations_in(&self, va: u64, len: u32) -> Result<Vec<Fixup>, PeError> {
        let mut out = Vec::new();
        let Some(base_rva) = self.rva_of(va) else {
            return Ok(out);
        };
        let blocks = self
            .file
            .data_directories()
            .relocation_blocks(self.bytes, &self.file.section_table())
            .map_err(|e| PeError::Relocations {
                reason: e.to_string(),
            })?;
        let Some(mut blocks) = blocks else {
            return Ok(out);
        };
        while let Some(block) = blocks.next().map_err(|e| PeError::Relocations {
            reason: e.to_string(),
        })? {
            for reloc in block {
                if reloc.typ.0 == 0 {
                    continue; // IMAGE_REL_BASED_ABSOLUTE: padding, no fixup.
                }
                let Some(blob_offset) = reloc.virtual_address.checked_sub(base_rva) else {
                    continue;
                };
                if blob_offset >= len {
                    continue;
                }
                let field_va = self
                    .image_base
                    .wrapping_add(u64::from(reloc.virtual_address));
                let Ok(target_va) = self.read_u32_va(field_va) else {
                    continue;
                };
                out.push(Fixup {
                    blob_offset,
                    target_rva: u32::try_from(
                        u64::from(target_va).wrapping_sub(self.image_base) & 0xFFFF_FFFF,
                    )
                    .unwrap_or(u32::MAX),
                });
            }
        }
        Ok(out)
    }

    /// Executable sections as `(section VA, raw bytes)`.
    ///
    /// `pub(crate)` because it hands out `PointerToRawData`-derived bytes and
    /// the only caller that needs them is the instruction scanner. Note the
    /// slice is `SizeOfRawData` long, **not** `min(virtual_size, raw_size)`.
    pub(crate) fn code_sections(&self) -> impl Iterator<Item = (u64, &'a [u8])> + '_ {
        self.headers().filter_map(move |header| {
            if header.characteristics.get(LE).0 & IMAGE_SCN_MEM_EXECUTE.0 == 0 {
                return None;
            }
            let start = usize::try_from(header.pointer_to_raw_data.get(LE)).ok()?;
            let size = usize::try_from(header.size_of_raw_data.get(LE)).ok()?;
            let code = self.bytes.get(start..start.checked_add(size)?)?;
            if code.is_empty() {
                return None;
            }
            let sec_va = self
                .image_base
                .wrapping_add(u64::from(header.virtual_address.get(LE)));
            Some((sec_va, code))
        })
    }

    /// The file offset of `[va, va + len)`, or why there is not one.
    ///
    /// The two questions the module docs separate, asked in order: the range
    /// must be inside some section's **virtual** extent (else
    /// [`PeError::Unmapped`] — refused rather than guessed, because the wrong
    /// answer reads plausible bytes from the wrong place), and it must then be
    /// inside that section's **raw** data (else [`PeError::NotInFile`]).
    fn offset_of(&self, va: u64, len: u32) -> Result<usize, PeError> {
        let rva = self.rva_of(va).ok_or(PeError::Unmapped { va, len })?;
        let m = self
            .mappings()
            .find(|m| {
                rva.checked_sub(m.virtual_address)
                    .and_then(|off| off.checked_add(len))
                    .is_some_and(|end| end <= m.virtual_size)
            })
            .ok_or(PeError::Unmapped { va, len })?;
        let offset_in_section = rva.wrapping_sub(m.virtual_address);
        let backed = offset_in_section
            .checked_add(len)
            .is_some_and(|end| end <= m.raw_size);
        if !backed {
            return Err(PeError::NotInFile {
                va,
                len,
                raw_size: m.raw_size,
            });
        }
        let file_offset = m
            .pointer_to_raw_data
            .checked_add(offset_in_section)
            .ok_or(PeError::Unmapped { va, len })?;
        Ok(usize::try_from(file_offset).unwrap_or(usize::MAX))
    }

    fn rva_of(&self, va: u64) -> Option<u32> {
        u32::try_from(va.checked_sub(self.image_base)?).ok()
    }

    fn mappings(&self) -> impl Iterator<Item = Mapping> + '_ {
        self.headers().map(|header| Mapping {
            virtual_address: header.virtual_address.get(LE),
            virtual_size: header.virtual_size.get(LE),
            raw_size: header.size_of_raw_data.get(LE),
            pointer_to_raw_data: header.pointer_to_raw_data.get(LE),
        })
    }

    fn headers(&self) -> impl Iterator<Item = &'a ImageSectionHeader> + '_ {
        self.file.section_table().iter()
    }
}
