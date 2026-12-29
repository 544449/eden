//! Attribute prediction: the pending attribute changes.
//!
//! A raise or lower is applied to the agent's state at once and kept as a
//! pending change `{sequence, attribute, delta, points}` until `54 AttribAck`
//! retires it. The state is always **the server's values plus the pending
//! changes**:
//!
//! | event | here |
//! |---|---|
//! | `AttribInc` / `AttribDec` → the change applied | [`CharacterSheet::raise`] / `lower` → `push_attrib_mod` |
//! | an attribute update: the server's ranks, then each pending change of that attribute | [`CharacterSheet::serve_attrib`] → [`AttribMods::over_ranks`] |
//! | a points update: the server's points, then every pending change's | [`CharacterSheet::serve_points`] → [`AttribMods::over_points`] |
//! | the ack: the oldest change, if it has the sequence, taken back out | [`CharacterSheet::attrib_ack`] |
//! | the attribute list: every change taken back out and dropped, then the list | [`CharacterSheet::serve_attribs`] |
//! | init / agent unreport: a new state / the state freed | [`CharacterSheet::serve_init`] / [`CharacterSheet::attrib_unreport`] |
//!
//! So between the click and the ack the window shows the raised rank and the
//! spent points. A `56`–`59` arriving before the ack shows the server's values
//! with the change on top until the ack takes it out; an ack before them takes
//! it out of the old values. Either way the sheet ends at the server's values.
//!
//! Clamps: applying a change and the two re-derivations shrink a change that
//! would take a bought rank or the free points below 0 (the change itself is
//! rewritten); taking a change out clamps each value at 0.

use std::collections::VecDeque;

use super::CharacterSheet;

/// OURS: the most changes kept pending without an ack (in the game only the
/// points bound it, and inc/dec pairs against a server that never acks would
/// grow the list). Past it the oldest is dropped, its effect kept and its
/// sequence not reused.
pub const MAX_PENDING: usize = 256;

/// One pending change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttribMod {
    /// The sequence `CtoS 14` / `15` carried.
    pub sequence: u32,
    /// The attribute id.
    pub attribute: u8,
    /// The bought rank's change (`+1` / `-1`, shrunk by a clamp).
    pub delta: i32,
    /// The free points' change (`-pointsInc` / `+pointsDec`).
    pub points: i32,
}

/// One agent's pending changes and sequences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttribMods {
    pending: VecDeque<AttribMod>,
    /// Freed sequences; the last freed is reused first.
    free: Vec<u32>,
    /// The next sequence never used.
    next: u32,
}

impl AttribMods {
    /// The pending changes, oldest first.
    pub fn pending(&self) -> impl Iterator<Item = &AttribMod> {
        self.pending.iter()
    }

    /// The next sequence: the free list's last, else the counter
    /// (post-incremented).
    fn take_sequence(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            let n = self.next;
            self.next = n.wrapping_add(1);
            n
        })
    }

    fn push(&mut self, m: AttribMod) {
        if self.pending.len() >= MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(m);
    }

    /// The rank re-derivation: the server's `rank` / `effective` for
    /// `attribute`, then each pending change of it in order (a change that would
    /// take the rank below 0 shrinks to `-rank`).
    #[must_use]
    pub fn over_ranks(&mut self, attribute: u8, rank: u32, effective: u32) -> (u32, u32) {
        let (mut base, mut eff) = (i64::from(rank), i64::from(effective));
        for m in self.pending.iter_mut().filter(|m| m.attribute == attribute) {
            let mut next = base.saturating_add(i64::from(m.delta));
            if m.delta < 0 && next < 0 {
                m.delta = clamp_i32(base.saturating_neg());
                next = 0;
            }
            base = next;
            eff = eff.saturating_add(i64::from(m.delta));
        }
        (clamp_u32(base), clamp_u32(eff))
    }

    /// The free-points re-derivation: the server's `points`, then every pending
    /// change's (one that would go below 0 shrinks).
    #[must_use]
    pub fn over_points(&mut self, points: u32) -> u32 {
        let mut avail = i64::from(points);
        for m in &mut self.pending {
            let mut next = avail.saturating_add(i64::from(m.points));
            if m.points < 0 && next < 0 {
                m.points = clamp_i32(avail.saturating_neg());
                next = 0;
            }
            avail = next;
        }
        clamp_u32(avail)
    }
}

impl CharacterSheet {
    /// `AttribInc` / `AttribDec`: the change, clamped, onto the sheet and kept
    /// pending; returns its sequence.
    pub(super) fn push_attrib_mod(&mut self, attribute: u8, delta: i32, points: i64) -> u32 {
        let sequence = self.attrib_mods.take_sequence();
        let base = i64::from(self.level(attribute));
        let eff = i64::from(self.effective(attribute));
        let mut m = AttribMod {
            sequence,
            attribute,
            delta,
            points: clamp_i32(points),
        };
        if m.delta < 0 && base.saturating_add(i64::from(m.delta)) < 0 {
            m.delta = clamp_i32(base.saturating_neg());
        }
        if let Some(avail) = self.served_avail {
            let avail = i64::from(avail);
            if m.points < 0 && avail.saturating_add(i64::from(m.points)) < 0 {
                m.points = clamp_i32(avail.saturating_neg());
            }
            self.served_avail = Some(clamp_u32(avail.saturating_add(i64::from(m.points))));
        }
        let d = i64::from(m.delta);
        self.set_ranks(
            attribute,
            clamp_u32(base.saturating_add(d)),
            clamp_u32(eff.saturating_add(d)),
        );
        self.attrib_mods.push(m);
        sequence
    }

    /// One change taken back out (on the ack, or when the list arrives): each
    /// value less the change, clamped at 0.
    fn undo_attrib_mod(&mut self, m: AttribMod) {
        let d = i64::from(m.delta);
        let base = i64::from(self.level(m.attribute)).saturating_sub(d);
        let eff = i64::from(self.effective(m.attribute)).saturating_sub(d);
        self.set_ranks(m.attribute, clamp_u32(base), clamp_u32(eff));
        if let Some(avail) = self.served_avail {
            self.served_avail = Some(clamp_u32(
                i64::from(avail).saturating_sub(i64::from(m.points)),
            ));
        }
    }

    /// `54 AttribAck {agent, sequence}`: the oldest pending change, when it has
    /// `sequence`, taken back out and its sequence freed. `false` (nothing
    /// changed) otherwise.
    pub fn attrib_ack(&mut self, sequence: u32) -> bool {
        if self.attrib_mods.pending.front().map(|m| m.sequence) != Some(sequence) {
            return false;
        }
        let Some(m) = self.attrib_mods.pending.pop_front() else {
            return false;
        };
        self.undo_attrib_mod(m);
        self.attrib_mods.free.push(sequence);
        true
    }

    /// The first step of a new attribute list: every pending change, oldest
    /// first, taken back out and its sequence freed.
    pub(super) fn drop_attrib_mods(&mut self) {
        while let Some(m) = self.attrib_mods.pending.pop_front() {
            self.undo_attrib_mod(m);
            self.attrib_mods.free.push(m.sequence);
        }
    }

    /// `248 UnreportAgent`: the agent's state, its pending changes and sequences
    /// with it, is freed; the next `55` starts a new one. The values the sheet
    /// shows stay until then (**OURS**: the game has no attributes for the agent
    /// meanwhile).
    pub fn attrib_unreport(&mut self) {
        self.attrib_mods = AttribMods::default();
    }
}

fn clamp_u32(v: i64) -> u32 {
    u32::try_from(v.max(0)).unwrap_or(u32::MAX)
}

fn clamp_i32(v: i64) -> i32 {
    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests;
