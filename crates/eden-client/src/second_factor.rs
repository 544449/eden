//! The client's second-factor dialog:
//! its texts and its rules. The frame is
//! `eden_ui::game::screens::second_factor`; the flow is
//! `crate::session::flow::Flow::submit_second_factor`.
//!
//! | Here | Client  |
//! |---|---|
//! | [`method_text`] | the method line: `authType == 4 ? 0x1857b : 0x15b5a` |
//! | [`text`] | the strings `0x187b6 {url}`, `0x187b4`, `0x187b5` (checked), `0xad`, `0x18` |
//! | [`URL`] | the URL line's `%str1%`: row 10 of the client's URL table |
//! | [`MAX_CODE_CHARS`] | the code box's character limit |
//! | [`REMEMBER_DEFAULT`] | the check box's starting state |
//!
//! OK disables itself and sends the portal's second login step `(code,
//! checked)`; Cancel disables itself and tells the parent; the link opens the
//! account site (Eden: no browser launch).

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// The dialog's string ids.
pub mod text {
    /// The method line for an emailed code (`authType == 4`).
    pub const METHOD_EMAIL: u32 = 0x1857b;
    /// The method line for every other method.
    pub const METHOD_OTHER: u32 = 0x15b5a;
    /// The URL line: `%str1%` = the help URL.
    pub const URL_LINE: u32 = 0x187b6;
    /// The code's label.
    pub const CODE_LABEL: u32 = 0x187b4;
    /// The check box (`allowlistIp`).
    pub const REMEMBER: u32 = 0x187b5;
    /// OK.
    pub const OK: u32 = 0xad;
    /// Cancel.
    pub const CANCEL: u32 = 0x18;
}

/// The `%str1%` of [`text::URL_LINE`]: URL-table row 10, the account site; the
/// link opens the same.
pub const URL: &str = "https://account.arena.net";

/// The code's character limit.
pub const MAX_CODE_CHARS: usize = 8;

/// The box starts checked.
pub const REMEMBER_DEFAULT: bool = true;

/// The portal's `AuthType` the client tests (`4`, email).
const AUTH_EMAIL: u32 = 4;

/// The method line for the portal's `authType` (4, email, gets its own; every
/// other method the generic one).
#[must_use]
pub const fn method_text(auth_type: u32) -> u32 {
    if auth_type == AUTH_EMAIL {
        text::METHOD_EMAIL
    } else {
        text::METHOD_OTHER
    }
}

/// The wire value of `method` (`<AuthType>`): 1 SMS … 5 TOTP.
#[must_use]
pub const fn auth_type_value(method: eden_portal::AuthType) -> u32 {
    use eden_portal::AuthType as A;
    match method {
        A::None => 0,
        A::Sms => 1,
        A::Smartphone => 2,
        A::Vasco => 3,
        A::Email => 4,
        A::Totp => 5,
    }
}
