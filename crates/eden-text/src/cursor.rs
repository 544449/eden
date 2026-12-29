//! `u16`-unit read head over `eden-core`'s byte-oriented [`Cursor`].
//!
//! The encoding is a sequence of UTF-16 code units; the shared cursor reads
//! bytes. This is the whole bridge: a thin wrapper that reads `u16_le` and
//! reports positions as **unit indices**.
//!
//! Two deliberate choices:
//!
//! - It wraps [`Cursor`] rather than re-implementing bounds checking, so the
//!   one audited bounds check in the workspace stays the only one.
//! - It uses only `u16_le` and `position`. It never calls
//!   `Cursor::window` or `Cursor::at`, whose offsets are **buffer-absolute and
//!   ignore `position()`** — a trap this module simply stays out of rather than
//!   working around.
//!
//! Odd-length input is rejected at construction, so `bytes / 2` is exact
//! everywhere below and a unit index can never disagree with a byte offset.

use eden_core::cursor::Cursor;

use crate::error::{EncStrError, Production};

/// A bounds-checked read head over a sequence of UTF-16 code units.
///
/// Every read checks bounds *before* dereferencing. GWCA's
/// `EncStr_ValidateSingleWord` does `c = *data++;` and only then
/// `return (data < term);`, and its `EncStr_ValidateWord` looks ahead with no
/// check at all — both read out of bounds on a truncated buffer.
/// That class of bug is unrepresentable here.
#[derive(Debug)]
pub(crate) struct UnitCursor<'a> {
    inner: Cursor<'a>,
    /// Total units in the buffer — the end, as an index.
    len: usize,
}

impl<'a> UnitCursor<'a> {
    /// Wraps `bytes`, which must be a whole number of code units.
    ///
    /// # Errors
    ///
    /// [`EncStrError::OddByteLength`] if `bytes.len()` is odd.
    #[expect(
        clippy::integer_division,
        reason = "the odd case returns above, so bytes.len() / 2 is exact"
    )]
    pub(crate) fn new(bytes: &'a [u8]) -> Result<Self, EncStrError> {
        if !bytes.len().is_multiple_of(2) {
            return Err(EncStrError::OddByteLength { len: bytes.len() });
        }
        Ok(Self {
            inner: Cursor::new(bytes),
            len: bytes.len() / 2,
        })
    }

    /// Current position, as an index into the unit sequence.
    #[expect(
        clippy::integer_division,
        reason = "the buffer length is even and the position only ever advances \
                  by 2, so this never truncates"
    )]
    pub(crate) fn index(&self) -> usize {
        self.inner.position() / 2
    }

    /// Total number of units — the end, as an index.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Reads the unit at the current position **without advancing**.
    ///
    /// # Errors
    ///
    /// [`EncStrError::UnexpectedEnd`] if no unit remains. `while_parsing` names
    /// the production the caller is standing at.
    pub(crate) fn peek(&self, while_parsing: Production) -> Result<u16, EncStrError> {
        let mut probe = self.inner.clone();
        probe.u16_le().map_err(|_| EncStrError::UnexpectedEnd {
            at: self.index(),
            while_parsing,
        })
    }

    /// Reads the unit at the current position and advances past it.
    ///
    /// # Errors
    ///
    /// [`EncStrError::UnexpectedEnd`] if no unit remains.
    pub(crate) fn read(&mut self, while_parsing: Production) -> Result<u16, EncStrError> {
        let at = self.index();
        self.inner
            .u16_le()
            .map_err(|_| EncStrError::UnexpectedEnd { at, while_parsing })
    }
}

#[cfg(test)]
mod tests {
    use super::UnitCursor;
    use crate::error::{EncStrError, Production};
    use crate::test_support::le_bytes;

    #[test]
    fn odd_length_input_is_rejected_before_any_read() {
        let err = UnitCursor::new(&[0x01, 0x02, 0x03]).unwrap_err();
        assert_eq!(err, EncStrError::OddByteLength { len: 3 });
    }

    #[test]
    fn empty_input_has_no_units_and_reads_report_unexpected_end() {
        let cur = UnitCursor::new(&[]).expect("even length");
        assert_eq!(cur.len(), 0);
        assert_eq!(cur.index(), 0);
        assert_eq!(
            cur.peek(Production::Segment).unwrap_err(),
            EncStrError::UnexpectedEnd {
                at: 0,
                while_parsing: Production::Segment,
            }
        );
    }

    #[test]
    fn units_are_read_little_endian_and_index_counts_units_not_bytes() {
        let bytes = le_bytes(&[0x0101, 0xABCD, 0x0000]);
        let mut cur = UnitCursor::new(&bytes).expect("even length");
        assert_eq!(cur.len(), 3);

        assert_eq!(cur.index(), 0);
        assert_eq!(cur.read(Production::ValueChain).unwrap(), 0x0101);
        assert_eq!(cur.index(), 1, "index advances by one unit, not two bytes");
        assert_eq!(cur.read(Production::ValueChain).unwrap(), 0xABCD);
        assert_eq!(cur.index(), 2);
        assert_eq!(cur.read(Production::ValueChain).unwrap(), 0x0000);
        assert_eq!(cur.index(), 3, "the cursor now sits exactly at term");
    }

    #[test]
    fn peek_does_not_advance_and_read_does() {
        let bytes = le_bytes(&[0x0102, 0x0000]);
        let mut cur = UnitCursor::new(&bytes).expect("even length");
        assert_eq!(cur.peek(Production::Segment).unwrap(), 0x0102);
        assert_eq!(cur.peek(Production::Segment).unwrap(), 0x0102);
        assert_eq!(cur.index(), 0, "peek must not consume");
        assert_eq!(cur.read(Production::Segment).unwrap(), 0x0102);
        assert_eq!(cur.index(), 1);
    }

    #[test]
    fn reading_past_the_end_reports_the_index_it_stopped_at() {
        let bytes = le_bytes(&[0x0101, 0x0102]);
        let mut cur = UnitCursor::new(&bytes).expect("even length");
        cur.read(Production::ValueChain).unwrap();
        cur.read(Production::ValueChain).unwrap();
        let err = cur.read(Production::LiteralRun).unwrap_err();
        assert_eq!(
            err,
            EncStrError::UnexpectedEnd {
                at: 2,
                while_parsing: Production::LiteralRun,
            },
            "the failing index is where the parser stood, i.e. term"
        );
        assert_eq!(cur.index(), 2, "a failed read must not advance");
    }
}
