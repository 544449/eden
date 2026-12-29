//! `3001 → 4001` — the flag-gated tail of the animation chunk.
//!
//! [`bb9::Bb9Chunk::parse`](crate::animation::bb9::Bb9Chunk::parse) walks a
//! `0x0BB9` chunk as far as the segment array and stops. **Ten more sections
//! can follow**, each selected by a bit of the header flags word; this
//! module reads eight of them; [`super::sounds`] reads the other two.
//!
//! # The format has no offsets, so section order is the whole problem
//!
//! Every section begins where the previous one ended. The read order is
//! **not** the numeric order of the flag bits and **not** the order the
//! sections are appended to the expanded chunk — it is [`SECTION_ORDER`]. A
//! parser that takes them in flag order desynchronises on the first model that
//! has two.
//!
//! `tests/animation_bloat_retail.rs` checks the order, every stride and every
//! header stamp against the stored `0x0FA1` headers of the archive. Header flags
//! `0x0002` and `0x0004` gate no positional section.
//!
//! # The two sections that come first
//!
//! The sequence deformers (flag [`FLAG_SEQ_DEFORMERS`]) and the sounds (flag
//! [`FLAG_SOUNDS`]) are sections 1 and 2 of ten. See [`super::sounds`].
//!
//! # The writer, and what it does not claim
//!
//! [`expand_animation`] assembles the whole `0x0FA1`, including the merge of
//! additional animation files ([`super::merge`]) and the sounds
//! ([`super::sounds`]). **Byte-identical to retail including the key blocks**
//! (see [`bloat_animation`]).
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** Zero bytes, when no tail flag is set — an
//!    absent section is normal, not an error.
//! 2. **Maximum allocation.** Bounded by the input. Every record count and
//!    key count goes through [`Cursor::bounded_count`] against the smallest
//!    encoding of one element before anything is reserved: 8 bytes per
//!    track record (12 for [`TrackKind::VisTracks`]), 24 per texture-anim
//!    record, 6 per file trigger, and 1 byte per VLE key time. Key bytes are
//!    **borrowed**, never copied; only [`TexAnimSection`] allocates, because it
//!    is the only section that is decoded.
//! 3. **Truncation.** [`BloatError::Animation`] wrapping a `Cursor` error, at
//!    the first read that would run past the chunk. Nothing partial is
//!    returned.
//! 4. **Unknown version.** There is no version field at this layer. The gate
//!    is the chunk's own header word, which
//!    [`fa1::Fa1Header::parse`](crate::animation::fa1::Fa1Header::parse)
//!    applies.
//! 5. **Invalid offset.** None exist. Every position is the sum of the
//!    lengths before it — which is exactly why [`AnimationTail::consumed_bytes`]
//!    is the honest handle, and why the retail test asserts an exact fit
//!    rather than a successful parse.
//!
//! See [`super`] for the crate-wide attribution and distribution note.

use eden_core::{Cursor, CursorError};

use super::{
    AnimationError, Vec3Key,
    bb9::{BB9_HEADER_LEN, Bb9Chunk},
    merge::{
        AdditionalFiles, Loaded, NoAdditionalFiles, Partial, Signature, load_additional, merge,
    },
    sounds::{
        DeformerSection, SoundSection, SoundsReport, add_sounds, read_deformers, read_sounds,
    },
    vle,
};

/// Header flag `0x4000` — the sequence-deformer section, read by
/// [`read_deformers`].
///
/// Set by few retail animated models. Assumed: it stamps `+0x52` of the
/// expanded header.
pub const FLAG_SEQ_DEFORMERS: u32 = 0x4000;

/// Header flag `0x0200` — the sound section, read by [`read_sounds`].
///
/// Set by about a quarter of the retail animated models. Its array is never appended
/// to the chunk directly; it is an input to [`add_sounds`].
pub const FLAG_SOUNDS: u32 = 0x0200;

/// Header flag `0x0040` — colour tracks.
pub const FLAG_COLOR_ANIMS: u32 = 0x0040;

/// Header flag `0x0020` — texture animations, the one section that is decoded.
pub const FLAG_TEX_ANIMS: u32 = 0x0020;

/// Header flag `0x0800` — float tracks.
pub const FLAG_FLOAT_ANIMS: u32 = 0x0800;

/// Header flag `0x2000` — byte tracks.
///
/// No shipped model sets this bit.
pub const FLAG_BYTE_ANIMS: u32 = 0x2000;

/// Header flag `0x1000` — four-float tracks.
pub const FLAG_COORD4F_ANIMS: u32 = 0x1000;

/// Header flag `0x8000` — file triggers.
///
/// No shipped model sets this bit.
pub const FLAG_FILE_TRIGGERS: u32 = 0x8000;

/// Header flag `0x0080` — visibility tracks.
pub const FLAG_VIS_TRACKS: u32 = 0x0080;

/// Header flag `0x0400` — cloud-scale tracks.
pub const FLAG_CLOUD_SCALE_ANIMS: u32 = 0x0400;

/// Every tail flag, in the order the sections appear in the chunk.
///
/// | # | flag | section |
/// |---|---|---|
/// | 1 | `0x4000` | sequence deformers, [`read_deformers`] |
/// | 2 | `0x0200` | sounds, [`read_sounds`] |
/// | 3 | `0x0040` | [`TrackKind::ColorAnims`] |
/// | 4 | `0x0020` | [`TexAnimSection`] |
/// | 5 | `0x0800` | [`TrackKind::FloatAnims`] |
/// | 6 | `0x2000` | [`TrackKind::ByteAnims`] |
/// | 7 | `0x1000` | [`TrackKind::Coord4fAnims`] |
/// | 8 | `0x8000` | [`FileTriggerSection`] |
/// | 9 | `0x0080` | [`TrackKind::VisTracks`] |
/// | 10 | `0x0400` | [`TrackKind::CloudScaleAnims`] |
pub const SECTION_ORDER: [u32; 10] = [
    FLAG_SEQ_DEFORMERS,
    FLAG_SOUNDS,
    FLAG_COLOR_ANIMS,
    FLAG_TEX_ANIMS,
    FLAG_FLOAT_ANIMS,
    FLAG_BYTE_ANIMS,
    FLAG_COORD4F_ANIMS,
    FLAG_FILE_TRIGGERS,
    FLAG_VIS_TRACKS,
    FLAG_CLOUD_SCALE_ANIMS,
];

/// Where a copy-leaf record header carries its key count: the `u32` at `+4`,
/// for **all six** leaves regardless of header length.
///
/// # This is not "the last word of the header"
///
/// Five of the leaves have an **8-byte** header, where `+4` *is* the last word.
/// [`TrackKind::VisTracks`] has a **12-byte** header, where the last word is
/// `+8` and reading it yields a different, entirely plausible number.
pub const KEY_COUNT_OFFSET: usize = 4;

/// Bytes of the expanded `0x0FA1` header. Restated from
/// [`fa1::FA1_HEADER_LEN`](crate::animation::fa1::FA1_HEADER_LEN) only as the
/// bound [`HeaderStamps::write_into`] takes.
const EXPANDED_HEADER_LEN: usize = 0x58;

/// Which of the six copy leaves a [`TrackSection`] came from.
///
/// The six differ only in the record header length, the key stride and which
/// header byte receives the record count. [`TrackKind::layout`] is one table
/// for them: six near-copies written out longhand is how one of them silently
/// acquires a different stride.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TrackKind {
    /// Colour tracks. Keys are a tick plus four bytes of colour.
    ColorAnims,
    /// Float tracks. Keys are a tick plus an `f32`.
    FloatAnims,
    /// Byte tracks. Keys are a tick plus one byte.
    ///
    /// No shipped model has one; see [`FLAG_BYTE_ANIMS`].
    ByteAnims,
    /// Four-float tracks. Keys are a tick plus four `f32`.
    Coord4fAnims,
    /// Visibility tracks. The odd one out: a **12-byte** record header and
    /// 4-byte keys.
    VisTracks,
    /// Cloud-scale tracks. Keys are a tick plus an `f32`.
    CloudScaleAnims,
}

/// One copy leaf's three constants and its header stamp.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrackLayout {
    /// The flag bit that selects this section.
    pub flag: u32,
    /// Bytes of each record's fixed header. 8 for every leaf but
    /// [`TrackKind::VisTracks`], which is 12.
    ///
    /// **The key count is at [`KEY_COUNT_OFFSET`], not at the end.** For the
    /// five 8-byte leaves those are the same word and the distinction is
    /// invisible; for [`TrackKind::VisTracks`] they are not, and reading the
    /// last word instead gives a plausible count that desynchronises the rest
    /// of the chunk. See [`KEY_COUNT_OFFSET`].
    pub record_header_len: usize,
    /// Bytes per key.
    ///
    /// **The stride trap**: [`TrackKind::ByteAnims`] keys are **5** bytes,
    /// [`TrackKind::Coord4fAnims`] keys **20**. Reading either the other way
    /// gives a plausible size and desynchronises every section after it.
    pub key_stride: usize,
    /// Byte offset in the expanded header that receives the record count.
    pub stamp_offset: usize,
    /// Width of that stamp, in bytes: 1, 2 or 4.
    ///
    /// **The narrow stamps truncate and the format has no guard.** A section
    /// with 256 records would stamp `0` in a 1-byte field; no shipped model
    /// stamps more than 29. [`HeaderStamps::write_into`] truncates the same
    /// way, as the field is one byte.
    pub stamp_width: usize,
}

impl TrackKind {
    /// Every copy leaf, in [`SECTION_ORDER`] order.
    pub const ALL: [Self; 6] = [
        Self::ColorAnims,
        Self::FloatAnims,
        Self::ByteAnims,
        Self::Coord4fAnims,
        Self::VisTracks,
        Self::CloudScaleAnims,
    ];

    /// This leaf's row of the table.
    #[must_use]
    pub const fn layout(self) -> TrackLayout {
        // One row per leaf; the three numbers after the flag are the only
        // things that differ between the six leaves.
        match self {
            //                          flag,                   hdr, stride, stamp, width
            Self::ColorAnims => TrackLayout {
                flag: FLAG_COLOR_ANIMS,
                record_header_len: 8,
                key_stride: 8,
                stamp_offset: 0x50,
                stamp_width: 2,
            },
            Self::FloatAnims => TrackLayout {
                flag: FLAG_FLOAT_ANIMS,
                record_header_len: 8,
                key_stride: 8,
                stamp_offset: 0x55,
                stamp_width: 1,
            },
            Self::ByteAnims => TrackLayout {
                flag: FLAG_BYTE_ANIMS,
                record_header_len: 8,
                key_stride: 5,
                stamp_offset: 0x56,
                stamp_width: 1,
            },
            Self::Coord4fAnims => TrackLayout {
                flag: FLAG_COORD4F_ANIMS,
                record_header_len: 8,
                key_stride: 20,
                stamp_offset: 0x57,
                stamp_width: 1,
            },
            Self::VisTracks => TrackLayout {
                flag: FLAG_VIS_TRACKS,
                record_header_len: 12,
                key_stride: 4,
                stamp_offset: 0x38,
                stamp_width: 4,
            },
            Self::CloudScaleAnims => TrackLayout {
                flag: FLAG_CLOUD_SCALE_ANIMS,
                record_header_len: 8,
                key_stride: 8,
                stamp_offset: 0x54,
                stamp_width: 1,
            },
        }
    }

    /// The leaf a flag bit selects, if that bit names a copy leaf.
    #[must_use]
    pub fn from_flag(flag: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.layout().flag == flag)
    }
}

/// One record of a copy-leaf section: its fixed header and its key bytes.
///
/// Both fields borrow the chunk. **Nothing here is interpreted** — these bytes
/// go verbatim into the expanded chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrackRecord<'a> {
    /// The record's fixed header: [`TrackLayout::record_header_len`] bytes,
    /// whose `u32` at [`KEY_COUNT_OFFSET`] is [`TrackRecord::key_count`].
    pub header: &'a [u8],
    /// The keys: `key_count * `[`TrackLayout::key_stride`] bytes.
    pub keys: &'a [u8],
}

impl TrackRecord<'_> {
    /// The record's declared key count — the `u32` at [`KEY_COUNT_OFFSET`] of
    /// [`TrackRecord::header`], **not** its last word. See
    /// [`KEY_COUNT_OFFSET`].
    ///
    /// Returns 0 for a header too short to hold one, which
    /// [`AnimationTail::parse`] never produces.
    #[must_use]
    pub fn key_count(&self) -> u32 {
        let Some(end) = KEY_COUNT_OFFSET.checked_add(4) else {
            return 0;
        };
        self.header
            .get(KEY_COUNT_OFFSET..end)
            .and_then(|word| <[u8; 4]>::try_from(word).ok())
            .map_or(0, u32::from_le_bytes)
    }
}

/// One decoded copy-leaf section.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TrackSection<'a> {
    /// Which leaf produced it.
    pub kind: TrackKind,
    /// The records, in file order.
    pub records: Vec<TrackRecord<'a>>,
    /// **The bytes that go into the expanded chunk**, verbatim: every record
    /// back to back, *excluding* the leading `u32` record count, which goes
    /// into the header stamp instead.
    pub payload: &'a [u8],
}

/// One texture-animation record: the 20 bytes the expanded chunk keeps, and its
/// two decoded key streams.
///
/// The source record is **24** bytes; the last two `u16` are the two stream
/// lengths and move out of the record into the block that follows it, which is
/// the whole of the 24 → 20 narrowing.
#[derive(Clone, PartialEq, Debug)]
pub struct TexAnimRecord<'a> {
    /// The first 20 bytes of the source record — exactly what goes into the
    /// expanded chunk. Uninterpreted.
    pub header: &'a [u8],
    /// The first key stream: the UV translate. Each key is a tick plus a
    /// three-float value; the second stream is the UV scale
    /// ([`super::tex_anim`]).
    pub first: Vec<Vec3Key>,
    /// The second key stream. See [`TexAnimRecord::first`].
    pub second: Vec<Vec3Key>,
}

/// The texture-animation section — the only leaf of the eight that decodes
/// rather than copies.
#[derive(Clone, PartialEq, Debug)]
pub struct TexAnimSection<'a> {
    /// The records, in file order.
    pub records: Vec<TexAnimRecord<'a>>,
    /// The section header's second `u32`, stamped at `+0x4C`.
    ///
    /// Zero in every shipped model. Carried because it is stamped into the
    /// header.
    pub trailing_word: u32,
}

/// The file-trigger section: three parallel arrays on disk.
///
/// A structure-of-arrays transpose, `4 + 6n` bytes in and `12n` out, with the
/// two byte arrays zero-extended to `u32`.
///
/// No shipped model sets [`FLAG_FILE_TRIGGERS`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileTriggerSection<'a> {
    /// `n * 4` bytes: the `u32` array, uninterpreted.
    pub ids: &'a [u8],
    /// `n` bytes: the first byte array, widened to `u32` on expansion.
    pub first_bytes: &'a [u8],
    /// `n` bytes: the second byte array, likewise widened.
    pub second_bytes: &'a [u8],
}

impl FileTriggerSection<'_> {
    /// How many triggers the section holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.first_bytes.len()
    }

    /// Whether the section holds no triggers. A zero-length section is
    /// well-formed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.first_bytes.is_empty()
    }

    /// The `u32` array, decoded.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.ids
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
    }
}

/// The nine fields the tail sections stamp into the expanded header's
/// `[0x2C, 0x58)` region.
///
/// The expanded header is the 44-byte source header followed by 44 bytes that
/// are zero except for the counts; an absent section leaves its field zero.
///
/// `crate::model::skeleton` reads this same 88-byte header with the same
/// widths. [`expand_animation`] applies them, together with the sections they
/// describe.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct HeaderStamps {
    /// `+0x38`, `u32` — [`TrackKind::VisTracks`] record count.
    pub vis_tracks: u32,
    /// `+0x3E`, `u16` — [`FileTriggerSection`] trigger count.
    pub file_triggers: u16,
    /// `+0x48`, `u32` — [`TexAnimSection`] record count.
    pub tex_anims: u32,
    /// `+0x4C`, `u32` — [`TexAnimSection::trailing_word`]. Always zero in
    /// retail.
    pub tex_anims_word: u32,
    /// `+0x50`, `u16` — [`TrackKind::ColorAnims`] record count.
    pub color_anims: u16,
    /// `+0x54`, `u8` — [`TrackKind::CloudScaleAnims`] record count.
    pub cloud_scale_anims: u8,
    /// `+0x55`, `u8` — [`TrackKind::FloatAnims`] record count.
    pub float_anims: u8,
    /// `+0x56`, `u8` — [`TrackKind::ByteAnims`] record count.
    pub byte_anims: u8,
    /// `+0x57`, `u8` — [`TrackKind::Coord4fAnims`] record count.
    pub coord4f_anims: u8,
}

impl HeaderStamps {
    /// Writes the nine fields into an 88-byte expanded header, leaving every
    /// other byte untouched.
    ///
    /// Narrow stamps are written **truncated** — see
    /// [`TrackLayout::stamp_width`].
    pub fn write_into(&self, header: &mut [u8; EXPANDED_HEADER_LEN]) {
        // Every offset below is a compile-time constant well inside an
        // 88-byte array, so each slice is infallible; `get_mut` is used
        // rather than indexing because nothing in this crate indexes.
        let mut put = |at: usize, bytes: &[u8]| {
            if let Some(dst) = at
                .checked_add(bytes.len())
                .and_then(|end| header.get_mut(at..end))
            {
                dst.copy_from_slice(bytes);
            }
        };
        put(0x38, &self.vis_tracks.to_le_bytes());
        put(0x3E, &self.file_triggers.to_le_bytes());
        put(0x48, &self.tex_anims.to_le_bytes());
        put(0x4C, &self.tex_anims_word.to_le_bytes());
        put(0x50, &self.color_anims.to_le_bytes());
        put(0x54, &[self.cloud_scale_anims]);
        put(0x55, &[self.float_anims]);
        put(0x56, &[self.byte_anims]);
        put(0x57, &[self.coord4f_anims]);
    }
}

/// The flag-gated tail of a `0x0BB9` chunk, decoded.
#[derive(Clone, PartialEq, Debug)]
pub struct AnimationTail<'a> {
    tracks: Vec<TrackSection<'a>>,
    tex_anims: Option<TexAnimSection<'a>>,
    file_triggers: Option<FileTriggerSection<'a>>,
    deformers: Option<DeformerSection<'a>>,
    sounds: Option<SoundSection<'a>>,
    consumed_bytes: usize,
}

impl<'a> AnimationTail<'a> {
    /// Reads the tail of the chunk `chunk` was parsed from.
    ///
    /// `payload` must be the same slice
    /// [`Bb9Chunk::parse`](crate::animation::bb9::Bb9Chunk::parse) was given;
    /// the walk resumes at [`Bb9Chunk::consumed_bytes`] and is driven by the
    /// header's flags word.
    ///
    /// # Errors
    ///
    /// See [`AnimationTail::parse`].
    pub fn read_after(chunk: &Bb9Chunk<'a>, payload: &'a [u8]) -> Result<Self, BloatError> {
        Self::parse(payload, chunk.header().flags, chunk.consumed_bytes())
    }

    /// Reads the flag-gated tail starting at byte `start` of `payload`.
    ///
    /// Sections are read in [`SECTION_ORDER`], each one only if its bit is set
    /// in `flags`.
    ///
    /// # Errors
    ///
    /// * [`BloatError::EmptySection`] for a deformer section of zero records.
    /// * [`BloatError::Animation`] for a truncated section, a record or key
    ///   count the chunk cannot hold, or — inside
    ///   [`TexAnimSection`] only — a malformed VLE key-time stream.
    pub fn parse(payload: &'a [u8], flags: u32, start: usize) -> Result<Self, BloatError> {
        let mut cur = Cursor::new(payload);
        cur.skip(start)?;

        let mut tracks = Vec::new();
        let mut tex_anims = None;
        let mut file_triggers = None;
        let mut deformers = None;
        let mut sounds = None;

        for flag in SECTION_ORDER {
            if flags & flag == 0 {
                continue;
            }
            if flag == FLAG_SEQ_DEFORMERS {
                deformers = Some(read_deformers(&mut cur)?);
            } else if flag == FLAG_SOUNDS {
                sounds = Some(read_sounds(&mut cur)?);
            } else if flag == FLAG_TEX_ANIMS {
                tex_anims = Some(read_tex_anims(&mut cur)?);
            } else if flag == FLAG_FILE_TRIGGERS {
                file_triggers = Some(read_file_triggers(&mut cur)?);
            } else if let Some(kind) = TrackKind::from_flag(flag) {
                tracks.push(read_track_section(&mut cur, kind)?);
            }
        }

        Ok(Self {
            tracks,
            tex_anims,
            file_triggers,
            deformers,
            sounds,
            consumed_bytes: cur.position(),
        })
    }

    /// The sequence-deformer section, if [`FLAG_SEQ_DEFORMERS`] was set.
    #[must_use]
    pub const fn deformers(&self) -> Option<&DeformerSection<'a>> {
        self.deformers.as_ref()
    }

    /// The sound section, if [`FLAG_SOUNDS`] was set.
    #[must_use]
    pub const fn sounds(&self) -> Option<&SoundSection<'a>> {
        self.sounds.as_ref()
    }

    /// The copy-leaf sections present, in [`SECTION_ORDER`] order.
    #[must_use]
    pub fn tracks(&self) -> &[TrackSection<'a>] {
        &self.tracks
    }

    /// The copy-leaf section of a given kind, if present.
    #[must_use]
    pub fn track(&self, kind: TrackKind) -> Option<&TrackSection<'a>> {
        self.tracks.iter().find(|s| s.kind == kind)
    }

    /// The texture-animation section, if [`FLAG_TEX_ANIMS`] was set.
    #[must_use]
    pub const fn tex_anims(&self) -> Option<&TexAnimSection<'a>> {
        self.tex_anims.as_ref()
    }

    /// The file-trigger section, if [`FLAG_FILE_TRIGGERS`] was set.
    #[must_use]
    pub const fn file_triggers(&self) -> Option<&FileTriggerSection<'a>> {
        self.file_triggers.as_ref()
    }

    /// The offset in `payload` the walk stopped at.
    ///
    /// **On a well-formed chunk whose flags this module can reach, this equals
    /// the chunk length**, because the tail is the last thing in a `0x0BB9`
    /// chunk. That equality is the test that validates every stride in
    /// [`TrackKind::layout`] at once — see `tests/animation_bloat_retail.rs`.
    #[must_use]
    pub const fn consumed_bytes(&self) -> usize {
        self.consumed_bytes
    }

    /// The nine header fields these sections stamp.
    ///
    /// A section that is absent leaves its field zero.
    #[must_use]
    pub fn stamps(&self) -> HeaderStamps {
        let mut stamps = HeaderStamps::default();
        for section in &self.tracks {
            // The truncating casts are intended; see
            // `TrackLayout::stamp_width`.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the client stamps 1- and 2-byte fields and truncates; reproducing that is the point"
            )]
            let (narrow, half, wide) = {
                let n = saturating_u32(section.records.len());
                (n as u8, n as u16, n)
            };
            match section.kind {
                TrackKind::ColorAnims => stamps.color_anims = half,
                TrackKind::FloatAnims => stamps.float_anims = narrow,
                TrackKind::ByteAnims => stamps.byte_anims = narrow,
                TrackKind::Coord4fAnims => stamps.coord4f_anims = narrow,
                TrackKind::VisTracks => stamps.vis_tracks = wide,
                TrackKind::CloudScaleAnims => stamps.cloud_scale_anims = narrow,
            }
        }
        if let Some(tex) = &self.tex_anims {
            stamps.tex_anims = saturating_u32(tex.records.len());
            stamps.tex_anims_word = tex.trailing_word;
        }
        if let Some(triggers) = &self.file_triggers {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the client stamps a u16 and truncates"
            )]
            let n = saturating_u32(triggers.len()) as u16;
            stamps.file_triggers = n;
        }
        stamps
    }
}

/// Reads one of the six copy-leaf sections.
///
/// The shared layout: a `u32` record count that is **not** copied out, then
/// `count` records of `{ header_len bytes, key_count * stride bytes }` where
/// `key_count` is the `u32` at [`KEY_COUNT_OFFSET`] of the header, not its last
/// word, which differs for [`TrackKind::VisTracks`].
fn read_track_section<'a>(
    cur: &mut Cursor<'a>,
    kind: TrackKind,
) -> Result<TrackSection<'a>, BloatError> {
    let layout = kind.layout();
    let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    // The count word is consumed and dropped: it goes into the header stamp,
    // and only what follows is copied.
    let start = cur.position();
    // Nothing is reserved until the shortest possible encoding of `count`
    // records is known to fit -- a record cannot be smaller than its header.
    let capacity = cur.bounded_count(count, layout.record_header_len)?;
    let mut records = Vec::with_capacity(capacity);

    for _ in 0..count {
        let header = cur.take(layout.record_header_len)?;
        let key_count = TrackRecord { header, keys: &[] }.key_count();
        let keys_len = cur.bounded_count(
            usize::try_from(key_count).unwrap_or(usize::MAX),
            layout.key_stride,
        )?;
        // `bounded_count` has already proved this product fits in what
        // remains, so the saturation is defensive rather than a real path.
        let keys = cur.take(keys_len.saturating_mul(layout.key_stride))?;
        records.push(TrackRecord { header, keys });
    }

    let end = cur.position();
    let payload = window(cur, start, end)?;
    Ok(TrackSection {
        kind,
        records,
        payload,
    })
}

/// Reads the texture-animation section.
fn read_tex_anims<'a>(cur: &mut Cursor<'a>) -> Result<TexAnimSection<'a>, BloatError> {
    /// Bytes of a source record; the first 20 are kept.
    const SOURCE_RECORD_LEN: usize = 24;
    /// Bytes kept per source record.
    const EMITTED_RECORD_LEN: usize = 20;
    /// Bytes of one key's value: three `f32`.
    const VALUE_LEN: usize = 12;

    let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let trailing_word = cur.u32_le()?;

    let capacity = cur.bounded_count(count, SOURCE_RECORD_LEN)?;
    let mut records = Vec::with_capacity(capacity);

    for _ in 0..count {
        // The 24-byte source record, read as the 20 bytes that are kept and
        // the two `u16` stream lengths at +0x14 and +0x16 that are not.
        // Taking them separately rather than splitting a 24-byte slice
        // is what keeps this total: every read is bounds-checked by the
        // cursor and there is no unreachable branch to write an error for.
        let header = cur.take(EMITTED_RECORD_LEN)?;
        let first_len = cur.u16_le()?;
        let second_len = cur.u16_le()?;
        debug_assert_eq!(EMITTED_RECORD_LEN + 4, SOURCE_RECORD_LEN);

        let first = read_tex_stream(cur, usize::from(first_len), VALUE_LEN)?;
        let second = read_tex_stream(cur, usize::from(second_len), VALUE_LEN)?;
        records.push(TexAnimRecord {
            header,
            first,
            second,
        });
    }

    Ok(TexAnimSection {
        records,
        trailing_word,
    })
}

/// One texture-animation key stream: `count` delta-delta VLE ticks, then
/// `count` uncompressed `[f32; 3]` values.
fn read_tex_stream(
    cur: &mut Cursor<'_>,
    count: usize,
    value_len: usize,
) -> Result<Vec<Vec3Key>, BloatError> {
    let ticks = vle::expand_times(cur, count)?;
    // Bound the values before reading, then pair by index: `count` ticks, then
    // `count * 12` bytes of values.
    let bounded = cur.bounded_count(count, value_len)?;
    let bytes = cur.take(bounded.saturating_mul(value_len))?;
    let mut keys = Vec::with_capacity(ticks.len());
    for (tick, chunk) in ticks.into_iter().zip(bytes.chunks_exact(value_len)) {
        keys.push(Vec3Key {
            tick,
            value: [le_f32(chunk, 0), le_f32(chunk, 4), le_f32(chunk, 8)],
        });
    }
    Ok(keys)
}

/// Reads the file-trigger section.
fn read_file_triggers<'a>(cur: &mut Cursor<'a>) -> Result<FileTriggerSection<'a>, BloatError> {
    /// Bytes each trigger occupies on disk, across the three arrays.
    const TRIGGER_LEN: usize = 6;

    let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let bounded = cur.bounded_count(count, TRIGGER_LEN)?;
    // `bounded_count` proved `count * 6` fits, so `count * 4` does too.
    let ids = cur.take(bounded.saturating_mul(4))?;
    let first_bytes = cur.take(bounded)?;
    let second_bytes = cur.take(bounded)?;
    Ok(FileTriggerSection {
        ids,
        first_bytes,
        second_bytes,
    })
}

/// The bytes of `cur`'s buffer between two positions the cursor has already
/// visited.
fn window<'a>(cur: &Cursor<'a>, start: usize, end: usize) -> Result<&'a [u8], CursorError> {
    let len = end.saturating_sub(start);
    cur.at(start)?.take(len)
}

/// A little-endian `f32` at `offset`, or 0.0 when the slice is too short.
fn le_f32(bytes: &[u8], offset: usize) -> f32 {
    offset
        .checked_add(4)
        .and_then(|end| bytes.get(offset..end))
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map_or(0.0, f32::from_le_bytes)
}

/// Saturating `usize` -> `u32`. Mirrors `super::saturating_u32`, which is
/// private to that module.
fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Why reading the animation tail failed.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BloatError {
    /// A section was truncated, a count could not fit, or a VLE key-time
    /// stream inside [`TexAnimSection`] was malformed.
    #[error(transparent)]
    Animation(#[from] AnimationError),

    /// A section whose count must be non-zero is zero, which fails the whole
    /// `3001` block.
    #[error("animation section {flag:#06x} declares zero records, which the client refuses")]
    EmptySection {
        /// The flag bit of the section.
        flag: u32,
    },

    /// A `0x0BBD` additional-file name runs off its table.
    #[error("the 0x0BBD name starting at byte {offset} runs off the table")]
    AdditionalNames {
        /// Where the name began.
        offset: usize,
    },

    /// The sequence merge met a record it cannot merge ([`super::merge`]).
    #[error("the additional-sequence merge refused: {0}")]
    Merge(&'static str),
}

impl From<CursorError> for BloatError {
    fn from(err: CursorError) -> Self {
        Self::Animation(AnimationError::Cursor(err))
    }
}

// ---------------------------------------------------------------------------
// 3001 -> 4001, the writer
// ---------------------------------------------------------------------------

/// Bytes of the expanded chunk's header.
///
/// The same number as [`crate::model::SKELETON_HEADER_LEN`] and
/// [`fa1::FA1_HEADER_LEN`](crate::animation::fa1::FA1_HEADER_LEN); restated
/// here because this module writes it.
pub const EXPANDED_HEADER: usize = EXPANDED_HEADER_LEN;

// Offsets in the expanded `0x0FA1` header, as `crate::model::skeleton`'s
// `Header::read` reads them. Shared with `super::merge`'s partial walk.

/// `+0x0C` — the "model signature", copied from the source header; an
/// additional file must match it.
pub(crate) const OFF_MODEL_SIGNATURE: usize = 0x0C;
/// `+0x10` — the "vis signature", likewise.
pub(crate) const OFF_VIS_SIGNATURE: usize = 0x10;
/// `+0x14` — the LOD-band count, copied from the source header.
pub(crate) const OFF_LOD_BANDS: usize = 0x14;
/// `+0x2C` — the bone count the expanded header carries.
pub(crate) const OFF_TRANSFORMS: usize = 0x2C;
/// `+0x30` — the compressed bone section's second word, passed through.
const OFF_BONE_WORD: usize = 0x30;
/// `+0x34` — the action-point count, which is the source's `0x0008` section.
pub(crate) const OFF_ACTION_POINTS: usize = 0x34;
/// `+0x18` — the sequence count; restamped after a merge.
pub(crate) const OFF_SEQUENCES: usize = 0x18;
/// `+0x3C` — the event count (`u16`): the phase count, or the merge's.
pub(crate) const OFF_EVENTS: usize = 0x3C;
/// `+0x3E` — the file-trigger count (`u16`, [`FileTriggerSection`]).
pub(crate) const OFF_FILE_TRIGGERS: usize = 0x3E;
/// `+0x40` — how many sound records were placed.
pub(crate) const OFF_SOUNDS: usize = 0x40;
/// `+0x44` — how many 12-byte sound records follow them.
pub(crate) const OFF_SOUND_EXTRAS: usize = 0x44;
/// `+0x48` — the tex-anim record count ([`TexAnimSection`]).
pub(crate) const OFF_TEX_ANIMS: usize = 0x48;
/// `+0x52` — the deformer count (`u16`).
pub(crate) const OFF_DEFORMERS: usize = 0x52;

/// Bytes of a tex-anim record in the expanded chunk (the first 20 of each
/// 24-byte source record).
pub(crate) const TEX_ANIM_RECORD_LEN: usize = 0x14;

/// Bytes of one tex-anim key in the expanded chunk: a `u32` tick and three
/// `f32`.
pub(crate) const TEX_ANIM_KEY_LEN: usize = 0x10;

/// Bytes of one expanded sequence record: a leading `0x00` and the source's
/// 22-byte segment record.
///
/// The same number as `crate::model::SEQUENCE_RECORD_LEN`, reached from the
/// other side — that module walks these records, this one writes them.
pub const EXPANDED_SEQUENCE_LEN: usize = 0x17;

/// Builds the `0x0FA1` payload from a `0x0BB9` chunk's bytes, with no
/// additional animation files: [`expand_animation`] with no `0x0BBD`.
///
/// # What this produces, exactly
///
/// The whole chunk ([`expand_animation`] lists the tables), **including the ten
/// flag-gated tail sections and the events**: without them the visibility
/// tracks drop and a model's default state hides nothing (`270415` would draw 6
/// parts instead of 4).
///
/// # Two tables in the source have two names each
///
/// [`Bb9Chunk`]'s **bounding cylinders** are `crate::model::skeleton`'s **LOD
/// bands** (same count at `+0x14`, same `0x10` stride), and its **segments** are
/// that module's **sequences** (same count at `+0x18`, 22 bytes in and 23 out).
/// Its flag-`0x0008` **sequences** are that module's **action points** (`+0x34`,
/// `0x18` stride). Each module names its own side; both names are right.
///
/// **The 22 → 23 growth is not a byte prepended to the source record.** Two
/// things change:
///
/// * a `segment_type` byte appears at dest `+0x00` — a 1-based index into the
///   `0x0FA8` additional-animation files, `0` meaning this model's own
///   tracks ([`super::merge`] writes the others);
/// * **the last two fields are transposed** — source `+0x0E`
///   (`param`, an `f32`) becomes dest `+0x13`, and source `+0x12`
///   (`loop_start_offset`) becomes dest `+0x0F`.
///
/// # Byte identity
///
/// **The key blocks are byte-identical** to the stored expansions, rotation
/// rounding included (`bb9::quaternion_from_angle_words`);
/// `tests/real_model_skeleton_bloat.rs` checks the retail skeleton-only files'
/// stream 2 byte for byte.
///
/// # Errors
///
/// [`BloatError::Animation`] if `src` is not a decodable `0x0BB9` chunk — the
/// same failures [`Bb9Chunk::parse`] reports, including a non-monotonic key
/// time or a rotation that is not a rotation — and, since the tail is now
/// written, a tail section that will not walk or [`BloatError::EmptySection`]:
/// either fails the whole block.
pub fn bloat_animation(src: &[u8]) -> Result<Vec<u8>, BloatError> {
    Ok(expand_animation(src, None, &mut NoAdditionalFiles)?.skeleton)
}

/// What [`expand_animation`] produced.
#[derive(Clone, Debug, Default)]
pub struct ExpandedAnimation {
    /// The `0x0FA1` payload.
    pub skeleton: Vec<u8>,
    /// The `0x0FA8` payload, empty when no additional file was accepted — and
    /// then there is no `0x0FA8` chunk.
    pub additional_files: Vec<u8>,
    /// The additional-file walk: what was accepted and what was skipped.
    pub loaded: Loaded,
    /// What placing the sounds kept and dropped.
    pub sounds: SoundsReport,
}

/// `3001 → 4001` in full: [`bloat_animation`] plus the stream-0 `0x0BBD`
/// name table `names`, whose files `files` serves.
///
/// # The chunk this writes
///
/// The tables, in the order `crate::model::skeleton`'s reader and
/// [`super::merge`]'s partial walk both read them back: header, LOD bands,
/// action points, transforms, key blocks, visibility tracks, events, sequences,
/// deformers, the two sound tables, tex anims (all 20-byte records, then each
/// record's key block), colour, cloud-scale, float, byte and four-float tracks,
/// file triggers — each stamped into the header.
///
/// With one or more additional files accepted, the events and sequences are
/// [`super::merge`]'s rebuilt tables and `+0x18`/`+0x3C` are restamped;
/// otherwise they are the source's phase block and segments, in source order.
///
/// # Errors
///
/// As [`bloat_animation`], plus: a tail section that will not walk,
/// [`BloatError::EmptySection`] and [`BloatError::Merge`]. An additional file
/// that cannot be loaded is not an error: it is in
/// [`ExpandedAnimation::loaded`]'s skip list.
pub fn expand_animation(
    src: &[u8],
    names: Option<&[u8]>,
    files: &mut dyn AdditionalFiles,
) -> Result<ExpandedAnimation, BloatError> {
    let chunk = Bb9Chunk::parse(src)?;
    let tail = AnimationTail::read_after(&chunk, src)?;
    let mut out = write_head(src, &chunk)?;
    let segments = chunk.segments();

    // The phase block is the file's own event table: `u32 time[n]` then
    // `u8 tag[n]`, copied whole, its count stamped at `+0x3C` as a `u16`.
    let (own_times, own_tags): (&[u8], &[u8]) = chunk.phase().map_or((&[], &[]), |p| p.raw());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the client stamps a u16 and truncates"
    )]
    let own_event_count = chunk.phase().map_or(0, |p| p.count()) as u16;
    put_u16(&mut out, OFF_EVENTS, own_event_count);
    let header: &mut [u8; EXPANDED_HEADER_LEN] = out
        .get_mut(..EXPANDED_HEADER_LEN)
        .and_then(|h| h.try_into().ok())
        .ok_or(BloatError::Merge("the expanded header is short"))?;
    tail.stamps().write_into(header);
    if let Some(deformers) = tail.deformers() {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the client stamps a u16 and truncates"
        )]
        put_u16(&mut out, OFF_DEFORMERS, deformers.count as u16);
    }

    let own_sequences = expanded_sequences(segments);

    // The additional files and, when any was accepted, the merge. The signature
    // is the source header's `+0x0C`/`+0x10` and the bone count this chunk
    // carries at `+0x2C`.
    let loaded = match names {
        Some(names) => {
            // The first 44 header bytes are the source's, so the signatures
            // sit at the same offsets in both.
            let base = Signature {
                model: word_at(src, OFF_MODEL_SIGNATURE),
                vis: word_at(src, OFF_VIS_SIGNATURE),
                transforms: saturating_u32(chunk.bones().len()),
            };
            load_additional(names, base, files)
        }
        None => Loaded::default(),
    };

    if let Some(vis) = tail.track(TrackKind::VisTracks) {
        out.extend_from_slice(vis.payload);
    }
    let (sequence_table, sequence_count) = if loaded.accepted() == 0 {
        out.extend_from_slice(own_times);
        out.extend_from_slice(own_tags);
        out.extend_from_slice(&own_sequences);
        (own_sequences, segments.len())
    } else {
        let mut partials = Vec::with_capacity(loaded.accepted().saturating_add(1));
        partials.push(Partial {
            skel_index: 0,
            sequences: own_sequences,
            event_count: own_event_count,
            event_times: own_times.to_vec(),
            event_tags: own_tags.to_vec(),
        });
        partials.extend(loaded.partials.iter().cloned());
        let merged = merge(&partials)?;
        out.extend_from_slice(&merged.events);
        out.extend_from_slice(&merged.sequences);
        put_u32(&mut out, OFF_SEQUENCES, merged.sequence_count);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the client stamps `count / 5` as a u16 and truncates"
        )]
        put_u16(&mut out, OFF_EVENTS, merged.event_count as u16);
        let count = usize::try_from(merged.sequence_count).unwrap_or(usize::MAX);
        (merged.sequences, count)
    };

    if let Some(deformers) = tail.deformers() {
        out.extend_from_slice(deformers.records);
    }
    let sounds = add_sounds(&sequence_table, sequence_count, tail.sounds(), &mut out);
    put_u32(&mut out, OFF_SOUNDS, sounds.placed);
    put_u32(
        &mut out,
        OFF_SOUND_EXTRAS,
        tail.sounds().map_or(0, |s| saturating_u32(s.extra_count())),
    );
    write_trailing_tables(&mut out, &tail);

    Ok(ExpandedAnimation {
        skeleton: out,
        additional_files: loaded.table.clone(),
        loaded,
        sounds,
    })
}

/// The tables after the sounds, in order: tex anims, then the colour,
/// cloud-scale, float, byte and four-float tracks, then file triggers.
fn write_trailing_tables(out: &mut Vec<u8>, tail: &AnimationTail<'_>) {
    if let Some(tex) = tail.tex_anims() {
        write_tex_anims(out, tex);
    }
    for kind in [
        TrackKind::ColorAnims,
        TrackKind::CloudScaleAnims,
        TrackKind::FloatAnims,
        TrackKind::ByteAnims,
        TrackKind::Coord4fAnims,
    ] {
        if let Some(section) = tail.track(kind) {
            out.extend_from_slice(section.payload);
        }
    }
    if let Some(triggers) = tail.file_triggers() {
        // File triggers: the ids, then each pair of bytes widened.
        out.extend_from_slice(triggers.ids);
        for (&a, &b) in triggers.first_bytes.iter().zip(triggers.second_bytes) {
            out.extend_from_slice(&u32::from(a).to_le_bytes());
            out.extend_from_slice(&u32::from(b).to_le_bytes());
        }
    }
}

/// The expanded header (44 bytes copied, 44 zeroed, three stamped), the
/// LOD bands, the action points, the transform array and the key blocks.
fn write_head(src: &[u8], chunk: &Bb9Chunk<'_>) -> Result<Vec<u8>, BloatError> {
    let bones = chunk.bones();
    let cylinders = chunk.bounding_cylinders();
    let action_points = chunk.action_points();

    let mut out = Vec::with_capacity(EXPANDED_HEADER.saturating_add(src.len()));

    // The 44-byte source header, verbatim.
    //
    // Taken through a `Cursor` rather than sliced: `Bb9Chunk::parse` has
    // already read this header, so a short `src` cannot reach here -- and
    // borrowing the bound from the cursor is how that stays true if it ever
    // can, without this function inventing a `CursorError` of its own.
    let copied = Cursor::new(src).take(BB9_HEADER_LEN)?;
    out.extend_from_slice(copied);
    // The 44 added bytes, zeroed. Three of the fields are written here; the
    // tail's counts are stamped by `expand_animation` after it.
    out.resize(EXPANDED_HEADER, 0);
    put_u32(&mut out, OFF_TRANSFORMS, saturating_u32(bones.len()));
    put_u32(
        &mut out,
        OFF_BONE_WORD,
        chunk.bone_section_word().unwrap_or(0),
    );
    put_u32(
        &mut out,
        OFF_ACTION_POINTS,
        saturating_u32(action_points.len()),
    );

    // The LOD-band table. `bb9` calls this the bounding cylinders and
    // `model::skeleton` calls it the LOD bands; they are the same table --
    // same count offset (`+0x14`), same 16-byte stride. Carried through
    // uninterpreted either way.
    out.extend_from_slice(cylinders);

    // The action-point table: the source's `0x0008` section, re-encoded from
    // its decoded form, which is lossless at 24 bytes per record.
    for entry in action_points {
        out.extend_from_slice(&entry.id.to_le_bytes());
        for f in entry.position {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&entry.unknown);
    }

    // The transform array: 16 bytes per bone, the whole fixed part first.
    for bone in bones {
        for f in bone.record.pivot {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&bone.record.flags.to_le_bytes());
    }

    // One key block per bone, in bone order, immediately after the array.
    for bone in bones {
        write_key_block(&mut out, &bone.keys);
    }
    Ok(out)
}

/// The source's segments as expanded sequence records, in source order.
fn expanded_sequences(segments: &[super::bb9::SegmentEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(segments.len().saturating_mul(EXPANDED_SEQUENCE_LEN));

    // The sequence table. `bb9`'s SEGMENTS are `model::skeleton`'s SEQUENCES:
    // both counted at `+0x18`, 22 bytes on disk and 23 in the expanded chunk.
    //
    // **The record is not the source with a byte prepended.** Two things
    // happen:
    //
    //   * a leading `segment_type` byte appears at dest `+0x00`, and
    //   * **the last two fields are TRANSPOSED**: source `+0x0E`
    //     (`param`) lands at dest `+0x13`, and source `+0x12`
    //     (`loop_start_offset`) lands at dest `+0x0F`.
    //
    // Emitting source order puts an `f32` bit pattern where the consumer reads
    // an intro length: `100.0f` is 1,120,927,744 ticks, so
    // `SequencePlayback::start` returns `None` and the sequence never plays.
    for segment in segments {
        // `+0x00`: the partial index -- `0`, this file's own tracks. An
        // additional file's sequences get theirs in `merge::merge`.
        out.push(0);
        out.extend_from_slice(&segment.hash.to_le_bytes()); // +0x01
        out.extend_from_slice(&segment.start_tick.to_le_bytes()); // +0x05
        out.extend_from_slice(&segment.end_tick.to_le_bytes()); // +0x09
        out.push(segment.phase_start); // +0x0D
        out.push(segment.phase_end); // +0x0E
        out.extend_from_slice(&segment.loop_start_offset.to_le_bytes()); // +0x0F <- src +0x12
        out.extend_from_slice(&segment.param.to_le_bytes()); // +0x13 <- src +0x0E
    }
    out
}

/// The texture animations as expanded: every 20-byte record first, then each
/// record's `{u16 nA, u16 nB, nA ticks, nA [f32; 3], nB ticks, nB [f32; 3]}`.
fn write_tex_anims(out: &mut Vec<u8>, tex: &TexAnimSection<'_>) {
    for record in &tex.records {
        out.extend_from_slice(record.header);
    }
    for record in &tex.records {
        out.extend_from_slice(&saturating_u16(record.first.len()).to_le_bytes());
        out.extend_from_slice(&saturating_u16(record.second.len()).to_le_bytes());
        for stream in [&record.first, &record.second] {
            for key in stream {
                out.extend_from_slice(&key.tick.to_le_bytes());
            }
            for key in stream {
                for f in key.value {
                    out.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
    }
}

/// The little-endian `u32` at `at`, or `0` past the end. Every caller reads a
/// constant offset inside a header [`Bb9Chunk::parse`] has already accepted.
fn word_at(bytes: &[u8], at: usize) -> u32 {
    at.checked_add(4)
        .and_then(|end| bytes.get(at..end))
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map_or(0, u32::from_le_bytes)
}

/// Writes a little-endian `u16` at `at`, doing nothing if it would not fit.
fn put_u16(out: &mut [u8], at: usize, value: u16) {
    if let Some(dst) = at.checked_add(2).and_then(|end| out.get_mut(at..end)) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
}

/// Writes one bone's expanded key block: three `u16` counts, then times and
/// values per channel, in the order
/// [`fa1::read_key_block`](crate::animation::fa1::read_key_block) reads them.
///
/// The block's length is
/// [`fa1::key_block_len`](crate::animation::fa1::key_block_len) of the same
/// three counts, which `a_key_block_round_trips_through_the_fa1_reader` pins
/// by reading the block back and requiring the cursor to land exactly on its
/// end.
///
/// The block is sized first and filled in place rather than appended four
/// bytes at a time (Eden's, for speed: writing the 20 player skeleton
/// families' expansion took ~80 ms appending and ~57 ms sized first,
/// release).
fn write_key_block(out: &mut Vec<u8>, keys: &super::BoneKeys) {
    let (translation, rotation, scale) = (&keys.translation, &keys.rotation, &keys.scale);
    let vec3_key = TICK_LEN.saturating_add(VEC3_LEN);
    let quat_key = TICK_LEN.saturating_add(QUAT_LEN);
    let len = KEY_COUNTS_LEN
        .saturating_add(translation.len().saturating_mul(vec3_key))
        .saturating_add(rotation.len().saturating_mul(quat_key))
        .saturating_add(scale.len().saturating_mul(vec3_key));
    let start = out.len();
    out.resize(start.saturating_add(len), 0);
    let Some(block) = out.get_mut(start..) else {
        return;
    };
    let counts = [translation.len(), rotation.len(), scale.len()];
    let tick = |dst: &mut [u8], tick: u32| dst.copy_from_slice(&tick.to_le_bytes());
    let rest = fill(block, &counts, 2, |dst, &n| {
        dst.copy_from_slice(&saturating_u16(n).to_le_bytes());
    });
    let rest = fill(rest, translation, TICK_LEN, |dst, k| tick(dst, k.tick));
    let rest = fill(rest, translation, VEC3_LEN, |dst, k| {
        put_floats(dst, &k.value);
    });
    let rest = fill(rest, rotation, TICK_LEN, |dst, k| tick(dst, k.tick));
    let rest = fill(rest, rotation, QUAT_LEN, |dst, k| {
        put_floats(dst, &k.rotation);
    });
    let rest = fill(rest, scale, TICK_LEN, |dst, k| tick(dst, k.tick));
    fill(rest, scale, VEC3_LEN, |dst, k| put_floats(dst, &k.value));
}

/// Bytes of the three `u16` key counts that open a key block.
const KEY_COUNTS_LEN: usize = 6;
/// Bytes of a key's tick.
const TICK_LEN: usize = 4;
/// Bytes of a three-float key value.
const VEC3_LEN: usize = 12;
/// Bytes of a four-float rotation value.
const QUAT_LEN: usize = 16;

/// `values` little-endian into `dst`, four bytes each.
fn put_floats(dst: &mut [u8], values: &[f32]) {
    for (slot, f) in dst.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        slot.copy_from_slice(&f.to_le_bytes());
    }
}

/// Writes each of `items` into the next `stride` bytes of `dst` with `put`;
/// returns the bytes after them.
fn fill<'b, T>(
    dst: &'b mut [u8],
    items: &[T],
    stride: usize,
    put: impl Fn(&mut [u8], &T),
) -> &'b mut [u8] {
    let at = items.len().saturating_mul(stride).min(dst.len());
    let (now, rest) = dst.split_at_mut(at);
    for (slot, item) in now.chunks_exact_mut(stride).zip(items) {
        put(slot, item);
    }
    rest
}

/// Writes a little-endian `u32` at `at`, doing nothing if it would not fit.
/// Every caller passes a constant offset inside an 88-byte header.
fn put_u32(out: &mut [u8], at: usize, value: u32) {
    if let Some(dst) = at.checked_add(4).and_then(|end| out.get_mut(at..end)) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
}

/// Saturating `usize` -> `u16`, for the three key counts. A channel longer
/// than `u16::MAX` cannot be expressed in this format and cannot occur:
/// [`Bb9Chunk::parse`] reads each count as a `u16` in the first place.
fn saturating_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests;
