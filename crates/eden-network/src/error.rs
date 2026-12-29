//! The three error vocabularies this crate returns, and their stable codes.
//!
//! [`Classify`] derives the presentation triple from the variant rather than
//! storing it.
//!
//! The split is not cosmetic:
//!
//! | Enum | Means | Category |
//! |---|---|---|
//! | [`NetworkError`] | the byte pipe failed | `Network`, mostly |
//! | [`ProtocolError`] | the peer said something the protocol does not allow | `Protocol` |
//! | [`IntegrityError`] | the bytes arrived and are not usable | `Integrity` |
//!
//! They differ in what the user is told and in whether retrying the same host
//! can help.
//!
//! **The enum a variant lives in and the category it reports are still
//! different questions**, and [`NetworkError::NotConnected`] is the standing
//! proof: it has always been `Category::Protocol`. So the table above is a
//! summary, not a rule.
//!
//! **A checksum failure is `Integrity`, not `Network`,** even though it
//! arrived over a socket. The CRC is over the decompressed bytes, and this
//! crate decodes on receipt, so [`IntegrityError`] lives here; `Classify`
//! yields `Category::Integrity` for it.

use std::time::Duration;

use eden_core::error::{Category, Classify, Retry};

/// The per-server minimum retry interval: retail will not re-attempt the same
/// file server inside 9999 ms, and Eden keeps the same number.
pub const SERVER_RETRY_FLOOR: Duration = Duration::from_millis(9_999);

/// The byte pipe failed: no connection, a dead connection, or a refused send.
///
/// Every variant carries the nouns a diagnostic needs — the
/// host, the port, the byte count — as fields rather than formatted into the
/// message, so a caller can present them its own way.
///
/// **`Debug` is hand-written and `Display` names no host.** The same
/// transport now carries the auth and game links, and the game server's
/// address is `AtoC 9`'s — redacted everywhere else. A caller that
/// wants the host for the public file-service names reads the field.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum NetworkError {
    /// DNS failure, no route, connection refused, or a connect timeout.
    ///
    /// The message names no host: a server-supplied address would reach
    /// every `%error`, and the type serves the auth and game links too.
    #[error("could not connect to the server on port {port}")]
    ConnectFailed {
        /// The host that was tried. **Never rendered** by this type; a
        /// game-server host is a redacted handoff value.
        host: String,
        /// The port that was tried — 6112 unless overridden.
        port: u16,
        /// What the operating system said.
        #[source]
        source: std::io::Error,
    },

    /// The connection closed while Eden still expected bytes on it.
    #[error("the connection to the file server closed after {received} bytes")]
    ConnectionLost {
        /// Payload bytes received on this connection before it dropped. The
        /// number the user sees ("dropped after 1.2 GB") comes from here.
        received: u64,
    },

    /// Every candidate file server was tried and none accepted.
    #[error("no file server accepted a connection ({attempts} attempts)")]
    NoServerAvailable {
        /// How many connect attempts were made across the host list.
        attempts: u32,
    },

    /// A send or disconnect named a connection this transport is not holding.
    ///
    /// Always an Eden defect: a caller kept a
    /// [`ConnectionId`](crate::transport::ConnectionId) past its lifetime. It
    /// is `Protocol`, not `Network`, for that reason.
    #[error("connection {id} is not open")]
    NotConnected {
        /// The identifier that did not resolve.
        id: u64,
    },

    /// The dial policy refused the host before any name resolution
    /// ([`crate::transport::dial`]). Carries no host.
    #[error("the connection was not attempted: {}", .reason.as_str())]
    DialRefused {
        /// Which rule refused it.
        reason: crate::transport::dial::DialRefusal,
    },
}

impl std::fmt::Debug for NetworkError {
    /// Hand-written so that no rendering carries a host.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConnectFailed { port, source, .. } => f
                .debug_struct("ConnectFailed")
                .field("host", &format_args!("[redacted]"))
                .field("port", port)
                .field("source", &source.kind())
                .finish(),
            Self::ConnectionLost { received } => f
                .debug_struct("ConnectionLost")
                .field("received", received)
                .finish(),
            Self::NoServerAvailable { attempts } => f
                .debug_struct("NoServerAvailable")
                .field("attempts", attempts)
                .finish(),
            Self::NotConnected { id } => f.debug_struct("NotConnected").field("id", id).finish(),
            Self::DialRefused { reason } => f
                .debug_struct("DialRefused")
                .field("reason", reason)
                .finish(),
        }
    }
}

impl Classify for NetworkError {
    fn code(&self) -> &'static str {
        match self {
            Self::ConnectFailed { .. } => "EDEN-1101",
            // EDEN-1102 is deliberately unallocated. It was assigned to a
            // socket-write failure, which this design cannot produce: writes
            // are queued and a failed one surfaces as a disconnect. One code,
            // one cause, forever -- so it is left unused rather than reused.
            Self::ConnectionLost { .. } => "EDEN-1103",
            Self::NoServerAvailable { .. } => "EDEN-1104",
            Self::NotConnected { .. } => "EDEN-1105",
            Self::DialRefused { .. } => "EDEN-1106",
        }
    }

    fn category(&self) -> Category {
        match self {
            Self::ConnectFailed { .. }
            | Self::ConnectionLost { .. }
            | Self::NoServerAvailable { .. } => Category::Network,
            // Not the network's fault and not the user's: Eden used a stale
            // handle. `Protocol` is "Eden is broken", which this is.
            Self::NotConnected { .. } => Category::Protocol,
            // "Something about my setup": this run was not started with live
            // selected, which the user can change.
            Self::DialRefused { .. } => Category::Environment,
        }
    }

    fn retry(&self) -> Retry {
        match self {
            // One server failing says nothing about the other eleven, but a
            // retry waits at least retail's own interval.
            Self::ConnectFailed { .. } | Self::ConnectionLost { .. } => Retry::Automatic {
                after: SERVER_RETRY_FLOOR,
            },
            // Twelve hosts have already been tried. Retrying immediately is
            // how a client turns an outage into a flood; the user is better
            // served by being told. A dial refusal changes only when the
            // user restarts the run with live selected.
            Self::NoServerAvailable { .. } | Self::DialRefused { .. } => Retry::AfterUserAction,
            Self::NotConnected { .. } => Retry::Never,
        }
    }
}

/// The bytes arrived intact on the wire and are not usable.
///
/// The third vocabulary (codes `EDEN-21xx`). The discriminator that decides
/// which of the three enums a failure belongs in:
///
/// > A violation detectable from the framing and the declared sizes, **without
/// > decoding anything**, is `Protocol`. A failure that only becomes visible
/// > **once the bytes are actually decoded** is `Integrity`.
///
/// So `compressedBytes > outputBytes` stays
/// [`ProtocolError::CompressedExceedsOutput`] — Eden knows it is wrong before
/// spending a cycle on the payload — and a stream that was self-consistent
/// right up to the point where it would not decode is here.
///
/// The remedy is what makes the split matter: `Protocol` is "Eden is broken,
/// report it"; `Integrity` is "the data we got was bad, we re-fetch, nothing
/// for you to do". The honest cost: a genuine format change by
/// the game's servers would present as corruption. The signal that distinguishes
/// the two: real corruption never fails on every file, on every server, for
/// every user at once.
///
/// # Why its own enum rather than two more rows on [`NetworkError`]
///
/// Both work, and `NotConnected` proves a variant's type and category need
/// not agree, so that argument does not decide it. What decides it is that
/// this enum is `Copy + PartialEq`: [`Action`](crate::file::Action) is
/// `PartialEq` so a test can assert the exact queue a session produced, and
/// [`NetworkError`] can never be — it carries a `std::io::Error`. On
/// `NetworkError` these two variants need an intermediate `PartialEq` value
/// and a hand-written mapping to reach the queue at all. Here they do not,
/// and a type disappears.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrityError {
    /// `EDEN-2101`. The payload was accepted by the framing layer and then
    /// would not decode: the data is corrupt.
    ///
    /// **`reason` is `&'static str` from a closed set.** A decompressor's internal error text is exactly
    /// the runtime payload that check exists to keep off a user-visible
    /// surface, so it is produced by an exhaustive match over the decoder's
    /// failure kinds and never from its `Display`. The consequence is
    /// deliberate: `eden_compress::CompressError` never crosses this boundary
    /// — not in a field, not in a `#[source]`, not as a string — so
    /// `eden-store` cannot name it.
    #[error("file {file_id:#x} could not be unpacked at offset {offset}: {reason}")]
    DecompressionFailed {
        /// The asset that failed. The log's join key; never in the primary
        /// user-facing sentence (a hex number with no verb).
        file_id: u32,
        /// How many bytes had been decoded when it failed.
        ///
        /// This is what makes a decode failure diagnosable at all.
        /// **It is `0` for most failures**, because the decoder can only
        /// report a position for one of its eleven failure kinds — see
        /// `eden_compress::CompressError::output_offset`. The field is kept
        /// rather than dropped so the message never renders blank.
        offset: u32,
        /// Which decode failure, from the closed set.
        reason: &'static str,
    },

    /// `EDEN-2102`. The payload decoded and is not what the service said it
    /// would be: `crc32(crc32(0, plain), file_id_le)` did not match.

    ///
    /// **Never an authenticator**: the same
    /// peer supplies the bytes and the checksum, so this detects corruption
    /// and nothing else. It is why `eden-store` labels network-provisioned
    /// bytes `Verification::SelfAttested`.
    #[error(
        "file {file_id:#x} checksums to {actual:#010x} over {bytes} bytes, \
         not the declared {expected:#010x}"
    )]
    ChecksumMismatch {
        /// The asset that failed.
        file_id: u32,
        /// What the service declared in its file-info message.
        expected: u32,
        /// What the decoded bytes actually checksum to.
        actual: u32,
        /// How many decoded bytes were checksummed. `expected`/`actual`
        /// distinguish wrong content from wrong file; this distinguishes both
        /// from a wrong *length*.
        bytes: u32,
    },
}

impl Classify for IntegrityError {
    fn code(&self) -> &'static str {
        // `Integrity` has its own `EDEN-21xx` range: the first digit of
        // an Eden code *is* its category, so an integrity cause in the `11xx`
        // block would make the code and the category disagree in the one place
        // a support engineer reads them together.
        match self {
            Self::DecompressionFailed { .. } => "EDEN-2101",
            Self::ChecksumMismatch { .. } => "EDEN-2102",
        }
    }

    fn category(&self) -> Category {
        // The whole reason this enum exists. `Integrity` is "the data
        // we got was bad -- nothing for you to do, we re-fetch", which is the
        // remedy here and is not what either `Network` or `Protocol` tells a
        // user.
        Category::Integrity
    }

    fn retry(&self) -> Retry {
        // The retry policy asks more than this: *bounded at three attempts per file
        // id, each against a different file server*, then `AfterUserAction`
        // with the code unchanged.
        //
        // Neither half is expressible here, and that is a property of
        // `Classify` rather than an omission. `retry()` is a pure function of
        // the variant and `Retry` has no bounded
        // form, so an attempt count would have to be a field -- which the code
        // table fixes and does not include. Server rotation is further out of
        // reach: the session is sans-IO and holds no host list.
        //
        // So what is expressed here is the classification, and the bound is
        // the driver's obligation: see `crate::file::MAX_INTEGRITY_ATTEMPTS`.
        Retry::Automatic {
            after: SERVER_RETRY_FLOOR,
        }
    }
}

/// Renders [`ProtocolError::FileNotFound`] without naming an id it does not
/// have. A message that reads "the file service has no file 0x0" for an
/// unattributable absence would be a false statement in the log, which is the
/// same defect one level down from the attribution itself.
fn absent_file(file_id: Option<u32>) -> String {
    match file_id {
        Some(id) => format!("the file service has no file {id:#x}"),
        None => "the file service refused one of the requests Eden had \
                 outstanding, and the message names no id"
            .to_owned(),
    }
}

/// The peer sent something the file protocol does not allow.
///
/// Every one of these ends the connection. That is retail's behaviour — there
/// is no partial-failure path, every protocol error is a disconnect — and it is
/// kept deliberately, because it removes a class of desync bug. Eden reports
/// each bound as an error.
///
/// The variants are, one for one, the attacker-controlled fields of the file
/// service.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProtocolError {
    /// The 16-bit length field is outside `4..=0x8004`.
    #[error("message length {length} is outside 4..=32772")]
    LengthOutOfRange {
        /// The length the header declared.
        length: u16,
    },

    /// The type byte is `>= 0x10`, or names one of the slots that are not
    /// messages (0, 3, 7, 8, 10..=14).
    #[error("message type {kind:#04x} is not a message this protocol defines")]
    UnknownMessageType {
        /// The type byte, verbatim.
        kind: u8,
    },

    /// The batch byte is neither the current epoch nor the next one.
    #[error("batch id {found:#04x} is neither {expected:#04x} nor its successor")]
    BatchOutOfSequence {
        /// The batch byte the peer sent.
        found: u8,
        /// The epoch Eden is in.
        expected: u8,
    },

    /// The message is shorter than its type's fixed minimum.
    #[error("a type {kind:#04x} message needs {required} bytes, got {length}")]
    MessageTooShort {
        /// The message type.
        kind: u8,
        /// The client's minimum for it, header included.
        required: u16,
        /// What the header declared.
        length: u16,
    },

    /// A declared size is zero, or at or above `0x3f00001`.
    #[error("declared {field} of {value} is outside 1..={max}")]
    DeclaredSizeOutOfRange {
        /// Which of the two sizes: `outputBytes` or `compressedBytes`.
        field: &'static str,
        /// The value the server declared.
        value: u32,
        /// The inclusive cap Eden enforces.
        max: u32,
    },

    /// `compressedBytes > outputBytes`: an ordinary recoverable error.
    #[error("declared compressed size {compressed} exceeds decompressed size {output}")]
    CompressedExceedsOutput {
        /// `compressedBytes` from the file-info message.
        compressed: u32,
        /// `outputBytes` from the same message.
        output: u32,
    },

    /// A file-info message for an id Eden never asked for.
    #[error("unsolicited file info for {file_id:#x}")]
    UnsolicitedFile {
        /// The id the server declared.
        file_id: u32,
    },

    /// A second file-info message arrived mid-transfer.
    #[error("file info for {file_id:#x} arrived while {in_flight:#x} was still transferring")]
    TransferAlreadyInProgress {
        /// The id the new message declared.
        file_id: u32,
        /// The id already being received.
        in_flight: u32,
    },

    /// Payload arrived with no file-info message to size it.
    #[error("file data arrived with no transfer in progress")]
    DataWithoutInfo,

    /// The payload would take the transfer past its declared size.
    #[error("{extra} more payload bytes would exceed the declared {declared}")]
    PayloadExceedsDeclared {
        /// Bytes this message would add.
        extra: u32,
        /// `compressedBytes` for the transfer in flight.
        declared: u32,
    },

    /// A data message with a zero-length payload. Retail rejects it; so does
    /// Eden, because it is the shape a stall-forever peer sends.
    #[error("file data message carried no payload")]
    EmptyDataPayload,

    /// The server answered a request with "no such file".
    ///
    /// Retail disconnects on this, and so does Eden — but it must **not**
    /// re-request the same id, which is what turns one hostile answer into a
    /// reconnect loop. Hence [`Retry::Never`].
    ///
    /// **The id is `None` unless exactly one request was outstanding.** The
    /// type-4 message carries no payload at all — see
    /// [`FileSession`](crate::file::FileSession)'s type-4 arm.
    #[error("{}", absent_file(*.file_id))]
    FileNotFound {
        /// The absent id, when the session could know it: exactly one request
        /// was outstanding. `None` when zero or more than one were, because
        /// the type-4 message itself carries no id and nothing else identifies
        /// it.
        file_id: Option<u32>,
    },

    /// A well-formed message that cannot occur in the state Eden is in — a
    /// second connect response, a cancel response with nothing cancelled.
    #[error("a type {kind:#04x} message is not valid while {state}")]
    UnexpectedMessage {
        /// The message type.
        kind: u8,
        /// The session state that rejected it.
        state: &'static str,
    },
}

impl Classify for ProtocolError {
    fn code(&self) -> &'static str {
        match self {
            Self::LengthOutOfRange { .. } => "EDEN-6101",
            Self::UnknownMessageType { .. } => "EDEN-6102",
            Self::BatchOutOfSequence { .. } => "EDEN-6103",
            Self::MessageTooShort { .. } => "EDEN-6104",
            Self::DeclaredSizeOutOfRange { .. } => "EDEN-6105",
            Self::CompressedExceedsOutput { .. } => "EDEN-6106",
            Self::UnsolicitedFile { .. } => "EDEN-6107",
            Self::TransferAlreadyInProgress { .. } => "EDEN-6108",
            Self::DataWithoutInfo => "EDEN-6109",
            Self::PayloadExceedsDeclared { .. } => "EDEN-6110",
            Self::EmptyDataPayload => "EDEN-6111",
            Self::FileNotFound { .. } => "EDEN-6112",
            Self::UnexpectedMessage { .. } => "EDEN-6113",
        }
    }

    fn category(&self) -> Category {
        // All thirteen. `Protocol` is the "Eden is broken" bucket, and it
        // is the right one even when the peer is at fault: there is nothing
        // for the user to do about it and it must never be presented as
        // something they caused.
        Category::Protocol
    }

    fn retry(&self) -> Retry {
        match self {
            // A different server may behave. The floor is retail's own, and
            // the backoff is mandatory rather than polite: a hostile server
            // can otherwise drive a reconnect loop with a single answer.
            Self::LengthOutOfRange { .. }
            | Self::UnknownMessageType { .. }
            | Self::BatchOutOfSequence { .. }
            | Self::MessageTooShort { .. }
            | Self::DeclaredSizeOutOfRange { .. }
            | Self::CompressedExceedsOutput { .. }
            | Self::UnsolicitedFile { .. }
            | Self::TransferAlreadyInProgress { .. }
            | Self::DataWithoutInfo
            | Self::PayloadExceedsDeclared { .. }
            | Self::EmptyDataPayload
            | Self::UnexpectedMessage { .. } => Retry::Automatic {
                after: SERVER_RETRY_FLOOR,
            },
            // Never in a loop.
            Self::FileNotFound { .. } => Retry::Never,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NetworkError, ProtocolError};
    use eden_core::error::{Category, Classify, Retry};

    /// A connect failure on the game link carries `AtoC 9`'s address.
    /// No rendering may show the host, in text or in either integer form of
    /// its quad, and none may say "file server" for a link that is not one.
    #[test]
    fn a_connect_failure_renders_no_host_and_names_no_file_server() {
        let err = NetworkError::ConnectFailed {
            host: "203.0.113.77".to_owned(),
            port: 6112,
            source: std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
        };
        for rendered in [err.to_string(), format!("{err:?}"), format!("{err:#?}")] {
            let lower = rendered.to_lowercase();
            for leak in ["203", "113", "77", "cb", "4d", "0xcb00714d", "3405803853"] {
                assert!(!lower.contains(leak), "{leak}: {rendered}");
            }
            assert!(!lower.contains("file server"), "{rendered}");
        }
        assert!(err.to_string().contains("6112"));
    }

    #[test]
    fn a_dial_refusal_is_its_own_code_and_waits_for_the_user() {
        let err = NetworkError::DialRefused {
            reason: crate::transport::dial::DialRefusal::NotLoopback,
        };
        assert_eq!(err.code(), "EDEN-1106");
        assert_eq!(err.category(), Category::Environment);
        assert_eq!(err.retry(), Retry::AfterUserAction);
    }

    #[test]
    fn every_protocol_code_is_distinct() {
        // One code, one cause. A copy-pasted arm in
        // `code()` is how that rule gets broken, and it is invisible by eye
        // once the match is thirteen arms long.
        let all = [
            ProtocolError::LengthOutOfRange { length: 0 },
            ProtocolError::UnknownMessageType { kind: 3 },
            ProtocolError::BatchOutOfSequence {
                found: 0,
                expected: 0xF1,
            },
            ProtocolError::MessageTooShort {
                kind: 5,
                required: 0x14,
                length: 4,
            },
            ProtocolError::DeclaredSizeOutOfRange {
                field: "outputBytes",
                value: 0,
                max: 1,
            },
            ProtocolError::CompressedExceedsOutput {
                compressed: 2,
                output: 1,
            },
            ProtocolError::UnsolicitedFile { file_id: 1 },
            ProtocolError::TransferAlreadyInProgress {
                file_id: 1,
                in_flight: 2,
            },
            ProtocolError::DataWithoutInfo,
            ProtocolError::PayloadExceedsDeclared {
                extra: 1,
                declared: 1,
            },
            ProtocolError::EmptyDataPayload,
            ProtocolError::FileNotFound { file_id: Some(1) },
            ProtocolError::UnexpectedMessage {
                kind: 1,
                state: "idle",
            },
        ];

        let mut codes: Vec<&str> = all.iter().map(Classify::code).collect();
        codes.sort_unstable();
        let count = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), count, "two variants share a code");

        for e in &all {
            assert_eq!(e.category(), Category::Protocol);
        }
    }

    #[test]
    fn file_not_found_is_never_retried() {
        // A server can answer any id with type 4, and a client that retries it
        // has been handed a reconnect loop. It holds whether or not the absence
        // could be attributed.
        assert_eq!(
            ProtocolError::FileNotFound {
                file_id: Some(0x1234)
            }
            .retry(),
            Retry::Never
        );
        assert_eq!(
            ProtocolError::FileNotFound { file_id: None }.retry(),
            Retry::Never
        );
    }

    #[test]
    fn an_unattributed_absence_does_not_name_a_file_id() {
        // When the session cannot know which id failed, the message names
        // none: `0` is a file id. A log line is a claim like any other.
        let unattributed = ProtocolError::FileNotFound { file_id: None }.to_string();
        assert!(
            !unattributed.contains("0x"),
            "an unattributed absence named an id: {unattributed}"
        );
        assert_eq!(
            ProtocolError::FileNotFound {
                file_id: Some(0xABC)
            }
            .to_string(),
            "the file service has no file 0xabc"
        );
    }

    #[test]
    fn a_stale_connection_handle_is_an_eden_defect_not_a_network_failure() {
        let err = NetworkError::NotConnected { id: 7 };
        assert_eq!(err.category(), Category::Protocol);
        assert_eq!(err.retry(), Retry::Never);
        assert_eq!(err.code(), "EDEN-1105");
    }
}
