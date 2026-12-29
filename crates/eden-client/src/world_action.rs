//! What a click on an agent does: the default world action.
//!
//! A left click on an agent selects it and can run its default world action:
//! [`click_action`] picks it ([`default_action`] behind a filter) and it is
//! sent: attack (`CtoS 38`), follow (`51`) for a living agent else walk to its
//! point, interact (`57`), pickup (`63`), a UI action, or use (`81`). A single
//! click never calls the target; a double click does, if alerts are allowed.
//!
//! While the Options box "Double-click to Attack/Interact" is checked every
//! single click is held back; a double click still acts ([`click_action`]'s
//! `single_click_acts`).
//!
//! **Eden's**: the enemy rule's weapon test (the first weapon slot's item, no
//! bundle held) is not done — [`Target::attack_weapon`] `None` gives no action
//! rather than a guess.

use crate::agent_text::filter::Relation;

/// A world action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldAction {
    /// Attack.
    Attack,
    /// Follow (a living agent), else walk to its point.
    Follow,
    /// Interact.
    Interact,
    /// Pick up.
    Pickup,
    /// A UI action.
    Ui,
    /// Use.
    Use,
}

/// What the rules read off the clicked agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// A living agent.
    Living {
        /// The status word's dead bit.
        dead: bool,
        /// The relation, if known.
        relation: Option<Relation>,
        /// It is a henchman.
        henchman: bool,
    },
    /// An item.
    Item,
    /// A gadget.
    Gadget,
}

/// The clicked agent and the player's side of the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The agent's kind.
    pub kind: TargetKind,
    /// The instance is an outpost.
    pub outpost: bool,
    /// The enemy rule's weapon test; `None`: not known.
    pub attack_weapon: Option<bool>,
}

/// The target's default world action.
pub fn default_action(t: Target) -> Option<WorldAction> {
    let TargetKind::Living {
        dead,
        relation,
        henchman,
    } = t.kind
    else {
        return Some(match t.kind {
            TargetKind::Item => WorldAction::Pickup,
            _ => WorldAction::Use,
        });
    };
    if dead {
        return Some(WorldAction::Follow);
    }
    match relation? {
        // Friendly.
        Relation::Ally | Relation::SpiritPet | Relation::Minion => Some(if t.outpost && henchman {
            WorldAction::Interact
        } else {
            WorldAction::Follow
        }),
        // Attackable.
        Relation::Neutral | Relation::Enemy => Some(if t.attack_weapon? {
            WorldAction::Attack
        } else {
            WorldAction::Follow
        }),
        Relation::Npc => Some(WorldAction::Interact),
    }
}

/// The default world action for a left click (`double`: a double click):
/// `None` for no action. `controlled_alive` and `is_self` are about the
/// player's controlled agent; `single_click_acts` is set while the
/// "Double-click to Attack/Interact" box is unchecked.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the click's and the pref's independent bits"
)]
pub fn click_action(
    t: Target,
    double: bool,
    controlled_alive: bool,
    is_self: bool,
    single_click_acts: bool,
) -> Option<WorldAction> {
    if !controlled_alive || is_self {
        return None;
    }
    // A single click is held back unless `single_click_acts`.
    if !double && !single_click_acts {
        return None;
    }
    // A single click on an ally, neutral, spirit/pet or minion does nothing.
    if !double
        && let TargetKind::Living {
            relation: Some(r), ..
        } = t.kind
        && matches!(
            r,
            Relation::Ally | Relation::Neutral | Relation::SpiritPet | Relation::Minion
        )
    {
        return None;
    }
    default_action(t)
}

/// The call flag: never for a single click.
pub const fn calls(double: bool, chat_allows_alert: bool) -> bool {
    double && chat_allows_alert
}
