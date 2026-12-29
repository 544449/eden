//! `eden_assets::model::cloth` against **real retail bytes**, both streams.
//!
//! A model carries its cloth twice in the archive: the compact `0x0BB8` form in
//! stream 0 and the client's own expansion of it, `0x0FA0`, in stream 2. So
//! this test asserts that the expansion **is those bytes**, wherever both took
//! the same branch.
//!
//! # The three things it checks, and why each is separate
//!
//! 1. **The walk lands exactly on `byte_size`.**
//! 2. **The emitted payload agrees with the cloth size rule**
//!    (`model::chunk::table_2e_payload_len`), re-derived here.
//! 3. **Byte-exactness where the branches coincide.** For a record the client
//!    did not decimate, Eden's output must be identical to retail's, byte for
//!    byte, including the `f32` rest lengths. For a record it *did* decimate,
//!    Eden emits the no-reduction form deliberately (`model::cloth`'s
//!    "Deliberate divergence"), so only (1) and (2) apply. The two are
//!    reported separately.
//!
//! # Selecting by content, not by position
//!
//! The archive is ordered by content, so this sweep walks the **whole**
//! directory and keeps every model with a cloth block, and reports the
//! `class_flags` and record `flags` values it covered. `EDEN_CLOTH_LIMIT` caps
//! the model count for a quick pass and is reported when it binds.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! It may not, at runtime. They are **`[dev-dependencies]`** of `eden-assets`,
//! which the crate-boundary check exempts from the edge table by design.
//! **A test may reach the archive; the parser may not.** Same reasoning, and
//! the same wording, as `tests/real_model_geometry.rs`.
//!
//! # No payload is committed
//!
//! Everything asserted below is a count or a structural property of a fixed
//! retail archive, never a hash of the publisher content.
//!
//! # Running it
//!
//! ```text
//! EDEN_GAME_DAT=/path/to/archive \
//!   cargo test -p eden-assets --test all -- real_model_cloth:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path is
//! not ignored** and runs everywhere — the branch that executes on every
//! machine without the archive is the one most likely to rot unnoticed.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::model::cloth::{CLOTH_PROLOGUE_LEN, CLOTH_RECORD_OUT_LEN, expand_cloth};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, plaintext, skip_reason};

/// Chunk id of the compact geometry form, in stream 0.
const CHUNK_3000: u32 = 3000;

/// Chunk id of the expanded geometry form, in stream 2.
const CHUNK_4000: u32 = 4000;

/// `class_flags` bit gating the cloth block.
const CLASS_FLAG_CLOTH: u32 = 0x20;

/// Record `flags` bit that suppresses the decimated mesh.
const FLAG_NO_REDUCTION: u8 = 0x02;

/// Record `flags` bit selecting `vertex_count` for the third `u32` array.
const FLAG_BLOCK_C_PER_VERTEX: u8 = 0x40;

/// Bytes the `0x0FA0` header gains over the `0x0BB8` one: `0x30` verbatim then
/// `0x24` written field by field by the section blocks.
const HEADER_GROWTH: usize = 0x24;

/// The `0x0BB8`/`0x0FA0` header length the two forms share byte for byte.
const HEADER_LEN: usize = 0x30;

/// What the sweep found. Every field is a count or a set of format values.
#[derive(Default, Debug)]
struct Census {
    records_seen: usize,
    models_with_3000: usize,
    /// Models whose `class_flags` set [`CLASS_FLAG_CLOTH`] and whose prefix
    /// walk reached the block.
    models_with_cloth: usize,
    /// Models where the prefix walk could not reach the block, by reason.
    prefix_failed: BTreeMap<&'static str, usize>,
    cloth_records: usize,
    /// `expand_cloth` returned `Ok` and consumed exactly the declared block.
    expanded: usize,
    /// Every distinct expansion error, by `Debug` discriminant.
    expand_errors: BTreeMap<String, usize>,
    /// Emitted blocks whose record walk landed exactly on the back-patched
    /// length, with every payload sized by the cloth skip's rule.
    reparsed: usize,
    /// Records where retail also took the no-reduction branch, and where
    /// Eden's bytes matched it exactly.
    comparable_records: usize,
    byte_exact_records: usize,
    /// Records retail decimated, where a byte comparison is not meaningful.
    reduced_records: usize,
    /// Records retail decimated and then **rejected** — it sets the
    /// no-reduction bit itself, but the vertex compaction has already run, so
    /// its arrays are permuted and Eden's are not. Also not comparable.
    rejected_records: usize,
    /// The content this sweep actually covered.
    class_flags: BTreeMap<u32, usize>,
    record_flags: BTreeMap<u8, usize>,
    uv_set_counts: BTreeMap<u8, usize>,
    bend_bytes: BTreeMap<u8, usize>,
    /// Total bytes in, and out.
    bytes_in: u64,
    bytes_out: u64,
    /// Whether `EDEN_CLOTH_LIMIT` stopped the sweep early.
    limited: bool,
    /// Retail decimated records whose LOD 1 the runtime parser read whole,
    /// and those it dropped (`ClothLod::fits`).
    lod_records: usize,
    lod_dropped: usize,
    /// Barycentric entries, and those whose weights do not sum to 1.
    transitions: usize,
    weights_off: usize,
    /// The largest distance between a rest vertex past the prefix and its
    /// barycentric rebuild from the rest prefix.
    rebuild_max: f32,
    /// Those distances under 0.01, 1 and 10 units, and the rest.
    rebuild_buckets: [usize; 4],
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, locate, expand, compare, report -- and the order of the steps is
// what a reader wants to see. Same reasoning, and the same allow, as
// tests/real_model_geometry.rs.
#[allow(clippy::too_many_lines)]
fn every_real_cloth_block_expands_and_matches_where_the_branches_agree() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let limit: usize = std::env::var("EDEN_CLOTH_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let ids: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
    let mut c = Census::default();

    for file_id in ids {
        if c.models_with_cloth >= limit {
            c.limited = true;
            break;
        }
        c.records_seen = c.records_seen.saturating_add(1);
        let Ok(raw0) = archive.read_raw(SourceKey::Archive { file_id, stream: 0 }) else {
            continue;
        };
        let Some(s0) = plaintext(raw0) else { continue };
        let Some((off0, len0)) = chunk(&s0, CHUNK_3000) else {
            continue;
        };
        c.models_with_3000 = c.models_with_3000.saturating_add(1);

        let Some(hdr) = s0.get(off0..off0.saturating_add(HEADER_LEN)) else {
            continue;
        };
        let class_flags = u32_at(hdr, 8);
        if class_flags & CLASS_FLAG_CLOTH == 0 {
            continue;
        }

        let located = match locate_cloth(&s0, off0, len0) {
            Ok(v) => v,
            Err(why) => {
                *c.prefix_failed.entry(why).or_default() += 1;
                continue;
            }
        };
        c.models_with_cloth = c.models_with_cloth.saturating_add(1);
        *c.class_flags.entry(class_flags).or_default() += 1;

        let Some(block) = s0.get(located.input_at..) else {
            continue;
        };

        // (1) expand, and require the walk to land exactly on `byte_size`.
        let mut out = Vec::new();
        let consumed = match expand_cloth(block, &mut out) {
            Ok(n) => n,
            Err(e) => {
                *c.expand_errors.entry(format!("{e:?}")).or_default() += 1;
                continue;
            }
        };
        let declared = usize_at(block, 0).saturating_add(CLOTH_PROLOGUE_LEN);
        assert_eq!(
            consumed, declared,
            "model {file_id}: expand_cloth consumed {consumed}, block declares {declared}"
        );
        c.expanded = c.expanded.saturating_add(1);
        c.bytes_in = c.bytes_in.saturating_add(consumed as u64);
        c.bytes_out = c.bytes_out.saturating_add(out.len() as u64);

        // (2) the emitted block must re-walk under the cloth skip's size rule.
        let emitted = reparse(&out).unwrap_or_else(|| {
            panic!(
                "model {file_id}: emitted cloth block does not re-walk under the cloth size rule"
            )
        });
        c.reparsed = c.reparsed.saturating_add(1);
        c.cloth_records = c.cloth_records.saturating_add(emitted.len());

        for rec in &emitted {
            *c.record_flags
                .entry(rec.flags & !FLAG_NO_REDUCTION)
                .or_default() += 1;
            *c.uv_set_counts.entry(rec.uv_set_count).or_default() += 1;
            *c.bend_bytes.entry(rec.bend).or_default() += 1;
        }

        // (3) byte-exactness, where retail took the same branch.
        let Ok(raw2) = archive.read_raw(SourceKey::Archive { file_id, stream: 2 }) else {
            continue;
        };
        let Some(s2) = plaintext(raw2) else { continue };
        let Some((off2, _)) = chunk(&s2, CHUNK_4000) else {
            continue;
        };
        let retail_at = off2.saturating_add(located.output_offset);
        let Some(retail_block) = s2.get(retail_at..) else {
            continue;
        };
        let Some(retail) = reparse(retail_block) else {
            continue;
        };
        // (4) the runtime parser reads retail's LOD 1 (set 1, the reduced
        // indices, the barycentric table) over every byte of each record.
        let parsed =
            eden_assets::model::cloth_record::cloth_table(eden_core::Cursor::new(retail_block))
                .unwrap_or_else(|e| panic!("model {file_id}: retail cloth table refused: {e}"));
        for (rec, raw) in parsed.iter().zip(&retail) {
            if raw.flags & FLAG_NO_REDUCTION != 0 {
                continue;
            }
            let Some(lod) = &rec.lod else {
                c.lod_dropped = c.lod_dropped.saturating_add(1);
                continue;
            };
            c.lod_records = c.lod_records.saturating_add(1);
            for (k, (w, from)) in lod.transitions.iter().enumerate() {
                c.transitions = c.transitions.saturating_add(1);
                if (w[0] + w[1] + w[2] - 1.0).abs() > 1e-3 {
                    c.weights_off = c.weights_off.saturating_add(1);
                }
                let at = |i: u16| rec.positions[usize::from(i)];
                let rebuilt: [f32; 3] = std::array::from_fn(|a| {
                    w[0] * at(from[0])[a] + w[1] * at(from[1])[a] + w[2] * at(from[2])[a]
                });
                let rest = rec.positions[lod.vertex_count + k];
                let d = (0..3)
                    .map(|a| (rebuilt[a] - rest[a]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                c.rebuild_max = c.rebuild_max.max(d);
                let bucket = [0.01_f32, 1.0, 10.0]
                    .iter()
                    .take_while(|&&b| d >= b)
                    .count();
                c.rebuild_buckets[bucket] += 1;
            }
        }
        if retail.len() != emitted.len() {
            continue;
        }
        // Comparability is decided by the **input**, not by retail's output
        // flags. A decimation can be refused after the vertices are already
        // permuted, and the no-reduction bit is then set on a reordered record. So
        // the branch only coincides when the input record took it from the start.
        let Some(inputs) = input_branches(block) else {
            continue;
        };
        if inputs.len() != emitted.len() {
            continue;
        }
        for ((mine, theirs), no_reduction_from_the_start) in
            emitted.iter().zip(retail.iter()).zip(inputs.iter())
        {
            if theirs.flags & FLAG_NO_REDUCTION == 0 {
                c.reduced_records = c.reduced_records.saturating_add(1);
                continue;
            }
            if !no_reduction_from_the_start {
                c.rejected_records = c.rejected_records.saturating_add(1);
                continue;
            }
            c.comparable_records = c.comparable_records.saturating_add(1);
            let a = out.get(mine.at..mine.at.saturating_add(mine.total));
            let b = retail_block.get(theirs.at..theirs.at.saturating_add(theirs.total));
            if a == b {
                c.byte_exact_records = c.byte_exact_records.saturating_add(1);
            } else {
                panic!(
                    "model {file_id}: retail took the no-reduction branch too, but Eden's \
                     record differs. This is the rounding model or the edge order, not a \
                     policy difference -- see model::cloth's rounding note."
                );
            }
        }
    }

    print_census(&c);

    assert!(
        c.models_with_cloth > 0,
        "swept the whole archive and found no cloth block -- the selector is broken, not the \
         archive"
    );
    assert_eq!(
        c.expanded, c.models_with_cloth,
        "every located cloth block must expand; errors: {:?}",
        c.expand_errors
    );
    assert_eq!(
        c.reparsed, c.expanded,
        "every emitted block must satisfy the client's own size rule"
    );
    assert_eq!(
        c.byte_exact_records, c.comparable_records,
        "every record where retail took the same branch must be byte-identical"
    );
    assert!(
        c.lod_records > 0,
        "no retail LOD 1 read -- the reduction path is untested"
    );
    assert_eq!(c.lod_dropped, 0, "every retail LOD 1 must fit its record");
    assert!(
        c.comparable_records > 0,
        "no record where the branches coincide -- the rounding model would be untested"
    );
    assert!(
        c.class_flags.len() >= 2,
        "only one class_flags value covered: {:?} -- select by content, not position",
        c.class_flags
    );
}

/// Where the cloth block sits in each of the two forms.
struct Located {
    /// Byte offset of the prologue within stream 0.
    input_at: usize,
    /// Byte offset of the prologue within the `0x0FA0` chunk's payload.
    output_offset: usize,
}

/// One `0x2E` record found by re-walking an emitted or retail cloth block.
struct Record {
    /// Offset of the record within the block.
    at: usize,
    /// Record plus payload.
    total: usize,
    flags: u8,
    uv_set_count: u8,
    bend: u8,
}

/// For each input record, whether the client would have taken the
/// no-reduction branch from the start: `flags & 0x02`, or `lock_count`
/// equal to `vertex_count`.
///
/// Sizing a record needs its seven array lengths, so this is also an
/// independent check of the input framing.
fn input_branches(block: &[u8]) -> Option<Vec<bool>> {
    let count = u32_at(block, 4);
    let mut at = CLOTH_PROLOGUE_LEN;
    let mut out = Vec::new();
    for _ in 0..count {
        let r = block.get(at..at.checked_add(0x1f)?)?;
        let count_a = usize_at(r, 0x00);
        let count_b = usize_at(r, 0x04);
        let flags = *r.get(0x0c)?;
        let uv = usize::from(*r.get(0x13)?);
        let vertex_count = usize::from(u16_at(r, 0x14));
        let index_count = usize_at(r, 0x16);
        let lock_count = usize::from(u16_at(r, 0x1a));
        let obstacles = usize::from(*r.get(0x1c)?);
        let soft_locks = usize::from(u16_at(r, 0x1d));
        let stride = uv.checked_mul(8)?.checked_add(12)?;
        let v = if flags & FLAG_BLOCK_C_PER_VERTEX != 0 {
            vertex_count
        } else {
            lock_count
        };
        let total = 0x1fusize
            .checked_add(count_a.checked_mul(4)?)?
            .checked_add(count_b.checked_mul(4)?)?
            .checked_add(v.checked_mul(4)?)?
            .checked_add(vertex_count.checked_mul(stride)?)?
            .checked_add(index_count.checked_mul(2)?)?
            .checked_add(obstacles.checked_mul(0x24)?)?
            .checked_add(soft_locks.checked_mul(3)?)?;
        out.push(flags & FLAG_NO_REDUCTION != 0 || lock_count == vertex_count);
        at = at.checked_add(total)?;
    }
    (at.checked_sub(CLOTH_PROLOGUE_LEN)? == usize_at(block, 0)).then_some(out)
}

/// Walk the `0x0BB8` chunk's four leading sections to the cloth block.
///
/// Those sections are verbatim byte copies, so the output offset is the input
/// offset shifted by the header's [`HEADER_GROWTH`]. Deliberately re-derived
/// here rather than taken from `model::bloat`: this test must be able to
/// disagree with the walk that produced the bytes it is checking.
fn locate_cloth(s0: &[u8], off: usize, len: usize) -> Result<Located, &'static str> {
    let end = off.checked_add(len).ok_or("chunk length overflows")?;
    let hdr = s0
        .get(off..off.checked_add(HEADER_LEN).ok_or("overflow")?)
        .ok_or("short header")?;
    let class_flags = u32_at(hdr, 8);
    let b18 = *hdr.get(0x18).ok_or("short header")?;
    let b19 = *hdr.get(0x19).ok_or("short header")?;
    let u1a = usize::from(u16_at(hdr, 0x1a));
    let b1c = usize::from(*hdr.get(0x1c).ok_or("short header")?);
    let b1d = usize::from(*hdr.get(0x1d).ok_or("short header")?);
    let u1e = usize::from(u16_at(hdr, 0x1e));
    let u20 = u32_at(hdr, 0x20);

    let mut p = off.checked_add(HEADER_LEN).ok_or("overflow")?;
    let mut out = HEADER_LEN.checked_add(HEADER_GROWTH).ok_or("overflow")?;
    let bump = |p: &mut usize, out: &mut usize, n: usize| -> Result<(), &'static str> {
        *p = p.checked_add(n).ok_or("overflow")?;
        *out = out.checked_add(n).ok_or("overflow")?;
        Ok(())
    };

    if class_flags & 0x02 != 0 {
        let k = usize::try_from(u32_at(s0.get(p..).ok_or("trunc")?, 0)).map_err(|_| "overflow")?;
        if k > 4 {
            return Err("bone group count > 4");
        }
        p = p.checked_add(4).ok_or("overflow")?;
        bump(&mut p, &mut out, k.checked_mul(0x1c).ok_or("overflow")?)?;
    }
    if class_flags & 0x40 != 0 {
        let n = usize::try_from(u32_at(s0.get(p..).ok_or("trunc")?, 0)).map_err(|_| "overflow")?;
        p = p.checked_add(4).ok_or("overflow")?;
        for _ in 0..n {
            let r = s0
                .get(p..p.checked_add(0x18).ok_or("overflow")?)
                .ok_or("trunc")?;
            let word = |at: usize| usize::try_from(u32_at(r, at)).map_err(|_| "overflow");
            let m = word(8)?
                .checked_mul(7)
                .and_then(|a| {
                    let three = word(12).ok()?.checked_add(word(16).ok()?)?;
                    three
                        .checked_add(word(20).ok()?)?
                        .checked_mul(8)?
                        .checked_add(a)
                })
                .ok_or("overflow")?;
            bump(
                &mut p,
                &mut out,
                0x18usize.checked_add(m).ok_or("overflow")?,
            )?;
        }
    }
    if b18 == 0xff || b1c >= 0x80 || u20 >= 8 || b19 == 0xff || u1a >= 0x100 || u1e >= 0x100 {
        return Err("header field out of range");
    }
    if b18 != 0 {
        let m = usize::from(b18)
            .checked_mul(8)
            .and_then(|a| a.checked_add(b1c.checked_mul(9)?))
            .and_then(|a| a.checked_add(if u20 != 0 { b1c } else { 0 }))
            .ok_or("overflow")?;
        bump(&mut p, &mut out, m)?;
    }
    if b19 != 0 {
        let start = p;
        p = usize::from(b19)
            .checked_mul(9)
            .and_then(|q| p.checked_add(q))
            .and_then(|q| {
                let per_bone: usize = if u20 != 0 { 4 } else { 3 };
                q.checked_add(per_bone.checked_mul(b1d)?)
            })
            .and_then(|q| q.checked_add(u1a.checked_mul(8)?))
            .ok_or("overflow")?;
        for _ in 0..u1a {
            let hay = s0.get(p..end).ok_or("trunc")?;
            let z = hay
                .iter()
                .position(|&b| b == 0)
                .ok_or("unterminated string")?;
            p = p
                .checked_add(z)
                .and_then(|q| q.checked_add(1))
                .ok_or("overflow")?;
        }
        p = u1e
            .checked_mul(8)
            .and_then(|q| p.checked_add(q))
            .ok_or("overflow")?;
        out = out
            .checked_add(p.checked_sub(start).ok_or("overflow")?)
            .ok_or("overflow")?;
    }
    if p.checked_add(CLOTH_PROLOGUE_LEN).ok_or("overflow")? > end {
        return Err("truncated before the cloth prologue");
    }
    Ok(Located {
        input_at: p,
        output_offset: out,
    })
}

/// Re-walk a cloth block in its `0x0FA0` form, sizing each payload with the
/// cloth size rule, and require it to land exactly on the prologue's
/// back-patched length.
fn reparse(block: &[u8]) -> Option<Vec<Record>> {
    let declared = usize_at(block, 0);
    let count = u32_at(block, 4);
    let mut at = CLOTH_PROLOGUE_LEN;
    let mut out = Vec::new();
    for _ in 0..count {
        let r = block.get(at..at.checked_add(CLOTH_RECORD_OUT_LEN)?)?;
        let f00 = usize_at(r, 0x00);
        let f04 = usize_at(r, 0x04);
        let flags = *r.get(0x0c)?;
        let f13 = usize::from(*r.get(0x13)?);
        let n14 = usize::from(u16_at(r, 0x14));
        let f16 = usize_at(r, 0x16);
        let f1a = usize_at(r, 0x1a);
        let f1e = usize_at(r, 0x1e);
        let f22 = usize::from(u16_at(r, 0x22));
        let f24 = usize::from(u16_at(r, 0x24));
        let f26 = usize::from(u16_at(r, 0x26));
        let f28 = usize::from(u16_at(r, 0x28));
        let f2a = usize_at(r, 0x2a);

        let d = if flags & FLAG_NO_REDUCTION != 0 {
            0
        } else {
            n14.checked_sub(f28)?
        };
        let v = if flags & FLAG_BLOCK_C_PER_VERTEX != 0 {
            n14
        } else {
            f1a
        };
        let payload = f13
            .checked_mul(8)?
            .checked_add(0xC)?
            .checked_mul(n14)?
            .checked_add(
                d.checked_add(f1e.checked_mul(2)?)?
                    .checked_mul(9)?
                    .checked_add(
                        f22.checked_add(f26.checked_add(f24)?.checked_mul(2)?)?
                            .checked_add(f04)?
                            .checked_add(v)?
                            .checked_add(f00)?
                            .checked_mul(2)?,
                    )?
                    .checked_add(f2a)?
                    .checked_add(f16)?
                    .checked_mul(2)?,
            )?;
        let total = CLOTH_RECORD_OUT_LEN.checked_add(payload)?;
        // Every byte of the record must actually be present.
        let _ = block.get(at..at.checked_add(total)?)?;
        out.push(Record {
            at,
            total,
            flags,
            uv_set_count: *r.get(0x13)?,
            bend: *r.get(0x12)?,
        });
        at = at.checked_add(total)?;
    }
    if at.checked_sub(CLOTH_PROLOGUE_LEN)? == declared {
        Some(out)
    } else {
        None
    }
}

/// Offset and length of one FFNA chunk's payload, or `None`.
fn chunk(bytes: &[u8], want: u32) -> Option<(usize, usize)> {
    let mut off = 5usize;
    while off.checked_add(8)? <= bytes.len() {
        let head = bytes.get(off..off.checked_add(8)?)?;
        let id = u32_at(head, 0);
        let size = usize::try_from(u32_at(head, 4)).ok()?;
        let body = off.checked_add(8)?;
        if id == want {
            return Some((body, size));
        }
        off = body.checked_add(size)?;
    }
    None
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at.saturating_add(4))
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}

fn usize_at(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32_at(bytes, at)).unwrap_or(usize::MAX)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    bytes
        .get(at..at.saturating_add(2))
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map_or(0, u16::from_le_bytes)
}

fn print_census(c: &Census) {
    println!("--- retail Gw.dat -> cloth expansion ---");
    println!("  directory records swept        : {}", c.records_seen);
    println!("  models with a 3000 chunk       : {}", c.models_with_3000);
    println!("  models with a cloth block      : {}", c.models_with_cloth);
    if c.limited {
        println!("  (EDEN_CLOTH_LIMIT stopped the sweep early)");
    }
    if !c.prefix_failed.is_empty() {
        println!("  prefix walk failed             : {:?}", c.prefix_failed);
    }
    println!("  cloth records                  : {}", c.cloth_records);
    println!(
        "  expanded / re-walked           : {} / {}",
        c.expanded, c.reparsed
    );
    if !c.expand_errors.is_empty() {
        println!("  expansion errors               : {:?}", c.expand_errors);
    }
    println!(
        "  byte-exact vs retail           : {} / {} records where retail took the same branch",
        c.byte_exact_records, c.comparable_records
    );
    println!(
        "  retail decimated (not comparable): {} records",
        c.reduced_records
    );
    println!(
        "  retail decimated then rejected  : {} records (vertices already permuted)",
        c.rejected_records
    );
    println!("  cloth bytes {} -> {}", c.bytes_in, c.bytes_out);
    println!(
        "  retail LOD 1 read / dropped    : {} / {}",
        c.lod_records, c.lod_dropped
    );
    println!(
        "  barycentric entries / sum != 1 : {} / {} (rebuild max distance {})",
        c.transitions, c.weights_off, c.rebuild_max
    );
    println!(
        "  rebuild distance <0.01/<1/<10/more: {:?}",
        c.rebuild_buckets
    );
    println!(
        "  class_flags covered            : {:?}",
        c.class_flags
            .iter()
            .map(|(k, v)| (format!("{k:#x}"), *v))
            .collect::<BTreeMap<_, _>>()
    );
    println!(
        "  record flags covered           : {:?}",
        c.record_flags
            .iter()
            .map(|(k, v)| (format!("{k:#04x}"), *v))
            .collect::<BTreeMap<_, _>>()
    );
    println!("  uv set counts covered          : {:?}", c.uv_set_counts);
    println!("  record +0x12 values covered    : {:?}", c.bend_bytes);
}
