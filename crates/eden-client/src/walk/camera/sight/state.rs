//! The `Sight` chunk's per-instance state: what `StoC 273 PropState` writes and
//! what the camera's query reads ([`super::sight_intersect`]'s `state`).
//!
//! - `273 (tag, state, changedMask)`: each changed bit, low to high, writes
//!   `(state & bit) ? 2 : 1`, so the record's **highest** changed bit decides;
//!   `changedMask == 0` writes nothing.
//! - The tag names an instance by its id (not `0xFFFF_FFFF`); a tag with no
//!   instance is ignored.
//! - Of two instances with one id, the **lower index** takes the state and the
//!   other stays `0`.
//! - Every state is `0` at load, and no gated hull blocks until a `273`
//!   arrives.
//!
//! Eden keeps the records ([`SightRecords`], the last value per tag) apart
//! from the array ([`SightState`], per map), and re-reads the array from the
//! records whenever they change, as `map_content::path::Navmesh::sync_props` does for
//! the path side. Replaying the last value per tag equals the client's
//! in-order writes: each tag names at most one index, and each index has
//! one id. **OURS**: the records outlive a state built after them (the
//! viewer loads its map beside the session, not before its `273`s).

use std::collections::BTreeMap;

use eden_assets::map::SightChunk;

use super::{STATE_1, STATE_2};

/// The session's `273` records: each prop tag's last written state, `1`
/// ("open", the bit clear) or `2` ("closed", the bit set).
///
/// Separate from the path side's merged layer bits
/// (`eden_pathing::navmesh::PropStates`): there every changed layer keeps its own
/// bit; here one record leaves one value, its highest changed bit's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SightRecords {
    last: BTreeMap<u16, u32>,
    /// Grows on every change and every reset, never back: a state synced at
    /// one version is current until it moves.
    version: u64,
}

impl SightRecords {
    /// One `273 {tag, state, changedMask}`, in arrival order: each changed
    /// bit low to high writes `(state & bit) ? 2 : 1`, so the highest
    /// changed bit's value stands. `changed == 0` writes nothing.
    pub fn apply(&mut self, tag: u16, state: u32, changed: u32) {
        let mut written = None;
        let mut rest = changed;
        while rest != 0 {
            let bit = rest.isolate_lowest_one();
            written = Some(if state & bit != 0 { STATE_2 } else { STATE_1 });
            rest &= !bit;
        }
        let Some(value) = written else {
            return;
        };
        self.last.insert(tag, value);
        self.version = self.version.wrapping_add(1);
    }

    /// A map load: every state `0` again.
    pub fn reset(&mut self) {
        self.last.clear();
        self.version = self.version.wrapping_add(1);
    }

    /// Each tag's last written state.
    #[must_use]
    pub const fn states(&self) -> &BTreeMap<u16, u32> {
        &self.last
    }

    /// The change counter ([`SightState::sync`]).
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }
}

/// One map's sight states: a `u32` per [`SightChunk`] instance, zero at load,
/// and the `tag → index` map beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SightState {
    states: Vec<u32>,
    /// Each id other than `0xFFFF_FFFF`, to the first instance carrying it.
    index: BTreeMap<u32, usize>,
    /// The [`SightRecords::version`] `states` was read at; `None`: never.
    synced: Option<u64>,
}

impl SightState {
    /// The states at `chunk`'s load: every instance `0`.
    #[must_use]
    pub fn new(chunk: &SightChunk) -> Self {
        let mut index = BTreeMap::new();
        for (i, instance) in chunk.instances.iter().enumerate() {
            if let Some(id) = instance.id() {
                index.entry(id).or_insert(i);
            }
        }
        Self {
            states: vec![0; chunk.instances.len()],
            index,
            synced: None,
        }
    }

    /// The array as `records` leave it, re-read only when they changed since
    /// the last call: zero, then each recorded tag's value at its instance;
    /// a tag with no instance writes nothing.
    pub fn sync(&mut self, records: &SightRecords) {
        if self.synced == Some(records.version()) {
            return;
        }
        self.states.fill(0);
        for (&tag, &value) in records.states() {
            if let Some(slot) = self
                .index
                .get(&u32::from(tag))
                .and_then(|&i| self.states.get_mut(i))
            {
                *slot = value;
            }
        }
        self.synced = Some(records.version());
    }

    /// Per instance, what [`super::sight_intersect`] reads.
    #[must_use]
    pub fn states(&self) -> &[u32] {
        &self.states
    }
}

#[cfg(test)]
mod tests;
