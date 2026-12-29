//! The bounds-checked table users: where the program checks an index against a count and then
//! works out a row's address, the search reads the count, the row length and the start address.
//!
//! Source: the search idea is from a GWCA helper script.
//!
//! The address found is not necessarily the start of the table: it may point at a member of each
//! row, or one name may stand beside different addresses. Nothing here trusts it: the check of
//! where the table ends ([`crate::idiom::validate`]) decides.

use crate::pe::PeImage;

use super::code::Code;

/// How far the search looks for the row address, the row count and the check's texts.
const BASE_WINDOW: usize = 12;
const COUNT_WINDOW: usize = 0x90;
const ASSERT_WINDOW: usize = 0x60;

/// Longest string the search will read at an address that may hold one.
const CSTRING_LIMIT: u32 = 256;

pub(crate) const MIN_STRIDE: u32 = 4;
pub(crate) const MAX_STRIDE: u32 = 0x2000;
pub(crate) const MIN_COUNT: u32 = 2;
pub(crate) const MAX_COUNT: u32 = 0x0004_0000;

/// The value a running factor takes when it would overflow. It is far above `MAX_STRIDE` and no
/// later step brings it back into the accepted range.
const FACTOR_SATURATED: i128 = 1 << 100;

/// One place found.
///
/// Borrows its texts out of the image, so it keeps the executable buffer alive and copies nothing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Accessor<'a> {
    pub(crate) count: u32,
    pub(crate) stride: u32,
    pub(crate) base_va: u64,
    pub(crate) index_scale_va: u64,
    pub(crate) assert_line: Option<u32>,
    pub(crate) assert_file: Option<&'a str>,
    pub(crate) assert_file_va: Option<u64>,
    pub(crate) assert_expr: Option<&'a str>,
    /// Which choice of a function that hands out several tables gave this one. `None` otherwise.
    pub(crate) selector: Option<u32>,
}

impl<'a> Accessor<'a> {
    /// The array's own name, out of `... < arrsize(NAME)`.
    pub(crate) fn symbol(&self) -> Option<&'a str> {
        arrsize_symbol(self.assert_expr?)
    }

    /// `count * stride`, saturating rather than wrapping.
    ///
    /// Both factors are read out of an attacker-influenced file, so this is the product that sizes
    /// a read. It is bounded by `MAX_COUNT * MAX_STRIDE` = 2 GiB before any check, and by the
    /// containing section's raw data after one.
    pub(crate) fn total_bytes(&self) -> u64 {
        u64::from(self.count).saturating_mul(u64::from(self.stride))
    }

    pub(crate) fn end_va(&self) -> u64 {
        self.base_va.saturating_add(self.total_bytes())
    }
}

/// `arrsize(NAME)` out of a check text.
///
/// Hand-rolled: the grammar is `arrsize\(\s*[A-Za-z_][A-Za-z0-9_:]*\s*\)` and a dependency
/// for it would not be justified.
fn arrsize_symbol(expr: &str) -> Option<&str> {
    let bytes = expr.as_bytes();
    let mut from = 0usize;
    while let Some(hit) = expr.get(from..)?.find("arrsize(") {
        let open = from.checked_add(hit)?.checked_add("arrsize(".len())?;
        if let Some(name) = symbol_at(expr, bytes, open) {
            return Some(name);
        }
        from = from.checked_add(hit)?.checked_add(1)?;
    }
    None
}

fn symbol_at<'a>(expr: &'a str, bytes: &[u8], open: usize) -> Option<&'a str> {
    let mut i = open;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.checked_add(1)?;
    }
    let start = i;
    let first = *bytes.get(i)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b':')
    {
        i = i.checked_add(1)?;
    }
    let end = i;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.checked_add(1)?;
    }
    if bytes.get(i) != Some(&b')') {
        return None;
    }
    expr.get(start..end)
}

/// A recognised row address: index times row length plus start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IndexScale {
    pub(crate) index_reg: u8,
    pub(crate) stride: u32,
    pub(crate) base_va: u32,
}

/// The three parts of the row address found after `j`.
fn sib_at(code: Code<'_>, j: usize) -> Option<(i128, u8, u8)> {
    if j.checked_add(7)? > code.len() {
        return None;
    }
    if code.u8(j.checked_add(1)?)? & 0xC7 != 0x04 {
        return None;
    }
    let sib = code.u8(j.checked_add(2)?)?;
    let index = (sib >> 3) & 7;
    if index == 4 {
        return None;
    }
    Some((1i128 << (sib >> 6), index, sib & 7))
}

/// Recognise a row address at `code[i]`.
///
/// A match here is only a candidate: it survives only if a count check of the same index
/// precedes it, the address lands inside the image, and the checks on where the table ends
/// accept it.
pub(crate) fn match_index_scale(
    code: Code<'_>,
    i: usize,
    min_stride: u32,
    max_stride: u32,
) -> Option<IndexScale> {
    let n = code.len();
    let min = i128::from(min_stride);
    let max = i128::from(max_stride);
    let finish = |index_reg: u8, factor: i128, base: u32| {
        (min..=max).contains(&factor).then_some(IndexScale {
            index_reg,
            stride: u32::try_from(factor).unwrap_or(u32::MAX),
            base_va: base,
        })
    };

    // -- the first step: the index, the running factor and where it goes ------
    let op = code.u8(i)?;
    let modrm = code.u8(i.checked_add(1)?)?;
    let (dst, idx, mut factor, mut j) = if matches!(op, 0x69 | 0x6B) && modrm >= 0xC0 {
        let (factor, len) = if op == 0x69 {
            (i128::from(code.u32(i.checked_add(2)?)?), 6usize)
        } else {
            (i128::from(code.u8(i.checked_add(2)?)?), 3usize)
        };
        ((modrm >> 3) & 7, modrm & 7, factor, i.checked_add(len)?)
    } else if op == 0xC1 && (0xE0..=0xE7).contains(&modrm) && i.checked_add(3)? <= n {
        let shift = code.u8(i.checked_add(2)?)?;
        if !(1..=12).contains(&shift) {
            return None;
        }
        let reg = modrm & 7;
        (reg, reg, 1i128 << shift, i.checked_add(3)?)
    } else if op == 0xD9 && modrm & 0x38 == 0 {
        // A table read straight by its index: complete at once or not at all.
        let (scale, idx, sib_base) = sib_at(code, i)?;
        if sib_base != 5 {
            return None;
        }
        let disp = code.u32(i.checked_add(3)?)?;
        return finish(idx, scale, disp);
    } else if matches!(op, 0x8D | 0x8B) {
        let (scale, idx, sib_base) = sib_at(code, i)?;
        if sib_base == 5 {
            let disp = code.u32(i.checked_add(3)?)?;
            if op != 0x8D || disp != 0 {
                // Complete already: the address is the start of the table.
                return finish(idx, scale, disp);
            }
            // A first step only; a later one completes it.
            ((modrm >> 3) & 7, idx, scale, i.checked_add(7)?)
        } else {
            if sib_base != idx || op != 0x8D {
                return None;
            }
            (
                (modrm >> 3) & 7,
                idx,
                scale.saturating_add(1),
                i.checked_add(3)?,
            )
        }
    } else {
        return None;
    };

    // -- completion: adjust the factor, then take the first address ----------
    let stop = j.saturating_add(BASE_WINDOW).min(n.saturating_sub(7));
    while j < stop {
        let b = code.u8(j)?;
        let next = code.u8(j.checked_add(1)?)?;
        if b == 0x2B && next == 0xC0 | (dst << 3) | idx {
            factor = factor.saturating_sub(1);
            // Step over the whole instruction.
            j = j.checked_add(2)?;
            continue;
        }
        if b == 0xC1 && next == 0xE0 | dst && j.checked_add(3)? <= n {
            let shift = code.u8(j.checked_add(2)?)?;
            factor = factor
                .checked_shl(u32::from(shift))
                .unwrap_or(FACTOR_SATURATED);
            // Step over the whole instruction.
            j = j.checked_add(3)?;
            continue;
        }
        let base = if b == 0x05 && dst == 0 {
            Some(code.u32(j.checked_add(1)?)?)
        } else if (b == 0x81 && next == 0xC0 | dst) // added to the running value
            || (b == 0x8D && next & 0xC7 == 0x80 | dst)
        {
            Some(code.u32(j.checked_add(2)?)?)
        } else if matches!(b, 0x8D | 0x8B) {
            match sib_at(code, j) {
                Some((scale, index, sib_base)) if index == dst && sib_base == 5 => {
                    factor = factor.saturating_mul(scale);
                    Some(code.u32(j.checked_add(3)?)?)
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(base) = base {
            return finish(idx, factor, base);
        }
        j = j.checked_add(1)?;
    }
    None
}

/// The check's line number, source file name and text, searched backwards from the row address.
///
/// Each candidate is accepted only if it resolves to something of the right shape: a line number
/// is a small integer that is *not* a valid address in this image; a file name and a text are
/// printable strings inside it. **The last credible candidate wins**, the one nearest the row
/// address.
pub(crate) fn scan_assert_operands<'a>(
    image: &PeImage<'a>,
    code: Code<'a>,
    at: usize,
) -> AssertOperands<'a> {
    let mut out = AssertOperands::default();
    let start = at.saturating_sub(ASSERT_WINDOW);
    for j in start..at {
        let Some(op) = code.u8(j) else { break };
        if !matches!(op, 0x68 | 0x6A | 0xB9 | 0xBA) {
            continue;
        }
        if op == 0x6A {
            // A line number below 128.
            if let Some(b) = code.u8(j.saturating_add(1))
                && (1..0x80).contains(&b)
            {
                out.line = Some(u32::from(b));
            }
            continue;
        }
        if j.saturating_add(5) > code.len() {
            continue;
        }
        let Some(imm) = code.u32(j.saturating_add(1)) else {
            continue;
        };
        if op == 0x68 {
            // A line number if it is a small number that is not an address. One past a million
            // is not credible either.
            if (1..1_000_000).contains(&imm) && !image.contains_va(u64::from(imm)) {
                out.line = Some(imm);
            }
            continue;
        }
        let Some(text) = printable(image.cstring_va(u64::from(imm), CSTRING_LIMIT)) else {
            continue;
        };
        if op == 0xBA {
            out.file = Some(text);
            out.file_va = Some(u64::from(imm));
        } else {
            out.expr = Some(text);
            out.expr_va = Some(u64::from(imm));
        }
    }
    out
}

/// The three things kept with a check.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AssertOperands<'a> {
    pub(crate) line: Option<u32>,
    pub(crate) file: Option<&'a str>,
    pub(crate) file_va: Option<u64>,
    pub(crate) expr: Option<&'a str>,
    pub(crate) expr_va: Option<u64>,
}

/// A string, or `None` if those bytes are not credible text.
///
/// At least four bytes, every one printable ASCII. The minimum is what stops a two-byte fragment
/// of something else reading as a name.
pub(crate) fn printable(raw: &[u8]) -> Option<&str> {
    if raw.len() < 4 {
        return None;
    }
    if !raw.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    core::str::from_utf8(raw).ok()
}

/// Every place found in the image's executable sections.
pub(crate) fn scan_accessors<'a>(image: &PeImage<'a>) -> Vec<Accessor<'a>> {
    let mut seen: std::collections::HashSet<(u64, u32, u32)> = std::collections::HashSet::new();
    let mut found: Vec<Accessor<'a>> = Vec::new();

    for (sec_va, bytes) in image.code_sections() {
        let code = Code::new(bytes);
        let n = code.len();
        for i in 0..n.saturating_sub(8) {
            let Some(scale) = match_index_scale(code, i, MIN_STRIDE, MAX_STRIDE) else {
                continue;
            };
            let base_va = u64::from(scale.base_va);
            if !image.contains_va(base_va) {
                continue;
            }
            let Some(count) = match_count(code, i, scale.index_reg) else {
                continue;
            };
            if !(MIN_COUNT..=MAX_COUNT).contains(&count) {
                continue;
            }
            if !seen.insert((base_va, scale.stride, count)) {
                continue; // first match at the lowest offset wins
            }
            let ops = scan_assert_operands(image, code, i);
            found.push(Accessor {
                count,
                stride: scale.stride,
                base_va,
                index_scale_va: sec_va.saturating_add(u64::try_from(i).unwrap_or(u64::MAX)),
                assert_line: ops.line,
                assert_file: ops.file,
                assert_file_va: ops.file_va,
                assert_expr: ops.expr,
                selector: None,
            });
        }
    }
    drop_chain_tails(found)
}

/// The count the index is checked against, searched backwards.
fn match_count(code: Code<'_>, i: usize, index_reg: u8) -> Option<u32> {
    let modrm = 0xF8 | index_reg;
    let stop = i.saturating_sub(COUNT_WINDOW);
    for k in (stop.saturating_add(1)..=i).rev() {
        if code.is(k, 0x81) && code.is(k.checked_add(1)?, modrm) {
            return code.u32(k.checked_add(2)?);
        }
        if code.is(k, 0x83) && code.is(k.checked_add(1)?, modrm) {
            return Some(u32::from(code.u8(k.checked_add(2)?)?));
        }
        if index_reg == 0 && code.is(k, 0x3D) {
            return code.u32(k.checked_add(1)?);
        }
    }
    None
}

/// Drop a reading that is the tail of a longer one at the same address.
///
/// A row address worked out in two steps also matches at the second step alone, with a wrong row
/// length. The tail is part of the first match, not a second table, and leaving it in makes a
/// name look ambiguous when it is not. A match at the same address no further on than the first
/// match can reach is the tail.
fn drop_chain_tails(accessors: Vec<Accessor<'_>>) -> Vec<Accessor<'_>> {
    /// The longest first step plus [`BASE_WINDOW`].
    const REACH: u64 = 19;
    const _: () = assert!(BASE_WINDOW == 12, "REACH is 7 + BASE_WINDOW");
    let mut head_of: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
    for a in &accessors {
        head_of
            .entry(a.base_va)
            .and_modify(|h| *h = (*h).min(a.index_scale_va))
            .or_insert(a.index_scale_va);
    }
    accessors
        .into_iter()
        .filter(|a| {
            let head = head_of.get(&a.base_va).copied().unwrap_or(a.index_scale_va);
            !(1..=REACH).contains(&a.index_scale_va.saturating_sub(head))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Accessor, drop_chain_tails, match_index_scale};
    use crate::idiom::code::Code;

    /// A row address for 28-byte rows, then padding.
    fn times_seven_rows(base: u32) -> Vec<u8> {
        let mut bytes = vec![
            0x8D, 0x04, 0xF5, 0, 0, 0, 0, 0x2B, 0xC6, 0x5E, 0x8D, 0x04, 0x85,
        ];
        bytes.extend_from_slice(&base.to_le_bytes());
        bytes.extend_from_slice(&[0x90; 16]);
        bytes
    }

    /// A row length built in several steps is read whole. **Fails if** a first step that starts
    /// from zero is taken as the whole row address.
    #[test]
    fn a_zero_displacement_scaled_add_starts_a_times_seven_chain() {
        const BASE: u32 = 0x00A1_B2C4;
        let bytes = times_seven_rows(BASE);
        let found = match_index_scale(Code::new(&bytes), 0, 4, 4096).expect("a row address");
        assert_eq!(
            (found.index_reg, found.stride, found.base_va),
            (6, 28, BASE)
        );
    }

    /// The last step alone, 10 bytes past the first over the same address, is its tail and is
    /// dropped; a match further on than the first can reach stays. **Fails if** the tail window
    /// stops short of 10 bytes.
    #[test]
    fn a_tail_ten_bytes_past_its_head_is_dropped() {
        let at = |va: u64, stride: u32| Accessor {
            count: 15,
            stride,
            base_va: 0x00A1_B2C4,
            index_scale_va: va,
            assert_line: None,
            assert_file: None,
            assert_file_va: None,
            assert_expr: None,
            selector: None,
        };
        let kept = drop_chain_tails(vec![at(0x1000, 28), at(0x100A, 4), at(0x1040, 4)]);
        let vas: Vec<(u64, u32)> = kept.iter().map(|a| (a.index_scale_va, a.stride)).collect();
        assert_eq!(vas, [(0x1000, 28), (0x1040, 4)]);
    }

    /// A row address with a shift of `shift`, then padding.
    fn row_address(shift: u8, base: u32) -> Vec<u8> {
        let mut bytes = vec![0x8D, 0x04, 0x76, 0xC1, 0xE0, shift, 0x05];
        bytes.extend_from_slice(&base.to_le_bytes());
        bytes.extend_from_slice(&[0x90; 16]);
        bytes
    }

    /// **A shift is stepped over whole**, whatever its amount. **Fails if** the completion loop
    /// advances one byte past a recognised shift and reads the amount as an instruction.
    #[test]
    fn a_shift_of_five_through_eax_keeps_the_real_base() {
        const BASE: u32 = 0x00A1_B2C4;
        for (shift, stride) in [(4_u8, 48_u32), (5, 96)] {
            let bytes = row_address(shift, BASE);
            let found = match_index_scale(Code::new(&bytes), 0, 1, 4096).expect("a row address");
            assert_eq!(
                (found.stride, found.base_va),
                (stride, BASE),
                "shift {shift}"
            );
        }
    }

    /// A table of floats read straight by its index is found; a write of the same shape is not.
    /// **Fails if** the read is not recognised.
    #[test]
    fn a_float_loaded_by_its_index_is_a_row_address() {
        const BASE: u32 = 0x00A1_B2C4;
        let float_load = |reg: u8| {
            let mut bytes = vec![0xD9, 0x04 | (reg << 3), 0xB5];
            bytes.extend_from_slice(&BASE.to_le_bytes());
            bytes.extend_from_slice(&[0x90; 16]);
            bytes
        };
        let found =
            match_index_scale(Code::new(&float_load(0)), 0, 1, 4096).expect("a row address");
        assert_eq!((found.index_reg, found.stride, found.base_va), (6, 4, BASE));
        assert!(
            match_index_scale(Code::new(&float_load(2)), 0, 1, 4096).is_none(),
            "the /2 store form"
        );
    }
}
