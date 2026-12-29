//! What this program was built as. The lines that show it are
//! `eden_base::version`'s; `build.rs` finds the commit and the mark.

pub(crate) use eden_base::version::{client_line, header_line};

/// The commit `build.rs` found.
const COMMIT: &str = env!("EDEN_COMMIT");
/// `+` when the tree had uncommitted changes.
const DIRTY: &str = env!("EDEN_DIRTY");

/// Hands the version to `eden_base`; call at the program's start.
pub(crate) fn hand_over() {
    eden_base::version::hand_over(env!("CARGO_PKG_VERSION"), COMMIT, DIRTY);
}

/// Eden's own version string.
pub(crate) fn eden_version() -> String {
    // A test runs no `main`.
    #[cfg(test)]
    hand_over();
    eden_base::version::eden_version()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use eden_base::version::format_version;

    use eden_base::version::folder_lines;

    use super::client_line;

    /// The format over a fixed commit, clean and dirty.
    ///
    /// Fails at the second check when the dirty mark is dropped.
    #[test]
    fn the_version_string_is_crate_version_and_commit() {
        assert_eq!(
            format_version("0.0.0", "0123456789", ""),
            "Eden 0.0.0 (0123456789)"
        );
        assert_eq!(
            format_version("0.0.0", "0123456789", "+"),
            "Eden 0.0.0 (0123456789+)"
        );
    }

    /// The client line names the build; the folder lines name the profile
    /// and the game-data path with its source.
    ///
    /// Fails when `folder_lines` leaves the source out.
    #[test]
    fn the_lines_name_the_build_the_profile_and_the_game_data() {
        assert_eq!(client_line(Some(12345)), "Game build 12345");
        let [profile, game] = folder_lines(
            Some(Path::new("/p")),
            Some((Path::new("/p/eden.container"), Some("container"))),
        );
        assert_eq!(profile, format!("Profile: {}", Path::new("/p").display()));
        assert_eq!(
            game,
            format!(
                "Game data: {} (container; origin not recorded)",
                Path::new("/p/eden.container").display()
            )
        );
    }
}
