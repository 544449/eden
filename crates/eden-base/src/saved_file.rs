//! The player's saved files, one rule: a file that is there but does not
//! open, read or decode (a lock, a damaged file, another version's) is never
//! taken as empty and saved over. It is kept as it is until it reads or is
//! gone.
//!
//! A host reads its file by [`Held::load`], asks [`Held::before_save`]
//! before each save, and writes by [`write()`]. Each file kept so is named to
//! the player once ([`HELD_FILES`]).

use std::convert::Infallible;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The files that did not read in this process ([`name_held`]).
pub static HELD_FILES: Mutex<HeldFiles> = Mutex::new(HeldFiles::NONE);

/// The files that did not read, each to be named to the player once.
#[derive(Debug)]
pub struct HeldFiles {
    /// Every one so far.
    seen: Vec<PathBuf>,
    /// The names not said yet.
    waiting: Vec<String>,
}

impl HeldFiles {
    pub const NONE: Self = Self {
        seen: Vec::new(),
        waiting: Vec::new(),
    };

    /// `path` did not read: its name waits, the first time only.
    pub fn add(&mut self, path: &Path) {
        if self.seen.iter().any(|p| p == path) {
            return;
        }
        self.seen.push(path.to_path_buf());
        let name = path.file_name().unwrap_or_default();
        self.waiting.push(name.to_string_lossy().into_owned());
    }

    /// Whether a name waits.
    pub const fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The names not said yet, now taken as said.
    pub fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.waiting)
    }
}

/// `path` did not read and is not saved over: the chat names it once
/// (`WorldUi::say_held_files`).
pub fn name_held(path: &Path) {
    if let Ok(mut files) = HELD_FILES.lock() {
        files.add(path);
    }
}

/// What a saved file held when it was read.
pub enum Saved<T> {
    /// No file, or one of no bytes: the record starts empty and is saved as
    /// usual.
    Absent,
    /// The file's record.
    Loaded(T),
    /// A file that did not open, read or decode (the error).
    Unreadable(String),
}

/// `path`'s record by `decode`, telling an absent file from one that does
/// not read or decode. One longer than `max` bytes does not read: its
/// first part alone would lose the rest at the next save. Reports nothing.
pub fn load<T, E: std::fmt::Display>(
    path: &Path,
    max: u64,
    decode: impl FnOnce(&str) -> Result<T, E>,
) -> Saved<T> {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|f| f.take(max.saturating_add(1)).read_to_end(&mut bytes));
    match read {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Saved::Absent,
        Err(e) => return Saved::Unreadable(e.to_string()),
        Ok(n) if u64::try_from(n).unwrap_or(u64::MAX) > max => {
            return Saved::Unreadable(format!("longer than {max} bytes"));
        }
        Ok(0) => return Saved::Absent,
        Ok(_) => {}
    }
    match std::str::from_utf8(&bytes) {
        Err(e) => Saved::Unreadable(e.to_string()),
        Ok(text) => match decode(text) {
            Ok(record) => Saved::Loaded(record),
            Err(e) => Saved::Unreadable(e.to_string()),
        },
    }
}

/// `decode` for [`load`], for a format that skips what it cannot read.
pub fn lenient<T>(decode: impl FnOnce(&str) -> T) -> impl FnOnce(&str) -> Result<T, Infallible> {
    move |text| Ok(decode(text))
}

/// `text` to `path`, whole or not at all; a failure is reported.
pub fn write(path: &Path, text: &str) {
    if let Err(error) = eden_client::setup::settings::write_atomic(path, text.as_bytes()) {
        crate::report(&format_args!("{}: not saved ({error})", path.display()));
    }
}

/// Whether a host's file did not read when it was loaded, and so is not to
/// be saved over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held(bool);

impl Held {
    /// Not held ([`Default`], for a `static`).
    pub const NONE: Self = Self(false);

    /// [`load`] at the host's start: `None` without a record. A file that
    /// does not read is reported and held.
    pub fn load<T, E: std::fmt::Display>(
        &mut self,
        path: &Path,
        max: u64,
        decode: impl FnOnce(&str) -> Result<T, E>,
    ) -> Option<T> {
        self.0 = false;
        match load(path, max, decode) {
            Saved::Absent => None,
            Saved::Loaded(record) => Some(record),
            Saved::Unreadable(e) => {
                crate::report(&format_args!(
                    "{}: {e}; kept as it is, not saved over",
                    path.display()
                ));
                name_held(path);
                self.0 = true;
                None
            }
        }
    }

    /// Before a save. [`Saved::Absent`]: write (the file read at the start,
    /// or a held one is gone). [`Saved::Loaded`]: a held file reads again;
    /// its record is not in the host's yet. [`Saved::Unreadable`]: do not
    /// write.
    pub fn before_save<T, E: std::fmt::Display>(
        &mut self,
        path: &Path,
        max: u64,
        decode: impl FnOnce(&str) -> Result<T, E>,
    ) -> Saved<T> {
        if !self.0 {
            return Saved::Absent;
        }
        let saved = load(path, max, decode);
        self.0 = matches!(saved, Saved::Unreadable(_));
        saved
    }

    /// Before a save by a host that cannot take the file in once it runs:
    /// `false` for a held file until it is gone.
    pub fn may_write(&mut self, path: &Path) -> bool {
        self.0 = self.0
            && !matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{HELD_FILES, Held, HeldFiles, Saved, lenient, load, write};

    /// Catches a held file never named to the player, named at every read, or
    /// named with its folder.
    ///
    /// Fails if `Held::load` does not name the file, or `add` keeps no record
    /// of the ones named.
    #[test]
    fn a_held_file_is_named_once_without_its_folder() {
        let dir = std::env::temp_dir().join(format!("eden-held-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("held-name-test.txt");
        std::fs::write(&path, b"x").expect("write");
        for _ in 0..2 {
            let read = Held::default().load(&path, 8, str::parse::<u32>);
            assert_eq!(read, None);
        }
        let waiting = HELD_FILES.lock().expect("lock").waiting.clone();
        let named = waiting.iter().filter(|n| *n == "held-name-test.txt");
        assert_eq!(named.count(), 1, "{waiting:?}");

        let mut files = HeldFiles::NONE;
        files.add(&path);
        assert!(files.is_waiting());
        assert_eq!(files.take(), ["held-name-test.txt"]);
        files.add(&path);
        assert!(!files.is_waiting(), "said already");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Catches a file that does not read, does not decode or is too long taken
    /// as absent, or held after it reads or is gone.
    ///
    /// Fails if `load` cuts a long file, or `before_save` answers from the
    /// first read alone.
    #[test]
    fn a_file_that_does_not_read_is_held_until_it_reads_or_is_gone() {
        let dir = std::env::temp_dir().join(format!("eden-saved-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("record.txt");
        let number = |t: &str| t.trim().parse::<u32>();
        let mut held = Held::default();
        assert_eq!(held.load(&path, 8, number), None);
        assert!(matches!(held.before_save(&path, 8, number), Saved::Absent));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(&path, b"").expect("write");
        assert_eq!(held.load(&path, 8, number), None);
        assert!(matches!(held.before_save(&path, 8, number), Saved::Absent));
        write(&path, "7");
        assert_eq!(held.load(&path, 8, number), Some(7));
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 1);

        for bad in [&b"x"[..], b"\xff\xfe", b"123456789"] {
            std::fs::write(&path, bad).expect("write");
            assert_eq!(held.load(&path, 8, number), None);
            for _ in 0..2 {
                let again = held.before_save(&path, 8, number);
                assert!(matches!(again, Saved::Unreadable(_)));
            }
        }
        assert!(matches!(
            load(&path, 8, lenient(str::len)),
            Saved::Unreadable(_)
        ));
        write(&path, "9");
        assert!(matches!(
            held.before_save(&path, 8, number),
            Saved::Loaded(9)
        ));
        assert!(matches!(held.before_save(&path, 8, number), Saved::Absent));
        std::fs::write(&path, b"x").expect("write");
        assert_eq!(held.load(&path, 8, number), None);
        write(&path, "9");
        let mut other = held;
        assert!(!other.may_write(&path), "there, though it reads");
        std::fs::remove_file(&path).expect("remove");
        assert!(other.may_write(&path));
        assert!(matches!(held.before_save(&path, 8, number), Saved::Absent));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
