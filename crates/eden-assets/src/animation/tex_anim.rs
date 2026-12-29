//! **Texture (UV) animation channels** — the `hdr+0x48` section of an expanded
//! `0x0FA1` skeleton, and the per-frame matrix built from each one.
//!
//! Each channel is a record — `+0x00` base translate (three floats), `+0x0C`
//! flags, `+0x10` the id a binary material names it by — and a key block of two
//! three-float streams, translate then scale (`{u16 nT, u16 nS, nT ticks,
//! nT [f32; 3], nS ticks, nS [f32; 3]}`, [`super::bloat`]'s `write_tex_anims`).
//! Channel `i` drives the model's texture-matrix slot `i`; a material layer
//! names a slot.
//!
//! Per frame, per channel: identity, `Translate(base + T(t))`, `Scale(S(t))`,
//! `Translate(-0.5, -0.5, 0)`, and under flag bit 29 `Translate(0.5, 0.5, 0)`
//! then `Scale(0.5, -0.5, 1)`. Each step **appends** (`M · S`, and a
//! translation becomes `M * t + M.t`), so the last one applies to the
//! coordinate first; the v scale may be negative. Flag bit 27 runs the channel
//! on the global model clock modulo its period (the larger last key time of the
//! two streams); otherwise it runs on the instance's sequence time.
//!
//! Interpolation is clamped at both ends, linear between the bracketing keys,
//! in `f32`.
//!
//! # Parsing
//!
//! Minimum input: a section of `count` 20-byte records and `count` key
//! blocks of at least 4 bytes. Allocation is bounded by the section length
//! (every key is 16 bytes of it). Truncation, or a key block that does not
//! end where the next begins, is `None`.

use eden_core::Cursor;

use super::Vec3Key;

/// Bytes of one texture-animation record in the expanded chunk.
const RECORD_LEN: usize = 0x14;

/// Bytes of one key: a `u32` tick and three `f32`.
const KEY_LEN: usize = 0x10;

/// Flag bit 27: the channel free-runs on the global model clock.
pub const TEX_ANIM_GLOBAL_CLOCK: u32 = 0x0800_0000;

/// Flag bit 29: append the `[-1, 1] -> [0, 1]` v-flip remap.
pub const TEX_ANIM_V_FLIP: u32 = 0x2000_0000;

/// The translation applied after the scale.
const PIVOT: [f32; 2] = [-0.5, -0.5];

/// A 2-component texture transform, six floats:
/// `u' = m[0] u + m[1] v + m[2]`, `v' = m[3] u + m[4] v + m[5]`.
pub type UvAffine = [f32; 6];

/// The identity [`UvAffine`].
pub const UV_IDENTITY: UvAffine = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// One texture-animation channel.
#[derive(Clone, PartialEq, Debug)]
pub struct TexAnim {
    /// `+0x00`: added to the interpolated translate.
    pub base: [f32; 3],
    /// `+0x0C`: [`TEX_ANIM_GLOBAL_CLOCK`], [`TEX_ANIM_V_FLIP`]; other bits
    /// unread.
    pub flags: u32,
    /// `+0x10`: the id a binary material's UV-animation entry names the
    /// channel by.
    pub id: u32,
    /// The translate keys.
    pub translate: Vec<Vec3Key>,
    /// The scale keys.
    pub scale: Vec<Vec3Key>,
}

impl TexAnim {
    /// Whether the channel runs on the global model clock (bit 27).
    #[must_use]
    pub const fn is_global_clock(&self) -> bool {
        self.flags & TEX_ANIM_GLOBAL_CLOCK != 0
    }

    /// The loop period in ticks: the larger of the two streams' last key
    /// times, `0` with no keys.
    #[must_use]
    pub fn period(&self) -> u32 {
        let last = |keys: &[Vec3Key]| keys.last().map_or(0, |k| k.tick);
        last(&self.translate).max(last(&self.scale))
    }

    /// The channel's time on a global model clock reading `ticks`:
    /// `ticks % period`, `0` for a period of `0`.
    #[must_use]
    pub fn phase(&self, ticks: u64) -> i32 {
        ticks
            .checked_rem(u64::from(self.period()))
            .and_then(|t| i32::try_from(t).ok())
            .unwrap_or(0)
    }

    /// The channel's time this frame: [`TexAnim::phase`] of the global model
    /// clock under bit 27, else the instance's sequence time
    /// (`model::SequencePlayback::tick`) as it stands, clamped by the keys
    /// rather than wrapped.
    #[must_use]
    pub fn time(&self, global_ticks: u64, sequence_tick: i32) -> i32 {
        if self.is_global_clock() {
            self.phase(global_ticks)
        } else {
            sequence_tick
        }
    }

    /// The matrix at channel time `t` (ticks), composed in the order of the
    /// module docs.
    #[must_use]
    pub fn affine(&self, t: i32) -> UvAffine {
        let translate = interpolate(&self.translate, t).map_or(self.base, |v| {
            [
                v[0] + self.base[0],
                v[1] + self.base[1],
                v[2] + self.base[2],
            ]
        });
        let scale = interpolate(&self.scale, t).unwrap_or([1.0; 3]);
        let mut m = UV_IDENTITY;
        append(&mut m, [1.0, 0.0, translate[0], 0.0, 1.0, translate[1]]);
        append(&mut m, [scale[0], 0.0, 0.0, 0.0, scale[1], 0.0]);
        append(&mut m, [1.0, 0.0, PIVOT[0], 0.0, 1.0, PIVOT[1]]);
        if self.flags & TEX_ANIM_V_FLIP != 0 {
            append(&mut m, [1.0, 0.0, 0.5, 0.0, 1.0, 0.5]);
            append(&mut m, [0.5, 0.0, 0.0, 0.0, -0.5, 0.0]);
        }
        m
    }
}

/// `m = m * n` on 2x3 affines: `n` applies to the coordinate first.
fn append(m: &mut UvAffine, n: UvAffine) {
    let [m11, m12, m14, m21, m22, m24] = *m;
    *m = [
        m11 * n[0] + m12 * n[3],
        m11 * n[1] + m12 * n[4],
        m11 * n[2] + m12 * n[5] + m14,
        m21 * n[0] + m22 * n[3],
        m21 * n[1] + m22 * n[4],
        m21 * n[2] + m22 * n[5] + m24,
    ];
}

/// Interpolates: `None` with no keys, the key itself with one, clamped at both
/// ends, linear between. Times are compared signed.
fn interpolate(keys: &[Vec3Key], t: i32) -> Option<[f32; 3]> {
    let first = keys.first()?;
    let last = keys.last()?;
    let signed = |tick: u32| i64::from(tick.cast_signed());
    let t = i64::from(t);
    if keys.len() == 1 || t <= signed(first.tick) {
        return Some(first.value);
    }
    if t >= signed(last.tick) {
        return Some(last.value);
    }
    // The last key at or before `t`: `t` lies strictly inside the track, so
    // both it and its successor exist.
    let at = keys
        .partition_point(|k| signed(k.tick) <= t)
        .saturating_sub(1);
    let (from, to) = (keys.get(at)?, keys.get(at.checked_add(1)?)?);
    let span = signed(to.tick).saturating_sub(signed(from.tick));
    if span <= 0 {
        // Times should ascend; hold the earlier key.
        return Some(from.value);
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "the client converts the tick difference to f32"
    )]
    let frac = t.saturating_sub(signed(from.tick)) as f32 / span as f32;
    // `A + (B - A) * frac`, unfused, in `f32`.
    let lerp = |axis: usize| {
        let start = from.value.get(axis).copied()?;
        let end = to.value.get(axis).copied()?;
        Some(start + (end - start) * frac)
    };
    Some([lerp(0)?, lerp(1)?, lerp(2)?])
}

/// The texture-animation channels of an expanded `0x0FA1` payload (from its
/// version word, as [`crate::model::Skeleton::parse`] takes it), in slot
/// order. Empty when the skeleton carries none; `None` when the skeleton walk
/// or the section does not parse.
#[must_use]
pub fn read_tex_anims(fa1: &[u8]) -> Option<Vec<TexAnim>> {
    let (count, bytes) = super::merge::tex_anim_section(fa1)?;
    parse_section(count, bytes)
}

/// Decodes `count` records and their key blocks from `bytes`.
fn parse_section(count: usize, bytes: &[u8]) -> Option<Vec<TexAnim>> {
    let mut cur = Cursor::new(bytes);
    let n = cur.bounded_count(count, RECORD_LEN).ok()?;
    let mut heads = Vec::with_capacity(n);
    for _ in 0..n {
        let base = [cur.f32_le().ok()?, cur.f32_le().ok()?, cur.f32_le().ok()?];
        let flags = cur.u32_le().ok()?;
        let id = cur.u32_le().ok()?;
        heads.push((base, flags, id));
    }
    let mut out = Vec::with_capacity(n);
    for (base, flags, id) in heads {
        let n_translate = usize::from(cur.u16_le().ok()?);
        let n_scale = usize::from(cur.u16_le().ok()?);
        let translate = read_keys(&mut cur, n_translate)?;
        let scale = read_keys(&mut cur, n_scale)?;
        out.push(TexAnim {
            base,
            flags,
            id,
            translate,
            scale,
        });
    }
    cur.is_empty().then_some(out)
}

/// `n` ticks, then `n` `[f32; 3]`.
fn read_keys(cur: &mut Cursor<'_>, n: usize) -> Option<Vec<Vec3Key>> {
    let n = cur.bounded_count(n, KEY_LEN).ok()?;
    let ticks: Vec<u32> = (0..n).map(|_| cur.u32_le().ok()).collect::<Option<_>>()?;
    ticks
        .into_iter()
        .map(|tick| {
            Some(Vec3Key {
                tick,
                value: [cur.f32_le().ok()?, cur.f32_le().ok()?, cur.f32_le().ok()?],
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
