//! The game link's kinds feed: what each tagged model id **is** — the class
//! records an agent's `32 Create` model id resolves to.
//!
//! `32`'s `model` is type-tagged:
//! `MODEL_TAG_NPC | npc_id` resolves to the monster table row `86` filled,
//! and `MODEL_TAG_PLAYER | slot` to the player table row `89` filled.
//! The client's class lookup masks the top nibble and indexes the monster table
//! or the player table with the rest; the class messages `86` and `89` fill
//! those rows. Each event here therefore carries the **tagged model id it
//! answers**, so a consumer's table (`eden-client`'s `AgentKinds`) is keyed
//! exactly as the world's snapshot rows are, with no arithmetic.
//!
//! **Not `AgentEvent`**: a player record carries the character's name (chat
//! resolves a sender slot to it), and the agent feed is numbers
//! only. The name is a [`PlayerName`], whose `Debug` prints a length.
//!
//! **The names a name tag reads** (
//! the agent's coded name): `86`'s encoded class name rides its record,
//! and `155 MonsterUniqueName`, an agent's own encoded name, is
//! [`KindEvent::UniqueName`]. Both are [`EncodedText`], whose `Debug` prints
//! a length. A gadget's: its own name (`275
//! SetName`, also [`KindEvent::UniqueName`]), else its class's (`263 Class`,
//! [`KindEvent::GadgetClass`]).
//!
//! `87`'s composite pieces ride here too ([`KindEvent::NpcPieces`]; the agent
//! feed's `MonsterModel` carries them as well). What it does not carry: a
//! player's worn items (they come from the item stream and `110
//! EquipInitPlayer`, not from `89`).

use eden_network::game::typed::{GameMessage, MODEL_NPC_ID_MASK, MODEL_TAG_NPC, MODEL_TAG_PLAYER};

pub use eden_network::game::typed::{EncodedText, PlayerName};

/// One class record, keyed by the tagged model id it answers.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum KindEvent {
    /// `86 GAME_SMSG_NPC_UPDATE_PROPERTIES`: agents tagged `model_id` are this NPC.
    Npc {
        /// `MODEL_TAG_NPC | (npc_id & 0xFFFF)`, as `32` sends it.
        model_id: u32,
        /// `86`'s NPC id.
        npc_id: u32,
        /// The model `.dat` file id.
        model_file_id: u32,
        /// GWCA's `NPC::skin_file_id`.
        skin_file_id: u32,
        /// The class flags: the relation's ally / NPC / minion bits.
        class_flags: u32,
        /// The class's character adjustment: hue, saturation, lightness and the scale
        /// percent in its high byte.
        adjustment: u32,
        /// GWCA's `NPC::appearance`.
        appearance: u32,
        /// GWCA's `NPC::primary`.
        primary: u8,
        /// The class name, encoded.
        name: EncodedText,
    },
    /// `87 GAME_SMSG_NPC_UPDATE_MODEL`: the NPC's composite pieces
    /// (it sets the
    /// monster row's piece array). With pieces, `86`'s model file is the
    /// skeleton they skin on.
    NpcPieces {
        /// `MODEL_TAG_NPC | (npc_id & 0xFFFF)`, as [`Self::Npc`]'s.
        model_id: u32,
        /// The pieces' `.dat` file ids, the live entries only.
        file_ids: Vec<u32>,
    },
    /// `89 GAME_SMSG_UPDATE_PLAYER_INFO`: agents tagged `model_id` are this player.
    Player {
        /// `MODEL_TAG_PLAYER | player`.
        model_id: u32,
        /// The player-table slot (chat's sender slot).
        player: u32,
        /// The player's agent.
        agent: u32,
        /// The appearance word.
        appearance: u32,
        /// The player row's flag word. Bit `0x800` is the prebuilt-character
        /// flag for the player's own row.
        flags: u32,
        /// The character name. **Personal data**: `Debug` prints its length.
        name: PlayerName,
    },
    /// `90` (`PlayerBlank`): the slot's row is cleared.
    PlayerBlank {
        /// `MODEL_TAG_PLAYER | player`.
        model_id: u32,
        /// The slot.
        player: u32,
    },
    /// `155 GAME_SMSG_AGENT_UPDATE_NPC_NAME`: the agent's own name, which wins
    /// over its class's. Answers an agent, not a model id. Also `275`
    /// (gadget name), a gadget's own name: the target bar's gadget
    /// name reads the record's own name first, then its class's.
    UniqueName {
        /// The agent.
        agent: u32,
        /// The name, encoded.
        name: EncodedText,
    },
    /// 263 gadget class: gadget class `class`'s encoded name. Keyed by the
    /// untagged class id, **not** a tagged model id: a consumer keeps it apart
    /// from `86`/`89`'s rows.
    GadgetClass {
        /// The class id.
        class: u32,
        /// The model file (what the gadget agent loads).
        model_file_id: u32,
        /// `263`'s second word: the agent's type test needs `& 6` of it
        /// (`eden_client::qol::select_guard`).
        class_word: u32,
        /// The model scale in percent (`100` unscaled).
        scale: u8,
        /// The name, encoded.
        name: EncodedText,
    },
    /// `264 gadget class invisible with (class)`:
    /// class `class`'s second word becomes `1` (the table grows with zeroed
    /// rows if needed), which fails the type test's `& 6`. A `Misc` message, as
    /// [`KindEvent::GadgetState`].
    GadgetClassInvisible {
        /// The class id.
        class: u32,
    },
    /// `345`, the item pickup: item `item`
    /// is being picked up, so its ground agent is never picked until it goes
    /// (its type test refuses it; `eden_client::qol::select_guard::Pickups`).
    /// An `Item` message, still queued for the item feed too; queued by the
    /// link's dispatch, not [`KindEvent::from_message`].
    ItemPickup {
        /// The item id (an `Item` row's model id).
        item: u32,
    },
    /// 277 gadget state: gadget agent `agent`'s state word
    /// (which clip its model plays).
    /// A `Misc` message: queued by the link's dispatch, not
    /// [`KindEvent::from_message`].
    GadgetState {
        /// The agent.
        agent: u32,
        /// The state word.
        state: u32,
    },
    /// 274 gadget colour: gadget
    /// agent `agent`'s blit texture recoloured by the colour shift of `color`
    /// (`0`: reverted). A `Misc` message, as [`KindEvent::GadgetState`].
    GadgetColor {
        /// The agent.
        agent: u32,
        /// The colour id.
        color: u8,
    },
    /// 276 gadget team: the
    /// team's first party's colour. A `Misc`
    /// message, as [`KindEvent::GadgetState`].
    GadgetTeam {
        /// The agent.
        agent: u32,
        /// The team token.
        team: u32,
    },
    /// `72 CapeVisUpdate`: agent `agent` shows its cape or not. A `Misc`
    /// message, as [`KindEvent::GadgetState`].
    CapeVisible {
        /// The agent.
        agent: u32,
        /// `false`: hidden.
        visible: bool,
    },
    /// `69`–`71 CameraShake*`, for the
    /// camera (`eden_client::walk::camera::shake`). A `Misc` message, as
    /// [`KindEvent::GadgetState`].
    CameraShake {
        /// The magnitude's and the seconds' `f32` bits.
        bits: [u32; 2],
        /// The camera, an agent or a map point.
        at: eden_network::game::typed::ShakeAt,
    },
    /// `174 OverrideClass`:
    /// agent `agent` draws as NPC class `class` (`0`: its
    /// own look again; `eden_client::agent_model::class_override`). A `Misc`
    /// message, as [`KindEvent::GadgetState`].
    ClassOverride {
        /// The agent.
        agent: u32,
        /// The NPC class (`86`'s id), `0` to revert.
        class: u32,
    },
    /// `60 BadgeUpdate`:
    /// player `player`'s badge word (GWCA's `reforged_or_dhuums_flags`) becomes
    /// `(old & !clear) | set`. A `Misc` message, as [`KindEvent::GadgetState`];
    /// no class record (no model id).
    Badges {
        /// The player slot.
        player: u32,
        /// The bits set.
        set: u32,
        /// The bits cleared before `set` is applied.
        clear: u32,
    },
}

impl KindEvent {
    /// The class-record half of a typed message; `None` for the rest.
    #[must_use]
    pub fn from_message(message: &GameMessage) -> Option<Self> {
        Some(match message {
            GameMessage::MonsterClass(m) => Self::Npc {
                model_id: MODEL_TAG_NPC | (m.npc_id & MODEL_NPC_ID_MASK),
                npc_id: m.npc_id,
                model_file_id: m.model_file_id(),
                skin_file_id: m.words[1],
                class_flags: m.class_flags(),
                adjustment: m.words[2],
                appearance: m.words[3],
                primary: m.bytes[0],
                name: m.name.clone(),
            },
            GameMessage::MonsterComposite(c) => Self::NpcPieces {
                model_id: MODEL_TAG_NPC | (c.npc_id & MODEL_NPC_ID_MASK),
                file_ids: c.pieces().to_vec(),
            },
            GameMessage::PlayerClass(p) => Self::Player {
                model_id: MODEL_TAG_PLAYER | p.player,
                player: p.player,
                agent: p.agent.0,
                appearance: p.appearance,
                flags: p.words_14[0],
                name: p.name.clone(),
            },
            GameMessage::PlayerBlank { player_number } => Self::PlayerBlank {
                model_id: MODEL_TAG_PLAYER | *player_number,
                player: *player_number,
            },
            GameMessage::MonsterName { agent, name } | GameMessage::GadgetName { agent, name } => {
                Self::UniqueName {
                    agent: agent.0,
                    name: name.clone(),
                }
            }
            GameMessage::GadgetClass {
                class,
                words: [model_file_id, class_word],
                byte,
                name,
            } => Self::GadgetClass {
                class: *class,
                model_file_id: *model_file_id,
                class_word: *class_word,
                scale: *byte,
                name: name.clone(),
            },
            _ => return None,
        })
    }

    /// The tagged model id the record answers; `None` for an agent's own
    /// name.
    #[must_use]
    pub const fn model_id(&self) -> Option<u32> {
        match self {
            Self::Npc { model_id, .. }
            | Self::NpcPieces { model_id, .. }
            | Self::Player { model_id, .. }
            | Self::PlayerBlank { model_id, .. } => Some(*model_id),
            Self::UniqueName { .. }
            | Self::GadgetClass { .. }
            | Self::GadgetClassInvisible { .. }
            | Self::ItemPickup { .. }
            | Self::GadgetState { .. }
            | Self::GadgetColor { .. }
            | Self::GadgetTeam { .. }
            | Self::CapeVisible { .. }
            | Self::CameraShake { .. }
            | Self::ClassOverride { .. }
            | Self::Badges { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KindEvent;
    use eden_network::game::typed::{GameMessage, MODEL_TAG_PLAYER};

    /// `90` clears a slot keyed by the slot's tag; nothing else is a record.
    /// (The `86`/`89` mappings are tested through the mock's load, in
    /// `game::tests` — their structs cannot be built outside `eden-network`.)
    #[test]
    fn a_blank_is_keyed_by_the_slot_tag_and_other_messages_are_not_records() {
        assert_eq!(
            KindEvent::from_message(&GameMessage::PlayerBlank { player_number: 3 }),
            Some(KindEvent::PlayerBlank {
                model_id: MODEL_TAG_PLAYER | 3,
                player: 3
            })
        );
        assert_eq!(KindEvent::from_message(&GameMessage::ConfigEnd), None);
    }

    /// `263`'s second word is kept. Fixture: the two words differ from each
    /// other and from `1`, so a swap or a dropped word reads wrong. Fails with
    /// `class_word: *model_file_id` (or `0`).
    #[test]
    fn a_gadget_class_keeps_its_second_word() {
        use eden_network::game::typed::EncodedText;
        let message = GameMessage::GadgetClass {
            class: 12,
            words: [116_225, 4],
            byte: 80,
            name: EncodedText(vec![0x8103]),
        };
        assert_eq!(
            KindEvent::from_message(&message),
            Some(KindEvent::GadgetClass {
                class: 12,
                model_file_id: 116_225,
                class_word: 4,
                scale: 80,
                name: EncodedText(vec![0x8103]),
            })
        );
    }
}
