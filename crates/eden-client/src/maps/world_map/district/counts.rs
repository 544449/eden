//! The district counts: how many
//! districts each language of a mission's territory has, asked of the
//! account server when a district list opens.
//!
//! | Rule |
//! |---|
//! | A record per `(mission, territory)`: 11 counts by language, a has-data flag, a request-pending flag, the time of the last answer |
//! | The status: no record 0; a record without data, or answered under 31 000 ms ago, 1; older 2 |
//! | The district count `(m, t, l)`: the record's `counts[l]` (needs a record and `l < 11`) |
//! | The update request `(m, t)`: makes the record if absent; sends only when none is pending and it has no data or its data is 31 000 ms old: `CtoA 11 {trans, gameType, territory, mission}`, connecting the account link first if it is down |
//! | The game type: over a 30-row table `{gameType, flag, kind}`, the first row with flag 1 and the zone's kind, else `0x11` |
//! | Play's `CtoA 41` game type: the same table with mission map 1 (flag 0) for kinds 2, 14, 18 (`play_game_type`)|
//! | The answer: `AtoC 26 ReportInstanceCount2 {trans, n × (index, count)}` sets `counts[index] = count` for `index < 11` on the transaction and finishes it; the 11 counts go into the record, which stops pending and takes the time |
//! | The trim drops records answered over 300 999 ms ago |
//!
//! **What a count is**: the number of
//! districts (instances) of the outpost per language — the drop list
//! lists "District 1" … "District n" from it. No player count or load level
//! is in the request, the answer or the record; nothing else Eden receives
//! carries one.
//!
//! Eden bounds the records ([`MAX_RECORDS`], OURS: the client's list is
//! unbounded but trimmed).

use super::LANGUAGES;

/// The status's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountStatus {
    /// 0: no record.
    None,
    /// 1: asked and not answered, or answered under [`FRESH_MS`] ago.
    Current,
    /// 2: answered [`FRESH_MS`] or more ago.
    Stale,
}

/// An answer this young is current.
pub const FRESH_MS: u64 = 31_000;
/// The trim drops answers older than this.
pub const TRIM_MS: u64 = 300_999;
/// Eden's bound on the records (OURS).
pub const MAX_RECORDS: usize = 64;
/// OURS: a query unanswered this long is dropped ([`DistrictCounts::lapse`]).
/// The client reconnects the account link before it asks and never drops
/// one; Eden's query can be refused (the link down) or lost, and the lists
/// would wait on it for the session.
pub const UNANSWERED_MS: u64 = 10_000;

/// One game-type row: a zone of `kind` entered as an outpost (`outpost`:
/// mission map 0) or not has game type `game`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GameTypeRow {
    game: u32,
    outpost: bool,
    kind: u32,
}

/// [`GameTypeRow`] in table order (the search takes the first match).
const fn row(game: u32, outpost: u8, kind: u32) -> GameTypeRow {
    GameTypeRow {
        game,
        outpost: outpost != 0,
        kind,
    }
}

/// The game-type rows, in table order.
const GAME_TYPES: [GameTypeRow; 30] = [
    row(5, 1, 1),
    row(5, 1, 0),
    row(5, 1, 6),
    row(5, 1, 7),
    row(5, 1, 15),
    row(15, 1, 19),
    row(0, 1, 13),
    row(3, 1, 5),
    row(3, 1, 8),
    row(3, 1, 9),
    row(3, 1, 10),
    row(3, 1, 11),
    row(3, 1, 13),
    row(2, 1, 4),
    row(7, 1, 12),
    row(16, 0, 20),
    row(6, 0, 16),
    row(6, 0, 1),
    row(6, 0, 0),
    row(6, 0, 6),
    row(6, 0, 7),
    row(4, 0, 5),
    row(4, 0, 8),
    row(4, 0, 9),
    row(4, 0, 11),
    row(1, 0, 2),
    row(1, 0, 14),
    row(1, 0, 18),
    row(10, 0, 3),
    row(8, 0, 12),
];

/// The game type of a zone no row names.
pub const GAME_TYPE_NONE: u32 = 0x11;

/// The game type of a zone of kind `kind` entered as `mission_map`
/// (the mission map): the first row whose
/// flag is `mission_map == 0` and whose kind is `kind`, else
/// [`GAME_TYPE_NONE`].
#[must_use]
pub fn game_type(mission_map: u32, kind: u32) -> u32 {
    let outpost = mission_map == crate::instance::OUTPOST;
    GAME_TYPES
        .iter()
        .find(|row| row.outpost == outpost && row.kind == kind)
        .map_or(GAME_TYPE_NONE, |row| row.game)
}

/// `CtoA 11`'s game type for a zone of kind `kind`.
#[must_use]
pub fn query_game_type(kind: u32) -> u32 {
    game_type(crate::instance::OUTPOST, kind)
}

/// `CtoA 41`'s game type for a Play into a zone of kind `kind`: mission map 1 for kinds 2, 14 and
/// 18, else 0 ([`crate::instance::account_join_map`]).
#[must_use]
pub fn play_game_type(kind: u32) -> u32 {
    game_type(crate::instance::account_join_map(kind), kind)
}

/// One count record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Record {
    mission: u32,
    territory: i32,
    counts: [u32; LANGUAGES],
    has_data: bool,
    pending: bool,
    answered_ms: u64,
    /// OURS: when the pending query was asked ([`UNANSWERED_MS`]).
    asked_ms: u64,
}

/// The records.
#[derive(Clone, Debug, Default)]
pub struct DistrictCounts {
    records: Vec<Record>,
}

/// An answered query: `AtoC 26`'s counts for the `CtoA 11` it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountReport {
    /// The mission asked.
    pub mission: u32,
    /// The territory asked.
    pub territory: i32,
    /// Districts by language.
    pub counts: [u32; LANGUAGES],
}

/// A query to send: `CtoA 11` for `(mission, territory)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountQuery {
    /// The mission.
    pub mission: u32,
    /// The territory.
    pub territory: i32,
}

impl DistrictCounts {
    fn record(&self, mission: u32, territory: i32) -> Option<&Record> {
        self.records
            .iter()
            .find(|r| r.mission == mission && r.territory == territory)
    }

    /// The status of `(m, t)`.
    #[must_use]
    pub fn status(&self, mission: u32, territory: i32, now_ms: u64) -> CountStatus {
        match self.record(mission, territory) {
            None => CountStatus::None,
            Some(r) if !r.has_data => CountStatus::Current,
            Some(r) if now_ms.saturating_sub(r.answered_ms) < FRESH_MS => CountStatus::Current,
            Some(_) => CountStatus::Stale,
        }
    }

    /// The district count of `(m, t, l)`; `None` where the
    /// client refuses (no record, `l ≥ 11`).
    #[must_use]
    pub fn count(&self, mission: u32, territory: i32, language: u32) -> Option<u32> {
        let r = self.record(mission, territory)?;
        r.counts.get(usize::try_from(language).ok()?).copied()
    }

    /// The update request for `(m, t)`: the query to send, if
    /// one goes out now.
    pub fn request(&mut self, mission: u32, territory: i32, now_ms: u64) -> Option<CountQuery> {
        let at = if let Some(i) = self
            .records
            .iter()
            .position(|r| r.mission == mission && r.territory == territory)
        {
            i
        } else {
            if self.records.len() >= MAX_RECORDS {
                self.records.remove(0);
            }
            self.records.push(Record {
                mission,
                territory,
                counts: [0; LANGUAGES],
                has_data: false,
                pending: false,
                answered_ms: 0,
                asked_ms: 0,
            });
            self.records.len().saturating_sub(1)
        };
        let r = self.records.get_mut(at)?;
        let due = !r.pending && (!r.has_data || now_ms.saturating_sub(r.answered_ms) >= FRESH_MS);
        if !due {
            return None;
        }
        r.pending = true;
        r.asked_ms = now_ms;
        Some(CountQuery { mission, territory })
    }

    /// OURS: the queries pending [`UNANSWERED_MS`] or more, `(m, t)` each,
    /// stop pending; a record without data goes, so the next open asks
    /// again. Never sends.
    pub fn lapse(&mut self, now_ms: u64) -> Vec<(u32, i32)> {
        let mut lapsed = Vec::new();
        for r in &mut self.records {
            if r.pending && now_ms.saturating_sub(r.asked_ms) >= UNANSWERED_MS {
                r.pending = false;
                lapsed.push((r.mission, r.territory));
            }
        }
        if !lapsed.is_empty() {
            self.records.retain(|r| r.has_data || r.pending);
        }
        lapsed
    }

    /// The answer: `true` when a record took it.
    pub fn report(
        &mut self,
        mission: u32,
        territory: i32,
        counts: [u32; LANGUAGES],
        now_ms: u64,
    ) -> bool {
        let Some(r) = self
            .records
            .iter_mut()
            .find(|r| r.mission == mission && r.territory == territory)
        else {
            return false;
        };
        r.counts = counts;
        r.has_data = true;
        r.pending = false;
        r.answered_ms = now_ms;
        true
    }

    /// The trim.
    pub fn trim(&mut self, now_ms: u64) {
        self.records
            .retain(|r| !r.has_data || now_ms.saturating_sub(r.answered_ms) <= TRIM_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::{GAME_TYPE_NONE, game_type};

    /// The first row of the zone's kind whose flag is "outpost" wins; a kind
    /// no row names is [`GAME_TYPE_NONE`].
    #[test]
    fn the_first_matching_row_names_the_game_type() {
        let outpost = crate::instance::OUTPOST;
        let entered = outpost.wrapping_add(1);
        assert_eq!(game_type(outpost, 13), 0, "the first kind-13 outpost row");
        assert_eq!(game_type(entered, 1), 6);
        assert_eq!(game_type(outpost, 1), 5);
        assert_eq!(game_type(entered, 20), 16);
        assert_eq!(
            game_type(outpost, 20),
            GAME_TYPE_NONE,
            "no outpost row of kind 20"
        );
        assert_eq!(game_type(entered, 99), GAME_TYPE_NONE);
    }
}
