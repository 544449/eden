//! Offline harnesses for the game link: a loopback against
//! [`MockGameServer`], and a byte-transcript replay.
//!
//! Both drive a real [`GameSession`] through [`GameSession::handle_observed`]
//! and type every message with [`GameMessage::from_message`], so what a test
//! asserts is exactly what a world model on the other side of the crate
//! boundary would receive. Neither opens a socket or holds a key: the
//! session is sans-IO and the mock speaks plaintext after the key frame (see
//! [`super::mock`]'s "Plaintext only").
//!
//! # The transcript format
//!
//! One record per line; `#` starts a comment:
//!
//! ```text
//! S 00 16 5a 5a …     server bytes, hex. Cleartext until the key frame,
//!                     decrypted plaintext after — split anywhere
//! C 145               the client's next encrypted send must carry this opcode
//! ```
//!
//! The transcripts the tests run are recorded from the mock by
//! [`Loopback::transcript`]. A `C` line checks the opcode only, never the
//! payload, which is where the player's own values of `CtoS 144/145` live.
//!
//! # Bounds
//!
//! A transcript is parsed line by line into owned chunks; the parse holds
//! the text's hex once as bytes. [`Transcript::parse`] refuses a line that
//! is not `S`, `C`, blank or a comment, odd-length hex, and a `C` opcode
//! over `u16`.

use std::collections::VecDeque;

use crate::game::decode::Message;
use crate::game::encode::PROVENANCE_MASK;
use crate::game::mock::{MockError, MockGameServer, MockScript, ServerOut};
use crate::game::session::{Action, Event, GameSession, GameSessionConfig, GameSessionError};
use crate::game::typed::{Coord, GameMessage};

/// Why a harness run stopped. Numbers and nested domain errors only.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReplayError {
    /// The session refused the server's bytes.
    #[error(transparent)]
    Session(#[from] GameSessionError),
    /// The mock refused the client's bytes.
    #[error(transparent)]
    Mock(#[from] MockError),
    /// A decoded message failed the typed layer (table and typed layer
    /// disagree).
    #[error("StoC {opcode} failed the typed layer")]
    Typed {
        /// The opcode.
        opcode: u16,
    },
    /// The client sent something other than the transcript's next `C` line.
    #[error("transcript line {line}: expected CtoS {expected}, client sent {sent:?}")]
    Mismatch {
        /// The transcript line, 1-based.
        line: usize,
        /// The opcode the transcript expected.
        expected: u16,
        /// What was sent instead, `None` for nothing.
        sent: Option<u16>,
    },
    /// The client sent more than the transcript accounts for.
    #[error("the client sent CtoS {opcode}, which no transcript line expects")]
    Unexpected {
        /// The opcode.
        opcode: u16,
    },
    /// A transcript line is malformed.
    #[error("transcript line {line} is malformed")]
    Parse {
        /// The line, 1-based.
        line: usize,
    },
}

/// What a harness saw: the typed messages in wire order, and the client's
/// encrypted sends.
#[derive(Clone, Debug, Default)]
pub struct Observed {
    /// Every decoded `StoC` message, typed.
    pub messages: Vec<GameMessage>,
    /// Every [`Action::Send`], opcode word included.
    pub sends: Vec<Vec<u8>>,
}

impl Observed {
    /// Feeds one event through `session`, typing every message it shows.
    fn feed(
        &mut self,
        session: &mut GameSession,
        event: Event<'_>,
    ) -> Result<Vec<Action>, ReplayError> {
        let mut typed_error = None;
        let messages = &mut self.messages;
        let actions = session.handle_observed(event, &mut |message: &Message<'_>| {
            match GameMessage::from_message(message) {
                Ok(typed) => messages.push(typed),
                Err(err) => {
                    typed_error.get_or_insert(err.opcode);
                }
            }
        })?;
        if let Some(opcode) = typed_error {
            return Err(ReplayError::Typed { opcode });
        }
        Ok(actions)
    }
}

/// The opcode of a `CtoS` send, provenance bit removed.
fn send_opcode(bytes: &[u8]) -> Option<u16> {
    let (&lo, &hi) = (bytes.first()?, bytes.get(1)?);
    Some(u16::from_le_bytes([lo, hi]) & !PROVENANCE_MASK)
}

/// A [`GameSession`] wired to a [`MockGameServer`] with no socket between.
#[derive(Debug)]
pub struct Loopback {
    session: GameSession,
    server: MockGameServer,
    observed: Observed,
    /// The transcript of this run, as [`Transcript`] lines.
    lines: Vec<String>,
}

impl Loopback {
    /// A session and a mock, neither connected.
    ///
    /// # Errors
    ///
    /// [`ReplayError::Session`] if `config`'s build is not a known one.
    pub fn new(config: GameSessionConfig, script: MockScript) -> Result<Self, ReplayError> {
        Ok(Self {
            session: GameSession::new(config)?,
            server: MockGameServer::new(script),
            observed: Observed::default(),
            lines: Vec::new(),
        })
    }

    /// Connects and runs until neither side has anything to say — for the
    /// default script, through `398 EnterWorld`.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn connect(&mut self) -> Result<(), ReplayError> {
        let actions = self.observed.feed(&mut self.session, Event::Connected)?;
        self.pump(actions)
    }

    /// Advances the mock's clock by `ms` and delivers what it sends.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn tick(&mut self, ms: u32) -> Result<(), ReplayError> {
        let bytes = self.server.tick(ms)?;
        self.deliver(vec![ServerOut::Plain(bytes)])
    }

    /// Sends `CtoS 62` for the player and delivers the answer.
    ///
    /// A caller-originated send, so the transcript records it as a comment:
    /// a [`Transcript`] replays what the *session* sends of its own accord.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn move_to(&mut self, point: Coord) -> Result<(), ReplayError> {
        let actions = self.session.move_to(point, 0)?;
        self.caller_send(actions)
    }

    /// The caller's directional move, `CtoS 61`, on plane 0.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn move_dir(
        &mut self,
        point: Coord,
        delta: Coord,
        move_type: u32,
    ) -> Result<(), ReplayError> {
        let actions = self.session.move_dir(point, 0, delta, move_type)?;
        self.caller_send(actions)
    }

    /// The caller's stop, `CtoS 71`, on plane 0.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn stop_at(&mut self, point: Coord) -> Result<(), ReplayError> {
        let actions = self.session.stop_at(point, 0)?;
        self.caller_send(actions)
    }

    /// The caller's turn in place, `CtoS 64`.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] from either side.
    pub fn order_rotate(&mut self, angle: f32, rate: f32) -> Result<(), ReplayError> {
        let actions = self.session.order_rotate(angle, rate)?;
        self.caller_send(actions)
    }

    fn caller_send(&mut self, actions: Vec<Action>) -> Result<(), ReplayError> {
        let mut outs = Vec::new();
        for action in actions {
            if let Action::Send(bytes) = action {
                if let Some(opcode) = send_opcode(&bytes) {
                    self.lines.push(format!("# caller sends CtoS {opcode}"));
                }
                outs.extend(self.server.receive(&bytes)?);
                self.observed.sends.push(bytes);
            }
        }
        self.deliver(outs)
    }

    /// The session.
    #[must_use]
    pub const fn session(&self) -> &GameSession {
        &self.session
    }

    /// The mock.
    #[must_use]
    pub const fn server(&self) -> &MockGameServer {
        &self.server
    }

    /// Everything observed so far.
    #[must_use]
    pub const fn observed(&self) -> &Observed {
        &self.observed
    }

    /// Takes the typed messages observed since the last call.
    pub fn take_messages(&mut self) -> Vec<GameMessage> {
        core::mem::take(&mut self.observed.messages)
    }

    /// This run as a [`Transcript`]'s text: every server chunk as an `S`
    /// line and every encrypted client send as a `C` line, in order.
    #[must_use]
    pub fn transcript(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    /// Moves client actions to the mock and server bytes to the session until
    /// both are quiet.
    fn pump(&mut self, mut actions: Vec<Action>) -> Result<(), ReplayError> {
        while !actions.is_empty() {
            let mut outs = Vec::new();
            for action in actions {
                match action {
                    Action::SendClear(bytes) => outs.extend(self.server.receive(&bytes)?),
                    Action::Send(bytes) => {
                        if let Some(opcode) = send_opcode(&bytes) {
                            self.lines.push(format!("C {opcode}"));
                        }
                        outs.extend(self.server.receive(&bytes)?);
                        self.observed.sends.push(bytes);
                    }
                    // No cipher on this loopback: the tail is plaintext.
                    Action::ServerKey { tail, .. } if !tail.is_empty() => {
                        outs.push(ServerOut::Plain(tail));
                    }
                    Action::ServerKey { .. } | Action::Disconnect => {}
                }
            }
            actions = self.deliver_collect(outs)?;
        }
        Ok(())
    }

    fn deliver(&mut self, outs: Vec<ServerOut>) -> Result<(), ReplayError> {
        let actions = self.deliver_collect(outs)?;
        self.pump(actions)
    }

    fn deliver_collect(&mut self, outs: Vec<ServerOut>) -> Result<Vec<Action>, ReplayError> {
        let mut actions = Vec::new();
        for out in outs {
            let (ServerOut::Clear(bytes) | ServerOut::Plain(bytes)) = out;
            if bytes.is_empty() {
                continue;
            }
            self.lines.push(format!("S {}", hex(&bytes)));
            actions.extend(
                self.observed
                    .feed(&mut self.session, Event::Received(&bytes))?,
            );
        }
        Ok(actions)
    }
}

/// A parsed transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transcript {
    records: Vec<(usize, Record)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Record {
    Server(Vec<u8>),
    Client(u16),
}

impl Transcript {
    /// Parses the line format in the module docs.
    ///
    /// # Errors
    ///
    /// [`ReplayError::Parse`] naming the first bad line.
    pub fn parse(text: &str) -> Result<Self, ReplayError> {
        let mut records = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let number = index.saturating_add(1);
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let bad = ReplayError::Parse { line: number };
            let (kind, rest) = line.split_at_checked(1).ok_or(bad)?;
            let record = match kind {
                "S" => Record::Server(unhex(rest).ok_or(ReplayError::Parse { line: number })?),
                "C" => Record::Client(
                    rest.trim()
                        .parse()
                        .map_err(|_| ReplayError::Parse { line: number })?,
                ),
                _ => return Err(ReplayError::Parse { line: number }),
            };
            records.push((number, record));
        }
        Ok(Self { records })
    }

    /// Replays the transcript through a fresh session built from `config`.
    ///
    /// Every `S` chunk is fed as received bytes; every encrypted send the
    /// session makes must match the next `C` line, in order, and none may be
    /// left over.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] — a session error, a typed-layer error, or a send
    /// that does not match.
    pub fn run(&self, config: GameSessionConfig) -> Result<(GameSession, Observed), ReplayError> {
        let mut session = GameSession::new(config)?;
        let mut observed = Observed::default();
        let mut pending = VecDeque::new();
        let actions = observed.feed(&mut session, Event::Connected)?;
        queue(actions, &mut pending, &mut observed);
        for (line, record) in &self.records {
            match record {
                Record::Server(bytes) => {
                    let actions = observed.feed(&mut session, Event::Received(bytes))?;
                    for tail in queue(actions, &mut pending, &mut observed) {
                        let actions = observed.feed(&mut session, Event::Received(&tail))?;
                        queue(actions, &mut pending, &mut observed);
                    }
                }
                Record::Client(expected) => {
                    let sent = pending.pop_front();
                    if sent != Some(*expected) {
                        return Err(ReplayError::Mismatch {
                            line: *line,
                            expected: *expected,
                            sent,
                        });
                    }
                }
            }
        }
        if let Some(opcode) = pending.pop_front() {
            return Err(ReplayError::Unexpected { opcode });
        }
        Ok((session, observed))
    }
}

/// Queues a session's sends as expected-opcode checks and returns the
/// plaintext tails that followed a key frame.
fn queue(
    actions: Vec<Action>,
    pending: &mut VecDeque<u16>,
    observed: &mut Observed,
) -> Vec<Vec<u8>> {
    let mut tails = Vec::new();
    for action in actions {
        match action {
            Action::Send(bytes) => {
                if let Some(opcode) = send_opcode(&bytes) {
                    pending.push_back(opcode);
                }
                observed.sends.push(bytes);
            }
            Action::ServerKey { tail, .. } if !tail.is_empty() => tails.push(tail),
            Action::SendClear(_) | Action::ServerKey { .. } | Action::Disconnect => {}
        }
    }
    tails
}

fn hex(bytes: &[u8]) -> String {
    use core::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let s = core::str::from_utf8(pair).ok()?;
            u8::from_str_radix(s, 16).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests;
