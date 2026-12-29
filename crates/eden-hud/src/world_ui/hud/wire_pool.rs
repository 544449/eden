//! The coded strings a GWToolbox-parity window submitted to
//! the string service, by their units. Each view build keeps what it uses
//! and releases the rest (the friends, guild and observer windows, and the
//! observed parties' headers, shared one copy).
//!
//! Eden-original; no reference-project provenance.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::guild_window::seal;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};

/// The pool: the handles held, and the units the current build used.
#[derive(Debug, Default)]
pub(super) struct WirePool {
    held: BTreeMap<Vec<u16>, WireHandle>,
    used: BTreeSet<Vec<u16>>,
}

impl WirePool {
    /// `units`' string key, submitted on its first use; `None` for no units
    /// or units that will not seal.
    pub(super) fn key(
        &mut self,
        service: &mut StringService,
        units: Option<Vec<u16>>,
    ) -> Option<StringKey> {
        let units = units?;
        let handle = if let Some(&h) = self.held.get(&units) {
            h
        } else {
            // Three owners on a miss (the seal, the pool, the build's set):
            // two clones, none on a hit.
            let h = service.submit_wire(seal(units.clone())?);
            self.held.insert(units.clone(), h);
            h
        };
        self.used.insert(units);
        Some(StringKey::Wire(handle))
    }

    /// Keeps `units`' string through the next sweep (a menu's, held outside
    /// the view build).
    pub(super) fn keep(&mut self, units: Vec<u16>) {
        self.used.insert(units);
    }

    /// Releases every string the build since the last sweep did not use.
    pub(super) fn sweep(&mut self, service: &mut StringService) {
        let used = std::mem::take(&mut self.used);
        self.held.retain(|units, h| {
            let keep = used.contains(units);
            if !keep {
                service.release(*h);
            }
            keep
        });
    }
}
