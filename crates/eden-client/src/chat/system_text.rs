//! Net event `0x2e`, a server's system text (`AtoC 13 SendText` and `StoC 14`), turned into
//! chat lines and the client's other effects.
//!
//! The event is `{u32 reason, u32 value, wchar_t str1[512], wchar_t str2[512]}`. The line is
//! the reason's error text with `value`, `str1` and `str2` as its arguments, on chat channel 10
//! ([`crate::friends::error_text`]; every reason but `0x7b` queues one). Effects by reason:
//!
//! | `reason` | Effects, in order |
//! |---:|---|
//! | `0x02` | `str1` becomes the reply name, the line (`0x66e`, the whisper echo) |
//! | `0x76` | the notice `0x77d` with `str1` on 10, the reply name, the line (`0x66e`) |
//! | `0x77`–`0x7a` | the line |
//! | `0x7b` | a new account login only: no line |
//! | `0xe7` | a broadcast inside the client, the line |
//! | any other | the line |

use crate::friends::error_text;
use crate::guild_window::{Arg, coded};

/// The reason whose line is the outgoing whisper's echo.
pub const WHISPER_SENT: u32 = 0x02;
/// The reason with the extra notice before the echo.
pub const WHISPER_NOTICE: u32 = 0x76;
/// The reason that re-logs in instead of printing.
pub const RELOGIN: u32 = 0x7b;
/// The reason that broadcasts before its line.
pub const BROADCAST: u32 = 0xe7;
/// [`WHISPER_NOTICE`]'s notice, template `0x77d` with `str1`.
pub const NOTICE_TEXT: u32 = 0x77d;
/// Chat channel 10, where every line goes.
pub const LINE_CHANNEL: u8 = 10;
/// The units a string keeps.
pub const MAX_STR_UNITS: usize = 0x200;
/// The outgoing whisper's echo, the error texts of `2` and `0x76`:
/// `-> {<a=1>%str1%</a>} <quote>%str2%`.
pub const WHISPER_ECHO_TEXT: u32 = 0x66e;

/// `line` is a [`WHISPER_ECHO_TEXT`] line: GWToolbox's `OUTGOING_WHISPER`
/// test on a chat line's first unit, `0x76e` (`FriendListWindow.cpp:194`,
/// `:452`).
#[must_use]
pub fn is_whisper_echo(line: &[u16]) -> bool {
    line.starts_with(&eden_text::encode_u32(WHISPER_ECHO_TEXT))
}

/// The event's payload. Its strings are untyped server text: `Debug`
/// prints lengths.
#[derive(Clone, PartialEq, Eq)]
pub struct SystemText {
    /// The error reason.
    pub reason: u32,
    /// `%num1%`.
    pub value: u32,
    /// `%str1%` (a literal).
    pub str1: Vec<u16>,
    /// `%str2%` (a literal).
    pub str2: Vec<u16>,
}

impl std::fmt::Debug for SystemText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SystemText({:#x}, {}, [{} units], [{} units])",
            self.reason,
            self.value,
            self.str1.len(),
            self.str2.len()
        )
    }
}

/// One effect of the event.
#[derive(Clone, PartialEq, Eq)]
pub enum Effect {
    /// A coded line for the chat, terminated.
    Line(Vec<u16>),
    /// The reply name.
    ReplyName(Vec<u16>),
    /// Log in to the account again.
    Relogin,
    /// The broadcast ([`BROADCAST`]).
    Broadcast,
}

impl std::fmt::Debug for Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Line(u) => write!(f, "Line([{} units])", u.len()),
            Self::ReplyName(u) => write!(f, "ReplyName([{} units])", u.len()),
            Self::Relogin => f.write_str("Relogin"),
            Self::Broadcast => f.write_str("Broadcast"),
        }
    }
}

/// The effects of the event, in order. A line that does not validate is left out.
#[must_use]
pub fn effects(t: &SystemText) -> Vec<Effect> {
    let str1 = bounded(&t.str1);
    let str2 = bounded(&t.str2);
    let line = || {
        coded(
            error_text(t.reason),
            &[
                (1, Arg::Num(t.value)),
                (7, Arg::Literal(str1)),
                (8, Arg::Literal(str2)),
            ],
        )
        .map(Effect::Line)
    };
    let reply = || Effect::ReplyName(str1.to_vec());
    let mut out = Vec::new();
    match t.reason {
        RELOGIN => out.push(Effect::Relogin),
        WHISPER_SENT => {
            out.push(reply());
            out.extend(line());
        }
        WHISPER_NOTICE => {
            out.extend(coded(NOTICE_TEXT, &[(7, Arg::Literal(str1))]).map(Effect::Line));
            out.push(reply());
            out.extend(line());
        }
        BROADCAST => {
            out.push(Effect::Broadcast);
            out.extend(line());
        }
        _ => out.extend(line()),
    }
    out
}

/// A string to its first terminator, at most [`MAX_STR_UNITS`] units.
fn bounded(u: &[u16]) -> &[u16] {
    let u = u.split(|&c| c == 0).next().unwrap_or(u);
    u.get(..MAX_STR_UNITS).unwrap_or(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn text(reason: u32) -> SystemText {
        SystemText {
            reason,
            value: 7,
            str1: u("Qz Name"),
            str2: u("Zq9 body"),
        }
    }

    fn line(id: u32) -> Vec<u16> {
        coded(
            id,
            &[
                (1, Arg::Num(7)),
                (7, Arg::Literal(&u("Qz Name"))),
                (8, Arg::Literal(&u("Zq9 body"))),
            ],
        )
        .unwrap()
    }

    /// Reason 2 is the whisper echo `0x66e` with the reply name first; an
    /// unspecial reason is its own text's line only; `0x77`–`0x7a` too.
    #[test]
    fn a_sent_whisper_echoes_0x66e_and_keeps_the_reply_name() {
        assert_eq!(
            effects(&text(WHISPER_SENT)),
            [Effect::ReplyName(u("Qz Name")), Effect::Line(line(0x66e))]
        );
        assert_eq!(effects(&text(0x1c)), [Effect::Line(line(0x2cb))]);
        assert_eq!(effects(&text(0x77)), [Effect::Line(line(0x4f8))]);
        assert!(is_whisper_echo(&line(0x66e)));
        assert!(!is_whisper_echo(&line(0x66d)));
    }

    /// `0x76`: the `0x77d` notice, the reply name, then the echo.
    #[test]
    fn reason_0x76_notices_then_echoes() {
        let notice = coded(NOTICE_TEXT, &[(7, Arg::Literal(&u("Qz Name")))]).unwrap();
        assert_eq!(
            effects(&text(WHISPER_NOTICE)),
            [
                Effect::Line(notice),
                Effect::ReplyName(u("Qz Name")),
                Effect::Line(line(0x66e)),
            ]
        );
    }

    /// `0x7b` re-logs in and prints nothing; `0xe7` broadcasts, then its
    /// line (`0x14676`).
    #[test]
    fn relogin_prints_nothing_and_0xe7_broadcasts_first() {
        assert_eq!(effects(&text(RELOGIN)), [Effect::Relogin]);
        assert_eq!(
            effects(&text(BROADCAST)),
            [Effect::Broadcast, Effect::Line(line(0x14676))]
        );
    }

    /// The strings stop at a terminator and at `0x200` units; `Debug`
    /// prints lengths only.
    #[test]
    fn strings_are_bounded_and_never_debugged() {
        let mut t = text(0x1c);
        t.str1 = vec![u16::from(b'a'); MAX_STR_UNITS + 9];
        t.str2 = [u("Zq9"), vec![0], u("tail")].concat();
        let want = coded(
            0x2cb,
            &[
                (1, Arg::Num(7)),
                (7, Arg::Literal(&vec![u16::from(b'a'); MAX_STR_UNITS])),
                (8, Arg::Literal(&u("Zq9"))),
            ],
        )
        .unwrap();
        assert_eq!(effects(&t), [Effect::Line(want)]);
        let shown = format!("{:?} {:?}", text(2), effects(&text(2)));
        assert!(!shown.contains("Qz") && !shown.contains("Zq9"), "{shown}");
    }
}
