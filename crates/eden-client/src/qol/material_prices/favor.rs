//! The trade site's favor countdown (`GET /favor`, its `redrawFavor`):
//! whether the American servers, Kamadan's, hold the Favor of the Gods, and
//! how long still. Not the player's own `/favor` ([`crate::favor`]), which is
//! that of the servers they play on.
//!
//! **Untrusted input**: read as the site's other bodies (this module's
//! parent); a body without the three whole numbers is refused.
//!
//! Source: the rules read from the trade site's bundle.

use super::{PricesError, Value, parse};
use crate::eden_text::{EdenText, template};
use crate::favor::MAX_ACHIEVEMENTS;
use crate::ui_strings::Language;

/// `FAVOR_STALE_AFTER_SECS`: an answer older than this says nothing.
pub const FAVOR_STALE_SECS: u64 = 15 * 60;

/// The site's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiteFavor {
    /// `minutes_remaining`, counted from `updated_at`.
    minutes: u32,
    /// `achievements_needed`.
    needed: u32,
    /// `updated_at`, Unix seconds.
    updated_at: u64,
}

/// What it says at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavorNow {
    /// The favor lasts this many seconds more (never 0).
    Held(u64),
    /// No favor; the achievements done of [`MAX_ACHIEVEMENTS`], unknown
    /// when the favor ended since the answer.
    Lost(Option<u32>),
}

/// A whole number, 0 too.
fn whole(value: Option<&Value>) -> Option<u64> {
    match value? {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a finite value of 0 to 2^53"
        )]
        Value::Number(n) if (0.0..9.0e15).contains(n) => Some(*n as u64),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `GET /favor`'s body.
///
/// # Errors
///
/// [`PricesError`] when the body is not a JSON object with its numbers.
pub fn parse_favor(body: &[u8]) -> Result<SiteFavor, PricesError> {
    let value = parse(body)?;
    let field = |name| whole(value.get(name)).ok_or(PricesError::WrongShape);
    let small = |name| u32::try_from(field(name)?).map_err(|_| PricesError::WrongShape);
    Ok(SiteFavor {
        minutes: small("minutes_remaining")?,
        needed: small("achievements_needed")?,
        updated_at: field("updated_at")?,
    })
}

impl SiteFavor {
    /// The newer of this answer and `next` (the site keeps the newer too).
    #[must_use]
    pub const fn newer(self, next: Self) -> Self {
        if next.updated_at >= self.updated_at {
            next
        } else {
            self
        }
    }

    /// What it says at `now` (Unix seconds); `None` once it is stale. A
    /// clock behind the site's counts from the answer.
    #[must_use]
    pub fn at(self, now: u64) -> Option<FavorNow> {
        let age = now.saturating_sub(self.updated_at);
        if age > FAVOR_STALE_SECS {
            return None;
        }
        let left = u64::from(self.minutes)
            .saturating_mul(60)
            .saturating_sub(age);
        Some(if left > 0 {
            FavorNow::Held(left)
        } else if self.minutes > 0 {
            FavorNow::Lost(None)
        } else {
            FavorNow::Lost(MAX_ACHIEVEMENTS.checked_sub(self.needed))
        })
    }
}

/// `favor_duration`: `56m 30s`, from an hour on `1h 05m`, in `language`.
#[must_use]
pub fn favor_time(seconds: u64, language: Language) -> String {
    let (hours, minutes) = (
        seconds.div_euclid(3600),
        seconds.div_euclid(60).rem_euclid(60),
    );
    let (text, first, second) = if hours > 0 {
        (EdenText::TradeFavorHours, hours, minutes)
    } else {
        (EdenText::TradeFavorMinutes, minutes, seconds.rem_euclid(60))
    };
    template(text, language)
        .replace("%num1%", &first.to_string())
        .replace("%num2%", &format!("{second:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: Language = Language(0);

    fn favor(minutes: u32, needed: u32) -> SiteFavor {
        let body = format!(
            r#"{{"minutes_remaining":{minutes},"achievements_needed":{needed},"updated_at":1000}}"#
        );
        parse_favor(body.as_bytes()).expect("the site's shape")
    }

    /// The minutes count down from the answer's own time, not from its
    /// arrival; past their end there is no favor, and after a quarter of an
    /// hour the answer says nothing.
    /// Catches a countdown that starts anew, runs below 0, or goes on from an
    /// old answer.
    #[test]
    fn the_favor_counts_down_from_its_own_time_until_it_is_stale() {
        let long = favor(56, 0);
        assert_eq!(long.at(1000), Some(FavorNow::Held(56 * 60)));
        assert_eq!(long.at(1030), Some(FavorNow::Held(56 * 60 - 30)));
        assert_eq!(long.at(990), Some(FavorNow::Held(56 * 60)), "a slow clock");
        assert_eq!(long.at(1900), Some(FavorNow::Held(41 * 60)));
        assert_eq!(long.at(1901), None, "stale");
        let short = favor(1, 0);
        assert_eq!(short.at(1059), Some(FavorNow::Held(1)));
        assert_eq!(short.at(1060), Some(FavorNow::Lost(None)));
    }

    /// Without favor the achievements done show, of 20; a count past it does
    /// not.
    #[test]
    fn without_favor_the_achievements_count() {
        assert_eq!(favor(0, 8).at(1000), Some(FavorNow::Lost(Some(12))));
        assert_eq!(favor(0, 21).at(1000), Some(FavorNow::Lost(None)));
    }

    /// A body without its numbers is refused; an older answer does not
    /// replace a newer one.
    #[test]
    fn a_body_without_its_numbers_is_refused() {
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"minutes_remaining":5,"achievements_needed":0}"#,
            r#"{"minutes_remaining":-5,"achievements_needed":0,"updated_at":1}"#,
        ] {
            assert!(parse_favor(bad.as_bytes()).is_err(), "{bad}");
        }
        let (new, old) = (
            favor(5, 0),
            SiteFavor {
                updated_at: 900,
                ..favor(9, 0)
            },
        );
        assert_eq!((new.newer(old), old.newer(new)), (new, new));
    }

    /// The site's two forms, the second number two digits wide.
    #[test]
    fn the_time_reads_as_on_the_site() {
        assert_eq!(favor_time(56 * 60 + 30, ENGLISH), "56m 30s");
        assert_eq!(favor_time(65, ENGLISH), "1m 05s");
        assert_eq!(favor_time(3600 + 300, ENGLISH), "1h 05m");
    }
}
