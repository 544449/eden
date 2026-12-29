use eden_client::agent_model::link::LinkedItem;
use eden_client::agent_model::{AgentFrame, AgentKind, AgentKinds, Placement};

use super::{Live, drawn_links};

fn frame(id: u32) -> AgentFrame {
    AgentFrame {
        agent_id: id,
        kind: AgentKind::Npc { model_file_id: 1 },
        placement: Placement {
            position: [0.0; 3],
            facing: [1.0, 0.0],
            scale: 1.0,
        },
        state: None,
        wield: 3,
        cape: None,
    }
}

/// A hidden agent draws no item
/// from slots 0 or 1, keeps its other links and wields empty-handed; a
/// shown one keeps all. Fails when every link is hidden (slot 3 kept). **GROUND
/// AND LINKED ITEMS CARRY THEIR DYE AS A PAINT** (blit 1, the item colour
/// shift): a non-composite ground item by its row, a linked item by its drawn
/// id; a composite piece is the compositor's. The linked one is dyed inside its
/// mask, the ground one whole. Fails when no item is painted.
#[test]
fn items_carry_their_dye_as_a_paint() {
    use eden_client::agent_model::dress::ITEM_FLAG_COMPOSITE;
    use eden_client::agent_model::ground_item::{GroundItem, ItemDye};
    let dye = ItemDye {
        color: 3,
        flags: eden_client::agent_model::ground_item::ITEM_FLAG_DYE_NIBBLES,
        material: 0,
    };
    let ground = |id: u32, flags: u32| AgentFrame {
        kind: AgentKind::GroundItem(GroundItem {
            file_id: 94_192,
            flags: flags | dye.flags,
            color: dye.color,
            material: 0,
            sex: 0,
        }),
        ..frame(id)
    };
    let frames = [ground(1, 0), ground(2, ITEM_FLAG_COMPOSITE), frame(3)];
    let links = [(3, 1, 94_192, dye)];
    let paints = super::item_paints(&frames, &links);
    let linked = super::link_agent_id(3, 1).expect("a link id");
    assert_eq!(
        paints,
        [
            (1, super::AgentPaint::Item(dye)),
            (linked, super::AgentPaint::Held(dye))
        ]
    );
}

/// **TWO MODELS WITH ONE TEXTURE AND TWO DYE MASKS SHARE NO DYED COPY**; a
/// paint that asks no mask has one copy for both.
///
/// Fails when the mask is left out of `copy_key`, or asked by every paint.
#[test]
fn a_dyed_copy_is_for_one_mask() {
    use super::AgentPaint;
    let dye = eden_client::agent_model::ground_item::ItemDye::NONE;
    let copies = |paint: AgentPaint| {
        let of = |mask| paint.copy_key(94_192, mask);
        std::collections::HashSet::from([of(Some(7)), of(Some(8)), of(None), of(Some(7))]).len()
    };
    assert_eq!(copies(AgentPaint::Held(dye)), 3);
    assert_eq!(copies(AgentPaint::Item(dye)), 1);
    assert_eq!(copies(AgentPaint::Colour(3)), 1);
}

#[test]
fn statement_44_drops_the_wielded_links_only() {
    let item = |slot, file_id| {
        Some(LinkedItem {
            slot,
            file_id,
            item_type: 0,
            dye: eden_client::agent_model::ground_item::ItemDye::NONE,
        })
    };
    let mut kinds = AgentKinds::default();
    kinds.set_links(5, [item(0, 10), item(1, 11), None, item(3, 12)]);
    kinds.set_links(6, [item(0, 20), None, None, None]);
    let frames = [frame(5), frame(6)];
    let hidden: std::collections::BTreeSet<u32> = [5].into_iter().collect();
    let links: Vec<(u32, usize, u32)> = drawn_links(&frames, &kinds, &|_| 0, &hidden)
        .into_iter()
        .map(|(agent, link, file, _)| (agent, link, file))
        .collect();
    assert_eq!(links, vec![(5, 3, 12), (6, 0, 20)]);
    let mut live = Live {
        weapons_hidden: hidden,
        ..Live::default()
    };
    let mut frames = frames;
    live.unarm_and_fade(&mut frames, 0.0);
    assert_eq!(
        frames[0].wield,
        eden_client::agent_model::wield::wield_of(None, None)
    );
    assert_eq!(frames[1].wield, 3);
}

/// A rebuilt window (a new scene, the same map content) keeps the sound tables
/// the map's load read, who stands in the water with which ghost, who is dead,
/// and what a cinematic did to the agents. **Fails if** [`Live::rebuilt`]
/// leaves one out: no footstep or landing sounds until the next map; a wader's
/// ripples made a second time, the first never ended; a corpse on its feet;
/// hidden weapons back and a faded agent opaque until the next event.
#[test]
fn a_rebuilt_window_keeps_what_the_map_and_events_set() {
    use eden_client::agent_model::ghost::DURATION_FOREVER;
    use eden_client::footstep_sound::{FootstepSounds, IntrinsicSounds};
    let mut live = Live {
        footstep_sounds: Some(FootstepSounds::new()),
        intrinsic_sounds: Some(IntrinsicSounds::new()),
        ..Live::default()
    };
    let wader = eden_client::wading::Wader {
        agent: 5,
        z: 10.0,
        moving: false,
        player: true,
    };
    let _enters = live.wading.step(&[wader], Some((0.0, 1)));
    let ripples = live.ghosts.create(1, [0.0; 3], DURATION_FOREVER, None, 1.0);
    live.wade_ghosts.insert(5, ripples);
    live.wade_pending.push((6, (2, 3)));
    let wading = live.wading.clone();
    assert_ne!(wading, eden_client::wading::Wading::default());
    let dead = eden_client::agent_model::death::STATUS_DEAD;
    live.world.cast(&eden_client::casting::CastView::Status {
        agent: 7,
        status: dead,
    });

    live.weapons_hidden.insert(5);
    live.fades.entry(6).or_default().set_target(0.0, 1_000);
    let (hidden, fades) = (live.weapons_hidden.clone(), live.fades.clone());

    let kept = live.rebuilt();
    let held = [
        ("footstep sounds", kept.footstep_sounds.is_some()),
        ("landing sounds", kept.intrinsic_sounds.is_some()),
        ("the ghost", kept.ghosts.get(ripples).is_some()),
        ("its wader", kept.wade_ghosts.get(&5) == Some(&ripples)),
        ("the water state", kept.wading == wading),
        ("the waiting effect", kept.wade_pending == [(6, (2, 3))]),
        ("the dead agent", kept.world.status_word(7) == dead),
        ("the hidden weapons", kept.weapons_hidden == hidden),
        ("the fades", kept.fades == fades),
    ];
    let lost: Vec<&str> = held.iter().filter(|h| !h.1).map(|h| h.0).collect();
    assert!(lost.is_empty(), "lost with the window: {lost:?}");
}
