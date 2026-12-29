//! GWToolbox's playbook editor map without the window
//! (`Windows/Playbooks/PlaybookWindow.cpp` at `048730134`, `PlaybookMap.cpp`):
//! the walkable quads of a map, the view (centre, zoom, rotation), what is
//! under the pointer, and the mouse and keys as edits. The window is
//! `eden_ui::game::playbook_editor`.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `PlaybookMap::BuildGeometry` (every plane's trapezoids, their bounds) | [`MapGeometry`] |
//! | `MapView::ToScreen`, `ToGame`, `FitView`, the resize rescale | [`MapView`] |
//! | `HitDistance`, `CardAt`, `FindCornerHandle`, `MoveCard` | [`hit_distance`], [`card_at`], [`corner_at`], [`move_card`] |
//! | `StartPlot`, `HandlePlotInput`, `FinishPlot` | [`Canvas::start_plot`], [`Plot`] |
//! | `HandleMapInput` (move, pan, zoom, select, rotate, the add menu), Delete | [`Canvas`] |
//!
//! Positions on the map are frame-local, top-down, from the map's top-left.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `Windows/Playbooks/PlaybookWindow.cpp`, `PlaybookMap.cpp` (MIT).

#[cfg(test)]
mod tests;

use eden_assets::map::MapChunks;
use eden_assets::map::path::{PathChunk, Trapezoid};
use eden_store::AssetSource;

use super::{Card, EntryKind};

/// `min_zoom`, `max_zoom`: screen units per game unit.
pub const ZOOM_RANGE: [f32; 2] = [0.002, 8.0];
/// `zoom_step`: per wheel notch.
pub const ZOOM_STEP: f32 = 1.15;
/// `rotate_step`: radians per unit of a right drag.
pub const ROTATE_STEP: f32 = 0.01;
/// `marker_pick_radius`.
pub const PICK_RADIUS: f32 = 10.0;
/// `drag_threshold`: a left press moved this far is a drag, not a click.
pub const DRAG_THRESHOLD: f32 = 4.0;
/// `FitView`'s zoom with no walkable data.
pub const EMPTY_ZOOM: f32 = 0.05;
/// `FitView`'s share of the pane the map fills.
pub const FIT_SHARE: f32 = 0.95;
/// `default_drawing_color` (`IM_COL32(255, 200, 60, 230)`), `0xAARRGGBB`.
pub const DRAWING_COLOUR: u32 = 0xE6FF_C83C;
/// `walkable_tint` (`70, 110, 85, 150`), `0xAARRGGBB`.
pub const WALKABLE_COLOUR: u32 = 0x9646_6E55;
/// The pane's background (`IM_COL32(18, 22, 18, 255)`), RGBA.
pub const BACKGROUND: [u8; 4] = [18, 22, 18, 255];
/// An instruction's marker (`marker_color`), RGBA.
pub const MARKER: [u8; 4] = [255, 200, 60, 230];
/// The open instruction's marker (`selected_color`), RGBA.
pub const MARKER_SELECTED: [u8; 4] = [255, 90, 60, 255];
/// The plot preview (`preview_color`), RGBA.
pub const PREVIEW: [u8; 4] = [255, 255, 255, 220];
/// "No walkable data found for this map" (`IM_COL32(255, 120, 120, 255)`).
pub const NO_WALKABLE: [u8; 4] = [255, 120, 120, 255];
/// `min_polygon_points`.
pub const MIN_POLYGON_POINTS: usize = 3;

/// A map's walkable trapezoids (`PlaybookMap::Geometry`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapGeometry {
    /// Each trapezoid's corners: top-left, top-right, bottom-right,
    /// bottom-left, game units.
    pub quads: Vec<[[f32; 2]; 4]>,
    /// `[x0, y0, x1, y1]` over every corner; `None` with no quads.
    pub bounds: Option<[f32; 4]>,
}

impl MapGeometry {
    /// Every plane's trapezoids, in file order.
    #[must_use]
    pub fn from_path(path: &PathChunk) -> Self {
        Self::from_trapezoids(path.planes.iter().flat_map(|p| &p.trapezoids))
    }

    /// `traps`' quads and bounds.
    pub fn from_trapezoids<'a>(traps: impl IntoIterator<Item = &'a Trapezoid>) -> Self {
        let mut g = Self::default();
        for t in traps {
            let quad = [
                [t.x_top_left, t.y_top],
                [t.x_top_right, t.y_top],
                [t.x_bottom_right, t.y_bottom],
                [t.x_bottom_left, t.y_bottom],
            ];
            for [x, y] in quad {
                let b = g.bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
            g.quads.push(quad);
        }
        g
    }

    /// Map file `file_id`'s geometry out of `source`.
    ///
    /// # Errors
    ///
    /// The file will not read, or holds no `Path` record.
    pub fn load(source: &dyn AssetSource, file_id: u32) -> Result<Self, &'static str> {
        let bytes =
            crate::geometry::fetch(source, file_id).map_err(|_| "the map file will not read")?;
        let chunks = MapChunks::parse(&bytes).map_err(|_| "the map file will not parse")?;
        let path = eden_pathing::navmesh::path_chunk(&chunks).map_err(|_| "no Path record")?;
        Ok(Self::from_path(&path))
    }
}

/// The pane's view (`MapView`): the game point at its middle, its zoom
/// (screen units per game unit), its rotation, its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    /// The game point at the pane's middle.
    pub centre: [f32; 2],
    /// Screen units per game unit.
    pub zoom: f32,
    /// Radians.
    pub rotation: f32,
    /// The pane, screen units.
    pub size: [f32; 2],
}

impl Default for MapView {
    fn default() -> Self {
        Self {
            centre: [0.0; 2],
            zoom: 1.0,
            rotation: 0.0,
            size: [0.0; 2],
        }
    }
}

impl MapView {
    /// `ToScreen`: game y grows up the pane.
    #[must_use]
    pub fn to_screen(&self, p: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.rotation.sin_cos();
        let vx = p[0] - self.centre[0];
        let vy = self.centre[1] - p[1];
        [
            self.size[0].mul_add(0.5, vx.mul_add(cos, -(vy * sin)) * self.zoom),
            self.size[1].mul_add(0.5, vx.mul_add(sin, vy * cos) * self.zoom),
        ]
    }

    /// `ToGame`: the inverse.
    #[must_use]
    pub fn to_game(&self, s: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.rotation.sin_cos();
        let sx = self.size[0].mul_add(-0.5, s[0]) / self.zoom;
        let sy = self.size[1].mul_add(-0.5, s[1]) / self.zoom;
        let vx = sx.mul_add(cos, sy * sin);
        let vy = (-sx).mul_add(sin, sy * cos);
        [self.centre[0] + vx, self.centre[1] - vy]
    }

    /// `FitView`: unrotated, centred on `bounds` at 95% of the pane; with no
    /// walkable data the origin at [`EMPTY_ZOOM`].
    pub fn fit(&mut self, bounds: Option<[f32; 4]>) {
        self.rotation = 0.0;
        let Some([x0, y0, x1, y1]) = bounds else {
            self.centre = [0.0; 2];
            self.zoom = EMPTY_ZOOM;
            return;
        };
        let w = (x1 - x0).max(1.0);
        let h = (y1 - y0).max(1.0);
        self.centre = [f32::midpoint(x0, x1), f32::midpoint(y0, y1)];
        let zoom = (self.size[0] / w).min(self.size[1] / h) * FIT_SHARE;
        self.zoom = zoom.clamp(ZOOM_RANGE[0], ZOOM_RANGE[1]);
    }
}

/// `DistanceToSegment`.
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len_sq = ab[0].mul_add(ab[0], ab[1] * ab[1]);
    let t = if len_sq > 0.0 {
        ((p[0] - a[0]).mul_add(ab[0], (p[1] - a[1]) * ab[1]) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - ab[0].mul_add(t, a[0])).hypot(p[1] - ab[1].mul_add(t, a[1]))
}

/// `PointInPolygon` (even-odd).
fn inside(p: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let mut j = polygon.len().wrapping_sub(1);
    for (i, &a) in polygon.iter().enumerate() {
        let Some(&b) = polygon.get(j) else {
            break;
        };
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// `HitDistance`: how far `mouse` is from `card` on screen, `None` past its
/// reach: an instruction or circle within its radius (at least
/// [`PICK_RADIUS`]), a line within [`PICK_RADIUS`], a polygon inside when
/// filled or within [`PICK_RADIUS`] of an edge (the closing edge only when
/// filled).
#[must_use]
pub fn hit_distance(card: &Card, view: &MapView, mouse: [f32; 2]) -> Option<f32> {
    match card.kind {
        EntryKind::Instruction | EntryKind::Circle => {
            let c = view.to_screen(card.location);
            let d = (c[0] - mouse[0]).hypot(c[1] - mouse[1]);
            (d <= (card.radius * view.zoom).max(PICK_RADIUS)).then_some(d)
        }
        EntryKind::Line => {
            let [a, b] = [card.points.first()?, card.points.get(1)?].map(|&p| view.to_screen(p));
            let d = segment_distance(mouse, a, b);
            (d <= PICK_RADIUS).then_some(d)
        }
        EntryKind::Polygon => {
            let polygon: Vec<[f32; 2]> = card.points.iter().map(|&p| view.to_screen(p)).collect();
            if polygon.len() < MIN_POLYGON_POINTS {
                return None;
            }
            if card.filled && inside(mouse, &polygon) {
                return Some(0.0);
            }
            let edges = if card.filled {
                polygon.len()
            } else {
                polygon.len().saturating_sub(1)
            };
            let d = (0..edges)
                .filter_map(|i| {
                    let a = polygon.get(i)?;
                    let b = polygon.get(i.saturating_add(1)).or(polygon.first())?;
                    Some(segment_distance(mouse, *a, *b))
                })
                .fold(f32::MAX, f32::min);
            (d <= PICK_RADIUS).then_some(d)
        }
    }
}

/// `CardAt`: the nearest entry under `mouse` (the first of equals).
#[must_use]
pub fn card_at(cards: &[Card], view: &MapView, mouse: [f32; 2]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, card) in cards.iter().enumerate() {
        if let Some(d) = hit_distance(card, view, mouse)
            && best.is_none_or(|(_, b)| d < b)
        {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// `FindCornerHandle`: a line's or polygon's corner nearest `mouse` on
/// screen, within [`PICK_RADIUS`] (the last of equals).
#[must_use]
pub fn corner_at(card: &Card, view: &MapView, mouse: [f32; 2]) -> Option<usize> {
    if !matches!(card.kind, EntryKind::Line | EntryKind::Polygon) {
        return None;
    }
    let mut nearest = PICK_RADIUS;
    let mut found = None;
    for (i, &p) in card.points.iter().enumerate() {
        let s = view.to_screen(p);
        let d = (s[0] - mouse[0]).hypot(s[1] - mouse[1]);
        if d <= nearest {
            nearest = d;
            found = Some(i);
        }
    }
    found
}

/// `MoveCard`: a line's or polygon's points, else the location, by `delta`.
pub fn move_card(card: &mut Card, delta: [f32; 2]) {
    let shift = |p: &mut [f32; 2]| {
        p[0] += delta[0];
        p[1] += delta[1];
    };
    match card.kind {
        EntryKind::Line | EntryKind::Polygon => card.points.iter_mut().for_each(shift),
        EntryKind::Instruction | EntryKind::Circle => shift(&mut card.location),
    }
}

/// A drawing being plotted (`plot_kind`, `plot_points`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    /// What it draws: a line, circle or polygon.
    pub kind: EntryKind,
    /// The clicked points, game units.
    pub points: Vec<[f32; 2]>,
}

impl Plot {
    /// A left click at `at` (screen): a polygon of [`MIN_POLYGON_POINTS`]
    /// or more finishes on its first corner; else the point is added, and a
    /// line or circle finishes at its second.
    fn click(&mut self, view: &MapView, at: [f32; 2]) -> Option<Card> {
        let polygon = self.kind == EntryKind::Polygon;
        if polygon
            && self.points.len() >= MIN_POLYGON_POINTS
            && let Some(&first) = self.points.first()
        {
            let f = view.to_screen(first);
            if (f[0] - at[0]).hypot(f[1] - at[1]) <= PICK_RADIUS {
                return Some(self.card());
            }
        }
        self.points.push(view.to_game(at));
        (!polygon && self.points.len() >= 2).then(|| self.card())
    }

    /// `FinishPlot`'s entry: "New line" / "New circle" / "New polygon" in
    /// [`DRAWING_COLOUR`]; a circle's radius the distance between its two
    /// points, at least 1.
    #[must_use]
    pub fn card(&self) -> Card {
        let mut card = Card {
            kind: self.kind,
            colour: DRAWING_COLOUR,
            name: format!("New {}", kind_name(self.kind)),
            ..Card::default()
        };
        match self.kind {
            EntryKind::Circle => {
                if let [a, b, ..] = self.points[..] {
                    card.location = a;
                    card.radius = (b[0] - a[0]).hypot(b[1] - a[1]).max(1.0);
                }
            }
            EntryKind::Line | EntryKind::Polygon => card.points.clone_from(&self.points),
            EntryKind::Instruction => {}
        }
        card
    }
}

/// `KindName`.
#[must_use]
pub const fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Instruction => "entry",
        EntryKind::Line => "line",
        EntryKind::Circle => "circle",
        EntryKind::Polygon => "polygon",
    }
}

/// A mouse button on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapButton {
    /// Left.
    Left,
    /// Middle.
    Middle,
    /// Right.
    Right,
}

/// A key the map takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKey {
    /// Cancels a plot.
    Escape,
    /// Finishes a polygon.
    Enter,
    /// Removes the open entry.
    Delete,
}

/// What the map asks of the editor.
#[derive(Clone, Debug, PartialEq)]
pub enum MapEvent {
    /// A click on an entry opens it.
    Select(usize),
    /// The open entry dragged by a game-unit delta.
    Move(usize, [f32; 2]),
    /// The open line's or polygon's corner dragged to a game point.
    Corner(usize, usize, [f32; 2]),
    /// A right click without a drag: the add menu at this game point and
    /// this screen point.
    Menu([f32; 2], [f32; 2]),
    /// A finished drawing, added and opened.
    Plotted(Card),
    /// Delete: the open entry removed.
    Remove(usize),
}

/// The map's input state (`Editor`'s map members and `HandleMapInput`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Canvas {
    /// The view.
    pub view: MapView,
    /// `view_fitted`.
    pub fitted: bool,
    /// The drawing being plotted.
    pub plot: Option<Plot>,
    /// The pointer over the map.
    pub pointer: Option<[f32; 2]>,
    /// Left, middle, right held.
    held: [bool; 3],
    /// Where the left press began.
    press: [f32; 2],
    /// The pointer at the last event.
    last: [f32; 2],
    /// `map_dragged`.
    dragged: bool,
    /// `right_dragged`.
    right_dragged: bool,
    /// `moving_card`, `move_last_pointer`.
    moving: Option<(usize, [f32; 2])>,
    /// `moving_point`: the corner of `moving` being dragged.
    moving_point: Option<usize>,
}

impl Canvas {
    /// `DrawMap`'s pane size: a fitted view keeps its scale with the pane
    /// (the smaller ratio); an unfitted one is fitted to `bounds`.
    pub fn resize(&mut self, size: [f32; 2], bounds: Option<[f32; 4]>) {
        let old = self.view.size;
        if self.fitted && old[0] > 0.0 && old[1] > 0.0 {
            let k = (size[0] / old[0]).min(size[1] / old[1]);
            self.view.zoom = (self.view.zoom * k).clamp(ZOOM_RANGE[0], ZOOM_RANGE[1]);
        }
        self.view.size = size;
        if !self.fitted {
            self.fit(bounds);
        }
    }

    /// `FitView` (also "Reset zoom and rotation").
    pub fn fit(&mut self, bounds: Option<[f32; 4]>) {
        self.fitted = true;
        self.view.fit(bounds);
    }

    /// A new map: the view is fitted again at the next [`Self::resize`].
    pub fn unfit(&mut self) {
        self.fitted = false;
    }

    /// `StartPlot`.
    pub fn start_plot(&mut self, kind: EntryKind) {
        self.moving = None;
        self.plot = Some(Plot {
            kind,
            points: Vec::new(),
        });
    }

    /// The entries changed: a drag on an entry that is gone ends.
    pub fn sync(&mut self, cards: usize) {
        if self.moving.is_some_and(|(i, _)| i >= cards) {
            self.moving = None;
        }
    }

    /// A press at `at`.
    pub fn down(
        &mut self,
        button: MapButton,
        at: [f32; 2],
        cards: &[Card],
        selected: Option<usize>,
    ) -> Option<MapEvent> {
        self.pointer = Some(at);
        self.last = at;
        if let Some(plot) = self.plot.as_mut() {
            return match button {
                MapButton::Right => {
                    self.plot = None;
                    None
                }
                MapButton::Left => {
                    let card = plot.click(&self.view, at)?;
                    self.plot = None;
                    Some(MapEvent::Plotted(card))
                }
                MapButton::Middle => None,
            };
        }
        match button {
            MapButton::Left => {
                self.held[0] = true;
                self.dragged = false;
                self.press = at;
                // A selected line's or polygon's corner handle first, then its body.
                self.moving_point = selected
                    .and_then(|i| cards.get(i))
                    .and_then(|c| corner_at(c, &self.view, at));
                if self.moving_point.is_some()
                    || (selected.is_some() && card_at(cards, &self.view, at) == selected)
                {
                    self.moving = selected.map(|i| (i, self.view.to_game(at)));
                }
            }
            MapButton::Middle => {
                self.held[1] = true;
                self.dragged = false;
            }
            MapButton::Right => {
                self.held[2] = true;
                self.right_dragged = false;
            }
        }
        None
    }

    /// The pointer moved to `at`: the open entry dragged, the map panned
    /// (left or middle), turned (right).
    pub fn moved(&mut self, at: [f32; 2]) -> Option<MapEvent> {
        let before = self.last;
        self.last = at;
        self.pointer = Some(at);
        if self.plot.is_some() {
            return None;
        }
        let mut out = None;
        if self.held[0] && (at[0] - self.press[0]).hypot(at[1] - self.press[1]) > DRAG_THRESHOLD {
            self.dragged = true;
        }
        if let Some((i, last)) = self.moving
            && self.held[0]
        {
            self.dragged = true;
            let now = self.view.to_game(at);
            self.moving = Some((i, now));
            out = Some(match self.moving_point {
                Some(n) => MapEvent::Corner(i, n, now),
                None => MapEvent::Move(i, [now[0] - last[0], now[1] - last[1]]),
            });
        } else if self.held[0] || self.held[1] {
            let now = self.view.to_game(at);
            let was = self.view.to_game(before);
            self.view.centre[0] -= now[0] - was[0];
            self.view.centre[1] -= now[1] - was[1];
        }
        let dx = at[0] - before[0];
        if self.held[2] && dx != 0.0 {
            self.view.rotation += dx * ROTATE_STEP;
            self.right_dragged = true;
        }
        out
    }

    /// A release at `at`: a left click that did not drag opens the entry
    /// under it; a right click that did not turn the map opens the menu.
    pub fn up(&mut self, button: MapButton, at: [f32; 2], cards: &[Card]) -> Option<MapEvent> {
        self.pointer = Some(at);
        match button {
            MapButton::Left => {
                let was = std::mem::replace(&mut self.held[0], false);
                self.moving = None;
                (was && !self.dragged)
                    .then(|| card_at(cards, &self.view, at))
                    .flatten()
                    .map(MapEvent::Select)
            }
            MapButton::Middle => {
                self.held[1] = false;
                None
            }
            MapButton::Right => {
                let was = std::mem::replace(&mut self.held[2], false);
                (was && !self.right_dragged && self.plot.is_none())
                    .then(|| MapEvent::Menu(self.view.to_game(at), at))
            }
        }
    }

    /// The wheel, `notches` up: zoom by [`ZOOM_STEP`] each (none while
    /// plotting).
    pub fn wheel(&mut self, notches: f32) {
        if self.plot.is_none() {
            let zoom = self.view.zoom * ZOOM_STEP.powf(notches);
            self.view.zoom = zoom.clamp(ZOOM_RANGE[0], ZOOM_RANGE[1]);
        }
    }

    /// A key; `None` and `false` when the map does not take it.
    pub fn key(&mut self, key: MapKey, selected: Option<usize>) -> (bool, Option<MapEvent>) {
        match (key, self.plot.as_ref()) {
            (MapKey::Escape, Some(_)) => {
                self.plot = None;
                (true, None)
            }
            (MapKey::Enter, Some(p))
                if p.kind == EntryKind::Polygon && p.points.len() >= MIN_POLYGON_POINTS =>
            {
                let card = p.card();
                self.plot = None;
                (true, Some(MapEvent::Plotted(card)))
            }
            (MapKey::Delete, None) => match selected {
                Some(i) => {
                    self.moving = None;
                    (true, Some(MapEvent::Remove(i)))
                }
                None => (false, None),
            },
            _ => (false, None),
        }
    }

    /// The entry the tooltip names: under the pointer, not while plotting
    /// or dragging the map.
    #[must_use]
    pub fn hovered(&self, cards: &[Card]) -> Option<usize> {
        if self.plot.is_some() || (self.held[0] && self.dragged) || self.held[1] {
            return None;
        }
        card_at(cards, &self.view, self.pointer?)
    }
}
