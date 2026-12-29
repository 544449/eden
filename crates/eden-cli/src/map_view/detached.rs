//! (OURS): what a detached view
//! (`MapView::set_detached`: the explorer view inside a live session) does
//! not send. The session runs on untouched; these are the last gate in
//! `Shell::follow_world_ui`, behind the input gates in `agent_view`.
//!
//! The rule: nothing the player does **in the world** reaches the server;
//! what manages the account, the party or the bags still does.
//!
//! Eden-original; the client has no such mode.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::inventory::trade::TradeOrder;
use eden_client::skillbar::SkillbarCommand;

/// Whether a detached view drops `command` (a map's, the agent view's or
/// the game layer's order on the item path).
///
/// Dropped, the orders that act in the world: target, follow, interact,
/// attack, pick up, use a gadget, a dialog's answer, dropping a bundle;
/// using an item; dropping an item or gold; dropping a maintained
/// buff; a merchant order; a trade request.
///
/// Kept: the cancel that entering sends; **travel** (the world map, the
/// Travel window, the guild hall, a district change: the
/// map change it causes ends the detached view as any other); and what
/// manages the account, the party or the bags: a hero's or the party's
/// flag, a hero's priority target and prioritized skill; the guild's orders,
/// attributes, templates, titles, the skill bar's layout, hero behaviour,
/// upgrades, moving, equipping, destroying, salvaging and identifying items,
/// the storage's gold, the weapon set, the quest log, alerts and compass
/// strokes, a trade already open.
pub(crate) const fn refuses(command: &ItemOrder) -> bool {
    use GameOrder as G;
    matches!(
        command,
        ItemOrder::Use { .. }
            | ItemOrder::Drop { .. }
            | ItemOrder::DropGold { .. }
            | ItemOrder::CancelBuff { .. }
            | ItemOrder::Transact(_)
            | ItemOrder::Trade(TradeOrder::Request { .. })
            | ItemOrder::Game(
                G::AgentSelection { .. }
                    | G::Follow { .. }
                    | G::Interact { .. }
                    | G::InteractResponse { .. }
                    | G::Attack { .. }
                    | G::Pickup { .. }
                    | G::Use { .. }
                    | G::UseResponse { .. }
                    | G::DropBundleItem
            )
    )
}

/// Whether a detached view drops the skill bar's `command`: a cast and an
/// attack skill, as the client refuses them while dead
/// (`eden_client::world::skill_refused_while_dead`). The bar's other orders
/// (its layout, an alert) are the interface's and still go.
pub(crate) const fn refuses_skill(command: &SkillbarCommand) -> bool {
    eden_client::world::skill_refused_while_dead(command)
}

/// What `/explore` does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Explore {
    /// Detach the view.
    Enter,
    /// Bring it back.
    Leave,
    /// Ask first: an explorable area, not yet confirmed in this instance.
    Ask,
    /// Not now: say so.
    Refuse,
}

/// `/explore`'s verdict. A detached view always
/// comes back. Otherwise: never while `busy` (observing, dead, a cinematic)
/// or while the instance is loading or unknown (`map`); at once in an
/// outpost; in an explorable area only once this instance's warning was
/// confirmed (`warned`).
pub(super) const fn explore(
    detached: bool,
    map: Option<eden_client::agent_text::filter::MissionMap>,
    busy: bool,
    warned: bool,
) -> Explore {
    use eden_client::agent_text::filter::MissionMap;
    if detached {
        return Explore::Leave;
    }
    match map {
        Some(MissionMap::Outpost) if !busy => Explore::Enter,
        Some(MissionMap::Explorable) if !busy => {
            if warned {
                Explore::Enter
            } else {
                Explore::Ask
            }
        }
        _ => Explore::Refuse,
    }
}

impl super::MapView {
    /// Each frame: `/explore` and its confirm box's
    /// answer, and the pull-backs: the controlled player's death (the
    /// session world's dead bit) and a cinematic's start (the view's
    /// cinematic hold) bring a detached view back, with a chat line.
    pub(super) fn explore_frame(&mut self) {
        use eden_client::eden_text::EdenText;
        let asked = self
            .world_ui(|ui, _, _| ui.take_explore_asked())
            .unwrap_or(false);
        let confirmed = self
            .world_ui(|ui, tree, _| ui.take_explore_answer(tree))
            .flatten();
        let dead = self
            .session_world
            .as_ref()
            .is_some_and(crate::ui_flow::session_world::SessionWorld::player_dead);
        let cinematic = self.cinematic_hold.is_some();
        // So does viewing an incoming trade request
        // (accepting it leaves detached mode first).
        let trade = self
            .world_ui(|ui, _, _| ui.take_explore_trade_viewed())
            .unwrap_or(false);
        if self.detached() && (dead || cinematic || trade) {
            self.set_detached(false);
            self.world_ui(|ui, _, _| ui.explore_line(EdenText::ExplorePulledBack));
        }
        // The game layer hides its HUD while detached.
        let detached = self.detached();
        self.world_ui(|ui, _, _| ui.set_explore_detached(detached));
        if confirmed == Some(true) {
            self.explore_warned = true;
        }
        if !asked && confirmed != Some(true) {
            return;
        }
        let observing = self.world_ui(|ui, _, _| ui.observer()).unwrap_or(false);
        let verdict = explore(
            self.detached(),
            self.maps_hud.instance_map(),
            observing || dead || cinematic,
            self.explore_warned,
        );
        // A confirmed box only ever enters.
        let verdict = match verdict {
            Explore::Leave if !asked => return,
            other => other,
        };
        let line = match verdict {
            Explore::Enter => {
                self.set_detached(true);
                // No player drawn yet: nothing detached.
                self.detached().then_some(EdenText::ExploreOn)
            }
            Explore::Leave => {
                self.set_detached(false);
                Some(EdenText::ExploreOff)
            }
            Explore::Ask => {
                self.world_ui(|ui, tree, _| ui.explore_confirm(tree));
                None
            }
            Explore::Refuse => Some(EdenText::ExploreRefused),
        };
        if let Some(line) = line {
            self.world_ui(|ui, _, _| ui.explore_line(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::MissionMap;

    use super::{Explore, explore};

    /// `/explore` toggles at once in an outpost, asks first in an explorable
    /// area until this instance's warning was confirmed, refuses while
    /// loading, outside a known instance or while busy (observing, dead, a
    /// cinematic), and always brings a detached view back.
    #[test]
    fn explore_enters_an_outpost_asks_in_an_explorable_and_refuses_while_loading() {
        let outpost = Some(MissionMap::Outpost);
        let explorable = Some(MissionMap::Explorable);
        assert_eq!(explore(false, outpost, false, false), Explore::Enter);
        assert_eq!(explore(true, outpost, false, false), Explore::Leave);
        assert_eq!(explore(false, explorable, false, false), Explore::Ask);
        assert_eq!(explore(false, explorable, false, true), Explore::Enter);
        assert_eq!(
            explore(false, Some(MissionMap::Loading), false, true),
            Explore::Refuse
        );
        assert_eq!(explore(false, None, false, true), Explore::Refuse);
        assert_eq!(explore(false, outpost, true, false), Explore::Refuse);
        assert_eq!(explore(false, explorable, true, true), Explore::Refuse);
        assert_eq!(
            explore(true, Some(MissionMap::Loading), true, false),
            Explore::Leave
        );
    }
}
