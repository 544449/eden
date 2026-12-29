//! GWToolbox's `/version` (`ChatCommands.cpp` `CmdVersion`,
//! `0990981f2`, `upstream/dev` `e49e6ad6f`): three local Global lines for a
//! support screenshot — the game's build, the tool's own version, and the
//! operating system. Eden prints its own two lines there (`eden-cli`
//! `version.rs`: the selected game executable's `BuildId` and
//! Eden's version), then GWToolbox's operating-system line, built here from
//! what the platform read ([`OsVersion`], [`Wine`]).
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`os_line`] without a version | `"Windows (version unavailable)"` (no `ntdll`, or `RtlGetVersion` failed) |
//! | [`windows_name`] | `"Windows 11"` for 10.0 workstation builds from 22000, `"Windows 10"` below, `"Windows"` otherwise |
//! | [`os_line`] | `"{name} ({major}.{minor} build {build})"`; under Wine `"Wine {version} ({…})"`, and with the host `"{system} {release} - {…}"` |
//! | [`OS_PREFIX`] | `WriteChatF(CHANNEL_GLOBAL, L"Operating system: %ls", …)` |
//!
//! Nothing is sent: the lines are local.
//!
//! Source: transcribed from GWToolbox++ `ChatCommands.cpp` `CmdVersion`.

/// GWToolbox's third line's lead.
pub const OS_PREFIX: &str = "Operating system: ";
/// The first build numbered Windows 11 (`dwBuildNumber >= 22000`).
pub const WINDOWS_11_BUILD: u32 = 22_000;
/// `RtlGetVersion` failed or was not found.
pub const UNAVAILABLE: &str = "Windows (version unavailable)";

/// What `RtlGetVersion` answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OsVersion {
    /// `dwMajorVersion`.
    pub major: u32,
    /// `dwMinorVersion`.
    pub minor: u32,
    /// `dwBuildNumber`.
    pub build: u32,
    /// `wProductType == VER_NT_WORKSTATION`.
    pub workstation: bool,
}

/// What `ntdll`'s Wine exports answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wine {
    /// `wine_get_version`.
    pub version: String,
    /// `wine_get_host_version`'s system and release, when both came back.
    pub host: Option<(String, String)>,
}

/// The Windows product name GWToolbox writes for `v`.
#[must_use]
pub const fn windows_name(v: &OsVersion) -> &'static str {
    if v.major == 10 && v.minor == 0 && v.workstation {
        if v.build >= WINDOWS_11_BUILD {
            "Windows 11"
        } else {
            "Windows 10"
        }
    } else {
        "Windows"
    }
}

/// The operating system as GWToolbox's line names it (without
/// [`OS_PREFIX`]). As in GWToolbox, the Wine wrapping applies even when the
/// Windows version did not read.
#[must_use]
pub fn os_line(version: Option<&OsVersion>, wine: Option<&Wine>) -> String {
    let mut os = version.map_or_else(
        || UNAVAILABLE.to_owned(),
        |v| {
            format!(
                "{} ({}.{} build {})",
                windows_name(v),
                v.major,
                v.minor,
                v.build
            )
        },
    );
    if let Some(w) = wine {
        os = format!("Wine {} ({os})", w.version);
        if let Some((system, release)) = &w.host {
            os = format!("{system} {release} - {os}");
        }
    }
    os
}

/// The three lines in GWToolbox's order: the game's build, the tool's
/// version, the operating system.
#[must_use]
pub fn lines(client: String, eden: String, os: &str) -> [String; 3] {
    [client, eden, format!("{OS_PREFIX}{os}")]
}

#[cfg(test)]
mod tests {
    use super::{OsVersion, UNAVAILABLE, Wine, lines, os_line, windows_name};

    const fn v(major: u32, minor: u32, build: u32, workstation: bool) -> OsVersion {
        OsVersion {
            major,
            minor,
            build,
            workstation,
        }
    }

    /// GWToolbox's naming: 10.0 workstation from build 22000 is Windows 11,
    /// below it Windows 10; a server or another version is "Windows".
    #[test]
    fn the_windows_name_follows_gwtoolboxs_rule() {
        assert_eq!(windows_name(&v(10, 0, 22_000, true)), "Windows 11");
        assert_eq!(windows_name(&v(10, 0, 21_999, true)), "Windows 10");
        assert_eq!(windows_name(&v(10, 0, 26_100, false)), "Windows");
        assert_eq!(windows_name(&v(6, 1, 7601, true)), "Windows");
        assert_eq!(
            os_line(Some(&v(10, 0, 26_100, true)), None),
            "Windows 11 (10.0 build 26100)"
        );
        assert_eq!(os_line(None, None), UNAVAILABLE);
    }

    /// Under Wine the line wraps the Windows one, then the host's.
    #[test]
    fn wine_wraps_the_windows_line() {
        let ten = v(10, 0, 19_045, true);
        let mut wine = Wine {
            version: "9.0".to_owned(),
            host: None,
        };
        assert_eq!(
            os_line(Some(&ten), Some(&wine)),
            "Wine 9.0 (Windows 10 (10.0 build 19045))"
        );
        wine.host = Some(("Linux".to_owned(), "6.1.0".to_owned()));
        assert_eq!(
            os_line(Some(&ten), Some(&wine)),
            "Linux 6.1.0 - Wine 9.0 (Windows 10 (10.0 build 19045))"
        );
        assert_eq!(
            os_line(None, Some(&wine)),
            "Linux 6.1.0 - Wine 9.0 (Windows (version unavailable))"
        );
    }

    #[test]
    fn the_third_line_is_gwtoolboxs() {
        let [a, b, c] = lines("a".to_owned(), "b".to_owned(), "X");
        assert_eq!(
            (a.as_str(), b.as_str(), c.as_str()),
            ("a", "b", "Operating system: X")
        );
    }
}
