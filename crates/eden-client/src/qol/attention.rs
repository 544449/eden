//! The window title and the taskbar flash (GWToolbox `GameSettings`
//! "Notifications" and "Set Guild Wars window title as current logged-in
//! character").
//!
//! - **Title** (`SetWindowTitle`, `GameSettings.cpp` 78–91): the logged-in
//!   character's name, set at load and on every map load (2468–2472). GWToolbox
//!   never puts the old title back; Eden does when the switch goes off (OURS:
//!   [`window_title`] answers the default title then).
//! - **Flash** (`GuiUtils::FlashWindow`, `GuiUtils.cpp` 236–252:
//!   `FLASHW_TRAY | FLASHW_TIMERNOFG`, nothing while the window is active),
//!   five times, for four causes ([`Attention`]). The platform makes the same call
//!   (`WindowTarget::request_attention`), so the active-window test is the
//!   platform's.
//! - **Focus** ([`FocusPrefs`]): the window brought to the
//!   foreground on launch, on zoning into an explorable area, on a trade.
//!
//! Source: transcribed from GWToolbox++ `GameSettings.cpp`,
//! `ChatSettings.cpp`, `GuiUtils.cpp` (`origin/dev` `090f4ef59`, MIT). GWCA
//! names are labels only (`StoC 256` is the client's `ActivateChain`).

use crate::chat::CommType;

/// Why the taskbar flashes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// A map change (`OnMapTravel`, `StoC GameSrvTransfer`).
    Zoning,
    /// `OnCinematic` (`StoC 256`, GWCA's `CinematicPlay`): start or end.
    Cinematic,
    /// `kTradeSessionStart`: a trade session opened.
    Trade,
    /// A party member's "I'm following / targeting `<you>`" ping
    /// ([`pinged_name`]).
    NamePing,
}

/// `GameSettings::Settings`' four flash switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct FlashPrefs {
    /// `flash_window_on_zoning`.
    pub zoning: bool,
    /// `flash_window_on_cinematic`.
    pub cinematic: bool,
    /// `flash_window_on_trade`.
    pub trade: bool,
    /// `flash_window_on_name_ping`.
    pub name_ping: bool,
}

impl FlashPrefs {
    /// Whether `cause` flashes the taskbar.
    #[must_use]
    pub const fn flashes(&self, cause: Attention) -> bool {
        match cause {
            Attention::Zoning => self.zoning,
            Attention::Cinematic => self.cinematic,
            Attention::Trade => self.trade,
            Attention::NamePing => self.name_ping,
        }
    }
}

/// `GameSettings::Settings`' three "Show Guild Wars in
/// foreground" switches (`GameSettings.cpp` 816–830, defaults
/// `GameSettings.h` 98–103). The focus call is `GuiUtils::FocusWindow`
/// (`GuiUtils.cpp` 253–261: `SetForegroundWindow` + `ShowWindow(SW_RESTORE)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct FocusPrefs {
    /// `focus_window_on_launch` (on): once, when the window opens (1714).
    pub launch: bool,
    /// `focus_window_on_zoning` (off): `OnMapTravel`, explorable only (2369).
    pub zoning: bool,
    /// `focus_window_on_trade` (off): `kTradeSessionStart` (1198).
    pub trade: bool,
}

impl Default for FocusPrefs {
    fn default() -> Self {
        Self {
            launch: true,
            zoning: false,
            trade: false,
        }
    }
}

impl FocusPrefs {
    /// Whether `cause` brings the window forward; a zoning only into an
    /// explorable area (`pak->is_explorable`). The cinematic and the name
    /// ping only flash.
    #[must_use]
    pub const fn focuses(&self, cause: Attention, explorable: bool) -> bool {
        match cause {
            Attention::Zoning => self.zoning && explorable,
            Attention::Trade => self.trade,
            Attention::Cinematic | Attention::NamePing => false,
        }
    }
}

/// The group-chat messages a name ping is (`OnLocalChatMessage`'s test,
/// `ChatSettings.cpp` 178): "I'm following X" and "I'm targeting X", as
/// their first wire units.
pub const PING_MESSAGES: [u16; 2] = [0x778, 0x781];

/// The player-name segment's opening (`L"\xba9\x107"`): the name template
/// (`agent_text::names::PLAYER_NAME_TEMPLATE`, `0xaa9`) and its literal.
pub const NAME_SEGMENT: [u16; 2] = [0xba9, 0x107];

/// The player a group ping names, sanitized as `TextUtils::
/// SanitizePlayerName` does ([`sanitize_name`]); `None` for anything else
/// (`ChatSettings.cpp` 176–193).
#[must_use]
pub fn pinged_name(channel: u8, text: &[u16]) -> Option<Vec<u16>> {
    if channel != CommType::Group.wire() || !text.first().is_some_and(|u| PING_MESSAGES.contains(u))
    {
        return None;
    }
    let start = text
        .windows(NAME_SEGMENT.len())
        .position(|w| w == NAME_SEGMENT)?
        .checked_add(NAME_SEGMENT.len())?;
    let rest = text.get(start..)?;
    let end = rest
        .iter()
        .position(|&u| u == eden_text::TERM_INTERMEDIATE)?;
    let name = sanitize_name(rest.get(..end)?);
    (!name.is_empty()).then_some(name)
}

/// `TextUtils::SanitizePlayerName` (`TextUtils.cpp` 534–563): drops every
/// `[...]` and `(...)` run and the one unit before each opening.
#[must_use]
pub fn sanitize_name(name: &[u16]) -> Vec<u16> {
    const OPEN_SQUARE: u16 = b'[' as u16;
    const CLOSE_SQUARE: u16 = b']' as u16;
    const OPEN_ROUND: u16 = b'(' as u16;
    const CLOSE_ROUND: u16 = b')' as u16;
    let mut out = Vec::with_capacity(name.len());
    let mut until = None;
    for &u in name {
        if let Some(close) = until {
            if u == close {
                until = None;
            }
            continue;
        }
        match u {
            OPEN_SQUARE => until = Some(CLOSE_SQUARE),
            OPEN_ROUND => until = Some(CLOSE_ROUND),
            _ => {
                out.push(u);
                continue;
            }
        }
        out.pop();
    }
    out
}

/// The title the window should carry: the character's name while the
/// switch is on and the name known, else `default` (OURS: GWToolbox leaves
/// its last title, `GameSettings.cpp` 80–82).
#[must_use]
pub fn window_title(enabled: bool, name: Option<&[u16]>, default: &str) -> String {
    match name.filter(|n| enabled && !n.is_empty()) {
        Some(name) => String::from_utf16_lossy(name),
        None => default.to_owned(),
    }
}
