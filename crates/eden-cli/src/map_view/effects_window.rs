//! The explorer's Effects window (**OURS**: the client has no effect list):
//! every effect and aura id with its model file and the skills that name it
//! (`eden_client::effect_index`), searchable by id, file, skill, map or
//! weapon; a click plays the effect on the stage's dummy
//! (`agent_view::viewer_play`).
//!
//! - **The stage** is the shown map's agent layer with the dummy, a
//!   translucent cylinder, at the camera's focus. A map shown without a layer
//!   is loaded again as a stage on the first Play; with no map shown the
//!   stage is [`STAGE_MAP`]. While the window is open every map loads as a
//!   stage.
//! - **In a session** the window works while the view is detached
//!   (`/explore`): the dummy stands on the live map among the session's
//!   agents, local only (nothing is sent), and is taken away when the view
//!   comes back ([`window_live`], [`route`]).
//! - **The index** is read from the game executable beside `EDEN_GAME_DAT` on a
//!   thread when the window first opens; nothing is cached on disk.
//! - **The uses** (`effect_index::census`) are read next on another thread:
//!   every listed map's props, the labelled weapons, and each named model
//!   file's emitters. They add the "used by" filter, the `m<map>` and
//!   `i<weapon>` searches, and the model rows (a prop or weapon with
//!   emitters and no table record). The time it took is reported.
//! - `EDEN_EFFECTS_WINDOW` (any value) opens the window at start (a check,
//!   for the headless shots and the census time).
//! - **The list** is columns: id, hex, kind, file, clouds, bolts, the first
//!   user (the rest on hover); a header click sorts by it (again: the other
//!   way). A row click plays it with the window's attach pick and loop; an
//!   aura or a model stays until **Stop**. **Dummy here** moves the dummy to
//!   the camera's focus. The footer is the counts and the reads in progress.
//! - **The transport** (`transport_row`) under the switches: restart,
//!   pause / run, one-frame step, speed, a scrub bar (a seek on let go:
//!   restart and fast-forward) and the time readout; then the camera presets
//!   around the dummy (front, side, top, close).
//! - **The Skills tab** (`skills_tab`, the "skills" chip): the skills with
//!   an effect word; a row plays the skill's composite on the caster dummy
//!   and a target dummy at the target distance (the skill's range by
//!   default, a slider overrides); the right column is its timeline.
//! - **The sequencer** (`sequencer`, the Skills tab's "sequencer" button):
//!   the selected skill's tracks, bars, playhead, per-track mute.
//! - **The inspector** (`inspector`) beside the list shows the selected row:
//!   ids, file, its users (skills by name and role; a map click opens it) and
//!   its file's structure, read when the row is selected.
//! - **Skill names** are the string tables' English text, read with the
//!   index; a plain word in the search box finds the skills' names and the
//!   weapons' labels.
//! - **The census waits for the explorer's map list** (the archive's sweep,
//!   cached per archive), so the map filter knows every map.
//!
//! Eden-original.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::mpsc;

use eden_client::effect_index::census::{self, Progress, Timings};
use eden_client::effect_index::compose::{self, Composite, SkillListing, SkillShape};
use eden_client::effect_index::{EffectIndex, EffectKind, KindFilter, Query, UsedBy, Uses};

use super::list::MapList;
use crate::agent_view::api;
use crate::agent_view::viewer_play::{
    AttachPoint, PlayRequest, PlayStatus, ViewerCommand, ViewerEffect,
};

mod authoring;
mod browse;
mod inspector;
mod sequencer;
pub(crate) mod shot;
mod skills_tab;
#[cfg(test)]
mod tests;
mod transport_row;

/// The window's title.
const TITLE: &str = "Effects";
/// The window's starting width, points: the wider list (the Skills tab's) and
/// the right column. A smaller one never settles at once: the window grows to
/// its contents, and half of what it gained widens the list again.
const WIDTH: f32 = 660.0 + inspector::WIDTH;
/// The window's starting height, points: the list and the rows around it.
const HEIGHT: f32 = LIST_HEIGHT + 230.0;
/// The list's starting height, points (it then takes the window's height).
const LIST_HEIGHT: f32 = 360.0;
/// The window's smallest size, points.
const MIN_SIZE: egui::Vec2 = egui::vec2(560.0, 320.0);
/// The list's smallest height, points.
const MIN_LIST_HEIGHT: f32 = 120.0;

/// How the window's size is shared out this frame: the list's height, and
/// the width past the starting one (half to the list's last column; the
/// right column takes what the list leaves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Layout {
    pub(super) list_height: f32,
    pub(super) extra: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            list_height: LIST_HEIGHT,
            extra: 0.0,
        }
    }
}

impl Layout {
    /// From the room left (`width`, `height`) under the window's rows, with
    /// `footer` of it kept for the footer.
    pub(super) fn of(width: f32, height: f32, footer: f32) -> Self {
        Self {
            list_height: (height - footer).max(MIN_LIST_HEIGHT),
            extra: (width - WIDTH).max(0.0),
        }
    }

    /// The right column's width (inspector, timeline): the room the list
    /// left (`room`), at least the starting width.
    pub(super) fn right(room: f32) -> f32 {
        room.max(inspector::WIDTH)
    }

    /// The effects list's column widths.
    pub(super) fn columns(self) -> [f32; 7] {
        let mut widths = COLUMNS.map(|(_, w)| w);
        widths[6] += self.extra * 0.5;
        widths
    }
}

/// The height of the separator and the footer's one line, with the gaps
/// before them.
fn footer_height(ui: &egui::Ui) -> f32 {
    let gap = ui.spacing().item_spacing.y;
    SEPARATOR + gap + ui.text_style_height(&egui::TextStyle::Small) + gap
}

/// The height egui's separator takes, points.
const SEPARATOR: f32 = 6.0;

/// How often a frame looks at a running read or play.
const POLL: std::time::Duration = std::time::Duration::from_millis(250);
/// The stage map when none is shown: Lion's Arch (cheap, flat enough).
pub(super) const STAGE_MAP: u32 = 13_565;
/// Opens the window at start (any value).
pub(super) const OPEN_ENV: &str = "EDEN_EFFECTS_WINDOW";
/// The list's columns: header and width, points.
const COLUMNS: [(&str, f32); 7] = [
    ("id", 64.0),
    ("hex", 60.0),
    ("kind", 56.0),
    ("file", 60.0),
    ("cl", 34.0),
    ("bo", 34.0),
    ("used by", 190.0),
];
/// The search box's hint.
const HINT: &str = "id / file (dec or 0x hex), s<skill id>, m<map id>, or a skill / weapon name";

/// Where a row plays on the dummy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Attach {
    /// The model's own pick (its link flags).
    #[default]
    Auto,
    /// Half its height up.
    Body,
    /// Its top.
    Overhead,
    /// Its foot.
    Foot,
    /// On the ground in front of it (an effect; an aura or a model plays at
    /// its own pick).
    InFront,
}

impl Attach {
    const ALL: [Self; 5] = [
        Self::Auto,
        Self::Body,
        Self::Overhead,
        Self::Foot,
        Self::InFront,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Body => "body",
            Self::Overhead => "overhead",
            Self::Foot => "foot",
            Self::InFront => "ground in front",
        }
    }
}

/// What a frame asks of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    /// Play this (staging first when there is no stage).
    Play(PlayRequest),
    /// Stop what plays.
    Stop,
    /// Move the dummy to the camera's focus.
    DummyHere,
    /// Open this map (the inspector's map link).
    OpenMap(u32),
    /// The play's clock.
    Clock(crate::agent_view::viewer_play::transport::TransportCommand),
    /// Look at the dummy from a preset.
    Camera(transport_row::CameraPreset),
    /// Play this skill's composite.
    PlaySkill(u32),
    /// Show this effect id in the Effects list (a sequencer bar's click).
    SelectEffect(u32),
    /// Fit the camera to the play.
    Frame,
    /// The stage's look.
    Look(crate::agent_view::viewer_play::stage::StageLook),
    /// The emitters held off (the authoring view's solo / mute).
    Mute(u64),
    /// A cloud's live edit (`None`: as authored).
    Edit(usize, Option<eden_client::agent_model::clouds::CloudEdit>),
    /// The window closed.
    Close,
}

/// How a Play reaches the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    /// The dummy stands: play.
    Play,
    /// An agent layer, no dummy yet: stand it at the focus, then play.
    StageThenPlay,
    /// No agent layer, outside a session: load the map again as a stage.
    Reload,
    /// No agent layer in a session: nothing to stand it on.
    Refuse,
}

/// The route of a Play: the map has an agent `layer`, the dummy stands
/// (`dummy`), the view is a `session`'s.
pub(super) const fn route(layer: bool, dummy: bool, session: bool) -> Route {
    match (layer, dummy, session) {
        (true, true, _) => Route::Play,
        (true, false, _) => Route::StageThenPlay,
        (false, _, false) => Route::Reload,
        (false, _, true) => Route::Refuse,
    }
}

/// Whether the window works: always in the explorer, in a `session` only
/// while the view is `detached`.
pub(super) const fn window_live(session: bool, detached: bool) -> bool {
    !session || detached
}

/// The index read's state.
#[derive(Debug, Default)]
enum IndexState {
    /// Not started.
    #[default]
    Idle,
    /// On its thread.
    Reading(mpsc::Receiver<Result<EffectIndex, String>>),
    /// Read.
    Ready(EffectIndex),
    /// It would not read.
    Failed(String),
}

/// What the census thread says.
#[derive(Debug)]
enum CensusMessage {
    /// How far it is.
    Progress(Progress),
    /// Done.
    Done(Box<Uses>, Timings),
}

/// The census's state.
#[derive(Debug, Default)]
enum CensusState {
    /// Not started (it starts once the index is read).
    #[default]
    Idle,
    /// On its thread, with the last progress.
    Running(mpsc::Receiver<CensusMessage>, Option<Progress>),
    /// Done (`None`) or failed (why).
    Over(Option<String>),
}

/// What a list's rows depend on beside the index.
#[derive(Debug, PartialEq)]
struct RowsFor {
    skills_tab: bool,
    query: Query,
    kind: KindFilter,
    used_by: UsedBy,
    sort: Option<(usize, bool)>,
    /// The favourites, when only they are listed.
    favourites: Option<BTreeSet<browse::Key>>,
}

/// The window's state.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent toggles")]
pub(super) struct EffectsWindow {
    search: String,
    kind: KindFilter,
    used_by: UsedBy,
    census: CensusState,
    looping: bool,
    attach: Attach,
    index: IndexState,
    /// The shown list's rows, kept until what they depend on changes
    /// ([`Self::set_index`] drops them).
    rows: Option<(RowsFor, Rc<[usize]>)>,
    /// The selected entry, by index into the index's entries.
    selected: Option<usize>,
    /// The ground point the next stage load stands the dummy at (`None`:
    /// the map's spawn).
    stage_at: Option<[f32; 2]>,
    /// A play asked for before the stage was there.
    queued: Option<PlayRequest>,
    /// This frame's play status, from the view.
    status: Option<PlayStatus>,
    /// The map shown has an agent layer.
    layer: bool,
    /// The dummy stands.
    dummy: bool,
    /// The dummy stands on a session's live map (taken away when the view
    /// comes back).
    session_stage: bool,
    /// A refusal to show in the footer.
    note: Option<&'static str>,
    /// The list's sort: column and descending (`None`: the index's order).
    sort: Option<(usize, bool)>,
    /// The selected row's file and its structure, once read.
    structure: Option<(
        u32,
        Result<eden_client::effect_index::structure::Structure, String>,
    )>,
    /// The census asked the map list for its sweep.
    sweep_asked: bool,
    /// The Skills tab is shown.
    skills_tab: bool,
    /// The selected skill.
    skill_selected: Option<u32>,
    /// The target distance the slider set (`None`: the skill's own).
    distance: Option<f32>,
    /// The composite the last skill play sent.
    skill_plan: Option<Composite>,
    /// The sequencer window is open.
    sequencer_open: bool,
    /// The roles the sequencer left out.
    muted: Vec<eden_client::effect_index::SkillRole>,
    /// The skill play's event lengths, from the view.
    lengths: Vec<Option<f32>>,
    /// The play's live numbers, from the view.
    stats: crate::agent_view::viewer_play::stage::StageStats,
    /// The stage's look.
    look: crate::agent_view::viewer_play::stage::StageLook,
    /// The playing effect's clouds and bands, from the view.
    authoring: crate::agent_view::viewer_play::authoring::AuthoringFrame,
    /// The authoring view's solo / mute.
    mute: authoring::MuteState,
    /// The authoring view's texture swatches.
    swatches: authoring::Swatches,
    /// Favourites, recent plays, back / forward.
    browse: browse::Browse,
    /// This frame's share of the window's size.
    layout: Layout,
    /// The Skills tab's icons.
    icons: skills_tab::Icons,
    /// The window's size held (the window shot's resized pictures).
    shot_size: Option<egui::Vec2>,
    /// This frame's play clock, from the view.
    clock: Option<crate::agent_view::viewer_play::transport::PlayClock>,
    /// The scrub bar's value while dragged.
    scrub: Option<f32>,
    actions: Vec<Action>,
}

/// The request a row plays as.
pub(super) const fn request_for(
    kind: EffectKind,
    id: u32,
    attach: Attach,
    looping: bool,
) -> PlayRequest {
    let effect = match (kind, attach) {
        (EffectKind::Aura, _) => ViewerEffect::Aura(id),
        (EffectKind::Effect, Attach::InFront) => ViewerEffect::Ground(id),
        (EffectKind::Effect, _) => ViewerEffect::Effect(id),
        (EffectKind::Model, _) => ViewerEffect::Model(id),
    };
    let attach = match attach {
        Attach::Auto | Attach::InFront => None,
        Attach::Body => Some(AttachPoint::Body),
        Attach::Overhead => Some(AttachPoint::Overhead),
        Attach::Foot => Some(AttachPoint::Ground),
    };
    PlayRequest {
        effect,
        looping,
        attach,
    }
}

/// Every user of row `e`, one per line: the skills (id and role), the
/// weapons, the maps placing its file.
pub(super) fn users(index: &EffectIndex, entry: usize) -> Vec<String> {
    let Some(e) = index.entries().get(entry) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    if e.kind == EffectKind::Effect {
        out.extend(index.skill_uses(e.id).iter().map(|u| {
            let role = u.role.as_str();
            match index.skill_name(u.skill.0) {
                Some(name) => format!("{name} ({role})"),
                None => format!("s{} {role}", u.skill.0),
            }
        }));
    }
    for file in [e.file, e.tame_file].into_iter().filter(|&f| f != 0) {
        out.extend(index.items_of(file).iter().cloned());
        let maps = index.maps_of(file);
        if !maps.is_empty() {
            let placed: usize = maps.iter().map(|&(_, n)| n).sum();
            let s = if maps.len() == 1 { "" } else { "s" };
            out.push(format!("{} map{s} ({placed} placed)", maps.len()));
        }
    }
    out
}

/// Row `entry`'s cells, in [`COLUMNS`] order.
pub(super) fn row_cells(index: &EffectIndex, entry: usize) -> [String; 7] {
    let Some(e) = index.entries().get(entry) else {
        return Default::default();
    };
    let (clouds, bolts) = index
        .emitters_of(e.file)
        .map_or((String::new(), String::new()), |m| {
            (m.clouds.to_string(), m.bolts.to_string())
        });
    let users = users(index, entry);
    let mut first = users.first().cloned().unwrap_or_default();
    if users.len() > 1 {
        let _ = write!(first, " +{}", users.len().saturating_sub(1));
    }
    [
        e.id.to_string(),
        format!("{:X}", e.id),
        e.kind.as_str().to_owned(),
        e.file.to_string(),
        clouds,
        bolts,
        first,
    ]
}

/// Sorts `rows` by [`COLUMNS`] column `column` (stable; `descending` the
/// other way): id, hex (as id), kind, file, clouds, bolts, first user.
#[allow(clippy::indexing_slicing, reason = "column is a COLUMNS index")]
pub(super) fn sort_rows(index: &EffectIndex, rows: &mut [usize], column: usize, descending: bool) {
    let entries = index.entries();
    let number = |entry: usize| -> u64 {
        let Some(e) = entries.get(entry) else {
            return 0;
        };
        let emitters = index.emitters_of(e.file).unwrap_or_default();
        let n = match column {
            0 | 1 => e.id as usize,
            2 => e.kind as usize,
            3 => e.file as usize,
            4 => emitters.clouds,
            5 => emitters.bolts,
            _ => 0,
        };
        u64::try_from(n).unwrap_or(u64::MAX)
    };
    if column == COLUMNS.len().saturating_sub(1) {
        rows.sort_by_cached_key(|&entry| row_cells(index, entry)[column].to_lowercase());
    } else {
        rows.sort_by_key(|&entry| number(entry));
    }
    if descending {
        rows.reverse();
    }
}

/// The star column's width, points.
const STAR_WIDTH: f32 = 18.0;

/// Draws row `entry`'s star and cells; whether a cell was clicked and
/// whether the star was. Every cell lists the row's users on hover; the id
/// cell's menu copies the row.
fn row(
    ui: &mut egui::Ui,
    (index, entry): (&EffectIndex, usize),
    (on, starred): (bool, bool),
    (height, widths): (f32, &[f32; 7]),
) -> (bool, bool) {
    let cells = row_cells(index, entry);
    let star = browse::star(ui, egui::vec2(STAR_WIDTH, height), starred)
        .on_hover_text("favourite")
        .clicked();
    let all = users(index, entry);
    let mut clicked = false;
    for (column, (cell, &width)) in cells.iter().zip(widths).enumerate() {
        let mut response = ui.add_sized(
            [width, height],
            egui::Button::selectable(on, cell.as_str()).truncate(),
        );
        if !all.is_empty() {
            response = response.on_hover_text(all.join("\n"));
        }
        if column == 0 {
            let file = index.entries().get(entry).map_or(0, |e| e.file);
            super::list::copy_menu(&response, &cells.join(" "), file);
        }
        clicked |= response.clicked();
    }
    (clicked, star)
}

/// The census line, for the report.
pub(super) fn census_line(uses: &Uses, timings: Timings) -> String {
    let with = uses.emitters.values().filter(|e| e.any()).count();
    let maps: std::collections::BTreeSet<u32> =
        uses.maps.values().flatten().map(|&(map, _)| map).collect();
    format!(
        "uses: {} of {} maps ({} unread), {} weapons; {} of {} files with emitters; \
         {:.1} s maps, {:.1} s files",
        maps.len(),
        timings.map_count,
        timings.maps_failed,
        uses.items.len(),
        with,
        timings.file_count,
        timings.maps,
        timings.files,
    )
}

/// The index from the game executable beside `EDEN_GAME_DAT`: the effect and aura
/// tables and the skill table.
fn read_index() -> Result<EffectIndex, String> {
    let (effects, auras) = api::effect_tables();
    let effects = effects.ok_or("no effect table in Gw.exe")?;
    let auras = auras.ok_or("no aura table in Gw.exe")?;
    let exe = crate::game_exe::program().ok_or("no game program")?;
    let skills = eden_client::skill::SkillData::from_exe(&exe)
        .map_err(|error| format!("no skill table: {error}"))?;
    let records: Vec<_> = (0..u32::try_from(skills.len()).unwrap_or(u32::MAX))
        .filter_map(|id| skills.get(eden_client::skill::SkillId(id)))
        .collect();
    let words = records.iter().map(|record| (record.id, record.effects));
    let index = EffectIndex::build(effects.records(), auras.records(), words);
    let limit = u32::try_from(effects.len()).unwrap_or(u32::MAX);
    let listings = records.iter().map(|record| SkillListing {
        id: record.id.0,
        icon: record.icon_file_id,
        profession: record.profession,
        shape: SkillShape::of(record).with_effect_limit(limit),
    });
    Ok(index
        .with_skills(listings)
        .with_skill_names(skill_names(&exe, &records)))
}

/// Hands the view `request`; a skill's composite (`plan`) first.
fn push_play(
    content: Option<&crate::map_load::content::MapContent>,
    plan: Option<&Composite>,
    request: PlayRequest,
) {
    if let (ViewerEffect::Skill(_), Some(plan)) = (request.effect, plan) {
        api::viewer_set_skill(content, plan.clone());
    }
    api::viewer_command(content, ViewerCommand::Play(request));
}

/// The skills' English names, by skill id (none when the string tables will
/// not open).
fn skill_names(
    exe: &std::path::Path,
    records: &[&eden_client::skill::SkillRecord],
) -> std::collections::BTreeMap<u32, String> {
    use eden_client::ui_strings::{Language, StringService};
    let Some(dat) = crate::launcher::profile::game_dat() else {
        return std::collections::BTreeMap::new();
    };
    let Ok(mut strings) = StringService::open(std::path::Path::new(&dat), exe, Language::ENGLISH)
    else {
        crate::report(&format_args!(
            "effect viewer: the string tables did not open; no names"
        ));
        return std::collections::BTreeMap::new();
    };
    let ids: Vec<u32> = records
        .iter()
        .map(|r| r.name_id)
        .filter(|&n| n != 0)
        .collect();
    let texts = crate::explorer::names::fetch(&mut strings, &ids);
    records
        .iter()
        .filter_map(|r| Some((r.id.0, texts.get(&r.name_id)?.clone())))
        .filter(|(_, name)| !name.is_empty())
        .collect()
}

impl EffectsWindow {
    /// Another state of the index: rows found in the one before are void.
    fn set_index(&mut self, index: IndexState) {
        self.index = index;
        self.rows = None;
    }

    /// The rows of the list shown: searched, filtered and sorted.
    fn rows(&mut self, query: &Query) -> Rc<[usize]> {
        let IndexState::Ready(index) = &self.index else {
            return Rc::default();
        };
        let asked = RowsFor {
            skills_tab: self.skills_tab,
            query: query.clone(),
            kind: self.kind,
            used_by: self.used_by,
            sort: self.sort,
            favourites: (self.browse.only_favourites).then(|| self.browse.favourites.clone()),
        };
        if let Some((found_for, rows)) = &self.rows
            && *found_for == asked
        {
            return Rc::clone(rows);
        }
        let mut rows = if self.skills_tab {
            skills_tab::rows(index, query)
        } else {
            index.search(query, self.kind, self.used_by)
        };
        if let Some(favourites) = &asked.favourites {
            rows.retain(|&at| {
                let key = if self.skills_tab {
                    index.skills().get(at).map(|s| browse::Key::Skill(s.id))
                } else {
                    browse::Key::of_entry(index, at)
                };
                key.is_some_and(|k| favourites.contains(&k))
            });
        }
        if let Some((column, descending)) = self.sort
            && !self.skills_tab
        {
            sort_rows(index, &mut rows, column, descending);
        }
        let rows: Rc<[usize]> = rows.into();
        self.rows = Some((asked, Rc::clone(&rows)));
        rows
    }

    /// The renderer was lost with the window's textures: each is loaded
    /// again on its next use (egui keeps no pixels).
    pub(super) fn forget_textures(&mut self) {
        self.swatches = authoring::Swatches::default();
        self.icons = skills_tab::Icons::default();
    }

    /// The point the next stage load stands the dummy at, taken.
    pub(super) const fn take_stage_at(&mut self) -> Option<[f32; 2]> {
        self.stage_at.take()
    }

    /// Draws the window when the Maps panel's toggle is on and the view
    /// lets it work ([`window_live`]).
    pub(super) fn show(&mut self, ui: &mut egui::Ui, open: bool, list: &MapList) {
        if !open {
            return;
        }
        let busy = matches!(self.index, IndexState::Reading(_))
            || matches!(self.census, CensusState::Running(..))
            || matches!(self.status, Some(PlayStatus::Loading | PlayStatus::Playing));
        if busy {
            ui.ctx().request_repaint_after(POLL);
        }
        self.browse.load();
        let mut open = true;
        let mut window = egui::Window::new(TITLE)
            .open(&mut open)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .min_size(MIN_SIZE)
            .resizable(true);
        if let Some(size) = self.shot_size {
            window = window.fixed_size(size).fixed_pos(egui::pos2(8.0, 8.0));
        }
        window.show(ui.ctx(), |ui| self.contents(ui, list));
        if !open {
            self.actions.push(Action::Close);
        }
        self.show_sequencer(ui.ctx());
        self.browse_frame();
    }

    /// The selection as a key.
    fn current_key(&self) -> Option<browse::Key> {
        if self.skills_tab {
            return self.skill_selected.map(browse::Key::Skill);
        }
        let IndexState::Ready(index) = &self.index else {
            return None;
        };
        browse::Key::of_entry(index, self.selected?)
    }

    /// Notes this frame's plays (recent) and the selection (history).
    fn browse_frame(&mut self) {
        let plays: Vec<browse::Key> = self
            .actions
            .iter()
            .filter_map(|action| match *action {
                Action::Play(request) => Some(browse::Key::of_play(request.effect)),
                Action::PlaySkill(id) => Some(browse::Key::Skill(id)),
                _ => None,
            })
            .collect();
        for key in plays {
            self.browse.played(key);
        }
        if let Some(key) = self.current_key() {
            self.browse.selected(key);
        }
    }

    /// Selects `key` (its tab too); whether it was found.
    fn select_key(&mut self, key: browse::Key) -> bool {
        match key {
            browse::Key::Skill(id) => {
                self.skills_tab = true;
                self.skill_selected = Some(id);
                true
            }
            browse::Key::Entry(..) => {
                let IndexState::Ready(index) = &self.index else {
                    return false;
                };
                let Some(entry) = key.entry(index) else {
                    return false;
                };
                self.skills_tab = false;
                self.selected = Some(entry);
                true
            }
        }
    }

    /// Back, forward, the star and the recent plays.
    fn browse_row(&mut self, ui: &mut egui::Ui) {
        let (back, forward) = self.browse.can_go();
        for (can, text, step, hover) in [
            (back, "<", -1, "the selection before"),
            (forward, ">", 1, "the selection after"),
        ] {
            if ui
                .add_enabled(can, egui::Button::new(text))
                .on_hover_text(hover)
                .clicked()
                && let Some(key) = self.browse.go(step)
            {
                self.select_key(key);
            }
        }
        let key = self.current_key();
        let starred = key.is_some_and(|k| self.browse.favourites.contains(&k));
        let size = egui::vec2(STAR_WIDTH, ui.spacing().interact_size.y);
        if browse::star(ui, size, starred)
            .on_hover_text("favourite")
            .clicked()
            && let Some(key) = key
        {
            self.browse.toggle(key);
        }
        let IndexState::Ready(index) = &self.index else {
            return;
        };
        let recent = &self.browse.recent;
        let mut picked = None;
        ui.add_enabled_ui(!recent.is_empty(), |ui| {
            ui.menu_button("recent", |ui| {
                for &key in recent {
                    if ui.button(key.label(index)).clicked() {
                        picked = Some(key);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("the last plays: a click plays it again");
        });
        if let Some(key) = picked
            && self.select_key(key)
        {
            match key {
                browse::Key::Skill(id) => self.actions.push(Action::PlaySkill(id)),
                browse::Key::Entry(..) => {
                    if let Some(request) = self.selected_request() {
                        self.actions.push(Action::Play(request));
                    }
                }
            }
        }
    }

    /// The sequencer window, while open with a skill selected.
    fn show_sequencer(&mut self, ctx: &egui::Context) {
        if !self.sequencer_open {
            return;
        }
        let (Some(id), Some(shape), Some(composite)) = (
            self.skill_selected,
            self.selected_shape(),
            self.selected_composite(),
        ) else {
            return;
        };
        let IndexState::Ready(index) = &self.index else {
            return;
        };
        let file = index
            .skills()
            .iter()
            .find(|s| s.id == id)
            .map_or(0, |s| s.icon);
        let mut budget = skills_tab::ICON_BUDGET;
        let icon = self.icons.icon(ctx, file, &mut budget);
        let seq = sequencer::Sequence {
            index,
            id,
            icon,
            shape,
            composite: &composite,
            lengths: &self.lengths,
            clock: self.clock,
        };
        sequencer::show(
            ctx,
            &mut self.sequencer_open,
            &seq,
            &mut self.muted,
            &mut self.actions,
        );
    }

    #[allow(clippy::too_many_lines, reason = "one window pass")]
    fn contents(&mut self, ui: &mut egui::Ui, list: &MapList) {
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(HINT)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            for (filter, label) in [
                (KindFilter::All, "all"),
                (KindFilter::Only(EffectKind::Effect), "effects"),
                (KindFilter::Only(EffectKind::Aura), "auras"),
                (KindFilter::Only(EffectKind::Model), "models"),
            ] {
                if ui
                    .selectable_label(!self.skills_tab && self.kind == filter, label)
                    .clicked()
                {
                    self.kind = filter;
                    self.skills_tab = false;
                }
            }
            if ui.selectable_label(self.skills_tab, "skills").clicked() {
                self.skills_tab = true;
            }
            ui.toggle_value(&mut self.browse.only_favourites, "favourites")
                .on_hover_text("only the starred rows");
            ui.separator();
            if self.skills_tab {
                self.distance_slider(ui);
            } else {
                ui.label("used by");
                for (by, label) in [
                    (UsedBy::Any, "any"),
                    (UsedBy::Skill, "skill"),
                    (UsedBy::Prop, "prop"),
                    (UsedBy::Item, "weapon"),
                ] {
                    if ui.selectable_label(self.used_by == by, label).clicked() {
                        self.used_by = by;
                    }
                }
            }
        });
        let selected = self.selected_request();
        ui.horizontal(|ui| {
            self.browse_row(ui);
            ui.separator();
            let can = if self.skills_tab {
                self.skill_selected.is_some()
            } else {
                selected.is_some()
            };
            if ui.add_enabled(can, egui::Button::new("Play")).clicked() {
                match (self.skills_tab, self.skill_selected, selected) {
                    (true, Some(id), _) => self.actions.push(Action::PlaySkill(id)),
                    (false, _, Some(request)) => self.actions.push(Action::Play(request)),
                    _ => {}
                }
            }
            if self.skills_tab {
                ui.toggle_value(&mut self.sequencer_open, "sequencer")
                    .on_hover_text("the selected skill's tracks and timing");
            }
            if ui.button("Stop").clicked() {
                self.actions.push(Action::Stop);
            }
            egui::ComboBox::from_id_salt("effects-attach")
                .selected_text(self.attach.as_str())
                .show_ui(ui, |ui| {
                    for attach in Attach::ALL {
                        ui.selectable_value(&mut self.attach, attach, attach.as_str());
                    }
                })
                .response
                .on_hover_text("where on the dummy a row plays");
            ui.checkbox(&mut self.looping, "loop");
            if ui
                .add_enabled(self.layer, egui::Button::new("Dummy here"))
                .on_hover_text("move the dummy to the camera's focus")
                .clicked()
            {
                self.actions.push(Action::DummyHere);
            }
        });
        transport_row::show(
            ui,
            (self.clock, self.stats),
            (self.dummy, &mut self.look),
            &mut self.scrub,
            &mut self.actions,
        );
        let query = Query::parse(&self.search);
        // The lists get the room over the footer and no more: what they draw
        // past it is cut, so the window keeps its size.
        let room = ui.available_rect_before_wrap();
        self.layout = Layout::of(room.width(), room.height(), footer_height(ui));
        let place =
            egui::Rect::from_min_size(room.min, egui::vec2(room.width(), self.layout.list_height));
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(place));
        body.shrink_clip_rect(place.with_max_x(f32::INFINITY));
        let shown = if self.skills_tab {
            self.skills(&mut body, &query)
        } else {
            self.effects(&mut body, &query, list)
        };
        let used = place.with_max_x(place.right().max(body.min_rect().right()));
        ui.advance_cursor_after_rect(used);
        ui.separator();
        let footer = egui::RichText::new(self.footer(&query, shown)).small();
        ui.add(egui::Label::new(footer).truncate());
    }

    /// The effects list and the selected row's inspector.
    fn effects(
        &mut self,
        ui: &mut egui::Ui,
        query: &Query,
        list: &MapList,
    ) -> Option<(usize, usize)> {
        let mut shown = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| shown = self.list(ui, query));
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(Layout::right(ui.available_width()));
                if let IndexState::Ready(index) = &self.index {
                    let structure = self
                        .structure
                        .as_ref()
                        .filter(|(file, _)| {
                            self.selected
                                .and_then(|s| index.entries().get(s))
                                .is_some_and(|e| e.file == *file)
                        })
                        .map(|(_, s)| s);
                    egui::ScrollArea::vertical()
                        .id_salt("effects-inspector")
                        .max_height(ui.available_height())
                        .show(ui, |ui| {
                            let mut authoring = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
                                authoring::show(
                                    ui,
                                    &self.authoring,
                                    self.clock,
                                    (&mut self.mute, &mut self.swatches),
                                    actions,
                                );
                            };
                            inspector::show(
                                ui,
                                (index, self.selected, structure),
                                list,
                                &mut authoring,
                                &mut self.actions,
                            );
                        });
                }
            });
        });
        shown
    }

    /// The target distance row: the slider and "auto" (the skill's own).
    fn distance_slider(&mut self, ui: &mut egui::Ui) {
        let own = self.selected_shape().map(|s| compose::default_distance(&s));
        let mut at = self.distance.or(own).unwrap_or(compose::UNKNOWN_DISTANCE);
        ui.label("target at");
        let slider =
            egui::Slider::new(&mut at, compose::MIN_DISTANCE..=compose::RANGE_SPELLCAST).integer();
        if ui
            .add(slider)
            .on_hover_text("the target dummy's distance, world units")
            .changed()
        {
            self.distance = Some(at);
        }
        if ui
            .add_enabled(self.distance.is_some(), egui::Button::new("auto").small())
            .on_hover_text("the skill's own range (spell range capped at earshot)")
            .clicked()
        {
            self.distance = None;
        }
    }

    /// The selected skill's shape.
    fn selected_shape(&self) -> Option<SkillShape> {
        let IndexState::Ready(index) = &self.index else {
            return None;
        };
        index.skill(self.skill_selected?).map(|s| s.shape)
    }

    /// The selected skill's composite at the window's distance.
    pub(super) fn selected_composite(&self) -> Option<Composite> {
        let shape = self.selected_shape()?;
        let distance = self
            .distance
            .unwrap_or_else(|| compose::default_distance(&shape));
        Some(compose::compose(&shape, distance, &self.muted))
    }

    /// The Skills tab: the list and the selected skill's timeline.
    fn skills(&mut self, ui: &mut egui::Ui, query: &Query) -> Option<(usize, usize)> {
        let rows = self.rows(query);
        let IndexState::Ready(index) = &self.index else {
            ui.label("reading the skill table...");
            return None;
        };
        let height = ui.text_style_height(&egui::TextStyle::Button);
        let composite = self.selected_composite();
        let mut clicked = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let shown = skills_tab::Shown {
                    selected: self.skill_selected,
                    height,
                    extra: self.layout.extra * 0.5,
                };
                clicked = skills_tab::list(ui, index, &rows, shown, &mut self.icons);
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(Layout::right(ui.available_width()));
                match (self.skill_selected, composite.as_ref()) {
                    (Some(id), Some(c)) => {
                        egui::ScrollArea::vertical()
                            .id_salt("effects-timeline")
                            .max_height(ui.available_height())
                            .show(ui, |ui| skills_tab::timeline(ui, index, id, c));
                    }
                    _ => {
                        ui.weak("select a skill");
                    }
                }
            });
        });
        let shown = Some((rows.len(), index.skills().len()));
        if let Some(id) = clicked {
            self.skill_selected = Some(id);
            self.actions.push(Action::PlaySkill(id));
        }
        shown
    }

    /// The selected row's request, with the window's switches.
    fn selected_request(&self) -> Option<PlayRequest> {
        let IndexState::Ready(index) = &self.index else {
            return None;
        };
        let entry = index.entries().get(self.selected?)?;
        Some(request_for(entry.kind, entry.id, self.attach, self.looping))
    }

    /// The footer: the rows shown, the play, and the reads in progress.
    fn footer(&self, query: &Query, shown: Option<(usize, usize)>) -> String {
        let mut parts: Vec<String> = Vec::new();
        if *query == Query::Invalid {
            parts.push(HINT.to_owned());
        } else if let Some((rows, all)) = shown {
            parts.push(format!("{rows} of {all}"));
        }
        let play = match (self.dummy, self.status) {
            _ if self.queued.is_some() => Some("loading the stage"),
            (false, _) => Some("no dummy: Play stands one"),
            (true, Some(PlayStatus::Loading)) => Some("loading"),
            (true, Some(PlayStatus::Playing)) => Some("playing"),
            (true, Some(PlayStatus::Ended)) => Some("ended"),
            (true, None | Some(PlayStatus::Idle)) => None,
        };
        parts.extend(play.map(str::to_owned));
        parts.extend(self.note.map(str::to_owned));
        match &self.census {
            CensusState::Idle | CensusState::Over(None) => {}
            CensusState::Running(_, None) => parts.push("uses: starting".to_owned()),
            CensusState::Running(_, Some(Progress::Maps(read, total))) => {
                parts.push(format!("uses: maps {read}/{total}"));
            }
            CensusState::Running(_, Some(Progress::Files(files))) => {
                parts.push(format!("uses: {files} model files"));
            }
            CensusState::Over(Some(why)) => parts.push(why.clone()),
        }
        parts.join("  |  ")
    }

    /// The list; the rows shown of all, once the index is read.
    #[allow(clippy::arithmetic_side_effects, reason = "small constant")]
    fn list(&mut self, ui: &mut egui::Ui, query: &Query) -> Option<(usize, usize)> {
        let rows = self.rows(query);
        let index = match &self.index {
            IndexState::Idle | IndexState::Reading(_) => {
                ui.label("reading the effect tables...");
                return None;
            }
            IndexState::Failed(why) => {
                ui.label(format!("no effects: {why}"));
                return None;
            }
            IndexState::Ready(index) => index,
        };
        let height = ui.text_style_height(&egui::TextStyle::Button);
        let widths = self.layout.columns();
        let mut sort = self.sort;
        egui::Grid::new("effects-header")
            .num_columns(COLUMNS.len() + 1)
            .show(ui, |ui| {
                ui.add_sized([STAR_WIDTH, height], egui::Label::new(""));
                for (column, ((title, _), &width)) in COLUMNS.iter().zip(&widths).enumerate() {
                    let arrow = match sort {
                        Some((c, false)) if c == column => " ^",
                        Some((c, true)) if c == column => " v",
                        _ => "",
                    };
                    let text = egui::RichText::new(format!("{title}{arrow}")).strong();
                    let header = egui::Button::new(text).frame(false);
                    if ui
                        .add_sized([width, height], header)
                        .on_hover_text("sort by this column; again: the other way")
                        .clicked()
                    {
                        sort = match sort {
                            Some((c, descending)) if c == column => Some((column, !descending)),
                            _ => Some((column, false)),
                        };
                    }
                }
                ui.end_row();
            });
        self.sort = sort;
        let mut clicked = None;
        let mut starred = None;
        let favourites = &self.browse.favourites;
        egui::ScrollArea::vertical()
            .id_salt("effects-list")
            .max_height(ui.available_height())
            .show_rows(ui, height, rows.len(), |ui, range| {
                egui::Grid::new("effects-rows")
                    .num_columns(COLUMNS.len() + 1)
                    .striped(true)
                    .show(ui, |ui| {
                        for &entry in rows.get(range).unwrap_or_default() {
                            let key = browse::Key::of_entry(index, entry);
                            let fav = key.is_some_and(|k| favourites.contains(&k));
                            let on = self.selected == Some(entry);
                            let (row_click, star) =
                                row(ui, (index, entry), (on, fav), (height, &widths));
                            if row_click {
                                clicked = Some(entry);
                            }
                            if star {
                                starred = key;
                            }
                            ui.end_row();
                        }
                    });
            });
        let shown = Some((rows.len(), index.entries().len()));
        if let Some(key) = starred {
            self.browse.toggle(key);
        }
        if let Some(entry) = clicked {
            self.selected = Some(entry);
            if let Some(request) = self.selected_request() {
                self.actions.push(Action::Play(request));
            }
        }
        shown
    }
}

impl super::MapView {
    /// The census: started once the index is read, polled, then folded in.
    fn census_frame(&mut self) {
        let window = &mut self.effects_window;
        match &mut window.census {
            CensusState::Idle => {
                let IndexState::Ready(index) = &window.index else {
                    return;
                };
                // The explorer's whole map list first (its sweep, cached per
                // archive): asked once when no sweep has answered yet.
                if self.list.sweeping() {
                    return;
                }
                if !self.list.swept() && !window.sweep_asked {
                    window.sweep_asked = true;
                    self.list.start_sweep();
                    return;
                }
                let files: Vec<u32> = index
                    .entries()
                    .iter()
                    .flat_map(|e| [e.file, e.tame_file])
                    .collect();
                let source = self.loaders.loader.asset_source();
                let maps = self.list.listed_maps();
                let (send, receive) = mpsc::channel();
                let spawned = std::thread::Builder::new()
                    .name("effect-census".to_owned())
                    .spawn(move || {
                        let tell = |p| {
                            // The window may have gone: nothing to tell.
                            let _ = send.send(CensusMessage::Progress(p));
                        };
                        let (uses, timings) = census::run(&source, &maps, &files, &tell);
                        let _ = send.send(CensusMessage::Done(Box::new(uses), timings));
                    });
                window.census = match spawned {
                    Ok(_) => CensusState::Running(receive, None),
                    Err(error) => CensusState::Over(Some(format!("uses: no thread: {error}"))),
                };
            }
            CensusState::Running(receive, last) => {
                let mut done = None;
                loop {
                    match receive.try_recv() {
                        Ok(CensusMessage::Progress(p)) => *last = Some(p),
                        Ok(CensusMessage::Done(uses, timings)) => {
                            done = Some(Ok((uses, timings)));
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            done = Some(Err("uses: the read stopped".to_owned()));
                            break;
                        }
                    }
                }
                match done {
                    None => {}
                    Some(Err(why)) => window.census = CensusState::Over(Some(why)),
                    Some(Ok((uses, timings))) => {
                        let line = census_line(&uses, timings);
                        crate::report(&format_args!("effect viewer: {line}"));
                        if let IndexState::Ready(index) = std::mem::take(&mut window.index) {
                            window.set_index(IndexState::Ready(index.with_uses(*uses)));
                        }
                        window.census = CensusState::Over(None);
                    }
                }
            }
            CensusState::Over(_) => {}
        }
    }

    /// The index read: started, then polled.
    fn index_frame(&mut self) {
        let window = &mut self.effects_window;
        let next = match &window.index {
            IndexState::Idle => {
                let (send, receive) = mpsc::channel();
                let spawned = std::thread::Builder::new()
                    .name("effect-index".to_owned())
                    .spawn(move || {
                        // The window may have gone: nothing to tell.
                        let _ = send.send(read_index());
                    });
                Some(match spawned {
                    Ok(_) => IndexState::Reading(receive),
                    Err(error) => IndexState::Failed(format!("no thread: {error}")),
                })
            }
            IndexState::Reading(receive) => match receive.try_recv() {
                Ok(Ok(index)) => Some(IndexState::Ready(index)),
                Ok(Err(why)) => Some(IndexState::Failed(why)),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(IndexState::Failed("the read stopped".to_owned()))
                }
            },
            IndexState::Ready(_) | IndexState::Failed(_) => None,
        };
        if let Some(next) = next {
            window.set_index(next);
        }
    }

    /// The selected row's file structure, read when the selection changes.
    fn structure_frame(&mut self) {
        let window = &mut self.effects_window;
        let IndexState::Ready(index) = &window.index else {
            return;
        };
        let Some(file) = window
            .selected
            .and_then(|s| index.entries().get(s))
            .map(|e| e.file)
        else {
            return;
        };
        if window
            .structure
            .as_ref()
            .is_some_and(|(read, _)| *read == file)
        {
            return;
        }
        let source = self.loaders.loader.asset_source();
        let read = eden_client::effect_index::structure::Structure::read(source.as_ref(), file);
        window.structure = Some((file, read));
    }

    /// Plays `request` by its [`route`].
    fn effects_play(&mut self, request: PlayRequest, focus: Option<[f32; 2]>) {
        let session = self.session_world.is_some();
        let window = &mut self.effects_window;
        let content = self.content.as_ref();
        match route(window.layer, window.dummy, session) {
            Route::Play => {
                push_play(content, window.skill_plan.as_ref(), request);
            }
            Route::StageThenPlay => {
                let Some(at) = focus else {
                    window.note = Some("no camera focus to stand the dummy at");
                    return;
                };
                api::viewer_command(content, ViewerCommand::Stage(at));
                push_play(content, window.skill_plan.as_ref(), request);
                window.dummy = true;
                window.session_stage |= session;
            }
            Route::Reload => {
                // Staged first: the shown map again, else the stage map.
                window.queued = Some(request);
                let shown = content.map(|c| c.file_id);
                window.stage_at = shown.and(focus);
                let map = shown.unwrap_or(STAGE_MAP);
                self.list.pending = Some(map);
                self.list.status = Some(format!("loading map {map} as the effect stage..."));
            }
            Route::Refuse => window.note = Some("no agents on this map to stand a dummy among"),
        }
    }

    /// The Effects window's frame: the reads, the view's status, then the
    /// window's actions. In a session it works only while detached; the
    /// dummy goes when the view comes back.
    #[allow(clippy::too_many_lines, reason = "one window pass")]
    pub(super) fn effects_window_frame(&mut self) {
        let session = self.session_world.is_some();
        if !self.list.effects_window || !window_live(session, self.detached()) {
            self.effects_window.actions.clear();
            if std::mem::take(&mut self.effects_window.session_stage) {
                api::viewer_command(self.content.as_ref(), ViewerCommand::Clear);
                self.effects_window.dummy = false;
            }
            return;
        }
        self.index_frame();
        self.census_frame();
        self.structure_frame();
        let content = self.content.as_ref();
        let (status, foot) = api::viewer_status(content);
        let window = &mut self.effects_window;
        window.layer = api::has_stage(content);
        window.dummy = foot.is_some();
        window.status = Some(status);
        window.clock = api::viewer_clock(content);
        window.lengths = api::viewer_skill_lengths(content);
        window.stats = api::viewer_stats(content);
        window.authoring = api::viewer_authoring(content);
        let focus = self.orbit.map(|orbit| {
            let [x, y, _] = orbit.focus();
            [x, y]
        });
        if window.layer
            && let Some(request) = window.queued.take()
        {
            // The stage load queued its own Stage first.
            push_play(content, window.skill_plan.as_ref(), request);
        }
        for action in std::mem::take(&mut self.effects_window.actions) {
            match action {
                Action::Play(request) => {
                    self.effects_window.note = None;
                    self.effects_play(request, focus);
                }
                Action::Stop => {
                    api::viewer_command(self.content.as_ref(), ViewerCommand::Stop);
                }
                Action::DummyHere => {
                    if let Some(at) = focus
                        && api::viewer_command(self.content.as_ref(), ViewerCommand::Stage(at))
                    {
                        self.effects_window.session_stage |= session;
                    }
                }
                Action::OpenMap(map) => {
                    self.list.pending = Some(map);
                    self.list.status = Some(format!("loading map {map}..."));
                }
                Action::Clock(command) => {
                    let command = ViewerCommand::Transport(command);
                    api::viewer_command(self.content.as_ref(), command);
                }
                Action::Camera(preset) => {
                    let basis = self
                        .orbit
                        .map(|o| o.basis())
                        .or_else(|| crate::map_controls::map_basis().ok());
                    if let (Some(foot), Some(basis)) = (foot, basis)
                        && let (facing, target) = api::viewer_line(self.content.as_ref())
                        && let Ok(orbit) = preset.orbit(basis, foot, facing, target)
                    {
                        self.orbit = Some(orbit);
                    }
                }
                Action::PlaySkill(id) => {
                    let window = &mut self.effects_window;
                    window.note = None;
                    window.skill_selected = Some(id);
                    window.skill_plan = window.selected_composite();
                    if window.skill_plan.is_some() {
                        let request = PlayRequest {
                            effect: ViewerEffect::Skill(id),
                            looping: window.looping,
                            attach: None,
                        };
                        self.effects_play(request, focus);
                    }
                }
                Action::Mute(bits) => {
                    api::viewer_command(self.content.as_ref(), ViewerCommand::Mute(bits));
                }
                Action::Edit(cloud, edit) => {
                    let command = ViewerCommand::Edit(cloud, edit);
                    api::viewer_command(self.content.as_ref(), command);
                }
                Action::Look(look) => {
                    let command = ViewerCommand::Look(look);
                    api::viewer_command(self.content.as_ref(), command);
                }
                Action::Frame => {
                    let (facing, target) = api::viewer_line(self.content.as_ref());
                    let body = |at: [f32; 3]| {
                        let p = crate::agent_view::viewer_play::AttachPoint::Body.at(at, facing);
                        (p, p)
                    };
                    let mut bounds = self.effects_window.stats.bounds;
                    let ab = self.effects_window.stats.ab_foot;
                    for at in foot.into_iter().chain(target).chain(ab) {
                        let b = body(at);
                        bounds = Some(crate::agent_view::viewer_play::stage::union(bounds, b));
                    }
                    if let (Some(orbit), Some(bounds)) = (self.orbit, bounds)
                        && let Ok(framed) = transport_row::frame_orbit(
                            orbit.basis(),
                            (orbit.yaw(), orbit.pitch()),
                            bounds,
                        )
                    {
                        self.orbit = Some(framed);
                    }
                }
                Action::SelectEffect(id) => {
                    let window = &mut self.effects_window;
                    window.skills_tab = false;
                    window.kind = KindFilter::All;
                    window.used_by = UsedBy::Any;
                    window.search = id.to_string();
                    if let IndexState::Ready(index) = &window.index {
                        window.selected = index
                            .entries()
                            .iter()
                            .position(|e| e.kind == EffectKind::Effect && e.id == id);
                    }
                }
                Action::Close => self.list.effects_window = false,
            }
        }
    }
}
