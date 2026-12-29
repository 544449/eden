//! Regenerates a minimum-valid seed corpus for the map-chunk fuzz targets.
//!
//! ```text
//! cargo run --manifest-path crates/eden-assets/fuzz/Cargo.toml \
//!     --bin seed -- crates/eden-assets/fuzz
//! ```
//!
//! `corpus/` is gitignored, so a clone starts with nothing to mutate from. Every
//! one of these parsers gates on a four-byte magic and then on a chain of tagged
//! sub-records; from random bytes a run spends its whole budget rediscovering
//! that prefix and never reaches a parser body. Each payload below is the
//! smallest input its parser accepts -- verified `Ok(..)` against the parsers
//! themselves, not merely assembled to look right.
//!
//! The one deliberate exception is `map_sky/empty_arrays`, which is **rejected**:
//! `check_selectors` compares a selector of `0` against an empty array and fails
//! it, though `zone_sky` and `zone_cloud` document `0` as "selects none". It is
//! kept as a seed because the disagreement is worth keeping in front of the
//! fuzzer, not because it parses.
//!
//! Pair this with `dictionaries/map.dict`, which carries the same magics for the
//! mutator to splice in:
//!
//! ```text
//! cargo +nightly fuzz run <target> -- -dict=dictionaries/map.dict
//! ```
//!
//! Targets that take more than one input (a sibling chunk, a grid, a framing
//! selector) split the fuzz data themselves; the layouts here match what those
//! targets expect, and each target's own comment states the split.

use std::path::{Path, PathBuf};

/// Bytes appended piece by piece, little-endian.
#[derive(Clone, Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn zeros(self, n: usize) -> Self {
        self.raw(&vec![0; n])
    }

    fn u8(self, v: u8) -> Self {
        self.raw(&[v])
    }

    fn u16(self, v: u16) -> Self {
        self.raw(&v.to_le_bytes())
    }

    fn u32(self, v: u32) -> Self {
        self.raw(&v.to_le_bytes())
    }

    fn i32(self, v: i32) -> Self {
        self.raw(&v.to_le_bytes())
    }

    fn f32(self, v: f32) -> Self {
        self.raw(&v.to_le_bytes())
    }

    /// A tagged sub-record: the tag, the body's length, the body (5-byte
    /// framing).
    fn rec(self, tag: u8, body: &[u8]) -> Self {
        self.u8(tag).u32(len32(body)).raw(body)
    }

    /// A sky array: the tag, the count, `count * stride` zero bytes.
    fn arr(self, tag: u8, count: u16, stride: usize) -> Self {
        self.u8(tag).u16(count).zeros(usize::from(count) * stride)
    }

    fn bytes(self) -> Vec<u8> {
        self.0
    }
}

fn new() -> Bytes {
    Bytes::default()
}

/// `bytes.len()` as a `u32` (every seed is small).
fn len32(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).expect("a small seed")
}

/// `bytes.len()` as a `u16` (every seed is small).
fn len16(bytes: &[u8]) -> u16 {
    u16::try_from(bytes.len()).expect("a small seed")
}

/// `text`'s bytes, two hex digits each.
fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).expect("ASCII hex");
            u8::from_str_radix(digits, 16).expect("a hex byte")
        })
        .collect()
}

/// The corpus being written.
struct Corpus(PathBuf);

impl Corpus {
    fn write(&self, target: &str, name: &str, data: &[u8]) -> std::io::Result<()> {
        let dir = self.0.join("corpus").join(target);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(name), data)
    }
}

/// `map_bloat` takes a whole stage-1 map container and, in its LAST 8 BYTES, the
/// seed the target derives the collision model every prop serves from. This
/// container (generated from the bloat tests' fixtures: `MapParameters`, a
/// one-block terrain, one prop instance with its variant-1 path table, a stage-1
/// path chunk) is accepted by the target, and its Path record reads back, with
/// each trailer below, replayed through the target's own derivation: `113, 0...`
/// derives no points and no cylinders; `198, 216, 0...` derives 4 points (2
/// walls) and 2 cylinders and builds a prop plane, so the path builder is
/// reached. Trailer 0 x 8 derives a model `bloat_map` refuses
/// (`Props(PortalAtEnd)`). From an empty corpus the target never gets past the
/// container.
const MAP_BLOAT: &str = concat!(
    "66666e61030c00001029000000efee435902000040c500000000000000000000404500000000",
    "000000000000000000000000000000000400001020000000923358391100010000000000c942",
    "004048430000a0c0000000800000040000ff040000110b000000309893290104010001000002",
    "0000107706000034118287110082600000283412c80701ff9c70000000800020000000004000",
    "010000030000080000140000300000700001500002e0000640000d80001d00003e0000840001",
    "180002a0000580000b8000180000320000680000d80001c00003f00008200010c00022800047",
    "00009200012c000268000540000ac0001600002d00005c0000bc000180000310000690000d60",
    "001b4000378000710000e60001d40003b80007e0001000002080004200008600011000022800",
    "04600009300012a00025c0004c80009b00013a00027c00050800000200010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001040275000502670003000102",
    "030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728",
    "292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e",
    "4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f7071727374",
    "75767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a",
    "9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0",
    "c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6",
    "e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fa00010203040703000000000102a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5035a5b58595e5f5c5d52535051565754554aff080000101b0000004c70",
    "feee0c000000000701000000c0c40000c0440e0000000000ff",
);

/// An expanded 0x0FA1 track record: id, ticks, one value per tick.
type Track<'a> = (u32, &'a [i32], Vec<Vec<u8>>);

/// An expanded 0x0FA1 chunk with these colour, float, byte and coord4f tables,
/// and with a texture record when `tex`.
fn fa1(tables: [&[Track<'_>]; 4], tex: bool) -> Vec<u8> {
    let mut head = vec![0u8; 0x58];
    head[0..4].copy_from_slice(&0x26u32.to_le_bytes());
    let mut body = new();
    if tex {
        head[0x48..0x4C].copy_from_slice(&1u32.to_le_bytes());
        body = body.zeros(0x14).u16(1).u16(0).zeros(0x10);
    }
    let [colours, floats, bytes, coord4fs] = tables;
    head[0x50..0x52].copy_from_slice(&u16::try_from(colours.len()).expect("few").to_le_bytes());
    head[0x55] = u8::try_from(floats.len()).expect("few");
    head[0x56] = u8::try_from(bytes.len()).expect("few");
    head[0x57] = u8::try_from(coord4fs.len()).expect("few");
    for table in tables {
        for (id, ticks, values) in table {
            body = body.u32(*id).u32(u32::try_from(ticks.len()).expect("few"));
            for &tick in *ticks {
                body = body.i32(tick);
            }
            for value in values {
                body = body.raw(value);
            }
        }
    }
    [head, body.bytes()].concat()
}

/// A 0x0FA0 chunk: its header (the table's length and the three counts) and the
/// table.
fn cloud_chunk(table: &[u8], counts: [u32; 3]) -> Vec<u8> {
    let mut head = vec![0u8; 0x44];
    head[0..4].copy_from_slice(&0x26u32.to_le_bytes());
    head[0x34..0x38].copy_from_slice(&len32(table).to_le_bytes());
    let counts = new().u32(counts[0]).u32(counts[1]).u32(counts[2]).bytes();
    head[0x38..0x44].copy_from_slice(&counts);
    [&head[..], table].concat()
}

/// `n` copies of `bytes`.
fn times(bytes: &[u8], n: usize) -> Vec<u8> {
    bytes.repeat(n)
}

#[allow(clippy::too_many_lines, reason = "one seed after another, as the corpus lists them")]
fn write_all(root: &Path) -> std::io::Result<()> {
    let c = Corpus(root.to_path_buf());

    // ---------------- path ----------------
    let mut plane_head = new();
    for n in [0, 0, 1, 0, 0, 1, 0, 0] {
        plane_head = plane_head.u32(n);
    }
    let plane = new()
        .rec(0, &plane_head.bytes())
        .rec(11, &[])
        .rec(1, &[])
        .rec(
            2,
            &new()
                .raw(&times(&0xFFFF_FFFFu32.to_le_bytes(), 4))
                .raw(&times(&0xFFFFu16.to_le_bytes(), 2))
                .f32(1.0)
                .f32(0.0)
                .f32(0.0)
                .f32(1.0)
                .f32(0.0)
                .f32(1.0)
                .bytes(),
        )
        .rec(3, &[2])
        .rec(4, &[])
        .rec(5, &[])
        .rec(6, &0u32.to_le_bytes())
        .rec(10, &[])
        .rec(9, &[])
        .bytes();
    let path = new()
        .u32(0xEEFE_704C)
        .u32(12)
        .u32(1)
        .rec(7, &[])
        .u8(8)
        .u32(0)
        .u32(1)
        .raw(&plane)
        .rec(12, &new().u16(0).bytes())
        .rec(13, &new().u16(0).u16(0).u16(0).bytes())
        .rec(14, &new().u32(0).u8(0).bytes())
        .rec(0xFF, &[])
        .bytes();
    c.write("map_path", "minimal_one_plane", &path)?;
    c.write("map_path", "header_only", &new().u32(0xEEFE_704C).u32(12).u32(1).bytes())?;

    // ---------------- map_bloat / path_query ----------------
    let bloat = hex(MAP_BLOAT);
    c.write("map_bloat", "one_prop_map", &new().raw(&bloat).u8(113).zeros(7).bytes())?;
    let seeded = new().raw(&bloat).u8(198).u8(216).zeros(6).bytes();
    c.write("map_bloat", "one_prop_map_seeded", &seeded)?;

    // `path_query` (crates/eden-pathing/fuzz; copy corpus/path_query there) splits
    // the LAST 32 BYTES off as query seeds, so a `map_path` seed needs them
    // appended or it stops parsing.
    c.write("path_query", "minimal_one_plane", &new().raw(&path).zeros(32).bytes())?;
    let mut queries = new().raw(&path);
    for v in [0.0, 0.0, 0.5, 0.5, 1.0, 1.0, -5.0, 7.0] {
        queries = queries.f32(v);
    }
    c.write("path_query", "minimal_one_plane_queries", &queries.bytes())?;

    // ---------------- terrain (32x32) ----------------
    let (dx, dy) = (32u32, 32u32);
    let cells = usize::try_from(dx * dy).expect("small grid");
    let params = new()
        .u32(dx)
        .u32(dy)
        .f32(0.0)
        .f32(0.5)
        .u16(0)
        .f32(0.0)
        .f32(0.0)
        .bytes();
    let block = new().u32(0).zeros(128).bytes();
    let terrain = new()
        .u32(0x8782_1134)
        .u32(0x11)
        .rec(0, &params)
        .rec(1, &vec![0; cells * 4])
        .rec(2, &vec![0; cells])
        .rec(4, &[1, 0])
        .rec(5, &[1, 0])
        .rec(3, &vec![0; cells >> 2])
        .rec(9, &vec![0; cells])
        .rec(7, &block)
        .rec(0xFF, &[])
        .bytes();
    c.write("map_terrain", "minimal_32x32", &terrain)?;
    let header_only = new().u32(0x8782_1134).u32(0x11).rec(0, &params).bytes();
    c.write("map_terrain", "header_only", &header_only)?;

    // ---------------- props ----------------
    let props = new().u32(0x3958_3392).u16(17).u32(0);
    c.write("map_props", "empty", &props.clone().u16(0).bytes())?;
    let mut prop = new().u16(0).zeros(12);
    for v in [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0] {
        prop = prop.f32(v);
    }
    let mut prop = prop.zeros(4).u8(0).bytes();
    prop.truncate(47);
    prop.push(0);
    c.write("map_props", "one_record", &props.u16(1).raw(&prop).bytes())?;

    // ---------------- zones ----------------
    let zones = new().u32(0x5922_0320).u32(10);
    c.write("map_zones", "terminator_only", &zones.clone().u8(0xFF).u32(0).bytes())?;
    let empty_array = zones.rec(3, &0u32.to_le_bytes()).u8(0xFF).u32(0).bytes();
    c.write("map_zones", "empty_array", &empty_array)?;

    // ---------------- sky ----------------
    const CLOUD: usize = 10;
    const EFFECT: usize = 6;
    const HAZE: usize = 19;
    const LIGHT: usize = 8;
    const SOUND: usize = 2;
    const WATER: usize = 57;
    const WIND: usize = 4;
    const SKY0: usize = 15;
    const ZONE: usize = 32;
    let arrays = |count: u16| {
        new()
            .u32(0x9299_1030)
            .u32(0x0010)
            .arr(0, count, CLOUD)
            .arr(1, count, EFFECT)
            .arr(2, count, HAZE)
            .arr(3, count, LIGHT)
            .arr(4, count, SOUND)
            .arr(5, count, SKY0)
            .arr(6, count, WATER)
            .arr(7, count, WIND)
    };
    let one_of_each = arrays(1).u8(8).zeros(16).u8(0).arr(9, 1, ZONE).bytes();
    c.write("map_sky", "one_of_each", &one_of_each)?;
    let empty_arrays = arrays(0).u8(8).zeros(16).u8(0).arr(9, 0, ZONE).bytes();
    c.write("map_sky", "empty_arrays", &empty_arrays)?;

    // Two records in every array, and a zone selecting index 1 -- the only shape
    // that reaches `zone_sky` / `zone_cloud`'s `Some` arm, because selector 0 is
    // the reserved "none" slot and index 0 is therefore never returned.
    let sel_one = times(&1u16.to_le_bytes(), 8);
    let zone_one = new().raw(&sel_one).zeros(ZONE - 16).bytes();
    let two = arrays(2)
        .u8(8)
        .raw(&sel_one)
        .u8(0)
        .u8(9)
        .u16(1)
        .raw(&zone_one)
        .bytes();
    c.write("map_sky", "zone_selects_index_one", &two)?;

    // ---------------- metadata ----------------
    let mission = new()
        .u32(0x4001_0020)
        .u8(10)
        .zeros(24)
        .u16(0)
        .u16(0)
        .u16(0)
        .bytes();
    c.write("map_metadata", "mission_empty", &new().u8(0).raw(&mission).bytes())?;
    let sized = new().u8(1).u32(0x0909_23F8).u32(0).u8(0xFF).u32(0).bytes();
    c.write("map_metadata", "locations_sized", &sized)?;
    let bare = new().u8(2).u32(0x0909_23F8).u32(0).u8(0xFF).bytes();
    c.write("map_metadata", "locations_bare", &bare)?;
    let params41 = new().u32(0x5943_EEEF).u8(2).zeros(16).u32(0).zeros(16).bytes();
    c.write("map_metadata", "map_parameters", &new().u8(3).raw(&params41).bytes())?;

    // ---------------- placement ----------------
    let light = new().u8(0).u32(0x4554_494C).u8(2).u16(0).bytes();
    c.write("map_placement", "light_empty", &light)?;
    let snd = new()
        .u32(0x6D73_6E64)
        .u32(2)
        .u8(0)
        .u16(0xFFFF)
        .u16(0xFFFF)
        .u8(1)
        .u16(0)
        .u8(0xFF)
        .bytes();
    c.write("map_placement", "sound_empty", &new().u8(1).raw(&snd).bytes())?;
    let cube = new().u32(0x4542_5543).u32(2).u8(0).u16(0).u8(0xFF).bytes();
    c.write("map_placement", "cubemap_empty", &new().u8(2).raw(&cube).bytes())?;
    let cube1 = new()
        .u32(0x4542_5543)
        .u32(2)
        .u8(0)
        .u16(1)
        .u32(4)
        .zeros(12)
        .u32(0)
        .raw(b"DDS ")
        .u8(0xFF)
        .bytes();
    c.write("map_placement", "cubemap_one", &new().u8(2).raw(&cube1).bytes())?;

    // ---------------- visibility ----------------
    let sight = new()
        .u32(0x5347_4854)
        .u32(2)
        .rec(0, &[])
        .rec(1, &[])
        .rec(2, &[])
        .u8(0xFF)
        .u32(0)
        .bytes();
    c.write("map_visibility", "sight_empty", &new().u8(0).raw(&sight).bytes())?;
    let (w, h) = (2u16, 2u16);
    let table = times(&0xFFFF_FFFFu32.to_le_bytes(), usize::from(w * h));
    let visdata = new()
        .u32(0x4453_4956)
        .u32(0)
        .f32(240.0)
        .u32(len32(&table))
        .raw(&table)
        .bytes();
    let all_empty = new().u8(1).u16(w).u16(h).raw(&visdata).bytes();
    c.write("map_visibility", "visdata_all_empty", &all_empty)?;
    let occ = new().u32(0x4655_4342).u32(1).u8(0).u16(0).u8(0xFF).bytes();
    c.write("map_visibility", "occluders_empty", &new().u8(2).raw(&occ).bytes())?;

    // ---------------- water / shore ----------------
    let noise_row = new().u16(0x2020).u16(0x2020).zeros(2).bytes();
    let noise = new().u32(0x2993_9830).u8(1).raw(&times(&noise_row, 32)).bytes();
    let water_payload = new().u32(1).u8(1).bytes();
    let water = new()
        .u8(0)
        .u16(len16(&water_payload))
        .raw(&water_payload)
        .raw(&noise)
        .bytes();
    c.write("map_water_shore", "water", &water)?;
    let foam = new().u32(0x2993_9830).u8(1).raw(&times(&noise_row, 4)).bytes();
    let shore_payload = new().u32(0x5348_4F52).u32(3).u32(0).u8(0xFF).u32(0).bytes();
    let shore_empty = new()
        .u8(1)
        .u16(len16(&shore_payload))
        .raw(&shore_payload)
        .raw(&foam)
        .bytes();
    c.write("map_water_shore", "shore_empty", &shore_empty)?;
    let chain = new()
        .u32(0)
        .f32(0.0)
        .f32(0.5)
        .f32(1.0)
        .u32(2)
        .zeros(16)
        .u32(0)
        .bytes();
    let shore1 = new()
        .u32(0x5348_4F52)
        .u32(3)
        .u32(1)
        .raw(&chain)
        .u8(0xFF)
        .u32(0)
        .bytes();
    let shore_one = new()
        .u8(1)
        .u16(len16(&shore1))
        .raw(&shore1)
        .raw(&foam)
        .bytes();
    c.write("map_water_shore", "shore_one_chain", &shore_one)?;
    // .amat: GRSN with two raw ops right after its +0x0C field, then an empty DX9S.
    let amat = new()
        .raw(b"AMAT")
        .u32(4)
        .raw(b"GRSN")
        .u32(16)
        .u32(2)
        .u32(4)
        .u32(6)
        .u32(1)
        .raw(b"DX9S")
        .u32(0)
        .bytes();
    c.write("amat", "grsn_two_ops", &amat)?;

    // ---------------- particle_clouds: a 0x0FA0 chunk ending in its table ----------------
    let mut cloud = new()
        .u32(1)
        .i32(-1)
        .u32(7)
        .u32(0)
        .f32(2.5)
        .u32(0xDEAD_BEEF)
        .f32(0.25);
    for v in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] {
        cloud = cloud.f32(v);
    }
    let cloud = cloud
        .f32(1.5)
        .f32(2.0)
        .zeros(16)
        .f32(0.0)
        .u32(1)
        .u32(1)
        .bytes();
    let emitter = new()
        .zeros(16)
        .u32(3)
        .u32(1)
        .f32(0.03)
        .f32(1.0)
        .f32(2.0)
        .f32(0.0)
        .f32(0.0)
        .f32(-1.0)
        .zeros(32)
        .bytes();
    let obstacle = new()
        .f32(0.0)
        .f32(0.0)
        .f32(1.0)
        .f32(0.0)
        .f32(0.5)
        .u32(1)
        .bytes();
    let one_cloud = [&cloud[..], &emitter, &obstacle].concat();
    c.write("particle_clouds", "one_cloud", &cloud_chunk(&one_cloud, [1, 1, 1]))?;
    c.write("particle_clouds", "empty", &cloud_chunk(&[], [0, 0, 0]))?;
    // 257 emitters in one cloud: slot 256 wraps to 0 (EmitterOrder::slot is a u8
    // advanced with wrapping_add). 20,716 bytes, past libFuzzer's default
    // 4096-byte max_len; libFuzzer raises max_len to the largest corpus input
    // when -max_len is not given.
    let many = new()
        .raw(&cloud[..0x50])
        .u32(257)
        .u32(0)
        .raw(&times(&emitter, 257))
        .bytes();
    c.write("particle_clouds", "cloud_257_emitters", &cloud_chunk(&many, [1, 257, 0]))?;

    // ---------------- constant_tracks: an expanded 0x0FA1 ----------------
    c.write("constant_tracks", "header_only", &fa1([&[], &[], &[], &[]], false))?;
    let f = |v: f32| v.to_le_bytes().to_vec();
    let quads = vec![vec![0; 4], vec![100; 4], vec![200; 4]];
    let colours: [Track<'_>; 1] = [(3, &[100, 200, 400], quads)];
    let floats: [Track<'_>; 1] = [(7, &[0, 100, 300], vec![f(0.0), f(1.0), f(3.0)])];
    let bytes: [Track<'_>; 1] = [(8, &[0, 100], vec![vec![0], vec![255]])];
    let corner = [f(1.0), f(2.0), f(3.0), f(4.0)].concat();
    let coord4fs: [Track<'_>; 1] = [(9, &[0, 100], vec![vec![0; 16], corner])];
    let every_table = fa1([&colours, &floats, &bytes, &coord4fs], true);
    c.write("constant_tracks", "every_table", &every_table)?;
    Ok(())
}

fn main() -> std::io::Result<()> {
    let root = std::env::args().nth(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
    write_all(&root)?;
    println!("seeds written");
    Ok(())
}
