//! The file-service wire format: one 4-byte header, sixteen message slots.
//!
//! Source: cross-checked against Headquarter `filesrv.c` and GWToolbox++ `GWFileRequester`; no
//! reference-project *code* is reproduced here, and where GWToolbox disagrees the client wins
//! (four disagreements, each named where it applies).
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** Four bytes — a header whose `length` is exactly
//!    `4`, which is a complete ping response or cancel request.
//! 2. **Maximum allocation.** None. Nothing in this module allocates: parsing
//!    borrows, and encoding writes into a caller-owned `Vec`. The one
//!    allocation in the subsystem is the transfer staging buffer, and it lives
//!    in [`super::session`] where the declared size can be bounded first.
//! 3. **Truncation.** [`ServerMessage::parse`] takes a *complete* message body;
//!    reassembly is the session's job. A body shorter than its type's minimum
//!    is [`ProtocolError::MessageTooShort`], never a short read.
//! 4. **Unknown version.** The protocol has no version field. The nearest
//!    thing is the type byte, and an unknown one is
//!    [`ProtocolError::UnknownMessageType`] — never a table index.
//! 5. **Invalid offset.** Every field is read through [`eden_core::Cursor`] at
//!    a fixed offset; there are no input-derived offsets in this format.

use eden_core::Cursor;

use crate::error::ProtocolError;

/// Bytes in a message header: `{u8 batchId, u8 type, u16 length}`.
pub const HEADER_BYTES: usize = 4;

/// Smallest legal `length`, header included. A shorter one is refused before
/// anything else reads the message.
pub const MIN_MESSAGE_BYTES: u16 = 4;

/// Largest legal `length`, header included, and the size of the reassembly
/// buffer. A longer one disconnects.
pub const MAX_MESSAGE_BYTES: u16 = 0x8004;

/// The batch epoch both directions start at. It is what explains every "opcode"
/// GWToolbox published.
pub const INITIAL_BATCH_ID: u8 = 0xF1;

/// Inclusive cap on both declared sizes. The largest value retail accepts for
/// `outputBytes` and `compressedBytes` is `0x3f00000` — 66,060,288 bytes,
/// 63 MiB — and Eden enforces the same number rather than inventing a tighter
/// one. The test below is `>`, so this value is ACCEPTED.
pub const MAX_DECLARED_BYTES: u32 = 0x3f0_0000;

/// Ids per file-request message: the client sends a message every 16 ids.
pub const MAX_IDS_PER_REQUEST: usize = 16;

/// Ids the client keeps requested and not yet delivered: at most 32, and a
/// new message is started only while 16 or fewer are in flight.
pub const MAX_IDS_IN_FLIGHT: usize = 32;

/// See [`MAX_IDS_IN_FLIGHT`].
pub const REFILL_AT_IN_FLIGHT: usize = 16;

/// The transfer window at connect for speed 0. The client starts with this
/// as both its announced and its current window, so it sends no window
/// message until the window changes.
pub const INITIAL_WINDOW_BYTES: u32 = 0x4000;

/// Largest window the client grows to.
pub const MAX_WINDOW_BYTES: u32 = 0x8000;

/// Smallest window the client shrinks to.
pub const MIN_WINDOW_BYTES: u32 = 0x200;

/// Speed 0's round-trip mark: an epoch answered within this is fast, one
/// answered in twice this or more is slow.
pub const EPOCH_FAST_MS: u64 = 10_000;

/// Fast epochs in a row before the window doubles (the fourth doubles it).
pub const FAST_EPOCHS_TO_GROW: u32 = 4;

/// Slow epochs in a row before the window halves.
pub const SLOW_EPOCHS_TO_SHRINK: u32 = 4;

/// The 21-byte blob that opens a file connection. It agrees byte for byte with
/// Headquarter's `FILE_CMSG_CONNECT` + `FILE_CMSG_REQUEST_GAME`, and
/// GWToolbox's `CtoFS_Hello`.
///
/// It carries **no credential**: no token, no session id, nothing derived from
/// a login. That is what makes the file service reachable without signing in.
///
/// `0x001000F1` at offset 5 is not a `FourCC`: it is three packed header
/// fields: the `0xF1` initial batch, a `0x0010`
/// size, and a zero.
pub const CONNECT_PAYLOAD: [u8; 21] = [
    0x01, // u8  1
    0x00, 0x00, 0x00, 0x00, // u32 0
    0xF1, 0x00, 0x10, 0x00, // u32 0x001000F1
    0x01, 0x00, 0x00, 0x00, // u32 the program id, 1 = the game
    0x00, 0x00, 0x00, 0x00, // u32 0
    0x00, 0x00, 0x00, 0x00, // u32 0
];

/// A parsed message header. Four bytes, both directions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MessageHeader {
    /// Flow-control epoch, not a message id. Starts at [`INITIAL_BATCH_ID`]
    /// and increments per burst; GWToolbox's 16-bit "opcodes" are this byte
    /// packed with `kind`.
    pub batch_id: u8,
    /// Dispatch index. See [`ServerKind`] for the eight assigned slots.
    pub kind: u8,
    /// Total message length **including** this header.
    pub length: u16,
}

impl MessageHeader {
    /// Reads a header and validates `length` — and only `length`.
    ///
    /// The batch epoch is stateful and the type byte is state-dependent, so
    /// both are checked by the session. What can be decided from four bytes
    /// alone is decided here, because the range check must
    /// happen *before any arithmetic* on the length.
    ///
    /// # Errors
    ///
    /// [`ProtocolError::LengthOutOfRange`] if `length` is outside
    /// `4..=0x8004`.
    pub fn parse(bytes: [u8; HEADER_BYTES]) -> Result<Self, ProtocolError> {
        let length = u16::from_le_bytes([bytes[2], bytes[3]]);
        if !(MIN_MESSAGE_BYTES..=MAX_MESSAGE_BYTES).contains(&length) {
            return Err(ProtocolError::LengthOutOfRange { length });
        }
        Ok(Self {
            batch_id: bytes[0],
            kind: bytes[1],
            length,
        })
    }

    /// Payload bytes after the header. Never underflows: [`Self::parse`] is
    /// the only constructor and it rejects `length < 4` first.
    #[must_use]
    pub const fn body_len(self) -> usize {
        (self.length as usize).saturating_sub(HEADER_BYTES)
    }

    /// Serialises the header of an outbound message.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; HEADER_BYTES] {
        let [lo, hi] = self.length.to_le_bytes();
        [self.batch_id, self.kind, lo, hi]
    }
}

/// The eight assigned server-to-client dispatch slots.
///
/// Slots 0, 3, 7, 8 and 10–14 are not messages and disconnect — they are **not**
/// represented here, so an unknown slot cannot be mistaken for a handled one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ServerKind {
    /// Type 1 — the connect response, minimum 8 bytes.
    ConnectResponse,
    /// Type 2 — the build file ids, minimum 0x20 bytes.
    BuildFileIds,
    /// Type 4 — file not found. Carries no payload of its own.
    FileNotFound,
    /// Type 5 — the file info response, minimum 0x14 bytes.
    FileInfo,
    /// Type 6 — the data response, minimum 4 bytes plus a non-empty payload.
    Data,
    /// Type 9 — the ping response, minimum 4 bytes.
    PingResponse,
    /// Type 15 — the cancel response, minimum 8 bytes.
    CancelResponse,
}

impl ServerKind {
    /// Maps a type byte to its slot.
    ///
    /// # Errors
    ///
    /// [`ProtocolError::UnknownMessageType`] for every unassigned slot and
    /// every value above `0x0F`. Deliberately a `match` on a closed set and
    /// not an index into a table.
    pub const fn from_u8(kind: u8) -> Result<Self, ProtocolError> {
        match kind {
            1 => Ok(Self::ConnectResponse),
            2 => Ok(Self::BuildFileIds),
            4 => Ok(Self::FileNotFound),
            5 => Ok(Self::FileInfo),
            6 => Ok(Self::Data),
            9 => Ok(Self::PingResponse),
            15 => Ok(Self::CancelResponse),
            _ => Err(ProtocolError::UnknownMessageType { kind }),
        }
    }

    /// The client's minimum total message length for this slot, header
    /// included.
    #[must_use]
    pub const fn min_length(self) -> u16 {
        match self {
            Self::ConnectResponse | Self::CancelResponse => 8,
            Self::BuildFileIds => 0x20,
            Self::FileInfo => 0x14,
            // `Data` shares the floor of the payload-free messages: an empty
            // data message gets its own error
            // ([`ProtocolError::EmptyDataPayload`]) instead of being folded
            // into "too short", because the two say different things about the
            // peer.
            Self::FileNotFound | Self::PingResponse | Self::Data => 4,
        }
    }

    /// The type byte.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::ConnectResponse => 1,
            Self::BuildFileIds => 2,
            Self::FileNotFound => 4,
            Self::FileInfo => 5,
            Self::Data => 6,
            Self::PingResponse => 9,
            Self::CancelResponse => 15,
        }
    }
}

/// One complete, parsed server message.
///
/// Borrows the payload rather than copying it: the session already holds the
/// bytes in its fixed reassembly arena, and a second copy per message on a
/// 4 GB download is not free.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ServerMessage<'a> {
    /// Type 1. The response to the 21-byte connect blob.
    ///
    /// **Its meaning is not known**: the message is at least 8 bytes. The first
    /// `u32` is carried through unnamed rather than discarded.
    ConnectResponse {
        /// First payload `u32`, meaning not known.
        unknown: u32,
    },

    /// Type 2. The build/manifest ids the server considers current.
    BuildFileIds {
        /// `+0x04` — the asset manifest's file id.
        manifest_id: u32,
        /// `+0x08` — the dependency table's file id. Not a "backup exe".
        depend_table_id: u32,
        /// `+0x0C` — used as `latest_exe_id` when `+0x1C` is zero.
        exe_id_fallback: u32,
        /// `+0x1C` — the latest executable's file id, or zero.
        latest_exe_id_raw: u32,
    },

    /// Type 4. "No such file." Carries nothing; the id is whatever Eden asked
    /// for.
    FileNotFound,

    /// Type 5. The size declaration that opens a transfer.
    FileInfo {
        /// `+0x04`.
        file_id: u32,
        /// `+0x08` — size after decompression.
        output_bytes: u32,
        /// `+0x0C` — bytes that will arrive on the wire.
        compressed_bytes: u32,
        /// `+0x10` — CRC32 over the *decompressed* bytes chained with the
        /// file id. Transport integrity only: the same peer supplies
        /// both the bytes and this number.
        crc: u32,
    },

    /// Type 6. `length - 4` payload bytes, appended to the transfer in flight.
    Data(&'a [u8]),

    /// Type 9. Response to the 300-second keepalive.
    PingResponse,

    /// Type 15. Acknowledges a cancel request.
    CancelResponse {
        /// `+0x04`. Must match something Eden cancelled.
        id: u32,
    },
}

impl<'a> ServerMessage<'a> {
    /// Parses a complete message body.
    ///
    /// `body` is the message *after* its header, i.e. exactly
    /// [`MessageHeader::body_len`] bytes. Reassembling a message from segments
    /// is [`super::session::FileSession`]'s job; this function never sees a
    /// partial one.
    ///
    /// # Errors
    ///
    /// - [`ProtocolError::UnknownMessageType`] — unassigned dispatch slot.
    /// - [`ProtocolError::MessageTooShort`] — below the per-type minimum.
    /// - [`ProtocolError::DeclaredSizeOutOfRange`] /
    ///   [`ProtocolError::CompressedExceedsOutput`] — a file-info message
    ///   whose sizes cannot be honoured.
    /// - [`ProtocolError::EmptyDataPayload`] — a data message with no payload.
    pub fn parse(header: MessageHeader, body: &'a [u8]) -> Result<Self, ProtocolError> {
        let kind = ServerKind::from_u8(header.kind)?;
        let required = kind.min_length();
        if header.length < required {
            return Err(ProtocolError::MessageTooShort {
                kind: header.kind,
                required,
                length: header.length,
            });
        }

        let mut c = Cursor::new(body);
        // Every read below is inside the length just checked, so a cursor
        // error here would be a defect in `min_length`, not a short message.
        // `map_err` converts it into the same "too short" answer rather than
        // panicking, so a wrong minimum degrades into a disconnect.
        let short = |_| ProtocolError::MessageTooShort {
            kind: header.kind,
            required,
            length: header.length,
        };

        Ok(match kind {
            ServerKind::ConnectResponse => Self::ConnectResponse {
                unknown: c.u32_le().map_err(short)?,
            },
            ServerKind::BuildFileIds => {
                let manifest_id = c.u32_le().map_err(short)?;
                let depend_table_id = c.u32_le().map_err(short)?;
                let exe_id_fallback = c.u32_le().map_err(short)?;
                // +0x10..+0x18 of the body is unread.
                c.skip(0x0c).map_err(short)?;
                let latest_exe_id_raw = c.u32_le().map_err(short)?;
                Self::BuildFileIds {
                    manifest_id,
                    depend_table_id,
                    exe_id_fallback,
                    latest_exe_id_raw,
                }
            }
            ServerKind::FileNotFound => Self::FileNotFound,
            ServerKind::FileInfo => {
                let file_id = c.u32_le().map_err(short)?;
                let output_bytes = c.u32_le().map_err(short)?;
                let compressed_bytes = c.u32_le().map_err(short)?;
                let crc = c.u32_le().map_err(short)?;
                check_declared("outputBytes", output_bytes)?;
                check_declared("compressedBytes", compressed_bytes)?;
                // The two sizes must also agree with each other.
                if compressed_bytes > output_bytes {
                    return Err(ProtocolError::CompressedExceedsOutput {
                        compressed: compressed_bytes,
                        output: output_bytes,
                    });
                }
                Self::FileInfo {
                    file_id,
                    output_bytes,
                    compressed_bytes,
                    crc,
                }
            }
            ServerKind::Data => {
                if body.is_empty() {
                    return Err(ProtocolError::EmptyDataPayload);
                }
                Self::Data(body)
            }
            ServerKind::PingResponse => Self::PingResponse,
            ServerKind::CancelResponse => Self::CancelResponse {
                id: c.u32_le().map_err(short)?,
            },
        })
    }
}

/// A declared size must be non-zero and within [`MAX_DECLARED_BYTES`], because
/// it is about to size an allocation.
fn check_declared(field: &'static str, value: u32) -> Result<(), ProtocolError> {
    if value == 0 || value > MAX_DECLARED_BYTES {
        return Err(ProtocolError::DeclaredSizeOutOfRange {
            field,
            value,
            max: MAX_DECLARED_BYTES,
        });
    }
    Ok(())
}

/// One entry of a file-request message: 8 bytes.
///
/// The interior is assumed from GWToolbox's `CtoFS_Request` alone, and is
/// consistent with the decompressor's delta branch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileRequestId {
    /// The asset's file id.
    pub file_id: u32,
    /// The delta base: an older **file id** of the same logical file, which
    /// the client holds, or `0` for the
    /// whole file. Non-zero only through `FileSession::request_delta`, which
    /// also takes the base's bytes.
    pub version: u32,
}

impl FileRequestId {
    /// A request for the complete file.
    #[must_use]
    pub const fn whole_file(file_id: u32) -> Self {
        Self {
            file_id,
            version: 0,
        }
    }
}

/// A file-request payload of at most [`MAX_IDS_PER_REQUEST`] ids.
///
/// The cap is a type invariant rather than a check at the encoder, so
/// [`ClientMessage::encode_into`] cannot fail and no call site has to decide
/// what to do when it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileRequestBatch<'a>(&'a [FileRequestId]);

impl<'a> FileRequestBatch<'a> {
    /// Wraps `ids`, or returns `None` if there are none or too many.
    #[must_use]
    pub const fn new(ids: &'a [FileRequestId]) -> Option<Self> {
        if ids.is_empty() || ids.len() > MAX_IDS_PER_REQUEST {
            None
        } else {
            Some(Self(ids))
        }
    }

    /// The ids in this batch.
    #[must_use]
    pub const fn ids(&self) -> &'a [FileRequestId] {
        self.0
    }
}

/// One client-to-server message. All five that retail sends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ClientMessage<'a> {
    /// Type 3. Ask for these files.
    FileRequest(FileRequestBatch<'a>),
    /// Type 7. Window credit: payload bytes received since the last one of
    /// these. A **delta, not an offset** — retail zeroes the counter
    /// immediately after sending, which is what settles GWToolbox's
    /// `data_offset` naming.
    Ack {
        /// Bytes received since the previous acknowledgement.
        bytes: u32,
    },
    /// Type 8. Keepalive, sent every 300000 ms by retail.
    Ping,
    /// Type 15. Cancel the transfer in flight.
    Cancel,
    /// Type 16. Set the transfer window; sent only when the window changes.
    SetWindow {
        /// Window size in bytes, `0x200..=0x8000`. The client chooses it,
        /// never the peer.
        bytes: u32,
    },
}

impl ClientMessage<'_> {
    /// The type byte.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::FileRequest(_) => 3,
            Self::Ack { .. } => 7,
            Self::Ping => 8,
            Self::Cancel => 0x0F,
            Self::SetWindow { .. } => 0x10,
        }
    }

    /// Total encoded length, header included. Always within
    /// [`MAX_MESSAGE_BYTES`]: [`FileRequestBatch`] caps the only variable-
    /// length variant at 16 ids, i.e. 132 bytes.
    #[must_use]
    pub const fn encoded_len(&self) -> u16 {
        match self {
            // `as u16` is exact: `len()` is 1..=16 by the type invariant.
            #[allow(clippy::cast_possible_truncation)]
            Self::FileRequest(batch) => {
                4u16.saturating_add((batch.0.len() as u16).saturating_mul(8))
            }
            Self::Ack { .. } => 8,
            Self::Ping | Self::Cancel => 4,
            Self::SetWindow { .. } => 12,
        }
    }

    /// Appends the encoded message to `out`.
    ///
    /// `batch_id` is the sender's current epoch, which the caller owns: it is
    /// bumped on a flow-control boundary, not per message.
    pub fn encode_into(&self, batch_id: u8, out: &mut Vec<u8>) {
        let header = MessageHeader {
            batch_id,
            kind: self.kind(),
            length: self.encoded_len(),
        };
        out.extend_from_slice(&header.to_bytes());
        match self {
            Self::FileRequest(batch) => {
                for id in batch.0 {
                    out.extend_from_slice(&id.file_id.to_le_bytes());
                    out.extend_from_slice(&id.version.to_le_bytes());
                }
            }
            Self::Ack { bytes } => out.extend_from_slice(&bytes.to_le_bytes()),
            Self::SetWindow { bytes } => {
                // Always 4.
                out.extend_from_slice(&4u32.to_le_bytes());
                out.extend_from_slice(&bytes.to_le_bytes());
            }
            Self::Ping | Self::Cancel => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ClientMessage, FileRequestBatch, FileRequestId, MAX_DECLARED_BYTES, MAX_MESSAGE_BYTES,
        MessageHeader, ServerKind, ServerMessage,
    };
    use crate::error::ProtocolError;

    /// Builds `{batch, kind, length}` plus `body`, and parses it the way the
    /// session would.
    fn parse(kind: u8, body: &[u8]) -> Result<ServerMessage<'_>, ProtocolError> {
        let length = u16::try_from(body.len().saturating_add(4)).expect("test message fits");
        let header =
            MessageHeader::parse([0xF1, kind, length.to_le_bytes()[0], length.to_le_bytes()[1]])?;
        ServerMessage::parse(header, body)
    }

    #[test]
    fn header_length_bounds_are_the_clients_own() {
        // `4 <= length <= 0x8004`, checked before any arithmetic.
        for bad in [0u16, 1, 2, 3, MAX_MESSAGE_BYTES + 1, u16::MAX] {
            let [lo, hi] = bad.to_le_bytes();
            assert_eq!(
                MessageHeader::parse([0xF1, 6, lo, hi]),
                Err(ProtocolError::LengthOutOfRange { length: bad })
            );
        }
        for good in [4u16, 5, 1460, 0x8003, MAX_MESSAGE_BYTES] {
            let [lo, hi] = good.to_le_bytes();
            let h = MessageHeader::parse([0xF1, 6, lo, hi]).expect("in range");
            assert_eq!(h.length, good);
            assert_eq!(h.body_len(), usize::from(good) - 4);
        }
    }

    #[test]
    fn the_nine_unassigned_dispatch_slots_are_not_messages() {
        // Slots 0, 3, 7, 8, 10..=14 are not messages, and everything above 0x0F
        // never reaches the table at all. Neither may be mistaken for a handled
        // message.
        for kind in [0u8, 3, 7, 8, 10, 11, 12, 13, 14, 0x10, 0x40, 0xFF] {
            assert_eq!(
                ServerKind::from_u8(kind),
                Err(ProtocolError::UnknownMessageType { kind }),
                "type {kind:#04x} must not parse"
            );
        }
        for kind in [1u8, 2, 4, 5, 6, 9, 15] {
            let k = ServerKind::from_u8(kind).expect("assigned slot");
            assert_eq!(k.as_u8(), kind);
        }
    }

    #[test]
    fn build_file_ids_reads_all_four_fields_at_their_fixed_offsets() {
        // 0x20 total, so 0x1c of body. Offsets +4/+8/+0x0C/+0x1C in the
        // message are 0/4/8/0x18 in the body.
        let mut body = vec![0u8; 0x1c];
        body[0..4].copy_from_slice(&0x1111_1111u32.to_le_bytes());
        body[4..8].copy_from_slice(&0x2222_2222u32.to_le_bytes());
        body[8..12].copy_from_slice(&0x3333_3333u32.to_le_bytes());
        body[0x18..0x1c].copy_from_slice(&0x4444_4444u32.to_le_bytes());

        assert_eq!(
            parse(2, &body).expect("well-formed"),
            ServerMessage::BuildFileIds {
                manifest_id: 0x1111_1111,
                depend_table_id: 0x2222_2222,
                exe_id_fallback: 0x3333_3333,
                latest_exe_id_raw: 0x4444_4444,
            }
        );

        // One byte short of 0x20 total is the minimum-length rejection.
        assert_eq!(
            parse(2, &body[..0x1b]),
            Err(ProtocolError::MessageTooShort {
                kind: 2,
                required: 0x20,
                length: 0x1f,
            })
        );
    }

    #[test]
    fn file_info_enforces_both_size_bounds_and_relates_them() {
        let info = |output: u32, compressed: u32| {
            let mut body = Vec::new();
            body.extend_from_slice(&7u32.to_le_bytes());
            body.extend_from_slice(&output.to_le_bytes());
            body.extend_from_slice(&compressed.to_le_bytes());
            body.extend_from_slice(&0xdead_beefu32.to_le_bytes());
            body
        };

        assert_eq!(
            parse(5, &info(100, 60)).expect("well-formed"),
            ServerMessage::FileInfo {
                file_id: 7,
                output_bytes: 100,
                compressed_bytes: 60,
                crc: 0xdead_beef,
            }
        );

        // Zero and over-cap, on each field independently.
        for (output, compressed, field) in [
            (0u32, 10u32, "outputBytes"),
            (MAX_DECLARED_BYTES + 1, 10, "outputBytes"),
            (10, 0, "compressedBytes"),
            (
                MAX_DECLARED_BYTES,
                MAX_DECLARED_BYTES + 1,
                "compressedBytes",
            ),
        ] {
            let err = parse(5, &info(output, compressed)).expect_err("out of range");
            let ProtocolError::DeclaredSizeOutOfRange { field: got, .. } = err else {
                panic!("wrong error: {err:?}");
            };
            assert_eq!(got, field);
        }

        // The cap itself is accepted, on both fields: `0x3f00000` is legal in
        // retail and Eden must not be gratuitously stricter.
        assert!(parse(5, &info(MAX_DECLARED_BYTES, MAX_DECLARED_BYTES)).is_ok());

        // Both sizes are individually legal; their relationship is not.
        assert_eq!(
            parse(5, &info(1000, 1001)),
            Err(ProtocolError::CompressedExceedsOutput {
                compressed: 1001,
                output: 1000,
            })
        );
    }

    #[test]
    fn a_data_message_must_carry_payload() {
        // Refused apart from the length floor: a zero-payload data message is
        // the shape a peer sends to hold a transfer open forever.
        assert_eq!(parse(6, &[]), Err(ProtocolError::EmptyDataPayload));
        assert_eq!(
            parse(6, &[0xAB]).expect("one byte"),
            ServerMessage::Data(&[0xAB])
        );
    }

    #[test]
    fn payload_free_messages_parse_at_their_minimum() {
        assert_eq!(
            parse(4, &[]).expect("not-found"),
            ServerMessage::FileNotFound
        );
        assert_eq!(parse(9, &[]).expect("ping"), ServerMessage::PingResponse);
        assert_eq!(
            parse(15, &1234u32.to_le_bytes()).expect("cancel"),
            ServerMessage::CancelResponse { id: 1234 }
        );
        assert_eq!(
            parse(1, &0xAABB_CCDDu32.to_le_bytes()).expect("connect"),
            ServerMessage::ConnectResponse {
                unknown: 0xAABB_CCDD
            }
        );
        // Both 8-byte minimums.
        for kind in [1u8, 15] {
            assert_eq!(
                parse(kind, &[0u8; 3]),
                Err(ProtocolError::MessageTooShort {
                    kind,
                    required: 8,
                    length: 7,
                })
            );
        }
    }

    #[test]
    fn client_messages_encode_to_the_lengths_the_client_builds() {
        // The client's lengths: 4 + 8N, 8, 4, 4, 12.
        let ids = [
            FileRequestId::whole_file(0x1234),
            FileRequestId::whole_file(9),
        ];
        let batch = FileRequestBatch::new(&ids).expect("two ids");
        let cases: [(ClientMessage<'_>, u16, u8); 5] = [
            (ClientMessage::FileRequest(batch), 20, 3),
            (ClientMessage::Ack { bytes: 0x4000 }, 8, 7),
            (ClientMessage::Ping, 4, 8),
            (ClientMessage::Cancel, 4, 0x0F),
            (ClientMessage::SetWindow { bytes: 0x4000 }, 12, 0x10),
        ];
        for (msg, len, kind) in cases {
            let mut out = Vec::new();
            msg.encode_into(0xF2, &mut out);
            assert_eq!(msg.encoded_len(), len);
            assert_eq!(out.len(), usize::from(len));
            assert_eq!(out[0], 0xF2, "batch epoch leads the header");
            assert_eq!(out[1], kind);
            assert_eq!(u16::from_le_bytes([out[2], out[3]]), len);
        }
    }

    #[test]
    fn a_file_request_serialises_id_then_version_per_entry() {
        let ids = [
            FileRequestId::whole_file(0x0102_0304),
            FileRequestId {
                file_id: 5,
                version: 6,
            },
        ];
        let mut out = Vec::new();
        ClientMessage::FileRequest(FileRequestBatch::new(&ids).expect("two ids"))
            .encode_into(0xF2, &mut out);
        assert_eq!(
            out,
            vec![
                0xF2, 0x03, 0x14, 0x00, // header, length 20
                0x04, 0x03, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, // id, version 0
                0x05, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, // id, version 6
            ]
        );
    }

    #[test]
    fn a_request_batch_is_capped_at_the_stack_frame_the_client_uses() {
        let many = [FileRequestId::whole_file(1); 17];
        assert!(FileRequestBatch::new(&many).is_none(), "17 ids do not fit");
        assert!(FileRequestBatch::new(&many[..16]).is_some());
        assert!(
            FileRequestBatch::new(&[]).is_none(),
            "an empty request is not a request"
        );
    }

    #[test]
    fn the_connect_blob_is_the_twenty_one_bytes_three_sources_agree_on() {
        use super::CONNECT_PAYLOAD as P;
        assert_eq!(P.len(), 0x15);
        assert_eq!(P[0], 1);
        assert_eq!(u32::from_le_bytes([P[1], P[2], P[3], P[4]]), 0);
        assert_eq!(u32::from_le_bytes([P[5], P[6], P[7], P[8]]), 0x0010_00F1);
        assert_eq!(
            u32::from_le_bytes([P[9], P[10], P[11], P[12]]),
            1,
            "the program id: the game"
        );
        assert_eq!(u32::from_le_bytes([P[13], P[14], P[15], P[16]]), 0);
        assert_eq!(u32::from_le_bytes([P[17], P[18], P[19], P[20]]), 0);
    }
}
