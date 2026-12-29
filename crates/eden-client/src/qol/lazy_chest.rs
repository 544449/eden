//! GWToolbox's lazy chest looting (`Modules/GameSettings.cpp`
//! `OnKeyDownAction` 679–689, `OnChangeTarget` 700–770, setting 1819,
//! `GameSettings.h` 66 `lazy_chest_looting` **off**): while "target nearest
//! item" is pressed, the client's pick is overridden.
//!
//! `OnChangeTarget`, as written:
//! 1. The pick is an item reserved for me (`AgentItem::owner` = my agent)
//!    whose item record has `interaction & 0x10` **clear** (else it
//!    returns: the source's comments call this test "green", but the code
//!    keeps going only for an item that is NOT unique, so that is what is
//!    ported). The first gadget (agent array order) within
//!    `Range::Nearby` of it becomes the pick.
//! 2. The pick is a gadget ("presume it's the chest"): of the items reserved
//!    for me within `Range::Nearby` of it whose record has `0x10` clear, the
//!    one nearest me (at most `Range::Compass`; a tie goes to the later
//!    agent, the source's `dist > closest` test) is targeted instead.
//!
//! Nothing here sends: the target change is the client's local selection
//! (the player then picks the item up with Interact, the client's own
//! `CtoS`).
//!
//! Eden differs: an item agent whose record Eden does not hold is skipped in
//! step 2 (GWToolbox dereferences the record unchecked).
//!
//! Source: behaviour transcribed from GWToolbox++ `GameSettings.cpp`
//! (`origin/dev` `090f4ef59`). The ranges are the client's skill-table radii;
//! GWCA names are labels only.

/// Nearby: the client's skill-table radius; GWToolbox/GWCA use 252
/// (`Range::Nearby`).
pub const NEARBY: f32 = 240.0;
/// `GW::Constants::Range::Compass`.
pub const COMPASS: f32 = 5000.0;
/// `ItemData.flags` (GWCA's `interaction`) bit `OnChangeTarget` tests (the
/// unique / green bit, `inventory::naming`'s rarity).
pub const UNIQUE_FLAG: u32 = 0x10;

/// What `OnChangeTarget` reads of one agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// An item on the ground.
    Item {
        /// `AgentItem::owner` (0: nobody).
        owner: u32,
        /// Its record's `interaction`; `None` when Eden does not hold it.
        flags: Option<u32>,
    },
    /// A gadget.
    Gadget,
    /// Anything else.
    Other,
}

/// One agent, in agent array order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// Its id.
    pub id: u32,
    /// `x, y`.
    pub position: [f32; 2],
    /// What it is.
    pub kind: Kind,
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// An item reserved for `me` whose record has [`UNIQUE_FLAG`] clear.
fn mine_not_unique(kind: Kind, me: u32) -> bool {
    matches!(kind, Kind::Item { owner, flags: Some(f) } if owner == me && f & UNIQUE_FLAG == 0)
}

/// `OnChangeTarget`: the agent to target instead of the client's pick
/// `chosen`, or `None` to keep it. `me` is the controlled agent at `me_at`.
#[must_use]
pub fn retarget(chosen: u32, me: u32, me_at: [f32; 2], agents: &[Agent]) -> Option<u32> {
    let mut pick = *agents.iter().find(|a| a.id == chosen)?;
    let mut over = None;
    if let Kind::Item { owner, flags } = pick.kind
        && owner == me
    {
        if flags.is_none_or(|f| f & UNIQUE_FLAG != 0) {
            return None;
        }
        if let Some(gadget) = agents
            .iter()
            .find(|a| a.kind == Kind::Gadget && distance(a.position, pick.position) <= NEARBY)
        {
            pick = *gadget;
            over = Some(gadget.id);
        }
    }
    if pick.kind == Kind::Gadget {
        let mut closest = COMPASS;
        for a in agents {
            if !mine_not_unique(a.kind, me) || distance(a.position, pick.position) > NEARBY {
                continue;
            }
            let d = distance(me_at, a.position);
            if d > closest {
                continue;
            }
            over = Some(a.id);
            closest = d;
        }
    }
    over
}

#[cfg(test)]
mod tests {
    use super::{Agent, Kind, retarget};

    const ME: u32 = 1;

    fn item(id: u32, at: [f32; 2], owner: u32, flags: u32) -> Agent {
        Agent {
            id,
            position: at,
            kind: Kind::Item {
                owner,
                flags: Some(flags),
            },
        }
    }

    fn chest(id: u32, at: [f32; 2]) -> Agent {
        Agent {
            id,
            position: at,
            kind: Kind::Gadget,
        }
    }

    /// The chest picked: my nearest non-unique item beside it instead; a
    /// unique one, another player's and one far from the chest never.
    /// Fails when the owner test is dropped.
    #[test]
    fn a_chest_pick_becomes_my_nearest_item_beside_it() {
        let agents = [
            chest(10, [0.0, 0.0]),
            item(11, [100.0, 0.0], ME, 0),
            item(12, [50.0, 0.0], 2, 0),
            item(13, [40.0, 0.0], ME, super::UNIQUE_FLAG),
            item(14, [400.0, 0.0], ME, 0),
            item(15, [-200.0, 0.0], ME, 0),
        ];
        assert_eq!(retarget(10, ME, [60.0, 0.0], &agents), Some(11));
        assert_eq!(retarget(10, ME, [-190.0, 0.0], &agents), Some(15));
        assert_eq!(retarget(10, 9, [0.0, 0.0], &agents), None, "nothing is 9's");
    }

    /// My non-unique item next to a chest picked: the chest's nearest item
    /// of mine instead; a unique pick of mine is kept; another player's pick
    /// is kept. Fails when the unique return is inverted.
    #[test]
    fn my_item_beside_a_chest_rechooses_and_a_unique_pick_is_kept() {
        let agents = [
            item(20, [200.0, 0.0], ME, 0),
            chest(21, [0.0, 0.0]),
            item(22, [10.0, 0.0], ME, 0),
            item(23, [5.0, 0.0], ME, super::UNIQUE_FLAG),
            item(24, [30.0, 0.0], 3, 0),
        ];
        assert_eq!(retarget(20, ME, [12.0, 0.0], &agents), Some(22));
        assert_eq!(retarget(23, ME, [12.0, 0.0], &agents), None);
        assert_eq!(retarget(24, ME, [12.0, 0.0], &agents), None);
        assert_eq!(retarget(99, ME, [0.0, 0.0], &agents), None, "unknown pick");
    }
}
