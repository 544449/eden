//! Lazy chest looting on a world UI with no session (synthetic agents and
//! items only).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use eden_client::agent_stats::AgentStats;
use eden_client::options::{EdenPref, PrefId};
use eden_client::target_cycle::action;
use eden_client::world::AgentKind;
use eden_link::game::{ItemDetailLow, ItemMessage};

use crate::world_ui::WorldUi;
use eden_world::agent_view::hud::Identity;

use eden_base::world_types::TagAgent;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_base::world_types::TagView;

fn on(ui: &mut WorldUi, pref: EdenPref, value: bool) {
    ui.set_option_pref(PrefId::Eden(pref), u32::from(value));
}

fn tag(id: u32, x: f32) -> TagAgent {
    TagAgent {
        id,
        position: [x, 0.0, 0.0],
        facing: [1.0, 0.0],
        height: 0.0,
        hovered: false,
        selected: false,
        player: false,
        name: None,
        plate: None,
        kind: None,
        pickable: true,
    }
}

/// With the switch on, "target nearest item" landing on a chest
/// targets my reserved item beside it; off (the default), or another
/// targeting action, the pick stands. Fails when `EdenLazyChestLooting`
/// defaults to 1.
#[test]
fn target_nearest_item_on_a_chest_picks_my_item_beside_it() {
    const ME: u32 = 7;
    const CHEST: u32 = 41;
    const ITEM_AGENT: u32 = 40;
    const ITEM: u32 = 500;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(ME), None, &mut tree);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::DetailLow(ItemDetailLow {
            item: ITEM,
            file_id: 5,
            item_type: 0,
            material: 0,
            field_22: 0,
            formula: 0,
            salvageable: 0,
            flags: 0,
            value: 10,
        })],
    );
    // `309` after the item is known.
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::Assign {
            item: ITEM,
            owner: u16::try_from(ME).unwrap(),
            seconds_bits: 60.0_f32.to_bits(),
        }],
    );
    let identity = |model_id, kind| Identity {
        model_id,
        kind,
        team_token: 0,
        class_flags: 0,
        primary: 0,
    };
    let identities: BTreeMap<u32, Identity> = [
        (ITEM_AGENT, identity(ITEM, AgentKind::Item)),
        (CHEST, identity(9, AgentKind::Gadget(0))),
    ]
    .into_iter()
    .collect();
    ui.name_context.identities = std::rc::Rc::new(identities.clone());
    let view = TagView {
        camera: eden_client::pick::PickCamera {
            eye: [0.0, 0.0, -100.0],
            target: [0.0, 100.0, -100.0],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: 1.0,
            aspect: 1.0,
            far: 48_000.0,
        },
        viewpoint: None,
        viewpoint_plane: 0,
        own: Some(ME),
        agents: vec![tag(ME, 0.0), tag(CHEST, 100.0), tag(ITEM_AGENT, 150.0)],
        table: Vec::new(),
    };
    ui.targeting
        .snapshot(Some(&view), &identities, &AgentStats::default(), Some(ME));
    assert_eq!(ui.qol_lazy_chest(action::NEAREST_ITEM, CHEST), CHEST, "off");
    on(&mut ui, EdenPref::LazyChestLooting, true);
    assert_eq!(ui.qol_lazy_chest(action::NEAREST_ITEM, CHEST), ITEM_AGENT);
    assert_eq!(ui.qol_lazy_chest(action::NEXT_ITEM, CHEST), CHEST);
}
