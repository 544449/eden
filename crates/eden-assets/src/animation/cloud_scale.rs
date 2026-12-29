//! **Cloud scale ramps** — the `hdr+0x54` section of an expanded `0x0FA1`
//! skeleton, which a cloud record names by its `+0x0C` id.
//!
//! A record is `{u32 id, u32 key count n, f32 times[n], f32 scales[n]}`,
//! times in seconds of particle age (the section's key
//! stride, 8, is [`super::bloat::TrackKind::CloudScaleAnims`]').
//!
//! # Parsing
//!
//! Minimum input: `count` 8-byte headers, each followed by `8 * n` key bytes.
//! Allocation is bounded by the section length. Truncation, or bytes left
//! over, is `None`.

use eden_core::Cursor;

/// Bytes of one record's header: the id and the key count.
const HEADER_LEN: usize = 8;

/// Bytes per key: an `f32` time and an `f32` scale.
const KEY_LEN: usize = 8;

/// One cloud scale ramp.
#[derive(Clone, PartialEq, Debug)]
pub struct CloudScaleAnim {
    /// The id a cloud record's `+0x0C` names it by.
    pub id: u32,
    /// Key times, seconds of particle age.
    pub times: Vec<f32>,
    /// Key scales.
    pub scales: Vec<f32>,
}

/// The model's cloud scale ramps from its expanded `0x0FA1` skeleton; `None`
/// when the skeleton will not walk or the section will not decode.
#[must_use]
pub fn read_cloud_scale_anims(fa1: &[u8]) -> Option<Vec<CloudScaleAnim>> {
    let (count, bytes) = super::merge::cloud_scale_section(fa1)?;
    parse_section(count, bytes)
}

/// Decodes `count` records from `bytes`.
fn parse_section(count: usize, bytes: &[u8]) -> Option<Vec<CloudScaleAnim>> {
    let mut cur = Cursor::new(bytes);
    let n = cur.bounded_count(count, HEADER_LEN).ok()?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let id = cur.u32_le().ok()?;
        let keys = usize::try_from(cur.u32_le().ok()?).ok()?;
        let keys = cur.bounded_count(keys, KEY_LEN).ok()?;
        let times = (0..keys)
            .map(|_| cur.f32_le().ok())
            .collect::<Option<Vec<_>>>()?;
        let scales = (0..keys)
            .map(|_| cur.f32_le().ok())
            .collect::<Option<Vec<_>>>()?;
        out.push(CloudScaleAnim { id, times, scales });
    }
    cur.is_empty().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::parse_section;

    /// One record of two keys reads times before scales; a stray byte is
    /// refused.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact values written and read back")]
    fn a_record_reads_times_then_scales() {
        let mut bytes = Vec::new();
        for word in [7_u32, 2] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for value in [0.0_f32, 1.5, 2.0, 4.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let anims = parse_section(1, &bytes).unwrap_or_default();
        assert_eq!(anims.len(), 1);
        let anim = anims.first().cloned();
        assert_eq!(anim.as_ref().map(|a| a.id), Some(7));
        assert_eq!(anim.as_ref().map(|a| a.times.clone()), Some(vec![0.0, 1.5]));
        assert_eq!(anim.map(|a| a.scales), Some(vec![2.0, 4.0]));
        bytes.push(0);
        assert!(parse_section(1, &bytes).is_none());
    }
}
