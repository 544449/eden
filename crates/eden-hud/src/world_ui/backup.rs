//! GWToolbox's Backup module (`Modules/BackupModule.cpp`) in the world:
//! the Options rows' buttons and lines, the OS file dialogs, the archive
//! written and read on a worker thread (`Resources::EnqueueWorkerTask`),
//! and the restore question. The archive format and the file filter are
//! `eden_client::qol::backup`'s. The settings folder is the profile root
//! (GWToolbox's `GetSettingsFolderPath`).
//!
//! - "Create backup now..." (480-484): the save dialog in the settings
//!   folder, `backup_<timestamp>.zip`; `.zip` added when missing (413);
//!   the archive of the files the three switches take, then "Backup
//!   created: \<name>" or "Failed to create backup." (416-422).
//! - "Browse for backup..." (492-495): the open dialog in the settings
//!   folder; a file that is not a ZIP is refused (400-403); else the
//!   question (507-543): "Backup & Restore" (a text-only backup into
//!   `backups/`, then the restore), "Restore Now", "Cancel"; Escape or the
//!   close box cancels (544-548).
//! - The restore writes every stored entry into the settings folder
//!   (`zip_extract`), then "Settings restored from \<name>" or "Failed to
//!   restore settings from backup." (426-435).
//! - `collect_files` (293-349): every file under the settings folder but
//!   `backups/`, by the filter.
//!
//! **OURS**: of Eden's settings file only the options go into an archive, and
//! no key or token does ([`kept`]); a restore keeps what is left out as it is
//! ([`restored`]). Saved chat goes in, as GWToolbox. No file is written while
//! its host may run, which would write its old state over it. The frame that
//! takes the worker's answer writes the options and the lists and reads them
//! again at once ([`WorldUi::backup_put`]); the files the settings share knows
//! wait for the next start, as an import's do, and so does every other file
//! ([`place_restored`]); a chat line says so. A world that goes waits for its
//! worker ([`WorldUi::backup_leave`]). The dialogs are the OS's
//! (`eden_platform::picker`, as the launcher's), the question Eden's message
//! box.
//!
//! Eden-original glue; the rules are the module's.

use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::backup::{self as rules, Entry, Kinds};
use eden_client::qol::lists;
use eden_client::setup::settings::{PREFS_FILE, SETTINGS_FILE, Settings, write_atomic};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::dlg_msg::MsgBox;
use eden_ui::game::options::pages::{Action, BackupLine, Status};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, TextSource, Tree};

use super::WorldUi;

/// The question's frame name.
const QUESTION_NAME: &str = "EdenBackupRestore";
/// Its buttons' slots: "Backup & Restore", "Restore Now", "Cancel" from
/// left to right (the message box stacks slot 2 rightmost, then 5, then 4).
const SLOT_BACKUP_RESTORE: u32 = 4;
const SLOT_RESTORE: u32 = 5;
const SLOT_CANCEL: u32 = 2;
/// FILETIME ticks a second, and the seconds from 1601 to 1970.
const TICKS: u64 = 10_000_000;
const UNIX_EPOCH_S: u64 = 11_644_473_600;

/// The folder in the settings folder where a restore's files wait for the
/// next start.
const WAITING_DIR: &str = "restore-pending";
/// The folders of files that wait for a start or for an undo: no archive
/// holds one and no restore writes into one.
const WAITING_DIRS: [&str; 3] = [
    WAITING_DIR,
    eden_feeds::share_host::PENDING_DIR,
    eden_feeds::share_host::BACKUP_DIR,
];

/// A worker's chat line: its text and what follows it (a file name).
type Line = (EdenText, String);

/// A worker's answer.
#[derive(Debug)]
enum Answer {
    /// Only a line.
    Line(Line),
    /// An archive (its file name) read into the settings folder.
    Restored(String, Restored),
}

/// What [`restore`] did.
#[derive(Debug, Default)]
struct Restored {
    /// The archive was read and every file so far written.
    whole: bool,
    /// The files for the frame to write or queue ([`is_held`]).
    held: Vec<(PathBuf, Vec<u8>)>,
}

/// The Backup module's state.
#[derive(Debug)]
pub struct BackupHost {
    /// The open restore question and its archive.
    question: Option<(MsgBox, PathBuf)>,
    /// The buttons pressed since the last frame.
    pressed: Vec<Action>,
    /// The question's answer (its button's slot; `None`: closed).
    #[allow(
        clippy::option_option,
        reason = "no answer yet, or the box closed with no button"
    )]
    answer: Option<Option<u32>>,
    /// The workers' answers.
    rx: mpsc::Receiver<Answer>,
    tx: mpsc::Sender<Answer>,
    /// The workers still running ([`WorldUi::backup_leave`]).
    workers: Vec<JoinHandle<()>>,
    /// The lines written (tests).
    #[cfg(test)]
    printed: Vec<Line>,
}

impl Default for BackupHost {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            question: None,
            pressed: Vec::new(),
            answer: None,
            rx,
            tx,
            workers: Vec::new(),
            #[cfg(test)]
            printed: Vec::new(),
        }
    }
}

/// The settings folder (the profile root); `None` without a profile.
fn settings_folder() -> Option<PathBuf> {
    eden_base::profile::get().map(|p| p.root().to_path_buf())
}

/// The local `FilenameTimestamp` and DOS stamp (`GetCurrentSystemTime`).
#[allow(
    clippy::integer_division,
    reason = "whole seconds, days, hours of a FILETIME"
)]
#[allow(clippy::many_single_char_names, reason = "date and time fields")]
fn stamps() -> (String, (u16, u16)) {
    let utc = eden_client::player_stats::filetime_now();
    let offset = eden_platform::utc_offset_seconds(utc).unwrap_or(0);
    let local = eden_client::qol::clock::local_filetime(utc, offset);
    let secs = (local / TICKS).saturating_sub(UNIX_EPOCH_S);
    let (y, mo, d) = eden_base::log_file::civil_from_days(secs / 86_400);
    let (h, mi, s) = eden_client::qol::clock::time_of_day(local);
    let n = |v: u64| u8::try_from(v).unwrap_or(0);
    let year = u16::try_from(y).unwrap_or(1980);
    let (mo, d, h, mi, s) = (n(mo), n(d), n(h), n(mi), n(s));
    (
        rules::filename_timestamp(year, mo, d, h, mi, s),
        rules::dos_date_time(year, mo, d, h, mi, s),
    )
}

/// The files that hold nothing but a key or a token.
const TOKEN_FILES: [&str; 2] = [super::twitch::REFRESH_FILE, super::teamspeak::TS5_KEY_FILE];

/// Whether `path` names Eden's file `name` as the file system reads it (any
/// case; Windows drops dots and spaces at the end).
fn is_file(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|f| {
        f.to_string_lossy()
            .trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case(name)
    })
}

fn is_token_file(path: &Path) -> bool {
    TOKEN_FILES.iter().any(|name| is_file(path, name))
}

/// Whether `path` is never archived: a token file, or the old prefs file,
/// which holds the login's account and is not read once there is a settings
/// file.
fn is_left_out(path: &Path) -> bool {
    is_token_file(path) || is_file(path, PREFS_FILE)
}

/// Whether the file at `path` is read again at once after a restore: the
/// options, the lists.
fn is_live(path: &Path) -> bool {
    is_file(path, SETTINGS_FILE) || is_file(path, eden_feeds::options::lists::STORE_FILE)
}

/// Whether the frame puts the restored file at `path` where it goes, not the
/// worker: one read again at once, or one of the settings share's.
fn is_held(path: &Path) -> bool {
    is_live(path) || eden_feeds::share_host::file_slot(path).is_some()
}

/// Whether the entry `name` lies in one of [`WAITING_DIRS`], as the file system
/// reads it.
fn is_waiting(name: &str) -> bool {
    let first = Path::new(name).components().find_map(|c| match c {
        Component::Normal(first) => Some(Path::new(first)),
        _ => None,
    });
    first.is_some_and(|first| WAITING_DIRS.iter().any(|dir| is_file(first, dir)))
}

/// The bytes of the file at `path` as an archive holds them: the settings
/// file's options ([`Settings::for_backup`]), the lists file without its keys
/// and tokens, any other as it is; `None` for one of those two that does not
/// read.
fn kept(path: &Path, data: Vec<u8>) -> Option<Vec<u8>> {
    let text = |data| String::from_utf8(data).ok();
    let out = if is_file(path, SETTINGS_FILE) {
        Settings::parse(&text(data)?).ok()?.for_backup().to_text()
    } else if is_file(path, eden_feeds::options::lists::STORE_FILE) {
        lists::encode(&lists::decode(&text(data)?).0.without_secrets())
    } else {
        return Some(data);
    };
    Some(out.into_bytes())
}

/// An archive's bytes for the file at `out` as a restore writes them: the
/// settings file there with the archive's options, the lists file with the
/// keys and tokens now in use; `Ok(None)`: the file there stays (a token file
/// in use).
///
/// # Errors
///
/// A settings file that does not read (the one there is then not written
/// over), or a lists file that is not text.
fn restored(out: &Path, data: Vec<u8>) -> Result<Option<Vec<u8>>, String> {
    let text = |data| String::from_utf8(data).map_err(|e| e.to_string());
    if is_token_file(out) {
        let used = std::fs::metadata(out).is_ok_and(|m| m.len() > 0);
        return Ok((!used).then_some(data));
    }
    if is_file(out, SETTINGS_FILE) {
        // The parser's messages quote the file, which may name the account.
        let new = Settings::parse(&text(data)?)
            .map_err(|_| "the archive's settings do not read".to_owned())?;
        let now = Settings::load(out)
            .map_err(|_| "the settings in use do not read".to_owned())?
            .unwrap_or_default();
        return Ok(Some(now.restored_from(&new).to_text().into_bytes()));
    }
    if is_file(out, eden_feeds::options::lists::STORE_FILE) {
        let (mut new, _) = lists::decode(&text(data)?);
        if let Ok(now) = std::fs::read_to_string(out) {
            new.keep_secrets_of(&lists::decode(&now).0);
        }
        return Ok(Some(lists::encode(&new).into_bytes()));
    }
    Ok(Some(data))
}

/// `collect_files`: the files under `folder` (not in `backups/` or
/// [`WAITING_DIRS`]) the filter takes, `/`-separated names, sorted.
fn collect(folder: &Path, kinds: Kinds) -> Option<Vec<Entry>> {
    if !folder.is_dir() {
        return None;
    }
    let mut out = Vec::new();
    let mut dirs = vec![folder.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in read.flatten() {
            let path = item.path();
            let Ok(kind) = item.file_type() else {
                continue;
            };
            let Ok(rel) = path.strip_prefix(folder) else {
                continue;
            };
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if kind.is_dir() {
                if name != rules::BACKUPS_DIR && !is_waiting(&name) {
                    dirs.push(path);
                }
                continue;
            }
            let ext = path
                .extension()
                .map_or_default(|e| format!(".{}", e.to_string_lossy()));
            if !kind.is_file() || !rules::included(&ext, kinds) || is_left_out(&path) {
                continue;
            }
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            match kept(&path, data) {
                Some(data) => out.push(Entry { name, data }),
                None => eden_base::report(&format_args!(
                    "{}: does not read; not in the backup",
                    path.display()
                )),
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Some(out)
}

/// `do_create_backup`: the archive of `folder`'s files at `zip`.
fn create(folder: &Path, zip: &Path, kinds: Kinds) -> bool {
    let Some(mut entries) = collect(folder, kinds) else {
        return false;
    };
    let (ts, dos) = stamps();
    entries.insert(0, rules::info_entry(&ts, env!("CARGO_PKG_VERSION")));
    if let Some(parent) = zip.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    write_atomic(zip, &rules::zip(&entries, dos)).is_ok()
}

/// `CreateAutoBackup`: a text-only archive in `backups/`.
fn auto_backup(folder: &Path) -> bool {
    let (ts, _) = stamps();
    let zip = folder
        .join(rules::BACKUPS_DIR)
        .join(rules::auto_backup_name(&ts));
    create(folder, &zip, Kinds::TEXT_ONLY)
}

/// An archive's `data` written to the file at `out` ([`restored`]); `false`
/// (reported) when it was not.
fn write_back(out: &Path, data: Vec<u8>) -> bool {
    let written = restored(out, data).and_then(|data| match data {
        Some(data) => write_atomic(out, &data).map_err(|e| e.to_string()),
        None => Ok(()),
    });
    if let Err(error) = &written {
        eden_base::report(&format_args!("{}: not restored: {error}", out.display()));
    }
    written.is_ok()
}

/// `zip_extract` for `folder`, but the frame's files ([`is_held`]): into
/// [`WAITING_DIR`], for [`place_restored`] at the next start; not whole when
/// the archive cannot be read, or (**OURS**) when a file was not written; the
/// others still are. An empty entry writes no file (`uncomp_sz > 0`); its
/// folder is made.
fn restore(zip: &Path, folder: &Path) -> Restored {
    let mut done = Restored::default();
    let Ok(bytes) = std::fs::read(zip) else {
        return done;
    };
    if !rules::is_zip(&bytes) {
        return done;
    }
    done.whole = true;
    let waiting = folder.join(WAITING_DIR);
    for e in rules::unzip(&bytes) {
        if is_waiting(&e.name) {
            continue;
        }
        let under = |root: &Path| e.name.split('/').fold(root.to_path_buf(), |p, n| p.join(n));
        let (out, wait) = (under(folder), under(&waiting));
        if e.data.is_empty() {
            if let Some(parent) = wait.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
        } else if is_held(&out) {
            done.held.push((out, e.data));
        } else if let Err(error) = write_atomic(&wait, &e.data) {
            eden_base::report(&format_args!("{}: not restored: {error}", out.display()));
            done.whole = false;
        }
    }
    done
}

/// At the start, before any host reads its file: what a restore left in
/// [`WAITING_DIR`] put in place in the settings folder `folder`. A file that
/// is not written is reported and waits for the start after.
pub fn place_restored(folder: &Path) {
    let waiting = folder.join(WAITING_DIR);
    if waiting.exists() && put_in_place(folder, &waiting) {
        let _ = std::fs::remove_dir_all(&waiting);
    }
}

/// Every file under `waiting` moved to its place in `folder`; whether none is
/// left there. A folder that does not list is reported and may hold some.
fn put_in_place(folder: &Path, waiting: &Path) -> bool {
    let mut whole = true;
    let mut dirs = vec![waiting.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let items = std::fs::read_dir(&dir).and_then(Iterator::collect::<std::io::Result<Vec<_>>>);
        let items = items.unwrap_or_else(|error| {
            eden_base::report(&format_args!("{}: not restored: {error}", dir.display()));
            whole = false;
            Vec::new()
        });
        for item in items {
            let path = item.path();
            let Ok(rel) = path.strip_prefix(waiting) else {
                continue;
            };
            let out = folder.join(rel);
            if path.is_dir() {
                let _ = std::fs::create_dir_all(&out);
                dirs.push(path);
                continue;
            }
            whole &= match std::fs::read(&path) {
                Ok(data) => write_back(&out, data) && std::fs::remove_file(&path).is_ok(),
                Err(error) => {
                    eden_base::report(&format_args!("{}: not restored: {error}", out.display()));
                    false
                }
            };
        }
    }
    whole
}

/// A path's file name, for the lines.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

impl WorldUi {
    /// The Options' Backup buttons ([`Action::BackupCreate`],
    /// [`Action::BackupBrowse`]), answered at [`Self::backup_frame`].
    /// Nothing while the Backup module is off.
    pub(super) fn backup_pressed(&mut self, action: Action) {
        if self.options.pref(PrefId::Eden(EdenPref::BackupModule)) != 0 {
            self.backup.pressed.push(action);
        }
    }

    fn backup_kinds(&self) -> Kinds {
        let on = |p| self.options.pref(PrefId::Eden(p)) != 0;
        Kinds {
            text: on(EdenPref::BackupTextFiles),
            image: on(EdenPref::BackupImageFiles),
            audio: on(EdenPref::BackupAudioFiles),
        }
    }

    /// "Create backup now...": the save dialog, then the archive on a
    /// worker.
    fn backup_create(&mut self, tree: &Tree) {
        let Some(folder) = settings_folder() else {
            return;
        };
        let (ts, _) = stamps();
        let title = resolve(EdenText::OptionsBackupCreate, None, tree_language(tree));
        let Some(mut zip) =
            eden_platform::picker::save_zip(&title, Some(&folder), &rules::backup_name(&ts))
        else {
            return;
        };
        if zip.extension().is_none_or(|e| e != "zip") {
            zip.as_mut_os_string().push(".zip");
        }
        // The archive holds the newest options.
        self.options.flush_save();
        let kinds = self.backup_kinds();
        self.backup_worker(move |tx| {
            let line = if create(&folder, &zip, kinds) {
                (EdenText::BackupCreated, file_name(&zip))
            } else {
                (EdenText::BackupFailed, String::new())
            };
            let _ = tx.send(Answer::Line(line));
        });
    }

    /// `work` on a worker thread, which sends its answers.
    fn backup_worker(&mut self, work: impl FnOnce(&mpsc::Sender<Answer>) + Send + 'static) {
        let tx = self.backup.tx.clone();
        let worker = std::thread::spawn(move || work(&tx));
        self.backup.workers.push(worker);
    }

    /// "Browse for backup...": the open dialog, then the question.
    fn backup_browse(&mut self, tree: &mut Tree) {
        let folder = settings_folder();
        let title = resolve(EdenText::OptionsBackupBrowse, None, tree_language(tree));
        let Some(path) = eden_platform::picker::pick(
            eden_platform::picker::PickKind::Zip,
            &title,
            folder.as_deref(),
        ) else {
            return;
        };
        self.backup_chosen(tree, path);
    }

    /// `on_restore_file_chosen`: a ZIP opens the question; anything else is
    /// refused.
    pub(super) fn backup_chosen(&mut self, tree: &mut Tree, path: PathBuf) {
        let mut head = [0u8; 4];
        let ok = std::fs::File::open(&path)
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
            .is_ok()
            && rules::is_zip(&head);
        if !ok {
            self.backup_line(tree, (EdenText::BackupNotZip, String::new()));
            return;
        }
        if let Some((b, _)) = self.backup.question.take() {
            b.close(tree);
        }
        let language = tree_language(tree);
        let t = |text| resolve(text, None, language);
        let body = format!(
            "{} {}\n\n{}\n{}",
            t(EdenText::OptionsBackupRestoreFrom),
            file_name(&path),
            t(EdenText::OptionsBackupOverwrite),
            t(EdenText::OptionsBackupAskFirst),
        );
        let button = |slot, text| {
            (
                slot,
                LabelText::Client(TextSlot::new(StringKey::Eden { text, num: None })),
                TextSource::Runtime,
            )
        };
        let buttons = [
            button(SLOT_CANCEL, EdenText::OptionsBackupCancel),
            button(SLOT_RESTORE, EdenText::OptionsBackupRestoreNow),
            button(SLOT_BACKUP_RESTORE, EdenText::OptionsBackupAndRestore),
        ];
        let b = MsgBox::open_lines(
            tree,
            QUESTION_NAME,
            (LabelText::Authored(RichText::from_text(&body)), 4),
            &buttons,
        );
        self.backup.question = Some((b, path));
    }

    /// The question's buttons and close: `true` when the notify was its
    /// (answered at [`Self::backup_frame`]).
    pub(super) fn backup_notify(&mut self, notify: Notify) -> bool {
        let Some((b, _)) = self.backup.question.as_ref() else {
            return false;
        };
        if !b.owns(notify) {
            return false;
        }
        self.backup.answer = Some(b.pressed(notify));
        true
    }

    /// The question answered: the box closed, then the restore (after a
    /// text-only backup for "Backup & Restore") on a worker.
    fn backup_answer(&mut self, tree: &mut Tree, slot: Option<u32>) {
        let Some((b, zip)) = self.backup.question.take() else {
            return;
        };
        b.close(tree);
        let first = match slot {
            Some(SLOT_BACKUP_RESTORE) => true,
            Some(SLOT_RESTORE) => false,
            // "Cancel", Escape, the close box.
            _ => return,
        };
        let Some(folder) = settings_folder() else {
            return;
        };
        self.backup_restore(folder, zip, first);
    }

    /// The restore on a worker; `first`: a text-only backup before it.
    fn backup_restore(&mut self, folder: PathBuf, zip: PathBuf, first: bool) {
        // The backup before it holds the newest options.
        self.options.flush_save();
        self.backup_worker(move |tx| {
            if first && !auto_backup(&folder) {
                let line = (EdenText::BackupPreRestoreFailed, String::new());
                let _ = tx.send(Answer::Line(line));
            }
            let _ = tx.send(Answer::Restored(file_name(&zip), restore(&zip, &folder)));
        });
    }

    /// The restore's held files: the options and the lists written and read
    /// again in this one step, so no save of the old ones comes between; the
    /// others wait for the next start. Then the restore's lines.
    fn backup_put(&mut self, tree: &Tree, name: String, done: Restored) {
        let Restored { mut whole, held } = done;
        let (live, later): (Vec<_>, Vec<_>) = held.into_iter().partition(|(path, _)| is_live(path));
        let reload = !live.is_empty();
        for (path, data) in live {
            whole &= write_back(&path, data);
        }
        if reload {
            self.options.reload_stores();
        }
        if let Err(error) = eden_feeds::share_host::wait_for_start(later) {
            eden_base::report(&format_args!("restore: the settings files: {error}"));
            whole = false;
        }
        if whole {
            self.backup_line(tree, (EdenText::BackupRestored, name));
            self.backup_line(tree, (EdenText::BackupRestoredRestart, String::new()));
        } else {
            self.backup_line(tree, (EdenText::BackupRestoreFailed, String::new()));
        }
    }

    /// The workers' answers since the last call: their lines into the chat, a
    /// restore's held files put.
    fn backup_answers(&mut self, tree: &Tree) {
        while let Ok(answer) = self.backup.rx.try_recv() {
            match answer {
                Answer::Line(line) => self.backup_line(tree, line),
                Answer::Restored(name, done) => self.backup_put(tree, name, done),
            }
        }
    }

    /// The world goes, or Eden closes: the workers still running are waited
    /// for and answered, else a restore's options and lists would be lost and
    /// an archive cut short.
    pub(super) fn backup_leave(&mut self, tree: &Tree) {
        for worker in std::mem::take(&mut self.backup.workers) {
            // One that panicked sent no answer.
            let _ = worker.join();
        }
        self.backup_answers(tree);
    }

    /// Each frame: the workers' answers, and the Options' Backup lines.
    pub(super) fn backup_frame(&mut self, tree: &mut Tree) {
        if let Some(slot) = self.backup.answer.take() {
            self.backup_answer(tree, slot);
        }
        if self
            .backup
            .question
            .as_ref()
            .is_some_and(|(b, _)| !b.is_live(tree))
        {
            self.backup.question = None;
        }
        for action in std::mem::take(&mut self.backup.pressed) {
            match action {
                Action::BackupCreate => self.backup_create(tree),
                Action::BackupBrowse => self.backup_browse(tree),
                _ => {}
            }
        }
        self.backup.workers.retain(|w| !w.is_finished());
        self.backup_answers(tree);
        let eden = |text| Some((StringKey::Eden { text, num: None }, None));
        for (line, text) in [
            (BackupLine::Kinds, EdenText::OptionsBackupKinds),
            (BackupLine::Restore, EdenText::OptionsBackupRestoreHeading),
            (BackupLine::Auto, EdenText::OptionsBackupAuto),
        ] {
            self.options
                .set_status(tree, Status::Backup(line), eden(text));
        }
        let folder = settings_folder().map(|f| {
            let label = resolve(EdenText::OptionsBackupFolder, None, tree_language(tree));
            format!("{label} {}", f.join(rules::BACKUPS_DIR).display())
        });
        // `TextDisabled`.
        let disabled = Some([0xa0, 0xa0, 0xa0, 0xff]);
        self.options.set_status_text(
            tree,
            Status::Backup(BackupLine::Folder),
            folder.as_deref().map(|t| (t, disabled)),
        );
    }

    /// `Log::Flash` / `Log::Error` / `Log::Warning`: a system chat line.
    fn backup_line(&mut self, tree: &Tree, (text, arg): Line) {
        let mut line = resolve(text, None, tree_language(tree));
        if !arg.is_empty() {
            line.push(' ');
            line.push_str(&arg);
        }
        #[cfg(test)]
        self.backup.printed.push((text, arg));
        self.chat
            .system_text(eden_client::chat::CommType::Global.wire(), &line);
    }
}

/// The client language the tree draws in.
fn tree_language(tree: &Tree) -> Language {
    Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0))
}

#[cfg(test)]
mod tests;
