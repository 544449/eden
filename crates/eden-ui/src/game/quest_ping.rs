//! `/quest`: GWToolbox's quest ping, decoded quest
//! text included. The one place the active quest's decoded name and current
//! objective leave this crate, and only as the body of the user's own
//! party-chat send (the `/quest` surface).
//!
//! | GWToolbox (`Modules/ChatCommands.cpp`, `origin/dev` `ef67cdc8c`) | Here |
//! |---|---|
//! | `QuestPing::Init` (2101–2109): the active quest's id, coded name and coded objectives | the host's [`PingKeys`] (`eden_cli::world_ui::hud::quests`) |
//! | `QuestPing::Update` (2111–2134), after the async decode | [`mint`]: nothing while a key is pending, then the three lines at once |
//! | `swprintf(print_buf[128], L"Current Quest: %s", name)` → `SendChat('#', …)` | line 1, when the decoded name is not empty |
//! | `ctre::match<LR"(\{s\}([^\{]+))">(objectives)` → `L" - %s"` | line 2, only when the **whole** decoded objectives text is one open step ([`current_objective`]) |
//! | `swprintf(url_buf[64], L"%SGame_link:Quest_%d", WikiUrl(L""), id)` | line 3, when the decoded name is not empty (`eden_client::quest_path::qol::wiki_url`) |
//! | GWCA `Chat::SendChat(char, const wchar_t*)` (`Source/ChatMgr.cpp` 587–602): `len > 120 ? 120 : len`, then `'#'` in front | each body cut at [`SEND_CHAT_UNITS`] after the `swprintf` buffer's own cut |
//!
//! **`ctre::match` is a whole-input match, not a search** (GWToolbox uses
//! `ctre::search` where it means one, e.g. `HallOfMonumentsModule.cpp:315`).
//! So a status text with a done step before the open one (`{sc}A{s}B`), or
//! with two open steps, sends **no** objective line; only a text that is
//! `{s}` and then one run with no `{` does. `{s}` / `{sc}` are the client's
//! step tokens (`eden_client::quest_log::STEP_TOKENS`).
//!
//! **Truncation.** `swprintf` with a count, on overflow, keeps `count − 1`
//! units and terminates (UCRT `common_vsprintf`, no-flags arm: `buffer
//! [buffer_count − 1] = '\0'; return -2`), and GWToolbox sends the buffer
//! whatever the return. GWCA then keeps 120. So a line's body is its first
//! 120 UTF-16 units and the wire text `'#'` plus those: 121 units, the chat
//! edit's own cap (`eden_client::chat::compose::INPUT_MAX_UNITS`), under
//! `CtoS 100`'s `0x8a`. A cut may split a surrogate pair, as the client's
//! does.
//!
//! **Where Eden's text differs:** GWToolbox formats the decoded `wstring`,
//! markup tags and all; Eden's resolved text has its markup already applied, so
//! a body is [`plain_text`]'s (tags dropped, a break a `'\n'`). A body ends at
//! a NUL, as `%s` of `c_str()` does. And Eden waits for both keys before
//! sending any line, so the three always go in GWToolbox's order; GWToolbox's
//! `Update` could send the name and link a frame before the objective if the
//! two decodes landed apart.
//!
//! **The hand-off.** [`QuestPing`] is sealed: its field is private, it is
//! minted only by [`mint`], it is not `Clone`, and its `Debug` prints
//! `QuestPing { .. }` (no unit, no length, no line count). Its one reader,
//! [`QuestPing::into_party_lines`], consumes it; the one caller moves each
//! line into the chat request (`eden_cli::world_ui::chat_cmds`), so the text
//! is dropped here once the send is handed over. A source-grep test pins
//! both counts.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) `ChatCommands.cpp`
//! and GWCA `ChatMgr.cpp`.

use eden_client::chat::channel::designator;
use eden_client::quest_log::STEP_TOKENS;
use eden_client::ui_strings::StringKey;

use super::strings::{StringState, Strings, plain_text};

/// `wchar_t print_buf[128]`: `swprintf` keeps 127 units and the NUL.
pub const PRINT_BUF_UNITS: usize = 127;
/// `wchar_t url_buf[64]`.
pub const URL_BUF_UNITS: usize = 63;
/// GWCA `Chat::SendChat`: `len > 120 ? 120 : len`.
pub const SEND_CHAT_UNITS: usize = 120;
/// Line 1's format, before the name.
pub const NAME_PREFIX: &str = "Current Quest: ";
/// Line 2's format, before the objective.
pub const OBJECTIVE_PREFIX: &str = " - ";

/// What `QuestPing::Init` keeps, as string keys: the quest id and the keys of
/// its coded name and objectives (`None`: empty or not a valid coded string,
/// which GWToolbox's empty `wstring()` matches). Handles only, no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PingKeys {
    /// `quest->quest_id`.
    pub quest: u32,
    /// `quest->name`.
    pub name: Option<StringKey>,
    /// `quest->objectives`.
    pub objectives: Option<StringKey>,
}

/// `/quest`'s lines, decoded (module docs: sealed, consumed by value).
pub struct QuestPing {
    lines: Vec<Vec<u16>>,
}

impl std::fmt::Debug for QuestPing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QuestPing { .. }")
    }
}

impl QuestPing {
    /// The party-chat lines, in order, each `'#'` and its body (`CtoS 100`'s
    /// text, agent 0). **The one reader**: called only by the chat request's
    /// hand-off (module docs).
    #[must_use]
    pub fn into_party_lines(self) -> Vec<Vec<u16>> {
        self.lines
    }
}

/// A key's decoded text: `None` while it is pending; empty for no key or a
/// failed one (GWToolbox's empty `wstring()`).
fn decoded(strings: &mut Strings, key: Option<StringKey>) -> Option<String> {
    let Some(key) = key else {
        return Some(String::new());
    };
    match strings.get(key) {
        StringState::Pending => None,
        StringState::Ready(text) => {
            let mut plain = plain_text(&text);
            // `%s` of `c_str()` stops at a NUL.
            if let Some(nul) = plain.find('\0') {
                plain.truncate(nul);
            }
            Some(plain)
        }
        StringState::Failed(_) => Some(String::new()),
    }
}

/// `ctre::match<LR"(\{s\}([^\{]+))">`: the whole text is `{s}` and then one
/// non-empty run with no `{`; the run.
#[must_use]
pub fn current_objective(objectives: &str) -> Option<&str> {
    let [open, _] = STEP_TOKENS;
    objectives
        .strip_prefix(open)
        .filter(|rest| !rest.is_empty() && !rest.contains('{'))
}

/// One `SendChat('#', buf)`: the body cut at its `swprintf` buffer
/// (`buffer_units`), then at GWCA's 120, after the designator.
fn party_line(body: &str, buffer_units: usize) -> Vec<u16> {
    std::iter::once(designator::PARTY)
        .chain(body.encode_utf16().take(buffer_units).take(SEND_CHAT_UNITS))
        .collect()
}

/// `QuestPing::Update`: `None` while either key is pending; then the lines,
/// in GWToolbox's order (none for an empty name and no single open step).
pub fn mint(strings: &mut Strings, keys: PingKeys) -> Option<QuestPing> {
    let name = decoded(strings, keys.name)?;
    let objectives = decoded(strings, keys.objectives)?;
    let mut lines = Vec::new();
    if !name.is_empty() {
        lines.push(party_line(
            &[NAME_PREFIX, name.as_str()].concat(),
            PRINT_BUF_UNITS,
        ));
    }
    if let Some(step) = current_objective(&objectives) {
        lines.push(party_line(
            &[OBJECTIVE_PREFIX, step].concat(),
            PRINT_BUF_UNITS,
        ));
    }
    if !name.is_empty() {
        let url = eden_client::quest_path::qol::wiki_url(keys.quest);
        lines.push(party_line(&url, URL_BUF_UNITS));
    }
    Some(QuestPing { lines })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::panic,
        clippy::expect_used,
        clippy::indexing_slicing,
        reason = "test assertions"
    )]

    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::{Landed, StringError, WireHandle};

    use super::*;

    const NAME: StringKey = StringKey::Wire(WireHandle(1));
    const OBJECTIVES: StringKey = StringKey::Wire(WireHandle(2));

    fn keys(name: Option<StringKey>, objectives: Option<StringKey>) -> PingKeys {
        PingKeys {
            quest: 212,
            name,
            objectives,
        }
    }

    /// `key` asked for and landed as `text`.
    fn land(strings: &mut Strings, key: StringKey, text: &str) {
        let _ = strings.get(key);
        crate::game::test_support::land(strings, key, RichText::from_text(text));
    }

    fn lines(ping: QuestPing) -> Vec<String> {
        ping.into_party_lines()
            .iter()
            .map(|l| String::from_utf16_lossy(l))
            .collect()
    }

    /// Both decoded, one open step: the name, the objective and the wiki
    /// link, in `Update`'s order, each a `'#'` line. Catches a line out of
    /// order, a lost designator or a wrong prefix.
    #[test]
    fn three_party_lines_in_gwtoolboxs_order() {
        let mut s = Strings::default();
        land(&mut s, NAME, "Sentinel Quest");
        land(&mut s, OBJECTIVES, "{s}Find the sentinel.");
        let ping = mint(&mut s, keys(Some(NAME), Some(OBJECTIVES))).expect("both landed");
        assert_eq!(
            lines(ping),
            [
                "#Current Quest: Sentinel Quest",
                "# - Find the sentinel.",
                "#https://wiki.guildwars.com/wiki/Game_link:Quest_212",
            ]
        );
    }

    /// `ctre::match` is anchored at both ends: only a whole text of `{s}` and
    /// one `{`-free run is an objective. A done step first, two open steps, a
    /// bare token, a done-only text and an untokened one send no objective
    /// line (the name and link still go). Catches a search for the first `{s}`
    /// run, or `{sc}` taken as open.
    #[test]
    fn the_objective_line_needs_the_whole_text_to_be_one_open_step() {
        assert_eq!(
            current_objective("{s}Talk to Ezekiel."),
            Some("Talk to Ezekiel.")
        );
        assert_eq!(
            current_objective("{s}a\nb"),
            Some("a\nb"),
            "a newline is not an open brace"
        );
        for text in [
            "{sc}Kill the boss.{s}Talk to Ezekiel.",
            "{s}Talk to Ezekiel.{s}Then the boss.",
            "{s}",
            "{sc}Kill the boss.",
            "Talk to Ezekiel.",
            "",
        ] {
            assert_eq!(current_objective(text), None, "{text:?}");
        }
        let mut s = Strings::default();
        land(&mut s, NAME, "Q");
        land(&mut s, OBJECTIVES, "{sc}Kill the boss.{s}Talk to Ezekiel.");
        let ping = mint(&mut s, keys(Some(NAME), Some(OBJECTIVES))).expect("landed");
        let sent = lines(ping);
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent.iter().all(|l| !l.contains("Ezekiel")), "{sent:?}");
    }

    /// A name long enough to pass both cuts: the body is its first 120
    /// units (GWCA), not 127 (`swprintf`), so the line is 121 with `'#'`,
    /// the chat edit's cap. The objective is cut the same way. Catches the
    /// `swprintf` cut alone, or no cut (the wire's `0x8a` would refuse a longer
    /// body).
    #[test]
    fn a_long_name_is_cut_at_send_chats_120_units() {
        let mut s = Strings::default();
        let long = "N".repeat(200);
        land(&mut s, NAME, &long);
        land(
            &mut s,
            OBJECTIVES,
            &["{s}", "o".repeat(200).as_str()].concat(),
        );
        let sent = mint(&mut s, keys(Some(NAME), Some(OBJECTIVES)))
            .expect("landed")
            .into_party_lines();
        assert_eq!(sent[0].len(), 1 + SEND_CHAT_UNITS);
        assert_eq!(sent[0].len(), eden_client::chat::compose::INPUT_MAX_UNITS);
        let want: String = [NAME_PREFIX, long.as_str()]
            .concat()
            .chars()
            .take(120)
            .collect();
        assert_eq!(String::from_utf16_lossy(&sent[0][1..]), want);
        assert_eq!(sent[1].len(), 1 + SEND_CHAT_UNITS, "the objective too");
        assert!(
            sent.iter()
                .all(|l| l.len() < eden_client::chat::compose::WIRE_MAX_UNITS)
        );
    }

    /// `Update` waits for the decode: nothing while either key is pending.
    /// A failed key is an empty `wstring()`: a failed name sends neither the
    /// name nor the link, but a decoded objective still goes; no keys at all
    /// send nothing. Catches a send before the decode, or a failed key waited
    /// on forever.
    #[test]
    fn it_waits_for_the_decode_and_a_failed_key_is_empty() {
        let mut s = Strings::default();
        assert!(
            mint(&mut s, keys(Some(NAME), Some(OBJECTIVES))).is_none(),
            "both pending"
        );
        land(&mut s, NAME, "Q");
        assert!(
            mint(&mut s, keys(Some(NAME), Some(OBJECTIVES))).is_none(),
            "objectives pending"
        );
        let epoch = s.epoch();
        s.land(Landed {
            key: NAME,
            epoch,
            result: Err(StringError::Malformed),
        });
        land(&mut s, OBJECTIVES, "{s}Go.");
        let ping = mint(&mut s, keys(Some(NAME), Some(OBJECTIVES))).expect("landed");
        assert_eq!(lines(ping), ["# - Go."]);
        let none = mint(&mut s, keys(None, None)).expect("nothing to wait for");
        assert!(none.into_party_lines().is_empty(), "no quest, no lines");
    }

    /// The sealed type's `Debug` holds no text, no length and no line
    /// count. Catches a derived `Debug`.
    #[test]
    fn the_ping_debug_prints_nothing_of_the_text() {
        let mut s = Strings::default();
        land(&mut s, NAME, "Sentinel Quest");
        let ping = mint(&mut s, keys(Some(NAME), None)).expect("landed");
        assert_eq!(format!("{ping:?}"), "QuestPing { .. }");
    }

    /// The hand-off, structurally: `fn into_party_lines` is defined
    /// once, here, and called (outside this file's tests) only by the chat
    /// request in `eden-hud`'s `world_ui/chat_cmds.rs`; `mint` is called only
    /// by the quest host. Catches a second reader or a second consumer (a log,
    /// a store) of the decoded lines.
    #[test]
    fn quest_ping_has_one_reader_called_once() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/");
        let mut files = Vec::new();
        crate::game::test_support::walk_sources(crates, &mut files);
        let here = std::path::Path::new(file!())
            .file_name()
            .expect("a file name")
            .to_owned();
        let reader = ["fn into_party", "_lines("].concat();
        let call = [".into_party", "_lines("].concat();
        let minting = ["quest_ping::", "mint("].concat();
        let (mut defined, mut called, mut minted) = (Vec::new(), Vec::new(), Vec::new());
        for (path, text) in &files {
            let name = path
                .strip_prefix(crates)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                if line.contains(&reader) {
                    defined.push(name.clone());
                }
                if line.contains(&call) && path.file_name() != Some(here.as_os_str()) {
                    called.push(name.clone());
                }
                if line.contains(&minting) {
                    minted.push(name.clone());
                }
            }
        }
        assert_eq!(defined, ["eden-ui/src/game/quest_ping.rs"]);
        assert_eq!(called, ["eden-hud/src/world_ui/chat_cmds.rs"]);
        assert_eq!(minted, ["eden-hud/src/world_ui/hud/quests.rs"]);
    }
}
