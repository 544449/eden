//! Chat message assembly: `93` text chunks accumulated until one of the
//! `94`–`97` finalizes names the sender.
//!
//! # The one bound retail does not have
//!
//! Retail's accumulator grows by `len + 1` per chunk
//! with **no cap and no chunk counter**, and resets only on a finalize.
//! A peer that never finalizes grows
//! it without limit. Eden caps it at [`MAX_CHAT_TEXT_UNITS`] — an Eden
//! choice, not a retail number: past the cap the pending text is discarded,
//! the message that finalizes it is dropped whole (never truncated: half a
//! coded string is not a coded string) and [`ChatAccumulator::overflowed`]
//! counts it. The next message starts clean.
//!
//! # What is not here
//!
//! Validation of the coded text, the ignore list,
//! sender-name affixes and resolution are the client's, above this crate.
//! This module only pairs chunks with their sender.
//! Nothing here logs, and every string type redacts its `Debug`.

pub mod send;

use crate::game::typed::{
    AgentId, ChatText, CommChannel, GameMessage, GuildTag, SYSTEM_SENDER_SLOT, SenderName,
};

/// The most UTF-16 units Eden accumulates for one chat message: 32 of
/// `93`'s largest chunk (`wstr[122]`, 121 units + NUL). **Eden's bound**;
/// retail has none (module docs).
pub const MAX_CHAT_TEXT_UNITS: usize = 32 * CHUNK_UNITS;

/// `93`'s field, `wstr[122]` (`0x7a17`): the most units one chunk carries.
const CHUNK_UNITS: usize = 122;

/// Who a finalize names as the sender.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ChatSender {
    /// `94` with [`SYSTEM_SENDER_SLOT`]: the system.
    System,
    /// `94` with a player-table slot (`89`'s `player`).
    Slot(u16),
    /// `95`: an agent and its name.
    Agent {
        /// The sending agent.
        agent: AgentId,
        /// Its name.
        name: SenderName,
    },
    /// `96`: a sender outside the instance.
    External {
        /// The name.
        name: SenderName,
        /// The guild tag (empty when none).
        guild_tag: GuildTag,
    },
    /// `97`: a player-table slot (the player-chat templates).
    PlayerSlot(u16),
}

/// One assembled chat message. `Debug` redacts the text and any name.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct ChatMessage {
    /// The receive channel.
    pub channel: CommChannel,
    /// The sender.
    pub sender: ChatSender,
    /// The accumulated coded text, chunk after chunk.
    pub text: ChatText,
}

/// Collects `93` chunks and yields a [`ChatMessage`] at each finalize.
#[derive(Default)]
pub struct ChatAccumulator {
    pending: Vec<u16>,
    over_cap: bool,
    overflowed: u64,
}

impl core::fmt::Debug for ChatAccumulator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChatAccumulator")
            .field("pending_units", &self.pending.len())
            .field("over_cap", &self.over_cap)
            .field("overflowed", &self.overflowed)
            .finish()
    }
}

impl ChatAccumulator {
    /// Feeds one typed message; a finalize returns the message it completes.
    /// Non-chat messages are ignored.
    pub fn push(&mut self, message: &GameMessage) -> Option<ChatMessage> {
        let (channel, sender) = match message {
            GameMessage::ChatChunk(chunk) => {
                self.append(&chunk.0);
                return None;
            }
            GameMessage::ChatFinalize { player, channel } => {
                let sender = if *player == SYSTEM_SENDER_SLOT {
                    ChatSender::System
                } else {
                    ChatSender::Slot(*player)
                };
                (*channel, sender)
            }
            GameMessage::ChatFinalizeAgent {
                agent,
                channel,
                name,
            } => (
                *channel,
                ChatSender::Agent {
                    agent: *agent,
                    name: name.clone(),
                },
            ),
            GameMessage::ChatFinalizeExternal {
                channel,
                name,
                guild_tag,
            } => (
                *channel,
                ChatSender::External {
                    name: name.clone(),
                    guild_tag: guild_tag.clone(),
                },
            ),
            GameMessage::ChatFinalizePlayer { player, channel } => {
                (*channel, ChatSender::PlayerSlot(*player))
            }
            _ => return None,
        };
        let text = std::mem::take(&mut self.pending);
        if std::mem::take(&mut self.over_cap) {
            self.overflowed = self.overflowed.saturating_add(1);
            return None;
        }
        Some(ChatMessage {
            channel,
            sender,
            text: ChatText(text),
        })
    }

    /// Messages dropped at [`MAX_CHAT_TEXT_UNITS`].
    #[must_use]
    pub const fn overflowed(&self) -> u64 {
        self.overflowed
    }

    /// Units pending (not yet finalized).
    #[must_use]
    pub fn pending_units(&self) -> usize {
        self.pending.len()
    }

    fn append(&mut self, units: &[u16]) {
        if self.over_cap {
            return;
        }
        if self.pending.len().saturating_add(units.len()) > MAX_CHAT_TEXT_UNITS {
            // Discard, don't truncate: the finalize drops the message.
            self.pending.clear();
            self.over_cap = true;
            return;
        }
        self.pending.extend_from_slice(units);
    }
}

#[cfg(test)]
mod tests;
