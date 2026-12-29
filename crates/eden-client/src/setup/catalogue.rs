//! The failure catalogue for the codes the local
//! pre-flight ([`super::preflight`]) can produce or the launcher shows:
//! each code, whether it stops the start, its reason and its offered fixes.
//!
//! - **Kinds**: a row marked *(warning)* is [`Kind::Warning`],
//!   `4504` (*state*) is [`Kind::State`], every other row is a
//!   [`Kind::Failure`]. Only a failure stops the start (`Finding::blocking`).
//! - **`5402` is a warning, not a failure**: a first run may leave
//!   the acquire-exe screen with Later and still reach the mode screen. Live's own gates are
//!   unchanged.
//! - **`5116` is a warning** and does not disable Live.
//! - **`5401`**: a game executable that parses as a PE but yields no `BuildId`
//!   or key blob is a table that cannot be extracted (`5401`), not "not a
//!   readable PE" (`5403`).
//! - **`5101` and `5110` are catalogued, never produced by the pre-flight**:
//!   `5101` is not checked at Play, and the provisioning record holds no
//!   archive size or mtime to compare against for `5110`
//!   (`eden_store::ProvisioningRecord`: `depend_table`, `latest_exe`).
//! - The texts carry no path and no user name; a finding adds its paths
//!   through the caller's redaction (`preflight::Inputs::show`).

/// Whether a code stops the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The start stops on the problem screen.
    Failure,
    /// Shown on the mode screen; the start goes on.
    Warning,
    /// A state, shown on the mode screen and the home screen; the start goes on (`4504`).
    State,
}

/// One row of the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The `EDEN-` code.
    pub code: u16,
    /// Failure, warning or state.
    pub kind: Kind,
    /// The user-facing reason, without its path or build slots.
    pub reason: &'static str,
    /// The offered fixes, in order.
    pub fixes: &'static [&'static str],
}

impl Entry {
    /// `true` when the code stops the start.
    pub fn blocking(&self) -> bool {
        self.kind == Kind::Failure
    }
}

const fn row(code: u16, kind: Kind, reason: &'static str, fixes: &'static [&'static str]) -> Entry {
    Entry {
        code,
        kind,
        reason,
        fixes,
    }
}

/// The catalogue's rows for the local pre-flight.
pub const CATALOGUE: [Entry; 14] = [
    row(
        5101,
        Kind::Failure,
        "Another Eden is using this game data folder.",
        &["Close the other Eden and retry", "Cancel"],
    ),
    row(
        5102,
        Kind::Failure,
        "The game data (Gw.dat) was not found.",
        &[
            "Browse...",
            "Detect again",
            "Use Eden's container only",
            "Download game data",
        ],
    ),
    row(
        4501,
        Kind::Failure,
        "Gw.dat is being used by another program.",
        &["Close the game and retry", "Use a copy"],
    ),
    row(
        2501,
        Kind::Failure,
        "This file is not the game data (Gw.dat), or it is damaged.",
        &[
            "Pick another",
            "Start the game once to let it repair its Gw.dat",
        ],
    ),
    row(
        5401,
        Kind::Failure,
        "Eden cannot read the tables it needs from this Gw.exe.",
        &["Update Eden"],
    ),
    row(
        5402,
        Kind::Warning,
        "The game program is missing. Resume the game data download, or pick Gw.exe.",
        &[
            "Resume download",
            "Browse...",
            "Get it from Gw.dat",
            "Download it",
        ],
    ),
    row(
        5403,
        Kind::Failure,
        "This Gw.exe is not a program Eden can read.",
        &["Browse...", "Download"],
    ),
    row(
        4503,
        Kind::Failure,
        "Eden cannot write to a folder it needs.",
        &[
            "Choose another folder",
            "Move the Eden folder somewhere writable, or install instead",
        ],
    ),
    row(
        4504,
        Kind::State,
        "Game data is read-only. Eden will play from it and keep nothing it downloads.",
        &["OK", "Choose another game data folder", "Unlock the drive"],
    ),
    row(
        5107,
        Kind::Failure,
        "macOS is running Eden from a temporary location.",
        &["Move Eden to Applications (or out of Downloads) and reopen"],
    ),
    row(
        5110,
        Kind::Warning,
        "The game has been updated since Eden last ported its data.",
        &["Update Eden's container now", "Later"],
    ),
    row(
        5115,
        Kind::Warning,
        "Another Eden is using this profile. Settings changed in one may be overwritten by the other.",
        &["Continue", "Choose another profile (--profile)"],
    ),
    row(
        5116,
        Kind::Warning,
        "This Gw.exe is newer than this Eden supports. Live will still try; the server may refuse it.",
        &["Update Eden", "Explorer", "Choose another Gw.exe"],
    ),
    row(
        5117,
        Kind::Warning,
        "This folder will not travel with Eden.",
        &["OK", "Choose a folder inside the Eden folder"],
    ),
];

/// The row for `code`, when the catalogue has one.
pub fn entry(code: u16) -> Option<&'static Entry> {
    CATALOGUE.iter().find(|e| e.code == code)
}

/// Where in the launcher a failure that stopped the start is fixed: one short
/// line for the problem screen (its only way on is Back). `None` for a code
/// with no launcher fix.
#[must_use]
pub fn next_step(code: u16) -> Option<&'static str> {
    Some(match code {
        5102 | 2501 | 5401 | 5403 => "Fix it in Settings and folders > Game files...",
        4503 | 4504 => "Fix it in Settings and folders > Change folders...",
        4501 => "Close the game, then Back and Play again.",
        5101 => "Close the other Eden, then Back and Play again.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
