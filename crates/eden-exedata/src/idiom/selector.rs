//! The second kind of table user: a function that takes a choice and hands back the row count and
//! the address of one of several tables.
//!
//! The tables it hands out have no bounds check of their own, so [`super::accessor`] cannot see
//! them.
//!
//! **The order in the code is not the order of the choices**, so each table is keyed on its
//! choice, never on its position. Only the one shape is recognised; another one reports "not
//! there" rather than guess.

use crate::pe::PeImage;

use super::accessor::{Accessor, MAX_COUNT, MIN_COUNT, scan_assert_operands};
use super::code::Code;

/// How far the search looks for the row count after a case starts. Deliberately shorter than one
/// case, so a misread jump cannot run on into the *next* case and give a plausible count and
/// address belonging to a different choice.
const SELECTOR_CASE_WINDOW: i64 = 12;

/// One step of the choice test.
struct SubtractBranch {
    delta: u64,
    /// Offset within the section of the case. May be negative, which is why it is signed.
    target: i64,
    len: usize,
}

fn match_subtract_branch(code: Code<'_>, i: usize) -> Option<SubtractBranch> {
    let n = i64::try_from(code.len()).ok()?;
    let start = i64::try_from(i).ok()?;
    let (delta, k) =
        if start.checked_add(3)? <= n && code.is(i, 0x83) && code.is(i.saturating_add(1), 0xE8) {
            (u64::from(code.u8(i.checked_add(2)?)?), i.checked_add(3)?)
        } else if start.checked_add(5)? <= n && code.is(i, 0x2D) {
            (u64::from(code.u32(i.checked_add(1)?)?), i.checked_add(5)?)
        } else {
            return None;
        };
    let k_i64 = i64::try_from(k).ok()?;
    if k_i64.checked_add(2)? <= n && code.is(k, 0x74) {
        let disp = i64::from(code.i8(k.checked_add(1)?)?);
        return Some(SubtractBranch {
            delta,
            target: k_i64.checked_add(2)?.checked_add(disp)?,
            len: k.checked_add(2)?.checked_sub(i)?,
        });
    }
    if k_i64.checked_add(6)? <= n && code.is(k, 0x0F) && code.is(k.checked_add(1)?, 0x84) {
        let disp = i64::from(code.i32(k.checked_add(2)?)?);
        return Some(SubtractBranch {
            delta,
            target: k_i64.checked_add(6)?.checked_add(disp)?,
            len: k.checked_add(6)?.checked_sub(i)?,
        });
    }
    None
}

/// One case: the row count and the table's address. The count is searched for rather than
/// required at the case's start.
struct CaseBody {
    count: u32,
    base_va: u32,
    count_op: usize,
}

fn match_selector_case(code: Code<'_>, t: i64) -> Option<CaseBody> {
    let n = i64::try_from(code.len()).ok()?;
    let from = t.max(0);
    let to = t
        .saturating_add(SELECTOR_CASE_WINDOW)
        .min(n.saturating_sub(6));
    let mut j = from;
    while j < to {
        let ju = usize::try_from(j).ok()?;
        if !code.is(ju, 0xC7) {
            j = j.checked_add(1)?;
            continue;
        }
        let modrm = code.u8(ju.checked_add(1)?)?;
        if modrm & 0xF8 != 0 || matches!(modrm & 7, 4 | 5) {
            j = j.checked_add(1)?;
            continue;
        }
        let k = ju.checked_add(6)?;
        if i64::try_from(k).ok()?.checked_add(5)? > n || !code.is(k, 0xB8) {
            return None;
        }
        let tail_start = k.checked_add(5)?;
        let tail_end = k.checked_add(13)?.min(code.len());
        let mut returns = false;
        for x in tail_start..tail_end {
            if code.is(x, 0xC3) {
                returns = true;
                break;
            }
        }
        if !returns {
            return None;
        }
        return Some(CaseBody {
            count: code.u32(ju.checked_add(2)?)?,
            base_va: code.u32(k.checked_add(1)?)?,
            count_op: ju,
        });
    }
    None
}

/// Every function that hands out one of several tables.
///
/// `MIN_ARMS` is 2 because a lone choice test is ordinary code and appears everywhere; a chain
/// of them that all end in a count and an address is not.
///
/// Nothing states the row length here. It is taken as 4, and the check on where the table ends
/// covers it.
pub(crate) fn scan_selector_accessors<'a>(image: &PeImage<'a>) -> Vec<Accessor<'a>> {
    const MIN_ARMS: usize = 2;
    let mut out = Vec::new();
    for (sec_va, bytes) in image.code_sections() {
        let code = Code::new(bytes);
        let n = code.len();
        let mut i = 0usize;
        while i < n.saturating_sub(5) {
            if match_subtract_branch(code, i).is_none() {
                i = i.saturating_add(1);
                continue;
            }
            let mut arms: Vec<(u64, i64, usize)> = Vec::new(); // (choice, case, offset of the test)
            let mut selector = 0u64;
            let mut j = i;
            while let Some(step) = match_subtract_branch(code, j) {
                selector = selector.wrapping_add(step.delta);
                arms.push((selector, step.target, j));
                let Some(next) = j.checked_add(step.len) else {
                    break;
                };
                j = next;
            }
            let bodies: Vec<Option<CaseBody>> = arms
                .iter()
                .map(|&(_, t, _)| match_selector_case(code, t))
                .collect();
            if arms.len() >= MIN_ARMS && bodies.iter().all(Option::is_some) {
                // The check's texts sit before the first case.
                let first = arms.iter().map(|&(_, t, _)| t).min().unwrap_or(0);
                let ops =
                    scan_assert_operands(image, code, usize::try_from(first.max(0)).unwrap_or(0));
                for (&(sel, _, _), body) in arms.iter().zip(bodies.iter().flatten()) {
                    let base_va = u64::from(body.base_va);
                    if !(MIN_COUNT..=MAX_COUNT).contains(&body.count) || !image.contains_va(base_va)
                    {
                        continue;
                    }
                    out.push(Accessor {
                        count: body.count,
                        stride: 4,
                        base_va,
                        // No row calculation exists here: this is where the count is stored.
                        index_scale_va: offset_va(sec_va, body.count_op),
                        assert_line: ops.line,
                        assert_file: ops.file,
                        assert_file_va: ops.file_va,
                        assert_expr: ops.expr,
                        selector: Some(u32::try_from(sel).unwrap_or(u32::MAX)),
                    });
                }
            }
            i = j.max(i.saturating_add(1));
        }
    }
    out
}

fn offset_va(sec_va: u64, offset: usize) -> u64 {
    sec_va.saturating_add(u64::try_from(offset).unwrap_or(u64::MAX))
}
