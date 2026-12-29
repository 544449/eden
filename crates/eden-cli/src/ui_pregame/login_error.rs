//! What the login screen shows when a session flow sends the user back to
//! it (`FlowStage::Login { failure }`): the network error code the client's UI would
//! hold for that failure ([`net_error`]), then the login context's text
//! (`eden_ui::game::screens::login::login_error_text`) in the error box.
//!
//! The portal leg's numbers are the client's: the HTTP outcome gives a code, a
//! body's `<Error code>` overwrites it, 42 shows as 242, and the account list
//! adds 244 / 245 / 249. Eden's portal codes (`EDEN-*`, `Classify::code`,
//! stable by contract) are matched back onto those numbers. A failure the
//! client has no counterpart for takes the default error text, as
//! `flow::CREATE_NOT_BUILT` does.

use eden_client::eden_text::EdenText;
use eden_client::session::flow::FlowFailure;
use eden_client::ui_strings::StringKey;
use eden_ui::game::screens::login::login_error_text;

/// No response: `0x3a`. Assumed for TLS and Eden's deadline.
pub(super) const WEB_TRANSPORT: u32 = 0x3a;
/// HTTP 5xx: `0x30`.
pub(super) const WEB_SERVICE: u32 = 0x30;
/// HTTP 404: `0x34`.
pub(super) const WEB_NOT_FOUND: u32 = 0x34;
/// A 4xx without an `<Error>`, an unparsed reply: `0xf3` (243).
pub(super) const PORTAL_GENERIC: u32 = 0xf3;
/// Server code 42, remapped: `0xf2` (242).
pub(super) const PORTAL_DISTINGUISHED: u32 = 0xf2;
/// No Gw1 account on the portal account: `0xf4` (244).
pub(super) const NO_GAME_ACCOUNT: u32 = 0xf4;
/// More than one Gw1 account: `0xf5` (245).
pub(super) const TOO_MANY_GAME_ACCOUNTS: u32 = 0xf5;
/// No Gw1 account and a server error: `0xf9` (249).
pub(super) const NO_GAME_ACCOUNT_ERROR: u32 = 0xf9;
/// A failure only Eden has (no link configuration, a refused dial, the
/// account-site link, a defect): no network error code, so the default error
/// text.
pub(super) const EDEN_ONLY: u32 = 0;
/// A vanished auth transaction, "connection lost".
pub(super) const AUTH_LOST: u32 = 7;
/// No auth connection could be made: 58. The
/// client's 26 (no address) is a DNS failure Eden's transport does not tell
/// apart from a refused connect (`LinkIoError::Connect`). Assumed: 58 for both.
pub(super) const AUTH_UNREACHABLE: u32 = 0x3a;
/// The blocked account's error.
pub(super) const BLOCKED: u32 = 0x2d;
/// HTTP's first server-error status.
const HTTP_SERVER_ERROR_FIRST: u16 = 500;
/// HTTP's last server-error status.
const HTTP_SERVER_ERROR_LAST: u16 = 599;
/// HTTP's "not found".
const HTTP_NOT_FOUND: u16 = 404;
/// Error 1 re-enables the dialog and opens no box.
pub(super) const NO_BOX: u32 = 1;

/// Eden's portal codes (`eden_portal::PortalError`'s `Classify::code`).
mod code {
    pub(super) const UNREACHABLE: &str = "EDEN-1301";
    pub(super) const TLS: &str = "EDEN-1302";
    pub(super) const DEADLINE: &str = "EDEN-1303";
    pub(super) const SERVICE: &str = "EDEN-1304";
    pub(super) const RATE_LIMITED: &str = "EDEN-1305";
    pub(super) const REFUSED: &str = "EDEN-3201";
    pub(super) const REFUSED_NO_DETAIL: &str = "EDEN-3202";
    pub(super) const REFUSED_42: &str = "EDEN-3203";
    pub(super) const SECOND_FACTOR: &str = "EDEN-3205";
    pub(super) const NO_GAME_ACCOUNT: &str = "EDEN-3206";
    pub(super) const NO_GAME_ACCOUNT_ERROR: &str = "EDEN-3207";
    pub(super) const TOO_MANY: &str = "EDEN-3208";
    pub(super) const UNRECOGNISED: &str = "EDEN-3210";
    pub(super) const MALFORMED: &str = "EDEN-6201";
    pub(super) const NOT_FOUND: &str = "EDEN-6202";
}

/// The network error code the client's login UI would show for `failure`. The auth
/// server's refusals carry theirs (`AtoC 3`, the selection's). An
/// auth link that closed, broke protocol or failed a send / receive is the
/// client's lost transaction, [`AUTH_LOST`]; one that never connected,
/// [`AUTH_UNREACHABLE`]. Any other link failure has no known number in the
/// client's pregame, so [`EDEN_ONLY`].
pub(super) fn net_error(failure: &FlowFailure) -> u32 {
    use eden_client::session::flow::LinkIoError;
    match failure {
        FlowFailure::LoginRefused { error }
        | FlowFailure::LoginBlocked { error, .. }
        | FlowFailure::SelectRefused { error } => *error,
        FlowFailure::Portal(_) => portal_net_error(failure),
        FlowFailure::AuthIo(LinkIoError::Connect) => AUTH_UNREACHABLE,
        FlowFailure::AuthDisconnected | FlowFailure::AuthProtocol | FlowFailure::AuthIo(_) => {
            AUTH_LOST
        }
        _ => EDEN_ONLY,
    }
}

/// Edit Account's failed site link as the network error code its box shows
/// (as for the sign-in): no status
/// (no reply, or no usable token in it) [`WEB_TRANSPORT`], 5xx
/// [`WEB_SERVICE`], 404 [`WEB_NOT_FOUND`], any other status
/// [`PORTAL_GENERIC`]; a request Eden never sent (no session) [`EDEN_ONLY`].
/// Assumed: the client's box gets these codes.
pub(super) fn site_link_net_error(error: &eden_client::session::flow::PortalError) -> u32 {
    use eden_client::session::flow::PortalError;
    match error {
        PortalError::AccountSiteLinkFailed { status: None } => WEB_TRANSPORT,
        PortalError::AccountSiteLinkFailed {
            status: Some(HTTP_SERVER_ERROR_FIRST..=HTTP_SERVER_ERROR_LAST),
        } => WEB_SERVICE,
        PortalError::AccountSiteLinkFailed {
            status: Some(HTTP_NOT_FOUND),
        } => WEB_NOT_FOUND,
        PortalError::AccountSiteLinkFailed { status: Some(_) } => PORTAL_GENERIC,
        _ => EDEN_ONLY,
    }
}

/// The login's error box for `failure`, or `None` where the client opens
/// none (error [`NO_BOX`]: the dialog is only re-enabled).
pub(super) fn boxed_text(failure: &FlowFailure) -> Option<StringKey> {
    (net_error(failure) != NO_BOX).then(|| text(failure))
}

/// A rejected one-time code is the login's own error box
/// for the portal's code, over the `Login` dialog; the second factor's step
/// passes 42 through unremapped ([`FlowFailure::on_second_factor`]).
fn portal_net_error(failure: &FlowFailure) -> u32 {
    let server = || failure.server_code().map_or(PORTAL_GENERIC, u32::from);
    match failure.code() {
        // A 429's body code overwrites 243 as any 4xx's does.
        Some(code::REFUSED | code::UNRECOGNISED | code::SECOND_FACTOR | code::RATE_LIMITED) => {
            server()
        }
        Some(code::REFUSED_42) if failure.on_second_factor() => server(),
        Some(code::REFUSED_42) => PORTAL_DISTINGUISHED,
        Some(code::UNREACHABLE | code::TLS | code::DEADLINE) => WEB_TRANSPORT,
        Some(code::SERVICE) => WEB_SERVICE,
        Some(code::NOT_FOUND) => WEB_NOT_FOUND,
        Some(code::REFUSED_NO_DETAIL | code::MALFORMED) => PORTAL_GENERIC,
        Some(code::NO_GAME_ACCOUNT) => NO_GAME_ACCOUNT,
        Some(code::NO_GAME_ACCOUNT_ERROR) => NO_GAME_ACCOUNT_ERROR,
        Some(code::TOO_MANY) => TOO_MANY_GAME_ACCOUNTS,
        _ => EDEN_ONLY,
    }
}

/// The error box's text for `failure`: the client's for its network error code; a
/// portal failure only Eden has, Eden's row with its `EDEN-` number
/// ([`EdenText::LoginFailedEden`]). Table strings and a number only, so no
/// account, password or other runtime text can reach it.
pub(super) fn text(failure: &FlowFailure) -> StringKey {
    let error = net_error(failure);
    // `0x2d`: the ban text with the fields `AtoC 27` carried.
    if let FlowFailure::LoginBlocked { value, reason, .. } = failure
        && error == BLOCKED
    {
        return eden_ui::game::screens::login::block_text(*value, *reason);
    }
    if error == EDEN_ONLY
        && let Some(num) = failure.code().and_then(eden_number)
    {
        return StringKey::Eden {
            text: EdenText::LoginFailedEden,
            num: Some(num),
        };
    }
    login_error_text(error)
}

/// `"EDEN-5203"`'s 5203.
fn eden_number(code: &str) -> Option<u32> {
    code.strip_prefix("EDEN-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The auth server's refusals keep their number; the links' own
    /// failures take the default text, `0x4f8`; nothing here is runtime text.
    ///
    /// Fails when `LoginRefused` maps to `EDEN_ONLY`.
    #[test]
    fn the_auth_refusals_keep_their_number_and_the_rest_is_the_default() {
        assert_eq!(net_error(&FlowFailure::LoginRefused { error: 0x0b }), 0x0b);
        assert_eq!(
            text(&FlowFailure::LoginRefused { error: 0x0b }),
            StringKey::Id(0x4f1)
        );
        assert_eq!(net_error(&FlowFailure::SelectRefused { error: 0x23 }), 0x23);
        for failure in [
            FlowFailure::LinkConfig,
            FlowFailure::GameDisconnected,
            FlowFailure::HandoffIncomplete,
        ] {
            assert_eq!(net_error(&failure), EDEN_ONLY, "{failure:?}");
            assert_eq!(text(&failure), StringKey::Id(0x4f8), "{failure:?}");
        }
        assert_eq!(eden_number("EDEN-5203"), Some(5203));
        assert_eq!(eden_number("5203"), None);
    }

    /// A refused second factor shows the login's box for
    /// the portal's own code, and on that step 42 stays 42, where the
    /// password's step turns it into 242. The fixture is 42 on both
    /// endpoints, the one code whose numbers differ. Fails when the
    /// second-factor arm is dropped.
    #[test]
    fn a_refused_second_factor_shows_the_portals_code() {
        use eden_client::session::flow::{Endpoint, ErrInfo, PortalError};
        let info = |code| ErrInfo {
            code,
            ..ErrInfo::default()
        };
        let upgrade = FlowFailure::Portal(PortalError::RefusedDistinguished {
            endpoint: Endpoint::LoginUpgrade,
            info: info(42),
        });
        let login = FlowFailure::Portal(PortalError::RefusedDistinguished {
            endpoint: Endpoint::UsersLogin,
            info: info(42),
        });
        assert_eq!(net_error(&upgrade), 42);
        assert_eq!(text(&upgrade), login_error_text(42));
        assert_eq!(net_error(&login), PORTAL_DISTINGUISHED);
        let rejected = FlowFailure::Portal(PortalError::SecondFactorRejected {
            info: Some(info(0x31)),
        });
        assert_eq!(net_error(&rejected), 0x31);
        let bare = FlowFailure::Portal(PortalError::SecondFactorRejected { info: None });
        assert_eq!(net_error(&bare), PORTAL_GENERIC);
    }

    /// A lost auth link is the client's 7, one that never
    /// connected 58; a 429 shows its body's code, else 243; error 1 opens no
    /// box.
    #[test]
    fn lost_links_rate_limits_and_error_one_take_the_clients_numbers() {
        use eden_client::session::flow::{Endpoint, ErrInfo, LinkIoError, PortalError};
        assert_eq!(net_error(&FlowFailure::AuthDisconnected), AUTH_LOST);
        assert_eq!(net_error(&FlowFailure::AuthProtocol), AUTH_LOST);
        assert_eq!(
            net_error(&FlowFailure::AuthIo(LinkIoError::Receive)),
            AUTH_LOST
        );
        assert_eq!(
            net_error(&FlowFailure::AuthIo(LinkIoError::Connect)),
            AUTH_UNREACHABLE
        );
        let limited = |info| {
            FlowFailure::Portal(PortalError::RateLimited {
                endpoint: Endpoint::UsersLogin,
                info,
            })
        };
        let body = ErrInfo {
            code: 0x2c,
            ..ErrInfo::default()
        };
        assert_eq!(net_error(&limited(Some(body))), 0x2c);
        assert_eq!(net_error(&limited(None)), PORTAL_GENERIC);
        assert_eq!(
            boxed_text(&FlowFailure::LoginRefused { error: NO_BOX }),
            None
        );
        assert_eq!(
            boxed_text(&FlowFailure::LoginRefused { error: 0x0b }),
            Some(StringKey::Id(0x4f1))
        );
    }

    /// A blocked login keeps its number and, for `0x2d`, shows the ban text
    /// over the block's fields. Fails when the block arm is dropped.
    #[test]
    fn a_blocked_login_shows_the_ban_text() {
        let blocked = FlowFailure::LoginBlocked {
            error: BLOCKED,
            value: 61,
            reason: 1,
        };
        assert_eq!(net_error(&blocked), BLOCKED);
        assert_eq!(
            text(&blocked),
            eden_ui::game::screens::login::block_text(61, 1)
        );
    }
}
