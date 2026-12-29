//! The calls: a call is the alert flag on an ordinary order, set while a key
//! bound to the alert action `0x94` is down (Control by default) and the player
//! is not observing.
//!
//! - **The Interact key** (`0x80`, Space) runs the default world action on the
//!   selection (`Targeting::world_action`). With no action and the alert held it
//!   sends `CtoS 35 {0, target}` for a dead target, else `{10, target}`; an
//!   attack sends `CtoS 38 {target, call}`, a use `CtoS 81 {gadget, call}`.
//! - The skill call (`CtoS 70`'s alert) is `eden_feeds::skill_feed`'s; the
//!   weapon-set call (`CtoS 37`) is the weapon bar's (`hud::weapons`).
//!
//! Without the alert the key does the same action with `call = 0` — talk
//! (`57`), pick up (`63`), use (`81`), attack (`38`), follow (`51`, plus `35
//! {3}` with the alert): [`interact_orders`], the sends a world click makes.
//!
//! Sent, one log line each. **Not built:** the dead target's walk to a point;
//! the mission-type notice (string `0x8c3`); the auto selection's attack
//! redirect (Eden has no auto selection); the HUD health / energy globes'
//! `35 {5 | 1}` + `68` (Eden has no globes). Clicks in the world are the agent
//! view's and send no default action.

use std::collections::BTreeSet;

use eden_client::game_order::GameOrder;
use eden_client::keybinds::KeyAction;

/// The Interact action (Space → `0x080`).
pub(super) const INTERACT: u16 = 0x80;

/// The weapon's item flag `0x2000000`: the default world action attacks a foe
/// only with an equipped weapon carrying it and no bundle held, else follows.
/// The bit's name is assumed from this use.
pub(super) const ITEM_FLAG_ATTACKS: u32 = 0x0200_0000;

/// simple alerts the Interact key sends.
mod simple_alert {
    /// The target is dead.
    pub(super) const DEAD: u8 = 0;
    /// "Following" (the follow action with the call).
    pub(super) const FOLLOW: u8 = 3;
    /// A living target.
    pub(super) const TARGET: u8 = 10;
}

/// The default world action on a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldAction {
    /// The attack order.
    Attack,
    /// The follow order (a living character), else walk to it.
    Follow,
    /// The interact order.
    Interact,
    /// The pickup order.
    Pickup,
    /// The use order.
    Use,
    /// No world action.
    None,
}

impl super::WorldUi {
    /// The default world action's weapon test: no bundle held and the
    /// weapon's flags say it attacks.
    pub(super) fn armed(&self) -> bool {
        !self.hud.holds_bundle()
            && self
                .inventory_host
                .weapon_flags()
                .is_some_and(|flags| flags & ITEM_FLAG_ATTACKS != 0)
    }

    /// The Interact key (module docs): the call on the selection, queued.
    pub(super) fn interact(&mut self) {
        self.interact_on(self.selected.unwrap_or(0));
    }

    /// [`Self::interact`] on `target` (the interaction list's activate too).
    pub(super) fn interact_on(&mut self, target: u32) {
        let action = self.targeting.world_action(target, self.armed());
        let alert = self.alert_held();
        self.world_action_on(target, action, alert);
    }

    /// The world action `action` on `target`: its orders, the call with them
    /// when `alert`.
    pub(super) fn world_action_on(&mut self, target: u32, action: WorldAction, alert: bool) {
        let dead = self.targeting.dead(target);
        for command in interact_orders(target, action, dead, alert) {
            tracing::info!(?command, ?action, alert, "interact key: order sent");
            // The attack, follow, interact, pickup and use orders each remove
            // the client control before the send; the alert's `35` does not.
            if !matches!(command, GameOrder::AlertSimple { .. }) {
                self.requests.push(super::WorldRequest::StopClientControl);
            }
            self.requests.push(super::WorldRequest::game(command));
        }
    }
}

/// A key went down or up: `keys` keeps the keys down that were bound to
/// `held` (the alert key, the suppress-actions key) when pressed (a release
/// always clears its key).
pub(super) fn held_key(
    keys: &mut BTreeSet<u8>,
    held: KeyAction,
    ui_key: u8,
    action: Option<KeyAction>,
    pressed: bool,
) {
    if !pressed {
        keys.remove(&ui_key);
    } else if action == Some(held) {
        keys.insert(ui_key);
    }
}

/// The alert-allowed test: `observer` is the observer flag.
pub(super) fn alert_held(keys: &BTreeSet<u8>, observer: bool) -> bool {
    !observer && !keys.is_empty()
}

/// The Interact key on `target` (0: no selection, passed on), `action` its
/// world action, `dead` its status, `alert` whether the call is held: the
/// orders, in send order (module docs).
///
/// `None` sends only with the alert (`35 {0 | 10, target}`). The call is the
/// alert: attack `38`; follow `51` for a living character (a dead one gets no
/// send), then with the call the simple alert `35 {3, target}`; interact `57`;
/// pickup `63`; use `81`. The same sends a world click makes (`hud::npc`'s
/// `world_clicks`).
pub(super) fn interact_orders(
    target: u32,
    action: WorldAction,
    dead: bool,
    alert: bool,
) -> Vec<GameOrder> {
    let call = u8::from(alert);
    let agent = target;
    match action {
        WorldAction::None if alert => vec![GameOrder::AlertSimple {
            alert: if dead {
                simple_alert::DEAD
            } else {
                simple_alert::TARGET
            },
            agent,
        }],
        WorldAction::None => Vec::new(),
        WorldAction::Attack => vec![GameOrder::Attack { agent, call }],
        WorldAction::Follow => {
            let mut out = Vec::new();
            if !dead {
                out.push(GameOrder::Follow { agent });
            }
            if alert {
                out.push(GameOrder::AlertSimple {
                    alert: simple_alert::FOLLOW,
                    agent,
                });
            }
            out
        }
        WorldAction::Interact => vec![GameOrder::Interact { agent, call }],
        WorldAction::Pickup => vec![GameOrder::Pickup { agent, call }],
        WorldAction::Use => vec![GameOrder::Use { agent, call }],
    }
}
