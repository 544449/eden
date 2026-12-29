//! GWToolbox's Packet Logger rules
//! (`Windows/PacketLoggerWindow.{h,cpp}`, `upstream/dev`) on Eden's live
//! journal (`eden_core::journal`): which game-link messages make a line,
//! the line's text, the timestamp prefix and the ignore list's saved form.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`PacketLogger::log`] | `PacketHandler` (`StoC`: off unless `logger_enabled`; past the last header, nothing; `auto_ignore_packets` adds the header to the ignore list first; an ignored header, nothing) and `CtoSHandler` (every `CtoS` while enabled, no ignore list) |
//! | [`PacketLogger::log`]'s lines | `"StoC packet(%u 0x%X) {"`, with `log_packet_content` the fields then `"} endpacket(%u 0x%X)"`; `"CtoS packet(%u 0x%X) {"` (Eden writes the ` {` only before content that closes it, and names the message) |
//! | [`stamp`] | `PrefixTimestamp` (`Settings`, `.h` 27–33: none, local, instance; hours, minutes, seconds, milliseconds all on) |
//! | [`PacketLogger::ignored_bits`], [`PacketLogger::set_ignored_bits`] | `SaveSettings` / `LoadSettings`: `std::bitset<512>::to_string` (bit 511 first); an empty or `"-"` value keeps the list |
//! | [`PacketLogger::set_all`] | the "Ignored Packets" header's Select All / Deselect All |
//! | [`DEFAULT_IGNORED`] | `InitStoC`: 12, 13, 31, 42, 47, 160, 242 ignored |
//!
//! "Log NPC Dialogs" (`log_npc_dialogs`, off, not saved) is
//! [`PacketLogger::npc_dialogs`]: `OnMessagePacket` queues a dialog
//! string, `Update` prints one decoded string a frame
//! ([`PacketLogger::log_dialog`]): its units (`"0x%X "` each), then its
//! text.
//!
//! GWToolbox prints to its debug console; Eden keeps the lines in the window
//! only ([`MAX_LINES`], the oldest dropped), never in a file (GWToolbox's
//! `message_log.csv` is written from a map nothing fills). The packet's content
//! is what the journal holds: its wire length, what Eden did with it, and for
//! the journal's closed item / inventory / attribute set its bytes (GWToolbox's
//! `Blob(n) => XX ..` form) — not GWToolbox's field walk, which reads fields
//! Eden does not hold. A header line names the message (Eden's opcode
//! tables). A dialog line's name, for the Filter, is [`DIALOG_NAME`].
//!
//! Source: behaviour transcribed from GWToolbox++
//! `PacketLoggerWindow.{h,cpp}` (`upstream/dev`).

use std::collections::VecDeque;
use std::fmt::Write as _;

use eden_core::journal::{JournalDirection, JournalEntry, JournalLink};

/// `packet_max`: the ignore list's size.
pub const PACKET_MAX: usize = 512;

/// The lines the window keeps (GWToolbox's console scrolls).
pub const MAX_LINES: usize = 1000;

/// The name a "Log NPC Dialogs" line is filtered by.
pub const DIALOG_NAME: &str = "npc dialog";

/// `InitStoC`'s ignored headers.
pub const DEFAULT_IGNORED: [u16; 7] = [12, 13, 31, 42, 47, 160, 242];

/// `TimestampType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimestampType {
    /// `TimestampType_None`.
    #[default]
    None,
    /// `TimestampType_Local`: the local time of day.
    Local,
    /// `TimestampType_Instance`: `GetInstanceTime`.
    Instance,
}

impl TimestampType {
    /// The pref's value (`timestamp_type`): 0, 1, 2; anything else none.
    #[must_use]
    pub const fn from_pref(v: u32) -> Self {
        match v {
            1 => Self::Local,
            2 => Self::Instance,
            _ => Self::None,
        }
    }
}

/// `PacketLoggerWindow::Settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "GWToolbox's four boxes")]
pub struct TimestampSettings {
    /// `timestamp_type`.
    pub kind: TimestampType,
    /// `timestamp_show_hours`.
    pub hours: bool,
    /// `timestamp_show_minutes`.
    pub minutes: bool,
    /// `timestamp_show_seconds`.
    pub seconds: bool,
    /// `timestamp_show_milliseconds`.
    pub millis: bool,
}

impl Default for TimestampSettings {
    fn default() -> Self {
        Self {
            kind: TimestampType::None,
            hours: true,
            minutes: true,
            seconds: true,
            millis: true,
        }
    }
}

/// `PrefixTimestamp`'s prefix for a message at `ms` milliseconds (of the
/// local day, or of the instance): `"[hh:mm:ss.mmm] "` with the parts the
/// settings show; empty with no timestamp.
#[must_use]
pub fn stamp(settings: TimestampSettings, ms: u64) -> String {
    if settings.kind == TimestampType::None {
        return String::new();
    }
    let hours = ms.div_euclid(3_600_000);
    let minutes = ms.div_euclid(60_000) % 60;
    let seconds = ms.div_euclid(1000) % 60;
    let millis = ms % 1000;
    let mut s = String::from("[");
    let mut colon = false;
    for (on, v) in [
        (settings.hours, hours),
        (settings.minutes, minutes),
        (settings.seconds, seconds),
    ] {
        if on {
            if colon {
                s.push(':');
            }
            let _ = write!(s, "{v:02}");
            colon = true;
        }
    }
    if settings.millis {
        if colon {
            s.push('.');
        }
        let _ = write!(s, "{millis:03}");
    }
    s.push_str("] ");
    s
}

/// One journal entry as the logger reads it: the entry, its header (the
/// `StoC` wire number), its name where Eden's tables have one, and its
/// timestamp prefix ([`stamp`]).
#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    /// The journal's entry.
    pub entry: &'a JournalEntry,
    /// The header GWToolbox prints and indexes by.
    pub header: u16,
    /// The message's name.
    pub name: Option<&'a str>,
    /// The timestamp prefix.
    pub stamp: &'a str,
}

/// One kept line, with what the window filters and colours
/// it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The text.
    pub text: String,
    /// A `CtoS` packet's line (else `StoC`).
    pub out: bool,
    /// The packet's name, lowercase (empty without one).
    pub name: String,
}

/// The logger: the window's three switches, the ignore list and the lines.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "GWToolbox's switches")]
pub struct PacketLogger {
    /// `logger_enabled` (off; not saved).
    pub enabled: bool,
    /// `log_packet_content` (off; not saved).
    pub content: bool,
    /// `auto_ignore_packets` (off; not saved).
    pub auto_ignore: bool,
    /// `log_npc_dialogs` (off; not saved): the host queues dialog strings
    /// while set.
    pub npc_dialogs: bool,
    /// No new lines while set (the journal is still read, and dropped).
    pub paused: bool,
    ignored: [bool; PACKET_MAX],
    lines: VecDeque<Line>,
    generation: u32,
}

impl Default for PacketLogger {
    fn default() -> Self {
        let mut ignored = [false; PACKET_MAX];
        for h in DEFAULT_IGNORED {
            if let Some(slot) = ignored.get_mut(usize::from(h)) {
                *slot = true;
            }
        }
        Self {
            enabled: false,
            content: false,
            auto_ignore: false,
            npc_dialogs: false,
            paused: false,
            ignored,
            lines: VecDeque::new(),
            generation: 0,
        }
    }
}

impl PacketLogger {
    /// `PacketHandler` / `CtoSHandler` for one game-link message; `count`
    /// is the number of `StoC` headers. `true` when lines were added.
    pub fn log(&mut self, p: Packet<'_>, count: u16) -> bool {
        if !self.enabled || self.paused || p.entry.link != JournalLink::Game {
            return false;
        }
        let h = p.header;
        let name = p.name.map_or_default(|n| format!(" {n}"));
        let out = p.entry.direction == JournalDirection::Out;
        let key = p.name.unwrap_or_default().to_lowercase();
        let push = |me: &mut Self, text: String| {
            me.push(Line {
                text,
                out,
                name: key.clone(),
            });
        };
        if out {
            // No ` {` - GWToolbox's opens a block it never closes (no CtoS
            // content is logged).
            push(self, format!("{}CtoS packet({h} 0x{h:X}{name})", p.stamp));
            return true;
        }
        if h >= count {
            return false;
        }
        let Some(slot) = self.ignored.get_mut(usize::from(h)) else {
            return false;
        };
        if self.auto_ignore {
            *slot = true;
        }
        if *slot {
            return false;
        }
        // The ` {` only with the content that closes it (GWToolbox's is left
        // open while "Log packet content" is off).
        let open = if self.content { " {" } else { "" };
        push(
            self,
            format!("{}StoC packet({h} 0x{h:X}{name}){open}", p.stamp),
        );
        if self.content {
            push(
                self,
                format!("    Length({}) {}", p.entry.len, handling(p.entry)),
            );
            if let Some(payload) = &p.entry.payload {
                let bytes = payload.bytes();
                let mut s = format!("    Blob({}) => ", bytes.len());
                for b in bytes {
                    let _ = write!(s, "{b:02X} ");
                }
                if payload.is_cut() {
                    s.push_str("...");
                }
                push(self, s);
            }
            push(self, format!("}} endpacket({h} 0x{h:X})"));
        }
        true
    }

    /// `Update`'s print of one decoded dialog string: `units` as
    /// [`dialog_hex`], then `decoded`. Pause adds nothing. `true` when lines
    /// were added.
    pub fn log_dialog(&mut self, units: &[u16], decoded: &str) -> bool {
        if self.paused {
            return false;
        }
        for text in [dialog_hex(units), decoded.to_owned()] {
            self.push(Line {
                text,
                out: false,
                name: DIALOG_NAME.to_owned(),
            });
        }
        true
    }

    fn push(&mut self, line: Line) {
        if self.lines.len() >= MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.generation = self.generation.wrapping_add(1);
    }

    /// The lines, oldest first.
    #[must_use]
    pub const fn lines(&self) -> &VecDeque<Line> {
        &self.lines
    }

    /// The lines whose packet name holds `filter` (any case;
    /// empty: every line), oldest first.
    pub fn shown<'a>(&'a self, filter: &'a str) -> impl Iterator<Item = &'a Line> + 'a {
        let filter = filter.trim().to_lowercase();
        self.lines
            .iter()
            .filter(move |l| filter.is_empty() || l.name.contains(&filter))
    }

    /// Clear.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Bumped whenever the lines change.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// Whether `header` is ignored.
    #[must_use]
    pub fn is_ignored(&self, header: u16) -> bool {
        self.ignored
            .get(usize::from(header))
            .copied()
            .unwrap_or(false)
    }

    /// One ignore box.
    pub fn set_ignored(&mut self, header: u16, on: bool) {
        if let Some(slot) = self.ignored.get_mut(usize::from(header)) {
            *slot = on;
        }
    }

    /// Select All / Deselect All over the first `count` headers.
    pub fn set_all(&mut self, count: u16, on: bool) {
        for slot in self.ignored.iter_mut().take(usize::from(count)) {
            *slot = on;
        }
    }

    /// `ignored_packets` as saved: `std::bitset<512>::to_string`, bit 511
    /// first.
    #[must_use]
    pub fn ignored_bits(&self) -> String {
        self.ignored
            .iter()
            .rev()
            .map(|&on| if on { '1' } else { '0' })
            .collect()
    }

    /// `LoadSettings`: a saved list; empty or `"-"` keeps the current one.
    /// The last character is bit 0 (`std::bitset`'s string constructor); a
    /// character other than `0` / `1` refuses the value (GWToolbox's
    /// constructor throws).
    pub fn set_ignored_bits(&mut self, bits: &str) {
        let bits = bits.trim();
        if bits.is_empty() || bits == "-" || !bits.chars().all(|c| c == '0' || c == '1') {
            return;
        }
        let mut next = [false; PACKET_MAX];
        for (slot, c) in next.iter_mut().zip(bits.chars().rev()) {
            *slot = c == '1';
        }
        self.ignored = next;
    }
}

/// `Update`'s first line for a decoded string: each unit as `"0x%X "`.
#[must_use]
pub fn dialog_hex(units: &[u16]) -> String {
    let mut s = String::new();
    for u in units {
        let _ = write!(s, "0x{u:X} ");
    }
    s
}

/// What Eden did with the message, the journal's word.
const fn handling(entry: &JournalEntry) -> &'static str {
    use eden_core::journal::JournalHandling as H;
    match entry.handling {
        H::Handled => "handled",
        H::Typed => "typed",
        H::Untyped => "untyped",
        H::Sent => "sent",
        H::Blocked => "blocked",
    }
}

#[cfg(test)]
mod tests;
