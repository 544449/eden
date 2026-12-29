//! The program with a console it cannot write to.

use std::process::{Command, Stdio};

/// A pipe nobody reads: every write to it fails.
fn broken() -> std::io::Result<Stdio> {
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    Ok(writer.into())
}

/// A line that can be written nowhere is lost, not the run: a shot without
/// the archive it is told to need ends as a failure. With the shot's report
/// through `eprintln!` it would panic (exit code 101).
#[test]
fn a_lost_line_does_not_end_the_run() {
    let dir = std::env::temp_dir().join(format!("eden-console-{}", std::process::id()));
    let status = Command::new(env!("CARGO_BIN_EXE_eden"))
        .arg("--profile")
        .arg(dir.join("profile"))
        .env("EDEN_UI_SHOT", dir.join("shot"))
        .env("EDEN_REQUIRE_GAME_DAT", "1")
        .env_remove("EDEN_GAME_DAT")
        .stdin(Stdio::null())
        .stdout(broken().expect("a pipe"))
        .stderr(broken().expect("a pipe"))
        .status()
        .expect("eden starts");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(status.code(), Some(1), "a failure: {status}");
}
