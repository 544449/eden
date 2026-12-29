//! Per-build `StoC` opcode numbering: the build id a session is configured
//! with (the connect header's, the same one the auth header carries) selects
//! how wire opcodes map to [`super::table`]'s rows. **An unknown build is
//! refused, never defaulted** ([`UnknownBuild`]).
//!
//! # The canonical numbering
//!
//! [`RECV_TABLE`] and [`super::opcode::StocOpcode`] are numbered as build
//! 38833 numbers them, and every message this crate hands
//! out ([`super::Message::opcode`], the typed layer, the session) carries
//! that **canonical** opcode — the row, i.e. the message name — whatever the
//! wire said. Only the decoder's lookup and the encoder's opcode word use a
//! build's wire numbers.
//!
//! # The builds
//!
//! | Build | Numbering | Notes |
//! |---|---|---|
//! | 38833 | canonical | the client of 2026-08-13 |
//! | 38888 | canonical | every `StoC` table equal to 38833's |
//! | 38967 | canonical + one mission message | below |
//! | 38974 | as 38967 | the 2026-09-30 same-day hotfix: every message table equal |
//! | 39108 | as 38974 | the client of 2026-10-22 (file-service asset 391084): every message table equal, `MapData` seven fields, `CtoS 146` `0x740b` |
//! | 39112 | as 39108 | the client of 2026-10-23 (file-service asset 391093), a rebuild of 39108: every table equal |
//! | 39167 | as 39112 | the client of 2026-11-02 (file-service asset 391835): against 38833, `StoC` `+1 -0 ~1` (the new 404 `{u32}`; `MapData` seven fields; 81 rows renumbered 404..=486 → 405..=487), `CtoS` `+0 -0 ~1` (146 `0x740b`), `AtoC` / `CtoA` unchanged |
//!
//! **38967** (the live client of 2026-09-30) adds one mission receive message
//! **at 404** and moves every canonical `StoC` `404..=486` up by one (the
//! mission group's tail and all of the party group); `CtoS` is unchanged:
//!
//! - **the new message is 404, not 405.** 38967's 405 is 38833's
//!   `404 LaunchError`; the new 404 takes a `u32` (`0x404`), a set of mission
//!   flags. Eden calls it `MissionFlags`. [`MISSION_FLAGS`] is its canonical
//!   id, typed as `GameMessage::MissionFlags`.
//! - `MapData` (canonical 409, wire 410) **gained a seventh field**, a `u8`
//!   (`0x104`) after the six it had: its list is
//!   `0x50, 0x204, 0x104, 0x404, 0x104, 0x104, 0x104`.
//!
//! # `CtoS` splits at a different build ([`SendBuild`])
//!
//! "38888's tables equal 38833's" holds for `StoC` only. **One send row
//! changed in 38888**: `146 RequestPrefetchBatch`'s mask bound, `0x700b`
//! (112) → `0x740b` (116); 38967 and 38974 equal 38888 on every send row. So
//! [`ProtocolBuild`] (which groups 38833 with 38888) cannot carry it, and the
//! send side has its own key.
//!
//! [`RECV_TABLE`]: super::table::RECV_TABLE

use crate::game::opcode::{CtosOpcode, StocOpcode};
use crate::game::send_table::{SendFormat, find_send};
use crate::game::table::{Block, Format, MAX_OPCODE, RECV_TABLE, find_recv};

/// A build id whose numbering is not known. Carries the id only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("game protocol build {0} is not a known build; refusing to guess its opcode numbering")]
pub struct UnknownBuild(pub u32);

/// The `StoC` numbering a build uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ProtocolBuild {
    /// Builds 38833 and 38888: the canonical numbering.
    B38833,
    /// Builds 38967, 38974, 39108, 39112 and 39167: one new mission message at 404,
    /// canonical `404..=486` at `405..=487`, `MapData` with a seventh field.
    B38967,
}

/// The canonical id of 38967's new wire-404 message: outside the table's
/// `0..=486`, so it never collides with a canonical row.
pub const MISSION_FLAGS: u16 = 0x1000 | SHIFT_FROM;

/// 38967's new message, `{u32}`.
static NEW_404_ROW: Format =
    Format::client(MISSION_FLAGS, "MissionFlags", Block::Mission, 2, &[0x404]);

/// 38967's `MapData` (canonical 409): 38833's six fields plus a `u8`.
static MAP_DATA_SEVEN_FIELDS: Format = Format::client(
    MAP_DATA,
    "MapData",
    Block::Mission,
    8,
    &[0x50, 0x204, 0x104, 0x404, 0x104, 0x104, 0x104],
);

/// The client of 2026-08-13.
pub const BUILD_38833: u32 = 38833;
/// The client of 2026-09-01: every table equal to 38833's.
pub const BUILD_38888: u32 = 38888;
/// The client of 2026-09-30 (file-service asset 390281).
pub const BUILD_38967: u32 = 38967;
/// The 2026-09-30 same-day hotfix: every message table equal to 38967's
/// (module docs).
pub const BUILD_38974: u32 = 38974;
/// The client of 2026-10-22 (file-service asset 391084): every message table
/// equal to 38974's (module docs).
pub const BUILD_39108: u32 = 39108;
/// The client of 2026-10-23 (file-service asset 391093): a rebuild of 39108,
/// every message table equal (module docs).
pub const BUILD_39112: u32 = 39112;
/// The client of 2026-11-02 (file-service asset 391835): every message table
/// equal to 39112's (module docs).
pub const BUILD_39167: u32 = 39167;
/// The newest build whose tables are known here. An executable older than it is
/// a stale client the server refuses at its version gate; a newer one has
/// unknown tables ([`ProtocolBuild::from_build_id`]). The live path refuses
/// both before any dial (`eden-cli` `ui_flow::live`).
pub const NEWEST_KNOWN_BUILD: u32 = BUILD_39167;

/// The first canonical opcode 38967 renumbers (`LaunchError`), and the last
/// table row.
const SHIFT_FROM: u16 = 404;
const LAST_ROW: u16 = MAX_OPCODE;
/// `MapData`, whose list 38967 changed.
const MAP_DATA: u16 = StocOpcode::MapData.code();

impl ProtocolBuild {
    /// The numbering for a configured build id.
    ///
    /// # Errors
    ///
    /// [`UnknownBuild`] for any build not in the module docs' table.
    pub const fn from_build_id(build_id: u32) -> Result<Self, UnknownBuild> {
        match build_id {
            BUILD_38833 | BUILD_38888 => Ok(Self::B38833),
            BUILD_38967 | BUILD_38974 | BUILD_39108 | BUILD_39112 | BUILD_39167 => Ok(Self::B38967),
            other => Err(UnknownBuild(other)),
        }
    }

    /// The table row a **wire** opcode decodes with, carrying the canonical
    /// opcode; `None` for an opcode this build does not register.
    #[must_use]
    pub fn recv(self, wire: u16) -> Option<&'static Format> {
        match self {
            Self::B38833 => find_recv(wire),
            Self::B38967 => match wire {
                w if w < SHIFT_FROM => find_recv(w),
                SHIFT_FROM => Some(&NEW_404_ROW),
                w if w <= LAST_ROW + 1 => self.format(w.saturating_sub(1)),
                _ => None,
            },
        }
    }

    /// The row a **canonical** opcode decodes and encodes with under this
    /// build (a build may change its descriptor list).
    #[must_use]
    pub fn format(self, canonical: u16) -> Option<&'static Format> {
        match (self, canonical) {
            (Self::B38967, MISSION_FLAGS) => Some(&NEW_404_ROW),
            (Self::B38967, MAP_DATA) => Some(&MAP_DATA_SEVEN_FIELDS),
            (_, c) => RECV_TABLE.get(usize::from(c)).filter(|f| f.is_registered()),
        }
    }

    /// The wire opcode for a canonical one; `None` if this build has no such
    /// message.
    #[must_use]
    pub fn wire(self, canonical: u16) -> Option<u16> {
        self.format(canonical)?;
        Some(match (self, canonical) {
            (Self::B38967, MISSION_FLAGS) => SHIFT_FROM,
            (Self::B38967, c) if c >= SHIFT_FROM => c.saturating_add(1),
            (Self::B38833 | Self::B38967, c) => c,
        })
    }
}

/// The `CtoS` send formats a build uses (module docs: not [`ProtocolBuild`]'s
/// split).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum SendBuild {
    /// Build 38833: [`crate::game::send_table::SEND_TABLE`] as generated.
    B38833,
    /// Builds 38888, 38967, 38974, 39108, 39112 and 39167: `146`'s mask bound
    /// is 116.
    B38888,
}

/// `CtoS 146` `GAME_CMSG_MISSION_REQUEST_PREFETCH_BATCH`, the send row
/// 38888 changed.
const PREFETCH_BATCH: u16 = CtosOpcode::RequestPrefetchBatch.code();

/// 38888's `146`: `u8[≤116]` (`0x740b`, then the array's data descriptor).
static PREFETCH_BATCH_38888: [u32; 2] = [0x740b, 0x006];

impl SendBuild {
    /// The send formats for a configured build id.
    ///
    /// # Errors
    ///
    /// [`UnknownBuild`] for any build whose send tables are not known.
    pub const fn from_build_id(build_id: u32) -> Result<Self, UnknownBuild> {
        match build_id {
            BUILD_38833 => Ok(Self::B38833),
            BUILD_38888 | BUILD_38967 | BUILD_38974 | BUILD_39108 | BUILD_39112 | BUILD_39167 => {
                Ok(Self::B38888)
            }
            other => Err(UnknownBuild(other)),
        }
    }

    /// A registered `CtoS` opcode's descriptors after `fmt[0]` under this
    /// build; `None` for a hole or past the table.
    #[must_use]
    pub fn format(self, opcode: u16) -> Option<&'static [u32]> {
        match (self, opcode) {
            (Self::B38888, PREFETCH_BATCH) => Some(&PREFETCH_BATCH_38888),
            _ => find_send(opcode).map(SendFormat::fields),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MISSION_FLAGS, PREFETCH_BATCH, ProtocolBuild, SendBuild, UnknownBuild};
    use crate::game::descriptor::{Descriptor, validate, wire_span};
    use crate::game::opcode::StocOpcode;
    use crate::game::send_table::MAX_SEND_OPCODE;
    use crate::game::table::{Format, RECV_TABLE};

    /// Only known builds resolve; everything else is an error naming it. The
    /// build ids are spelled as literals on purpose: this pins them.
    #[test]
    fn an_unknown_build_is_refused() {
        for (id, build) in [
            (38833, ProtocolBuild::B38833),
            (38888, ProtocolBuild::B38833),
            (38967, ProtocolBuild::B38967),
            (38974, ProtocolBuild::B38967),
            (39108, ProtocolBuild::B38967),
            (39112, ProtocolBuild::B38967),
            (39167, ProtocolBuild::B38967),
        ] {
            assert_eq!(ProtocolBuild::from_build_id(id), Ok(build), "{id}");
        }
        for id in [
            0,
            38589,
            38881,
            38966,
            38968,
            38975,
            39107,
            39109,
            39111,
            39113,
            39166,
            39168,
            u32::MAX,
        ] {
            assert_eq!(ProtocolBuild::from_build_id(id), Err(UnknownBuild(id)));
        }
        // The two added rows' counts agree with their lists.
        for row in [&super::NEW_404_ROW, &super::MAP_DATA_SEVEN_FIELDS] {
            assert_eq!(usize::from(row.fmt_count()), row.fields().len() + 1);
        }
    }

    /// 38967 by name: the messages the session sequences on sit one higher
    /// from 404, the lower blocks do not move, and wire -> row -> wire is the
    /// identity over every registered wire opcode of both builds.
    #[test]
    fn the_38967_numbering_moves_404_and_up_by_one() {
        let b = ProtocolBuild::B38967;
        for (op, wire) in [
            (StocOpcode::Create, 32),
            (StocOpcode::ChapterMask, 380),
            (StocOpcode::EnterWorld, 398),
            (StocOpcode::LoadMap, 406),
            (StocOpcode::MapData, 410),
            (StocOpcode::Redirect, 422),
            (StocOpcode::StartLocation, 428),
        ] {
            assert_eq!(b.wire(op.code()), Some(wire), "{op:?}");
            let row = b.recv(wire).expect("registered");
            assert_eq!(
                (row.opcode, row.name()),
                (op.code(), format!("{op:?}").as_str())
            );
        }
        assert_eq!(b.recv(404).map(|f| f.opcode), Some(MISSION_FLAGS));
        assert_eq!(b.recv(405).map(Format::name), Some("LaunchError"));
        assert_eq!(b.recv(487).map(|f| f.opcode), Some(486));
        assert!(b.recv(488).is_none());
        assert_eq!(b.format(super::MAP_DATA).map(|f| f.fields().len()), Some(7));
        assert_eq!(
            ProtocolBuild::B38833
                .format(super::MAP_DATA)
                .map(|f| f.fields().len()),
            Some(6)
        );
        for build in [ProtocolBuild::B38833, b] {
            for wire in 0..=600u16 {
                if let Some(row) = build.recv(wire) {
                    assert_eq!(build.wire(row.opcode), Some(wire), "{build:?} {wire}");
                }
            }
        }
        let registered = RECV_TABLE.iter().filter(|f| f.is_registered()).count();
        let in_38967 = (0..=600u16).filter(|&w| b.recv(w).is_some()).count();
        assert_eq!(in_38967, registered + 1, "one new message");
    }

    /// `CtoS 146`'s mask bound is 112 in 38833 and 116 from 38888 on, every
    /// other send row is equal across the two, and 38888 is NOT grouped with
    /// 38833 here (it is for `StoC`). Build ids spelled as literals: pins.
    #[test]
    fn the_ctos_146_bound_is_112_in_38833_and_116_from_38888() {
        for (id, build) in [
            (38833, SendBuild::B38833),
            (38888, SendBuild::B38888),
            (38967, SendBuild::B38888),
            (38974, SendBuild::B38888),
            (39108, SendBuild::B38888),
            (39112, SendBuild::B38888),
            (39167, SendBuild::B38888),
        ] {
            assert_eq!(SendBuild::from_build_id(id), Ok(build), "{id}");
        }
        for id in [
            0, 38589, 38881, 38975, 39107, 39109, 39111, 39113, 39166, 39168,
        ] {
            assert_eq!(SendBuild::from_build_id(id), Err(UnknownBuild(id)));
        }
        let bound = |build: SendBuild| {
            build
                .format(PREFETCH_BATCH)
                .and_then(|fields| fields.first().copied())
                .map(|header| Descriptor::new(header).param())
        };
        assert_eq!(bound(SendBuild::B38833), Some(112));
        assert_eq!(bound(SendBuild::B38888), Some(116));
        // 120-byte records: `2 + 2 + 116` at the new bound.
        let list = SendBuild::B38888.format(PREFETCH_BATCH).expect("146");
        validate(list).expect("valid");
        assert_eq!(wire_span(list).expect("sized").max, 120);
        for opcode in (0..=MAX_SEND_OPCODE).filter(|&op| op != PREFETCH_BATCH) {
            assert_eq!(
                SendBuild::B38833.format(opcode),
                SendBuild::B38888.format(opcode),
                "CtoS {opcode}"
            );
        }
    }
}
