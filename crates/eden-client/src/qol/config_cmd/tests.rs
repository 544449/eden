//! `/config` over Eden's switches.

use super::{SYNTAX, entries, find, run};
use crate::options::{EdenPref, PrefId};

fn w(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

const RETRY: PrefId = PrefId::Eden(EdenPref::RetryMapTravel);
const DAYS: PrefId = PrefId::Eden(EdenPref::DailyDays);

/// Every Eden switch is an entry under `eden`, its key the file key without
/// `Eden`, found in any case; the client's prefs are not. Fails on the prefix
/// kept, a case-sensitive key, or a client pref listed.
#[test]
fn the_registry_is_eden_s_switches_by_their_file_keys() {
    let all = entries();
    assert!(all.iter().all(|e| matches!(e.id, PrefId::Eden(_))));
    let retry = find("Eden", "retrymaptravel").expect("found");
    assert_eq!(retry.id, RETRY);
    assert_eq!(retry.key, "RetryMapTravel");
    assert!(retry.boolean);
    assert_eq!(retry.slug(), "eden.retrymaptravel");
    assert!(find("client", "retrymaptravel").is_none());
}

/// `set` / `get` / `toggle` / `load` as GWToolbox's: the tuple counts are
/// checked, an unknown setting and a bad value warn and go on, `toggle`
/// takes the given value when the live one is the saved one and goes back
/// to the saved one otherwise, `load` is the saved value. Fails on a bad tuple
/// count accepted, a write for a bad value, or `toggle` ignoring the saved
/// value.
#[test]
fn config_sets_gets_toggles_and_loads() {
    let current = |id: PrefId| if id == DAYS { 90 } else { 0 };
    let saved = |id: PrefId| if id == DAYS { 30 } else { 0 };
    let out = run(
        &w("set eden retrymaptravel on eden dailydays 7"),
        &current,
        &saved,
    );
    assert_eq!(out.writes, [(RETRY, 1), (DAYS, 7)]);
    assert_eq!(
        out.lines,
        ["[eden] RetryMapTravel = on", "[eden] DailyDays = 7"]
    );
    assert_eq!(
        run(&w("set eden retrymaptravel"), &current, &saved).lines,
        [SYNTAX]
    );
    assert_eq!(run(&w("get eden"), &current, &saved).lines, [SYNTAX]);
    let out = run(&w("set eden nosuch 1 eden dailydays x"), &current, &saved);
    assert!(out.writes.is_empty(), "expected none");
    assert_eq!(
        out.lines,
        [
            "ignoring unknown setting 'eden nosuch'",
            "invalid value for 'eden.dailydays', expected <number>"
        ]
    );
    // Live 90, saved 30: toggle goes back to 30; live 0 = saved 0: on.
    let out = run(
        &w("toggle eden dailydays 7 eden retrymaptravel on"),
        &current,
        &saved,
    );
    assert_eq!(out.writes, [(DAYS, 30), (RETRY, 1)]);
    let out = run(&w("load eden dailydays"), &current, &saved);
    assert_eq!(out.writes, [(DAYS, 30)]);
    assert_eq!(out.lines, ["[eden] DailyDays = 30"]);
    let out = run(&w("get eden dailydays"), &current, &saved);
    assert!(out.writes.is_empty(), "expected none");
    assert_eq!(out.lines, ["[eden] DailyDays = 90"]);
}

/// Catches `/tb_setting` not resolving by slug, key or one partial match, not
/// toggling a bare switch, not setting a value, or the help list not filtering
/// as GWToolbox's.
#[test]
fn tb_setting_resolves_toggles_sets_and_lists_as_gwtoolbox() {
    use super::{TB_SETTING_SYNTAX, help_lines, resolve, tb_setting};
    const RETRY: PrefId = PrefId::Eden(EdenPref::RetryMapTravel);
    const DAYS: PrefId = PrefId::Eden(EdenPref::DailyDays);
    let current = |id: PrefId| if id == DAYS { 90 } else { 0 };
    assert_eq!(resolve("eden.retrymaptravel").map(|e| e.id), Ok(RETRY));
    assert_eq!(resolve("RetryMapTravel").map(|e| e.id), Ok(RETRY));
    assert!(resolve("zzznosuch").is_err());
    let many = resolve("chat").expect_err("several");
    assert!(many[0].contains("matches"), "{many:?}");
    assert_eq!(tb_setting(&[], &current).lines, [TB_SETTING_SYNTAX]);
    let out = tb_setting(&w("retrymaptravel"), &current);
    assert_eq!(out.writes, [(RETRY, 1)]);
    assert_eq!(out.lines, ["eden.retrymaptravel = on"]);
    let out = tb_setting(&w("dailydays 7"), &current);
    assert_eq!(out.writes, [(DAYS, 7)]);
    let out = tb_setting(&w("dailydays"), &current);
    assert!(out.writes.is_empty(), "a number without a value only shows");
    assert_eq!(out.lines, ["eden.dailydays = 90"]);
    let out = tb_setting(&w("dailydays x"), &current);
    assert_eq!(out.lines, ["Syntax: '/tb_setting eden.dailydays <number>'"]);
    assert_eq!(help_lines(""), Vec::<String>::new());
    assert_eq!(
        help_lines("retrymaptravel"),
        ["'/tb_setting eden.retrymaptravel [on|off|toggle]'"]
    );
    assert_eq!(help_lines("zzznosuch"), ["No settings match the filter"]);
}
