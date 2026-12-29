use std::time::{Duration, Instant};

use eden_client::options::{EdenPref, PrefId};
use eden_client::timers::{AGE_REPLIES, GLOBAL_CHANNEL, colour, map};
use eden_client::ui_strings::StringService;
use eden_ui::game::Tree;

use eden_feeds::chat_feed::ChatFeedItem;

use crate::world_ui::WorldUi;
use eden_feeds::chat_feed::link_message;

use eden_base::world_types::TimerClock;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_feeds::world_request::WorldRequest;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn set(ui: &mut WorldUi, pref: EdenPref, value: u32) {
    ui.set_option_pref(PrefId::Eden(pref), value);
}

fn chats(ui: &mut WorldUi) -> Vec<Vec<u16>> {
    ui.take_requests()
        .into_iter()
        .filter_map(|r| match r {
            WorldRequest::Chat { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

/// A world in an explorable area of `mission`, with the timers' clock at the
/// returned instant.
pub(super) fn world(mission: u32) -> (WorldUi, Instant) {
    let mut ui = WorldUi::default();
    let t0 = Instant::now();
    ui.hud.timers.now = Some(t0);
    ui.set_mission(Some(mission));
    ui.set_mission_map(Some(eden_client::instance::EXPLORABLE));
    (ui, t0)
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "`timers_frame`'s argument, as the session gives it"
)]
fn clock(instance: u64, ms: u32) -> Option<TimerClock> {
    Some(TimerClock {
        instance,
        instance_ms: Some(ms),
        ping: (87, 142),
        vanquish: (37, 75),
        load: None,
    })
}

/// Fails when the automatic `/age` is sent with its switch off (its default),
/// or not sent with it on. `auto_age_on_vanquish` gates the one `CtoS 100`,
/// `/age` as typed.
#[test]
fn nothing_is_sent_on_a_vanquish_while_the_switch_is_off() {
    let (mut ui, _) = world(map::URGOZS_WARREN);
    ui.timers_vanquished();
    assert_eq!(
        chats(&mut ui),
        Vec::<Vec<u16>>::new(),
        "off by default: nothing queued"
    );
    set(&mut ui, EdenPref::AutoAgeOnVanquish, 1);
    ui.timers_vanquished();
    assert_eq!(chats(&mut ui), [u("/age")]);
}

/// Fails when `/age2` is sent to the server (retail would: it is no client
/// command), or `/age` is swallowed. GWToolbox's commands print here and never
/// reach the wire; `/age` stays the server's.
#[test]
fn age2_prints_the_timer_and_is_never_sent() {
    let (mut ui, t0) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    ui.hud.timers.now = t0.checked_add(Duration::from_millis(61_230));
    assert!(ui.timers_command(&u("/age2")));
    assert_eq!(ui.hud.timers.printed, ["Time: 0:01:01.23"]);
    assert!(ui.timers_command(&u("/resettimer")));
    assert_eq!(ui.hud.timers.printed.len(), 2, "/resettimer flashes");
    assert!(ui.timers_command(&u("/timerreset")));
    assert_eq!(ui.hud.timers.printed.len(), 2, "/timerreset does not");
    assert!(!ui.timers_command(&u("/age")), "the server's command");
    assert_eq!(chats(&mut ui), Vec::<Vec<u16>>::new());
}

/// Fails when every global line prints, or it prints with the switch off.
/// `/age`'s reply prints `/age2` (on by default) and sends nothing.
#[test]
fn the_age_reply_prints_age2_by_default_and_sends_nothing() {
    let (mut ui, _) = world(1);
    let mut reply = AGE_REPLIES[0].to_vec();
    reply.extend([0x101, 0x107, 0x1]);
    let item = |channel| ChatFeedItem::Message(link_message(channel, &reply));
    ui.timers_chat(&[item(GLOBAL_CHANNEL.saturating_sub(1)), item(GLOBAL_CHANNEL)]);
    assert_eq!(ui.hud.timers.printed.len(), 1);
    set(&mut ui, EdenPref::AutoAge2OnAge, 0);
    ui.timers_chat(&[item(GLOBAL_CHANNEL)]);
    assert_eq!(ui.hud.timers.printed.len(), 1, "off: nothing printed");
    assert_eq!(chats(&mut ui), Vec::<Vec<u16>>::new(), "and nothing sent");
}

/// Fails when the widget shows by default, the instance switch is ignored, or
/// Urgoz's doors are missing. Hidden by default; shown, the run timer then
/// Urgoz's door line; with the instance switch, the instance clock.
#[test]
fn the_timer_widget_shows_the_run_and_urgozs_doors() {
    let (mut ui, t0) = world(map::URGOZS_WARREN);
    let mut tree = tree();
    let service = StringService::unavailable();
    ui.timers_frame(&mut tree, &service, clock(1, 9_000));
    assert_eq!(ui.timers_text(&mut tree).0, [], "hidden by default");
    set(&mut ui, EdenPref::TimerWidget, 1);
    ui.hud.timers.now = t0.checked_add(Duration::from_millis(2_500));
    ui.timers_frame(&mut tree, &service, clock(1, 11_500));
    let (lines, _) = ui.timers_text(&mut tree);
    assert_eq!(
        lines,
        [
            ("0:00:02.5".to_owned(), colour::WHITE),
            ("Open - 5".to_owned(), colour::GREEN),
        ]
    );
    set(&mut ui, EdenPref::TimerInstance, 1);
    ui.timers_frame(&mut tree, &service, clock(1, 11_500));
    assert_eq!(ui.timers_text(&mut tree).0[0].0, "0:00:11.5");
    set(&mut ui, EdenPref::TimerHideOutpost, 1);
    ui.set_mission_map(Some(eden_client::instance::OUTPOST));
    ui.timers_frame(&mut tree, &service, clock(2, 0));
    assert_eq!(ui.timers_text(&mut tree).0, [], "hidden in an outpost");
}

/// Fails on printing on every transfer, or never. `print_time_zoning` prints
/// the old map's time on leaving an explorable.
#[test]
fn leaving_an_explorable_prints_its_time_when_asked() {
    let (mut ui, t0) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    set(&mut ui, EdenPref::TimerPrintZoning, 1);
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    ui.hud.timers.now = t0.checked_add(Duration::from_millis(4_000));
    ui.timers_frame(&mut tree, &service, clock(1, 4_000));
    assert_eq!(ui.hud.timers.printed, Vec::<String>::new());
    ui.hud.timers.now = t0.checked_add(Duration::from_millis(5_000));
    ui.set_mission_map(Some(eden_client::instance::OUTPOST));
    ui.timers_frame(&mut tree, &service, clock(2, 0));
    assert_eq!(ui.hud.timers.printed, ["Time: 0:00:04.00"]);
}

/// Fails when the average shows by default, or the colour is ignored. Hidden by
/// default; shown, the current ping in its colour; the average with its switch.
#[test]
fn the_latency_widget_shows_the_ping() {
    let (mut ui, _) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    assert_eq!(ui.timers_text(&mut tree).1, [], "hidden by default");
    set(&mut ui, EdenPref::LatencyWidget, 1);
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    let (_, lines) = ui.timers_text(&mut tree);
    assert_eq!(
        lines,
        [("87ms".to_owned(), eden_client::timers::ping_colour(87, 250))]
    );
    set(&mut ui, EdenPref::LatencyAverage, 1);
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    assert_eq!(ui.timers_text(&mut tree).1.len(), 2);
}

/// GWToolbox's Gold and FPS widgets: hidden by default; shown, the carried
/// and storage gold (none here) and the frame rate over the frames seen
/// (10 ms apart: 100), in their text colour, each line at its text size;
/// gone while the map loads. Fails when `gold_fps_frame` is not called.
#[test]
fn the_gold_and_fps_widgets_show_their_lines() {
    use eden_ui::game::text_size::line_height;
    let (mut ui, t0) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    assert_eq!(ui.gold_fps_text(&mut tree), (vec![], vec![]), "hidden");
    set(&mut ui, EdenPref::GoldWidget, 1);
    set(&mut ui, EdenPref::FpsWidget, 1);
    set(&mut ui, EdenPref::FpsTextColour, 0xFF00_FF00);
    set(&mut ui, EdenPref::GoldTextSize, 40);
    for i in 1..=5u64 {
        ui.hud.timers.now = Some(t0 + Duration::from_millis(10 * i));
        ui.timers_frame(&mut tree, &service, clock(1, 0));
    }
    let white = [255, 255, 255, 255];
    let (gold, fps) = ui.gold_fps_text(&mut tree);
    assert_eq!(
        gold,
        [
            ("Carried: [ingot] 0 [coins] 0".to_owned(), white),
            ("Storage: [ingot] 0 [coins] 0".to_owned(), white)
        ]
    );
    assert_eq!(fps, [("100 FPS".to_owned(), [0, 255, 0, 255])]);
    let body = ui
        .hud
        .timers
        .gold
        .as_ref()
        .and_then(eden_ui::game::timer_widget::TimerWidget::body_frame)
        .expect("open");
    let scale = *tree.scale();
    let heights: Vec<f32> = tree
        .children(body)
        .iter()
        .map(|&f| tree.rect(f).expect("a line").h)
        .collect();
    assert_eq!(heights, [line_height(40, &scale); 2]);
    ui.set_mission_map(Some(2));
    ui.timers_frame(&mut tree, &service, clock(1, 0));
    assert_eq!(ui.gold_fps_text(&mut tree), (vec![], vec![]), "loading");
}

/// The run line takes "Text size" (48), Urgoz's
/// door line "Text size for extra timers" (24), the ping lines theirs (40),
/// each change shown at the next frame. Fails when `size_lines` is not called
/// from `timers_frame`.
#[test]
fn the_timer_and_latency_lines_take_their_text_sizes() {
    use eden_client::qol::text_size::font_size;
    use eden_ui::game::text_size::line_height;
    let (mut ui, _) = world(map::URGOZS_WARREN);
    let mut tree = tree();
    let service = StringService::unavailable();
    set(&mut ui, EdenPref::TimerWidget, 1);
    set(&mut ui, EdenPref::LatencyWidget, 1);
    ui.timers_frame(&mut tree, &service, clock(1, 9_000));
    let heights = |ui: &WorldUi, tree: &Tree, latency: bool| -> Vec<f32> {
        let w = if latency {
            ui.hud.timers.latency.as_ref()
        } else {
            ui.hud.timers.timer.as_ref()
        };
        let body = w.and_then(eden_ui::game::timer_widget::TimerWidget::body_frame);
        tree.children(body.expect("open"))
            .iter()
            .map(|&f| tree.rect(f).expect("a line").h)
            .collect()
    };
    let scale = *tree.scale();
    let h = |px| line_height(px, &scale);
    assert_eq!(
        heights(&ui, &tree, false),
        [h(font_size::WIDGET_LARGE), h(font_size::WIDGET_LABEL)]
    );
    assert_eq!(heights(&ui, &tree, true), [h(40)]);
    set(&mut ui, EdenPref::TimerTextSize, font_size::TEXT);
    set(&mut ui, EdenPref::LatencyTextSize, font_size::HEADER1);
    ui.timers_frame(&mut tree, &service, clock(1, 9_000));
    assert_eq!(heights(&ui, &tree, false)[0], h(font_size::TEXT));
    assert_eq!(heights(&ui, &tree, true), [h(font_size::HEADER1)]);
}
