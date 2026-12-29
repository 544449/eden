//! GWToolbox's looking-for-group feed (`Windows/PartySearchWindow.cpp`,
//! the websocket half), the state and its rules. The socket is the
//! composition root's. Eden's in-game party search (`qol::party_search`) is
//! separate and unchanged.

use super::{FeedMessage, MessageLog, SearchPattern, is_alert};

/// `ws_host` (49).
pub const LFG_URL: &str = "wss://lfg.gwtoolbox.com";
/// `https_host` (53): its website (the Party Search window's footer).
pub const LFG_SITE: &str = "https://lfg.gwtoolbox.com";
/// GWToolbox's `constexpr bool maintain_socket = false;` (499).
pub const MAINTAIN_SOCKET: bool = false;

/// `PartySearchWindow::Settings` (`PartySearchWindow.h` 30–32), GWToolbox's
/// defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LfgPrefs {
    /// Print the feed's messages to the trade channel (off).
    pub print_game_chat: bool,
    /// Only the alert patterns' messages are printed (off).
    pub filter_alerts: bool,
}

/// The LFG feed's state.
#[derive(Clone, Debug, Default)]
pub struct LfgFeed {
    /// The messages shown, newest first.
    pub messages: MessageLog,
    alert_words: Vec<SearchPattern>,
}

impl LfgFeed {
    /// An empty feed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `maintain_socket` (`Update`, 499): **always `false`** at
    /// `e49e6ad6f`. GWToolbox has turned the feed off with a `constexpr
    /// bool maintain_socket = false;` that keeps the old rule in a comment
    /// (the window shown and not collapsed, or `print_game_chat` with the
    /// trade channel on), and closes the socket if it is open (503–506). Eden
    /// follows: the LFG feed never connects, so the driver opens nothing.
    #[must_use]
    pub const fn wants_socket(&self) -> bool {
        MAINTAIN_SOCKET
    }

    /// The alert patterns (`alert_buf`, one per line).
    pub fn set_alerts(&mut self, text: &str) {
        self.alert_words = super::parse_patterns(text);
    }

    /// One received frame (`fetch`, 544–561): the message into the log; the
    /// message to print on the trade channel, when the prefs say so.
    pub fn receive(&mut self, text: &str, prefs: &LfgPrefs) -> Option<FeedMessage> {
        let value = super::parse_frame(text)?;
        let message = FeedMessage::from_value(&value)?;
        self.messages.add(message.clone());
        (prefs.print_game_chat
            && is_alert(prefs.filter_alerts, &self.alert_words, &message.message))
        .then_some(message)
    }
}
