//! What the log says of a lost account link: how it ended, how old it was,
//! the last message each way, and the heartbeat. Kinds, opcodes and ages
//! only: no content, no name, no address.

use std::fmt;
use std::io::ErrorKind;
use std::time::{Duration, Instant};

use super::LinkIoError;

/// How the account link ended, as far as this side can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkEnding {
    /// [`super::Received::Closed`]: a clean close, or the read's error.
    Closed(Option<ErrorKind>),
    /// A request the server always answers was not answered.
    Silent,
    /// The transport refused a send or a receive.
    Io(LinkIoError),
}

impl fmt::Display for LinkEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed(None) => f.write_str("a clean close by the server"),
            Self::Closed(Some(ErrorKind::ConnectionReset)) => f.write_str("a reset"),
            Self::Closed(Some(kind)) => write!(f, "a read error ({kind})"),
            Self::Silent => f.write_str("no answer to a request"),
            Self::Io(error) => error.fmt(f),
        }
    }
}

/// When the account link opened, and when bytes last went each way.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LinkTimes {
    pub(super) opened: Option<Instant>,
    pub(super) last_in: Option<Instant>,
    pub(super) last_out: Option<Instant>,
}

/// One loss, as the log tells it.
#[derive(Clone, Copy, Debug)]
pub(super) struct LinkLoss {
    pub(super) ending: LinkEnding,
    pub(super) now: Instant,
    pub(super) times: LinkTimes,
    /// The newest `AtoC` and `CtoA` opcodes ([`crate::Session::last_opcodes`]).
    pub(super) opcodes: (Option<u16>, Option<u16>),
    pub(super) heartbeat_due: Option<Instant>,
}

impl fmt::Display for LinkLoss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ago = |then: Option<Instant>| Seconds(then.map(|t| self.now.duration_since(t)));
        let (message_in, message_out) = self.opcodes;
        write!(
            f,
            "{}; link open for {}; last in: AtoC {}, {} ago; last out: CtoA {}, {} ago; \
             next heartbeat in {}",
            self.ending,
            ago(self.times.opened),
            Opcode(message_in),
            ago(self.times.last_in),
            Opcode(message_out),
            ago(self.times.last_out),
            Seconds(self.heartbeat_due.map(|due| due.duration_since(self.now))),
        )
    }
}

struct Opcode(Option<u16>);

impl fmt::Display for Opcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(opcode) => opcode.fmt(f),
            None => f.write_str("none"),
        }
    }
}

struct Seconds(Option<Duration>);

impl fmt::Display for Seconds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(time) => write!(f, "{:.1} s", time.as_secs_f64()),
            None => f.write_str("-"),
        }
    }
}
