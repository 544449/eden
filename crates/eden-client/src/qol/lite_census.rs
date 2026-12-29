//! Eden's `/litecensus [<map id> | all [max]]`:
//! a census of a map file's `LITE` chunk over
//! the file's own bytes, its chunk walk, its tripwires and its lines.
//!
//! Eden reads the same bytes its map-light decode reads
//! (`crate::map_content::lights`, `eden_assets::map::LightChunk`); the census keeps
//! its own bounded walk so it can report what that decode refuses.
//! A map id's file id is the server's pair ([`map_file_of`]: the profile's
//! `map-files.tsv`, Kryta's pairs behind it, as the explorer names maps), not
//! the mission table's, which is not the loaded map's file for most maps, so
//! [`Result::NoMapFileId`]'s line names no window. The lines say "Eden's log".
//!
//! The map file ids are the server's pairs, with Kryta's
//! (`NOTICE`) behind them.

/// `kLightChunkId`: `ChunkType::Map_Unknown0F`.
pub const LIGHT_CHUNK_ID: u32 = 0x2000_000F;
/// `kLiteMagic`: `'LITE'`.
pub const LITE_MAGIC: u32 = 0x4554_494C;
/// `kLiteVersion`.
pub const LITE_VERSION: u8 = 2;
/// `kLiteRecordSize`.
pub const RECORD_SIZE: usize = 24;
/// `kLiteHeaderSize`: magic, version, count.
pub const HEADER_SIZE: usize = 7;
/// `kPosLimit`.
pub const POS_LIMIT: i32 = 1_000_000;
/// `kRangeLimit`.
pub const RANGE_LIMIT: u32 = 1_000_000;
/// `kIntensityScale` (60 / 256).
const INTENSITY_SCALE: f32 = 0.234_375;
/// `kIntensityBias`.
const INTENSITY_BIAS: f32 = 30.0;
/// `kIntensityMin` / `kIntensityMax`.
const INTENSITY_LIMIT: f32 = 30.1;
/// `kMaxChunks`.
const MAX_CHUNKS: usize = 256;
/// The file's chunk list starts after `'ffna'` and the type byte.
const FIRST_CHUNK: usize = 5;
/// `ChatCommand`'s chat list length.
pub const CHAT_LISTED: u32 = 16;
/// `ChatCommand`'s log list length.
pub const LOG_LISTED: u32 = 256;

/// `MapLights::Result`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Result {
    /// Parsed.
    Ok,
    /// No file for the map id.
    #[default]
    NoMapFileId,
    /// The file would not read.
    FileUnreadable,
    /// No `0x2000000F` chunk and no `'LITE'` anywhere.
    ChunkAbsent,
    /// `0x2000000F` without the magic.
    BadMagic,
    /// `'LITE'` with a version other than 2.
    BadVersion,
    /// A valid header counting 0.
    NoRecords,
    /// The count does not fit the chunk.
    Truncated,
}

/// `ResultText`.
#[must_use]
pub const fn result_text(r: Result) -> &'static str {
    match r {
        Result::Ok => "ok",
        Result::NoMapFileId => "NO MAP FILE ID (no map file for this map id)",
        Result::FileUnreadable => "MAP FILE UNREADABLE from Gw.dat",
        Result::ChunkAbsent => {
            "CHUNK ABSENT (no 0x2000000F, no 'LITE' anywhere) - map has no local lights"
        }
        Result::BadMagic => "BAD MAGIC (0x2000000F exists but does not start with 'LITE')",
        Result::BadVersion => "BAD VERSION ('LITE' found, version != 2)",
        Result::NoRecords => "COUNT == 0 ('LITE' valid, map genuinely has no local lights)",
        Result::Truncated => "TRUNCATED (count is larger than the chunk holds)",
    }
}

/// `FileLight`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FileLight {
    /// `+0x00..+0x0B`, signed.
    pub pos: [i32; 3],
    /// `+0x0C`.
    pub near_dist: u32,
    /// `+0x10`.
    pub far_dist: u32,
    /// `+0x14..+0x16`, file order (blue first).
    pub bgr: [u8; 3],
    /// `+0x17`.
    pub raw_intensity: u8,
    /// `raw * 0.234375 - 30`.
    pub intensity: f32,
}

/// `Census`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Census {
    /// The map id asked.
    pub map_id: u32,
    /// Its map file (0: none).
    pub file_id: u32,
    /// The outcome.
    pub result: Result,
    /// An archive was open.
    pub dat_loaded: bool,
    /// The chunk the blob was found in.
    pub chunk_id: u32,
    /// The 4CC turned up in a chunk other than `0x2000000F`.
    pub found_elsewhere: bool,
    /// The version byte.
    pub version: u8,
    /// The header's count.
    pub declared_count: u32,
    /// Records that fitted.
    pub parsed: u32,
    /// Records with a negative intensity.
    pub negative: u32,
    /// Intensities outside `[-30.1, +30.1]`.
    pub bad_intensity: u32,
    /// Positions at or past [`POS_LIMIT`].
    pub bad_position: u32,
    /// A far of 0 or past [`RANGE_LIMIT`], or near past far.
    pub bad_range: u32,
    /// Payload bytes minus `7 + count * 24`.
    pub size_slack: i64,
    /// The least far distance.
    pub far_min: u32,
    /// The greatest far distance.
    pub far_max: u32,
    /// The mean far distance.
    pub far_mean: f64,
    /// The positions' box, low corner.
    pub bb_min: [i32; 3],
    /// The positions' box, high corner.
    pub bb_max: [i32; 3],
    /// The parsed records.
    pub lights: Vec<FileLight>,
    /// Every chunk id of the file.
    pub chunk_ids: Vec<u32>,
}

/// One chunk of the walk: `(id, payload offset, payload size clamped)`.
type ChunkView = (u32, usize, usize);

fn u32_at(data: &[u8], at: usize) -> u32 {
    data.get(at..)
        .and_then(|r| r.first_chunk::<4>())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

/// `EnumerateChunks`: from offset 5, `(id, size)` heads, a size past the
/// buffer clamped and the walk ended; at most [`MAX_CHUNKS`].
fn enumerate_chunks(data: &[u8]) -> Vec<ChunkView> {
    let n = data.len();
    let mut out = Vec::new();
    let mut off = FIRST_CHUNK;
    while off.saturating_add(8) <= n && out.len() < MAX_CHUNKS {
        let id = u32_at(data, off);
        let declared = usize::try_from(u32_at(data, off.saturating_add(4))).unwrap_or(usize::MAX);
        let payload = off.saturating_add(8);
        let room = n.saturating_sub(payload);
        out.push((id, payload, declared.min(room)));
        if declared >= room {
            break;
        }
        off = payload.saturating_add(declared);
    }
    out
}

/// `HasLiteMagic`.
fn has_lite_magic(data: &[u8], (_, at, size): ChunkView) -> bool {
    size >= 5 && u32_at(data, at) == LITE_MAGIC
}

/// `map_id`'s map file id in `files` (the server's pairs, Kryta's
/// behind them: [`crate::map_content::files::MapFiles::cached_then_kryta`]); 0 (no
/// pair, or an id past `u16`) is [`Result::NoMapFileId`].
#[must_use]
pub fn map_file_of(files: &crate::map_content::files::MapFiles, map_id: u32) -> u32 {
    u16::try_from(map_id)
        .ok()
        .and_then(|m| files.file_of(m))
        .unwrap_or(0)
}

/// `CensusOneMap` over `file`, the map file's bytes (`None`: unreadable);
/// `file_id` 0 is [`Result::NoMapFileId`].
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "the census' own integer conversions"
)]
#[allow(
    clippy::too_many_lines,
    reason = "one map's census, its checks in order"
)]
pub fn census_one(map_id: u32, file_id: u32, file: Option<&[u8]>, dat_loaded: bool) -> Census {
    let mut c = Census {
        map_id,
        file_id,
        dat_loaded,
        ..Census::default()
    };
    if file_id == 0 {
        c.result = Result::NoMapFileId;
        return c;
    }
    let Some(data) = file.filter(|d| d.len() >= 16) else {
        c.result = Result::FileUnreadable;
        return c;
    };
    let chunks = enumerate_chunks(data);
    c.chunk_ids = chunks.iter().map(|&(id, _, _)| id).collect();
    let mut blob = chunks
        .iter()
        .copied()
        .find(|&(id, _, _)| id == LIGHT_CHUNK_ID);
    let mut magic = blob.is_some_and(|b| has_lite_magic(data, b));
    if !magic
        && let Some(other) = chunks
            .iter()
            .copied()
            .find(|&cv| cv.0 != LIGHT_CHUNK_ID && has_lite_magic(data, cv))
    {
        blob = Some(other);
        magic = true;
        c.found_elsewhere = true;
    }
    let Some((id, at, avail)) = blob else {
        c.result = Result::ChunkAbsent;
        return c;
    };
    c.chunk_id = id;
    if !magic {
        c.result = Result::BadMagic;
        return c;
    }
    c.version = data.get(at.saturating_add(4)).copied().unwrap_or(0);
    if c.version != LITE_VERSION {
        c.result = Result::BadVersion;
        return c;
    }
    if avail < HEADER_SIZE {
        c.result = Result::Truncated;
        return c;
    }
    let count = data
        .get(at.saturating_add(5)..)
        .and_then(|r| r.first_chunk::<2>())
        .map_or(0, |b| u16::from_le_bytes(*b));
    c.declared_count = u32::from(count);
    c.size_slack = (avail as i64).saturating_sub(
        (HEADER_SIZE as i64).saturating_add(i64::from(count).saturating_mul(RECORD_SIZE as i64)),
    );
    if count == 0 {
        c.result = Result::NoRecords;
        return c;
    }
    let fits = avail
        .saturating_sub(HEADER_SIZE)
        .checked_div(RECORD_SIZE)
        .unwrap_or(0);
    let to_parse = usize::from(count).min(fits);
    let mut far_sum = 0.0_f64;
    for i in 0..to_parse {
        let start = at
            .saturating_add(HEADER_SIZE)
            .saturating_add(i.saturating_mul(RECORD_SIZE));
        let Some(rec) = data.get(start..start.saturating_add(RECORD_SIZE)) else {
            break;
        };
        let word = |o: usize| u32_at(rec, o);
        let raw_intensity = rec.get(0x17).copied().unwrap_or(0);
        let fl = FileLight {
            pos: [word(0) as i32, word(4) as i32, word(8) as i32],
            near_dist: word(0x0C),
            far_dist: word(0x10),
            bgr: [
                rec.get(0x14).copied().unwrap_or(0),
                rec.get(0x15).copied().unwrap_or(0),
                rec.get(0x16).copied().unwrap_or(0),
            ],
            raw_intensity,
            intensity: f32::from(raw_intensity) * INTENSITY_SCALE - INTENSITY_BIAS,
        };
        if fl.intensity < -INTENSITY_LIMIT || fl.intensity > INTENSITY_LIMIT {
            c.bad_intensity = c.bad_intensity.saturating_add(1);
        }
        if fl.pos.iter().any(|&p| p <= -POS_LIMIT || p >= POS_LIMIT) {
            c.bad_position = c.bad_position.saturating_add(1);
        }
        if fl.far_dist == 0 || fl.far_dist >= RANGE_LIMIT || fl.near_dist > fl.far_dist {
            c.bad_range = c.bad_range.saturating_add(1);
        }
        if fl.intensity < 0.0 {
            c.negative = c.negative.saturating_add(1);
        }
        if c.lights.is_empty() {
            c.bb_min = fl.pos;
            c.bb_max = fl.pos;
            c.far_min = fl.far_dist;
            c.far_max = fl.far_dist;
        } else {
            for ((lo, hi), p) in c.bb_min.iter_mut().zip(c.bb_max.iter_mut()).zip(fl.pos) {
                *lo = (*lo).min(p);
                *hi = (*hi).max(p);
            }
            c.far_min = c.far_min.min(fl.far_dist);
            c.far_max = c.far_max.max(fl.far_dist);
        }
        far_sum += f64::from(fl.far_dist);
        c.lights.push(fl);
    }
    c.parsed = u32::try_from(c.lights.len()).unwrap_or(u32::MAX);
    if c.parsed != 0 {
        c.far_mean = far_sum / f64::from(c.parsed);
    }
    c.result = if c.parsed == c.declared_count {
        Result::Ok
    } else {
        Result::Truncated
    };
    c
}

/// `FormatCensus(c, max_listed)`, one line per row.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the census lines, one line per row in order"
)]
pub fn format_census(c: &Census, max_listed: u32) -> Vec<String> {
    let mut out = vec![
        format!(
            "=== LITE census: map {}, file {}, Gw.dat {} ===",
            c.map_id,
            c.file_id,
            if c.dat_loaded { "loaded" } else { "NOT LOADED" }
        ),
        format!("result: {}", result_text(c.result)),
    ];
    if matches!(c.result, Result::NoMapFileId | Result::FileUnreadable) {
        out.push("nothing was read: the map file was not found.".to_owned());
        return out;
    }
    let chunk_total = c.chunk_ids.len();
    if c.found_elsewhere {
        out.push(format!(
            "*** the 'LITE' block is in chunk {:#010x}, not {LIGHT_CHUNK_ID:#010x}.",
            c.chunk_id
        ));
    } else if c.result == Result::ChunkAbsent {
        out.push(format!(
            "chunk {LIGHT_CHUNK_ID:#010x}: ABSENT ({chunk_total} chunks in the file)"
        ));
    } else {
        out.push(format!(
            "chunk: {:#010x} ({chunk_total} chunks in the file)",
            c.chunk_id
        ));
    }
    if matches!(c.result, Result::ChunkAbsent | Result::BadMagic) {
        let ids: Vec<String> = c
            .chunk_ids
            .iter()
            .take(24)
            .map(|id| format!("{id:#010x}"))
            .collect();
        out.push(format!("chunks present: {}", ids.join(" ")));
        out.push("no 'LITE' 4CC in any chunk of this map file.".to_owned());
        return out;
    }
    out.push(format!("version: {} (must be 2)", c.version));
    if c.result == Result::BadVersion {
        out.push(
            "the version byte is not 2, so the blob framing changed. Nothing was parsed."
                .to_owned(),
        );
        return out;
    }
    out.push(format!(
        "count: {} declared, {} parsed",
        c.declared_count, c.parsed
    ));
    if c.result == Result::NoRecords {
        out.push(
            "the header is valid and the count is zero: this map genuinely has no local lights."
                .to_owned(),
        );
        return out;
    }
    if c.parsed == 0 {
        out.push(
            "the payload is too short to hold even the 7-byte header's worth of records."
                .to_owned(),
        );
        return out;
    }
    out.push(format!(
        "aggregate: {} lights, {} with NEGATIVE intensity (they subtract light)",
        c.parsed, c.negative
    ));
    out.push(format!(
        "farDist: min {}, max {}, mean {:.1}",
        c.far_min, c.far_max, c.far_mean
    ));
    out.push(format!(
        "bbox x {}..{}  y {}..{}  z {}..{}",
        c.bb_min[0], c.bb_max[0], c.bb_min[1], c.bb_max[1], c.bb_min[2], c.bb_max[2]
    ));
    let [x, y, z] = std::array::from_fn::<i64, 3, _>(|k| {
        let at = |b: &[i32; 3]| b.get(k).copied().map_or(0, i64::from);
        at(&c.bb_max).saturating_sub(at(&c.bb_min))
    });
    out.push(format!(
        "extent {x} x {y} x {z} game units (a whole map is tens of thousands of units across)"
    ));
    out.push(format!(
        "tripwires: bad intensity {}, bad position {}, bad range {}, payload slack {} bytes",
        c.bad_intensity, c.bad_position, c.bad_range, c.size_slack
    ));
    if c.bad_intensity != 0 {
        out.push(format!(
            "*** TRIPWIRE: {} decoded intensities are outside [-30.1,+30.1]. The record layout MOVED - do not trust any number above.",
            c.bad_intensity
        ));
    }
    if c.size_slack != 0 {
        out.push(format!(
            "*** TRIPWIRE: the payload is 7 + count*24 {:+} bytes. The 24-byte stride or the header framing moved; treat the rows below as suspect.",
            c.size_slack
        ));
    }
    if c.bad_position != 0 {
        out.push(format!(
            "*** TRIPWIRE: {} positions lie past +-{POS_LIMIT} units. Either the field offsets moved or the positions are being read as the wrong type.",
            c.bad_position
        ));
    }
    if c.bad_range != 0 {
        out.push(format!(
            "*** {} lights have a zero/absurd far distance or near > far. A far of 0 is a dead light in the client too (32/0 = INF), so a few are plausible.",
            c.bad_range
        ));
    }
    if c.result == Result::Truncated {
        out.push(format!(
            "*** TRUNCATED: the header claims {} records but only {} fit in the chunk.",
            c.declared_count, c.parsed
        ));
    }
    let listed = max_listed.min(c.parsed);
    out.push(format!(
        "lights ({listed} of {}; near/far in game units, BGR in file byte order):",
        c.parsed
    ));
    for (i, fl) in c
        .lights
        .iter()
        .take(usize::try_from(listed).unwrap_or(0))
        .enumerate()
    {
        out.push(format!(
            "  [{i:3}] pos {:7},{:7},{:7} near {:6} far {:6} BGR {:3},{:3},{:3} raw {:3} I {:+7.2}{}",
            fl.pos[0],
            fl.pos[1],
            fl.pos[2],
            fl.near_dist,
            fl.far_dist,
            fl.bgr[0],
            fl.bgr[1],
            fl.bgr[2],
            fl.raw_intensity,
            fl.intensity,
            if fl.intensity < 0.0 { " NEG" } else { "" }
        ));
    }
    out
}

/// What `/litecensus` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CensusArg {
    /// One map: the given id, else the current one.
    One(Option<u32>),
    /// `all [max]`: every map, at most `max` files (0: no limit).
    All(u32),
}

/// `ChatCommand`'s parse: `all` (any case) then a budget
/// (`wcstoul`: a non-number is 0), else a first word starting with a digit
/// as the map id (`wcstoul`'s leading digits), else the current map.
#[must_use]
pub fn parse(args: &[String]) -> CensusArg {
    let leading = |s: &str| -> u32 {
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().unwrap_or(u32::MAX)
    };
    match args.first() {
        Some(w) if w.eq_ignore_ascii_case("all") => CensusArg::All(args.get(1).map_or(0, |b| {
            if b.starts_with(|c: char| c.is_ascii_digit()) {
                leading(b)
            } else {
                0
            }
        })),
        Some(w) if w.starts_with(|c: char| c.is_ascii_digit()) => CensusArg::One(Some(leading(w))),
        _ => CensusArg::One(None),
    }
}

/// `CensusAllMaps`' tally, fed one census per distinct map file.
#[derive(Clone, Debug, Default)]
pub struct Sweep {
    lines: Vec<String>,
    /// Map ids with a file id.
    pub resolved: u32,
    /// Distinct map files read.
    pub files_read: u32,
    /// Distinct files past the budget.
    pub over_budget: u32,
    with_chunk: u32,
    with_lights: u32,
    no_chunk: u32,
    unreadable: u32,
    anomalies: u32,
    total_lights: u32,
    total_negative: u32,
    busiest_count: u32,
    busiest_map: u32,
    far_lo: Option<u32>,
    far_hi: u32,
    hist: [u32; 8],
}

impl Sweep {
    /// The sweep's heading over `map_count` map ids.
    #[must_use]
    pub fn new(map_count: u32, dat_loaded: bool) -> Self {
        Self {
            lines: vec![format!(
                "=== LITE census sweep: map ids 0..{}, Gw.dat {} ===",
                map_count.saturating_sub(1),
                if dat_loaded { "loaded" } else { "NOT LOADED" }
            )],
            ..Self::default()
        }
    }

    /// One distinct map file's census.
    pub fn add(&mut self, c: &Census) {
        let (mid, fid) = (c.map_id, c.file_id);
        match c.result {
            Result::NoMapFileId | Result::FileUnreadable => {
                self.unreadable = self.unreadable.saturating_add(1);
                return;
            }
            Result::ChunkAbsent => {
                self.no_chunk = self.no_chunk.saturating_add(1);
                return;
            }
            Result::BadMagic => {
                self.no_chunk = self.no_chunk.saturating_add(1);
                self.anomalies = self.anomalies.saturating_add(1);
                self.lines.push(format!(
                    "map {mid:4} file {fid:6}: 0x2000000F present but holds no 'LITE' magic"
                ));
                return;
            }
            Result::BadVersion => {
                self.with_chunk = self.with_chunk.saturating_add(1);
                self.anomalies = self.anomalies.saturating_add(1);
                self.lines.push(format!(
                    "map {mid:4} file {fid:6}: 'LITE' version {}, expected 2",
                    c.version
                ));
                return;
            }
            Result::NoRecords => {
                self.with_chunk = self.with_chunk.saturating_add(1);
                return;
            }
            Result::Truncated => {
                self.anomalies = self.anomalies.saturating_add(1);
                self.lines.push(format!(
                    "map {mid:4} file {fid:6}: 'LITE' truncated, {} declared / {} parsed",
                    c.declared_count, c.parsed
                ));
            }
            Result::Ok => {}
        }
        self.with_chunk = self.with_chunk.saturating_add(1);
        if c.parsed == 0 {
            return;
        }
        self.with_lights = self.with_lights.saturating_add(1);
        self.total_lights = self.total_lights.saturating_add(c.parsed);
        self.total_negative = self.total_negative.saturating_add(c.negative);
        if c.parsed > self.busiest_count {
            self.busiest_count = c.parsed;
            self.busiest_map = mid;
        }
        self.far_lo = Some(self.far_lo.map_or(c.far_min, |lo| lo.min(c.far_min)));
        self.far_hi = self.far_hi.max(c.far_max);
        let bucket = match c.parsed {
            0..=2 => 0,
            3..=4 => 1,
            5..=8 => 2,
            9..=16 => 3,
            17..=32 => 4,
            33..=64 => 5,
            65..=128 => 6,
            _ => 7,
        };
        if let Some(n) = self.hist.get_mut(bucket) {
            *n = n.saturating_add(1);
        }
        let odd =
            c.found_elsewhere || c.bad_intensity != 0 || c.bad_position != 0 || c.size_slack != 0;
        if odd {
            self.anomalies = self.anomalies.saturating_add(1);
        }
        self.lines.push(format!(
            "map {mid:4} file {fid:6}: {:4} lights, {:3} neg, far {:6}..{:6} mean {:7.0}, bbox {:7}..{:7} {:7}..{:7} {:7}..{:7}{}",
            c.parsed,
            c.negative,
            c.far_min,
            c.far_max,
            c.far_mean,
            c.bb_min[0],
            c.bb_max[0],
            c.bb_min[1],
            c.bb_max[1],
            c.bb_min[2],
            c.bb_max[2],
            if odd { "  <-- ANOMALY" } else { "" }
        ));
    }

    /// The report: the per-map rows, then `--- summary ---` and its rows.
    #[must_use]
    pub fn finish(mut self, map_count: u32, elapsed_ms: u128) -> Vec<String> {
        self.lines.push(SUMMARY.to_owned());
        self.lines.push(format!(
            "map ids with a file id: {} of {map_count}; distinct map files read: {}",
            self.resolved, self.files_read
        ));
        if self.over_budget != 0 {
            self.lines.push(format!(
                "{} further map files were skipped by the max_files budget - the numbers below are a SAMPLE, not the whole game.",
                self.over_budget
            ));
        }
        self.lines.push(format!(
            "unreadable: {}; no 'LITE' chunk: {}; with a 'LITE' chunk: {}; with >=1 light: {}",
            self.unreadable, self.no_chunk, self.with_chunk, self.with_lights
        ));
        self.lines.push(format!(
            "total lights: {}; negative intensity: {}; busiest map {} with {} lights",
            self.total_lights, self.total_negative, self.busiest_map, self.busiest_count
        ));
        let h = self.hist;
        self.lines.push(format!(
            "count distribution: 1-2:{} 3-4:{} 5-8:{} 9-16:{} 17-32:{} 33-64:{} 65-128:{} 129+:{}",
            h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]
        ));
        if self.with_lights != 0 {
            self.lines.push(format!(
                "farDist across every light: {}..{}; mean lights per populated map: {:.1}",
                self.far_lo.unwrap_or(u32::MAX),
                self.far_hi,
                f64::from(self.total_lights) / f64::from(self.with_lights)
            ));
        }
        self.lines
            .push(format!("anomalies flagged: {}", self.anomalies));
        self.lines.push(format!("elapsed: {elapsed_ms} ms"));
        if self.with_lights == 0 {
            self.lines.push(
                "NOTE: zero lights anywhere. Before concluding there is no content, check that 'no map file id' and 'unreadable' are not the dominant outcomes above - a cold map->file cache looks identical to an empty game."
                    .to_owned(),
            );
        }
        self.lines
    }
}

/// The summary's heading (the chat shows the report from it).
pub const SUMMARY: &str = "--- summary ---";

/// The sweep's opening chat line.
#[must_use]
pub fn sweep_line(limited: bool) -> String {
    format!(
        "[litecensus] sweeping every known map file{} - the client will hitch. The full report goes to Eden's log.",
        if limited { " (limited)" } else { "" }
    )
}

/// The one-map tail line when more lights than the chat lists exist.
#[must_use]
pub fn further_line(parsed: u32) -> Option<String> {
    (parsed > CHAT_LISTED).then(|| {
        format!(
            "[litecensus] {} further lights are in Eden's log.",
            parsed.saturating_sub(CHAT_LISTED)
        )
    })
}

#[cfg(test)]
mod tests;
