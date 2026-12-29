//! GWToolbox's two live chat feeds, sans-IO (no
//! socket here). The composition root runs the websockets through
//! `eden-web` and hands each text message in; these modules hold the state
//! and say what to print.
//!
//! | here | GWToolbox `upstream/dev` `e49e6ad6f` |
//! |---|---|
//! | [`trade`] | `Windows/TradeWindow.cpp`: `wss://kamadan.gwtoolbox.com` / `ascalon.gwtoolbox.com` (67–70), `tradechat_api` (35–56), `search` (122–127), `parse_timestamp_raw` / `fill_message` (134–157), `IsTradeAlert` (176–188), `Update` / `fetch` (325–440), `messages(100)` (232) |
//! | [`party_broadcast`] | `Modules/PartyBroadcastModule.cpp`: `wss://party.gwtoolbox.com` (138), the outpost's listings uploaded |
//! | [`market`] | `Windows/GWMarketWindow.cpp`: `gwmarket.net` Socket.IO listings and orders, the purchase report |
//! | [`tts`] | `Modules/TextToSpeechModule.cpp`: the `GWDevHub` voice source, `tts.gwtoolbox.com/decode.mp3` |
//! | [`livesplit`] | `Windows/ObjectiveTimerWindow.cpp`: the `LiveSplit` websocket server on 127.0.0.1 |
//! | [`server_location`] | `Widgets/ServerInfoWidget.cpp`: the server's city and country from `api.ipgeolocation.io` (default off, the player's key) |
//! | [`lfg`] | `Windows/PartySearchWindow.cpp`: `wss://lfg.gwtoolbox.com` (49), `lfg_api` (40–46), `parse_json_message` (523–536), `fetch` (538–562), `IsLfpAlert` (565–576), `messages(100)` (261) |
//! | [`SearchPattern`] | `Utils/TextUtils.{h,cpp}` `SearchPattern` (186–214, 431–470): a word wrapped in slashes is a regex (icase by default, `I` turns it off), anything else a case-insensitive substring |
//!
//! Defaults are GWToolbox's (`TradeWindow.h` 24–30, `PartySearchWindow.h`
//! 30–32): nothing printed to chat, no alert filter, Kamadan's feed.
//!
//! **Untrusted input**: each message is one
//! websocket text frame, already capped by `eden-web`, parsed by
//! [`crate::qol::builds::json::parse`] (bounded: input length, nesting).
//! Malformed, empty or unstamped entries are dropped, as GWToolbox drops them.
//! A sender or message is kept up to [`MAX_FIELD`] characters; the log holds
//! [`LOG_LEN`] entries.
//!
//! Source: protocol, defaults and rules transcribed from GWToolbox++.

// The Completion window's hero portraits.
pub mod hero_portraits;
// The Hall of Monuments page.
pub mod hom;
pub mod lfg;
pub mod livesplit;
pub mod market;
pub mod party_broadcast;
pub mod server_location;
pub mod teamspeak;
pub mod teamspeak5;
pub mod trade;
pub mod tts;
pub mod twitch;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt::Write as _;

use crate::qol::builds::json::{self, Value};

/// `ToolboxSettings::send_anonymous_gameplay_info` (`ToolboxSettings.h`
/// 51): GWToolbox's switch for its automatic uploads (Party Broadcast, the
/// market's district stats), **on** by default, as Eden's is.
pub const GAMEPLAY_INFO_DEFAULT: bool = true;

/// GWToolbox's `CircularBuffer<Message>(100)` for both windows.
pub const LOG_LEN: usize = 100;
/// The longest sender or message kept, in characters (Eden's bound: the
/// game's chat line is shorter).
pub const MAX_FIELD: usize = 1024;
/// The largest regex an alert word may compile to (Eden's bound).
const REGEX_SIZE_LIMIT: usize = 1 << 16;

/// One message of a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedMessage {
    /// `s`: the sender.
    pub sender: String,
    /// `m`: the message.
    pub message: String,
    /// `t / 1000`: Unix seconds.
    pub timestamp: u32,
    /// `t` as sent (ms): the key a removal (`{"r": t}`) names.
    pub stamp_ms: u64,
}

impl FeedMessage {
    /// `{s, m, t}` from `value` (`fill_message` / `parse_json_message`):
    /// `None` when a field is missing or empty, or the stamp is 0. `t` may
    /// be a number or a quoted number (ms).
    #[must_use]
    pub fn from_value(value: &Value) -> Option<Self> {
        let sender = value.get("s")?.as_str()?;
        let message = value.get("m")?.as_str()?;
        if sender.is_empty() || message.is_empty() {
            return None;
        }
        let ms = stamp(value.get("t")?)?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to u32 seconds; GWToolbox's static_cast<uint32_t>"
        )]
        let timestamp = (ms / 1000.0).clamp(0.0, f64::from(u32::MAX)) as u32;
        if timestamp == 0 {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive, finite stamp"
        )]
        let stamp_ms = ms as u64;
        Some(Self {
            sender: clip(sender),
            message: clip(message),
            timestamp,
            stamp_ms,
        })
    }
}

/// A stamp `t` / `r` (ms): a positive number, or a quoted one.
fn stamp(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) if n.is_finite() && *n > 0.0 => Some(*n),
        #[allow(clippy::cast_precision_loss, reason = "ms stamps fit f64")]
        Value::String(s) => s.trim().parse::<u64>().ok().map(|v| v as f64),
        _ => None,
    }
}

/// (the feed's site, `removeMessages`, OURS for GWToolbox, which
/// ignores it): a frame's `r`, the stamp (ms) of a message to drop.
#[must_use]
pub fn removal(value: &Value) -> Option<u64> {
    let ms = stamp(value.get("r")?)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive, finite stamp"
    )]
    let ms = ms as u64;
    Some(ms)
}

/// `text` cut to [`MAX_FIELD`] characters.
fn clip(text: &str) -> String {
    text.chars().take(MAX_FIELD).collect()
}

/// A feed's message log, newest first, [`LOG_LEN`] long.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageLog {
    messages: VecDeque<FeedMessage>,
}

impl MessageLog {
    /// Adds `message` as the newest, dropping the oldest past [`LOG_LEN`].
    pub fn add(&mut self, message: FeedMessage) {
        if self.messages.len() == LOG_LEN {
            self.messages.pop_back();
        }
        self.messages.push_front(message);
    }

    /// Empties the log.
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    /// Drops every message stamped `stamp_ms`; `true` when one went.
    pub fn remove_stamp(&mut self, stamp_ms: u64) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.stamp_ms != stamp_ms);
        self.messages.len() != before
    }

    /// The messages, newest first.
    pub fn iter(&self) -> impl Iterator<Item = &FeedMessage> {
        self.messages.iter()
    }

    /// How many there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

/// GWToolbox's `SearchPattern` with the `Substring` fallback.
#[derive(Clone, Debug)]
pub struct SearchPattern {
    kind: PatternKind,
}

#[derive(Clone, Debug)]
enum PatternKind {
    /// Lower-cased text, matched as a substring.
    Substring(String),
    /// A slash-wrapped expression.
    Regex(regex::Regex),
    /// An expression that did not compile: never matches (GWToolbox keeps
    /// it, `IsValid == false`).
    Invalid,
}

impl SearchPattern {
    /// `pattern` as typed: `/expr/flags` is a regex (case-insensitive unless
    /// the flags hold `I`; GWToolbox's other flags pick `std::regex`
    /// dialects Eden does not have, and are ignored), anything else a
    /// case-insensitive substring.
    #[must_use]
    pub fn new(pattern: &str) -> Self {
        let last = pattern.rfind('/');
        let wrapped = pattern.starts_with('/') && last.is_some_and(|l| l != 0);
        let kind = match last.filter(|_| wrapped) {
            Some(last) => {
                let expression = &pattern[1..last];
                let flags = pattern.get(last.saturating_add(1)..).unwrap_or_default();
                regex::RegexBuilder::new(expression)
                    .case_insensitive(!flags.contains('I'))
                    .size_limit(REGEX_SIZE_LIMIT)
                    .build()
                    .map_or(PatternKind::Invalid, PatternKind::Regex)
            }
            None => PatternKind::Substring(pattern.to_lowercase()),
        };
        Self { kind }
    }

    /// Whether the pattern compiled.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        !matches!(self.kind, PatternKind::Invalid)
    }

    /// `Matches(subject)`.
    #[must_use]
    pub fn matches(&self, subject: &str) -> bool {
        match &self.kind {
            PatternKind::Substring(needle) => subject.to_lowercase().contains(needle.as_str()),
            PatternKind::Regex(re) => re.is_match(subject),
            PatternKind::Invalid => false,
        }
    }
}

/// `ParsePatterns`: one pattern per line, blank lines skipped (invalid ones
/// kept: they never match).
#[must_use]
pub fn parse_patterns(text: &str) -> Vec<SearchPattern> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(SearchPattern::new)
        .collect()
}

/// An alert filter (`IsTradeAlert` / `IsLfpAlert`): off, everything is an
/// alert; on, a message is one when any pattern matches it.
#[must_use]
pub fn is_alert(filter_alerts: bool, patterns: &[SearchPattern], message: &str) -> bool {
    !filter_alerts || patterns.iter().any(|p| p.matches(message))
}

/// Parses one feed frame.
fn parse_frame(text: &str) -> Option<Value> {
    json::parse(text).ok()
}

/// A JSON string literal of `text` (for the outgoing query).
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
