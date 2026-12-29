use super::{
    DownloadFeed, DownloadWatch, FrameRate, Light, TipInputs, TipLine, light, text, tip_lines,
};
use crate::qol::server_info::ServerHost;
use crate::ui_strings::StringKey;

/// The ping light's update: no light while both times are 0; 249 green, 250 and 749
/// orange, 750 red; the current time decides, not the average. Catches `<=` for
/// `<` at either edge or the average read.
#[test]
fn the_light_follows_the_current_ping() {
    assert_eq!(light(0, 0), None);
    assert_eq!(
        light(0, 30),
        Some(Light::Good),
        "an average alone lights it"
    );
    assert_eq!(light(249, 900), Some(Light::Good));
    assert_eq!(light(250, 0), Some(Light::Slow));
    assert_eq!(light(749, 0), Some(Light::Slow));
    assert_eq!(light(750, 10), Some(Light::Bad));
    assert_eq!(
        [Light::Good, Light::Slow, Light::Bad].map(Light::cell),
        [0, 1, 2]
    );
}

fn key(id: u32, nums: &[u32]) -> TipLine {
    TipLine::Key(StringKey::numbered(id, nums).expect("a key"))
}

/// The tip update: the frame rate first; each later part after two separators;
/// no ping part while both times are 0, no address while unknown, no
/// download line for 0 bytes; KB below 1,024,000 bytes, else MB and the
/// tenth. Catches a part shown with nothing to say, a separator dropped, or the
/// MB tenth mis-scaled.
#[test]
fn the_tip_is_the_frame_rate_then_each_known_part() {
    let sep = TipLine::Key(StringKey::Id(text::SEPARATOR));
    assert_eq!(
        tip_lines(TipInputs {
            frame_rate: 60,
            ..TipInputs::default()
        }),
        [key(text::FRAME_RATE, &[60])]
    );
    let host = ServerHost([192, 0, 2, 10]);
    assert_eq!(
        tip_lines(TipInputs {
            frame_rate: 59,
            ping: (120, 140),
            address: Some(host),
            download_bytes: 3_686_400,
        }),
        [
            key(text::FRAME_RATE, &[59]),
            sep,
            sep,
            key(text::PING, &[120, 140]),
            sep,
            sep,
            TipLine::Address(host),
            sep,
            sep,
            key(text::MEGABYTES, &[3, 6]),
        ]
    );
    let small = tip_lines(TipInputs {
        download_bytes: 1_023_999,
        ..TipInputs::default()
    });
    assert_eq!(small.last(), Some(&key(text::KILOBYTES, &[999])));
}

/// The icon shows once a request is outstanding, stays while bytes move or for
/// 3 s after the last one with none outstanding, then hides and the track ends;
/// a moved count asks for a new tip. With no downloader nothing shows. Catches
/// the 3 s linger dropped, the icon kept after it, or the count read from 0
/// instead of the track's begin.
#[test]
fn the_download_icon_shows_while_files_arrive_and_three_seconds_after() {
    let mut w = DownloadWatch::default();
    assert!(!w.advance(0.1, None));
    assert!(!w.shown());
    let feed = |outstanding, bytes| Some(DownloadFeed { outstanding, bytes });
    assert!(!w.advance(0.1, feed(false, 5_000)), "nothing outstanding");
    assert!(!w.shown());
    assert!(!w.advance(0.1, feed(true, 5_000)), "begun, nothing yet");
    assert!(w.shown());
    assert!(w.advance(0.1, feed(true, 7_048)), "bytes moved");
    assert_eq!(w.bytes(), 2_048, "counted from the track's begin");
    assert!(!w.advance(2.0, feed(false, 7_048)));
    assert!(w.shown(), "within 3 s");
    assert!(!w.advance(1.5, feed(false, 7_048)));
    assert!(!w.shown(), "3 s after the last byte");
    assert!(!w.advance(0.1, feed(false, 7_048)), "the track ended");
    assert!(!w.shown());
}

/// The frame rate is the last whole second's frames. Catches a count never
/// reset.
#[test]
fn the_frame_rate_counts_the_last_second() {
    let mut f = FrameRate::default();
    for _ in 0..60 {
        f.frame(1.0 / 60.0 + 1e-6);
    }
    assert_eq!(f.rate(), 60);
    for _ in 0..30 {
        f.frame(1.0 / 30.0 + 1e-6);
    }
    assert_eq!(f.rate(), 30);
}
