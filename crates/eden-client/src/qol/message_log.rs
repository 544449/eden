//! The message logs behind the Info window's "UI
//! Message Log", "Event Message Log" and "Async Str Log" (`InfoWindow.cpp`
//! `ui_message_packets_recorded`, `event_message_packets_recorded`,
//! `enc_strings_recorded`), as taps on Eden's own paths: one ring per
//! [`Source`], every entry numbered from one global sequence, so a later
//! reader (a timeline) can merge the rings in order.
//!
//! An entry is Eden's own (a UI notify, a game-link item message, a landed
//! client string), not the client's `UIMessage` / `EventID` words; each ring
//! keeps [`RING`] entries (GWToolbox's `CircularBuffer` size); a source records
//! only while a reader asks for it ([`MessageLog::set_recording`], GWToolbox's
//! `record_*` flags, set while the section is open). Nothing here is written to
//! a file.
//!
//! Source: behaviour transcribed from GWToolbox++ `InfoWindow.cpp`
//! (`upstream/dev`).

use std::collections::VecDeque;

/// Entries kept per ring (`CircularBuffer<…>(512)`).
pub const RING: usize = 512;
/// The longest detail kept.
pub const DETAIL_MAX: usize = 160;

/// Where an entry came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// A UI notify (`UI Message Log`).
    Ui,
    /// A game-link item message (`Event Message Log`).
    Event,
    /// A client string landed (`Async Str Log`).
    AsyncStr,
}

impl Source {
    /// Every source, in ring order.
    pub const ALL: [Self; 3] = [Self::Ui, Self::Event, Self::AsyncStr];

    const fn index(self) -> usize {
        match self {
            Self::Ui => 0,
            Self::Event => 1,
            Self::AsyncStr => 2,
        }
    }
}

/// One logged message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its number in the global sequence (all sources).
    pub seq: u64,
    /// Its source.
    pub source: Source,
    /// Its code (a string id for [`Source::AsyncStr`], else 0).
    pub code: u32,
    /// What it carried, as text, cut at [`DETAIL_MAX`] characters.
    pub detail: String,
}

/// The rings and the sequence.
#[derive(Clone, Debug, Default)]
pub struct MessageLog {
    next: u64,
    rings: [VecDeque<Entry>; 3],
    recording: [bool; 3],
}

impl MessageLog {
    /// Whether `source` records.
    #[must_use]
    pub fn recording(&self, source: Source) -> bool {
        self.recording.get(source.index()).copied().unwrap_or(false)
    }

    /// Starts or stops recording `source`.
    pub fn set_recording(&mut self, source: Source, on: bool) {
        if let Some(r) = self.recording.get_mut(source.index()) {
            *r = on;
        }
    }

    /// Logs one message of `source` when it records; the oldest goes past
    /// [`RING`].
    pub fn push(&mut self, source: Source, code: u32, detail: &str) {
        if !self.recording(source) {
            return;
        }
        let Some(ring) = self.rings.get_mut(source.index()) else {
            return;
        };
        if ring.len() >= RING {
            ring.pop_front();
        }
        ring.push_back(Entry {
            seq: self.next,
            source,
            code,
            detail: detail.chars().take(DETAIL_MAX).collect(),
        });
        self.next = self.next.wrapping_add(1);
    }

    /// `source`'s entries, oldest first.
    pub fn entries(&self, source: Source) -> impl Iterator<Item = &Entry> {
        self.rings.get(source.index()).into_iter().flatten()
    }

    /// "Reset": `source`'s ring emptied (the sequence goes on).
    pub fn clear(&mut self, source: Source) {
        if let Some(r) = self.rings.get_mut(source.index()) {
            r.clear();
        }
    }
}
