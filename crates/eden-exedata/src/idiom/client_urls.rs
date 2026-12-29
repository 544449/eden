//! The client's URL table and its language abbreviations, found by the check text the program
//! keeps beside each.
//!
//! Each table is found through the range check in front of its use (the checks' texts are
//! `URLS_EXPR` and `LANGUAGES_EXPR`), which gives the row count, and the first read of the table
//! after it, which gives its address. A URL row is `{u32 kind, char *text}`; an abbreviation row
//! is one pointer. Every place that reaches a read must name the same table. The row count
//! follows the build, and the ids move with it.
//!
//! The URL rows sit in initialised, writable data (their bytes in the file are their starting
//! values); every string they point at is constant data.

use crate::pe::PeImage;

/// The highest row kind: the "no URL" row's.
pub const URL_KIND_MAX: u32 = 8;
/// The two check texts.
const URLS_EXPR: &str = "urlId < arrsize(s_urls)";
const LANGUAGES_EXPR: &str = "(unsigned)language < arrsize(s_languageAbbrev)";
/// The longest expression read back.
const EXPR_LIMIT: u32 = 64;
/// The longest row text accepted (a NUL must come before it).
const TEXT_LIMIT: u32 = 512;
/// How far after a check the table's address is looked for.
const LOAD_WINDOW: usize = 0x80;
// The bytes the search looks for.
const COUNT_COMPARE: u8 = 0x83;
const BRANCH_BELOW: u8 = 0x72;
const LINE_IMM32: u8 = 0x68;
const EXPR_IMM32: u8 = 0xB9;
const FILE_IMM32: u8 = 0xBA;
const ASSERT_CALL: u8 = 0xE8;
const REG_LOAD: u8 = 0x8B;

/// The URL table and the abbreviations, borrowed from the caller's image
/// buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientUrls<'a> {
    /// One `(kind, text)` per url id, id 0 first; a null text is empty.
    pub rows: Vec<(u32, &'a [u8])>,
    /// One abbreviation per text language.
    pub languages: Vec<&'a [u8]>,
}

/// Why the tables could not be read.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClientUrlsError {
    /// No check with that text is followed by a table read.
    #[error("no bound check on {expr} reaches a table")]
    NotFound {
        /// The expression searched for.
        expr: &'static str,
    },
    /// The places found name different tables.
    #[error("{readings} different tables for {expr}; refusing rather than guessing")]
    Ambiguous {
        /// The expression searched for.
        expr: &'static str,
        /// Distinct `(count, table)` readings.
        readings: usize,
    },
    /// A row is not initialised data, has an unknown kind, or points at no
    /// constant string.
    #[error("the table at {va:#010x} does not read as rows")]
    Malformed {
        /// The table's address.
        va: u32,
    },
}

/// Finds and reads both tables.
///
/// # Errors
///
/// Each [`ClientUrlsError`] variant; see the module docs.
pub fn client_urls<'a>(image: &PeImage<'a>) -> Result<ClientUrls<'a>, ClientUrlsError> {
    let (count, table) = locate(image, URLS_EXPR, 3)?;
    let malformed = ClientUrlsError::Malformed { va: table };
    let rows = initialised(image, table, count, 8)
        .ok_or_else(|| malformed.clone())?
        .as_chunks::<8>()
        .0
        .iter()
        .map(|row| {
            let [k0, k1, k2, k3, p0, p1, p2, p3] = *row;
            let kind = u32::from_le_bytes([k0, k1, k2, k3]);
            let text = u32::from_le_bytes([p0, p1, p2, p3]);
            let text = if text == 0 {
                Some(&[][..])
            } else {
                string(image, text)
            };
            text.filter(|_| kind <= URL_KIND_MAX).map(|t| (kind, t))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(malformed)?;
    let (count, table) = locate(image, LANGUAGES_EXPR, 2)?;
    let malformed = ClientUrlsError::Malformed { va: table };
    let languages = initialised(image, table, count, 4)
        .ok_or_else(|| malformed.clone())?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| string(image, u32::from_le_bytes(*p)).filter(|t| !t.is_empty()))
        .collect::<Option<Vec<_>>>()
        .ok_or(malformed)?;
    Ok(ClientUrls { rows, languages })
}

/// The one `(count, table)` the checks on `expr` name; `scale_bits` tells the row length (2 = 4
/// bytes, 3 = 8).
fn locate(
    image: &PeImage<'_>,
    expr: &'static str,
    scale_bits: u8,
) -> Result<(u32, u32), ClientUrlsError> {
    let mut readings: Vec<(u32, u32)> = Vec::new();
    for (_, code) in image.code_sections() {
        for at in 0..code.len() {
            let Some((count, expr_va, rest)) = check(code.get(at..).unwrap_or_default()) else {
                continue;
            };
            if image.cstring_va(u64::from(expr_va), EXPR_LIMIT) != expr.as_bytes() {
                continue;
            }
            if let Some(table) = load(rest, scale_bits)
                && !readings.contains(&(count, table))
            {
                readings.push((count, table));
            }
        }
    }
    match readings[..] {
        [one] => Ok(one),
        [] => Err(ClientUrlsError::NotFound { expr }),
        _ => Err(ClientUrlsError::Ambiguous {
            expr,
            readings: readings.len(),
        }),
    }
}

/// A range check at the start of `w`: its count, its text's address and the bytes after it. The
/// count is 1 to 127.
pub(super) fn check(w: &[u8]) -> Option<(u32, u32, &[u8])> {
    let [compare_op, modrm, count, branch_op, _, line_op] = *w.first_chunk::<6>()?;
    let compare = compare_op == COUNT_COMPARE && modrm & 0xF8 == 0xF8 && (1..0x80).contains(&count);
    if !(compare && branch_op == BRANCH_BELOW && line_op == LINE_IMM32) {
        return None;
    }
    let rest = w.get(10..)?;
    let (first, a, rest) = operand(rest)?;
    let (second, b, rest) = operand(rest)?;
    let expr = match (first, second) {
        (EXPR_IMM32, FILE_IMM32) => a,
        (FILE_IMM32, EXPR_IMM32) => b,
        _ => return None,
    };
    let (call_op, _, rest) = operand(rest)?;
    (call_op == ASSERT_CALL).then_some((u32::from(count), expr, rest))
}

/// One byte, the address after it and the bytes after that.
fn operand(w: &[u8]) -> Option<(u8, u32, &[u8])> {
    let (&op, rest) = w.split_first()?;
    let (imm, rest) = rest.split_first_chunk::<4>()?;
    Some((op, u32::from_le_bytes(*imm), rest))
}

/// The table of the first read by index in `w`'s first [`LOAD_WINDOW`] bytes.
fn load(w: &[u8], scale_bits: u8) -> Option<u32> {
    let sib = (scale_bits << 6) | 0x05;
    w.windows(7).take(LOAD_WINDOW).find_map(|i| {
        let [op, modrm, s, d0, d1, d2, d3] = *i.first_chunk::<7>()?;
        (op == REG_LOAD && modrm & 0xC7 == 0x04 && s & 0xC7 == sib)
            .then(|| u32::from_le_bytes([d0, d1, d2, d3]))
    })
}

/// `count` entries of `stride` bytes at `va`, from initialised data that is
/// in the file.
pub(super) fn initialised<'a>(
    image: &PeImage<'a>,
    va: u32,
    count: u32,
    stride: u32,
) -> Option<&'a [u8]> {
    let len = count.checked_mul(stride)?;
    let section = image.section_for_va(u64::from(va), len)?;
    let rva = u32::try_from(u64::from(va).checked_sub(image.image_base())?).ok()?;
    (section.initialized_data && section.has_raw_bytes(rva, len))
        .then(|| image.read_va(u64::from(va), len).ok())
        .flatten()
}

/// The printable, NUL-terminated string at `va` in constant data.
fn string<'a>(image: &PeImage<'a>, va: u32) -> Option<&'a [u8]> {
    super::initializer::const_bytes(image, va, 1)?;
    let text = image.cstring_va(u64::from(va), TEXT_LIMIT);
    let terminated = text.len() < usize::try_from(TEXT_LIMIT).ok()?;
    (terminated && text.iter().all(|b| (0x20..0x7F).contains(b))).then_some(text)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        clippy::indexing_slicing,
        reason = "test fixtures over a small synthetic image"
    )]

    use super::*;
    use crate::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

    /// `.data`: initialised data, read, write.
    const SCN_DATA: u32 = 0xC000_0040;
    const RDATA_RVA: u32 = 0x2000;
    const DATA_RVA: u32 = 0x3000;
    const RDATA: u32 = IMAGE_BASE + RDATA_RVA;
    const DATA: u32 = IMAGE_BASE + DATA_RVA;
    /// `.rdata`: the two expressions, then made-up texts.
    const URLS_EXPR_VA: u32 = RDATA;
    const LANGUAGES_EXPR_VA: u32 = RDATA + 0x20;
    const TEXTS_VA: u32 = RDATA + 0x60;
    const TEXTS: [&[u8]; 4] = [b"page", b"https://example.invalid", b"aa", b"bb"];
    /// `.data`: the rows, then the abbreviation pointers.
    const ROWS_VA: u32 = DATA;
    const LANGUAGES_VA: u32 = DATA + 0x40;

    /// The `.rdata` address of `TEXTS[i]` (each in a 0x20-byte slot).
    fn text_va(i: usize) -> u32 {
        TEXTS_VA + 0x20 * i as u32
    }

    /// A range check on `expr` (the text first or second), filler, and the read of `table`.
    fn site(count: u8, expr: u32, expr_first: bool, scale_sib: u8, table: u32) -> Vec<u8> {
        let mut c = vec![COUNT_COMPARE, 0xF8, count, BRANCH_BELOW, 0x14, LINE_IMM32];
        c.extend_from_slice(&0x1c4_u32.to_le_bytes());
        let pair = [(EXPR_IMM32, expr), (FILE_IMM32, RDATA + 0x40)];
        let pair = if expr_first { pair } else { [pair[1], pair[0]] };
        for (op, imm) in pair {
            c.push(op);
            c.extend_from_slice(&imm.to_le_bytes());
        }
        c.push(ASSERT_CALL);
        c.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(c.len(), 25, "the compare to the end of the call");
        // Filler, then the read.
        c.extend_from_slice(&[0x8B, 0x45, 0xEC, REG_LOAD, 0x0C, scale_sib]);
        c.extend_from_slice(&table.to_le_bytes());
        c
    }

    /// `code` in `.text`; `rows` of `(kind, text address)` in `.data`.
    fn image(code: &[Vec<u8>], rows: &[(u32, u32)]) -> Vec<u8> {
        let mut text = vec![0xCC; 16];
        for c in code {
            text.extend_from_slice(c);
            text.extend_from_slice(&[0xCC; 8]);
        }
        let mut rdata = URLS_EXPR.as_bytes().to_vec();
        rdata.resize(0x20, 0);
        rdata.extend_from_slice(LANGUAGES_EXPR.as_bytes());
        rdata.resize(0x60, 0);
        for t in TEXTS {
            let at = rdata.len();
            rdata.extend_from_slice(t);
            rdata.resize(at + 0x20, 0);
        }
        let mut data = Vec::new();
        for &(kind, text) in rows {
            data.extend_from_slice(&kind.to_le_bytes());
            data.extend_from_slice(&text.to_le_bytes());
        }
        data.resize(0x40, 0);
        for i in [2, 3] {
            data.extend_from_slice(&text_va(i).to_le_bytes());
        }
        PeBuilder::new()
            .section(*b".text\0\0\0", 0x1000, SCN_CODE_EXEC_READ, text)
            .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, rdata)
            .section(*b".data\0\0\0", DATA_RVA, SCN_DATA, data)
            .build()
    }

    /// The "no URL" row (null text), then two rows with texts.
    fn rows() -> [(u32, u32); 3] {
        [(URL_KIND_MAX, 0), (1, text_va(1)), (3, text_va(0))]
    }

    fn urls_site(count: u8, table: u32) -> Vec<u8> {
        site(count, URLS_EXPR_VA, true, 0xC5, table)
    }

    fn languages_site(table: u32) -> Vec<u8> {
        site(2, LANGUAGES_EXPR_VA, false, 0x9D, table)
    }

    /// The counts come from the checks, the tables from the reads after them; either order of
    /// the check's two texts reads, and two places naming one table are one reading.
    #[test]
    fn the_bound_checks_give_the_rows_and_the_abbreviations() {
        let code = [
            urls_site(3, ROWS_VA),
            languages_site(LANGUAGES_VA),
            languages_site(LANGUAGES_VA),
        ];
        let bytes = image(&code, &rows());
        let t = client_urls(&PeImage::parse(&bytes).unwrap()).unwrap();
        assert_eq!(
            t.rows,
            vec![(URL_KIND_MAX, &b""[..]), (1, TEXTS[1]), (3, TEXTS[0])]
        );
        assert_eq!(t.languages, vec![TEXTS[2], TEXTS[3]]);
    }

    /// An unknown row kind, a text outside constant data, a missing check, or two places naming
    /// different tables are refused.
    #[test]
    fn a_bad_row_a_missing_check_or_two_tables_are_refused() {
        let refused = |code: &[Vec<u8>], rows: &[(u32, u32)]| {
            let bytes = image(code, rows);
            client_urls(&PeImage::parse(&bytes).unwrap()).unwrap_err()
        };
        let good = [urls_site(3, ROWS_VA), languages_site(LANGUAGES_VA)];
        let mut kind = rows();
        kind[1].0 = URL_KIND_MAX + 1;
        let mut text = rows();
        text[1].1 = DATA;
        for bad in [kind, text] {
            assert_eq!(
                refused(&good, &bad),
                ClientUrlsError::Malformed { va: ROWS_VA }
            );
        }
        assert_eq!(
            refused(&good[1..], &rows()),
            ClientUrlsError::NotFound {
                expr: "urlId < arrsize(s_urls)"
            }
        );
        assert_eq!(
            refused(
                &[good[0].clone(), good[1].clone(), languages_site(ROWS_VA)],
                &rows()
            ),
            ClientUrlsError::Ambiguous {
                expr: "(unsigned)language < arrsize(s_languageAbbrev)",
                readings: 2
            }
        );
    }

    /// The retail executables that hold the tables
    /// (`crate::tests::retail`; an older build without it is passed over):
    /// 53 or more rows, row 0 the "no URL" row, every kind in range, the
    /// account page's password-reset row among them; 11 abbreviations, the
    /// first `en`. At least one executable holds them.
    #[test]
    #[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
    fn every_retail_build_yields_the_url_table() {
        let Some(files) = crate::tests::retail::executables() else {
            return;
        };
        let mut read = 0;
        for path in &files {
            let file = path.display();
            let bytes = crate::tests::retail::read(path);
            let pe = PeImage::parse(&bytes).unwrap();
            let Ok(t) = client_urls(&pe) else {
                println!("{file}: no URL table");
                continue;
            };
            println!("{file}: {} rows", t.rows.len());
            assert!(t.rows.len() >= 53, "{file}");
            assert_eq!(t.rows[0], (URL_KIND_MAX, &b""[..]), "{file}");
            assert!(t.rows.iter().all(|&(k, _)| k <= URL_KIND_MAX), "{file}");
            assert!(t.rows.contains(&(1, &b"password-reset"[..])), "{file}");
            assert_eq!(t.languages.len(), 11, "{file}");
            assert_eq!(t.languages[0], b"en", "{file}");
            read += 1;
        }
        assert!(read > 0, "no executable holds the URL table");
    }
}
