//! `FavorTracker.cpp`'s parse and text.

use super::{
    Favor, HIDE_MS, MAX_ACHIEVEMENTS, POLL_MS, Poll, QUIET_MS, Shown, line, value_after_num,
};

/// A coded line: `head`, then `0x101` and `value`'s chain, then the end.
fn coded(head: [u16; 2], value: u32) -> Vec<u16> {
    let mut v = head.to_vec();
    v.push(0x101);
    v.extend(eden_text::value::encode_u32(value));
    v.push(1);
    v
}

#[test]
fn the_value_follows_the_first_number_marker() {
    assert_eq!(value_after_num(&coded(line::REPLY_MINUTES, 42)), 42);
    // A chain over one word.
    assert_eq!(value_after_num(&coded(line::REPLY_MINUTES, 70_000)), 70_000);
    // No marker, or a marker with no value word after it.
    assert_eq!(value_after_num(&[0x8102, 0x223f]), 0);
    assert_eq!(value_after_num(&[0x8102, 0x101, 0x1]), 0);
}

#[test]
fn each_line_sets_minutes_or_achievements() {
    let mut f = Favor::default();
    assert!(f.parse(&coded(line::REPLY_NEEDED, 7)));
    assert_eq!((f.minutes(), f.needed()), (0, 7));
    assert_eq!(
        f.shown(),
        Shown::Achievements {
            done: MAX_ACHIEVEMENTS - 7
        }
    );
    assert!(f.parse(&coded(line::REPLY_MINUTES, 45)));
    // Minutes clear the achievements.
    assert_eq!((f.minutes(), f.needed()), (45, 0));
    assert!(f.parse(&coded(line::REPLY_NEEDED, 3)));
    assert_eq!((f.minutes(), f.needed()), (0, 3));
    assert!(f.parse(&coded(line::REPLY_MINUTES, 10)));
    assert_eq!(f.minutes(), 10);
    // Any other line is not ours; nor are the broadcasts.
    assert!(!f.parse(&coded([0x8102, 0x2241], 5)));
    assert!(!f.parse(&coded(line::BROADCAST_MINUTES, 5)));
    assert!(!f.parse(&coded(line::BROADCAST_NEEDED, 5)));
    assert_eq!(f.minutes(), 10);
}

#[test]
fn the_time_takes_the_largest_whole_unit() {
    let mut f = Favor::default();
    f.parse(&coded(line::REPLY_MINUTES, 45));
    assert_eq!(
        f.shown(),
        Shown::Time {
            count: 45,
            unit: 0x665
        }
    );
    // Under 3 hours stays in minutes; from 3 hours, whole hours (Eden's
    // correction of GWToolbox's three-hour divisor).
    f.parse(&coded(line::REPLY_MINUTES, 179));
    assert_eq!(
        f.shown(),
        Shown::Time {
            count: 179,
            unit: 0x665
        }
    );
    f.parse(&coded(line::REPLY_MINUTES, 180));
    assert_eq!(
        f.shown(),
        Shown::Time {
            count: 3,
            unit: 0x666
        }
    );
    f.parse(&coded(line::REPLY_MINUTES, 6 * 60 + 59));
    assert_eq!(
        f.shown(),
        Shown::Time {
            count: 6,
            unit: 0x666
        }
    );
    f.parse(&coded(line::REPLY_MINUTES, 60 * 24));
    assert_eq!(
        f.shown(),
        Shown::Time {
            count: 1,
            unit: 0x667
        }
    );
}

/// The poll sends at once, then every 30 s; only an answer within 3 s of a
/// send is hidden, once. Fails on a wrong interval or a hidden typed `/favor`'s
/// answer.
#[test]
fn the_poll_sends_every_thirty_seconds_and_hides_its_answer() {
    let mut p = Poll::default();
    let answer = coded(line::REPLY_MINUTES, 45);
    assert!(p.due(1_000));
    assert!(!p.due(1_000 + POLL_MS - 1));
    assert!(p.hides(&answer, 1_000 + HIDE_MS - 1));
    // Once per send.
    assert!(!p.hides(&answer, 1_000 + HIDE_MS - 1));
    assert!(p.due(1_000 + POLL_MS));
    // Late, or not an answer.
    assert!(!p.hides(&[0x8101, 0x7b91, 0x101, 0x101, 1], 1_000 + POLL_MS));
    assert!(!p.hides(&answer, 1_000 + POLL_MS + HIDE_MS));
    // "Check Now".
    p.sent(50_000);
    assert!(p.hides(&coded(line::REPLY_NEEDED, 3), 50_001));
}

/// The sound waits 3 s after the first loaded frame; favor starting is the
/// change from none to some. Fails on a sound on every answer.
#[test]
fn favor_starts_once_and_the_sound_waits_for_the_first_seconds() {
    let mut p = Poll::default();
    assert!(p.sound_allowed(0), "tracking off: no wait");
    let _ = p.due(10_000);
    assert!(!p.sound_allowed(10_000 + QUIET_MS));
    assert!(p.sound_allowed(10_000 + QUIET_MS + 1));
    let mut f = Favor::default();
    assert_eq!(
        f.parse_started(&coded(line::REPLY_NEEDED, 3)),
        (true, false)
    );
    assert_eq!(
        f.parse_started(&coded(line::REPLY_MINUTES, 45)),
        (true, true)
    );
    assert_eq!(
        f.parse_started(&coded(line::REPLY_MINUTES, 44)),
        (true, false)
    );
    assert_eq!(f.parse_started(&[0x8102]), (false, false));
}

/// `isMp3`: a frame sync in the first two of at least four bytes. Fails on a
/// short file, a wrong mask or a check on the wrong byte.
#[test]
fn a_sound_file_is_an_mp3_by_its_frame_sync() {
    assert!(super::is_mp3(&[0xFF, 0xFB, 0x90, 0x00]));
    assert!(super::is_mp3(&[0xFF, 0xE3, 0, 0, 7]));
    // The masked bits: `0xE6 & b` must be `0xE2`.
    assert!(!super::is_mp3(&[0xFF, 0xE0, 0, 0]));
    assert!(!super::is_mp3(&[0xFF, 0xE6, 0, 0]));
    assert!(!super::is_mp3(&[0xFE, 0xFB, 0, 0]));
    assert!(!super::is_mp3(b"ffna"));
    // Under four bytes.
    assert!(!super::is_mp3(&[0xFF, 0xFB, 0x90]));
    assert!(!super::is_mp3(&[]));
}

/// The favor message is the `/favor` answer with its number, the minutes
/// first; none with neither. Fails on the wrong line or number, or a message
/// with no favor.
#[test]
fn the_favor_message_is_the_answer_with_its_number() {
    use crate::ui_strings::StringKey;
    let id = |head: [u16; 2]| crate::spirit_track::name_id(&head).unwrap_or(0);
    let mut f = Favor::default();
    assert_eq!(f.message(), None);
    assert!(f.parse(&coded(line::REPLY_NEEDED, 7)));
    assert_eq!(
        f.message(),
        StringKey::numbered(id(line::REPLY_NEEDED), &[7])
    );
    assert!(f.parse(&coded(line::REPLY_MINUTES, 45)));
    assert_eq!(
        f.message(),
        StringKey::numbered(id(line::REPLY_MINUTES), &[45])
    );
    assert_ne!(id(line::REPLY_MINUTES), id(line::REPLY_NEEDED));
    assert_ne!(id(line::REPLY_MINUTES), 0);
}

#[test]
fn unknown_reads_twenty_of_twenty_as_gwtoolbox() {
    assert_eq!(
        Favor::default().shown(),
        Shown::Achievements {
            done: MAX_ACHIEVEMENTS
        }
    );
}
