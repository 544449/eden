//! The offline demo's scene (`EDEN_AGENTS=1`): the local
//! player in a full armour set and a cape, the NPC models that are hardest to draw,
//! then the set's walkers.
//!
//! Data only, Eden's choice (no client routine). The stress models **stand**
//! at home: most of their skeletons carry no walk or run sequence.
//!
//! **Archive-specific**, like [`DEFAULT_NPC_MODELS`]: every id here loaded
//! through `AgentLoader` from both Eden's container and a retail
//! archive.

use eden_assets::composite::WornPiece;

use super::{AgentKind, DEFAULT_NPC_MODELS};
use crate::geometry::PREGAME_APPEARANCE_WORD;

/// The player's appearance: the pregame character's (male Warrior), so the
/// world draws the character the pregame showed.
pub const PLAYER_APPEARANCE: u32 = PREGAME_APPEARANCE_WORD;

/// The player's armour: composite items 50..=54 of `0x33EA`, one family with
/// one piece per worn armour composite type 14..=18 (each replaces the base
/// part of its component, `resolver.rs`). 50, 51, 52 and 54 are the demo
/// roster Warrior's set (`eden-assets` `tests/real_armour_dye.rs`).
pub const PLAYER_WORN: [u16; 5] = [
    50, // type 14, component 6
    51, // type 15, component 3
    52, // type 16, component 4
    53, // type 17, component 2: the headpiece, over the base head (type 13)
    54, // type 18, component 5: the legs
];

/// The player's cape: composite item 13, the first id of composite type 9
/// (component 7) for race 0, profession 1. The cape is a composite part like a
/// worn piece, not a linked model. Its geometry carries the cloth record the
/// cloth simulation hangs; its emblem is `model::DEFAULT_TABARD`'s. A live
/// player's cape is its kind's `cape` instead.
pub const PLAYER_CAPE: u16 = 13;

/// NPC model file ids that are hard to draw, each with its trait.
///
/// The first two stand beside the player: the Ooze is a small model.
pub const STRESS_NPC_MODELS: [u32; 20] = [
    301_546, // 0x499EA: the Ooze, red, half transparent (cube 0x499E7)
    378_949, // 0x5C845: the over-glossy agent (texture 0x5C841), 3 DX9S subs, ps_2_0 105 tokens, ALPHAREF 128
    158_403, // 0x26AC3: generated-UV plate + MODULATE2X dark/bright backed layers
    9_062,   // 0x2366: a 3-layer material
    28_181,  // 0x6E15: an alpha-carrying surface
    368_336, // 0x59ED0: the halo aura; a double draw (sub 2)
    14_398,  // 0x383E: crystalline blade (program owns alpha)
    141_807, // 0x229EF: 4-layer chain with authored ops 0, 13, 4, 14
    346_556, // 0x549BC: green gem (du/dv collage slot)
    361_130, // 0x582AA: the lavender headpiece flame (du/dv, per-frame grModelColor)
    314_213, // 0x4CB65: the Devourer (texture 0x4CB57)
    157_527, // 0x26757: Kunavang (minipet), alpha cut-out on hover
    210_311, // 0x33587: the halo headpiece's 0/255 rim (texture 0x33585)
    174_382, // 0x2A92E: an aura plate
    348_282, // 0x5507A: skill-effect pillar (Ray of Judgement)
    135_899, // 0x212DB: flag gadget, quest-marker subs
    156_384, // 0x262E0: the bright white bamboo flag stand
    31_976,  // 0x7CE8: ground item glow card, not a billboard
    165_801, // 0x287A9: obelisk bowl sparkle
    298_262, // 0x48D16: magma gloves alone (composite item 2131's male geometry)
];

/// Worn pieces that are hard to draw, each on its own standing player in [`PLAYER_APPEARANCE`]:
/// composite item 2131, the magma gloves (composite type 16, texture `0x48D13`).
pub const STRESS_WORN: [u16; 1] = [2131];

/// Composite monsters that are hard to draw, `(skeleton file, part files)`: the
/// lava-torso creature, whose geometry file `0x45CC2` carries no skeleton — its
/// skeleton file `0x45CBE` holds the program's `"fire"` constant track (track
/// id `304872488`); and the flaming djinn (static fire, the generated-UV
/// layer), whose geometry `0x2560F` carries no skeleton either. Assumed: its
/// skeleton is `0x255ED` (153069).
pub const STRESS_COMPOSITE: [(u32, &[u32]); 2] = [(285_886, &[285_890]), (153_069, &[153_103])];

/// The demo set, in the synthetic set's order: the player first (the local
/// player), one player per [`STRESS_WORN`] piece beside it, the stress
/// models next, then [`DEFAULT_NPC_MODELS`].
#[must_use]
pub fn demo_kinds() -> Vec<AgentKind> {
    let player = AgentKind::Player {
        appearance: PLAYER_APPEARANCE,
        worn: PLAYER_WORN
            .iter()
            .chain(std::iter::once(&PLAYER_CAPE))
            .map(|&item_id| WornPiece { item_id, dye: None })
            .collect(),
    };
    let npc = |&model_file_id: &u32| AgentKind::Npc { model_file_id };
    std::iter::once(player)
        .chain(STRESS_WORN.iter().map(|&item_id| AgentKind::Player {
            appearance: PLAYER_APPEARANCE,
            worn: vec![WornPiece { item_id, dye: None }],
        }))
        .chain(STRESS_NPC_MODELS.iter().map(npc))
        .chain(
            STRESS_COMPOSITE
                .iter()
                .map(|&(skeleton_file_id, parts)| AgentKind::CompositeNpc {
                    skeleton_file_id,
                    parts: parts.to_vec(),
                }),
        )
        .chain(DEFAULT_NPC_MODELS.iter().map(npc))
        .collect()
}

/// The Ooze's demo scale: its model is ~45 units across, too small to judge
/// beside a ~160-unit player. Eden's choice.
pub const OOZE_SCALE: f32 = 4.0;

/// Stress NPCs drawn larger than their model, by model file id.
pub const STRESS_SCALES: [(u32, f32); 1] = [(301_546, OOZE_SCALE)];

/// `kind`'s placement scale in the demo: [`STRESS_SCALES`], else `1.0`.
#[must_use]
pub fn scale(kind: &AgentKind) -> f32 {
    match kind {
        AgentKind::Npc { model_file_id } => STRESS_SCALES
            .iter()
            .find(|(id, _)| id == model_file_id)
            .map_or(1.0, |&(_, s)| s),
        AgentKind::CompositeNpc { .. } | AgentKind::Player { .. } | AgentKind::GroundItem(_) => 1.0,
    }
}

/// Whether `kind` stands at home with no script: a [`STRESS_NPC_MODELS`] NPC,
/// a [`STRESS_COMPOSITE`] monster or a [`STRESS_WORN`] wearer.
#[must_use]
pub fn stands(kind: &AgentKind) -> bool {
    match kind {
        AgentKind::Npc { model_file_id } => STRESS_NPC_MODELS.contains(model_file_id),
        AgentKind::CompositeNpc {
            skeleton_file_id, ..
        } => STRESS_COMPOSITE
            .iter()
            .any(|(id, _)| id == skeleton_file_id),
        AgentKind::Player { worn, .. } => {
            matches!(worn.as_slice(), [piece] if STRESS_WORN.contains(&piece.item_id))
        }
        AgentKind::GroundItem(_) => false,
    }
}
