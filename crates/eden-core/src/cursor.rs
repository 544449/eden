//! The bounded cursor every Eden parser reads untrusted bytes through.
//!
//! There is no zero-copy `records::<N>` reader (a byte slice as a slice of fixed-size arrays):
//! there is no safe, stable way to do that cast on this toolchain short of `unsafe`.
//!
//! # The five parser questions
//!
//! Every parser module answers these. For the cursor itself, which every other parser is built on:
//!
//! 1. **Minimum valid input.** The empty slice. `Cursor::new(&[])` is
//!    well-formed; `is_empty()` is `true`; every read on it fails with
//!    `Truncated`. There is no minimum size to construct a cursor.
//! 2. **Maximum allocation.** None, ever. The cursor never allocates: it
//!    borrows the caller's buffer (`take`, `array`) or copies a handful of
//!    stack bytes into a scalar. [`Cursor::bounded_count`] exists precisely
//!    so a *caller* can validate an input-derived count before sizing an
//!    allocation with it.
//! 3. **Truncation.** Any read that would run past the end of the buffer
//!    returns `Err` with [`CursorErrorKind::Truncated`] instead of reading,
//!    panicking, or wrapping. A failed read never advances the position.
//! 4. **Unknown version.** Not applicable to the cursor. It has no concept of
//!    a format version; a parser reads a version field with the ordinary
//!    scalar methods and decides what "supported" means one layer up. The
//!    cursor (and every parser
//!    built on it) does not even log that decision, let alone make it.
//! 5. **Invalid offset.** [`Cursor::window`] and [`Cursor::at`] validate
//!    `offset` — and `offset + len` for `window` — against the buffer length
//!    with checked arithmetic before constructing anything, so an offset that
//!    would overflow `usize` when added to a base is rejected as
//!    [`CursorErrorKind::BadWindow`] rather than panicking or wrapping.

use std::fmt;

/// A bounds-checked read head over a borrowed byte slice.
///
/// Never panics, never uses `unsafe`, never allocates. Every read returns
/// `Result`; there is no infallible accessor and no `unwrap`-shaped escape.
/// All multi-byte integers are little-endian, matching the retail client
/// and the archive; methods are named `_le` so the day a big-endian field
/// appears, its absence is a visible decision rather than an assumption.
///
/// `Debug` is hand-written to show `pos`/`len` only, not the buffer's
/// contents: a cursor can be sitting over a 64 MiB asset or an unredacted
/// portal packet, and a derived `Debug` would make `tracing::debug!(?cursor)`
/// dump every byte of it.
///
/// [`Cursor::window`] and [`Cursor::at`] take offsets **absolute to the
/// buffer**, ignoring [`Cursor::position`] — unlike every other method here,
/// which reads relative to the current position.
#[derive(Clone)]
pub struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl fmt::Debug for Cursor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cursor")
            .field("pos", &self.pos)
            .field("len", &self.buf.len())
            .finish()
    }
}

impl<'a> Cursor<'a> {
    /// Wraps `buf` with the read position at the start.
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// Current read position, in bytes from the start of the buffer.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// Bytes left to read.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        // `pos` only ever advances up to `buf.len()` (every method that
        // moves it validates that first), so this cannot actually saturate;
        // `saturating_sub` is used anyway so the invariant is enforced by the
        // type of operation rather than merely believed.
        self.buf.len().saturating_sub(self.pos)
    }

    /// Whether every byte has been consumed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.pos == self.buf.len()
    }

    /// Validates that `n` more bytes are available, returning the position
    /// reading them would leave the cursor at. Every fallible read funnels
    /// through this: it is the one place bounds are checked and the one
    /// place `CursorErrorKind::Truncated` is constructed.
    fn require(&self, n: usize) -> Result<usize, CursorError> {
        self.pos
            .checked_add(n)
            .filter(|&end| end <= self.buf.len())
            .ok_or_else(|| CursorError {
                at: to_u32(self.pos),
                kind: CursorErrorKind::Truncated {
                    required: to_u32(n),
                    available: to_u32(self.remaining()),
                },
            })
    }

    /// Borrows the next `n` bytes and advances past them, or fails leaving
    /// the position unchanged.
    ///
    /// Lifetime `'a`, not `&self`: a parser can hold onto the borrow (a
    /// texture's mip range, a chunk's raw bytes) while the cursor itself
    /// keeps moving, with no copy.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than `n` bytes remain.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], CursorError> {
        let end = self.require(n)?;
        let (_, rest) = self.buf.split_at(self.pos);
        let (slice, _) = rest.split_at(n);
        self.pos = end;
        Ok(slice)
    }

    /// Borrows the next `N` bytes as a fixed-size array and advances past
    /// them. The building block every scalar reader is defined in terms of.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than `N` bytes remain.
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], CursorError> {
        let end = self.require(N)?;
        let (_, rest) = self.buf.split_at(self.pos);
        let (slice, _) = rest.split_at(N);
        self.pos = end;
        let mut out = [0u8; N];
        out.copy_from_slice(slice); // slice.len() == N by construction above.
        Ok(out)
    }

    /// Reads one byte.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if no byte remains.
    pub fn u8(&mut self) -> Result<u8, CursorError> {
        self.array::<1>().map(u8::from_le_bytes)
    }

    /// Reads one signed byte.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if no byte remains.
    pub fn i8(&mut self) -> Result<i8, CursorError> {
        self.array::<1>().map(i8::from_le_bytes)
    }

    /// Reads a little-endian `u16`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 2 bytes remain.
    pub fn u16_le(&mut self) -> Result<u16, CursorError> {
        self.array::<2>().map(u16::from_le_bytes)
    }

    /// Reads a little-endian `i16`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 2 bytes remain.
    pub fn i16_le(&mut self) -> Result<i16, CursorError> {
        self.array::<2>().map(i16::from_le_bytes)
    }

    /// Reads a little-endian `u32`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 4 bytes remain.
    pub fn u32_le(&mut self) -> Result<u32, CursorError> {
        self.array::<4>().map(u32::from_le_bytes)
    }

    /// Reads a little-endian `i32`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 4 bytes remain.
    pub fn i32_le(&mut self) -> Result<i32, CursorError> {
        self.array::<4>().map(i32::from_le_bytes)
    }

    /// Reads a little-endian `u64`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 8 bytes remain.
    pub fn u64_le(&mut self) -> Result<u64, CursorError> {
        self.array::<8>().map(u64::from_le_bytes)
    }

    /// Reads a little-endian `i64`.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 8 bytes remain.
    pub fn i64_le(&mut self) -> Result<i64, CursorError> {
        self.array::<8>().map(i64::from_le_bytes)
    }

    /// Reads a little-endian `f32`. No NaN/infinity filtering: retail data is
    /// what it is, and sanitising here would hide a real behavioural
    /// difference. Callers that need a finite value check for one themselves.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 4 bytes remain.
    pub fn f32_le(&mut self) -> Result<f32, CursorError> {
        self.array::<4>().map(f32::from_le_bytes)
    }

    /// Checks that the next 4 bytes equal `expect`, and advances past them.
    /// On mismatch the position is left unchanged, matching every other
    /// fallible read's contract.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than 4 bytes remain, or
    /// [`CursorErrorKind::BadTag`] if they do not equal `expect`.
    pub fn tag(&mut self, expect: &[u8; 4]) -> Result<(), CursorError> {
        let saved = self.pos;
        let found = self.array::<4>()?;
        if &found == expect {
            Ok(())
        } else {
            self.pos = saved;
            Err(CursorError {
                at: to_u32(saved),
                kind: CursorErrorKind::BadTag {
                    expected: *expect,
                    found,
                },
            })
        }
    }

    /// Advances past `n` bytes without returning them.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::Truncated`] if fewer than `n` bytes remain.
    pub fn skip(&mut self, n: usize) -> Result<(), CursorError> {
        self.pos = self.require(n)?;
        Ok(())
    }

    /// A fresh cursor over `buf[offset .. offset + len]`, sharing `'a`.
    ///
    /// Used for chunk dispatch: a chunk parser given a `window` cannot read
    /// past its own chunk even if an inner length field lies about it,
    /// because there is nothing beyond the window to read.
    ///
    /// `offset + len` is validated with checked arithmetic before anything is
    /// constructed, so an offset that would overflow `usize` fails cleanly
    /// as `BadWindow` rather than wrapping.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::BadWindow`] if `offset + len` overflows or
    /// falls outside the buffer.
    pub fn window(&self, offset: usize, len: usize) -> Result<Self, CursorError> {
        let buf_len = self.buf.len();
        let end = offset.checked_add(len).filter(|&end| end <= buf_len);
        let Some(_) = end else {
            return Err(CursorError {
                at: to_u32(self.pos),
                kind: CursorErrorKind::BadWindow {
                    offset: to_u32(offset),
                    len: to_u32(len),
                    buf_len: to_u32(buf_len),
                },
            });
        };
        let (_, rest) = self.buf.split_at(offset);
        let (slice, _) = rest.split_at(len);
        Ok(Self { buf: slice, pos: 0 })
    }

    /// A cursor over everything from `offset` to the end of the buffer.
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::BadWindow`] if `offset` falls outside the
    /// buffer.
    pub fn at(&self, offset: usize) -> Result<Self, CursorError> {
        let buf_len = self.buf.len();
        if offset > buf_len {
            return Err(CursorError {
                at: to_u32(self.pos),
                kind: CursorErrorKind::BadWindow {
                    offset: to_u32(offset),
                    len: 0,
                    buf_len: to_u32(buf_len),
                },
            });
        }
        let (_, rest) = self.buf.split_at(offset);
        Ok(Self { buf: rest, pos: 0 })
    }

    /// Validates a length field read from the input *before* it is used to
    /// size an allocation, returning `count` itself — the element count, not
    /// a byte count — once `count * stride` is known to fit.
    ///
    /// The cursor cannot stop a parser from writing
    /// `Vec::with_capacity(count)` directly; this is the check every parser
    /// that allocates from an input-derived count must call first, so that a
    /// hostile `count` is rejected against what the buffer can actually
    /// contain rather than trusted outright.
    ///
    /// `stride` must be non-zero: a zero-size record bounds nothing (any
    /// `count`, including `usize::MAX`, multiplies out to zero bytes and
    /// would otherwise pass), so `stride == 0` is unconditionally rejected
    /// rather than treated as "no records to place."
    ///
    /// # Errors
    ///
    /// Returns [`CursorErrorKind::ImplausibleCount`] if `stride` is zero, or
    /// if `count * stride` overflows or exceeds the bytes remaining.
    pub fn bounded_count(&self, count: usize, stride: usize) -> Result<usize, CursorError> {
        let fits = stride != 0
            && count
                .checked_mul(stride)
                .is_some_and(|bytes| bytes <= self.remaining());
        if fits {
            Ok(count)
        } else {
            Err(CursorError {
                at: to_u32(self.pos),
                kind: CursorErrorKind::ImplausibleCount {
                    count: to_u32(count),
                    stride: to_u32(stride),
                    available: to_u32(self.remaining()),
                },
            })
        }
    }
}

/// Saturating cast to `u32`, used for the small set of counters carried in
/// [`CursorError`]. Every current caller reads asset-scoped buffers far under
/// 4 GiB (`MAX_ASSET_BYTES`), so
/// saturation is a defensive bound, not a real code path.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Why a [`Cursor`] read failed.
///
/// Every number a diagnostic needs is a **named field**, readable without
/// first knowing which variant is held — `required` and `available` are
/// required to be structural rather than
/// formatted into a message string, and this is that requirement taken
/// literally.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CursorErrorKind {
    /// Fewer bytes remained than the read needed.
    #[error("truncated: need {required}, have {available}")]
    Truncated {
        /// Bytes the read needed.
        required: u32,
        /// Bytes actually left in the buffer.
        available: u32,
    },
    /// A `window`/`at` offset or length falls outside the buffer, or
    /// `offset + len` would overflow `usize`.
    #[error("bad window: offset {offset}, len {len}, buffer is {buf_len} bytes")]
    BadWindow {
        /// Requested start offset.
        offset: u32,
        /// Requested window length (`0` for `at`).
        len: u32,
        /// Length of the buffer the offset was validated against.
        buf_len: u32,
    },
    /// An input-derived record count would size an allocation implausibly:
    /// `count * stride` does not fit in what remains of the buffer.
    #[error("implausible count: {count} records of {stride} bytes, {available} available")]
    ImplausibleCount {
        /// The count read from input.
        count: u32,
        /// Bytes per record.
        stride: u32,
        /// Bytes actually left in the buffer.
        available: u32,
    },
    /// A fixed 4-byte tag did not match what the format requires.
    #[error("bad tag: expected {expected:02x?}, found {found:02x?}")]
    BadTag {
        /// The tag the format requires.
        expected: [u8; 4],
        /// The tag actually present.
        found: [u8; 4],
    },
}

/// A [`Cursor`] read failure.
///
/// Allocation-free by construction: no `String`, no `format!`, no `Box`.
/// Constructing one on an error path costs a few register writes, so parsers
/// may return it freely from validation-heavy code.
///
/// `#[non_exhaustive]`: both fields are public and there is no constructor,
/// so without this a downstream crate could build one by struct literal,
/// which would make adding a field (a `context: &'static str`, say) a
/// breaking change instead of an additive one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("at offset {at:#x}: {kind}")]
#[non_exhaustive]
pub struct CursorError {
    /// Byte offset within the buffer being read where the failure occurred.
    ///
    /// `u32`, not `usize`: no single payload a cursor parses can exceed
    /// `MAX_ASSET_BYTES` (63 MiB),
    /// so 32 bits is sufficient and keeps the error small. If a position ever
    /// did exceed `u32::MAX` it saturates rather than wrapping (see
    /// `to_u32`).
    pub at: u32,
    /// What went wrong, with the numbers to explain it.
    pub kind: CursorErrorKind,
}

#[cfg(test)]
mod tests;
