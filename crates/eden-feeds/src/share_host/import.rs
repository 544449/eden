//! The settings share's import and its undo
//! (`eden_client::share::parse_import`).
//!
//! - **Read**: the file the user picks, at most
//!   [`share::MAX_IMPORT_BYTES`] (one byte more read to know), parsed whole;
//!   each settings file it carries then read by its own store's parser. Any
//!   error shows why and applies nothing.
//! - **Shown**: the import window (modal, `eden_ui::game::share_picker::
//!   ShareImport`): guarded changes by Eden's own option labels, the lists
//!   and files in full (the user's own `GWToolbox` settings: by name and
//!   count, [`counted`]). Nothing applies before Import. While it is up no
//!   hotkey fires and no alias can be typed (`WorldUi::qol_hotkey_key`).
//! - **Applied**: a save still waiting is written, then every store the
//!   import can touch is copied to `<data>/share-backup/<seconds>/` (local
//!   only; the bug report carries only `eden.toml` and the lists file by
//!   name, never this folder), the newest [`KEEP_BACKUPS`] kept. The options
//!   and the lists apply at once. The settings files are never written
//!   while their hosts run (they hold the old ones and write them): they
//!   wait in `<data>/share-pending/` and are moved into place at the next
//!   start before any store is read ([`apply_pending_at_start`]); the file
//!   each replaces is then copied over its slot in the newest backup, so
//!   what changed between the import and the start is not lost. A pending
//!   folder that does not read is reported and left, never half applied.
//!   A file equal to what is in place (a waiting one counting) is left out;
//!   a later import or profile load replaces waiting files slot by slot.
//! - **Undo last import**: asks first (later changes are lost; files come
//!   back at the next start). Prefs and lists come back at once; the files
//!   are dropped from pending when the import's never reached them, else put
//!   back through pending. What an earlier import or undo still had waiting
//!   waits again: the backup holds the pending folder too. An option the
//!   servers keep that `eden.toml` had no value for is set to what it was:
//!   they took the import's, and the next login would bring it back.
//! - **A restored backup** (`crate::world_ui`'s Backup module) waits in the
//!   pending folder the same way ([`wait_for_start`]).

use std::path::{Path, PathBuf};

use eden_client::eden_text::EdenText;
use eden_client::options::{OptionsPrefs, PrefId, spec};
use eden_client::qol::builds;
use eden_client::qol::lists::ListId;
use eden_client::share::{self, ImportChoice, ImportError, ImportPlan, Mark, ShareFile, ShownItem};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;
use eden_ui::game::dlg_msg::MsgBox;
use eden_ui::game::share_picker::{GuardedRow, ImportView, ItemKey, ShareImport};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{TextSource, Tree};

use super::{EXTENSION, SAVE_FILTER, ShareHost, file_path, normalised};
use crate::options::OptionsHost;

/// The backups' folder in Eden's data folder.
pub const BACKUP_DIR: &str = "share-backup";
/// The backups kept.
pub(super) const KEEP_BACKUPS: usize = 5;
/// The backup's list of what it holds: one line per store, `1` (copied as
/// `<index>.bak`) or `0` (absent).
const MANIFEST: &str = "manifest.txt";
/// The backup's prefs text of the options the servers keep that the import
/// changes and no store held ([`OptionsPrefs::unset_on_servers`]).
const SERVED: &str = "served.txt";
/// The pending files' folder in Eden's data folder.
pub const PENDING_DIR: &str = "share-pending";
/// The backup's copy of the pending folder, when files were waiting.
const WAITING_DIR: &str = "pending";
/// The pending folder's list, written last: its kind's line, then `put <slot>`
/// (the file `<slot>.new`) or `remove <slot>` lines.
const PENDING_LIST: &str = "pending.txt";
/// The first settings-file slot of [`stores`] (0 the prefs, 1 the lists:
/// those are applied at once, the files only through pending).
const FIRST_FILE_SLOT: usize = 2;
/// The open dialog's title.
const OPEN_TITLE: &str = "Import settings";
/// The undo question's box name and buttons.
const UNDO_NAME: &str = "EdenShareUndo";
/// See [`UNDO_NAME`].
const SLOT_CANCEL: u32 = 2;
/// See [`UNDO_NAME`].
const SLOT_UNDO: u32 = 5;

/// Every store an import can touch, in a fixed order (a backup's indexes):
/// the prefs (`eden.toml`), the lists file, the settings files. `None`
/// where a store has no place (a test build).
pub(super) fn stores() -> Vec<Option<PathBuf>> {
    let mut out = vec![
        eden_base::prefs::store(),
        if cfg!(any(test, feature = "test-support")) {
            None
        } else {
            eden_base::profile::data_file(crate::options::lists::STORE_FILE)
        },
    ];
    out.extend(ShareFile::ALL.into_iter().map(|f| {
        if cfg!(any(test, feature = "test-support")) {
            None
        } else {
            file_path(f)
        }
    }));
    out
}

/// Copies `stores` into a new folder `root/<stamp>` with its manifest, and
/// the files waiting in `pending` ([`WAITING_DIR`]); its path. Older folders
/// past [`KEEP_BACKUPS`] are removed.
///
/// # Errors
///
/// A folder or copy that fails: the import then does not go on.
pub(super) fn backup(
    root: &Path,
    pending: &Path,
    stores: &[Option<PathBuf>],
    stamp: u64,
) -> std::io::Result<PathBuf> {
    let dir = root.join(stamp.to_string());
    std::fs::create_dir_all(&dir)?;
    copy_waiting(pending, &dir.join(WAITING_DIR))?;
    let mut manifest = String::new();
    for (i, store) in stores.iter().enumerate() {
        let present = store.as_deref().is_some_and(Path::is_file);
        if let Some(path) = store.as_deref().filter(|_| present) {
            std::fs::copy(path, dir.join(format!("{i}.bak")))?;
        }
        manifest.push_str(if present { "1\n" } else { "0\n" });
    }
    eden_client::setup::settings::write_atomic(&dir.join(MANIFEST), manifest.as_bytes())?;
    prune(root);
    Ok(dir)
}

/// [`backup`] before an import of `prefs` into `options`, with [`SERVED`]: the
/// servers take the imported values, and once the undo has emptied the store
/// again the next login would bring them back.
///
/// # Errors
///
/// As [`backup`].
fn backup_before(
    root: &Path,
    pending: &Path,
    stores: &[Option<PathBuf>],
    stamp: u64,
    options: &OptionsHost,
    prefs: &[(PrefId, u32)],
) -> std::io::Result<()> {
    let dir = backup(root, pending, stores, stamp)?;
    let ids = prefs.iter().map(|&(id, _)| id);
    let served = options.prefs().unset_on_servers(ids).merge_into("");
    eden_client::setup::settings::write_atomic(&dir.join(SERVED), served.as_bytes())
}

/// The pending folder `from` copied to `to` in place of what is there, its
/// list last; with nothing waiting in `from`, `to` is only removed.
///
/// # Errors
///
/// A folder or file that does not copy.
fn copy_waiting(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        std::fs::remove_dir_all(to)?;
    }
    if !from.join(PENDING_LIST).is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let name = entry?.file_name();
        if name != PENDING_LIST {
            std::fs::copy(from.join(&name), to.join(&name))?;
        }
    }
    std::fs::copy(from.join(PENDING_LIST), to.join(PENDING_LIST)).map(drop)
}

/// The backup folders under `root`, oldest first (by their number).
fn folders(root: &Path) -> Vec<(u64, PathBuf)> {
    let mut out: Vec<(u64, PathBuf)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_str()?.parse::<u64>().ok()?;
            e.path().is_dir().then(|| (n, e.path()))
        })
        .collect();
    out.sort();
    out
}

/// Removes all but the newest [`KEEP_BACKUPS`] folders.
fn prune(root: &Path) {
    let all = folders(root);
    let extra = all.len().saturating_sub(KEEP_BACKUPS);
    for (_, dir) in all.into_iter().take(extra) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The newest backup folder, if any.
pub(super) fn newest(root: &Path) -> Option<PathBuf> {
    folders(root).pop().map(|(_, dir)| dir)
}

/// The backup's content of slot `i`: `Some(bytes)`, or `None` when the
/// store was absent.
///
/// # Errors
///
/// A manifest or copy that does not read.
fn backed_up(dir: &Path, i: usize) -> std::io::Result<Option<Vec<u8>>> {
    let manifest = std::fs::read_to_string(dir.join(MANIFEST))?;
    match manifest.lines().nth(i) {
        Some("1") => std::fs::read(dir.join(format!("{i}.bak"))).map(Some),
        Some(_) => Ok(None),
        None => Err(std::io::Error::other("the backup's manifest is short")),
    }
}

/// Puts the stores of `slots` back from `dir` byte for byte (a store the
/// backup did not hold is removed). Every slot is read before any is
/// written.
///
/// # Errors
///
/// A manifest that does not read or a copy that fails.
pub(super) fn restore_slots(
    dir: &Path,
    stores: &[Option<PathBuf>],
    slots: std::ops::Range<usize>,
) -> std::io::Result<()> {
    let mut back = Vec::new();
    for i in slots {
        if let Some(Some(path)) = stores.get(i) {
            back.push((path.clone(), backed_up(dir, i)?));
        }
    }
    for (path, bytes) in back {
        match bytes {
            Some(bytes) => eden_client::setup::settings::write_atomic(&path, &bytes)?,
            None if path.is_file() => std::fs::remove_file(&path)?,
            None => {}
        }
    }
    Ok(())
}

/// Why files wait in the pending folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PendingKind {
    /// An import's files: at the start, the file each replaces is kept in
    /// the newest backup first (what changed since the import is not lost).
    Import,
    /// An undo's files: put back as the backup held them.
    Undo,
}

impl PendingKind {
    const fn word(self) -> &'static str {
        match self {
            Self::Import => "import",
            Self::Undo => "undo",
        }
    }
}

/// Writes `entries` (`(slot, Some(bytes))` to put, `(slot, None)` to remove)
/// into the pending folder `root`, its list last: a folder without its list
/// is never applied.
///
/// # Errors
///
/// A folder or file that cannot be written.
pub(super) fn write_pending(
    root: &Path,
    kind: PendingKind,
    entries: &[(usize, Option<Vec<u8>>)],
) -> std::io::Result<()> {
    use std::fmt::Write as _;
    if root.exists() {
        std::fs::remove_dir_all(root)?;
    }
    std::fs::create_dir_all(root)?;
    let mut list = format!("{}\n", kind.word());
    for (i, bytes) in entries {
        match bytes {
            Some(bytes) => {
                eden_client::setup::settings::write_atomic(&root.join(format!("{i}.new")), bytes)?;
                let _ = writeln!(list, "put {i}");
            }
            None => {
                let _ = writeln!(list, "remove {i}");
            }
        }
    }
    eden_client::setup::settings::write_atomic(&root.join(PENDING_LIST), list.as_bytes())
}

/// The pending entries in `root`, every one read (`Ok(empty)`: nothing
/// pending).
///
/// # Errors
///
/// A list or file that does not read.
fn read_pending(root: &Path) -> std::io::Result<Vec<(usize, Option<Vec<u8>>)>> {
    let Ok(list) = std::fs::read_to_string(root.join(PENDING_LIST)) else {
        return Ok(Vec::new());
    };
    let bad = || std::io::Error::other("the pending list does not read");
    let mut out = Vec::new();
    for line in list.lines().skip(1) {
        let (verb, slot) = line.split_once(' ').ok_or_else(bad)?;
        let i: usize = slot.parse().map_err(|_| bad())?;
        out.push((
            i,
            match verb {
                "put" => Some(std::fs::read(root.join(format!("{i}.new")))?),
                "remove" => None,
                _ => return Err(bad()),
            },
        ));
    }
    Ok(out)
}

/// `new` settings files queued in the pending folder `root`, against the
/// files in place now (`stores`, a waiting one counting as in place): a file
/// equal to what is in place is left out; the rest replace what already
/// waits slot by slot (a second load or import switches, never refuses).
/// The number queued.
///
/// # Errors
///
/// A pending folder that does not read (it is left alone) or a write.
pub(super) fn queue_files(
    root: &Path,
    stores: &[Option<PathBuf>],
    new: Vec<(usize, Option<Vec<u8>>)>,
) -> std::io::Result<usize> {
    let mut waiting = read_pending(root)?;
    let mut queued = 0_usize;
    for (i, bytes) in new {
        let now = match waiting.iter().find(|(s, _)| *s == i) {
            Some((_, w)) => w.clone(),
            None => stores
                .get(i)
                .cloned()
                .flatten()
                .and_then(|p| std::fs::read(p).ok()),
        };
        if now == bytes {
            continue;
        }
        waiting.retain(|(s, _)| *s != i);
        waiting.push((i, bytes));
        queued = queued.saturating_add(1);
    }
    if queued > 0 {
        waiting.sort_by_key(|(s, _)| *s);
        write_pending(root, PendingKind::Import, &waiting)?;
    }
    Ok(queued)
}

/// A restored backup's files (`(slot, bytes)`) into the pending folder `root`
/// for the next start, in place of what waits for the same slots.
///
/// # Errors
///
/// A pending folder that does not read (it is left alone) or a write.
fn queue_restored(root: &Path, files: Vec<(usize, Vec<u8>)>) -> std::io::Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let kind = pending_kind(root).unwrap_or(PendingKind::Undo);
    let mut waiting = read_pending(root)?;
    waiting.retain(|(slot, _)| files.iter().all(|(i, _)| i != slot));
    waiting.extend(files.into_iter().map(|(i, bytes)| (i, Some(bytes))));
    write_pending(root, kind, &waiting)
}

/// Whether `root` holds a pending import or undo (its list is there), and
/// which.
pub(super) fn pending_kind(root: &Path) -> Option<PendingKind> {
    let list = std::fs::read_to_string(root.join(PENDING_LIST)).ok()?;
    match list.lines().next()? {
        "import" => Some(PendingKind::Import),
        "undo" => Some(PendingKind::Undo),
        _ => None,
    }
}

/// At the start, before any store is read: the pending files moved into
/// place. Everything is read and checked first; a list that does not read
/// leaves the folder as it is (`Err`, reported), never half applied. For
/// an import, the file each one replaces is first copied over its slot in
/// the newest backup under `backups`. `Ok(false)`: nothing pending.
///
/// # Errors
///
/// A list, a file or a backup that does not read or write.
pub(super) fn apply_pending(
    root: &Path,
    backups: &Path,
    stores: &[Option<PathBuf>],
) -> std::io::Result<bool> {
    let Ok(list) = std::fs::read_to_string(root.join(PENDING_LIST)) else {
        return Ok(false);
    };
    let bad = || std::io::Error::other("the pending list does not read");
    let mut lines = list.lines();
    let kind = match lines.next() {
        Some("import") => PendingKind::Import,
        Some("undo") => PendingKind::Undo,
        _ => return Err(bad()),
    };
    let mut entries = Vec::new();
    for line in lines {
        let (verb, slot) = line.split_once(' ').ok_or_else(bad)?;
        let i: usize = slot.parse().map_err(|_| bad())?;
        let path = stores.get(i).cloned().flatten().ok_or_else(bad)?;
        if i < FIRST_FILE_SLOT {
            return Err(bad());
        }
        let bytes = match verb {
            "put" => Some(std::fs::read(root.join(format!("{i}.new")))?),
            "remove" => None,
            _ => return Err(bad()),
        };
        entries.push((i, path, bytes));
    }
    if kind == PendingKind::Import
        && let Some(dir) = newest(backups)
    {
        let mut manifest: Vec<String> = std::fs::read_to_string(dir.join(MANIFEST))?
            .lines()
            .map(str::to_owned)
            .collect();
        for (i, path, _) in &entries {
            let line = manifest.get_mut(*i).ok_or_else(bad)?;
            if path.is_file() {
                std::fs::copy(path, dir.join(format!("{i}.bak")))?;
                "1".clone_into(line);
            } else {
                "0".clone_into(line);
            }
        }
        let text = manifest.join("\n") + "\n";
        eden_client::setup::settings::write_atomic(&dir.join(MANIFEST), text.as_bytes())?;
    }
    for (_, path, bytes) in entries {
        match bytes {
            Some(bytes) => eden_client::setup::settings::write_atomic(&path, &bytes)?,
            None if path.is_file() => std::fs::remove_file(&path)?,
            None => {}
        }
    }
    std::fs::remove_dir_all(root)?;
    Ok(true)
}

/// Undo: the prefs and lists back from the newest backup at once; the
/// files dropped from pending when the import's never reached them (what
/// waited before it waits again), else put back through pending (at the next
/// start), those that waited before the import as they waited. The backup is
/// removed.
///
/// # Errors
///
/// A backup that does not read or a store that does not write.
pub(super) fn undo_stores(
    backups: &Path,
    pending: &Path,
    stores: &[Option<PathBuf>],
) -> std::io::Result<bool> {
    let Some(dir) = newest(backups) else {
        return Ok(false);
    };
    if pending_kind(pending) == Some(PendingKind::Import) {
        copy_waiting(&dir.join(WAITING_DIR), pending)?;
    } else {
        let mut waited = read_pending(&dir.join(WAITING_DIR))?;
        let mut entries = Vec::new();
        for i in FIRST_FILE_SLOT..stores.len() {
            if stores.get(i).is_some_and(Option::is_some) {
                let bytes = match waited.iter().position(|(slot, _)| *slot == i) {
                    Some(at) => waited.swap_remove(at).1,
                    None => backed_up(&dir, i)?,
                };
                entries.push((i, bytes));
            }
        }
        write_pending(pending, PendingKind::Undo, &entries)?;
    }
    restore_slots(&dir, stores, 0..FIRST_FILE_SLOT)?;
    std::fs::remove_dir_all(&dir)?;
    Ok(true)
}

/// [`undo_stores`], then `options` read again, with the backup's [`SERVED`]
/// values set, so that they go to the servers.
///
/// # Errors
///
/// As [`undo_stores`].
fn undo_import(
    backups: &Path,
    pending: &Path,
    stores: &[Option<PathBuf>],
    options: &mut OptionsHost,
) -> std::io::Result<bool> {
    // A backup from before Eden wrote them has none.
    let served = newest(backups)
        .and_then(|dir| std::fs::read_to_string(dir.join(SERVED)).ok())
        .map_or_else(OptionsPrefs::new, |text| OptionsPrefs::decode(&text).0);
    let undone = undo_stores(backups, pending, stores)?;
    if undone {
        options.reload_stores_with(&served);
    }
    Ok(undone)
}

/// The slot of the settings file at `path` (its name in any case): one its
/// running host would write over. `None` for the options, the lists and every
/// other file.
pub fn file_slot(path: &Path) -> Option<usize> {
    slot_of(&stores(), path)
}

/// [`file_slot`] among `stores`.
fn slot_of(stores: &[Option<PathBuf>], path: &Path) -> Option<usize> {
    let same = |store: &Path| {
        let names = store.file_name().zip(path.file_name());
        store.parent() == path.parent() && names.is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    let slot = stores
        .iter()
        .position(|store| store.as_deref().is_some_and(same))?;
    (slot >= FIRST_FILE_SLOT).then_some(slot)
}

/// A restored backup's settings files ([`file_slot`]) put in place at the next
/// start, before any host reads them.
///
/// # Errors
///
/// As [`queue_restored`].
pub fn wait_for_start(files: Vec<(PathBuf, Vec<u8>)>) -> std::io::Result<()> {
    let Some(root) = pending_root() else {
        return Ok(());
    };
    let slots = files
        .into_iter()
        .filter_map(|(path, bytes)| Some((file_slot(&path)?, bytes)))
        .collect();
    queue_restored(&root, slots)
}

/// The backups' folder.
fn backup_root() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(BACKUP_DIR)
    }
}

/// The pending files' folder.
pub(super) fn pending_root() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(PENDING_DIR)
    }
}

/// At the start: a pending import's or undo's files moved into place
/// ([`apply_pending`]); a folder that does not read is reported and left.
pub fn apply_pending_at_start() {
    let (Some(root), Some(backups)) = (pending_root(), backup_root()) else {
        return;
    };
    match apply_pending(&root, &backups, &stores()) {
        Ok(true) => eden_base::report(&format_args!(
            "settings share: the pending files are in place"
        )),
        Ok(false) => {}
        Err(error) => eden_base::report(&format_args!(
            "{}: {error}; left as it is, nothing applied",
            root.display()
        )),
    }
}

/// Seconds since the epoch (a backup's name).
fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A carried settings file read by its own store's parser.
fn file_reads(file: ShareFile, text: &str) -> bool {
    match file {
        ShareFile::Keybinds | ShareFile::UiLayout | ShareFile::WidgetLayout => {
            normalised(file, text.to_owned()).is_some()
        }
        ShareFile::Builds => builds::parse_builds(text).is_ok(),
        ShareFile::HeroBuilds => builds::parse_hero_builds(text).is_ok(),
        ShareFile::Markers => eden_client::maps::shapes::parse(text).is_ok(),
        ShareFile::Hotkeys => eden_client::qol::hotkeys::decode(text).1.is_empty(),
    }
}

/// Why a file is refused, in Eden's words.
const fn why(error: &ImportError) -> EdenText {
    match error {
        ImportError::TooLarge => EdenText::ShareImportTooLarge,
        ImportError::Malformed | ImportError::NoVersion => EdenText::ShareImportNotSettings,
        ImportError::Newer(_) => EdenText::ShareImportNewer,
        ImportError::BadValue => EdenText::ShareImportBadValue,
    }
}

/// `text` read whole as a share file against `options`; every carried file
/// checked by its own parser.
///
/// # Errors
///
/// Why the whole file is refused.
pub(super) fn read_plan(text: &str, options: &OptionsHost) -> Result<ImportPlan, Refusal> {
    let plan = share::parse_import(text, options.prefs()).map_err(|e| (why(&e), 0))?;
    if plan.files.iter().any(|(f, t)| !file_reads(*f, t)) {
        return Err((EdenText::ShareImportBadFile, 0));
    }
    Ok(plan)
}

/// Whether a shown item must be shown in full whatever its size: the
/// command aliases and the hotkeys (they send).
const fn always_in_full(item: &ShownItem) -> bool {
    matches!(
        item,
        ShownItem::List(ListId::CommandAliases, _) | ShownItem::File(ShareFile::Hotkeys, _)
    )
}

/// An item's size in bytes, for the line that names it.
fn item_bytes(item: &ShownItem) -> usize {
    match item {
        ShownItem::List(_, rows) => rows.iter().map(String::len).sum(),
        ShownItem::File(_, text) => text.len(),
    }
}

/// `shown` within the window's [`MAX_SHOWN_ROWS`]: the aliases and the
/// hotkeys stay in full; the largest other items, as needed, become one
/// line that names their size and says they are not shown (the title keeps
/// their name). The rows bound is the window's, never the import's.
///
/// # Errors
///
/// The aliases and hotkeys alone are past the bound: their row count.
pub(super) fn fit_shown(
    mut shown: Vec<ShownItem>,
    language: eden_client::ui_strings::Language,
) -> Result<Vec<ShownItem>, Refusal> {
    use eden_ui::game::share_picker::{MAX_SHOWN_ROWS, shown_rows};
    let rows = |items: &[ShownItem]| shown_rows(items);
    let must: Vec<ShownItem> = shown
        .iter()
        .filter(|i| always_in_full(i))
        .cloned()
        .collect();
    let must_rows = rows(&must);
    if must_rows > MAX_SHOWN_ROWS {
        return Err((EdenText::ShareImportTooMuch, must_rows));
    }
    let mut order: Vec<usize> = (0..shown.len())
        .filter(|&i| shown.get(i).is_some_and(|it| !always_in_full(it)))
        .collect();
    let size = |i: usize| shown.get(i).map_or(0, |it| rows(std::slice::from_ref(it)));
    order.sort_by_key(|&i| std::cmp::Reverse(size(i)));
    for i in order {
        if rows(&shown) <= MAX_SHOWN_ROWS {
            break;
        }
        if let Some(item) = shown.get_mut(i) {
            let bytes = u32::try_from(item_bytes(item)).unwrap_or(u32::MAX);
            let line =
                eden_client::eden_text::resolve(EdenText::ShareShownBySize, Some(bytes), language);
            *item = match item {
                ShownItem::List(id, _) => ShownItem::List(*id, vec![line]),
                ShownItem::File(f, _) => ShownItem::File(*f, line),
            };
        }
    }
    Ok(shown)
}

/// How many entries a settings file holds: team builds, markers (with lines
/// and polygons), hotkeys; `None` for the files of places and key binds.
fn file_entries(file: ShareFile, text: &str) -> Option<usize> {
    match file {
        ShareFile::Builds => builds::parse_builds(text).ok().map(|b| b.len()),
        ShareFile::HeroBuilds => builds::parse_hero_builds(text).ok().map(|b| b.len()),
        ShareFile::Markers => eden_client::maps::shapes::parse(text).ok().map(|s| {
            [s.lines.len(), s.markers.len(), s.polygons.len()]
                .iter()
                .sum()
        }),
        ShareFile::Hotkeys => Some(eden_client::qol::hotkeys::decode(text).0.len()),
        ShareFile::Keybinds | ShareFile::UiLayout | ShareFile::WidgetLayout => None,
    }
}

/// `plan`'s lists and files, each with how many entries it holds.
pub(super) fn counted(plan: &ImportPlan) -> Vec<(ItemKey, Option<usize>)> {
    let lists = plan.lists.iter();
    let files = plan.files.iter();
    lists
        .map(|(id, rows)| (ItemKey::List(*id), Some(rows.len())))
        .chain(files.map(|(f, text)| (ItemKey::File(*f), file_entries(*f, text))))
        .collect()
}

/// The window's view of `plan`: guarded changes named by Eden's own labels.
fn view(plan: &ImportPlan) -> ImportView {
    let guarded = plan
        .prefs
        .iter()
        .filter(|c| c.mark == Mark::Guarded)
        .map(|c| GuardedRow {
            id: c.id,
            label: label(c.id),
            old: eden_ui::game::options::pref_value_text(c.id, c.old),
            new: eden_ui::game::options::pref_value_text(c.id, c.new),
        })
        .collect();
    let mut shown: Vec<ShownItem> = plan
        .lists
        .iter()
        .map(|(id, rows)| ShownItem::List(*id, rows.iter().map(|r| r.join("\t")).collect()))
        .collect();
    shown.extend(
        plan.files
            .iter()
            .map(|(f, text)| ShownItem::File(*f, text.clone())),
    );
    ImportView {
        parts: plan.parts().into_iter().collect(),
        guarded,
        shown,
        counted: Vec::new(),
        refused: plan.refused,
        files: !plan.files.is_empty(),
        own: false,
    }
}

/// An option's name: its Options row's label, else its prefs key (Eden's
/// own text either way, never the file's).
fn label(id: PrefId) -> LabelText {
    eden_ui::game::options::pref_label(id).unwrap_or_else(|| {
        LabelText::Authored(RichText::from_text(spec(id).map_or("?", |s| s.key)))
    })
}

/// Whose settings the import window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    /// A file from anyone.
    Shared,
    /// A profile in Eden's own folder.
    Profile,
    /// The user's own `GWToolbox` settings.
    Toolbox,
}

impl ShareHost {
    /// The Options' "Import settings...".
    pub const fn press_import(&mut self) {
        self.import_asked = true;
    }

    /// The Options' "Undo last import".
    pub const fn press_undo(&mut self) {
        self.undo_asked = true;
    }

    /// Whether the import window or the undo question is up (hotkeys and
    /// aliases hold still).
    pub const fn import_open(&self) -> bool {
        self.import.is_some() || self.undo_box.is_some()
    }

    /// Each frame: the import's and the undo's steps.
    pub(super) fn import_frame(&mut self, tree: &mut Tree, options: &mut OptionsHost) {
        if let Some(choice) = self.apply.take() {
            let applied = self.apply_import(&choice, options);
            if std::mem::take(&mut self.profile_loading) {
                self.loaded_lines(applied);
            }
            self.close_import = true;
        }
        if std::mem::take(&mut self.close_import) {
            if let Some(w) = self.import.take() {
                w.close(tree);
            }
            self.plan = None;
            self.profile_loading = false;
        }
        if std::mem::take(&mut self.import_asked) && self.import.is_none() {
            self.open_import(tree, options);
        }
        if let Some(slot) = self.undo_answer.take() {
            if let Some(b) = self.undo_box.take() {
                b.close(tree);
            }
            if slot == Some(SLOT_UNDO) {
                Self::undo(options);
            }
        }
        if std::mem::take(&mut self.undo_asked) && self.undo_box.is_none() {
            self.ask_undo(tree);
        }
    }

    /// The picked file read and shown (nothing in a test build).
    fn open_import(&mut self, tree: &mut Tree, options: &OptionsHost) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(path) = eden_platform::picker::open_file(OPEN_TITLE, SAVE_FILTER, EXTENSION)
        else {
            return;
        };
        let plan = read_capped(&path).and_then(|t| read_plan(&t, options));
        self.show_plan(tree, plan);
    }

    /// The import window over `plan`, or why the file was refused.
    pub(super) fn show_plan(&mut self, tree: &mut Tree, plan: Result<ImportPlan, Refusal>) {
        self.show_plan_ticked(tree, plan, Whose::Shared);
    }

    /// [`Self::show_plan`] of `whose` settings: one's own start with every
    /// box ticked.
    pub(super) fn show_plan_ticked(
        &mut self,
        tree: &mut Tree,
        plan: Result<ImportPlan, Refusal>,
        whose: Whose,
    ) {
        let language = u8::try_from(tree.scale().inputs.language).unwrap_or(0);
        let language = eden_client::ui_strings::Language(language);
        let shown = plan.and_then(|plan| {
            let mut v = view(&plan);
            v.own = whose != Whose::Shared;
            let items = std::mem::take(&mut v.shown);
            match whose {
                Whose::Shared | Whose::Profile => v.shown = fit_shown(items, language)?,
                // Nobody else can have written them: nothing to read first.
                Whose::Toolbox => v.counted = counted(&plan),
            }
            Ok((plan, v))
        });
        match shown {
            Ok((plan, v)) => {
                let choice = match whose {
                    Whose::Shared => plan.opening_choice(),
                    Whose::Profile | Whose::Toolbox => plan.everything_choice(),
                };
                self.import = Some(ShareImport::open(tree, &v, choice));
                self.plan = Some(plan);
            }
            Err((why, num)) => self.import = Some(ShareImport::refused(tree, why, num)),
        }
    }

    /// Import: the backup, then the choice applied; nothing when the backup
    /// fails. `Some(files)`: applied, with that many files waiting for the
    /// next start.
    pub(super) fn apply_import(
        &mut self,
        choice: &ImportChoice,
        options: &mut OptionsHost,
    ) -> Option<usize> {
        let plan = self.plan.as_ref()?;
        let chosen = plan.chosen(choice);
        if chosen.is_empty() {
            return Some(0);
        }
        // The backup holds the newest state: a save still waiting is written
        // first (the lists save on every change).
        options.flush_save();
        if let (Some(root), Some(pending)) = (backup_root(), pending_root())
            && let Err(error) =
                backup_before(&root, &pending, &stores(), stamp(), options, &chosen.prefs)
        {
            eden_base::report(&format_args!(
                "settings import: no backup, nothing applied: {error}"
            ));
            return None;
        }
        // The files wait for the next start: their hosts hold the old ones
        // and would write them back.
        let slots: Vec<(usize, Option<Vec<u8>>)> = chosen
            .files
            .iter()
            .filter_map(|(f, text)| {
                let i = ShareFile::ALL.iter().position(|x| x == f)?;
                Some((
                    FIRST_FILE_SLOT.saturating_add(i),
                    Some(text.as_bytes().to_vec()),
                ))
            })
            .collect();
        let queued = match pending_root() {
            Some(root) => match queue_files(&root, &stores(), slots) {
                Ok(n) => n,
                Err(error) => {
                    eden_base::report(&format_args!("settings import: files not kept: {error}"));
                    return None;
                }
            },
            None => 0,
        };
        options.import_prefs(&chosen.prefs);
        for (id, rows) in chosen.lists {
            options.import_list(id, rows);
        }
        tracing::info!("settings imported");
        Some(queued)
    }

    /// The undo question (or "nothing to undo").
    fn ask_undo(&mut self, tree: &mut Tree) {
        let eden = |text| LabelText::Client(TextSlot::new(StringKey::Eden { text, num: None }));
        let has = backup_root().and_then(|r| newest(&r)).is_some();
        let (body, buttons) = if has {
            (
                EdenText::ShareUndoAsk,
                vec![
                    (
                        SLOT_CANCEL,
                        eden(EdenText::ShareCancel),
                        TextSource::Runtime,
                    ),
                    (SLOT_UNDO, eden(EdenText::ShareUndoYes), TextSource::Runtime),
                ],
            )
        } else {
            (
                EdenText::ShareUndoNone,
                vec![(SLOT_CANCEL, eden(EdenText::ShareClose), TextSource::Runtime)],
            )
        };
        self.undo_box = Some(MsgBox::open_lines(
            tree,
            UNDO_NAME,
            (eden(body), 4),
            &buttons,
        ));
    }

    /// The newest backup put back, the stores read again.
    fn undo(options: &mut OptionsHost) {
        let (Some(backups), Some(pending)) = (backup_root(), pending_root()) else {
            return;
        };
        match undo_import(&backups, &pending, &stores(), options) {
            Ok(true) => tracing::info!("settings import undone"),
            Ok(false) => {}
            Err(error) => eden_base::report(&format_args!("settings undo: {error}")),
        }
    }

    /// The shot page: the import window over an invented plan (a guarded
    /// change, an alias list, a build file, two refused entries).
    pub fn open_import_shot(&mut self, tree: &mut Tree) {
        use eden_client::options::EdenPref;
        use eden_client::qol::lists::ListId;
        use eden_client::share::{Part, PrefChange};
        if let Some(w) = self.import.take() {
            w.close(tree);
        }
        let plan = ImportPlan {
            prefs: vec![PrefChange {
                id: PrefId::Eden(EdenPref::PartyBroadcast),
                old: 0,
                new: 1,
                mark: Mark::Guarded,
                part: Part::Options,
            }],
            lists: vec![(
                ListId::CommandAliases,
                vec![vec!["/gg".into(), "/resign".into()]],
            )],
            files: vec![(
                ShareFile::Builds,
                "{\"builds\":[{\"name\":\"Synthetic Team\",\"codes\":[\"OQASEZ\"]}]}".into(),
            )],
            refused: 2,
        };
        self.show_plan(tree, Ok(plan));
    }

    /// The undo question's notifies; `true` when it took one.
    pub(super) fn undo_notify(&mut self, notify: eden_ui::game::Notify) -> bool {
        let Some(b) = self.undo_box.as_ref() else {
            return false;
        };
        if !b.owns(notify) {
            return false;
        }
        self.undo_answer = Some(b.pressed(notify));
        true
    }
}

/// `path`'s text when it is at most [`share::MAX_IMPORT_BYTES`] of UTF-8.
///
/// # Errors
///
/// Too large, or not text.
pub(super) fn read_capped(path: &Path) -> Result<String, Refusal> {
    use std::io::Read as _;
    let not_settings = |_| (EdenText::ShareImportNotSettings, 0);
    let file = std::fs::File::open(path).map_err(not_settings)?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(share::MAX_IMPORT_BYTES).unwrap_or(u64::MAX);
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(not_settings)?;
    if bytes.len() > share::MAX_IMPORT_BYTES {
        return Err((EdenText::ShareImportTooLarge, 0));
    }
    String::from_utf8(bytes).map_err(|_| (EdenText::ShareImportNotSettings, 0))
}

/// Why a file is refused: Eden's text and its number (`%num1%`).
pub(super) type Refusal = (EdenText, usize);

#[cfg(test)]
mod tests;
