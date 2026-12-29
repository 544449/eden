//! The send side's composition: what sending makes of the typed text. **Built and tested
//! offline only.** Nothing here reaches a connection.
//!
//! ```text
//! typed starts with ! " # $ % / @ -> sent verbatim, no designator
//! else -> designator(TabToCommType(tab)) [+ name ","] + typed
//! local command(typed) -> /wiki, /report, /help (+10 aliases): handled here
//! /armory (OURS) -> the Armory's preview command: never sent
//! agent id -> the manual selection, only for a "/" line
//! ```
//!
//! The typed text and the whisper name are the user's and a
//! third party's, so [`Outgoing`] redacts its `Debug` and this
//! module never logs.
//!
//! **`/wiki`** opens the browser at `wiki.guildwars.com`: its main page, or a
//! search for the text typed after it ([`LocalCommand::Wiki`]). Nothing goes
//! to the game server.

use super::channel::{ChatTab, designator};

#[cfg(test)]
mod tests;

/// The message edit's cap off the whisper tab: `0x79` units.
pub const INPUT_MAX_UNITS: usize = 0x79;

/// The message edit's cap on the whisper tab, before the name: `0x78` units, less the name's
/// length.
pub const WHISPER_INPUT_MAX_UNITS: usize = 0x78;

/// The whisper name edit's cap: `0x14` units.
pub const NAME_MAX_UNITS: usize = 0x14;

/// `CtoS 100`'s text bound: fewer than `0x8a` units on the wire.
pub const WIRE_MAX_UNITS: usize = 0x8a;

/// The command tokenizer's buffer: a token of 122 units or more cannot match.
pub const TOKEN_MAX_UNITS: usize = 0x7a;

/// The seven characters that bypass the designator.
pub const BYPASS: [u16; 7] = [
    designator::ALL,
    designator::WHISPER,
    designator::PARTY,
    designator::TRADE,
    designator::ALLIANCE,
    designator::COMMAND,
    designator::GUILD,
];

/// `,` after a whisper target's name.
const WHISPER_SEPARATOR: u16 = 0x2c;

/// The token separator, U+0020 only.
const SPACE: u16 = 0x20;

/// The three local commands and `/armory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCommand {
    /// `/wiki`: the wiki in the browser (module docs). Nothing is sent.
    Wiki,
    /// `/report` with no argument on the whisper tab: opens the report UI for
    /// the target. Nothing is sent.
    Report,
    /// `/help` or an alias: shows the help. Nothing is sent.
    Help,
    /// `/armory` (**OURS**, GWToolbox's; `crate::armory::ArmoryCommand`):
    /// the Armory's local preview. Not the client's: retail would send the
    /// line, and an Armory command is never sent.
    Armory,
}

/// The `/wiki` token.
pub(crate) const WIKI_TOKEN: &str = "wiki";
/// The `/report` token.
pub(crate) const REPORT_TOKEN: &str = "report";
/// The `/help` tokens: `help` and ten localisations.
pub(crate) const HELP_TOKENS: [&str; 11] = [
    "help",
    "도움",
    "도움줘",
    "aide",
    "hilfe",
    "aiuto",
    "ayuda",
    "幫助",
    "帮助",
    "ヘルプ",
    "pomoc",
];

/// What the send button does with the typed text.
#[derive(Clone, PartialEq, Eq)]
pub enum Outgoing {
    /// Handled by the client; nothing goes out.
    Local(LocalCommand),
    /// `CtoS 100`'s fields. Built, never sent.
    Send {
        /// The agent id field: the manual selection on a `/` line, else 0.
        agent: u32,
        /// The composed text, designator included, no NUL.
        text: Vec<u16>,
    },
}

impl std::fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(command) => f.debug_tuple("Local").field(command).finish(),
            Self::Send { agent, .. } => f
                .debug_struct("Send")
                .field("agent", agent)
                .finish_non_exhaustive(),
        }
    }
}

/// Why the typed text cannot be sent. Kinds only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ComposeError {
    /// Nothing typed.
    #[error("nothing typed")]
    Empty,
    /// The typed text, or the name, is past its edit control's cap.
    #[error("past the input cap")]
    TooLong,
    /// The composed text would not fit `CtoS 100`'s field.
    #[error("past the wire bound")]
    OverWire,
}

/// The local command of a typed line: the leading `/` stripped, the first token cut at the
/// first U+0020 and looked up. A token of [`TOKEN_MAX_UNITS`] or more cannot match. `None`: not
/// a local command, so the line goes to the server unchanged. The lookup is exact (case
/// counts).
pub fn local_command(typed: &[u16], tab: ChatTab) -> Option<LocalCommand> {
    let (&first, rest) = typed.split_first()?;
    if first != designator::COMMAND {
        return None;
    }
    let end = rest.iter().position(|&u| u == SPACE).unwrap_or(rest.len());
    let (token, after) = rest.split_at(end);
    if token.len() >= TOKEN_MAX_UNITS {
        return None;
    }
    // The cursor skips runs of U+0020 only.
    let spaces = after.iter().take_while(|&&u| u == SPACE).count();
    let argument = after.get(spaces..).unwrap_or_default();
    let is = |word: &str| word.encode_utf16().eq(token.iter().copied());
    if is(WIKI_TOKEN) {
        Some(LocalCommand::Wiki)
    } else if is(REPORT_TOKEN) {
        (argument.is_empty() && tab == ChatTab::Whisper).then_some(LocalCommand::Report)
    } else if HELP_TOKENS.iter().any(|w| is(w)) {
        Some(LocalCommand::Help)
    } else if is(crate::armory::ARMORY_COMMAND) {
        Some(LocalCommand::Armory)
    } else {
        None
    }
}

/// The text `CtoS 100` would carry.
fn build_chat_text(tab: ChatTab, typed: &[u16], whisper_name: &[u16]) -> Vec<u16> {
    if typed.first().is_some_and(|c| BYPASS.contains(c)) {
        return typed.to_vec();
    }
    let mut full = vec![tab.designator()];
    if tab == ChatTab::Whisper {
        full.extend_from_slice(whisper_name);
        full.push(WHISPER_SEPARATOR);
    }
    full.extend_from_slice(typed);
    full
}

/// Sending the typed line, without the GM step: the local commands first, then the composed
/// line and its agent id. `selected` is the manual selection, if any.
///
/// # Errors
///
/// [`ComposeError`]: empty, past an input cap, or past the wire bound.
pub fn compose(
    tab: ChatTab,
    typed: &[u16],
    whisper_name: &[u16],
    selected: Option<u32>,
) -> Result<Outgoing, ComposeError> {
    if typed.is_empty() {
        return Err(ComposeError::Empty);
    }
    let input_cap = if tab == ChatTab::Whisper {
        WHISPER_INPUT_MAX_UNITS.saturating_sub(whisper_name.len())
    } else {
        INPUT_MAX_UNITS
    };
    if typed.len() > input_cap || whisper_name.len() > NAME_MAX_UNITS {
        return Err(ComposeError::TooLong);
    }
    if let Some(command) = local_command(typed, tab) {
        return Ok(Outgoing::Local(command));
    }
    let text = build_chat_text(tab, typed, whisper_name);
    if text.len() >= WIRE_MAX_UNITS {
        return Err(ComposeError::OverWire);
    }
    let agent = if typed.first() == Some(&designator::COMMAND) {
        selected.unwrap_or(0)
    } else {
        0
    };
    Ok(Outgoing::Send { agent, text })
}
