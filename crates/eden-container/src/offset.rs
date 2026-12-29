//! [`ContainerOffset`]: a byte position inside the container's blob heap.
//!
//! Eden-original; no reference-project provenance.
//!
//! A retail archive holds 4,204,800,512 bytes against a `2^32`
//! ceiling of 4,294,967,296 — **97.9% of the way there**, in a game still
//! shipping content. The failure mode of a `u32` offset is not an error: it is
//! a silent wraparound that reads the wrong asset and checksums correctly
//! against it.
//!
//! So this type exists to make the narrowing *visible*, and it is deliberately
//! awkward in exactly one direction:
//!
//! - **There is no `From<u32>` and no `From<usize>`.** A 32-bit value becoming
//!   an offset must say so — `ContainerOffset::new(u64::from(x))` — because
//!   the whole class of bug here begins with a `u32` silently becoming
//!   an offset.
//! - **Narrowing is [`TryFrom`], returning `Result`.** `as` is never used on
//!   the inner value; `clippy::cast_possible_truncation` is a workspace lint
//!   and CI runs clippy with `-D warnings`, so that is enforced mechanically
//!   rather than by review.
//! - **Arithmetic is checked.** `clippy::arithmetic_side_effects` forbids bare
//!   `+` on integers in this workspace, and the helpers here are the only way
//!   to move an offset.
//!
//! `eden-container` and not `eden-core`, because a container offset has exactly one consumer
//! by design. The crate graph forbids `eden-client -> eden-container`
//! precisely so slot indices and extents never reach application code; putting
//! the type in L0 would put a physical-placement type in scope in
//! `eden-client`, `eden-render`, `eden-portal` and `eden-math`. **Move
//! trigger:** if `eden-store` ever needs to name an offset in a signature, the
//! type moves to `eden-core`, and only then.

use std::fmt;

/// A byte position within the container: within a segment file, or a total
/// byte count of one.
///
/// Always `u64` on disk and in memory, including *segment-relative* offsets
/// that would fit in `u32` at the current 1 GiB segment size. That argument is
/// refused on purpose: segment size is an unfixed tuning
/// parameter, so a `u32` segment-relative offset would
/// turn a performance knob into a correctness cliff.
///
/// Per-asset *lengths* are not offsets and stay `u32` — `MAX_ASSET_BYTES`
/// bounds them at 63 MiB.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ContainerOffset(u64);

impl ContainerOffset {
    /// The start of a segment file.
    pub const ZERO: Self = Self(0);

    /// Wraps a `u64` byte position.
    ///
    /// The **only** constructor. Taking `u64` and nothing narrower is what
    /// makes a `u32` reaching this type a visible `u64::from` at the call
    /// site.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The wrapped byte position, for serialisation and for `seek`/`pread`
    /// call sites, both of which take `u64`.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Advances by `bytes`, or `None` on overflow.
    ///
    /// Overflowing a `u64` byte offset is not reachable from any real file,
    /// which is exactly why it must not be a bare `+`: the unreachable case is
    /// where a wraparound would be silent.
    #[must_use]
    pub const fn checked_add(self, bytes: u64) -> Option<Self> {
        match self.0.checked_add(bytes) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }

    /// Advances by a `usize` byte count (a buffer length), or `None` on
    /// overflow or on a `usize` that does not fit `u64`.
    #[must_use]
    pub fn checked_add_len(self, bytes: usize) -> Option<Self> {
        u64::try_from(bytes).ok().and_then(|n| self.checked_add(n))
    }

    /// Distance from `earlier` to `self`, or `None` if `self` is behind it.
    #[must_use]
    pub const fn checked_sub(self, earlier: Self) -> Option<u64> {
        self.0.checked_sub(earlier.0)
    }
}

/// A [`ContainerOffset`] would not fit the target type.
///
/// The whole point: this is a `Result`, never a truncating cast. On
/// a 64-bit target — the only kind `eden-container` builds for, see the
/// crate-root assertion — the `usize` conversion cannot actually fail, and it
/// is still fallible so that the day it can, it says so.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("container offset {offset:#x} does not fit a {target}")]
pub struct OffsetTooLarge {
    /// The offset that did not fit.
    pub offset: u64,
    /// The type it was being narrowed to.
    pub target: &'static str,
}

impl TryFrom<ContainerOffset> for usize {
    type Error = OffsetTooLarge;

    fn try_from(value: ContainerOffset) -> Result<Self, Self::Error> {
        Self::try_from(value.0).map_err(|_| OffsetTooLarge {
            offset: value.0,
            target: "usize",
        })
    }
}

impl fmt::Display for ContainerOffset {
    /// `0x` followed by lowercase, unpadded hex. Offsets are read against a
    /// hex dump; decimal would be the wrong default here even though
    /// `SourceKey` renders decimal (split deliberately).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

impl fmt::Debug for ContainerOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContainerOffset({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::{ContainerOffset, OffsetTooLarge};

    /// The value this is about: one byte past the 32-bit ceiling.
    const PAST_4GIB: u64 = 0x1_0000_0001;

    #[test]
    fn checked_add_reports_overflow_instead_of_wrapping() {
        assert_eq!(ContainerOffset::new(u64::MAX).checked_add(1), None);
        assert_eq!(
            ContainerOffset::new(0xFFFF_FFFF).checked_add(1),
            Some(ContainerOffset::new(0x1_0000_0000)),
            "crossing the 32-bit boundary is an ordinary add, not a special case"
        );
    }

    #[test]
    fn checked_add_len_rejects_a_length_that_does_not_fit_u64() {
        // Vacuous on a 64-bit target (usize::MAX == u64::MAX) and written so
        // it stays correct if that ever stops being true.
        let off = ContainerOffset::new(0);
        assert_eq!(off.checked_add_len(16), Some(ContainerOffset::new(16)));
        assert_eq!(ContainerOffset::new(u64::MAX).checked_add_len(1), None);
    }

    #[test]
    fn checked_sub_reports_a_backwards_distance_instead_of_wrapping() {
        let a = ContainerOffset::new(0x1_0000_0000);
        let b = ContainerOffset::new(0x10);
        assert_eq!(a.checked_sub(b), Some(0xFFFF_FFF0));
        assert_eq!(b.checked_sub(a), None);
    }

    #[test]
    fn offset_too_large_names_the_offset_and_the_target() {
        let err = OffsetTooLarge {
            offset: PAST_4GIB,
            target: "u32",
        };
        assert_eq!(
            err.to_string(),
            "container offset 0x100000001 does not fit a u32"
        );
    }

    #[test]
    fn display_is_hex() {
        assert_eq!(
            ContainerOffset::new(0x1_0000_0000).to_string(),
            "0x100000000"
        );
        assert_eq!(
            format!("{:?}", ContainerOffset::new(0x20)),
            "ContainerOffset(0x20)"
        );
    }
}
