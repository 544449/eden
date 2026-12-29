//! When the login opens the EULA
//! dialog, and which text it shows.
//!
//! | Here | Client |
//! |---|---|
//! | [`due`] | The EULA check at login: the home territory's EULA row; a home territory of `-1` skips it; otherwise the dialog opens when the row's version is non-zero and differs from the account's accepted one |
//! | [`eula`] | The EULA row of a territory: `{territory, version, file[11]}` (by text language); seven rows |
//! | [`Eula::file_id`] | The EULA frame's file open: `row.file[language < 11 ? language : 0]`; each name is a two-unit encoded file id. A text that will not load disables Accept |
//!
//! Assumed: the accepted version is the `u8` that `AtoC 17 AccountInfo`
//! carries.
//!
//! Source: GWCA names, as labels only.

use std::cell::Cell;
use std::sync::OnceLock;

/// The client's encoded file name → file id (the client's id-to-path
/// inverse; GWCA's `FileHashToFileId`): `(w0 − 0xff00ff) + w1 · 0xff00`
/// for two units above `0xff`.
#[must_use]
pub const fn file_id_from_name(w0: u16, w1: u16) -> u32 {
    (w0 as u32)
        .wrapping_add((w1 as u32).wrapping_mul(0xff00))
        .wrapping_sub(0x00ff_00ff)
}

/// The text languages a row names a file for (0..=10).
pub const LANGUAGES: usize = 11;

/// One EULA row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eula {
    /// The row's territory.
    pub territory: u32,
    /// The version an account must have accepted; 0 = none asked.
    pub version: u8,
    /// Per text language, the file id of its text.
    pub files: [u32; LANGUAGES],
}

impl Eula {
    /// The text's file id for text language `language` (language 0's past the
    /// row's 11).
    #[must_use]
    pub fn file_id(&self, language: u32) -> u32 {
        usize::try_from(language)
            .ok()
            .and_then(|l| self.files.get(l))
            .copied()
            .unwrap_or(self.files[0])
    }
}

/// The client's EULA text files, the same for every territory: English for
/// most languages, its own file for languages 2, 3 and 5.
const FILES: [u32; LANGUAGES] = [
    381_417, 381_417, 381_418, 381_419, 381_417, 381_420, 381_417, 381_417, 381_417, 381_417,
    381_417,
];

const fn row(territory: u32, version: u8) -> Eula {
    Eula {
        territory,
        version,
        files: FILES,
    }
}

/// The client's EULA rows, one per territory: territory 2 asks a version
/// past the others'.
const TABLE: [Eula; 7] = [
    row(0, 0x1a),
    row(1, 0x1a),
    row(2, 0x1b),
    row(3, 0x1a),
    row(4, 0x1a),
    row(5, 0x1a),
    row(6, 0x1a),
];

thread_local! {
    /// A test's made-up rows ([`use_test_eulas`]), this thread only.
    static TEST_TABLE: Cell<Option<&'static [Eula]>> = const { Cell::new(None) };
}

/// The rows: this thread's test rows, else the client's.
fn table() -> &'static [Eula] {
    TEST_TABLE.get().unwrap_or(&TABLE)
}

/// Makes made-up rows this thread's: for tests (here and in other crates),
/// which read no exe. Not the client's rows: territories 0..=3, version 7
/// (territory 2: 8), and language `l`'s text file `9000 + l`.
#[doc(hidden)]
pub fn use_test_eulas() {
    static MADE_UP: OnceLock<Vec<Eula>> = OnceLock::new();
    let made_up = MADE_UP.get_or_init(|| {
        (0..4_u32)
            .map(|territory| Eula {
                territory,
                version: if territory == 2 { 8 } else { 7 },
                files: std::array::from_fn(|l| {
                    9000_u32.saturating_add(u32::try_from(l).unwrap_or(0))
                }),
            })
            .collect()
    });
    TEST_TABLE.set(Some(made_up));
}

/// The row for `territory`; `None` past the table (the client asserts).
#[must_use]
pub fn eula(territory: u32) -> Option<Eula> {
    table().get(usize::try_from(territory).ok()?).copied()
}

/// The EULA check: the dialog's row when the account at home
/// territory `home` has accepted version `accepted` and must accept
/// another; `None` to go on (no row, version 0, or the same version).
#[must_use]
pub fn due(home: u32, accepted: u8) -> Option<Eula> {
    eula(home).filter(|e| e.version != 0 && e.version != accepted)
}

/// The EULA text from its file's bytes: an 8-bit text file, assumed UTF-8, read
/// lossily.
#[must_use]
pub fn text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// The EULA text of file `file_id` from the game data; `None` when it will
/// not load (Accept disabled).
pub fn load_text(source: &dyn eden_store::AssetSource, file_id: u32) -> Option<String> {
    crate::geometry::fetch(source, file_id)
        .ok()
        .map(|bytes| text(&bytes))
}

#[cfg(test)]
mod tests {
    use super::{due, eula, file_id_from_name, text, use_test_eulas};

    /// A two-unit name decodes to its file id (`(w0 - 0xff00ff) + w1 * 0xff00`);
    /// a row's text is its language's file, language 0's past the 11.
    #[test]
    fn a_name_decodes_and_a_row_picks_its_languages_text() {
        assert_eq!(file_id_from_name(0x0200, 0x0101), 65_537);
        use_test_eulas();
        let e = eula(2).expect("a made-up row");
        assert_eq!(
            [0, 2, 10, 11, 99].map(|l| e.file_id(l)),
            [9000, 9002, 9010, 9000, 9000]
        );
    }

    /// Due when the account's version differs; not for the same version,
    /// an unknown territory or -1 (`0xffff_ffff`). Over the made-up rows.
    #[test]
    fn the_dialog_is_due_on_a_new_version() {
        use_test_eulas();
        assert_eq!(due(2, 7).map(|e| e.version), Some(8));
        assert_eq!(due(2, 8), None);
        assert_eq!(due(0, 0).map(|e| e.version), Some(7));
        assert_eq!(due(4, 0), None);
        assert_eq!(due(u32::MAX, 0), None);
    }

    #[test]
    fn the_text_drops_a_bom_and_crlf() {
        assert_eq!(text(b"\xef\xbb\xbfA\r\nB"), "A\nB");
    }

    /// Without test rows the client's seven stand: territory 2 asks a newer
    /// version than the others, and a language past the row reads English.
    #[test]
    fn the_client_rows_stand_without_test_rows() {
        assert_eq!(due(0, 0x1a), None);
        assert_eq!(due(2, 0x1a).map(|e| e.version), Some(0x1b));
        assert_eq!(due(7, 0), None);
        let e = eula(6).expect("the client's last row");
        assert_eq!(
            [0, 2, 3, 5, 11].map(|l| e.file_id(l)),
            [381_417, 381_418, 381_419, 381_420, 381_417]
        );
    }
}
