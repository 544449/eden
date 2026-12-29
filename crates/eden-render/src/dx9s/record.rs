//! The translator's RECORD FORM (the only form). A translated pass reads what
//! its per-pass set held from records instead, so one set serves every pass and
//! a run of draws can be one indirect command:
//!
//! * set 2, binding [`PASSES_BINDING`]: the pass table ([`PassTable`]), one
//!   [`PassRecord`] per distinct live pass (deduplicated by content): the constants `c0..c31`,
//!   each sampler's image and sampler index, and `dx9s.vert`'s block;
//! * set 2, [`SAMPLERS_BINDING`] / [`CUBES_BINDING`] / [`TEXTURES_BINDING`]:
//!   the registry of distinct [`super::SamplerState`]s, the cubes (the
//!   client's failed-load placeholder first) and the 2D textures; a `s#`
//!   samples `texture2D[images[#]]` (or `textureCube[..]`) with
//!   `sampler[samplers[#]]`, non-uniformly indexed;
//! * set 1, binding [`DRAWS_BINDING`]: the splice's [`DrawRecord`]s, read by
//!   `dx9s_record.vert` at `gl_InstanceIndex`: the classic push block and the
//!   pass index, which the vertex stage hands the fragment stage flat at
//!   [`super::PASS_LOCATION`].
//!
//! The offsets below are written three times: here (`#[repr(C)]`), in the
//! translated module (`emit.rs`, the fragment's view of the pass record) and
//! in `dx9s.vert` (`DX9S_RECORD`); `record::tests` holds the three together.
//!
//! Eden-original plumbing.

use std::collections::HashMap;
use std::hash::Hash;

use vulkano::buffer::BufferContents;

use super::MAX_CONSTANTS;
use super::MAX_SAMPLERS;

#[cfg(test)]
mod tests;

/// The pass table and the registries' set (the classic per-pass set's).
pub const RECORD_SET: u32 = 2;
/// Set 2: the pass table (storage, read by both stages).
pub const PASSES_BINDING: u32 = 0;
/// Set 2: the render state (the haze colour), as the classic
/// `super::Bindings::render_state`.
pub const RENDER_STATE_BINDING: u32 = 1;
/// Set 2: `sampler[]`, the distinct sampler states.
pub const SAMPLERS_BINDING: u32 = 2;
/// Set 2: `textureCube[]`.
pub const CUBES_BINDING: u32 = 3;
/// Set 2: `texture2D[]` (the variable-count binding, so the last).
pub const TEXTURES_BINDING: u32 = 4;
/// Set 1: the splice's draw records, after `dx9s.vert`'s map lamps (8).
pub const DRAWS_BINDING: u32 = 9;

/// [`PassRecord::constants`]' offset.
pub const PASS_CONSTANTS_OFFSET: u32 = 0;
/// [`PassRecord::images`]' offset.
pub const PASS_IMAGES_OFFSET: u32 = 512;
/// [`PassRecord::samplers`]' offset.
pub const PASS_SAMPLERS_OFFSET: u32 = 576;
/// [`PassRecord::vertex`]' offset (read by `dx9s_record.vert` only).
pub const PASS_VERTEX_OFFSET: u32 = 640;
/// [`RecordVertex::vs_constants`]' offset in a [`PassRecord`] (read by the
/// translated authored vertex programs' record form, `vs.rs`).
pub const PASS_VS_CONSTANTS_OFFSET: u32 = 944;
/// One [`PassRecord`]: the pass table's array stride.
pub const PASS_RECORD_SIZE: u32 = 1456;
/// One [`DrawRecord`]: the draw records' array stride.
pub const DRAW_RECORD_SIZE: u32 = 144;
/// [`DrawRecord::pass`]' offset.
pub const DRAW_PASS_OFFSET: u32 = 128;
/// A `u32` array's stride in the pass record (`std430`).
pub const INDEX_STRIDE: u32 = 4;

/// `dx9s.vert`'s per-pass block inside a [`PassRecord`] (the
/// same type, no second copy of the layout).
pub type RecordVertex = super::vertex::VertexUniform;

/// One pass in the pass table (`std430`, [`PASS_RECORD_SIZE`] bytes).
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct PassRecord {
    /// `c0..c31`, as the classic constants block.
    pub constants: [[f32; 4]; MAX_CONSTANTS as usize],
    /// Sampler `s#`'s element of its kind's array (`texture2D[]` or
    /// `textureCube[]`); unread for a sampler the module does not declare.
    pub images: [u32; MAX_SAMPLERS as usize],
    /// Sampler `s#`'s element of `sampler[]`.
    pub samplers: [u32; MAX_SAMPLERS as usize],
    /// `dx9s.vert`'s block.
    pub vertex: RecordVertex,
}

impl PassRecord {
    /// The record's bits, its identity in the table (equal bits draw
    /// equally, `-0.0` and `0.0` kept apart).
    #[must_use]
    pub fn words(&self) -> Vec<u32> {
        let floats = |rows: &[[f32; 4]]| -> Vec<u32> {
            rows.iter().flatten().map(|f| f.to_bits()).collect()
        };
        let mut words = floats(&self.constants);
        words.extend_from_slice(&self.images);
        words.extend_from_slice(&self.samplers);
        words.extend(self.vertex.keys.iter().flatten());
        words.extend_from_slice(&self.vertex.config);
        words.extend(floats(&self.vertex.tex_trans));
        words.extend(floats(&self.vertex.vs_constants));
        words
    }
}

/// One draw's record (`std430`, [`DRAW_RECORD_SIZE`] bytes): the classic
/// push block (`draw.rs` `Push`), then its pass.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct DrawRecord {
    /// The part's model matrix, column-major.
    pub model: [[f32; 4]; 4],
    /// `w`: the flag word.
    pub base_and_flag: [f32; 4],
    /// Unread, as the classic block's.
    pub texture_flag: [f32; 4],
    /// The palette window and the animated `grTexTrans` block.
    pub pal: [u32; 4],
    /// The map lamps.
    pub lights: [u32; 4],
    /// `x`: the draw's [`PassRecord`] in the pass table.
    pub pass: [u32; 4],
}

/// A registry of distinct keys, each with its index in insertion order; a
/// forgotten key's index is the next new key's.
#[derive(Debug)]
pub struct Interner<K> {
    index: HashMap<K, u32>,
    items: Vec<K>,
    /// The forgotten keys' indices ([`Interner::forget`]).
    free: Vec<u32>,
}

impl<K> Default for Interner<K> {
    fn default() -> Self {
        Self {
            index: HashMap::new(),
            items: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<K: Eq + Hash + Clone> Interner<K> {
    /// `key`'s index, and whether it is new (at a forgotten key's index, else
    /// appended at the end: [`put`] follows both). `None` past `u32::MAX`
    /// keys.
    pub fn intern(&mut self, key: K) -> Option<(u32, bool)> {
        if let Some(&at) = self.index.get(&key) {
            return Some((at, false));
        }
        if let Some(at) = self.free.pop() {
            put(&mut self.items, at, key.clone());
            self.index.insert(key, at);
            return Some((at, true));
        }
        let at = u32::try_from(self.items.len()).ok()?;
        self.index.insert(key.clone(), at);
        self.items.push(key);
        Some((at, true))
    }

    /// Forgets `key`: its index is free for the next new key, and its item
    /// stays, unread, until then. Returns the index.
    pub fn forget(&mut self, key: &K) -> Option<u32> {
        let at = self.index.remove(key)?;
        self.free.push(at);
        Some(at)
    }

    /// How many keys are not forgotten.
    #[must_use]
    pub fn live(&self) -> usize {
        self.index.len()
    }

    /// `old`'s index, now `new`'s (`old` is forgotten).
    /// `None`, and nothing changed, when `old` was not interned or `new`
    /// already is.
    pub fn rekey(&mut self, old: &K, new: K) -> Option<u32> {
        if self.index.contains_key(&new) {
            return None;
        }
        let at = self.index.remove(old)?;
        if let Some(item) = usize::try_from(at)
            .ok()
            .and_then(|at| self.items.get_mut(at))
        {
            *item = new.clone();
        }
        self.index.insert(new, at);
        Some(at)
    }

    /// `key`'s index, if it was interned.
    #[must_use]
    pub fn get(&self, key: &K) -> Option<u32> {
        self.index.get(key).copied()
    }

    /// The keys in index order.
    #[must_use]
    pub fn items(&self) -> &[K] {
        &self.items
    }

    /// How many.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Sets `items[at]`, the element of a key [`Interner::intern`] just added at
/// `at`: over a forgotten key's, else appended.
pub(crate) fn put<T>(items: &mut Vec<T>, at: u32, value: T) {
    match usize::try_from(at).ok().and_then(|at| items.get_mut(at)) {
        Some(item) => *item = value,
        None => items.push(value),
    }
}

/// The fewest rows [`PassTable`] holds before it looks for free ones.
pub const PASS_TABLE_SWEEP_FLOOR: usize = 64;

/// A prepared pass's hold on its [`PassTable`] row: the row is not
/// reused while any clone of it lives.
#[derive(Debug)]
pub struct RowLease(u32);

impl RowLease {
    /// The row's index in the table.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.0
    }
}

/// The pass table: one [`PassRecord`] per distinct pass a live prepared pass
/// holds (deduplicated by [`PassRecord::words`]). A row no [`RowLease`]
/// holds any more is taken by the next new pass, so a part prepared again
/// every frame at new values (animated material constants) reuses rows:
/// the table stays within twice the passes alive (at least
/// [`PASS_TABLE_SWEEP_FLOOR`]).
#[derive(Debug, Default)]
pub struct PassTable {
    index: HashMap<Vec<u32>, u32>,
    rows: Vec<PassRecord>,
    /// By row: its key (empty once freed) and its holders.
    slots: Vec<(Vec<u32>, std::sync::Weak<RowLease>)>,
    /// Rows no lease holds, taken before the table grows.
    free: Vec<u32>,
    /// The row count at which the next growth first looks for free rows.
    sweep_at: usize,
}

impl PassTable {
    /// `row`'s lease in texture array `array` (its key: `row.words()` and
    /// `array`, as a row's image indices name its own array's textures), and
    /// whether the table's rows changed (a new row, or a freed one
    /// rewritten). `None` past `u32::MAX` rows.
    pub fn lease(
        &mut self,
        row: PassRecord,
        array: u32,
    ) -> Option<(std::sync::Arc<RowLease>, bool)> {
        use std::sync::{Arc, Weak};
        let mut words = row.words();
        words.push(array);
        if let Some(&at) = self.index.get(&words) {
            let slot = self.slots.get_mut(usize::try_from(at).ok()?)?;
            if let Some(lease) = slot.1.upgrade() {
                return Some((lease, false));
            }
            // Released, not swept yet: the row still holds these words.
            let lease = Arc::new(RowLease(at));
            slot.1 = Arc::downgrade(&lease);
            return Some((lease, false));
        }
        if self.free.is_empty() && self.rows.len() >= self.sweep_at.max(PASS_TABLE_SWEEP_FLOOR) {
            self.sweep();
        }
        let at = if let Some(at) = self.free.pop() {
            let i = usize::try_from(at).ok()?;
            *self.rows.get_mut(i)? = row;
            at
        } else {
            let at = u32::try_from(self.rows.len()).ok()?;
            self.rows.push(row);
            self.slots.push((Vec::new(), Weak::new()));
            at
        };
        let lease = Arc::new(RowLease(at));
        let slot = self.slots.get_mut(usize::try_from(at).ok()?)?;
        *slot = (words.clone(), Arc::downgrade(&lease));
        self.index.insert(words, at);
        Some((lease, true))
    }

    /// Frees every row no lease holds; the next sweep waits for twice the
    /// rows still held.
    fn sweep(&mut self) {
        let mut held = 0_usize;
        for (at, (words, lease)) in self.slots.iter_mut().enumerate() {
            if lease.strong_count() > 0 {
                held = held.saturating_add(1);
            } else if !words.is_empty() {
                self.index.remove(words);
                words.clear();
                if let Ok(at) = u32::try_from(at) {
                    self.free.push(at);
                }
            }
        }
        // Lowest first: `pop` takes from the end.
        self.free.reverse();
        self.sweep_at = held.saturating_mul(2);
    }

    /// The rows in index order (a freed row keeps its last content, unread).
    #[must_use]
    pub fn rows(&self) -> &[PassRecord] {
        &self.rows
    }
}
