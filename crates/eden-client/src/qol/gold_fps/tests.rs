#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use super::*;

/// `GoldWidget::Draw`'s rows: platinum then the gold left over, carried
/// first, storage second. Catches a remainder dropped or the two swapped.
#[test]
fn the_gold_rows_split_platinum_from_gold() {
    let row = |label: &str, amounts| GoldRow {
        label: label.to_owned(),
        amounts,
    };
    assert_eq!(
        gold_rows(12_345, 1_000_000, Language::ENGLISH),
        [row("Carried:", [12, 345]), row("Storage:", [1000, 0])]
    );
    assert_eq!(
        gold_rows(999, 0, Language::ENGLISH),
        [row("Carried:", [0, 999]), row("Storage:", [0, 0])]
    );
}

/// `FpsWidget::Draw`'s `"{:.0f} FPS"`.
#[test]
fn the_fps_line_rounds_to_a_whole_frame() {
    assert_eq!(fps_line(59.6, Language::ENGLISH), "60 FPS");
    assert_eq!(fps_line(143.2, Language::ENGLISH), "143 FPS");
    assert_eq!(fps_line(0.0, Language::ENGLISH), "0 FPS");
}

/// Dear `ImGui`'s rate is the mean over the last 60 frames, so one slow frame
/// moves it only by its share and leaves once 60 newer frames came. Catches a
/// rate of the last frame alone, or a window that never forgets.
#[test]
fn the_fps_meter_is_the_mean_of_the_last_sixty_frames() {
    let mut m = FpsMeter::default();
    assert_eq!(m.rate(), 0.0);
    for _ in 0..FPS_FRAMES {
        m.frame(1.0 / 100.0);
    }
    assert!((m.rate() - 100.0).abs() < 0.01, "{}", m.rate());
    // 59 frames of 10 ms and one of 610 ms: a mean of 20 ms.
    m.frame(0.61);
    assert!((m.rate() - 50.0).abs() < 0.01, "{}", m.rate());
    for _ in 0..FPS_FRAMES {
        m.frame(1.0 / 100.0);
    }
    assert!((m.rate() - 100.0).abs() < 0.01, "{}", m.rate());
    // Fewer than 60 frames: their own mean.
    let mut fresh = FpsMeter::default();
    fresh.frame(0.02);
    fresh.frame(0.04);
    assert!((fresh.rate() - 1.0 / 0.03).abs() < 0.01);
}

/// GWToolbox's defaults: hidden, 24 px, white; the rows read back.
#[test]
fn the_widgets_default_to_gwtoolboxs_settings() {
    let mut prefs = OptionsPrefs::new();
    let white = TextWidgetPrefs {
        shown: false,
        text_px: 24,
        colour: [255, 255, 255, 255],
    };
    assert_eq!(
        GoldFpsPrefs::from_prefs(&prefs),
        GoldFpsPrefs {
            gold: white,
            fps: white
        }
    );
    prefs.set(PrefId::Eden(EdenPref::FpsWidget), 1);
    prefs.set(PrefId::Eden(EdenPref::GoldTextSize), 40);
    let got = GoldFpsPrefs::from_prefs(&prefs);
    assert!(got.fps.shown && !got.gold.shown);
    assert_eq!(got.gold.text_px, 40);
}
