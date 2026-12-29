//! The English character-name check, as the client applies it for name mode 2
//! with `min 3`, `max 19`.
//!
//! **It lives in `eden-ui` because it reads the player's typed units**.
//! Its outputs are bits and counts — the failed rules, the vacant count, a
//! per-unit "bad" mask for the edit box — and it neither allocates text nor
//! logs.
//!
//! Per unit, with the previous unit's class starting as *space*:
//!
//! | Unit | Class | Allowed after (the previous class, a digit counting as *other*) |
//! |---|---|---|
//! | `A`–`Z` | 8 | *other* or *space* (`3`) |
//! | `a`–`z` | 4 | *other*, *lower* or *upper* (`0xd`) |
//! | space | 2 | anything but *space* (`~2`) |
//! | `0`–`9` | `0x10` | never |
//! | any other | 1 | never |
//!
//! A refused letter or space keeps its class with `0x400` set, and every
//! refused unit is replaced by `#` in the client's output copy (here: its bit
//! in [`BadUnits`]). Then: empty → `2`; else longer than `max` → `1` (and the
//! units past `max` are marked); shorter than `min` → `2`; any *other* or any
//! refused letter or space → `0x10`; any digit → `0x20`; a trailing space →
//! `0x10` (and the last unit is marked). The vacant count is `max − length`,
//! floored at 0: spaces count.

/// Mode 2's minimum length.
pub const MIN_LEN: usize = 3;
/// Mode 2's maximum length: units past it fail rule `1`.
pub const MAX_LEN: usize = 19;
/// The client's name buffer (`0x21` units with the terminator); see
/// [`READ_UNITS`].
pub const MAX_UNITS: usize = 0x21;
/// The units it holds: all but the terminator. The rest are not checked.
pub const READ_UNITS: usize = MAX_UNITS - 1;

/// Failure bits.
pub mod fail {
    /// Longer than the maximum (spaces count).
    pub const TOO_LONG: u32 = 0x1;
    /// Shorter than the minimum, or empty.
    pub const TOO_SHORT: u32 = 0x2;
    /// A letter or space where it may not be, a trailing space, or any unit
    /// that is not a letter, space or digit.
    pub const CHARSET: u32 = 0x10;
    /// A digit.
    pub const DIGIT: u32 = 0x20;
}

/// Unit classes (the client's bits).
mod class {
    pub(super) const OTHER: u32 = 0x1;
    pub(super) const SPACE: u32 = 0x2;
    pub(super) const LOWER: u32 = 0x4;
    pub(super) const UPPER: u32 = 0x8;
    pub(super) const DIGIT: u32 = 0x10;
    /// Set on a letter or space refused in its position.
    pub(super) const REFUSED: u32 = 0x400;
}

/// Which units the client would have replaced with `#`: bit `i` for unit `i`
/// (at most [`READ_UNITS`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BadUnits(u64);

impl BadUnits {
    /// Whether unit `i` is bad.
    pub const fn is_bad(self, i: usize) -> bool {
        i < 64 && self.0 & (1 << i) != 0
    }

    /// How many units are bad.
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    fn mark(&mut self, i: usize) {
        if i < 64 {
            self.0 |= 1 << i;
        }
    }
}

/// The result of a check: failure bits, the vacant count and the bad units.
/// No text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NameCheck {
    /// [`fail`] bits; 0 is valid.
    pub failed: u32,
    /// `max − length`, floored at 0.
    pub vacant: usize,
    /// The units the edit box marks.
    pub bad: BadUnits,
}

impl NameCheck {
    /// No failure bit: Create may be enabled.
    pub const fn valid(&self) -> bool {
        self.failed == 0
    }
}

/// The check of `units` (the edit's typed UTF-16 units, no terminator).
pub fn validate_english(units: &[u16], min: usize, max: usize) -> NameCheck {
    let units = units.get(..units.len().min(READ_UNITS)).unwrap_or(units);
    let mut bad = BadUnits::default();
    let mut all = 0_u32;
    let mut prev = class::SPACE;
    for (i, &u) in units.iter().enumerate() {
        let (cls, allowed) = match u {
            0x41..=0x5a => (class::UPPER, class::OTHER | class::SPACE),
            0x61..=0x7a => (class::LOWER, class::OTHER | class::LOWER | class::UPPER),
            0x20 => (class::SPACE, !class::SPACE),
            0x30..=0x39 => (class::DIGIT, 0),
            _ => (class::OTHER, 0),
        };
        // A digit before counts as *other*.
        let before = if prev == class::DIGIT {
            class::OTHER
        } else {
            prev
        };
        let now = if allowed & before != 0 {
            cls
        } else {
            bad.mark(i);
            // A refused letter or space carries the refusal bit.
            if allowed == 0 {
                cls
            } else {
                cls | class::REFUSED
            }
        };
        all |= now;
        prev = now;
    }
    let len = units.len();
    let mut failed = 0;
    if len < min {
        failed |= fail::TOO_SHORT;
    }
    if len > 0 {
        if len > max {
            failed |= fail::TOO_LONG;
            for i in max..len {
                bad.mark(i);
            }
        }
        if all & (class::OTHER | class::REFUSED) != 0 {
            failed |= fail::CHARSET;
        }
        if all & class::DIGIT != 0 {
            failed |= fail::DIGIT;
        }
        if prev & class::SPACE != 0 {
            failed |= fail::CHARSET;
            bad.mark(len.saturating_sub(1));
        }
    }
    NameCheck {
        failed,
        vacant: max.saturating_sub(len),
        bad,
    }
}

/// Mode 2's check ([`MIN_LEN`], [`MAX_LEN`]).
pub fn validate_character_name(units: &[u16]) -> NameCheck {
    validate_english(units, MIN_LEN, MAX_LEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn check(s: &str) -> NameCheck {
        validate_character_name(&units(s))
    }

    /// The plan's vectors, each with its failure bits (synthetic names only).
    #[test]
    fn the_english_rules_fail_the_right_bits() {
        let cases: &[(&str, u32)] = &[
            ("Ab Cd", 0),
            ("Abc", 0),
            ("ab", fail::CHARSET | fail::TOO_SHORT),
            ("abc", fail::CHARSET),
            ("ABC", fail::CHARSET),
            ("AB", fail::CHARSET | fail::TOO_SHORT),
            (" Abc", fail::CHARSET),
            ("Ab  Cd", fail::CHARSET),
            ("Abc ", fail::CHARSET),
            ("Ab1", fail::DIGIT),
            ("Ab1c", fail::DIGIT),
            ("Abcdefghijklmnopqrs", 0),
            ("Abcdefghijklmnopqrst", fail::TOO_LONG),
            ("Ab", fail::TOO_SHORT),
            ("", fail::TOO_SHORT),
            ("Ab-Cd", fail::CHARSET),
            ("Ab\u{e9}c", fail::CHARSET),
        ];
        for &(s, want) in cases {
            assert_eq!(check(s).failed, want, "{s:?}");
            assert_eq!(check(s).valid(), want == 0, "{s:?}");
        }
    }

    #[test]
    fn the_vacant_count_counts_spaces_and_floors_at_zero() {
        assert_eq!(check("Ab Cd").vacant, 14);
        assert_eq!(check("").vacant, 19);
        assert_eq!(check("Abcdefghijklmnopqrs").vacant, 0);
        assert_eq!(check("Abcdefghijklmnopqrstuv").vacant, 0);
    }

    /// The bad mask marks exactly the units the client turns into `#`.
    #[test]
    fn the_bad_mask_marks_exactly_the_offending_units() {
        let marked = |s: &str| -> Vec<usize> {
            let c = check(s);
            (0..s.encode_utf16().count())
                .filter(|&i| c.bad.is_bad(i))
                .collect()
        };
        assert_eq!(marked("Ab Cd"), Vec::<usize>::new());
        assert_eq!(marked("aBc"), vec![0, 1], "a lower start, an inner capital");
        assert_eq!(marked("Ab  Cd"), vec![3]);
        assert_eq!(marked("Abc "), vec![3], "the trailing space");
        assert_eq!(marked("A1b"), vec![1]);
        assert_eq!(marked("Ab-Cd"), vec![2]);
        assert_eq!(
            marked("Abcdefghijklmnopqrstuv"),
            vec![19, 20, 21],
            "past the maximum"
        );
        assert_eq!(check("aBc").bad.count(), 2);
    }

    /// At most the 32 units the client's 33-unit buffer holds are read.
    #[test]
    fn only_the_buffer_is_checked() {
        let long: Vec<u16> = std::iter::once(u16::from(b'A'))
            .chain(std::iter::repeat_n(u16::from(b'b'), 99))
            .collect();
        let c = validate_character_name(&long);
        assert_eq!(c.failed, fail::TOO_LONG);
        assert_eq!(
            c.bad.count(),
            u32::try_from(READ_UNITS - MAX_LEN).unwrap_or(0)
        );
        assert!(c.bad.is_bad(READ_UNITS - 1) && !c.bad.is_bad(READ_UNITS));
    }

    /// A terminator-less full buffer is unreachable from the edit: the
    /// string copy always terminates within `0x21`, so 33
    /// typed units are read as 32 and the digit is still reported.
    #[test]
    fn a_full_edit_still_reaches_a_terminator() {
        let name = |n: usize| -> Vec<u16> {
            "A1".encode_utf16()
                .chain(std::iter::repeat_n(u16::from(b'b'), n - 2))
                .collect()
        };
        for n in [MAX_UNITS, READ_UNITS] {
            assert_eq!(
                validate_character_name(&name(n)).failed,
                fail::TOO_LONG | fail::DIGIT,
                "{n}"
            );
        }
    }
}
