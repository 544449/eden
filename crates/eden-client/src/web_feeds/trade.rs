//! GWToolbox's trade chat feed (`Windows/TradeWindow.cpp`), the state
//! and its rules. The socket is the composition root's.

use super::{FeedMessage, MessageLog, SearchPattern, is_alert, json_string};
use crate::eden_text::EdenText;

/// `ws_host_kmd` (67): Kamadan's (Factions) trade feed.
pub const KAMADAN_URL: &str = "wss://kamadan.gwtoolbox.com";
/// `ws_host_asc` (69): Ascalon's (pre-Searing) trade feed.
pub const ASCALON_URL: &str = "wss://ascalon.gwtoolbox.com";
/// `https_host_kmd` (68): Kamadan's trade website.
pub const KAMADAN_SITE: &str = "https://kamadan.gwtoolbox.com";
/// `https_host_asc` (70): Ascalon's.
pub const ASCALON_SITE: &str = "https://ascalon.gwtoolbox.com/";
/// A search's sent text when the query is empty (`search`, 124): the
/// latest messages.
const EMPTY_QUERY: &str = " ";
/// The feed's site's sender search (`term.indexOf("user:") ===
/// 0`); the server answers it as any query.
pub const USER_PREFIX: &str = "user:";

/// `TradeWindow::Settings` (`TradeWindow.h` 24–30), GWToolbox's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "GWToolbox's switches")]
pub struct TradePrefs {
    /// Print Kamadan's trade messages to the chat (off).
    pub print_game_chat: bool,
    /// Print Ascalon's (off).
    pub print_game_chat_asc: bool,
    /// Only the alert patterns' messages are printed (off).
    pub filter_alerts: bool,
    /// Filter the local trade channel too (off; the chat filter's side).
    pub filter_local_trade: bool,
    /// Kamadan's feed, else Ascalon's (on).
    pub is_kamadan_chat: bool,
}

impl Default for TradePrefs {
    fn default() -> Self {
        Self {
            print_game_chat: false,
            print_game_chat_asc: false,
            filter_alerts: false,
            filter_local_trade: false,
            is_kamadan_chat: true,
        }
    }
}

impl TradePrefs {
    /// The feed's URL.
    #[must_use]
    pub const fn url(&self) -> &'static str {
        if self.is_kamadan_chat {
            KAMADAN_URL
        } else {
            ASCALON_URL
        }
    }

    /// The feed's website (the Trade window's footer).
    #[must_use]
    pub const fn site(&self) -> &'static str {
        if self.is_kamadan_chat {
            KAMADAN_SITE
        } else {
            ASCALON_SITE
        }
    }

    /// Whether the selected feed prints to chat.
    #[must_use]
    pub const fn prints(&self) -> bool {
        if self.is_kamadan_chat {
            self.print_game_chat
        } else {
            self.print_game_chat_asc
        }
    }
}

/// Where the player is, for the printing rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// In Kamadan's American English district 1 (`GetInKamadanAE1`), where
    /// the game's own trade chat already shows the feed.
    pub kamadan_ae1: bool,
    /// In pre-Searing Ascalon's American English district 1.
    pub ascalon_ae1: bool,
}

/// The Kamadan outposts `GetInKamadanAE1` names (`TradeWindow.cpp`
/// 299–311): `MapID::Kamadan_Jewel_of_Istan_outpost` and its Halloween,
/// Wintersday and Canthan New Year copies.
pub const KAMADAN_MAPS: [u32; 4] = [449, 818, 819, 820];
/// `MapID::Ascalon_City_pre_searing` (`GetInAscalonAE1`, 313–323).
pub const ASCALON_PRE_MAP: u32 = 148;
/// `ServerRegion::America`.
pub const REGION_AMERICA: i32 = 0;
/// The district the game's own trade chat is the feed's (AE1).
pub const FEED_DISTRICT: u32 = 1;

impl Place {
    /// `GetInKamadanAE1` / `GetInAscalonAE1` for the map `mission` in
    /// `region`, district `district` (the language is not checked, as in
    /// GWToolbox).
    #[must_use]
    pub fn at(mission: u32, region: i32, district: u32) -> Self {
        let ae1 = region == REGION_AMERICA && district == FEED_DISTRICT;
        Self {
            kamadan_ae1: ae1 && KAMADAN_MAPS.contains(&mission),
            ascalon_ae1: ae1 && mission == ASCALON_PRE_MAP,
        }
    }
}

/// What the root does with a received frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TradeOutput {
    /// Print a live message on the trade channel (sender, message).
    PrintLive(FeedMessage),
    /// Print a search result line (sender, message, stamp) (`/pc`'s first
    /// 12 results, 371–391).
    PrintResult(FeedMessage),
    /// `/pc` found nothing for the query (366–370).
    NoResults(String),
}

/// (OURS): a post's age at `now` (Unix
/// seconds) as the Trade window shows it under the sender, with its
/// `%num1%`. GWToolbox's `RelativeTime` units and thresholds
/// (`Utils/TextUtils.cpp` 680–716): seconds under a minute, minutes under an
/// hour, hours under 2 days, days under 2 weeks, weeks under 3 months
/// (30-day months), months under 2 years (365-day years), else years; "Just
/// now" under a second (the feed's site's) and for a stamp ahead of `now`.
#[must_use]
pub fn age(now: u64, stamp: u32) -> (EdenText, Option<u32>) {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const WEEK: u64 = 7 * DAY;
    const MONTH: u64 = 30 * DAY;
    const YEAR: u64 = 365 * DAY;
    // (below this, divisor, one, many)
    const UNITS: [(u64, u64, EdenText, EdenText); 7] = [
        (
            MINUTE,
            1,
            EdenText::TradeAgeSecond,
            EdenText::TradeAgeSeconds,
        ),
        (
            HOUR,
            MINUTE,
            EdenText::TradeAgeMinute,
            EdenText::TradeAgeMinutes,
        ),
        (
            2 * DAY,
            HOUR,
            EdenText::TradeAgeHour,
            EdenText::TradeAgeHours,
        ),
        (2 * WEEK, DAY, EdenText::TradeAgeDay, EdenText::TradeAgeDays),
        (
            3 * MONTH,
            WEEK,
            EdenText::TradeAgeWeek,
            EdenText::TradeAgeWeeks,
        ),
        (
            2 * YEAR,
            MONTH,
            EdenText::TradeAgeMonth,
            EdenText::TradeAgeMonths,
        ),
        (
            u64::MAX,
            YEAR,
            EdenText::TradeAgeYear,
            EdenText::TradeAgeYears,
        ),
    ];
    let amount = now.saturating_sub(u64::from(stamp));
    if amount == 0 {
        return (EdenText::TradeAgeNow, None);
    }
    let (_, divisor, one, many) = UNITS
        .iter()
        .copied()
        .find(|&(below, ..)| amount < below)
        .unwrap_or((
            u64::MAX,
            YEAR,
            EdenText::TradeAgeYear,
            EdenText::TradeAgeYears,
        ));
    let n = amount.checked_div(divisor).unwrap_or(0);
    let text = if n == 1 { one } else { many };
    (text, Some(u32::try_from(n).unwrap_or(u32::MAX)))
}

/// GWToolbox's local trade filter (`TradeWindow.cpp`'s chat
/// callback, `filter_alerts && filter_local_trade`): a trade channel
/// message is blocked when its literal (after the last `0x107`, up to the
/// next `0x1`) matches no alert pattern. A message without that literal
/// passes, as there.
#[must_use]
pub fn local_trade_blocked(prefs: &TradePrefs, patterns: &[SearchPattern], text: &[u16]) -> bool {
    if !(prefs.filter_alerts && prefs.filter_local_trade) {
        return false;
    }
    let Some(start) = text.iter().rposition(|&u| u == 0x107) else {
        return false;
    };
    let rest = text.get(start.saturating_add(1)..).unwrap_or_default();
    let Some(end) = rest.iter().position(|&u| u == 0x1) else {
        return false;
    };
    let literal = String::from_utf16_lossy(rest.get(..end).unwrap_or_default());
    !is_alert(true, patterns, &literal)
}

/// The most search results printed to chat (`i < 12`, 384).
pub const PRINTED_RESULTS: usize = 12;

/// The trade feed's state.
#[derive(Clone, Debug, Default)]
pub struct TradeFeed {
    /// The messages shown, newest first.
    pub messages: MessageLog,
    /// the alert text last parsed (`alert_buf`).
    alert_text: String,
    alert_words: Vec<SearchPattern>,
    searched_words: Vec<SearchPattern>,
    /// A `user:<name>` search's name, lower-cased (the feed's
    /// site's `checkSender`): live messages then show by sender.
    searched_sender: Option<String>,
    /// The query waiting for its answer, if any.
    pending_query: Option<String>,
    /// The query has been sent.
    pending_sent: bool,
    /// Print the pending query's results to chat (`/pc`).
    print_results: bool,
}

impl TradeFeed {
    /// An empty feed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The alert patterns (`alert_buf`, one per line), parsed again only
    /// when the text changed (fed every frame).
    pub fn set_alerts(&mut self, text: &str) {
        if self.alert_text != text {
            text.clone_into(&mut self.alert_text);
            self.alert_words = super::parse_patterns(text);
        }
    }

    /// `search(query, print)` (122–127): queues a search; the window's
    /// filter words follow it.
    pub fn search(&mut self, query: &str, print_results: bool) {
        self.pending_query = Some(if query.is_empty() {
            EMPTY_QUERY.to_owned()
        } else {
            query.to_owned()
        });
        self.searched_sender = query.strip_prefix(USER_PREFIX).map(str::to_lowercase);
        self.searched_words = if self.searched_sender.is_some() {
            Vec::new()
        } else {
            super::parse_patterns(query)
        };
        self.pending_sent = false;
        self.print_results = print_results;
    }

    /// Whether a search waits for its answer.
    #[must_use]
    pub const fn search_pending(&self) -> bool {
        self.pending_query.is_some()
    }

    /// `maintain_socket` (334–335): the window shown and not collapsed, or
    /// the selected feed printing to chat with the trade channel on in a
    /// loaded map, or a search pending.
    #[must_use]
    pub const fn wants_socket(
        &self,
        prefs: &TradePrefs,
        window_shown: bool,
        trade_channel_on: bool,
        map_loaded: bool,
    ) -> bool {
        window_shown
            || ((prefs.print_game_chat || prefs.print_game_chat_asc)
                && map_loaded
                && trade_channel_on)
            || self.search_pending()
    }

    /// A new connection (762–764): with nothing shown and no search waiting,
    /// ask for the latest.
    pub fn connected(&mut self) {
        if self.pending_query.is_some() {
            self.pending_sent = false;
        } else if self.messages.is_empty() {
            self.search("", false);
        }
    }

    /// The closed socket was dropped on purpose (339–342): the log clears.
    pub fn closed(&mut self) {
        self.messages.clear();
    }

    /// The text to send now (`fetch`, 351–360): the pending query, once.
    pub fn outgoing(&mut self) -> Option<String> {
        if self.pending_sent {
            return None;
        }
        let query = self.pending_query.as_ref()?;
        self.pending_sent = true;
        Some(format!("{{\"query\":{}}}", json_string(query)))
    }

    /// One received frame (363–440).
    pub fn receive(&mut self, text: &str, prefs: &TradePrefs, place: Place) -> Vec<TradeOutput> {
        let mut out = Vec::new();
        let Some(value) = super::parse_frame(text) else {
            return out;
        };
        let query = value
            .get("query")
            .and_then(|q| q.as_str())
            .unwrap_or_default();
        if !query.is_empty() {
            if self.pending_query.as_deref() != Some(query) {
                return out; // A newer search has been made since.
            }
            self.pending_query = None;
            self.messages.clear();
            let results = value
                .get("results")
                .map_or_default(super::super::qol::builds::json::Value::items);
            let print = core::mem::take(&mut self.print_results);
            if print && results.is_empty() {
                out.push(TradeOutput::NoResults(query.to_owned()));
                return out;
            }
            for (i, entry) in results.iter().enumerate().rev() {
                let Some(message) = FeedMessage::from_value(entry) else {
                    continue;
                };
                if print && i < PRINTED_RESULTS {
                    out.push(TradeOutput::PrintResult(message.clone()));
                }
                self.messages.add(message);
            }
            return out;
        }
        // (the feed's site's `removeMessages`; GWToolbox drops the
        // frame): `{"r": t}` takes that message out of the log.
        if let Some(ms) = super::removal(&value) {
            self.messages.remove_stamp(ms);
        }
        let Some(message) = FeedMessage::from_value(&value) else {
            return out;
        };
        let shown = self
            .searched_words
            .iter()
            .all(|w| w.matches(&message.message))
            && self
                .searched_sender
                .as_deref()
                .is_none_or(|s| message.sender.to_lowercase() == s);
        let away_from_ae1 = if prefs.is_kamadan_chat {
            !place.kamadan_ae1
        } else {
            !place.ascalon_ae1
        };
        let print = prefs.prints()
            && away_from_ae1
            && is_alert(prefs.filter_alerts, &self.alert_words, &message.message);
        if print {
            out.push(TradeOutput::PrintLive(message.clone()));
        }
        if shown {
            self.messages.add(message);
        }
        out
    }
}
