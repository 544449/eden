//! **Visibility tracks**: which submodels a model's animation state hides.
//!
//! A model can carry several states in one file — an open and a closed door,
//! a lit and an unlit brazier — as separate submodels, and hide all but one
//! with *visibility tracks*. Drawing every submodel draws every state at once,
//! which shows as z-fighting.
//!
//! # The two halves, paired by index
//!
//! * **Timing**, on the skeleton: `0x0FA1`'s `hdr+0x38` table
//!   ([`crate::model::Skeleton::vis_track_bytes`]), [`VisTracks`]. Each
//!   record is `{u32 gate, u32 key_count, u32 parity, i32 keys[key_count]}`.
//! * **Objects**, on the geometry: `0x0FA0`'s `hdr+0x48` lists, [`VisObjectLists`].
//!   Each list is `{u32 count, {u32 kind, u32 index}[count]}`; list `i` is what
//!   track `i` shows and hides.
//!
//! # The evaluation — [`evaluate`]
//!
//! The client's visibility-track animation:
//!
//! 1. A 32-bit latch starts all ones: everything is shown at build.
//! 2. Track `i` (its bit `1 << i`, none from 32 on) shows when the latch bit
//!    of its gate (`gate & 31`) is set, it has keys, and the parity of its
//!    key index at `t` differs from its own parity bit.
//! 3. A track that shows with its bit clear sets the bit and shows its
//!    objects; one that hides with its bit set clears it and hides them.
//! 4. The key index at `t` is the last key at or before `t`, clamped to the
//!    keys, with no wrap.
//!
//! # The default state
//!
//! A prop's animation state is set by the server;
//! Eden takes the **first** sequence until a handler for that message exists.
//! [`default_state`] is that: sequence index 0, evaluated at the time the
//! instance model's sequence set starts a sequence at, its `start`. A sequence
//! whose keys live in another animation file (`file != 0`, on which the
//! visibility-track animation switches skeletons) is reported
//! [`DefaultState::OtherFile`] and hides nothing, because Eden does not load
//! that file.
//!
//! # Which submodel an index names
//!
//! Kinds `0` and `5` name a **submodel index**, and submodel `i` is **geoset
//! `i`** of the `0x0FA0` array while `i` is below the geoset count:
//! The model build makes one material per component, walking the geoset records
//! in file order, then clouds, cloths, lightnings and streaks. Kind `4` adds a
//! base past the geosets and clouds, so it names a **cloth**. Kinds `1`/`2`/`3`
//! are a light, a particle cloud and an emitter.
//!
//! # Parser questions
//!
//! * **Minimum valid input:** empty tables, which is every model without tracks.
//! * **Maximum allocation:** one `VisTrack` (16 bytes plus a borrowed slice)
//!   per 12 input bytes, and one [`VisObject`] per 8; both counts are bounded
//!   against the bytes present before anything is sized.
//! * **Truncation / invalid offset:** [`VisError`]. There are no offsets; a
//!   count that overruns is a truncation. There is no version field.

use std::collections::BTreeSet;

use eden_core::{Cursor, CursorError};

use crate::model::{GeometryChunkError, SkeletonError, locate_geoset_array};

/// Bytes of a track's fixed head.
pub const VIS_TRACK_HEAD_LEN: usize = 12;

/// Bytes of one object record.
pub const VIS_OBJECT_LEN: usize = 8;

/// One visibility track: its gate, its parity and its key times.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VisTrack<'a> {
    /// Bit index (`& 31`) into the latch that must be set for this track to
    /// show at all. A track that names itself is unconditional.
    pub gate: u32,
    /// `0` or `1` in retail: which alternating key segment is the visible one.
    pub parity: u32,
    key_count: usize,
    keys: &'a [u8],
}

impl VisTrack<'_> {
    /// How many key times the track has.
    #[must_use]
    pub fn key_count(&self) -> usize {
        self.key_count
    }

    /// Key time `i`, in the model's animation ticks.
    #[must_use]
    pub fn key(&self, i: usize) -> Option<i32> {
        let at = i.checked_mul(4)?;
        let bytes: [u8; 4] = self.keys.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(i32::from_le_bytes(bytes))
    }

    /// The client's key search: the last key `<= t`,
    /// clamped to `[0, key_count - 1]`; `None` without keys.
    #[must_use]
    pub fn key_index(&self, t: i32) -> Option<usize> {
        let count = self.key_count();
        let last = count.checked_sub(1)?;
        if self.key(last).is_some_and(|k| t >= k) {
            return Some(last);
        }
        let (mut lo, mut hi) = (0usize, last);
        while hi.saturating_sub(lo) > 1 {
            let mid = lo.saturating_add(hi.saturating_sub(lo).checked_div(2).unwrap_or(0));
            if self.key(mid).is_some_and(|k| t < k) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Some(lo)
    }
}

/// A skeleton's visibility tracks, decoded.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct VisTracks<'a> {
    /// In file order; track `i` drives object list `i`.
    pub tracks: Vec<VisTrack<'a>>,
}

impl<'a> VisTracks<'a> {
    /// Decodes `count` records from `bytes`
    /// ([`crate::model::Skeleton::vis_track_bytes`] and
    /// [`crate::model::Skeleton::vis_track_count`]).
    ///
    /// # Errors
    ///
    /// [`VisError::Cursor`] when a record runs past `bytes`.
    pub fn parse(bytes: &'a [u8], count: u32) -> Result<Self, VisError> {
        let mut cur = Cursor::new(bytes);
        let n = usize::try_from(count).map_err(|_| VisError::SizeOverflow)?;
        let mut tracks = Vec::with_capacity(cur.bounded_count(n, VIS_TRACK_HEAD_LEN)?);
        for _ in 0..n {
            let gate = cur.u32_le()?;
            let key_count = cur.u32_le()?;
            let parity = cur.u32_le()?;
            let key_count = usize::try_from(key_count).map_err(|_| VisError::SizeOverflow)?;
            let len = key_count.checked_mul(4).ok_or(VisError::SizeOverflow)?;
            let keys = cur.take(len)?;
            tracks.push(VisTrack {
                gate,
                parity,
                key_count,
                keys,
            });
        }
        Ok(Self { tracks })
    }

    /// The same records read in place, without collecting them (a per-frame
    /// step, [`VisLatch::step_each`]). Stops at the first record that runs
    /// past `bytes`, where [`Self::parse`] fails.
    pub fn each(bytes: &'a [u8], count: u32) -> impl Iterator<Item = VisTrack<'a>> {
        let mut cur = Cursor::new(bytes);
        (0..count).map_while(move |_| {
            let gate = cur.u32_le().ok()?;
            let key_count = usize::try_from(cur.u32_le().ok()?).ok()?;
            let parity = cur.u32_le().ok()?;
            let keys = cur.take(key_count.checked_mul(4)?).ok()?;
            Some(VisTrack {
                gate,
                parity,
                key_count,
                keys,
            })
        })
    }
}

/// What an object record names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VisObjectKind {
    /// Kinds `0` and `5`: a submodel — geoset `index` while it is below the
    /// geoset count (see the module docs).
    Submodel,
    /// Kind `4`: a cloth submodel.
    Cloth,
    /// Kind `1`: a model light.
    Light,
    /// Kind `2`: a particle cloud's enable flag.
    Cloud,
    /// Kind `3`: an emitter's enable flag.
    Emitter,
    /// Any other value: the client aborts.
    Unknown(u32),
}

impl VisObjectKind {
    /// Decodes the raw `kind` word.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        match raw {
            0 | 5 => Self::Submodel,
            1 => Self::Light,
            2 => Self::Cloud,
            3 => Self::Emitter,
            4 => Self::Cloth,
            other => Self::Unknown(other),
        }
    }
}

/// One object a track shows and hides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VisObject {
    /// The raw `kind` word.
    pub raw_kind: u32,
    /// The index within that kind's table.
    pub index: u32,
}

impl VisObject {
    /// [`VisObjectKind::from_raw`] of [`VisObject::raw_kind`].
    #[must_use]
    pub const fn kind(&self) -> VisObjectKind {
        VisObjectKind::from_raw(self.raw_kind)
    }
}

/// A geometry chunk's object lists, one per visibility track.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct VisObjectLists {
    /// In file order.
    pub lists: Vec<Vec<VisObject>>,
}

impl VisObjectLists {
    /// Decodes the `hdr+0x48` lists out of a whole `0x0FA0` chunk.
    ///
    /// Walks the geoset array, then the two sections the client reads
    /// between it and the lists: the collision geosets
    /// (`hdr+0x4C` records of `u32 a, u32 b` then `(a + 6b) * 2` bytes,
    /// read by the client) and the streaks (`hdr+0x31` records of `0x10` and
    /// `hdr+0x32` of `0x54`, present only when `hdr+0x31 != 0`).
    ///
    /// # Errors
    ///
    /// [`VisError::Geometry`] if the geoset array cannot be located or walked,
    /// [`VisError::Cursor`] on any truncation after it, and
    /// [`VisError::Malformed`] where the client itself fails the load.
    pub fn from_geometry(chunk: &[u8], texture_name_count: u32) -> Result<Self, VisError> {
        let header = Cursor::new(chunk);
        let count = header.at(0x48)?.u32_le()?;
        if count == 0 {
            return Ok(Self::default());
        }
        let collision = header.at(0x4C)?.u16_le()?;
        let streak_heads = header.at(0x31)?.u8()?;
        let streak_bodies = header.at(0x32)?.u8()?;

        let array = locate_geoset_array(chunk, texture_name_count)?;
        let mut walk = array
            .geosets()
            .map_err(|_| VisError::Malformed("geoset count"))?;
        for geoset in walk.by_ref() {
            geoset.map_err(|_| VisError::Malformed("a geoset record"))?;
        }
        let tail = array
            .offset()
            .checked_add(walk.consumed_bytes())
            .ok_or(VisError::SizeOverflow)?;
        let mut cur = header.at(tail)?;

        for _ in 0..collision {
            let a = cur.u32_le()?;
            let b = cur.u32_le()?;
            if a == 0 || b == 0 {
                return Err(VisError::Malformed("a collision record with a zero count"));
            }
            let len = u64::from(a)
                .checked_add(u64::from(b).checked_mul(6).ok_or(VisError::SizeOverflow)?)
                .and_then(|n| n.checked_mul(2))
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(VisError::SizeOverflow)?;
            cur.skip(len)?;
        }
        if streak_heads != 0 {
            if streak_bodies == 0 {
                return Err(VisError::Malformed("streaks with no body records"));
            }
            let len = usize::from(streak_heads)
                .checked_mul(0x10)
                .and_then(|a| a.checked_add(usize::from(streak_bodies).checked_mul(0x54)?))
                .ok_or(VisError::SizeOverflow)?;
            cur.skip(len)?;
        }
        Self::parse(&mut cur, count)
    }

    /// Decodes `count` lists at the cursor.
    ///
    /// # Errors
    ///
    /// [`VisError::Cursor`] on truncation.
    pub fn parse(cur: &mut Cursor<'_>, count: u32) -> Result<Self, VisError> {
        let n = usize::try_from(count).map_err(|_| VisError::SizeOverflow)?;
        let mut lists = Vec::with_capacity(cur.bounded_count(n, 4)?);
        for _ in 0..n {
            let objects = usize::try_from(cur.u32_le()?).map_err(|_| VisError::SizeOverflow)?;
            let mut list = Vec::with_capacity(cur.bounded_count(objects, VIS_OBJECT_LEN)?);
            for _ in 0..objects {
                let raw_kind = cur.u32_le()?;
                let index = cur.u32_le()?;
                list.push(VisObject { raw_kind, index });
            }
            lists.push(list);
        }
        Ok(Self { lists })
    }
}

/// What one evaluation hides, starting from the build state (everything shown).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Hidden {
    /// Kind `0`/`5` indices: geoset `i` while `i` is below the geoset count.
    pub submodels: BTreeSet<u32>,
    /// Kind `4` indices, into the model's cloths.
    pub cloths: BTreeSet<u32>,
    /// Kinds `1`/`2`/`3` hidden, counted: lights, clouds and emitters.
    pub other: usize,
    /// Tracks with no object list to apply (the geometry declared fewer lists
    /// than the skeleton declared tracks).
    pub unlisted_tracks: usize,
}

/// The visibility-track animation's latch (the instance model state), kept across frames:
/// bit `i` set while track `i` shows its objects. Built all ones, every
/// object shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VisLatch(u32);

impl Default for VisLatch {
    fn default() -> Self {
        Self(u32::MAX)
    }
}

impl VisLatch {
    /// Whether track `i` shows its objects now (its latch bit;
    /// from track 32 on, always).
    #[must_use]
    pub fn shows(&self, i: usize) -> bool {
        u32::try_from(i)
            .ok()
            .and_then(|i| 1u32.checked_shl(i))
            .is_none_or(|bit| self.0 & bit != 0)
    }

    /// One the visibility-track animation pass at time `t` (see the module docs):
    /// `edge(i, shown)` for each track `i` that shows (the track show)
    /// or hides (the track hide) its object list.
    pub fn step(&mut self, tracks: &VisTracks<'_>, t: i32, edge: impl FnMut(usize, bool)) {
        self.step_each(tracks.tracks.iter().copied(), t, edge);
    }

    /// [`Self::step`] over tracks read in place ([`VisTracks::each`]).
    pub fn step_each<'t>(
        &mut self,
        tracks: impl IntoIterator<Item = VisTrack<'t>>,
        t: i32,
        mut edge: impl FnMut(usize, bool),
    ) {
        for (i, track) in tracks.into_iter().enumerate() {
            // `bit <<= 1` in a u32: zero from track 32 on, so those never hide.
            let bit = u32::try_from(i)
                .ok()
                .and_then(|i| 1u32.checked_shl(i))
                .unwrap_or(0);
            let gated = self.0 & (1u32 << (track.gate & 31)) != 0;
            let show = gated
                && track
                    .key_index(t)
                    .is_some_and(|k| u32::from(k & 1 == 1) != track.parity);
            if show {
                if self.0 & bit == 0 {
                    self.0 |= bit;
                    edge(i, true);
                }
            } else if self.0 & bit != 0 {
                self.0 &= !bit;
                edge(i, false);
            }
        }
    }
}

/// The first evaluation of `tracks` at time `t`, from the all-shown build state.
///
/// Only falling edges can happen on it — the latch starts at all ones — so this
/// is exactly the set the client hides the first time the visibility-track animation runs.
#[must_use]
pub fn evaluate(tracks: &VisTracks<'_>, lists: &VisObjectLists, t: i32) -> Hidden {
    let mut hidden = Hidden::default();
    VisLatch::default().step(tracks, t, |i, shown| {
        if shown {
            return;
        }
        match lists.lists.get(i) {
            Some(list) => {
                for object in list {
                    match object.kind() {
                        VisObjectKind::Submodel => {
                            hidden.submodels.insert(object.index);
                        }
                        VisObjectKind::Cloth => {
                            hidden.cloths.insert(object.index);
                        }
                        _ => hidden.other = hidden.other.saturating_add(1),
                    }
                }
            }
            None => hidden.unlisted_tracks = hidden.unlisted_tracks.saturating_add(1),
        }
    });
    hidden
}

/// The default state of a model: its first sequence, at its start.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DefaultState {
    /// The model authors no visibility tracks; nothing is hidden.
    NoTracks,
    /// Sequence 0's keys live in another animation file, which Eden does not
    /// load (`Sequence::animation_file`); nothing is hidden.
    OtherFile {
        /// The 1-based additional-animation file sequence 0 names.
        file: u8,
    },
    /// Evaluated.
    Evaluated(Hidden),
}

impl DefaultState {
    /// The submodel (geoset) indices hidden, empty unless evaluated.
    #[must_use]
    pub fn hidden_submodels(&self) -> BTreeSet<u32> {
        match self {
            Self::Evaluated(hidden) => hidden.submodels.clone(),
            Self::NoTracks | Self::OtherFile { .. } => BTreeSet::new(),
        }
    }
}

/// [`evaluate`] under the default state (see the module docs).
///
/// `skeleton` is the model's whole `0x0FA1` chunk, `geometry` its whole
/// `0x0FA0` chunk and `texture_name_count` the `0x0FA5` table's declared count
/// (the same value [`crate::material::MaterialSection::parse`] takes).
///
/// # Errors
///
/// Any [`VisError`] — the skeleton, the geoset walk, or either table.
pub fn default_state(
    skeleton: &[u8],
    geometry: &[u8],
    texture_name_count: u32,
) -> Result<DefaultState, VisError> {
    let skeleton = crate::model::Skeleton::parse(skeleton)?;
    if skeleton.vis_track_count() == 0 {
        return Ok(DefaultState::NoTracks);
    }
    let first = skeleton
        .sequence(0)
        .ok_or(VisError::Malformed("sequence 0 is not reachable"))?;
    if !first.is_local() {
        return Ok(DefaultState::OtherFile {
            file: first.animation_file(),
        });
    }
    let tracks = VisTracks::parse(skeleton.vis_track_bytes(), skeleton.vis_track_count())?;
    let lists = VisObjectLists::from_geometry(geometry, texture_name_count)?;
    let t = first.start();
    Ok(DefaultState::Evaluated(evaluate(&tracks, &lists, t)))
}

/// Why visibility tracks could not be read.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VisError {
    /// A read ran past the end of the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The skeleton chunk did not parse.
    #[error(transparent)]
    Skeleton(#[from] SkeletonError),
    /// The geometry chunk's geoset array could not be located.
    #[error(transparent)]
    Geometry(#[from] GeometryChunkError),
    /// A structure the client itself rejects.
    #[error("malformed visibility data: {0}")]
    Malformed(&'static str),
    /// A size term overflowed on this target.
    #[error("a visibility-table size overflowed")]
    SizeOverflow,
}

#[cfg(test)]
mod tests {
    use super::{Hidden, VisObject, VisObjectKind, VisObjectLists, VisTracks, evaluate};

    /// One track record: gate, parity, keys.
    fn track(gate: u32, parity: u32, keys: &[i32]) -> Vec<u8> {
        let mut out = gate.to_le_bytes().to_vec();
        out.extend_from_slice(&u32::try_from(keys.len()).expect("few").to_le_bytes());
        out.extend_from_slice(&parity.to_le_bytes());
        for k in keys {
            out.extend_from_slice(&k.to_le_bytes());
        }
        out
    }

    fn submodels(indices: &[u32]) -> Vec<VisObject> {
        indices
            .iter()
            .map(|&index| VisObject { raw_kind: 0, index })
            .collect()
    }

    /// **`VisLatch::shows` reads the track's latch bit**: the phoenix shrine's
    /// tracks (28108: track 2, parity 1, keys `[0, 33333]`) show before 33333
    /// and hide from it; tracks from 32 on always show. Fails on the bit index
    /// off by one, or a high track read as hidden.
    #[test]
    fn the_latch_says_which_track_shows() {
        let mut bytes = track(31, 0, &[0, 33_333]);
        bytes.extend(track(31, 0, &[0, 33_333]));
        bytes.extend(track(31, 1, &[0, 33_333]));
        let tracks = VisTracks::parse(&bytes, 3).expect("parses");
        let mut latch = super::VisLatch::default();
        latch.step(&tracks, 0, |_, _| {});
        assert!(!latch.shows(0) && !latch.shows(1) && latch.shows(2));
        latch.step(&tracks, 33_333, |_, _| {});
        assert!(latch.shows(0) && latch.shows(1) && !latch.shows(2));
        assert!(latch.shows(40), "a track past 32 never hides");
    }

    /// Fails on a key search that is not "last key <= t" (before the first key
    /// it must be index 0; at a key it must be that key); parity inverted; the
    /// clamp dropped past the last key.
    #[test]
    fn the_key_search_is_last_key_at_or_before_t_clamped() {
        let bytes = track(0, 0, &[100, 200, 300]);
        let tracks = VisTracks::parse(&bytes, 1).expect("parses");
        let t = &tracks.tracks[0];
        assert_eq!(t.key_index(0), Some(0), "before the first key");
        assert_eq!(t.key_index(100), Some(0));
        assert_eq!(t.key_index(199), Some(0));
        assert_eq!(t.key_index(200), Some(1), "at a key, that key");
        assert_eq!(t.key_index(9_999), Some(2), "clamped at the last");
    }

    /// Fails on: Visibility read as `index & 1 == parity` instead of `!=` (rows
    /// swap); the hidden list applied to the wrong track; a track that shows
    /// hiding anyway.
    #[test]
    fn parity_picks_the_visible_segment_and_hides_the_other_state() {
        // Track 0 visible in segment 0 (parity 1: index 0 & 1 = 0 != 1), so the
        // closed door stays; track 1 visible in segment 1 (parity 0), so at
        // t = 0 it is in segment 0 and the open door hides.
        let mut bytes = track(0, 1, &[0, 1000]);
        bytes.extend(track(1, 0, &[0, 1000]));
        let tracks = VisTracks::parse(&bytes, 2).expect("parses");
        let lists = VisObjectLists {
            lists: vec![submodels(&[3]), submodels(&[4, 5])],
        };
        let hidden = evaluate(&tracks, &lists, 0);
        assert_eq!(hidden.submodels.into_iter().collect::<Vec<_>>(), vec![4, 5]);
        // At t = 1000 the segments swap.
        let hidden = evaluate(&tracks, &lists, 1000);
        assert_eq!(hidden.submodels.into_iter().collect::<Vec<_>>(), vec![3]);
    }

    /// Fails on the gate ignored (the child would show); the gate read after
    /// the parent's own update instead of the live latch (the order is the
    /// client's); a keyless track treated as visible.
    #[test]
    fn a_child_hides_with_its_parent_and_a_keyless_track_hides() {
        // Track 0 hides (parity 0, t in segment 0). Track 1 is gated on bit 0,
        // which track 0 just cleared, so it hides too although its own keys
        // say show. Track 2 has no keys: hidden.
        let mut bytes = track(0, 0, &[0, 10]);
        bytes.extend(track(0, 1, &[0, 10]));
        bytes.extend(track(2, 0, &[]));
        let tracks = VisTracks::parse(&bytes, 3).expect("parses");
        let lists = VisObjectLists {
            lists: vec![submodels(&[1]), submodels(&[2]), submodels(&[7])],
        };
        let hidden = evaluate(&tracks, &lists, 0);
        assert_eq!(
            hidden.submodels.into_iter().collect::<Vec<_>>(),
            vec![1, 2, 7]
        );
    }

    /// Fails on: Kind 5 not treated as a submodel; kind 4 treated as a geoset
    /// index (it is a cloth, past the geosets and clouds); lights counted as
    /// submodels.
    #[test]
    fn only_kinds_zero_and_five_name_geosets() {
        assert_eq!(VisObjectKind::from_raw(0), VisObjectKind::Submodel);
        assert_eq!(VisObjectKind::from_raw(5), VisObjectKind::Submodel);
        assert_eq!(VisObjectKind::from_raw(4), VisObjectKind::Cloth);
        let bytes = track(0, 0, &[0, 10]);
        let tracks = VisTracks::parse(&bytes, 1).expect("parses");
        let lists = VisObjectLists {
            lists: vec![vec![
                VisObject {
                    raw_kind: 5,
                    index: 2,
                },
                VisObject {
                    raw_kind: 4,
                    index: 2,
                },
                VisObject {
                    raw_kind: 1,
                    index: 0,
                },
            ]],
        };
        let hidden = evaluate(&tracks, &lists, 0);
        assert_eq!(
            hidden,
            Hidden {
                submodels: [2].into(),
                cloths: [2].into(),
                other: 1,
                unlisted_tracks: 0,
            }
        );
    }

    #[test]
    fn a_truncated_track_is_refused() {
        let mut bytes = track(0, 0, &[1, 2]);
        bytes.truncate(bytes.len() - 1);
        assert!(VisTracks::parse(&bytes, 1).is_err());
        assert_eq!(VisTracks::parse(&[], 0).expect("empty").tracks, []);
    }

    #[test]
    fn object_lists_parse_count_then_pairs() {
        let mut bytes = 2u32.to_le_bytes().to_vec();
        for w in [0u32, 3, 5, 9] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let mut cur = eden_core::Cursor::new(&bytes);
        let lists = VisObjectLists::parse(&mut cur, 2).expect("parses");
        assert_eq!(
            lists.lists,
            vec![
                vec![
                    VisObject {
                        raw_kind: 0,
                        index: 3
                    },
                    VisObject {
                        raw_kind: 5,
                        index: 9
                    }
                ],
                vec![]
            ]
        );
        assert!(cur.is_empty());
    }
}
