//! The texture-pack list: which
//! gMod/TexMod packs (`.tpf`, `.zip`, a bare `.dds`) Eden applies, in what
//! order, and which are switched off. UI-free: the settings menu calls it.
//!
//! - **The folder** is given by the caller (the composition root resolves it
//!   like its other local files). [`ModList::add`] copies a pack into it, so
//!   the list never depends on where the file was dropped from.
//! - **The order is the list's own, top first, and the top pack wins a
//!   shared texture**: never the file names'.
//! - **The file** is [`LIST_FILE`] in the folder, one line per pack, top
//!   first: `+` (enabled) or `-` (disabled), then the pack's file name.
//!   Written whole on every change. A line that is neither, or whose name
//!   is not a bare file name, is skipped; a missing file is an empty list.
//!   One that is there but does not read is never written over: the list is
//!   empty and takes no pack until the file reads or is gone.
//! - **[`ModList::apply`]** opens the enabled packs and hands them to
//!   `texmod_hook`. A change writes the list only: the caller ends its action
//!   with one [`ModList::apply_changes`], as each apply reads every enabled
//!   pack whole. A pack that will not open is
//!   logged and skipped, never an error for the others.
//!
//! The minimum input is an empty file (no packs); the file is read whole and is
//! as large as the user's list; a truncated or malformed line is skipped.

use std::io;
use std::path::{Path, PathBuf};

use eden_assets::texmod::pack::{Pack, PackKind, read_pack_file};

/// The list's file inside the mods folder.
pub const LIST_FILE: &str = "mods.txt";

/// The marks that open a line of [`LIST_FILE`].
const ENABLED: char = '+';
const DISABLED: char = '-';

/// Whether `name` is a plain file name inside the folder: not empty, no
/// separator (`/` or `\`), not `.` or `..`, not absolute or drive-relative.
/// A list line naming anything else is skipped, so a pack's removal never
/// deletes outside the folder.
fn is_bare_file_name(name: &str) -> bool {
    use std::path::Component;
    let mut parts = Path::new(name).components();
    !name.contains(['/', '\\'])
        && matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        )
}

/// Whether two pack names are one file: without case on Windows.
fn same_file(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.to_lowercase() == b.to_lowercase())
}

/// One pack in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModEntry {
    /// The pack's file name inside the mods folder.
    pub file: String,
    /// Whether it replaces textures.
    pub enabled: bool,
}

/// The packs, top (highest priority) first, and the folder that holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModList {
    dir: PathBuf,
    entries: Vec<ModEntry>,
    /// The file is there but did not read: not written over.
    unread: bool,
    /// Changed since the last [`Self::apply_changes`].
    changed: bool,
}

impl ModList {
    /// The list kept in `dir`; empty when the folder or its file is missing,
    /// or the file does not read. Of two lines naming one file the first
    /// counts.
    #[must_use]
    pub fn open(dir: PathBuf) -> Self {
        let (text, unread) = match std::fs::read_to_string(dir.join(LIST_FILE)) {
            Ok(text) => (text, false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (String::new(), false),
            Err(error) => {
                tracing::warn!(%error, "{LIST_FILE} does not read; kept as it is, not saved over");
                (String::new(), true)
            }
        };
        let mut entries: Vec<ModEntry> = Vec::new();
        for line in text.lines().map(|l| l.trim_end_matches('\r')) {
            let Some(file) = line
                .strip_prefix(ENABLED)
                .or_else(|| line.strip_prefix(DISABLED))
            else {
                continue;
            };
            if is_bare_file_name(file) && !entries.iter().any(|e| same_file(&e.file, file)) {
                entries.push(ModEntry {
                    file: file.to_owned(),
                    enabled: line.starts_with(ENABLED),
                });
            }
        }
        Self {
            dir,
            entries,
            unread,
            changed: false,
        }
    }

    /// The packs, top first.
    #[must_use]
    pub fn entries(&self) -> &[ModEntry] {
        &self.entries
    }

    /// Whether the list's file is there but did not read: it is not written
    /// over, and the list takes no pack.
    #[must_use]
    pub const fn is_unread(&self) -> bool {
        self.unread
    }

    /// The folder the packs are kept in.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How many textures pack `at` replaces (the menu's
    /// count); `None` past the list or for a pack that will not open. Reads
    /// the pack: the caller keeps the answer.
    #[must_use]
    pub fn texture_count(&self, at: usize) -> Option<usize> {
        let entry = self.entries.get(at)?;
        let path = self.dir.join(&entry.file);
        let bytes = read_pack_file(&path).ok()?;
        let pack = Pack::open(PackKind::from_path(&path), &entry.file, bytes).ok()?;
        Some(pack.index().entries.len())
    }

    /// Copies the pack at `source` into the folder and adds it, enabled, at
    /// the bottom; its place. A pack whose file name is already listed is
    /// replaced on disk and keeps its place.
    ///
    /// # Errors
    ///
    /// [`io::Error`] when `source` has no file name, the list's file does not
    /// read, or the copy or the list will not write; the list is unchanged
    /// then.
    pub fn add(&mut self, source: &Path) -> io::Result<usize> {
        if self.unread {
            *self = Self::open(std::mem::take(&mut self.dir));
        }
        if self.unread {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the pack list's file does not read; it is kept as it is",
            ));
        }
        let file = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "pack has no file name"))?
            .to_owned();
        std::fs::create_dir_all(&self.dir)?;
        let target = self.dir.join(&file);
        if source != target {
            std::fs::copy(source, &target)?;
        }
        let mut entries = self.entries.clone();
        let at = entries.iter().position(|e| same_file(&e.file, &file));
        let at = at.unwrap_or_else(|| {
            entries.push(ModEntry {
                file,
                enabled: true,
            });
            entries.len().saturating_sub(1)
        });
        self.change(entries)?;
        Ok(at)
    }

    /// Removes pack `at` from the list and deletes its copy; `false` past
    /// the list.
    ///
    /// # Errors
    ///
    /// [`io::Error`] when the list will not write; nothing is removed then.
    pub fn remove(&mut self, at: usize) -> io::Result<bool> {
        if at >= self.entries.len() {
            return Ok(false);
        }
        let mut entries = self.entries.clone();
        let entry = entries.remove(at);
        self.change(entries)?;
        // A copy that is already gone leaves nothing to delete.
        let _ = std::fs::remove_file(self.dir.join(entry.file));
        Ok(true)
    }

    /// Enables or disables pack `at`; `false` past the list.
    ///
    /// # Errors
    ///
    /// [`io::Error`] when the list will not write.
    pub fn set_enabled(&mut self, at: usize, enabled: bool) -> io::Result<bool> {
        let mut entries = self.entries.clone();
        let Some(entry) = entries.get_mut(at) else {
            return Ok(false);
        };
        entry.enabled = enabled;
        self.change(entries)?;
        Ok(true)
    }

    /// Moves pack `from` to place `to` (0 is the top); `false` when either
    /// is past the list.
    ///
    /// # Errors
    ///
    /// [`io::Error`] when the list will not write.
    pub fn move_entry(&mut self, from: usize, to: usize) -> io::Result<bool> {
        if from >= self.entries.len() || to >= self.entries.len() {
            return Ok(false);
        }
        let mut entries = self.entries.clone();
        let entry = entries.remove(from);
        entries.insert(to, entry);
        self.change(entries)?;
        Ok(true)
    }

    /// Opens the enabled packs and makes them what `texmod_hook` replaces
    /// textures from. Textures decoded after this see the new list (see
    /// `texmod_hook` for which those are).
    pub fn apply(&self) {
        let mut packs = Vec::new();
        for entry in self.entries.iter().filter(|e| e.enabled) {
            let path = self.dir.join(&entry.file);
            let opened = read_pack_file(&path)
                .and_then(|bytes| Pack::open(PackKind::from_path(&path), &entry.file, bytes));
            match opened {
                Ok(pack) => {
                    tracing::info!(
                        pack = %entry.file,
                        entries = pack.index().entries.len(),
                        "texture pack enabled"
                    );
                    packs.push((entry.file.clone(), pack));
                }
                Err(error) => tracing::warn!(pack = %entry.file, %error, "texture pack skipped"),
            }
        }
        crate::texmod_hook::install(packs);
    }

    /// [`Self::apply`] if a change landed since the last call: once at the end
    /// of a user's action, also of one that failed half way.
    pub fn apply_changes(&mut self) {
        if std::mem::take(&mut self.changed) {
            self.apply();
        }
    }

    /// Writes `entries`, whole or not at all, then makes them the list;
    /// on an error the list is unchanged.
    fn change(&mut self, entries: Vec<ModEntry>) -> io::Result<()> {
        let mut text = String::new();
        for entry in &entries {
            text.push(if entry.enabled { ENABLED } else { DISABLED });
            text.push_str(&entry.file);
            text.push('\n');
        }
        crate::setup::settings::write_atomic(&self.dir.join(LIST_FILE), text.as_bytes())?;
        self.entries = entries;
        self.changed = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;

    /// Add copies the pack in, the list order is the list's own (not the
    /// file names'), and every change is on disk for the next open.
    #[test]
    fn the_list_keeps_its_own_order_and_survives_a_reopen() {
        let root = std::env::temp_dir().join(format!("eden-mods-list-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("mods");
        std::fs::create_dir_all(&root).unwrap();
        // Bare `.dds` packs: the file name carries the hash; the bytes are
        // read only when a texture hits, which no test texture does.
        let (a, b) = (root.join("a_0x11112222.dds"), root.join("b_0x33334444.dds"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();

        let mut list = ModList::open(dir.clone());
        assert_eq!(list.entries(), []);
        assert_eq!(list.add(&a).unwrap(), 0);
        assert_eq!(list.add(&b).unwrap(), 1);
        assert!(dir.join("b_0x33334444.dds").is_file());
        assert!(list.move_entry(1, 0).unwrap());
        assert!(list.set_enabled(1, false).unwrap());
        list.apply_changes();

        let reopened = ModList::open(dir.clone());
        assert_eq!(reopened, list);
        let names: Vec<_> = reopened
            .entries()
            .iter()
            .map(|e| (e.file.as_str(), e.enabled))
            .collect();
        assert_eq!(
            names,
            [("b_0x33334444.dds", true), ("a_0x11112222.dds", false)]
        );

        assert!(list.remove(0).unwrap());
        assert!(!dir.join("b_0x33334444.dds").exists());
        assert!(!list.remove(5).unwrap());
        assert_eq!(ModList::open(dir).entries().len(), 1);
        crate::texmod_hook::install(Vec::new());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Catches the player's pack list replaced by one dropped pack because
    /// `mods.txt` did not read, and a list or a pack file changed by a call
    /// that failed.
    ///
    /// It fails if any failed read is taken as a missing file, or a change is
    /// made before the list is written.
    #[test]
    fn an_unreadable_list_is_not_written_over_and_a_failed_change_changes_nothing() {
        let root = std::env::temp_dir().join(format!("eden-mods-held-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("mods");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (root.join("a_0x11112222.dds"), root.join("b_0x33334444.dds"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let file = dir.join(LIST_FILE);
        let bad = b"\xff\xfe+\0";
        std::fs::write(&file, bad).unwrap();
        let mut list = ModList::open(dir.clone());
        assert!(list.add(&a).is_err());
        assert!(list.is_unread());
        assert_eq!(std::fs::read(&file).unwrap(), bad);
        assert!(!dir.join("a_0x11112222.dds").exists());

        std::fs::write(&file, "-old.tpf\n").unwrap();
        assert_eq!(list.add(&a).unwrap(), 1, "reads again: taken in first");
        assert!(!list.is_unread());

        // The list's own name taken by a folder: no write lands.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("in the way")).unwrap();
        let before = list.clone();
        assert!(list.add(&b).is_err());
        assert!(list.remove(1).is_err());
        assert!(list.set_enabled(0, true).is_err());
        assert!(list.move_entry(0, 1).is_err());
        assert_eq!(list, before);
        assert!(dir.join("a_0x11112222.dds").exists(), "its pack is kept");
        crate::texmod_hook::install(Vec::new());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Catches one file listed twice on Windows, where `A.tpf` and `a.tpf` are
    /// one: removing either row would delete the file of both.
    ///
    /// It fails if names are compared with case there.
    #[cfg(windows)]
    #[test]
    fn one_file_is_listed_once_whatever_its_case() {
        let root = std::env::temp_dir().join(format!("eden-mods-case-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("mods");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(LIST_FILE),
            "+a_0x11112222.dds\n-A_0x11112222.dds\n",
        )
        .unwrap();
        let mut list = ModList::open(dir);
        assert_eq!(list.entries().len(), 1);
        let upper = root.join("A_0X11112222.DDS");
        std::fs::write(&upper, b"a").unwrap();
        assert_eq!(list.add(&upper).unwrap(), 0);
        assert_eq!(list.entries().len(), 1);
        crate::texmod_hook::install(Vec::new());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A list line is a bare file name in the folder: one with a separator,
    /// `..` or an absolute path is skipped, so a remove can never delete
    /// outside it. **Fails if** such a name is taken from the file again.
    #[test]
    fn a_list_line_that_is_not_a_bare_file_name_is_skipped() {
        let dir = std::env::temp_dir().join(format!("eden-mods-names-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(LIST_FILE),
            "+../escape.tpf\n+sub/inner.tpf\n-..\\escape.tpf\n+/abs.tpf\n+C:\\abs.tpf\n+..\n+ok.tpf\n",
        )
        .unwrap();
        let names: Vec<String> = ModList::open(dir.clone())
            .entries()
            .iter()
            .map(|e| e.file.clone())
            .collect();
        assert_eq!(names, ["ok.tpf"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
