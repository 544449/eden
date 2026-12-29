//! Staging a log record into a whole unpacked struct, and repacking that
//! struct as wire bytes — the "REPACK" box of [`super`]'s data path. The
//! reasoning is in [`super`].

use eden_network::game::descriptor::{Descriptor, FieldKind, unpacked_size};
use eden_network::game::{Field, encode};

use super::{SENTINEL, TranscriptError};

/// A `u32` opcode heads every unpacked struct where the wire carries a `u16`.
///
/// The single most consequential difference between the two framings, and the
/// one that makes a raw `H` dump decode as the wrong message entirely.
const UNPACKED_OPCODE_LEN: usize = 4;

/// [`UNPACKED_OPCODE_LEN`] as the `u32` `unpacked_size` speaks in.
const UNPACKED_OPCODE_LEN_U32: u32 = 4;

// --- Staging: the record, plus whatever the log did not carry -----------

/// What one field looks like when the record did not carry it.
///
/// **Three cases and not one, because a single loud byte is not
/// representable across the grammar.** See [`super`]'s module docs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fill {
    /// Every byte is [`SENTINEL`]. `Dword`, the vectors and `Blob`.
    Loud,
    /// The low `param` bytes are [`SENTINEL`] and the high `4 - param` are
    /// zero — so a synthesised `Int` is loud *and* still passes the
    /// zero-extension check, which keeps that assertion universal rather than
    /// exempting the fields this module invented.
    Int(u32),
    /// Every byte is zero: an array whose count must be 0, or a string slot
    /// whose first unit must be the terminator. `SENTINEL` in either would
    /// declare 3.7 billion elements or an unterminated string.
    Empty,
}

/// What staging one record had to invent.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct StageReport {
    pub(super) synthesised_fields: u32,
    pub(super) synthesised_bytes: u32,
    pub(super) repeat_rewrites: u32,
    pub(super) array_clamps: u32,
}

/// Builds a whole unpacked struct from a possibly-short record.
///
/// The output is exactly the size the descriptor list implies — with the
/// repeat count rewritten to the groups actually present, which is why it is
/// not simply `unpacked_size(fields)`. Everything the record carried is
/// copied verbatim; everything it did not is filled per [`Fill`] and counted.
pub(super) fn stage(fields: &[u32], record: &[u8], out: &mut Vec<u8>) -> StageReport {
    out.clear();
    let mut stager = Stager {
        record,
        pos: 0,
        out,
        report: StageReport::default(),
    };
    // The opcode dword, which neither walker visits and which the wire carries
    // as a `u16`.
    stager.field(UNPACKED_OPCODE_LEN, Fill::Loud);
    stager.walk(fields);
    stager.report
}

/// The staging walk's cursor over the record and the struct it is building.
struct Stager<'a, 'b> {
    record: &'a [u8],
    pos: usize,
    out: &'b mut Vec<u8>,
    report: StageReport,
}

impl Stager<'_, '_> {
    /// Copies `n` bytes of the record, or synthesises them.
    ///
    /// **A partially-present field is synthesised whole.** Half a value is not
    /// a value, and splicing a sentinel into the tail of one would produce a
    /// number that looks real.
    fn field(&mut self, n: usize, fill: Fill) {
        let end = self.pos.saturating_add(n);
        if let Some(bytes) = self.record.get(self.pos..end) {
            self.out.extend_from_slice(bytes);
        } else {
            self.report.synthesised_fields = self.report.synthesised_fields.saturating_add(1);
            self.report.synthesised_bytes = self
                .report
                .synthesised_bytes
                .saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
            self.fill(n, fill);
        }
        self.pos = end;
    }

    /// Writes `n` synthesised bytes.
    fn fill(&mut self, n: usize, fill: Fill) {
        match fill {
            Fill::Loud => self.out.extend(std::iter::repeat_n(SENTINEL, n)),
            Fill::Empty => self.out.extend(std::iter::repeat_n(0u8, n)),
            Fill::Int(param) => {
                let low = usize::try_from(param).unwrap_or(0).min(n);
                self.out.extend(std::iter::repeat_n(SENTINEL, low));
                self.out
                    .extend(std::iter::repeat_n(0u8, n.saturating_sub(low)));
            }
        }
    }

    /// The `u32` at the current position, if the record still has one.
    fn peek_u32(&self) -> Option<u32> {
        self.record
            .get(self.pos..self.pos.saturating_add(4))
            .and_then(|slot| <[u8; 4]>::try_from(slot).ok())
            .map(u32::from_le_bytes)
    }

    /// Walks a descriptor list, staging each field.
    fn walk(&mut self, fields: &[u32]) {
        let mut index = 0usize;
        while index < fields.len() {
            let raw = *fields.get(index).unwrap_or(&0);
            let descriptor = Descriptor::new(raw);
            let param = usize::try_from(descriptor.param()).unwrap_or(0);
            match descriptor.kind() {
                Some(FieldKind::Dword | FieldKind::Vec1) => self.field(4, Fill::Loud),
                Some(FieldKind::Vec2) => self.field(8, Fill::Loud),
                Some(FieldKind::Vec3) => self.field(12, Fill::Loud),
                Some(FieldKind::Int) => self.field(4, Fill::Int(descriptor.param())),
                Some(FieldKind::Blob) => self.field(param, Fill::Loud),
                // `wchar_t[param]`, NUL-terminated, no count. A synthesised
                // one is the terminator alone; the BOUND stays in the encoder,
                // which refuses `units >= param` -- one home, as
                // `eden-client`'s repack puts it.
                Some(FieldKind::WStr) => self.field(param.saturating_mul(2), Fill::Empty),
                Some(FieldKind::ArrayHeader) => {
                    self.array(descriptor);
                    // The payload descriptor is staged with its header.
                    index = index.saturating_add(2);
                    continue;
                }
                Some(FieldKind::Repeat) => {
                    // The group is every remaining descriptor, so this returns.
                    self.repeat(
                        descriptor,
                        fields.get(index.saturating_add(1)..).unwrap_or(&[]),
                    );
                    return;
                }
                // An array payload with no header, a type code the client
                // does not define, or a kind added to `FieldKind` after this
                // was written -- the type is `#[non_exhaustive]` and this
                // crate is downstream of it, so the arm is required rather
                // than defensive. `descriptor::validate` refuses the first two
                // at registration and a test asserts every listed row
                // passes it, so neither is reachable through `RECV_TABLE`.
                //
                // **Staging nothing is deliberate and it fails LOUD, not
                // silently**: the staged struct comes out short of the list it
                // was built from, and `Repack::read` meets the same descriptor
                // and returns `StagedShape` naming the opcode and the index. A
                // new field kind therefore stops the replay with a diagnostic
                // instead of shifting every field after it.
                _ => {}
            }
            index = index.saturating_add(1);
        }
    }

    /// Stages an array pair: a widened `u32` count, then the fixed reserve.
    ///
    /// **The count is clamped twice** — to the descriptor's reserve, and to
    /// the elements the record actually holds. Nothing here is sized from the
    /// log alone.
    fn array(&mut self, header: Descriptor) {
        let stride = usize::try_from(header.element_bytes()).unwrap_or(1).max(1);
        let reserve_elements = usize::try_from(header.param()).unwrap_or(0);
        let reserve_bytes = reserve_elements.saturating_mul(stride);
        let Some(declared) = self.peek_u32() else {
            // No count slot at all: an empty array, whole.
            self.report.synthesised_fields = self.report.synthesised_fields.saturating_add(1);
            let width = 4usize.saturating_add(reserve_bytes);
            self.report.synthesised_bytes = self
                .report
                .synthesised_bytes
                .saturating_add(u32::try_from(width).unwrap_or(u32::MAX));
            self.fill(width, Fill::Empty);
            self.pos = self.pos.saturating_add(width);
            return;
        };
        self.pos = self.pos.saturating_add(4);
        let available = self
            .record
            .len()
            .saturating_sub(self.pos)
            .min(reserve_bytes)
            .checked_div(stride)
            .unwrap_or(0);
        let usable = usize::try_from(declared)
            .unwrap_or(usize::MAX)
            .min(reserve_elements)
            .min(available);
        if u64::try_from(usable).unwrap_or(u64::MAX) != u64::from(declared) {
            self.report.array_clamps = self.report.array_clamps.saturating_add(1);
        }
        self.out
            .extend_from_slice(&u32::try_from(usable).unwrap_or(0).to_le_bytes());
        let carried = usable.saturating_mul(stride);
        if let Some(bytes) = self.record.get(self.pos..self.pos.saturating_add(carried)) {
            self.out.extend_from_slice(bytes);
        }
        // The struct pads the destination out to the whole reserve even though
        // the wire carried only `count << shift` bytes. Two quantities, kept
        // apart -- conflating them is a known defect.
        self.out.extend(std::iter::repeat_n(
            0u8,
            reserve_bytes.saturating_sub(carried),
        ));
        self.pos = self.pos.saturating_add(reserve_bytes);
    }

    /// Stages a repeat group: a widened `u32` count, then that many groups.
    ///
    /// **The count is rewritten to the groups actually present**, which is the
    /// one place this module deliberately changes the data. See
    /// [`super::ReplayCounters::repeat_rewrites`] for why the alternative is
    /// worse than a change.
    fn repeat(&mut self, descriptor: Descriptor, group: &[u32]) {
        let declared = self.peek_u32().unwrap_or(0);
        self.pos = self.pos.saturating_add(4);
        let group_bytes = usize::try_from(
            unpacked_size(group)
                .unwrap_or(UNPACKED_OPCODE_LEN_U32)
                .saturating_sub(UNPACKED_OPCODE_LEN_U32),
        )
        .unwrap_or(0);
        let available = self
            .record
            .len()
            .saturating_sub(self.pos)
            .checked_div(group_bytes.max(1))
            .unwrap_or(0);
        let effective = usize::try_from(declared)
            .unwrap_or(usize::MAX)
            .min(usize::try_from(descriptor.param()).unwrap_or(0))
            .min(available);
        if u64::try_from(effective).unwrap_or(u64::MAX) != u64::from(declared) {
            self.report.repeat_rewrites = self.report.repeat_rewrites.saturating_add(1);
        }
        self.out
            .extend_from_slice(&u32::try_from(effective).unwrap_or(0).to_le_bytes());
        for _ in 0..effective {
            self.walk(group);
        }
    }
}

// --- Repacking: the staged struct, as wire bytes ----------------------------

/// One staged struct, ready to be walked into wire bytes.
///
/// **It interprets nothing.** Every bound, width and walk stays in
/// `eden-network`: this reads slices out of the struct in descriptor order and
/// hands them to [`encode()`], which owns every check the client makes.
pub(super) struct Repack<'a> {
    pub(super) opcode: u16,
    pub(super) fields: &'a [u32],
    pub(super) staged: &'a [u8],
}

impl Repack<'_> {
    /// Walks the staged struct into `wire`.
    pub(super) fn encode_into(&self, wire: &mut Vec<u8>) -> Result<(), TranscriptError> {
        let mut values = Vec::new();
        let mut cursor = Reader {
            bytes: self.staged,
            pos: UNPACKED_OPCODE_LEN,
        };
        self.read(self.fields, &mut cursor, &mut values)?;
        encode(wire, self.opcode, self.fields, &values, false).map_err(|source| {
            TranscriptError::Encode {
                opcode: self.opcode,
                source,
            }
        })
    }

    /// Reads a descriptor list's worth of fields out of the staged struct.
    fn read<'s>(
        &self,
        fields: &[u32],
        cursor: &mut Reader<'s>,
        values: &mut Vec<Field<'s>>,
    ) -> Result<(), TranscriptError> {
        let mut index = 0usize;
        while index < fields.len() {
            let raw = *fields.get(index).unwrap_or(&0);
            let descriptor = Descriptor::new(raw);
            let param = usize::try_from(descriptor.param()).unwrap_or(0);
            let short = || TranscriptError::StagedShape {
                opcode: self.opcode,
                index: u32::try_from(index).unwrap_or(u32::MAX),
            };
            match descriptor.kind() {
                Some(FieldKind::Dword) => {
                    values.push(Field::Dword(cursor.u32().ok_or_else(short)?));
                }
                Some(FieldKind::Vec1) => {
                    values.push(Field::Vector(cursor.take(4).ok_or_else(short)?));
                }
                Some(FieldKind::Vec2) => {
                    values.push(Field::Vector(cursor.take(8).ok_or_else(short)?));
                }
                Some(FieldKind::Vec3) => {
                    values.push(Field::Vector(cursor.take(12).ok_or_else(short)?));
                }
                Some(FieldKind::Int) => {
                    let slot = cursor.take(4).ok_or_else(short)?;
                    // THE FRAMING CHECK, and the one control here that sits
                    // outside the `decode . encode` circularity. See
                    // `TranscriptError::IntHighBytesSet`.
                    let high = slot.get(param.min(4)..).unwrap_or(&[]);
                    if high.iter().any(|&byte| byte != 0) {
                        return Err(TranscriptError::IntHighBytesSet {
                            opcode: self.opcode,
                            index: u32::try_from(index).unwrap_or(u32::MAX),
                            param: descriptor.param(),
                        });
                    }
                    let mut value = [0u8; 4];
                    for (dst, src) in value.iter_mut().zip(slot.iter().take(param.min(4))) {
                        *dst = *src;
                    }
                    values.push(Field::Int(u32::from_le_bytes(value)));
                }
                Some(FieldKind::Blob) => {
                    values.push(Field::Blob(cursor.take(param).ok_or_else(short)?));
                }
                Some(FieldKind::WStr) => {
                    let slot = cursor.take(param.saturating_mul(2)).ok_or_else(short)?;
                    // The units before the terminator, and nothing after it:
                    // residue past a string's NUL is neither rendered nor
                    // logged, and this is the site that closes the route.
                    let units = slot
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .take_while(|pair| **pair != [0, 0])
                        .count();
                    values.push(Field::Text(
                        slot.get(..units.saturating_mul(2)).unwrap_or(&[]),
                    ));
                }
                Some(FieldKind::ArrayHeader) => {
                    let count = usize::try_from(cursor.u32().ok_or_else(short)?).unwrap_or(0);
                    let stride = usize::try_from(descriptor.element_bytes())
                        .unwrap_or(1)
                        .max(1);
                    let reserve = cursor
                        .take(param.saturating_mul(stride))
                        .ok_or_else(short)?;
                    let carried = count.saturating_mul(stride);
                    values.push(Field::Array {
                        elements: reserve.get(..carried).ok_or_else(short)?,
                        element_bytes: descriptor.element_bytes(),
                        reserve: descriptor.param(),
                    });
                    index = index.saturating_add(2);
                    continue;
                }
                Some(FieldKind::Repeat) => {
                    let count = cursor.u32().ok_or_else(short)?;
                    let count = u8::try_from(count).map_err(|_| short())?;
                    values.push(Field::RepeatCount(count));
                    let group = fields.get(index.saturating_add(1)..).unwrap_or(&[]);
                    for _ in 0..count {
                        self.read(group, cursor, values)?;
                    }
                    return Ok(());
                }
                // See `Stager::walk`'s matching arm: `FieldKind` is
                // `#[non_exhaustive]` and this crate is downstream, so a new
                // kind lands here and stops the replay by name.
                _ => return Err(short()),
            }
            index = index.saturating_add(1);
        }
        Ok(())
    }
}

/// A bounds-checked read over the staged struct.
///
/// Deliberately not `eden_core::Cursor`: this needs `Option` rather than a
/// `CursorError`, because every short read here is one error — the staged
/// struct disagreeing with the list it was built from — and threading a
/// second error type through would add a variant that carries the same fact.
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let out = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }

    fn u32(&mut self) -> Option<u32> {
        <[u8; 4]>::try_from(self.take(4)?)
            .ok()
            .map(u32::from_le_bytes)
    }
}
