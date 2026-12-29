//! The feeds' state over literal frames: no socket anywhere.
#![allow(clippy::cast_possible_truncation, reason = "a small log length")]

use super::lfg::{LfgFeed, LfgPrefs};
use super::trade::{ASCALON_URL, KAMADAN_URL, Place, TradeFeed, TradeOutput, TradePrefs};
use super::{FeedMessage, LOG_LEN, MessageLog, SearchPattern, is_alert};

fn msg(sender: &str, message: &str, timestamp: u32) -> FeedMessage {
    FeedMessage {
        sender: sender.to_owned(),
        message: message.to_owned(),
        timestamp,
        stamp_ms: u64::from(timestamp) * 1000,
    }
}

/// `fill_message`: `t` as a number or a quoted number, in ms; empty fields
/// and a zero stamp are dropped.
#[test]
fn a_message_takes_t_as_number_or_string() {
    let parse = |text: &str| {
        crate::qol::builds::json::parse(text)
            .ok()
            .and_then(|v| FeedMessage::from_value(&v))
    };
    assert_eq!(
        parse(r#"{"s":"A","m":"WTS x","t":1700000000123}"#),
        Some(FeedMessage {
            stamp_ms: 1_700_000_000_123,
            ..msg("A", "WTS x", 1_700_000_000)
        })
    );
    assert_eq!(
        parse(r#"{"s":"A","m":"WTS x","t":"1700000000999"}"#),
        Some(FeedMessage {
            stamp_ms: 1_700_000_000_999,
            ..msg("A", "WTS x", 1_700_000_000)
        })
    );
    for bad in [
        r#"{"s":"","m":"x","t":1700000000000}"#,
        r#"{"s":"A","m":"","t":1700000000000}"#,
        r#"{"s":"A","m":"x","t":0}"#,
        r#"{"s":"A","m":"x","t":"soon"}"#,
        r#"{"s":"A","m":"x"}"#,
    ] {
        assert_eq!(parse(bad), None, "{bad}");
    }
}

/// `SearchPattern`: slashes make a case-insensitive regex (`I` makes it
/// case-sensitive), anything else a case-insensitive substring; a regex that
/// does not compile never matches.
///
/// Fails without the case-insensitive default.
#[test]
fn search_patterns_are_substrings_or_slash_regexes() {
    assert!(SearchPattern::new("Ecto").matches("WTB ectos 50e"));
    assert!(SearchPattern::new("/ecto(plasm)?/").matches("WTS ECTOPLASM"));
    assert!(!SearchPattern::new("/ecto/I").matches("WTS ECTO"));
    let bad = SearchPattern::new("/(unclosed/");
    assert!(!bad.is_valid() && !bad.matches("(unclosed"));
    assert!(
        is_alert(false, &[], "anything"),
        "no filter: everything alerts"
    );
    assert!(
        !is_alert(true, &[], "anything"),
        "a filter with no words: nothing"
    );
}

#[test]
fn the_log_keeps_the_newest_hundred() {
    let mut log = MessageLog::default();
    for i in 0..(LOG_LEN as u32 + 5) {
        log.add(msg("A", &i.to_string(), i + 1));
    }
    assert_eq!(log.len(), LOG_LEN);
    assert_eq!(
        log.iter().next().map(|m| m.timestamp),
        Some(LOG_LEN as u32 + 5),
        "newest first"
    );
}

/// The trade feed's search round trip (`search`, `fetch`): the query goes
/// out once; its answer replaces the log; a stale answer is ignored; `/pc`
/// prints at most 12 results.
///
/// Fails when an answer for another query is accepted.
#[test]
fn a_trade_search_round_trip() {
    let mut feed = TradeFeed::new();
    let prefs = TradePrefs::default();
    feed.connected();
    assert_eq!(
        feed.outgoing().as_deref(),
        Some(r#"{"query":" "}"#),
        "the latest, on connect"
    );
    assert_eq!(feed.outgoing(), None, "sent once");
    feed.search("ecto \"x\"", true);
    assert_eq!(
        feed.outgoing().as_deref(),
        Some(r#"{"query":"ecto \"x\""}"#)
    );
    let stale =
        r#"{"query":" ","num_results":1,"results":[{"s":"Z","m":"old","t":1700000000000}]}"#;
    assert!(
        feed.receive(stale, &prefs, Place::default()).is_empty(),
        "expected none"
    );
    assert!(feed.messages.is_empty(), "a stale answer is ignored");
    let results: Vec<String> = (0..14)
        .map(|i| {
            format!(
                r#"{{"s":"S{i}","m":"ecto {i}","t":{}}}"#,
                1_700_000_000_000_u64 + i
            )
        })
        .collect();
    let answer = format!(
        r#"{{"query":"ecto \"x\"","num_results":14,"results":[{}]}}"#,
        results.join(",")
    );
    let out = feed.receive(&answer, &prefs, Place::default());
    assert_eq!(out.len(), 12, "the first 12 printed");
    assert!(matches!(&out[0], TradeOutput::PrintResult(m) if m.sender == "S11"));
    assert_eq!(feed.messages.len(), 14);
    assert_eq!(
        feed.messages.iter().next().map(|m| m.sender.as_str()),
        Some("S0"),
        "the newest (first) on top"
    );
    assert!(!feed.search_pending());

    feed.search("nothing", true);
    let _ = feed.outgoing();
    let out = feed.receive(
        r#"{"query":"nothing","num_results":0,"results":[]}"#,
        &prefs,
        Place::default(),
    );
    assert_eq!(out, [TradeOutput::NoResults("nothing".to_owned())]);
}

/// Live messages: printed only with the feed's print switch on, away from
/// its own AE1 district, through the alert filter; shown when they match the
/// window's search words.
///
/// Fails when it prints in Kamadan AE1 too.
#[test]
fn live_trade_messages_print_by_gwtoolbox_s_rule() {
    let live = r#"{"s":"P","m":"WTS ecto 50e","t":1700000000000}"#;
    let mut feed = TradeFeed::new();
    let off = TradePrefs::default();
    assert!(
        feed.receive(live, &off, Place::default()).is_empty(),
        "printing is off by default"
    );
    assert_eq!(feed.messages.len(), 1);
    let on = TradePrefs {
        print_game_chat: true,
        ..off
    };
    assert_eq!(
        feed.receive(live, &on, Place::default()),
        [TradeOutput::PrintLive(msg(
            "P",
            "WTS ecto 50e",
            1_700_000_000
        ))]
    );
    let in_ae1 = Place {
        kamadan_ae1: true,
        ascalon_ae1: false,
    };
    assert!(
        feed.receive(live, &on, in_ae1).is_empty(),
        "the game shows it there"
    );
    let filtered = TradePrefs {
        filter_alerts: true,
        ..on
    };
    feed.set_alerts("WTB\n/^wts\\b/");
    assert_eq!(
        feed.receive(live, &filtered, Place::default()).len(),
        1,
        "matches /^wts\\b/"
    );
    feed.set_alerts("WTB");
    assert!(
        feed.receive(live, &filtered, Place::default()).is_empty(),
        "expected none"
    );
    assert_eq!(on.url(), KAMADAN_URL);
    assert_eq!(
        TradePrefs {
            is_kamadan_chat: false,
            ..on
        }
        .url(),
        ASCALON_URL
    );
    for junk in ["", "not json", "{\"s\":1}", "[1,2]"] {
        assert!(
            feed.receive(junk, &on, Place::default()).is_empty(),
            "{junk}"
        );
    }
}

/// `maintain_socket`: the window, printing with the trade channel on in a
/// loaded map, or a pending search keeps the socket; nothing else does.
#[test]
fn the_trade_socket_is_kept_only_when_wanted() {
    let mut feed = TradeFeed::new();
    let off = TradePrefs::default();
    assert!(
        !feed.wants_socket(&off, false, true, true),
        "GWToolbox's defaults: no socket"
    );
    assert!(
        feed.wants_socket(&off, true, false, false),
        "the window is shown"
    );
    let printing = TradePrefs {
        print_game_chat: true,
        ..off
    };
    assert!(feed.wants_socket(&printing, false, true, true));
    assert!(
        !feed.wants_socket(&printing, false, false, true),
        "trade channel off"
    );
    feed.search("x", false);
    assert!(
        feed.wants_socket(&off, false, false, false),
        "a search is pending"
    );
}

/// GWToolbox has turned the LFG socket off (`maintain_socket = false`);
/// a message that does arrive is logged and printed by the prefs.
///
/// Fails when the LFG feed wants its socket.
#[test]
fn the_lfg_feed_never_wants_its_socket_and_prints_by_prefs() {
    let mut feed = LfgFeed::new();
    assert!(!feed.wants_socket());
    let text = r#"{"s":"L","m":"LFG doa","t":1700000000000.0}"#;
    assert_eq!(
        feed.receive(text, &LfgPrefs::default()),
        None,
        "printing is off by default"
    );
    assert_eq!(feed.messages.len(), 1);
    let print = LfgPrefs {
        print_game_chat: true,
        filter_alerts: true,
    };
    feed.set_alerts("doa");
    assert_eq!(
        feed.receive(text, &print),
        Some(msg("L", "LFG doa", 1_700_000_000))
    );
    feed.set_alerts("uw");
    assert_eq!(feed.receive(text, &print), None);
    assert_eq!(feed.receive("{}", &print), None);
}

/// `GetInKamadanAE1` / `GetInAscalonAE1`: the four Kamadan outposts or
/// pre-Searing Ascalon, American district 1.
///
/// Fails without the region check.
#[test]
fn the_ae1_places_are_gwtoolbox_s() {
    use super::trade::Place;
    assert!(Place::at(449, 0, 1).kamadan_ae1);
    assert!(
        Place::at(820, 0, 1).kamadan_ae1,
        "the Canthan New Year copy"
    );
    assert!(!Place::at(449, 2, 1).kamadan_ae1, "Europe");
    assert!(!Place::at(449, 0, 2).kamadan_ae1, "district 2");
    assert!(Place::at(148, 0, 1).ascalon_ae1);
    assert_eq!(Place::at(857, 0, 1), Place::default());
}

/// The feed's site's `removeMessages`: `{"r": t}` drops the message stamped `t`
/// (ms, a number or a quoted number) and nothing else. Fails when `r` is
/// ignored.
#[test]
fn a_removal_frame_drops_its_message() {
    let mut feed = TradeFeed::new();
    let prefs = TradePrefs::default();
    for (s, t) in [("A", 1_700_000_000_123_u64), ("B", 1_700_000_000_456)] {
        let live = format!(r#"{{"s":"{s}","m":"WTS x","t":{t}}}"#);
        feed.receive(&live, &prefs, Place::default());
    }
    assert_eq!(feed.messages.len(), 2);
    feed.receive(r#"{"r":1700000000999}"#, &prefs, Place::default());
    assert_eq!(feed.messages.len(), 2, "no such stamp");
    feed.receive(r#"{"r":"1700000000123"}"#, &prefs, Place::default());
    let left: Vec<&str> = feed.messages.iter().map(|m| m.sender.as_str()).collect();
    assert_eq!(left, ["B"], "the same second's other post stays");
}

/// A post's age as GWToolbox's `RelativeTime` words it, "Just
/// now" under a second or ahead of the clock.
#[test]
fn a_posts_age_follows_gwtoolboxs_units() {
    use super::trade::age;
    use crate::eden_text::EdenText as T;
    let t = 1_700_000_000_u32;
    let at = |s: u64| age(u64::from(t) + s, t);
    assert_eq!(at(0), (T::TradeAgeNow, None));
    assert_eq!(age(u64::from(t) - 5, t), (T::TradeAgeNow, None));
    assert_eq!(at(1), (T::TradeAgeSecond, Some(1)));
    assert_eq!(at(59), (T::TradeAgeSeconds, Some(59)));
    assert_eq!(at(60), (T::TradeAgeMinute, Some(1)));
    assert_eq!(at(3599), (T::TradeAgeMinutes, Some(59)));
    assert_eq!(at(3600), (T::TradeAgeHour, Some(1)));
    assert_eq!(at(47 * 3600), (T::TradeAgeHours, Some(47)));
    assert_eq!(at(2 * 86_400), (T::TradeAgeDays, Some(2)));
    assert_eq!(at(14 * 86_400), (T::TradeAgeWeeks, Some(2)));
    assert_eq!(at(90 * 86_400), (T::TradeAgeMonths, Some(3)));
    assert_eq!(at(730 * 86_400), (T::TradeAgeYears, Some(2)));
}

/// (the feed's site's `checkSender`): a `user:<name>` search shows
/// live messages by sender (case-insensitive), not by words; the query goes
/// out as typed.
#[test]
fn a_user_search_filters_live_messages_by_sender() {
    let mut feed = TradeFeed::new();
    let prefs = TradePrefs::default();
    feed.search("user:Seller One", false);
    assert_eq!(
        feed.outgoing().as_deref(),
        Some(r#"{"query":"user:Seller One"}"#)
    );
    feed.receive(
        r#"{"query":"user:Seller One","num_results":0,"results":[]}"#,
        &prefs,
        Place::default(),
    );
    for (s, t) in [("seller one", 1), ("Someone Else", 2)] {
        let live = format!(r#"{{"s":"{s}","m":"WTS x","t":{t}000}}"#);
        feed.receive(&live, &prefs, Place::default());
    }
    let shown: Vec<&str> = feed.messages.iter().map(|m| m.sender.as_str()).collect();
    assert_eq!(shown, ["seller one"]);
}

/// "Apply trade filters to local trade messages" blocks a local
/// trade line whose literal matches no alert, only with both switches on; a
/// line without a literal passes. Fails when `filter_local_trade` is ignored.
#[test]
fn the_local_trade_filter_needs_both_switches() {
    use super::trade::local_trade_blocked;
    let alerts = super::parse_patterns("ecto\n/^wtb\\b/");
    let line = |s: &str| -> Vec<u16> {
        let mut v = vec![0x108, 0x107];
        v.extend(s.encode_utf16());
        v.push(0x1);
        v
    };
    let on = TradePrefs {
        filter_alerts: true,
        filter_local_trade: true,
        ..TradePrefs::default()
    };
    assert!(local_trade_blocked(&on, &alerts, &line("WTS armor")));
    assert!(!local_trade_blocked(&on, &alerts, &line("WTS Ectos 50e")));
    assert!(!local_trade_blocked(&on, &alerts, &line("WTB shields")));
    assert!(
        !local_trade_blocked(&on, &alerts, &[0x8101, 0x1]),
        "no literal"
    );
    let alerts_only = TradePrefs {
        filter_local_trade: false,
        ..on
    };
    assert!(!local_trade_blocked(
        &alerts_only,
        &alerts,
        &line("WTS armor")
    ));
    let local_only = TradePrefs {
        filter_alerts: false,
        ..on
    };
    assert!(!local_trade_blocked(
        &local_only,
        &alerts,
        &line("WTS armor")
    ));
}
