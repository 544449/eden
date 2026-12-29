//! GWToolbox's playbook editor, its state without the window
//! (`Windows/Playbooks/PlaybookWindow.cpp` `Editor` at `048730134`): the
//! playbook being edited, whether it is unsaved, the entry open in the list,
//! and the edits its fields make. The window is `eden_ui::game::playbook_editor`;
//! the map's view and mouse are [`super::map_view`], its edits these.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `Editor::Load` (a new one: `NewPlaybook(map)`, unsaved) | [`Editor::open`], [`Editor::new_for`], [`Editor::reset`] |
//! | `Editor::Commit` (title check, save, rename to the title's stem) | [`Editor::commit`] ([`Editor::commit_leaving`], OURS) |
//! | `AddCard` ("New entry" at a point, opened), `AddEntry`, `RemoveCard` | [`Edit::AddEntry`], [`Edit::AddCard`], [`Edit::Remove`] |
//! | `HandleMapInput`'s select, `MoveCard` and corner drag; the drawing's `ColorButtonPicker` | [`Edit::Open`], [`Edit::Move`], [`Edit::Corner`], [`Edit::Colour`] |
//! | "Draw on map", "Direction arrows", "Arrow size", "Arrow spacing" | [`Edit::Draw`], [`Edit::Direction`], [`Edit::ArrowSize`], [`Edit::ArrowSpacing`] |
//! | `DrawTeamSizeControls` (min 1..max, max min..12) | [`Edit::TeamMin`], [`Edit::TeamMax`] |
//! | `DrawCardBody`, `DrawDrawingControls`, `DrawLocationControls` | the other [`Edit`]s |
//! | `TitleProblem`'s three answers | [`TitleProblem`] |
//!
//! Source: behaviour transcribed from GWToolbox++
//! `Windows/Playbooks/PlaybookWindow.cpp` (MIT).

#[cfg(test)]
mod tests;

use std::path::Path;

use super::{
    Card, Entry, EntryKind, NEW_TITLE, Playbook, file_stem_for, free_title, load, new_playbook,
    rename, save,
};

/// `AddCard`'s name.
pub const NEW_ENTRY: &str = "New entry";
/// The thickness drag's range (`min_thickness`, `max_thickness`).
pub const THICKNESS_RANGE: [u32; 2] = [1, 200];
/// The radius drag's range.
pub const RADIUS_RANGE: [f32; 2] = [1.0, 10_000.0];
/// The arrow size drag's range, game units.
pub const ARROW_SIZE_RANGE: [f32; 2] = [0.0, 1000.0];
/// The arrow spacing drag's range, game units.
pub const ARROW_SPACING_RANGE: [f32; 2] = [0.0, 10_000.0];
/// A polygon keeps this many corners (`size() > 3` to remove one).
pub const MIN_CORNERS: usize = 3;

/// Why a title cannot be saved (`TitleProblem`'s three answers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TitleProblem {
    /// No stem.
    Empty,
    /// Another playbook has the title: its stem.
    Taken(String),
    /// Another file has the title's name: the file's name.
    FileExists(String),
}

/// [`super::title_problem`] as which of its three answers.
#[must_use]
pub fn title_problem(
    title: &str,
    own_file_name: &str,
    library: &[Entry],
    exists: impl Fn(&str) -> bool,
) -> Option<TitleProblem> {
    let stem = file_stem_for(title);
    if stem.is_empty() {
        return Some(TitleProblem::Empty);
    }
    let key = stem.to_lowercase();
    if library.iter().any(|e| {
        e.file_name != own_file_name && file_stem_for(&e.playbook.title).to_lowercase() == key
    }) {
        return Some(TitleProblem::Taken(stem));
    }
    let file_name = format!("{stem}.json");
    (file_name != own_file_name && exists(&file_name))
        .then_some(TitleProblem::FileExists(file_name))
}

/// A coordinate field: an entry's location (`point: None`) or one of its
/// points, x (`axis` 0) or y (1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coord {
    /// The entry.
    pub card: usize,
    /// The point; `None`: the location.
    pub point: Option<usize>,
    /// 0 x, 1 y.
    pub axis: usize,
}

/// One edit a field makes.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// "Title".
    Title(String),
    /// "Author".
    Author(String),
    /// "Map" (0 is refused).
    Map(u32),
    /// The party size's lower bound.
    TeamMin(u32),
    /// Its upper bound.
    TeamMax(u32),
    /// The professions picked.
    Professions(Vec<u32>),
    /// The skills that must be on the bar.
    Include(Vec<u32>),
    /// The skills that must not.
    Exclude(Vec<u32>),
    /// A new instruction at a point, opened.
    AddEntry([f32; 2]),
    /// A finished drawing (`AddEntry`), opened.
    AddCard(Card),
    /// The entry's header: opened, or closed when open.
    Select(usize),
    /// A click on the entry on the map: opened.
    Open(usize),
    /// The entry dragged on the map by a game-unit delta (`MoveCard`).
    Move(usize, [f32; 2]),
    /// A line's or polygon's corner dragged on the map to a game point.
    Corner(usize, usize, [f32; 2]),
    /// "Draw on map".
    Draw(usize, bool),
    /// "Direction arrows".
    Direction(usize, bool),
    /// "Arrow size".
    ArrowSize(usize, f32),
    /// "Arrow spacing".
    ArrowSpacing(usize, f32),
    /// A drawing's colour, `0xAARRGGBB`.
    Colour(usize, u32),
    /// An entry's enabled box.
    Enabled(usize, bool),
    /// An entry's name.
    Name(usize, String),
    /// An entry's radius.
    Radius(usize, f32),
    /// A coordinate.
    Coord(Coord, f32),
    /// An instruction's text, one line per line.
    Lines(usize, String),
    /// A circle's or polygon's "Filled".
    Filled(usize, bool),
    /// A drawing's thickness.
    Thickness(usize, u32),
    /// "Add corner": the last corner again (or the origin).
    AddCorner(usize),
    /// A corner's "x" (a polygon keeps [`MIN_CORNERS`]).
    RemoveCorner(usize, usize),
    /// "Remove entry".
    Remove(usize),
}

/// One open editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    /// The file (a new one's is empty until saved).
    pub file_name: String,
    /// Not saved yet: a new playbook.
    pub is_new: bool,
    /// A new one's map (`new_map_id`).
    new_map: u32,
    /// The playbook as edited.
    pub playbook: Playbook,
    /// It differs from the file.
    pub dirty: bool,
    /// The entry open in the list.
    pub selected: Option<usize>,
    /// The file did not load (the editor shows only this), or the last save
    /// failed.
    pub error: Option<String>,
    /// It loaded (`loaded`): the fields are shown.
    pub loaded: bool,
}

impl Editor {
    /// `Open(name)`: `file_name` from `folder`.
    #[must_use]
    pub fn open(folder: &Path, file_name: &str) -> Self {
        let mut e = Self {
            file_name: file_name.to_owned(),
            is_new: false,
            new_map: 0,
            playbook: Playbook::default(),
            dirty: false,
            selected: None,
            error: None,
            loaded: false,
        };
        e.reset(folder, &[], |_| false);
        e
    }

    /// `OpenNew(map)`: a new playbook for `map_id`, unsaved.
    #[must_use]
    pub fn new_for(map_id: u32, library: &[Entry], exists: impl Fn(&str) -> bool) -> Self {
        let mut e = Self {
            file_name: String::new(),
            is_new: true,
            new_map: map_id,
            playbook: Playbook::default(),
            dirty: false,
            selected: None,
            error: None,
            loaded: false,
        };
        e.reset(Path::new(""), library, exists);
        e
    }

    /// `Load`: the file again (a new one: a fresh playbook for its map,
    /// unsaved); the open entry and the error cleared.
    pub fn reset(&mut self, folder: &Path, library: &[Entry], exists: impl Fn(&str) -> bool) {
        self.selected = None;
        self.error = None;
        if self.is_new {
            self.playbook = new_playbook(self.new_map, library, exists);
            self.dirty = true;
            self.loaded = true;
            return;
        }
        self.dirty = false;
        match load(folder, &self.file_name) {
            Ok(p) => {
                self.playbook = p;
                self.loaded = true;
            }
            Err(e) => {
                self.playbook = Playbook::default();
                self.loaded = false;
                self.error = Some(e.to_string());
            }
        }
    }

    /// The title's problem against the library (`TitleProblem`).
    #[must_use]
    pub fn problem(
        &self,
        library: &[Entry],
        exists: impl Fn(&str) -> bool,
    ) -> Option<TitleProblem> {
        let own = if self.is_new { "" } else { &self.file_name };
        title_problem(&self.playbook.title, own, library, exists)
    }

    /// `Commit`: nothing to do when not loaded or not dirty; else the title
    /// checked, the file written (a new one under the title's stem), then
    /// renamed to the title's stem. `false` keeps the editor open.
    pub fn commit(&mut self, folder: &Path, library: &[Entry]) -> bool {
        if !self.loaded || !self.dirty {
            return true;
        }
        if self.problem(library, |f| folder.join(f).exists()).is_some() {
            return false;
        }
        let stem = file_stem_for(&self.playbook.title);
        let target = format!("{stem}.json");
        let write_name = if self.is_new {
            target.clone()
        } else {
            self.file_name.clone()
        };
        if let Err(e) = save(folder, &write_name, &self.playbook) {
            self.error = Some(e.to_string());
            return false;
        }
        self.is_new = false;
        self.file_name = write_name;
        if target != self.file_name {
            match rename(folder, &self.file_name, &stem) {
                Ok(name) => self.file_name = name,
                Err(e) => {
                    self.error = Some(e.to_string());
                    return false;
                }
            }
        }
        self.dirty = false;
        self.error = None;
        true
    }

    /// [`Self::commit`] for an editor that cannot stay open (OURS): a refused
    /// title gets a free name, and a new playbook whose title makes no file
    /// is written as "New playbook". `false`: the file could not be written or
    /// renamed ([`Self::error`]).
    pub fn commit_leaving(&mut self, folder: &Path, library: &[Entry]) -> bool {
        for title in [self.playbook.title.clone(), NEW_TITLE.to_owned()] {
            if !self.loaded || !self.dirty {
                break;
            }
            let own = if self.is_new { "" } else { &self.file_name };
            self.playbook.title = free_title(&title, own, library, |f| folder.join(f).exists());
            // One that has a file keeps its edits there, renamed or not.
            if self.commit(folder, library) || !self.is_new {
                break;
            }
        }
        !self.loaded || !self.dirty
    }

    /// Applies `edit`; `true` when the entry list's shape changed (an entry
    /// added, removed, opened or closed, a corner added or removed).
    pub fn apply(&mut self, edit: Edit) -> bool {
        let p = &mut self.playbook;
        let mut shape = false;
        let changed = match edit {
            Edit::Title(t) => set(&mut p.title, t),
            Edit::Author(a) => set(&mut p.author, a),
            Edit::Map(m) => m != 0 && set(&mut p.map_id, m),
            Edit::TeamMin(n) => set(&mut p.min_team, n.clamp(1, p.max_team.max(1))),
            Edit::TeamMax(n) => {
                let max = n.clamp(p.min_team, super::MAX_TEAM_PLAYERS.max(p.min_team));
                set(&mut p.max_team, max)
            }
            Edit::Professions(v) => set(&mut p.professions, v),
            Edit::Include(v) => set(&mut p.include_skills, v),
            Edit::Exclude(v) => set(&mut p.exclude_skills, v),
            Edit::AddEntry(at) => {
                p.cards.push(Card {
                    name: NEW_ENTRY.to_owned(),
                    location: at,
                    ..Card::default()
                });
                self.selected = p.cards.len().checked_sub(1);
                shape = true;
                true
            }
            Edit::AddCard(c) => {
                p.cards.push(c);
                self.selected = p.cards.len().checked_sub(1);
                shape = true;
                true
            }
            Edit::Select(i) => {
                self.selected = (self.selected != Some(i)).then_some(i);
                return true;
            }
            Edit::Open(i) => {
                if i >= p.cards.len() || self.selected == Some(i) {
                    return false;
                }
                self.selected = Some(i);
                return true;
            }
            Edit::Remove(i) => {
                if i >= p.cards.len() {
                    return false;
                }
                p.cards.remove(i);
                self.selected = None;
                shape = true;
                true
            }
            other => edit_card(p, other, &mut shape),
        };
        self.dirty |= changed;
        shape
    }
}

/// [`Editor::apply`] of an edit to one entry's own fields; `shape` set as
/// there.
fn edit_card(p: &mut Playbook, edit: Edit, shape: &mut bool) -> bool {
    match edit {
        // The playbook's own and the list's: `apply`'s.
        Edit::Title(_)
        | Edit::Author(_)
        | Edit::Map(_)
        | Edit::TeamMin(_)
        | Edit::TeamMax(_)
        | Edit::Professions(_)
        | Edit::Include(_)
        | Edit::Exclude(_)
        | Edit::AddEntry(_)
        | Edit::AddCard(_)
        | Edit::Select(_)
        | Edit::Open(_)
        | Edit::Remove(_) => false,
        Edit::Move(i, delta) => card(p, i).is_some_and(|c| {
            super::map_view::move_card(c, delta);
            *shape = true;
            delta.iter().any(|&d| d != 0.0)
        }),
        Edit::Corner(i, n, at) => card(p, i)
            .and_then(|c| c.points.get_mut(n))
            .is_some_and(|pt| {
                *shape = true;
                set(pt, at)
            }),
        Edit::Draw(i, on) => card(p, i).is_some_and(|c| set(&mut c.draw, Some(on))),
        // The arrow rows show only while ticked.
        Edit::Direction(i, on) => card(p, i).is_some_and(|c| {
            *shape = set(&mut c.direction, on);
            *shape
        }),
        Edit::ArrowSize(i, v) => card(p, i).is_some_and(|c| {
            set(
                &mut c.arrow_size,
                v.clamp(ARROW_SIZE_RANGE[0], ARROW_SIZE_RANGE[1]),
            )
        }),
        Edit::ArrowSpacing(i, v) => card(p, i).is_some_and(|c| {
            set(
                &mut c.arrow_spacing,
                v.clamp(ARROW_SPACING_RANGE[0], ARROW_SPACING_RANGE[1]),
            )
        }),
        Edit::Colour(i, colour) => card(p, i).is_some_and(|c| set(&mut c.colour, colour)),
        Edit::AddCorner(i) => p.cards.get_mut(i).is_some_and(|c| {
            c.points.push(c.points.last().copied().unwrap_or([0.0; 2]));
            *shape = true;
            true
        }),
        Edit::RemoveCorner(i, at) => p.cards.get_mut(i).is_some_and(|c| {
            let ok = c.points.len() > MIN_CORNERS && at < c.points.len();
            if ok {
                c.points.remove(at);
                *shape = true;
            }
            ok
        }),
        Edit::Enabled(i, on) => card(p, i).is_some_and(|c| set(&mut c.enabled, on)),
        Edit::Name(i, n) => card(p, i).is_some_and(|c| set(&mut c.name, n)),
        Edit::Radius(i, r) => card(p, i)
            .is_some_and(|c| set(&mut c.radius, r.clamp(RADIUS_RANGE[0], RADIUS_RANGE[1]))),
        Edit::Coord(at, v) => card(p, at.card).is_some_and(|c| {
            let target = match at.point {
                None => Some(&mut c.location),
                Some(n) => c.points.get_mut(n),
            };
            target
                .and_then(|pt| pt.get_mut(at.axis))
                .is_some_and(|x| set(x, v))
        }),
        Edit::Lines(i, text) => card(p, i).is_some_and(|c| {
            let lines = text.split('\n').map(str::to_owned).collect();
            set(&mut c.lines, lines)
        }),
        // A polygon's direction rows show only while unfilled.
        Edit::Filled(i, on) => card(p, i).is_some_and(|c| {
            let changed = set(&mut c.filled, on);
            *shape = changed && c.kind == EntryKind::Polygon;
            changed
        }),
        Edit::Thickness(i, t) => card(p, i).is_some_and(|c| {
            set(
                &mut c.thickness,
                t.clamp(THICKNESS_RANGE[0], THICKNESS_RANGE[1]),
            )
        }),
    }
}

/// `*field = value`; whether it changed.
fn set<T: PartialEq>(field: &mut T, value: T) -> bool {
    let changed = *field != value;
    *field = value;
    changed
}

/// Entry `i`.
fn card(p: &mut Playbook, i: usize) -> Option<&mut Card> {
    p.cards.get_mut(i)
}

/// An instruction's text as the box shows it (`Join(lines, "\n")`).
#[must_use]
pub fn lines_text(card: &Card) -> String {
    card.lines.join("\n")
}

/// Whether `kind` has a centre and radius (instructions and circles).
#[must_use]
pub const fn has_location(kind: EntryKind) -> bool {
    matches!(kind, EntryKind::Instruction | EntryKind::Circle)
}
