//! GWToolbox's Playbooks (`eden_client::qol::playbook`) in the world: the
//! Current Playbook widget and the Playbooks window.
//!
//! The library is the playbook folder's files (GWToolbox's, unchanged):
//! `playbook` in the profile. It is read when
//! first needed and again after each save or delete here (GWToolbox's
//! `Library()` after its `save_count` moved); a file changed outside is seen
//! after the next change here.
//!
//! Inputs: the map, its instance type, the party's players, the character's
//! primary profession and skill bar, its position.
//!
//! Eden-original glue; the rules are the module's.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, mpsc};

use eden_client::eden_text::EdenText;
use eden_client::maps::overlay::OverlayPrim;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::playbook::editor::{Edit, Editor};
use eden_client::qol::playbook::map_view::MapGeometry;
use eden_client::qol::playbook::{self, Entry, Here};
use eden_client::ui_strings::{StringKey, StringService};
use eden_pathing::milepath::service::MapId;
use eden_ui::game::pickers::{PickItem, ProfessionPicker, SkillPicker};
use eden_ui::game::playbook_editor::canvas::MapData;
use eden_ui::game::playbook_editor::{EditorEvent, EditorState, PlaybookEditor};
use eden_ui::game::playbook_widget::{PlaybookAction, PlaybookView, PlaybookWidget};
use eden_ui::game::playbooks_window::{PlaybookRow, PlaybooksAction, PlaybooksWindow};
use eden_ui::game::widgets::map_picker::MapCatalog;
use eden_ui::game::{FrameId, Notify, Tree};

use super::WorldUi;

mod playable;

/// The Playbooks' state between frames.
#[derive(Debug, Default)]
pub(crate) struct PlaybookHost {
    /// The library; `None` until read (again).
    library: Option<Vec<Entry>>,
    widget: Option<PlaybookWidget>,
    window: Option<PlaybooksWindow>,
    /// The instruction picked with `<` / `>`: its file and card.
    selected: Option<(String, usize)>,
    /// The presses since the last frame.
    widget_presses: Vec<PlaybookAction>,
    window_presses: Vec<PlaybooksAction>,
    /// This frame's drawings (`eden_client::qol::playbook::drawings`).
    drawings: Vec<OverlayPrim>,
    /// The shot page is up: the frame leaves it be.
    shot: bool,
    /// The pickers' shot page.
    pickers: Option<(
        eden_ui::game::pickers::ProfessionPicker,
        eden_ui::game::pickers::SkillPicker,
    )>,
    /// The open editors (`PlaybookWindow`'s `editors`).
    editors: Vec<OpenEditor>,
    /// The editors' presses since the last frame: the editor's window, the event.
    editor_presses: Vec<(FrameId, EditorEvent)>,
    /// The picker an editor's trigger button opened.
    editor_picker: Option<EditorPicker>,
    /// The pref `HdUi` its skill picker's icons follow.
    hd_ui: bool,
    /// The skills its skill picker offers.
    playable: playable::PlayableSkills,
    /// The editors' maps' trapezoids, by map id (`PlaybookMap::Get`).
    maps: BTreeMap<u32, MapLoad>,
    /// A test's playbook folder, in place of the profile's.
    #[cfg(any(test, feature = "test-support"))]
    test_folder: Option<PathBuf>,
}

/// A map's trapezoids for the editors' map: read on a thread, or read
/// (empty when the map has no pathing file or it will not read).
#[derive(Debug)]
enum MapLoad {
    Loading(mpsc::Receiver<MapGeometry>),
    Ready(Arc<MapGeometry>),
}

/// GWToolbox's map → explorable map file table
/// (`PathfindingWindow::GetMapFileId`): the maps with pathing data.
fn path_files() -> &'static BTreeMap<MapId, u32> {
    static FILES: OnceLock<BTreeMap<MapId, u32>> = OnceLock::new();
    FILES.get_or_init(eden_pathing::milepath::service::default_map_files)
}

/// The editor's map list: only maps with pathing data (`MapPickerOptions`'
/// filter `GetMapFileId(map, Explorable) != 0`).
fn pathing_catalog() -> MapCatalog {
    static CATALOG: OnceLock<MapCatalog> = OnceLock::new();
    Arc::clone(CATALOG.get_or_init(|| {
        let files = path_files();
        eden_base::game_tables::map_catalog()
            .iter()
            .filter(|r| files.contains_key(&MapId(r.id)))
            .copied()
            .collect()
    }))
}

/// Map `map_id`'s trapezoids (`PlaybookMap::BuildGeometry`): its pathing
/// file out of the archive (Eden's container first, the game's archive
/// behind it); empty when it has none or it will not read.
fn read_geometry(map_id: u32) -> MapGeometry {
    let Some(&file) = path_files().get(&MapId(map_id)) else {
        return MapGeometry::default();
    };
    let dat = eden_base::profile::game_dat();
    let loader = match eden_client::map_content::geometry::MapLoader::open_container_then_legacy(
        None,
        dat.as_deref(),
    ) {
        Ok(l) => l,
        Err(error) => {
            tracing::warn!(%error, "playbook map: no archive");
            return MapGeometry::default();
        }
    };
    MapGeometry::load(loader.asset_source().as_ref(), file).unwrap_or_else(|why| {
        tracing::warn!(map_id, file, why, "playbook map: no trapezoids");
        MapGeometry::default()
    })
}

impl MapLoad {
    /// Reading starts on its own thread.
    fn start(map_id: u32) -> Self {
        let (send, done) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("playbook-map".to_owned())
            .spawn(move || {
                // The editor may be gone: nothing to tell.
                let _ = send.send(read_geometry(map_id));
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "playbook map: the reader would not start");
            return Self::Ready(Arc::default());
        }
        Self::Loading(done)
    }
}

/// Map `map_id`'s trapezoids as the editor's map takes them; the read
/// starts at the first ask.
fn map_data(maps: &mut BTreeMap<u32, MapLoad>, map_id: u32) -> MapData {
    {
        let load = maps.entry(map_id).or_insert_with(|| MapLoad::start(map_id));
        if let MapLoad::Loading(done) = load {
            match done.try_recv() {
                Ok(g) => *load = MapLoad::Ready(Arc::new(g)),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => *load = MapLoad::Ready(Arc::default()),
            }
        }
        match load {
            MapLoad::Loading(_) => MapData::Loading,
            MapLoad::Ready(g) => MapData::Ready(Arc::clone(g)),
        }
    }
}

/// The caption's name (`Editor::Draw`'s `shown_title`): the title once
/// read and not empty, else the file's name.
fn shown_title(e: &Editor) -> String {
    if e.loaded && !e.playbook.title.is_empty() {
        e.playbook.title.clone()
    } else {
        e.file_name.clone()
    }
}

/// One open editor: its state and window.
#[derive(Debug)]
struct OpenEditor {
    state: Editor,
    window: PlaybookEditor,
    /// The last save failed.
    save_failed: bool,
}

/// Which skill list a skill picker edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickFor {
    Include,
    Exclude,
}

/// A picker open for an editor (its window's id).
#[derive(Debug)]
enum EditorPicker {
    Professions(FrameId, ProfessionPicker),
    Skills(FrameId, PickFor, SkillPicker),
}

impl EditorPicker {
    /// The editor's window it picks for.
    const fn editor(&self) -> FrameId {
        match self {
            Self::Professions(w, _) | Self::Skills(w, ..) => *w,
        }
    }

    /// Removes it.
    fn close(self, tree: &mut Tree) {
        match self {
            Self::Professions(_, p) => p.close(tree),
            Self::Skills(_, _, p) => p.close(tree),
        }
    }

    /// Closed since the last call.
    fn take_closed(&self, tree: &mut Tree) -> bool {
        match self {
            Self::Professions(_, p) => p.take_closed(tree),
            Self::Skills(_, _, p) => p.take_closed(tree),
        }
    }
}

impl PlaybookHost {
    /// The folder: [`playbook::FOLDER`] in the profile.
    #[cfg_attr(
        not(test),
        allow(clippy::unused_self, reason = "a test's host has its own folder")
    )]
    fn folder(&self) -> Option<PathBuf> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(folder) = &self.test_folder {
            return Some(folder.clone());
        }
        eden_base::profile::data_file(playbook::FOLDER)
    }

    /// The world goes and its editors with it: each unsaved playbook is
    /// written, the edits not yet applied too, a refused title under a free
    /// name. (A shot page's editor is no playbook of the player's.)
    fn save_editors(&mut self) {
        if self.shot || self.editors.is_empty() {
            return;
        }
        let Some(folder) = self.folder() else {
            return;
        };
        for (window, event) in std::mem::take(&mut self.editor_presses) {
            if let EditorEvent::Edit(edit) = event
                && let Some(e) = self.editors.iter_mut().find(|e| e.window.window == window)
            {
                let _ = e.state.apply(edit);
            }
        }
        for e in &mut self.editors {
            // Read again for each: the one before may have taken a title.
            let library = read_library(Some(&folder));
            if !e.state.commit_leaving(&folder, &library) {
                let error = e.state.error.as_deref().unwrap_or_default();
                tracing::warn!("playbook {}: {error}", e.state.file_name);
            }
        }
        self.library = None;
    }

    /// A press on the editor's picker: its picks become the editor's edit.
    fn picker_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some(p) = self.editor_picker.as_ref() else {
            return false;
        };
        let (editor, edit) = match p {
            EditorPicker::Professions(w, p) => {
                (*w, p.on_notify(tree, notify).map(Edit::Professions))
            }
            EditorPicker::Skills(w, kind, p) => (
                *w,
                p.on_notify(tree, notify).map(|v| match kind {
                    PickFor::Include => Edit::Include(v),
                    PickFor::Exclude => Edit::Exclude(v),
                }),
            ),
        };
        let Some(edit) = edit else {
            return false;
        };
        self.editor_presses.push((editor, EditorEvent::Edit(edit)));
        true
    }
}

impl OpenEditor {
    /// `state`'s window, failed when its file did not load.
    fn open(tree: &mut Tree, state: Editor) -> Self {
        let mut window =
            PlaybookEditor::open(tree, pathing_catalog(), &state.playbook, state.selected);
        if !state.loaded {
            window.fail(tree);
        }
        Self {
            state,
            window,
            save_failed: false,
        }
    }

    /// Applies `edit` and redraws what it changed.
    fn apply(&mut self, tree: &mut Tree, edit: Edit) {
        let picks = matches!(
            edit,
            Edit::Professions(_) | Edit::Include(_) | Edit::Exclude(_)
        );
        // `AddEntry` scrolls to the new entry and focuses its name;
        // a click on the map scrolls to the entry.
        let reveal = match edit {
            Edit::AddEntry(_) | Edit::AddCard(_) => Some(true),
            Edit::Open(_) => Some(false),
            _ => None,
        };
        if self.state.apply(edit) {
            self.window
                .rebuild(tree, &self.state.playbook, self.state.selected);
        } else {
            self.window
                .sync_map(tree, &self.state.playbook, self.state.selected);
        }
        if let (Some(focus), Some(i)) = (reveal, self.state.selected) {
            self.window.reveal(tree, i, focus);
        }
        if picks {
            self.window.set_picks(tree, &self.state.playbook);
        }
    }
}

/// Removes editor `e` and the picker open for it.
fn close_editor(e: OpenEditor, picker: &mut Option<EditorPicker>, tree: &mut Tree) {
    if let Some(p) = picker.take_if(|p| p.editor() == e.window.window) {
        p.close(tree);
    }
    e.window.close(tree);
}

/// The editors closed this frame: each saves first, and a failed save keeps
/// it open. Whether one saved.
fn close_editors(
    editors: &mut Vec<OpenEditor>,
    picker: &mut Option<EditorPicker>,
    tree: &mut Tree,
    (folder, library): (&PathBuf, &[Entry]),
) -> bool {
    let mut saved = false;
    let mut closing = Vec::new();
    for (i, e) in editors.iter_mut().enumerate() {
        if e.window.take_closed(tree) {
            let ok = e.state.commit(folder, library);
            saved |= ok;
            e.save_failed = !ok;
            if ok {
                closing.push(i);
            }
        }
    }
    for i in closing.into_iter().rev() {
        close_editor(editors.remove(i), picker, tree);
    }
    saved
}

/// The editor's picker each frame: closed, or its grid kept to its search
/// and filters.
/// Each editor's map: its map's trapezoids, and what its mouse asked (into
/// `presses`); no editor, no maps kept.
fn feed_editor_maps(
    editors: &mut [OpenEditor],
    maps: &mut BTreeMap<u32, MapLoad>,
    presses: &mut Vec<(FrameId, EditorEvent)>,
    tree: &mut Tree,
) {
    for e in editors.iter_mut() {
        let data = map_data(maps, e.state.playbook.map_id);
        e.window.set_map_data(tree, data);
        let id = e.window.window;
        let events = e.window.take_map_events(tree);
        presses.extend(events.into_iter().map(|ev| (id, ev)));
    }
    if editors.is_empty() {
        maps.clear();
    }
}

fn picker_frame(picker: &mut Option<EditorPicker>, tree: &mut Tree) {
    if picker.as_ref().is_some_and(|p| p.take_closed(tree))
        && let Some(p) = picker.take()
    {
        p.close(tree);
    }
    if let Some(EditorPicker::Skills(_, _, p)) = picker.as_ref() {
        p.sync(tree);
    }
}

/// The library read from `folder`; the files that do not load reported.
fn read_library(folder: Option<&PathBuf>) -> Vec<Entry> {
    let Some(folder) = folder else {
        return Vec::new();
    };
    let (entries, refused) = playbook::library(folder);
    for (file, e) in refused {
        tracing::warn!("playbook {file}: {e:?}");
    }
    entries
}

/// The window's rows: each playbook, its green cells and whether it runs.
fn rows(library: &[Entry], here: &Here<'_>) -> Vec<PlaybookRow> {
    library
        .iter()
        .map(|e| {
            let p = &e.playbook;
            let name = if p.title.is_empty() {
                e.file_name
                    .strip_suffix(".json")
                    .unwrap_or(&e.file_name)
                    .to_owned()
            } else {
                p.title.clone()
            };
            PlaybookRow {
                file: e.file_name.clone(),
                enabled: p.enabled,
                name,
                map: eden_client::qol::string_decoder::map_name_id(
                    eden_maps::maps_hud::map_tables(),
                    p.map_id,
                )
                .map(StringKey::Id),
                map_id: p.map_id,
                team: [p.min_team, p.max_team],
                professions: p
                    .professions
                    .iter()
                    .filter_map(|&x| u8::try_from(x).ok())
                    .collect(),
                skills: u32::try_from(p.include_skills.len()).unwrap_or(u32::MAX),
                entries: u32::try_from(p.cards.len()).unwrap_or(u32::MAX),
                matches: playbook::matches(p, here),
                running: playbook::applies(p, here),
            }
        })
        .collect()
}

impl WorldUi {
    /// This world goes (Character Select, Log Out, a reroll, a disconnect,
    /// the exit): what its open editors hold unsaved is saved, as closing
    /// each window would, and a running restore is finished.
    pub fn leaving(&mut self, tree: &mut Tree) {
        self.playbook.save_editors();
        self.hero_editor_close(tree);
        self.notepad_leave(tree);
        self.backup_leave(tree);
    }

    /// A test's editor on a new playbook titled `title`, its folder `folder`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn edit_test_playbook(&mut self, tree: &mut Tree, folder: PathBuf, title: &str) {
        let editor = OpenEditor::open(tree, Editor::new_for(SHOT_MAPS[0], &[], |_| false));
        // Typed since the last frame.
        let typed = EditorEvent::Edit(Edit::Title(title.to_owned()));
        self.playbook
            .editor_presses
            .push((editor.window.window, typed));
        self.playbook.editors.push(editor);
        self.playbook.test_folder = Some(folder);
    }

    /// An editor's skill picker asked for, its names in: the next frame opens
    /// it.
    #[cfg(test)]
    pub(super) fn pick_test_skills(&mut self, tree: &mut Tree, folder: PathBuf) {
        self.edit_test_playbook(tree, folder, "Bridge");
        let host = &mut self.playbook;
        for e in &host.editors {
            host.editor_presses
                .push((e.window.window, EditorEvent::PickInclude));
        }
        self.playbook_names_frame(&mut StringService::unavailable());
    }

    /// A press on the widget or the window; `true` when taken.
    pub(super) fn playbook_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let host = &mut self.playbook;
        if host.picker_notify(tree, notify) {
            return true;
        }
        for e in &mut host.editors {
            if let Some(ev) = e.window.on_notify(tree, notify) {
                host.editor_presses.push((e.window.window, ev));
                return true;
            }
        }
        if let Some(a) = host.widget.as_ref().and_then(|w| w.on_notify(notify)) {
            host.widget_presses.push(a);
            return true;
        }
        let Some(w) = host.window.as_mut().filter(|w| w.owns(notify)) else {
            return false;
        };
        // Delete's first press is taken too.
        if let Some(a) = w.on_notify(tree, notify) {
            host.window_presses.push(a);
        }
        true
    }

    /// Each frame: the presses answered, the widget and the window open (by
    /// their switches) or closed and shown.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass: presses, rules, widget, window"
    )]
    pub(super) fn playbook_frame(&mut self, tree: &mut Tree) {
        if self.playbook.shot {
            return;
        }
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let widget_on = on(EdenPref::PlaybookWidget);
        let window_on = on(EdenPref::PlaybooksWindow);
        let show_empty = on(EdenPref::PlaybookShowEmpty);
        let show_distance = on(EdenPref::PlaybookShowDistance);
        let show_button = on(EdenPref::PlaybookShowButton);
        let text_px = prefs.get(PrefId::Eden(EdenPref::PlaybookTextSize));
        let colour =
            eden_client::qol::colour::rgba(prefs.get(PrefId::Eden(EdenPref::PlaybookTextColour)));
        let drawing = [
            EdenPref::PlaybookDrawMinimap,
            EdenPref::PlaybookDrawMissionMap,
            EdenPref::PlaybookDrawWorldMap,
            EdenPref::PlaybookDrawWorld,
        ]
        .into_iter()
        .any(on);
        if !widget_on && !window_on && !drawing && self.playbook.editors.is_empty() {
            self.playbook_close(tree);
            return;
        }
        let map_id = self.alcohol.mission().unwrap_or(0);
        let explorable = self.name_context.map.unwrap_or(super::VIEWER_MAP)
            == eden_client::agent_text::filter::MissionMap::Explorable;
        let me = self.own_hud_agent();
        let primary = me
            .and_then(|a| self.party_host.professions_of(a))
            .map_or(0, |(p, _)| u32::from(p));
        let skills = self
            .party_host
            .controlled()
            .map_or_default(|m| self.skill_host.bar_skill_ids(m));
        let players = u32::try_from(self.party_host.client_party_players()).unwrap_or(u32::MAX);
        let position = self.targeting.own_origin().map(|(p, _)| p);
        let folder = self.playbook.folder();
        let host = &mut self.playbook;
        let mut open_window = false;
        let mut changed = false;
        let library = host
            .library
            .get_or_insert_with(|| read_library(folder.as_ref()));
        let mut opens = Vec::new();
        for a in std::mem::take(&mut host.window_presses) {
            match a {
                // `PlaybookWindow::Open`, `OpenNew` (a map is needed).
                PlaybooksAction::Edit(file) => opens.push(Some(file)),
                PlaybooksAction::New if map_id == 0 => {
                    tracing::warn!("Playbook create: a new playbook needs a map");
                }
                PlaybooksAction::New => opens.push(None),
                // `OnFileDeleted`: its editors close unsaved.
                PlaybooksAction::Delete(file) => {
                    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut host.editors)
                        .into_iter()
                        .partition(|e| !e.state.is_new && e.state.file_name == file);
                    host.editors = kept;
                    for e in gone {
                        close_editor(e, &mut host.editor_picker, tree);
                    }
                    changed |= answer_window(
                        library,
                        folder.as_ref(),
                        map_id,
                        PlaybooksAction::Delete(file),
                    );
                }
                a => changed |= answer_window(library, folder.as_ref(), map_id, a),
            }
        }
        if changed {
            *library = read_library(folder.as_ref());
        }
        let here = Here {
            map_id,
            explorable,
            players,
            primary,
            skills: &skills,
        };
        let applicable = playbook::applicable(library, &here);
        let valid = position.map_or_else(Vec::new, |p| playbook::in_range(&applicable, p));
        // The drawings for the maps and the ground (`ApplicablePlaybooks`: a
        // controlled character).
        host.drawings = if drawing && me.is_some() {
            playbook::drawings(&applicable)
        } else {
            Vec::new()
        };
        for a in std::mem::take(&mut host.widget_presses) {
            let selected = host.selected.as_ref().map(|(f, i)| (f.as_str(), *i));
            match a {
                PlaybookAction::Previous | PlaybookAction::Next => {
                    host.selected = playbook::cycle(&valid, selected, a == PlaybookAction::Next)
                        .map(|(f, i)| (f.to_owned(), i));
                }
                PlaybookAction::Open => open_window = true,
            }
        }
        // `PlaybookWidget::Draw`: a controlled character, then a playbook
        // that applies (or "Show widget even if no playbook is enabled").
        let widget_shown = widget_on && me.is_some() && (!applicable.is_empty() || show_empty);
        let view = widget_shown.then(|| {
            let selected = host.selected.as_ref().map(|(f, i)| (f.as_str(), *i));
            let active = valid.get(playbook::selected_position(&valid, selected));
            let card = active.and_then(|v| {
                library
                    .iter()
                    .find(|e| e.file_name == v.file_name)
                    .and_then(|e| e.playbook.cards.get(v.index))
            });
            let message = if applicable.is_empty() {
                Some(EdenText::PlaybookNone)
            } else if card.is_none() {
                Some(EdenText::PlaybookNoEntry)
            } else {
                None
            };
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "`%.0f` of a distance in a circle"
            )]
            let distance = active
                .filter(|_| show_distance)
                .map(|v| v.square_distance.sqrt().round() as u32);
            PlaybookView {
                title: card.map(|c| c.name.clone()),
                lines: card.map_or_default(|c| c.lines.clone()),
                distance: distance.filter(|_| card.is_some()),
                message,
                cycle: valid.len() > 1,
                button: show_button,
                text_px,
                colour,
            }
        });
        let window_rows = rows(library, &here);
        match (view, host.widget.as_mut()) {
            (Some(v), Some(w)) => w.update(tree, &v),
            (Some(v), None) => host.widget = Some(PlaybookWidget::open(tree, &v)),
            (None, _) => {
                if let Some(w) = host.widget.take() {
                    w.close(tree);
                }
            }
        }
        if open_window && !window_on {
            self.options
                .set_pref(PrefId::Eden(EdenPref::PlaybooksWindow), 1);
        }
        let host = &mut self.playbook;
        if window_on || open_window {
            let w = host
                .window
                .get_or_insert_with(|| PlaybooksWindow::open(tree));
            w.set_rows(tree, window_rows);
            // Delete's confirm answered OK: done on the next frame.
            if let Some(a) = w.take_confirmed(tree) {
                host.window_presses.push(a);
            }
            if w.take_closed(tree) {
                if let Some(w) = host.window.take() {
                    w.close(tree);
                }
                self.options
                    .set_pref(PrefId::Eden(EdenPref::PlaybooksWindow), 0);
            }
        } else if let Some(w) = host.window.take() {
            w.close(tree);
        }
        self.picker_icons(tree);
        self.playbook_editors(tree, opens, (map_id, position), folder.as_ref());
    }

    /// An open skill picker's icons again when the pref `HdUi` changed.
    fn picker_icons(&mut self, tree: &mut Tree) {
        let hd_ui = self.options.prefs().flag(eden_client::options::flag::HD_UI);
        if std::mem::replace(&mut self.playbook.hd_ui, hd_ui) != hd_ui
            && let Some(EditorPicker::Skills(_, _, p)) = &self.playbook.editor_picker
        {
            let data = self.skill_host.data();
            p.set_icons(tree, |id| {
                data.as_ref()?
                    .icon_file_id(eden_client::skill::SkillId(id), hd_ui, false)
            });
        }
    }

    /// The editors each frame (`PlaybookWindow::Draw`): the ones asked for
    /// opened, their presses answered, the pickers kept, and a closed one
    /// saved first (it stays open when the save fails).
    fn playbook_editors(
        &mut self,
        tree: &mut Tree,
        opens: Vec<Option<String>>,
        (map_id, position): (u32, Option<[f32; 2]>),
        folder: Option<&PathBuf>,
    ) {
        let Some(folder) = folder else {
            return;
        };
        let wants_skills = self
            .playbook
            .editor_presses
            .iter()
            .any(|(_, e)| matches!(e, EditorEvent::PickInclude | EditorEvent::PickExclude));
        let items = wants_skills.then(|| self.playable_items()).flatten();
        let host = &mut self.playbook;
        let library: &[Entry] = host.library.as_deref().unwrap_or_default();
        let exists = |f: &str| folder.join(f).exists();
        for file in opens {
            let state = match file {
                // An open file's editor is not opened twice (GWToolbox focuses it).
                Some(f) if host.editors.iter().any(|e| e.state.file_name == f) => continue,
                Some(f) => Editor::open(folder, &f),
                None => Editor::new_for(map_id, library, exists),
            };
            host.editors.push(OpenEditor::open(tree, state));
        }
        feed_editor_maps(
            &mut host.editors,
            &mut host.maps,
            &mut host.editor_presses,
            tree,
        );
        let mut saved = false;
        for (window, event) in std::mem::take(&mut host.editor_presses) {
            let Some(e) = host.editors.iter_mut().find(|e| e.window.window == window) else {
                continue;
            };
            let edit = match event {
                EditorEvent::Edit(edit) => Some(edit),
                EditorEvent::AddEntry => Some(Edit::AddEntry(position.unwrap_or_default())),
                EditorEvent::Save => {
                    e.save_failed = !e.state.commit(folder, library);
                    saved |= !e.save_failed;
                    None
                }
                EditorEvent::Reset => {
                    e.state.reset(folder, library, exists);
                    e.window.refill(tree, &e.state.playbook, e.state.selected);
                    None
                }
                EditorEvent::PickProfessions => {
                    if let Some(p) = host.editor_picker.take() {
                        p.close(tree);
                    }
                    let picker = ProfessionPicker::open(tree, &e.state.playbook.professions);
                    host.editor_picker = Some(EditorPicker::Professions(window, picker));
                    None
                }
                EditorEvent::PickInclude | EditorEvent::PickExclude => {
                    // The names are on their way: opened when they are in.
                    let Some(items) = items.clone() else {
                        host.editor_presses.push((window, event));
                        continue;
                    };
                    if let Some(p) = host.editor_picker.take() {
                        p.close(tree);
                    }
                    let (kind, chosen) = if event == EditorEvent::PickInclude {
                        (PickFor::Include, &e.state.playbook.include_skills)
                    } else {
                        (PickFor::Exclude, &e.state.playbook.exclude_skills)
                    };
                    let picker = SkillPicker::open(tree, items, chosen);
                    picker.sync(tree);
                    host.editor_picker = Some(EditorPicker::Skills(window, kind, picker));
                    None
                }
                EditorEvent::Consumed => None,
            };
            if let Some(edit) = edit {
                e.apply(tree, edit);
            }
        }
        picker_frame(&mut host.editor_picker, tree);
        saved |= close_editors(
            &mut host.editors,
            &mut host.editor_picker,
            tree,
            (folder, library),
        );
        for e in &mut host.editors {
            let problem = e.state.problem(library, exists);
            e.window.show(
                tree,
                &EditorState {
                    dirty: e.state.dirty,
                    problem,
                    save_failed: e.save_failed,
                    shown_title: shown_title(&e.state),
                },
            );
        }
        if saved {
            host.library = None;
        }
    }

    /// Each frame with the string service: while an editor is open, the
    /// names its skill picker needs.
    pub(super) fn playbook_names_frame(&mut self, service: &mut StringService) {
        if !self.playbook.editors.is_empty() {
            let host = &mut self.skill_host;
            self.playbook.playable.feed(service, || host.data());
        }
    }

    /// The skills an editor's picker offers (`PlayableSkills`); `None` while
    /// their names are on their way.
    fn playable_items(&mut self) -> Option<Vec<PickItem>> {
        self.playbook.playable.ids()?;
        let mut items = self.skill_items();
        let playable = self.playbook.playable.ids()?;
        items.retain(|i| playable.contains(&i.id));
        Some(items)
    }

    /// Every player skill (`SkillPlayability`'s `IsPlayerSkill`), before the
    /// name pass ([`Self::playable_items`]).
    fn skill_items(&mut self) -> Vec<PickItem> {
        use eden_client::qol::skill_picker::is_player_skill;
        use eden_client::skill::{SkillFlags, SkillId};
        use eden_ui::game::pickers::PickIcon;
        let hd_ui = self.options.prefs().flag(eden_client::options::flag::HD_UI);
        self.skill_host.data().map_or_default(|data| {
            (1..u32::try_from(data.len()).unwrap_or(0))
                .filter_map(|i| {
                    let r = data.get(SkillId(i)).filter(|r| is_player_skill(r))?;
                    Some(PickItem {
                        id: i,
                        icon: PickIcon::Skill {
                            file: data.icon_file_id(SkillId(i), hd_ui, false),
                            elite: r.flags.has(SkillFlags::ELITE),
                        },
                        name: Some(StringKey::Id(r.name_id)),
                        profession: r.profession,
                        campaign: r.campaign,
                        attribute: r.attribute,
                        title: r.title,
                    })
                })
                .collect()
        })
    }

    /// Each frame with the resources: the Playbooks window's columns.
    pub(super) fn playbook_measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.playbook.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// Both closed; the library read again when next needed.
    fn playbook_close(&mut self, tree: &mut Tree) {
        let host = &mut self.playbook;
        if let Some(w) = host.widget.take() {
            w.close(tree);
        }
        if let Some(w) = host.window.take() {
            w.close(tree);
        }
        host.library = None;
        host.drawings.clear();
        host.widget_presses.clear();
        host.window_presses.clear();
    }

    /// This frame's playbook drawings, for the maps and the ground
    /// (`eden_maps::maps_hud::MapsHud::playbook`).
    pub fn playbook_drawings(&self) -> Vec<OverlayPrim> {
        self.playbook.drawings.clone()
    }
}

/// One window press against the files; `true` when a file changed.
fn answer_window(
    library: &[Entry],
    folder: Option<&PathBuf>,
    map_id: u32,
    a: PlaybooksAction,
) -> bool {
    let Some(folder) = folder else {
        return false;
    };
    let save = |file: &str, p: &playbook::Playbook| {
        if let Err(e) = playbook::save(folder, file, p) {
            tracing::warn!("playbook {file}: {e:?}");
        }
    };
    match a {
        PlaybooksAction::Enable(file, on) => {
            if let Some(e) = library.iter().find(|e| e.file_name == file) {
                let mut p = e.playbook.clone();
                p.enabled = on;
                save(&file, &p);
            }
        }
        // `ReorderButtons`, then each moved file's `order` its position.
        PlaybooksAction::Up(i) | PlaybooksAction::Down(i) => {
            let j = if matches!(a, PlaybooksAction::Up(_)) {
                i.checked_sub(1)
            } else {
                i.checked_add(1).filter(|&j| j < library.len())
            };
            let Some(j) = j else {
                return false;
            };
            let mut order: Vec<&Entry> = library.iter().collect();
            order.swap(i, j);
            for (position, e) in order.into_iter().enumerate() {
                let position = u32::try_from(position).unwrap_or(u32::MAX);
                if e.playbook.order != position {
                    let mut p = e.playbook.clone();
                    p.order = position;
                    save(&e.file_name, &p);
                }
            }
        }
        PlaybooksAction::Delete(file) => {
            if let Err(e) = playbook::delete(folder, &file) {
                tracing::warn!("playbook delete: {e:?}");
            }
        }
        // `CreatePlaybookForMap`: a map is needed; saved under its title's
        // stem (GWToolbox opens it in the editor unsaved).
        PlaybooksAction::New => {
            if map_id == 0 {
                tracing::warn!("Playbook create: a new playbook needs a map");
                return false;
            }
            let p = playbook::new_playbook(map_id, library, |f| folder.join(f).exists());
            save(&format!("{}.json", playbook::file_stem_for(&p.title)), &p);
        }
        // The editor's (`playbook_editors`).
        PlaybooksAction::Edit(_) => return false,
        PlaybooksAction::OpenFolder => {
            let _ = std::fs::create_dir_all(folder);
            if let Err(e) = std::process::Command::new(eden_base::profile::FILE_MANAGER)
                .arg(folder)
                .spawn()
            {
                tracing::warn!("playbook folder: {e}");
            }
            return false;
        }
    }
    true
}

impl WorldUi {
    /// The shot page: the widget with an instruction, `<` `>` and the
    /// Playbooks button, and the window with three playbooks (one running);
    /// `confirm`: the second row's Delete pressed (its confirm open).
    pub(super) fn playbook_shot(&mut self, tree: &mut Tree, confirm: bool) {
        let view = PlaybookView {
            title: Some("Bridge pull".to_owned()),
            lines: vec![
                "Wait for the patrol to pass the bridge, then pull the first group back to the gate."
                    .to_owned(),
                "Keep the healers behind the wall.".to_owned(),
            ],
            distance: Some(412),
            message: None,
            cycle: true,
            button: true,
            text_px: eden_client::options::BOUNTY_TEXT_PX[0],
            colour: [0xff; 4],
        };
        let widget = PlaybookWidget::open(tree, &view);
        if let Some(f) =
            tree.find_child_by_name(tree.root(), eden_ui::game::playbook_widget::FRAME_NAME)
        {
            eden_ui::game::widget_place::place_default(tree, f);
        }
        let mut window = PlaybooksWindow::open(tree);
        let map = |m: u32| {
            eden_client::qol::string_decoder::map_name_id(eden_maps::maps_hud::map_tables(), m)
                .map(StringKey::Id)
        };
        let row = |name: &str, map_id: u32, professions: Vec<u8>, skills: u32, running: bool| {
            PlaybookRow {
                file: format!("{name}.json"),
                enabled: running,
                name: name.to_owned(),
                map: map(map_id),
                map_id,
                team: [1, 12],
                professions,
                skills,
                entries: 14,
                matches: [running, true, running, !running],
                running,
            }
        };
        window.set_rows(
            tree,
            vec![
                row(
                    "Full clear, all groups and patrols",
                    SHOT_MAPS[0],
                    vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
                    3,
                    true,
                ),
                row("Speed run", SHOT_MAPS[1], Vec::new(), 0, false),
                row("Hard mode", SHOT_MAPS[2], vec![6], 12, false),
            ],
        );
        if confirm && let Some(del) = window.delete_button(1) {
            let _ = window.on_notify(tree, Notify::Activated(del));
        }
        self.playbook.widget = Some(widget);
        self.playbook.window = Some(window);
        self.playbook.shot = true;
    }

    /// Closes the shot pages' widget, window, pickers and editor.
    pub(super) fn playbook_close_shot(&mut self, tree: &mut Tree) {
        self.playbook.shot = false;
        self.playbook_close(tree);
        if let Some((p, s)) = self.playbook.pickers.take() {
            p.close(tree);
            s.close(tree);
        }
        for e in std::mem::take(&mut self.playbook.editors) {
            close_editor(e, &mut self.playbook.editor_picker, tree);
        }
    }

    /// The editor's shot page: a playbook with an instruction, a circle, a
    /// filled polygon, a directional line and a directional open path, two
    /// professions, unsaved, its title taken; entry `open` open (the path:
    /// its arrow rows and corner handles).
    pub(super) fn playbook_editor_shot(&mut self, tree: &mut Tree, open: usize) {
        use eden_client::qol::playbook::{Card, EntryKind, Playbook};
        // The map's trapezoids, read here; the entries around its middle.
        let geometry = Arc::new(read_geometry(SHOT_MAPS[0]));
        let [x0, y0, x1, y1] = geometry
            .bounds
            .unwrap_or([-5000.0, -5000.0, 5000.0, 5000.0]);
        let (w, h) = (x1 - x0, y1 - y0);
        // `x`, `y` in ten-thousandths of the map's width and height from its middle.
        let at = |x: f32, y: f32| {
            [
                f32::midpoint(x0, x1) + x * w / 10_000.0,
                f32::midpoint(y0, y1) + y * h / 10_000.0,
            ]
        };
        let p = Playbook {
            title: "Full clear, all groups and patrols".to_owned(),
            author: "Eden".to_owned(),
            map_id: SHOT_MAPS[0],
            min_team: 4,
            max_team: 8,
            professions: vec![3, 6],
            include_skills: vec![1, 2, 3],
            cards: vec![
                Card {
                    name: "Bridge pull".to_owned(),
                    location: at(-1500.0, 1000.0),
                    lines: vec![
                        "Wait for the patrol to pass the bridge.".to_owned(),
                        "Pull the first group back to the gate.".to_owned(),
                    ],
                    ..Card::default()
                },
                Card {
                    name: "Patrol route".to_owned(),
                    kind: EntryKind::Circle,
                    location: at(1200.0, -500.0),
                    radius: w * 0.05,
                    colour: eden_client::qol::playbook::map_view::DRAWING_COLOUR,
                    ..Card::default()
                },
                Card {
                    name: String::new(),
                    kind: EntryKind::Polygon,
                    points: vec![at(-500.0, -2000.0), at(800.0, -2000.0), at(200.0, -800.0)],
                    filled: true,
                    colour: 0x8040_a0ff,
                    ..Card::default()
                },
                Card {
                    name: "Gate line".to_owned(),
                    kind: EntryKind::Line,
                    points: vec![at(-2500.0, -500.0), at(-1200.0, -2000.0)],
                    thickness: 60,
                    colour: 0xE6FF_4040,
                    direction: true,
                    ..Card::default()
                },
                Card {
                    name: "Patrol path".to_owned(),
                    kind: EntryKind::Polygon,
                    points: vec![
                        at(1500.0, 2500.0),
                        at(2800.0, 1500.0),
                        at(2200.0, 200.0),
                        at(3200.0, -900.0),
                    ],
                    thickness: 30,
                    colour: 0xE640_FF80,
                    direction: true,
                    arrow_size: w * 0.012,
                    arrow_spacing: w * 0.05,
                    ..Card::default()
                },
            ],
            ..Playbook::default()
        };
        let mut window = PlaybookEditor::open(tree, pathing_catalog(), &p, Some(open));
        window.set_map_data(tree, MapData::Ready(geometry));
        window.show(
            tree,
            &EditorState {
                dirty: true,
                problem: Some(eden_client::qol::playbook::editor::TitleProblem::Taken(
                    playbook::file_stem_for(&p.title),
                )),
                save_failed: false,
                shown_title: p.title.clone(),
            },
        );
        if open != 0 {
            window.reveal(tree, open, false);
        }
        let mut state = Editor::new_for(p.map_id, &[], |_| false);
        state.playbook = p;
        state.selected = Some(open);
        self.playbook.editors.push(OpenEditor {
            state,
            window,
            save_failed: false,
        });
        self.playbook.shot = true;
    }

    /// The pickers' shot page: the profession picker with two picks and the
    /// skill picker over the player skills (`is_player_skill`; without the
    /// editor's name pass), three picked.
    pub(super) fn pickers_shot(&mut self, tree: &mut Tree) {
        let items = self.skill_items();
        let picked: Vec<u32> = items.iter().take(3).map(|i| i.id).collect();
        let professions = ProfessionPicker::open(tree, &[3, 6]);
        let skills = SkillPicker::open(tree, items, &picked);
        skills.sync(tree);
        if let (Some(a), Some(b)) = (tree.rect(professions.window()), tree.rect(skills.window())) {
            tree.set_rect(
                professions.window(),
                eden_ui::game::Rect::new(20.0, 60.0, a.w, a.h),
            );
            tree.set_rect(
                skills.window(),
                eden_ui::game::Rect::new(40.0 + a.w, 60.0, b.w, b.h),
            );
        }
        self.playbook.pickers = Some((professions, skills));
        self.playbook.shot = true;
    }
}

/// The shot page's maps (explorable areas with long names).
const SHOT_MAPS: [u32; 3] = [200, 395, 26];

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::pickers::ProfessionPicker;
    use eden_ui::game::playbooks_window::PlaybooksAction;
    use eden_ui::game::{FaceHeights, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{EditorPicker, WorldUi};

    /// Deleting a playbook closes its editor and the picker open for it.
    /// **Fails if** the picker stays with no editor to pick for.
    #[test]
    fn a_deleted_playbooks_picker_goes_with_its_editor() {
        let heights = FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        };
        let inputs = ScaleInputs::desktop(UiScaleLevel::Normal);
        let mut tree = Tree::new(UiScale::new(inputs, &heights, [1280, 800]));
        let mut ui = WorldUi::default();
        let dir = std::env::temp_dir().join(format!("eden-pb-delete-{}", std::process::id()));
        ui.edit_test_playbook(&mut tree, dir.clone(), "Bridge");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaybooksWindow), 1);
        let picker = ProfessionPicker::open(&mut tree, &[]);
        let frame = picker.window();
        let host = &mut ui.playbook;
        host.editor_presses.clear();
        let editor = host.editors.first_mut().expect("the editor");
        editor.state.is_new = false;
        let file = editor.state.file_name.clone();
        let window = editor.window.window;
        host.editor_picker = Some(EditorPicker::Professions(window, picker));
        host.window_presses.push(PlaybooksAction::Delete(file));
        ui.playbook_frame(&mut tree);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ui.playbook.editors.is_empty(), "the editor");
        assert!(ui.playbook.editor_picker.is_none(), "its picker");
        assert!(tree.rect(frame).is_none(), "the picker's window");
    }
}
