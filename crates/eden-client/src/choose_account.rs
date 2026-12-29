//! The client's game-account chooser: its texts and its rules. The frame is
//! `eden_ui::game::screens::choose_account`; the flow is
//! `crate::session::flow::Flow::choose_account`.
//!
//! **Retail never opens it from the login screen**: with more than one `gw1` alias the login
//! dialog shows error `0xf5`. Eden's portal offers the choice instead
//! (`eden_portal::Blocked::ChooseGameAccount`, a labelled divergence), and this is the client's
//! own dialog for it.
//!
//! - [`text`]: the header (string `0x15821`), the OK button (`0xad`) and Cancel (`0x18`).
//!   A link in the header would open the account site; it has none.
//! - [`sorted`]: the list sorts its rows by name, a case-sensitive UTF-16 compare.
//! - [`ok_enabled`]: OK is enabled iff no pick is in flight and the selected name differs from
//!   the player's account name.
use std::cmp::Ordering;

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// The dialog's string ids.
pub mod text {
    /// The header (a multi-line text). English `"..."`, a placeholder with no link
    /// (`retail.rs`).
    pub const HEADER: u32 = 0x15821;
    /// OK.
    pub const OK: u32 = 0xad;
    /// Cancel.
    pub const CANCEL: u32 = 0x18;
    /// The window's title id: the dialog is captionless.
    pub const TITLE: u32 = 1;
}

/// `a` sorts after `b`: a case-sensitive compare of UTF-16 code units. Assumed: a prefix sorts
/// first. Ties keep arrival order.
#[must_use]
pub fn name_greater(a: &str, b: &str) -> bool {
    a.encode_utf16().cmp(b.encode_utf16()) == Ordering::Greater
}

/// The rows' display order: the alias indices (the portal's order, which
/// `Flow::choose_account` counts) sorted ascending by [`name_greater`], stable.
#[must_use]
pub fn sorted<S: AsRef<str>>(names: &[S]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|&a, &b| {
        let name = |i: usize| names.get(i).map_or("", AsRef::as_ref);
        let (a, b) = (name(a), name(b));
        if name_greater(a, b) {
            Ordering::Greater
        } else if name_greater(b, a) {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    });
    order
}

/// OK is enabled when a row is selected and the pick has not gone out. The client also disables
/// it when the selected name is the account already signed in; on the login screen there is
/// none, so that clause never holds here.
#[must_use]
pub const fn ok_enabled(selected: bool, issued: bool) -> bool {
    selected && !issued
}
