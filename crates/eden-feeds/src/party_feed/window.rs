//! The party window: its view, its presses and the mission above it.

use eden_client::session::flow::{InviteName, PartyCommand};
use eden_ui::game::item_drop::{DropChoice, DropConfirm};
use eden_ui::game::party::{
    InviteView, Invites, PartyAction, PartyNotify, PartyView, PartyWindow, PlayerRow, mission_label,
};
use eden_ui::game::{Notify, Tree};

use super::invites::target_invite;
use super::{
    GUILD_HALL, HERO_ADD_BLOCKED, MOST_HEROES, NO_PARTIES_FLAG, PartyHost, enter_override,
};

/// The warning no dialog shows for.
const WARNING_NO_DIALOG: u8 = 8;

impl PartyHost {
    /// The local party as the window shows it.
    pub(super) fn view(&self) -> Option<PartyView> {
        let me = self.me()?;
        let party = self.table.party_of(me)?;
        let tag = |agent: Option<u32>| agent.and_then(|a| self.bar_tag(party, a));
        let bar = |agent: Option<u32>| self.roster_bar(party, agent);
        let mut players: Vec<PlayerRow> = party
            .rows()
            .into_iter()
            .map(|row| PlayerRow {
                player: row.member.player,
                me: row.member.player == me,
                ready: row.member.signalled(),
                bar: self.player_bar(party, row.member),
                heroes: row.heroes.iter().map(|h| bar(Some(h.agent))).collect(),
            })
            .collect();
        // `PartyView::is_leader`'s fallback before `458`, the first player,
        // is the table's, not the sorted view's.
        let leader = self
            .table
            .leader()
            .or_else(|| Some(players.first().is_some_and(|p| p.me)));
        // GWToolbox's sort reorders the player rows only; a row's heroes go
        // with it (a player row owns its heroes).
        self.sort.apply(&mut players, |row| {
            row.bar
                .agent
                .and_then(|a| self.professions.get(&a).copied())
        });
        let henchmen = party
            .henchmen
            .iter()
            .map(|h| self.henchman_bar(party, h))
            .collect();
        let sections = self.team_agent_bars(party, true);
        // The pet rows' buttons (shown for an agent with pet data).
        let pet_numbers = sections[0]
            .iter()
            .map(|b| b.agent.and_then(|a| self.pet_number(a)))
            .collect();
        // The invitations' rows: the other party's first player and its
        // roster count.
        let invite = |id: u32| {
            let other = self.table.party(id);
            let agent = other
                .and_then(|p| p.players.first())
                .and_then(|m| self.agents.get(&m.player).copied());
            InviteView {
                party: id,
                name: agent.and_then(|a| self.names.get(&a).map(|&(_, key)| key)),
                tag: tag(agent),
                count: other.map_or(0, |p| u32::try_from(p.count()).unwrap_or(u32::MAX)),
            }
        };
        let invites = Invites {
            sent: self
                .table
                .invites_sent()
                .iter()
                .map(|&p| invite(p))
                .collect(),
            received: self
                .table
                .invites_received()
                .iter()
                .map(|&p| invite(p))
                .collect(),
        };
        let count = u32::try_from(party.count()).unwrap_or(u32::MAX);
        let locked = self.party_locked();
        let [can_add_heroes, can_invite] = self.offers(party, count, leader.unwrap_or(false));
        let mission = self
            .mission
            .filter(|_| self.mission_in_window())
            .and_then(|(kind, flags)| mission_label(kind, flags, locked));
        Some(PartyView {
            max: self.party_size.unwrap_or(count),
            players,
            henchmen,
            sections,
            pet_numbers,
            // The roster's minions.
            minions: self.minion_bars(),
            leader,
            // The ready-status feature flag is not read; an outpost's default.
            // The signals follow the instance type (0, not observing).
            locked,
            registered: self.battle_registered(),
            signals: self
                .instance_map
                .is_none_or(|m| m == eden_client::agent_text::filter::MissionMap::Outpost),
            ready_status: true,
            can_ready: true,
            can_add_heroes,
            hero_picks: self.hero_picks(party),
            mission,
            // Hard mode shows when the server allows it (`StoC 112`); there is
            // no map gate.
            hard_mode: self.hard_mode_allowed.then_some(self.hard_mode),
            can_invite,
            invites,
            // Whether the map lets parties form.
            can_form: self.mission_flags() & NO_PARTIES_FLAG == 0,
            // Instance type 1: the window has no
            // formation.
            explorable: self.instance_map
                == Some(eden_client::agent_text::filter::MissionMap::Explorable),
        })
    }

    /// Whether `party`, of `count` with its heroes and henchmen, offers "Add
    /// a Hero" and the invite row. A map whose limits are not known has none.
    ///
    /// The hero list: the local row, instance type 0, not the mission flags'
    /// `0x4000000`; hidden in a full party and with every hero (at most 7) in
    /// it. The invite row: the leader's, with room for a member and a player,
    /// in a guild hall always.
    pub(super) fn offers(
        &self,
        party: &eden_client::party::Party,
        count: u32,
        leads: bool,
    ) -> [bool; 2] {
        use eden_client::agent_text::filter::MissionMap;
        let [largest, most_players] =
            [self.party_size, self.player_limit].map(|n| n.unwrap_or(u32::MAX));
        let me = self.me();
        let mine = party.heroes.iter().filter(|h| Some(h.owner) == me).count();
        let hero = self.instance_map == Some(MissionMap::Outpost)
            && self.mission_flags() & HERO_ADD_BLOCKED == 0
            && count < largest
            && mine < self.hero_data.len().min(MOST_HEROES);
        let players = u32::try_from(party.players.len()).unwrap_or(u32::MAX);
        let invite = eden_client::party_listings::can_invite(
            leads,
            self.mission.is_some_and(|(kind, _)| kind == GUILD_HALL),
            [count, players],
            [largest, most_players],
        );
        [hero, invite]
    }

    /// The party toggle for the player's own party (`OpenParty` P and the Start
    /// menu's Party item): in an outpost (instance type 0) an open window is
    /// raised and none is opened; elsewhere an open window closes (the mission
    /// button's own frame with it), a closed one opens. Nothing is sent.
    pub fn toggle(&mut self, tree: &mut Tree) {
        use eden_client::agent_text::filter::MissionMap;
        if matches!(self.instance_map, None | Some(MissionMap::Outpost)) {
            if let Some(w) = &self.window {
                tree.raise_top_level(w.window);
            }
            return;
        }
        self.closed = self.window.is_some();
        self.project(tree);
    }

    /// A shot page's end: no controlled agent (no view to re-project),
    /// the window and its mission frame closed (a page pumping the shot
    /// party opens them again).
    pub fn close_shot(&mut self, tree: &mut Tree) {
        self.controlled = None;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        if let Some(f) = self.mission_frame.take() {
            f.close(tree);
        }
    }

    /// Opens, updates or closes the window for the table.
    pub(super) fn project(&mut self, tree: &mut Tree) {
        let closed = self.closed;
        let enabled = self.mission_enabled();
        let party = self.target_party();
        match (self.view().filter(|_| !closed), self.window.as_mut()) {
            (Some(view), Some(window)) => {
                window.set_target_party(party);
                window.update(tree, &view);
                window.set_selected(tree, self.selected);
                window.set_mission_enabled(tree, enabled);
                window.layout(tree);
            }
            (Some(view), None) => {
                let mut window = PartyWindow::open_placed(tree, &view, self.forms.as_ref());
                window.set_tick_toggle(self.tick_toggle);
                window.set_mission_enabled(tree, enabled);
                window.set_target_party(party);
                window.set_selected(tree, self.selected);
                window.layout(tree);
                self.window = Some(window);
            }
            (None, _) => {
                if let Some(window) = self.window.take() {
                    window.close(tree);
                }
            }
        }
        self.project_mission_frame(tree);
        self.follow_invite_target(tree);
    }

    /// Whether the party window carries the mission button:
    /// [`enter_override`], else the legacy mission button preference (set: the
    /// party window; clear: the button's own frame).
    fn mission_in_window(&self) -> bool {
        enter_override().unwrap_or(self.legacy_mission)
    }

    /// Enter Mission greyed by the profile; a change
    /// re-projects.
    pub fn set_mission_blocked(&mut self, on: bool) {
        if on != self.mission_blocked {
            self.mission_blocked = on;
            self.reproject = true;
        }
    }

    /// (tests): whether Enter Mission is greyed.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn mission_blocked(&self) -> bool {
        self.mission_blocked
    }

    /// The legacy mission button preference, each frame (the Options model's).
    pub fn set_legacy_mission(&mut self, on: bool) {
        if on != self.legacy_mission {
            self.legacy_mission = on;
            self.reproject = true;
        }
    }

    /// The mission button's own frame: shown with the button where the window has
    /// none, on the same rule (the leader's, while membership is unlocked, a
    /// map with a mission), labelled as the window's would be. The client
    /// creates the button only in an outpost instance: in an explorable (a
    /// mission or PvP map being played) the frame has none.
    fn project_mission_frame(&mut self, tree: &mut Tree) {
        use eden_client::agent_text::filter::MissionMap;
        use eden_ui::game::party::mission_frame::MissionFrame;
        let leader = self.view().is_some_and(|v| v.is_leader());
        let outpost = matches!(self.instance_map, None | Some(MissionMap::Outpost));
        let shown = leader && (!self.party_locked() || self.battle_registered());
        let label = self
            .mission
            .filter(|_| !self.mission_in_window() && outpost && shown && self.window.is_some())
            .and_then(|(kind, flags)| mission_label(kind, flags, self.battle_registered()));
        match (label, self.mission_frame.as_ref()) {
            (Some(label), Some(f)) => {
                f.set_label(tree, label);
                tree.set_enabled(f.button, self.mission_enabled());
            }
            (Some(label), None) => {
                let f = MissionFrame::open(tree, self.forms.as_ref(), label);
                tree.set_enabled(f.button, self.mission_enabled());
                self.mission_frame = Some(f);
            }
            (None, Some(_)) => {
                if let Some(f) = self.mission_frame.take() {
                    f.close(tree);
                }
            }
            (None, None) => {}
        }
    }

    /// `485 SelectWarning`: the leader's warning dialog with Yes / No buttons
    /// (an old one closes first), not for warning 8. Yes sends `CtoS 165 {0}`;
    /// No sends nothing. The box is the item drop's confirm (the same two
    /// buttons).
    pub(super) fn select_warning(&mut self, tree: &mut Tree, warning: u8) {
        if let Some(old) = self.warning.take() {
            old.close(tree);
        }
        let leader = self.view().is_some_and(|v| v.is_leader());
        let text = eden_client::party::PARTY_WARNINGS
            .get(usize::from(warning))
            .copied();
        if let Some(text) = text.filter(|_| leader && warning != WARNING_NO_DIALOG) {
            tracing::info!(warning, "mission entry warning (StoC 485): dialog");
            self.warning = Some(DropConfirm::open(tree, 0, text));
        }
    }

    /// The entry warning's answer; `true` when `notify` was its.
    fn warning_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if let Some(choice) = self.warning.as_ref().and_then(|w| w.notify(notify)) {
            // The start is the leader's: a lead lost while the box was open
            // sends nothing (`select_warning` opens it for a leader only).
            let leader = self.view().is_some_and(|v| v.is_leader());
            if choice == DropChoice::Drop(1) && leader {
                // In a guild hall Yes is the button's own click.
                if self.guild_battle() {
                    self.battle_click();
                } else {
                    self.commands.push(PartyCommand::CommitMission);
                }
            }
            if let Some(w) = self.warning.take() {
                w.close(tree);
            }
            return true;
        }
        false
    }

    /// A notify: the warning dialog's answer, then the window's own clicks
    /// become commands; anything else is handed back.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<Notify> {
        if self.warning_notify(tree, notify) {
            return None;
        }
        // The Select Mission dialog (`select_mission`).
        if self.select_notify(tree, notify) {
            return None;
        }
        // The battle guide (`battle`).
        if self.battle_notify(tree, notify) {
            return None;
        }
        // The button in its own frame, as the window's (its Enter Mission
        // click sends `CtoS 165 {1}`; "Select Mission" asks for the list).
        if self
            .mission_frame
            .as_ref()
            .is_some_and(|f| f.pressed(notify))
        {
            self.mission_click(tree);
            return None;
        }
        let Some(window) = self.window.as_mut() else {
            return Some(notify);
        };
        match window.notify(tree, notify) {
            // The join panel's Accept / Decline and Kick on a sent
            // invitation (the leader's, a party on its list — the window offers
            // them so).
            PartyNotify::Action(
                action @ (PartyAction::AcceptInvite(p)
                | PartyAction::DeclineInvite(p)
                | PartyAction::CancelInvite(p)),
            ) => {
                if let Ok(party) = u16::try_from(p) {
                    self.commands.push(match action {
                        PartyAction::AcceptInvite(_) => PartyCommand::InviteAccept(party),
                        PartyAction::DeclineInvite(_) => PartyCommand::InviteDecline(party),
                        _ => PartyCommand::InviteCancel(party),
                    });
                }
                None
            }
            PartyNotify::Action(PartyAction::Ready(ready)) => {
                self.commands.push(PartyCommand::Signal(ready));
                None
            }
            PartyNotify::Action(PartyAction::Leave) => {
                self.commands.extend(self.leave_commands());
                None
            }
            // The mission start button's Enter Mission click → `CtoS 165 {1}`
            // (a `485` answer opens the warning dialog, `select_warning`).
            // Not done: its under-size warning (string `0x4c7`).
            PartyNotify::Action(PartyAction::EnterMission) => {
                self.mission_click(tree);
                None
            }
            // The hard mode button → `CtoS 155`; the shown mode re-projects
            // from the server's bit (a refusal snaps back).
            PartyNotify::Action(PartyAction::HardMode(on)) => {
                self.commands.push(PartyCommand::HardMode(on));
                self.project(tree);
                None
            }
            // The invite frame's button: 1 s debounce;
            // the typed name → the member invite by name (`CtoS 161`; a name
            // past 20 units is not sent); nothing typed → the manual target:
            // a player gets the member invite (`160`), a henchman the henchman
            // invite (`159`). A click only.
            PartyNotify::Action(PartyAction::Invite) => {
                if !self.invite_press.admit(std::time::Instant::now()) {
                    return None;
                }
                let units = window.take_invite(tree);
                if !units.is_empty() {
                    if let Some(name) = InviteName::new(&units) {
                        self.commands.push(PartyCommand::InviteByName(name));
                    }
                } else if let Some(command) = window.invite_target().and_then(target_invite) {
                    self.commands.push(command);
                }
                None
            }
            PartyNotify::Action(PartyAction::AddHero(hero)) => {
                self.hero_adds.push(hero);
                None
            }
            // Opens or closes the hero's commander panel.
            PartyNotify::Action(PartyAction::HeroCommander(agent)) => {
                self.commander_toggles.push(agent);
                None
            }
            PartyNotify::Action(PartyAction::PetCommander(agent)) => {
                self.pet_toggles.push(agent);
                None
            }
            // The member kick per
            // kind: a player the member removal (`CtoS 169`), a henchman
            // the henchman removal (`168`), a hero
            // the hero deactivate of its hero id (`31`).
            PartyNotify::Action(PartyAction::Kick(member)) => {
                if let Some(command) = self.kick_command(member) {
                    self.commands.push(command);
                }
                None
            }
            // It opens the Party Search window; nothing is sent.
            PartyNotify::Action(PartyAction::Search) => {
                self.search_pressed = true;
                None
            }
            PartyNotify::Consumed => None,
            PartyNotify::Pass(n) => Some(n),
        }
    }

    /// Each frame: the window lays out again when its size changed (a grip
    /// drag, a drop; the formation on every size).
    pub fn relayout(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.reproject) {
            self.project(tree);
        }
        if let Some(window) = self.window.as_mut() {
            window.relayout_if_resized(tree);
        }
    }

    /// The open window's Leave button.
    #[cfg(any(test, feature = "test-support"))]
    pub fn leave_button(&self) -> Option<eden_ui::game::FrameId> {
        self.window.as_ref().map(PartyWindow::leave_button)
    }

    /// What the client's Leave button sends, also for GWToolbox's
    /// `LeaveParty`, which presses it: the party leave, `CtoS 162`, then one
    /// `CtoS 31 {0x28}` for every hero, only while the instance type is 0.
    /// Nothing is sent for a henchman.
    pub fn leave_commands(&self) -> impl Iterator<Item = PartyCommand> + use<> {
        use eden_client::agent_text::filter::MissionMap;
        use eden_client::session::flow::transport::ALL_HEROES;
        let outpost = matches!(self.instance_map, None | Some(MissionMap::Outpost));
        std::iter::once(PartyCommand::Leave)
            .chain(outpost.then_some(PartyCommand::HeroDeactivate(ALL_HEROES)))
    }
}
