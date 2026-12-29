//! GWToolbox's Playstyle Restrictions window on the world UI
//! (`eden_ui::game::playstyle_window`, model `eden_client::qol::playstyle`).
//!
//! - **The window** follows `EdenPlaystyleWindow` (hidden by default); its
//!   close box turns the switch off.
//! - **The file**: Eden's own copy, `PlaystyleRestrictions/` +
//!   `playstyle::FILE_NAME` under Eden's local data directory, read once when the window first opens (a file that does
//!   not parse leaves the defaults, `ReadProfile`) and written after each
//!   change (`WriteProfile`). A test build touches no file.
//! - With `EdenPlaystyleEnforce` on
//!   (GWToolbox's "Enforce this profile"), a travel (`CtoS 177`, GWToolbox's
//!   `kTravel`) to a map `GetMapBlockReason` refuses is not sent and the
//!   warning line goes to the chat ([`super::WorldUi::playstyle_refuses`],
//!   called by `take_requests` and the shell's world orders). The profile is
//!   read at the first check when the window has not read it
//!   (GWToolbox reads it at `LoadSettings`). A hero add
//!   (`CtoS 30`) the profile refuses, the same way. The skill bar
//!   rules once a frame ([`super::WorldUi::playstyle_skillbars`]).
//!
//! Eden-original glue; the rules are the modules named above.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eden_client::chat::CommType;
use eden_client::completion::data::campaign;
use eden_client::completion::{self, AreaRow};
use eden_client::eden_text::{EdenText, template};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::playstyle::{
    self, BarBreach, HeroBlock, ItemBlock, ItemFacts, MapBlock, Profile, Progress,
};
use eden_client::skill::SkillId;
use eden_client::template::SkillTemplate;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use eden_ui::game::playstyle_window::{PlaystyleAction, PlaystyleWindow};
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::{Notify, Resources, Tree};

use super::account_inv::root;
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;

/// The directory's name in Eden's local data directory.
const DIR: &str = "PlaystyleRestrictions";
/// The most bytes read.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Enter Mission's gate inputs: the map, the switch, the level.
type EntryKey = (Option<u32>, bool, Option<u32>);

/// The profile, the open window and its notifies waiting for the frame.
#[derive(Debug, Default)]
pub(crate) struct PlaystyleHost {
    profile: Option<Profile>,
    /// Whether the file did not read: then not saved over.
    held: Held,
    window: Option<PlaystyleWindow>,
    pending: Vec<Notify>,
    /// `last_legal_skillbars`, by agent.
    legal: BTreeMap<u32, SkillTemplate>,
    /// The breaching bar each put-back answered, until the bar
    /// changes (`restoring_skillbar`: no second load while the first lands).
    reverted: BTreeMap<u32, SkillTemplate>,
    /// What Enter Mission's gate was worked out for (the map, the
    /// switch, the level; `RefreshEnterMissionButton` at a map load and on
    /// the box), and a profile edit or [`Self::progress_changed`] since.
    entry: (Option<EntryKey>, bool),
    /// `Resources::GetCampaignName`'s text by campaign, in the client's
    /// language ([`WorldUi::playstyle_names_frame`]).
    ///
    /// [`WorldUi::playstyle_names_frame`]: super::WorldUi::playstyle_names_frame
    campaign_names: [String; 6],
}

/// `Deny`'s line for an item block.
const fn item_text(block: ItemBlock) -> EdenText {
    match block {
        ItemBlock::BlockedList => EdenText::PlaystyleDenyBlockedItem,
        ItemBlock::LockpickHardMode => EdenText::PlaystyleDenyLockpick,
        ItemBlock::EliteTome => EdenText::PlaystyleDenyEliteTome,
        ItemBlock::Scroll => EdenText::PlaystyleDenyScroll,
        ItemBlock::Consumable => EdenText::PlaystyleDenyConsumable,
        ItemBlock::ZaishenCoin => EdenText::PlaystyleDenyZaishenCoin,
        ItemBlock::Rune => EdenText::PlaystyleDenyRune,
        ItemBlock::Xunlai => EdenText::PlaystyleDenyXunlai,
    }
}

/// The file's path; `None` in a test build.
fn path() -> Option<PathBuf> {
    root(DIR).map(|r| r.join(playstyle::FILE_NAME))
}

/// The file's profile, or the defaults.
fn load(held: &mut Held) -> Profile {
    path()
        .and_then(|p| held.load(&p, MAX_FILE_BYTES, playstyle::parse))
        .unwrap_or_default()
}

/// `profile` to the file. Once a held file reads, its profile replaces
/// `profile`, whose edit was made on the defaults.
fn save(held: &mut Held, profile: &mut Profile) {
    let Some(p) = path() else {
        return;
    };
    match held.before_save(&p, MAX_FILE_BYTES, playstyle::parse) {
        Saved::Unreadable(_) => {}
        Saved::Loaded(on_disk) => *profile = on_disk,
        Saved::Absent => write(&p, &playstyle::to_json(profile)),
    }
}

impl PlaystyleHost {
    /// `kMapLoaded`: the kept bars were the last instance's agents'.
    pub(super) fn map_loaded(&mut self) {
        self.legal.clear();
        self.reverted.clear();
    }

    /// The character's completion record or titles are not what they were.
    pub(super) fn progress_changed(&mut self) {
        self.entry.1 = true;
    }

    /// The open window's labels, measured.
    pub(crate) fn measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }
}

impl super::WorldUi {
    /// Each frame: the window with its switch, its notifies, the file.
    pub fn playstyle_frame(&mut self, tree: &mut Tree) {
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::PlaystyleWindow))
            != 0;
        let enforced = self.playstyle_enforced();
        let host = &mut self.playstyle;
        if !on {
            host.pending.clear();
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        let profile = host.profile.get_or_insert_with(|| load(&mut host.held));
        let window = host
            .window
            .get_or_insert_with(|| PlaystyleWindow::open(tree, profile));
        // "Enforce this profile" in the window (`Draw` 654).
        window.set_enforce(tree, enforced);
        let (mut changed, mut close, mut enforce) = (false, false, None);
        for n in host.pending.drain(..) {
            match window.action(tree, n, profile) {
                Some(PlaystyleAction::Changed) => changed = true,
                Some(PlaystyleAction::Close) => close = true,
                Some(PlaystyleAction::Enforce(on)) => enforce = Some(on),
                None => {}
            }
        }
        if changed {
            save(&mut host.held, profile);
        }
        window.update(tree, profile);
        host.entry.1 |= changed;
        if let Some(on) = enforce {
            self.options
                .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), u32::from(on));
        }
        if close {
            if let Some(w) = self.playstyle.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::PlaystyleWindow), 0);
        }
    }

    /// GWToolbox's `OnUIMessage` `kTravel` (`d67747b9b`
    /// 385-391) and `kPartyAddHero` (405-426) arms: with the profile
    /// enforced, a travel to a map `GetMapBlockReason` refuses, or a hero
    /// add the profile refuses, is dropped and `Deny`'s warning line shown.
    /// `true`: `order` is not to be sent.
    pub fn playstyle_refuses(&mut self, order: &ItemOrder) -> bool {
        let (travel, hero) = match *order {
            ItemOrder::Game(GameOrder::TravelMission { mission, .. }) => (Some(mission), None),
            ItemOrder::Game(GameOrder::HeroActivate { hero }) => (None, Some(hero)),
            _ => return self.playstyle_refuses_item(order),
        };
        if !self.playstyle_enforced() {
            return false;
        }
        let (text, campaign) = if let Some(mission) = travel {
            let Some(block) = self.playstyle_map_block(mission) else {
                return false;
            };
            tracing::info!(mission, ?block, "playstyle restrictions: travel not sent");
            match block {
                MapBlock::PreSearing => (EdenText::PlaystyleDenyPreSearing, None),
                MapBlock::Campaign(c) => (EdenText::PlaystyleDenyCampaign, Some(c)),
            }
        } else {
            let hero = u32::from(hero.unwrap_or_default());
            // `GetPartyHeroCount`: every hero in the party.
            let heroes = self.party_host.client_hero_ids().len();
            let Some(block) = self
                .playstyle_judge(|p, progress, _| playstyle::hero_block(p, hero, heroes, progress))
            else {
                return false;
            };
            tracing::info!(hero, ?block, "playstyle restrictions: hero add not sent");
            let text = match block {
                HeroBlock::Blocked => EdenText::PlaystyleDenyHeroBlocked,
                HeroBlock::Cap => EdenText::PlaystyleDenyHeroCap,
                HeroBlock::Campaign => EdenText::PlaystyleDenyHeroCampaign,
            };
            (text, None)
        };
        self.playstyle_warning(text, campaign);
        true
    }

    /// The `kSendUseItem`, `kEquipItem` and
    /// `kSendMerchantTransactItem` arms (428-465): an item use, an equip (the
    /// player's or a hero's) or a purchase (not a sale) the profile refuses.
    fn playstyle_refuses_item(&mut self, order: &ItemOrder) -> bool {
        use eden_link::game::TransactOrder as T;
        /// `TransactionType::MerchantSell`, `TraderSell`.
        const SELLS: [u8; 2] = [11, 13];
        if !self.playstyle_enforced() {
            return false;
        }
        let hard_mode = self.party_host.hard_mode();
        let block = {
            let profile = &*self
                .playstyle
                .profile
                .get_or_insert_with(|| load(&mut self.playstyle.held));
            let inventory = &self.inventory_host;
            let judge = |id: u32, rule: &dyn Fn(&ItemFacts<'_>) -> Option<ItemBlock>| {
                let item = inventory.item(id)?;
                let high = item.high.as_ref();
                rule(&ItemFacts {
                    model_id: high.map_or(0, |h| h.model_id),
                    file_id: item.data.file_id,
                    item_type: item.data.item_type,
                    codes: high.map_or(&[], |h| h.codes.as_slice()),
                })
            };
            match *order {
                ItemOrder::Use { item } => {
                    judge(item, &|i| playstyle::item_use_block(profile, i, hard_mode))
                }
                ItemOrder::Equip { item } | ItemOrder::EquipHero { item, .. } => {
                    judge(item, &|i| playstyle::equip_block(profile, i))
                }
                ItemOrder::Transact(
                    T::Transact {
                        transaction, recv, ..
                    }
                    | T::Quantity {
                        transaction, recv, ..
                    },
                ) if !SELLS.contains(&transaction) => recv
                    .items
                    .iter()
                    .take(usize::from(recv.count))
                    .find_map(|&id| judge(id, &|i| playstyle::buy_block(profile, i))),
                _ => None,
            }
        };
        let Some(block) = block else {
            return false;
        };
        tracing::info!(?block, "playstyle restrictions: item order not sent");
        self.playstyle_warning(item_text(block), None);
        true
    }

    /// `settings.enforce`.
    fn playstyle_enforced(&self) -> bool {
        let enforce = PrefId::Eden(EdenPref::PlaystyleEnforce);
        self.options.prefs().get(enforce) != 0
    }

    /// `Log::Warning`: a local line in the warning colour. With `campaign`,
    /// its `%str1%` is the campaign's client name (`Resources::GetCampaignName`,
    /// taken by [`Self::playstyle_names_frame`]; empty until it lands).
    fn playstyle_warning(&mut self, text: EdenText, campaign: Option<u32>) {
        let language = self.chat_language();
        let name = campaign
            .and_then(|c| self.playstyle.campaign_names.get(usize::try_from(c).ok()?))
            .map_or("", String::as_str);
        let line = template(text, language).replace("%str1%", name);
        self.chat.system_text(CommType::Warning.wire(), &line);
    }

    /// The campaign names in the client's language, kept for the warning
    /// lines (the frame owns the string service).
    pub(in crate::world_ui) fn playstyle_names_frame(&mut self, res: &mut Resources) {
        for (name, id) in self
            .playstyle
            .campaign_names
            .iter_mut()
            .zip(campaign::NAME_IDS)
        {
            if let StringState::Ready(text) = res.strings().get(StringKey::Id(id)) {
                *name = plain_text(&text);
            }
        }
    }

    /// `GetMapBlockReason(map)`; a map without a row is allowed (`!area`).
    fn playstyle_map_block(&mut self, map: u16) -> Option<MapBlock> {
        // `GW::Map::IsPreSearing()`: the map shown.
        let here_pre_searing = self.gold_pre_searing();
        self.playstyle_judge(|p, progress, missions| {
            let campaign = missions.chapter(map)?;
            let dest_pre_searing = eden_client::daily_quests::is_pre_searing(missions.region(map));
            playstyle::map_block(p, here_pre_searing, dest_pre_searing, campaign, progress)
        })
    }

    /// `f` over the profile (read when the window has not read it), the
    /// playing character's progress (its completion record and titles) and
    /// the mission table.
    fn playstyle_judge<R>(
        &mut self,
        f: impl FnOnce(&Profile, &Progress<'_>, &MissionNames) -> Option<R>,
    ) -> Option<R> {
        let missions = self
            .daily
            .missions
            .get_or_insert_with(|| eden_base::game_tables::exe_tables().0)
            .clone();
        let profile = &*self
            .playstyle
            .profile
            .get_or_insert_with(|| load(&mut self.playstyle.held));
        let check = playstyle::mission_check(profile);
        let record = self.completion.playing_record();
        // Assumed: no record taken yet reads as not complete.
        let mission_complete = |m: u32| {
            let (Some(c), Ok(m16)) = (record, u16::try_from(m)) else {
                return false;
            };
            let (kind, flags) = missions.kind_flags(m16).unwrap_or_default();
            let row = AreaRow {
                campaign: missions.chapter(m16).unwrap_or_default(),
                region: missions.region(m16).unwrap_or_default(),
                kind,
                flags,
                thumbnail: 0,
                name_id: 0,
            };
            let continent = missions.continent(m16).unwrap_or_default();
            completion::is_area_complete(c, m, &row, continent, check)
        };
        let book = self.titles.book();
        // `display_tier` is GWCA's `max_title_tier_index`.
        let title_tier = |t: u32| book.track(t).map(|(inv, _)| (inv.tier, inv.display_tier));
        let progress = Progress {
            mission_complete: &mission_complete,
            title_tier: &title_tier,
        };
        f(profile, &progress, &missions)
    }

    /// `kShowXunlaiChest` (398-403): the chest does not open while
    /// the profile blocks it; a refused open gets `Deny`'s line.
    fn playstyle_chest(&mut self) {
        let blocked = self.playstyle_enforced()
            && self
                .playstyle
                .profile
                .get_or_insert_with(|| load(&mut self.playstyle.held))
                .block_xunlai_chest;
        self.inventory_host.set_storage_blocked(blocked);
        if self.inventory_host.take_storage_denied() {
            tracing::info!("playstyle restrictions: Xunlai chest not shown");
            self.playstyle_warning(item_text(ItemBlock::Xunlai), None);
        }
    }

    /// `RefreshEnterMissionButton` (495-501): Enter Mission greyed
    /// while `IsMissionEntryBlocked`, worked out again at a map change, a
    /// level, the switch, a profile edit, the record or a title (the scan
    /// walks every map).
    fn playstyle_mission_entry(&mut self) {
        use eden_client::player_stats::STAT_LEVEL;
        let enforced = self.playstyle_enforced();
        let mission = self.alcohol.mission();
        let level = self
            .hud
            .player_stats()
            .and_then(|s| s.get(STAT_LEVEL).and_then(|&l| u32::try_from(l).ok()));
        let key = (mission, enforced, level);
        if self.playstyle.entry == (Some(key), false) {
            return;
        }
        self.playstyle.entry = (Some(key), false);
        let blocked = enforced && mission.is_some_and(|m| self.playstyle_entry_blocked(m, level));
        tracing::debug!(blocked, "playstyle restrictions: Enter Mission gate");
        self.party_host.set_mission_blocked(blocked);
    }

    /// `IsMissionEntryBlocked` on `map` over the mission table.
    fn playstyle_entry_blocked(&mut self, map: u32, level: Option<u32>) -> bool {
        let here_pre_searing = self.gold_pre_searing();
        self.playstyle_judge(|p, progress, missions| {
            let areas: Vec<playstyle::AreaStory> = (0..missions.len())
                .map(|m| {
                    let m16 = u16::try_from(m).unwrap_or(u16::MAX);
                    let [min_level, maps_to, chronology] = missions.story(m16).unwrap_or_default();
                    playstyle::AreaStory {
                        campaign: missions.chapter(m16).unwrap_or_default(),
                        flags: missions.kind_flags(m16).unwrap_or_default().1,
                        min_level,
                        maps_to,
                        chronology,
                    }
                })
                .collect();
            let map_blocked = |t: u32| {
                let Ok(t16) = u16::try_from(t) else {
                    return false;
                };
                missions.chapter(t16).is_some_and(|c| {
                    let pre = eden_client::daily_quests::is_pre_searing(missions.region(t16));
                    playstyle::map_block(p, here_pre_searing, pre, c, progress).is_some()
                })
            };
            Some(playstyle::mission_entry_blocked(
                p,
                map,
                &areas,
                level,
                &map_blocked,
                progress,
            ))
        })
        .unwrap_or(false)
    }

    /// GWToolbox's skill bar rules (`Update` 603-638,
    /// `EnforceSkillbar` 321-345, `kUpdateSkillbar` / `kSendLoadSkillTemplate`
    /// 467-492), once a frame: with a rule on, the player's and their heroes'
    /// bars are kept; a bar that changes into one breaking the profile is
    /// put back to the last that kept it (the client's own template load)
    /// with `RestoreSkillbar`'s warning line. Cleared at a map load and
    /// with every rule off.
    pub fn playstyle_skillbars(&mut self) {
        // The chest's block rides the same frame, and Enter Mission's gate.
        self.playstyle_chest();
        self.playstyle_mission_entry();
        let rules = self.playstyle_enforced()
            && playstyle::any_skillbar_rule(
                self.playstyle
                    .profile
                    .get_or_insert_with(|| load(&mut self.playstyle.held)),
            );
        if !rules {
            self.playstyle.legal.clear();
            self.playstyle.reverted.clear();
            return;
        }
        let bars = self.skills.posse_templates();
        let player = bars.first().map(|&(a, _)| a);
        self.playstyle
            .legal
            .retain(|a, _| bars.iter().any(|(b, _)| b == a));
        let data = self.skills.skill_data();
        for (agent, bar) in bars {
            let Some(last) = self.playstyle.legal.get(&agent).copied() else {
                // The bar streams in after the agent: an empty first slot
                // is not here yet.
                if bar.skills[0] != 0 {
                    self.playstyle.legal.insert(agent, bar);
                }
                continue;
            };
            if last == bar || self.playstyle.reverted.get(&agent) == Some(&bar) {
                continue;
            }
            self.playstyle.reverted.remove(&agent);
            let skill = |s: u32| {
                let r = data.as_ref()?.get(SkillId(s))?;
                (s != 0).then_some((r.campaign, r.attribute))
            };
            let breach = self.playstyle_judge(|p, progress, _| {
                playstyle::skillbar_violation(
                    p,
                    Some(agent) == player,
                    &bar.skills,
                    &skill,
                    progress,
                )
            });
            let Some(breach) = breach else {
                self.playstyle.legal.insert(agent, bar);
                continue;
            };
            tracing::info!(agent, ?breach, "playstyle restrictions: skill bar put back");
            self.playstyle.reverted.insert(agent, bar);
            // `RestoreSkillbar`: the load, then the line (its result unread).
            let code = eden_client::template::encode_skill(&last);
            let loaded = self.skills.load_skill_code(agent, &code);
            tracing::debug!(
                agent,
                loaded,
                "playstyle restrictions: last legal bar loaded"
            );
            let (text, campaign) = match breach {
                BarBreach::Locked => (EdenText::PlaystyleRevertLocked, None),
                BarBreach::HeroLocked => (EdenText::PlaystyleRevertHeroLocked, None),
                BarBreach::Campaign(c) => (EdenText::PlaystyleRevertCampaign, Some(c)),
                BarBreach::OneAttribute => (EdenText::PlaystyleRevertAttribute, None),
            };
            self.playstyle_warning(text, campaign);
        }
    }

    /// A notify on the window, kept for the frame.
    pub(super) fn playstyle_notify(&mut self, n: Notify) -> bool {
        let host = &mut self.playstyle;
        if host.window.as_ref().is_some_and(|w| w.owns(n)) {
            host.pending.push(n);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "test fixtures")]

    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::qol::playstyle::Profile;
    use eden_client::ui_missions::{CHAPTER_OFFSET, MissionNames, STRIDE};

    use crate::world_ui::WorldUi;

    use eden_feeds::world_request::WorldRequest;

    /// A travel into Factions with "Enforce campaign order" and
    /// Prophecies not finished: refused with the warning line while the
    /// profile is enforced, sent when it is not. Catches the gate missing at
    /// `take_requests` or ignoring the switch.
    #[test]
    fn travel_is_refused_only_while_enforced() {
        let mut rows = vec![0u8; STRIDE * 3];
        rows[STRIDE * 2 + CHAPTER_OFFSET] = 2;
        let mut ui = WorldUi::default();
        ui.daily.missions = Some(MissionNames::from_rows(&rows).expect("rows"));
        ui.playstyle.profile = Some(Profile {
            enforce_campaign_order: true,
            ..Profile::default()
        });
        let travel = ItemOrder::Game(GameOrder::TravelMission {
            mission: 2,
            territory: 0,
            district: 0,
            language: 0,
            flag: 1,
        });
        ui.requests.push(WorldRequest::Item(travel));
        assert_eq!(
            ui.take_requests(),
            [WorldRequest::Item(travel)],
            "enforce off: sent"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        let lines = ui.chat.queued();
        ui.requests.push(WorldRequest::Item(travel));
        assert_eq!(ui.take_requests(), [], "enforce on: refused");
        assert_eq!(ui.chat.queued(), lines + 1, "the warning line");
        // A hero add, refused with the block list while enforced.
        let olias = ItemOrder::Game(GameOrder::HeroActivate { hero: 14 });
        ui.playstyle.profile = Some(Profile {
            hero_block_list: vec![14],
            ..Profile::default()
        });
        let lines = ui.chat.queued();
        ui.requests.push(WorldRequest::Item(olias));
        assert_eq!(ui.take_requests(), [], "hero add refused");
        assert_eq!(ui.chat.queued(), lines + 1, "its warning line");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 0);
        ui.requests.push(WorldRequest::Item(olias));
        assert_eq!(
            ui.take_requests(),
            [WorldRequest::Item(olias)],
            "sent when off"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        ui.playstyle.profile = Some(Profile {
            enforce_campaign_order: true,
            ..Profile::default()
        });
        // Core (row 1, campaign 0) is never locked.
        let core = ItemOrder::Game(GameOrder::TravelMission {
            mission: 1,
            territory: 0,
            district: 0,
            language: 0,
            flag: 1,
        });
        assert!(!ui.playstyle_refuses(&core));
        assert!(ui.playstyle_refuses(&travel));
    }

    /// "Lock the skillbar": the first bar is kept, a change is put
    /// back with one warning line (not again while the breaching bar stays),
    /// nothing with the profile not enforced. Catches the frame missing a
    /// change or repeating the put-back.
    #[test]
    fn a_locked_bar_is_put_back_only_while_enforced() {
        let mut ui = WorldUi::default();
        ui.playstyle.profile = Some(Profile {
            lock_skillbar: true,
            ..Profile::default()
        });
        ui.skills.test_bar(7, [1, 2, 0, 0, 0, 0, 0, 0]);
        ui.playstyle_skillbars();
        ui.skills.test_bar(7, [1, 3, 0, 0, 0, 0, 0, 0]);
        let lines = ui.chat.queued();
        ui.playstyle_skillbars();
        assert_eq!(ui.chat.queued(), lines, "enforce off: nothing");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        ui.playstyle_skillbars();
        ui.skills.test_bar(7, [1, 4, 0, 0, 0, 0, 0, 0]);
        ui.playstyle_skillbars();
        assert_eq!(ui.chat.queued(), lines + 1, "put back, one line");
        ui.playstyle_skillbars();
        assert_eq!(ui.chat.queued(), lines + 1, "once per change");
    }

    /// The next instance gives the agent's id to another character: its first
    /// bar is kept, not put back to the old one's. Fails if the `405` does not
    /// reach the kept bars.
    #[test]
    fn a_new_instance_keeps_no_bar_of_the_last() {
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.playstyle.profile = Some(Profile {
            lock_skillbar: true,
            ..Profile::default()
        });
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        ui.skills.test_bar(7, [1, 2, 0, 0, 0, 0, 0, 0]);
        ui.playstyle_skillbars();
        let load = eden_feeds::party_feed::PartyFeedItem::ServerTime { filetime: 0 };
        ui.pump_party(vec![load], None, &mut tree);
        ui.skills.test_bar(7, [3, 4, 0, 0, 0, 0, 0, 0]);
        let lines = ui.chat.queued();
        ui.playstyle_skillbars();
        assert_eq!(ui.chat.queued(), lines, "a new first bar");
    }

    /// "No consumables" refuses a usable item's use (sent with
    /// the profile not enforced); "No Xunlai Chest" keeps the chest shut with
    /// one line. Catches the item arm or the chest block missing.
    #[test]
    fn items_and_the_chest_are_refused_only_while_enforced() {
        use eden_link::game::{ItemDetailLow, ItemMessage};
        let res = eden_ui::game::test_support::resources();
        let mut tree = eden_ui::game::Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        let low = ItemDetailLow {
            item: 77,
            file_id: 5,
            item_type: 9,
            material: 0,
            field_22: 0,
            formula: 0,
            salvageable: 0,
            flags: 0,
            value: 10,
        };
        ui.inventory_host
            .pump(&mut tree, None, vec![ItemMessage::DetailLow(low)]);
        ui.playstyle.profile = Some(Profile {
            block_consumables: true,
            block_xunlai_chest: true,
            ..Profile::default()
        });
        let used = WorldRequest::Item(ItemOrder::Use { item: 77 });
        ui.requests.push(used.clone());
        assert_eq!(
            ui.take_requests(),
            std::slice::from_ref(&used),
            "enforce off: sent"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        let lines = ui.chat.queued();
        ui.requests.push(used);
        assert_eq!(ui.take_requests(), [], "a consumable refused");
        assert_eq!(ui.chat.queued(), lines + 1);
        ui.playstyle_skillbars();
        assert!(
            !ui.inventory_host.toggle_storage(&mut tree),
            "the chest stays shut"
        );
        ui.playstyle_skillbars();
        assert_eq!(ui.chat.queued(), lines + 2, "its line");
    }

    /// In an outpost whose mission is in a campaign the order has
    /// not unlocked, Enter Mission is greyed while enforced, and enabled
    /// again with the switch off. Catches the gate never reaching the party
    /// window.
    #[test]
    fn enter_mission_is_greyed_only_while_enforced() {
        use eden_client::ui_missions::FLAGS_OFFSET;
        let mut rows = vec![0u8; STRIDE * 3];
        rows[STRIDE * 2 + CHAPTER_OFFSET] = 2;
        rows[STRIDE * 2 + FLAGS_OFFSET + 1] = 0x01;
        let mut ui = WorldUi::default();
        ui.daily.missions = Some(MissionNames::from_rows(&rows).expect("rows"));
        ui.alcohol.set_mission(Some(2));
        ui.playstyle.profile = Some(Profile {
            enforce_campaign_order: true,
            ..Profile::default()
        });
        ui.playstyle_skillbars();
        assert!(!ui.party_host.mission_blocked(), "enforce off");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        ui.playstyle_skillbars();
        assert!(ui.party_host.mission_blocked(), "Factions locked");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 0);
        ui.playstyle_skillbars();
        assert!(!ui.party_host.mission_blocked());
    }

    /// The gate is worked out before the character's record is taken, a second
    /// into the world: once it is, and once a title arrives, it is worked out
    /// again, also for a character whose record was on file before.
    /// **Fails if** Enter Mission stays greyed for a character who finished
    /// the campaign.
    #[test]
    fn enter_mission_follows_the_record_and_the_titles() {
        use eden_client::agent_text::filter::MissionMap;
        use eden_client::maps::world_map::icons::MissionBits;
        use eden_client::title_track::title as t;
        use eden_client::ui_missions::FLAGS_OFFSET;
        use eden_link::game::{ItemMessage, TitleInv, TitleMessage};
        use eden_link::kinds::EncodedText;
        let mut rows = vec![0u8; STRIDE * 3];
        rows[STRIDE * 2 + CHAPTER_OFFSET] = 2;
        rows[STRIDE * 2 + FLAGS_OFFSET + 1] = 0x01;
        let mut ui = WorldUi::default();
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut service = eden_client::ui_strings::StringService::unavailable();
        ui.daily.missions = Some(MissionNames::from_rows(&rows).expect("rows"));
        ui.alcohol.set_mission(Some(2));
        ui.name_context.map = Some(MissionMap::Outpost);
        ui.account_inv.set_character("Alpha");
        ui.playstyle.profile = Some(Profile {
            enforce_campaign_order: true,
            ..Profile::default()
        });
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PlaystyleEnforce), 1);
        ui.playstyle_skillbars();
        assert!(ui.party_host.mission_blocked(), "no record yet");
        let done = vec![u32::MAX; 8];
        let bits = MissionBits {
            primary: done.clone(),
            secondary: done.clone(),
            hard_primary: done.clone(),
            hard_secondary: done,
            ..MissionBits::default()
        };
        let mut blocked = |ui: &mut WorldUi, name: &str, bits: &MissionBits| {
            ui.account_inv.set_character(name);
            for _ in 0..crate::world_ui::completion::CAPTURE_FRAMES {
                ui.completion_frame(&mut tree, &mut service, bits);
            }
            ui.playstyle_skillbars();
            ui.party_host.mission_blocked()
        };
        let none = MissionBits::default();
        assert!(blocked(&mut ui, "Alpha", &none), "nothing done");
        assert!(!blocked(&mut ui, "Alpha", &bits), "Prophecies is done");
        assert!(blocked(&mut ui, "Beta", &none), "not by this one");
        assert!(!blocked(&mut ui, "Alpha", &none), "its record is on file");

        // The profile asks for the campaign's titles too.
        if let Some(p) = &mut ui.playstyle.profile {
            p.require_campaign_titles_maxed = true;
        }
        ui.playstyle.entry.1 = true;
        ui.playstyle_skillbars();
        for title in [
            t::PROTECTOR_TYRIA,
            t::GUARDIAN_TYRIA,
            t::VANQUISHER_TYRIA,
            t::SKILL_HUNTER_TYRIA,
            t::TYRIAN_CARTO,
        ] {
            assert!(ui.party_host.mission_blocked(), "without title {title}");
            let full = TitleMessage::UpdateFull {
                title,
                inv: TitleInv::default(),
                progress: EncodedText(Vec::new()),
                name: EncodedText(Vec::new()),
            };
            ui.pump_items(vec![ItemMessage::Title(full)], &mut tree);
            ui.playstyle_skillbars();
        }
        assert!(!ui.party_host.mission_blocked(), "every title is maxed");
    }

    /// Catches a profile that does not parse replaced by the defaults with one
    /// edit; and, once it parses, by the same.
    ///
    /// Fails if `save` does not ask `Held`.
    #[test]
    fn an_unreadable_profile_is_kept_and_taken_in_once_it_reads() {
        use super::super::account_inv::{TEST_ROOT, set_test_root};
        let dir = set_test_root("playstyle-held");
        let mut held = super::Held::default();
        let mut profile = super::load(&mut held);
        profile.author = "A".to_owned();
        super::save(&mut held, &mut profile);
        let path = super::path().expect("the test's");
        let good = std::fs::read(&path).expect("an absent file is created");

        let bad = b"{ \"author\": ";
        std::fs::write(&path, bad).expect("write");
        let mut edited = super::load(&mut held);
        edited.author = "B".to_owned();
        super::save(&mut held, &mut edited);
        assert_eq!(std::fs::read(&path).expect("read"), bad);

        std::fs::write(&path, &good).expect("write");
        super::save(&mut held, &mut edited);
        assert_eq!(std::fs::read(&path).expect("read"), good);
        assert_eq!(edited, profile);
        TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
