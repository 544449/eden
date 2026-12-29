use std::time::{Duration, Instant};

use super::{
    AGE_REPLIES, Entered, GLOBAL_CHANNEL, RunTimer, TimerCommand, TimerPrefs, colour, deep,
    deep_aspect, is_age_reply, local_command, map, ping_colour, print_line, print_time, skill,
    spirits, trap, traps, urgoz,
};
use crate::ui_strings::Language;

const EN: Language = Language(0);

fn at(base: Instant, ms: u64) -> Instant {
    base.checked_add(Duration::from_millis(ms))
        .expect("in range")
}

const OUTPOST: Entered = Entered {
    explorable: false,
    dungeon: Some(false),
};
const EXPLORABLE: Entered = Entered {
    explorable: true,
    dungeon: Some(false),
};
const DUNGEON: Entered = Entered {
    explorable: true,
    dungeon: Some(true),
};

/// `print_time`'s `%d:%02d:%02lld` and its truncated tenths / hundredths /
/// thousandths.
#[test]
fn the_time_prints_as_gwtoolbox_prints_it() {
    let ms = 3_723_456; // 1 h 2 min 3.456 s
    assert_eq!(print_time(ms, 0), "1:02:03");
    assert_eq!(print_time(ms, 1), "1:02:03.4");
    assert_eq!(print_time(ms, 2), "1:02:03.45");
    assert_eq!(print_time(ms, 3), "1:02:03.456");
    assert_eq!(print_time(59_999, 1), "0:00:59.9");
    assert_eq!(print_line(61_230, EN), "Time: 0:01:01.23");
}

/// `OnPostGameSrvTransfer` — an outpost and outpost → explorable start a run;
/// explorable → explorable keeps it; entering a dungeon starts one;
/// `never_reset` keeps it throughout.
#[test]
fn the_run_restarts_where_gwtoolbox_restarts_it() {
    let t0 = Instant::now();
    let mut run = RunTimer::default();
    run.enter(t0, OUTPOST, false);
    run.enter(at(t0, 10_000), EXPLORABLE, false);
    assert_eq!(run.run_ms(at(t0, 15_000), 5_000, true, false), 5_000);
    run.enter(at(t0, 20_000), EXPLORABLE, false);
    assert_eq!(
        run.run_ms(at(t0, 25_000), 5_000, false, false),
        15_000,
        "explorable to explorable keeps the run"
    );
    // GWToolbox's "rare case" rebase: in an explorable *zone* a run more
    // than 5 s older than the instance restarts at the instance's start.
    let mut zone = run;
    assert_eq!(zone.run_ms(at(t0, 25_000), 5_000, true, false), 5_000);
    run.enter(at(t0, 30_000), DUNGEON, false);
    assert_eq!(run.run_ms(at(t0, 31_000), 1_000, false, false), 1_000);
    run.enter(at(t0, 40_000), OUTPOST, false);
    assert_eq!(run.run_ms(at(t0, 41_000), 1_000, false, false), 1_000);

    let mut kept = RunTimer::default();
    kept.enter(t0, OUTPOST, true);
    kept.enter(at(t0, 10_000), EXPLORABLE, true);
    kept.enter(at(t0, 20_000), OUTPOST, true);
    assert_eq!(
        kept.run_ms(at(t0, 30_000), 0, false, true),
        30_000,
        "never reset"
    );
    kept.reset_next_loading_screen();
    kept.enter(at(t0, 40_000), EXPLORABLE, true);
    assert_eq!(
        kept.run_ms(at(t0, 41_000), 1_000, true, true),
        1_000,
        "/resettimer resets at the next map even with never_reset"
    );
}

/// `OnPreGameSrvTransfer` prints only with `print_time_zoning`, leaving an
/// explorable; the run then stops until the next map.
#[test]
fn leaving_stops_the_run_and_prints_only_when_asked() {
    let t0 = Instant::now();
    let mut run = RunTimer::default();
    run.enter(t0, OUTPOST, false);
    assert!(
        !run.leave(at(t0, 1_000), true),
        "leaving an outpost prints nothing"
    );
    run.enter(at(t0, 2_000), EXPLORABLE, false);
    assert!(!run.leave(at(t0, 5_000), false), "print_time_zoning off");
    assert_eq!(
        run.run_ms(at(t0, 9_000), 0, true, false),
        3_000,
        "stopped at the leave"
    );
    run.enter(at(t0, 10_000), EXPLORABLE, false);
    assert!(run.leave(at(t0, 12_000), true));
}

/// `GetTimer`.
#[test]
fn the_timer_reads_the_instance_clock_when_asked() {
    let t0 = Instant::now();
    let mut run = RunTimer::default();
    run.enter(t0, EXPLORABLE, false);
    let instance = TimerPrefs {
        instance_timer: true,
        ..TimerPrefs::default()
    };
    assert_eq!(
        run.timer_ms(instance, at(t0, 50), Some(494_312), true),
        494_312
    );
    assert_eq!(
        run.timer_ms(instance, at(t0, 50), None, true),
        0,
        "not seeded"
    );
    assert_eq!(
        run.timer_ms(TimerPrefs::default(), at(t0, 50), Some(10), true),
        50
    );
}

/// `(time - 1) % 25`, open below 15.
#[test]
fn urgozs_doors_cycle_every_25_seconds() {
    let open = urgoz(map::URGOZS_WARREN, true, 1_000, EN).expect("in Urgoz");
    assert_eq!(open.text, "Open - 15");
    assert_eq!(open.colour, colour::GREEN);
    let closed = urgoz(map::URGOZS_WARREN, true, 16_000, EN).expect("in Urgoz");
    assert_eq!(closed.text, "Closed - 10");
    assert_eq!(closed.colour, colour::RED);
    assert_eq!(urgoz(map::URGOZS_WARREN, false, 1_000, EN), None);
    assert_eq!(urgoz(map::THE_DEEP, true, 1_000, EN), None);
}

/// GWToolbox's table, a 20 s cycle green then red.
#[test]
fn dungeon_traps_follow_gwtoolboxs_table() {
    let jet = traps(570, true, 3_000, EN).expect("Catacombs of Kathandrax 1");
    assert_eq!(jet.text, "Fire Jet: 7");
    assert_eq!(jet.colour, colour::GREEN);
    let red = traps(701, true, 15_000, EN).expect("Secret Lair of the Snowmen");
    assert_eq!(red.text, "Ice Spout: 5");
    assert_eq!(red.colour, colour::RED);
    assert_eq!(traps(570, false, 3_000, EN), None);
    assert_eq!(trap(map::URGOZS_WARREN), None);
}

/// The nearest of the cycles that started at 0, 100 and 200 s.
#[test]
fn the_deeps_aspects_show_the_nearest_cycle() {
    let effects = [(1, None), (skill::SCORPION_ASPECT, Some(1000))];
    assert_eq!(deep_aspect(&effects), Some(skill::SCORPION_ASPECT));
    assert_eq!(
        deep(skill::SCORPION_ASPECT, 5, EN).expect("aspect").text,
        "Scorpion: 25"
    );
    // 125 s: 30 - 125 % 30 = 25, 30 - 25 % 30 = 5.
    assert_eq!(
        deep(skill::ASPECT_OF_EXHAUSTION, 125, EN)
            .expect("aspect")
            .text,
        "Exhaustion: 5"
    );
    assert_eq!(deep_aspect(&[(1, None)]), None);
}

/// GWToolbox's default spirits (`EoE`, `QZ`), timed ones only, whole seconds.
#[test]
fn spirit_timers_show_the_default_spirits() {
    let effects = [
        (skill::EDGE_OF_EXTINCTION, Some(12_900)),
        (skill::QUICKENING_ZEPHYR, None),
        (1, Some(5_000)),
    ];
    assert_eq!(spirits(&effects, 0b11), ["EoE: 12"]);
    // A spirit's own switch.
    assert!(spirits(&effects, 0b10).is_empty(), "EoE off");
    let famine = [(skill::FAMINE, Some(30_000))];
    assert!(spirits(&famine, 0b11).is_empty(), "off by default");
    assert_eq!(spirits(&famine, 0b100), ["Famine: 30"]);
}

/// `ImColor(2x, 2(1 - x), 0)` packed with saturation.
#[test]
fn the_ping_colour_runs_green_to_red() {
    assert_eq!(ping_colour(0, 250), [0, 0xff, 0, 0xff]);
    assert_eq!(ping_colour(125, 250), [0xff, 0xff, 0, 0xff]);
    assert_eq!(ping_colour(250, 250), [0xff, 0, 0, 0xff]);
    assert_eq!(ping_colour(900, 250), [0xff, 0, 0, 0xff]);
}

/// Only GWToolbox's three commands are answered here.
#[test]
fn only_gwtoolboxs_timer_commands_are_local() {
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(local_command(&u("/age2")), Some(TimerCommand::Age2));
    assert_eq!(
        local_command(&u("/resettimer now")),
        Some(TimerCommand::ResetTimer { flash: true })
    );
    assert_eq!(
        local_command(&u("/timerreset")),
        Some(TimerCommand::ResetTimer { flash: false })
    );
    assert_eq!(local_command(&u("/age")), None);
    assert_eq!(local_command(&u("age2")), None);
}

/// The two `/age` reply openings on the global channel.
#[test]
fn the_age_reply_is_recognised_by_its_opening() {
    let mut text = AGE_REPLIES[1].to_vec();
    text.extend([0x101, 0x107]);
    assert!(is_age_reply(GLOBAL_CHANNEL, &text));
    assert!(!is_age_reply(GLOBAL_CHANNEL.saturating_sub(1), &text));
    assert!(!is_age_reply(GLOBAL_CHANNEL, &text[1..]));
}

/// The Vanquish widget's Ctrl+click line with the overlay's located count
/// (`VanquishWidget.cpp :55-75`): `", K located."` only when K > 0; none while
/// the overlay is off.
#[test]
fn the_vanquish_line_names_the_located_foes() {
    use super::vanquish_report;
    assert_eq!(
        vanquish_report((37, 75), Some(4)),
        "#We have vanquished 37 foes! 75 foes remaining, 4 located."
    );
    assert_eq!(
        vanquish_report((1, 1), Some(0)),
        "#We have vanquished 1 foe! 1 foe remaining."
    );
    assert_eq!(
        vanquish_report((37, 75), None),
        "#We have vanquished 37 foes! 75 foes remaining."
    );
}

/// `GetDoATimer`: the cave's line (second unit
/// `0x5765`) counts only on the Domain of Anguish; from its start, wave 1
/// has 12 s, at 13 s wave 2 has 11 s left, the sixth 12 s wave gives way to
/// 10 s waves, and past the twelfth nothing shows. Fails when the waves are all
/// 12 s, or a line shows past wave 12.
#[test]
fn the_doa_cave_timer_counts_the_waves() {
    use super::{doa, doa_cave_line, map::DOMAIN_OF_ANGUISH};
    let en = Language::ENGLISH;
    assert!(doa_cave_line(DOMAIN_OF_ANGUISH, &[0x8101, 0x5765, 0x1]));
    assert!(!doa_cave_line(307, &[0x8101, 0x5765]));
    assert!(!doa_cave_line(DOMAIN_OF_ANGUISH, &[0x5765]));
    let at = |s: u32| doa(DOMAIN_OF_ANGUISH, true, Some(1000), 1000 + s * 1000, en).map(|l| l.text);
    assert_eq!(at(0).as_deref(), Some("Wave 1: 12"));
    assert_eq!(at(13).as_deref(), Some("Wave 2: 11"));
    assert_eq!(at(72).as_deref(), Some("Wave 7: 10"));
    assert_eq!(at(131).as_deref(), Some("Wave 12: 1"));
    assert_eq!(at(132), None, "past the twelfth wave");
    assert_eq!(
        doa(DOMAIN_OF_ANGUISH, true, None, 5000, en),
        None,
        "no cave yet"
    );
    assert_eq!(
        doa(DOMAIN_OF_ANGUISH, false, Some(1000), 5000, en),
        None,
        "the outpost"
    );
}

/// `OnUpdateAgentState`'s test. Fails when `was_dead` is ignored.
#[test]
fn a_boss_kill_is_a_glowing_agents_first_death() {
    use super::boss_killed;
    let dead = crate::agent_stats::STATUS_DEAD;
    assert!(boss_killed(true, false, dead));
    assert!(!boss_killed(false, false, dead), "no glow");
    assert!(!boss_killed(true, true, dead), "already dead");
    assert!(!boss_killed(true, false, 0));
}
