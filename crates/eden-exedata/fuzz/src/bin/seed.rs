//! Regenerates the seed corpus for the `initializer` fuzz target.
//!
//! ```text
//! cargo run --manifest-path crates/eden-exedata/fuzz/Cargo.toml \
//!     --bin seed -- crates/eden-exedata/fuzz
//! ```
//!
//! `corpus/` is gitignored, so these are the only seeds that survive a clone.
//! Every byte is Eden-made: nothing is cut from the game executable. The code bytes are of the
//! set `idiom::initializer` runs, assembled by hand.
//!
//! Mode 0 (`run` over raw code; byte 1 is where the code ends, the tail serves
//! loads at offset = address):
//!
//! - `copies`: loads and stores of numbers and an immediate store -- the unit test's program.
//! - `frame-unset`: a load of a local never stored: a fault.
//! - `c7-reg1`: an invalid store: a fault.
//!
//! Mode 1 (`writes_to` over a PE; bytes 1..5 are the target address):
//!
//! - `pe-copy`: a PE32 whose `.text` copies two `.rdata` floats into `.data`
//!   at the target: the path the card frame takes.

use std::path::PathBuf;

const PROLOGUE: [u8; 3] = [0x55, 0x8B, 0xEC];
const EPILOGUE: [u8; 4] = [0x8B, 0xE5, 0x5D, 0xC3];

/// The `.data` address the PE seed's code writes to.
const TARGET: u32 = 0x0043_0000;

/// Bytes appended piece by piece.
#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn u32(self, v: u32) -> Self {
        self.raw(&v.to_le_bytes())
    }

    fn f32(self, v: f32) -> Self {
        self.raw(&v.to_le_bytes())
    }
}

/// A mode-0 input: byte 1 is the code's share of `code + pool` in 255ths,
/// rounded up -- the split.
fn mode0(code: &[u8], pool: &[u8]) -> Vec<u8> {
    let rest = [code, pool].concat();
    let cut = (255 * code.len() + rest.len() - 1) / rest.len();
    let cut = u8::try_from(cut).expect("a share of 255");
    [&[0, cut][..], &rest].concat()
}

/// `n` rounded up to a multiple of `align`.
const fn round_up(n: usize, align: usize) -> usize {
    n.div_ceil(align) * align
}

/// Writes `bytes` into `img` at `at`.
fn put(img: &mut [u8], at: usize, bytes: &[u8]) {
    img[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A minimal PE32: `(rva, characteristics, bytes)` per section, the first named
/// `.text`. Image base 0x400000, file alignment 0x200.
fn pe(sections: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let align = 0x200;
    let nt = 0x80;
    let table = nt + 24 + 0xE0;
    let headers = round_up(table + 40 * sections.len(), align);
    let headers_u32 = u32::try_from(headers).expect("small headers");
    let count = u16::try_from(sections.len()).expect("few sections");
    let mut img = vec![0u8; headers];
    put(&mut img, 0, b"MZ");
    put(&mut img, 0x3C, &u32::try_from(nt).expect("small").to_le_bytes());
    put(&mut img, nt, b"PE\0\0");
    let file = Bytes::default()
        .raw(&0x14Cu16.to_le_bytes())
        .raw(&count.to_le_bytes())
        .u32(0)
        .u32(0)
        .u32(0)
        .raw(&0xE0u16.to_le_bytes())
        .raw(&0x0102u16.to_le_bytes());
    put(&mut img, nt + 4, &file.0);
    let opt = nt + 24;
    put(&mut img, opt, &0x10Bu16.to_le_bytes());
    let bases = Bytes::default().u32(0x0040_0000).u32(0x1000).u32(0x200);
    put(&mut img, opt + 0x1C, &bases.0);
    put(&mut img, opt + 0x38, &Bytes::default().u32(0x0010_0000).u32(headers_u32).0);
    put(&mut img, opt + 0x5C, &16u32.to_le_bytes());
    for (i, (rva, flags, data)) in sections.iter().enumerate() {
        let pointer = u32::try_from(img.len()).expect("small image");
        let raw = round_up(data.len(), align);
        img.extend_from_slice(data);
        img.resize(img.len() + raw - data.len(), 0);
        let name: &[u8; 8] = if i == 0 { b".text\0\0\0" } else { b".sect\0\0\0" };
        let header = Bytes::default()
            .raw(name)
            .u32(u32::try_from(data.len()).expect("small section"))
            .u32(*rva)
            .u32(u32::try_from(raw).expect("small section"))
            .u32(pointer)
            .u32(0)
            .u32(0)
            .raw(&0u16.to_le_bytes())
            .raw(&0u16.to_le_bytes())
            .u32(*flags);
        put(&mut img, table + 40 * i, &header.0);
    }
    img
}

fn main() -> std::io::Result<()> {
    let root = std::env::args().nth(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
    let out = root.join("corpus").join("initializer");
    std::fs::create_dir_all(&out)?;

    // The tail: f32 1.5 at offset 0, -2.25 at offset 4.
    let pool = Bytes::default().f32(1.5).f32(-2.25).0;
    let copies = Bytes::default()
        .raw(&PROLOGUE)
        .raw(&[0x83, 0xEC, 0x20])
        .raw(&[0xD9, 0x05])
        .u32(0)
        .raw(&[0xD9, 0x5D, 0xF8])
        .raw(&[0xD9, 0x05])
        .u32(4)
        .raw(&[0xD9, 0xEE])
        .raw(&[0xD9, 0xC9])
        .raw(&[0xD9, 0x15])
        .u32(0x2000)
        .raw(&[0xDD, 0xD8])
        .raw(&[0xD9, 0x1D])
        .u32(0x2004)
        .raw(&[0x8B, 0x45, 0xF8])
        .raw(&[0xA3])
        .u32(0x2008)
        .raw(&[0xD9, 0xE8])
        .raw(&[0xD9, 0x1D])
        .u32(0x200C)
        .raw(&[0xC7, 0x05])
        .u32(0x2010)
        .u32(0x1234_5678)
        .raw(&[0x89, 0x45, 0xF4])
        .raw(&EPILOGUE)
        .0;
    // A load of a local never stored.
    let frame_unset = Bytes::default()
        .raw(&PROLOGUE)
        .raw(&[0x8B, 0x45, 0xF8, 0xC3])
        .0;
    let c7_reg1 = Bytes::default()
        .raw(&PROLOGUE)
        .raw(&[0xC7, 0x0D])
        .u32(0x2000)
        .u32(1)
        .raw(&[0xC3])
        .0;

    let pe_text = Bytes::default()
        .raw(&PROLOGUE)
        .raw(&[0xD9, 0x05])
        .u32(0x0042_0000)
        .raw(&[0xD9, 0x1D])
        .u32(TARGET)
        .raw(&[0xD9, 0x05])
        .u32(0x0042_0004)
        .raw(&[0xD9, 0x1D])
        .u32(TARGET + 4)
        .raw(&[0x5D, 0xC3])
        .0;
    let pe_copy = pe(&[
        (0x1000, 0x6000_0020, pe_text), // code, execute, read
        (0x0002_0000, 0x4000_0040, Bytes::default().f32(0.25).f32(-0.5).0), // initialized, read
        (0x0003_0000, 0xC000_0040, vec![0; 8]), // initialized, read, write
    ]);

    let seeds = [
        ("copies", mode0(&copies, &pool)),
        ("frame-unset", mode0(&frame_unset, &pool)),
        ("c7-reg1", mode0(&c7_reg1, &pool)),
        ("pe-copy", Bytes::default().raw(&[1]).u32(TARGET).raw(&pe_copy).0),
    ];
    for (name, payload) in seeds {
        std::fs::write(out.join(name), &payload)?;
        println!("{name}: {} bytes", payload.len());
    }
    Ok(())
}
