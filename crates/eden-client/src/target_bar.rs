//! The target bar's rules: the client's target window, the selection frame.
//! Pure functions of the selection and the target's state;
//! `eden_ui::game::target` draws them.
//!
//! | Here | Client |
//! |---|---|
//! | [`shown`] | shown iff a **manual** target exists |
//! | [`backdrop`] | the same: the consider color at alpha `0x80`, or none in an outpost, for a non-character, under mission flag `0x20000` with relation ≠ 3, or for a non-combatant team token |
//! | [`relation`] | The relation |
//! | [`non_combatant`] | The non-combatant team tokens: `'nonc'`, `'nonn'` |
//! | [`clears_on_death`] | On death: the selection is removed unless relation 1 |
//! | [`dots`] | the dots: enchanted, conditioned, hexed, weapon spell, dagger combo |
//! | [`fill`] | styles `0x20100`: skin by status, Deep Wound at 0.8, skin 8 with no status record |
//!
//! Source: GWCA names, as labels only.

use crate::agent_text::filter::{
    CharType, LIVING_TYPE_WORD, MissionMap, Relation, consider_colour,
};

/// The two non-combatant team tokens.
pub mod token {
    /// `'nonc'`.
    pub const NON_COMBATANT: u32 = 0x6e6f_6e63;
    /// `'nonn'`.
    pub const NON_COMBATANT_N: u32 = 0x6e6f_6e6e;
    /// `'mina'`: relation 2.
    pub const NEUTRAL: u32 = 0x616e_696d;
}

/// The model-id tag of a player character (`0x3xxxxxxx`).
pub const MODEL_TAG_PLAYER: u32 = 0x3000_0000;
/// The model-id tag mask.
pub const MODEL_TAG_MASK: u32 = 0xf000_0000;

/// The monster table's flag bits the relation reads.
pub mod class_flag {
    /// `& 0x30`: an ally (relation 1).
    pub const ALLY: u32 = 0x30;
    /// `& 0x200`: an NPC (6).
    pub const NPC: u32 = 0x200;
    /// `& 0x100`: a minion (5); none of the three: a spirit or pet (4).
    pub const MINION: u32 = 0x100;
    /// `& 0x4000`: a spirit (GWCA `NPC::IsSpirit`, `npc_flags & 0x4000`;
    /// assumed the same word as these flags). The relation does not read it.
    pub const SPIRIT: u32 = 0x4000;
}

/// The flags bit that limits the backdrop to foes.
pub const MISSION_FLAG_FOES_ONLY: u32 = 0x2_0000;

/// The backdrop's forced alpha.
pub const BACKDROP_ALPHA: u8 = 0x80;

/// Whether `token` is a non-combatant team token.
#[must_use]
pub const fn non_combatant(token: u32) -> bool {
    token == token::NON_COMBATANT || token == token::NON_COMBATANT_N
}

/// The relation: `token` the agent's team token, `own` the player's, `model_id`
/// its tagged model id, `class_flags` its monster class's flags (0 for a player
/// or when unknown).
#[must_use]
pub const fn relation(token: u32, own: u32, model_id: u32, class_flags: u32) -> Relation {
    if token == own {
        if model_id & MODEL_TAG_MASK == MODEL_TAG_PLAYER || class_flags & class_flag::ALLY != 0 {
            Relation::Ally
        } else if class_flags & class_flag::NPC != 0 {
            Relation::Npc
        } else if class_flags & class_flag::MINION != 0 {
            Relation::Minion
        } else {
            Relation::SpiritPet
        }
    } else if token == token::NEUTRAL {
        Relation::Neutral
    } else if non_combatant(token) {
        Relation::Npc
    } else {
        Relation::Enemy
    }
}

/// What the bar is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// A character (agent type `0xdb`).
    Character,
    /// A gadget (`0x200`).
    Gadget,
    /// An item (`0x400`).
    Item,
}

/// The target's facts the rules read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetFacts {
    /// What it is.
    pub kind: TargetKind,
    /// The relation (characters).
    pub relation: Option<Relation>,
    /// Its team token.
    pub team_token: u32,
    /// A player character.
    pub player: bool,
    /// The status word (`240`/`241`), if a record arrived.
    pub status: Option<u32>,
}

/// The status word's bits the bar reads.
pub mod status {
    /// Bleeding.
    pub const BLEEDING: u32 = 0x1;
    /// Conditioned.
    pub const CONDITIONED: u32 = 0x2;
    /// Dead.
    pub const DEAD: u32 = 0x10;
    /// Deep Wound.
    pub const DEEP_WOUND: u32 = 0x20;
    /// Poisoned or diseased.
    pub const POISONED: u32 = 0x40;
    /// Enchanted.
    pub const ENCHANTED: u32 = 0x80;
    /// A degeneration hex.
    pub const DEGEN_HEX: u32 = 0x400;
    /// Hexed.
    pub const HEXED: u32 = 0x800;
    /// A weapon spell.
    pub const WEAPON_SPELL: u32 = 0x8000;
}

/// The bar's visibility: a manual target exists.
#[must_use]
pub const fn shown(manual: Option<u32>) -> bool {
    manual.is_some()
}

/// The backdrop's tint as `0xAARRGGBB` (alpha `0x80`), or `None` for the
/// untinted dark frame (143005).
#[must_use]
pub fn backdrop(facts: &TargetFacts, map: MissionMap, mission_flags: u32) -> Option<u32> {
    if matches!(map, MissionMap::Outpost) || facts.kind != TargetKind::Character {
        return None;
    }
    if mission_flags & MISSION_FLAG_FOES_ONLY != 0 && facts.relation != Some(Relation::Enemy) {
        return None;
    }
    if non_combatant(facts.team_token) {
        return None;
    }
    let dead = facts.status.is_some_and(|s| s & status::DEAD != 0);
    let c = CharType {
        type_word: LIVING_TYPE_WORD,
        relation: facts.relation,
        status: if dead {
            crate::agent_text::filter::status::DEAD
        } else {
            0
        },
        player: facts.player,
        ..CharType::default()
    };
    let rgb = consider_colour(&c, map, 1) & 0x00ff_ffff;
    Some(u32::from(BACKDROP_ALPHA) << 24 | rgb)
}

/// Whether a death drops the target (relation ≠ 1).
#[must_use]
pub fn clears_on_death(relation: Option<Relation>) -> bool {
    relation != Some(Relation::Ally)
}

/// The health bar's fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetFill {
    /// The skin and the fill `0.=1`, Deep Wound
    /// scaled.
    Stat {
        /// The skin: 7 poison, 0 bleeding, 1 degen hex, 5 health.
        skin: u8,
        /// The drawn fill.
        fraction: f32,
    },
    /// No status record: skin 8.
    Unavailable,
}

/// Skin 8, the dark "unavailable" fill (205436).
pub const SKIN_UNAVAILABLE: u8 = 8;
/// Deep Wound's cap.
pub const DEEP_WOUND_SCALE: f32 = 0.8;

/// The target bar's health fill: `fraction` the integrated health.
#[must_use]
pub fn fill(status: Option<u32>, fraction: f32) -> TargetFill {
    let Some(s) = status else {
        return TargetFill::Unavailable;
    };
    let skin = if s & status::POISONED != 0 {
        7
    } else if s & status::BLEEDING != 0 {
        0
    } else if s & status::DEGEN_HEX != 0 {
        1
    } else {
        5
    };
    let mut f = if s & status::DEAD != 0 {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    };
    if s & status::DEEP_WOUND != 0 {
        f *= DEEP_WOUND_SCALE;
    }
    TargetFill::Stat { skin, fraction: f }
}

/// The dot frame's visible dots, in placement order from the right edge:
/// the dagger combo's cell (0..=2), then enchanted, conditioned, hexed,
/// weapon spell (143004 cells 0..=3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dots {
    /// The combo dot's cell (combo state 1..=3 → 0..=2).
    pub combo: Option<u8>,
    /// Cells 0..=3 shown.
    pub status: [bool; 4],
}

/// The dots for a living character's status word and combo state.
#[must_use]
pub fn dots(status: u32, combo: u8) -> Dots {
    Dots {
        combo: combo.checked_sub(1).filter(|&cell| cell < 3),
        status: [
            status & status::ENCHANTED != 0,
            status & status::CONDITIONED != 0,
            status & status::HEXED != 0,
            status & status::WEAPON_SPELL != 0,
        ],
    }
}

#[cfg(test)]
mod tests;
