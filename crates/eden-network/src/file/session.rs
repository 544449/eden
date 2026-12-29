//! The file-service protocol as a state machine: bytes in, actions out.
//!
//! The framing layer is a state machine, not a parser, so that "data without info"
//! and "info during transfer" are refused by construction rather than by a check
//! someone can forget.
//!
//! # No IO, and no clock
//!
//! [`FileSession`] never touches a socket and never reads the time. It is fed
//! [`SocketNotify`](crate::transport::SocketNotify)-shaped events and emits
//! [`Action`]s for a driver to perform. That is what makes the framing loop
//! reachable from a test with no server, and what lets a recorded byte stream
//! be replayed through it.
//!
//! Retail's two timers (a 300 s keepalive, and a silence deadline of 360 s
//! idle / 30 s mid-download) are therefore **the driver's** job. The
//! session offers [`FileSession::ping`] and nothing more.
//!
//! # The parser questions, for the reassembly layer
//!
//! 1. **Minimum valid input.** One byte. Every prefix of a header is buffered
//!    until four have arrived; nothing is parsed before that.
//! 2. **Maximum allocation.** Two, both bounded before the fact. The
//!    reassembly arena is a fixed `0x8004` bytes allocated once at
//!    construction, and the transfer staging buffer is at most
//!    [`MAX_DECLARED_BYTES`](crate::file::wire::MAX_DECLARED_BYTES)
//!    (63 MiB), reserved only after the declared size has been range-checked.
//!    A lying `hdr.length` cannot induce an allocation at all.
//! 3. **Truncation.** A message split across any number of segments — including
//!    a split *inside* the 4-byte header — is reassembled. A connection that
//!    dies mid-message drops the partial bytes with the transfer.
//! 4. **Unknown version.** No version field; an unknown type byte is an error
//!    and a disconnect, never a table index.
//! 5. **Invalid offset.** No input-derived offsets exist in this protocol. The
//!    one input-derived *length* (`hdr.length`) is range-checked in
//!    [`MessageHeader::parse`] before it is used for anything.
//!
//! # Deviations from retail, each deliberate
//!
//! - **One transfer at a time, but many outstanding requests.** Retail keeps
//!   one transfer in flight, which is *why* a second file-info message has to
//!   be a disconnect. Eden keeps that limit on purpose: the server serialises
//!   transfers anyway, and one staging buffer is one bounded allocation instead
//!   of N.
//! - **The connect blob is sent by the session, not the transport.** Eden's
//!   [`FileTransport`](crate::transport::FileTransport) has no parameter for
//!   it, because a connect payload is protocol, not byte movement.
//! - **A repeated `BuildFileIds` is accepted, not refused**, as retail accepts
//!   it. Inventing strictness the client does not have is how a client breaks
//!   against a live service.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::error::{IntegrityError, ProtocolError};
use crate::file::wire::{
    CONNECT_PAYLOAD, ClientMessage, EPOCH_FAST_MS, FAST_EPOCHS_TO_GROW, FileRequestBatch,
    FileRequestId, HEADER_BYTES, INITIAL_BATCH_ID, INITIAL_WINDOW_BYTES, MAX_IDS_IN_FLIGHT,
    MAX_IDS_PER_REQUEST, MAX_MESSAGE_BYTES, MAX_WINDOW_BYTES, MIN_WINDOW_BYTES, MessageHeader,
    REFILL_AT_IN_FLIGHT, SLOW_EPOCHS_TO_SHRINK, ServerMessage,
};

/// The fixed reassembly arena: one message of the largest size.
const ARENA_BYTES: usize = MAX_MESSAGE_BYTES as usize;

/// A delta base: an older file id of the same file, and its bytes
/// ([`FileSession::request_versions`]).
pub type DeltaBase = (u32, Arc<[u8]>);

/// What the session needs a driver to do next.
///
/// Deliberately not a callback: a queue of plain values is what makes a test
/// able to assert on the exact bytes Eden would have put on the wire.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Action {
    /// Write these bytes to the socket, in order.
    Send(Vec<u8>),
    /// Close the connection. Emitted on every protocol violation, because
    /// retail has no partial-failure path and neither does Eden.
    Disconnect,
    /// The server announced its current build ids. Until this arrives,
    /// requests are queued rather than sent.
    ServerIds {
        /// The asset manifest's file id.
        manifest_id: u32,
        /// The executable id the client should consider current, with `+0x1C`
        /// falling back to `+0x0C` exactly as retail does.
        latest_exe_id: u32,
        /// The dependency table's file id (`+0x08`). **Not a backup
        /// executable**.
        depend_table_id: u32,
    },
    /// A transfer opened: the server declared its sizes.
    TransferStarted {
        /// The asset.
        file_id: u32,
        /// Bytes that will arrive on the wire.
        compressed_bytes: u32,
        /// Size after decompression, per the server.
        output_bytes: u32,
    },
    /// A transfer finished, decoded and checksummed.
    TransferComplete(CompletedTransfer),
    /// A transfer arrived intact on the wire and was still unusable: it did
    /// not decode, or it decoded to bytes the service did not checksum.
    ///
    /// **Not a disconnect.** The buffer is dropped and the file can be asked
    /// again: it is deliberately not fatal — every *protocol* violation ends the
    /// connection, but this is not one. The session stays usable and the
    /// driver decides whether to ask again; nothing here retries on its own,
    /// because a hostile server would otherwise be handed a free loop.
    /// See [`MAX_INTEGRITY_ATTEMPTS`] for the bound the driver owes.
    ///
    /// Carries the `Integrity` vocabulary directly: [`IntegrityError`],
    /// `EDEN-2101` / `EDEN-2102`.
    TransferFailed(IntegrityError),
}

/// Retry attempts a driver may make for one file id before giving up.
///
/// *Bounded at three attempts per file id, not open-ended*, because a server that answers one id
/// with garbage otherwise hands the client a spin.
///
/// **The bound is the driver's to enforce, and so is the rotation.** Each attempt
/// should also prefer a *different* file server, but this session is sans-IO: it
/// holds no host list and no attempt counter, and
/// [`Classify::retry`](eden_core::error::Classify::retry) is a pure function of the
/// error variant with nowhere to put one. The constant lives here so the driver and
/// the diagnostics agree on the number.
pub const MAX_INTEGRITY_ATTEMPTS: u32 = 3;

/// A finished transfer: decoded, checksummed, and carrying both forms.
///
/// Nothing here is archive-shaped, and that is the rule that the network
/// never sees storage internals doing its job: what comes out is
/// `(file_id, bytes, declared length, crc)` and the storage layer decides what
/// that means.
///
/// **Both forms are carried, deliberately.** `plain` is the seam `eden-store`
/// consumes (it never holds a compressed blob and has
/// no `eden-compress` edge). `compressed` is kept as a design
/// property rather than an accident: the bootstrap path writes compressed
/// bytes straight through and never compresses anything. Dropping it would
/// delete the ability to save a blob as it came.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CompletedTransfer {
    /// The asset this is.
    pub file_id: u32,
    /// The decoded payload, exactly `output_bytes` long and already checked
    /// against `crc`. A `CompletedTransfer` is never constructed for bytes
    /// that failed either check.
    pub plain: Vec<u8>,
    /// The bytes as they arrived, still in the archive's own Huffman+LZ
    /// representation, for the bootstrap write-through path.
    pub compressed: Vec<u8>,
    /// What the server said these decompress to. `plain.len()` equals it.
    pub output_bytes: u32,
    /// CRC32 over the decompressed bytes, chained with the file id.
    /// **Verified** before this value is handed up — and never an
    /// authenticator: the same peer supplied the bytes and the checksum.
    pub crc: u32,
}

/// Decodes a finished transfer and checks it against the service's checksum.
///
/// **Step 1 — bounding `output_bytes` — already happened**, in `wire`, at
/// message parse rather than here: `check_declared` rejects any declared size
/// outside `1..=MAX_DECLARED_BYTES` (`0x3f00000`, retail's own cap), and
/// `compressed_bytes > output_bytes` is refused there too. Both run before a
/// byte is allocated, which is earlier than this function and is where the
/// bound belongs. Two consequences worth stating: the buffer below is sized
/// from a value already checked against the protocol's ceiling, and
/// `CompressError::CompressedLongerThanOutput` is **unreachable from this
/// path**, because `wire` turns that shape into
/// `ProtocolError::CompressedExceedsOutput` first.
fn finish(t: Transfer) -> Action {
    // The second and last input-sized allocation in the subsystem, and like
    // the first it happens only after `wire` has bounded the number.
    let mut plain = vec![0u8; t.output_bytes as usize];

    if let Err(e) = eden_compress::decompress_into(&t.buf, &mut plain, t.base.as_deref()) {
        // `reason` comes from the decoder's closed label set, never from its
        // `Display`. The full error is logged here — the
        // layer that holds the context — and does not cross the boundary in
        // any form, so `eden-store` can never name a `CompressError`.
        tracing::warn!(
            file_id = t.file_id,
            compressed_bytes = t.buf.len(),
            output_bytes = t.output_bytes,
            error = %e,
            "file payload did not decode"
        );
        return Action::TransferFailed(IntegrityError::DecompressionFailed {
            file_id: t.file_id,
            offset: e.output_offset().unwrap_or(0),
            reason: e.reason(),
        });
    }

    let actual = file_crc(&plain, t.file_id);
    if actual != t.crc {
        // No log line here: `ChecksumMismatch` below carries
        // `file_id`, `expected` and `actual` -- every field a `warn!` would
        // have -- plus `bytes`. Contrast the decode failure above, which logs
        // `error = %e` precisely because that detail may not cross.
        return Action::TransferFailed(IntegrityError::ChecksumMismatch {
            file_id: t.file_id,
            expected: t.crc,
            actual,
            bytes: t.output_bytes,
        });
    }

    Action::TransferComplete(CompletedTransfer {
        file_id: t.file_id,
        plain,
        compressed: t.buf,
        output_bytes: t.output_bytes,
        crc: t.crc,
    })
}

/// The service's checksum of a file: CRC-32 (IEEE/zlib) over the decompressed
/// bytes and then the file id.
fn file_crc(plain: &[u8], file_id: u32) -> u32 {
    let mut crc = crc32fast::Hasher::new();
    crc.update(plain);
    crc.update(&file_id.to_le_bytes());
    crc.finalize()
}

/// How far the transfer in flight has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TransferProgress {
    /// The asset being received.
    pub file_id: u32,
    /// Compressed bytes received so far.
    pub received: u32,
    /// Compressed bytes expected in total.
    pub compressed_bytes: u32,
}

/// Where the session is in the connection lifecycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum State {
    /// No connection yet, or the last one closed.
    Disconnected,
    /// Connected; the 21-byte blob has been emitted and the server has not yet
    /// announced its build ids.
    Handshaking,
    /// Ready to request files.
    Ready,
    /// A protocol violation ended this session. It is not reusable.
    Failed,
}

impl State {
    const fn name(self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Handshaking => "handshaking",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

/// Buffers whole messages out of an arbitrarily-segmented byte stream.
///
/// Separate from [`FileSession`] for a borrow-checker reason worth stating: it
/// lets a completed message borrow the arena while the session mutates its own
/// state to handle it, with no copy in between.
#[derive(Debug)]
struct Reassembler {
    /// A boxed slice rather than a boxed array: `Box::new([0; 0x8004])` builds
    /// the 32 KiB array on the stack first, which is what
    /// `clippy::large_stack_arrays` is for.
    arena: Box<[u8]>,
    filled: usize,
    header: Option<MessageHeader>,
}

impl Reassembler {
    fn new() -> Self {
        Self {
            arena: vec![0u8; ARENA_BYTES].into_boxed_slice(),
            filled: 0,
            header: None,
        }
    }

    fn reset(&mut self) {
        self.filled = 0;
        self.header = None;
    }

    /// Consumes from `input` until one complete message is buffered, or the
    /// input runs out.
    ///
    /// Returns the message's header and body — the body borrowed straight out
    /// of the arena, which is the only copy of it Eden ever makes.
    fn next<'s>(
        &'s mut self,
        input: &mut &[u8],
    ) -> Result<Option<(MessageHeader, &'s [u8])>, ProtocolError> {
        while !input.is_empty() {
            // Before the header is parsed the target is the header itself;
            // after, it is the whole message. `length` is 4..=0x8004 by
            // `MessageHeader::parse`, so `target <= ARENA_BYTES` always.
            let target = match self.header {
                None => HEADER_BYTES,
                Some(h) => h.length as usize,
            };
            let take = target.saturating_sub(self.filled).min(input.len());
            let (chunk, rest) = input.split_at(take);
            // Both splits are in range: `filled < target <= ARENA_BYTES` and
            // `take <= target - filled`.
            let (_, tail) = self.arena.split_at_mut(self.filled);
            let (dst, _) = tail.split_at_mut(take);
            dst.copy_from_slice(chunk);
            self.filled = self.filled.saturating_add(take);
            *input = rest;

            if self.filled < target {
                continue;
            }

            if self.header.is_none() {
                let (head, _) = self.arena.split_at(HEADER_BYTES);
                let mut bytes = [0u8; HEADER_BYTES];
                bytes.copy_from_slice(head);
                let header = MessageHeader::parse(bytes)?;
                self.header = Some(header);
                if header.body_len() > 0 {
                    continue;
                }
            }

            // Unreachable as `None`: set immediately above, or on an
            // earlier call for a message still being filled.
            let Some(header) = self.header else { continue };
            let (_, body) = self.arena.split_at(HEADER_BYTES);
            let (body, _) = body.split_at(header.body_len());
            return Ok(Some((header, body)));
        }
        Ok(None)
    }
}

/// The transfer in flight.
#[derive(Debug)]
struct Transfer {
    file_id: u32,
    output_bytes: u32,
    compressed_bytes: u32,
    crc: u32,
    buf: Vec<u8>,
    /// The delta base this id was requested against, pinned until the
    /// transfer ends.
    base: Option<Arc<[u8]>>,
}

/// Everything about the protocol except the bytes waiting to become a message.
///
/// Split from the reassembly arena so that a completed message can stay
/// borrowed out of the arena while this half is mutated to handle it — two
/// disjoint fields of [`FileSession`], with no copy between them. That is a
/// borrow-checker consequence with a real payoff: the payload of a 32 KiB data
/// message is copied exactly once on its way from the socket into the transfer
/// buffer.
#[derive(Debug)]
struct Protocol {
    state: State,
    /// Epoch on messages Eden sends. Starts at `0xF1` and is bumped on a
    /// flow-control boundary.
    send_batch: u8,
    /// Epoch Eden expects to receive. Same start; the server may advance it by
    /// exactly one.
    recv_batch: u8,
    /// The current window: the acknowledgement threshold, adapted per epoch.
    window_bytes: u32,
    /// The window last told to the server. A window message goes out only
    /// when `window_bytes` moves away from it.
    announced_window: u32,
    /// GWToolbox's Download Speed: the window held at [`MAX_WINDOW_BYTES`]
    /// ([`FileSession::with_max_window`]). Off is the client.
    max_window: bool,
    /// When the send epoch last advanced; an epoch's round trip is measured
    /// from here to the server's next epoch.
    epoch_sent_at: Option<Instant>,
    /// Fast and slow round trips in a row.
    fast_epochs: u32,
    slow_epochs: u32,
    /// Test clock; `None` reads the real one.
    #[cfg(test)]
    test_now: Option<Instant>,
    bytes_since_ack: u32,
    /// Requested but not yet on the wire — because the handshake has not
    /// finished, or because the in-flight cap is reached.
    ///
    /// Carries the whole [`FileRequestId`], not a bare id, so a **delta base**
    /// survives the queue. Dedup and `outstanding` still key on `file_id`
    /// alone: the server echoes the id and nothing else, so an id is the only
    /// thing an answer can be paired by.
    queued: VecDeque<FileRequestId>,
    /// The base bytes of every queued or outstanding delta request, by file
    /// id. A non-zero version is never sent without one here.
    bases: BTreeMap<u32, Arc<[u8]>>,
    /// On the wire, awaiting a file-info message.
    outstanding: VecDeque<u32>,
    transfer: Option<Transfer>,
    cancel_in_flight: bool,
    received_total: u64,
    actions: VecDeque<Action>,
}

/// The file-service protocol, driven by socket events.
///
/// See the module docs for what it is and is not responsible for.
#[derive(Debug)]
pub struct FileSession {
    rx: Reassembler,
    proto: Protocol,
}

impl Default for FileSession {
    fn default() -> Self {
        Self::new()
    }
}

impl FileSession {
    /// A session with nothing connected yet.
    ///
    /// Allocates the fixed `0x8004`-byte reassembly arena once, here, and
    /// never again.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rx: Reassembler::new(),
            proto: Protocol {
                state: State::Disconnected,
                send_batch: INITIAL_BATCH_ID,
                recv_batch: INITIAL_BATCH_ID,
                window_bytes: INITIAL_WINDOW_BYTES,
                announced_window: INITIAL_WINDOW_BYTES,
                max_window: false,
                epoch_sent_at: None,
                fast_epochs: 0,
                slow_epochs: 0,
                #[cfg(test)]
                test_now: None,
                bytes_since_ack: 0,
                queued: VecDeque::new(),
                bases: BTreeMap::new(),
                outstanding: VecDeque::new(),
                transfer: None,
                cancel_in_flight: false,
                received_total: 0,
                actions: VecDeque::new(),
            },
        }
    }

    /// GWToolbox's Download Speed module (`DownloadSpeedModule`): with `on`,
    /// every connection starts at the largest window ([`MAX_WINDOW_BYTES`],
    /// 32 KiB) and each adaptation lands on it again, so it never shrinks.
    /// The announced window still starts at the initial one, so the larger
    /// window is announced when the session becomes ready. Off (the
    /// default) is the client.
    #[must_use]
    pub fn with_max_window(mut self, on: bool) -> Self {
        self.proto.max_window = on;
        self.proto.window_bytes = self.proto.start_window();
        self
    }

    /// Where the session is in the lifecycle.
    #[must_use]
    pub const fn state(&self) -> State {
        self.proto.state
    }

    /// Payload bytes received on this session, across all transfers.
    #[must_use]
    pub const fn received_total(&self) -> u64 {
        self.proto.received_total
    }

    /// How far the transfer in flight has got, if there is one.
    #[must_use]
    pub fn progress(&self) -> Option<TransferProgress> {
        self.proto.transfer.as_ref().map(|t| TransferProgress {
            file_id: t.file_id,
            // `buf.len() <= compressed_bytes <= MAX_DECLARED_BYTES`, so this
            // conversion cannot truncate.
            received: u32::try_from(t.buf.len()).unwrap_or(u32::MAX),
            compressed_bytes: t.compressed_bytes,
        })
    }

    /// Whether every requested file has been delivered.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.proto.transfer.is_none()
            && self.proto.queued.is_empty()
            && self.proto.outstanding.is_empty()
    }

    /// The next thing the driver should do, or `None`.
    pub fn next_action(&mut self) -> Option<Action> {
        self.proto.actions.pop_front()
    }

    /// Socket notify 1: the socket is up.
    ///
    /// Emits the 21-byte connect blob. Eden sends it here because it is
    /// protocol, not transport.
    pub fn on_connected(&mut self) {
        self.rx.reset();
        let p = &mut self.proto;
        p.state = State::Handshaking;
        p.send_batch = INITIAL_BATCH_ID;
        p.recv_batch = INITIAL_BATCH_ID;
        p.bytes_since_ack = 0;
        // Every connection starts at the initial window, already announced,
        // with the round-trip counts cleared ([`Self::with_max_window`]: the
        // largest window, announced on becoming ready).
        p.window_bytes = p.start_window();
        p.announced_window = INITIAL_WINDOW_BYTES;
        p.fast_epochs = 0;
        p.slow_epochs = 0;
        p.actions.push_back(Action::Send(CONNECT_PAYLOAD.to_vec()));
    }

    /// Pins the session's clock, for tests of the window adaptation.
    #[cfg(test)]
    fn set_test_now(&mut self, now: Instant) {
        self.proto.test_now = Some(now);
    }

    /// Socket notify 0 or 2: the socket failed to open, or closed.
    ///
    /// Any partial transfer is discarded — the staging buffer is freed — and
    /// its file and any ids still outstanding go back on the queue so a
    /// reconnect re-requests them.
    pub fn on_disconnected(&mut self) {
        self.rx.reset();
        let p = &mut self.proto;
        if p.state != State::Failed {
            p.state = State::Disconnected;
        }
        p.cancel_in_flight = false;
        while let Some(id) = p.outstanding.pop_back() {
            // Re-queued as a whole-file request. A delta base does not survive
            // a reconnect here, and that is the safe direction: the base was
            // valid for the connection that dropped, and re-asking for the
            // whole file is exactly the failure path a bad delta takes.
            p.bases.remove(&id);
            p.queued.push_front(FileRequestId::whole_file(id));
        }
        // The file in flight was asked for before anything still outstanding,
        // so it goes back first, whole: its delta base went into the transfer
        // and is dropped with it.
        if let Some(t) = p.transfer.take() {
            p.queued.push_front(FileRequestId::whole_file(t.file_id));
        }
    }

    /// Socket notify 4: bytes arrived.
    ///
    /// The slice is borrowed: the transport hands over a view of its own buffer
    /// and never allocates per message.
    ///
    /// # Errors
    ///
    /// Any [`ProtocolError`]. The session moves to [`State::Failed`] and emits
    /// [`Action::Disconnect`]; it is not reusable afterwards. Retail's rule,
    /// kept: every protocol error is a disconnect, never a skip.
    pub fn on_data(&mut self, bytes: &[u8]) -> Result<(), ProtocolError> {
        let mut input = bytes;
        loop {
            // `rx` and `proto` are separate fields, so the message stays
            // borrowed from the arena while `handle` mutates the protocol
            // state.
            let step = match self.rx.next(&mut input) {
                Ok(Some((header, body))) => match ServerMessage::parse(header, body) {
                    Ok(msg) => self.proto.handle(header, msg),
                    Err(e) => Err(self.proto.fail(e)),
                },
                Ok(None) => break,
                Err(e) => Err(self.proto.fail(e)),
            };
            self.rx.reset();
            step?;
        }
        Ok(())
    }

    /// Queues `ids` for request, sending immediately if the handshake is done.
    ///
    /// Duplicates already queued or outstanding are dropped: a file-info
    /// message can only be matched to one request, and asking twice would make
    /// the second answer look unsolicited.
    pub fn request_files(&mut self, ids: &[u32]) {
        let requests: Vec<FileRequestId> =
            ids.iter().copied().map(FileRequestId::whole_file).collect();
        self.proto.request_files(&requests);
    }

    /// [`Self::request_files`], where an id may come with a **delta base**:
    /// `(file_id, Some((base_id, base)))` asks `file_id` at version `base_id`,
    /// an older file id of the same file whose bytes are `base` (the base
    /// travels down with the request). `None`, or a `base_id` of `0`, asks the whole file.
    ///
    /// The base is pinned until the transfer ends and handed to the decoder
    /// then. A version is never sent without its base, so "the requested base
    /// is absent" cannot arise. A failed delta is an [`Action::TransferFailed`]
    /// like any other; asking again whole is the driver's version-0 fallback.
    pub fn request_versions(&mut self, requests: Vec<(u32, Option<DeltaBase>)>) {
        let mut ids = Vec::with_capacity(requests.len());
        for (file_id, delta) in requests {
            let mut request = FileRequestId::whole_file(file_id);
            // Pinned before the request can be flushed, and only for an id
            // not already asked for: a duplicate is dropped by `request_files`.
            if let Some((base_id, base)) = delta
                && base_id != 0
                && !self.proto.is_requested(file_id)
            {
                self.proto.bases.insert(file_id, base);
                request.version = base_id;
            }
            ids.push(request);
        }
        self.proto.request_files(&ids);
    }

    /// Asks the server to stop sending (type 15).
    pub fn cancel(&mut self) {
        self.proto.cancel();
    }

    /// Sends the keepalive. Retail's timer fires every 300000 ms (type 8);
    /// owning that clock is the driver's job.
    pub fn ping(&mut self) {
        self.proto.ping();
    }
}

impl Protocol {
    /// Whether `id` is queued, on the wire or arriving.
    fn is_requested(&self, id: u32) -> bool {
        self.queued.iter().any(|q| q.file_id == id)
            || self.outstanding.contains(&id)
            || self.transfer.as_ref().is_some_and(|t| t.file_id == id)
    }

    fn request_files(&mut self, requests: &[FileRequestId]) {
        for &request in requests {
            if self.is_requested(request.file_id) {
                continue;
            }
            self.queued.push_back(request);
        }
        if self.state == State::Ready {
            self.flush_requests();
        }
    }

    fn cancel(&mut self) {
        if self.state != State::Ready {
            return;
        }
        self.cancel_in_flight = true;
        self.send(ClientMessage::Cancel);
    }

    fn ping(&mut self) {
        if self.state == State::Ready || self.state == State::Handshaking {
            self.send(ClientMessage::Ping);
        }
    }

    fn send(&mut self, msg: ClientMessage<'_>) {
        let mut out = Vec::with_capacity(msg.encoded_len() as usize);
        msg.encode_into(self.send_batch, &mut out);
        self.actions.push_back(Action::Send(out));
    }

    /// The window a connection starts at.
    const fn start_window(&self) -> u32 {
        if self.max_window {
            MAX_WINDOW_BYTES
        } else {
            INITIAL_WINDOW_BYTES
        }
    }

    /// Sets the window, announcing it when it differs from the one the
    /// server was last told, in the epoch as it stands.
    fn set_window(&mut self, bytes: u32) {
        self.window_bytes = bytes;
        if self.announced_window != bytes {
            self.announced_window = bytes;
            self.send(ClientMessage::SetWindow { bytes });
        }
    }

    /// The clock the window adaptation reads.
    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "the test clock is read only in test builds"
        )
    )]
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = self.test_now {
            return now;
        }
        Instant::now()
    }

    /// Advances the send epoch when it has caught up with the server's, and
    /// notes when, so the server's next epoch can be timed against it.
    fn bump_epoch(&mut self) {
        if self.send_batch == self.recv_batch {
            self.send_batch = self.send_batch.wrapping_add(1);
            self.epoch_sent_at = Some(self.now());
        }
    }

    /// Ids requested and not yet delivered: on the wire, or arriving.
    fn in_flight(&self) -> usize {
        self.outstanding
            .len()
            .saturating_add(usize::from(self.transfer.is_some()))
    }

    /// Sends queued ids, 16 per message, keeping at most 32 in flight.
    ///
    /// The client starts a message only while 16 or fewer ids are in flight
    /// and adds ids to it while fewer than 32 are, so it never has more than
    /// two messages' worth requested. Each message is its own send; the
    /// first carries any pending acknowledgement in front of it.
    ///
    /// Each message first advances the send epoch if it has caught up with
    /// the server's, so the acknowledgement and the request are written in
    /// the new epoch. This produces GWToolbox's `Request = 0x3F2` against a
    /// `MainManifest = 0x2F1`.
    fn flush_requests(&mut self) {
        while !self.queued.is_empty() && self.in_flight() <= REFILL_AT_IN_FLIGHT {
            let room = MAX_IDS_IN_FLIGHT.saturating_sub(self.in_flight());
            let take = room.min(MAX_IDS_PER_REQUEST).min(self.queued.len());
            let ids: Vec<FileRequestId> = self.queued.drain(..take).collect();
            let Some(batch) = FileRequestBatch::new(&ids) else {
                // Unreachable: `take` is 1..=16 here.
                break;
            };
            self.outstanding.extend(ids.iter().map(|r| r.file_id));
            self.bump_epoch();
            let mut out = Vec::new();
            if self.bytes_since_ack > 0 {
                ClientMessage::Ack {
                    bytes: self.bytes_since_ack,
                }
                .encode_into(self.send_batch, &mut out);
                self.bytes_since_ack = 0;
            }
            ClientMessage::FileRequest(batch).encode_into(self.send_batch, &mut out);
            self.actions.push_back(Action::Send(out));
        }
    }

    /// Flow control: credit the window and acknowledge when it is spent.
    ///
    /// The client counts payload bytes since its last acknowledgement. While
    /// the file is still arriving, or more requests are outstanding, it
    /// acknowledges once the count reaches the current window, advancing the
    /// send epoch first if it has caught up. When a file completes with
    /// nothing else outstanding it acknowledges the rest at once, in the
    /// epoch as it stands. The value sent is the delta, and the counter is
    /// zeroed.
    fn credit(&mut self, payload: u32, file_complete: bool) {
        self.bytes_since_ack = self.bytes_since_ack.saturating_add(payload);
        self.received_total = self.received_total.saturating_add(u64::from(payload));
        let more_requested = !self.outstanding.is_empty() || !self.queued.is_empty();
        if !file_complete || more_requested {
            if self.bytes_since_ack < self.window_bytes {
                return;
            }
            self.bump_epoch();
        }
        let bytes = self.bytes_since_ack;
        self.bytes_since_ack = 0;
        self.send(ClientMessage::Ack { bytes });
    }

    /// Adapts the window to the round trip of the epoch the server has just
    /// advanced to, timed from Eden's last epoch advance.
    ///
    /// Within [`EPOCH_FAST_MS`] (and no slow one counted) is fast; the fourth
    /// fast one in a row doubles the window up to `0x8000`. Twice that or
    /// more (and no fast one counted) is slow; the fourth slow one halves it
    /// down to `0x200`. Anything else clears both counts. A changed window is
    /// announced in the epoch as it stands. With the window held at its
    /// largest ([`FileSession::with_max_window`]) both land on `0x8000`.
    fn adapt_window(&mut self) {
        let Some(sent) = self.epoch_sent_at else {
            return;
        };
        let rtt = self.now().saturating_duration_since(sent);
        let fast = Duration::from_millis(EPOCH_FAST_MS);
        let window = if rtt < fast.saturating_mul(2) {
            if rtt <= fast && self.slow_epochs == 0 {
                self.fast_epochs = self.fast_epochs.saturating_add(1);
                if self.fast_epochs < FAST_EPOCHS_TO_GROW {
                    return;
                }
                Some(self.window_bytes.saturating_mul(2).min(MAX_WINDOW_BYTES))
            } else {
                None
            }
        } else if self.fast_epochs == 0 {
            self.slow_epochs = self.slow_epochs.saturating_add(1);
            if self.slow_epochs < SLOW_EPOCHS_TO_SHRINK {
                return;
            }
            Some((self.window_bytes >> 1).max(MIN_WINDOW_BYTES))
        } else {
            None
        };
        if let Some(bytes) = window {
            self.set_window(if self.max_window {
                MAX_WINDOW_BYTES
            } else {
                bytes
            });
        }
        self.fast_epochs = 0;
        self.slow_epochs = 0;
    }

    fn fail(&mut self, err: ProtocolError) -> ProtocolError {
        self.state = State::Failed;
        self.transfer = None;
        self.actions.push_back(Action::Disconnect);
        err
    }

    /// The epoch must be the current one or its immediate successor. It is
    /// never used to index anything.
    fn check_batch(&mut self, header: MessageHeader) -> Result<(), ProtocolError> {
        if header.batch_id == self.recv_batch {
            return Ok(());
        }
        if header.batch_id == self.recv_batch.wrapping_add(1) {
            self.recv_batch = header.batch_id;
            self.adapt_window();
            return Ok(());
        }
        Err(ProtocolError::BatchOutOfSequence {
            found: header.batch_id,
            expected: self.recv_batch,
        })
    }

    fn unexpected(&self, kind: u8) -> ProtocolError {
        ProtocolError::UnexpectedMessage {
            kind,
            state: self.state.name(),
        }
    }

    /// A file-info message: the size declaration that opens a transfer.
    fn open_transfer(
        &mut self,
        file_id: u32,
        output_bytes: u32,
        compressed_bytes: u32,
        crc: u32,
    ) -> Result<(), ProtocolError> {
        if let Some(t) = self.transfer.as_ref() {
            let e = ProtocolError::TransferAlreadyInProgress {
                file_id,
                in_flight: t.file_id,
            };
            return Err(self.fail(e));
        }
        match self.outstanding.iter().position(|&id| id == file_id) {
            Some(pos) => {
                self.outstanding.remove(pos);
            }
            // An id nobody asked for is an error, not an overwrite.
            None => return Err(self.fail(ProtocolError::UnsolicitedFile { file_id })),
        }
        self.actions.push_back(Action::TransferStarted {
            file_id,
            compressed_bytes,
            output_bytes,
        });
        self.transfer = Some(Transfer {
            file_id,
            output_bytes,
            compressed_bytes,
            crc,
            // The one input-sized allocation in the subsystem, and it happens
            // only after `compressed_bytes` has been checked against
            // `MAX_DECLARED_BYTES` in `wire`.
            buf: Vec::with_capacity(compressed_bytes as usize),
            base: self.bases.remove(&file_id),
        });
        Ok(())
    }

    /// A data message: payload appended to the transfer in flight.
    fn append_payload(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        let Some(t) = self.transfer.as_mut() else {
            return Err(self.fail(ProtocolError::DataWithoutInfo));
        };
        // Checked rather than assumed.
        let extra = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        let received = u32::try_from(t.buf.len()).unwrap_or(u32::MAX);
        if received.saturating_add(extra) > t.compressed_bytes {
            let declared = t.compressed_bytes;
            return Err(self.fail(ProtocolError::PayloadExceedsDeclared { extra, declared }));
        }
        t.buf.extend_from_slice(payload);
        let complete = t.buf.len() >= t.compressed_bytes as usize;
        self.credit(extra, complete);
        if complete && let Some(t) = self.transfer.take() {
            self.actions.push_back(finish(t));
            // A slot came free: top the in-flight ids back up.
            if self.state == State::Ready {
                self.flush_requests();
            }
        }
        Ok(())
    }

    fn handle(
        &mut self,
        header: MessageHeader,
        msg: ServerMessage<'_>,
    ) -> Result<(), ProtocolError> {
        if let Err(e) = self.check_batch(header) {
            return Err(self.fail(e));
        }
        if self.state == State::Disconnected || self.state == State::Failed {
            let e = self.unexpected(header.kind);
            return Err(self.fail(e));
        }

        match msg {
            ServerMessage::ConnectResponse { .. } => {
                if self.state != State::Handshaking {
                    let e = self.unexpected(header.kind);
                    return Err(self.fail(e));
                }
            }
            ServerMessage::BuildFileIds {
                manifest_id,
                depend_table_id,
                exe_id_fallback,
                latest_exe_id_raw,
            } => {
                // `+0x1C`, falling back to `+0x0C` when it is zero.
                let latest_exe_id = if latest_exe_id_raw == 0 {
                    exe_id_fallback
                } else {
                    latest_exe_id_raw
                };
                self.actions.push_back(Action::ServerIds {
                    manifest_id,
                    latest_exe_id,
                    depend_table_id,
                });
                if self.state == State::Handshaking {
                    // The client sends a window message on becoming active
                    // only when its window differs from the one it
                    // announced. At connect both are the initial window, so
                    // none goes out, except with the window held at its
                    // largest. A later change goes out from `adapt_window`.
                    self.state = State::Ready;
                    self.set_window(self.window_bytes);
                }
                self.flush_requests();
            }
            ServerMessage::FileNotFound => {
                // The message carries no id, so it is attributed **only** when
                // exactly one request is outstanding. Not to the oldest one: the
                // service is not known to reply in request order. The attributed
                // id comes off `outstanding` and does not go back on the queue.
                // Otherwise nothing is removed — dropping an arbitrary id would
                // lose a request as silently as blaming one.
                let file_id = match self.outstanding.len() {
                    1 => self.outstanding.pop_front(),
                    _ => None,
                };
                return Err(self.fail(ProtocolError::FileNotFound { file_id }));
            }
            ServerMessage::FileInfo {
                file_id,
                output_bytes,
                compressed_bytes,
                crc,
            } => self.open_transfer(file_id, output_bytes, compressed_bytes, crc)?,
            ServerMessage::Data(payload) => self.append_payload(payload)?,
            ServerMessage::PingResponse => {}
            ServerMessage::CancelResponse { .. } => {
                // It must answer a cancel Eden actually sent.
                if !self.cancel_in_flight {
                    let e = self.unexpected(header.kind);
                    return Err(self.fail(e));
                }
                self.cancel_in_flight = false;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
