//! A synthetic PE32 image builder for tests: this crate's own and other
//! crates' (feature `test-support`, dev-dependencies only). One copy: `eden-client`'s
//! link-configuration tests build their image here too.
//!
//! **Hand-built rather than derived from the game executable, and that is a rule rather
//! than a convenience**: nothing derived from the executable is committed,
//! and a fixture cut out of it would be exactly that.

// A test builder over a fixed, small header geometry: offsets cannot
// overflow and a short buffer is a bug in the builder, which the control test
// `tests::malformed::the_builder_produces_a_parsable_image` catches.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "a test-support builder over a fixed synthetic PE geometry"
)]

/// A synthetic PE32 image, assembled field by field so a test can corrupt one
/// field and leave the rest well-formed.
#[derive(Debug)]
pub struct PeBuilder {
    /// `ImageBase`.
    pub image_base: u32,
    /// The sections, in table order.
    pub sections: Vec<Section>,
    /// `(rva, size)` written into the base-relocation data directory.
    pub reloc_dir: (u32, u32),
    /// Written into `NumberOfSections`, overriding the real count.
    pub claimed_sections: Option<u16>,
    /// Added to every section's `SizeOfRawData` after the file is laid out.
    pub inflate_raw_size: u32,
}

/// One section of a [`PeBuilder`] image.
#[derive(Debug)]
pub struct Section {
    /// The 8-byte name.
    pub name: [u8; 8],
    /// `VirtualAddress` (an RVA).
    pub virtual_address: u32,
    /// `VirtualSize`.
    pub virtual_size: u32,
    /// `Characteristics`.
    pub characteristics: u32,
    /// The raw data.
    pub data: Vec<u8>,
}

/// `FileAlignment`.
const FILE_ALIGNMENT: u32 = 0x200;
/// `SectionAlignment`.
const SECTION_ALIGNMENT: u32 = 0x1000;
/// `SizeOfOptionalHeader` for PE32.
pub const OPTIONAL_HEADER_SIZE: u16 = 0xE0;
/// `e_lfanew`.
pub const E_LFANEW: u32 = 0x80;
/// The default `ImageBase`.
pub const IMAGE_BASE: u32 = 0x0040_0000;

/// `.text`: code, execute, read.
pub const SCN_CODE_EXEC_READ: u32 = 0x6000_0020;
/// `.rdata`: initialised data, read.
pub const SCN_INIT_READ: u32 = 0x4000_0040;

impl PeBuilder {
    /// No sections, [`IMAGE_BASE`], no relocations.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            image_base: IMAGE_BASE,
            sections: Vec::new(),
            reloc_dir: (0, 0),
            claimed_sections: None,
            inflate_raw_size: 0,
        }
    }

    /// Adds a section holding `data` at `rva`.
    ///
    /// # Panics
    ///
    /// `data` longer than `u32::MAX` (test sections are small).
    #[must_use]
    pub fn section(mut self, name: [u8; 8], rva: u32, characteristics: u32, data: Vec<u8>) -> Self {
        let virtual_size = u32::try_from(data.len()).expect("test sections are small");
        self.sections.push(Section {
            name,
            virtual_address: rva,
            virtual_size,
            characteristics,
            data,
        });
        self
    }

    /// One `.text` section holding `code`, at RVA `0x1000`.
    #[must_use]
    pub fn with_code(code: Vec<u8>) -> Self {
        Self::new().section(*b".text\0\0\0", 0x1000, SCN_CODE_EXEC_READ, code)
    }

    /// The image's bytes.
    ///
    /// # Panics
    ///
    /// Sizes past `u32` (test images are small).
    #[must_use]
    pub fn build(&self) -> Vec<u8> {
        let headers_end =
            E_LFANEW as usize + 4 + 20 + OPTIONAL_HEADER_SIZE as usize + self.sections.len() * 40;
        let size_of_headers = align(u32::try_from(headers_end).expect("small"), FILE_ALIGNMENT);
        let mut out = vec![0u8; size_of_headers as usize];

        out[0..2].copy_from_slice(b"MZ");
        out[0x3C..0x40].copy_from_slice(&E_LFANEW.to_le_bytes());

        let nt = E_LFANEW as usize;
        out[nt..nt + 4].copy_from_slice(b"PE\0\0");
        let coff = nt + 4;
        out[coff..coff + 2].copy_from_slice(&0x014Cu16.to_le_bytes()); // i386
        let claimed = self
            .claimed_sections
            .unwrap_or_else(|| u16::try_from(self.sections.len()).expect("small"));
        out[coff + 2..coff + 4].copy_from_slice(&claimed.to_le_bytes());
        out[coff + 16..coff + 18].copy_from_slice(&OPTIONAL_HEADER_SIZE.to_le_bytes());
        out[coff + 18..coff + 20].copy_from_slice(&0x0102u16.to_le_bytes()); // exe, 32-bit

        let opt = coff + 20;
        out[opt..opt + 2].copy_from_slice(&0x010Bu16.to_le_bytes()); // PE32
        out[opt + 0x1C..opt + 0x20].copy_from_slice(&self.image_base.to_le_bytes());
        out[opt + 0x20..opt + 0x24].copy_from_slice(&SECTION_ALIGNMENT.to_le_bytes());
        out[opt + 0x24..opt + 0x28].copy_from_slice(&FILE_ALIGNMENT.to_le_bytes());
        out[opt + 0x3C..opt + 0x40].copy_from_slice(&size_of_headers.to_le_bytes());
        out[opt + 0x5C..opt + 0x60].copy_from_slice(&16u32.to_le_bytes());
        // Data directory 5 is BASERELOC.
        let reloc_entry = opt + 0x60 + 5 * 8;
        out[reloc_entry..reloc_entry + 4].copy_from_slice(&self.reloc_dir.0.to_le_bytes());
        out[reloc_entry + 4..reloc_entry + 8].copy_from_slice(&self.reloc_dir.1.to_le_bytes());

        let table = opt + OPTIONAL_HEADER_SIZE as usize;
        let mut size_of_image = SECTION_ALIGNMENT;
        for (i, s) in self.sections.iter().enumerate() {
            let pointer = u32::try_from(out.len()).expect("small");
            let raw = align(u32::try_from(s.data.len()).expect("small"), FILE_ALIGNMENT);
            out.extend_from_slice(&s.data);
            out.resize(out.len() + (raw as usize - s.data.len()), 0);

            let h = table + i * 40;
            out[h..h + 8].copy_from_slice(&s.name);
            out[h + 8..h + 12].copy_from_slice(&s.virtual_size.to_le_bytes());
            out[h + 12..h + 16].copy_from_slice(&s.virtual_address.to_le_bytes());
            out[h + 16..h + 20]
                .copy_from_slice(&raw.saturating_add(self.inflate_raw_size).to_le_bytes());
            out[h + 20..h + 24].copy_from_slice(&pointer.to_le_bytes());
            out[h + 36..h + 40].copy_from_slice(&s.characteristics.to_le_bytes());

            size_of_image =
                size_of_image.max(align(s.virtual_address + s.virtual_size, SECTION_ALIGNMENT));
        }
        out[opt + 0x38..opt + 0x3C].copy_from_slice(&size_of_image.to_le_bytes());
        out
    }
}

impl Default for PeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

fn align(value: u32, to: u32) -> u32 {
    value.div_ceil(to).saturating_mul(to)
}
