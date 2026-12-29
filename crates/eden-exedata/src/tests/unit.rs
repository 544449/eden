//! Unit tests for the table search, on hand-built images, so they run without the retail
//! executables and each fails for exactly one reason.

use crate::idiom::{self, FindOptions};
use crate::pe::{PeError, PeImage};

use super::malformed::{PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

const IMAGE_BASE: u64 = 0x0040_0000;
const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2000;
const DATA_RVA: u32 = 0x3000;

/// The row address by multiplication.
fn multiply_index(stride: u32) -> Vec<u8> {
    let mut out = vec![0x69, 0xC6];
    out.extend_from_slice(&stride.to_le_bytes());
    out
}

/// The row address by a shift and an add.
fn shift_index(shift: u8, base: u32) -> Vec<u8> {
    let mut out = vec![0xC1, 0xE6, shift, 0x81, 0xC6];
    out.extend_from_slice(&base.to_le_bytes());
    out
}

/// The row address for stride 20 in two steps, with **no multiplication**.
fn scaled_index_chain(base: u32) -> Vec<u8> {
    let mut out = vec![0x8D, 0x04, 0xB6, 0x8D, 0x04, 0x85];
    out.extend_from_slice(&base.to_le_bytes());
    out
}

/// A read by index, which returns the *value*, not a pointer.
fn scaled_value_load(base: u32) -> Vec<u8> {
    let mut out = vec![0x8B, 0x04, 0x8D];
    out.extend_from_slice(&base.to_le_bytes());
    out
}

/// An add of the start address.
fn add_base(base: u32) -> Vec<u8> {
    let mut out = vec![0x05];
    out.extend_from_slice(&base.to_le_bytes());
    out
}

/// One made-up table user: the count check, the texts beside it, then the caller's row address.
struct Synth {
    /// Which value is checked against `count`.
    count: u8,
    index_reg: u8,
    line: u32,
    file_offset: u32,
    expr_offset: u32,
    /// The row address bytes, already assembled.
    scale: Vec<u8>,
}

impl Synth {
    fn emit(&self, out: &mut Vec<u8>) {
        out.push(0x83);
        out.push(0xF8 | self.index_reg);
        out.push(self.count);
        out.extend_from_slice(&[0x72, 0x11]);
        out.push(0x68);
        out.extend_from_slice(&self.line.to_le_bytes());
        out.push(0xBA);
        out.extend_from_slice(
            &(u32::try_from(IMAGE_BASE).expect("fits") + RDATA_RVA + self.file_offset)
                .to_le_bytes(),
        );
        out.push(0xB9);
        out.extend_from_slice(
            &(u32::try_from(IMAGE_BASE).expect("fits") + RDATA_RVA + self.expr_offset)
                .to_le_bytes(),
        );
        out.extend_from_slice(&[0xE8, 0, 0, 0, 0]);
        out.extend_from_slice(&self.scale);
        out.push(0xC3);
        out.extend_from_slice(&[0x90; 16]);
    }
}

/// Padding before the first table user.
///
/// The backward search for the count does not reach section offset 0, so a fixture needs bytes
/// before its first table user.
fn leading_padding() -> Vec<u8> {
    vec![0x90; 32]
}

/// A `.rdata` string pool, returning each string's offset within it.
struct Strings {
    bytes: Vec<u8>,
}

impl Strings {
    fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    fn add(&mut self, text: &str) -> u32 {
        let at = u32::try_from(self.bytes.len()).expect("small");
        self.bytes.extend_from_slice(text.as_bytes());
        self.bytes.push(0);
        at
    }
}

/// Build an image holding `accessors` in `.text`, `strings` in `.rdata`, and
/// `data_len` bytes of non-textual `.data`.
fn image(accessors: &[Synth], strings: Strings, data_len: usize) -> Vec<u8> {
    let mut code = leading_padding();
    for a in accessors {
        a.emit(&mut code);
    }
    PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, strings.bytes)
        .section(
            *b".data\0\0\0",
            DATA_RVA,
            SCN_INIT_READ,
            (0..data_len)
                .map(|i| u8::try_from(i % 7).unwrap_or(0))
                .collect(),
        )
        .build()
}

/// Every shape of row address the search knows is located by name. Fails when only
/// multiplications are recognised: the two-step row has none.
#[test]
fn each_index_expression_shape_locates_its_table() {
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let cases: [(&str, u32, u32, Vec<u8>, u8); 4] = [
        (
            "s_multiply",
            10,
            16,
            [multiply_index(16), add_base(base)].concat(),
            6,
        ),
        ("s_shift", 10, 16, shift_index(4, base), 6),
        ("s_chain", 8, 20, scaled_index_chain(base), 6),
        ("s_scaled", 40, 4, scaled_value_load(base), 1),
    ];
    for (name, count, stride, scale, index_reg) in cases {
        let mut strings = Strings::new();
        let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
        let expr_offset = strings.add(&format!("index < arrsize({name})"));
        let bytes = image(
            &[Synth {
                count: u8::try_from(count).expect("small"),
                index_reg,
                line: 4242,
                file_offset,
                expr_offset,
                scale,
            }],
            strings,
            0x400,
        );
        let img = PeImage::parse(&bytes).expect("a valid PE32");
        let table = idiom::find(&img, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(table.count, count, "{name}");
        assert_eq!(table.stride, stride, "{name}");
        assert_eq!(table.base_va, u64::from(base), "{name}");
        assert_eq!(table.bytes.len(), (count * stride) as usize, "{name}");
        assert_eq!(table.assert_line, Some(4242), "{name}");
        assert_eq!(
            table.assert_file,
            Some(r"P:\Code\Gw\Const\ConstTest.cpp"),
            "{name}"
        );
    }
}

/// The program opened once reads a table as the per-image find does, from one search, and a
/// second open of the same file is the same program.
#[test]
fn the_opened_program_finds_what_the_image_finds() {
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_multiply)");
    let bytes = image(
        &[Synth {
            count: 10,
            index_reg: 6,
            line: 4242,
            file_offset,
            expr_offset,
            scale: [multiply_index(16), add_base(base)].concat(),
        }],
        strings,
        0x400,
    );
    let path = std::env::temp_dir().join(format!("eden-program-{}.exe", std::process::id()));
    std::fs::write(&path, &bytes).expect("write");
    let program = crate::program::open(&path).expect("open");
    let again = crate::program::open(&path).expect("open again");
    assert!(std::ptr::eq(program, again), "one program per read");
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let by_image = idiom::find(&img, "s_multiply").expect("image");
    let by_program = program.find("s_multiply").expect("program");
    assert_eq!(by_program.bytes, by_image.bytes);
    assert_eq!(
        (by_program.count, by_program.stride, by_program.base_va),
        (by_image.count, by_image.stride, by_image.base_va)
    );
    let _ = std::fs::remove_file(&path);
}

/// A name nothing in the image carries is `NotFound`, not a stride-matched guess.
#[test]
fn an_absent_name_is_not_found_rather_than_approximated() {
    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_present)");
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let bytes = image(
        &[Synth {
            count: 10,
            index_reg: 6,
            line: 1,
            file_offset,
            expr_offset,
            scale: [multiply_index(16), add_base(base)].concat(),
        }],
        strings,
        0x400,
    );
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let err = idiom::find(&img, "s_absent").expect_err("nothing asserts on that name");
    assert!(
        matches!(err, idiom::IdiomError::NotFound { accessors: 1, .. }),
        "{err}"
    );
}

/// Two distinct arrays answering to one name, with neither extent landing on a
/// boundary the image defines, is refused rather than coin-tossed.
#[test]
fn two_readings_of_one_name_are_refused_rather_than_guessed() {
    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_twice)");
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let synth = |count: u8, base: u32| Synth {
        count,
        index_reg: 6,
        line: 1,
        file_offset,
        expr_offset,
        scale: [multiply_index(16), add_base(base)].concat(),
    };
    let bytes = image(&[synth(10, base), synth(10, base + 0x100)], strings, 0x400);
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let err = idiom::find(&img, "s_twice").expect_err("two bases, neither self-validating");
    assert!(
        matches!(
            err,
            idiom::IdiomError::Ambiguous {
                readings: 2,
                self_validating: 0,
                ..
            }
        ),
        "{err}"
    );
}

/// An extent that runs past its section's bytes is a required-check failure,
/// not a short read.
#[test]
fn an_extent_past_the_section_fails_a_required_check() {
    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_huge)");
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let bytes = image(
        &[Synth {
            // 200 * 0x1000 = 800 KiB out of a 0x400-byte .data section.
            count: 200,
            index_reg: 6,
            line: 1,
            file_offset,
            expr_offset,
            scale: [multiply_index(0x1000), add_base(base)].concat(),
        }],
        strings,
        0x400,
    );
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let err = idiom::find(&img, "s_huge").expect_err("the extent leaves the section");
    let idiom::IdiomError::CheckFailed { report, .. } = &err else {
        panic!("expected a check failure, got {err}");
    };
    assert_eq!(
        report.check("extent-within-section").map(|c| c.outcome),
        Some(idiom::Outcome::Fail),
        "{report}"
    );
    // The survey still reports it rather than dropping it.
    let scanned = idiom::scan(&img);
    assert_eq!(scanned.len(), 1, "scan reports, find refuses");
    assert!(scanned[0].bytes.is_empty(), "no bytes are emitted for it");
}

/// `arrsize(NAME)` is extracted from the check text and nothing else is.
#[test]
fn the_arrsize_key_is_read_out_of_the_expression() {
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let cases = [
        ("index < arrsize(s_plain)", Some("s_plain")),
        ("i < arrsize( s_spaced )", Some("s_spaced")),
        ("x < arrsize(ns::s_scoped)", Some("ns::s_scoped")),
        ("color < ITEM_COLORS", None),
        ("n < arrsize()", None),
        ("n < arrsize(9bad)", None),
    ];
    for (expr, expected) in cases {
        let mut strings = Strings::new();
        let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
        let expr_offset = strings.add(expr);
        let bytes = image(
            &[Synth {
                count: 10,
                index_reg: 6,
                line: 1,
                file_offset,
                expr_offset,
                scale: [multiply_index(16), add_base(base)].concat(),
            }],
            strings,
            0x400,
        );
        let img = PeImage::parse(&bytes).expect("a valid PE32");
        let scanned = idiom::scan(&img);
        match expected {
            None => assert!(
                scanned.is_empty(),
                "{expr:?} names no array, so the scan must carry no entry for it"
            ),
            Some(name) => {
                assert_eq!(scanned.len(), 1, "{expr:?}");
                assert_eq!(scanned[0].name, name, "{expr:?}");
            }
        }
    }
}

/// The build number is `None` rather than picked when more than one place matches.
///
/// **Two candidates are not unique even when they hold the same number.** A second place means
/// the search is no longer identifying this build, and a value that happens to agree today would
/// be a coincidence relied on.
#[test]
fn a_non_unique_build_id_signature_is_not_claimed() {
    let sig = |value: u32| {
        let mut out = vec![0xCC, 0xB8];
        out.extend_from_slice(&value.to_le_bytes());
        out.extend_from_slice(&[0xC3, 0xCC]);
        out
    };
    let one = PeBuilder::with_code([vec![0x90; 16], sig(0x97B1), vec![0x90; 16]].concat()).build();
    let img = PeImage::parse(&one).expect("a valid PE32");
    assert_eq!(idiom::build_id(&img), Some(idiom::BuildId(0x97B1)));

    let two =
        PeBuilder::with_code([vec![0x90; 16], sig(0x97B1), vec![0x90; 16], sig(0x97E1)].concat())
            .build();
    let img = PeImage::parse(&two).expect("a valid PE32");
    assert_eq!(
        idiom::build_id(&img),
        None,
        "two candidates, so not claimed"
    );

    let same =
        PeBuilder::with_code([vec![0x90; 16], sig(0x97B1), vec![0x90; 16], sig(0x97B1)].concat())
            .build();
    let img = PeImage::parse(&same).expect("a valid PE32");
    assert_eq!(
        idiom::build_id(&img),
        None,
        "two sites holding the same number are still two candidates"
    );

    // A value outside the plausible range is not a build number.
    let low = PeBuilder::with_code([vec![0x90; 16], sig(0x0001)].concat()).build();
    let img = PeImage::parse(&low).expect("a valid PE32");
    assert_eq!(idiom::build_id(&img), None);
}

/// `contains_rva` and `has_raw_bytes` are different questions.
#[test]
fn the_virtual_and_raw_extents_are_asked_separately() {
    let bytes = PeBuilder::new()
        .section(*b".data\0\0\0", DATA_RVA, SCN_INIT_READ, vec![0u8; 0x100])
        .build();
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let section = img.sections().next().expect("one section");
    assert_eq!(section.virtual_size, 0x100);
    assert_eq!(section.raw_size, 0x200, "raw data is padded up to 0x200");
    assert!(section.has_raw_bytes(DATA_RVA, 0x180));
    assert!(
        !section.contains_rva(DATA_RVA, 0x180),
        "0x180 bytes exist in the file but are past the section's virtual end; \
         accepting them would read the padding as data"
    );
    assert!(matches!(
        img.read_va(IMAGE_BASE + u64::from(DATA_RVA), 0x180),
        Err(PeError::Unmapped { .. })
    ));
}

/// A relocation-bearing extent is refused by default and emitted, with fixups,
/// only when the caller asks.
#[test]
fn fixups_are_recorded_as_blob_offset_and_target_rva() {
    // .data holds two absolute pointers back into .rdata.
    let target = u32::try_from(IMAGE_BASE).expect("fits") + RDATA_RVA + 4;
    let mut data = Vec::new();
    data.extend_from_slice(&target.to_le_bytes());
    data.extend_from_slice(&target.to_le_bytes());
    data.resize(0x100, 0x01);

    // One relocation block over page DATA_RVA with two HIGHLOW entries.
    let mut reloc = Vec::new();
    reloc.extend_from_slice(&DATA_RVA.to_le_bytes());
    reloc.extend_from_slice(&16u32.to_le_bytes()); // 8 header + 4 entries
    reloc.extend_from_slice(&0x3000u16.to_le_bytes()); // type 3, offset 0
    reloc.extend_from_slice(&0x3004u16.to_le_bytes()); // type 3, offset 4
    reloc.extend_from_slice(&0u16.to_le_bytes()); // ABSOLUTE padding
    reloc.extend_from_slice(&0u16.to_le_bytes());
    let reloc_len = u32::try_from(reloc.len()).expect("small");

    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_ptrs)");
    let base = u32::try_from(IMAGE_BASE).expect("fits") + DATA_RVA;
    let mut code = leading_padding();
    Synth {
        count: 2,
        index_reg: 6,
        line: 7,
        file_offset,
        expr_offset,
        scale: [multiply_index(4), add_base(base)].concat(),
    }
    .emit(&mut code);

    let mut builder = PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, strings.bytes)
        .section(*b".data\0\0\0", DATA_RVA, SCN_INIT_READ, data)
        .section(*b".reloc\0\0", 0x4000, SCN_INIT_READ, reloc);
    builder.reloc_dir = (0x4000, reloc_len);
    let bytes = builder.build();
    let img = PeImage::parse(&bytes).expect("a valid PE32");

    let err = idiom::find(&img, "s_ptrs").expect_err("2 * 4 bytes hold two fixups");
    assert!(matches!(
        err,
        idiom::IdiomError::CheckFailed { failed: 1, .. }
    ));

    let table = idiom::find_with(
        &img,
        "s_ptrs",
        FindOptions {
            allow_relocations: true,
        },
    )
    .expect("emitted with its fixups recorded");
    assert_eq!(table.fixups.len(), 2);
    assert_eq!(table.fixups[0].blob_offset, 0);
    assert_eq!(table.fixups[1].blob_offset, 4);
    for f in &table.fixups {
        assert_eq!(
            f.target_rva,
            RDATA_RVA + 4,
            "a fixup records an RVA, never a VA: a VA means nothing outside the \
             process the image was written for"
        );
    }
}

/// A table whose last entry reads as text is refused: the count overran the
/// array and walked into the string pool that follows it.
#[test]
fn a_count_that_walks_into_the_string_pool_is_refused() {
    let mut strings = Strings::new();
    let file_offset = strings.add(r"P:\Code\Gw\Const\ConstTest.cpp");
    let expr_offset = strings.add("index < arrsize(s_overrun)");
    // The array sits in .rdata immediately before a long ASCII run.
    let base_offset = u32::try_from(strings.bytes.len()).expect("small");
    let base = u32::try_from(IMAGE_BASE).expect("fits") + RDATA_RVA + base_offset;
    strings.bytes.extend_from_slice(&[0u8; 32]);
    strings.bytes.extend_from_slice(b"AAAAAAAAAAAAAAAA");

    let mut code = leading_padding();
    Synth {
        count: 3,
        index_reg: 6,
        line: 9,
        file_offset,
        expr_offset,
        scale: [multiply_index(16), add_base(base)].concat(),
    }
    .emit(&mut code);

    let bytes = PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, strings.bytes)
        .build();
    let img = PeImage::parse(&bytes).expect("a valid PE32");
    let err = idiom::find(&img, "s_overrun").expect_err("the third entry is 16 'A's");
    let idiom::IdiomError::CheckFailed { report, .. } = &err else {
        panic!("expected a check failure, got {err}");
    };
    assert_eq!(
        report.check("last-entry-is-not-text").map(|c| c.outcome),
        Some(idiom::Outcome::Fail),
        "{report}"
    );
}

/// The allocation figures in `lib.rs`'s module docs are **measurements**, and this is where they
/// are checked. If a field is added to `Accessor` this fails and the doc gets corrected with it.
#[test]
fn the_documented_allocation_figures_hold() {
    assert_eq!(core::mem::size_of::<crate::pe::Fixup>(), 8, "Fixup");
    assert_eq!(
        core::mem::size_of::<crate::idiom::accessor::Accessor<'_>>(),
        88,
        "one accessor entry"
    );
}
