//! Which agents the client lets the player pick and select:
//!
//! - **The mask.** The left mouse down and the hover look an agent up with
//!   `0x040026db`, `| 0x02000000` while not observing:
//!   [`click_mask`].
//! - **The test.** Only agents whose type test passes are found; the test
//!   **first** rejects a character whose class has flag
//!   `0x10000` (`class_flag::NEVER`). That word is `StoC` `86`'s class flags,
//!   unchanged: the server marks an unselectable NPC. Assumed: a minipet is one: its
//!   relation (6, NPC/minipet) passes the mask's `0x80`, its type word `0xdb`
//!   passes, and GWToolbox's minimap hides "NPCs that aren't usually visible...
//!   e.g. minipets" exactly by this type test (`Minimap.cpp` 1187,
//!   `AgentRenderer.cpp` 905).
//! - The rest of the type test (relation, dead, observed) as
//!   [`char_test_type`]; ground items and gadgets as [`object_test`].
//!
//! **OURS:** a character whose relation Eden does not know yet (no team
//! token) is not refused for that alone — the class flag, which is the
//! minipet's mark, is tested first and needs no relation.
//!
//! Nothing here sends; the callers drop a selection that fails.
//!
//! Source: GWToolbox++ `origin/dev` `090f4ef59`.

use crate::agent_text::filter::{CharType, char_test_type, class_flag};
use crate::target_cycle::object_test;

/// The pick's mask while observing (the agent lookup in the left mouse down).
pub const CLICK_MASK_OBSERVING: u32 = 0x0400_26db;
/// What play adds: skip a character `status::OBSERVED` marks.
pub const CLICK_MASK_PLAY_BIT: u32 = 0x0200_0000;

/// The click's (and the hover's) agent lookup mask.
#[must_use]
pub const fn click_mask(observing: bool) -> u32 {
    if observing {
        CLICK_MASK_OBSERVING
    } else {
        CLICK_MASK_OBSERVING | CLICK_MASK_PLAY_BIT
    }
}

/// A gadget's `277` state bit that makes it unselectable: the client refuses it
/// whatever the mask, and drops its selection.
pub const GADGET_UNSELECTABLE: u32 = 0x20;

/// Whether a gadget's last `277` state word lets it be picked; `None` (no
/// state yet) does.
#[must_use]
pub const fn gadget_selectable(state: Option<u32>) -> bool {
    match state {
        Some(s) => s & GADGET_UNSELECTABLE == 0,
        None => true,
    }
}

/// The class-word bits a pickable gadget needs: one of them must be set.
pub const GADGET_CLASS_PICKABLE: u32 = 0x6;
/// The class word `264` (gadget class invisible) sets: it fails
/// [`GADGET_CLASS_PICKABLE`].
pub const GADGET_CLASS_INVISIBLE: u32 = 0x1;

/// What the guard reads of a gadget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GadgetWords {
    /// Its last `277` state word ([`gadget_selectable`]).
    pub state: Option<u32>,
    /// Its class word ([`gadget_class_selectable`]).
    pub class: Option<u32>,
}

/// Whether a gadget of a class whose word is `class` may be picked; `None` (no
/// `263`/`264` for the class yet) may.
///
/// **OURS:** the client tests the copy the agent took at construction; Eden
/// reads the class's current word, so a `263`/`264` that arrives after the
/// gadget's `32` changes it here and not in the client (assumed rare: the class
/// rows precede the agents that use them).
#[must_use]
pub const fn gadget_class_selectable(class: Option<u32>) -> bool {
    match class {
        Some(word) => word & GADGET_CLASS_PICKABLE != 0,
        None => true,
    }
}

/// Whether a click or a hover may pick the gadget: [`gadget_selectable`]
/// and [`gadget_class_selectable`].
#[must_use]
pub const fn gadget_pickable(gadget: GadgetWords) -> bool {
    gadget_selectable(gadget.state) && gadget_class_selectable(gadget.class)
}

/// The most `345`s kept between two frames ([`Pickups`]); an
/// older one is dropped.
pub const MAX_PENDING_PICKUPS: usize = 64;

/// The ground items someone is picking up: after `345` (item pickup) `{item,
/// picker}`, when the picker is a character in view, the item's agent stays
/// drawn and is never picked, under every mask, until the pickup removes it (a
/// picker not in view: it is removed at once).
///
/// The client resolves the item to its agent at `345`; Eden has no item →
/// agent index then, so [`Pickups::resolve`] takes the next frame's ground
/// rows (an `Item` row's model id is its item id) and keeps the **agent**:
/// an item id the frame does not draw is dropped (the client does nothing
/// for an item with no agent; **OURS** for one it has no record of), and a
/// later agent carrying the same item id is not refused. Assumed: nothing
/// re-drops an item between a `345` and the next frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pickups {
    /// The `345`s not resolved yet, by item id.
    pending: Vec<u32>,
    /// The item agents being picked up, each with the item id it was drawn
    /// with.
    agents: std::collections::BTreeMap<u32, u32>,
}

impl Pickups {
    /// `345`: item `item` is being picked up.
    pub fn picked_up(&mut self, item: u32) {
        if self.pending.len() >= MAX_PENDING_PICKUPS {
            self.pending.remove(0);
        }
        self.pending.push(item);
    }

    /// One frame's ground-item rows, `(agent, item id)`: an agent whose row
    /// went (or now carries another item) is no longer refused, and each
    /// pending `345` names the agent drawing its item, or nothing.
    pub fn resolve(&mut self, rows: impl IntoIterator<Item = (u32, u32)>) {
        let rows: Vec<(u32, u32)> = rows.into_iter().collect();
        self.agents
            .retain(|&agent, &mut item| rows.contains(&(agent, item)));
        for item in self.pending.drain(..) {
            if let Some(&(agent, _)) = rows.iter().find(|&&(_, i)| i == item) {
                self.agents.insert(agent, item);
            }
        }
    }

    /// Whether agent `agent` is an item being picked up.
    #[must_use]
    pub fn refuses(&self, agent: u32) -> bool {
        self.agents.contains_key(&agent)
    }
    /// Agent `agent` was created or destroyed (`AgentAdd` /
    /// `AgentRemove`): the flag goes with the item agent, so an item the server
    /// adds again, under any id, is a fresh agent and selectable: a dropped
    /// flag after its pickup.
    pub fn forget(&mut self, agent: u32) {
        self.agents.remove(&agent);
    }
}

/// Whether a click or a hover may pick the agent: the agent type test under
/// [`click_mask`]. `object`: a ground item's or gadget's type word.
#[must_use]
pub const fn selectable(observing: bool, ty: &CharType, object: Option<u32>) -> bool {
    let mask = click_mask(observing);
    if let Some(word) = object {
        return object_test(mask, word);
    }
    if ty.class_flags & class_flag::NEVER != 0 {
        return false;
    }
    if ty.relation.is_none() {
        return true;
    }
    char_test_type(mask, ty)
}

#[cfg(test)]
mod tests {
    use super::{click_mask, selectable};
    use crate::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation, class_flag, status};

    fn npc(class_flags: u32, relation: Option<Relation>) -> CharType {
        CharType {
            type_word: LIVING_TYPE_WORD,
            relation,
            class_flags,
            ..CharType::default()
        }
    }

    /// A character whose class has `0x10000` is never picked, playing or
    /// observing, whatever its relation; an NPC (relation 6) without it is.
    /// Fails when the class flag test is dropped (the relation passes).
    #[test]
    fn a_never_selectable_class_is_never_picked() {
        let minipet = npc(class_flag::NEVER | 0xc, Some(Relation::Npc));
        assert!(!selectable(false, &minipet, None));
        assert!(!selectable(true, &minipet, None));
        assert!(!selectable(false, &npc(class_flag::NEVER, None), None));
        assert!(selectable(false, &npc(0x20c, Some(Relation::Npc)), None));
        assert!(selectable(false, &npc(0, None), None), "relation unknown");
    }

    /// A gadget whose `277` state has bit `0x20` is never
    /// picked; the bits beside it (`0x1f`, `0x40`) and no state leave it
    /// selectable. Fails when the bit test is dropped.
    #[test]
    fn a_gadget_in_an_unselectable_state_is_never_picked() {
        use super::gadget_selectable;
        assert!(!gadget_selectable(Some(0x20)));
        assert!(!gadget_selectable(Some(0x21)));
        assert!(gadget_selectable(Some(0x1f)));
        assert!(gadget_selectable(Some(0x40)));
        assert!(gadget_selectable(None));
    }

    /// A gadget is picked only when its class word has bit `2` or `4`: `264`'s
    /// `1`, `0` and `8` are never picked; `2`, `4` alone and `7` (bit 1 beside
    /// them) are; no class word is (OURS). Both halves gate: a pickable class
    /// in an unselectable state is refused. Fails on `1` when
    /// `gadget_class_selectable` is always `true`, on `1` and `2` with the
    /// inverted reading (`& 6 == 0` passes), and on `2` with the mask `4`
    /// alone.
    #[test]
    fn an_invisible_gadget_class_is_never_picked() {
        use super::{
            GADGET_CLASS_INVISIBLE, GadgetWords, gadget_class_selectable, gadget_pickable,
        };
        assert!(!gadget_class_selectable(Some(GADGET_CLASS_INVISIBLE)));
        assert!(!gadget_class_selectable(Some(0)));
        assert!(!gadget_class_selectable(Some(8)));
        assert!(gadget_class_selectable(Some(2)));
        assert!(gadget_class_selectable(Some(4)));
        assert!(gadget_class_selectable(Some(7)));
        assert!(gadget_class_selectable(None));
        let pickable = GadgetWords {
            state: Some(0x1f),
            class: Some(6),
        };
        assert!(gadget_pickable(pickable));
        assert!(!gadget_pickable(GadgetWords {
            state: Some(0x20),
            ..pickable
        }));
        assert!(!gadget_pickable(GadgetWords {
            class: Some(GADGET_CLASS_INVISIBLE),
            ..pickable
        }));
        assert!(gadget_pickable(GadgetWords::default()));
    }

    /// A `345` refuses the agent drawing its item from the next
    /// frame on, and only it: an unknown item (no row) is dropped, not kept
    /// for a later frame; the flag goes with the row; a later agent drawing
    /// the same item id is not refused. Fixture: agent ids differ from item
    /// ids, and a second item row sits beside the picked one. Fails on agent 30
    /// when `resolve` keys by the item (`refuses` testing the item id) or the
    /// `retain` is removed (30 still refused after its row went), and on agent
    /// 50 when `pending` is not drained (the unknown item resolving late).
    #[test]
    fn an_item_being_picked_up_is_refused_until_its_row_goes() {
        use super::Pickups;
        let mut pickups = Pickups::default();
        pickups.picked_up(0x77);
        assert!(!pickups.refuses(30), "not before the frame resolves it");
        pickups.resolve([(30, 0x77), (31, 0x78)]);
        assert!(pickups.refuses(30), "the item agent");
        assert!(!pickups.refuses(31), "the item beside it");
        assert!(!pickups.refuses(0x77), "keyed by the agent, not the item");
        pickups.resolve([(30, 0x77)]);
        assert!(pickups.refuses(30), "stays while drawn");
        pickups.resolve([(31, 0x78)]);
        assert!(!pickups.refuses(30), "its row went");
        // An unknown item: no row this frame, so nothing later.
        pickups.picked_up(0x99);
        pickups.resolve([(31, 0x78)]);
        pickups.resolve([(50, 0x99)]);
        assert!(!pickups.refuses(50), "an unknown item is ignored");
        // A later agent drawing the picked item's id.
        pickups.picked_up(0x78);
        pickups.resolve([(31, 0x78)]);
        assert!(pickups.refuses(31));
        pickups.resolve([(60, 0x78)]);
        assert!(!pickups.refuses(60), "a later agent reusing the item id");
        assert!(!pickups.refuses(31));
    }

    /// **A DROPPED ITEM IS CLICKABLE AGAIN.** The pickup (`345`) refuses the
    /// agent; the server adding it again (the drop, same agent and item ids, no
    /// frame between) forgets it; a second pickup refuses it again. Fails when
    /// the pair is kept for as long as it is drawn.
    #[test]
    fn a_dropped_item_is_selectable_again() {
        use super::Pickups;
        let mut pickups = Pickups::default();
        pickups.picked_up(0x77);
        pickups.resolve([(30, 0x77)]);
        assert!(pickups.refuses(30), "being picked up");
        pickups.forget(30);
        pickups.resolve([(30, 0x77)]);
        assert!(!pickups.refuses(30), "dropped again: a fresh agent");
        pickups.picked_up(0x77);
        pickups.resolve([(30, 0x77)]);
        assert!(pickups.refuses(30), "picked up again");
    }

    /// An agent id that a frame shows drawing another item is
    /// not the picked one. Fails when `retain` tests the agent only.
    #[test]
    fn a_reused_agent_id_drawing_another_item_is_not_refused() {
        use super::Pickups;
        let mut pickups = Pickups::default();
        pickups.picked_up(0x77);
        pickups.resolve([(30, 0x77)]);
        pickups.resolve([(30, 0x80)]);
        assert!(!pickups.refuses(30));
    }

    /// The masks: play skips an observed character, observing does not.
    /// Fails when the play bit is dropped.
    #[test]
    fn play_skips_an_observed_character() {
        assert_eq!(click_mask(false), 0x0600_26db);
        assert_eq!(click_mask(true), 0x0400_26db);
        let observed = CharType {
            status: status::OBSERVED,
            ..npc(0, Some(Relation::Enemy))
        };
        assert!(!selectable(false, &observed, None));
        assert!(selectable(true, &observed, None));
    }
}
