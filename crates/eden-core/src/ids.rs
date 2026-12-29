//! Id-indexed set and map for the per-frame agent-id containers.
//! An id below [`DENSE`] is a bit / a slot of a `Vec`; an id at or above it (a hostile server's,
//! or Eden's synthetic ghost / link ids) goes to a std B-tree beside it. Iteration is ascending id,
//! as the `BTreeMap` these replace.
//!
//! **Maximum allocation**: an [`IdSet`] holds at most `DENSE / 8` bytes of
//! bits; an [`IdMap`] at most `DENSE` slots of `Option<(u32, V)>`, plus one
//! B-tree entry per id at or above [`DENSE`].
//!
//! Eden-original; no reference-project provenance.

use std::collections::{BTreeMap, BTreeSet};

/// Ids below this are held densely (16,384: past the ids a live instance
/// hands out).
pub const DENSE: u32 = 1 << 14;

fn dense(id: u32) -> Option<usize> {
    if id < DENSE {
        usize::try_from(id).ok()
    } else {
        None
    }
}

/// A dense id's word and bit in an [`IdSet`].
fn bit_of(id: u32) -> Option<(usize, u64)> {
    if id < DENSE {
        Some((
            usize::try_from(id.wrapping_shr(6)).ok()?,
            1_u64.wrapping_shl(id & 63),
        ))
    } else {
        None
    }
}

/// A set of `u32` ids: a bitset below [`DENSE`], a `BTreeSet` above.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdSet {
    bits: Vec<u64>,
    high: BTreeSet<u32>,
}

impl IdSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `id`; `true` when it was not there.
    pub fn insert(&mut self, id: u32) -> bool {
        let Some((word, bit)) = bit_of(id) else {
            return self.high.insert(id);
        };
        if self.bits.len() <= word {
            self.bits.resize(word.saturating_add(1), 0);
        }
        let Some(w) = self.bits.get_mut(word) else {
            return false;
        };
        let new = *w & bit == 0;
        *w |= bit;
        new
    }

    /// The ids in the set.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bits
            .iter()
            .map(|w| w.count_ones() as usize)
            .fold(self.high.len(), usize::saturating_add)
    }

    /// No ids.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `id` is in the set.
    #[must_use]
    pub fn contains(&self, id: &u32) -> bool {
        match bit_of(*id) {
            Some((word, bit)) => self.bits.get(word).is_some_and(|w| w & bit != 0),
            None => self.high.contains(id),
        }
    }
}

impl FromIterator<u32> for IdSet {
    fn from_iter<I: IntoIterator<Item = u32>>(iter: I) -> Self {
        let mut set = Self::new();
        for id in iter {
            set.insert(id);
        }
        set
    }
}

/// A map from `u32` ids: a `Vec` slot per id below [`DENSE`], a `BTreeMap`
/// above. Each slot keeps its id so iteration lends `&u32` as a `BTreeMap`'s.
#[derive(Clone, Debug)]
pub struct IdMap<V> {
    slots: Vec<Option<(u32, V)>>,
    len: usize,
    high: BTreeMap<u32, V>,
}

impl<V> Default for IdMap<V> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            len: 0,
            high: BTreeMap::new(),
        }
    }
}

impl<V> IdMap<V> {
    /// An empty map.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len.saturating_add(self.high.len())
    }

    /// No entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `id`'s value.
    #[must_use]
    pub fn get(&self, id: &u32) -> Option<&V> {
        match dense(*id) {
            Some(i) => self.slots.get(i)?.as_ref().map(|(_, v)| v),
            None => self.high.get(id),
        }
    }

    /// `id`'s value, mutable.
    pub fn get_mut(&mut self, id: &u32) -> Option<&mut V> {
        match dense(*id) {
            Some(i) => self.slots.get_mut(i)?.as_mut().map(|(_, v)| v),
            None => self.high.get_mut(id),
        }
    }

    /// Whether `id` has a value.
    #[must_use]
    pub fn contains_key(&self, id: &u32) -> bool {
        self.get(id).is_some()
    }

    /// Sets `id`'s value; the old one, if any.
    pub fn insert(&mut self, id: u32, value: V) -> Option<V> {
        let Some(i) = dense(id) else {
            return self.high.insert(id, value);
        };
        if self.slots.len() <= i {
            self.slots.resize_with(i.saturating_add(1), || None);
        }
        let old = self.slots.get_mut(i)?.replace((id, value)).map(|(_, v)| v);
        if old.is_none() {
            self.len = self.len.saturating_add(1);
        }
        old
    }

    /// Takes `id`'s value out.
    pub fn remove(&mut self, id: &u32) -> Option<V> {
        let Some(i) = dense(*id) else {
            return self.high.remove(id);
        };
        let old = self.slots.get_mut(i)?.take().map(|(_, v)| v);
        if old.is_some() {
            self.len = self.len.saturating_sub(1);
        }
        old
    }

    /// Keeps the entries `keep` answers `true` for.
    pub fn retain(&mut self, mut keep: impl FnMut(&u32, &mut V) -> bool) {
        for slot in &mut self.slots {
            if let Some((id, v)) = slot
                && !keep(id, v)
            {
                *slot = None;
                self.len = self.len.saturating_sub(1);
            }
        }
        self.high.retain(|id, v| keep(id, v));
    }

    /// The entries, ascending id.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &V)> + '_ {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref().map(|(id, v)| (id, v)))
            .chain(&self.high)
    }

    /// The entries, ascending id, values mutable.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&u32, &mut V)> + '_ {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.as_mut().map(|(id, v)| (&*id, v)))
            .chain(&mut self.high)
    }

    /// The ids, ascending.
    pub fn keys(&self) -> impl Iterator<Item = &u32> + '_ {
        self.iter().map(|(id, _)| id)
    }
}

/// `map[&id]`, as `BTreeMap`'s: panics when `id` has no value.
impl<V> std::ops::Index<&u32> for IdMap<V> {
    type Output = V;

    #[allow(
        clippy::expect_used,
        reason = "`Index` panics on a missing key, as std's maps"
    )]
    fn index(&self, id: &u32) -> &V {
        self.get(id).expect("no value for the id")
    }
}

impl<'a, V> IntoIterator for &'a IdMap<V> {
    type Item = (&'a u32, &'a V);
    type IntoIter = Box<dyn Iterator<Item = (&'a u32, &'a V)> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

impl<V: PartialEq> PartialEq for IdMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<V> FromIterator<(u32, V)> for IdMap<V> {
    fn from_iter<I: IntoIterator<Item = (u32, V)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (id, v) in iter {
            map.insert(id, v);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::{DENSE, IdMap, IdSet};
    use std::collections::{BTreeMap, BTreeSet};

    const BELOW: u32 = DENSE - 1;
    const ABOVE: u32 = DENSE + 1;

    /// The set and the map answer as the std B-trees they replace on ids on
    /// both sides of [`DENSE`] (a ghost-like id, `u32::MAX`): membership,
    /// replace, remove, retain, ascending iteration, equality. Fails when a
    /// high id is kept in the dense part, or iteration does not chain `high`.
    #[test]
    fn id_containers_answer_as_the_std_btrees() {
        let ids = [7, 0, BELOW, DENSE, u32::MAX, 63, 64, 7, 3000];
        let set: IdSet = ids.into_iter().collect();
        let std_set: BTreeSet<u32> = ids.into_iter().collect();
        for id in [0, 1, 7, 63, 64, 65, BELOW, DENSE, ABOVE, u32::MAX] {
            assert_eq!(set.contains(&id), std_set.contains(&id), "{id}");
        }
        let mut map = IdMap::new();
        let mut std_map = BTreeMap::new();
        for (n, id) in ids.into_iter().enumerate() {
            assert_eq!(map.insert(id, n), std_map.insert(id, n), "{id}");
        }
        assert_eq!(map.len(), std_map.len());
        assert_eq!(map.remove(&64), std_map.remove(&64));
        assert_eq!(map.remove(&64), None);
        map.retain(|id, v| {
            *v = v.saturating_add(1);
            *id != DENSE
        });
        std_map.retain(|id, v| {
            *v = v.saturating_add(1);
            *id != DENSE
        });
        assert!(map.iter().eq(std_map.iter()), "ascending, the same");
        assert_eq!(map.len(), std_map.len());
        assert_eq!(map.get(&u32::MAX), std_map.get(&u32::MAX));
        assert!(!map.contains_key(&DENSE));
        let copy: IdMap<usize> = std_map.into_iter().collect();
        assert_eq!(copy, map);
    }
}
