//! The blob's `'w'` window records: reading them ([`read_windows`],
//! [`decode_body`]) and writing them ([`encode_body`]: every window whose
//! `flags & 0x43 != 3`, so a visible, unpinned window at its defaults is left
//! out; the presence words grown to the highest serial written).
//!
//! ```text
//! 'w' body: u8 n; u8 presence[n]; bit i (byte i >> 3, bit i & 7) = serial id i
//! per set bit, ascending:
//!   u8 b flags = (b & 1) | (b & 0x1e) << 1 | (b & 0x80 ? 0x40 : 0)
//!   b & 0x20 ? {s8 x; u8 sx} : {s16 x; u16 sx}
//!   b & 0x40 ? {s8 y; u8 sy} : {s16 y; u16 sy}
//! edges (window pref [1..=4] = left, top, right, bottom):
//!   flags 0x04: left = x, right = x + sx 0x10: right = x, left = x + sx
//!   neither: left = x, right = sx - x
//!   flags 0x08: top = y, bottom = y + sy 0x20: bottom = y, top = y + sy
//!   neither: top = y, bottom = sy - y
//! ```
//!
//! The window pref's flags `0x02` (at defaults) is never transmitted.
//!
//! # Binary parsing
//!
//! - **Minimum valid input:** the two-byte version; a blob of another
//!   version reads nothing (as [`super::read_records`]).
//! - **Maximum allocation:** at most `8 × 255` entries (one per presence
//!   bit of a full `n`).
//! - **Truncation / invalid offset:** an entry that does not fit in its
//!   record stops the walk (the client stops the blob there); the entries
//!   before it stay. Assumed: the client reads the `'w'` entries to the blob's
//!   end, not the record's `len`; a well-formed blob ends both at the same
//!   place.

use super::{BlobLoad, PrefLocation, RECORD_HEADER_LEN, skip_record};

/// `'w'`: windows.
pub const TAG_WINDOWS: u8 = b'w';

/// One `'w'` entry: the window's serial id and its pref window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireWindow {
    /// The serial id (the presence bit).
    pub serial: u32,
    /// The window pref's flags.
    pub flags: u32,
    /// The window pref's `[1..=4]`: left, top, right, bottom.
    pub edges: [i32; 4],
}

/// The blob's `'w'` entries in order (`location`'s version only).
#[must_use]
pub fn read_windows(location: PrefLocation, blob: &[u8]) -> (BlobLoad, Vec<WireWindow>) {
    let mut out = Vec::new();
    let Some(&[lo, hi]) = blob.get(..2) else {
        return (BlobLoad::Dropped, out);
    };
    let version = u16::from_le_bytes([lo, hi]);
    let target = location.version();
    if version > target {
        return (BlobLoad::Dropped, out);
    }
    if version < target {
        return (BlobLoad::Older(version), out);
    }
    let mut p = 2;
    while p < blob.len() {
        let (next, ok) = skip_record(blob, p);
        if !ok {
            return (BlobLoad::Walked { complete: false }, out);
        }
        if blob.get(p) == Some(&TAG_WINDOWS) {
            let body = blob
                .get(p.saturating_add(RECORD_HEADER_LEN)..next)
                .unwrap_or_default();
            if !read_body(body, &mut out) {
                return (BlobLoad::Walked { complete: false }, out);
            }
        }
        p = next;
    }
    (BlobLoad::Walked { complete: true }, out)
}

/// One `'w'` record's body as its entries; `None` when an entry does not
/// fit or bytes are left over.
#[must_use]
pub fn decode_body(body: &[u8]) -> Option<Vec<WireWindow>> {
    let mut out = Vec::new();
    let n = usize::from(*body.first()?);
    if !read_body(body, &mut out) {
        return None;
    }
    let used: usize = out.iter().map(entry_len).sum();
    (body.len() == n.saturating_add(used).saturating_add(1)).then_some(out)
}

/// The flags a written entry leaves out: visible, at defaults, not pinned.
const OMITTED: u32 = 0x03;

/// `{anchored, span}` of one axis from its near / far edges (the reader's
/// inverse), a negative span written as 0.
fn axis_pair(flags: u32, near_bit: u32, far_bit: u32, near: i32, far: i32) -> (i32, i32) {
    let (v, span) = if flags & near_bit != 0 {
        (near, far.saturating_sub(near))
    } else if flags & far_bit != 0 {
        (far, near.saturating_sub(far))
    } else {
        (near, far.saturating_add(near))
    };
    (v, span.max(0))
}

/// Whether a pair goes as `{s8; u8}`.
const fn narrow(v: i32, span: i32) -> bool {
    span < 0xff && v.unsigned_abs() < 0x7f
}

/// The entry's byte count (its flag byte and two pairs).
#[allow(clippy::arithmetic_side_effects, reason = "at most 9")]
fn entry_len(w: &WireWindow) -> usize {
    let [left, top, right, bottom] = w.edges;
    let (x, sx) = axis_pair(w.flags, 0x04, 0x10, left, right);
    let (y, sy) = axis_pair(w.flags, 0x08, 0x20, top, bottom);
    let width = |v, s| if narrow(v, s) { 2 } else { 4 };
    1 + width(x, sx) + width(y, sy)
}

/// A `'w'` body for `windows`: the entries with `flags & 0x43 != 3`, by
/// ascending serial (a later entry for a serial wins), each pair `s8/u8`
/// when it fits, else `s16/u16` (values past those saturate). A serial past
/// `8 × 255` bits is left out.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    reason = "serials under 8 x 255; `out` holds 1 + n bytes; the record's axis names"
)]
pub fn encode_body(windows: &[WireWindow]) -> Vec<u8> {
    let mut kept = std::collections::BTreeMap::new();
    for w in windows {
        if w.flags & 0x43 != OMITTED && w.serial < 8 * 255 {
            kept.insert(w.serial, *w);
        }
    }
    // u32 words up to the highest serial, as bytes.
    let words = kept.keys().next_back().map_or(0, |&s| s / 32 + 1);
    let n = usize::try_from(words * 4).unwrap_or(0).min(255);
    let mut out = vec![0u8; 1 + n];
    out[0] = u8::try_from(n).unwrap_or(u8::MAX);
    for &serial in kept.keys() {
        let i = usize::try_from(serial).unwrap_or(usize::MAX);
        if let Some(b) = out.get_mut(1 + i / 8) {
            *b |= 1 << (i % 8);
        }
    }
    for w in kept.values() {
        let f = w.flags;
        let [left, top, right, bottom] = w.edges;
        let (x, sx) = axis_pair(f, 0x04, 0x10, left, right);
        let (y, sy) = axis_pair(f, 0x08, 0x20, top, bottom);
        let (nx, ny) = (narrow(x, sx), narrow(y, sy));
        let byte = (f >> 1 & 0x1e) | (f & 1) | (f & 0x40) << 1;
        let byte = byte | if nx { 0x20 } else { 0 } | if ny { 0x40 } else { 0 };
        out.push(u8::try_from(byte & 0xff).unwrap_or(0));
        for (v, s, small) in [(x, sx, nx), (y, sy, ny)] {
            if small {
                out.push(i8::try_from(v).unwrap_or(0).cast_unsigned());
                out.push(u8::try_from(s).unwrap_or(0));
            } else {
                let v = i16::try_from(v.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or(0);
                let s = u16::try_from(s.clamp(0, u16::MAX.into())).unwrap_or(0);
                out.extend(v.to_le_bytes());
                out.extend(s.to_le_bytes());
            }
        }
    }
    out
}

/// One `'w'` body; `false` when an entry does not fit.
fn read_body(body: &[u8], out: &mut Vec<WireWindow>) -> bool {
    let Some((&n, rest)) = body.split_first() else {
        return false;
    };
    let n = usize::from(n);
    let Some(presence) = rest.get(..n) else {
        return false;
    };
    let mut cur = rest.get(n..).unwrap_or_default();
    for (byte, &set) in presence.iter().enumerate() {
        for bit in 0..8u32 {
            if set & (1 << bit) == 0 {
                continue;
            }
            let serial = u32::try_from(byte)
                .unwrap_or(u32::MAX)
                .saturating_mul(8)
                .saturating_add(bit);
            let Some((window, left)) = entry(serial, cur) else {
                return false;
            };
            out.push(window);
            cur = left;
        }
    }
    true
}

/// One entry from `cur`, and what follows it.
fn entry(serial: u32, cur: &[u8]) -> Option<(WireWindow, &[u8])> {
    let (&b, cur) = cur.split_first()?;
    let flags = u32::from(b & 1) | u32::from(b & 0x1e) << 1 | if b & 0x80 != 0 { 0x40 } else { 0 };
    let (x, sx, cur) = pair(cur, b & 0x20 != 0)?;
    let (y, sy, cur) = pair(cur, b & 0x40 != 0)?;
    let axis = |near: u32, far: u32, v: i32, span: i32| -> [i32; 2] {
        if flags & near != 0 {
            [v, v.saturating_add(span)]
        } else if flags & far != 0 {
            [v.saturating_add(span), v]
        } else {
            [v, span.saturating_sub(v)]
        }
    };
    let [left, right] = axis(0x04, 0x10, x, sx);
    let [top, bottom] = axis(0x08, 0x20, y, sy);
    Some((
        WireWindow {
            serial,
            flags,
            edges: [left, top, right, bottom],
        },
        cur,
    ))
}

/// `{s8 v; u8 span}` or `{s16 v; u16 span}` (little-endian).
fn pair(cur: &[u8], narrow: bool) -> Option<(i32, i32, &[u8])> {
    if narrow {
        let (&[v, s], rest) = cur.split_first_chunk::<2>()?;
        Some((i32::from(v.cast_signed()), i32::from(s), rest))
    } else {
        let (&[v0, v1, s0, s1], rest) = cur.split_first_chunk::<4>()?;
        Some((
            i32::from(i16::from_le_bytes([v0, v1])),
            i32::from(u16::from_le_bytes([s0, s1])),
            rest,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{TAG_WINDOWS, WireWindow, read_windows};
    use crate::prefs::{BlobLoad, PrefLocation};

    /// An account blob (version 8) holding `records`.
    fn blob(records: &[(u8, &[u8])]) -> Vec<u8> {
        let mut out = 8u16.to_le_bytes().to_vec();
        for (tag, body) in records {
            out.push(*tag);
            out.extend(u16::try_from(body.len()).expect("small").to_le_bytes());
            out.extend(*body);
        }
        out
    }

    /// Serial 3 left/top-anchored, wide pairs; serial 9 right/bottom with
    /// narrow pairs, visible and pinned; serial 10 centred. Fails when the far
    /// anchor's edges are not swapped.
    #[test]
    fn window_entries_decode_to_prefwindow_edges() {
        // presence: serial 3 (byte 0 bit 3), serials 9 and 10 (byte 1 bits 1, 2).
        let mut body = vec![2, 0b1000, 0b110];
        // Serial 3: anchors 0x04|0x08 → b bits 1, 2; x = 100, sx = 300; y = -20, sy = 200.
        body.push(0b0000_0110);
        body.extend(100i16.to_le_bytes());
        body.extend(300u16.to_le_bytes());
        body.extend((-20i16).to_le_bytes());
        body.extend(200u16.to_le_bytes());
        // Serial 9: visible, 0x10|0x20 (bits 3, 4), narrow x and y (0x20, 0x40), pinned (0x80).
        body.push(0b1111_1001);
        body.extend([10u8, 50]);
        body.extend([(-5i8).cast_unsigned(), 60]);
        // Serial 10: centred, wide.
        body.push(0);
        body.extend((-150i16).to_le_bytes());
        body.extend(150u16.to_le_bytes());
        body.extend(40i16.to_le_bytes());
        body.extend(90u16.to_le_bytes());
        let (load, windows) = read_windows(PrefLocation::Account, &blob(&[(TAG_WINDOWS, &body)]));
        assert_eq!(load, BlobLoad::Walked { complete: true });
        assert_eq!(
            windows,
            [
                WireWindow {
                    serial: 3,
                    flags: 0x0c,
                    edges: [100, -20, 400, 180]
                },
                WireWindow {
                    serial: 9,
                    flags: 0x71,
                    edges: [60, 55, 10, -5]
                },
                WireWindow {
                    serial: 10,
                    flags: 0,
                    edges: [-150, 40, 300, 50]
                },
            ]
        );
    }

    /// The test above's body re-encodes byte for byte from its entries; a
    /// visible window at defaults is left out, a hidden one kept; no entry
    /// is `[0]`. Fails when the far anchor's pair is not swapped back.
    #[test]
    fn window_entries_encode_as_the_client_writes_them() {
        use super::{decode_body, encode_body};
        // One u32 word of presence covers serials 3, 9 and 10; each axis
        // narrow exactly when its span < 0xff and |anchored| < 0x7f.
        let mut body = vec![4, 0b1000, 0b110, 0, 0];
        // Serial 3: x = 100, sx = 300 wide; y = -20, sy = 200 narrow.
        body.push(0b0100_0110);
        body.extend(100i16.to_le_bytes());
        body.extend(300u16.to_le_bytes());
        body.extend([(-20i8).cast_unsigned(), 200]);
        body.push(0b1111_1001);
        body.extend([10u8, 50]);
        body.extend([(-5i8).cast_unsigned(), 60]);
        // Serial 10: x = -150 wide; y = 40, sy = 90 narrow.
        body.push(0b0100_0000);
        body.extend((-150i16).to_le_bytes());
        body.extend(150u16.to_le_bytes());
        body.extend([40u8, 90]);
        let windows = decode_body(&body).expect("whole");
        assert_eq!(
            windows.iter().map(|w| w.edges).collect::<Vec<_>>(),
            [[100, -20, 400, 180], [60, 55, 10, -5], [-150, 40, 300, 50]]
        );
        assert_eq!(encode_body(&windows), body);
        let at_default = WireWindow {
            serial: 40,
            flags: 0x03,
            edges: [0; 4],
        };
        let hidden = WireWindow {
            serial: 2,
            flags: 0x02,
            edges: [0; 4],
        };
        assert_eq!(encode_body(&[at_default]), [0]);
        assert_eq!(
            encode_body(&[hidden]),
            [4, 0b100, 0, 0, 0, 0x60, 0, 0, 0, 0]
        );
        assert_eq!(
            decode_body(&[4, 0b100, 0, 0, 0, 0x60, 0, 0, 0, 0, 9]),
            None,
            "left over"
        );
    }

    /// Fuzz-style: every truncation of a valid blob, a wrong version, an
    /// overrunning record and random bytes read without a panic, keep only
    /// whole entries, and never more than the presence bits allow.
    #[test]
    fn malformed_blobs_read_bounded_and_whole() {
        let body = [1u8, 0b11, 0, 1, 0, 2, 0, 3, 0, 4, 0];
        let good = blob(&[(b'f', &[0]), (TAG_WINDOWS, &body)]);
        for cut in 0..good.len() {
            let (_, w) = read_windows(PrefLocation::Account, &good[..cut]);
            assert!(w.len() <= 1, "cut {cut}: {w:?}");
        }
        assert_eq!(
            read_windows(PrefLocation::Account, &good).1.len(),
            1,
            "serial 1 lacks bytes"
        );
        let mut newer = good.clone();
        newer[0] = 9;
        assert_eq!(
            read_windows(PrefLocation::Account, &newer).0,
            BlobLoad::Dropped
        );
        assert!(matches!(
            read_windows(PrefLocation::Character, &good).0,
            BlobLoad::Dropped
        ));
        let mut seed = 0x1234_5678u32;
        for len in 0..300usize {
            let mut bytes = 8u16.to_le_bytes().to_vec();
            for _ in 0..len {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bytes.push(seed.to_le_bytes()[3]);
            }
            let (_, w) = read_windows(PrefLocation::Account, &bytes);
            assert!(w.len() <= 8 * 255);
        }
    }
}
