//! GWToolbox's Playbooks: per-map guides, one JSON file per map
//! (`Windows/Playbooks/PlaybookFile.{h,cpp}` at `048730134`): instructions
//! (a name and text lines tied to a circle) and drawings (line, circle,
//! polygon). This module is the model, the file (read, write, the folder's
//! library, titles and renames) and the rules that pick what shows
//! (`PlaybooksWindow.cpp` `FindPlaybooks` 58-103, `PlaybookWidget.cpp`
//! `ValidCards` / `CycleSelection` 47-80). No UI.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `Playbook`, `Card`, `EntryKind`, `Point` | [`Playbook`], [`Card`], [`EntryKind`] |
//! | `ParsePlaybook` (glaze, unknown keys ignored; format, version, map and team checks) | [`parse`] |
//! | `WritePlaybook` (glaze, prettified) | [`to_json`] |
//! | `ListFiles`, `Library` (by `order`, then file name), `Load`, `Save`, `Delete`, `Rename` | [`list_files`], [`library`], [`load`], [`save`], [`delete`], [`rename`] |
//! | `FileStemFor`, `TitleProblem`, `NewPlaybook` | [`file_stem_for`], [`title_problem`], [`new_playbook`] |
//! | `FindPlaybooks` (explorable, enabled, map, team size, profession, skills) | [`applies`], [`applicable`] |
//! | `ValidCards` (enabled instructions in range, nearest first), `CycleSelection` | [`in_range`], [`cycle`] |
//! | `IsDrawn`, `PlaybookGeometry` (outline, arrows) | [`geometry`] |
//! | `DrawCard` (the map overlays), `AddCardToWorld` (the ground) | [`drawings`], [`ground`] |
//!
//! A member of the wrong type keeps its default, as `qol::playstyle` reads
//! glaze files (glaze itself would refuse the file). The colour is
//! `Colors::SettingColor`'s `"0x%X"` string, read as `strtoul(…, 16)`
//! ([`crate::maps::shapes::parse_colour`]).
//!
//! Source: schema and rules transcribed from GWToolbox++
//! `Windows/Playbooks/PlaybookFile.{h,cpp}`, `Windows/PlaybooksWindow.cpp`,
//! `Widgets/PlaybookWidget.cpp`.

pub mod editor;
pub mod geometry;
pub mod map_view;
#[cfg(test)]
mod tests;

use std::path::Path;

use crate::maps::ground_shapes::GroundShape;
use crate::maps::overlay::{OverlayPrim, Polygon, Polyline, Ring, Space};

use super::builds::json::{self, Value};
use super::builds::save::{Out, text};

/// `format_name`.
pub const FORMAT: &str = "gwtoolbox.playbook";
/// `format_version`.
pub const VERSION: u32 = 1;
/// `max_team_players`.
pub const MAX_TEAM_PLAYERS: u32 = 12;
/// `GW::Constants::Range::Earshot`: a card's radius by default.
pub const EARSHOT: f32 = 1012.0;
/// `Card::thickness`'s default, game units.
pub const THICKNESS: u32 = 5;
/// `Card::color`'s default, `0xAARRGGBB`.
pub const WHITE: u32 = 0xFFFF_FFFF;
/// The folder under the settings folder (`FolderPath`).
pub const FOLDER: &str = "playbook";
/// A file name's forbidden characters (`FileStemFor`, `Rename`).
const FORBIDDEN: &str = "\\/:*?\"<>|";

/// `EntryKind`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntryKind {
    /// Text shown while standing in its circle.
    #[default]
    Instruction,
    /// Two points.
    Line,
    /// `location` and `radius`.
    Circle,
    /// Three or more points.
    Polygon,
}

impl EntryKind {
    const NAMES: [(Self, &'static str); 4] = [
        (Self::Instruction, "instruction"),
        (Self::Line, "line"),
        (Self::Circle, "circle"),
        (Self::Polygon, "polygon"),
    ];

    /// Its name in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(k, _)| *k == self)
            .map_or("instruction", |(_, n)| n)
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(k, _)| *k)
    }
}

/// `Card`: one entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// `name`.
    pub name: String,
    /// `enabled`.
    pub enabled: bool,
    /// `draw`: drawn on the maps; absent: [`geometry::is_drawn`]'s default.
    pub draw: Option<bool>,
    /// `kind`.
    pub kind: EntryKind,
    /// `location`, game units: an instruction's or a circle's centre.
    pub location: [f32; 2],
    /// `radius`, game units.
    pub radius: f32,
    /// `thickness`, game units.
    pub thickness: u32,
    /// `points`: a line's two, a polygon's corners.
    pub points: Vec<[f32; 2]>,
    /// `filled`.
    pub filled: bool,
    /// `direction`: an unfilled line or polygon draws arrows.
    pub direction: bool,
    /// `arrow_size`, game units (0: [`geometry::ARROW_PER_THICKNESS`] times
    /// the thickness).
    pub arrow_size: f32,
    /// `arrow_spacing`, game units (0: one arrow per segment).
    pub arrow_spacing: f32,
    /// `color`, `0xAARRGGBB`.
    pub colour: u32,
    /// `lines`: the instruction's text, one per line.
    pub lines: Vec<String>,
}

impl Default for Card {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            draw: None,
            kind: EntryKind::Instruction,
            location: [0.0; 2],
            radius: EARSHOT,
            thickness: THICKNESS,
            points: Vec::new(),
            filled: false,
            direction: false,
            arrow_size: 0.0,
            arrow_spacing: 0.0,
            colour: WHITE,
            lines: Vec::new(),
        }
    }
}

/// `Playbook`: one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Playbook {
    /// `format`.
    pub format: String,
    /// `version`.
    pub version: u32,
    /// `order`: lower first.
    pub order: u32,
    /// `enabled`.
    pub enabled: bool,
    /// `map_id`.
    pub map_id: u32,
    /// `min_team_size`, players.
    pub min_team: u32,
    /// `max_team_size`, players.
    pub max_team: u32,
    /// `title`: the file's stem.
    pub title: String,
    /// `author`.
    pub author: String,
    /// `professions` (`Profession` ids; empty: any).
    pub professions: Vec<u32>,
    /// `include_skills` (empty: no limit).
    pub include_skills: Vec<u32>,
    /// `exclude_skills`.
    pub exclude_skills: Vec<u32>,
    /// `cards`.
    pub cards: Vec<Card>,
}

impl Default for Playbook {
    fn default() -> Self {
        Self {
            format: String::new(),
            version: 0,
            order: 0,
            enabled: true,
            map_id: 0,
            min_team: 1,
            max_team: MAX_TEAM_PLAYERS,
            title: String::new(),
            author: String::new(),
            professions: Vec::new(),
            include_skills: Vec::new(),
            exclude_skills: Vec::new(),
            cards: Vec::new(),
        }
    }
}

/// Why a playbook file was refused (`ParsePlaybook`'s errors).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlaybookError {
    /// Not JSON.
    #[error("not JSON: {0}")]
    Json(#[from] json::JsonError),
    /// Another format or version.
    #[error("not a playbook file this version understands")]
    Format,
    /// `map_id` 0.
    #[error("playbook has no map_id")]
    NoMap,
    /// Team sizes outside 1..=12 or reversed.
    #[error("playbook team size must be between 1 and 12, with the minimum not above the maximum")]
    TeamSize,
    /// The file could not be read or written.
    #[error("{0}")]
    Io(String),
}

#[allow(clippy::cast_possible_truncation, reason = "glaze reads a float")]
fn num(v: Option<&Value>) -> Option<f32> {
    match v {
        Some(Value::Number(n)) => Some(*n as f32).filter(|x| x.is_finite()),
        _ => None,
    }
}

fn u32_of(v: Option<&Value>, default: u32) -> u32 {
    v.and_then(Value::as_u32).unwrap_or(default)
}

fn bool_of(v: Option<&Value>, default: bool) -> bool {
    v.and_then(Value::as_bool).unwrap_or(default)
}

fn str_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn point(v: &Value) -> [f32; 2] {
    [
        num(v.get("x")).unwrap_or(0.0),
        num(v.get("y")).unwrap_or(0.0),
    ]
}

fn ids(v: Option<&Value>) -> Vec<u32> {
    v.map_or_default(Value::items)
        .iter()
        .filter_map(Value::as_u32)
        .collect()
}

fn card(v: &Value) -> Card {
    let d = Card::default();
    Card {
        name: str_of(v.get("name")),
        enabled: bool_of(v.get("enabled"), d.enabled),
        draw: v.get("draw").and_then(Value::as_bool),
        kind: v
            .get("kind")
            .and_then(Value::as_str)
            .and_then(EntryKind::from_name)
            .unwrap_or(d.kind),
        location: v.get("location").map_or(d.location, point),
        radius: num(v.get("radius")).unwrap_or(d.radius),
        thickness: u32_of(v.get("thickness"), d.thickness),
        points: v
            .get("points")
            .map_or_default(Value::items)
            .iter()
            .map(point)
            .collect(),
        filled: bool_of(v.get("filled"), d.filled),
        direction: bool_of(v.get("direction"), d.direction),
        arrow_size: num(v.get("arrow_size")).unwrap_or(d.arrow_size),
        arrow_spacing: num(v.get("arrow_spacing")).unwrap_or(d.arrow_spacing),
        colour: crate::maps::shapes::parse_colour(v.get("color"), d.colour),
        lines: v
            .get("lines")
            .map_or_default(Value::items)
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    }
}

/// `ParsePlaybook`: a file's playbook, checked.
///
/// # Errors
/// Not JSON, another format or version, no map, bad team sizes.
pub fn parse(text: &str) -> Result<Playbook, PlaybookError> {
    let root = json::parse(text)?;
    let d = Playbook::default();
    let p = Playbook {
        format: str_of(root.get("format")),
        version: u32_of(root.get("version"), d.version),
        order: u32_of(root.get("order"), d.order),
        enabled: bool_of(root.get("enabled"), d.enabled),
        map_id: u32_of(root.get("map_id"), d.map_id),
        min_team: u32_of(root.get("min_team_size"), d.min_team),
        max_team: u32_of(root.get("max_team_size"), d.max_team),
        title: str_of(root.get("title")),
        author: str_of(root.get("author")),
        professions: ids(root.get("professions")),
        include_skills: ids(root.get("include_skills")),
        exclude_skills: ids(root.get("exclude_skills")),
        cards: root
            .get("cards")
            .map_or_default(Value::items)
            .iter()
            .map(card)
            .collect(),
    };
    if p.format != FORMAT || p.version != VERSION {
        return Err(PlaybookError::Format);
    }
    if p.map_id == 0 {
        return Err(PlaybookError::NoMap);
    }
    if p.min_team < 1 || p.max_team > MAX_TEAM_PLAYERS || p.min_team > p.max_team {
        return Err(PlaybookError::TeamSize);
    }
    Ok(p)
}

/// A point's `{x, y}`, its numbers already formatted.
fn xy(q: &[String; 2]) -> Out<'_> {
    let [x, y] = q;
    Out::Object(vec![("x", Out::Raw(x)), ("y", Out::Raw(y))])
}

/// `WritePlaybook`: glaze's prettified writer, every member in the struct's
/// order, the colour as `"0x%X"`.
#[must_use]
pub fn to_json(p: &Playbook) -> String {
    let fmt = |x: f32| format!("{x}");
    let point_text: Vec<Vec<[String; 2]>> = p
        .cards
        .iter()
        .map(|c| c.points.iter().map(|q| [fmt(q[0]), fmt(q[1])]).collect())
        .collect();
    let card_text: Vec<[String; 6]> = p
        .cards
        .iter()
        .map(|c| {
            [
                fmt(c.location[0]),
                fmt(c.location[1]),
                fmt(c.radius),
                format!("0x{:X}", c.colour),
                fmt(c.arrow_size),
                fmt(c.arrow_spacing),
            ]
        })
        .collect();
    let nums = |v: &[u32]| Out::Array(v.iter().map(|&n| Out::Num(u64::from(n))).collect());
    let cards = p
        .cards
        .iter()
        .zip(&card_text)
        .zip(&point_text)
        .map(|((c, t), pts)| {
            let mut members = vec![
                ("name", Out::Str(&c.name)),
                ("enabled", Out::Bool(c.enabled)),
            ];
            // glaze leaves an empty `std::optional` out.
            members.extend(c.draw.map(|d| ("draw", Out::Bool(d))));
            members.extend([
                ("kind", Out::Str(c.kind.name())),
                (
                    "location",
                    Out::Object(vec![("x", Out::Raw(&t[0])), ("y", Out::Raw(&t[1]))]),
                ),
                ("radius", Out::Raw(&t[2])),
                ("thickness", Out::Num(u64::from(c.thickness))),
                ("points", Out::Array(pts.iter().map(xy).collect())),
                ("filled", Out::Bool(c.filled)),
                ("direction", Out::Bool(c.direction)),
                ("arrow_size", Out::Raw(&t[4])),
                ("arrow_spacing", Out::Raw(&t[5])),
                ("color", Out::Str(&t[3])),
                (
                    "lines",
                    Out::Array(c.lines.iter().map(|l| Out::Str(l)).collect()),
                ),
            ]);
            Out::Object(members)
        })
        .collect();
    text(&Out::Object(vec![
        ("format", Out::Str(&p.format)),
        ("version", Out::Num(u64::from(p.version))),
        ("order", Out::Num(u64::from(p.order))),
        ("enabled", Out::Bool(p.enabled)),
        ("map_id", Out::Num(u64::from(p.map_id))),
        ("min_team_size", Out::Num(u64::from(p.min_team))),
        ("max_team_size", Out::Num(u64::from(p.max_team))),
        ("title", Out::Str(&p.title)),
        ("author", Out::Str(&p.author)),
        ("professions", nums(&p.professions)),
        ("include_skills", nums(&p.include_skills)),
        ("exclude_skills", nums(&p.exclude_skills)),
        ("cards", Out::Array(cards)),
    ]))
}

/// One file of the library (`Entry`).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The file's name, `<stem>.json`.
    pub file_name: String,
    /// Its playbook.
    pub playbook: Playbook,
}

/// `ListFiles`: the folder's `.json` files, sorted by name.
#[must_use]
pub fn list_files(folder: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| Path::new(n).extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
}

/// `Load`.
///
/// # Errors
/// The file cannot be read, or [`parse`] refuses it.
pub fn load(folder: &Path, file_name: &str) -> Result<Playbook, PlaybookError> {
    let text = std::fs::read_to_string(folder.join(file_name))
        .map_err(|_| PlaybookError::Io(format!("Could not open {file_name}")))?;
    parse(&text)
}

/// `Save`: [`to_json`] into the file (the folder made if missing).
///
/// # Errors
/// The file cannot be written.
pub fn save(folder: &Path, file_name: &str, p: &Playbook) -> Result<(), PlaybookError> {
    crate::setup::settings::write_atomic(&folder.join(file_name), to_json(p).as_bytes())
        .map_err(|_| PlaybookError::Io(format!("Could not write {file_name}")))
}

/// `Delete`.
///
/// # Errors
/// The file cannot be removed.
pub fn delete(folder: &Path, file_name: &str) -> Result<(), PlaybookError> {
    std::fs::remove_file(folder.join(file_name))
        .map_err(|_| PlaybookError::Io(format!("Could not delete {file_name}")))
}

/// `Library`: every file that loads, by `order`, then file name; the ones
/// that do not are returned beside it (`Log::Error`'s lines).
#[must_use]
pub fn library(folder: &Path) -> (Vec<Entry>, Vec<(String, PlaybookError)>) {
    let mut entries = Vec::new();
    let mut refused = Vec::new();
    for file_name in list_files(folder) {
        match load(folder, &file_name) {
            Ok(playbook) => entries.push(Entry {
                file_name,
                playbook,
            }),
            Err(e) => refused.push((file_name, e)),
        }
    }
    entries.sort_by(|a, b| (a.playbook.order, &a.file_name).cmp(&(b.playbook.order, &b.file_name)));
    (entries, refused)
}

/// `FileStemFor`: the title with each forbidden character as `-`, spaces
/// trimmed at both ends (empty: no stem).
#[must_use]
pub fn file_stem_for(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| if FORBIDDEN.contains(c) { '-' } else { c })
        .collect();
    stem.trim_matches(' ').to_owned()
}

/// Why `title` cannot be `own_file_name`'s (`TitleProblem`): empty, another
/// playbook's title (case folded), or another file's name
/// (`exists(file_name)`); `None` when it can.
#[must_use]
pub fn title_problem(
    title: &str,
    own_file_name: &str,
    library: &[Entry],
    exists: impl Fn(&str) -> bool,
) -> Option<String> {
    let stem = file_stem_for(title);
    if stem.is_empty() {
        return Some("Give the playbook a title".to_owned());
    }
    let key = stem.to_lowercase();
    if library.iter().any(|e| {
        e.file_name != own_file_name && file_stem_for(&e.playbook.title).to_lowercase() == key
    }) {
        return Some(format!("Another playbook is already called {stem}"));
    }
    let file_name = format!("{stem}.json");
    if file_name != own_file_name && exists(&file_name) {
        return Some(format!("A file called {file_name} already exists"));
    }
    None
}

/// `NewPlaybook`: for `map_id`, last in order, titled "New playbook" (or
/// "New playbook (n)", the first free).
#[must_use]
pub fn new_playbook(map_id: u32, library: &[Entry], exists: impl Fn(&str) -> bool) -> Playbook {
    Playbook {
        format: FORMAT.to_owned(),
        version: VERSION,
        order: u32::try_from(library.len()).unwrap_or(u32::MAX),
        map_id,
        title: free_title(NEW_TITLE, "", library, exists),
        ..Playbook::default()
    }
}

/// A new playbook's title (`NewPlaybook`).
const NEW_TITLE: &str = "New playbook";

/// `title`, or "`title` (n)" with the first n from 2 that is free for
/// `own_file_name` ([`title_problem`]). A title with no stem becomes the
/// file's own name, a new one's "New playbook".
fn free_title(
    title: &str,
    own_file_name: &str,
    library: &[Entry],
    exists: impl Fn(&str) -> bool,
) -> String {
    let base = if file_stem_for(title).is_empty() {
        own_file_name
            .strip_suffix(".json")
            .filter(|stem| !file_stem_for(stem).is_empty())
            .unwrap_or(NEW_TITLE)
    } else {
        title
    };
    let mut free = base.to_owned();
    let mut n = 2_u32;
    while title_problem(&free, own_file_name, library, &exists).is_some() {
        free = format!("{base} ({n})");
        n = n.saturating_add(1);
    }
    free
}

/// `Rename`: `file_name` to `<new_stem>.json`; returns the new name.
///
/// # Errors
/// An empty stem or one with a forbidden character, a file of that name,
/// or the rename failing.
pub fn rename(folder: &Path, file_name: &str, new_stem: &str) -> Result<String, PlaybookError> {
    if new_stem.trim_matches(' ').is_empty() || new_stem.contains(|c| FORBIDDEN.contains(c)) {
        return Err(PlaybookError::Io(
            "A playbook name cannot be empty or contain \\ / : * ? \" < > |".to_owned(),
        ));
    }
    let new_name = format!("{new_stem}.json");
    if new_name == file_name {
        return Ok(new_name);
    }
    if folder.join(&new_name).exists() {
        return Err(PlaybookError::Io(format!(
            "A playbook named {new_stem} already exists"
        )));
    }
    std::fs::rename(folder.join(file_name), folder.join(&new_name))
        .map_err(|_| PlaybookError::Io(format!("Could not rename {file_name}")))?;
    Ok(new_name)
}

/// What [`applies`] reads of the player and the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here<'a> {
    /// The map id.
    pub map_id: u32,
    /// An explorable area (playbooks apply only there).
    pub explorable: bool,
    /// `GetPartyPlayerCount`: the party's players.
    pub players: u32,
    /// The primary profession.
    pub primary: u32,
    /// The skill bar's skills.
    pub skills: &'a [u32],
}

/// `FindPlaybooks`' test for one playbook: enabled, its map, an explorable
/// area, the players in its range, the primary among its professions (none:
/// any), one of its include skills on the bar (none: no limit) and none of
/// its exclude skills.
#[must_use]
pub fn applies(p: &Playbook, here: &Here<'_>) -> bool {
    p.enabled && here.explorable && matches(p, here).iter().all(|&m| m)
}

/// The Playbooks window's green cells (`MarkIfMatches`): the map, the team
/// size, the professions and the skills match `here`.
#[must_use]
pub fn matches(p: &Playbook, here: &Here<'_>) -> [bool; 4] {
    let on_bar = |skills: &[u32]| skills.iter().any(|s| here.skills.contains(s));
    [
        p.map_id == here.map_id,
        (p.min_team..=p.max_team).contains(&here.players),
        p.professions.is_empty() || p.professions.contains(&here.primary),
        (p.include_skills.is_empty() || on_bar(&p.include_skills)) && !on_bar(&p.exclude_skills),
    ]
}

/// The library's playbooks that apply, in library order.
#[must_use]
pub fn applicable<'a>(library: &'a [Entry], here: &Here<'_>) -> Vec<&'a Entry> {
    library
        .iter()
        .filter(|e| applies(&e.playbook, here))
        .collect()
}

/// A card in range: its file, its index and its squared distance.
#[derive(Clone, Debug, PartialEq)]
pub struct InRange<'a> {
    /// The playbook's file.
    pub file_name: &'a str,
    /// The card's index in it.
    pub index: usize,
    /// Squared distance from the player, game units.
    pub square_distance: f32,
}

/// `ValidCards`: every enabled instruction of `applicable` whose circle holds
/// `position`, nearest first (ties in file then card order).
#[must_use]
pub fn in_range<'a>(applicable: &[&'a Entry], position: [f32; 2]) -> Vec<InRange<'a>> {
    let mut out = Vec::new();
    for e in applicable {
        for (index, c) in e.playbook.cards.iter().enumerate() {
            if !c.enabled || c.kind != EntryKind::Instruction {
                continue;
            }
            let (dx, dy) = (position[0] - c.location[0], position[1] - c.location[1]);
            let d = dx * dx + dy * dy;
            if d > c.radius * c.radius {
                continue;
            }
            out.push(InRange {
                file_name: &e.file_name,
                index,
                square_distance: d,
            });
        }
    }
    out.sort_by(|a, b| a.square_distance.total_cmp(&b.square_distance));
    out
}

/// `SelectedPosition`: where the selected card (`(file, index)`) is in
/// `valid`, else 0 (the nearest).
#[must_use]
pub fn selected_position(valid: &[InRange<'_>], selected: Option<(&str, usize)>) -> usize {
    valid
        .iter()
        .position(|v| selected == Some((v.file_name, v.index)))
        .unwrap_or(0)
}

/// `CycleSelection`: the card after (`forward`) or before the selected one,
/// wrapping; `None` with nothing in range.
#[must_use]
pub fn cycle<'a>(
    valid: &[InRange<'a>],
    selected: Option<(&str, usize)>,
    forward: bool,
) -> Option<(&'a str, usize)> {
    let count = valid.len();
    if count == 0 {
        return None;
    }
    let at = selected_position(valid, selected);
    let next = if forward {
        at.saturating_add(1)
    } else {
        at.saturating_add(count).saturating_sub(1)
    }
    .checked_rem(count)
    .unwrap_or(0);
    valid.get(next).map(|v| (v.file_name, v.index))
}

/// The map overlays' primitives of `applicable`'s enabled, drawn entries
/// (`DrawOverlay` → `DrawCard` → `BuildCardTriangles`): a line its two first
/// points, a circle or instruction a ring, a polygon of three or more
/// corners (closed and filled when filled, else an open path); each as wide
/// as its card's thickness, game units (a surface draws it at least a pixel
/// wide), filled as the card says (a line never); then its direction arrows
/// ([`geometry::arrows`]) as filled triangles without an outline.
#[must_use]
pub fn drawings(applicable: &[&Entry]) -> Vec<OverlayPrim> {
    let mut out = Vec::new();
    for c in applicable
        .iter()
        .flat_map(|e| &e.playbook.cards)
        .filter(|c| c.enabled && geometry::is_drawn(c))
    {
        #[allow(clippy::cast_precision_loss, reason = "a thickness of a few hundred")]
        let width = crate::maps::line_width::LineWidth::gwinches(c.thickness as f32);
        match c.kind {
            EntryKind::Line => {
                if let [a, b, ..] = c.points[..] {
                    out.push(OverlayPrim::Polyline(Polyline {
                        points: vec![a, b],
                        planes: Vec::new(),
                        space: Space::Game,
                        width,
                        rgba: c.colour,
                    }));
                }
            }
            EntryKind::Circle | EntryKind::Instruction => out.push(OverlayPrim::Ring(Ring {
                centre: c.location,
                radius: c.radius,
                width,
                rgba: c.colour,
                filled: c.filled,
            })),
            EntryKind::Polygon if c.points.len() < 3 => {}
            EntryKind::Polygon if c.filled => out.push(OverlayPrim::Polygon(Polygon {
                points: c.points.clone(),
                width: Some(width),
                rgba: c.colour,
                filled: true,
            })),
            EntryKind::Polygon => out.push(OverlayPrim::Polyline(Polyline {
                points: c.points.clone(),
                planes: Vec::new(),
                space: Space::Game,
                width,
                rgba: c.colour,
            })),
        }
        out.extend(geometry::arrows(c).into_iter().map(|t| {
            OverlayPrim::Polygon(Polygon {
                points: t.to_vec(),
                width: None,
                rgba: c.colour,
                filled: true,
            })
        }));
    }
    out
}

/// The ground's shapes of `drawings` (`AddCardToWorld`): a filled area
/// first, then each outline as a strip as wide as its card is thick, game
/// units.
#[must_use]
pub fn ground(drawings: &[OverlayPrim]) -> Vec<GroundShape> {
    let mut out = Vec::new();
    for d in drawings {
        if let Some((points, argb)) = d.fill() {
            out.push(GroundShape {
                points,
                argb,
                filled: true,
                width: None,
            });
        }
        if let Some(line) = d.outline() {
            out.push(GroundShape {
                points: line.points.clone(),
                argb: line.rgba,
                filled: false,
                width: line.width.in_gwinches.then_some(line.width.value),
            });
        }
    }
    out
}
