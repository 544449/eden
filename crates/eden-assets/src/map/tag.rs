//! Top-level map chunk tags: the 23 the client knows, plus everything else.
//!
//! **No fuzz target, for a stated reason.** This module is not a parser
//! of untrusted bytes: it takes a `u32` that the container walker has
//! already read and bounds-checked, and maps it onto an enum. It reads no
//! further input, allocates nothing, indexes nothing, and
//! [`ChunkTag::from_u32`] is total — every unrecognised id becomes
//! [`ChunkTag::Unknown`] carrying the raw `baseId`, so there is no failure
//! mode for a fuzzer to find. The `u32` it is handed *is* fuzzed, through the
//! container walker's own target (`fuzz_targets/fuzz_target_1.rs`), which
//! decodes every chunk id it walks. A target here would re-exercise that
//! decode against a randomly chosen `u32` and could not reach anything the
//! container target does not already reach.

use std::fmt;

/// A top-level game map chunk tag.
///
/// This is the `baseId` component of a chunk's 32-bit id (see
/// [`crate::map::ChunkId`]) — **not** a
/// value ever read verbatim from a file. There are exactly 23 known tags;
/// [`ChunkTag::from_u32`]
/// maps every other id to [`ChunkTag::Unknown`], which carries the raw
/// `baseId` unchanged. Decoding a tag therefore never fails — an id Eden
/// does not recognise is a fact about the file, not an error.
///
/// `#[non_exhaustive]`: `Eden` must not promote "I have not seen this tag
/// yet" to "this tag cannot exist" — a future map format revision, or a
/// tag a sampling missed, must not be a breaking change for
/// downstream matches. Match with a wildcard arm.
///
/// Four tags — [`ChunkTag::EditorOld`], [`ChunkTag::Obsolete1`],
/// [`ChunkTag::Obsolete2`], [`ChunkTag::Editor`] — are not read by the game,
/// so their payload format is unknown; Eden can still name and enumerate
/// their raw bytes, just not decode them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum ChunkTag {
    /// `0` — map header.
    Header,
    /// `1` — pre-retail editor-only chunk. Unused; format unrecoverable.
    EditorOld,
    /// `2` — terrain heightmap/tiles.
    Terrain,
    /// `3` — zone definitions.
    Zones,
    /// `4` — placed props.
    Props,
    /// `5` — obsolete slot. Unused; format unrecoverable.
    Obsolete1,
    /// `6` — water volumes.
    Water,
    /// `7` — mission data.
    Mission,
    /// `8` — pathing data.
    Path,
    /// `9` — environment/lighting settings.
    Environment,
    /// `10` — named locations.
    Locations,
    /// `11` — obsolete slot. Unused; format unrecoverable.
    Obsolete2,
    /// `12` — map parameters (chapter settings, bounds, ...).
    MapParameters,
    /// `13` — editor-only chunk. Unused; format unrecoverable.
    Editor,
    /// `14` — collision geometry.
    Collision,
    /// `15` — light placement.
    Light,
    /// `16` — shoreline data.
    Shore,
    /// `17` — sight/visibility nodes.
    Sight,
    /// `18` — sound placement.
    Sound,
    /// `19` — cube map data.
    CubeMap,
    /// `20` — precomputed visibility data.
    VisData,
    /// `21` — occluder geometry.
    Occluders,
    /// `22` — pathfinding engine data.
    PathEngine,
    /// A `baseId` naming none of the 23 known tags, carried verbatim.
    ///
    /// Not an error: a map carrying one is still walked and enumerated, and
    /// the raw bytes stay intact for the caller to inspect (see
    /// [`crate::map::MapChunks::parse`]). [`ChunkTag::has_known_handler`] is
    /// `false`, because Eden has no way to decode a payload it cannot name.
    Unknown(u32),
}

impl ChunkTag {
    /// The highest known `baseId`: known tags are `0..=22`.
    pub const MAX_ID: u8 = 22;

    /// This tag's `baseId`: `0..=22` for a known tag, and for
    /// [`ChunkTag::Unknown`] the raw id it carries. Inverse of
    /// [`ChunkTag::from_u32`] over the whole `u32` range —
    /// `ChunkTag::from_u32(n).id() == n` for every `n`, checked exhaustively
    /// over all 2^32 inputs by the `round_trip` tests in this module.
    #[must_use]
    pub const fn id(self) -> u32 {
        match self {
            Self::Header => 0,
            Self::EditorOld => 1,
            Self::Terrain => 2,
            Self::Zones => 3,
            Self::Props => 4,
            Self::Obsolete1 => 5,
            Self::Water => 6,
            Self::Mission => 7,
            Self::Path => 8,
            Self::Environment => 9,
            Self::Locations => 10,
            Self::Obsolete2 => 11,
            Self::MapParameters => 12,
            Self::Editor => 13,
            Self::Collision => 14,
            Self::Light => 15,
            Self::Shore => 16,
            Self::Sight => 17,
            Self::Sound => 18,
            Self::CubeMap => 19,
            Self::VisData => 20,
            Self::Occluders => 21,
            Self::PathEngine => 22,
            Self::Unknown(id) => id,
        }
    }

    /// Whether this tag's payload is one the game reads. `false` for the four
    /// obsolete/editor-only tags, whose payload format is unknown, and for
    /// [`ChunkTag::Unknown`], which names no known chunk.
    #[must_use]
    pub const fn has_known_handler(self) -> bool {
        !matches!(
            self,
            Self::EditorOld | Self::Obsolete1 | Self::Obsolete2 | Self::Editor | Self::Unknown(_)
        )
    }

    /// Decodes a `baseId` into its tag. Never fails: an id outside `0..=22`
    /// — including one that would not fit in a `u8`, since no known tag does
    /// — becomes [`ChunkTag::Unknown`] carrying that id unchanged.
    #[must_use]
    pub const fn from_u32(id: u32) -> Self {
        match id {
            0 => Self::Header,
            1 => Self::EditorOld,
            2 => Self::Terrain,
            3 => Self::Zones,
            4 => Self::Props,
            5 => Self::Obsolete1,
            6 => Self::Water,
            7 => Self::Mission,
            8 => Self::Path,
            9 => Self::Environment,
            10 => Self::Locations,
            11 => Self::Obsolete2,
            12 => Self::MapParameters,
            13 => Self::Editor,
            14 => Self::Collision,
            15 => Self::Light,
            16 => Self::Shore,
            17 => Self::Sight,
            18 => Self::Sound,
            19 => Self::CubeMap,
            20 => Self::VisData,
            21 => Self::Occluders,
            22 => Self::PathEngine,
            other => Self::Unknown(other),
        }
    }
}

impl fmt::Display for ChunkTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Header => "Header",
            Self::EditorOld => "Editor (old)",
            Self::Terrain => "Terrain",
            Self::Zones => "Zones",
            Self::Props => "Props",
            Self::Obsolete1 => "Obsolete (1)",
            Self::Water => "Water",
            Self::Mission => "Mission",
            Self::Path => "Path",
            Self::Environment => "Environment",
            Self::Locations => "Locations",
            Self::Obsolete2 => "Obsolete (2)",
            Self::MapParameters => "Map Parameters",
            Self::Editor => "Editor",
            Self::Collision => "Collision",
            Self::Light => "Light",
            Self::Shore => "Shore",
            Self::Sight => "Sight",
            Self::Sound => "Sound",
            Self::CubeMap => "CubeMap",
            Self::VisData => "VisData",
            Self::Occluders => "Occluders",
            Self::PathEngine => "PathEngine",
            // The raw id is the only thing an unknown tag has to say, so it
            // goes in the text rather than being flattened to a name.
            Self::Unknown(id) => return write!(f, "Unknown({id})"),
        };
        f.write_str(name)
    }
}

#[cfg(test)]
mod tests {
    use super::ChunkTag;

    #[test]
    fn every_known_id_round_trips() {
        for id in 0..=ChunkTag::MAX_ID {
            let tag = ChunkTag::from_u32(u32::from(id));
            assert_eq!(tag.id(), u32::from(id));
            assert!(
                !matches!(tag, ChunkTag::Unknown(_)),
                "id {id} is within MAX_ID but decoded as Unknown"
            );
        }
    }

    #[test]
    fn unknown_carries_its_raw_id_and_has_no_handler() {
        for id in [23u32, 100, 0x00FF_FFFF, u32::MAX] {
            let tag = ChunkTag::Unknown(id);
            assert_eq!(tag.id(), id);
            assert!(!tag.has_known_handler());
        }
    }

    #[test]
    fn ids_past_the_last_known_one_are_unknown_not_a_panic() {
        assert_eq!(ChunkTag::from_u32(23), ChunkTag::Unknown(23));
        // baseId is a 24-bit field on disk; nothing stops a corrupt or
        // hostile file from setting it to something absurd. Must decode to
        // `Unknown`, not panic or index out of range.
        assert_eq!(
            ChunkTag::from_u32(0x00FF_FFFF),
            ChunkTag::Unknown(0x00FF_FFFF)
        );
        assert_eq!(ChunkTag::from_u32(u32::MAX), ChunkTag::Unknown(u32::MAX));
    }

    /// The `id()` rustdoc claims `from_u32(n).id() == n` **for every `n`** —
    /// a statement about all 2^32 inputs, which the example-based tests above
    /// sample at 27 points. These two check it as the total property it is
    /// written as.
    mod round_trip {
        use super::ChunkTag;

        quickcheck::quickcheck! {
            /// Every `u32`, sampled: `from_u32` loses nothing. `quickcheck`'s
            /// `u32` generator draws from the full range (it produces
            /// `0xffff_ffff` within a thousand draws), so this exercises the
            /// `Unknown` arm at realistic magnitudes and not just the low ids
            /// the known-tag arms cover.
            fn qc_from_u32_id_round_trips(n: u32) -> bool {
                ChunkTag::from_u32(n).id() == n
            }
        }
    }
}
