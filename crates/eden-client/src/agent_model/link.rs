//! Linked items: the weapons, shields and offhands a player holds, each a
//! model of its own attached to the agent's model at an action point.
//!
//! **The client's road**: the player composite's item add `(slot)`
//! sends a slot's item without the composite bit to
//! the composite's item add: the item-link lookup
//! maps the item type to a link and the link store keeps the
//! slot in it. The composite's update then creates each
//! dirty link's model from the slot's file id, scales it ([`link_scale`]) and
//! links it at the link's action point ([`LINK_POINTS`]).
//!
//! The child plays the sequence its parent hands it ([`LinkClock`]) and its
//! cloth runs under its link (`super::AgentScene::set_link`).
//!
//! Each link carries its item's dye ([`LinkedItem::dye`]):
//! the composite's update recolours the model's blit texture 1 by
//! the item colour shift `(color, flags, material)` unless
//! that shift is the identity (the agent view draws the copy).
//!
//! **Not here**: the parent's opacity.

use eden_assets::model::collision::BoundingCylinder;

use super::dress::ITEM_FLAG_COMPOSITE;
use super::wield::item_type as t;
use crate::inventory::{FILE_ID_MASK, ItemData};

/// The links (0..=3).
pub const LINK_COUNT: usize = 4;

/// The action point table by link: the action point each link
/// hangs at.
pub const LINK_POINTS: [u32; LINK_COUNT] = [0x0932_b878, 0x5f19_ea9b, 0x0000_9a20, 0x002a_e38f];

/// Link 0: a bow, an offhand, a hammer, a scythe.
pub const LINK_0: usize = 0;
/// Link 1: the one-handed and two-handed leads.
pub const LINK_1: usize = 1;
/// Link 2: a headpiece.
pub const LINK_2: usize = 2;
/// Link 3: a shield.
pub const LINK_3: usize = 3;

/// The equip slots the player composite's item add keeps for the costume code
/// (body 7, head 8): never linked.
pub const COSTUME_SLOTS: [usize; 2] = [7, 8];

/// The slot item data's size: the item-link lookup takes slots below 9.
pub const COMPOSITE_SLOTS: usize = 9;

/// The item-link lookup's answer for `item_type`: the links it fills, none for a
/// type it refuses. Daggers fill links 0 and 1.
#[must_use]
pub fn item_links(item_type: u8) -> &'static [usize] {
    match item_type {
        t::BOW | t::OFFHAND | t::HAMMER | t::SCYTHE => &[LINK_0],
        t::TYPE_1
        | t::AXE
        | t::BUNDLE
        | t::WAND
        | t::STAFF
        | t::SWORD
        | t::TYPE_28
        | t::SPEAR
        | t::TYPE_42 => &[LINK_1],
        t::HEADPIECE => &[LINK_2],
        t::SHIELD => &[LINK_3],
        t::DAGGERS => &[LINK_0, LINK_1],
        _ => &[],
    }
}

/// One link's item: what the composite's update builds its model from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkedItem {
    /// The equip slot.
    pub slot: usize,
    /// The model file (the slot's item data file id).
    pub file_id: u32,
    /// The item's type (slot 0's is what the weapon tinker update picks the skin
    /// by, [`super::weapon_skin`]).
    pub item_type: u8,
    /// The item's dye.
    pub dye: super::ground_item::ItemDye,
}

/// Each link's item, `None` for an empty link.
pub type Links = [Option<LinkedItem>; LINK_COUNT];

/// The links of an agent whose equip slots hold `slots` (each slot's item
/// data, `None` empty or unknown): every slot but the costume ones whose item
/// is not a composite piece and has a file, through [`item_links`].
///
/// **Eden's order**: slots ascending, so a later slot wins a shared link (the
/// client's last item add wins; a `110` init equips in slot order).
#[must_use]
pub fn links_of(slots: &[Option<ItemData>]) -> Links {
    let mut links: Links = [None; LINK_COUNT];
    for (slot, data) in slots.iter().enumerate().take(COMPOSITE_SLOTS) {
        let Some(data) = data else {
            continue;
        };
        let file_id = data.file_id & FILE_ID_MASK;
        if COSTUME_SLOTS.contains(&slot) || data.flags & ITEM_FLAG_COMPOSITE != 0 || file_id == 0 {
            continue;
        }
        for &link in item_links(data.item_type) {
            if let Some(held) = links.get_mut(link) {
                *held = Some(LinkedItem {
                    slot,
                    file_id,
                    item_type: data.item_type,
                    dye: super::ground_item::ItemDye {
                        color: data.color,
                        flags: data.flags,
                        material: data.material,
                    },
                });
            }
        }
    }
    links
}

/// [`links_of`] for the character figure of a window: a hand item at rest
/// ([`crate::inventory::hands_at_rest`]) is not held, and a bundle itself
/// (which is no equipped item) is not shown.
#[must_use]
pub fn figure_links(slots: &[Option<ItemData>]) -> Links {
    let lead = slots.first().copied().flatten();
    let bundle = lead.is_some_and(|item| item.item_type == t::BUNDLE);
    let at_rest = crate::inventory::hands_at_rest(lead.map_or(0, |item| item.flags), bundle);
    let mut held = slots.to_vec();
    for (slot, rests) in held.iter_mut().zip(at_rest) {
        if rests {
            *slot = None;
        }
    }
    links_of(&held)
}

/// The agent's bounding cylinder `Update` measures (model bound 0).
pub const LINK_SCALE_CYLINDER: usize = 0;

/// The agent heights (the model's scale · cylinder 0 height) linked at scale 1.
pub const LINK_SCALE_BAND: (f32, f32) = (48.0, 96.0);
/// The height a scale of 1 stands for outside the band.
pub const LINK_SCALE_HEIGHT: f32 = 72.0;
/// The clamp outside the band.
pub const LINK_SCALE_CLAMP: (f32, f32) = (0.8, 1.2);
/// The preferred link scale's stand-in for a zero one.
const NO_PREFERRED_SCALE: f32 = 0.0;

/// The composite update's model scale `(item, s)`: the agent model's
/// `preferred` link scale (`0` read as `1`), and when that is `1`, one from the
/// agent's height `h = agent_scale · (top − bottom)` of its bounding cylinder
/// 0: `1` inside [`LINK_SCALE_BAND`], else `h / 72` clamped to
/// [`LINK_SCALE_CLAMP`] (a NaN `h` fails both band compares and keeps `1`).
#[must_use]
pub fn link_scale(preferred: f32, agent_scale: f32, cylinder: BoundingCylinder) -> f32 {
    #[allow(clippy::float_cmp, reason = "the client's exact compares")]
    let preferred = if preferred == NO_PREFERRED_SCALE {
        1.0
    } else {
        preferred
    };
    #[allow(clippy::float_cmp, reason = "the client's exact compare")]
    if preferred != 1.0 {
        return preferred;
    }
    let h = agent_scale * (cylinder.top - cylinder.bottom);
    let (low, high) = LINK_SCALE_BAND;
    if !(h < low || high < h) {
        return 1.0;
    }
    let (min, max) = LINK_SCALE_CLAMP;
    // `h/72 <= 1.2 ? h/72 : 1.2`, then `0.8 <= that ? that : 0.8`.
    let capped = if h / LINK_SCALE_HEIGHT <= max {
        h / LINK_SCALE_HEIGHT
    } else {
        max
    };
    if min <= capped { capped } else { min }
}

/// A linked child's skeleton class flag:
/// drawn upright at the parent's position, not at its point
/// (the model animate).
pub const CHILD_AT_PARENT_ORIGIN: u32 = 0x40;
/// A linked child's skeleton class flag: drawn under the parent's own
/// position and facing, unscaled (same loop; it wins over
/// [`CHILD_AT_PARENT_ORIGIN`]).
pub const CHILD_IN_PARENT_FRAME: u32 = 0x80;

/// The world frame a child linked at a parent's action point is drawn
/// under: the model animate's link loop, per
/// child of each point —
///
/// - the child's frame starts as the point frame (from the action points);
/// - a child scale other than 1 scales it;
/// - skeleton flag `0x40`: it is upright at the parent's position instead;
/// - flag `0x80` (it wins): it takes the parent's position and facing;
/// - the child's bones are animated under that frame.
///
/// `point_frame` is the point's frame ([`super::AgentScene::point_frame`]);
/// `parent` the parent's placement, whose facing is the basis the model's world
/// transform builds the same way. The child's own scale is the caller's.
#[must_use]
pub fn child_frame(
    class_flags: u32,
    point_frame: super::ghost::LinkFrame,
    parent: &super::Placement,
) -> super::ghost::LinkFrame {
    let unscaled = super::Placement {
        scale: 1.0,
        ..*parent
    };
    if class_flags & CHILD_IN_PARENT_FRAME != 0 {
        unscaled.root().rows
    } else if class_flags & CHILD_AT_PARENT_ORIGIN != 0 {
        let [x, y, z] = parent.position;
        [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
    } else {
        point_frame
    }
}

/// The model link's sequence set `(child, parent's id, 2)`:
/// looping, no cross-fade.
pub const LINK_SEQUENCE_FLAGS: u32 = eden_assets::model::SEQUENCE_FLAG_NO_CROSSFADE;

/// [`link_sequence_with`] for an id that is no model-level fallback key (a
/// gadget's or a prop's: `props::animation::set_animation`'s docs): the id,
/// else the table's first.
#[must_use]
pub fn link_sequence(ids: &[u32], parent: Option<u32>) -> Option<usize> {
    link_sequence_with(ids, parent, |_| None)
}

/// The sequence the model's sequence set `(id, flags)`
/// installs on a linked child whose table holds `ids`: the
/// one with the parent's sequence id `parent`; else, once, the one with the
/// model-level fallback id `fallback(parent)` gives (a `-1` there ends the
/// search); else the table's first. `None` for a child without sequences (it
/// keeps its rest pose).
#[must_use]
pub fn link_sequence_with(
    ids: &[u32],
    parent: Option<u32>,
    fallback: impl Fn(u32) -> Option<u32>,
) -> Option<usize> {
    if ids.is_empty() {
        return None;
    }
    let find = |id: u32| ids.iter().position(|&s| s == id);
    Some(
        parent
            .and_then(|id| {
                find(id).or_else(|| fallback(id).filter(|&f| f != u32::MAX).and_then(find))
            })
            .unwrap_or(0),
    )
}

/// A linked child's own sequence clock (advanced by the time advance in the
/// child's animate).
#[derive(Debug, Clone, Default)]
pub struct LinkClock {
    /// The parent's sequence id last handed down (the linked sequence set), once
    /// [`Self::installed`].
    parent: Option<u32>,
    /// A parent sequence has been handed down at least once.
    installed: bool,
    play: Option<eden_assets::model::SequencePlayback>,
    /// The installed sequence's index and window.
    sequence: Option<(u32, eden_assets::model::Sequence)>,
    /// The last advance's sound windows: `(sequence index, from, to)`.
    sound_windows: Vec<(u32, i32, i32)>,
}

impl LinkClock {
    /// One frame: a changed parent sequence `parent` re-installs the child's
    /// at its start (the model's linked sequence set:
    /// flags `2`, so no `0x10` keep; a missing id through `fallback`,
    /// [`link_sequence`]), then the clock advances `dt_ticks`.
    pub fn advance(
        &mut self,
        skeleton: Option<&eden_assets::model::Skeleton<'_>>,
        (parent, fallback): (Option<u32>, &dyn Fn(u32) -> Option<u32>),
        dt_ticks: i32,
    ) {
        if !self.installed || self.parent != parent {
            self.installed = true;
            self.parent = parent;
            self.sequence = skeleton.and_then(|s| {
                let ids: Vec<u32> = (0..s.sequence_count())
                    .filter_map(|i| s.sequence(i).map(eden_assets::model::Sequence::id))
                    .collect();
                let index = u32::try_from(link_sequence_with(&ids, parent, fallback)?).ok()?;
                Some((index, *s.sequence(index)?))
            });
            self.play = self.sequence.and_then(|(_, seq)| {
                eden_assets::model::SequencePlayback::start(&seq, LINK_SEQUENCE_FLAGS)
            });
        }
        self.sound_windows.clear();
        if let Some(play) = self.play.as_mut() {
            let t0 = play.tick();
            play.advance(dt_ticks, LINK_SEQUENCE_FLAGS);
            if let Some((index, seq)) = self.sequence {
                super::ghost::push_sound_windows(
                    &mut self.sound_windows,
                    index,
                    &seq,
                    t0,
                    play.tick(),
                );
            }
        }
    }

    /// The last [`Self::advance`]'s sound windows: `(sequence index, from,
    /// to)`, ticks after the sequence window's start, `to` exclusive (the
    /// child's animate reaching its placed sounds, as the body's do).
    #[must_use]
    pub fn sound_windows(&self) -> &[(u32, i32, i32)] {
        &self.sound_windows
    }

    /// The tick to pose at, `None` for the rest pose.
    #[must_use]
    pub fn tick(&self) -> Option<i32> {
        self.play.map(|play| play.tick())
    }

    /// The parent's sequence id last handed down.
    #[must_use]
    pub const fn parent(&self) -> Option<u32> {
        self.parent
    }
}

#[cfg(test)]
mod tests;
