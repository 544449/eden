//! A model's director cameras: runtime chunk `0x0FA9` (4009), the download
//! form's `0x0BBE` (3006) carried verbatim (`super::bloat`).
//!
//! The pregame's Chapter 1 login camera is one of these: model 386737 carries
//! one camera, keyed over its sequence `0x300016bd` (`crate::pregame`'s
//! `SceneCamera`, [`crate::pregame::track_view`]).
//!
//! # Layout
//!
//! ```text
//! +0x00  u32 version, == 1
//! +0x04  u32 count
//! +0x08  count entries
//! ```
//!
//! and one entry:
//!
//! ```text
//! +0x00  u32 id                          what a caller asks for
//! +0x04  f32[3] position                 the defaults, used when a track
//! +0x10  f32[4] rotation                 has no keys
//! +0x20  f32 fov
//! +0x24  u32 n  position keys            linear
//! +0x28  u32 m  rotation keys            slerp
//! +0x2C  u32 k  fov keys                 linear
//! +0x30  n times, n f32[3]; m times, m f32[4]; k times, k f32
//! ```
//!
//! Every key time is stored in seconds and turned into ticks at load,
//! `(int)(t * 100000.0)`. The entry size is `0x30 + 16n + 20m + 8k`, and the
//! cursor must land on the chunk's end.
//!
//! # What is evaluated
//!
//! The position and the fov. The rotation is parsed past and its default kept
//! but not keyed: it has no visible effect
//! ([`crate::pregame::track_view`]).
//!
//! # Untrusted input
//!
//! - **Minimum valid input:** 8 bytes, version 1 and a count of 0.
//! - **Maximum allocation:** every count is checked against the bytes left
//!   ([`Cursor::bounded_count`]) before anything is allocated, so a camera
//!   costs at most its own bytes' worth of keys.
//! - **Truncation / unknown version / invalid offset:** a short read is
//!   [`DirectorCameraError::Cursor`], a version other than 1
//!   [`DirectorCameraError::Version`], and bytes left after the last entry
//!   [`DirectorCameraError::Trailing`]. There are no offsets.

use eden_core::{Cursor, CursorError};

/// The runtime chunk id.
pub const DIRECTOR_CAMERA_CHUNK_ID: u32 = 4009;

/// The only version accepted.
const VERSION: u32 = 1;

/// Bytes of an entry's fixed part.
const HEADER_LEN: usize = 0x30;

/// Key time to tick: `(int)(t * 100000.0)`.
const TICKS_PER_SECOND: f32 = 100_000.0;

/// Why the chunk will not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DirectorCameraError {
    /// The version word is not 1.
    #[error("director camera version {0}, expected 1")]
    Version(u32),
    /// Bytes left over after the last entry.
    #[error("{0} bytes left after the last director camera")]
    Trailing(usize),
    /// A short read.
    #[error(transparent)]
    Cursor(#[from] CursorError),
}

/// One camera.
#[derive(Clone, PartialEq, Debug)]
pub struct DirectorCamera {
    /// `+0x00`: what a caller asks for.
    pub id: u32,
    /// `+0x04`: the position without keys.
    pub position: [f32; 3],
    /// `+0x10`: the rotation without keys (`x, y, z, w` as stored).
    pub rotation: [f32; 4],
    /// `+0x20`: the fov without keys, radians.
    pub fov: f32,
    position_keys: Vec<(i32, [f32; 3])>,
    fov_keys: Vec<(i32, f32)>,
}

impl DirectorCamera {
    /// The position at `tick` (the model's sequence time, 1/100000 s): linear
    /// between the two keys around `tick` and held at either end.
    ///
    /// With one key, Eden returns it; with none, the default.
    #[must_use]
    #[expect(
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "segment's lo has lo + 1 < times.len() == position_keys.len()"
    )]
    pub fn position_at(&self, tick: i32) -> [f32; 3] {
        let times: Vec<i32> = self.position_keys.iter().map(|k| k.0).collect();
        match segment(&times, tick) {
            None => self.position_keys.first().map_or(self.position, |k| k.1),
            Some((lo, f)) => {
                let (a, b) = (self.position_keys[lo].1, self.position_keys[lo + 1].1);
                [
                    (b[0] - a[0]) * f + a[0],
                    (b[1] - a[1]) * f + a[1],
                    (b[2] - a[2]) * f + a[2],
                ]
            }
        }
    }

    /// The fov at `tick`, radians, linear as the position is.
    #[must_use]
    #[expect(
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "segment's lo has lo + 1 < times.len() == fov_keys.len()"
    )]
    pub fn fov_at(&self, tick: i32) -> f32 {
        let times: Vec<i32> = self.fov_keys.iter().map(|k| k.0).collect();
        match segment(&times, tick) {
            None => self.fov_keys.first().map_or(self.fov, |k| k.1),
            Some((lo, f)) => {
                let (a, b) = (self.fov_keys[lo].1, self.fov_keys[lo + 1].1);
                (b - a) * f + a
            }
        }
    }

    /// How many position keys the camera has.
    #[must_use]
    pub fn position_key_count(&self) -> usize {
        self.position_keys.len()
    }
}

/// The key pair around `tick` and the fraction between them, or `None`
/// below two keys: at or before the first key `(0, 0)`; at or past the last
/// `(n - 2, 1)`; else the binary search for `times[lo] <= tick < times[lo + 1]`.
///
/// Where two key times do not rise Eden takes the fraction as 0 instead of
/// dividing by zero.
#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "n >= 2 past the early return; the search keeps lo < hi <= n - 1"
)]
fn segment(times: &[i32], tick: i32) -> Option<(usize, f32)> {
    let n = times.len();
    if n < 2 {
        return None;
    }
    if tick <= times[0] {
        return Some((0, 0.0));
    }
    if tick >= times[n - 1] {
        return Some((n - 2, 1.0));
    }
    let (mut lo, mut hi) = (0, n - 1);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if times[mid] <= tick {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (a, b) = (times[lo], times[lo + 1]);
    if b <= a {
        return Some((lo, 0.0));
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "the client's own (float)(int) conversions"
    )]
    let f = tick.wrapping_sub(a) as f32 / b.wrapping_sub(a) as f32;
    Some((lo, f))
}

/// The cameras of a `0x0FA9` chunk.
///
/// # Errors
///
/// [`DirectorCameraError`].
pub fn parse_director_cameras(chunk: &[u8]) -> Result<Vec<DirectorCamera>, DirectorCameraError> {
    let mut cur = Cursor::new(chunk);
    let version = cur.u32_le()?;
    if version != VERSION {
        return Err(DirectorCameraError::Version(version));
    }
    let count = usize_of(cur.u32_le()?);
    let count = cur.bounded_count(count, HEADER_LEN)?;
    let mut cameras = Vec::with_capacity(count);
    for _ in 0..count {
        cameras.push(parse_camera(&mut cur)?);
    }
    if !cur.is_empty() {
        return Err(DirectorCameraError::Trailing(cur.remaining()));
    }
    Ok(cameras)
}

fn parse_camera(cur: &mut Cursor<'_>) -> Result<DirectorCamera, DirectorCameraError> {
    let id = cur.u32_le()?;
    let position = vec3(cur)?;
    let rotation = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
    let fov = cur.f32_le()?;
    let n = usize_of(cur.u32_le()?);
    let m = usize_of(cur.u32_le()?);
    let k = usize_of(cur.u32_le()?);

    let n = cur.bounded_count(n, 16)?;
    let times = ticks(cur, n)?;
    let mut position_keys = Vec::with_capacity(n);
    for t in times {
        position_keys.push((t, vec3(cur)?));
    }
    // Rotation keys: times, then quaternions; not evaluated (module docs).
    let m = cur.bounded_count(m, 20)?;
    cur.skip(m.saturating_mul(20))?;
    let k = cur.bounded_count(k, 8)?;
    let times = ticks(cur, k)?;
    let mut fov_keys = Vec::with_capacity(k);
    for t in times {
        fov_keys.push((t, cur.f32_le()?));
    }
    Ok(DirectorCamera {
        id,
        position,
        rotation,
        fov,
        position_keys,
        fov_keys,
    })
}

fn ticks(cur: &mut Cursor<'_>, n: usize) -> Result<Vec<i32>, CursorError> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        // `as` truncates toward zero, as a C `(int)` does, and saturates where
        // C would be undefined.
        #[expect(clippy::cast_possible_truncation, reason = "the client's (int)")]
        out.push((cur.f32_le()? * TICKS_PER_SECOND) as i32);
    }
    Ok(out)
}

fn vec3(cur: &mut Cursor<'_>) -> Result<[f32; 3], CursorError> {
    Ok([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?])
}

/// A `u32` count as a `usize` (saturating on a 16-bit target, where
/// `bounded_count` then refuses it).
fn usize_of(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::{DirectorCameraError, parse_director_cameras};

    /// A chunk of one camera with the given keys (times in seconds).
    fn chunk(pos: &[(f32, [f32; 3])], rot: usize, fov: &[(f32, f32)]) -> Vec<u8> {
        let mut b = Vec::new();
        let u = |v: u32, b: &mut Vec<u8>| b.extend_from_slice(&v.to_le_bytes());
        u(1, &mut b);
        u(1, &mut b);
        u(7, &mut b);
        for f in [1.0_f32, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 1.25] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        for c in [pos.len(), rot, fov.len()] {
            u(u32::try_from(c).expect("small"), &mut b);
        }
        for (t, _) in pos {
            b.extend_from_slice(&t.to_le_bytes());
        }
        for (_, v) in pos {
            for c in v {
                b.extend_from_slice(&c.to_le_bytes());
            }
        }
        b.extend(std::iter::repeat_n(0_u8, rot.checked_mul(20).unwrap()));
        for (t, _) in fov {
            b.extend_from_slice(&t.to_le_bytes());
        }
        for (_, v) in fov {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    /// Fails on: a cursor that skipped the rotation block by the wrong stride
    /// would misread the fov keys, and an interpolation that did not hold at
    /// the ends would extrapolate.
    #[test]
    fn a_camera_interpolates_its_keys_and_holds_at_both_ends() {
        let bytes = chunk(
            &[(1.0, [0.0, 0.0, 0.0]), (3.0, [10.0, 20.0, -4.0])],
            2,
            &[(0.0, 1.0), (2.0, 2.0)],
        );
        let cams = parse_director_cameras(&bytes).expect("parses");
        let cam = &cams[0];
        assert_eq!(cam.id, 7);
        assert_eq!(cam.position_key_count(), 2);
        assert!(close(cam.position_at(200_000), [5.0, 10.0, -2.0]));
        assert!(close(cam.position_at(0), [0.0, 0.0, 0.0]));
        assert!(close(cam.position_at(900_000), [10.0, 20.0, -4.0]));
        assert!((cam.fov_at(100_000) - 1.5).abs() < 1e-6);
        assert!((cam.fov_at(-5) - 1.0).abs() < 1e-6);
    }

    /// A camera without keys must keep its defaults rather than index an empty
    /// table.
    #[test]
    fn a_camera_without_keys_keeps_its_defaults() {
        let cams = parse_director_cameras(&chunk(&[], 0, &[])).expect("parses");
        assert!(close(cams[0].position_at(12_345), [1.0, 2.0, 3.0]));
        assert!((cams[0].fov_at(0) - 1.25).abs() < 1e-6);
    }

    /// Malformed input: a wrong version, a truncated key table, a count larger
    /// than the bytes, and trailing bytes must each be refused.
    #[test]
    fn malformed_chunks_are_refused() {
        let good = chunk(&[(1.0, [0.0; 3]), (2.0, [1.0; 3])], 1, &[(0.0, 1.0)]);
        let mut bad = good.clone();
        bad[0] = 2;
        assert_eq!(
            parse_director_cameras(&bad),
            Err(DirectorCameraError::Version(2))
        );
        assert!(matches!(
            parse_director_cameras(&good[..good.len() - 1]),
            Err(DirectorCameraError::Cursor(_))
        ));
        let mut huge = good.clone();
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            parse_director_cameras(&huge),
            Err(DirectorCameraError::Cursor(_))
        ));
        let mut long = good;
        long.push(0);
        assert_eq!(
            parse_director_cameras(&long),
            Err(DirectorCameraError::Trailing(1))
        );
        assert_eq!(parse_director_cameras(&[]).ok(), None);
        assert_eq!(
            parse_director_cameras(&[1, 0, 0, 0, 0, 0, 0, 0]).map(|c| c.len()),
            Ok(0)
        );
    }
}
