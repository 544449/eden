//! The `Zones` chunk (`baseId 3`) -- where foliage placement is *authored as
//! a generator* rather than as instances.
//!
//! This is the chunk that carries no instance list. The consequence: a map
//! ships zone polygons, per-layer density parameters and **one seed byte per
//! zone**, and every plant is generated at load. Eden must therefore parse the
//! generator's inputs exactly -- above all [`Zone::seed`], which steers the
//! entire scatter stream.
//!
//! # The seed
//!
//! It is the `u8` at offset `+0x04` of each zone record.
//!
//! It is not a *"layer/def selector"*, despite its range (`0..14` in retail
//! maps): a small authored integer is exactly what a hand-placed scatter seed
//! looks like.
//!
//! # The definitions -- sub-record tag 1
//!
//! Tag 2's zones carry a [`Zone::zone_def`] selector; tag **1** carries the
//! table it selects into, and that table is what a scatter actually needs.
//! Each [`ZoneDef`] is a list of [`ZoneLayer`]s, and each layer names a
//! radius, a density, a scale variance, a distribution selector and a
//! weighted set of models. Without it there is nothing to scatter *with*.
//!
//! **The record is struct-of-arrays, not array-of-structs.** A def is
//! `u32 id`, `u32 layer_count`, `u32 model_count`, then **nine parallel
//! arrays** -- seven of `layer_count` elements and two of `model_count`.
//! Reading it as a packed 25-byte struct per layer produces plausible,
//! wrong values, which is the failure this layout note exists to prevent.
//!
//! **`mip` is not in the file.** It is derived from the radius in
//! [`ZoneLayer::mip`]. A decoder that reads a `mip` field off disk is reading
//! something else.
//!
//! **The model names are not in the record either**.
//!
//! Model names come from a **wide-string pool outside the record**, consumed
//! strictly in order, one name per model, def by def and layer by layer.
//! [`ZoneLayer::model_name_base`] is that running index.
//!
//! Assumed: the pool **is** the sibling `Zones` chunk at variant 1 -- the same
//! filename table the `Environment` chunk uses -- taken in file order. The
//! table holds exactly `sum(model_count)` strings, but **a matching count
//! constrains the length, not the order**.
//!
//! [`parse_zone_model_names`] reads the table.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`MIN_PAYLOAD_LEN`] = 8 bytes: magic and
//!    version, with no sub-records at all.
//! 2. **Maximum induced allocation.** The zone count is a `u32`, so the
//!    format bounds nothing; the count is checked against the remaining
//!    payload with [`Cursor::bounded_count`] at the **minimum** record stride
//!    ([`MIN_ZONE_RECORD_LEN`] = 33) before any allocation, so a declared
//!    count larger than the payload can hold is refused rather than reserved.
//!    Per-zone vertex counts are additionally capped at
//!    [`MAX_ZONE_VERTICES`]. The def table is bounded
//!    the same way at three strides -- [`MIN_ZONE_DEF_RECORD_LEN`] for the
//!    defs, [`ZONE_DEF_LAYER_DISK_LEN`] for the layers and
//!    [`ZONE_DEF_MODEL_DISK_LEN`] for the models -- each checked against what
//!    remains *before* it sizes a `Vec`.
//! 3. **Truncation.** Every field is read through the bounds-checked cursor;
//!    a short payload is [`ZonesError::Cursor`], never a partial zone or a
//!    partial def.
//! 4. **Unknown version.** Only [`ZONES_VERSION`] is accepted.
//! 5. **Invalid offset.** There are no intra-payload offsets in this chunk;
//!    every array is inline. The `zone_def` index is *not* resolved here --
//!    it is carried raw and range-checked by whoever holds the definition
//!    table. Likewise [`ZoneLayer::model_name_base`] indexes a *different
//!    chunk*, so it is a plain running counter here, range-checked by whoever
//!    holds the table.
//!
//! The one cross-field consistency check the format admits is enforced:
//! a def's declared `model_count` must equal the sum of its layers' model
//! counts, or the walk has desynchronised ([`ZonesError::ModelCountMismatch`]).
//! It holds in every retail def.
//!
//! # A zone over the vertex cap is dropped, not an error
//!
//! Such a zone is consumed and discarded: it does not appear in
//! [`ZonesChunk::zones`] and is counted in [`ZonesChunk::dropped_oversize`].
//! Treating it as a parse error would reject maps the game loads.
//!
//! # Retail ships map load stage 2, and that is why there is no name string
//!
//! A **stage 1** per-def record carries a string between the id and the counts;
//! **stage 2** has none. Retail `Zones` chunks are stage 2 (chunk id
//! `0x2000_0003`), **so the shipped format does not have the stage-1 string.**

use eden_core::{Cursor, CursorError};

/// `u32` magic at the head of the payload, the same in every retail map.
pub const ZONES_MAGIC: u32 = 0x5922_0320;

/// The only accepted version word.
pub const ZONES_VERSION: u32 = 10;

/// Magic plus version.
pub const MIN_PAYLOAD_LEN: usize = 8;

/// The smallest a zone record can be: `u32` def index, `u8` seed, `f32`
/// place param, `u32` vertex count, zero vertices, `u32` bitmap index and a
/// 16-byte `Rect4i`.
pub const MIN_ZONE_RECORD_LEN: usize = 33;

/// The most vertices a zone may have. No retail zone exceeds it.
pub const MAX_ZONE_VERTICES: u32 = 100;

/// Bytes one layer contributes to a [`ZoneDef`] record.
///
/// Six `u32`/`f32` fields and one `u8`, spread across seven parallel arrays
/// rather than packed into a struct.
pub const ZONE_DEF_LAYER_DISK_LEN: usize = 25;

/// Bytes one model contributes to a [`ZoneDef`] record: an `f32` CDF entry
/// and a `u32` flag word, in two parallel arrays.
pub const ZONE_DEF_MODEL_DISK_LEN: usize = 8;

/// The smallest a [`ZoneDef`] record can be: `id`, `layer_count`,
/// `model_count`, and nothing else.
pub const MIN_ZONE_DEF_RECORD_LEN: usize = 12;

/// `u32` signatures the `Zones` model-name table may carry, shared with the
/// `Environment` chunk's filename table.
pub const ZONE_NAMES_SIGNATURES: [u32; 2] = [0x2993_9830, 0x7698_1124];

/// The only accepted version byte.
pub const ZONE_NAMES_VERSION: u8 = 1;

/// Signature plus version byte.
pub const MIN_ZONE_NAMES_LEN: usize = 5;

/// The sub-record tag carrying the zone array.
const TAG_ZONES: u8 = 3;

/// The sub-record tag carrying the zone-definition table.
const TAG_ZONE_DEFS: u8 = 1;

/// The sub-record walk's terminator, carrying a declared size of `0`.
///
/// Retail `Zones` payloads end `1, 2, 3, 4, 255`.
const TAG_TERMINATOR: u8 = 0xFF;

/// One authored foliage zone: a polygon plus the inputs to a *generator*.
///
/// Deliberately not a list of instances. A type that stored instances here
/// would misrepresent the format and invite a divergent scatter.
#[derive(Clone, PartialEq, Debug)]
pub struct Zone {
    /// `+0x00` -- index into the map's zone-definition table, **raw**. A
    /// remap table built earlier in the chunk may replace it; that table is not
    /// decoded here, so this is carried unresolved and must be range-checked
    /// by its consumer.
    pub zone_def: u32,
    /// `+0x04` -- **the scatter seed**, and the whole reason this parser
    /// exists. Widened from the file's `u8`.
    pub seed: u32,
    /// `+0x05` -- the zone's reference plane, in world units.
    ///
    /// The value the scatter sees is rounded to an integer, so
    /// [`Zone::place_param`] is the **rounded** value.
    pub place_param: f32,
    /// `+0x0d` -- the boundary polygon, at most [`MAX_ZONE_VERTICES`] points.
    pub polygon: Vec<[f32; 2]>,
    /// Index into the map's zone bitmap array, or `u32::MAX` for "compute
    /// bounds from the polygon".
    pub bitmap_index: u32,
    /// The zone's own integer bounds, `{min_x, min_y, max_x, max_y}`. Unlike
    /// the polygon, these survive the zone trim.
    pub rect: [i32; 4],
}

/// One scatter layer of a [`ZoneDef`]: a density, a footprint, and a
/// weighted set of models.
#[derive(Clone, PartialEq, Debug)]
pub struct ZoneLayer {
    /// An impostor-distance quality class.
    ///
    /// A value above 2 counts as 1. It indexes the three-entry margin table
    /// `{500, 1000, 2000}`, giving the distance where the layer's props start
    /// their far
    /// fade. Only `0`, `1` and `2` occur in retail. It is not the mip level; see
    /// [`ZoneLayer::mip`].
    pub impostor_class: u32,
    /// The placement radius, in world units.
    ///
    /// The scatter's footprint: it insets the candidate box, feeds the
    /// zone-containment and higher-mip overlap tests, and **selects the mip
    /// level**. Retail `2.0 ..= 300.0`.
    pub radius: f32,
    /// The radius a prop this layer placed reserves against finer mips.
    ///
    /// A finer-mip candidate is compared against it, as an exclusion radius. It
    /// usually equals [`ZoneLayer::radius`] and is otherwise smaller; retail
    /// `0.0 ..= 250.0`. The name is kept for its callers.
    pub radius_secondary: f32,
    /// The density, scaling the per-slot coin flip.
    ///
    /// A candidate is rejected when `noise * density < rng()`, so `0` places
    /// nothing. Retail `0.0 ..= 10.0`.
    pub density: f32,
    /// The per-instance scale variance.
    ///
    /// `0` means every instance is drawn at authored size. The domain is
    /// `0.0 <= v <= 0.5`, and retail spans exactly that closed range. See
    /// [`ZoneLayer::scale_range`].
    pub scale_variance: f32,
    /// Which noise field steers placement.
    ///
    /// `0` uniform, `1` two-octave bilinear noise, `2` and `3` one octave at
    /// two gains, `4` constant and **the jitter is skipped**, so the
    /// instance lands at the slot centre. No other value is valid; retail
    /// carries exactly `0..=4`. A `u8` on disk.
    pub distribution: u8,
    /// The model **cumulative distribution**, in file order, one entry per model.
    ///
    /// A model is picked by drawing a uniform float and taking the first entry
    /// at or above it. Retail `0.0 ..= 1.0`, non-decreasing within a layer and
    /// ending at `1.0`.
    ///
    /// **Kept as a parallel array rather than folded into a per-model
    /// struct**, because that is the shape on disk, the shape the prop placement
    /// indexes, and the shape a scatter wants to borrow as a slice.
    /// [`ZoneLayer::model_flags`] is its partner and always the same length.
    pub model_cdf: Vec<f32>,
    /// The per-model placement flag words, in file order. Always the same length as
    /// [`ZoneLayer::model_cdf`].
    ///
    /// Consumed by the placement gate and orientation, not here. The bits with a
    /// documented consumer: `0x4` lean onto the terrain normal, `0x8` stand
    /// upright with yaw from the slope, `0x20` partial lean, `0x40` pin `z` to
    /// the zone plane instead of terrain altitude, `0x800` halve the scale
    /// draw's range. Carried whole rather than split into named bits, because
    /// only those five are understood.
    pub model_flags: Vec<u32>,
    /// Index of this layer's **first** model filename in the map's `Zones`
    /// variant-1 table; model `i` is at `model_name_base + i`.
    ///
    /// **A running counter over the whole chunk**, not a per-def or
    /// per-layer one: it walks forward through every def in order, and within a
    /// def through every layer in order. Range-checked by whoever holds the
    /// table -- see [`parse_zone_model_names`].
    pub model_name_base: u32,
}

impl ZoneLayer {
    /// How many models this layer names.
    ///
    /// [`ZoneLayer::model_cdf`] and [`ZoneLayer::model_flags`] are always
    /// this long, and the layer's filenames are
    /// `model_name_base .. model_name_base + model_count`.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.model_cdf.len()
    }

    /// The mip level, **derived from [`ZoneLayer::radius`]**.
    ///
    /// The file carries no mip field. The ladder is `< 9.6 => 0`,
    /// `< 19.2 => 1`, `< 38.4 => 2`, `< 76.8 => 3`, else `4`.
    ///
    /// The comparison order is kept, rather than rewritten as a range match,
    /// because it decides the `NaN` case: a `NaN` radius fails every `<` and
    /// falls through to `4`, deliberately.
    #[must_use]
    pub fn mip(&self) -> u8 {
        let r = self.radius;
        if r < 9.6 {
            0
        } else if r < 19.2 {
            1
        } else if r < 38.4 {
            2
        } else if r < 76.8 {
            3
        } else {
            4
        }
    }

    /// The closed range an instance's scale is drawn from, for a model whose
    /// [`ZoneLayer::model_flags`] entry is `flags`.
    ///
    /// `r` is drawn uniformly in `[0, 1]`, doubled to `[0, 2]` **unless** the
    /// model sets `0x800`, then `1 + variance * (r - 1)` is quantised to
    /// 1/250. So the range is `[1 - variance, 1 + variance]` normally and
    /// `[1 - variance, 1]` with `0x800`.
    ///
    /// **Mip-0 layers ignore this entirely** -- the cluster population is
    /// forced to scale `1.0`. Callers scattering grass should not consult it.
    #[must_use]
    pub fn scale_range(&self, flags: u32) -> (f32, f32) {
        const HALF_RANGE: u32 = 0x800;
        let v = self.scale_variance;
        if flags & HALF_RANGE == 0 {
            (1.0 - v, 1.0 + v)
        } else {
            (1.0 - v, 1.0)
        }
    }
}

/// One entry of the map's zone-definition table -- what a [`Zone`]'s
/// [`Zone::zone_def`] selects.
#[derive(Clone, PartialEq, Debug)]
pub struct ZoneDef {
    /// The def's own id, as written in the file.
    ///
    /// Retail numbers these from `1` upward in file order. Carried raw: it is a
    /// key, not a position.
    pub id: u32,
    /// The def's layers, in file order.
    pub layers: Vec<ZoneLayer>,
}

impl ZoneDef {
    /// How many models this def's layers name in total.
    ///
    /// Equal to the record's declared `model_count`, which
    /// [`ZonesChunk::parse`] has already checked.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.layers.iter().map(ZoneLayer::model_count).sum()
    }
}

/// The decoded `Zones` chunk.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct ZonesChunk {
    /// Every zone kept, in file order.
    pub zones: Vec<Zone>,
    /// The zone-definition table from sub-record tag 1, in file order.
    ///
    /// Empty when the chunk carries no tag-1 record, which is legal: a map
    /// with no foliage authors none.
    pub defs: Vec<ZoneDef>,
    /// Zones consumed and discarded for exceeding [`MAX_ZONE_VERTICES`].
    /// Non-zero is a fact about the map, not a parse failure.
    pub dropped_oversize: u32,
}

/// What can go wrong decoding a `Zones` chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ZonesError {
    /// A read ran past the end of the payload.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`ZONES_MAGIC`].
    #[error("bad zones magic: expected {ZONES_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`ZONES_VERSION`].
    #[error("unsupported zones version {found}: only {ZONES_VERSION} is known")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A sub-record tag byte was not one of the known ones, which in practice
    /// means the walk desynchronised.
    ///
    /// See [`ZonesChunk::parse`] on why a desync is reported rather than
    /// followed.
    #[error("unknown zones sub-record tag {tag} at offset {offset}")]
    UnknownSubRecord {
        /// The tag byte read.
        tag: u8,
        /// Where it was read from, relative to the payload.
        offset: usize,
    },
    /// A zone definition's declared model count disagreed with the sum of
    /// its layers' model counts.
    ///
    /// The record is struct-of-arrays and the two `model_count`-length
    /// arrays sit after the seven `layer_count`-length ones, so this is the one
    /// place the format can catch its own desynchronisation. A disagreement is
    /// an error rather than something to tolerate.
    #[error("zone definition {id} declares {declared} models but its layers sum to {summed}")]
    ModelCountMismatch {
        /// The definition's own id.
        id: u32,
        /// The `model_count` word in the record.
        declared: u32,
        /// What the per-layer counts actually summed to.
        summed: u64,
    },
    /// The model-name table did not begin with a signature
    /// [`ZONE_NAMES_SIGNATURES`] names.
    #[error("bad zones name-table signature {found:#010x}")]
    BadNameTableSignature {
        /// The `u32` actually present.
        found: u32,
    },
    /// The model-name table's version byte was not [`ZONE_NAMES_VERSION`].
    #[error("unsupported zones name-table version {found}")]
    UnsupportedNameTableVersion {
        /// The version byte actually present.
        found: u8,
    },
}

impl ZonesChunk {
    /// Decodes a `Zones` chunk payload.
    ///
    /// # The sub-record walk
    ///
    /// After the 8-byte header the payload is a sequence of
    /// `u8 tag` + `u32 size` sub-records. **The declared size is not a
    /// reliable skip distance for tag 3**: it covers only the `u32` zone
    /// count, and the variable-length zone records follow *outside* it
    /// (the same trap as the Path chunk's tag 11).
    /// This parser therefore skips other tags by their declared size and
    /// advances past tag 3 by what it actually consumed.
    ///
    /// **Tag 1's declared size is honest.** Its records are therefore parsed
    /// rather than skipped, inside a window cut at the declared size so a
    /// desynchronised inner walk cannot run into the following sub-record.
    /// Trailing slack inside that window is tolerated; overrunning it is
    /// [`ZonesError::Cursor`].
    ///
    /// An unrecognised tag remains an error rather than something to skip
    /// past, which is why [`ZonesError::UnknownSubRecord`] exists: a desync
    /// that reported success would hand back plausible, wrong zones.
    ///
    /// # Errors
    ///
    /// [`ZonesError`] on a bad magic, an unknown version, a truncated read,
    /// or a sub-record tag outside the known set.
    pub fn parse(payload: &[u8]) -> Result<Self, ZonesError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != ZONES_MAGIC {
            return Err(ZonesError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != ZONES_VERSION {
            return Err(ZonesError::UnsupportedVersion { found: version });
        }

        let mut zones = Vec::new();
        let mut defs = Vec::new();
        let mut dropped_oversize = 0_u32;

        while cur.remaining() >= 5 {
            let offset = cur.position();
            let tag = cur.u8()?;
            let size = cur.u32_le()?;

            match tag {
                TAG_ZONES => {
                    let (parsed, dropped) = parse_zone_array(&mut cur)?;
                    zones = parsed;
                    dropped_oversize = dropped;
                }
                TAG_ZONE_DEFS => {
                    let n = usize::try_from(size).unwrap_or(usize::MAX);
                    // Cut the window first, then decode inside it: the
                    // declared size is honest, so it is the bound that keeps
                    // a desynchronised def walk from eating the next
                    // sub-record.
                    // `window` is buffer-absolute, so it takes the current
                    // position explicitly -- `window(0, n)` would cut the
                    // head of the payload instead of this sub-record.
                    let body = cur.window(cur.position(), n)?;
                    // A zero-size tag 1 carries no count word and means no
                    // definitions, not a truncated one. Retail always writes
                    // at least the `u32` count, but rejecting the empty form
                    // would fail a map the game loads.
                    if n != 0 {
                        defs = parse_zone_defs(body)?;
                    }
                    cur.skip(n)?;
                }
                // The other known tags. Their payloads are not decoded here;
                // skipping by declared size is correct for a sub-record that
                // does not hide records behind it.
                0 | 2 | 4..=15 => {
                    let n = usize::try_from(size).unwrap_or(usize::MAX);
                    cur.skip(n)?;
                }
                // Not an unknown tag: the documented end of the walk. Its
                // declared size is 0 and nothing follows it, so stopping here
                // is what "consumed exactly" means for this chunk.
                TAG_TERMINATOR => break,
                _ => return Err(ZonesError::UnknownSubRecord { tag, offset }),
            }
        }

        Ok(Self {
            zones,
            defs,
            dropped_oversize,
        })
    }
}

/// Reads sub-record tag 1: `u32 count` and then `count` [`ZoneDef`] records.
///
/// Each record is `u32 id`, `u32 layer_count`, `u32 model_count`, then nine
/// parallel arrays, in this order.
fn parse_zone_defs(mut cur: Cursor<'_>) -> Result<Vec<ZoneDef>, ZonesError> {
    let count = cur.u32_le()?;
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let capacity = cur.bounded_count(count, MIN_ZONE_DEF_RECORD_LEN)?;

    let mut defs = Vec::with_capacity(capacity);
    // The model-name cursor is a single counter over the whole chunk, running
    // forward through every def and every layer, so a per-def reset would
    // misname every model after the first def.
    let mut name_index = 0_u32;

    for _ in 0..count {
        let id = cur.u32_le()?;
        let layer_count = cur.u32_le()?;
        let model_count = cur.u32_le()?;

        let n = usize::try_from(layer_count).unwrap_or(usize::MAX);
        let m = usize::try_from(model_count).unwrap_or(usize::MAX);

        // Refuse both declared counts against what is left before either can
        // size a `Vec`. The layer arrays come first and are 25 bytes an
        // element between them; the model arrays are 8.
        let layer_capacity = cur.bounded_count(n, ZONE_DEF_LAYER_DISK_LEN)?;

        // Seven parallel arrays of `layer_count`, then two of `model_count`.
        // The layers are built up one *array* at a time rather than one
        // layer at a time, because that is the order the bytes are in:
        // the first pass creates the records, each later pass fills one
        // field across all of them.
        let mut layers: Vec<ZoneLayer> = Vec::with_capacity(layer_capacity);
        for _ in 0..n {
            layers.push(ZoneLayer {
                impostor_class: cur.u32_le()?,
                radius: 0.0,
                radius_secondary: 0.0,
                density: 0.0,
                scale_variance: 0.0,
                distribution: 0,
                model_cdf: Vec::new(),
                model_flags: Vec::new(),
                model_name_base: 0,
            });
        }
        for layer in &mut layers {
            layer.radius = cur.f32_le()?;
        }
        for layer in &mut layers {
            layer.radius_secondary = cur.f32_le()?;
        }
        for layer in &mut layers {
            layer.density = cur.f32_le()?;
        }
        for layer in &mut layers {
            layer.scale_variance = cur.f32_le()?;
        }
        for layer in &mut layers {
            layer.distribution = cur.u8()?;
        }
        let mut per_layer_models = Vec::with_capacity(layer_capacity);
        for _ in 0..n {
            per_layer_models.push(cur.u32_le()?);
        }

        // The one check the format admits, and it is made before the model
        // arrays are read so a desync cannot size them.
        let summed: u64 = per_layer_models.iter().copied().map(u64::from).sum();
        if summed != u64::from(model_count) {
            return Err(ZonesError::ModelCountMismatch {
                id,
                declared: model_count,
                summed,
            });
        }

        let model_capacity = cur.bounded_count(m, ZONE_DEF_MODEL_DISK_LEN)?;
        let mut cdf = Vec::with_capacity(model_capacity);
        for _ in 0..m {
            cdf.push(cur.f32_le()?);
        }
        let mut flags = Vec::with_capacity(model_capacity);
        for _ in 0..m {
            flags.push(cur.u32_le()?);
        }

        // Re-split the two model arrays back onto their layers. The counts
        // were just proved to sum to `m`, so the two iterators are consumed
        // exactly and `take` never runs them short.
        let mut cdf = cdf.into_iter();
        let mut flags = flags.into_iter();
        for (layer, count) in layers.iter_mut().zip(per_layer_models) {
            let k = usize::try_from(count).unwrap_or(usize::MAX);
            layer.model_cdf = cdf.by_ref().take(k).collect();
            layer.model_flags = flags.by_ref().take(k).collect();
            layer.model_name_base = name_index;
            name_index = name_index.saturating_add(count);
        }

        defs.push(ZoneDef { id, layers });
    }

    Ok(defs)
}

/// Reads the `Zones` chunk's **variant-1** payload: the model-name table
/// [`ZoneLayer::model_name_base`] indexes into.
///
/// The format is shared with the `Environment` chunk: a
/// `u32` signature from [`ZONE_NAMES_SIGNATURES`], a version byte that must
/// be [`ZONE_NAMES_VERSION`], then NUL-terminated UTF-16LE strings to the
/// end. A trailing unterminated string is kept rather than requiring the last
/// NUL.
///
/// Names are in the encoded filename form, not display text; unpaired
/// surrogates are replaced rather than rejected, because a name Eden cannot
/// render is still a name it must be able to *count* and index.
///
/// # The five parser questions
///
/// Minimum valid input is [`MIN_ZONE_NAMES_LEN`]. The maximum allocation is
/// bounded by the payload: one `String` per NUL in it, and no length field
/// can inflate that. Truncation mid-`u16` drops the trailing odd byte.
/// An unknown version is [`ZonesError::UnsupportedNameTableVersion`]. There
/// are no offsets.
///
/// # Errors
///
/// [`ZonesError::Cursor`] on a payload shorter than
/// [`MIN_ZONE_NAMES_LEN`], [`ZonesError::BadNameTableSignature`] or
/// [`ZonesError::UnsupportedNameTableVersion`] on a header that is not this
/// table's.
pub fn parse_zone_model_names(payload: &[u8]) -> Result<Vec<String>, ZonesError> {
    let mut cur = Cursor::new(payload);
    let signature = cur.u32_le()?;
    if !ZONE_NAMES_SIGNATURES.contains(&signature) {
        return Err(ZonesError::BadNameTableSignature { found: signature });
    }
    let version = cur.u8()?;
    if version != ZONE_NAMES_VERSION {
        return Err(ZonesError::UnsupportedNameTableVersion { found: version });
    }

    let rest = cur.take(cur.remaining())?;
    let mut names = Vec::new();
    let mut units: Vec<u16> = Vec::new();
    for pair in rest.as_chunks::<2>().0 {
        // `chunks_exact(2)` yields exactly two bytes, but say so through the
        // slice API rather than by indexing: the workspace denies indexing on
        // production paths and a `[lo, hi]` pattern is the same code.
        let [lo, hi] = pair;
        let unit = u16::from_le_bytes([*lo, *hi]);
        if unit == 0 {
            names.push(String::from_utf16_lossy(&units));
            units.clear();
        } else {
            units.push(unit);
        }
    }
    if !units.is_empty() {
        names.push(String::from_utf16_lossy(&units));
    }

    Ok(names)
}

/// Reads `u32 count` and then `count` zone records. Returns the kept zones and
/// how many were dropped for exceeding the vertex cap.
fn parse_zone_array(cur: &mut Cursor<'_>) -> Result<(Vec<Zone>, u32), ZonesError> {
    let count = cur.u32_le()?;
    let count = usize::try_from(count).unwrap_or(usize::MAX);

    // Refuse a declared count the payload cannot hold *before* reserving for
    // it. Every record is at least MIN_ZONE_RECORD_LEN bytes, so this is a
    // sound lower bound even though records are variable length.
    let capacity = cur.bounded_count(count, MIN_ZONE_RECORD_LEN)?;

    let mut zones = Vec::with_capacity(capacity);
    let mut dropped = 0_u32;

    for _ in 0..count {
        let zone_def = cur.u32_le()?;
        let seed = u32::from(cur.u8()?);
        let raw_place_param = cur.f32_le()?;
        let vertex_count = cur.u32_le()?;

        let n = usize::try_from(vertex_count).unwrap_or(usize::MAX);
        // Bound the vertex array against the payload before allocating.
        let vertex_capacity = cur.bounded_count(n, 8)?;
        let mut polygon = Vec::with_capacity(vertex_capacity);
        for _ in 0..n {
            let x = cur.f32_le()?;
            let y = cur.f32_le()?;
            polygon.push([x, y]);
        }

        let bitmap_index = cur.u32_le()?;
        let rect = [cur.i32_le()?, cur.i32_le()?, cur.i32_le()?, cur.i32_le()?];

        // An oversize zone is dropped -- after consuming the record.
        if vertex_count > MAX_ZONE_VERTICES {
            dropped = dropped.saturating_add(1);
            continue;
        }

        zones.push(Zone {
            zone_def,
            seed,
            // Rounded half away from zero; the scatter never sees the unrounded
            // value.
            place_param: raw_place_param.round(),
            polygon,
            bitmap_index,
            rect,
        });
    }

    Ok((zones, dropped))
}

#[cfg(test)]
mod tests;
