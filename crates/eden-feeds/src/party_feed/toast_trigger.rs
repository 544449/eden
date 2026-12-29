//! The toast trigger a party message raises.

use eden_client::agent_text::filter::MissionMap;
use eden_client::party::Member;
use eden_client::qol::toast::{Instance, Trigger, invite_counts, ready_check};
use eden_link::game::{InvitationEvent, PartyMessage};

use eden_base::world_types::VIEWER_MAP;

/// Party triggers kept until taken, at most (later ones dropped).
pub const MAX_PARTY_TAPS: usize = 64;

/// `GW::Map::GetInstanceType` from the instance's map type; `None` is the
/// viewer's map.
pub fn instance_of(map: Option<MissionMap>) -> Instance {
    match map.unwrap_or(VIEWER_MAP) {
        MissionMap::Outpost => Instance::Outpost,
        MissionMap::Explorable => Instance::Explorable,
        MissionMap::Loading => Instance::Other,
    }
}

/// The toast trigger a party message raised, with the table after it:
/// `me` the player, `mine` the player's party (its id and players),
/// `leading` the leader test, `map` the instance's type.
///
/// - `OnPartyInviteReceived`: an invitation received, while leading in an
///   outpost.
/// - `OnPartyPlayerReady` → `CheckLastToReady`: a signal in the player's
///   party ([`ready_check`] over `(is_me, is_signaled)`).
pub fn party_trigger(
    message: &PartyMessage,
    me: Option<u32>,
    mine: Option<(u32, &[Member])>,
    leading: Option<bool>,
    map: Option<MissionMap>,
) -> Option<Trigger> {
    match *message {
        PartyMessage::Invitation {
            event: InvitationEvent::Received,
            ..
        } => invite_counts(instance_of(map), leading == Some(true)).then_some(Trigger::Invite),
        PartyMessage::MemberSignal { party, .. } => {
            let (id, players) = mine?;
            if u32::from(party) != id {
                return None;
            }
            let members: Vec<(bool, bool)> = players
                .iter()
                .map(|m| (Some(m.player) == me, m.signalled()))
                .collect();
            ready_check(&members)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::party::{FLAG_SIGNALLED, Member};
    use eden_client::qol::toast::Trigger;
    use eden_link::game::{InvitationEvent, PartyMessage};

    use super::party_trigger;

    /// The invite counts only received, while leading, in an outpost; the
    /// ready check only in the player's party, by its members' signals.
    /// Catches an invite while not leading, in an explorable, or for a sent
    /// one; a ready check from another party or with a member unticked.
    #[test]
    fn party_messages_raise_the_invite_and_the_ready_check() {
        let received = PartyMessage::Invitation {
            party: 5,
            event: InvitationEvent::Received,
        };
        let outpost = Some(MissionMap::Outpost);
        assert_eq!(
            party_trigger(&received, None, None, Some(true), outpost),
            Some(Trigger::Invite)
        );
        assert_eq!(
            party_trigger(&received, None, None, Some(false), outpost),
            None
        );
        assert_eq!(
            party_trigger(
                &received,
                None,
                None,
                Some(true),
                Some(MissionMap::Explorable)
            ),
            None
        );
        let sent = PartyMessage::Invitation {
            party: 5,
            event: InvitationEvent::Sent,
        };
        assert_eq!(party_trigger(&sent, None, None, Some(true), outpost), None);
        let member = |player, ticked: bool| Member {
            player,
            flags: if ticked { FLAG_SIGNALLED } else { 0 },
        };
        let signal = PartyMessage::MemberSignal {
            party: 3,
            player: 2,
            signalled: 1,
        };
        let others_ticked = [member(1, false), member(2, true)];
        assert_eq!(
            party_trigger(&signal, Some(1), Some((3, &others_ticked)), None, outpost),
            Some(Trigger::LastToReady)
        );
        let all = [member(1, true), member(2, true)];
        assert_eq!(
            party_trigger(&signal, Some(1), Some((3, &all)), None, outpost),
            Some(Trigger::EveryoneReady)
        );
        assert_eq!(
            party_trigger(&signal, Some(1), Some((4, &all)), None, outpost),
            None,
            "another party"
        );
        let waiting = [member(1, true), member(2, false)];
        assert_eq!(
            party_trigger(&signal, Some(1), Some((3, &waiting)), None, outpost),
            None
        );
    }
}
