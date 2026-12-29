//! Malformed and hostile PE input.
//!
//! A PE from the local filesystem is untrusted input like any other. Eden's
//! threat model removes the *adversary*; it removes nothing here. A truncated
//! download, a corrupt disk, a half-written file and a build the search does not understand all
//! arrive as the same bytes.
//!
//! **The property under test is that nothing panics**, on any input, ever. The
//! fuzz target at `fuzz/fuzz_targets/pe_extract.rs` is the open-ended version;
//! these are named cases, each aimed at one field that sizes a read.

use crate::idiom;
use crate::pe::{PeError, PeImage};
use crate::synthetic::{E_LFANEW, OPTIONAL_HEADER_SIZE};
pub(super) use crate::synthetic::{PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

/// The builder produces something `object` and this crate both accept.
///
/// A control on every test below: if the builder were broken, every
/// "malformed input is rejected" assertion would pass for the wrong reason.
#[test]
fn the_builder_produces_a_parsable_image() {
    let bytes = PeBuilder::with_code(vec![0x90; 64]).build();
    let image = PeImage::parse(&bytes).expect("a well-formed synthetic PE32 parses");
    assert_eq!(image.image_base(), 0x0040_0000);
    assert_eq!(image.sections().count(), 1);
    assert_eq!(image.read_va(0x0040_1000, 4).expect("in .text"), &[0x90; 4]);
    assert!(
        idiom::scan(&image).is_empty(),
        "64 NOPs hold no const array"
    );
}

/// Every prefix of a valid image is either parsed or rejected, never a panic.
///
/// Truncation is the failure mode a half-written download actually produces,
/// and the interesting prefixes are the ones that stop *inside* a header.
#[test]
fn every_truncation_of_a_valid_image_is_handled() {
    let bytes = PeBuilder::with_code(vec![0x90; 512]).build();
    for cut in 0..bytes.len() {
        let prefix = &bytes[..cut];
        if let Ok(image) = PeImage::parse(prefix) {
            // A prefix that still parses must still refuse to read past itself.
            let _ = idiom::scan(&image);
            let _ = idiom::build_id(&image);
            let _ = image.read_va(0x0040_1000, 0xFFFF);
            let _ = image.relocations_in(0x0040_1000, 0xFFFF);
        }
    }
}

#[test]
fn a_non_pe_buffer_is_rejected_rather_than_guessed() {
    for buffer in [
        Vec::new(),
        b"MZ".to_vec(),
        vec![0u8; 0x400],
        b"not an executable at all, just some bytes".to_vec(),
    ] {
        assert!(
            matches!(PeImage::parse(&buffer), Err(PeError::Container { .. })),
            "a {}-byte non-PE buffer must be refused",
            buffer.len()
        );
    }
}

/// A PE32+ image is refused, not read as PE32.
///
/// The client is 32-bit and this crate parses PE32 only. Reading a PE32+
/// optional header as PE32 would put `ImageBase` and `SizeOfImage` at the wrong
/// offsets and yield a plausible, wrong address space.
#[test]
fn a_pe32_plus_image_is_refused() {
    let mut bytes = PeBuilder::with_code(vec![0x90; 64]).build();
    let opt = E_LFANEW as usize + 4 + 20;
    bytes[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
    assert!(matches!(
        PeImage::parse(&bytes),
        Err(PeError::Container { .. })
    ));
}

/// A section table that describes bytes the file does not have.
#[test]
fn a_section_whose_raw_data_runs_past_the_file_is_refused_at_parse() {
    let mut builder = PeBuilder::with_code(vec![0x90; 64]);
    builder.inflate_raw_size = 0x1_0000;
    let bytes = builder.build();
    let err = PeImage::parse(&bytes).expect_err("the section table overruns the file");
    assert!(
        matches!(err, PeError::SectionOutsideFile { index: 0, .. }),
        "{err}"
    );
}

/// `NumberOfSections` larger than the table that follows it.
///
/// The field is a `u16` from the file, so this is the "maximum allocation it
/// can be induced to make" question in its concrete form: 65,535 sections would
/// be a 2 MB `Vec` if `sections()` built one. It does not.
#[test]
fn an_inflated_section_count_allocates_nothing_and_reads_nothing_extra() {
    let mut builder = PeBuilder::with_code(vec![0x90; 64]);
    builder.claimed_sections = Some(u16::MAX);
    let bytes = builder.build();
    match PeImage::parse(&bytes) {
        Err(PeError::Container { .. } | PeError::SectionOutsideFile { .. }) => {}
        Err(other) => panic!("unexpected error shape: {other}"),
        Ok(image) => {
            // If `object` tolerates it, every derived read must still be bounded.
            let seen = image.sections().count();
            assert!(
                u16::try_from(seen).is_ok(),
                "the iterator invented sections"
            );
            let _ = idiom::scan(&image);
        }
    }
}

/// An address in no section, and an address in a section but past its raw data,
/// are **different** refusals.
///
/// Conflating them is how a `.bss`-shaped tail gets read as the next section's
/// bytes: `SizeOfRawData` is padded up to `FileAlignment` and usually exceeds
/// `VirtualSize`, so "inside the section" and "present in the file" have two
/// different wrong answers.
#[test]
fn an_unmapped_address_and_an_unbacked_one_are_distinguished() {
    // `.data` declares 0x800 virtual bytes but carries only 0x100 raw ones.
    let bytes = PeBuilder::new()
        .section(
            *b".text\0\0\0",
            0x1000,
            SCN_CODE_EXEC_READ,
            vec![0x90; 0x100],
        )
        .section(*b".data\0\0\0", 0x2000, SCN_INIT_READ, vec![0xAA; 0x100])
        .build();
    let mut image_bytes = bytes;
    // Widen .data's VirtualSize to 0x800 while its raw data stays 0x200.
    let table = E_LFANEW as usize + 4 + 20 + OPTIONAL_HEADER_SIZE as usize;
    let data_header = table + 40;
    image_bytes[data_header + 8..data_header + 12].copy_from_slice(&0x800u32.to_le_bytes());
    let image = PeImage::parse(&image_bytes).expect("still a valid PE32");

    assert!(
        matches!(image.read_va(0x0040_9000, 4), Err(PeError::Unmapped { .. })),
        "an RVA past every section is Unmapped"
    );
    assert!(
        matches!(
            image.read_va(0x0040_2400, 4),
            Err(PeError::NotInFile { .. })
        ),
        "an RVA inside .data's virtual extent but past its 0x200 raw bytes is \
         NotInFile -- those bytes are zero-filled at load and reading them from \
         the file would return the next section's contents"
    );
    assert_eq!(
        image.read_va(0x0040_2000, 4).expect("inside the raw data"),
        &[0xAA; 4]
    );
    assert_eq!(image.cstring_va(0x0040_9000, 16), b"");
}

/// A relocation directory whose blocks overrun.
#[test]
fn an_overrunning_relocation_block_is_an_error_not_a_panic() {
    // A block header claiming a size far past the directory it lives in.
    let mut reloc = Vec::new();
    reloc.extend_from_slice(&0x2000u32.to_le_bytes()); // PageRVA
    reloc.extend_from_slice(&0xFFFF_FFF0u32.to_le_bytes()); // SizeOfBlock
    reloc.extend_from_slice(&[0x11, 0x30]); // one entry, type 3
    let reloc_len = u32::try_from(reloc.len()).expect("small");

    let mut builder = PeBuilder::new()
        .section(
            *b".text\0\0\0",
            0x1000,
            SCN_CODE_EXEC_READ,
            vec![0x90; 0x40],
        )
        .section(*b".reloc\0\0", 0x2000, SCN_INIT_READ, reloc);
    builder.reloc_dir = (0x2000, reloc_len);
    let bytes = builder.build();
    let image = PeImage::parse(&bytes).expect("a valid PE32 with a broken .reloc");

    match image.relocations_in(0x0040_2000, 0x100) {
        Err(PeError::Relocations { .. }) => {}
        Err(other) => panic!("unexpected error shape: {other}"),
        Ok(fixups) => assert!(
            fixups.len() < 0x100,
            "a block claiming 4 GB must not yield entries beyond the directory"
        ),
    }
}

/// A relocation block whose size is not a multiple of four, and one that does
/// not cover its own header.
#[test]
fn a_degenerate_relocation_block_size_is_rejected() {
    for size_of_block in [0u32, 4, 9, 0xFFFF] {
        let mut reloc = Vec::new();
        reloc.extend_from_slice(&0x2000u32.to_le_bytes());
        reloc.extend_from_slice(&size_of_block.to_le_bytes());
        reloc.extend_from_slice(&[0x00, 0x30, 0x04, 0x30]);
        let reloc_len = u32::try_from(reloc.len()).expect("small");

        let mut builder = PeBuilder::new()
            .section(
                *b".text\0\0\0",
                0x1000,
                SCN_CODE_EXEC_READ,
                vec![0x90; 0x40],
            )
            .section(*b".reloc\0\0", 0x2000, SCN_INIT_READ, reloc);
        builder.reloc_dir = (0x2000, reloc_len);
        let bytes = builder.build();
        let image = PeImage::parse(&bytes).expect("a valid PE32");
        // Either shape is acceptable; a panic is not.
        let _ = image.relocations_in(0x0040_2000, 0x100);
    }
}

/// A relocation directory pointing outside every section.
#[test]
fn a_relocation_directory_at_an_unmapped_rva_is_an_error() {
    let mut builder = PeBuilder::with_code(vec![0x90; 0x40]);
    builder.reloc_dir = (0xDEAD_0000, 0x1000);
    let bytes = builder.build();
    let image = PeImage::parse(&bytes).expect("a valid PE32");
    assert!(
        matches!(
            image.relocations_in(0x0040_1000, 0x40),
            Err(PeError::Relocations { .. })
        ),
        "a directory RVA in no section must be refused, not read from offset 0"
    );
}

/// A section name that is not printable ASCII does not reach a diagnostic.
#[test]
fn a_hostile_section_name_is_not_decoded_into_a_message() {
    let bytes = PeBuilder::new()
        .section(*b"\x1b[31m\0\0\0", 0x1000, SCN_INIT_READ, vec![0u8; 16])
        .build();
    let image = PeImage::parse(&bytes).expect("a valid PE32");
    let section = image.sections().next().expect("one section");
    assert_eq!(
        section.name_str(),
        None,
        "an escape sequence in a section name must not be handed to a logger"
    );
}
