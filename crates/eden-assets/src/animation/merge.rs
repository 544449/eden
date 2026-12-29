//! Additional animation files: loading them and merging their sequences into
//! one `0x0FA1`.
//!
//! See [`super`] for the distribution note.
//!
//! # How additional files work
//!
//! A skeleton file's stream 0 carries a `0x0BBD` name table beside its
//! `0x0BB9`. When the `0x0BB9` is expanded, every file the table names is
//! read: its **stream-2** `0x0FA1` is walked (`read_partial`) and checked
//! against the file being expanded (`+0x0C`, `+0x10` and the `+0x2C` transform
//! count). A file that passes is a *partial skeleton*; then its own stream-0
//! `0x0BBD` is read the same way, so the partials are in depth-first order. The
//! accepted names become `0x0FA8`, and a sequence's leading byte is its
//! partial's index: `0` for the file itself, `i` for the `i`-th accepted file.
//!
//! With more than one partial the sequence and event tables are **rebuilt**
//! (`merge`): every partial's own sequences (leading byte `0`) are sorted by
//! `(id, partial)`, a repeated id keeps only its lowest partial's entries, and
//! the events each kept sequence names are copied out in that order and
//! renumbered.
//!
//! # Where Eden differs, and why
//!
//! - **Where an additional file comes from.** Eden expands the file itself (the
//!   caller's [`AdditionalFiles`]), whether or not its stored stream 2 exists,
//!   and so always produces the full merge the archive holds.
//! - **Only id-encoded names.** A name that is not an encoded file id is a
//!   relative filesystem path. Eden reads no loose files: such a name is skipped
//!   and reported ([`Skipped::NotAnId`]).
//! - **Bounded.** Eden stops at [`MAX_DEPTH`] and at 254 accepted files (the
//!   index is a byte), and refuses an event index past a partial's event table.
//!
//! # The parser questions
//!
//! - **Minimum valid input.** A name table shorter than 8 bytes, or with a
//!   version other than 1 or a count of 0, means "no additional files".
//! - **Maximum allocation.** Bounded by the inputs: one info per sequence
//!   record read, one 23-byte record and at most 255 events out per info.
//! - **Truncation / invalid offset.** A name that runs off its table ends the
//!   walk there ([`Skipped::Truncated`]) and the file's own animation still
//!   expands. A partial whose walk does not land exactly on its chunk's end is
//!   skipped.

use eden_core::Cursor;

use super::bloat::{
    BloatError, KEY_COUNT_OFFSET, OFF_ACTION_POINTS, OFF_DEFORMERS, OFF_EVENTS, OFF_FILE_TRIGGERS,
    OFF_LOD_BANDS, OFF_MODEL_SIGNATURE, OFF_SEQUENCES, OFF_SOUND_EXTRAS, OFF_SOUNDS, OFF_TEX_ANIMS,
    OFF_TRANSFORMS, OFF_VIS_SIGNATURE, TEX_ANIM_KEY_LEN, TEX_ANIM_RECORD_LEN, TrackKind,
};
use super::sounds::{
    DEFORMER_HEAD_LEN, DEFORMER_KEY_COUNT_AT, DEFORMER_KEY_LEN, PLACED_SOUND_LEN, SOUND_EXTRA_LEN,
};
use crate::model::{
    ACTION_POINT_LEN, LOD_BAND_LEN, SEQUENCE_RECORD_LEN, SKELETON_HEADER_LEN, TRANSFORM_RECORD_LEN,
};

/// The source chunk holding the additional-file name table (3005).
pub const ADDITIONAL_NAMES_CHUNK_ID: u32 = 0x0BBD;

/// The expanded chunk holding the accepted names (4008).
pub const ADDITIONAL_FILES_CHUNK_ID: u32 = 0x0FA8;

/// How deep Eden follows additional files' own name tables.
pub const MAX_DEPTH: u8 = 8;

/// The most additional files one expansion accepts: partial 0 is the file
/// itself and the index is stored in a byte.
pub const MAX_ADDITIONAL: usize = 254;

/// Bytes of an expanded sequence record.
const SEQUENCE_LEN: usize = SEQUENCE_RECORD_LEN;

/// Bytes of the expanded header.
const HEADER_LEN: usize = SKELETON_HEADER_LEN;

/// Bytes of a position or scale key in a key block: a `u32` tick and three
/// `f32`.
const VEC3_KEY_LEN: usize = 0x10;

/// Bytes of a rotation key in a key block: a `u32` tick and four `f32`.
const QUAT_KEY_LEN: usize = 0x14;

/// Bytes of one event time; the event table is `u32 time[n]` then `u8 tag[n]`.
const EVENT_TIME_LEN: usize = 4;

/// Bytes per file trigger in **the partial walk**. An expanded chunk holds 12
/// per trigger, so a file with triggers does not walk; no shipped file sets the
/// flag.
const FILE_TRIGGER_WALK_LEN: usize = 6;

/// A sequence record's fields (`crate::model::skeleton::Sequence`'s table):
/// id, start, end, first event, last event, loop offset, param.
const SEQ_ID: usize = 0x01;
/// See [`SEQ_ID`].
const SEQ_START: usize = 0x05;
/// See [`SEQ_ID`].
const SEQ_END: usize = 0x09;
/// See [`SEQ_ID`].
const SEQ_FIRST_EVENT: usize = 0x0D;
/// See [`SEQ_ID`].
const SEQ_LAST_EVENT: usize = 0x0E;
/// See [`SEQ_ID`].
const SEQ_LOOP: usize = 0x0F;
/// See [`SEQ_ID`].
const SEQ_PARAM: usize = 0x13;

/// 65,536 or more kept sequences fail the merge.
const MAX_SEQUENCES: usize = 0x1_0000;

/// The path-to-id conversion: each of the name's first two units
/// must exceed this, and a third, if present, too.
const NAME_UNIT_FLOOR: u16 = 0xFF;

/// The path-to-id conversion: the second unit's weight in `a + b * 0xFF00`.
const NAME_UNIT_WEIGHT: u32 = 0xFF00;

/// The path-to-id conversion: the bias subtracted from `a + b * 0xFF00`.
const NAME_ID_BIAS: u32 = 0x00FF_00FF;

/// The quicksort the merge and the sound placement use: middle element to the
/// front as pivot, a Hoare partition that steps over keys equal to the pivot,
/// the smaller side first, an explicit stack.
///
/// **Not `sort_by`:** records whose keys tie — two segments of one file sharing
/// an id, which `15018` has — must come out in this order, and a stable sort
/// puts them in another.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "every index stays inside [lo, hi), a sub-range of the slice; the client's own loop shape is the point"
)]
pub(crate) fn client_sort<T>(items: &mut [T], less: impl Fn(&T, &T) -> bool) {
    if items.len() < 2 {
        return;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, items.len());
    loop {
        items.swap(lo + (hi - lo) / 2, lo);
        let (mut rise, mut fall) = (lo, hi);
        let (up, down) = loop {
            // Forward past everything not above the pivot, back past
            // everything not below it: keys equal to the pivot are passed by
            // both scans and stay where they are.
            let mut up = rise + 1;
            while up != hi && !less(&items[lo], &items[up]) {
                up += 1;
            }
            let mut down = fall - 1;
            while down != lo && !less(&items[down], &items[lo]) {
                down -= 1;
            }
            if down < up {
                break (up, down);
            }
            items.swap(up, down);
            (rise, fall) = (up, down);
        };
        items.swap(lo, down);
        let (left, right) = ((lo, down), (up, hi));
        let next = if down - lo < hi - up {
            if up + 1 < hi {
                stack.push(right);
            }
            (lo + 1 < down).then_some(left)
        } else {
            if lo + 1 < down {
                stack.push(left);
            }
            (up + 1 < hi).then_some(right)
        };
        match next.or_else(|| stack.pop()) {
            Some(range) => (lo, hi) = range,
            None => return,
        }
    }
}

/// The path-to-id conversion: two `u16` above `0xFF`, then a NUL — or a third
/// above `0xFF` and then a NUL — is a file id; anything else is a path.
#[must_use]
pub fn file_id_from_name(name: &[u16]) -> Option<u32> {
    let at = |i: usize| name.get(i).copied().unwrap_or(0);
    let (a, b, c, d) = (at(0), at(1), at(2), at(3));
    let above = |unit: u16| unit > NAME_UNIT_FLOOR;
    if above(a) && above(b) && (c == 0 || above(c)) && (c == 0 || d == 0) {
        u32::from(b)
            .checked_mul(NAME_UNIT_WEIGHT)?
            .checked_add(u32::from(a))?
            .checked_sub(NAME_ID_BIAS)
    } else {
        None
    }
}

/// One name of a `0x0BBD` table.
#[derive(Clone, Debug)]
pub struct AdditionalName<'a> {
    /// The UTF-16 units, NUL excluded.
    pub units: Vec<u16>,
    /// The bytes as stored, NUL included: what `0x0FA8` carries.
    pub raw: &'a [u8],
}

/// The names of a `0x0BBD` payload, or none when the gate (`size >= 8`, version
/// `1`, count `!= 0`) says there are none.
///
/// # Errors
///
/// [`BloatError::AdditionalNames`] when a name runs off the table.
pub fn additional_names(payload: &[u8]) -> Result<Vec<AdditionalName<'_>>, BloatError> {
    match read_names(payload) {
        (names, None) => Ok(names),
        (_, Some(offset)) => Err(BloatError::AdditionalNames { offset }),
    }
}

/// The names before the first one that runs off the table, and where that
/// one began.
fn read_names(payload: &[u8]) -> (Vec<AdditionalName<'_>>, Option<usize>) {
    let mut cur = Cursor::new(payload);
    let mut names = Vec::new();
    let (Ok(1), Ok(count)) = (cur.u32_le(), cur.u32_le()) else {
        return (names, None);
    };
    for _ in 0..count {
        let start = cur.position();
        let mut units = Vec::new();
        loop {
            match cur.u16_le() {
                Ok(0) => break,
                Ok(unit) => units.push(unit),
                Err(_) => return (names, Some(start)),
            }
        }
        let len = cur.position().saturating_sub(start);
        let Ok(raw) = cur.at(start).and_then(|mut c| c.take(len)) else {
            return (names, Some(start));
        };
        names.push(AdditionalName { units, raw });
    }
    (names, None)
}

/// An additional file as [`AdditionalFiles`] serves it.
#[derive(Clone, Debug, Default)]
pub struct AdditionalFile {
    /// Its expanded `0x0FA1` payload: stream 2's, or Eden's own expansion.
    pub skeleton: Vec<u8>,
    /// Its own stream-0 `0x0BBD` payload, if it has one.
    pub names: Option<Vec<u8>>,
}

/// Where the merge gets additional files from.
pub trait AdditionalFiles {
    /// The file `file_id` in expanded form, or `None` when it cannot be had.
    /// `depth` is how many name tables deep the request is (1 for the file's
    /// own table), for an implementation that expands recursively and must
    /// bound itself.
    fn open(&mut self, file_id: u32, depth: u8) -> Option<AdditionalFile>;
}

/// No additional files: the expansion of a file on its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoAdditionalFiles;

impl AdditionalFiles for NoAdditionalFiles {
    fn open(&mut self, _file_id: u32, _depth: u8) -> Option<AdditionalFile> {
        None
    }
}

/// Why a named file did not become a partial.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skipped {
    /// The name is not an id-encoded name (it is a filesystem path).
    NotAnId,
    /// [`AdditionalFiles::open`] had nothing.
    Unavailable(u32),
    /// Its `0x0FA1` did not walk to its end.
    Malformed(u32),
    /// A signature or the transform count differs from the file being
    /// expanded.
    Differs(u32),
    /// [`MAX_DEPTH`] or [`MAX_ADDITIONAL`] was reached.
    Bound(u32),
    /// A name ran off its table at this byte; the names after it are not
    /// read. Eden keeps what it read before and the file's own animation.
    Truncated(usize),
}

/// A partial skeleton: what the merge reads out of one file's `0x0FA1`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Partial {
    /// `0` for the file being expanded, `i` for the `i`-th accepted file.
    pub skel_index: u32,
    /// The expanded sequence records, 23 bytes each.
    pub sequences: Vec<u8>,
    /// `hdr+0x3C`: how many events the two runs below hold.
    pub event_count: u16,
    /// `event_count` little-endian `u32` times.
    pub event_times: Vec<u8>,
    /// `event_count` tag bytes.
    pub event_tags: Vec<u8>,
}

/// The expanded-header fields the acceptance check compares.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Signature {
    /// `+0x0C`, the "model signature".
    pub model: u32,
    /// `+0x10`, the "vis signature".
    pub vis: u32,
    /// `+0x2C`: the transform count.
    pub transforms: u32,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at.checked_add(4)?)
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map(u32::from_le_bytes)
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..at.checked_add(2)?)
        .and_then(|w| <[u8; 2]>::try_from(w).ok())
        .map(u16::from_le_bytes)
}

/// Advances past `count` records of `stride` bytes, bounded first.
fn skip_n(cur: &mut Cursor<'_>, count: usize, stride: usize) -> Option<()> {
    let n = cur.bounded_count(count, stride).ok()?;
    cur.skip(n.checked_mul(stride)?).ok()
}

/// Advances past `count` records of a `head`-byte head whose `u32` at
/// `count_at` counts `stride`-byte keys that follow it.
fn skip_keyed(
    cur: &mut Cursor<'_>,
    count: usize,
    head: usize,
    count_at: usize,
    stride: usize,
) -> Option<()> {
    let _ = cur.bounded_count(count, head).ok()?;
    for _ in 0..count {
        let k = word(cur.take(head).ok()?, count_at)?;
        skip_n(cur, usize::try_from(k).ok()?, stride)?;
    }
    Some(())
}

/// The walk over an expanded `0x0FA1`: every table the header counts, in
/// order, landing exactly on the chunk's end.
///
/// `None` where it does not.
pub(crate) fn read_partial(fa1: &[u8]) -> Option<(Signature, Partial)> {
    walk_partial(fa1).map(|(signature, partial, _)| (signature, partial))
}

/// The `hdr+0x48` texture-animation section of an expanded `0x0FA1`: the
/// record count and the section's bytes (records, then key blocks), located
/// by the same walk as [`read_partial`]. `None` where that walk fails.
pub(crate) fn tex_anim_section(fa1: &[u8]) -> Option<(usize, &[u8])> {
    walk_partial(fa1).map(|(_, _, [tex, ..])| tex)
}

/// The colour-ramp section (`hdr+0x50` count, [`TrackKind::ColorAnims`]) of an
/// expanded `0x0FA1`: the record count and the section's bytes (each record's
/// 8-byte header, then its keys), located by the [`read_partial`] walk.
pub(crate) fn color_anim_section(fa1: &[u8]) -> Option<(usize, &[u8])> {
    walk_partial(fa1).map(|(_, _, [_, colour, ..])| colour)
}

/// The cloud scale-ramp section (`hdr+0x54` count,
/// [`TrackKind::CloudScaleAnims`]) of an expanded `0x0FA1`: the record count
/// and the section's bytes.
pub(crate) fn cloud_scale_section(fa1: &[u8]) -> Option<(usize, &[u8])> {
    walk_partial(fa1).map(|(_, _, [_, _, scale, ..])| scale)
}

/// The shader-constant track sections of an expanded `0x0FA1`
/// ([`TrackKind::FloatAnims`], [`TrackKind::ByteAnims`],
/// [`TrackKind::Coord4fAnims`]), each as a
/// record count and its bytes, located by the [`read_partial`] walk.
pub(crate) fn constant_anim_sections(fa1: &[u8]) -> Option<[TexAnimSpan<'_>; 3]> {
    walk_partial(fa1).map(|(_, _, [_, _, _, floats, bytes, coord4fs])| [floats, bytes, coord4fs])
}

/// [`tex_anim_section`]'s answer: the record count and the section's bytes.
type TexAnimSpan<'a> = (usize, &'a [u8]);

/// [`read_partial`]'s walk, also returning the texture-animation, colour,
/// cloud-scale, float, byte and four-float track spans.
fn walk_partial(fa1: &[u8]) -> Option<(Signature, Partial, [TexAnimSpan<'_>; 6])> {
    let header = fa1.get(..HEADER_LEN)?;
    let h32 = |at| word(header, at).and_then(|v| usize::try_from(v).ok());
    let h16 = |at| half(header, at).map(usize::from);
    let track = |kind: TrackKind| {
        let layout = kind.layout();
        let count = match layout.stamp_width {
            1 => header.get(layout.stamp_offset).copied().map(usize::from),
            2 => h16(layout.stamp_offset),
            _ => h32(layout.stamp_offset),
        };
        count.map(|n| (n, layout))
    };
    let skip_track = |cur: &mut Cursor<'_>, kind| {
        let (n, layout) = track(kind)?;
        skip_keyed(
            cur,
            n,
            layout.record_header_len,
            KEY_COUNT_OFFSET,
            layout.key_stride,
        )
    };

    let mut cur = Cursor::new(fa1);
    cur.skip(HEADER_LEN).ok()?;
    skip_n(&mut cur, h32(OFF_LOD_BANDS)?, LOD_BAND_LEN)?;
    skip_n(&mut cur, h32(OFF_ACTION_POINTS)?, ACTION_POINT_LEN)?;
    let transforms = h32(OFF_TRANSFORMS)?;
    skip_n(&mut cur, transforms, TRANSFORM_RECORD_LEN)?;
    for _ in 0..transforms {
        // `{u16 position, u16 rotation, u16 scale}` key counts, then the keys.
        let (a, b, c) = (cur.u16_le().ok()?, cur.u16_le().ok()?, cur.u16_le().ok()?);
        skip_n(
            &mut cur,
            usize::from(a).checked_add(usize::from(c))?,
            VEC3_KEY_LEN,
        )?;
        skip_n(&mut cur, usize::from(b), QUAT_KEY_LEN)?;
    }
    skip_track(&mut cur, TrackKind::VisTracks)?;
    let event_count = h16(OFF_EVENTS)?;
    let times = cur.take(event_count.checked_mul(EVENT_TIME_LEN)?).ok()?;
    let tags = cur.take(event_count).ok()?;
    let sequence_count = h32(OFF_SEQUENCES)?;
    let sequences = cur.take(sequence_count.checked_mul(SEQUENCE_LEN)?).ok()?;
    skip_keyed(
        &mut cur,
        h16(OFF_DEFORMERS)?,
        DEFORMER_HEAD_LEN,
        DEFORMER_KEY_COUNT_AT,
        DEFORMER_KEY_LEN,
    )?;
    skip_n(&mut cur, h32(OFF_SOUNDS)?, PLACED_SOUND_LEN)?;
    skip_n(&mut cur, h32(OFF_SOUND_EXTRAS)?, SOUND_EXTRA_LEN)?;
    let tex = h32(OFF_TEX_ANIMS)?;
    let tex_start = cur.position();
    skip_n(&mut cur, tex, TEX_ANIM_RECORD_LEN)?;
    for _ in 0..tex {
        let (a, b) = (cur.u16_le().ok()?, cur.u16_le().ok()?);
        skip_n(
            &mut cur,
            usize::from(a).checked_add(usize::from(b))?,
            TEX_ANIM_KEY_LEN,
        )?;
    }
    let tex_bytes = fa1.get(tex_start..cur.position())?;
    let empty: &[u8] = &[];
    let mut spans = [(0, empty); 5];
    for (span, kind) in spans.iter_mut().zip([
        TrackKind::ColorAnims,
        TrackKind::CloudScaleAnims,
        TrackKind::FloatAnims,
        TrackKind::ByteAnims,
        TrackKind::Coord4fAnims,
    ]) {
        let (count, _) = track(kind)?;
        let start = cur.position();
        skip_track(&mut cur, kind)?;
        *span = (count, fa1.get(start..cur.position())?);
    }
    skip_n(&mut cur, h16(OFF_FILE_TRIGGERS)?, FILE_TRIGGER_WALK_LEN)?;
    if !cur.is_empty() {
        return None;
    }
    let signature = Signature {
        model: word(header, OFF_MODEL_SIGNATURE)?,
        vis: word(header, OFF_VIS_SIGNATURE)?,
        transforms: u32::try_from(transforms).ok()?,
    };
    let partial = Partial {
        skel_index: 0,
        sequences: sequences.to_vec(),
        event_count: u16::try_from(event_count).ok()?,
        event_times: times.to_vec(),
        event_tags: tags.to_vec(),
    };
    let [colours, scale, floats, bytes, coord4fs] = spans;
    Some((
        signature,
        partial,
        [(tex, tex_bytes), colours, scale, floats, bytes, coord4fs],
    ))
}

/// What [`load_additional`] produced.
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    /// The accepted files' partials, in acceptance order (index `i` is
    /// skeleton index `i + 1`).
    pub(crate) partials: Vec<Partial>,
    /// The `0x0FA8` payload — `u32 count` then each accepted name's bytes —
    /// or empty when nothing was accepted, and then there is no `0x0FA8`.
    pub table: Vec<u8>,
    /// The names that were not accepted, in walk order.
    pub skipped: Vec<Skipped>,
}

impl Loaded {
    /// How many files were accepted.
    #[must_use]
    pub fn accepted(&self) -> usize {
        self.partials.len()
    }
}

/// Loads the additional files a `0x0BBD` payload names. Total: whatever cannot
/// be loaded is in [`Loaded::skipped`].
pub fn load_additional(names: &[u8], base: Signature, files: &mut dyn AdditionalFiles) -> Loaded {
    let mut loaded = Loaded::default();
    let mut raw_names = Vec::new();
    walk(names, base, files, 1, &mut loaded, &mut raw_names);
    if let Ok(count) = u32::try_from(loaded.partials.len())
        && count != 0
    {
        loaded.table = count.to_le_bytes().to_vec();
        loaded.table.extend_from_slice(&raw_names);
    }
    loaded
}

fn walk(
    names: &[u8],
    base: Signature,
    files: &mut dyn AdditionalFiles,
    depth: u8,
    loaded: &mut Loaded,
    raw_names: &mut Vec<u8>,
) {
    let (names, broken) = read_names(names);
    for name in names {
        let Some(id) = file_id_from_name(&name.units) else {
            loaded.skipped.push(Skipped::NotAnId);
            continue;
        };
        if depth > MAX_DEPTH || loaded.partials.len() >= MAX_ADDITIONAL {
            loaded.skipped.push(Skipped::Bound(id));
            continue;
        }
        let Some(file) = files.open(id, depth) else {
            loaded.skipped.push(Skipped::Unavailable(id));
            continue;
        };
        let Some((signature, mut partial)) = read_partial(&file.skeleton) else {
            loaded.skipped.push(Skipped::Malformed(id));
            continue;
        };
        if signature != base {
            loaded.skipped.push(Skipped::Differs(id));
            continue;
        }
        partial.skel_index = u32::try_from(loaded.partials.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        loaded.partials.push(partial);
        raw_names.extend_from_slice(name.raw);
        if let Some(child) = &file.names {
            walk(
                child,
                base,
                files,
                depth.saturating_add(1),
                loaded,
                raw_names,
            );
        }
    }
    if let Some(offset) = broken {
        loaded.skipped.push(Skipped::Truncated(offset));
    }
}

/// One own sequence of one partial.
#[derive(Clone, Copy, Debug)]
struct Info {
    partial: usize,
    id: u32,
    start: u32,
    end: u32,
    loop_offset: u32,
    param: u32,
    first: u8,
    last: u8,
    kept: bool,
}

/// The rebuilt tables and their counts, for the `+0x18` and `+0x3C` stamps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Merged {
    /// 23-byte sequence records.
    pub sequences: Vec<u8>,
    /// How many records [`Self::sequences`] holds.
    pub sequence_count: u32,
    /// `event_count` `u32` times, then `event_count` tags.
    pub events: Vec<u8>,
    /// How many events [`Self::events`] holds.
    pub event_count: u32,
}

/// Merges `partials` — the file itself first — into one sequence table and one
/// event table.
///
/// # Errors
///
/// [`BloatError::Merge`] for a sequence id of 0, no sequence in any partial,
/// 65,536 or more kept — and, Eden's bound, an event index past its partial's
/// event table.
pub(crate) fn merge(partials: &[Partial]) -> Result<Merged, BloatError> {
    let mut infos = Vec::new();
    for (index, p) in partials.iter().enumerate() {
        for r in p.sequences.as_chunks::<SEQUENCE_LEN>().0 {
            if r.first() != Some(&0) {
                continue;
            }
            let at = |off| word(r, off).unwrap_or(0);
            let id = at(SEQ_ID);
            if id == 0 {
                return Err(BloatError::Merge("a sequence id is 0"));
            }
            infos.push(Info {
                partial: index,
                id,
                start: at(SEQ_START),
                end: at(SEQ_END),
                loop_offset: at(SEQ_LOOP),
                param: at(SEQ_PARAM),
                first: r.get(SEQ_FIRST_EVENT).copied().unwrap_or(0),
                last: r.get(SEQ_LAST_EVENT).copied().unwrap_or(0),
                kept: true,
            });
        }
    }
    if infos.is_empty() {
        return Err(BloatError::Merge("no partial has a sequence"));
    }
    client_sort(&mut infos, |a, b| (a.id, a.partial) < (b.id, b.partial));

    // A run of one id keeps the entries of its lowest partial only.
    let mut kept = 0usize;
    for run in infos.chunk_by_mut(|a, b| a.id == b.id) {
        let min = run.iter().map(|i| i.partial).min().unwrap_or(0);
        for info in run {
            info.kept = info.partial == min;
            kept = kept.saturating_add(usize::from(info.kept));
        }
    }
    if kept >= MAX_SEQUENCES {
        return Err(BloatError::Merge("65,536 or more sequences"));
    }

    let mut merged = Merged::default();
    let (mut times, mut tags) = (Vec::new(), Vec::new());
    let mut cursor = 0i32;
    for info in infos.iter().filter(|i| i.kept) {
        let p = partials
            .get(info.partial)
            .ok_or(BloatError::Merge("a partial index is out of range"))?;
        let skel =
            u8::try_from(p.skel_index).map_err(|_| BloatError::Merge("skeleton index over 255"))?;
        let first = cursor;
        cursor = cursor.wrapping_add(i32::from(info.last).wrapping_sub(i32::from(info.first)));
        let rec = &mut merged.sequences;
        rec.push(skel);
        rec.extend_from_slice(&info.id.to_le_bytes());
        rec.extend_from_slice(&info.start.to_le_bytes());
        rec.extend_from_slice(&info.end.to_le_bytes());
        // Both are stored as the low byte.
        rec.push(first.to_le_bytes()[0]);
        rec.push(cursor.to_le_bytes()[0]);
        rec.extend_from_slice(&info.loop_offset.to_le_bytes());
        rec.extend_from_slice(&info.param.to_le_bytes());

        if p.event_count != 0 && info.first < info.last {
            for u in usize::from(info.first)..usize::from(info.last) {
                let past = || BloatError::Merge("an event index is past its table");
                let at = u.checked_mul(EVENT_TIME_LEN).ok_or_else(past)?;
                let time = p
                    .event_times
                    .get(at..at.saturating_add(EVENT_TIME_LEN))
                    .filter(|_| u < usize::from(p.event_count))
                    .ok_or_else(past)?;
                times.extend_from_slice(time);
                tags.push(*p.event_tags.get(u).ok_or_else(past)?);
            }
        }
    }
    merged.sequence_count = u32::try_from(kept).unwrap_or(u32::MAX);
    merged.event_count = u32::try_from(tags.len()).unwrap_or(u32::MAX);
    merged.events = times;
    merged.events.extend_from_slice(&tags);
    Ok(merged)
}

#[cfg(test)]
mod tests;
