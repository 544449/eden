//! The district list on the world's game layer: the HUD's `District` window
//! and the world map info panel's list (`eden_ui::game::district`), driven by
//! `eden_client::maps::world_map::district`'s rules.
//!
//! Fed each frame: the instance's `409 MapData` fields
//! (`MapMessage::InstanceInfo`: the session's mission, the instance type,
//! the instance id, the session language), the join's territory
//! (the current territory, [`DistrictHost::set_territories`]),
//! the account's home territory, the text language
//! (the permanent language), `AtoC 26`'s counts and `444`'s party errors.
//! Out: `CtoA 11` queries ([`DistrictHost::take_queries`]) and `CtoS 177`
//! travels (into `super::MapsHud`'s orders).
//!
//! - **The HUD window** exists while the instance type is 0 and
//!   the instance id is non-zero (the mobile
//!   layout, which also drops it, is off in Eden), with the instance as its
//!   origin. Its picks ask "travel?" and travel; its "other" entry opens
//!   the dialog, whose OK travels.
//! - **The info panel's list** is seeded with the preferred district type;
//!   its picks and the dialog's OK set the panel's `{territory, language,
//!   district}`, which its Travel sends.
//!
//! **Sends** (user actions): a list opened with no current
//! counts sends `CtoA 11 QueryInstanceCount` (`RequestUpdate`); a confirmed
//! pick or the dialog's Travel sends `CtoS 177 TravelMission {map,
//! territory, district, language, 1}` (the world map's path).
//!
//! `473 RedirectState` (not decoded) ends the travel wait in the client; Eden
//! ends it on `444`, on the travel confirm's No (`super::travel_warning`) and
//! on a new instance. **OURS:** with no preference 5/6
//! (`DistrictLastVisitedNonInternational*`) an international origin's "home"
//! entry is the home territory with its outpost language of the text language.
//!
//! Eden-original wiring; the rules are the two modules'
//! above.

use std::time::Instant;

use eden_client::maps::world_map::district::counts::{
    CountReport, DistrictCounts, GAME_TYPE_NONE, query_game_type,
};
use eden_client::maps::world_map::district::dialog::{Dialog, OpenOutcome};
use eden_client::maps::world_map::district::shortcuts::{Inputs, Open, Outcome, Shortcuts};
use eden_client::maps::world_map::district::{District, ListContext, PreferredInputs};
use eden_ui::game::district::{self as ui, DistrictWindow};
use eden_ui::game::district_dialog::{DialogInput, DistrictDialog};
use eden_ui::game::travel_confirm::TravelConfirm;
use eden_ui::game::{FrameId, Resources, Tree};

/// `409`'s instance fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceInfo {
    /// The session's mission.
    pub mission: u32,
    /// The instance type.
    pub map: u32,
    /// The instance id.
    pub district: u32,
    /// The session language.
    pub language: u32,
}

/// A `CtoA 11` to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountQuery {
    /// The mission.
    pub mission: u32,
    /// The territory.
    pub territory: i32,
    /// The zone's game type.
    pub game_type: u32,
}

/// Which list a dialog or confirm belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Hud,
    Panel,
}

/// One list: its drop list frame and the control's state.
#[derive(Debug)]
struct List {
    bar: FrameId,
    state: Shortcuts,
}

/// `owner`'s list, borrowing only the two holders.
fn list_of<'a>(
    hud: &'a mut Option<(DistrictWindow, List)>,
    panel: &'a mut Option<List>,
    owner: Owner,
) -> Option<&'a mut List> {
    match owner {
        Owner::Hud => hud.as_mut().map(|(_, l)| l),
        Owner::Panel => panel.as_mut(),
    }
}

/// The open dialog.
#[derive(Debug)]
struct OpenDialog {
    owner: Owner,
    ui: DistrictDialog,
    state: Dialog,
}

/// The district lists' host.
#[derive(Debug)]
pub struct DistrictHost {
    counts: DistrictCounts,
    epoch: Instant,
    /// `409`'s fields, once one arrived.
    info: Option<InstanceInfo>,
    /// The current territory.
    territory: i32,
    /// The home territory.
    home: i32,
    /// Preferences 4 and 3: the account blob's last outpost territory and
    /// language (0 when absent).
    prefs: [u32; 2],
    /// The permanent language.
    permanent_language: u32,
    hud: Option<(DistrictWindow, List)>,
    panel: Option<List>,
    /// The panel's chosen `{mission, territory, language, district}`.
    panel_choice: Option<District>,
    dialog: Option<OpenDialog>,
    confirm: Option<(Owner, TravelConfirm)>,
    queries: Vec<CountQuery>,
    travels: Vec<District>,
    /// Counts answered since the last frame.
    reports: Vec<CountReport>,
    /// A `444` since the last frame.
    party_error: bool,
    /// The shot keeps the HUD list open ([`DistrictHost::open_hud_list`]).
    shot_open: bool,
}

impl Default for DistrictHost {
    fn default() -> Self {
        Self {
            counts: DistrictCounts::default(),
            epoch: Instant::now(),
            info: None,
            territory: 0,
            home: 0,
            prefs: [0; 2],
            permanent_language: 0,
            hud: None,
            panel: None,
            panel_choice: None,
            dialog: None,
            confirm: None,
            queries: Vec::new(),
            travels: Vec::new(),
            reports: Vec::new(),
            party_error: false,
            shot_open: false,
        }
    }
}

/// Eden's bound on queued queries and answers (one per list open).
const MAX_QUEUED: usize = 16;

impl DistrictHost {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// `409 MapData` / `420`'s fields.
    pub fn set_instance(&mut self, info: InstanceInfo) {
        if self.info != Some(info) {
            // A new instance: the travel wait is over (its redirect landed),
            // ended at the next frame as a `444` ends it.
            self.info = Some(info);
            self.party_error = true;
        }
    }

    /// The instance's fields and the current territory.
    pub const fn instance(&self) -> Option<(InstanceInfo, i32)> {
        match self.info {
            Some(info) => Some((info, self.territory)),
            None => None,
        }
    }

    /// The current and home territories.
    pub fn set_territories(&mut self, current: i32, home: i32) {
        self.territory = current;
        self.home = home;
    }

    /// The account's district prefs, `[territory (4), language (3)]`.
    pub fn set_prefs(&mut self, prefs: [u32; 2]) {
        self.prefs = prefs;
    }

    /// The preferred district type's inputs but the mission's kind: the
    /// prefs, the current and home territories, and `409`'s language
    /// (the session language, 0 before one arrived).
    pub fn preferred_inputs(&self) -> PreferredInputs {
        PreferredInputs {
            pref_territory: self.prefs[0],
            pref_language: self.prefs[1],
            current: self.territory,
            home: self.home,
            mission_language: self.info.map_or(0, |i| i.language),
            kind: None,
        }
    }

    /// The text language (the permanent language: Eden's string
    /// service's, assumed).
    pub fn set_language(&mut self, language: u32) {
        self.permanent_language = language;
    }

    /// `AtoC 26`'s counts.
    pub fn report(&mut self, reports: Vec<CountReport>) {
        for r in reports {
            if self.reports.len() >= MAX_QUEUED {
                self.reports.remove(0);
            }
            self.reports.push(r);
        }
    }

    /// `444`: the travel wait ends.
    pub fn party_error(&mut self) {
        self.party_error = true;
    }

    /// The travel confirm's No: the wait ends and the origin is re-selected.
    pub fn redirection_reset(&mut self) {
        self.party_error = true;
    }

    /// The `CtoA 11` queries since the last call.
    pub fn take_queries(&mut self) -> Vec<CountQuery> {
        std::mem::take(&mut self.queries)
    }

    /// The travels since the last call (`CtoS 177`).
    pub fn take_travels(&mut self) -> Vec<District> {
        std::mem::take(&mut self.travels)
    }

    /// The info panel's chosen tuple, for its Travel.
    pub const fn panel_choice(&self) -> Option<District> {
        self.panel_choice
    }

    fn ctx(&self, origin_kind: Option<u32>) -> ListContext {
        ListContext {
            home: self.home,
            current: self.territory,
            permanent_language: self.permanent_language,
            origin_kind,
        }
    }

    /// The instance the player is in, `{mission, curr territory, language,
    /// instance}`.
    fn current(&self) -> Option<District> {
        let i = self.info?;
        Some(District {
            mission: i.mission,
            territory: self.territory,
            language: i.language,
            district: i.district,
        })
    }

    /// One frame. `panel` is the open info panel's district list and
    /// `{mission, preferred territory, language}`.
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        panel: Option<(FrameId, District)>,
    ) {
        let now = self.now_ms();
        let tables = super::map_tables();
        let kind = |m: u32| tables.zone(m).map(|z| z.kind);
        self.counts.trim(now);
        // The HUD window. The mobile interface has none.
        let want_hud = self.current().filter(|_| {
            !tree.is_mobile()
                && self
                    .info
                    .is_some_and(|i| i.map == eden_client::instance::OUTPOST && i.district != 0)
        });
        let live = self
            .hud
            .as_ref()
            .is_some_and(|(w, _)| tree.rect(w.frame).is_some());
        match (want_hud, live) {
            (Some(_), false) => {
                if let Some((w, _)) = self.hud.take() {
                    w.close(tree);
                }
                let window = DistrictWindow::open(tree);
                let bar = window.bar;
                self.hud = Some((
                    window,
                    List {
                        bar,
                        state: Shortcuts::new(true),
                    },
                ));
            }
            (None, true) => {
                if let Some((w, _)) = self.hud.take() {
                    w.close(tree);
                }
            }
            _ => {}
        }
        if let (Some(origin), Some((_, list))) = (want_hud, self.hud.as_mut()) {
            let ctx = ListContext {
                home: self.home,
                current: self.territory,
                permanent_language: self.permanent_language,
                origin_kind: kind(origin.mission),
            };
            let inputs = Inputs {
                counts: &self.counts,
                now_ms: now,
                ctx: &ctx,
            };
            let enabled = list.state.enabled();
            if list.state.set_origin(origin, enabled, &inputs) {
                ui::close_list(tree, list.bar);
            }
        }
        // The info panel's list: its origin is the panel's seed.
        if let Some((bar, seed)) = panel {
            if self.panel.as_ref().is_none_or(|p| p.bar != bar) {
                self.panel = Some(List {
                    bar,
                    state: Shortcuts::new(false),
                });
                self.panel_choice = Some(seed);
            }
            if let Some(list) = self.panel.as_mut() {
                let ctx = ListContext {
                    home: self.home,
                    current: self.territory,
                    permanent_language: self.permanent_language,
                    origin_kind: kind(seed.mission),
                };
                let inputs = Inputs {
                    counts: &self.counts,
                    now_ms: now,
                    ctx: &ctx,
                };
                let enabled = list.state.enabled();
                if list.state.set_origin(seed, enabled, &inputs) {
                    ui::close_list(tree, list.bar);
                    // A port change re-seeds the panel.
                    self.panel_choice = Some(seed);
                }
            }
        } else {
            self.panel = None;
            self.panel_choice = None;
        }
        self.counts_landed(tree, now);
        self.counts_lapsed(tree, now);
        if std::mem::take(&mut self.party_error) {
            self.travel_ended(now);
        }
        self.list_inputs(tree, Owner::Hud, now);
        self.list_inputs(tree, Owner::Panel, now);
        self.dialog_inputs(tree, now);
        self.confirm_input(tree, now);
        self.sync(tree, res, now);
    }

    fn list_mut(&mut self, owner: Owner) -> Option<&mut List> {
        list_of(&mut self.hud, &mut self.panel, owner)
    }

    /// The counts that landed: each list waiting on them opens.
    fn counts_landed(&mut self, tree: &mut Tree, now: u64) {
        for r in std::mem::take(&mut self.reports) {
            if !self.counts.report(r.mission, r.territory, r.counts, now) {
                continue;
            }
            tracing::info!(
                mission = r.mission,
                territory = r.territory,
                "district list: AtoC 26 counts"
            );
            let ctx = self.ctx(super::map_tables().zone(r.mission).map(|z| z.kind));
            for owner in [Owner::Hud, Owner::Panel] {
                let counts = &self.counts;
                let list = list_of(&mut self.hud, &mut self.panel, owner);
                if let Some(list) = list {
                    let inputs = Inputs {
                        counts,
                        now_ms: now,
                        ctx: &ctx,
                    };
                    if list.state.on_counts(r.mission, r.territory, &inputs) {
                        let keys = keys_of(&list.state);
                        ui::set_entries(tree, list.bar, &keys, list.state.selected().unwrap_or(0));
                        tree.set_enabled(list.bar, true);
                        ui::open_list(tree, list.bar);
                    }
                }
            }
            if let Some(d) = self.dialog.as_mut()
                && d.state.on_counts(r.mission, r.territory, &self.counts, now)
            {
                sync_dialog(tree, d);
                ui::open_list(tree, d.ui.list(2));
            }
        }
    }

    /// OURS: the queries refused or unanswered (`DistrictCounts::lapse`):
    /// each list waiting on them is enabled again, closed; no send.
    fn counts_lapsed(&mut self, tree: &mut Tree, now: u64) {
        for (mission, territory) in self.counts.lapse(now) {
            tracing::info!(mission, territory, "district list: CtoA 11 unanswered");
            let ctx = self.ctx(super::map_tables().zone(mission).map(|z| z.kind));
            for owner in [Owner::Hud, Owner::Panel] {
                let counts = &self.counts;
                let list = list_of(&mut self.hud, &mut self.panel, owner);
                if let Some(list) = list {
                    let inputs = Inputs {
                        counts,
                        now_ms: now,
                        ctx: &ctx,
                    };
                    if list.state.on_unanswered(mission, territory, &inputs) {
                        let keys = keys_of(&list.state);
                        ui::set_entries(tree, list.bar, &keys, list.state.selected().unwrap_or(0));
                        tree.set_enabled(list.bar, true);
                    }
                }
            }
            if let Some(d) = self.dialog.as_mut()
                && d.state.on_unanswered(mission, territory, &self.counts, now)
            {
                sync_dialog(tree, d);
            }
        }
    }

    fn travel_ended(&mut self, now: u64) {
        let ctx = self.ctx(None);
        for owner in [Owner::Hud, Owner::Panel] {
            let counts = &self.counts;
            let list = list_of(&mut self.hud, &mut self.panel, owner);
            if let Some(list) = list {
                list.state.travel_ended(&Inputs {
                    counts,
                    now_ms: now,
                    ctx: &ctx,
                });
            }
        }
    }

    /// A list's click and pick.
    fn list_inputs(&mut self, tree: &mut Tree, owner: Owner, now: u64) {
        let current = self.current().unwrap_or_default();
        let origin_kind = self
            .list_mut(owner)
            .and_then(|l| l.state.origin())
            .and_then(|o| super::map_tables().zone(o.mission).map(|z| z.kind));
        let ctx = self.ctx(origin_kind);
        let counts = &mut self.counts;
        let list = list_of(&mut self.hud, &mut self.panel, owner);
        let Some(list) = list else {
            return;
        };
        if ui::take_click(tree, list.bar) && !ui::list_open(tree, list.bar) {
            match list.state.on_open(counts, now, &ctx) {
                Open::Now => {
                    let keys = keys_of(&list.state);
                    ui::set_entries(tree, list.bar, &keys, list.state.selected().unwrap_or(0));
                    ui::open_list(tree, list.bar);
                }
                Open::Wait(query) => {
                    ui::close_list(tree, list.bar);
                    if let Some(q) = query {
                        let game_type = super::map_tables()
                            .zone(q.mission)
                            .map_or(GAME_TYPE_NONE, |z| query_game_type(z.kind));
                        tracing::info!(
                            mission = q.mission,
                            territory = q.territory,
                            game_type,
                            "district list: CtoA 11 QueryInstanceCount queued"
                        );
                        if self.queries.len() < MAX_QUEUED {
                            self.queries.push(CountQuery {
                                mission: q.mission,
                                territory: q.territory,
                                game_type,
                            });
                        }
                    }
                }
                Open::Never => {}
            }
        }
        let Some(row) = ui::take_pick(tree, list.bar) else {
            return;
        };
        let inputs = Inputs {
            counts,
            now_ms: now,
            ctx: &ctx,
        };
        let outcome = list.state.pick(row, &current, &inputs);
        self.outcome(tree, owner, outcome, now);
    }

    fn outcome(&mut self, tree: &mut Tree, owner: Owner, outcome: Outcome, now: u64) {
        match outcome {
            Outcome::None => {}
            Outcome::Notify(d) => {
                tracing::info!(?d, "district list: the panel's district");
                self.panel_choice = Some(d);
            }
            Outcome::Confirm(_) => {
                if let Some((_, old)) = self.confirm.take() {
                    old.close(tree);
                }
                self.confirm = Some((owner, TravelConfirm::open(tree)));
            }
            Outcome::Dialog(s) => {
                if let Some(old) = self.dialog.take() {
                    old.ui.close(tree);
                }
                let ctx = self.ctx(super::map_tables().zone(s.mission).map(|z| z.kind));
                let state = Dialog::open(&s, &self.counts, now, &ctx);
                let ui = DistrictDialog::open(tree, owner == Owner::Hud);
                let mut d = OpenDialog { owner, ui, state };
                sync_dialog(tree, &mut d);
                self.dialog = Some(d);
            }
            Outcome::Travel(d) => {
                tracing::info!(
                    mission = d.mission,
                    territory = d.territory,
                    language = d.language,
                    district = d.district,
                    "district list: CtoS 177 TravelMission queued"
                );
                if self.travels.len() < MAX_QUEUED {
                    self.travels.push(d);
                }
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one dialog's input sequence")]
    fn dialog_inputs(&mut self, tree: &mut Tree, now: u64) {
        let Some(mut d) = self.dialog.take() else {
            return;
        };
        let ctx = self.ctx(super::map_tables().zone(d.state.mission).map(|z| z.kind));
        let mut inputs = d.ui.take_inputs(tree);
        if !d.ui.is_live(tree) {
            inputs.push(DialogInput::Cancel);
        }
        let mut changed = None;
        let mut finished = None;
        for input in inputs {
            match input {
                DialogInput::Ok => {
                    finished = Some(d.state.selected());
                }
                DialogInput::Cancel => finished = Some(None),
                DialogInput::OpenList(2) => {
                    if ui::list_open(tree, d.ui.list(2)) {
                        continue;
                    }
                    match d.state.on_open(&mut self.counts, now) {
                        OpenOutcome::Open => {
                            sync_dialog(tree, &mut d);
                            ui::open_list(tree, d.ui.list(2));
                        }
                        OpenOutcome::Wait { mission, territory } => {
                            ui::close_list(tree, d.ui.list(2));
                            let game_type = super::map_tables()
                                .zone(mission)
                                .map_or(GAME_TYPE_NONE, |z| query_game_type(z.kind));
                            if self.queries.len() < MAX_QUEUED {
                                tracing::info!(
                                    mission,
                                    territory,
                                    game_type,
                                    "district dialog: CtoA 11 QueryInstanceCount queued"
                                );
                                self.queries.push(CountQuery {
                                    mission,
                                    territory,
                                    game_type,
                                });
                            }
                            sync_dialog(tree, &mut d);
                        }
                    }
                }
                DialogInput::OpenList(child) => {
                    let bar = d.ui.list(child);
                    if !ui::list_open(tree, bar) {
                        ui::open_list(tree, bar);
                    }
                }
                DialogInput::Pick(child, row) => {
                    changed = match child {
                        4 => d.state.pick_region(row, &self.counts, now, &ctx),
                        3 => d.state.pick_language(row, &self.counts, now),
                        _ => d.state.pick_instance(row),
                    };
                    sync_dialog(tree, &mut d);
                }
            }
        }
        let owner = d.owner;
        if let Some(chosen) = changed {
            let counts = &self.counts;
            if let Some(list) = list_of(&mut self.hud, &mut self.panel, owner) {
                list.state.dialog_changed(
                    chosen,
                    &Inputs {
                        counts,
                        now_ms: now,
                        ctx: &ctx,
                    },
                );
            }
        }
        let Some(result) = finished else {
            self.dialog = Some(d);
            return;
        };
        d.ui.close(tree);
        let counts = &self.counts;
        let outcome = list_of(&mut self.hud, &mut self.panel, owner).map(|list| {
            let inputs = Inputs {
                counts,
                now_ms: now,
                ctx: &ctx,
            };
            if let Some(chosen) = result {
                list.state.dialog_ok(chosen, &inputs)
            } else {
                list.state.dialog_cancel(&inputs);
                Outcome::None
            }
        });
        if let Some(o) = outcome {
            self.outcome(tree, owner, o, now);
        }
    }

    fn confirm_input(&mut self, tree: &mut Tree, now: u64) {
        let Some((owner, confirm)) = self.confirm.take() else {
            return;
        };
        let Some(yes) = confirm.take_answer(tree) else {
            self.confirm = Some((owner, confirm));
            return;
        };
        confirm.close(tree);
        let ctx = self.ctx(None);
        let counts = &self.counts;
        let outcome = list_of(&mut self.hud, &mut self.panel, owner).map(|list| {
            list.state.confirm(
                yes,
                &Inputs {
                    counts,
                    now_ms: now,
                    ctx: &ctx,
                },
            )
        });
        if let Some(o) = outcome {
            self.outcome(tree, owner, o, now);
        }
    }

    /// The lists' entries, selection, enable and the HUD window's size.
    fn sync(&mut self, tree: &mut Tree, res: &mut Resources, _now: u64) {
        if let Some((window, list)) = self.hud.as_ref() {
            let keys = keys_of(&list.state);
            ui::set_entries(tree, list.bar, &keys, list.state.selected().unwrap_or(0));
            tree.set_enabled(list.bar, list.state.enabled());
            // Sized (and shown) once its entries are measured.
            if let Some(widest) = ui::widest(tree, res, &keys) {
                let native = ui::native_size(tree, widest);
                window.size_to(tree, native);
            }
            if self.shot_open && !ui::list_open(tree, list.bar) {
                ui::open_list(tree, list.bar);
            }
        }
        if let Some(list) = self.panel.as_ref() {
            let keys = keys_of(&list.state);
            ui::set_entries(tree, list.bar, &keys, list.state.selected().unwrap_or(0));
            tree.set_enabled(list.bar, list.state.enabled());
        }
        if let Some(d) = self.dialog.as_mut() {
            d.ui.layout(tree, Some(res));
        }
    }

    /// Shot setup (`crate::ingame_shot`): the HUD list opens as a click with
    /// current counts would, and stays open (a size change closes a list,
    /// so it is reopened while the strings land).
    pub fn open_hud_list(&mut self) {
        self.shot_open = true;
    }

    /// Shot setup: the HUD list's "more options" entry picked, the dialog
    /// open on it.
    pub fn open_hud_dialog(&mut self, tree: &mut Tree) {
        self.shot_pick(
            tree,
            eden_client::maps::world_map::district::EntryKind::Other,
        );
    }

    /// Shot setup: the HUD list's first district entry picked (the travel
    /// confirm opens when it is not the current district).
    pub fn open_hud_confirm(&mut self, tree: &mut Tree) {
        self.shot_pick(
            tree,
            eden_client::maps::world_map::district::EntryKind::District,
        );
    }

    /// Shot setup: the HUD list's first entry of `kind` picked.
    fn shot_pick(
        &mut self,
        tree: &mut Tree,
        kind: eden_client::maps::world_map::district::EntryKind,
    ) {
        let now = self.now_ms();
        let current = self.current().unwrap_or_default();
        let origin_kind = self
            .hud
            .as_ref()
            .and_then(|(_, l)| l.state.origin())
            .and_then(|o| super::map_tables().zone(o.mission).map(|z| z.kind));
        let ctx = self.ctx(origin_kind);
        let counts = &self.counts;
        let outcome = self.hud.as_mut().and_then(|(_, list)| {
            let other = list.state.entries().iter().position(|e| e.kind == kind)?;
            Some(list.state.pick(
                other,
                &current,
                &Inputs {
                    counts,
                    now_ms: now,
                    ctx: &ctx,
                },
            ))
        });
        if let Some(o) = outcome {
            self.outcome(tree, Owner::Hud, o, now);
        }
    }

    /// Shot setup: counts for `(mission, territory)` as an answer would
    /// leave them (invented).
    pub fn seed_counts(&mut self, mission: u32, territory: i32, counts: [u32; 11]) {
        let now = self.now_ms();
        let _ = self.counts.request(mission, territory, now);
        let _ = self.counts.report(mission, territory, counts, now);
    }
}

/// A list's entry texts, one per entry (an entry without a text shows "any").
fn keys_of(state: &Shortcuts) -> Vec<eden_client::ui_strings::StringKey> {
    use eden_client::maps::world_map::district::ENTRY_ANY;
    use eden_client::ui_strings::StringKey;
    state
        .entries()
        .iter()
        .map(|e| e.key().unwrap_or(StringKey::Id(ENTRY_ANY)))
        .collect()
}

/// The dialog's three lists from its state.
fn sync_dialog(tree: &mut Tree, d: &mut OpenDialog) {
    use eden_client::ui_strings::StringKey;
    let s = &d.state;
    let ids = |v: Vec<u32>| v.into_iter().map(StringKey::Id).collect::<Vec<_>>();
    d.ui.set_list(
        tree,
        4,
        &ids(s.region_keys()),
        s.region.unwrap_or(0),
        s.list_enabled(s.regions.len()),
    );
    d.ui.set_list(
        tree,
        3,
        &ids(s.language_keys()),
        s.language.unwrap_or(0),
        s.list_enabled(s.languages.len()),
    );
    d.ui.set_list(
        tree,
        2,
        &s.instance_keys(),
        s.instance.unwrap_or(0),
        s.list_enabled(s.instances.len()),
    );
    d.ui.show_languages(tree, s.languages_shown());
}

#[cfg(test)]
mod instance_tests {
    use super::{DistrictHost, InstanceInfo};

    /// A new instance ends the travel wait (as the docs say), so a district
    /// hop that keeps the HUD window leaves the list enabled; the same
    /// instance again does not. **Fails if** `set_instance` only stores it.
    #[test]
    fn a_new_instance_ends_the_travel_wait() {
        let mut host = DistrictHost::default();
        let info = InstanceInfo {
            mission: 81,
            map: 1,
            district: 2,
            language: 0,
        };
        host.set_instance(info);
        assert!(std::mem::take(&mut host.party_error), "the wait ends");
        host.set_instance(info);
        assert!(!host.party_error, "the same instance: nothing");
        host.set_instance(InstanceInfo {
            district: 3,
            ..info
        });
        assert!(host.party_error, "another district: the wait ends");
    }
}
