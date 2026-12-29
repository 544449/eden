//! The Guild Registrar's page (service 8, a guild-name page inside it): a guild
//! name and tag, the price, and the Accept order (`CtoS 54`).
//!
//! | Here | Client |
//! |---|---|
//! | [`SERVICE`], [`text::CAPTION`] | the page's transaction id and tab caption |
//! | [`text`] | the page: Accept (`0x23`), Cancel (`0x3c7`), the price, and the name and tag fields under their labels (`0x401`, `0x402`) |
//! | [`NAME_EDIT_STYLE`] / [`TAG_EDIT_STYLE`] | the two fields' edit styles |
//! | [`validate_name`] | the America rules (min = 3, max = 31, rules = 0x33, flags 0) |
//! | [`validate_tag`] | the America rules (2, 4, 0x73, 6) |
//! | [`validate_america`] | flag `2` (an upper letter after anything, the first unit after *other*), rule `0x40` (no space at all: failure `0x40`) |
//! | [`RegisterPage::accept_enabled`] | no guild, gold ≥ price, both fields valid |
//! | [`RegisterPage::accept`] | Accept off, the guild-create order `(price, name, tag)` (`CtoS 54`), pending |
//! | [`RegisterPage::on_error`] | transaction 8 while pending; the service-8 error text; error `0xE` formats the name in |
//!
//! The "takes / hands you 100 gold" lines are not the client's: the server
//! sends each line as `93` / `94` chat, which Eden's chat feed already shows.

/// The page's transaction id.
pub const SERVICE: u8 = 8;

/// The name's wire units (`CtoS 54`'s `wstr[32]`, less the terminator).
pub const NAME_UNITS: usize = 31;
/// The tag's wire units (`wstr[6]`, less the terminator).
pub const TAG_UNITS: usize = 5;

/// The guild name's minimum.
pub const NAME_MIN: usize = 3;
/// The guild name's maximum.
pub const NAME_MAX: usize = 31;
/// The guild name's rules.
pub const NAME_RULES: u32 = 0x33;
/// The tag's minimum, maximum, rules and flags.
pub const TAG_MIN: usize = 2;
/// The tag's maximum.
pub const TAG_MAX: usize = 4;
/// The tag's rules.
pub const TAG_RULES: u32 = 0x73;
/// The tag's flags.
pub const TAG_FLAGS: u32 = 6;

/// The name creator's edit style (words capitalised).
pub const NAME_EDIT_STYLE: u32 = 0x92_e300;
/// The tag creator's edit style.
pub const TAG_EDIT_STYLE: u32 = 0x92_2300;

/// The client strings.
pub mod text {
    /// The page's tab.
    pub const CAPTION: u32 = 0x3ff;
    /// The name's label.
    pub const NAME: u32 = 0x401;
    /// The tag's label.
    pub const TAG: u32 = 0x402;
    /// Accept.
    pub const ACCEPT: u32 = 0x23;
    /// Cancel.
    pub const CANCEL: u32 = 0x3c7;
}

/// Failure bits.
pub mod fail {
    /// Longer than the maximum.
    pub const TOO_LONG: u32 = 0x1;
    /// Shorter than the minimum, or empty.
    pub const TOO_SHORT: u32 = 0x2;
    /// A unit that is not allowed where it is, or a trailing space.
    pub const CHARSET: u32 = 0x10;
    /// A digit.
    pub const DIGIT: u32 = 0x20;
    /// A space under rule `0x40`.
    pub const SPACE: u32 = 0x40;
}

/// The America name rules' unit classes.
mod class {
    pub(super) const OTHER: u32 = 0x1;
    pub(super) const SPACE: u32 = 0x2;
    pub(super) const LOWER: u32 = 0x4;
    pub(super) const UPPER: u32 = 0x8;
    pub(super) const DIGIT: u32 = 0x10;
    /// A letter or space refused where it stands.
    pub(super) const REFUSED: u32 = 0x400;
}

/// Rule `0x40`: no space at all.
const RULE_NO_SPACE: u32 = 0x40;
/// Flag `2`: an upper letter after anything, and the first unit after
/// *other* (a lower first letter passes).
const FLAG_ANY_CASE: u32 = 0x2;

/// One check: the failure bits, the vacant count and, per unit, whether it is
/// marked (`#`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameCheck {
    /// [`fail`] bits; 0 is valid.
    pub failed: u32,
    /// `max − length`, floored at 0.
    pub vacant: usize,
    /// The units replaced by `#`.
    pub bad: Vec<bool>,
}

impl NameCheck {
    /// No failure bit.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.failed == 0
    }
}

/// The America name rules, for `units` without a terminator in a buffer of
/// `cch` units.
#[must_use]
pub fn validate_america(
    units: &[u16],
    cch: usize,
    (min, max): (usize, usize),
    rules: u32,
    flags: u32,
) -> NameCheck {
    let any_case = flags & FLAG_ANY_CASE != 0;
    let upper_after = if any_case {
        class::OTHER | class::SPACE | class::LOWER | class::UPPER
    } else {
        class::OTHER | class::SPACE
    };
    let no_space = rules & RULE_NO_SPACE != 0;
    let mut prev = if any_case { class::OTHER } else { class::SPACE };
    let mut all = 0_u32;
    let mut bad = Vec::with_capacity(units.len());
    // The buffer holds `cch − 1` units and the terminator.
    let read = units.len().min(cch.saturating_sub(1));
    for &u in units.iter().take(read) {
        // A digit before counts as *other*.
        let before = if prev == class::DIGIT {
            class::OTHER
        } else {
            prev
        };
        let (cls, ok) = match u {
            0x41..=0x5a => (class::UPPER, upper_after & before != 0),
            0x61..=0x7a => (
                class::LOWER,
                (class::OTHER | class::LOWER | class::UPPER) & before != 0,
            ),
            // Under rule 0x40 a space is always `#`; refused (`0x402`)
            // where it would be refused anyway.
            0x20 if no_space => {
                let refused = before & !class::SPACE == 0;
                bad.push(true);
                let cls = if refused {
                    class::SPACE | class::REFUSED
                } else {
                    class::SPACE
                };
                all |= cls;
                prev = cls;
                continue;
            }
            0x20 => (class::SPACE, !class::SPACE & before != 0),
            0x30..=0x39 => (class::DIGIT, false),
            _ => (class::OTHER, false),
        };
        let now = match (ok, cls) {
            (true, _) | (false, class::DIGIT | class::OTHER) => cls,
            (false, _) => cls | class::REFUSED,
        };
        bad.push(!ok);
        all |= now;
        prev = now;
    }
    let len = read;
    let mut failed = 0;
    if len < min {
        failed |= fail::TOO_SHORT;
    }
    if len > 0 {
        if len > max {
            failed |= fail::TOO_LONG;
        }
        if all & (class::OTHER | class::REFUSED) != 0 {
            failed |= fail::CHARSET;
        }
        if all & class::DIGIT != 0 {
            failed |= fail::DIGIT;
        }
        if no_space {
            if all & class::SPACE != 0 {
                failed |= fail::SPACE;
            }
        } else if prev & class::SPACE != 0 {
            failed |= fail::CHARSET;
            if let Some(last) = bad.last_mut() {
                *last = true;
            }
        }
    }
    // No terminator inside the buffer: too long, whatever was read.
    if units.len() > read {
        failed |= fail::TOO_LONG;
    }
    if failed & fail::TOO_LONG != 0 {
        for mark in bad.iter_mut().skip(max) {
            *mark = true;
        }
    }
    NameCheck {
        failed,
        vacant: max.saturating_sub(len),
        bad,
    }
}

/// Guild-name validation (`CtoS 54`'s 32-unit buffer).
#[must_use]
pub fn validate_name(units: &[u16]) -> NameCheck {
    validate_america(units, NAME_UNITS + 1, (NAME_MIN, NAME_MAX), NAME_RULES, 0)
}

/// Guild-tag validation (the 6-unit buffer).
#[must_use]
pub fn validate_tag(units: &[u16]) -> NameCheck {
    validate_america(
        units,
        TAG_UNITS + 1,
        (TAG_MIN, TAG_MAX),
        TAG_RULES,
        TAG_FLAGS,
    )
}

/// A typed text in its wire buffer (in `eden-orders`);
/// `Debug` prints the length only.
pub use eden_orders::WireText;

/// What Accept sends (`CtoS 54`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateOrder {
    /// The price (`195`'s value).
    pub price: u32,
    /// The name.
    pub name: WireText<NAME_UNITS>,
    /// The tag.
    pub tag: WireText<TAG_UNITS>,
}

/// The page's state (the price, the pending bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterPage {
    price: u32,
    pending: bool,
}

impl RegisterPage {
    /// `195 ServiceBasic {8, price}`.
    #[must_use]
    pub const fn new(price: u32) -> Self {
        Self {
            price,
            pending: false,
        }
    }

    /// The price.
    #[must_use]
    pub const fn price(&self) -> u32 {
        self.price
    }

    /// An Accept waits on the server.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.pending
    }

    /// The Accept gate: no guild, enough gold, both fields valid, and
    /// (Accept turned itself off) nothing pending.
    #[must_use]
    pub fn accept_enabled(&self, gold: u32, in_guild: bool, name: &[u16], tag: &[u16]) -> bool {
        !self.pending
            && !in_guild
            && gold >= self.price
            && validate_name(name).valid()
            && validate_tag(tag).valid()
    }

    /// Accept: the order, pending now; `None` when Accept is not
    /// enabled.
    pub fn accept(
        &mut self,
        gold: u32,
        in_guild: bool,
        name: &[u16],
        tag: &[u16],
    ) -> Option<CreateOrder> {
        if !self.accept_enabled(gold, in_guild, name, tag) {
            return None;
        }
        let order = CreateOrder {
            price: self.price,
            name: WireText::new(name)?,
            tag: WireText::new(tag)?,
        };
        self.pending = true;
        Some(order)
    }

    /// A service error (transaction 8): the box's text while an Accept was
    /// pending (Accept back on); `None` otherwise.
    pub fn on_error(&mut self, error: u32) -> Option<u32> {
        if !std::mem::take(&mut self.pending) {
            return None;
        }
        Some(super::error_text(SERVICE, error))
    }

    /// `204 ServiceSuccess {8}`: the guild exists; the page closes.
    pub fn on_success(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// The guild name: rules `0x33`, flags 0, 3 … 31 (synthetic names).
    /// Catches the char-name maximum (19) used, a digit or a lower first letter
    /// let through, a trailing space let through.
    #[test]
    fn the_guild_name_follows_mode_two() {
        assert!(validate_name(&u("Order Of Tests")).valid());
        assert!(
            validate_name(&u("Abcdefghij Klmnopqrst Uvwxyzab")).valid(),
            "30 units"
        );
        assert_eq!(validate_name(&u("Ab")).failed, fail::TOO_SHORT);
        assert_eq!(validate_name(&u("")).failed, fail::TOO_SHORT);
        assert_eq!(validate_name(&u("order Of Tests")).failed, fail::CHARSET);
        assert_eq!(validate_name(&u("Order Of Tests ")).failed, fail::CHARSET);
        assert_eq!(validate_name(&u("Order 66")).failed, fail::DIGIT);
        assert_eq!(validate_name(&u("Order-Of")).failed, fail::CHARSET);
        assert_eq!(validate_name(&u("OrDer")).failed, fail::CHARSET);
        let long = u("Abcdefghij Klmnopqrst Uvwxyzabcd");
        assert_eq!(long.len(), 32);
        assert_eq!(validate_name(&long).failed, fail::TOO_LONG);
        assert_eq!(validate_name(&u("Abc")).vacant, 28);
    }

    /// The tag: rules `0x73`, flags 6, 2 … 4. Flag 2: any letter after any
    /// letter, a lower first letter; rule `0x40`: a space fails `0x40`.
    /// Catches flags 0 (an "EDEN"-style tag refused), the space rule missing,
    /// the length bounds wrong.
    #[test]
    fn the_tag_takes_any_case_and_no_space() {
        assert!(validate_tag(&u("EDEN")).valid());
        assert!(validate_tag(&u("xY")).valid());
        assert!(validate_tag(&u("Ab")).valid());
        assert_eq!(validate_tag(&u("A")).failed, fail::TOO_SHORT);
        assert_eq!(validate_tag(&u("ABCDE")).failed, fail::TOO_LONG);
        assert_eq!(validate_tag(&u("A B")).failed, fail::SPACE);
        // Flag 2 starts after *other*: a leading space is only `0x40`; a
        // second space in a row is refused (`0x402`) too.
        assert_eq!(validate_tag(&u(" AB")).failed, fail::SPACE);
        assert_eq!(validate_tag(&u("A  B")).failed, fail::SPACE | fail::CHARSET);
        assert_eq!(validate_tag(&u("A1")).failed, fail::DIGIT);
        assert_eq!(validate_tag(&u("A-B")).failed, fail::CHARSET);
        assert_eq!(validate_tag(&u("A B")).bad, vec![false, true, false]);
    }

    /// The Accept gate and the Accept press: no guild, gold ≥ price, both
    /// valid; Accept is off while pending; an error frees it and gives the
    /// service-8 text; success closes. Catches a member allowed to create, a
    /// price unchecked, an Accept sent twice.
    #[test]
    fn accept_is_gated_and_sent_once() {
        let (name, tag) = (u("Order Of Tests"), u("OOT"));
        let mut page = RegisterPage::new(100);
        assert!(!page.accept_enabled(99, false, &name, &tag), "gold");
        assert!(!page.accept_enabled(100, true, &name, &tag), "in a guild");
        assert!(!page.accept_enabled(100, false, &name, &u("O O")), "tag");
        assert!(page.accept_enabled(100, false, &name, &tag));
        let order = page.accept(100, false, &name, &tag).expect("sent");
        assert_eq!(order.price, 100);
        assert_eq!(order.name.units.get(..14), Some(name.as_slice()));
        assert_eq!((order.name.len, order.tag.len), (14, 3));
        assert_eq!(order.tag.units, [0x4f, 0x4f, 0x54, 0, 0]);
        assert_eq!(format!("{:?}", order.name), "WireText { len: 14, .. }");
        assert!(page.accept(100, false, &name, &tag).is_none(), "pending");
        assert_eq!(page.on_error(2), Some(0x409), "the censored-word text");
        assert_eq!(page.on_error(2), None, "nothing pending");
        assert!(page.accept(100, false, &name, &tag).is_some());
        assert!(page.on_success());
    }
}
