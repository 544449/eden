//! The map id <-> map file join, as the server sends it.

//!
//! The client holds no static mission id -> the archive map file table: the
//! file id reaches it only on the wire. [`MapJoin`] watches a game link's
//! decoded messages and turns the few that carry the join into
//! [`MapJoinEvent`]s, in arrival order:
//!
//! | Message | What it gives |
//! |---|---|
//! | `409 MapData` | field 1, the map id |
//! | `405 LoadMap` | field 0, the map file id |
//! | `420 Reconnect` | both, fields 1 and 6 |
//! | `408` / `406` / `407` manifest | `407`'s mission and the phase-1 file list |
//! | `415 PrefetchBatch` | `{u16 mission; u32 version}` entries, no file ids |
//!
//! Pairing a map id with a file is the caller's (`eden_client::map_content::files`):
//! this module only reads what each message says.
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** Any message; one whose fields do not have the
//!    shape above yields nothing and is counted ([`MapJoin::malformed`]).
//! 2. **Maximum allocation.** One manifest's two phase buffers are bounded by
//!    [`MAX_MANIFEST_BYTES`] together (a longer manifest is dropped and
//!    counted); a file list holds at most one id per buffered byte; the
//!    queue holds at most [`MAX_EVENTS`] events (the oldest is dropped and
//!    counted). So at most `MAX_EVENTS * MAX_MANIFEST_BYTES * 4` bytes.
//! 3. **Truncation / unknown version / invalid offset.** A truncated delta
//!    run in a file list ends the list as the client's refusal would
//!    (`None`, the manifest is dropped); there is no version and no offset.

use std::collections::VecDeque;

use super::decode::{Field, Message};
use super::opcode::StocOpcode;

/// The most bytes one manifest's two phase buffers may hold together.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// The most events [`MapJoin`] queues before dropping the oldest.
pub const MAX_EVENTS: usize = 64;

/// One message of the join, as the server sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MapJoinEvent {
    /// `409 MapData`: the map being entered.
    MapData {
        /// The mission id.
        map_id: u16,
    },
    /// `405 LoadMap`: the archive map file to load.
    LoadMap {
        /// The file id.
        map_file_id: u32,
    },
    /// `420 Reconnect`: both at once.
    Reconnect {
        /// The mission id.
        map_id: u16,
        /// The file id.
        map_file_id: u32,
    },
    /// A completed manifest (`407`).
    Manifest {
        /// `407`'s type byte: 0 the instance being entered, 3 a prefetch.
        kind: u8,
        /// `407`'s mission id.
        mission: u16,
        /// `407`'s `u32` (the mission's manifest version).
        version: u32,
        /// Phase 1's file ids, ascending.
        files: Vec<u32>,
    },
    /// `415 PrefetchBatch`: `(mission, version)` per entry.
    PrefetchBatch(Vec<(u16, u32)>),
}

/// Watches one game link's messages for the join.
#[derive(Debug, Default)]
pub struct MapJoin {
    queue: VecDeque<MapJoinEvent>,
    /// The phase the last `408` opened.
    phase: Option<u8>,
    /// Phase 0's and phase 1's bytes, as the client's chunk processing appends them.
    buffers: [Vec<u8>; 2],
    /// The current manifest passed [`MAX_MANIFEST_BYTES`].
    overrun: bool,
    malformed: u64,
    dropped: u64,
}

impl MapJoin {
    /// Nothing seen yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads one decoded message (any opcode). `true` for one of the join's
    /// opcodes, whatever its fields; the rest are not read.
    pub fn observe(&mut self, message: &Message<'_>) -> bool {
        let fields = message.fields.as_slice();
        let event = match StocOpcode::from_code(message.opcode()) {
            Some(StocOpcode::MapData) => int(fields, 1)
                .and_then(|m| u16::try_from(m).ok())
                .map(|map_id| MapJoinEvent::MapData { map_id }),
            Some(StocOpcode::LoadMap) => {
                int(fields, 0).map(|map_file_id| MapJoinEvent::LoadMap { map_file_id })
            }
            Some(StocOpcode::Reconnect) => {
                match (
                    int(fields, 1).and_then(|m| u16::try_from(m).ok()),
                    int(fields, 6),
                ) {
                    (Some(map_id), Some(map_file_id)) => Some(MapJoinEvent::Reconnect {
                        map_id,
                        map_file_id,
                    }),
                    _ => None,
                }
            }
            Some(StocOpcode::ManifestPhase) => {
                self.open_phase(fields);
                return true;
            }
            Some(StocOpcode::ManifestChunk) => {
                self.chunk(fields);
                return true;
            }
            Some(StocOpcode::ManifestComplete) => self.complete(fields),
            Some(StocOpcode::PrefetchBatch) => prefetch_batch(fields),
            _ => return false,
        };
        match event {
            Some(event) => self.push(event),
            None => self.malformed = self.malformed.saturating_add(1),
        }
        true
    }

    /// Takes every queued event, oldest first.
    pub fn take(&mut self) -> Vec<MapJoinEvent> {
        self.queue.drain(..).collect()
    }

    /// Messages of the join's opcodes that did not have its shape.
    #[must_use]
    pub const fn malformed(&self) -> u64 {
        self.malformed
    }

    /// Events dropped: the queue was full, or a manifest overran.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    fn push(&mut self, event: MapJoinEvent) {
        if self.queue.len() >= MAX_EVENTS {
            self.queue.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.queue.push_back(event);
    }

    /// `408`: selects the buffer later chunks append to.
    fn open_phase(&mut self, fields: &[Field<'_>]) {
        match int(fields, 0).and_then(|p| u8::try_from(p).ok()) {
            Some(p) => self.phase = Some(p),
            None => self.malformed = self.malformed.saturating_add(1),
        }
    }

    /// `406`: appends to the open phase's buffer (phases past 1 are kept by
    /// no consumer and are not buffered).
    fn chunk(&mut self, fields: &[Field<'_>]) {
        let Some(&Field::Array { elements, .. }) = fields.first() else {
            self.malformed = self.malformed.saturating_add(1);
            return;
        };
        let total = self
            .buffers
            .iter()
            .map(Vec::len)
            .sum::<usize>()
            .saturating_add(elements.len());
        if self.overrun || total > MAX_MANIFEST_BYTES {
            self.overrun = true;
            return;
        }
        if let Some(buffer) = self
            .phase
            .and_then(|p| self.buffers.get_mut(usize::from(p)))
        {
            buffer.extend_from_slice(elements);
        }
    }

    /// `407`: the manifest is whole; both buffers reset.
    fn complete(&mut self, fields: &[Field<'_>]) -> Option<MapJoinEvent> {
        let [phase0, phase1] = &mut self.buffers;
        phase0.clear();
        let phase1 = std::mem::take(phase1);
        self.phase = None;
        let overrun = std::mem::replace(&mut self.overrun, false);
        let (Some(kind), Some(mission), Some(version)) = (
            int(fields, 0).and_then(|v| u8::try_from(v).ok()),
            int(fields, 1).and_then(|v| u16::try_from(v).ok()),
            int(fields, 2),
        ) else {
            return None;
        };
        if overrun {
            self.dropped = self.dropped.saturating_add(1);
            return Some(MapJoinEvent::Manifest {
                kind,
                mission,
                version,
                files: Vec::new(),
            });
        }
        let files = decompress_array(&phase1)?;
        Some(MapJoinEvent::Manifest {
            kind,
            mission,
            version,
            files,
        })
    }
}

/// The client's delta-compressed array: a `u16` count, the
/// first `u32`, then one delta per value — a byte `b < 0xFE` adds `b + 1`,
/// `0xFE` adds the next `u16` plus `0xFF`, `0xFF` adds the next `u32`. The
/// client reads to the end of the bytes (the count only sizes its array).
///
/// `None` where the client refuses the bytes: one byte alone, a non-zero count with
/// fewer than six bytes, or a delta cut short.
#[must_use]
pub fn decompress_array(bytes: &[u8]) -> Option<Vec<u32>> {
    let (count, rest) = bytes
        .split_first_chunk::<2>()
        .map_or((None, bytes), |(c, r)| (Some(*c), r));
    match count {
        None if bytes.is_empty() => return Some(Vec::new()),
        None => return None,
        Some([0, 0]) => return Some(Vec::new()),
        Some(_) => {}
    }
    let (first, mut rest) = rest.split_first_chunk::<4>()?;
    let mut value = u32::from_le_bytes(*first);
    let mut out = Vec::with_capacity(rest.len().saturating_add(1));
    out.push(value);
    while let Some((&b, after)) = rest.split_first() {
        let (delta, next) = match b {
            0xFF => {
                let (d, next) = after.split_first_chunk::<4>()?;
                (u32::from_le_bytes(*d), next)
            }
            0xFE => {
                let (d, next) = after.split_first_chunk::<2>()?;
                (u32::from(u16::from_le_bytes(*d)).wrapping_add(0xFF), next)
            }
            small => (u32::from(small).wrapping_add(1), after),
        };
        value = value.wrapping_add(delta);
        out.push(value);
        rest = next;
    }
    Some(out)
}

/// Field `index` as an integer (`Int` or `Dword`).
fn int(fields: &[Field<'_>], index: usize) -> Option<u32> {
    match fields.get(index) {
        Some(Field::Int(v) | Field::Dword(v)) => Some(*v),
        _ => None,
    }
}

/// `415`: `RepeatCount(n)` then `n` `(mission, version)` pairs.
fn prefetch_batch(fields: &[Field<'_>]) -> Option<MapJoinEvent> {
    let (Field::RepeatCount(n), rest) = fields.split_first()? else {
        return None;
    };
    let (pairs, remainder) = rest.as_chunks::<2>();
    if pairs.len() != usize::from(*n) || !remainder.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|pair| match pair {
            [
                Field::Int(m) | Field::Dword(m),
                Field::Int(v) | Field::Dword(v),
            ] => Some((u16::try_from(*m).ok()?, *v)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .map(MapJoinEvent::PrefetchBatch)
}

#[cfg(test)]
mod tests;
