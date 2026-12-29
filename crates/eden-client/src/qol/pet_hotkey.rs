//! GWToolbox's `CommandPet` hotkey (`HotkeyCommandPet.cpp`
//! 59–66), sent as the client's pet panel sends it (GWToolbox goes through
//! GWCA's `PartyMgr::SetPetBehavior`, `PartyMgr.cpp` 547–571).
//!
//! The pet panel's button sends the pet's priority target `(pet, target)` and
//! then the AI mode `(pet, mode)`: `CtoS 22` + `CtoS 21`. The pet's record
//! follows the `98` / `99` echoes.
//!
//! **The rule is the client's** (the pet commander button's click): a non-Fight
//! button sends target 0 and its mode. Fight takes the selection (the active
//! selection, any agent): with none, or the one the pet already has, it sends
//! target 0 and the pet's *current* mode (a second Fight on the same target
//! releases it); otherwise the selection and Fight. Both messages always go,
//! target first. GWCA's `SetPetBehavior` (Fight only on a living enemy, each
//! message only when it differs from the record) is not followed. GWToolbox
//! loops every pet but the client's panel is the player's one pet: one pet,
//! once.
//!
//! Source: GWCA names, as labels only.

/// The AI modes: Fight 0, Guard 1, Avoid Combat 2 (`GW::HeroBehavior`).
pub const AI_MODES: u32 = 3;
/// `HeroBehavior::Fight`.
pub const FIGHT: u32 = 0;

/// The player's pet as the client's pet manager keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pet {
    /// Its agent.
    pub agent: u32,
    /// The behaviour mode (`178 PetAdd`, then `98`).
    pub mode: u32,
    /// The locked target (`99`; 0 none).
    pub target: u32,
}

/// One message to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetOrder {
    /// `CtoS 22 CommandAiPriorityTarget {pet, target}`.
    Target {
        /// The pet.
        agent: u32,
        /// 0 clears.
        target: u32,
    },
    /// `CtoS 21 CommandAiMode {pet, mode}`.
    Mode {
        /// The pet.
        agent: u32,
        /// The behaviour mode.
        mode: u32,
    },
}

/// The pet commander button's click for the `behavior` button on `pet`;
/// `selection` is the selected agent (the active selection), any kind.
#[must_use]
pub fn orders(pet: Option<Pet>, behavior: u32, selection: Option<u32>) -> Vec<PetOrder> {
    let Some(pet) = pet else {
        return Vec::new();
    };
    if behavior >= AI_MODES {
        return Vec::new();
    }
    let (target, mode) = if behavior == FIGHT {
        match selection.filter(|&s| s != 0 && s != pet.target) {
            Some(s) => (s, FIGHT),
            None => (0, pet.mode),
        }
    } else {
        (0, behavior)
    };
    vec![
        PetOrder::Target {
            agent: pet.agent,
            target,
        },
        PetOrder::Mode {
            agent: pet.agent,
            mode,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The client's rule: target first, then the mode, always both; Fight
    /// on a new selection locks it; Fight with none, or on the locked one,
    /// releases the target and keeps the mode; another button clears the
    /// target. Catches GWCA's living-enemy or unchanged-record skips, or a lost
    /// release.
    #[test]
    fn pet_orders_follow_the_pet_panel_button() {
        let t = |target| PetOrder::Target { agent: 7, target };
        let m = |mode| PetOrder::Mode { agent: 7, mode };
        let pet = Pet {
            agent: 7,
            mode: 1,
            target: 0,
        };
        assert_eq!(orders(Some(pet), FIGHT, Some(40)), vec![t(40), m(FIGHT)]);
        assert_eq!(orders(Some(pet), FIGHT, None), vec![t(0), m(1)]);
        let locked = Pet { target: 40, ..pet };
        assert_eq!(orders(Some(locked), FIGHT, Some(40)), vec![t(0), m(1)]);
        assert_eq!(orders(Some(locked), 2, Some(40)), vec![t(0), m(2)]);
        assert_eq!(orders(Some(pet), 1, None), vec![t(0), m(1)]);
        assert_eq!(orders(None, 1, None), Vec::new());
        assert_eq!(orders(Some(pet), 3, None), Vec::new());
    }
}
