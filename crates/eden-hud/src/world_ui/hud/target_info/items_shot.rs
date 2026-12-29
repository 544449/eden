//! The Target Info window over a made-up player's equipment
//! (`EDEN_UI_INGAME_TARGET_ITEMS`, `crate::ingame_shot`): the window's own
//! frame, fed as a session feeds it.
//!
//! **Invented**: the player.

use std::rc::Rc;
use std::sync::Arc;

use eden_client::agent_text::names::player_name;
use eden_client::armory::{EQUIP_SLOTS, EquipSlot};
use eden_client::options::{EdenPref, PrefId};
use eden_client::target_bar::MODEL_TAG_PLAYER;
use eden_client::ui_strings::StringService;
use eden_client::world::AgentKind;
use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage};
use eden_ui::game::{Rect, Resources, Tree};

use crate::world_ui::WorldUi;
use eden_world::agent_view::hud::Identity;

/// The made-up player's agent.
pub(super) const PLAYER: u32 = 9037;
/// Its name (**invented**).
const NAME: &str = "Invented Player";

/// The set's item ids.
pub(super) const SWORD: u32 = 1090;
const LEGS: u32 = 1091;
pub(super) const FEET: u32 = 1092;
const HANDS: u32 = 1093;
/// Sent for its slot, no detail of it sent.
const HEAD: u32 = 1094;

/// What each slot was sent; the others were sent empty.
const WORN: [(EquipSlot, u32); 5] = [
    (EquipSlot::RightHand, SWORD),
    (EquipSlot::LeftHand, LEGS),
    (EquipSlot::Boots, FEET),
    (EquipSlot::Gloves, HANDS),
    (EquipSlot::Head, HEAD),
];

/// The sword's name and modifier words.
const SWORD_WORDS: [u32; 14] = [
    0x2798_1409,
    0x24b8_0200,
    0x2768_009e,
    0x2408_0098,
    0x2530_0130,
    0x2468_01e2,
    0x2408_00dd,
    0x2530_01bb,
    0x2348_1a00,
    0x2408_015c,
    0x2532_02b8,
    0x22d8_0005,
    0xa7a8_160f,
    0xa498_7800,
];

/// The set's item ids, by `EquipSlot` index.
pub(super) fn held() -> Vec<u32> {
    let mut held = vec![0; EQUIP_SLOTS];
    for (slot, id) in WORN {
        if let Some(at) = held.get_mut(slot.index()) {
            *at = id;
        }
    }
    held
}

/// The set's items as the item messages bring them.
pub(super) fn items() -> Vec<ItemMessage> {
    let low = |item, file_id, item_type, material, flags| ItemDetailLow {
        item,
        file_id,
        item_type,
        material,
        field_22: 9,
        formula: 0,
        salvageable: 0,
        flags,
        value: 0,
    };
    let high = |model_id, codes| ItemDetailHigh {
        field_28: model_id,
        field_2c: 1,
        name: vec![0x279d],
        codes,
    };
    vec![
        ItemMessage::DetailAll(
            low(SWORD, 9454, 27, 3, 0x3e11_1100),
            high(18114, SWORD_WORDS.to_vec()),
        ),
        ItemMessage::DetailLow(low(LEGS, 425, 19, 9, 0x3011_1106)),
        ItemMessage::DetailLow(low(FEET, 418, 16, 9, 0x2000_0006)),
        ItemMessage::Profession {
            item: FEET,
            profession: 5,
        },
        // Invented: the sword's name on a rare item with one word.
        ItemMessage::DetailAll(
            low(HANDS, 418, 13, 9, 0x2042_0000),
            high(1, vec![0x2348_1a00]),
        ),
    ]
}

impl WorldUi {
    /// Makes agent `id` a player's character named [`NAME`].
    pub(super) fn seed_invented_player(&mut self, id: u32, service: &mut StringService) {
        let identity = Identity {
            model_id: MODEL_TAG_PLAYER | 7,
            kind: AgentKind::from_wire(1),
            team_token: 1,
            class_flags: 0,
            primary: 0,
        };
        Rc::make_mut(&mut self.name_context.identities).insert(id, identity);
        let units: Vec<u16> = NAME.encode_utf16().collect();
        if let Some(name) = player_name(&units) {
            let _ = self.party_host.name_agent(id, &name, service);
            Arc::make_mut(&mut self.name_context.names).insert(id, name);
        }
    }

    /// One frame of the window with the made-up player as the target, its
    /// switch on; `raw`: "Advanced" open.
    pub fn target_info_shot_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        raw: bool,
    ) {
        let opens = self.hud.target_info.window.is_none();
        if opens {
            self.pump_items(items(), tree);
            self.seed_invented_player(PLAYER, service);
            self.party_host.set_selected(tree, Some(PLAYER), 0);
            self.options
                .set_pref(PrefId::Eden(EdenPref::TargetInfoWindow), 1);
        }
        if self.hud.target_info.equipment.advanced != raw {
            self.hud.target_info.equipment.toggle_advanced();
        }
        self.target_info_frame(tree, res, service, &|_| Some(held()));
        if opens && let Some(w) = self.hud.target_info.window.as_ref() {
            let [width, height] = tree.scale().screen;
            tree.set_window_rect(w.window, Rect::new(width - 420.0, 4.0, 400.0, height - 8.0));
            tree.raise_top_level(w.window);
            w.fit(tree);
        }
    }
}
