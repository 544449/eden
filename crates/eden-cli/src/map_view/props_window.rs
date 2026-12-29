//! The explorer's Props window.
//!
//! - **The shown map's props**, grouped by model file id (hex and decimal,
//!   instance count, posed / static, the no-sun flag), each expandable to its
//!   instances (prop index, position, tag). The list comes from
//!   [`eden_client::props::index`]'s read of the shown map, on a worker: the
//!   frame never reads the map file.
//! - **Click** an instance: select it and focus the camera on it. Click a
//!   model row: cycle its instances the same way. A selection made in the
//!   view expands its model and scrolls to its row.
//! - **Search** ([`Query`]): a model id in decimal or `0x` hex, matched as a
//!   prefix as you type; `#N` finds prop index N; `tN` / `t0xN` finds tag N.
//! - **Find on other maps**: the all-maps index ([`MapLoader::prop_index`]),
//!   started on the first use and kept for the window's life (no disk cache).
//!   The maps holding the model stream in with a progress line; a click opens
//!   the map and selects and focuses the model's first instance.
//!
//! Selection and focus are `MapView::select_prop`'s; this file only asks for
//! them.
//!
//! The client has no prop list.
//!
//! [`MapLoader::prop_index`]: eden_client::map_content::geometry::MapLoader::prop_index

use std::collections::BTreeSet;
use std::fmt::Write as _;

use eden_client::props::index::{MapPlacement, PropIndexBuild};

use super::list::MapList;

#[cfg(test)]
mod tests;

/// The window's title.
const TITLE: &str = "Props";
/// The window's starting width, points.
const WIDTH: f32 = 340.0;
/// The props list's height, points: the rest of the window is the other-maps
/// list.
const LIST_HEIGHT: f32 = 320.0;
/// The other-maps list's height, points.
const MAPS_HEIGHT: f32 = 180.0;
/// How often a frame looks at a running read.
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// What the search box asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Query {
    /// Nothing typed: every model.
    All,
    /// Decimal digits: the models whose decimal id starts with them.
    Decimal(String),
    /// `0x` then hex digits (lowercase): the models whose hex id starts with
    /// them.
    Hex(String),
    /// `#N`: the instance with prop index N.
    Instance(usize),
    /// `tN` or `t0xN`: the instances tagged N.
    Tag(u16),
    /// Anything else: nothing matches, and the box says so.
    Invalid,
}

impl Query {
    /// Parses the search box.
    pub(super) fn parse(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::All;
        }
        if let Some(rest) = text.strip_prefix('#') {
            return rest.trim().parse().map_or(Self::Invalid, Self::Instance);
        }
        if let Some(rest) = text.strip_prefix('t').or_else(|| text.strip_prefix('T')) {
            let rest = rest.trim();
            let parsed = match rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
                Some(hex) => u16::from_str_radix(hex, 16),
                None => rest.parse(),
            };
            return parsed.map_or(Self::Invalid, Self::Tag);
        }
        if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            return if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Self::Hex(hex.to_ascii_lowercase())
            } else if hex.is_empty() {
                Self::All
            } else {
                Self::Invalid
            };
        }
        if text.chars().all(|c| c.is_ascii_digit()) {
            return Self::Decimal(text.to_owned());
        }
        Self::Invalid
    }

    /// The whole model id typed, for "find on other maps": a decimal or hex
    /// query that parses as a `u32`.
    pub(super) fn model_id(&self) -> Option<u32> {
        match self {
            Self::Decimal(digits) => digits.parse().ok(),
            Self::Hex(digits) => u32::from_str_radix(digits, 16).ok(),
            _ => None,
        }
    }

    /// Whether it names instances: their models are listed open.
    fn opens(&self) -> bool {
        matches!(self, Self::Instance(_) | Self::Tag(_))
    }

    /// Whether model `model`'s row is listed, and which of its instances.
    pub(super) fn keeps(&self, model: u32, instance: &MapPlacement) -> bool {
        match self {
            Self::All => true,
            Self::Decimal(digits) => model.to_string().starts_with(digits.as_str()),
            Self::Hex(digits) => format!("{model:x}").starts_with(digits.as_str()),
            Self::Instance(index) => instance.instance == *index,
            Self::Tag(tag) => instance.tag == Some(*tag),
            Self::Invalid => false,
        }
    }
}

/// One model's row: its instances on the shown map.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ModelRow {
    pub(super) model: u32,
    /// By prop index.
    pub(super) instances: Vec<MapPlacement>,
    /// Some instance is posed per frame (animated or a billboard).
    pub(super) posed: bool,
    /// The prop indices whose instance drops the sun
    /// (`PropBin::no_directional`, the field `PropClock::prop_info` reads).
    pub(super) no_sun: BTreeSet<usize>,
}

/// `placements` (sorted by model, then instance) grouped by model, with the
/// posed and no-sun answers per prop index.
pub(super) fn group(
    placements: &[MapPlacement],
    posed: impl Fn(usize) -> bool,
    no_sun: impl Fn(usize) -> bool,
) -> Vec<ModelRow> {
    let mut rows: Vec<ModelRow> = Vec::new();
    for placement in placements {
        if rows.last().is_none_or(|row| row.model != placement.model) {
            rows.push(ModelRow {
                model: placement.model,
                instances: Vec::new(),
                posed: false,
                no_sun: BTreeSet::new(),
            });
        }
        if let Some(row) = rows.last_mut() {
            row.posed |= posed(placement.instance);
            if no_sun(placement.instance) {
                row.no_sun.insert(placement.instance);
            }
            row.instances.push(*placement);
        }
    }
    for row in &mut rows {
        row.instances.sort_by_key(|p| p.instance);
    }
    rows
}

/// A model row's click: the instance after `current` (by prop index), or the
/// first when `current` is not one of them or is the last.
pub(super) fn next_instance(instances: &[MapPlacement], current: Option<usize>) -> Option<usize> {
    let after = current.and_then(|at| {
        instances
            .iter()
            .position(|p| p.instance == at)
            .and_then(|k| instances.get(k.saturating_add(1)))
    });
    after.or_else(|| instances.first()).map(|p| p.instance)
}

/// The shown map's list: its read on a worker, then its rows.
#[derive(Debug)]
struct Shown {
    map: u32,
    /// The read while it runs.
    read: Option<PropIndexBuild>,
    rows: Vec<ModelRow>,
    /// Why the map has no list.
    failed: Option<&'static str>,
    listed: Option<Listed>,
}

/// The props list's rows, kept until the query or the open models change.
#[derive(Debug)]
struct Listed {
    query: Query,
    expanded: BTreeSet<u32>,
    /// Indices into [`Shown::rows`], and into the model's instances for the
    /// row of one.
    rows: Vec<(usize, Option<usize>)>,
    /// See [`rows_in_view`].
    width: Option<f32>,
}

impl Listed {
    /// `models` as `query` keeps them, the instances of the open ones under
    /// theirs.
    fn new(models: &[ModelRow], query: &Query, expanded: &BTreeSet<u32>) -> Self {
        let mut rows = Vec::new();
        for (at, row) in models.iter().enumerate() {
            let mut kept = (0..)
                .zip(&row.instances)
                .filter(|(_, p)| query.keeps(row.model, p))
                .map(|(k, _)| (at, Some(k)))
                .peekable();
            if kept.peek().is_none() {
                continue;
            }
            rows.push((at, None));
            if query.opens() || expanded.contains(&row.model) {
                rows.extend(kept);
            }
        }
        Self {
            query: query.clone(),
            expanded: expanded.clone(),
            rows,
            width: None,
        }
    }
}

fn prop_label(p: &MapPlacement, no_sun: bool) -> String {
    let [x, y, z] = p.position;
    let mut label = format!("    #{}  ({x:.0}, {y:.0}, {z:.0})", p.instance);
    if let Some(tag) = p.tag {
        let _ = write!(label, "  tag {tag}");
    }
    if no_sun {
        label.push_str("  no sun");
    }
    label
}

/// `area` over `count` rows, those in view laid out. For that they must be
/// one interact height each and the widest one's `width` known, which the
/// area keeps whatever is in view: until then, and while one wraps in a
/// narrower window, all are laid out.
fn rows_in_view(
    ui: &mut egui::Ui,
    area: egui::ScrollArea,
    count: usize,
    width: &mut Option<f32>,
    mut row: impl FnMut(&mut egui::Ui, usize),
) {
    let height = ui.spacing().interact_size.y;
    if let Some(width) = width.filter(|width| *width <= ui.available_width()) {
        area.show_rows(ui, height, count, |ui, range| {
            ui.set_min_width(width);
            range.for_each(|at| row(ui, at));
        });
        return;
    }
    let spacing = ui.spacing().item_spacing.y;
    // In a scope as `show_rows`' are, so a row keeps its id.
    let all = area.show(ui, |ui| {
        ui.scope(|ui| (0..count).for_each(|at| row(ui, at)));
    });
    #[allow(clippy::cast_precision_loss, reason = "a list's rows")]
    let even = count as f32 * (height + spacing) - spacing;
    *width = ((all.content_size.y - even).abs() < 1.0).then_some(all.content_size.x);
}

/// What a click asked for, done after the UI pass ([`super::MapView::props_window_frame`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Select(usize),
    Find(u32),
    Open { map: u32, model: u32 },
    Close,
}

/// The window's state, for the window's life.
#[derive(Debug, Default)]
pub(super) struct PropsWindow {
    search: String,
    shown: Option<Shown>,
    /// The models whose instances are listed.
    expanded: BTreeSet<u32>,
    /// The selection last seen: the view's, or the last this window asked
    /// for.
    selected: Option<usize>,
    /// An instance row to scroll to on its next draw.
    scroll_to: Option<usize>,
    /// The all-maps index, from the first "find on other maps".
    all_maps: Option<PropIndexBuild>,
    /// The model the other-maps list is for.
    finding: Option<u32>,
    /// A map opened from the other-maps list: select and focus this model's
    /// first instance once it is on screen.
    after_load: Option<(u32, u32)>,
    actions: Vec<Action>,
}

impl PropsWindow {
    /// Draws the window when the Maps panel's toggle is on. `selected` is the
    /// view's selected prop index.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        list: &MapList,
        selected: Option<usize>,
        physics: &mut super::physics::PhysicsHost,
    ) {
        if !list.props_window {
            return;
        }
        if selected.is_some() && selected != self.selected {
            self.selected = selected;
            self.scroll_to = selected;
            if let Some(row) = self.row_of(selected) {
                self.expanded.insert(row);
            }
        }
        let running = self.shown.as_ref().is_some_and(|s| s.read.is_some())
            || self.all_maps.as_ref().is_some_and(|b| !b.progress().done);
        if running {
            ui.ctx().request_repaint_after(POLL);
        }
        let mut open = true;
        egui::Window::new(TITLE)
            .open(&mut open)
            .default_width(WIDTH)
            .show(ui.ctx(), |ui| {
                self.contents(ui, list);
                ui.separator();
                physics_rows(ui, physics);
            });
        if !open {
            self.actions.push(Action::Close);
        }
    }

    /// The model row holding prop index `instance`.
    fn row_of(&self, instance: Option<usize>) -> Option<u32> {
        let instance = instance?;
        self.shown
            .as_ref()?
            .rows
            .iter()
            .find(|row| row.instances.iter().any(|p| p.instance == instance))
            .map(|row| row.model)
    }

    fn contents(&mut self, ui: &mut egui::Ui, list: &MapList) {
        ui.horizontal(|ui| {
            ui.label("search");
            ui.text_edit_singleline(&mut self.search)
                .on_hover_text("model id (decimal or 0x hex), #prop index, or t<tag>");
        });
        let query = Query::parse(&self.search);
        if query == Query::Invalid {
            ui.label("model id: decimal or 0x hex; #N: prop index; tN: tag");
        }
        ui.separator();
        self.props_list(ui, &query);
        ui.separator();
        self.other_maps(ui, list, &query);
    }

    fn props_list(&mut self, ui: &mut egui::Ui, query: &Query) {
        let Some(shown) = self.shown.as_mut() else {
            ui.label("no map shown");
            return;
        };
        if let Some(why) = shown.failed {
            ui.label(format!("map {}: no props ({why})", shown.map));
            return;
        }
        if shown.read.is_some() {
            ui.label(format!("reading map {}'s props...", shown.map));
            return;
        }
        let total: usize = shown.rows.iter().map(|row| row.instances.len()).sum();
        ui.label(format!(
            "map {}: {} models, {total} props",
            shown.map,
            shown.rows.len()
        ));
        let models = &shown.rows;
        let listed = match &mut shown.listed {
            Some(kept) if kept.query == *query && kept.expanded == self.expanded => kept,
            stale => stale.insert(Listed::new(models, query, &self.expanded)),
        };
        let rows = &listed.rows;
        let prop_at = |&(model, k): &(usize, Option<usize>)| models.get(model)?.instances.get(k?);
        if let Some(to) = self.scroll_to
            && rows.iter().filter_map(prop_at).any(|p| p.instance == to)
        {
            // Its row may be out of view.
            listed.width = None;
        }
        let mut actions = Vec::new();
        let mut toggled = None;
        let mut scrolled = false;
        let area = egui::ScrollArea::vertical()
            .id_salt("props-list")
            .max_height(LIST_HEIGHT);
        rows_in_view(ui, area, rows.len(), &mut listed.width, |ui, at| {
            let Some((at, row)) = rows.get(at).and_then(|at| Some((at, models.get(at.0)?))) else {
                return;
            };
            if let Some(p) = prop_at(at) {
                let label = prop_label(p, row.no_sun.contains(&p.instance));
                let text = label.trim().to_owned();
                let response = ui.selectable_label(self.selected == Some(p.instance), label);
                let index = u32::try_from(p.instance).unwrap_or(u32::MAX);
                super::list::copy_menu(&response, &text, index);
                if self.scroll_to == Some(p.instance) {
                    response.scroll_to_me(Some(egui::Align::Center));
                    scrolled = true;
                }
                if response.clicked() {
                    actions.push(Action::Select(p.instance));
                }
                return;
            }
            let open = query.opens() || self.expanded.contains(&row.model);
            ui.horizontal(|ui| {
                if ui.small_button(if open { "-" } else { "+" }).clicked() {
                    toggled = Some(row.model);
                }
                let holds = row
                    .instances
                    .iter()
                    .any(|p| self.selected == Some(p.instance) && query.keeps(row.model, p));
                let label = format!(
                    "0x{:X} ({})  x{}  {}{}",
                    row.model,
                    row.model,
                    row.instances.len(),
                    if row.posed { "posed" } else { "static" },
                    if row.no_sun.is_empty() {
                        ""
                    } else {
                        "  no sun"
                    },
                );
                let text = label.clone();
                let model_row = ui.selectable_label(holds, label);
                // Copy from the row's menu.
                super::list::copy_menu(&model_row, &text, row.model);
                if model_row.clicked()
                    && let Some(next) = next_instance(&row.instances, self.selected)
                {
                    actions.push(Action::Select(next));
                }
            });
        });
        if scrolled {
            self.scroll_to = None;
        }
        if let Some(model) = toggled
            && !self.expanded.remove(&model)
        {
            self.expanded.insert(model);
        }
        self.actions.extend(actions);
    }

    fn other_maps(&mut self, ui: &mut egui::Ui, list: &MapList, query: &Query) {
        let target = query.model_id().or_else(|| self.row_of(self.selected));
        ui.horizontal(|ui| {
            let button = ui.add_enabled(target.is_some(), egui::Button::new("Find on other maps"));
            if let Some(model) = target
                && button.clicked()
            {
                self.actions.push(Action::Find(model));
            }
            if target.is_none() {
                ui.label("type or select a model");
            }
        });
        let (Some(model), Some(build)) = (self.finding, self.all_maps.as_ref()) else {
            return;
        };
        let progress = build.progress();
        if progress.done {
            ui.label(format!(
                "0x{model:X} ({model}): {} maps read",
                progress.read
            ));
        } else {
            ui.label(format!(
                "0x{model:X} ({model}): reading maps {} / {}...",
                progress.read, progress.total
            ));
        }
        let maps = build.maps_with(model);
        if maps.is_empty() && progress.done {
            ui.label("on no other listed map");
        }
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt("props-maps")
            .max_height(MAPS_HEIGHT)
            .show(ui, |ui| {
                for (map, count) in &maps {
                    let label = format!("{}  x{count}", list.map_label(*map));
                    let text = label.clone();
                    let row = ui.selectable_label(false, label);
                    super::list::copy_menu(&row, &text, *map);
                    if row.clicked() {
                        open = Some(*map);
                    }
                }
            });
        if let Some(map) = open {
            self.actions.push(Action::Open { map, model });
        }
        let failed = build.failed();
        if !failed.is_empty() {
            egui::CollapsingHeader::new(format!("{} maps would not read", failed.len()))
                .id_salt("props-failed")
                .default_open(false)
                .show(ui, |ui| {
                    for (map, why) in failed {
                        ui.label(format!("{}: {why}", list.map_label(map)));
                    }
                });
        }
    }
}

/// The physics overlay's switches and what it holds for the selected prop
/// (`physics`).
fn physics_rows(ui: &mut egui::Ui, physics: &mut super::physics::PhysicsHost) {
    ui.horizontal_wrapped(|ui| {
        ui.label("physics");
        let overlay = &mut physics.overlay;
        ui.checkbox(&mut overlay.cylinders, "cylinders");
        ui.checkbox(&mut overlay.collision, "collision");
        ui.checkbox(&mut overlay.pathing, "pathing");
        ui.checkbox(&mut overlay.all_props, "all props");
    });
    if !physics.overlay.any() {
        return;
    }
    if let Some(status) = physics.status() {
        ui.label(status);
    }
    if let Some(p) = physics.selected() {
        ui.label(format!(
            "#{}: {} cylinders, {} collision triangles, {} 0xB walls, {} plane / {} ground trapezoids, {} obstacles",
            p.prop_index,
            p.cylinders.len(),
            p.collision_triangles,
            p.collision_walls.len(),
            p.prop_planes.len(),
            p.ground.len(),
            p.obstacles.len()
        ));
        if let Some(why) = p.missing {
            ui.label(format!("missing: {why}"));
        }
    }
    let (segments, took) = physics.cost;
    ui.label(format!(
        "overlay: {segments} lines, {:.2} ms",
        took.as_secs_f64() * 1e3
    ));
}

impl super::MapView {
    /// The Props window's work after the UI pass: the shown map's read, the
    /// clicks, and a map opened from the other-maps list.
    pub(super) fn props_window_frame(&mut self) {
        if !self.list.props_window || self.session_world.is_some() {
            self.props_window.actions.clear();
            return;
        }
        self.props_window_read();
        for action in std::mem::take(&mut self.props_window.actions) {
            match action {
                Action::Select(prop_index) => {
                    self.props_window.selected = Some(prop_index);
                    self.select_prop(prop_index, true);
                }
                Action::Find(model) => {
                    self.props_window.finding = Some(model);
                    if self.props_window.all_maps.is_none() {
                        let maps = self.list.listed_maps();
                        self.props_window.all_maps = Some(self.loaders.loader.prop_index(maps));
                    }
                }
                Action::Open { map, model } => {
                    if self.content.as_ref().is_some_and(|c| c.file_id == map) {
                        self.props_window.after_load = Some((map, model));
                    } else {
                        self.list.pending = Some(map);
                        self.list.status = Some(format!("loading map {map}..."));
                        self.props_window.after_load = Some((map, model));
                    }
                }
                Action::Close => self.list.props_window = false,
            }
        }
        self.props_window_after_load();
    }

    /// Starts the shown map's read when the map changed; takes it when done.
    fn props_window_read(&mut self) {
        let Some(content) = self.content.as_ref() else {
            self.props_window.shown = None;
            return;
        };
        let window = &mut self.props_window;
        if window
            .shown
            .as_ref()
            .is_none_or(|s| s.map != content.file_id)
        {
            window.expanded.clear();
            window.selected = None;
            window.scroll_to = None;
            window.shown = Some(Shown {
                map: content.file_id,
                read: Some(self.loaders.loader.prop_index(vec![content.file_id])),
                rows: Vec::new(),
                failed: None,
                listed: None,
            });
        }
        let Some(shown) = window.shown.as_mut() else {
            return;
        };
        let Some(read) = shown.read.as_ref().filter(|r| r.progress().done) else {
            return;
        };
        let index = read.snapshot();
        match index.map(shown.map) {
            Some(placements) => {
                let props = &content.props;
                shown.rows = group(
                    &placements.placements,
                    |at| props.animation().instance_of_prop(at).is_some(),
                    |at| props.prop_bin(at).is_some_and(|bin| bin.no_directional),
                );
            }
            None => {
                shown.failed = Some(
                    index
                        .failed()
                        .first()
                        .map_or("the read stopped", |&(_, why)| why),
                );
            }
        }
        shown.read = None;
        if let Some(model) = window.row_of(window.selected) {
            window.expanded.insert(model);
        }
    }

    /// A map opened from the other-maps list is on screen: select and focus
    /// the model's first instance. A load that ended elsewhere drops it.
    fn props_window_after_load(&mut self) {
        let Some((map, model)) = self.props_window.after_load else {
            return;
        };
        let on_screen = self.content.as_ref().is_some_and(|c| c.file_id == map);
        let busy = self.list.pending.is_some()
            || self.loading.is_some()
            || self.arrived.is_some()
            || self.installing.is_some();
        if busy {
            return;
        }
        self.props_window.after_load = None;
        if !on_screen {
            return;
        }
        let first = self
            .props_window
            .all_maps
            .as_ref()
            .and_then(|b| b.instances(map, model).first().copied());
        if let Some(first) = first {
            self.props_window.selected = Some(first.instance);
            self.props_window.scroll_to = Some(first.instance);
            self.props_window.expanded.insert(model);
            self.select_prop(first.instance, true);
        }
    }
}
