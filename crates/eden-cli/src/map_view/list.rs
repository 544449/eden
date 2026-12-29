//! The map list panel (`map_view`).
//!
//! Eden-original.

use crate::explorer::sweep::{Polled, SweepEvent, SweepFrom, SweepWorker};
use crate::report;

/// The list's heading, and its button while closed.
const LIST_TITLE: &str = "Maps";
/// The line under the heading in a session's detached
/// view. OURS.
const SESSION_NOTE: &str = "Live session: /explore returns to your character.";
/// The go-to box's label. OURS, as the whole panel is.
const GOTO_LABEL: &str = "go to id";
/// The go-to box's width, points: room for `0xFFFFFFFF` and the button.
const GOTO_WIDTH: f32 = 96.0;
/// A row's right-click menu, "copy" (its text) and
/// "copy id" (`id`), through `Context::copy_text` (`map_view::serve_copies`
/// puts it on the OS clipboard).
pub(super) fn copy_menu(row: &egui::Response, text: &str, id: u32) {
    row.context_menu(|ui| {
        if ui.button("copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.close();
        }
        if ui.button("copy id").clicked() {
            ui.ctx().copy_text(id.to_string());
            ui.close();
        }
    });
}

/// The panel's starting width, points.
const LIST_WIDTH: f32 = 260.0;
/// The narrowest the panel resizes to, points (the "go
/// to id" row: its label, a 96-point box and "Go").
const LIST_MIN_WIDTH: f32 = 200.0;
/// The collapsed section holding the viewer-wide
/// switches.
const VIEWER_SECTION: &str = "Viewer";
/// How often a frame looks at the sweep while one runs.
const SWEEP_POLL: std::time::Duration = std::time::Duration::from_millis(250);
/// The notice while the sweep reads the archive's maps (a cached archive
/// answers within a frame or two). OURS (an Eden tool's line, not a client
/// string).
const NOTICE_READING: &str = "Reading the maps in the game data...";

/// A typed file id: decimal, or hexadecimal after `0x`.
///
/// # Errors
///
/// A line for the panel's status: empty, not a number, or above `u32::MAX`
/// (no archive file id is wider).
pub(super) fn parse_file_id(text: &str) -> Result<u32, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Err("type a Gw.dat file id: decimal, or hexadecimal after 0x");
    }
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse::<u32>(),
    };
    parsed.map_err(|error| match error.kind() {
        std::num::IntErrorKind::PosOverflow => "that is larger than any Gw.dat file id",
        _ => "not a file id: decimal, or hexadecimal after 0x",
    })
}

/// The closed list's button's distance from the corner, points.
const LIST_MARGIN: f32 = 8.0;
/// The closed list's button's area.
fn list_button() -> egui::Id {
    egui::Id::unique("maps-open")
}

/// Where the map list sits and whether it starts open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ListPlacement {
    /// The right edge rather than the left.
    pub(super) right: bool,
    /// Open.
    pub(super) open: bool,
}

/// The list: the bare viewer keeps its list open on the left; over a
/// session's world (`over_game`: the game layer is up) the game frames keep the
/// client's places — the chat sits bottom-left (`[GmView]` `Chat`, lock
/// `lb`) — so Eden's own panel goes to the right edge, closed until its
/// button opens it. OURS (an Eden tool, not a client frame).
pub(super) const fn placement(over_game: bool) -> ListPlacement {
    ListPlacement {
        right: over_game,
        open: !over_game,
    }
}

/// The map list panel: the catalogue, how it is ordered and filtered, and the
/// click it is holding for the next frame.
///
/// **Extracted from [`MapView`](super::MapView) rather than left inline**, and not only because
/// four `bool`s in one struct is a lint: the list is a self-contained piece of
/// UI state with no dependency on the renderer, the camera or the loaders, and
/// keeping it separate is what makes that checkable at a glance.
#[allow(clippy::struct_excessive_bools, reason = "independent list switches")]
pub(super) struct MapList {
    /// The map list: the recorded map files, then the archive's own maps
    /// once the sweep answers ([`MapList::start_sweep`]; cached per archive,
    /// because enumerating map containers decompresses every record in a
    /// 4.4 GB archive).
    catalog: crate::explorer::catalog::Catalog,
    /// How the list is ordered.
    order: crate::explorer::catalog::Order,
    /// Whether rows the table has no name for are hidden.
    named_only: bool,
    /// Indices into the catalog in display order, rebuilt when the ordering or
    /// the filter changes and **not per frame**.
    view: Vec<usize>,
    /// The substring a row must contain to be listed. Matched against the name
    /// and against the file id, so both ways of knowing a map work.
    filter: String,
    /// A click from the previous frame, not yet acted on.
    ///
    /// **This is the whole of the "a slow thing is not a hung thing"
    /// contract**, and it is two frames rather than a thread — the shape
    /// `MapExplorer` documents. A click records the id and asks for an
    /// immediate repaint; *that* frame draws "loading" and is presented; the
    /// next frame does the load. Loading inside the frame that received the
    /// click would be invisible, because egui has laid the panel out before the
    /// click is read.
    pub(super) pending: Option<u32>,
    /// What the panel says under the list: what loaded, or why nothing did.
    pub(super) status: Option<String>,
    /// The go-to box's text: a file id the list may not have.
    goto: String,
    /// The background sweep, while one runs ([`MapList::start_sweep`]).
    sweep: Option<SweepWorker>,
    /// A sweep answered ([`MapList::swept`]).
    swept: bool,
    /// The one line about reading the archive's maps, or `None`.
    notice: Option<String>,
    /// Whether the list is showing, and on which side ([`placement`]).
    open: bool,
    /// On the right (over a session's world) rather than the left.
    right: bool,
    /// The *Shadows* row's mode, `EDEN_SHADOWS` at start.
    pub(super) shadow: eden_render::shadow::settings::ShadowMode,
    /// A *Shadows* click, applied to the renderer after the UI pass.
    pub(super) shadow_request: Option<eden_render::shadow::settings::ShadowMode>,
    /// The *prop fade* row's state, the props' occluder fade
    /// (`MapClock::occluder_fade`): off in the standalone viewers (the
    /// explorer, `EDEN_MAP=<id>`), on in a session's.
    pub(super) prop_fade: bool,
    /// A *prop fade* click, applied to the clock after the UI pass.
    pub(super) prop_fade_request: Option<bool>,
    /// The *prop idle* row's state, read back from
    /// `PropClock::offline_idle` each frame.
    pub(super) prop_idle: bool,
    /// A *prop idle* click, for `PropClock::set_offline_idle` after the pass.
    pub(super) prop_idle_request: Option<bool>,
    /// The *physics: all props* row's state, read back from the
    /// physics overlay (`PhysicsOverlay::all_props`) each frame.
    pub(super) physics_all: bool,
    /// A *physics: all props* click, applied to the overlay after the pass.
    pub(super) physics_all_request: Option<bool>,
    /// The viewer-wide *particles*, *lightning* and *sounds* rows,
    /// and *cloth* (`PropClock::set_effect_kind`; on at start,
    /// as the clock's default).
    pub(super) effects_on: [(eden_client::props::effects::EffectKind, &'static str, bool); 4],
    /// A click on one of them.
    pub(super) effects_request: Option<(eden_client::props::effects::EffectKind, bool)>,
    /// The *map lamps* row (`prop_lamps::set_map_lamps`; on at
    /// start and after every map load, which sets the map's own lamps).
    pub(super) map_lamps: bool,
    /// A *map lamps* click, applied to the scene after the pass.
    pub(super) map_lamps_request: Option<bool>,
    /// The shadow map's side the renderer was built with
    /// (`eden_render::shadow::settings::SIZE_SWITCH`, the Options row).
    pub(super) shadow_size: u32,
    /// The shadow map Day and Night asked for that would not build: not tried
    /// again each frame.
    pub(super) shadow_refused: Option<crate::day_shadows::ShadowKind>,
    /// The far cascades' half resolution the map was
    /// built with.
    pub(super) shadow_far_half: bool,
    /// The AO downscale the renderer was built with
    /// (`eden_render::shadow::contact::AO_HALF_SWITCH`, the Options row).
    pub(super) ao_scale: u32,
    /// Whether the AO was on when the renderer's shadow
    /// map was built (it then holds the prepass in every mode).
    pub(super) ao_on: bool,
    /// The `eden_render::switches` generation last pushed into the renderer
    /// (`MapView::apply_switches`).
    pub(super) switches_seen: u64,
    /// "Texture Quality", "Terrain Quality" and "Sky" as the shown map was
    /// uploaded with ([`upload_settings`]).
    pub(super) upload_settings: (u32, u32, bool),
    /// The open panel's rect as last drawn, points (`None` while closed):
    /// egui's over the game layer, its cursor too ([`super::egui_covers`]).
    pub(super) panel: Option<egui::Rect>,
    /// Drawn in a session's detached view: the
    /// [`SESSION_NOTE`] shows.
    view_only: bool,
    /// The Props window is open (`props_window`, its "Props" toggle here).
    pub(super) props_window: bool,
    /// The Effects window is open (`effects_window`, its "Effects" toggle
    /// here).
    pub(super) effects_window: bool,
    /// The panel's starting width for the headless shot
    /// (`propwin_shot`'s `EDEN_PROPWIN_MAPS`); `None` is [`LIST_WIDTH`].
    pub(super) shot_width: Option<f32>,
}

/// The AO downscale the Options row asks for now.
pub(super) fn ao_scale() -> u32 {
    eden_render::shadow::contact::ao_scale_from_text(
        eden_render::switches::var(eden_render::shadow::contact::AO_HALF_SWITCH).as_deref(),
    )
}

/// "Texture Quality" (`eden_render::texture_lod`) and "Terrain Quality"
/// (`eden_render::terrain::pass::terrain_quality`) now, and whether the sky is
/// drawn: all are read at upload.
pub(super) fn upload_settings() -> (u32, u32, bool) {
    (
        eden_render::texture_lod(),
        eden_render::terrain::pass::terrain_quality(),
        crate::map_shot::sky_enabled(),
    )
}

impl MapList {
    /// The profile's recorded map files, ordered by name, nothing filtered.
    pub(super) fn new() -> Self {
        let catalog = crate::explorer::catalog::Catalog::from_profile();
        let order = crate::explorer::catalog::Order::default();
        let view = catalog.view(order, false);
        report(&format_args!(
            "the map list holds {} maps, {} of them named",
            catalog.len(),
            catalog.named()
        ));
        Self {
            catalog,
            order,
            named_only: false,
            view,
            filter: String::new(),
            pending: None,
            status: None,
            goto: String::new(),
            sweep: None,
            swept: false,
            notice: None,
            open: true,
            right: false,
            shadow: eden_render::shadow::settings::ShadowMode::from_env(),
            shadow_request: None,
            prop_fade: true,
            prop_fade_request: None,
            prop_idle: true,
            prop_idle_request: None,
            physics_all: false,
            physics_all_request: None,
            effects_on: [
                (
                    eden_client::props::effects::EffectKind::Particles,
                    "particles",
                    true,
                ),
                (
                    eden_client::props::effects::EffectKind::Bolts,
                    "lightning",
                    true,
                ),
                (
                    eden_client::props::effects::EffectKind::Sounds,
                    "sounds",
                    true,
                ),
                (
                    eden_client::props::effects::EffectKind::Cloth,
                    "cloth",
                    true,
                ),
            ],
            effects_request: None,
            map_lamps: true,
            map_lamps_request: None,
            shadow_size: eden_render::shadow::settings::ShadowSettings::from_env().size,
            shadow_refused: None,
            shadow_far_half: eden_render::shadow::settings::ShadowSettings::from_env().far_half,
            ao_scale: ao_scale(),
            ao_on: eden_render::shadow::contact::ao_enabled(),
            switches_seen: eden_render::switches::generation(),
            upload_settings: upload_settings(),
            panel: None,
            view_only: false,
            props_window: false,
            effects_window: std::env::var_os(super::effects_window::OPEN_ENV).is_some(),
            shot_width: None,
        }
    }

    /// Recomputes [`MapList::view`] from the ordering, the filter and the
    /// named-only toggle.
    ///
    /// **Not called per frame.** A 361-row filter is cheap, but doing it in
    /// `show_list` would mean re-deciding the list while drawing it, and a list
    /// that reorders under a click is how a click lands on the wrong row.
    pub(crate) fn rebuild_view(&mut self) {
        let mut view = self.catalog.view(self.order, self.named_only);
        let needle = self.filter.trim().to_ascii_lowercase();
        if !needle.is_empty() {
            let entries = self.catalog.entries();
            view.retain(|index| {
                entries.get(*index).is_some_and(|entry| {
                    // The id as well as the name: a developer arrives with an
                    // id from a log line and a player arrives with a name, and
                    // one box should serve both.
                    entry.name.to_ascii_lowercase().contains(&needle)
                        || entry.file_id.to_string().contains(&needle)
                })
            });
        }
        self.view = view;
    }

    /// The map explorer's start (`MapView::set_explorer`): read the map list
    /// on a worker (`explorer::sweep`, cached per archive) from the retail
    /// archive the map loader reads ([`crate::GAME_DAT_ENV`]), or, on a
    /// profile with none, from Eden's container. Until it answers, and if it
    /// fails, the recorded map files are the list.
    pub(super) fn start_sweep(&mut self) {
        self.start_sweep_from(
            crate::launcher::profile::game_dat()
                .map_or(SweepFrom::Container(None), SweepFrom::GameDat),
        );
    }

    /// [`Self::start_sweep`] over `from`, cached in the profile's file for
    /// that source.
    pub(super) fn start_sweep_from(&mut self, from: SweepFrom) {
        use crate::explorer::sweep::{CACHE_FILE, CONTAINER_CACHE_FILE};
        let file = match from {
            SweepFrom::GameDat(_) => CACHE_FILE,
            SweepFrom::Container(_) => CONTAINER_CACHE_FILE,
        };
        let cache = crate::launcher::profile::data_file(eden_client::setup::import::CACHE_DIR)
            .map(|dir| dir.join(file));
        match SweepWorker::start(from, cache) {
            Ok(worker) => {
                self.sweep = Some(worker);
                self.notice = Some(NOTICE_READING.to_owned());
            }
            Err(error) => {
                self.notice = Some(format!(
                    "The list shows only the recorded map files; no thread could start to read the game data: {error}"
                ));
            }
        }
    }

    /// A sweep runs.
    pub(super) const fn sweeping(&self) -> bool {
        self.sweep.is_some()
    }

    /// A sweep answered with the archive's maps (the list is whole).
    pub(super) const fn swept(&self) -> bool {
        self.swept
    }

    /// Polls the sweep until it ends, at most `limit` (a headless shot's
    /// wait; a window polls per frame).
    pub(super) fn finish_sweep(&mut self, limit: std::time::Duration) {
        let started = std::time::Instant::now();
        while self.sweep.is_some() && started.elapsed() < limit {
            self.poll_sweep();
            std::thread::sleep(SWEEP_POLL);
        }
    }

    /// Takes what the sweep has said since the last frame.
    ///
    /// **Every way it can end leaves a list**: a merge only on a non-empty
    /// result, and a failure, a cancel or a worker that died keeps the name
    /// table's rows with a notice saying so.
    pub(super) fn poll_sweep(&mut self) {
        while let Some(worker) = self.sweep.as_ref() {
            let event = match worker.poll() {
                Polled::Pending => return,
                Polled::Event(event) => event,
                Polled::Ended => {
                    // Gone without a result: a failure.
                    self.notice = Some(
                        "The list shows only the recorded map files; reading the game data stopped \
                         without an answer -- see the log"
                            .to_owned(),
                    );
                    self.sweep = None;
                    return;
                }
            };
            match event {
                SweepEvent::Swept { maps, cached } => {
                    self.swept = true;
                    self.catalog.merge(&maps);
                    self.rebuild_view();
                    report(&format_args!(
                        "map sweep ({}): {} maps in the game data",
                        if cached { "cached" } else { "swept" },
                        self.catalog.len(),
                    ));
                    self.notice = None;
                }
                // The worker's last event.
                SweepEvent::Names(names) => {
                    let unmatched = self.catalog.set_names(names);
                    self.rebuild_view();
                    report(&format_args!(
                        "map names: {} of {} maps named from the server's map files; \
                         {unmatched} named files are not in the game data",
                        self.catalog.named(),
                        self.catalog.len(),
                    ));
                    self.sweep = None;
                }
                SweepEvent::Failed(why) => {
                    report(&format_args!("map sweep: {why}"));
                    self.notice = Some(format!(
                        "The list shows only the recorded map files; reading the game data failed: {why}"
                    ));
                    self.sweep = None;
                }
            }
        }
    }

    /// The listed maps, for the Props window's all-maps index
    /// (`props_window`).
    pub(super) fn listed_maps(&self) -> Vec<u32> {
        self.catalog
            .entries()
            .iter()
            .map(|entry| entry.file_id)
            .collect()
    }

    /// Map `file_id` as its row reads: `name (id)`, or the id alone.
    pub(super) fn map_label(&self, file_id: u32) -> String {
        self.catalog
            .entries()
            .iter()
            .find(|entry| entry.file_id == file_id && entry.has_name())
            .map_or_else(
                || file_id.to_string(),
                |entry| format!("{}  ({file_id})", entry.name),
            )
    }

    /// The go-to box's Enter or Go: the typed id goes where a row's click
    /// goes ([`MapList::pending`]), so it loads exactly as a row does and
    /// fails as a row does; a typo says why in the status line.
    pub(super) fn go_to(&mut self) {
        match parse_file_id(&self.goto) {
            Ok(file_id) => {
                self.pending = Some(file_id);
                self.status = Some(format!("loading map {file_id}..."));
            }
            Err(why) => self.status = Some(why.to_owned()),
        }
    }

    /// Places the list for `over_game` ([`placement`]): called when the world's
    /// game layer arrives.
    pub(super) fn place(&mut self, over_game: bool) {
        let ListPlacement { right, open } = placement(over_game);
        self.right = right;
        self.open = open;
    }

    /// Opens the panel (the view detached).
    pub(super) const fn open_panel(&mut self) {
        self.open = true;
    }

    /// The closed list's "Maps" button, in the bottom-right corner: the
    /// triage panel holds the top one and draws over it.
    fn show_button(&mut self, ctx: &egui::Context) {
        egui::Area::new(list_button())
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                egui::vec2(-LIST_MARGIN, -LIST_MARGIN),
            )
            .show(ctx, |ui| {
                if ui.button(LIST_TITLE).clicked() {
                    self.open = true;
                }
            });
    }

    /// [`Self::show`], except over a session's world (`session`), where
    /// nothing draws: the session picks the map.
    ///
    /// A session's detached view
    /// (`detached`) shows the list again, under a line saying how to come
    /// back (a click there loads the map).
    pub(crate) fn show_unless_session(
        &mut self,
        ui: &mut egui::Ui,
        shown: Option<u32>,
        session: bool,
        detached: bool,
    ) {
        if session && !detached {
            self.panel = None;
            return;
        }
        self.view_only = session;
        self.show(ui, shown);
    }

    /// Draws the map list, and records a click for the next frame.
    /// `shown` is the file id already on screen, so the row for it can be
    /// marked selected. Closed on the right, only a small "Maps" button shows
    /// in the bottom-right corner.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, shown: Option<u32>) {
        self.panel = None;
        self.poll_sweep();
        if self.sweep.is_some() {
            ui.ctx().request_repaint_after(SWEEP_POLL);
        }
        if !self.open {
            if self.right {
                self.show_button(ui.ctx());
            }
            return;
        }
        let panel = if self.right {
            egui::Panel::right("maps")
        } else {
            egui::Panel::left("maps")
        };
        let width = self.shot_width.unwrap_or(LIST_WIDTH);
        let drawn = panel
            .resizable(true)
            .min_size(LIST_MIN_WIDTH)
            .default_size(width.max(LIST_MIN_WIDTH))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(LIST_TITLE);
                    if self.right && ui.button("hide").clicked() {
                        self.open = false;
                    }
                });
                if self.view_only {
                    ui.label(SESSION_NOTE);
                }

                let mut dirty = false;
                ui.horizontal(|ui| {
                    ui.label("find");
                    if ui.text_edit_singleline(&mut self.filter).changed() {
                        dirty = true;
                    }
                });
                // A map the list does not have, by id: the same load as a row.
                let mut go = false;
                ui.horizontal(|ui| {
                    ui.label(GOTO_LABEL);
                    let edit = ui
                        .add(egui::TextEdit::singleline(&mut self.goto).desired_width(GOTO_WIDTH));
                    let entered =
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    go = ui.button("Go").clicked() || entered;
                });
                if go {
                    self.go_to();
                }
                // Wrapped rows, so no row sets the panel's
                // minimum width (it could not be shrunk).
                ui.horizontal_wrapped(|ui| {
                    for order in crate::explorer::catalog::Order::ALL {
                        if ui
                            .selectable_label(self.order == order, order.as_str())
                            .clicked()
                        {
                            self.order = order;
                            dirty = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.checkbox(&mut self.named_only, "named only").changed() {
                        dirty = true;
                    }
                    _ = ui.toggle_value(&mut self.props_window, "Props");
                    _ = ui.toggle_value(&mut self.effects_window, "Effects");
                });
                // The viewer-wide switches, one collapsed
                // section (per-prop switches are the Prop window's).
                egui::CollapsingHeader::new(VIEWER_SECTION)
                    .default_open(false)
                    .show(ui, |ui| self.viewer_rows(ui));
                if dirty {
                    self.rebuild_view();
                }

                ui.separator();
                self.list_rows(ui, shown);
            });
        self.panel = Some(drawn.response.rect);
    }

    /// The [`VIEWER_SECTION`]'s rows, each switch on a
    /// line of its own.
    fn viewer_rows(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            use eden_render::shadow::settings::ShadowMode;
            ui.label("shadows");
            for (mode, name) in [
                (ShadowMode::Dynamic, "dynamic"),
                (ShadowMode::Baked, "baked"),
                (ShadowMode::Off, "off"),
            ] {
                if ui.selectable_label(self.shadow == mode, name).clicked() && self.shadow != mode {
                    self.shadow_request = Some(mode);
                }
            }
        });
        // The props' occluder fade, which assumes a
        // player at the focus (the client's rule); the explorer has none.
        let mut fade = self.prop_fade;
        if ui
            .checkbox(&mut fade, "prop fade")
            .on_hover_text("props between the camera and the focus fade out")
            .changed()
        {
            self.prop_fade_request = Some(fade);
        }
        // The offline idle; off,
        // the server-tagged props play their first sequence.
        let mut idle = self.prop_idle;
        if ui
            .checkbox(&mut idle, "prop idle")
            .on_hover_text("server-tagged props play their idle animation offline")
            .changed()
        {
            self.prop_idle_request = Some(idle);
        }
        // The physics overlay for every prop near
        // the focus; the kinds are the Prop / Props windows' rows.
        let mut all = self.physics_all;
        if ui
            .checkbox(&mut all, "physics: all props")
            .on_hover_text("the physics overlay's kinds for every prop near the camera focus")
            .changed()
        {
            self.physics_all_request = Some(all);
        }
        // The props' effects, viewer-wide.
        for (kind, name, was) in self.effects_on {
            let mut on = was;
            if ui
                .checkbox(&mut on, name)
                .on_hover_text("every prop's effects of this kind")
                .changed()
            {
                self.effects_request = Some((kind, on));
            }
        }
        let mut lamps = self.map_lamps;
        if ui
            .checkbox(&mut lamps, "map lamps")
            .on_hover_text("the map's lamps light the props")
            .changed()
        {
            self.map_lamps_request = Some(lamps);
        }
    }

    /// The count, the notices, the rows and the status under them.
    fn list_rows(&mut self, ui: &mut egui::Ui, shown: Option<u32>) {
        {
            ui.label(format!(
                "{} of {} maps",
                self.view.len(),
                self.catalog.len()
            ));
            // A damaged table shows a short list; this says why (the old
            // explorer's panel line, `Catalog::malformed`).
            if self.catalog.malformed() > 0 {
                ui.label(format!(
                    "{} table rows did not parse and are not listed",
                    self.catalog.malformed()
                ));
            }
            if let Some(notice) = self.notice.as_deref() {
                ui.label(notice);
            }

            let mut clicked = None;
            // Only the rows in view are laid out (a selectable label is
            // never shorter than the interact height).
            let row_h = ui.spacing().interact_size.y;
            let rows = self.view.len();
            // As wide as the panel, so the bar is at its edge.
            let area = egui::ScrollArea::vertical().auto_shrink([false, true]);
            area.show_rows(ui, row_h, rows, |ui, range| {
                for index in self.view.get(range).unwrap_or_default() {
                    let Some(entry) = self.catalog.entries().get(*index) else {
                        continue;
                    };
                    let label = if entry.has_name() {
                        format!("{}  ({})", entry.name, entry.file_id)
                    } else {
                        // **Not "unnamed"**: the id IS the name for these,
                        // and a row that says "unnamed" 106 times is a
                        // list you cannot navigate.
                        format!("{}", entry.file_id)
                    };
                    let text = label.clone();
                    let row = ui.selectable_label(shown == Some(entry.file_id), label);
                    // A row is a button, so its text is copied from its context
                    // menu.
                    copy_menu(&row, &text, entry.file_id);
                    if row.clicked() {
                        clicked = Some(entry.file_id);
                    }
                }
            });

            if let Some(file_id) = clicked {
                // Recorded, not acted on. See `MapList::pending`.
                self.pending = Some(file_id);
                self.status = Some(format!("loading map {file_id}..."));
            }

            if let Some(status) = self.status.as_deref() {
                ui.separator();
                ui.label(status);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ListPlacement, MapList, parse_file_id, placement};
    use crate::explorer::catalog::ArchiveMap;
    use crate::explorer::sweep::{SweepEvent, SweepWorker};

    /// Catches a box that refuses hex, that reads `0x10` as decimal `10`, that
    /// wraps or saturates an id past `u32::MAX` into a real one, or that panics
    /// on junk.
    #[test]
    fn the_go_to_box_takes_decimal_and_hex_and_refuses_the_rest() {
        assert_eq!(parse_file_id("14936"), Ok(14_936));
        assert_eq!(parse_file_id("  380720 "), Ok(380_720));
        assert_eq!(parse_file_id("0x5CF30"), Ok(380_720));
        assert_eq!(parse_file_id("0X5cf30"), Ok(380_720));
        assert_eq!(parse_file_id("0x10"), Ok(16));
        assert_eq!(parse_file_id("4294967295"), Ok(u32::MAX));
        assert!(parse_file_id("4294967296").is_err(), "past u32::MAX");
        assert!(
            parse_file_id("0x100000000").is_err(),
            "past u32::MAX in hex"
        );
        assert!(parse_file_id("Kamadan").is_err());
        assert!(parse_file_id("-1").is_err());
        assert!(parse_file_id("0x").is_err());
        assert!(parse_file_id("12 34").is_err());
        assert!(parse_file_id("").is_err());
        assert_ne!(
            parse_file_id("4294967296"),
            parse_file_id("junk"),
            "too large says so, not 'not a number'"
        );
    }

    /// Catches Go not reaching the load the list's rows use
    /// ([`MapList::pending`], which `load::start_pending` takes exactly as a
    /// row click), or a typo starting a load.
    #[test]
    fn go_routes_the_typed_id_to_the_map_load() {
        let mut list = MapList::new();
        list.goto = "0x5CF30".to_owned();
        list.go_to();
        assert_eq!(list.pending, Some(380_720));
        assert_eq!(list.status.as_deref(), Some("loading map 380720..."));

        list.pending = None;
        list.goto = "Kamadan".to_owned();
        list.go_to();
        assert_eq!(list.pending, None, "a typo loads nothing");
        assert!(list.status.is_some_and(|s| s.contains("not a file id")));
    }

    /// Catches the panel not merging the sweep's result, leaving the reading
    /// notice up after a merge, or — on a failure or a dead worker — emptying
    /// the list or dropping the notice. Fixture: the start list's ids as the
    /// archive's maps plus one id it lacks.
    #[test]
    fn the_panel_merges_the_sweep_and_survives_a_failure() {
        let mut list = MapList::new();
        let before = list.catalog.len();
        let (tx, rx) = std::sync::mpsc::channel();
        list.sweep = Some(SweepWorker::from_events(rx));
        list.notice = Some(super::NOTICE_READING.to_owned());
        list.poll_sweep();
        assert!(list.sweep.is_some(), "still running");

        let mut maps: Vec<ArchiveMap> = list
            .catalog
            .entries()
            .iter()
            .map(|e| ArchiveMap {
                file_id: e.file_id,
                alt_file_id: None,
                cells_x: 0,
                cells_y: 0,
            })
            .collect();
        maps.push(ArchiveMap {
            file_id: 4_000_000_000,
            alt_file_id: None,
            cells_x: 0,
            cells_y: 0,
        });
        tx.send(SweepEvent::Swept {
            maps,
            cached: false,
        })
        .expect("send");
        list.poll_sweep();
        assert_eq!(list.catalog.len(), before + 1, "the new map is listed");
        assert_eq!(list.view.len(), before + 1, "and the view was rebuilt");
        assert!(list.sweep.is_some(), "the names come next");
        assert_eq!(list.notice, None);
        tx.send(SweepEvent::Names(vec![crate::explorer::names::MapName {
            file_id: 4_000_000_000,
            name: "A Map".to_owned(),
        }]))
        .expect("send");
        list.poll_sweep();
        assert!(list.sweep.is_none(), "finished");
        assert_eq!(list.catalog.named(), 1, "the name landed on its file");
        assert_eq!(
            list.map_label(4_000_000_000),
            "A Map  (4000000000)",
            "the name and its file id, no source mark"
        );

        // A failure keeps the start list's rows and says so.
        let mut failed = MapList::new();
        let (tx, rx) = std::sync::mpsc::channel();
        failed.sweep = Some(SweepWorker::from_events(rx));
        tx.send(SweepEvent::Failed("the search was cancelled".to_owned()))
            .expect("send");
        failed.poll_sweep();
        assert_eq!(failed.catalog.len(), before, "the table, unchanged");
        assert!(
            failed
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("failed"))
        );

        // A worker that dies without an answer.
        let mut dead = MapList::new();
        let (tx, rx) = std::sync::mpsc::channel();
        dead.sweep = Some(SweepWorker::from_events(rx));
        drop(tx);
        dead.poll_sweep();
        assert!(dead.sweep.is_none());
        assert_eq!(dead.catalog.len(), before);
        assert!(
            dead.notice
                .as_deref()
                .is_some_and(|n| n.contains("without an answer"))
        );
    }

    /// The bare viewer's list is open on the left; over the world's
    /// game layer it moves right and starts closed, off the bottom-left chat.
    #[test]
    fn over_the_game_layer_the_list_starts_closed_on_the_right() {
        assert_eq!(
            placement(false),
            ListPlacement {
                right: false,
                open: true
            }
        );
        assert_eq!(
            placement(true),
            ListPlacement {
                right: true,
                open: false
            }
        );
        let mut list = MapList::new();
        assert!(list.open && !list.right, "the bare viewer");
        list.place(true);
        assert!(!list.open && list.right, "the world");
    }

    /// The closed list's "Maps" button is not under the
    /// triage panel (both are the viewer's areas; the later one draws on
    /// top), so a press on it is the button's.
    #[test]
    fn the_closed_lists_button_is_not_under_the_triage_panel() {
        let ctx = egui::Context::default();
        let mut list = MapList::new();
        list.place(true);
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                list.show(ui, None);
                // Armed: the panel shows.
                crate::triage::show(ui, None, false, true);
            });
            output.textures_delta.clear();
        }
        let button = ctx
            .memory(|m| m.area_rect(super::list_button()))
            .expect("the button");
        let top = ctx.layer_id_at(button.center()).expect("a layer");
        assert_eq!(top.id, super::list_button(), "{button:?} is under {top:?}");
    }

    /// Over a session's world neither the list nor its
    /// "Maps" button draws, open or closed.
    #[test]
    fn a_session_draws_no_map_list() {
        for open in [false, true] {
            let ctx = egui::Context::default();
            let mut list = MapList::new();
            list.place(true);
            list.open = open;
            for _ in 0..2 {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    list.show_unless_session(ui, None, true, false);
                });
                output.textures_delta.clear();
            }
            assert!(
                ctx.memory(|m| m.area_rect(super::list_button())).is_none(),
                "no Maps button (open {open})"
            );
            assert!(list.panel.is_none(), "no list (open {open})");
        }
    }

    /// The open list on the right and the
    /// triage panel do not overlap — the panel stands in the map's top-right
    /// corner, left of the list.
    ///
    /// Fails when the panel is anchored to the window's corner (over the list's
    /// top).
    #[test]
    fn the_triage_panel_stays_off_the_open_list() {
        /// The window's size, points.
        const SCREEN: egui::Vec2 = egui::vec2(1280.0, 800.0);
        let ctx = egui::Context::default();
        let mut list = MapList::new();
        list.place(true);
        list.open = true;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                list.show(ui, None);
                // Armed: the panel shows.
                crate::triage::show(ui, None, false, true);
            });
            output.textures_delta.clear();
        }
        let panel = list.panel.expect("the open list");
        let triage = ctx
            .memory(|m| m.area_rect(crate::triage::area_id()))
            .expect("the triage panel");
        assert!(
            !triage.intersects(panel),
            "triage {triage:?} over the list {panel:?}"
        );
        assert!(
            panel.left() - triage.right() < SCREEN.x / 4.0,
            "beside it: {triage:?}"
        );
    }

    /// The open list records its rect (egui's, over the game
    /// layer, its cursor too); closed, the rect is gone, so its old place is
    /// the world's again.
    ///
    /// Fails when the rect is not cleared on a frame: a closed list keeps
    /// egui's cursor over its old place.
    #[test]
    fn the_panel_shrinks_to_its_minimum_with_the_viewer_rows_collapsed() {
        // Opened narrow, the panel takes LIST_MIN_WIDTH, not the width of a row
        // of switches; the Viewer section starts closed and still holds every
        // switch. Fails when the switches go back into one `ui.horizontal`
        // (about 600 points).
        let ctx = egui::Context::default();
        let mut list = MapList::new();
        list.shot_width = Some(120.0);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..egui::RawInput::default()
        };
        for _ in 0..2 {
            let mut output = ctx.run_ui(input(), |ui| list.show(ui, None));
            output.textures_delta.clear();
        }
        let width = list.panel.expect("open").width();
        assert!(
            width <= super::LIST_MIN_WIDTH + 16.0,
            "the panel is {width} points wide"
        );
    }

    /// The list's scroll bar is at the panel's right edge, not beside the ids.
    ///
    /// Fails when the area is shrunk to its rows.
    #[test]
    fn the_scroll_bar_is_at_the_panels_edge() {
        let ctx = egui::Context::default();
        let mut list = MapList::new();
        list.shot_width = Some(320.0);
        let mut bars = Vec::new();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| list.show(ui, None));
            output.textures_delta.clear();
            bars = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) => Some(r.rect),
                    _ => None,
                })
                .filter(|r| r.width() < 12.0 && r.height() > 40.0)
                .collect();
        }
        let panel = list.panel.expect("the open list");
        assert!(!bars.is_empty(), "a bar is drawn");
        assert!(
            bars.iter().all(|r| panel.right() - r.right() < 20.0),
            "bars {bars:?}, panel {panel:?}"
        );
    }

    #[test]
    fn closing_the_list_clears_its_rect() {
        let ctx = egui::Context::default();
        let mut list = MapList::new();
        let run = |list: &mut MapList| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                list.show(ui, None);
            });
            output.textures_delta.clear();
        };
        run(&mut list);
        assert!(list.panel.is_some(), "open: its rect");
        list.open = false;
        run(&mut list);
        assert_eq!(list.panel, None, "closed: none");
    }
}
