//! The argument grammar's tests.

use std::ffi::OsString;
use std::path::PathBuf;

use super::{CONSOLE_FLAG, EdenArgs, EdenArgsError, strip};
use crate::launcher::profile::StartError;
use eden_client::setup::profile::{CONTAINER_FLAG, PROFILE_FLAG, ProfileError};

fn os(tokens: &[&str]) -> Vec<OsString> {
    tokens.iter().map(OsString::from).collect()
}

/// The three Eden flags and their values leave the line; every other token
/// reaches the client's grammar in its order, and that grammar then parses
/// it (the token it would refuse, `--profile`, is gone).
///
/// Fixture: the flags interleaved with client switches, a value placed
/// where a client switch could swallow it.
/// Fails when `strip` pushes the flag tokens onto `rest` as well.
#[test]
fn eden_flags_never_reach_the_client_grammar() {
    let raw = os(&[
        "-email",
        "a@b.c",
        PROFILE_FLAG,
        r"D:\Eden\EdenData\A",
        CONSOLE_FLAG,
        CONTAINER_FLAG,
        "EdenData/eden.container",
        "-image",
    ]);
    let (eden, rest) = strip(raw).expect("accepted");
    assert_eq!(
        eden,
        EdenArgs {
            profile: Some(PathBuf::from(r"D:\Eden\EdenData\A")),
            container: Some(PathBuf::from("EdenData/eden.container")),
            console: true,
        }
    );
    assert_eq!(rest, os(&["-email", "a@b.c", "-image"]));
    assert!(
        eden_client::parse(&rest).is_ok(),
        "the client grammar takes what is left"
    );
}

/// A flag given twice is refused, whichever it is.
///
/// Fails when the `slot.is_some()` / `eden.console` checks are removed (the
/// second value wins).
#[test]
fn a_repeated_flag_is_a_usage_error() {
    for flag in [PROFILE_FLAG, CONTAINER_FLAG] {
        let raw = os(&[flag, "/a", flag, "/b"]);
        assert_eq!(strip(raw), Err(EdenArgsError::Repeated { flag }));
    }
    let raw = os(&[CONSOLE_FLAG, CONSOLE_FLAG]);
    assert_eq!(
        strip(raw),
        Err(EdenArgsError::Repeated { flag: CONSOLE_FLAG })
    );
}

/// A path flag at the end, or followed by another Eden flag, has no value.
///
/// Fails when `next_if` is replaced by `next` (any token is a value:
/// `--console` becomes the profile).
#[test]
fn a_path_flag_without_a_value_is_a_usage_error() {
    assert_eq!(
        strip(os(&[PROFILE_FLAG])),
        Err(EdenArgsError::MissingValue { flag: PROFILE_FLAG })
    );
    assert_eq!(
        strip(os(&[PROFILE_FLAG, CONSOLE_FLAG])),
        Err(EdenArgsError::MissingValue { flag: PROFILE_FLAG })
    );
    assert_eq!(
        strip(os(&[CONTAINER_FLAG, PROFILE_FLAG, "/p"])),
        Err(EdenArgsError::MissingValue {
            flag: CONTAINER_FLAG
        })
    );
}

/// The resolution's refusal of a relative path without the marker is
/// a usage error (exit 2); a refused location (`EDEN-5107`) is not.
///
/// Fails when `is_usage` matches nothing or everything.
#[test]
fn a_relative_path_without_the_marker_is_exit_2() {
    let relative = StartError::Profile(ProfileError::RelativeArgument {
        flag: PROFILE_FLAG,
        path: PathBuf::from(r"EdenData\A"),
    });
    assert!(relative.is_usage());
    let drive = StartError::Profile(ProfileError::DriveRelativeArgument {
        flag: CONTAINER_FLAG,
        path: PathBuf::from(r"C:foo"),
    });
    assert!(drive.is_usage());
    let refused = StartError::Profile(ProfileError::RefusedLocation {
        path: PathBuf::from("/Applications/Eden.app/x"),
        reason: "a folder inside a .app bundle is replaced with the bundle",
    });
    assert!(!refused.is_usage());
}

/// The diagnostic names the flag and says what is needed, and carries no
/// value the user typed.
///
/// Fails when `MissingValue`'s text lacks the flag.
#[test]
fn the_usage_text_names_the_flag_only() {
    let text = EdenArgsError::MissingValue { flag: PROFILE_FLAG }.to_string();
    assert!(text.contains(PROFILE_FLAG), "{text}");
}
