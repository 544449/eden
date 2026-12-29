//! The bypass: every developer switch of today skips the launcher, and only
//! a bare start shows it. The environment is a list, never `std::env`.

use std::ffi::OsString;

use super::developer_switch;

fn names(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// The environment of an ordinary desktop start: no Eden variable.
const DESKTOP: [&str; 6] = [
    "PATH",
    "USERNAME",
    "COMPUTERNAME",
    "RUST_LOG",
    "TEMP",
    "SystemRoot",
];

/// Each switch the scripts, the headless shots and the test runs set
/// today skips the launcher, alone, among ordinary variables.
///
/// Fixture: the mode-selecting switches, the shot switches, the test-run
/// switches, and a path variable alone (`EDEN_GAME_DAT`, today's pregame
/// start), each beside [`DESKTOP`]. Fails when the `EDEN_*` rule is replaced by
/// the mode list (`EDEN_FLOW`, `EDEN_MAP`, `EDEN_UI_DEMO`): the shot, test and
/// path cases.
#[test]
fn every_eden_variable_skips_the_launcher() {
    for switch in [
        "EDEN_FLOW",
        "EDEN_MAP",
        "EDEN_UI_DEMO",
        "EDEN_SHOT",
        "EDEN_UI_SHOT",
        "EDEN_UI_PREGAME_SHOT",
        "EDEN_UI_INGAME_SHOT",
        "EDEN_GAME_PKT",
        "EDEN_REQUIRE_GAME_DAT",
        "EDEN_GAME_DAT",
        "EDEN_DATA_DIR",
    ] {
        let mut env = names(&DESKTOP);
        env.push(OsString::from(switch));
        assert_eq!(
            developer_switch(env, &[]),
            Some(switch.to_owned()),
            "{switch}"
        );
    }
}

/// Windows variable names are case-insensitive, so a lower-case `eden_map`
/// is `EDEN_MAP` to every reader; a name that only contains the prefix is not
/// one.
///
/// Fails when the prefix is compared case-sensitively (`eden_map`) or with
/// `contains` (`NOT_EDEN_MAP`).
#[test]
fn the_prefix_is_case_folded_and_anchored() {
    assert_eq!(
        developer_switch(names(&["eden_map"]), &[]),
        Some("eden_map".to_owned())
    );
    assert_eq!(
        developer_switch(names(&["NOT_EDEN_MAP", "EDENMAP", "EDEN"]), &[]),
        None
    );
}

/// Any client argument (`-image`, `-character`, an unknown one) is the client's
/// dispatch; a bare start (Eden's own flags already stripped, no `EDEN_*`)
/// shows the launcher.
///
/// Fails when `developer_switch` ignores `args`, or returns `Some` for any
/// environment.
#[test]
fn an_argument_skips_and_a_bare_start_shows_the_launcher() {
    for arg in ["-image", "-character", "--anything-else"] {
        assert_eq!(
            developer_switch(names(&DESKTOP), &[OsString::from(arg)]),
            Some(arg.to_owned()),
            "{arg}"
        );
    }
    assert_eq!(developer_switch(names(&DESKTOP), &[]), None, "a bare start");
    assert_eq!(
        developer_switch(Vec::new(), &[]),
        None,
        "an empty environment"
    );
}

/// The answer does not depend on the environment's order.
///
/// Fails with `.next()` instead of `.min()`.
#[test]
fn the_switch_named_is_the_same_in_any_order() {
    let a = developer_switch(names(&["EDEN_SHOT", "PATH", "EDEN_MAP"]), &[]);
    let b = developer_switch(names(&["EDEN_MAP", "PATH", "EDEN_SHOT"]), &[]);
    assert_eq!(a, Some("EDEN_MAP".to_owned()));
    assert_eq!(a, b);
}
