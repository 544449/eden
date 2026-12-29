//! The chat model: received lines in the client's 512-line log, each a
//! client-composed coded string handed to the string service, never text.
//!
//! # The flow
//!
//! The composition root copies each `eden_link` chat message into an
//! [`Incoming`] (this crate has no `eden-network` edge) and calls
//! [`ChatModel::receive`]. The model:
//!
//! 1. drops a channel byte at or past `COMM_TYPES`;
//! 2. drops a sender on the ignore list, on `94`, `96` and `97` — [`IgnoreList`] holds the
//!    friend table's ignored character names (category 2, [`IgnoreList::replace`]);
//! 3. composes the line the client's chat log would show ([`line::compose`]),
//!    validating the received text first and the result after: a
//!    failure drops the line, counted by [`line::Part`] only (an Eden deviation);
//!    a `94` text first has its slot numbers replaced by the player table's
//!    coded names ([`affix::affix_names`]);
//! 4. hands the units to the string service ([`WireSink::submit`]) and keeps
//!    only the handle: a [`ChatLine`] is `Copy` and holds no text;
//! 5. keeps [`CHAT_LOG_SIZE`] lines, releasing the oldest.
//!
//! **No markup parse of player text** follows from the string
//! service: every unit from the wire becomes a `ParamText` slot, drawn
//! literally; only the client's template is markup.
//!
//! # What this module must never do
//!
//! Log. Chat bodies are private correspondence and names are third parties':
//! a source-grep test holds that this module
//! never names the logging crate, and every type here redacts its `Debug`.
//! The opt-in local chat log is not built.
//!
//! # Not here
//!
//! (Timestamps, pref `0x56`: the model keeps each line's arrival time,
//! [`ChatLine::received`]; `eden_ui`'s log draws it.)
//! `94`'s sex suffix (string `10` or `11` by the sender's appearance sex), the
//! own player's override name, the 18.5 s fade, the auth-side whispers and
//! notices, the profanity filter, the chat-log dump. Sending is composed in
//! [`compose`] and encoded in `eden_network::game::chat::send`, offline only:
//! nothing sends.

pub mod affix;
pub mod channel;
pub mod compose;
pub mod disk;
pub mod line;
pub mod sent;
pub mod system_text;
mod units;

use std::collections::{BTreeMap, VecDeque};

pub use channel::{ChatTab, CommType};
pub use line::{Part, Sender};
pub use units::ChatUnits;

use crate::ui_strings::{StringKey, StringService, WireHandle, WireText};

#[cfg(test)]
mod tests;

/// The visible log's rows.
pub const CHAT_LOG_SIZE: usize = 0x200;

/// The longest sender name Eden composes: `96`'s `wstr[32]`, the widest name
/// field. Longer is dropped as [`Dropped::TooLong`].
pub const MAX_NAME_UNITS: usize = 32;

/// The longest guild tag: `96`'s `wstr[6]`.
pub const MAX_TAG_UNITS: usize = 6;

/// The longest body Eden composes. **Eden's bound**, above the link's own
/// accumulator cap (32 chunks of 122 units, `eden_network::game::chat`), so
/// it only catches a feed that skipped that cap.
pub const MAX_BODY_UNITS: usize = 0x1000;

/// The most player-table names the model holds: one per slot, slots below
/// `0x10000000`. **Eden's bound** on a table the server fills.
pub const MAX_PLAYER_NAMES: usize = 0x400;

/// The whisper sound, for a whisper from a sender not heard within
/// [`WHISPER_SOUND_QUIET_MS`].
pub const WHISPER_SOUND: u32 = 152_357;

/// The whisper sound's quiet window, ms: a sender's entry expires this long
/// after its last whisper; each whisper refreshes it.
pub const WHISPER_SOUND_QUIET_MS: u64 = 180_000;

/// FILETIME ticks (100 ns) per millisecond.
const FILETIME_TICKS_PER_MS: u64 = 10_000;

/// One finalized chat message, as the composition root copies it off the
/// link. Its strings redact their `Debug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    /// The channel byte (the chat channel).
    pub channel: u8,
    /// Who sent it.
    pub sender: Sender,
    /// The accumulated coded text.
    pub text: ChatUnits,
}

/// Why a message did not become a line. A category only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dropped {
    /// The channel byte is at or past `COMM_TYPES`.
    UnknownChannel,
    /// The sender is on the ignore list.
    Ignored,
    /// A name, tag or body is past Eden's bound.
    TooLong,
    /// A part failed the coded-text validation.
    Invalid(Part),
    /// GWToolbox's `block_messages_from_inactive_channels`
    /// (`ChatFilter.cpp` `ShouldBlockByChannel` 641–670): the channel's
    /// filter box is off ([`ChatModel::set_block_inactive`]).
    Inactive,
}

/// Lines dropped, by reason. Counts only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropCounts {
    /// [`Dropped::UnknownChannel`].
    pub unknown_channel: u64,
    /// [`Dropped::Ignored`].
    pub ignored: u64,
    /// [`Dropped::TooLong`].
    pub too_long: u64,
    /// [`Dropped::Invalid`].
    pub invalid: u64,
    /// [`Dropped::Inactive`].
    pub inactive: u64,
}

/// One row of the log: its channel and the string it shows. `Copy`; no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatLine {
    /// Arrival order, from 0, never reused.
    pub seq: u64,
    /// The channel (colours, filter).
    pub comm: CommType,
    /// The composed line in the string service.
    pub handle: WireHandle,
    /// When it arrived, `FILETIME` (UTC, 100 ns since 1601), which a shown
    /// timestamp formats. 0: unknown.
    pub received: u64,
}

impl ChatLine {
    /// The key a control draws.
    pub const fn key(&self) -> StringKey {
        StringKey::Wire(self.handle)
    }
}

/// A row kept across worlds ([`ChatModel::kept`]): its channel, its
/// composed units (private: only this crate reads them) and its arrival.
/// `Debug` prints no unit.
#[derive(Clone, PartialEq, Eq)]
pub struct KeptLine {
    /// The channel.
    pub comm: CommType,
    units: Vec<u16>,
    /// `FILETIME` of arrival.
    pub received: u64,
}

impl std::fmt::Debug for KeptLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeptLine")
            .field("comm", &self.comm)
            .field("units", &self.units.len())
            .finish_non_exhaustive()
    }
}

/// Where composed lines go: the string service, or a test's fake.
pub trait WireSink {
    /// Keeps `text` until [`WireSink::release`]; see
    /// [`StringService::submit_wire`].
    fn submit(&mut self, text: WireText) -> WireHandle;
    /// The line left the log.
    fn release(&mut self, handle: WireHandle);
}

impl WireSink for StringService {
    fn submit(&mut self, text: WireText) -> WireHandle {
        self.submit_wire(text)
    }

    fn release(&mut self, handle: WireHandle) {
        StringService::release(self, handle);
    }
}

/// The names whose lines are dropped on receipt. The client keeps them in the friend table;
/// Eden's composition root copies that table's ignored character names in
/// ([`IgnoreList::replace`], `crate::friends::FriendTable`). Names compare unit for unit
/// (Assumed, `friends::same`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct IgnoreList {
    names: Vec<ChatUnits>,
}

impl IgnoreList {
    /// Adds a name.
    pub fn add(&mut self, name: ChatUnits) {
        if !self.names.contains(&name) {
            self.names.push(name);
        }
    }

    /// Whether `name` is ignored.
    pub fn contains(&self, name: &ChatUnits) -> bool {
        self.names.contains(name)
    }

    /// The list becomes `names` (the friend table's ignored characters).
    pub fn replace(&mut self, names: impl IntoIterator<Item = ChatUnits>) {
        self.names.clear();
        for name in names {
            self.add(name);
        }
    }
}

impl std::fmt::Debug for IgnoreList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IgnoreList { .. }")
    }
}

/// The chat model. See the module docs.
#[derive(Default)]
pub struct ChatModel {
    lines: VecDeque<ChatLine>,
    /// Each line's composed units, as `lines` (the keep across a character
    /// change, [`ChatModel::kept`]; the client's log holds them).
    texts: VecDeque<Vec<u16>>,
    next_seq: u64,
    /// `StoC 89`'s slot → name.
    players: BTreeMap<u16, ChatUnits>,
    ignores: IgnoreList,
    observing: bool,
    /// Channels whose rows are hidden (the `Filters` checkboxes).
    filtered: Vec<CommType>,
    /// A filtered channel's lines are not kept
    /// ([`Dropped::Inactive`]).
    block_inactive: bool,
    dropped: DropCounts,
    /// The log's whisper-notification table: sender → its last whisper, ms.
    whispers_heard: Vec<(ChatUnits, u64)>,
    /// Sounds the model asked for since the last [`ChatModel::take_sounds`].
    sounds: Vec<u32>,
}

impl std::fmt::Debug for ChatModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatModel")
            .field("lines", &self.lines.len())
            .field("players", &self.players.len())
            .field("observing", &self.observing)
            .field("dropped", &self.dropped)
            .finish_non_exhaustive()
    }
}

impl ChatModel {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// One finalized message: composed, kept and returned, or dropped with
    /// its reason (module docs, steps 1–5).
    ///
    /// # Errors
    ///
    /// [`Dropped`]: the category, counted in [`ChatModel::dropped`].
    pub fn receive(
        &mut self,
        incoming: &Incoming,
        sink: &mut impl WireSink,
    ) -> Result<ChatLine, Dropped> {
        let result = self.compose(incoming);
        let (comm, units) = match result {
            Ok(ok) => ok,
            Err(reason) => {
                let count = match reason {
                    Dropped::UnknownChannel => &mut self.dropped.unknown_channel,
                    Dropped::Ignored => &mut self.dropped.ignored,
                    Dropped::TooLong => &mut self.dropped.too_long,
                    Dropped::Invalid(_) => &mut self.dropped.invalid,
                    Dropped::Inactive => &mut self.dropped.inactive,
                };
                *count = count.saturating_add(1);
                return Err(reason);
            }
        };
        let line = self.push_line(comm, units, crate::player_stats::filetime_now(), sink);
        // A received whisper sounds.
        if comm == CommType::Whisper
            && let Sender::External { name, .. } = &incoming.sender
            && self.whisper_heard(name, line.received.div_euclid(FILETIME_TICKS_PER_MS))
        {
            self.sounds.push(WHISPER_SOUND);
        }
        Ok(line)
    }

    /// A player whisper: the whisper sound, then the line (template `0x66d` with the sender and
    /// the text, composed by `crate::friends::whisper::line`) on chat channel 14. The reply
    /// name is kept by the edit (`sent::RecentWhispers`). No ignore list applies here (the
    /// filter is pref `0x55`'s).
    ///
    /// # Errors
    ///
    /// [`Dropped::TooLong`] for a name past [`MAX_NAME_UNITS`] or a line
    /// past [`MAX_BODY_UNITS`]; [`Dropped::Invalid`] for a line the grammar
    /// refuses. Counted in [`ChatModel::dropped`].
    pub fn receive_whisper(
        &mut self,
        sender: &ChatUnits,
        line: Vec<u16>,
        sink: &mut impl WireSink,
    ) -> Result<ChatLine, Dropped> {
        if sender.len() > MAX_NAME_UNITS || line.len() > MAX_BODY_UNITS {
            self.dropped.too_long = self.dropped.too_long.saturating_add(1);
            return Err(Dropped::TooLong);
        }
        if !line::valid(&line) {
            self.dropped.invalid = self.dropped.invalid.saturating_add(1);
            return Err(Dropped::Invalid(Part::Composed));
        }
        let line = self.push_line(
            CommType::Whisper,
            line,
            crate::player_stats::filetime_now(),
            sink,
        );
        if self.whisper_heard(sender, line.received.div_euclid(FILETIME_TICKS_PER_MS)) {
            self.sounds.push(WHISPER_SOUND);
        }
        Ok(line)
    }

    /// Keeps a composed line: submitted, numbered, the oldest released at
    /// [`CHAT_LOG_SIZE`].
    fn push_line(
        &mut self,
        comm: CommType,
        units: Vec<u16>,
        received: u64,
        sink: &mut impl WireSink,
    ) -> ChatLine {
        let line = ChatLine {
            seq: self.next_seq,
            comm,
            handle: sink.submit(WireText::from_wire(units.clone())),
            received,
        };
        self.next_seq = self.next_seq.saturating_add(1);
        if self.lines.len() >= CHAT_LOG_SIZE
            && let Some(oldest) = self.lines.pop_front()
        {
            self.texts.pop_front();
            sink.release(oldest.handle);
        }
        self.lines.push_back(line);
        self.texts.push_back(units);
        line
    }

    /// The rows as a keep (oldest first): their channels, composed units and
    /// arrival times, for [`ChatModel::restore`] in the next world.
    pub fn kept(&self) -> Vec<KeptLine> {
        self.lines
            .iter()
            .zip(&self.texts)
            .map(|(line, units)| KeptLine {
                comm: line.comm,
                units: units.clone(),
                received: line.received,
            })
            .collect()
    }

    /// A keep's rows appended as rows of this log, their arrival times kept.
    pub fn restore(&mut self, kept: &[KeptLine], sink: &mut impl WireSink) {
        for k in kept {
            self.push_line(k.comm, k.units.clone(), k.received, sink);
        }
    }

    /// Whether a whisper from `name` sounds: drops the senders quiet for
    /// [`WHISPER_SOUND_QUIET_MS`], then `true` (play) iff `name` is not among them; either way
    /// `name`'s time becomes `now_ms`.
    pub fn whisper_heard(&mut self, name: &ChatUnits, now_ms: u64) -> bool {
        self.whispers_heard
            .retain(|(_, at)| now_ms < at.saturating_add(WHISPER_SOUND_QUIET_MS));
        if let Some((_, at)) = self.whispers_heard.iter_mut().find(|(n, _)| n == name) {
            *at = now_ms;
            false
        } else {
            self.whispers_heard.push((name.clone(), now_ms));
            true
        }
    }

    /// The sounds asked for since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.sounds)
    }

    fn compose(&self, incoming: &Incoming) -> Result<(CommType, Vec<u16>), Dropped> {
        let comm = CommType::from_wire(incoming.channel).ok_or(Dropped::UnknownChannel)?;
        if self.block_inactive && self.is_inactive(comm) {
            return Err(Dropped::Inactive);
        }
        if incoming.text.len() > MAX_BODY_UNITS {
            return Err(Dropped::TooLong);
        }
        let ignored = |name: &ChatUnits| self.ignores.contains(name);
        let player_name = match &incoming.sender {
            Sender::System | Sender::Agent { .. } => None,
            Sender::Slot(slot) | Sender::PlayerSlot(slot) => self.players.get(slot),
            Sender::External { name, guild_tag } => {
                if name.len() > MAX_NAME_UNITS || guild_tag.len() > MAX_TAG_UNITS {
                    return Err(Dropped::TooLong);
                }
                if ignored(name) {
                    return Err(Dropped::Ignored);
                }
                None
            }
        };
        if let Sender::Agent { name } = &incoming.sender
            && name.len() > MAX_NAME_UNITS
        {
            return Err(Dropped::TooLong);
        }
        if player_name.is_some_and(ignored) {
            return Err(Dropped::Ignored);
        }
        // A text that does not parse stays as it came, and `compose` drops it.
        let affixed = match incoming.sender {
            Sender::System | Sender::Slot(_) => self.name_slots(&incoming.text),
            _ => None,
        };
        let units = line::compose(
            comm,
            &incoming.sender,
            affixed.as_ref().unwrap_or(&incoming.text),
            player_name,
            self.observing,
        )
        .map_err(Dropped::Invalid)?;
        Ok((comm, units))
    }

    /// A `94` text with its slot numbers made names ([`affix::affix_names`]); `None` when it
    /// does not parse.
    pub fn name_slots(&self, text: &ChatUnits) -> Option<ChatUnits> {
        let mut text = text.units().to_vec();
        text.push(eden_text::TERM_FINAL);
        let mut units = affix::affix_names(&text, |slot| self.coded_player_name(slot))?;
        units.pop();
        Some(ChatUnits::from_wire(units))
    }

    /// The coded name of player slot `slot` (template `0xaa9` around the name,
    /// `crate::agent_text::names::player_name`); `None` for an empty or unknown slot.
    fn coded_player_name(&self, slot: u32) -> Option<Vec<u16>> {
        let name = self.players.get(&u16::try_from(slot).ok()?)?;
        crate::agent_text::names::player_name(name.units()).map(|coded| coded.units().to_vec())
    }

    /// For `crate::qol::toast`: a received message as a
    /// toast trigger — guild (`9`), alliance (`0`) and team (`11`) chat —
    /// with the sender's name and guild tag and the words (`None` for words
    /// that need the string tables: the caller decodes the received line,
    /// `qol::toast::ChatBody::Decoded`), and the sender's player slot (the
    /// caller drops its own). `None` for another channel, the system or an
    /// agent.
    #[must_use]
    pub fn toast_line(
        &self,
        incoming: &Incoming,
    ) -> Option<(
        crate::qol::toast::Trigger,
        Option<crate::qol::toast::ChatText>,
        Option<u16>,
    )> {
        use crate::qol::toast::{ChatText, Trigger, literal_text};
        let trigger = match CommType::from_wire(incoming.channel)? {
            CommType::Guild => Trigger::Guild,
            CommType::Alliance => Trigger::Alliance,
            CommType::Group => Trigger::Team,
            _ => return None,
        };
        let plain = |u: &ChatUnits| {
            let units: Vec<u16> = u.units().iter().copied().take_while(|&c| c != 0).collect();
            String::from_utf16_lossy(&units)
        };
        let (sender, guild, slot) = match &incoming.sender {
            Sender::Slot(slot) | Sender::PlayerSlot(slot) => {
                (plain(self.players.get(slot)?), None, Some(*slot))
            }
            Sender::External { name, guild_tag } => {
                let tag = plain(guild_tag);
                (plain(name), (!tag.is_empty()).then_some(tag), None)
            }
            Sender::System | Sender::Agent { .. } => return None,
        };
        let text = literal_text(incoming.text.units()).map(|message| ChatText {
            sender,
            guild,
            message,
        });
        Some((trigger, text, slot))
    }

    /// The rows, oldest first.
    pub fn lines(&self) -> impl ExactSizeIterator<Item = &ChatLine> {
        self.lines.iter()
    }

    /// The rows shown now: those whose channel is not filtered
    /// (a filtered row is hidden, never removed).
    pub fn shown(&self) -> impl Iterator<Item = &ChatLine> {
        self.lines
            .iter()
            .filter(|l| !self.filtered.contains(&l.comm))
    }

    /// Hides or shows `comm`'s rows (a `Filters` checkbox).
    pub fn set_filtered(&mut self, comm: CommType, filtered: bool) {
        self.filtered.retain(|&c| c != comm);
        if filtered {
            self.filtered.push(comm);
        }
    }

    /// Whether `comm`'s rows are hidden.
    pub fn is_filtered(&self, comm: CommType) -> bool {
        self.filtered.contains(&comm)
    }

    /// GWToolbox's `block_messages_from_inactive_channels`
    /// (off): with it on, a line on a channel whose filter box is off is
    /// dropped on receipt ([`Dropped::Inactive`]), not kept hidden.
    pub const fn set_block_inactive(&mut self, on: bool) {
        self.block_inactive = on;
    }

    /// `ShouldBlockByChannel`: `comm`'s filter flag (Allies shares Group's,
    /// [`CommType::filter_flag`]) is a filtered channel's.
    fn is_inactive(&self, comm: CommType) -> bool {
        comm.filter_flag()
            .is_some_and(|flag| self.filtered.iter().any(|c| c.filter_flag() == Some(flag)))
    }

    /// `StoC 89`: the name in player slot `slot`, until the slot's next one:
    /// `StoC 90` empties the row but keeps its name, which the line that the
    /// player left still needs. Past [`MAX_PLAYER_NAMES`] or
    /// [`MAX_NAME_UNITS`] it is not kept.
    pub fn set_player(&mut self, slot: u16, name: ChatUnits) {
        if name.len() > MAX_NAME_UNITS
            || (self.players.len() >= MAX_PLAYER_NAMES && !self.players.contains_key(&slot))
        {
            return;
        }
        self.players.insert(slot, name);
    }

    /// The ignore list ([`IgnoreList`]).
    pub fn ignores_mut(&mut self) -> &mut IgnoreList {
        &mut self.ignores
    }

    /// Observer mode: `97` on chat channel 11 uses template `0x66c`.
    pub fn set_observing(&mut self, observing: bool) {
        self.observing = observing;
    }

    /// Lines dropped so far, by reason.
    pub fn dropped(&self) -> DropCounts {
        self.dropped
    }

    /// Empties the log, releasing every row.
    pub fn clear(&mut self, sink: &mut impl WireSink) {
        for line in self.lines.drain(..) {
            sink.release(line.handle);
        }
        self.texts.clear();
    }
}
