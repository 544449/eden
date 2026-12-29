//! GWToolbox's list settings in Eden's local data
//! (`eden_client::qol::lists`), the Options list editor's model.
//!
//! - **The file**: `eden-lists.txt` in Eden's local data (none in a test
//!   build), read once, written on every change.
//! - **The party sort**: before the editor, the option read
//!   `party-sort.txt` (`crate::party_feed::sort`); a lists
//!   file with no party sort section takes that file's rules once.
//! - **The maps' names** the editor shows beside an id: the exe's mission
//!   names (`eden_base::game_tables::exe_tables`).
//!
//! - **The texture packs** (`ListId::Mods`) are not in that
//!   file: their rows are `eden_client::mods::ModList`'s (the folder
//!   `launcher::profile::mods_dir`), and an edit of the rows becomes its
//!   remove / move / enable calls. Each pack's texture count is read once.
//!
//! Eden-original glue; the lists are `eden_client::qol::lists`'.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eden_client::mods::ModList;

use eden_client::qol::lists::{self, ListId, Lists, Row};
use eden_client::ui_strings::StringKey;
use eden_ui::game::list_edit::ListContext;

/// The file's name in Eden's local data.
pub const STORE_FILE: &str = "eden-lists.txt";

/// The lists and their file.
#[derive(Debug, Default)]
pub struct ListsHost {
    /// Read from the file (once).
    loaded: bool,
    lists: Lists,
    /// The file (none in a test build).
    #[allow(clippy::option_option, reason = "not read yet / no store / a store")]
    store: Option<Option<PathBuf>>,
    /// The texture packs (opened on first use; none in a
    /// test build unless `Self::set_mods_dir` names a folder).
    #[allow(clippy::option_option, reason = "not opened yet / no folder / a list")]
    mods: Option<Option<ModList>>,
    /// Each pack's texture count by file name (`None`: it will not open).
    mod_counts: HashMap<String, Option<usize>>,
    /// The pack list changed since [`Self::take_mods_changed`].
    mods_changed: bool,
    /// Bumped when the file is read and when a stored list changes
    /// ([`Self::revision`]).
    revision: u64,
    /// The markers file's shapes as read (`None`:
    /// not read yet).
    shapes: Option<eden_client::maps::shapes::Shapes>,
    /// The markers file (`None`: [`markers_path`]; `Some(None)`: none).
    #[allow(clippy::option_option, reason = "the default / no file / a file")]
    markers: Option<Option<PathBuf>>,
    /// The markers file is there but did not read: edits are kept, not written.
    markers_unread: bool,
}

/// Bumped whenever the editor wrote `Markers.json`;
/// the map HUD reads the file again when it moved (`crate::maps_hud`).
pub static MARKERS_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The markers file (`Markers.json` in Eden's local data); none in a test
/// build.
pub fn markers_path() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file("Markers.json")
    }
}

/// The markers file's shapes (none, or one that does not read: empty).
pub fn read_markers() -> eden_client::maps::shapes::Shapes {
    markers_path()
        .and_then(|path| {
            read_markers_at(&path)
                .map_err(|e| tracing::warn!(error = %e, "Markers.json: not read"))
                .ok()
        })
        .unwrap_or_default()
}

/// The markers file at `path`: its shapes (a missing file: none), or why a
/// file that is there did not read or parse (such a file is not rewritten).
fn read_markers_at(path: &Path) -> Result<eden_client::maps::shapes::Shapes, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| {
        f.take(eden_client::qol::builds::json::MAX_INPUT as u64)
            .read_to_end(&mut bytes)
    });
    match read {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(eden_client::maps::shapes::Shapes::default());
        }
        Err(e) => return Err(e.to_string()),
    }
    eden_client::maps::shapes::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{e:?}"))
}

/// The file extensions of a texture pack.
const PACK_EXTENSIONS: [&str; 3] = ["tpf", "zip", "dds"];

/// Whether `path` names a texture pack (by its extension, any case).
pub fn is_pack(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PACK_EXTENSIONS.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

/// Dropped files that were not installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    /// Not a pack by its extension, or it would not copy, or
    /// [`Self::list_held`].
    pub paths: Vec<PathBuf>,
    /// The pack list's file does not read, so the list takes no pack.
    pub list_held: bool,
}

impl Refused {
    /// Whether `path` was refused.
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| p == path)
    }
}

/// The packs at `paths` installed into `list` at the top, enabled (the
/// first of `paths` topmost): the files added, by name, and the paths
/// refused (each reported). The game's Options, the
/// pregame's and the launcher's drops share it. The packs are read once.
pub fn install_packs(list: &mut ModList, paths: &[PathBuf]) -> (Vec<String>, Refused) {
    let mut added = Vec::new();
    let mut refused = Refused::default();
    for path in paths.iter().rev() {
        let placed = if is_pack(path) {
            list.add(path).and_then(|at| list.move_entry(at, 0))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a texture pack (.tpf, .zip, .dds)",
            ))
        };
        match placed {
            // By its name in the list: a file listed already keeps its own.
            Ok(_) => added.extend(list.entries().first().map(|e| e.file.clone())),
            Err(e) => {
                eden_base::report(&format_args!("{}: {e}", path.display()));
                refused.paths.push(path.clone());
            }
        }
    }
    list.apply_changes();
    refused.list_held = list.is_unread();
    (added, refused)
}

/// Held by each test that installs packs: the installed ones are the
/// process's, so a test that counts installs must run alone among them.
#[cfg(test)]
pub fn packs_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The pack list kept in `dir`; its file is named to the player when it
/// does not read.
fn open_mods(dir: PathBuf) -> ModList {
    let list = ModList::open(dir);
    if list.is_unread() {
        eden_base::saved_file::name_held(&list.dir().join(eden_client::mods::LIST_FILE));
    }
    list
}

/// Files dropped on the launcher or the
/// pregame window, installed into the profile's pack list (`mods_dir`) and
/// reported; the paths refused. The list applies at once (`ModList`), so a
/// later map or UI decode takes the packs.
pub fn install_dropped(paths: &[PathBuf]) -> Refused {
    let Some(dir) = eden_base::profile::mods_dir() else {
        eden_base::report(&format_args!(
            "mods: no profile, the dropped files were not installed"
        ));
        return Refused {
            paths: paths.to_vec(),
            list_held: false,
        };
    };
    let mut list = open_mods(dir);
    let (added, refused) = install_packs(&mut list, paths);
    for name in added {
        eden_base::report(&format_args!(
            "mods: {name} installed at the top of the list"
        ));
    }
    refused
}

/// A dropped file's line in `language`, "Texture
/// pack installed: `<name>` (enabled)", "Not a texture pack: `<name>`", or for
/// a pack that was not taken, the reason: the list does not read, or the
/// file did not copy (gone, unreachable, no room)
/// (`refused`: [`install_packs`]'). The one text the game's
/// chat line and every window's toast show.
pub fn drop_line(
    language: eden_client::ui_strings::Language,
    path: &Path,
    refused: &Refused,
) -> String {
    use eden_client::eden_text::{EdenText, resolve};
    let name = path
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let text = if !refused.contains(path) {
        EdenText::ModsInstalled
    } else if refused.list_held && is_pack(path) {
        EdenText::ModsListHeld
    } else if is_pack(path) {
        EdenText::ModsNotCopied
    } else {
        EdenText::ModsRefused
    };
    resolve(text, None, language).replacen("{}", &name, 1)
}

/// The login / character select / game window's
/// toast ([`eden_ui::game::drop_toast`]) and its clock: a dropped pack's line,
/// and on the login screen the phone's first Back's.
#[derive(Debug, Default)]
pub struct PackToast {
    shown: Option<eden_ui::game::drop_toast::DropToast>,
    last_tick: Option<std::time::Instant>,
}

impl PackToast {
    /// `line` at the bottom of the window, in place of a shown one.
    pub fn show(&mut self, tree: &mut eden_ui::game::Tree, line: &str) {
        self.show_for(tree, line, eden_ui::game::drop_toast::HOLD_SECS);
    }

    /// [`Self::show`] for `hold` seconds.
    pub fn show_for(&mut self, tree: &mut eden_ui::game::Tree, line: &str, hold: f32) {
        use eden_ui::game::drop_toast::DropToast;
        self.hide(tree);
        let root = tree.root();
        self.shown = Some(DropToast::open_for(tree, root, line, hold));
        self.last_tick = Some(std::time::Instant::now());
    }

    /// The shown toast goes at once.
    pub fn hide(&mut self, tree: &mut eden_ui::game::Tree) {
        if let Some(old) = self.shown.take() {
            old.close(tree);
        }
    }

    /// Each frame: the shown toast's clock.
    pub fn frame(&mut self, tree: &mut eden_ui::game::Tree) {
        let now = std::time::Instant::now();
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        if let Some(t) = self.shown.as_mut()
            && !t.advance(tree, dt)
        {
            self.shown = None;
        }
    }

    /// Whether a toast shows (the window keeps drawing frames).
    pub const fn is_up(&self) -> bool {
        self.shown.is_some()
    }
}

impl ListsHost {
    fn store(&mut self) -> Option<PathBuf> {
        self.store
            .get_or_insert_with(|| {
                if cfg!(any(test, feature = "test-support")) {
                    None
                } else {
                    eden_base::profile::data_file(STORE_FILE)
                }
            })
            .clone()
    }

    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(path) = self.store() else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                // A file that is there but does not read (not UTF-8, locked)
                // is not taken as empty and rewritten: this run keeps no
                // store, so the user's lists stay as they are on disk.
                eden_base::report(&format_args!(
                    "{}: {e}; not read, not written",
                    path.display()
                ));
                eden_base::saved_file::name_held(&path);
                self.store = Some(None);
                return;
            }
        };
        let (lists, notes) = lists::decode(&text);
        for note in notes {
            eden_base::report(&format_args!("{}: {note}; skipped", path.display()));
        }
        self.lists = lists;
        self.revision = self.revision.wrapping_add(1);
        let key = format!("[{}]", ListId::PartySort.spec().key);
        if !text.lines().any(|l| l.trim_end() == key) {
            let rules = crate::party_feed::sort::read_rules_file();
            if !rules.is_empty() {
                let rows = eden_client::party::sort::rows_from_rules(&rules);
                self.lists.set(ListId::PartySort, rows);
                self.save();
            }
        }
    }

    fn save(&mut self) {
        let Some(path) = self.store() else {
            return;
        };
        // Whole or not at all: a write cut short must not leave a file the
        // next run cannot read.
        let written = eden_client::setup::settings::write_atomic(
            &path,
            lists::encode(&self.lists).as_bytes(),
        );
        if let Err(e) = written {
            eden_base::report(&format_args!("{}: {e}", path.display()));
        }
    }

    /// The lists (read on the first call).
    pub fn get(&mut self) -> &Lists {
        self.load();
        if self.mods.is_none() {
            self.sync_mods();
        }
        if self.shapes.is_none() {
            self.sync_shapes();
        }
        &self.lists
    }

    /// The markers file's lines and markers as their
    /// lists' rows.
    fn sync_shapes(&mut self) {
        let shapes = self.read_shapes();
        self.shapes = Some(shapes);
        self.sync_shapes_rows();
    }

    /// The markers file this host reads and writes.
    fn markers_file(&self) -> Option<PathBuf> {
        self.markers.clone().unwrap_or_else(markers_path)
    }

    /// The markers file's shapes; one that is there but does not read is
    /// not taken as empty and rewritten: this run keeps edits in memory.
    fn read_shapes(&mut self) -> eden_client::maps::shapes::Shapes {
        let Some(path) = self.markers_file() else {
            return eden_client::maps::shapes::Shapes::default();
        };
        match read_markers_at(&path) {
            Ok(shapes) => shapes,
            Err(e) => {
                eden_base::report(&format_args!(
                    "{}: {e}; not read, not written",
                    path.display()
                ));
                eden_base::saved_file::name_held(&path);
                self.markers_unread = true;
                eden_client::maps::shapes::Shapes::default()
            }
        }
    }

    /// The editor's rows into the shapes, `Markers.json` written (a
    /// row it did not change keeps its shape as read), the map HUD told.
    fn edit_shapes(&mut self, id: ListId, rows: &[Row]) {
        use eden_client::maps::shapes::{
            lines_from_rows, markers_from_rows, polygons_from_rows, to_json,
        };
        let mut shapes = match self.shapes.take() {
            Some(s) => s,
            None => self.read_shapes(),
        };
        match id {
            ListId::MinimapLines => shapes.lines = lines_from_rows(&shapes.lines, rows),
            // The polygons.
            ListId::MinimapPolygons => shapes.polygons = polygons_from_rows(&shapes.polygons, rows),
            _ => shapes.markers = markers_from_rows(&shapes.markers, rows),
        }
        if let Some(path) = self.markers_file().filter(|_| !self.markers_unread) {
            // Whole or not at all: a write cut short must not leave a
            // markers file the next run cannot read.
            match eden_client::setup::settings::write_atomic(&path, to_json(&shapes).as_bytes()) {
                Ok(()) => {
                    MARKERS_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                Err(e) => eden_base::report(&format_args!("{}: not saved ({e})", path.display())),
            }
        }
        self.shapes = Some(shapes);
        self.sync_shapes_rows();
    }

    /// The rows again from the kept shapes (the editor shows what was kept).
    fn sync_shapes_rows(&mut self) {
        use eden_client::maps::shapes::{line_rows, marker_rows, polygon_rows};
        if let Some(s) = self.shapes.as_ref() {
            let (lines, markers, polygons) = (line_rows(s), marker_rows(s), polygon_rows(s));
            self.lists.set(ListId::MinimapLines, lines);
            self.lists.set(ListId::MinimapMarkers, markers);
            self.lists.set(ListId::MinimapPolygons, polygons);
        }
    }

    /// `id`'s rows stored (cleaned) and saved when they changed; the
    /// texture packs' go to their own list.
    pub fn set(&mut self, id: ListId, rows: Vec<Row>) {
        self.load();
        if id == ListId::Mods {
            self.edit_mods(&rows);
            return;
        }
        // The markers file's lists.
        if matches!(
            id,
            ListId::MinimapLines | ListId::MinimapMarkers | ListId::MinimapPolygons
        ) {
            self.edit_shapes(id, &rows);
            return;
        }
        if self.lists.set(id, rows) {
            self.revision = self.revision.wrapping_add(1);
            self.save();
        }
    }

    /// The lists read again from the files (the settings share's undo). A
    /// file that did not read before may read now. The texture packs' rows
    /// are in no list file: they come back from the pack list.
    pub fn reload(&mut self) {
        self.loaded = false;
        if self.store == Some(None) {
            self.store = None;
        }
        self.shapes = None;
        self.markers_unread = false;
        self.load();
        if self.mods.is_some() {
            self.sync_mods();
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// The stored lists' revision (read first): a reader of a list
    /// rebuilds what it derives only when this moved.
    pub fn revision(&mut self) -> u64 {
        self.load();
        self.revision
    }

    /// The texture packs kept in `dir` (a test's folder).
    #[cfg(test)]
    pub fn set_mods_dir(&mut self, dir: PathBuf) {
        self.mods = Some(Some(ModList::open(dir)));
        self.sync_mods();
    }

    /// The lists file at `path` (a test's).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_store(&mut self, path: PathBuf) {
        self.store = Some(Some(path));
        self.loaded = false;
    }

    /// The markers file at `path` (a test's).
    #[cfg(test)]
    pub fn set_markers_file(&mut self, path: PathBuf) {
        self.markers = Some(Some(path));
        self.shapes = None;
    }

    fn mods(&mut self) -> Option<&mut ModList> {
        self.mods
            .get_or_insert_with(|| {
                if cfg!(any(test, feature = "test-support")) {
                    None
                } else {
                    eden_base::profile::mods_dir().map(open_mods)
                }
            })
            .as_mut()
    }

    /// The pack list as `ListId::Mods`' rows: enabled, file, textures.
    fn sync_mods(&mut self) {
        let Some(list) = self.mods().map(|m| m.clone()) else {
            return;
        };
        let rows = list
            .entries()
            .iter()
            .enumerate()
            .map(|(at, e)| {
                let count = *self
                    .mod_counts
                    .entry(e.file.clone())
                    .or_insert_with(|| list.texture_count(at));
                vec![
                    if e.enabled { "1" } else { "0" }.to_owned(),
                    e.file.clone(),
                    count.map_or_else(|| "?".to_owned(), |n| n.to_string()),
                ]
            })
            .collect();
        self.lists.set(ListId::Mods, rows);
    }

    /// The editor's rows made the pack list's: a pack that was shown and is
    /// no longer listed is removed (its file too), the order followed, each
    /// tick taken. The packs past the list's last row stay as they are.
    /// The packs are read once, at the end.
    fn edit_mods(&mut self, rows: &[Row]) {
        let shown = self.get().get(ListId::Mods).to_vec();
        let Some(list) = self.mods() else {
            return;
        };
        let file = |r: &Row| r.get(1).cloned().unwrap_or_default();
        let wanted: Vec<String> = rows.iter().map(file).collect();
        let shown: Vec<String> = shown.iter().map(file).collect();
        let mut done = Vec::new();
        for at in (0..list.entries().len()).rev() {
            if list
                .entries()
                .get(at)
                .is_some_and(|e| shown.contains(&e.file) && !wanted.contains(&e.file))
            {
                done.push(list.remove(at));
            }
        }
        for (to, name) in wanted.iter().enumerate() {
            let from = list.entries().iter().position(|e| &e.file == name);
            if let Some(from) = from.filter(|&from| from != to) {
                done.push(list.move_entry(from, to));
            }
        }
        for row in rows {
            let on = row.first().is_some_and(|c| c == "1");
            let at = list.entries().iter().position(|e| e.file == file(row));
            if let Some(at) =
                at.filter(|&at| list.entries().get(at).is_some_and(|e| e.enabled != on))
            {
                done.push(list.set_enabled(at, on));
            }
        }
        list.apply_changes();
        let dir = list.dir().to_path_buf();
        self.mods_changed |= !done.is_empty();
        for e in done.into_iter().filter_map(Result::err) {
            eden_base::report(&format_args!("{}: {e}", dir.display()));
        }
        self.sync_mods();
    }

    /// The packs at `paths` installed at the top of the
    /// list, enabled (the first of `paths` topmost); the paths refused
    /// (reported).
    pub fn install_mods(&mut self, paths: &[PathBuf]) -> Refused {
        self.load();
        let Some(list) = self.mods() else {
            return Refused {
                paths: paths.to_vec(),
                list_held: false,
            };
        };
        let (added, refused) = install_packs(list, paths);
        // A replaced file is counted again.
        for name in &added {
            self.mod_counts.remove(name);
        }
        self.mods_changed |= !added.is_empty();
        self.sync_mods();
        refused
    }

    /// Whether the pack list changed since the last call (the UI's images
    /// are then read again).
    pub fn take_mods_changed(&mut self) -> bool {
        std::mem::take(&mut self.mods_changed)
    }
}

/// The shot page with a list editor at the top of its Options page.
pub const SHOT_PAGE: &str = "options_lists";
/// Shots only: the list the shot page shows, by its file key.
const SHOT_LIST_ENV: &str = "EDEN_UI_SHOT_LIST";

/// The list [`SHOT_PAGE`] shows: [`SHOT_LIST_ENV`]'s, else the Health
/// widget's thresholds (every cell kind but a drop list and a map).
pub fn shot_list() -> ListId {
    let wanted = std::env::var(SHOT_LIST_ENV).ok();
    ListId::ALL
        .into_iter()
        .find(|id| wanted.as_deref() == Some(id.spec().key))
        .unwrap_or(ListId::HealthThresholds)
}

/// The editor's map names: the exe's mission names by id.
pub fn context() -> ListContext {
    let missions = eden_base::game_tables::exe_tables().0;
    // Bound by the mission table's own row count.
    let count = u16::try_from(missions.len()).unwrap_or(u16::MAX);
    ListContext {
        map_names: (0..count)
            .map(|m| missions.name_id(m).map(StringKey::Id))
            .collect(),
    }
}

#[cfg(test)]
mod drop_tests {
    use std::path::PathBuf;

    use eden_client::mods::ModList;

    /// The one line the chat and every toast show,
    /// by file name. Fails if the refused test is dropped.
    #[test]
    fn a_drop_line_names_the_file_and_says_installed_or_not() {
        use eden_client::ui_strings::Language;
        let pack = PathBuf::from("C:/x/a.tpf");
        let other = PathBuf::from("C:/x/b.txt");
        let refused = super::Refused {
            paths: vec![other.clone()],
            list_held: false,
        };
        assert_eq!(
            super::drop_line(Language::ENGLISH, &pack, &refused),
            "Texture pack installed: a.tpf (enabled)"
        );
        assert_eq!(
            super::drop_line(Language::ENGLISH, &other, &refused),
            "Not a texture pack: b.txt"
        );
    }

    /// Dropped files go through one
    /// install: packs (by extension) copied in at the top, enabled, the first
    /// dropped topmost; anything else refused and the list untouched by it.
    /// Fails if a pack is installed at the bottom (no `move_entry`).
    #[test]
    fn dropped_packs_go_to_the_top_and_the_rest_is_refused() {
        let _turn = super::packs_turn();
        let root = std::env::temp_dir().join(format!("eden-pack-drops-{}", std::process::id()));
        let source = root.join("in");
        std::fs::create_dir_all(&source).expect("a temp dir");
        let file = |name: &str| {
            let path = source.join(name);
            std::fs::write(&path, b"not a real pack").expect("written");
            path
        };
        let paths: Vec<PathBuf> = vec![file("a.tpf"), file("notes.txt"), file("b.ZIP")];
        let mut list = ModList::open(root.join("mods"));
        let (added, refused) = super::install_packs(&mut list, &paths);
        let names: Vec<&str> = list.entries().iter().map(|e| e.file.as_str()).collect();
        assert_eq!(names, ["a.tpf", "b.ZIP"], "the first dropped on top");
        assert!(list.entries().iter().all(|e| e.enabled));
        assert_eq!(added.len(), 2);
        assert_eq!(refused.paths, [source.join("notes.txt")]);
        assert!(!refused.list_held);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// One user action reads the packs once: three files dropped on five
    /// packs, and the top pack moved to the bottom in one edit. A drop that
    /// fails, whole or in part, leaves the installed packs the list's.
    /// **Fails if** a change applies by itself, a caller applies per file or
    /// per row, or not after a drop of which only a part landed.
    #[test]
    fn an_action_on_the_packs_reads_them_once() {
        use super::ListsHost;
        use eden_client::{qol::lists::ListId, texmod_hook};
        let _turn = super::packs_turn();
        let root = std::env::temp_dir().join(format!("eden-pack-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mods = root.join("mods");
        std::fs::create_dir_all(&mods).expect("a temp dir");
        // Bare `.dds` packs: the name carries the hash of the one texture.
        let pack = |n: usize| format!("p_0x1111000{n}.dds");
        let mut text = String::new();
        for n in 1..=5 {
            std::fs::write(mods.join(pack(n)), b"x").expect("a pack");
            text.push('+');
            text.push_str(&pack(n));
            text.push('\n');
        }
        std::fs::write(mods.join("mods.txt"), text).expect("the list");
        let mut host = ListsHost::default();
        host.set_mods_dir(mods.clone());
        let applied = || -> Vec<String> {
            let packs = texmod_hook::hits();
            packs.into_iter().map(|(name, ..)| name).collect()
        };
        let listed = |host: &mut ListsHost| -> Vec<String> {
            let list = host.mods().expect("the list");
            list.entries().iter().map(|e| e.file.clone()).collect()
        };

        let dropped: Vec<PathBuf> = (6..=8).map(|n| root.join(pack(n))).collect();
        for path in &dropped {
            std::fs::write(path, b"x").expect("a pack");
        }
        let before = texmod_hook::generation();
        assert_eq!(host.install_mods(&dropped).paths, Vec::<PathBuf>::new());
        assert_eq!(texmod_hook::generation() - before, 1, "a drop of three");
        let order = [6, 7, 8, 1, 2, 3, 4, 5].map(pack);
        assert_eq!(listed(&mut host), order);
        assert_eq!(applied(), order);

        let mut rows = host.get().get(ListId::Mods).to_vec();
        rows.rotate_left(1);
        let before = texmod_hook::generation();
        host.edit_mods(&rows);
        assert_eq!(texmod_hook::generation() - before, 1, "the top one moved");
        let order = [7, 8, 1, 2, 3, 4, 5, 6].map(pack);
        assert_eq!(listed(&mut host), order);
        assert_eq!(applied(), order);

        // One file is gone, the other lands.
        let gone = root.join(pack(9));
        let half = [gone.clone(), dropped[0].clone()];
        assert_eq!(host.install_mods(&half).paths, std::slice::from_ref(&gone));
        let order = [6, 7, 8, 1, 2, 3, 4, 5].map(pack);
        assert_eq!(listed(&mut host), order);
        assert_eq!(applied(), order);

        // The list's own name taken by a folder: nothing lands, nothing is
        // read.
        let file = mods.join("mods.txt");
        std::fs::remove_file(&file).expect("the list");
        std::fs::create_dir_all(file.join("in the way")).expect("a folder");
        let before = texmod_hook::generation();
        assert_eq!(host.install_mods(&dropped).paths.len(), 3);
        assert_eq!(texmod_hook::generation(), before, "nothing changed");
        assert_eq!(listed(&mut host), order);
        assert_eq!(applied(), order);
        texmod_hook::install(Vec::new());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A pack whose file is gone or unreachable is refused with that reason,
    /// and the list stays as it was. **Fails if** it is called no texture
    /// pack.
    #[test]
    fn a_pack_that_cannot_be_reached_says_so() {
        use eden_client::ui_strings::Language;
        let root = std::env::temp_dir().join(format!("eden-pack-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let gone = root.join("no such folder").join("a.tpf");
        let mut list = ModList::open(root.join("mods"));
        let (added, refused) = super::install_packs(&mut list, std::slice::from_ref(&gone));
        assert!(added.is_empty() && list.entries().is_empty());
        assert_eq!(
            super::drop_line(Language::ENGLISH, &gone, &refused),
            "a.tpf not added: the file could not be copied"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Catches a pack refused because `mods.txt` does not read called "not a
    /// texture pack", and that reason given for a file that is none.
    ///
    /// It fails if `install_packs` does not say that the list is held, or
    /// `drop_line` does not ask.
    #[test]
    fn a_pack_the_unread_list_did_not_take_says_so() {
        use eden_client::ui_strings::Language;
        let root = std::env::temp_dir().join(format!("eden-pack-held-{}", std::process::id()));
        let mods = root.join("mods");
        std::fs::create_dir_all(&mods).expect("a temp dir");
        std::fs::write(mods.join("mods.txt"), b"\xff\xfe").expect("written");
        let paths = [root.join("a.tpf"), root.join("notes.txt")];
        for path in &paths {
            std::fs::write(path, b"x").expect("written");
        }
        let mut list = ModList::open(mods);
        let (added, refused) = super::install_packs(&mut list, &paths);
        assert_eq!(added, Vec::<String>::new());
        let line = |p| super::drop_line(Language::ENGLISH, p, &refused);
        assert_eq!(line(&paths[0]), "a.tpf not added: mods.txt cannot be read");
        assert_eq!(line(&paths[1]), "Not a texture pack: notes.txt");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod read_tests {
    use super::ListsHost;
    use eden_client::qol::lists::ListId;

    /// A lists file that is there but does not read (here not UTF-8) is not
    /// taken as empty and rewritten by the next edit: the user's other lists
    /// survive on disk. **Fails if** a failed read stands for an empty file.
    #[test]
    fn a_lists_file_that_does_not_read_is_not_rewritten() {
        let dir = std::env::temp_dir().join(format!("eden-lists-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder");
        let path = dir.join("eden-lists.txt");
        let bytes = b"[chat words]\nkept\xff\n".to_vec();
        std::fs::write(&path, &bytes).expect("an unreadable file");
        let mut host = ListsHost {
            store: Some(Some(path.clone())),
            ..ListsHost::default()
        };
        host.set(ListId::ChatWords, vec![vec!["edited".to_owned()]]);
        assert_eq!(std::fs::read(&path).expect("still there"), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same for the markers file: one that is there but does not parse
    /// is not rewritten by a marker edit. **Fails if** a failed read stands
    /// for an empty file.
    #[test]
    fn a_markers_file_that_does_not_read_is_not_rewritten() {
        let dir = std::env::temp_dir().join(format!("eden-markers-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp folder");
        let path = dir.join("Markers.json");
        let bytes = b"{\"markers\": [ cut short".to_vec();
        std::fs::write(&path, &bytes).expect("an unreadable file");
        let mut host = ListsHost {
            store: Some(None),
            markers: Some(Some(path.clone())),
            ..ListsHost::default()
        };
        host.set(ListId::MinimapMarkers, vec![vec!["edited".to_owned()]]);
        assert_eq!(std::fs::read(&path).expect("still there"), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
