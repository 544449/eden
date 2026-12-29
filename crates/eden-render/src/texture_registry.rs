//! **The texture
//! registry of a bindless `texture2D[]` set** — which view is element `k` of
//! which array, split past an array's room by first fit, with each element's
//! atlas and whether it is settled (a settled element leaves vulkano's
//! tracking of the set: `crate::untracked` I1-I4).
//!
//! First user: the DX9S record registry (`dx9s::draw::records`). An element of
//! the shadow cut-outs' set 0 is a view with its sampler, and no atlas. Every
//! method that changes what a set would name returns `true`, so the owner drops
//! the sets it built.
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::image::sampler::Sampler;
use vulkano::image::view::ImageView;

use crate::dx9s::record::{Interner, put};
use crate::mesh::{AtlasId, MeshPass};

/// The `texture2D[]` arrays, one set each; a caller's group of textures all
/// sits in one ([`TextureRegistry::array_for`]).
#[derive(Debug, Default)]
pub(crate) struct TextureRegistry {
    arrays: Vec<TextureArray>,
    /// A test's cap on one array's textures; `None`: the layout's count.
    room: Option<u32>,
    /// [`MeshPass::atlas_generation`] when the views were
    /// last taken ([`TextureRegistry::follow_replaced`]).
    generation: u64,
}

/// An element's key: its view's and its sampler's addresses (0: none).
pub(crate) fn key(view: &Arc<ImageView>, sampler: Option<&Arc<Sampler>>) -> (usize, usize) {
    (
        Arc::as_ptr(view).addr(),
        sampler.map_or(0, |sampler| Arc::as_ptr(sampler).addr()),
    )
}

/// One `texture2D[]` array.
#[derive(Debug, Default)]
pub(crate) struct TextureArray {
    textures: Interner<(usize, usize)>,
    views: Vec<Arc<ImageView>>,
    /// Each element's sampler, for a combined array (the shadow cut-outs).
    samplers: Vec<Option<Arc<Sampler>>>,
    /// Each element's atlas and whether it is settled
    /// (`MeshPass::atlas_settled`): a settled element leaves vulkano's
    /// tracking of the set, or every tracked draw walks the array. An
    /// element with no atlas is settled by its owner
    /// ([`TextureRegistry::set_settled`]).
    atlases: Vec<Option<AtlasId>>,
    settled: Vec<bool>,
    /// The elements not settled yet.
    unsettled: Vec<u32>,
    /// The group its callers keep apart
    /// ([`TextureRegistry::array_for_group`]); 0 for most.
    group: u8,
}

impl TextureArray {
    /// The views, element order.
    pub(crate) fn views(&self) -> &[Arc<ImageView>] {
        &self.views
    }

    /// Each element's sampler, element order.
    pub(crate) fn samplers(&self) -> &[Option<Arc<Sampler>>] {
        &self.samplers
    }

    /// Whether each element is settled, element order.
    pub(crate) fn settled(&self) -> &[bool] {
        &self.settled
    }
}

impl TextureRegistry {
    /// The arrays, in order (none before the first texture).
    pub(crate) fn arrays(&self) -> &[TextureArray] {
        &self.arrays
    }

    /// A test's cap on one array's textures ([`TextureRegistry::set_room`]).
    pub(crate) const fn room(&self) -> Option<u32> {
        self.room
    }

    /// Caps one array at `room` textures (a test splitting a small frame).
    #[cfg(test)]
    pub(crate) fn set_room(&mut self, room: Option<u32>) {
        self.room = room;
    }

    /// The array `views` go into: the first whose
    /// missing ones fit under `room` textures, else a new one (a view may
    /// then sit in two arrays), and whether a new array was made. `keys`
    /// are the elements' [`key`]s.
    pub(crate) fn array_for(&mut self, keys: &[(usize, usize)], room: u32) -> (usize, bool) {
        self.array_for_group(keys, room, 0)
    }

    /// [`TextureRegistry::array_for`] among group
    /// `group`'s arrays only (a new one joins it): the DX9S post passes'
    /// scene copy, written mid-frame, sits in no array the other draws bind.
    pub(crate) fn array_for_group(
        &mut self,
        keys: &[(usize, usize)],
        room: u32,
        group: u8,
    ) -> (usize, bool) {
        let room = usize::try_from(room).unwrap_or(usize::MAX);
        let found = self.arrays.iter().position(|array| {
            if array.group != group {
                return false;
            }
            let mut missing: Vec<(usize, usize)> = keys
                .iter()
                .copied()
                .filter(|key| array.textures.get(key).is_none())
                .collect();
            missing.sort_unstable();
            missing.dedup();
            array.textures.live().saturating_add(missing.len()) <= room
        });
        found.map_or_else(
            || {
                self.arrays.push(TextureArray {
                    group,
                    ..TextureArray::default()
                });
                (self.arrays.len().saturating_sub(1), true)
            },
            |at| (at, false),
        )
    }

    /// `view`'s (with `sampler`) element of array `array` (`atlas`'s,
    /// settled or not), and whether it was added.
    pub(crate) fn texture(
        &mut self,
        array: usize,
        (view, sampler): (&Arc<ImageView>, Option<&Arc<Sampler>>),
        atlas: Option<AtlasId>,
        settled: bool,
    ) -> Option<(u32, bool)> {
        let held = self.arrays.get_mut(array)?;
        let (at, new) = held.textures.intern(key(view, sampler))?;
        if new {
            put(&mut held.views, at, Arc::clone(view));
            put(&mut held.samplers, at, sampler.cloned());
            put(&mut held.atlases, at, atlas);
            put(&mut held.settled, at, settled);
            if !settled {
                held.unsettled.push(at);
            }
        }
        Some((at, new))
    }

    /// The array and element holding `key`, if any (the first array's).
    pub(crate) fn find(&self, key: (usize, usize)) -> Option<(usize, u32)> {
        self.arrays
            .iter()
            .enumerate()
            .find_map(|(array, held)| Some((array, held.textures.get(&key)?)))
    }

    /// Sets element `at` of `array` settled or not (an element with no
    /// atlas); whether it changed.
    pub(crate) fn set_settled(&mut self, array: usize, at: u32, settled: bool) -> bool {
        let Some(held) = self.arrays.get_mut(array) else {
            return false;
        };
        let i = usize::try_from(at).unwrap_or(usize::MAX);
        let Some(flag) = held.settled.get_mut(i).filter(|flag| **flag != settled) else {
            return false;
        };
        *flag = settled;
        held.unsettled.retain(|&u| u != at);
        if !settled {
            held.unsettled.push(at);
        }
        true
    }

    /// Whether `other` names the same elements, settled alike, in the same
    /// arrays.
    pub(crate) fn same_elements(&self, other: &Self) -> bool {
        self.arrays.len() == other.arrays.len()
            && self
                .arrays
                .iter()
                .zip(&other.arrays)
                .all(|(a, b)| a.textures.items() == b.textures.items() && a.settled == b.settled)
    }

    /// After an
    /// atlas was replaced (`MeshPass::replace_atlas_now`), each element takes
    /// its atlas's view again, in place: the callers keep their indices, and
    /// the sets are rebuilt. The old view is released here; the frame gate
    /// keeps it for a frame in flight. Whether any element changed.
    ///
    /// A released atlas (`MeshPass::release_atlases`) frees its element: the
    /// white texel takes the view's place, and the next new texture the
    /// element. No live row names it, since no part names the atlas.
    pub(crate) fn follow_replaced(&mut self, atlases: &MeshPass) -> bool {
        let generation = atlases.atlas_generation();
        if self.generation == generation {
            return false;
        }
        self.generation = generation;
        let mut changed = false;
        for array in &mut self.arrays {
            let elements = array.views.iter_mut().zip(&mut array.atlases);
            for (at, ((held, slot), sampler)) in (0_u32..).zip(elements.zip(&array.samplers)) {
                let Some(atlas) = *slot else {
                    continue;
                };
                let Some((view, _)) = atlases.atlas_view(atlas) else {
                    array.textures.forget(&key(held, sampler.as_ref()));
                    *held = Arc::clone(atlases.white_view());
                    *slot = None;
                    if let Some(flag) = usize::try_from(at)
                        .ok()
                        .and_then(|at| array.settled.get_mut(at))
                    {
                        // The white texel was uploaded and waited for.
                        *flag = true;
                    }
                    array.unsettled.retain(|&unsettled| unsettled != at);
                    changed = true;
                    continue;
                };
                if Arc::ptr_eq(held, view) {
                    continue;
                }
                // Keyed by the view's address: the old key must not outlive it.
                let sampler = sampler.as_ref();
                if array
                    .textures
                    .rekey(&key(held, sampler), key(view, sampler))
                    .is_none()
                {
                    // The new view is already another element of this array:
                    // this one keeps its old view, still held, so its key
                    // names a live view and cannot be taken by another.
                    continue;
                }
                *held = Arc::clone(view);
                let settled = atlases.atlas_settled(atlas);
                if let Some(flag) = usize::try_from(at)
                    .ok()
                    .and_then(|at| array.settled.get_mut(at))
                {
                    *flag = settled;
                }
                if !settled && !array.unsettled.contains(&at) {
                    array.unsettled.push(at);
                }
                changed = true;
            }
        }
        changed
    }

    /// The elements whose atlas settled since the last call
    /// leave the tracking; whether any did.
    pub(crate) fn refresh_settled(&mut self, atlases: &MeshPass) -> bool {
        let mut changed = false;
        for array in &mut self.arrays {
            if array.unsettled.is_empty() {
                continue;
            }
            let before = array.unsettled.len();
            let (ids, settled) = (&array.atlases, &mut array.settled);
            array.unsettled.retain(|&at| {
                let at = usize::try_from(at).unwrap_or(usize::MAX);
                let Some(&id) = ids.get(at) else {
                    return false;
                };
                // No atlas: its owner settles it (`set_settled`).
                let Some(id) = id else {
                    return true;
                };
                if !atlases.atlas_settled(id) {
                    return true;
                }
                if let Some(flag) = settled.get_mut(at) {
                    *flag = true;
                }
                false
            });
            changed |= array.unsettled.len() != before;
        }
        changed
    }

    /// Whether every element of every group-0 array is
    /// settled (another group's arrays are bound only
    /// by tracked draws).
    pub(crate) fn all_settled(&self) -> bool {
        self.arrays
            .iter()
            .filter(|array| array.group == 0)
            .all(|array| array.unsettled.is_empty())
    }
}

/// The runs of `true` in `flags` as `(first, count)` array ranges: the
/// elements a descriptor array invalidates in vulkano's tracking.
pub(crate) fn true_ranges(flags: &[bool]) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for (index, _) in (0_u32..).zip(flags).filter(|&(_, &flag)| flag) {
        match ranges.last_mut() {
            Some((first, count)) if first.saturating_add(*count) == index => {
                *count = count.saturating_add(1);
            }
            _ => ranges.push((index, 1)),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::TextureRegistry;

    /// **Every element's key names the view it holds**, also when an atlas was
    /// replaced by a view the array had already taken in as another element:
    /// the element then keeps its old view rather than hold one whose key
    /// points elsewhere while its own key outlives the view. Fails on:
    /// Following the replacement whatever the rekey answered: the element holds
    /// the new view, the new view's key names the other element, and the old
    /// view's key is left behind.
    #[test]
    fn a_replaced_view_already_in_the_array_leaves_no_stale_key() {
        use crate::gpu_tests::device_or_skip;
        use crate::{MeshPass, OffscreenTarget};
        let Some(device) = device_or_skip("a replaced atlas already in the array") else {
            return;
        };
        let target = OffscreenTarget::with_depth(&device, [4, 4]).expect("a target");
        let mut meshes = MeshPass::new(&device, target.subpass()).expect("a mesh pass");
        let texel = [255_u8; 4];
        let atlas = meshes.upload_atlas_now(1, 1, &texel).expect("an atlas");
        let mut registry = TextureRegistry::default();
        let (old, _) = meshes.atlas_view(atlas).expect("the atlas's view");
        let old = std::sync::Arc::clone(old);
        let keys = [super::key(&old, None)];
        let (array, _) = registry.array_for(&keys, 64);
        registry
            .texture(array, (&old, None), Some(atlas), true)
            .expect("the old view's element");
        meshes
            .replace_atlas_now(atlas, 1, 1, &texel)
            .expect("the atlas replaced");
        let (new, _) = meshes.atlas_view(atlas).expect("the new view");
        let new = std::sync::Arc::clone(new);
        // A part prepared before the registry followed: the new view is
        // already an element of its own.
        registry
            .texture(array, (&new, None), Some(atlas), true)
            .expect("the new view's element");
        let _changed = registry.follow_replaced(&meshes);
        let held = &registry.arrays()[array];
        for (at, (view, sampler)) in (0_u32..).zip(held.views().iter().zip(held.samplers())) {
            assert_eq!(
                registry.find(super::key(view, sampler.as_ref())),
                Some((array, at)),
                "element {at}'s key names its own view"
            );
        }
    }

    /// **A group's arrays are its own**: the DX9S post rows (group 1) take a
    /// new array though group 0's has room, group 0 keeps its first, and an
    /// unsettled element of group 1 (the scene copy, never settled) leaves
    /// `all_settled` true (the untracked runs bind group 0 only). Fails on a
    /// post row in the array every record draw binds (the scene copy tracked by
    /// draws before its blit), or the headless path off for good.
    #[test]
    #[allow(clippy::indexing_slicing, reason = "two arrays just made")]
    fn a_groups_arrays_are_its_own() {
        let mut registry = TextureRegistry::default();
        let keys = [(16, 0), (32, 0)];
        assert_eq!(registry.array_for(&keys, 64), (0, true));
        assert_eq!(registry.array_for_group(&keys, 64, 1), (1, true));
        assert_eq!(registry.array_for(&keys, 64), (0, false));
        assert_eq!(registry.array_for_group(&keys, 64, 1), (1, false));
        registry.arrays[1].unsettled.push(0);
        assert!(registry.all_settled(), "group 1 is not the untracked runs'");
        registry.arrays[0].unsettled.push(0);
        assert!(!registry.all_settled());
    }
}
