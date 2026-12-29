//! GWToolbox's Reroll window (`eden_ui::game::reroll_window`) on
//! the world UI and the world's half of a reroll (`RerollWindow.cpp`, rules
//! in `eden_client::qol::reroll`).
//!
//! - The window opens and closes with its Options switch
//!   (`EdenPref::RerollWindow`, hidden by default); its close box turns the
//!   switch off. It lists the account's characters the shell handed over
//!   (the roster of the last Play, [`super::super::WorldUi::set_reroll_roster`]).
//! - A click (`Draw` 588–599) keeps the plan (the map, the party's next
//!   leader) and asks the shell for the reroll ([`WorldRequest::Reroll`]):
//!   it leaves for character select, the screens play the character. In an
//!   explorable area a yes/no box asks first (`Draw` 522–527).
//! - The played character's first world gets the plan back
//!   ([`super::super::WorldUi::reroll_arrived`]) and sends, once each and only
//!   then, GWToolbox's follow-ups: `CtoS 177` back to the map (district 0,
//!   then the district), the party leave, `/invite <leader>`.
//!
//! - A Hero Builds "Reroll to \<name> and load build"
//!   press ([`super::super::WorldUi::reroll_and_load`], GWToolbox
//!   `Build::RerollAndLoad`: `Reroll(name, true, true)`) is a reroll with
//!   both switches on whose plan carries the build; the played character's
//!   world loads it once its follow-ups are over, within 10 s of the press
//!   (`Build::Update`; `eden_client::qol::reroll::PendingLoad`).
//!
//! The leader's name is the player table's (`89`/`90`), sent in the invite
//! line and never logged.
//!
//! Source: GWToolbox++ `Windows/RerollWindow.cpp` (`origin/dev`
//! `090f4ef59`).

use std::time::Instant;

use eden_client::chat::{ChatTab, CommType, compose};
use eden_client::eden_text::{EdenText, resolve};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::maps::world_map::nearest::{Adjacency, Outposts};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::reroll::{
    self, Here, Origin, PendingLoad, Plan, RerollPrefs, Seen, Step, WorldSteps,
};
use eden_client::salvage::{CONFIRM_NO, CONFIRM_YES};
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::reroll_window::RerollWindow;
use eden_ui::game::{Notify, Tree};

use super::super::{WorldRequest, WorldUi};
use eden_base::world_types::PlayedCard;

/// The world map's travel flag (`CtoS 177`'s last field), as the Travel
/// window sends it.
const TRAVEL_FLAG: u8 = 1;
/// No map (`MapID::None`), never unlocked.
const NO_MAP: u32 = 0;
/// The window's boxes' prefs, in
/// `eden_ui::game::reroll_window::SWITCHES`' order.
const SWITCH_PREFS: [EdenPref; 3] = [
    EdenPref::RerollTravelBack,
    EdenPref::RerollRejoinParty,
    EdenPref::RerollReturnOnFail,
];
/// The explorable prompt's identity.
const PROMPT_NAME: &str = "EdenRerollPrompt";

/// What asked for a reroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The window's button.
    Window,
    /// `/reroll`.
    Typed,
    /// A map of the Completion window, to travel near.
    Map(u32),
}

/// The window, the account's characters, the clicks for the frame, and a
/// reroll's follow-ups.
#[derive(Debug, Default)]
pub struct RerollHost {
    window: Option<RerollWindow>,
    /// The roster of the last Play and the card played from it.
    pub(super) roster: Option<PlayedCard>,
    /// Characters clicked since the last frame (roster indices).
    clicks: Vec<usize>,
    /// `/reroll`'s cards since the last frame (roster indices).
    typed: Vec<usize>,
    /// The Completion window's clicks since the last frame (roster index,
    /// map).
    travels: Vec<(usize, u32)>,
    /// The Reroll lists' keys and the lists' revision they were read at.
    pub(in crate::world_ui) choice: (Option<u64>, reroll::Choice),
    /// The explorable area's box and the click it holds.
    prompt: Option<(MsgBox, (usize, Asked))>,
    /// Its yes, for the next frame.
    confirmed: Option<(usize, Asked)>,
    /// The played character's follow-ups (`Update` after the select).
    steps: Option<WorldSteps>,
    /// The Hero Builds' reroll presses since the last
    /// frame (roster index, the build's load).
    load_clicks: Vec<(usize, PendingLoad)>,
    /// The played character's build to load
    /// (`pending_reroll_build`).
    pub(in crate::world_ui) load: Option<PendingLoad>,
    /// A reroll back's reason, for the next
    /// frame's chat line.
    failed: Option<reroll::Failure>,
    /// The window's box clicks since the last
    /// frame (`SWITCHES` index, state).
    switched: Vec<(usize, bool)>,
}

impl RerollHost {
    /// `RerollWindow::IsRerolling` in the played
    /// character's world: its follow-ups not over.
    pub(in crate::world_ui) const fn rerolling(&self) -> bool {
        self.steps.is_some()
    }
}

impl RerollHost {
    /// A notify on the window or the box; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if let Some((b, slot)) = self.prompt.as_ref()
            && b.owns(notify)
        {
            let (yes, slot) = (b.pressed(notify), *slot);
            match yes {
                Some(SLOT_YES) => self.confirmed = Some(slot),
                Some(SLOT_NO) => {}
                _ => return true,
            }
            if let Some((b, _)) = self.prompt.take() {
                b.close(tree);
            }
            return true;
        }
        // A box's click.
        if let Some(click) = self.window.as_ref().and_then(|w| w.switched(notify)) {
            self.switched.push(click);
            return true;
        }
        let Some(slot) = self.window.as_ref().and_then(|w| w.on_notify(notify)) else {
            return false;
        };
        self.clicks.push(slot);
        true
    }
}

/// The frame's inputs from the maps.
#[derive(Clone, Copy)]
pub struct RerollMaps<'a> {
    /// `eden_maps::maps_hud::MapsHud::travel_here`: the map and its type.
    pub here: Option<eden_client::qol::travel::Here>,
    /// `eden_maps::maps_hud::MapsHud::party_search_here`: region, language,
    /// district.
    pub district: Option<eden_client::qol::party_search::Here>,
    /// `GetIsMapUnlocked(m)`.
    pub unlocked: &'a dyn Fn(u32) -> bool,
}

impl WorldUi {
    /// The shell's roster of the last Play (the account's
    /// characters, the one playing).
    pub fn set_reroll_roster(&mut self, played: Option<PlayedCard>) {
        self.hud.reroll.roster = played;
    }

    /// This world is the reroll's character: its follow-ups
    /// start (`WaitForCharacterLoad`).
    pub fn reroll_arrived(&mut self, mut plan: Plan) {
        tracing::info!(?plan, "reroll: the character's world; follow-ups armed");
        // A reroll back logs why the first one
        // failed (`RerollSuccess`: `Log::ErrorW(failed_message)`).
        self.hud.reroll.failed = plan.failed.take();
        self.hud.reroll.load = plan.load.take();
        self.hud.reroll.steps = Some(WorldSteps::new(plan, Instant::now()));
    }

    /// Where the player is, as the reroll rules read it: `None` until the
    /// map is ready (`GetIsMapReady`: a map, a controlled character).
    fn reroll_here(&self, maps: RerollMaps<'_>) -> Option<Here> {
        let (here, district) = (maps.here?, maps.district?);
        self.party_host.controlled()?;
        Some(Here {
            mission: here.mission,
            outpost: here.outpost,
            region: district.region,
            language: u32::from(district.language),
            district: u32::from(district.district),
        })
    }

    /// `GetNextPartyLeader()`: the party's first player that is not mine,
    /// with a name in the player table.
    fn reroll_leader(&self) -> Option<Vec<u16>> {
        let me = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.player_of(a));
        let players = self.party_host.client_players();
        if players.len() < 2 {
            return None;
        }
        players
            .iter()
            .filter(|m| Some(m.player) != me)
            .find_map(|m| {
                let slot = u16::try_from(m.player).ok()?;
                self.hud.obfuscator.player_name(slot).map(<[u16]>::to_vec)
            })
    }

    /// One frame: the window open or closed by its switch, a click's plan
    /// and request (an explorable one asked first), and a reroll's
    /// follow-ups; returns the travel orders for the shell.
    pub fn reroll_frame(
        &mut self,
        tree: &mut Tree,
        service: &StringService,
        (here, district): (
            Option<eden_client::qol::travel::Here>,
            Option<eden_client::qol::party_search::Here>,
        ),
        unlocked: &dyn Fn(u32) -> bool,
    ) -> Vec<ItemOrder> {
        let maps = RerollMaps {
            here,
            district,
            unlocked,
        };
        self.reroll_frame_in(tree, service, maps, eden_maps::maps_hud::map_tables())
    }

    /// [`Self::reroll_frame`] on `tables`.
    fn reroll_frame_in(
        &mut self,
        tree: &mut Tree,
        service: &StringService,
        maps: RerollMaps<'_>,
        tables: &MapTables,
    ) -> Vec<ItemOrder> {
        // The trade feed takes this frame's map and district too
        // (`trade_feed`).
        self.trade_feed_frame(maps.here.map(|h| h.mission), maps.district);
        // LiveSplit, fed the objective timer's newest run.
        let run = self
            .hud
            .timers
            .newest_run()
            .map(eden_client::web_feeds::livesplit::RunView::of);
        self.livesplit_frame(run);
        self.reroll_window_frame(tree, service);
        // The Hero Builds' reroll card reads the lists' keys.
        self.reroll_choice_sync();
        // `Log::ErrorW(failed_message)`.
        if let Some(failed) = self.hud.reroll.failed.take() {
            let line = resolve(failed.text(), None, service.language());
            self.chat.system_text(CommType::Warning.wire(), &line);
        }
        let here = self.reroll_here(maps);
        let clicks = std::mem::take(&mut self.hud.reroll.clicks)
            .into_iter()
            .map(|slot| (slot, Asked::Window));
        let typed = std::mem::take(&mut self.hud.reroll.typed)
            .into_iter()
            .map(|slot| (slot, Asked::Typed));
        let travels = std::mem::take(&mut self.hud.reroll.travels)
            .into_iter()
            .map(|(slot, map)| (slot, Asked::Map(map)));
        for slot in clicks.chain(typed).chain(travels).collect::<Vec<_>>() {
            if here.is_none_or(|h| h.outpost) {
                self.reroll_request(slot, here, maps, tables);
            } else if self.hud.reroll.prompt.is_none() {
                // `ConfirmDialog("You're currently in an explorable area…")`.
                let buttons = [(SLOT_YES, CONFIRM_YES), (SLOT_NO, CONFIRM_NO)];
                let b = MsgBox::open(
                    tree,
                    PROMPT_NAME,
                    StringKey::Eden {
                        text: EdenText::RerollExplorablePrompt,
                        num: None,
                    },
                    &buttons,
                );
                self.hud.reroll.prompt = Some((b, slot));
            }
        }
        if let Some(slot) = self.hud.reroll.confirmed.take() {
            self.reroll_request(slot, here, maps, tables);
        }
        // `Reroll(name, true, true)`, no prompt.
        let both = RerollPrefs {
            travel_back: true,
            rejoin_party: true,
            ..RerollPrefs::from_prefs(self.options.prefs())
        };
        for (slot, load) in std::mem::take(&mut self.hud.reroll.load_clicks) {
            let players = self.party_host.client_players().len();
            self.reroll_request_with(slot, here, maps, tables, both, (players, Some(load), None));
        }
        let orders = self.reroll_steps(here, maps);
        self.hero_reroll_load();
        orders
    }

    /// The Hero Builds' `Reroll to <name> and load
    /// build` press (`Build::RerollAndLoad`) for roster card `slot`: the
    /// reroll asked next frame, its plan carrying `build` (nothing for an
    /// empty code).
    pub(in crate::world_ui) fn reroll_and_load(
        &mut self,
        slot: usize,
        build: eden_client::qol::builds::Build,
    ) {
        if build.code.is_empty() {
            return;
        }
        let load = PendingLoad {
            build,
            at: Instant::now(),
        };
        self.hud.reroll.load_clicks.push((slot, load));
    }

    /// `Reroll(name, map)` on the next frame; nothing when the account has
    /// no such character.
    pub(in crate::world_ui) fn reroll_travel(&mut self, name: &[u16], map: u32) {
        let slot = self.hud.reroll.roster.as_ref().and_then(|p| {
            let cards = p.roster.characters();
            cards.iter().position(|c| c.name.matches_typed(name))
        });
        if let Some(slot) = slot {
            self.hud.reroll.travels.push((slot, map));
        } else {
            tracing::info!(map, "reroll: the account has no such character");
        }
    }

    /// The Reroll lists as keys, read again when the lists changed.
    pub(in crate::world_ui) fn reroll_choice_sync(&mut self) {
        use eden_client::qol::lists::ListId;
        let revision = self.options.lists_revision();
        if self.hud.reroll.choice.0 == Some(revision) {
            return;
        }
        let lists = self.options.lists();
        let choice = reroll::Choice::from_lists(
            lists.get(ListId::RerollExcluded),
            lists.get(ListId::RerollPreferred),
        );
        self.hud.reroll.choice = (Some(revision), choice);
    }

    /// The own characters `/reroll` takes by name, for the chat's
    /// suggestions; none while the own names are hidden.
    pub(in crate::world_ui) fn suggested_characters(
        &mut self,
    ) -> Vec<eden_client::qol::command_list::Value> {
        let on = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
        if on(EdenPref::HideNames) && on(EdenPref::HideNamesSelf) {
            return Vec::new();
        }
        self.reroll_choice_sync();
        let host = &self.hud.reroll;
        host.roster.as_ref().map_or_default(|played| {
            let cards: Vec<reroll::Card<'_>> = played
                .roster
                .characters()
                .iter()
                .map(|c| reroll::Card {
                    primary: c.primary_profession,
                    name: &c.name,
                })
                .collect();
            reroll::values(&cards, &host.choice.1, Some(played.index))
        })
    }

    /// `CmdReroll`: the card [`reroll::command`] picks is asked next frame
    /// as a window click would be; an error is a chat line. The playing
    /// character found by profession is "No available character…"
    /// (`Reroll` refuses it); by name, nothing.
    pub(in crate::world_ui) fn cmd_reroll(&mut self, arg: Option<&str>) {
        self.reroll_choice_sync();
        let choice = &self.hud.reroll.choice.1;
        let played = self.hud.reroll.roster.as_ref();
        let cards: Option<Vec<reroll::Card<'_>>> = played.map(|p| {
            p.roster
                .characters()
                .iter()
                .map(|c| reroll::Card {
                    primary: c.primary_profession,
                    name: &c.name,
                })
                .collect()
        });
        let current = played.map(|p| p.index);
        let found = reroll::command(arg, cards.as_deref(), choice);
        match found {
            Ok((slot, true)) if Some(slot) == current => {
                self.cmd_line(reroll::CommandError::NoProfession.text());
            }
            Ok((slot, _)) => {
                if Some(slot) != current {
                    tracing::info!(slot, "/reroll: the reroll asked");
                    self.hud.reroll.typed.push(slot);
                }
            }
            Err(e) => self.cmd_line(e.text()),
        }
    }

    /// Each frame with the resources: the open
    /// window's hint on one line (`RerollWindow::fit_hint`).
    pub fn reroll_fit(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.hud.reroll.window.as_ref() {
            w.fit_hint(tree, res);
        }
    }

    /// The window as its switch wants it.
    fn reroll_window_frame(&mut self, tree: &mut Tree, service: &StringService) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::RerollWindow))
            != 0;
        // The boxes' clicks into their prefs.
        for (i, on) in std::mem::take(&mut self.hud.reroll.switched) {
            if let Some(&pref) = SWITCH_PREFS.get(i) {
                self.options.set_pref(PrefId::Eden(pref), u32::from(on));
            }
        }
        let switches = SWITCH_PREFS.map(|p| self.options.prefs().get(PrefId::Eden(p)) != 0);
        let host = &mut self.hud.reroll;
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.clicks.clear();
            return;
        }
        if host.window.is_none() {
            let language = service.language();
            let roster = host
                .roster
                .as_ref()
                .map(|p| (std::sync::Arc::clone(&p.roster), Some(p.index)));
            host.window = Some(RerollWindow::open(
                tree,
                &resolve(EdenText::RerollTitle, None, language),
                [
                    StringKey::Eden {
                        text: EdenText::RerollHint,
                        num: None,
                    },
                    StringKey::Eden {
                        text: EdenText::RerollNoCharacters,
                        num: None,
                    },
                ],
                roster,
                switches,
            ));
        }
        if let Some(w) = host.window.as_ref() {
            w.relayout(tree);
            w.set_switches(tree, switches);
        }
        if host.window.as_ref().is_some_and(|w| w.take_closed(tree)) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.clicks.clear();
            self.options
                .set_pref(PrefId::Eden(EdenPref::RerollWindow), 0);
        }
    }

    /// A click's plan, and the request for the shell (`Reroll`): never the
    /// playing character.
    /// A `/reroll` (`Reroll(name, travel, rejoin)`) rejoins with the switch
    /// alone, not only with others in the party; a map (`Reroll(name, map)`)
    /// travels there and does not rejoin, whatever the switches.
    fn reroll_request(
        &mut self,
        (slot, asked): (usize, Asked),
        here: Option<Here>,
        maps: RerollMaps<'_>,
        tables: &MapTables,
    ) {
        let mut prefs = RerollPrefs::from_prefs(self.options.prefs());
        let mut players = self.party_host.client_players().len();
        let mut to = None;
        match asked {
            Asked::Window => {}
            Asked::Typed => players = players.max(2),
            Asked::Map(map) => {
                prefs.rejoin_party = false;
                to = Some(map);
            }
        }
        self.reroll_request_with(slot, here, maps, tables, prefs, (players, None, to));
    }

    /// [`Self::reroll_request`] with `prefs`, a build to load after it and a
    /// map to travel near instead of back.
    fn reroll_request_with(
        &mut self,
        slot: usize,
        here: Option<Here>,
        maps: RerollMaps<'_>,
        tables: &MapTables,
        prefs: RerollPrefs,
        (players, load, to): (usize, Option<PendingLoad>, Option<u32>),
    ) {
        if self
            .hud
            .reroll
            .roster
            .as_ref()
            .is_none_or(|p| p.index == slot)
        {
            return;
        }
        let outposts = Outposts {
            tables,
            unlocked: maps.unlocked,
            adjacency: Adjacency::builtin(),
        };
        let valid = here.is_some_and(|h| outposts.is_valid(h.mission));
        let mut plan = reroll::plan(prefs, here, valid, players, self.reroll_leader());
        plan.load = load;
        if let Some(map) = to {
            // Without an outpost GWToolbox rerolls too, then fails the travel.
            let mission = outposts.nearest(map).unwrap_or(NO_MAP);
            plan.back = here.map(|h| Origin {
                mission,
                district: 0,
                ..Origin::of(h)
            });
        }
        // The card to go back to on a failure.
        plan.revert = self
            .hud
            .reroll
            .roster
            .as_ref()
            .map(|p| p.index)
            .filter(|_| prefs.return_on_fail);
        tracing::info!(slot, ?plan, "reroll window: the reroll asked");
        self.requests.push(WorldRequest::Reroll { slot, plan });
    }

    /// The follow-ups due now, each once: the travel as an order, the leave
    /// and the invite as requests.
    fn reroll_steps(&mut self, here: Option<Here>, maps: RerollMaps<'_>) -> Vec<ItemOrder> {
        let party_size = self
            .party_host
            .controlled()
            .map_or(1, |a| self.party_host.party_size_of(a));
        let Some(steps) = self.hud.reroll.steps.as_mut() else {
            return Vec::new();
        };
        let seen = Seen {
            here,
            unlocked: maps.unlocked,
            party_size: usize::try_from(party_size).unwrap_or(usize::MAX),
        };
        let step = steps.step(seen, Instant::now());
        if steps.stage() == reroll::Stage::Done {
            self.hud.reroll.steps = None;
        }
        match step {
            Some(Step::Travel(to)) => {
                tracing::info!(
                    mission = to.mission,
                    territory = to.region,
                    language = to.language,
                    district = to.district,
                    "reroll: CtoS 177 queued"
                );
                vec![ItemOrder::Game(GameOrder::TravelMission {
                    mission: u16::try_from(to.mission).unwrap_or(u16::MAX),
                    // The low byte: international (−2) is `0xfe`.
                    territory: to.region.to_le_bytes()[0],
                    district: u16::try_from(to.district).unwrap_or(u16::MAX),
                    language: u8::try_from(to.language).unwrap_or(u8::MAX),
                    flag: TRAVEL_FLAG,
                })]
            }
            Some(Step::LeaveParty) => {
                tracing::info!("reroll: the party is left");
                let leave = self.party_host.leave_commands();
                self.requests.extend(leave.map(WorldRequest::Party));
                Vec::new()
            }
            // `RerollFailed`'s reroll back.
            Some(Step::RerollBack { slot, plan }) => {
                tracing::info!(slot, ?plan, "reroll: back to the first character");
                self.requests.push(WorldRequest::Reroll { slot, plan });
                Vec::new()
            }
            Some(Step::Invite(line)) => {
                if let Ok(compose::Outgoing::Send { agent, text }) =
                    compose::compose(ChatTab::All, &line, &[], self.selected)
                {
                    tracing::info!("reroll: /invite sent");
                    self.requests.push(WorldRequest::Chat { agent, text });
                }
                Vec::new()
            }
            None => Vec::new(),
        }
    }
}

/// The `hud_qol_reroll` shot page: the window (English title and hint) over
/// four invented characters, the first one playing.
pub fn shot_window(tree: &mut Tree) -> RerollWindow {
    use eden_client::ui_strings::Language;
    use eden_client::{CharacterCard, CharacterName, PregameCharacters};
    let mut roster = PregameCharacters::from_login(0, 0, Vec::new());
    for (name, primary) in [
        ("Synthetic Delta", 1),
        ("Synthetic Alpha", 3),
        ("Synthetic Charlie", 6),
        ("Synthetic Bravo", 10),
    ] {
        roster.push(CharacterCard {
            name: CharacterName::new(name.to_owned()),
            error: 0,
            last_outpost: 449,
            campaign: 1,
            level: 20,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            primary_profession: primary,
            secondary_profession: 0,
            appearance_word: 0,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
        });
    }
    RerollWindow::open(
        tree,
        &resolve(EdenText::RerollTitle, None, Language::ENGLISH),
        [
            StringKey::Eden {
                text: EdenText::RerollHint,
                num: None,
            },
            StringKey::Eden {
                text: EdenText::RerollNoCharacters,
                num: None,
            },
        ],
        Some((std::sync::Arc::new(roster), Some(0))),
        // GWToolbox's defaults (`RerollWindow.h`).
        [true, true, false],
    )
}

#[cfg(test)]
mod tests;
