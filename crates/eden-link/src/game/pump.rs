//! The pump: bytes in to the session, its actions out to the transport, in order.

use super::{
    Action, ConnectionId, Event, GameMessage, GameSessionError, JournalDirection, JournalEntry,
    JournalHandling, JournalLink, JournalPayload, LinkError, Message, MutexGuard, PROVENANCE_MASK,
    Phase, SLOW_NOTIFY, Shared, SocketNotify, SocketNotifySink, State, VecDeque, payload_limit,
    sequencing_opcodes,
};

impl Shared {
    /// Locks, recovering from a poisoned mutex.
    ///
    /// A panic in another thread says nothing useful about this state, and a
    /// link that refused to continue after one would convert an unrelated
    /// panic into a dropped connection. `TcpTransport::registry` takes the
    /// same position for the same reason.
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `Err(Stopped)` if the link has a latched failure, leaving the failure
    /// latched for [`GameLink::take_error`].
    pub(super) fn stopped_if_failed(state: &State) -> Result<(), LinkError> {
        if state.error.is_some() {
            Err(LinkError::Stopped {
                phase: state.session.phase(),
            })
        } else {
            Ok(())
        }
    }

    /// Feeds one event through the session, queueing every decoded
    /// agent-relevant message as an [`AgentEvent`] and every finalized chat
    /// message as a [`ChatMessage`].
    pub(super) fn handle_typed(
        state: &mut State,
        event: Event<'_>,
    ) -> Result<Vec<Action>, GameSessionError> {
        let State {
            session,
            feeds,
            journal,
            blocks,
            map_join,
            ..
        } = state;
        session.handle_observed(event, &mut |message: &Message<'_>| {
            // Before the block list: the join records what the server said,
            // whatever this run shows of it.
            let joined = map_join.observe(message);
            // A blocked `StoC` reaches none of the feeds
            // below (`crate::block_list`); the journal still says so.
            if blocks.as_ref().is_some_and(|b| b.stoc(message.opcode())) {
                // The character's own state is what the server said too.
                if let Ok(typed) = GameMessage::from_message(message) {
                    feeds.own.observe(&typed);
                }
                if let Some(sink) = journal.as_ref() {
                    sink(JournalEntry {
                        link: JournalLink::Game,
                        direction: JournalDirection::In,
                        opcode: message.opcode(),
                        len: message.wire_len,
                        handling: JournalHandling::Blocked,
                        value: None,
                        payload: None,
                    });
                }
                return;
            }
            // The journal's one named payload word (`JournalEntry::value`).
            let mut value = None;
            let handling = feeds.route(message, &mut value);
            if let Some(sink) = journal.as_ref() {
                // The map join and the session's own sequencing consume these
                // whatever the typed layer says (`sequencing_opcodes`).
                let consumed = joined
                    || sequencing_opcodes()
                        .iter()
                        .any(|(opcode, _)| *opcode == message.opcode());
                // The closed item / inventory / attribute set's
                // bytes (`eden_core::journal::payload_limit`), re-encoded from
                // the typed message (`to_wire` is the decode's inverse, the
                // round-trip test); one that does not type gets none.
                let payload =
                    payload_limit(JournalLink::Game, JournalDirection::In, message.opcode())
                        .and_then(|limit| {
                            let wire = GameMessage::from_message(message).ok()?.to_wire().ok()?;
                            Some(JournalPayload::new(&wire, limit))
                        });
                sink(JournalEntry {
                    link: JournalLink::Game,
                    direction: JournalDirection::In,
                    opcode: message.opcode(),
                    len: message.wire_len,
                    handling: if consumed {
                        JournalHandling::Handled
                    } else {
                        handling
                    },
                    value,
                    payload,
                });
            }
        })
    }

    /// Feeds one event and drains everything it produces.
    pub(super) fn step(&self, state: &mut State, event: Event<'_>) {
        match Self::handle_typed(state, event) {
            Ok(actions) => self.pump(state, actions),
            Err(error) => self.fail(state, LinkError::Session(error)),
        }
        self.changed.notify_all();
    }

    /// Acts on a batch of actions, in order, including anything they produce.
    ///
    /// **A queue rather than a `for` loop**, because `Action::ServerKey`
    /// re-enters the session: keying makes the ciphertext behind the key frame
    /// readable, and decoding it yields more actions that must follow the ones
    /// already queued.
    ///
    /// `on_keying_bytes` returns `ServerKey` as the sole action of its batch,
    /// which `tests::the_key_frame_action_arrives_alone` pins — a property of
    /// today's `eden-network`, not of the design, so it is asserted rather
    /// than assumed.
    ///
    /// **And the pump fails safe if it ever stops holding, which is better
    /// than an assertion.** The operative property is narrower than *alone*:
    /// a `Send` may not *precede* `ServerKey` in one batch. Enciphering
    /// happens at **processing** time, not batch-build time, so a `Send`
    /// queued after `ServerKey` is correct by construction; one queued before
    /// it finds `state.ciphers` still `None` and is refused as
    /// [`LinkError::NotKeyed`] rather than written in the clear. So the test
    /// pins the assumption and the code survives its violation.
    pub(super) fn pump(&self, state: &mut State, actions: Vec<Action>) {
        let mut queue: VecDeque<Action> = actions.into();
        while let Some(action) = queue.pop_front() {
            if state.error.is_some() {
                // Already failed. Draining without acting keeps the failure
                // the first one, which is the one with the cause in it.
                continue;
            }
            match action {
                // Cleartext: the connect header and the DH frame, both before
                // any cipher exists. Encrypting these desynchronises the
                // handshake.
                Action::SendClear(bytes) => self.write(state, &bytes),
                Action::Send(mut bytes) => {
                    let Some(ciphers) = state.ciphers.as_mut() else {
                        self.fail(state, LinkError::NotKeyed);
                        continue;
                    };
                    // A blocked `CtoS` is never enciphered nor
                    // written, so the stream stays in step
                    // (`crate::block_list`).
                    if let (Some(blocks), Some(word)) =
                        (state.blocks.as_ref(), bytes.first_chunk::<2>())
                    {
                        let opcode = u16::from_le_bytes(*word) & !PROVENANCE_MASK;
                        if blocks.ctos(opcode) {
                            if let Some(sink) = state.journal.as_ref() {
                                sink(JournalEntry {
                                    link: JournalLink::Game,
                                    direction: JournalDirection::Out,
                                    opcode,
                                    len: bytes.len(),
                                    handling: JournalHandling::Blocked,
                                    value: None,
                                    payload: None,
                                });
                            }
                            continue;
                        }
                    }
                    // One encoded message per `Send`: its opcode word heads
                    // the plaintext (`eden_network::game::encode`).
                    if let (Some(sink), Some(word)) =
                        (state.journal.as_ref(), bytes.first_chunk::<2>())
                    {
                        let opcode = u16::from_le_bytes(*word) & !PROVENANCE_MASK;
                        sink(JournalEntry {
                            link: JournalLink::Game,
                            direction: JournalDirection::Out,
                            opcode,
                            len: bytes.len(),
                            handling: JournalHandling::Sent,
                            value: None,
                            // `14` / `15` / `48` / `79` only
                            // (`eden_core::journal::payload_limit`).
                            payload: JournalPayload::for_message(
                                JournalLink::Game,
                                JournalDirection::Out,
                                opcode,
                                &bytes,
                            ),
                        });
                    }
                    // Exactly once, in emission order. See the module docs.
                    ciphers.encrypt_outbound(&mut bytes);
                    self.write(state, &bytes);
                }
                Action::ServerKey { mask, tail } => {
                    let Some(exchange) = state.exchange.take() else {
                        self.fail(state, LinkError::NotKeyed);
                        continue;
                    };
                    state.ciphers = Some(exchange.accept_server_mask(&mask));
                    if tail.is_empty() {
                        continue;
                    }
                    // The ciphertext that shared a socket read with the key
                    // frame. The session handed it back because it holds no
                    // key; it is decrypted with the FRESH receive context,
                    // whose keystream starts here.
                    let mut plain = tail;
                    if let Some(ciphers) = state.ciphers.as_mut() {
                        ciphers.decrypt_inbound(&mut plain);
                    }
                    match Self::handle_typed(state, Event::Received(&plain)) {
                        Ok(more) => queue.extend(more),
                        Err(error) => self.fail(state, LinkError::Session(error)),
                    }
                }
                Action::Disconnect => self.close(state),
            }
        }
    }

    /// Hands enciphered (or deliberately clear) bytes to the transport.
    pub(super) fn write(&self, state: &mut State, bytes: &[u8]) {
        let Some(conn) = state.conn else {
            self.fail(state, LinkError::NotConnected);
            return;
        };
        match self.transport.send(conn, bytes) {
            Ok(()) => {
                state.counters.sent = state.counters.sent.saturating_add(bytes.len() as u64);
            }
            // The leave behind a `421`: a server that has closed already is
            // no fault, and the redirect stands.
            Err(_) if state.session.phase() == Phase::Stopped => {
                tracing::debug!(%conn, "game link: the server closed before the leave");
            }
            Err(error) => self.fail(state, LinkError::Transport(error)),
        }
    }

    /// Latches the first failure and takes the link down.
    ///
    /// **The first, not the last.** A protocol fault usually produces a
    /// cascade — the stream is desynchronised, so everything after it is
    /// garbage — and the first error is the one that names the cause.
    ///
    /// **Loud, not silent**: a decode failure logs the opcode it names and the
    /// last opcode that decoded — numbers only — and
    /// records both in [`LinkCounters`]. With no length prefix, an opcode
    /// that does not decode is usually the *previous* message's descriptor
    /// list being wrong, so both are what a reader needs to find the row.
    pub(super) fn fail(&self, state: &mut State, error: LinkError) {
        let fatal_opcode = match &error {
            LinkError::Session(GameSessionError::Decode(decode)) => decode.opcode(),
            _ => None,
        };
        let last_opcode = state.session.last_opcode();
        tracing::warn!(
            kind = %ErrorKind(&error),
            phase = ?state.session.phase(),
            opcode = ?fatal_opcode,
            after = ?last_opcode,
            "game link failed"
        );
        if state.counters.fatal_opcode.is_none() {
            state.counters.fatal_opcode = fatal_opcode;
        }
        if state.error.is_none() {
            state.error = Some(error);
        }
        self.close(state);
    }

    /// Drops the connection and stops the session.
    pub(super) fn close(&self, state: &mut State) {
        if let Some(conn) = state.conn.take() {
            self.transport.disconnect(conn);
        }
        // Terminal for the session too, so a late read cannot restart it.
        let _ = state.session.handle(Event::Disconnected);
        self.changed.notify_all();
    }
}

impl SocketNotifySink for Shared {
    /// One event on the connection, from the transport's reader task.
    ///
    /// **Sequential per connection**, which is what makes the RC4 ordering
    /// invariant hold without a queue — see the module docs.
    fn on_notify(&self, conn: ConnectionId, ev: SocketNotify<'_>) {
        // A reader that waits on the state lock (or holds it) this
        // long says so once it gets through. `warn!`: shown with
        // `RUST_LOG=eden_link=warn` (libraries never `error!`).
        let asked = std::time::Instant::now();
        let mut state = self.lock();
        let waited = asked.elapsed();
        self.notify(conn, ev, &mut state);
        let held = asked.elapsed().saturating_sub(waited);
        if waited >= SLOW_NOTIFY || held >= SLOW_NOTIFY {
            tracing::warn!(
                %conn,
                waited_ms = waited.as_millis(),
                held_ms = held.as_millis(),
                "game link reader: slow notify (state lock wait / handling)"
            );
        }
    }
}

impl Shared {
    /// [`SocketSink::on_notify`] under the state lock.
    ///
    /// Bytes or a close from a connection that is not the current one are
    /// ignored: after a `421` or `397` closed it, its reader may still hand
    /// over one more read, which is no fault of the link's.
    pub(super) fn notify(&self, conn: ConnectionId, ev: SocketNotify<'_>, state: &mut State) {
        match ev {
            SocketNotify::DataAvailable(_) | SocketNotify::Disconnected
                if state.conn != Some(conn) =>
            {
                tracing::debug!(%conn, "game link: event from a closed connection ignored");
            }
            SocketNotify::Connected => {
                state.conn = Some(conn);
                tracing::debug!(%conn, "game server connected");
                self.step(state, Event::Connected);
            }
            SocketNotify::DataAvailable(bytes) => {
                state.counters.received =
                    state.counters.received.saturating_add(bytes.len() as u64);
                // The borrow is shared and RC4 decrypts in place, so the copy
                // is unavoidable. `scratch` is reused, so it is not an
                // allocation per read.
                //
                // **One `clear`, before the fill rather than after the use**:
                // it holds if `step` ever returns early, where clearing
                // afterwards would not.
                let mut buf = std::mem::take(&mut state.scratch);
                buf.clear();
                buf.extend_from_slice(bytes);
                if let Some(ciphers) = state.ciphers.as_mut() {
                    // Exactly once, in arrival order.
                    ciphers.decrypt_inbound(&mut buf);
                }
                self.step(state, Event::Received(&buf));
                // Give the capacity back; the contents are stale by
                // definition and the next read clears them.
                state.scratch = buf;
            }
            SocketNotify::Disconnected | SocketNotify::ConnectFailed => {
                tracing::debug!(%conn, "game server connection ended");
                // Releases the transport's entry too, which a close by the
                // server leaves in place.
                self.close(state);
            }
        }
    }
}

/// Renders a [`LinkError`]'s *kind* for a log line, never its content.
///
/// `LinkError`'s own `Display` delegates to wrapped errors, and
/// [`LinkError::Session`] wraps a type whose variants carry opcodes and
/// counts. Those are safe, but a `#[from]` chain is exactly where a future
/// variant carrying something else would arrive unnoticed, so the log line
/// takes a fixed string per variant instead.
struct ErrorKind<'a>(&'a LinkError);

impl core::fmt::Display for ErrorKind<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self.0 {
            LinkError::Crypto(_) => "crypto",
            LinkError::Session(_) => "session",
            LinkError::Transport(_) => "transport",
            LinkError::NotConnected => "not-connected",
            LinkError::NotKeyed => "not-keyed",
            LinkError::TimedOut { .. } => "timed-out",
            LinkError::Stopped { .. } => "stopped",
        })
    }
}
