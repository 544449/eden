//! A bounds-checked read head over one executable section's bytes.
//!
//! The searches read at computed offsets many times per byte of the section, and every one of
//! those offsets is derived from the file. **No indexing operator appears anywhere in `idiom`**,
//! so a mistake in a search is a `None` and never a panic.
//!
//! `eden_core::Cursor` is the sequential form and is the right tool for a format walked front to
//! back. A search jumps backwards and forwards, so it wants absolute reads instead of a position.

/// One executable section's raw bytes, read only through checked accessors.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Code<'a> {
    bytes: &'a [u8],
}

impl<'a> Code<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub(crate) const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// The byte at `at`, or `None` past the end.
    pub(crate) fn u8(&self, at: usize) -> Option<u8> {
        self.bytes.get(at).copied()
    }

    /// A little-endian `u32` at `at`, or `None` if fewer than four bytes
    /// remain.
    pub(crate) fn u32(&self, at: usize) -> Option<u32> {
        let end = at.checked_add(4)?;
        let raw = self.bytes.get(at..end)?;
        let mut buf = [0u8; 4];
        buf.copy_from_slice(raw);
        Some(u32::from_le_bytes(buf))
    }

    /// A little-endian `i8` at `at`.
    pub(crate) fn i8(&self, at: usize) -> Option<i8> {
        #[allow(
            clippy::cast_possible_wrap,
            reason = "a jump displacement is a signed byte; this is the reinterpretation, not a lossy cast"
        )]
        self.u8(at).map(|b| b as i8)
    }

    /// A little-endian `i32` at `at`.
    pub(crate) fn i32(&self, at: usize) -> Option<i32> {
        #[allow(
            clippy::cast_possible_wrap,
            reason = "a near-jump displacement is a signed dword; this is the reinterpretation"
        )]
        self.u32(at).map(|v| v as i32)
    }

    /// Does the byte at `at` equal `want`? `false` past the end.
    pub(crate) fn is(&self, at: usize, want: u8) -> bool {
        self.u8(at) == Some(want)
    }
}
