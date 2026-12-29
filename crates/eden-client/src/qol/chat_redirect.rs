//! GWToolbox's chat redirects (`ChatSettings.cpp` `OnUIMessage`
//! and the checkboxes 565–569, `upstream/dev` `e49e6ad6f`; each default off,
//! `ChatSettings.h` 79–85). Local display only; nothing is sent.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`RedirectPrefs::npc_bubbles_as_chat`], [`monolog_as_emote`] | "Show NPC speech bubbles in emote channel": `kAgentSpeechBubble` (Eden's `165 NotifyMonolog`) from an agent with no login number and a message of 3 units or more → `WriteChatEnc(CHANNEL_EMOTE, message, GetAgentEncName(agent))` (the bubble itself stays) |
//! | [`RedirectPrefs::npc_dialog_to_emote`], [`npc_line_channel`] | "Redirect NPC dialog to emote channel": `kDialogueMessage` (`158 NotifyDialogue`) consumed and written to `CHANNEL_EMOTE` with its sender; `kWriteToChatLogWithSender` (`StoC 95`) on `CHANNEL_GROUP` or `CHANNEL_ALLIES` moved to `CHANNEL_EMOTE` |
//! | [`RedirectPrefs::whisper_echo_to_whisper`], [`whisper_echo_channel`] | "Redirect outgoing whispers to whisper channel": `kWriteToChatLog` on `CHANNEL_GLOBAL` whose first unit is `0x76e` (string `0x66e`, the outgoing whisper's echo) moved to `CHANNEL_WHISPER` |
//!
//! [`player_bubble`] decides whether a player's chat line (`StoC 97`, GWCA's
//! `kPlayerChatMessage`) raises a speech bubble over the player, and for how
//! long ([`PLAYER_BUBBLE_MS`]). "Hide all friendly speech bubbles" is
//! `world_ui/agent_dialogue.rs`'s
//!
//! Source: transcribed from GWToolbox++ `ChatSettings.{h,cpp}` (MIT). GWCA's message names are
//! cited only as GWToolbox's hook points; Eden acts on the `StoC` messages beside them.
//! GWCA names are labels only.

use crate::chat::channel::CommType;
use crate::chat::{ChatUnits, Incoming, Sender};

/// GWToolbox's `wcslen(message) >= 3` (a shout skill's bubble is shorter).
pub const MIN_MONOLOG_UNITS: usize = 3;

/// The three switches (each default off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "three independent switches")]
pub struct RedirectPrefs {
    /// `npc_speech_bubbles_as_chat`.
    pub npc_bubbles_as_chat: bool,
    /// `redirect_npc_messages_to_emote_chat`.
    pub npc_dialog_to_emote: bool,
    /// `redirect_outgoing_whisper_to_whisper_channel`.
    pub whisper_echo_to_whisper: bool,
}

/// `kWriteToChatLogWithSender`'s channel: Group or Allies becomes Emote
/// while `on`.
#[must_use]
pub const fn npc_line_channel(channel: u8, on: bool) -> u8 {
    if on && (channel == CommType::Group as u8 || channel == CommType::Allies as u8) {
        CommType::Emote as u8
    } else {
        channel
    }
}

/// `kWriteToChatLog`'s channel: the outgoing whisper's echo on Global
/// (`line`, its coded text) becomes Whisper while `on`.
#[must_use]
pub fn whisper_echo_channel(channel: u8, line: &[u16], on: bool) -> u8 {
    if on && channel == CommType::Global as u8 && crate::chat::system_text::is_whisper_echo(line) {
        CommType::Whisper as u8
    } else {
        channel
    }
}

/// Whether a monolog (`text`, coded) from an agent becomes an emote line:
/// on, not a player's (`login_number` 0), and `wcslen` 3 or more.
#[must_use]
pub fn monolog_as_emote(player: bool, text: &[u16], on: bool) -> bool {
    let len = text.iter().position(|&u| u == 0).unwrap_or(text.len());
    on && !player && len >= MIN_MONOLOG_UNITS
}

/// The emote line a monolog becomes: `WriteChatEnc(CHANNEL_EMOTE, message,
/// GetAgentEncName(agent))`, the speaker's coded `name` as the sender (none
/// known: an empty one).
#[must_use]
pub fn monolog_line(name: Option<&crate::ui_strings::WireText>, text: Vec<u16>) -> Incoming {
    Incoming {
        channel: CommType::Emote as u8,
        sender: Sender::Agent {
            name: ChatUnits::from_wire(name.map_or_default(|n| n.units().to_vec())),
        },
        text: ChatUnits::from_wire(text),
    }
}

/// A player's bubble lasts `3000` ms from creation (then the 1 s fade), not the
/// reading time a `165` monolog gets.
pub const PLAYER_BUBBLE_MS: u32 = 3000;

/// The channels whose player lines get a bubble.
const PLAYER_BUBBLE_CHANNELS: u32 =
    1 << CommType::Allies as u32 | 1 << CommType::All as u32 | 1 << CommType::Group as u32;

/// A player's line on `channel` raises a bubble over the player's agent on
/// Allies, All and Group, except in an explorable area of a map carrying the
/// mission flags bit `0x40000` (the PvP team maps, [`MISSION_TEAM_FLAG`]). The
/// host still needs the player's agent (none: no bubble). `hide`: GWToolbox's
/// "Hide player chat speech bubbles" (`ChatSettings.cpp` 395-405 re-sends the
/// line without its bubble).
///
/// [`MISSION_TEAM_FLAG`]: crate::agent_text::filter::MISSION_TEAM_FLAG
#[must_use]
pub fn player_bubble(
    channel: u8,
    map: Option<crate::agent_text::filter::MissionMap>,
    mission_flags: u32,
    hide: bool,
) -> bool {
    use crate::agent_text::filter::{MISSION_TEAM_FLAG, MissionMap};
    let on_channel = u32::from(channel) <= CommType::Group as u32
        && PLAYER_BUBBLE_CHANNELS & (1 << u32::from(channel)) != 0;
    let pvp = map == Some(MissionMap::Explorable) && mission_flags & MISSION_TEAM_FLAG != 0;
    on_channel && !pvp && !hide
}

#[cfg(test)]
mod tests {
    use super::{
        CommType, monolog_as_emote, npc_line_channel, player_bubble, whisper_echo_channel,
    };
    use crate::agent_text::filter::{MISSION_TEAM_FLAG, MissionMap};

    /// All, Allies and Group bubble; Guild, Trade and Whisper do not; a PvP
    /// team map's explorable area does not; the hide switch does not. Fails
    /// when Guild bubbles.
    #[test]
    fn a_player_line_bubbles_on_all_allies_and_group_only() {
        let out = Some(MissionMap::Outpost);
        for c in [CommType::All, CommType::Allies, CommType::Group] {
            assert!(player_bubble(c as u8, out, 0, false), "{c:?}");
        }
        for c in [
            CommType::Guild,
            CommType::Trade,
            CommType::Whisper,
            CommType::Emote,
        ] {
            assert!(!player_bubble(c as u8, out, 0, false), "{c:?}");
        }
        let all = CommType::All as u8;
        assert!(!player_bubble(
            all,
            Some(MissionMap::Explorable),
            MISSION_TEAM_FLAG,
            false
        ));
        assert!(player_bubble(
            all,
            Some(MissionMap::Outpost),
            MISSION_TEAM_FLAG,
            false
        ));
        assert!(player_bubble(all, Some(MissionMap::Explorable), 0, false));
        assert!(!player_bubble(all, out, 0, true), "hidden");
        assert!(!player_bubble(200, out, 0, false));
    }

    /// Group and Allies move to Emote while on; other channels never.
    /// Fails when Allies is left out.
    #[test]
    fn npc_lines_move_from_group_and_allies_to_emote() {
        let (group, allies, guild) = (
            CommType::Group as u8,
            CommType::Allies as u8,
            CommType::Guild as u8,
        );
        let emote = CommType::Emote as u8;
        assert_eq!(npc_line_channel(group, true), emote);
        assert_eq!(npc_line_channel(allies, true), emote);
        assert_eq!(npc_line_channel(guild, true), guild);
        assert_eq!(npc_line_channel(group, false), group);
    }

    /// The echo (string `0x66e`) on Global moves to Whisper; another Global
    /// line, or the switch off, stays. Fails when the echo test is dropped.
    #[test]
    fn the_whisper_echo_moves_to_the_whisper_channel() {
        let global = CommType::Global as u8;
        let echo = eden_text::encode_u32(crate::chat::system_text::WHISPER_ECHO_TEXT);
        let mut line = echo.clone();
        line.extend([0x10a, 0x108, 0x107, u16::from(b'x'), 0x1, 0x1]);
        assert_eq!(
            whisper_echo_channel(global, &line, true),
            CommType::Whisper as u8
        );
        assert_eq!(whisper_echo_channel(global, &[0x8102, 0x1], true), global);
        assert_eq!(whisper_echo_channel(global, &line, false), global);
    }

    /// A monolog of 3 units or more from a non-player, with the switch on.
    /// Fails when the length bound is dropped.
    #[test]
    fn a_monolog_needs_three_units_and_a_non_player() {
        assert!(monolog_as_emote(false, &[0x8101, 0x200, 0x300, 0], true));
        assert!(!monolog_as_emote(false, &[0x8101, 0x200, 0, 0x300], true));
        assert!(!monolog_as_emote(true, &[0x8101, 0x200, 0x300], true));
        assert!(!monolog_as_emote(false, &[0x8101, 0x200, 0x300], false));
    }
}
