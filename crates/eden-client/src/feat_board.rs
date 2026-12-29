//! The Feat board's data: the list of feats (the challenge score boards) and the score table
//! that `402 FeatEntry` / `403 FeatFinalize` fill.
//!
//! **How the board opens**: an NPC's `StoC 131 InteractUi` kind 2 `{agent, feat}` opens it. The
//! board titles itself with the agent's name, shows the feat's description and asks for the
//! active tab's cycle ([`FeatTable::request`]), again every 30 s and on a tab change.

use std::collections::HashMap;

/// [`FeatTable::request`]'s cache window: a batch finalized at most this many ms ago is shown
/// again without asking.
pub const CACHE_MS: u64 = 59_999;

/// The board's refresh period, s.
pub const REFRESH_SECS: f32 = 30.0;

/// The board's three tabs, the cycles `0..3`, by their names' text ids.
pub const CYCLE_TEXTS: [u32; 3] = [0x7be3, 0x7c63, 0xe60a];

/// One feat of the client's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatData {
    /// The map it scores.
    pub map: u32,
    /// The description's text id (the board's top text).
    pub text: u32,
    /// The board's length (10, 50 or 100; its use is not read).
    pub rows: u32,
}

const fn feat(map: u32, text: u32, rows: u32) -> FeatData {
    FeatData { map, text, rows }
}

/// The client's 13 feats, by feat id.
pub const FEATS: [FeatData; 13] = [
    feat(3, 0x187ca, 10),
    feat(272, 0x7edb, 50),
    feat(230, 0x7edc, 50),
    feat(273, 0x7eda, 50),
    feat(234, 0x7edd, 50),
    feat(274, 0x7ed9, 50),
    feat(545, 0xa006, 50),
    feat(554, 0xa008, 50),
    feat(555, 0xa00a, 50),
    feat(467, 0xe4c7, 100),
    feat(467, 0xe4c7, 100),
    feat(37, 0xf3b4, 50),
    feat(868, 0x17ccc, 100),
];

/// A feat's data; `None` past the list.
#[must_use]
pub fn feat_data(feat: u16) -> Option<FeatData> {
    FEATS.get(usize::from(feat)).copied()
}

/// One score row (`402 FeatEntry`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatRow {
    /// The row's type byte (its meaning is not known).
    pub kind: u8,
    /// The score word.
    pub score: u32,
    /// The coded name (`wstr[64]`).
    pub name: Vec<u16>,
    /// The coded member names (`wstr[20]`, at most 8).
    pub members: Vec<Vec<u16>>,
}

#[derive(Debug, Default)]
struct Batch {
    rows: Vec<Option<FeatRow>>,
    /// Finalized with no row added since (the next row starts afresh).
    finalized: bool,
    /// When it was last finalized, ms.
    at: Option<u64>,
}

/// What [`FeatTable::request`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Send `CtoS 141 FeatRequest {feat, cycle}`.
    Send,
    /// The batch is fresh: refresh from it, send nothing.
    Cached,
}

/// The client's feat table: one batch per `(feat, cycle)`.
#[derive(Debug, Default)]
pub struct FeatTable {
    batches: HashMap<(u16, u8), Batch>,
}

impl FeatTable {
    /// `402 FeatEntry`: the row goes to slot `index` (the slots grow, empty).
    /// The first row after a finalize drops the batch's old rows.
    pub fn add(&mut self, feat: u16, cycle: u8, index: u8, row: FeatRow) {
        let batch = self.batches.entry((feat, cycle)).or_default();
        if batch.finalized {
            batch.rows.clear();
            batch.finalized = false;
        }
        let i = usize::from(index);
        if batch.rows.len() <= i {
            batch.rows.resize(i.saturating_add(1), None);
        }
        if let Some(slot) = batch.rows.get_mut(i) {
            *slot = Some(row);
        }
    }

    /// `403 FeatFinalize` at `now` ms: the batch is complete (a finalize with
    /// no row since the last one empties it). `true`: the board refreshes
    /// `(feat, cycle)`; an unknown batch does nothing.
    pub fn finalize(&mut self, feat: u16, cycle: u8, now: u64) -> bool {
        let Some(batch) = self.batches.get_mut(&(feat, cycle)) else {
            return false;
        };
        if batch.finalized {
            batch.rows.clear();
        }
        batch.finalized = true;
        batch.at = Some(now);
        true
    }

    /// The board asks for `(feat, cycle)` at `now` ms.
    #[must_use]
    pub fn request(&self, feat: u16, cycle: u8, now: u64) -> Request {
        match self.batches.get(&(feat, cycle)).and_then(|b| b.at) {
            Some(at) if now.saturating_sub(at) <= CACHE_MS => Request::Cached,
            _ => Request::Send,
        }
    }

    /// The rows the board lists: slot 0 on, up to the first empty slot.
    pub fn rows(&self, feat: u16, cycle: u8) -> impl Iterator<Item = &FeatRow> {
        self.batches
            .get(&(feat, cycle))
            .into_iter()
            .flat_map(|b| b.rows.iter())
            .map_while(Option::as_ref)
    }

    /// The mission reset: every batch goes.
    pub fn clear(&mut self) {
        self.batches.clear();
    }
}

#[cfg(test)]
mod tests;
