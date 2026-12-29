//! Invitations to a party: whom, how often, and the answers.

use eden_client::session::flow::PartyCommand;
use eden_ui::game::Tree;
use eden_ui::game::party::InviteTarget;

use super::PartyHost;

/// The invite frame's button debounce:
/// a press within [`INVITE_DEBOUNCE`] of the last admitted
/// one does nothing; an admitted press stamps the time before anything else
/// (an empty press too).
pub const INVITE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(1000);

/// The last admitted `+` press.
#[derive(Debug, Default)]
pub struct InviteDebounce(Option<std::time::Instant>);

/// What the invite row's target depends on: while it is the same, the row keeps
/// the target it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InviteFor {
    /// The manual target.
    pub(super) agent: u32,
    /// Its class flags.
    class_flags: u32,
    /// Its player, once known.
    pub(super) player: Option<u32>,
    /// It is in my party.
    pub(super) member: bool,
}

/// The `+` press's send for a manual target (`CtoS 160` / `159` carry a
/// `u16`; a wider id is not sent).
pub(super) fn target_invite(target: InviteTarget) -> Option<PartyCommand> {
    match target {
        InviteTarget::Player(p) => u16::try_from(p).ok().map(PartyCommand::InviteMember),
        InviteTarget::Agent(a) => u16::try_from(a).ok().map(PartyCommand::InviteHenchman),
    }
}

/// The most invitations kept between two looks.
pub(super) const MAX_INVITE_TAPS: usize = 16;

/// What `OnPartyInviteReceived` reads of the party table for
/// one received invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InviteParties {
    /// The leader test (the join panel's own gate).
    pub leader: bool,
    /// `GetIsPlayerTicked()`: my member's signal.
    pub ticked: bool,
    /// My party's roster count.
    pub mine: Option<usize>,
    /// The inviting party's.
    pub theirs: Option<usize>,
    /// The inviting party's leader (its first player, the row the join panel
    /// names), if known.
    pub inviter: Option<u32>,
    /// The instance is an outpost (`None` offline: taken as one).
    pub outpost: bool,
}

impl InviteDebounce {
    /// Whether a press at `now` runs; it stamps `now` if so.
    pub fn admit(&mut self, now: std::time::Instant) -> bool {
        if self
            .0
            .is_some_and(|last| now.saturating_duration_since(last) < INVITE_DEBOUNCE)
        {
            return false;
        }
        self.0 = Some(now);
        true
    }
}

impl PartyHost {
    /// The party of the manual target's player.
    pub(super) fn target_party(&self) -> Option<u32> {
        let player = self.player_of(self.selected?)?;
        self.table.party_of(player).map(|p| p.id)
    }

    /// The manage frame's agent selection: the invite row's target is the
    /// selection when the invite test admits it, else none. It runs when the
    /// target changes and when the target joins or leaves my party, and not on
    /// an invitation: the invited player's name stays in the row.
    pub(super) fn follow_invite_target(&mut self, tree: &mut Tree) {
        let now = self.selected.map(|agent| InviteFor {
            agent,
            class_flags: self.selected_class_flags,
            player: self.player_of(agent),
            member: self.is_member(agent),
        });
        let target = match (now, self.invite_row) {
            (Some(now), Some((was, target))) if now == was => target,
            (Some(now), _) => self.invite_target(now.agent),
            (None, _) => None,
        };
        let was = std::mem::replace(&mut self.invite_row, now.map(|now| (now, target)));
        if now.is_none() && was.is_none() {
            // Nothing was selected and nothing is: the client sends nothing.
            return;
        }
        let name = self
            .selected
            .filter(|_| target.is_some())
            .and_then(|a| self.names.get(&a).map(|&(_, key)| key));
        if let Some(window) = self.window.as_mut() {
            window.set_invite_target(tree, target, name);
        }
    }

    /// The client's invite test: a player not in my party and not already
    /// invited (Assumed: the player's party is on the sent list); else, with no
    /// player, a henchman (the class's flag `0x10`) not in my party, by agent.
    pub(super) fn invite_target(&self, agent: u32) -> Option<InviteTarget> {
        use eden_client::agent_text::filter::class_flag;
        let Some(player) = self.player_of(agent) else {
            let henchman = self.selected_class_flags & class_flag::MASK_20 != 0;
            return (henchman && !self.is_henchman(agent)).then_some(InviteTarget::Agent(agent));
        };
        let member = self.is_member(agent);
        let outgoing = self
            .table
            .party_of(player)
            .is_some_and(|p| self.table.invites_sent().contains(&p.id));
        (!member && !outgoing).then_some(InviteTarget::Player(player))
    }

    /// The context action's invite half:
    /// the active (manual) target's invite test.
    pub fn context_invite(&self) -> Option<InviteTarget> {
        self.selected.and_then(|a| self.invite_target(a))
    }

    /// The context action 1: the invite test
    /// again, then the member invite `(player)` / the henchman invite.
    pub fn context_accept(&mut self, target: InviteTarget) {
        if self.context_invite() == Some(target)
            && let Some(command) = target_invite(target)
        {
            self.commands.push(command);
        }
    }

    /// The parties whose invitation arrived since the last
    /// call, oldest first.
    pub fn take_invite_taps(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.invite_taps)
    }

    /// The table's facts for `party`'s invitation, while it is
    /// still on the received list (`None` once answered or cancelled).
    pub fn invite_parties(&self, party: u32) -> Option<InviteParties> {
        if !self.table.invites_received().contains(&party) {
            return None;
        }
        let me = self.me();
        let mine = me.and_then(|me| self.table.party_of(me));
        let theirs = self.table.party(party);
        let leader = self.view().is_some_and(|v| v.is_leader());
        Some(InviteParties {
            leader,
            ticked: me
                .zip(mine)
                .and_then(|(me, p)| p.players.iter().find(|m| m.player == me))
                .is_some_and(eden_client::party::Member::signalled),
            mine: mine.map(eden_client::party::Party::count),
            theirs: theirs.map(eden_client::party::Party::count),
            inviter: theirs.and_then(|p| p.players.first()).map(|m| m.player),
            outpost: self
                .instance_map
                .is_none_or(|m| m == eden_client::agent_text::filter::MissionMap::Outpost),
        })
    }

    /// The join panel's Accept on `party`'s invitation
    /// (the invitation accept, as `PartyAction::AcceptInvite`).
    pub fn accept_invite(&mut self, party: u32) {
        if let Ok(party) = u16::try_from(party) {
            self.commands.push(PartyCommand::InviteAccept(party));
        }
    }
}
