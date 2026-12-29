//! GWToolbox's chat colours (`Modules/ChatSettings.cpp`): each channel's
//! sender and message colour, and the `@Name` token colours, over Eden's
//! chat.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `DrawChannelColor` rows 506-513: Local, Guild, Team, Trade, Alliance, Whispers, Emotes, Other (GWCA `CHANNEL_ALL` 3, `GUILD` 9, `GROUP` 11, `TRADE` 12, `ALLIANCE` 0, `WHISPER` 14, `EMOTE` 6, `GLOBAL` 10) | [`CHANNELS`] |
//! | GWCA `SetSenderColor` / `SetMessageColor`: the hooked chat name / message colour steps answer the set colour | [`ChatColours::name_colour`], [`ChatColours::message_colour`] |
//! | `GetDefaultColors` (the unhooked functions), "Reset" | the prefs' defaults: `CommType::name_colour` / `message_colour` |
//! | `GameSettings::LoadChannelColor` / `SaveChannelColor` (`{chan}_color_sender` / `_message`) | `EdenChatSender*` / `EdenChatMessage*` |
//! | `chat_token_colors` (33-52) through `OnColorHexOrLabelToColor` (95-107): an `@Name` tag's colour | [`TOKENS`], [`ChatColours::palette`] → `StringService::set_palette` (a value each parse takes) |
//!
//! Channels GWToolbox has no row for keep the client's colours, but GWCA1
//! (`CommType::Type2`), its Twitch lines' channel: the sender in "Twitch
//! Color", the message in the guild's (`TwitchModule.cpp` 367-369, 527).
//! Source: behaviour transcribed from GWToolbox++ (MIT). The channel
//! numbers are the client's (`chat::CommType`); GWCA's
//! `SetSenderColor` / `SetMessageColor` are named only as the hooks GWToolbox
//! uses; Eden answers the colours directly.

#[cfg(test)]
mod tests;

use crate::chat::channel::{COMM_TYPES, CommType};
use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// GWToolbox's channel rows, in its order: the channel, its sender and its
/// message pref.
pub const CHANNELS: [(CommType, EdenPref, EdenPref); 8] = [
    (
        CommType::All,
        EdenPref::ChatSenderLocal,
        EdenPref::ChatMessageLocal,
    ),
    (
        CommType::Guild,
        EdenPref::ChatSenderGuild,
        EdenPref::ChatMessageGuild,
    ),
    (
        CommType::Group,
        EdenPref::ChatSenderTeam,
        EdenPref::ChatMessageTeam,
    ),
    (
        CommType::Trade,
        EdenPref::ChatSenderTrade,
        EdenPref::ChatMessageTrade,
    ),
    (
        CommType::Alliance,
        EdenPref::ChatSenderAlliance,
        EdenPref::ChatMessageAlliance,
    ),
    (
        CommType::Whisper,
        EdenPref::ChatSenderWhispers,
        EdenPref::ChatMessageWhispers,
    ),
    (
        CommType::Emote,
        EdenPref::ChatSenderEmotes,
        EdenPref::ChatMessageEmotes,
    ),
    (
        CommType::Global,
        EdenPref::ChatSenderOther,
        EdenPref::ChatMessageOther,
    ),
];

/// The token rows, in `eden_text::markup::NAMED_COLOURS`' order (GWToolbox's
/// map, alphabetical there, holds the same 18).
pub const TOKENS: [EdenPref; 18] = [
    EdenPref::ChatTokenCinName,
    EdenPref::ChatTokenItemCommon,
    EdenPref::ChatTokenItemEnhance,
    EdenPref::ChatTokenItemUncommon,
    EdenPref::ChatTokenItemRare,
    EdenPref::ChatTokenItemUnique,
    EdenPref::ChatTokenItemUniquePvp,
    EdenPref::ChatTokenItemDull,
    EdenPref::ChatTokenItemBasic,
    EdenPref::ChatTokenItemBonus,
    EdenPref::ChatTokenItemAssign,
    EdenPref::ChatTokenItemCustom,
    EdenPref::ChatTokenItemRestrict,
    EdenPref::ChatTokenItemSell,
    EdenPref::ChatTokenLabel,
    EdenPref::ChatTokenQuest,
    EdenPref::ChatTokenSkillDull,
    EdenPref::ChatTokenWarning,
];

/// The chat's colours as set, ARGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatColours {
    /// Per channel (by number), the sender's.
    pub name: [u32; COMM_TYPES as usize],
    /// Per channel, the message's.
    pub message: [u32; COMM_TYPES as usize],
    /// The `@Name` colours, in `NAMED_COLOURS`' order.
    pub tokens: [u32; 18],
    /// The timestamp's (`timestamps_color`).
    pub timestamp: u32,
}

impl ChatColours {
    /// The colours in `prefs`: GWToolbox's rows from their prefs, every other
    /// channel the client's.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        let mut name = CommType::ALL.map(CommType::name_colour);
        let mut message = CommType::ALL.map(CommType::message_colour);
        for (comm, sender, msg) in CHANNELS {
            let at = usize::from(comm.wire());
            if let Some(slot) = name.get_mut(at) {
                *slot = get(sender);
            }
            if let Some(slot) = message.get_mut(at) {
                *slot = get(msg);
            }
        }
        // GWToolbox's Twitch lines (GWCA1, `TwitchModule.cpp` 367-369, 527):
        // the sender in `irc_chat_color`, the message in the guild's.
        let twitch = usize::from(CommType::Type2.wire());
        let guild = message.get(usize::from(CommType::Guild.wire())).copied();
        if let (Some(slot), Some(guild)) = (message.get_mut(twitch), guild) {
            *slot = guild;
        }
        if let Some(slot) = name.get_mut(twitch) {
            *slot = get(EdenPref::TwitchColour);
        }
        Self {
            name,
            message,
            tokens: TOKENS.map(get),
            timestamp: get(EdenPref::ChatTimestampColour),
        }
    }

    /// The token colours as the palette the string service's parses take
    /// (`crate::ui_strings::StringService::set_palette`).
    #[must_use]
    pub const fn palette(&self) -> eden_text::markup::Palette {
        eden_text::markup::Palette(self.tokens)
    }

    /// `comm`'s sender colour.
    #[must_use]
    pub fn name_colour(&self, comm: CommType) -> u32 {
        self.name
            .get(usize::from(comm.wire()))
            .copied()
            .unwrap_or_else(|| comm.name_colour())
    }

    /// `comm`'s message colour.
    #[must_use]
    pub fn message_colour(&self, comm: CommType) -> u32 {
        self.message
            .get(usize::from(comm.wire()))
            .copied()
            .unwrap_or_else(|| comm.message_colour())
    }
}
