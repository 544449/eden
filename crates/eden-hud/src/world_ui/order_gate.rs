//! The client's map gate on the attack and skill orders, applied where every
//! world request leaves the world UI (`WorldUi::take_requests`), so no path — a
//! world click, the Interact key, a call (Ctrl + Space), the skill bar, a
//! hotkey, `/useskill` — can send one outside an explorable area.
//!
//! The client sends these only in an explorable area:
//! - The attack (`CtoS 38`), which also needs a local player; otherwise the
//!   client control is not removed either.
//! - The skill and attack-skill orders (`CtoS 70` / `39`), which also need a
//!   local player that is not dead.
//!
//! - The drop orders (`CtoS 44`) and the move-to-point commands for the player
//!   and the party (`CtoS 26` / `27`).
//!
//! Eden's skill bar already refuses `NotExplorable`
//! (`skillbar::order::Refusal`); this gate is the same rule at the one exit,
//! for the paths that build an order without it.

use eden_client::agent_text::filter::MissionMap;
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::skillbar::SkillbarCommand;

use super::WorldRequest;

/// Whether `r` is an order the attack order /
/// the skill order gate on the map (their client-control removal
/// comes after the gate, so a `StopClientControl` queued for them goes too).
fn map_gated(r: &WorldRequest) -> bool {
    matches!(
        r,
        WorldRequest::Item(ItemOrder::Game(GameOrder::Attack { .. }))
            | WorldRequest::Skill(
                SkillbarCommand::OrderSkill { .. } | SkillbarCommand::OrderAttackSkill { .. }
            )
    )
}

/// The other explorable-only orders: a drop (`CtoS 44`) and the
/// hero / party flags (`26` / `27`); they queue no `StopClientControl`.
fn map_gated_plain(r: &WorldRequest) -> bool {
    matches!(
        r,
        WorldRequest::Item(
            ItemOrder::Drop { .. }
                | ItemOrder::Game(
                    GameOrder::MoveToPoint { .. } | GameOrder::MoveToPointParty { .. }
                )
        )
    )
}

/// The orders that act on the world or on an agent, which the client does not
/// send while a cinematic plays. Eden's own senders (`/useskill`, hotkeys) are
/// cut here too; GWToolbox's `SkillToUse::Update` does not test a cinematic.
fn cinematic_gated(r: &WorldRequest) -> bool {
    map_gated(r)
        || map_gated_plain(r)
        || matches!(
            r,
            WorldRequest::Item(ItemOrder::Game(
                GameOrder::Interact { .. }
                    | GameOrder::Follow { .. }
                    | GameOrder::Pickup { .. }
                    | GameOrder::CommandAiPriorityTarget { .. }
            ))
        )
}

/// The requests that go on `map` (the instance type): outside an
/// explorable area an attack or skill order is dropped, and with it the
/// `StopClientControl` its path queued just before it (the client returns
/// before the client-control removal). While a `cinematic` plays the world
/// orders ([`cinematic_gated`]) are dropped the same way.
pub(super) fn gate(
    map: Option<MissionMap>,
    cinematic: bool,
    requests: Vec<WorldRequest>,
) -> Vec<WorldRequest> {
    if cinematic {
        let mut out: Vec<WorldRequest> = Vec::with_capacity(requests.len());
        for r in requests {
            if cinematic_gated(&r) {
                tracing::info!("order gate: world order not sent while a cinematic plays");
                if matches!(out.last(), Some(WorldRequest::StopClientControl)) {
                    out.pop();
                }
                continue;
            }
            out.push(r);
        }
        return gate(map, false, out);
    }
    if map == Some(MissionMap::Explorable) {
        return requests;
    }
    let mut out: Vec<WorldRequest> = Vec::with_capacity(requests.len());
    for r in requests {
        if map_gated_plain(&r) {
            tracing::info!(
                ?map,
                "order gate: drop / flag not sent outside an explorable area"
            );
            continue;
        }
        if map_gated(&r) {
            tracing::info!(
                ?map,
                "order gate: attack / skill order not sent outside an explorable area"
            );
            if matches!(out.last(), Some(WorldRequest::StopClientControl)) {
                out.pop();
            }
            continue;
        }
        out.push(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::world::AgentId;

    fn attack(call: u8) -> WorldRequest {
        WorldRequest::Item(ItemOrder::Game(GameOrder::Attack { agent: 9, call }))
    }

    /// Every attack / skill order shape a path builds — a world click's or
    /// the Interact key's `CtoS 38` (with its `StopClientControl`), a call's
    /// `CtoS 38 {target, 1}`, the bar's / a hotkey's / `/useskill`'s `CtoS
    /// 70` and an attack skill's `39` — is dropped in an outpost and while
    /// loading, kept in an explorable area; other requests always go.
    /// Fails when the gate tests `Outpost` only (a `None` map sends).
    #[test]
    fn no_attack_or_skill_order_leaves_outside_an_explorable_area() {
        let skill = WorldRequest::Skill(SkillbarCommand::OrderSkill {
            skill: eden_client::skill::SkillId(1),
            copy: 0,
            target: AgentId(9),
            alert: false,
        });
        let attack_skill = WorldRequest::Skill(SkillbarCommand::OrderAttackSkill {
            skill: eden_client::skill::SkillId(2),
            copy: 0,
            target: AgentId(9),
            alert: false,
        });
        let follow = WorldRequest::Item(ItemOrder::Game(GameOrder::Follow { agent: 9 }));
        let batch = || {
            vec![
                WorldRequest::StopClientControl,
                attack(0),
                attack(1),
                skill.clone(),
                attack_skill.clone(),
                WorldRequest::StopClientControl,
                follow.clone(),
            ]
        };
        for map in [Some(MissionMap::Outpost), Some(MissionMap::Loading), None] {
            let out = gate(map, false, batch());
            assert_eq!(out.len(), 2, "{map:?}");
            assert!(out.iter().all(|r| !map_gated(r)));
        }
        assert_eq!(gate(Some(MissionMap::Explorable), false, batch()).len(), 7);
    }

    /// A drop (`CtoS 44`) and a hero / party flag (`26` / `27`)
    /// never leave outside an explorable area; inside they go. Fails without
    /// `map_gated_plain`.
    #[test]
    fn drops_and_flags_wait_for_an_explorable_area() {
        let drop = WorldRequest::Item(ItemOrder::Drop {
            item: 5,
            quantity: 1,
        });
        let party = WorldRequest::Item(ItemOrder::Game(GameOrder::MoveToPointParty {
            x_bits: 0,
            y_bits: 0,
            plane: 0,
        }));
        let out = gate(
            Some(MissionMap::Outpost),
            false,
            vec![drop.clone(), party.clone()],
        );
        assert!(out.is_empty(), "expected none");
        assert_eq!(
            gate(Some(MissionMap::Explorable), false, vec![drop, party]).len(),
            2
        );
    }

    /// **NO WORLD ORDER LEAVES WHILE A CINEMATIC PLAYS**, in an
    /// explorable area too: an attack (and its `StopClientControl`), a skill
    /// order (`/useskill`'s), an interact, a follow; a cinematic skip and a
    /// chat line still go, and without the cinematic everything goes.
    /// Fails when `cinematic` is ignored.
    #[test]
    fn no_world_order_leaves_while_a_cinematic_plays() {
        let skill = WorldRequest::Skill(SkillbarCommand::OrderSkill {
            skill: eden_client::skill::SkillId(1),
            copy: 0,
            target: AgentId(9),
            alert: false,
        });
        let interact =
            WorldRequest::Item(ItemOrder::Game(GameOrder::Interact { agent: 9, call: 0 }));
        let follow = WorldRequest::Item(ItemOrder::Game(GameOrder::Follow { agent: 9 }));
        let batch = || {
            vec![
                WorldRequest::StopClientControl,
                attack(0),
                skill.clone(),
                interact.clone(),
                follow.clone(),
                WorldRequest::CinematicSkip,
            ]
        };
        let out = gate(Some(MissionMap::Explorable), true, batch());
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0], WorldRequest::CinematicSkip));
        assert_eq!(gate(Some(MissionMap::Explorable), false, batch()).len(), 6);
    }
}
