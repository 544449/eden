//! The account-name page (service 0, "Account Name"): one of the account's
//! characters named as the account's ladder name, sent as `CtoS 78
//! OrderTransactString`. `195 ServiceBasic {0, …}` opens it.
//!
//! | Here | Client |
//! |---|---|
//! | [`text`] | the page: the help (`0xe58f`), Accept Name (`0xe58e`), Goodbye (`0x3c7`) and the list |
//! | [`sorted`] | one row per account character, sorted by name |
//! | [`initial`] | the row named as the account (assumed: else the first row) |
//! | [`AcctNamePage::accept_enabled`] | no confirm open, nothing issued, and the chosen name is not the account's name |
//! | [`AcctNamePage::confirm`] | Accept Name: the confirm (`0xe590` with the name, an edit of 20 units, Accept Name starting disabled, Cancel `0x18`) |
//! | [`AcctNamePage::execute`] | the confirm's Accept Name: the confirm goes, `OrderTransactString(0, name)` |
//! | [`AcctNamePage::on_success`] | success while issued: chat line ([`success_line`], channel 10), the window closes |
//! | [`AcctNamePage::on_error`] | error while issued: nothing is pending any more, the error box with the service's error text |

pub use eden_orders::TransactOrder;
use eden_orders::WireText;

use crate::pregame::CharacterCard;

/// The service.
pub const SERVICE: u8 = 0;

/// The page's string ids.
pub mod text {
    /// The tab: "Account Name".
    pub const CAPTION: u32 = 0xe58d;
    /// The help ("Select one of your characters …").
    pub const HELP: u32 = 0xe58f;
    /// "Accept Name", on the page and on the confirm.
    pub const ACCEPT: u32 = 0xe58e;
    /// "Goodbye".
    pub const GOODBYE: u32 = 0x3c7;
    /// The confirm's text, `%str1%` the name (the encoding `(0xe590, 7, name)`).
    pub const CONFIRM: u32 = 0xe590;
    /// The confirm's "Cancel".
    pub const CANCEL: u32 = 0x18;
    /// The success chat line, `%str1%` the name.
    pub const SUCCESS: u32 = 0xe591;
}

/// The confirm edit's style.
pub const CONFIRM_EDIT_STYLE: u32 = 0x92_e300;
/// The name's units (the edit holds 20, terminator included).
pub const NAME_UNITS: usize = 19;
/// The success line's chat channel.
pub const SUCCESS_CHANNEL: u8 = 10;
/// `%str1%` as a literal argument of the coded string.
const STR1_LITERAL: u16 = 0x107;

/// The rows' order: the cards' indices ascending by name (a case-sensitive
/// compare of UTF-16 units), stable.
#[must_use]
pub fn sorted(cards: &[CharacterCard]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by(|&a, &b| {
        let (Some(a), Some(b)) = (cards.get(a), cards.get(b)) else {
            return std::cmp::Ordering::Equal;
        };
        match (
            a.name.sorts_at_or_before(&b.name),
            b.name.sorts_at_or_before(&a.name),
        ) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        }
    });
    order
}

/// The first selection, a card index: the card named as the account
/// (`account`, `48 AcctNameData`'s name), else the first of `order`.
#[must_use]
pub fn initial(cards: &[CharacterCard], order: &[usize], account: Option<&[u16]>) -> Option<usize> {
    account
        .filter(|a| !a.is_empty())
        .and_then(|a| {
            order
                .iter()
                .copied()
                .find(|&i| cards.get(i).is_some_and(|c| c.name.equals_units(a)))
        })
        .or_else(|| order.first().copied())
}

/// The success line's coded units: `0xe591` with `name` as the literal
/// `%str1%` (no final terminator, as a chat body); `None` for units the
/// coded grammar refuses.
#[must_use]
pub fn success_line(name: &[u16]) -> Option<Vec<u16>> {
    let mut units = eden_text::encode_u32(text::SUCCESS);
    units.push(STR1_LITERAL);
    units.extend_from_slice(name);
    units.push(eden_text::TERM_INTERMEDIATE);
    let mut terminated = units.clone();
    terminated.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&terminated).then_some(units)
}

/// The page's flags: the confirm is open (1), a name went out (2, with
/// the name the success line names).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AcctNamePage {
    confirming: bool,
    issued: Option<Vec<u16>>,
}

impl AcctNamePage {
    /// The confirm is open.
    #[must_use]
    pub const fn confirming(&self) -> bool {
        self.confirming
    }

    /// A name went out and waits on the server.
    #[must_use]
    pub const fn issued(&self) -> bool {
        self.issued.is_some()
    }

    /// Accept Name is enabled: a row chosen that is not the account's name, no
    /// confirm open, nothing issued.
    #[must_use]
    pub const fn accept_enabled(&self, chosen: bool, is_account_name: bool) -> bool {
        chosen && !is_account_name && !self.confirming && self.issued.is_none()
    }

    /// Accept Name: the confirm opens (`false` when it may not).
    pub fn confirm(&mut self, chosen: bool, is_account_name: bool) -> bool {
        if !self.accept_enabled(chosen, is_account_name) {
            return false;
        }
        self.confirming = true;
        true
    }

    /// The confirm's Cancel: it goes, nothing is sent.
    pub fn cancel_confirm(&mut self) {
        self.confirming = false;
    }

    /// The confirm's Accept Name with `name` (the typed units, which the
    /// caller has checked equal the chosen name): the order, issued now;
    /// `None` without an open confirm, with a name too long, or while one is
    /// out.
    pub fn execute(&mut self, name: &[u16]) -> Option<TransactOrder> {
        if !self.confirming || self.issued.is_some() || name.is_empty() || name.len() > NAME_UNITS {
            return None;
        }
        self.confirming = false;
        let text = WireText::new(name)?;
        self.issued = Some(name.to_vec());
        Some(TransactOrder::String {
            transaction: SERVICE,
            text,
        })
    }

    /// `204 {0}`: with a name out, its success line's units (the page then
    /// closes); else `None`.
    pub fn on_success(&mut self) -> Option<Vec<u16>> {
        let name = self.issued.take()?;
        Some(success_line(&name).unwrap_or_default())
    }

    /// `198 {0, error}`: with a name out, the error box's text; else `None`.
    pub fn on_error(&mut self, error: u32) -> Option<u32> {
        self.issued.take()?;
        Some(super::error_text(SERVICE, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flags: Accept Name opens the confirm and turns itself off; the
    /// confirm's Accept sends `78 {0, name}` once; an error frees Accept
    /// and names the 30-day text for error 1; a success names the line and
    /// clears. Catches a second send while issued, an error box with nothing
    /// out, or Accept on the account's own name.
    #[test]
    fn the_page_confirms_then_sends_78_once() {
        let mut page = AcctNamePage::default();
        assert!(
            !page.accept_enabled(true, true),
            "already the account's name"
        );
        assert!(!page.accept_enabled(false, false), "nothing chosen");
        assert!(page.confirm(true, false));
        assert!(!page.accept_enabled(true, false), "the confirm is open");
        page.cancel_confirm();
        assert!(page.execute(&[0x41]).is_none(), "no confirm open");
        assert!(page.confirm(true, false));
        let name: Vec<u16> = "Ab Cd".encode_utf16().collect();
        let Some(TransactOrder::String { transaction, text }) = page.execute(&name) else {
            panic!("the order");
        };
        assert_eq!(transaction, 0);
        assert_eq!(text.used(), name);
        assert!(page.issued());
        assert!(!page.confirm(true, false), "issued");
        assert_eq!(page.on_error(1), Some(0xe593));
        assert_eq!(page.on_error(1), None, "nothing out");
        assert!(page.confirm(true, false));
        assert!(page.execute(&name).is_some());
        let line = page.on_success().expect("the line");
        assert_eq!(line.last(), Some(&eden_text::TERM_INTERMEDIATE));
        assert!(page.on_success().is_none());
    }

    /// A name past 19 units is refused (the edit holds 20 with the
    /// terminator).
    #[test]
    fn a_name_past_nineteen_units_is_not_sent() {
        let mut page = AcctNamePage::default();
        assert!(page.confirm(true, false));
        assert!(page.execute(&[0x41; 20]).is_none());
        assert!(page.execute(&[0x41; 19]).is_some());
    }
}
