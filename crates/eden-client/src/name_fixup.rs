//! The character name fix-up: the client's clean-up of a typed character
//! name, used by [`CharacterName::matches_typed`].
//!
//! The client's character name fix-up, in place on UTF-16 units:
//!
//! - whitespace (`0x20`, `0x09`–`0x0d`) is dropped at both ends, and each
//!   inner run becomes one `0x20`;
//! - each word's first unit is upper-cased and the rest
//!   lower-cased. Both are **ASCII only** (`a`–`z` ∓ `0x20`) and other units
//!   pass through unchanged, so this matches the client exactly;
//! - it returns `0x1b` when fewer than 2 non-space units remain, else 0.
//!
//! The delete dialog ignores the status and compares
//! the fixed-up text with the name exactly.
//!
//! It takes and returns no [`CharacterName`], so it is not a route out of the
//! type. All test names are synthetic.
//!
//! [`CharacterName`]: super::CharacterName
//! [`CharacterName::matches_typed`]: super::CharacterName::matches_typed

/// The character name fix-up's return value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FixupStatus {
    /// 0: at least two units.
    Ok,
    /// `0x1b`: fewer than two units.
    TooShort,
}

fn is_space(u: u16) -> bool {
    u == 0x20 || (0x09..=0x0d).contains(&u)
}

fn to_upper(u: u16) -> u16 {
    if (0x61..=0x7a).contains(&u) {
        u & !0x20
    } else {
        u
    }
}

fn to_lower(u: u16) -> u16 {
    if (0x41..=0x5a).contains(&u) {
        u | 0x20
    } else {
        u
    }
}

/// Fixes `name` up in place, as the client does.
pub(super) fn fix_up_name(name: &mut Vec<u16>) -> FixupStatus {
    let mut out = 0;
    let mut count = 0_usize;
    let mut at_word_start = true;
    let mut i = 0;
    while let Some(&u) = name.get(i) {
        i = i.saturating_add(1);
        if is_space(u) {
            at_word_start = true;
            continue;
        }
        let cased = if at_word_start {
            if out != 0 {
                // One space between words, never leading.
                if let Some(slot) = name.get_mut(out) {
                    *slot = 0x20;
                }
                out = out.saturating_add(1);
            }
            to_upper(u)
        } else {
            to_lower(u)
        };
        at_word_start = false;
        if let Some(slot) = name.get_mut(out) {
            *slot = cased;
        }
        out = out.saturating_add(1);
        count = count.saturating_add(1);
    }
    name.truncate(out);
    if count < 2 {
        FixupStatus::TooShort
    } else {
        FixupStatus::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(s: &str) -> (String, FixupStatus) {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        let st = fix_up_name(&mut v);
        (String::from_utf16_lossy(&v), st)
    }

    #[test]
    fn trims_collapses_and_word_cases() {
        assert_eq!(
            fixed("  aB \t  cD  "),
            ("Ab Cd".to_owned(), FixupStatus::Ok)
        );
        assert_eq!(
            fixed("sYNTH\n\ralpha"),
            ("Synth Alpha".to_owned(), FixupStatus::Ok)
        );
        assert_eq!(
            fixed("already Fine"),
            ("Already Fine".to_owned(), FixupStatus::Ok)
        );
    }

    #[test]
    fn fewer_than_two_units_is_too_short() {
        assert_eq!(fixed("x"), ("X".to_owned(), FixupStatus::TooShort));
        assert_eq!(fixed(""), (String::new(), FixupStatus::TooShort));
        assert_eq!(fixed("   \t "), (String::new(), FixupStatus::TooShort));
        assert_eq!(
            fixed(" a b "),
            ("A B".to_owned(), FixupStatus::Ok),
            "spaces do not count"
        );
    }

    #[test]
    fn case_mapping_is_ascii_only() {
        // test `a`–`z` / `A`–`Z` only.
        assert_eq!(
            fixed("éCOLE ÉTÉ"),
            ("école ÉtÉ".to_owned(), FixupStatus::Ok)
        );
    }
}
