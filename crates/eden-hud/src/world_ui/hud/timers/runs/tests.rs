use std::time::{Duration, Instant};

use eden_client::options::{EdenPref, PrefId};
use eden_client::timers::colour;
use eden_client::ui_strings::StringService;
use eden_link::game::{CharacterMisc, ItemMessage, PartyEvent, PartyMessage};
use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

use eden_feeds::chat_feed::ChatFeedItem;

use crate::world_ui::WorldUi;
use eden_feeds::chat_feed::link_message;
use eden_feeds::party_feed::PartyFeedItem;

use eden_base::world_types::TimerClock;

use super::super::tests::world;
use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_feeds::world_request::WorldRequest;

fn on(ui: &mut WorldUi, pref: EdenPref) {
    ui.set_option_pref(PrefId::Eden(pref), 1);
}

fn at(t0: Instant, ms: u64) -> Option<Instant> {
    t0.checked_add(Duration::from_millis(ms))
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "`timers_frame`'s argument, as the session gives it"
)]
fn clock(instance: u64) -> Option<TimerClock> {
    Some(TimerClock {
        instance,
        instance_ms: Some(0),
        ping: (0, 0),
        vanquish: (37, 75),
        load: None,
    })
}

fn reward() -> ItemMessage {
    ItemMessage::Service(CharacterMisc::DungeonReward { values: [0; 3] })
}

fn chats(ui: &mut WorldUi) -> usize {
    ui.take_requests()
        .into_iter()
        .filter(|r| matches!(r, WorldRequest::Chat { .. }))
        .count()
}

/// Fails when the widget shows outside hard mode, or by default.
/// `VanquishWidget::Draw`: hidden by default; a hard-mode explorable with foes
/// left shows "Vanquished" and `killed / killed + to kill`.
#[test]
fn the_vanquish_widget_shows_in_hard_mode_only() {
    let (mut ui, _) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    on(&mut ui, EdenPref::VanquishWidget);
    ui.timers_frame(&mut tree, &service, clock(1));
    assert_eq!(ui.runs_text(&mut tree).0, [], "normal mode");
    let hard = PartyFeedItem::Event(PartyEvent::Message(PartyMessage::HardMode { on: 1 }));
    ui.pump_party(vec![hard], None, &mut tree);
    ui.timers_frame(&mut tree, &service, clock(1));
    assert_eq!(
        ui.runs_text(&mut tree).0,
        [
            ("Vanquished".to_owned(), colour::WHITE),
            ("37 / 112".to_owned(), colour::WHITE)
        ]
    );
}

/// Fails on a screenshot with its switch off (the default), at once, or twice.
/// Off, none; on, one, 250 ms after the completion.
#[test]
fn a_completion_takes_one_screenshot_250_ms_later_when_asked() {
    let (mut ui, t0) = world(1);
    ui.timers_item(&reward());
    ui.hud.timers.now = at(t0, 300);
    assert!(!ui.take_screenshot_request(), "off by default");
    on(&mut ui, EdenPref::ShotOnDungeon);
    ui.hud.timers.now = Some(t0);
    ui.timers_item(&reward());
    ui.hud.timers.now = at(t0, 200);
    assert!(!ui.take_screenshot_request(), "not before 250 ms");
    ui.hud.timers.now = at(t0, 300);
    assert!(ui.take_screenshot_request());
    assert!(!ui.take_screenshot_request(), "once");
    on(&mut ui, EdenPref::ShotOnVanquish);
    ui.timers_vanquished();
    ui.hud.timers.now = at(t0, 600);
    assert!(ui.take_screenshot_request(), "a vanquish too");
}

/// Fails when levels do not split on entry, the reward does not end the run, or
/// `/age` is sent by default. Each level starts on entry and closes the one
/// before; `DungeonReward` ends the run; `auto_send_age` (off) gates the one
/// send.
#[test]
fn a_dungeon_run_splits_by_level_and_ends_on_the_reward() {
    let (mut ui, t0) = world(570);
    let mut tree = tree();
    let service = StringService::unavailable();
    on(&mut ui, EdenPref::ObjectiveTimer);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.hud.timers.now = at(t0, 252_000);
    ui.set_mission(Some(571));
    ui.timers_frame(&mut tree, &service, clock(2));
    ui.hud.timers.now = at(t0, 300_000);
    ui.timers_item(&reward());
    assert_eq!(chats(&mut ui), 0, "auto_send_age is off by default");
    ui.timers_frame(&mut tree, &service, clock(2));
    let (_, lines) = ui.runs_text(&mut tree);
    let texts: Vec<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(
        texts,
        [
            "05:00",
            // Numbered from 1, as GWToolbox prints `i + 1`.
            "Level 1  00:00  04:12  04:12",
            "Level 2  04:12  05:00  00:48",
            "Level 3  --:--  05:00  --:--",
        ]
    );
    let set = ui.hud.timers.runs.sets.last().expect("a run");
    assert!(!set.active);

    // With `auto_send_age` on, the reward sends `/age`.
    let (mut ui, _) = world(570);
    on(&mut ui, EdenPref::ObjectiveAutoAge);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.timers_item(&reward());
    assert_eq!(chats(&mut ui), 1);
}

/// Fails when leaving keeps the run going. An outpost stops it, the running
/// level failed.
#[test]
fn leaving_the_dungeon_for_an_outpost_fails_the_run() {
    let (mut ui, t0) = world(628);
    let mut tree = tree();
    let service = StringService::unavailable();
    on(&mut ui, EdenPref::ObjectiveTimer);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.hud.timers.now = at(t0, 30_000);
    ui.set_mission(Some(642));
    ui.set_mission_map(Some(eden_client::instance::OUTPOST));
    ui.timers_frame(&mut tree, &service, clock(2));
    let (_, lines) = ui.runs_text(&mut tree);
    assert_eq!(lines[0].0, "00:30 [Failed]");
}

fn texts(ui: &WorldUi, tree: &mut Tree) -> Vec<String> {
    ui.runs_text(tree).1.into_iter().map(|(t, _)| t).collect()
}

/// Fails when a door is heard in an outpost, at any stage, or closing as
/// opening, or the run is not ended by Urgoz's server message. `270` type 16 at
/// stage 2 in an explorable is `DoorOpen`; zone doors split the run; `94`'s
/// `0x6C9C … 0x2810` ends it (`/age` stays off).
#[test]
fn elite_urgoz_splits_on_doors_and_ends_on_the_server_message() {
    let (mut ui, t0) = world(266);
    let mut tree = tree();
    let service = StringService::unavailable();
    on(&mut ui, EdenPref::ObjectiveTimer);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.hud.timers.now = at(t0, 60_000);
    ui.timers_door(45420, 3, 2);
    ui.timers_door(45420, 16, 3);
    ui.timers_frame(&mut tree, &service, clock(1));
    assert_eq!(
        texts(&ui, &mut tree)[2],
        "Zone 2 | Life Drain  --:--  --:--  --:--",
        "a closing door, or a stage 3"
    );
    ui.timers_door(45420, 16, 2);
    ui.hud.timers.now = at(t0, 700_000);
    let end = [0x6C9C, 0x10A, 0x2B, 0x101, 0x100, 0x2810, 0x1];
    ui.timers_chat(&[ChatFeedItem::Message(link_message(0, &end))]);
    ui.timers_frame(&mut tree, &service, clock(1));
    let lines = texts(&ui, &mut tree);
    assert_eq!(lines[0], "11:40");
    assert_eq!(lines[1], "Zone 1 | Weakness  00:00  01:00  01:00");
    assert_eq!(lines[2], "Zone 2 | Life Drain  01:00  11:40  10:40");
    assert!(!ui.hud.timers.runs.sets.last().expect("a run").active);
    assert_eq!(chats(&mut ui), 0, "auto_send_age is off");
}

/// Fails when the goals, the token or the zone text do not reach the run.
/// `189`/`188` start and end the Underworld's goals, `47` with Dhuum's model
/// starts his; `158`'s line starts the Deep's room 10; a Domain of Anguish map
/// file starts its set at the spawn's area and `431`'s `0x8101 0x2740` ends the
/// Veil.
#[test]
fn elite_events_reach_the_run_from_each_feed() {
    use eden_client::timers::objectives::Status;
    use eden_link::game::{MiscMessage, MissionMessage};
    use eden_network::game::typed::EncodedText;
    let mut tree = tree();
    let service = StringService::unavailable();

    let (mut ui, _) = world(72);
    on(&mut ui, EdenPref::ObjectiveTimer);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.timers_item(&ItemMessage::Mission(MissionMessage::GoalUpdate {
        id: 147,
        text: EncodedText(vec![]),
    }));
    ui.timers_item(&ItemMessage::Mission(MissionMessage::GoalComplete {
        id: 146,
    }));
    let token = PartyFeedItem::TeamToken {
        model: 0x2000_0000 | 0x95c,
        token: 0x6D6F_6E31,
    };
    ui.pump_party(vec![token], None, &mut tree);
    let set = ui.hud.timers.runs.sets.last().expect("UW");
    let status = |i: usize| set.objectives[i].status;
    assert_eq!(status(0), Status::Completed, "Chamber's 188");
    assert_eq!(status(1), Status::Started, "Restore's 189");
    assert_eq!(status(10), Status::Started, "Dhuum's token");

    let (mut ui, _) = world(307);
    ui.timers_frame(&mut tree, &service, clock(1));
    ui.timers_item(&ItemMessage::Dialogue {
        agent: 7,
        name: EncodedText(vec![]),
        flag: 0,
        line: EncodedText(vec![0x5339, 0xA7BA, 0xC67B, 0x5D81, 0]),
    });
    let set = ui.hud.timers.runs.sets.last().expect("the Deep");
    assert_eq!(set.objectives[8].status, Status::Started, "room 10");

    let (mut ui, _) = world(474);
    let mut doa = clock(1);
    if let Some(c) = doa.as_mut() {
        c.load = Some((219_215, [400.0, -10_400.0]));
    }
    ui.timers_frame(&mut tree, &service, doa);
    ui.timers_item(&ItemMessage::MissionText(MiscMessage::MissionTextData {
        text: EncodedText(vec![0x8101, 0x2740, 0x1]),
    }));
    let set = ui.hud.timers.runs.sets.last().expect("DoA");
    assert_eq!(set.objectives.len(), 18, "detailed by default");
    assert_eq!(set.objectives[0].status, Status::Completed, "the Veil");
    assert_eq!(set.objectives[5].status, Status::Started, "the Gloom");
}

/// (GWToolbox `16c1bbebf`): a chat line from an agent (`95`,
/// `kWriteToChatLogWithSender`) is a `DisplayDialogue`: the Domain of
/// Anguish's Tendrils line, which arrives in chat only, starts Tendrils. A
/// system line with the same text does not.
#[test]
fn an_agent_chat_line_starts_a_display_dialogue_objective() {
    use eden_client::timers::objectives::{Name, Status, elite::line};
    use eden_network::game::chat::ChatAccumulator;
    use eden_network::game::typed::{AgentId, ChatText, CommChannel, GameMessage, SenderName};
    let mut tree = tree();
    let service = StringService::unavailable();
    let (mut ui, _) = world(474);
    let mut doa = clock(1);
    if let Some(c) = doa.as_mut() {
        c.load = Some((219_215, [400.0, -10_400.0]));
    }
    ui.timers_frame(&mut tree, &service, doa);
    let mut units = line::TENDRILS.to_vec();
    units.push(0x1);
    let tendrils = |ui: &WorldUi| {
        let set = ui.hud.timers.runs.sets.last().expect("DoA");
        set.objectives
            .iter()
            .find(|o| o.name == Name::Label("Tendrils"))
            .map(|o| o.status)
    };
    let system = link_message(0, &units);
    ui.timers_server_messages(&[ChatFeedItem::Message(system)]);
    assert_eq!(tendrils(&ui), Some(Status::NotStarted), "a system line");
    let mut acc = ChatAccumulator::default();
    let _ = acc.push(&GameMessage::ChatChunk(ChatText(units)));
    let said = acc
        .push(&GameMessage::ChatFinalizeAgent {
            agent: AgentId(7),
            channel: CommChannel(11),
            name: SenderName(vec![0x108, 0x107, 0x41, 0x1]),
        })
        .expect("a message");
    ui.timers_server_messages(&[ChatFeedItem::Message(said)]);
    assert_eq!(tendrils(&ui), Some(Status::Started), "the agent's line");
}

/// Fails when the widget takes clicks without Ctrl, a click without Ctrl sends,
/// or the line differs. It is clickable only while the Alert (Ctrl) hold is
/// down; Ctrl + click sends GWToolbox's `#` line once, with the counts
/// (`VanquishWidget.cpp` 57–74).
#[test]
fn a_ctrl_click_on_the_vanquish_widget_sends_the_team_line() {
    let (mut ui, _) = world(1);
    let mut tree = tree();
    let service = StringService::unavailable();
    on(&mut ui, EdenPref::VanquishWidget);
    let hard = PartyFeedItem::Event(PartyEvent::Message(PartyMessage::HardMode { on: 1 }));
    ui.pump_party(vec![hard], None, &mut tree);
    ui.timers_frame(&mut tree, &service, clock(1));
    // The name is the body's; its first child the line.
    let body = tree
        .find_child_by_name(tree.root(), "VanquishWidget")
        .expect("the widget");
    let frame = tree.children(body).first().copied().expect("a line");
    assert!(!tree.mouse_enabled(frame), "clicks pass through");
    let click = eden_ui::game::Notify::Activated(frame);
    assert!(ui.timers_click(click), "the widget's");
    assert_eq!(chats(&mut ui), 0, "no Ctrl: nothing sent");
    ui.alert_keys.insert(1);
    ui.timers_frame(&mut tree, &service, clock(1));
    assert!(tree.mouse_enabled(frame), "Ctrl: clickable");
    // A press and release over the line, through the tree.
    let r = tree.abs_rect(frame).expect("placed");
    let d = tree.scale().to_device(eden_ui::game::Rect::new(
        r.x + 4.0,
        r.y + r.h * 0.5,
        0.0,
        0.0,
    ));
    let notifies: Vec<_> = [true, false]
        .into_iter()
        .flat_map(|pressed| {
            tree.input(eden_ui::game::GameInput::PointerButton {
                pos: [d.x, d.y],
                primary: true,
                pressed,
            })
        })
        .collect();
    assert_eq!(notifies, [click], "the release activates the line");
    assert!(ui.timers_click(click));
    let sent: Vec<Vec<u16>> = ui
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            WorldRequest::Chat { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    let want: Vec<u16> = "#We have vanquished 37 foes! 75 foes remaining."
        .encode_utf16()
        .collect();
    assert_eq!(sent, [want]);
    assert!(!ui.timers_click(eden_ui::game::Notify::Activated(tree.root())));
}

/// The list shows the newest run, then the
/// session's older runs, then a run read from disk of today (another day's
/// only with "Show past runs"); the current-run widget shows the running set
/// only, with its switch. **Fails if** an older run, a past run or its
/// filter is lost, or the current widget shows a stopped run.
#[test]
fn the_list_holds_every_run_and_the_current_widget_the_running_one() {
    use eden_client::timers::objectives::ObjectiveSet;
    use eden_client::timers::objectives::record::RunRecord;
    use eden_client::timers::{RunPrefs, TimersPrefs};
    use eden_client::ui_strings::Language;
    let t0 = Instant::now();
    let now = at(t0, 60_000).expect("in range");
    let mut runs = super::RunsHost::default();
    runs.add(ObjectiveSet::dungeon(570, t0, t0).expect("a dungeon"), t0);
    runs.add(ObjectiveSet::dungeon(570, t0, t0).expect("a dungeon"), now);
    let wall = eden_client::player_stats::filetime_now();
    let today = super::unix_of(wall);
    let past = |utc_start| RunRecord {
        utc_start,
        mission: 570,
        duration: Some(90_000),
        failed: true,
        objectives: Vec::new(),
    };
    runs.store.past = vec![past(today.saturating_sub(10 * 86_400)), past(today)];
    let run = RunPrefs {
        objectives: true,
        ..RunPrefs::default()
    };
    let prefs = |run| TimersPrefs {
        run,
        ..TimersPrefs::default()
    };
    let lang = Language::ENGLISH;
    let headers = |lines: super::Lines| lines.len();
    let one = runs.set_lines(1, run, now, lang).map_or(0, headers);
    let list = runs.objective_lines(prefs(run), now, lang).expect("lines");
    // Two session runs, one of today's past runs (its header, no objectives).
    assert_eq!(list.len(), 2 * one + 1);
    assert!(
        list.last().is_some_and(|(t, _)| t.starts_with("01:30")),
        "{list:?}"
    );
    let all = RunPrefs {
        past_runs: true,
        ..run
    };
    assert_eq!(
        runs.objective_lines(prefs(all), now, lang)
            .map_or(0, headers),
        2 * one + 2
    );
    assert!(
        runs.current_lines(prefs(run), now, lang).is_none(),
        "off by default"
    );
    let current = RunPrefs {
        current_window: true,
        ..run
    };
    assert_eq!(
        runs.current_lines(prefs(current), now, lang)
            .map_or(0, headers),
        one
    );
    if let Some(s) = runs.sets.last_mut() {
        s.stop(now);
    }
    assert!(
        runs.current_lines(prefs(current), now, lang).is_none(),
        "stopped"
    );
}

/// The "Boss kill" screenshot: a glowing agent's `241` status turning
/// dead takes a screenshot (with its switch); an agent without the glow, an
/// initial status and a second death do not. Fails when the glow set is not
/// read (every death shoots).
#[test]
fn a_glowing_agents_death_takes_the_boss_kill_screenshot() {
    let (mut ui, t0) = world(1);
    on(&mut ui, EdenPref::ShotOnBossKill);
    let glow = ItemMessage::AgentNotify {
        id: eden_client::casting::notify::GLOW,
        agent: 9,
        src: 0,
        value: 3,
        float: false,
    };
    let status = |agent, status, init| ItemMessage::AgentStatus {
        agent,
        status,
        init,
    };
    let dead = eden_client::agent_stats::STATUS_DEAD;
    ui.hud.timers.now = Some(t0);
    ui.boss_kill_pass(&[status(8, dead, false)]);
    ui.hud.timers.now = at(t0, 300);
    assert!(!ui.take_screenshot_request(), "no glow");
    ui.hud.timers.now = Some(t0);
    ui.boss_kill_pass(&[glow, status(9, 0, true), status(9, dead, false)]);
    ui.hud.timers.now = at(t0, 300);
    assert!(ui.take_screenshot_request(), "the boss died");
    ui.hud.timers.now = Some(t0);
    ui.boss_kill_pass(&[status(9, dead, false)]);
    ui.hud.timers.now = at(t0, 300);
    assert!(!ui.take_screenshot_request(), "already dead");
}

/// The timers' shot page at every
/// interface size on a 1280x800 screen, and after a change of size while
/// open: every widget's lines (grown with the interface) on the screen and
/// clear of each other and of the Gold and FPS widgets above, the
/// Objective Timer at every line where the screen holds them (the column
/// wraps where it must); at Normal the default places. Fails at Larger when
/// `timers_fit` is not called, and at Level3 when the band's top is the screen
/// margin (not under Gold) or `wrap` returns one column.
#[test]
fn the_timers_column_fits_the_screen_at_every_size() {
    use eden_ui::game::timer_widget::{TIMER_RECT, TimerWidget};
    let mut tree = tree();
    let res = eden_ui::game::test_support::stepped_resources();
    let service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.timers.open_shot();
    let mut levels = UiScaleLevel::ALL.to_vec();
    levels.push(UiScaleLevel::Normal);
    let mut shown = Vec::new();
    for level in levels {
        tree.set_scale(UiScale::new(
            ScaleInputs::desktop(level),
            &res.heights(0),
            [1280, 800],
        ));
        // One frame: the harness shoots the first after a change of size.
        ui.timers_shot(&mut tree, &service);
        let host = &ui.hud.timers;
        let widgets = [
            &host.timer,
            &host.latency,
            &host.runs.vanquish,
            &host.runs.objectives_widget,
        ];
        let rects: Vec<eden_ui::game::Rect> = widgets
            .iter()
            .filter_map(|w| {
                let w = w.as_ref()?;
                let r = tree.rect(w.body_frame()?)?;
                Some(eden_ui::game::Rect::new(r.x, r.y, r.w, w.height(&tree)))
            })
            .collect();
        assert_eq!(rects.len(), 4, "{level:?}: all four open");
        // The Gold and FPS widgets above the column: kept clear of too.
        let mut rects = rects;
        rects.extend(
            eden_ui::game::line_widget::shown_rects(&mut tree)
                .into_iter()
                .filter(|r| {
                    [&host.gold, &host.fps].iter().any(|w| {
                        w.as_ref()
                            .and_then(TimerWidget::body_frame)
                            .and_then(|b| tree.rect(b))
                            // The same frame's rect: the same bits.
                            .is_some_and(|b| {
                                b.x.to_bits() == r.x.to_bits() && b.y.to_bits() == r.y.to_bits()
                            })
                    })
                }),
        );
        assert_eq!(rects.len(), 6, "{level:?}: Gold and FPS open");
        let [sw, sh] = tree.scale().screen;
        for r in &rects {
            assert!(
                r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= sw && r.y + r.h <= sh,
                "{level:?}: {r:?} on the {sw}x{sh} screen"
            );
        }
        for (i, a) in rects.iter().enumerate() {
            for b in rects.iter().skip(i.saturating_add(1)) {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{level:?}: {a:?} clear of {b:?}");
            }
        }
        let objectives = host.runs.objectives_widget.as_ref().map(TimerWidget::len);
        assert!(objectives.is_some_and(|n| n > 0), "{level:?}: lines shown");
        shown.push((level, objectives));
        if level == UiScaleLevel::Normal {
            let timer = rects.first().expect("the Timer");
            assert_eq!([timer.x, timer.y], [TIMER_RECT.x, TIMER_RECT.y]);
        }
    }
    // Every line where the screen holds them all: every size but Level4
    // (590x369 units: no two columns hold the Timer, the Latency and the
    // twelve lines) and the frame after it (the cut is the last frame's).
    let every = shown.first().map(|&(_, n)| n);
    for &(level, n) in shown.iter().take(shown.len().saturating_sub(1)) {
        if level != UiScaleLevel::Level4 {
            assert_eq!(Some(n), every, "{level:?}: every line, {shown:?}");
        }
    }
    ui.timers_shot(&mut tree, &service);
    let n = ui
        .hud
        .timers
        .runs
        .objectives_widget
        .as_ref()
        .map(TimerWidget::len);
    assert_eq!(Some(n), every, "Normal, the next frame: every line");
}

/// The chat window's state button on the
/// screen's left edge, beside the Objective Timer's lines: the column moves
/// right of it; with the button elsewhere it stays. Fails when `layout` ignores
/// the button.
#[test]
fn the_timers_column_keeps_clear_of_the_chat_toggle() {
    use eden_ui::game::widget_place::WidgetBox;
    use eden_ui::game::{FrameSpec, Rect};
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.timers.open_shot();
    let root = tree.root();
    let toggle = tree.add(
        root,
        FrameSpec::new(Rect::new(6.0, 500.0, 40.0, 32.0), Box::new(WidgetBox)),
    );
    tree.set_identity(toggle, None, Some("BtnStateSwitch"));
    ui.timers_shot(&mut tree, &service);
    let host = &ui.hud.timers;
    let bodies = [
        &host.timer,
        &host.runs.vanquish,
        &host.runs.objectives_widget,
    ];
    for w in bodies {
        let r = w
            .as_ref()
            .and_then(eden_ui::game::timer_widget::TimerWidget::body_frame)
            .and_then(|b| tree.rect(b))
            .expect("open");
        assert!(r.x >= 46.0, "{r:?} right of the button");
    }
    tree.set_rect(toggle, Rect::new(6.0, 760.0, 40.0, 32.0));
    ui.timers_shot(&mut tree, &service);
    let r = ui
        .hud
        .timers
        .timer
        .as_ref()
        .and_then(eden_ui::game::timer_widget::TimerWidget::body_frame)
        .and_then(|b| tree.rect(b))
        .expect("open");
    assert_eq!(
        r.x,
        eden_ui::game::timer_widget::TIMER_RECT.x,
        "clear: back"
    );
}
