//! GWToolbox's Pcons window in the world: the session's state into
//! `eden_client::pcons::PconWorld` each frame, its decisions out as `CtoS 126
//! UseItem` — **a guarded automatic send**: only with the window's master
//! switch on (off at every start, never saved), the pcon enabled, in an
//! explorable area (never an outpost), rate-limited by GWToolbox's delays, one
//! item per decision, each logged with its reason — and
//! `eden_ui::game::pcons::PconsWindow` while `EdenPconsWindow` is on.
//!
//! Inputs, and what is assumed: the map is the session's mission, the instance
//! type the name context's; the player's death is the party window's status
//! bit; "moving" is not known here (false: it only feeds the City rule, which
//! the outpost guard never reaches); every player's agent is the party feed's
//! player table; "party loaded" is my party being in the table; the items are
//! the carried bags 0–3 (GWToolbox's Backpack … Bag 2) with their `model_id`
//! from the high detail (an item without one matches no pcon).
//!
//! The elite areas' auto-disable (`EliteArea`, fed the
//! map, `188 QuestGoalComplete` and the player's point), the window's
//! "Off @ end" / "Off @ boss" boxes, the storage counts in an outpost
//! (storage panes 1–14), Shift+click categories, "Tick with pcons" (an
//! outpost's master click also sends the party ready signal, a click send)
//! and the lunar skills kept off the effect monitor.
//!
//! Eden-original glue; the rules are `eden_client::pcons`'.

use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::eden_text::EdenText;
use eden_client::inventory::ItemOrder;
use eden_client::inventory::tools::uses;
use eden_client::options::{EdenPref, PrefId};
use eden_client::pcons::{
    Completion, CompletionSettings, EliteArea, Instance, LowWarning, Pcon, PconEvent, PconItem,
    PconSettings, PconSlot, PconWorld, PconsState, Player, Refiller, count,
};
use eden_link::game::{CharacterMisc, ItemMessage, MissionMessage};
use eden_ui::game::pcons::{PconCell, PconsNotify, PconsView, PconsWindow, model_icon};
use eden_ui::game::{Notify, Tree};

/// The carried bags GWToolbox reads (`Bag::Backpack` … `Bag::Bag_2`), as
/// bag slots.
const CARRIED_BAGS: std::ops::Range<u8> = 0..4;
/// The storage panes `quantity_storage` reads (`Bag::Storage_1` …
/// `Storage_14`), as bag slots.
const STORAGE_BAGS: std::ops::Range<u8> =
    eden_client::inventory::STORAGE_FIRST..eden_client::inventory::STORAGE_FIRST + 14;
/// `UpdateRefill`'s wait for a move (`> 20000`).
const REFILL_TIMEOUT_MS: u64 = 20_000;
/// Milliseconds per second.
const MS_PER_SECOND: f32 = 1000.0;

/// The state and the window.
#[derive(Debug)]
pub(crate) struct PconsHost {
    state: Option<PconsState>,
    window: Option<PconsWindow>,
    /// The clock's zero.
    epoch: Instant,
    /// The shot page's fixed view (no session).
    shot: Option<PconsView>,
    /// The map (mission, instance type) last seen, and the
    /// last loaded map's instance type (`MapChanged`'s
    /// `previous_instance_type`).
    seen: Option<(Option<u32>, MissionMap)>,
    loaded: Option<MissionMap>,
    /// The elite areas' auto-disable.
    elite: EliteArea,
    /// The player's game-plane point (`crate::map_view`).
    player_xy: Option<[f32; 2]>,
    /// The master switch as "Tick with pcons" last saw it.
    last_master: bool,
    /// "Toggle Pcons per character"'s slots, read from
    /// their file once, and the map they were last picked on.
    by_char: Option<eden_client::pcons::by_character::ByCharacter>,
    by_char_seen: Option<(Option<u32>, MissionMap)>,
    /// Whether the slots' file did not read: then not saved over.
    by_char_held: eden_base::saved_file::Held,
    /// The refill in flight: its pcon, when it was sent,
    /// and the carried count then.
    refill: Option<(PconSlot, u64, u32)>,
    /// The refillers' outpost count checks.
    refill_checks: eden_client::pcons::refiller::RefillerChecks,
}

impl Default for PconsHost {
    fn default() -> Self {
        Self {
            state: None,
            window: None,
            epoch: Instant::now(),
            shot: None,
            seen: None,
            loaded: None,
            elite: EliteArea::default(),
            player_xy: None,
            last_master: false,
            by_char: None,
            by_char_seen: None,
            by_char_held: eden_base::saved_file::Held::default(),
            refill: None,
            refill_checks: eden_client::pcons::refiller::RefillerChecks::default(),
        }
    }
}

/// The per-character slots' file.
const BY_CHARACTER_FILE: &str = "pcons_by_character.txt";
/// The most bytes read of it ([`MAX_SLOTS`] slots are under 40 KiB).
///
/// [`MAX_SLOTS`]: eden_client::pcons::by_character::MAX_SLOTS
const BY_CHARACTER_MAX_BYTES: u64 = 64 << 10;

/// The slots' file's text as its slots.
fn decode_by_character(
    text: &str,
) -> Result<eden_client::pcons::by_character::ByCharacter, &'static str> {
    use eden_client::pcons::by_character::{ByCharacter, HEADER};
    if text.starts_with(HEADER) {
        Ok(ByCharacter::decode(text))
    } else {
        Err("not a pcons file (or another version)")
    }
}

/// The slots' file; in a test build only in the test's own directory (a
/// test never touches the user's files).
fn by_character_path() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        super::account_inv::test_root().map(|r| r.join(BY_CHARACTER_FILE))
    } else {
        eden_base::profile::data_file(BY_CHARACTER_FILE)
    }
}

/// The session's instance type as the pcons read it.
const fn instance(map: MissionMap) -> Instance {
    match map {
        MissionMap::Outpost => Instance::Outpost,
        MissionMap::Explorable => Instance::Explorable,
        MissionMap::Loading => Instance::Loading,
    }
}

/// Seconds left as whole ms.
fn ms(seconds: Option<f32>) -> Option<u32> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0, saturating"
    )]
    seconds.map(|s| (s.max(0.0) * MS_PER_SECOND) as u32)
}

impl PconsHost {
    /// Whole ms since [`Self::epoch`].
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The shot page: the window with every pcon, three enabled, invented
    /// counts, the master switch on. Nothing is decided.
    /// `collapsed`: collapsed to its caption (the tick shows).
    pub(crate) fn open_shot(&mut self, tree: &mut Tree, collapsed: bool) {
        /// Invented counts per cell, cycling.
        const COUNTS: [u32; 4] = [12, 3, 0, 25];
        self.close(tree);
        let cells = Pcon::ALL
            .iter()
            .zip(COUNTS.iter().cycle())
            .map(|(&pcon, &n)| PconCell {
                pcon: pcon.into(),
                enabled: matches!(pcon, Pcon::Essence | Pcon::Grail | Pcon::Armor),
                count: Some(n),
                icon: Some(model_icon(pcon)),
                threshold: pcon.threshold(),
                // The storage counts and both boxes shown on the page.
                storage: Some(n.saturating_mul(4)),
            })
            // Three refillers ticked visible: two with their icons, one by
            // name (the longest name among them).
            .chain(
                [
                    Refiller::ResScroll,
                    Refiller::Honeycomb,
                    Refiller::ImperialGuard,
                ]
                .into_iter()
                .map(|r| PconCell {
                    pcon: r.into(),
                    enabled: r == Refiller::Honeycomb,
                    count: Some(r.threshold() >> 1),
                    icon: r
                        .model_file_id()
                        .map(eden_ui::game::inventory::SlotItem::model_image),
                    threshold: r.threshold(),
                    storage: Some(r.threshold()),
                }),
            )
            .collect();
        let view = PconsView {
            master: true,
            cells,
            per_row: eden_ui::game::pcons::ITEMS_PER_ROW,
            cell_px: eden_client::pcons::CELL_SIZE_PX[0],
            enabled_bg: eden_ui::game::pcons::ENABLED_BG,
            show_master: true,
            off_end: Some(true),
            off_boss: Some(false),
            title_status: true,
        };
        let window = PconsWindow::open(tree, &view);
        if collapsed && tree.set_collapsed(window.window, true) {
            window.update(tree, &view);
        }
        self.window = Some(window);
        self.shot = Some(view);
    }

    /// Closes the window (a shot page's reset).
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.shot = None;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }
}

impl super::WorldUi {
    /// The GWToolbox ports' frame step: the Alcohol widget, then the
    /// Pcons window (which reads its drunk level).
    pub(super) fn gwtb_frame(&mut self, tree: &mut Tree) {
        self.alcohol_frame(tree);
        self.pcons_frame(tree);
        // The item tip's account-inventory recap.
        self.account_recap_frame();
        // The item tip's Nicholas line.
        self.nicholas_frame();
        // The faction warning and the Favor overlay.
        self.faction_warning_frame(tree);
        self.favor_frame(tree);
        // GWToolbox's Playbooks.
        self.playbook_frame(tree);
        // GWToolbox's Backup module (after the Options' buttons were read).
        self.backup_frame(tree);
        // The settings share's export picker.
        self.share.frame(tree, &mut self.options);
        // `/tb save` / `/tb load`'s lines.
        for (text, num) in self.share.take_lines() {
            let line = eden_client::eden_text::resolve(text, num, self.chat_language());
            self.cmd_text(&line);
        }
        // GWToolbox's Teamspeak 3 and 5 modules.
        self.ts_frame(tree);
        // GWToolbox's Twitch module.
        self.twitch_frame(tree);
        // The party damage meter.
        self.damage_frame(tree);
        self.skill_stats_frame(tree);
        // GWToolbox's automatic senders; the trader values.
        self.auto_sends_frame();
        // The defeat dialog (`DlgRedirect`).
        self.redirect_dialog_frame(tree);
        // `/useskill`'s loop (started only by the typed line).
        self.use_skill_frame(tree);
        // The played character's Melandru's Accord badge.
        let trader = eden_client::qol::trader_quotes::PriceSwitches::from_prefs(
            self.options.prefs(),
            self.qol_melandrus_accord(),
        );
        self.inventory_host.set_trader_switches(trader);
    }

    /// The GWToolbox windows' notifies: the Pcons window's and the skill
    /// statistics' close boxes (the damage meter has none, a widget).
    pub(super) fn gwtb_notify(&mut self, notify: Notify) -> bool {
        self.pcons_notify(notify)
            || self.skill_stats_notify(notify)
            || self.account_inv_notify(notify)
            || self.daily_notify(notify)
            || self.enter_prompt_notify(notify)
            || self.explore_notify(notify)
            || self.tb_reset_notify(notify)
            || self.completion_notify(notify)
            || self.audio_notify(notify)
            // The bug report window.
            || self.bug_notify(notify)
            || self.playstyle_notify(notify)
            // The Backup module's restore question.
            || self.backup_notify(notify)
            // The settings share's export picker.
            || self.share.notify(notify)
            // The Materials window.
            || self.materials_notify(notify)
            // The Target Info window's wiki links.
            || self.target_info_notify(notify)
    }

    /// GWToolbox's "Refill from storage"
    /// (`refill_if_below_threshold`, `Pcon::UpdateRefill` `Pcons.cpp`
    /// 456–548): in an outpost, with the master switch on, each enabled pcon
    /// short of its threshold brings stacks from storage into the bags
    /// (`eden_client::pcons::refill_take`, placed by GWToolbox's
    /// `InventoryManager` rules, `storage_move::plan_batch`), one move in
    /// flight at a time until its count changes (20 s timeout). **Sends**
    /// item moves (`CtoS 114/117`) on its own switch (off).
    fn pcons_refill(
        &mut self,
        now: u64,
        map: MissionMap,
        master: bool,
        enabled: impl Fn(PconSlot) -> bool,
        items: &[PconItem],
        order: &[(PconSlot, u32)],
    ) {
        let on = self.options.pref(PrefId::Eden(EdenPref::PconsRefill)) != 0;
        if !on || !master || map != MissionMap::Outpost {
            self.pcons.refill = None;
            return;
        }
        if let Some((pcon, started, before)) = self.pcons.refill {
            if count(pcon, items) == before && now.saturating_sub(started) <= REFILL_TIMEOUT_MS {
                return; // Still waiting for the move.
            }
            if now.saturating_sub(started) > REFILL_TIMEOUT_MS {
                tracing::warn!(pcon = pcon.key(), "pcons: timed out refilling");
            }
            self.pcons.refill = None;
        }
        let storage = self.pcon_storage_items();
        let Some((pcon, (item, quantity))) =
            order
                .iter()
                .filter(|&&(p, _)| enabled(p))
                .find_map(|&(p, threshold)| {
                    eden_client::pcons::refill_take(p, threshold, items, &storage).map(|t| (p, t))
                })
        else {
            return;
        };
        let size = self.storage_sizing(u16::MAX);
        let host = &self.inventory_host;
        let Some(inv) = host.player_inventory() else {
            return;
        };
        let lookup = |i: u32| host.item(i);
        let prefs = eden_client::qol::QolPrefs::from_prefs(self.options.prefs()).storage;
        let orders = eden_client::qol::storage_move::plan_batch(
            inv,
            &lookup,
            (None, prefs),
            size.material_max,
            |batch| {
                batch.to_inventory(item, u16::try_from(quantity).unwrap_or(u16::MAX));
            },
        );
        if orders.is_empty() {
            // `FindVacantStackOrSlotInInventory` failed: no room.
            tracing::info!(pcon = pcon.key(), "pcons: no room to refill");
            return;
        }
        tracing::info!(
            pcon = pcon.key(),
            quantity,
            "pcons: refilled from storage (CtoS 114/117)"
        );
        self.pcons.refill = Some((pcon, now, count(pcon, items)));
        self.inventory_host.push_orders(orders);
    }

    /// The carried items, bag then slot order.
    fn pcon_items(&mut self) -> Vec<PconItem> {
        let mut items = Vec::new();
        for bag in CARRIED_BAGS {
            for id in self.inventory_host.bag_contents(bag).0 {
                let Some(item) = self.inventory_host.item(id) else {
                    continue;
                };
                let Some(model) = item.high.as_ref().map(|h| h.model_id) else {
                    continue;
                };
                let it = PconItem {
                    item: id,
                    model,
                    file: item.data.file_id,
                    quantity: u32::from(item.quantity),
                    uses: uses(item),
                };
                items.push(it);
            }
        }
        items
    }

    /// The storage panes' items (`quantity_storage`'s bags).
    fn pcon_storage_items(&self) -> Vec<PconItem> {
        let mut items = Vec::new();
        for bag in STORAGE_BAGS {
            for id in self.inventory_host.bag_contents(bag).0 {
                let Some(item) = self.inventory_host.item(id) else {
                    continue;
                };
                let Some(model) = item.high.as_ref().map(|h| h.model_id) else {
                    continue;
                };
                items.push(PconItem {
                    item: id,
                    model,
                    file: item.data.file_id,
                    quantity: u32::from(item.quantity),
                    uses: uses(item),
                });
            }
        }
        items
    }

    /// (as GWToolbox): `SetEnabled`'s "Tick with pcons":
    /// whenever the master switch changes, by any path, in an outpost and
    /// with the setting, the party ready signal follows it (`Tick(enabled)`,
    /// a send on the change).
    fn pcons_tick_with_master(&mut self) {
        let Some(on) = self.pcons.state.as_ref().map(PconsState::master) else {
            return;
        };
        if std::mem::replace(&mut self.pcons.last_master, on) == on {
            return;
        }
        let tick = self
            .options
            .pref(PrefId::Eden(EdenPref::PconsTickWithPcons))
            != 0;
        if tick && self.name_context.map == Some(MissionMap::Outpost) {
            tracing::info!(on, "pcons: party ready signal (tick with pcons)");
            self.requests.push(super::WorldRequest::Party(
                eden_client::session::flow::PartyCommand::Signal(on),
            ));
        }
    }

    /// The player's point (`crate::map_view`, each frame).
    pub fn set_pcons_player_xy(&mut self, at: Option<[f32; 2]>) {
        self.pcons.player_xy = at;
    }

    /// "Hide Spiritual Possession and Lucky Aura"
    /// (`suppress_lunar_skills`): `messages` without the lunar skills' adds
    /// (`kEffectAdd`, `AddExternalBond` blocked), or `None` with the
    /// setting off or nothing to drop.
    pub(super) fn pcons_hide_lunar(
        &self,
        messages: &[eden_link::game::BuffMessage],
    ) -> Option<Vec<eden_link::game::BuffMessage>> {
        use eden_link::game::BuffMessage as B;
        if self
            .options
            .pref(PrefId::Eden(EdenPref::PconsHideLunarSkills))
            == 0
        {
            return None;
        }
        let lunar =
            |skill: u16| eden_client::pcons::effect::LUNAR_SKILLS.contains(&u32::from(skill));
        let hidden = |m: &B| match *m {
            B::SourceAdd { skill, .. }
            | B::TargetAdd { skill, .. }
            | B::TargetAddTimed { skill, .. } => lunar(skill),
            _ => false,
        };
        messages
            .iter()
            .any(hidden)
            .then(|| messages.iter().filter(|m| !hidden(m)).copied().collect())
    }

    /// The world's frame step: one decision, its sends, the window.
    pub(super) fn pcons_frame(&mut self, tree: &mut Tree) {
        if self.pcons.shot.is_some() {
            return;
        }
        let now = self.pcons.now();
        let items = self.pcon_items();
        // A cinematic's start since the last frame (`OnCinematic`).
        if self.cinematic.take_play_started() {
            self.pcons_completion(Completion::Cinematic);
        }
        self.pcons_step(tree, now, &items);
    }

    /// [`Self::pcons_frame`] at `now` ms over the carried `items`.
    #[allow(clippy::too_many_lines, reason = "one pcons step over every kind")]
    fn pcons_step(&mut self, tree: &mut Tree, now: u64, items: &[PconItem]) {
        // The character's own enabled set.
        self.pcons_by_character();
        // The window's order and the thresholds, the
        // Options pcons list's, read live.
        let rows = self
            .options
            .lists()
            .get(eden_client::qol::lists::ListId::Pcons);
        let order = eden_client::pcons::order_from_rows(rows);
        // Every cell (pcons and refillers) with its visible box
        // (the visibility test), in the window's order.
        let slots = eden_client::pcons::slots_from_rows(rows);
        let prefs = self.options.prefs();
        let mask_pref = PrefId::Eden(EdenPref::PconsEnabled);
        let mask = prefs.get(mask_pref);
        let settings = PconSettings {
            delay_ms: prefs.get(PrefId::Eden(EdenPref::PconsDelay)),
            lunar_delay_ms: prefs.get(PrefId::Eden(EdenPref::LunarsDelay)),
            disable_when_not_found: prefs.get(PrefId::Eden(EdenPref::PconsDisableNotFound)) != 0,
        };
        let shown = prefs.get(PrefId::Eden(EdenPref::PconsWindow)) != 0;
        self.pcons
            .state
            .get_or_insert_with(|| PconsState::new(now, mask))
            .set_enabled_mask(mask);
        let map = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        self.pcons_map_change(self.alcohol.mission(), map);
        let controlled = self.own_hud_agent();
        let health = self.party_host.stats();
        let dead = |agent: u32| {
            health
                .get(agent)
                .is_some_and(|h| h.status & eden_client::target_bar::status::DEAD != 0)
        };
        let effects: Vec<(u32, Option<u32>)> = self
            .effect_host
            .effects()
            .into_iter()
            .map(|(skill, left)| (skill.0, ms(left)))
            .collect();
        let world = PconWorld {
            map: self.alcohol.mission(),
            instance: instance(map),
            observing: self.observer(),
            // No use while a cinematic plays.
            cinematic: self.cinematic_playing(),
            player: controlled.map(|a| Player {
                dead: dead(a),
                moving: false,
            }),
            effects: &effects,
            party_loaded: self.party_host.party_loaded(),
            players_alive: self.party_host.player_agents().iter().all(|&a| !dead(a)),
            alcohol_level: self.alcohol.level(),
            items,
        };
        let Some(state) = self.pcons.state.as_mut() else {
            return;
        };
        for event in state.decide(now, &world, &settings) {
            match event {
                PconEvent::Use(u) => {
                    tracing::info!(
                        pcon = u.pcon.key(),
                        item = u.item,
                        reason = u.reason,
                        "pcons: CtoS 126 UseItem (automatic)"
                    );
                    self.requests
                        .push(super::WorldRequest::Item(ItemOrder::Use { item: u.item }));
                }
                PconEvent::Last(p) => tracing::warn!(pcon = p.key(), "pcons: used the last one"),
                PconEvent::Missing(p) => tracing::warn!(pcon = p.key(), "pcons: none found"),
            }
        }
        // `CheckBossRangeAutoDisable`.
        let final_room_on = self.options.pref(PrefId::Eden(EdenPref::PconsOffFinalRoom)) != 0;
        if self.pcons.elite.check_final_room(
            now,
            self.pcons.player_xy,
            state,
            world.instance,
            final_room_on,
        ) {
            tracing::info!("pcons: auto-disabled in range of the final room");
        }
        // The outpost's count lines (`Pcons.cpp` 201–213).
        let mut warnings: Vec<(EdenText, &str)> = state
            .low_warnings(&world, &order)
            .into_iter()
            .map(|w| match w {
                LowWarning::NoMore(p) => (EdenText::PconsNoMore, p.chat_name()),
                LowWarning::Low(p) => (EdenText::PconsLow, p.chat_name()),
            })
            .collect();
        let master = state.master();
        let refill_mask = self
            .options
            .pref(PrefId::Eden(EdenPref::PconsRefillersEnabled));
        let refillers: Vec<(Refiller, u32)> = slots
            .iter()
            .filter_map(|&(s, t, _)| match s {
                PconSlot::Refiller(r) => Some((r, t)),
                PconSlot::Pcon(_) => None,
            })
            .collect();
        let checks = &mut self.pcons.refill_checks;
        for (r, none) in checks.low_warnings(&world, (master, refill_mask), &refillers) {
            let text = if none {
                EdenText::PconsNoMore
            } else {
                EdenText::PconsLow
            };
            warnings.push((text, r.chat_name()));
        }
        let after = state.enabled_mask();
        if after != mask {
            self.options.set_pref(mask_pref, after);
        }
        for (text, name) in warnings {
            tracing::info!(pcon = name, "pcons: outpost count line");
            self.qol_arg_line(text, name);
        }
        // `SetEnabled`'s "Tick with pcons" for this step's changes (a
        // map change, a completion, an elite area).
        self.pcons_tick_with_master();
        // "Refill from storage" (`UpdateRefill`).
        let shown_order: Vec<(PconSlot, u32)> = slots
            .iter()
            .filter(|s| s.2)
            .map(|&(s, t, _)| (s, t))
            .collect();
        let enabled = |s: PconSlot| match s {
            PconSlot::Pcon(p) => after & p.bit() != 0,
            PconSlot::Refiller(r) => refill_mask & r.bit() != 0,
        };
        self.pcons_refill(now, map, master, enabled, items, &shown_order);
        // the visibility test: with the setting, the City
        // speedboost only in an outpost.
        let hide_city = self
            .options
            .pref(PrefId::Eden(EdenPref::PconsHideCityExplorable))
            != 0
            && map != MissionMap::Outpost;
        // `show_storage_quantity`, in an outpost.
        let storage = (map == MissionMap::Outpost
            && self.options.pref(PrefId::Eden(EdenPref::PconsShowStorage)) != 0)
            .then(|| self.pcon_storage_items());
        // A refiller with no named icon file shows the model file of an
        // item of its model, carried or (in an outpost) stored, else one
        // seen before.
        let unnamed = shown_order
            .iter()
            .any(|&(s, _)| s.model_file_id().is_none());
        let stored = if map == MissionMap::Outpost && unnamed {
            self.pcon_storage_items()
        } else {
            Vec::new()
        };
        // With none held, the model file an item of its model carried
        // before (`pcon_names`).
        let pcon_names = &self.pcon_names;
        let icon_file = |slot: PconSlot| {
            slot.model_file_id()
                .or_else(|| {
                    items
                        .iter()
                        .chain(&stored)
                        .find(|i| slot.points_per_use(i) > 0 && i.file != 0)
                        .map(|i| i.file)
                })
                .or_else(|| match slot {
                    PconSlot::Refiller(r) => pcon_names.file(r),
                    PconSlot::Pcon(_) => None,
                })
        };
        // The auto-disable boxes, in an elite area of an explorable map
        // with `show_auto_disable_pcons_tickbox`.
        let boxes = map == MissionMap::Explorable
            && self.options.pref(PrefId::Eden(EdenPref::PconsShowAutoOff)) != 0;
        let pref_on = |p| self.options.pref(PrefId::Eden(p)) != 0;
        let off_end = (boxes && self.pcons.elite.has_objectives())
            .then(|| pref_on(EdenPref::PconsOffObjectives));
        let off_boss = (boxes && self.pcons.elite.has_final_room())
            .then(|| pref_on(EdenPref::PconsOffFinalRoom));
        let view = PconsView {
            master,
            cells: shown_order
                .iter()
                .filter(|&&(pcon, _)| !(hide_city && pcon == PconSlot::Pcon(Pcon::City)))
                // `PconRefiller::Draw`: never in an explorable area.
                .filter(|&&(pcon, _)| {
                    !(matches!(pcon, PconSlot::Refiller(_)) && map == MissionMap::Explorable)
                })
                .map(|&(pcon, threshold)| PconCell {
                    pcon,
                    enabled: enabled(pcon),
                    count: (map != MissionMap::Loading).then(|| count(pcon, items)),
                    icon: icon_file(pcon).map(eden_ui::game::inventory::SlotItem::model_image),
                    threshold,
                    storage: storage.as_deref().map(|s| count(pcon, s)),
                })
                .collect(),
            per_row: usize::try_from(self.options.pref(PrefId::Eden(EdenPref::PconsPerRow)))
                .unwrap_or(eden_ui::game::pcons::ITEMS_PER_ROW),
            cell_px: self.options.pref(PrefId::Eden(EdenPref::PconsSize)),
            enabled_bg: eden_client::qol::colour::rgba(
                self.options
                    .pref(PrefId::Eden(EdenPref::PconsEnabledColour)),
            ),
            show_master: self
                .options
                .pref(PrefId::Eden(EdenPref::PconsShowEnableButton))
                != 0,
            off_end,
            off_boss,
            title_status: self.options.pref(PrefId::Eden(EdenPref::PconsTitleStatus)) != 0,
        };
        // A new order opens the window again (its cells are fixed at open).
        if let Some(w) = self.pcons.window.take_if(|w| !w.shows_order(&view)) {
            w.close(tree);
        }
        match (shown, self.pcons.window.as_ref()) {
            (true, Some(w)) => w.update(tree, &view),
            (true, None) => self.pcons.window = Some(PconsWindow::open(tree, &view)),
            (false, Some(_)) => {
                if let Some(w) = self.pcons.window.take() {
                    w.close(tree);
                }
            }
            (false, None) => {}
        }
    }

    /// `PconsWindow::MapChanged` (`PconsWindow.cpp` 664–675):
    /// a new map loaded (`mission`, `map`) after an explorable one turns the
    /// master switch off with `disable_pcons_on_map_change`. Only ever
    /// stops sends.
    /// GWToolbox's "Toggle Pcons per character"
    /// (`pcons_by_character`, `Pcon::Update` → `SetPlayerName`): on each map
    /// change the live mask (`EdenPconsEnabled`) goes to its slot and the
    /// character's (or, with the switch off, the default) slot comes back;
    /// a change of the live mask follows into its slot. The slots' file is
    /// [`BY_CHARACTER_FILE`] in the local data folder (none in a test build).
    fn pcons_by_character(&mut self) {
        use eden_base::saved_file::Saved;

        use eden_base::saved_file::write;
        let mask_pref = PrefId::Eden(EdenPref::PconsEnabled);
        let live = self.options.pref(mask_pref);
        let on = self.options.pref(PrefId::Eden(EdenPref::PconsByCharacter)) != 0;
        let map = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        let key = (self.alcohol.mission(), map);
        let host = &mut self.pcons;
        let slots = host.by_char.get_or_insert_with(|| {
            by_character_path()
                .and_then(|p| {
                    host.by_char_held
                        .load(&p, BY_CHARACTER_MAX_BYTES, decode_by_character)
                })
                .unwrap_or_default()
        });
        let mut save = false;
        let mut load = None;
        if map != MissionMap::Loading
            && host.by_char_seen != Some(key)
            && let Some(character) = self.account_inv.character()
        {
            host.by_char_seen = Some(key);
            load = slots.enter(character, on, live);
            save = true;
        } else {
            save |= slots.changed(live);
        }
        if save && let Some(path) = by_character_path() {
            match host
                .by_char_held
                .before_save(&path, BY_CHARACTER_MAX_BYTES, decode_by_character)
            {
                Saved::Unreadable(_) => {}
                // A held file reads again: its slots, entered next frame.
                Saved::Loaded(on_disk) => {
                    *slots = on_disk;
                    host.by_char_seen = None;
                    return;
                }
                Saved::Absent => write(&path, &slots.encode()),
            }
        }
        if let Some(mask) = load {
            tracing::info!("pcons: the character's enabled set");
            self.options.set_pref(mask_pref, mask);
        }
    }

    fn pcons_map_change(&mut self, mission: Option<u32>, map: MissionMap) {
        let key = (mission, map);
        if self.pcons.seen == Some(key) {
            return;
        }
        self.pcons.seen = Some(key);
        if map == MissionMap::Loading {
            return;
        }
        // `MapChanged`'s elite-area tables.
        self.pcons.elite.enter(mission);
        let previous = self.pcons.loaded.replace(map);
        let on = self.options.pref(PrefId::Eden(EdenPref::PconsOffMapChange)) != 0;
        if on
            && previous == Some(MissionMap::Explorable)
            && let Some(s) = self.pcons.state.as_mut()
            && s.master()
        {
            s.set_master(false);
            tracing::info!("pcons: master switch off on map change");
        }
    }

    /// A completion (`PconsWindow.cpp:221`–`:232`): the master switch off
    /// when its setting is on. Only ever stops sends.
    pub fn pcons_completion(&mut self, what: Completion) {
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let settings = CompletionSettings {
            vanquish: on(EdenPref::PconsOffVanquish),
            dungeon: on(EdenPref::PconsOffDungeon),
            mission: on(EdenPref::PconsOffMission),
            cinematic: on(EdenPref::PconsOffCinematic),
        };
        if let Some(s) = self.pcons.state.as_mut()
            && s.complete(what, &settings)
        {
            tracing::info!(?what, "pcons: master switch off on completion");
        }
    }

    /// An objective done (`188 QuestGoalComplete`): the map's final
    /// objectives all done turn the master switch off with "Auto Disable on
    /// final objective completion". Only ever stops sends.
    pub fn pcons_objective(&mut self, id: u32) {
        let on = self
            .options
            .pref(PrefId::Eden(EdenPref::PconsOffObjectives))
            != 0;
        let map = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        if let Some(s) = self.pcons.state.as_mut()
            && self.pcons.elite.objective_done(id, s, instance(map), on)
        {
            tracing::info!(id, "pcons: auto-disabled on the final objective");
        }
    }

    /// The item feed's completions: `108 DungeonReward` and `151
    /// MissionRewardMedalFinalize` (`251 VanquishMission` arrives with the
    /// map messages, `crate::map_view`).
    pub(super) fn pcons_item(&mut self, m: &ItemMessage) {
        // GWToolbox's automatic senders.
        self.auto_sends_item(m);
        match m {
            ItemMessage::Service(CharacterMisc::DungeonReward { .. }) => {
                self.pcons_completion(Completion::Dungeon);
            }
            ItemMessage::Mission(MissionMessage::MedalFinalize { .. }) => {
                self.pcons_completion(Completion::Mission);
            }
            // `kObjectiveComplete` (`CheckObjectivesCompleteAutoDisable`).
            ItemMessage::Mission(MissionMessage::GoalComplete { id }) => {
                self.pcons_objective(*id);
            }
            _ => {}
        }
    }

    /// The window's notifies: the master button, a cell's toggle, the close
    /// box (the option off). `true` when it was the window's.
    pub(super) fn pcons_notify(&mut self, notify: Notify) -> bool {
        let Some(w) = self.pcons.window.as_ref() else {
            return false;
        };
        let shot = self.pcons.shot.is_some();
        match w.notify(notify) {
            PconsNotify::Pass(_) => return false,
            PconsNotify::Master if !shot => {
                if let Some(s) = self.pcons.state.as_mut() {
                    let on = !s.master();
                    s.set_master(on);
                    tracing::info!(on, "pcons: master switch");
                }
                // "Tick with pcons" (`SetEnabled`), on every change.
                self.pcons_tick_with_master();
            }
            PconsNotify::Toggle(PconSlot::Refiller(r)) if !shot => {
                let id = PrefId::Eden(EdenPref::PconsRefillersEnabled);
                let mask = self.options.prefs().get(id) ^ r.bit();
                self.options.set_pref(id, mask);
            }
            PconsNotify::Toggle(PconSlot::Pcon(pcon)) if !shot => {
                let id = PrefId::Eden(EdenPref::PconsEnabled);
                let mut mask = self.options.prefs().get(id) ^ pcon.bit();
                // "Shift + Click toggles category": the category takes
                // the clicked pcon's new state.
                let category = self
                    .options
                    .pref(PrefId::Eden(EdenPref::PconsShiftCategory))
                    != 0
                    && self.held_mods.shift_held();
                if category && let Some(all) = eden_client::pcons::category(pcon) {
                    let on = mask & pcon.bit() != 0;
                    for p in all {
                        if on {
                            mask |= p.bit();
                        } else {
                            mask &= !p.bit();
                        }
                    }
                }
                self.options.set_pref(id, mask);
            }
            PconsNotify::OffEnd(on) if !shot => {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::PconsOffObjectives), u32::from(on));
            }
            PconsNotify::OffBoss(on) if !shot => {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::PconsOffFinalRoom), u32::from(on));
            }
            PconsNotify::Close => {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::PconsWindow), 0);
            }
            PconsNotify::Master
            | PconsNotify::Toggle(_)
            | PconsNotify::OffEnd(_)
            | PconsNotify::OffBoss(_) => {}
        }
        true
    }
}

#[cfg(test)]
mod tests;
