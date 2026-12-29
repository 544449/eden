//! GWToolbox's party damage meter in the world
//! (`eden_client::party_damage`): the item feed's damage notifies
//! (character notify 0x10–`0x12`, with their source) attributed to my party's
//! members, and `eden_ui::game::party_damage::DamageWindow` while
//! `EdenDamageWindow` is on. Nothing is sent.
//!
//! Inputs: the members are my party's players' agents, heroes and henchmen
//! (`PartyHost::party_members`); a relation is `target_bar::relation` over
//! the agent's record (the relation read); "a player" is an agent
//! with a player record (`89`); the target's health fraction, maximum and
//! level are the party bars' (`AgentStats`), read before the hit applies;
//! hard mode is the party's switch (`PartyHost::hard_mode`).
//!
//! Eden-original glue; the rules are `eden_client::party_damage`'s.

use std::time::Instant;

use eden_client::agent_stats::notify;
use eden_client::agent_text::filter::{MissionMap, Relation};
use eden_client::options::{EdenPref, PrefId};
use eden_client::party_damage::{Hit, PartyDamage, Target, dps, format_value, share};
use eden_link::game::ItemMessage;
use eden_ui::game::party_damage::{DamageRow, DamageStyle, DamageWindow};
use eden_ui::game::{Notify, Tree};

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;

/// The session's names by agent, as [`super::NameContext`] shares them.
type AgentNames =
    std::sync::Arc<std::collections::BTreeMap<u32, eden_client::ui_strings::WireText>>;

/// The meter, its window, the clock.
#[derive(Debug)]
pub(crate) struct DamageHost {
    meter: PartyDamage,
    window: Option<DamageWindow>,
    epoch: Instant,
    /// The agents' names as they were at the last `405`, until the view has
    /// others: they are the old instance's.
    old_names: Option<AgentNames>,
    /// The instance type last seen (a change is a map load).
    instance: Option<MissionMap>,
    /// The shot page's rows.
    shot: Option<Vec<DamageRow>>,
    /// The conditions on enemies.
    conditions: eden_client::party_damage::conditions::Conditions,
    /// …the shot page's invented rates.
    shot_conditions: Option<[u32; 4]>,
    /// The health maps as `healthlog.json` last held them (`None`: not read
    /// yet).
    healthlog: Option<eden_client::party_damage::healthlog::HealthMaps>,
    /// Whether `healthlog.json` did not read: then not saved over.
    healthlog_held: Held,
}

/// `healthlog.json` in Eden's data folder; in a test build only in the
/// test's own directory, if it set one (a test never touches the player's
/// files).
fn healthlog_path() -> Option<std::path::PathBuf> {
    use eden_client::party_damage::healthlog::FILE;
    if cfg!(any(test, feature = "test-support")) {
        super::account_inv::test_root().map(|r| r.join(FILE))
    } else {
        eden_base::profile::data_file(FILE)
    }
}

/// The most bytes read of `healthlog.json`.
const HEALTHLOG_MAX: u64 = eden_client::qol::builds::json::MAX_INPUT as u64;

/// `healthlog.json`'s text as its maps.
fn parse_healthlog(
    text: &str,
) -> Result<eden_client::party_damage::healthlog::HealthMaps, &'static str> {
    eden_client::party_damage::healthlog::parse(text).ok_or("not a health log")
}

impl DamageHost {
    /// At the first map load: `LoadSettings`' read. (`SaveSettings` writes at
    /// the session's end, [`Drop`], as GWToolbox's `DrawTerminating`.)
    fn healthlog_sync(&mut self) {
        if self.healthlog.is_some() {
            return;
        }
        let saved = healthlog_path()
            .and_then(|p| self.healthlog_held.load(&p, HEALTHLOG_MAX, parse_healthlog));
        if let Some(maps) = saved {
            self.meter.load_max_hp_maps(maps);
        }
        self.healthlog = Some(self.meter.max_hp_maps().clone());
    }

    /// `SaveSettings`' write, when a maximum was learnt since the read.
    fn healthlog_save(&mut self) {
        use eden_client::party_damage::healthlog;
        let Some(saved) = &self.healthlog else {
            return;
        };
        if saved == self.meter.max_hp_maps() {
            return;
        }
        let mut maps = self.meter.max_hp_maps().clone();
        if let Some(path) = healthlog_path() {
            // Once a held file reads, its maxima are kept, with this
            // session's learnt over them.
            match self
                .healthlog_held
                .before_save(&path, HEALTHLOG_MAX, parse_healthlog)
            {
                Saved::Unreadable(_) => return,
                Saved::Loaded(mut on_disk) => {
                    for (disk, ours) in on_disk.iter_mut().zip(maps) {
                        disk.extend(ours);
                    }
                    maps = on_disk;
                }
                Saved::Absent => {}
            }
            write(&path, &healthlog::to_json(&maps));
        }
        self.healthlog = Some(maps);
    }
}

/// The session's end: GWToolbox saves its settings on exit
/// (`GWToolbox.cpp` 1294).
impl Drop for DamageHost {
    fn drop(&mut self) {
        self.healthlog_save();
    }
}

impl Default for DamageHost {
    fn default() -> Self {
        Self {
            meter: PartyDamage::default(),
            window: None,
            epoch: Instant::now(),
            old_names: None,
            instance: None,
            shot: None,
            conditions: eden_client::party_damage::conditions::Conditions::default(),
            shot_conditions: None,
            healthlog: None,
            healthlog_held: Held::default(),
        }
    }
}

impl DamageHost {
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

impl super::WorldUi {
    /// `agent`'s relation to me, from its record.
    fn damage_relation(&self, agent: u32) -> Option<Relation> {
        let own = self.name_context.own.as_ref()?.team_token;
        let i = self.name_identity(agent)?;
        Some(eden_client::target_bar::relation(
            i.team_token,
            own,
            i.model_id,
            i.class_flags,
        ))
    }

    /// One item-feed message, before the bars apply it: a damage notify.
    pub(super) fn damage_item(&mut self, m: &ItemMessage) {
        let now = self.damage.now();
        self.damage_hit(m, now);
        self.damage_conditions(m, now);
    }

    /// `ConditionValueCallback`'s
    /// `add_effect` / `remove_effect` and `ConditionAgentStateCallback`'s
    /// death, at `now` ms.
    fn damage_conditions(&mut self, m: &ItemMessage, now: u64) {
        use eden_client::party_damage::conditions::{ADD_EFFECT, DEAD, REMOVE_EFFECT};
        match *m {
            ItemMessage::AgentNotify {
                id,
                agent,
                value,
                float: false,
                ..
            } if id == ADD_EFFECT => {
                let enemy = self.damage_relation(agent) == Some(Relation::Enemy);
                self.damage.conditions.add(agent, value, enemy, now);
            }
            ItemMessage::AgentNotify {
                id,
                agent,
                value,
                float: false,
                ..
            } if id == REMOVE_EFFECT => self.damage.conditions.remove(agent, value, now),
            ItemMessage::AgentStatus { agent, status, .. } if status & DEAD != 0 => {
                self.damage.conditions.finish(agent, now);
            }
            _ => {}
        }
    }

    /// [`Self::damage_item`] at `now` ms.
    fn damage_hit(&mut self, m: &ItemMessage, now: u64) {
        let &ItemMessage::AgentNotify {
            id,
            agent,
            src,
            value,
            float: true,
        } = m
        else {
            return;
        };
        if !notify::DAMAGE.contains(&id) {
            return;
        }
        let health = self
            .party_host
            .stats()
            .get(agent)
            .copied()
            .unwrap_or_default();
        let identity = self.name_context.identities.get(&agent);
        let target = Target {
            relation: self.damage_relation(agent),
            player: self.party_host.player_of(agent).is_some(),
            hp: health.cur,
            max_hp: health.max,
            level: health.level,
            // `player_number`: an NPC's id, the tagged model id less its tag.
            model: identity.map_or(0, |i| {
                eden_client::qol::transmo::class_of(i.model_id).unwrap_or(i.model_id)
            }),
        };
        let hit = Hit {
            cause: src,
            target: agent,
            value: f32::from_bits(value),
        };
        let in_party = self.party_host.party_members().contains(&src);
        let cause = self.damage_relation(src);
        let hard = self.party_host.hard_mode();
        let _ = self
            .damage
            .meter
            .hit(hit, in_party, cause, target, hard, now);
    }

    /// The rows for my party's members.
    fn damage_rows(&self) -> Vec<DamageRow> {
        let members = self.party_host.party_members();
        let entries: Vec<_> = members
            .iter()
            .map(|&a| self.damage.meter.entry(a).copied().unwrap_or_default())
            .collect();
        let max = entries.iter().map(|e| e.damage).max().unwrap_or(0);
        let max_recent = entries.iter().map(|e| e.recent_damage).max().unwrap_or(0);
        let max_recent_healing = entries.iter().map(|e| e.recent_healing).max().unwrap_or(0);
        let total = self.damage.meter.total();
        let total_healing = self.damage.meter.total_healing();
        let combat = self.damage.meter.combat_ms();
        #[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float math")]
        let part = |v: u32, m: u32| if m == 0 { 0.0 } else { v as f32 / m as f32 };
        entries
            .into_iter()
            .map(|e| {
                let (value, pct) = if e.damage > 0 {
                    #[allow(clippy::cast_precision_loss, reason = "a damage total")]
                    let v = format_value(e.damage as f32);
                    (v, format!("{:.1} %", share(e.damage, total)))
                } else {
                    (String::new(), String::new())
                };
                // `show_healing` / `show_dps`'s texts.
                let (heal_value, heal_share) = if e.healing > 0 {
                    #[allow(clippy::cast_precision_loss, reason = "a healing total")]
                    let v = format_value(e.healing as f32);
                    (v, format!("{:.1} %", share(e.healing, total_healing)))
                } else {
                    (String::new(), String::new())
                };
                let dps = if e.damage > 0 {
                    format!("{}/s", dps(e.damage, combat))
                } else {
                    String::new()
                };
                DamageRow {
                    part: part(e.damage, max),
                    recent: part(e.recent_damage, max_recent),
                    value,
                    share: pct,
                    heal_recent: part(e.recent_healing, max_recent_healing),
                    heal_value,
                    heal_share,
                    dps,
                }
            })
            .collect()
    }

    /// Another instance, whatever its type ([`Self::damage_frame`] sees a
    /// change of type only): the rows wait for their members, and its
    /// agents have no condition clocks. Names from before it say nothing of
    /// its agents.
    pub(super) fn damage_new_instance(&mut self) {
        self.damage.meter.new_instance();
        self.damage.old_names = Some(std::sync::Arc::clone(&self.name_context.names));
        self.damage.conditions.clear_clocks();
    }

    /// The party's members and their names to the meter.
    fn damage_members(&mut self) {
        let names = &self.name_context.names;
        let old = &mut self.damage.old_names;
        if old
            .as_ref()
            .is_some_and(|o| !std::sync::Arc::ptr_eq(o, names))
        {
            *old = None;
        }
        let current = old.is_none();
        let members: Vec<_> = self
            .party_host
            .party_members()
            .into_iter()
            .map(|agent| (agent, names.get(&agent).filter(|_| current)))
            .collect();
        self.damage.meter.members(&members);
    }

    /// Each frame: the map loads, the recent values, the window.
    pub(super) fn damage_frame(&mut self, tree: &mut Tree) {
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        if self.damage.instance != Some(instance) {
            self.damage.instance = Some(instance);
            self.damage.healthlog_sync();
            // A map load drops the clocks;
            // the meter's reset (into an explorable) zeroes the damage.
            let resets = instance == MissionMap::Explorable && !self.damage.meter.in_explorable();
            self.damage.conditions.clear_clocks();
            if resets {
                self.damage.conditions.reset_damage();
            }
            self.damage.meter.map_loaded(match instance {
                MissionMap::Outpost => Some(false),
                MissionMap::Explorable => Some(true),
                MissionMap::Loading => None,
            });
        }
        self.damage_members();
        let now = self.damage.now();
        let prefs = self.options.prefs();
        // `recent_max_time` and `width`.
        let recent = u64::from(prefs.get(PrefId::Eden(EdenPref::DamageTimeout)));
        #[allow(clippy::cast_precision_loss, reason = "at most 1000 px")]
        let bar_px = prefs.get(PrefId::Eden(EdenPref::DamageWidth)) as f32;
        self.damage.meter.advance_within(now, recent);
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        // `Draw`: hidden while loading, and in an outpost with the setting.
        let shown = self.damage.shot.is_some()
            || (on(EdenPref::DamageWindow)
                && instance != MissionMap::Loading
                && !(on(EdenPref::DamageHideOutpost) && instance == MissionMap::Outpost));
        if !shown {
            if let Some(w) = self.damage.window.take() {
                w.close(tree);
            }
            return;
        }
        // GWToolbox's display settings, read live.
        let colour = |p| eden_client::qol::colour::rgba(prefs.get(PrefId::Eden(p)));
        let style = DamageStyle {
            colours: [
                colour(EdenPref::DamageColourBackground),
                colour(EdenPref::DamageColourDamage),
                colour(EdenPref::DamageColourRecent),
                colour(EdenPref::DamageColourHealing),
            ],
            bars_left: on(EdenPref::DamageBarsLeft),
            show_damage: on(EdenPref::DamageShowDamage),
            show_healing: on(EdenPref::DamageShowHealing),
            show_dps: on(EdenPref::DamageShowDps),
            show_condition_dps: on(EdenPref::DamageShowConditionDps),
        };
        let rows = self
            .damage
            .shot
            .clone()
            .unwrap_or_else(|| self.damage_rows());
        match self.damage.window.as_ref() {
            Some(w) => w.update(tree, &rows),
            None => self.damage.window = Some(DamageWindow::open(tree, &rows, bar_px)),
        }
        // Snapped beside the party window's bars, a
        // row per member at its bar (`SnapsToPartyWindow`); the shot page's
        // invented rows beside its demo party window's.
        let bars: Vec<Option<eden_ui::game::Rect>> = if self.damage.shot.is_some() {
            self.party
                .as_ref()
                .map_or_default(|p| p.bar_rects(tree))
                .into_iter()
                .map(|(_, r)| Some(r))
                .collect()
        } else {
            let rects = self.party_host.bar_rects(tree);
            self.party_host
                .party_members()
                .iter()
                .map(|a| rects.iter().find(|(id, _)| id == a).map(|&(_, r)| r))
                .collect()
        };
        if let Some(w) = self.damage.window.as_ref() {
            w.set_style(tree, style);
            w.set_clickable(tree, on(EdenPref::DamageClickPrint));
            // Over the party's combat time
            // (the shot page's invented rates).
            let dps = self
                .damage
                .shot_conditions
                .unwrap_or_else(|| self.damage.conditions.dps(self.damage.meter.combat_ms()));
            w.set_conditions(tree, dps);
            // The offset and "Show on top of
            // health bars".
            #[allow(clippy::cast_precision_loss, reason = "at most ±500")]
            let offset = eden_client::party_damage::offset_of(
                prefs.get(PrefId::Eden(EdenPref::DamageOffset)),
            ) as f32;
            let snap = eden_ui::game::party_damage::Snap {
                width: bar_px,
                offset,
                overlay: on(EdenPref::DamageOverlayParty),
            };
            w.snap(tree, &bars, snap);
        }
    }

    /// Ctrl+click on a row (`print_by_click`, `PartyDamage::Draw`
    /// 796–798): that member's `WriteDamageOf` line, **sent** to team chat
    /// once its names decode (`super::ctrl_prints`). Whether `n` was the
    /// rows'.
    pub(super) fn damage_click(&mut self, tree: &mut Tree, n: Notify) -> bool {
        use eden_client::qol::ctrl_prints::DamageEntry;
        use eden_client::ui_strings::StringKey;
        use eden_ui::game::party::PROFESSION_ABBREVIATIONS;
        let Some(row) = self
            .damage
            .window
            .as_ref()
            .and_then(|w| w.clicked_row(tree, n))
        else {
            return false;
        };
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        if self.damage.shot.is_some() || !self.alert_held() || !on(EdenPref::DamageClickPrint) {
            return true;
        }
        let members = self.party_host.party_members();
        let entries: Vec<_> = members
            .iter()
            .map(|&a| self.damage.meter.entry(a).copied().unwrap_or_default())
            .collect();
        let (Some(&agent), Some(e)) = (members.get(row), entries.get(row).copied()) else {
            return true;
        };
        let Some(name) = self.party_host.name_of(agent) else {
            return true;
        };
        let abbr = |p: u8| {
            PROFESSION_ABBREVIATIONS
                .get(usize::from(p))
                .map(|&id| StringKey::Id(id))
        };
        // `entry.primary != None`: both acronyms, "P/S".
        let professions = self
            .party_host
            .professions_of(agent)
            .filter(|&(p, _)| p != 0)
            .and_then(|(p, s)| Some([abbr(p)?, abbr(s)?]));
        // The click's rank is the row's place (`WriteDamageOf(i, i + 1)`).
        let entry = DamageEntry {
            rank: u32::try_from(row).map_or(u32::MAX, |r| r.saturating_add(1)),
            professions: String::new(),
            name: String::new(),
            damage: (e.damage, share(e.damage, self.damage.meter.total())),
            healing: on(EdenPref::DamageShowHealing).then(|| {
                (
                    e.healing,
                    share(e.healing, self.damage.meter.total_healing()),
                )
            }),
        };
        self.ctrl_print(super::ctrl_prints::Print::Damage {
            entry,
            name,
            professions,
        });
        true
    }

    /// The shot page: four invented members.
    pub(super) fn damage_shot(&mut self, tree: &mut Tree) {
        /// (damage, recent) per invented row.
        const ROWS: [(u32, u32); 4] = [(12_345, 400), (8_200, 0), (2_950, 120), (0, 0)];
        let total: u32 = ROWS.iter().map(|r| r.0).sum();
        #[allow(clippy::cast_precision_loss, reason = "invented totals")]
        let rows = ROWS
            .iter()
            .map(|&(d, r)| DamageRow {
                part: d as f32 / ROWS[0].0 as f32,
                recent: r as f32 / 400.0,
                value: if d > 0 {
                    format_value(d as f32)
                } else {
                    String::new()
                },
                share: if d > 0 {
                    format!("{:.1} %", share(d, total))
                } else {
                    String::new()
                },
                heal_recent: 0.0,
                heal_value: String::new(),
                heal_share: String::new(),
                dps: String::new(),
            })
            .collect();
        self.damage.shot = Some(rows);
        // The demo party window it snaps to.
        if self.party.is_none() {
            // Its bars given agents, as the Bonds shot's (`bar_rects` lists
            // only bars with one).
            let mut view = eden_ui::game::party::demo_view();
            let mut next = 1_u32;
            for p in &mut view.players {
                for bar in std::iter::once(&mut p.bar).chain(p.heroes.iter_mut()) {
                    bar.agent = Some(next);
                    next = next.wrapping_add(1);
                }
            }
            let party = eden_ui::game::party::PartyWindow::open(tree, &view);
            party.layout(tree);
            self.party = Some(party);
        }
        self.damage_frame(tree);
    }

    /// The shot page with "Show Condition
    /// DPS" on and invented rates (bleeding, poison, disease, burning).
    pub(super) fn damage_conditions_shot(&mut self, tree: &mut Tree) {
        self.options
            .set_pref(PrefId::Eden(EdenPref::DamageShowConditionDps), 1);
        self.damage.shot_conditions = Some([12, 8, 0, 21]);
        self.damage_shot(tree);
    }

    /// The column's window frame, for the tests.
    #[cfg(test)]
    pub(super) fn damage_window_frame(&self) -> Option<eden_ui::game::FrameId> {
        self.damage.window.as_ref().map(|w| w.window)
    }

    /// Closes the window (a shot page's reset).
    pub(super) fn damage_close(&mut self, tree: &mut Tree) {
        // A switch page's setting back.
        if self.damage.shot.is_some() {
            self.options
                .set_pref(PrefId::Eden(EdenPref::DamageOverlayParty), 0);
            self.options
                .set_pref(PrefId::Eden(EdenPref::DamageShowConditionDps), 0);
            self.damage.shot_conditions = None;
            self.options.set_pref(
                PrefId::Eden(EdenPref::DamageOffset),
                eden_client::party_damage::OFFSET_BIAS,
            );
        }
        self.damage.shot = None;
        if let Some(w) = self.damage.window.take() {
            w.close(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use eden_client::options::{EdenPref, PrefId};
    use eden_link::game::ItemMessage;
    use eden_ui::game::Tree;
    use eden_ui::game::party_damage::FRAME_NAME;

    use super::super::WorldUi;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// A health log that does not parse is not saved over at the session's
    /// end; with no file, the end creates one. Catches an unparsable file
    /// replaced by this session's maxima alone.
    #[test]
    fn an_unparsable_health_log_is_kept_and_an_absent_one_is_created() {
        use eden_client::party_damage::healthlog::{FILE, parse};
        use std::collections::BTreeMap;
        let dir = super::super::account_inv::set_test_root("healthlog-held");
        let path = dir.join(FILE);
        let session = || {
            let mut host = super::DamageHost::default();
            host.healthlog_sync();
            host.meter
                .load_max_hp_maps([BTreeMap::from([(7, 480)]), BTreeMap::new()]);
            drop(host);
        };
        let bytes = b"{ \"health_nm\": ";
        std::fs::write(&path, bytes).unwrap();
        session();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        std::fs::remove_file(&path).unwrap();
        session();
        let saved = parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved[0].get(&7), Some(&480));
        super::super::account_inv::TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The meter is hidden by default and opens with its option; a damage
    /// notify from an agent outside my party counts nothing. Catches the option
    /// ignored, or a stranger's hit attributed.
    #[test]
    fn the_option_opens_it_and_a_strangers_hit_counts_nothing() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.damage_frame(&mut tree);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        ui.options.set_pref(PrefId::Eden(EdenPref::DamageWindow), 1);
        ui.damage_frame(&mut tree);
        assert!(tree.find_child_by_name(root, FRAME_NAME).is_some());
        ui.damage_hit(
            &ItemMessage::AgentNotify {
                id: eden_client::agent_stats::notify::DAMAGE[0],
                agent: 50,
                src: 77,
                value: (-0.5f32).to_bits(),
                float: true,
            },
            1,
        );
        assert_eq!(ui.damage.meter.total(), 0);
    }

    /// Over a `405` the player's row waits for the player's name: the new id's
    /// name from before it is another agent's. Fails if the old names count,
    /// or the `405` does not reach the meter.
    #[test]
    fn a_new_instance_gives_the_player_the_old_row() {
        use super::{Hit, Relation, Target};
        use eden_feeds::party_feed::PartyFeedItem;

        use eden_feeds::party_feed::mock_party;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let context = |names: &[(u32, u16)]| super::super::NameContext {
            names: std::sync::Arc::new(
                names
                    .iter()
                    .filter_map(|&(agent, id)| {
                        Some((agent, eden_client::agent_text::names::wire_name(&[id])?))
                    })
                    .collect(),
            ),
            ..super::super::NameContext::default()
        };
        ui.set_name_context(context(&[(7, 0x120), (9, 0x121)]));
        ui.pump_party(mock_party(7), None, &mut tree);
        ui.damage_frame(&mut tree);
        let hit = Hit {
            cause: 7,
            target: 50,
            value: -0.1,
        };
        let foe = Target {
            relation: Some(Relation::Enemy),
            player: false,
            hp: 1.0,
            max_hp: 500,
            level: 20,
            model: 7,
        };
        let meter = &mut ui.damage.meter;
        assert!(meter.hit(hit, true, Some(Relation::Ally), foe, false, 1));
        let mut next = vec![PartyFeedItem::ServerTime { filetime: 0 }];
        next.extend(mock_party(9));
        ui.pump_party(next, None, &mut tree);
        let row = |ui: &WorldUi| ui.damage.meter.entry(9).map_or(0, |e| e.damage);
        ui.damage_frame(&mut tree);
        assert_eq!((row(&ui), ui.damage.meter.total()), (0, 50));
        ui.set_name_context(context(&[(9, 0x120)]));
        ui.damage_frame(&mut tree);
        assert_eq!((row(&ui), ui.damage.meter.total()), (50, 50));
        // The same id again is no proof of the same member.
        let mut next = vec![PartyFeedItem::ServerTime { filetime: 0 }];
        next.extend(mock_party(9));
        ui.pump_party(next, None, &mut tree);
        ui.damage_frame(&mut tree);
        assert_eq!((row(&ui), ui.damage.meter.total()), (0, 50));
    }

    /// The meter's settings reach its window, read live:
    /// GWToolbox's defaults, then each switch and colour turned. Fails when a
    /// pref is not read (the style left at its default) or the colours are
    /// `0xAARRGGBB` bytes unconverted.
    #[test]
    fn the_damage_settings_reach_the_window() {
        use eden_ui::game::party_damage::DamageStyle;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.options.set_pref(PrefId::Eden(EdenPref::DamageWindow), 1);
        ui.damage_frame(&mut tree);
        let style = |ui: &WorldUi, tree: &mut Tree| ui.damage.window.as_ref().unwrap().style(tree);
        assert_eq!(style(&ui, &mut tree), Some(DamageStyle::default()));
        for (p, v) in [
            (EdenPref::DamageBarsLeft, 0),
            (EdenPref::DamageShowDamage, 0),
            (EdenPref::DamageShowHealing, 1),
            (EdenPref::DamageShowDps, 1),
            (EdenPref::DamageColourHealing, 0x8011_2233),
        ] {
            ui.options.set_pref(PrefId::Eden(p), v);
        }
        ui.damage_frame(&mut tree);
        let s = style(&ui, &mut tree).unwrap();
        assert_eq!(
            (s.bars_left, s.show_damage, s.show_healing, s.show_dps),
            (false, false, true, true)
        );
        assert_eq!(s.colours[3], [0x11, 0x22, 0x33, 0x80]);
        assert_eq!(s.colours[..3], DamageStyle::default().colours[..3]);
    }
}
