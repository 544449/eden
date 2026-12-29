//! The pure half of `build.rs`: the version's numbers, and which commit and dirty
//! mark the build carries, from the three sources in order. `build.rs`
//! includes this file (`#[path]`) and runs the commands; the executable compiles
//! it in a test build only, for its tests.
//!
//! Sources, in order: `EDEN_BUILD_COMMIT` (a release script's; never
//! dirty); else `git rev-parse --short=10 HEAD`'s output, dirty when `git
//! status --porcelain` printed anything; else [`UNKNOWN`] (a source archive
//! with no `.git`, or no `git`).
//!
//! Eden-original; no reference-project provenance.

/// The commit text when no source gives one.
pub(crate) const UNKNOWN: &str = "unknown";
/// The dirty mark.
pub(crate) const DIRTY: &str = "+";
/// How many hex digits the commit text keeps.
pub(crate) const COMMIT_DIGITS: usize = 10;

/// The four fields of the Windows file version for `version`, `0.<yymmdd>.<b>`:
/// a field holds 65535 at most, so `0.261227.3` is `0.26.1227.3`. `None` for a
/// version of another form, a day that is none, or a `b` outside 1 to 99 (the
/// Android version code has two digits for it).
pub(crate) fn windows_version(version: &str) -> Option<[u16; 4]> {
    let (date, release) = version.strip_prefix("0.")?.split_once('.')?;
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit()) && !t.starts_with('0');
    if date.len() != 6 || !digits(date) || !digits(release) {
        return None;
    }
    let (year, day) = date.split_at_checked(2)?;
    let (year, day): (u16, u16) = (year.parse().ok()?, day.parse().ok()?);
    let release = release.parse().ok()?;
    let valid =
        matches!(day, 101..=1231) && matches!(day % 100, 1..=31) && matches!(release, 1..=99);
    valid.then_some([0, year, day, release])
}

/// A commit text: its first [`COMMIT_DIGITS`] characters when the trimmed
/// text is at least that long and all hex, else `None`.
pub(crate) fn parse_commit(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.get(..COMMIT_DIGITS)?;
    (text.chars().all(|c| c.is_ascii_hexdigit())).then(|| digits.to_ascii_lowercase())
}

/// `git status --porcelain`'s output: any non-blank line is a change.
pub(crate) fn parse_dirty(status: &str) -> bool {
    status.lines().any(|l| !l.trim().is_empty())
}

/// The `(commit, dirty mark)` pair from the sources in order (module docs):
/// `release` is `EDEN_BUILD_COMMIT`'s value, `rev_parse` and `status` the
/// two commands' output when they ran and succeeded.
pub(crate) fn choose(
    release: Option<&str>,
    rev_parse: Option<&str>,
    status: Option<&str>,
) -> (String, &'static str) {
    if let Some(commit) = release.and_then(parse_commit) {
        return (commit, "");
    }
    match rev_parse.and_then(parse_commit) {
        Some(commit) => {
            let dirty = if status.is_some_and(parse_dirty) {
                DIRTY
            } else {
                ""
            };
            (commit, dirty)
        }
        None => (UNKNOWN.to_owned(), ""),
    }
}

#[cfg(test)]
mod tests {
    use super::{DIRTY, UNKNOWN, choose, parse_commit, windows_version};

    /// The crate's version has the form, and the other forms have no numbers.
    ///
    /// Fails when the day is not checked or 100 releases a day are taken.
    #[test]
    fn a_version_is_its_day_and_release() {
        assert!(windows_version(env!("CARGO_PKG_VERSION")).is_some());
        assert_eq!(windows_version("0.261227.3"), Some([0, 26, 1227, 3]));
        assert_eq!(windows_version("0.300101.99"), Some([0, 30, 101, 99]));
        for other in [
            "0.0.1",
            "1.261227.1",
            "0.261227",
            "0.261227.0",
            "0.261227.100",
            "0.261227.03",
            "0.261327.1",
            "0.261200.1",
            "0.261232.1",
            "0.2612271.1",
            "0.261227.1-a",
        ] {
            assert_eq!(windows_version(other), None, "{other}");
        }
    }

    /// The fallbacks, in order.
    ///
    /// Fixture: a release value beside git output (the release wins); git
    /// output with and without a change; no git at all; output that is not
    /// a commit (an error text, a short hash).
    /// Fails when `choose` ignores `release` or `status`, or returns `""`
    /// instead of `UNKNOWN`.
    #[test]
    fn the_commit_falls_back_release_then_git_then_unknown() {
        let head = "abcdef0123\n";
        assert_eq!(
            choose(Some("0123456789abcdef"), Some(head), Some(" M x\n")),
            ("0123456789".to_owned(), "")
        );
        assert_eq!(
            choose(None, Some(head), Some(" M crates/x.rs\n")),
            ("abcdef0123".to_owned(), DIRTY)
        );
        assert_eq!(
            choose(None, Some(head), Some("")),
            ("abcdef0123".to_owned(), "")
        );
        assert_eq!(choose(None, None, None), (UNKNOWN.to_owned(), ""));
        assert_eq!(
            choose(Some(""), Some("fatal: not a git repository"), None),
            (UNKNOWN.to_owned(), "")
        );
        assert_eq!(parse_commit("abcdef"), None, "too short");
        assert_eq!(parse_commit("ABCDEF0123"), Some("abcdef0123".to_owned()));
    }
}
