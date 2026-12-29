//! GWToolbox's chat filter categories (`Modules/ChatFilter.cpp`
//! `ShouldIgnore(message, sender)` 266–669, settings `ChatFilter.h`): a chat
//! message whose coded text belongs to a category whose switch is on is not
//! logged. The test reads only the message's code units (its first word,
//! fixed word runs and the `0x10a` / `0x10b` / `0x10f` argument segments);
//! nothing is decoded.
//!
//! GWToolbox runs it on `kPrintChatMessage`, `kLogChatMessage`,
//! `kPlayerChatMessage` and `kWriteToChatLog`; Eden runs it once per message
//! the link delivers, before the chat model (`eden-cli`'s `chat_feed`).
//!
//! The "hide messages from these players" list
//! (`IsAuthorBlocked`) and the content words per channel
//! (`ShouldIgnoreByContent`) are [`ContentFilter`], over the Options lists
//! (`crate::qol::lists`), with `TextUtils::RemoveDiacritics`
//! (`diacritics`).
//!
//! The regular expressions (`std::wregex`, the
//! `icnsbxage` flags) through the `regex` crate:
//! [`compile_pattern`]; `regex` has no backreferences or lookaround, and the
//! POSIX / awk / grep grammars (`b x a g e`) are not supported (the row is
//! skipped and its list cell says so, [`PatternError`]).
//!
//! **Not ported**: the ignore list half of `ShouldIgnoreBySender` (Eden's chat
//! model applies the ignore list on its own),
//! `block_messages_from_inactive_channels` and the programmatic suppressions
//! (`BlockMessageForMs`). `IsInChallengeMission` (`AreaInfo::type ==
//! Challenge`) is the caller's [`Context::challenge`]; Eden does not read the
//! region type yet, so the host passes `false` (only the faction messages'
//! challenge arm reads it).
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatFilter.cpp`
//! (`origin/dev` `090f4ef59`, MIT). Channel numbers are the client's
//! (`chat::CommType`); GWCA names are labels only.

/// The 31 category switches, `ChatFilter::Settings`' names and defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct ChatFilterPrefs {
    /// `self_drop_rare`.
    pub self_drop_rare: bool,
    /// `self_drop_common`.
    pub self_drop_common: bool,
    /// `ally_drop_rare`.
    pub ally_drop_rare: bool,
    /// `ally_drop_common`.
    pub ally_drop_common: bool,
    /// `ally_pickup_rare`.
    pub ally_pickup_rare: bool,
    /// `ally_pickup_common`.
    pub ally_pickup_common: bool,
    /// `player_pickup_rare`.
    pub player_pickup_rare: bool,
    /// `player_pickup_common`.
    pub player_pickup_common: bool,
    /// `guild_announcement`.
    pub guild_announcement: bool,
    /// `hoh_messages`.
    pub hoh: bool,
    /// `favor`.
    pub favor: bool,
    /// `you_have_been_playing_for`.
    pub playing_for: bool,
    /// `player_has_achieved_title`.
    pub title: bool,
    /// `faction_gain`.
    pub faction: bool,
    /// `item_cannot_be_used`.
    pub item_cannot_be_used: bool,
    /// `invalid_target`.
    pub invalid_target: bool,
    /// `inventory_is_full`.
    pub inventory_full: bool,
    /// `opening_chest_messages`.
    pub opening_chests: bool,
    /// `item_already_identified`.
    pub already_identified: bool,
    /// `not_enough_energy`.
    pub not_enough_energy: bool,
    /// `skill_points`.
    pub skill_points: bool,
    /// `pvp_messages`.
    pub pvp: bool,
    /// `ninerings`.
    pub nine_rings: bool,
    /// `lunars`.
    pub lunars: bool,
    /// `challenge_mission_messages`.
    pub challenge: bool,
    /// `noonehearsyou`.
    pub no_one_hears: bool,
    /// `away`.
    pub away: bool,
    /// `salvage_messages`.
    pub salvage: bool,
    /// `ashes_dropped`.
    pub ashes: bool,
    /// `targetting_messages_from_me`.
    pub targeting_mine: bool,
    /// `targetting_messages_from_others`.
    pub targeting_others: bool,
}

impl ChatFilterPrefs {
    /// Every category off: the Chat Filter module off.
    pub const NONE: Self = Self {
        self_drop_rare: false,
        self_drop_common: false,
        ally_drop_rare: false,
        ally_drop_common: false,
        ally_pickup_rare: false,
        ally_pickup_common: false,
        player_pickup_rare: false,
        player_pickup_common: false,
        guild_announcement: false,
        hoh: false,
        favor: false,
        playing_for: false,
        title: false,
        faction: false,
        item_cannot_be_used: false,
        invalid_target: false,
        inventory_full: false,
        opening_chests: false,
        already_identified: false,
        not_enough_energy: false,
        skill_points: false,
        pvp: false,
        nine_rings: false,
        lunars: false,
        challenge: false,
        no_one_hears: false,
        away: false,
        salvage: false,
        ashes: false,
        targeting_mine: false,
        targeting_others: false,
    };
}

impl Default for ChatFilterPrefs {
    /// `ChatFilter.h`: four categories on, the rest off.
    fn default() -> Self {
        Self {
            pvp: true,
            nine_rings: true,
            lunars: true,
            no_one_hears: true,
            ..Self::NONE
        }
    }
}

/// What the test reads besides the message.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context<'a> {
    /// The message's sender is the playing character
    /// (`IsCurrentPlayerName(sender)`).
    pub sender_is_me: bool,
    /// `GW::PlayerMgr::GetPlayerNumber`.
    pub player_number: Option<u32>,
    /// `GW::PlayerMgr::GetPlayerName`, code units.
    pub player_name: Option<&'a [u16]>,
    /// `IsInChallengeMission`.
    pub challenge: bool,
}

/// The argument segment markers (`GetFirstSegment`, `GetSecondSegment`,
/// `GetNumericSegment`'s defaults).
mod mark {
    pub(super) const SECOND: u16 = 0x10b;
    pub(super) const NUMBER: u16 = 0x10f;
    /// A word above this starts a coded id.
    pub(super) const WORD_BASE: u16 = 0x100;
    /// A coded id's word continues while this bit is set.
    pub(super) const CONTINUES: u16 = 0x8000;
}

/// `L"\xba9\x107"`: a player name argument.
const PLAYER_NAME_TOKEN: [u16; 2] = [0xba9, 0x107];
/// `IsRare`: a gold item's name colour word.
const GOLD_NAME: u16 = 0xa40;
/// `rare_item_names`: Glob of Ectoplasm, Obsidian Shard, Lockpick.
const RARE_ITEM_NAMES: [&[u16]; 3] = [
    &[0x22d9, 0xe7b8, 0xe9dd, 0x2322],
    &[0x22ea, 0xfda9, 0xde53, 0x2d16],
    &[0x8101, 0x730e],
];
/// `encoded_ashes_names`.
const ASHES_NAMES: [&[u16]; 18] = [
    &[0x6c1f],
    &[0x6c21],
    &[0x6c22],
    &[0x6c23],
    &[0x6c24],
    &[0x6c25],
    &[0x6c26],
    &[0x6c27],
    &[0x6c28],
    &[0x6c29],
    &[0x6c2a],
    &[0x6c2b],
    &[0x6c2c],
    &[0x8101, 0x45d1],
    &[0x8101, 0x45d2],
    &[0x8101, 0x6b78],
    &[0x8101, 0x7325],
    &[0x8102, 0x5f7f],
];

/// The `0x8101` lunar fortunes' words after it: a rocket or popper, the
/// lucky aura, 100 gold, the lunar blessing, bad luck.
const LUNAR_FORTUNES: [[u16; 4]; 5] = [
    [0x6649, 0xa2f9, 0xbbfa, 0x3c27],
    [0x664b, 0xdbab, 0x9f4c, 0x6742],
    [0x6648, 0xb765, 0xbc0d, 0x1f73],
    [0x664c, 0xd634, 0x91f8, 0x76ef],
    [0x664a, 0xefb8, 0xde25, 0x0363],
];

/// The unit at `i`, the C string's terminator past the end.
fn at(s: &[u16], i: usize) -> u16 {
    s.get(i).copied().unwrap_or(0)
}

/// `GetSegmentLength`: the words of the coded id at the start of `s`
/// (0 unless it starts above `0x100`).
fn segment_length(s: &[u16]) -> usize {
    if at(s, 0) <= mark::WORD_BASE {
        return 0;
    }
    s.iter()
        .position(|&w| w & mark::CONTINUES == 0)
        .map_or(s.len(), |end| end.saturating_add(1))
}

/// `GetSegment(s, identifier)`: what follows the first `identifier` (`wcschr`
/// stops at a terminator).
fn segment(s: &[u16], identifier: u16) -> Option<&[u16]> {
    let end = s.iter().position(|&w| w == 0).unwrap_or(s.len());
    let found = s.get(..end)?.iter().position(|&w| w == identifier)?;
    s.get(found.saturating_add(1)..)
}

/// `wcsncmp(a, b, n) == 0`.
fn same_prefix(left: &[u16], right: &[u16], count: usize) -> bool {
    for i in 0..count {
        let (l, r) = (at(left, i), at(right, i));
        if l != r {
            return false;
        }
        if l == 0 {
            return true;
        }
    }
    true
}

/// `FullMatch(s, msg)`: `s` starts with `msg`.
fn full_match(s: &[u16], msg: &[u16]) -> bool {
    msg.iter().enumerate().all(|(i, &w)| at(s, i) == w)
}

/// `IsRare`: a gold item, or Ectoplasm, Obsidian Shard or a Lockpick.
fn is_rare(item: Option<&[u16]>) -> bool {
    let Some(item) = item else {
        return false;
    };
    if at(item, 0) == GOLD_NAME {
        return true;
    }
    let Some(name) = segment(item, eden_text::PARAM_SEGMENT_FIRST) else {
        return false;
    };
    let n = segment_length(name);
    RARE_ITEM_NAMES.iter().any(|cmp| same_prefix(name, cmp, n))
}

/// `IsAshes`.
fn is_ashes(item: Option<&[u16]>) -> bool {
    let Some(item) = item else {
        return false;
    };
    let n = segment_length(item);
    ASHES_NAMES.iter().any(|cmp| same_prefix(item, cmp, n))
}

/// `IsPlayerNameToken`.
fn is_player_name_token(s: Option<&[u16]>) -> bool {
    s.is_some_and(|s| s.starts_with(&PLAYER_NAME_TOKEN))
}

/// `IsCurrentPlayerName(s)`: `s` starts with the player's name.
fn is_current_player_name(ctx: &Context<'_>, s: &[u16]) -> bool {
    ctx.player_name
        .is_some_and(|name| !name.is_empty() && same_prefix(name, s, name.len()))
}

/// `GetNumericSegment(s, identifier)`.
fn numeric_segment(s: &[u16], identifier: u16) -> u32 {
    segment(s, identifier).map_or(0, |found| {
        u32::from(at(found, 0)).wrapping_sub(u32::from(mark::WORD_BASE))
    })
}

impl ChatFilterPrefs {
    /// `ShouldIgnore(message, sender)`'s category arms: whether a message
    /// with these code units is not logged.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per message, as GWToolbox's switch"
    )]
    pub fn blocks(&self, message: &[u16], ctx: &Context<'_>) -> bool {
        let rest = message.get(1..).unwrap_or_default();
        let targeting = if ctx.sender_is_me {
            self.targeting_mine
        } else {
            self.targeting_others
        };
        match at(message, 0) {
            0x0314 => self.guild_announcement,
            0x4c32 | 0x089b | 0x0add => self.item_cannot_be_used,
            0x076f | 0x0781 | 0x0782 | 0x0783 | 0x0778 => targeting,
            0x07cc => {
                full_match(
                    rest,
                    &[0x962d, 0xfeb5, 0x1d08, 0x10a, 0xac2, 0x101, 0x164, 0x1],
                ) && self.lunars
            }
            0x07e0 | 0x07df => self.ally_pickup_common,
            0x07f0 => {
                let item = segment(message, mark::SECOND);
                if is_ashes(item.and_then(|i| segment(i, eden_text::PARAM_SEGMENT_FIRST))) {
                    self.ashes
                } else if is_player_name_token(segment(message, eden_text::PARAM_SEGMENT_FIRST)) {
                    false
                } else if is_rare(item) {
                    self.self_drop_rare
                } else {
                    self.self_drop_common
                }
            }
            0x07f1 => {
                let number = numeric_segment(message, mark::NUMBER);
                let for_player = if number == 0 {
                    message
                        .windows(PLAYER_NAME_TOKEN.len())
                        .position(|w| w == PLAYER_NAME_TOKEN)
                        .and_then(|at| message.get(at.saturating_add(PLAYER_NAME_TOKEN.len())..))
                        .is_some_and(|name| is_current_player_name(ctx, name))
                } else {
                    ctx.player_number == Some(number)
                };
                match (for_player, is_rare(segment(message, mark::SECOND))) {
                    (true, true) => self.self_drop_rare,
                    (true, false) => self.self_drop_common,
                    (false, true) => self.ally_drop_rare,
                    (false, false) => self.ally_drop_common,
                }
            }
            0x07f2 => {
                is_ashes(
                    segment(message, eden_text::PARAM_SEGMENT_FIRST)
                        .and_then(|s| segment(s, eden_text::PARAM_SEGMENT_FIRST)),
                ) && self.ashes
            }
            0x07f6 => {
                if is_rare(segment(message, eden_text::PARAM_SEGMENT_FIRST)) {
                    self.ally_pickup_rare
                } else {
                    self.ally_pickup_common
                }
            }
            0x07fc => {
                if is_rare(segment(message, eden_text::PARAM_SEGMENT_FIRST)) {
                    self.player_pickup_rare
                } else {
                    self.player_pickup_common
                }
            }
            0x0816 | 0x0817 => self.skill_points,
            0x087b | 0x087c => self.no_one_hears,
            0x087d => self.away,
            0x088e | 0x08a5 | 0x08a6 | 0x08a7 | 0x08ab | 0x08c1 | 0x08c2 | 0x08c3 | 0x08c4 => {
                self.invalid_target
            }
            0x089c | 0x089d | 0x089e | 0x08a0 => self.opening_chests,
            0x08a8 | 0x08a9 => self.not_enough_energy,
            0x08aa => self.inventory_full,
            0x52c3 => full_match(rest, &[0xde9c, 0xcd2f, 0x78e4, 0x101]) && self.challenge,
            0x6c9c => {
                full_match(rest, &[0x866f, 0xb8d2, 0x5a20, 0x101])
                    && (self.faction || (self.challenge && ctx.challenge))
            }
            0x6d4d => {
                full_match(rest, &[0xdd4e, 0xb502, 0x71ce, 0x101])
                    && (self.faction || (self.challenge && ctx.challenge))
            }
            0x7bf4 | 0x7bf5 => self.playing_for,
            0x8101 => self.blocks_8101(rest),
            0x8102 => match at(rest, 0) {
                0x1443 | 0x23e2 | 0x23e5 | 0x23e6 => self.title,
                0x42ad => targeting,
                0x4650 | 0x4651 => self.pvp,
                0x223b => self.hoh,
                0x23e3 | 0x23e4 => self.favor,
                0x29f1 | 0x3dca | 0x4684 | 0x4685 => self.item_cannot_be_used,
                _ => false,
            },
            0x8103 => at(rest, 0) == 0x09cd && self.item_cannot_be_used,
            0x0ad2 => self.already_identified,
            0x0ad7 => self.salvage,
            _ => false,
        }
    }

    /// The `0x8101` arm (`rest`: the words after it).
    fn blocks_8101(&self, rest: &[u16]) -> bool {
        match at(rest, 0) {
            0x1867..=0x186d | 0x1526 | 0x1529..=0x152c | 0x39cd => return self.nine_rings,
            0x03e3 | 0x06fd => return self.invalid_target,
            0x72eb => return self.opening_chests,
            0x7b91 | 0x7b92 => return self.favor,
            0x7c3e => return self.item_cannot_be_used,
            _ => {}
        }
        LUNAR_FORTUNES.iter().any(|f| full_match(rest, f)) && self.lunars
    }
}

mod diacritics;
#[cfg(test)]
mod tests;

/// The content and author switches
/// (`ChatFilter.h` 59–67).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct ContentPrefs {
    /// `messagebycontent` (off).
    pub by_content: bool,
    /// `filter_channel_local` (on).
    pub local: bool,
    /// `filter_channel_guild` (off).
    pub guild: bool,
    /// `filter_channel_team` (off).
    pub team: bool,
    /// `filter_channel_trade` (on).
    pub trade: bool,
    /// `filter_channel_alliance` (off).
    pub alliance: bool,
    /// `filter_channel_emotes` (off).
    pub emotes: bool,
    /// `messagebyauthor` (off).
    pub by_author: bool,
}

impl ContentPrefs {
    /// The switches as `prefs` holds them.
    #[must_use]
    pub fn from_prefs(prefs: &crate::options::OptionsPrefs) -> Self {
        use crate::options::{EdenPref as P, PrefId};
        let on = |p: P| prefs.get(PrefId::Eden(p)) != 0;
        // The Chat Filter module off: no content or author filter.
        if !on(P::ChatFilterModule) {
            return Self::default();
        }
        Self {
            by_content: on(P::ChatFilterByContent),
            local: on(P::ChatContentLocal),
            guild: on(P::ChatContentGuild),
            team: on(P::ChatContentTeam),
            trade: on(P::ChatContentTrade),
            alliance: on(P::ChatContentAlliance),
            emotes: on(P::ChatContentEmotes),
            by_author: on(P::ChatFilterByAuthor),
        }
    }

    /// `ShouldFilterByChannel(channel)` (726–744): GWCA's `Channel`
    /// numbers (`CommType`'s).
    #[must_use]
    pub const fn filters_channel(&self, channel: u8) -> bool {
        use crate::chat::CommType as C;
        match channel {
            c if c == C::All as u8 => self.local,
            c if c == C::Guild as u8 => self.guild,
            c if c == C::Group as u8 => self.team,
            c if c == C::Trade as u8 => self.trade,
            c if c == C::Alliance as u8 => self.alliance,
            c if c == C::Emote as u8 => self.emotes,
            _ => false,
        }
    }
}

/// `ToLower` per character (assumed: `std::tolower(c, std::locale)` over the
/// classic locale; Eden lowers every letter Unicode knows).
fn to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// `ParseBuffer(text, words)` (121–134): each non-empty line,
/// `RemoveDiacritics(ToLower(line))`.
fn parse_word(line: &str) -> Option<String> {
    (!line.is_empty()).then(|| diacritics::remove(&to_lower(line)))
}

/// Why a pattern row is skipped (`ParseBuffer` 136–194
/// logs "Cannot parse regular expression" and goes on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternError {
    /// The pattern does not compile (`std::regex_error`; Eden: the `regex`
    /// crate's syntax — no backreferences, no lookaround).
    Invalid,
    /// A syntax flag (`b`, `x`, `a`, `g`, `e`: POSIX basic / extended, awk,
    /// grep, egrep) Eden cannot honour: only the ECMAScript-like default is
    /// supported, so the row is skipped rather than read in another syntax.
    Syntax(char),
}

/// The flags `ParseBuffer` reads that pick another grammar.
const SYNTAX_FLAGS: [char; 5] = ['b', 'x', 'a', 'g', 'e'];

/// One compiled regular expression row (its `regex` stays private to this module).
#[derive(Clone)]
pub struct Pattern(regex::Regex);

impl Pattern {
    /// `std::regex_search(sanitized, r)`.
    fn search(&self, text: &str) -> bool {
        self.0.is_match(text)
    }
}

/// `ParseBuffer`'s one line: `RemoveDiacritics` first; `/pattern/flags`
/// when it starts with `/` and has a later `/`, else the whole line as the
/// pattern; `i` = case-insensitive, `s` (ECMAScript), `n` (no captures) and
/// `c` (collate) change nothing Eden matches with, a syntax flag skips the
/// row, any other letter is ignored (GWToolbox's `default: break`).
/// `Ok(None)` for an empty line.
///
/// # Errors
///
/// [`PatternError`] when the row cannot be used.
pub fn compile_pattern(line: &str) -> Result<Option<Pattern>, PatternError> {
    if line.is_empty() {
        return Ok(None);
    }
    let line = diacritics::remove(line);
    let (body, flags) = match line.rfind('/') {
        Some(last) if line.starts_with('/') && last != 0 => (
            line.get(1..last).unwrap_or(""),
            line.get(last.saturating_add(1)..).unwrap_or(""),
        ),
        _ => (line.as_str(), ""),
    };
    if let Some(f) = flags.chars().find(|c| SYNTAX_FLAGS.contains(c)) {
        return Err(PatternError::Syntax(f));
    }
    regex::RegexBuilder::new(body)
        .case_insensitive(flags.contains('i'))
        .build()
        .map(|r| Some(Pattern(r)))
        .map_err(|_| PatternError::Invalid)
}

/// The pattern list compiled once per change (GWToolbox re-parses only when
/// the box is edited, `timer_parse_regexes`); the filter is rebuilt every
/// frame, the patterns are not.
#[derive(Clone, Debug, Default)]
pub struct PatternSet {
    rows: Vec<crate::qol::lists::Row>,
    patterns: Vec<Pattern>,
}

impl PatternSet {
    /// The compiled rows of `rows`, recompiled only when they changed.
    pub fn update(&mut self, rows: &[crate::qol::lists::Row]) -> &[Pattern] {
        if self.rows != rows {
            self.rows = rows.to_vec();
            self.patterns = rows
                .iter()
                .filter_map(|r| {
                    compile_pattern(crate::qol::lists::text_at(r, 0))
                        .ok()
                        .flatten()
                })
                .collect();
        }
        &self.patterns
    }
}

/// The error a pattern row shows in its list cell, if it is skipped.
#[must_use]
pub fn pattern_error(line: &str) -> Option<PatternError> {
    compile_pattern(line).err()
}

/// GWToolbox's content and author filters over
/// the lists' rows (one word or name a row; GWToolbox's one per line).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ContentFilter {
    prefs: ContentPrefs,
    /// `bycontent_words`.
    words: Vec<String>,
    /// `byauthor_words`.
    authors: Vec<String>,
    /// `bycontent_regex` (the rows that compile).
    patterns: Vec<Pattern>,
}

impl std::fmt::Debug for Pattern {
    /// A pattern may name a player: never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pattern(..)")
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Eq for Pattern {}

impl std::fmt::Debug for ContentFilter {
    /// The names are personal data: counted, never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentFilter")
            .field("prefs", &self.prefs)
            .field("words", &self.words.len())
            .field("authors", &self.authors.len())
            .field("patterns", &self.patterns.len())
            .finish()
    }
}

/// `L"\x108\x107"`: a player's literal message.
const PLAYER_MESSAGE: [u16; 2] = [0x108, 0x107];
/// `L"\x8102\xEFE\x107"`: the other literal form `ShouldIgnoreByContent`
/// reads (657–660).
const PLAYER_MESSAGE_2: [u16; 3] = [0x8102, 0x0efe, 0x107];
/// A literal's start and end marks.
const LITERAL_START: u16 = 0x107;
/// `0x76b`: a generic message with a sender segment (`ShouldIgnore` 324).
const GENERIC_WITH_SENDER: u16 = 0x76b;

impl ContentFilter {
    /// The filter for `prefs` over the words and players lists' rows.
    #[must_use]
    pub fn new(
        prefs: ContentPrefs,
        words: &[crate::qol::lists::Row],
        authors: &[crate::qol::lists::Row],
    ) -> Self {
        let read = |rows: &[crate::qol::lists::Row]| {
            rows.iter()
                .filter_map(|r| parse_word(crate::qol::lists::text_at(r, 0)))
                .collect()
        };
        Self {
            prefs,
            words: read(words),
            authors: read(authors),
            patterns: Vec::new(),
        }
    }

    /// With the pattern list's rows (a row that does
    /// not compile is skipped, as `ParseBuffer` skips it).
    #[must_use]
    pub fn with_patterns(self, rows: &[crate::qol::lists::Row]) -> Self {
        self.with_compiled(PatternSet::default().update(rows))
    }

    /// With patterns already compiled ([`PatternSet`]).
    #[must_use]
    pub fn with_compiled(mut self, patterns: &[Pattern]) -> Self {
        self.patterns = patterns.to_vec();
        self
    }

    /// `IsAuthorBlocked(sender)` (290–303): `RemoveDiacritics(ToLower(
    /// SanitizePlayerName(sender)))` equals a listed name.
    #[must_use]
    pub fn author_blocked(&self, sender: &[u16]) -> bool {
        if !self.prefs.by_author || self.authors.is_empty() {
            return false;
        }
        let name = String::from_utf16_lossy(&crate::qol::attention::sanitize_name(sender));
        let normalised = diacritics::remove(&to_lower(&name));
        self.authors.contains(&normalised)
    }

    /// `ShouldIgnore(message, channel, sender)`'s parts beyond the
    /// categories: the sender's name (`ShouldIgnoreBySender`), a `0x76b`
    /// message's sender segment, and, in a channel whose box is ticked,
    /// the content (`ShouldIgnoreByContent` 646–700: the words, then the
    /// regular expressions).
    #[must_use]
    pub fn blocks(&self, message: &[u16], channel: u8, sender: Option<&[u16]>) -> bool {
        if sender.is_some_and(|s| self.author_blocked(s)) {
            return true;
        }
        if message.first() == Some(&GENERIC_WITH_SENDER)
            && let Some(name) = literal(message)
            && self.author_blocked(name)
        {
            return true;
        }
        self.prefs.filters_channel(channel) && self.content_blocked(message)
    }

    /// `ShouldIgnoreByContent`'s word test.
    fn content_blocked(&self, message: &[u16]) -> bool {
        if !self.prefs.by_content {
            return false;
        }
        if !(message.starts_with(&PLAYER_MESSAGE) || message.starts_with(&PLAYER_MESSAGE_2)) {
            return false;
        }
        let Some(text) = literal(message).filter(|t| !t.is_empty()) else {
            return false;
        };
        // The message: diacritics first, then lower case (690–691); the
        // words the other way round (`ParseBuffer`).
        let sanitized = diacritics::remove(&String::from_utf16_lossy(text));
        let lowercase = to_lower(&sanitized);
        // The patterns (697–701) search the sanitized text, case kept.
        self.words.iter().any(|w| lowercase.contains(w.as_str()))
            || self.patterns.iter().any(|p| p.search(&sanitized))
    }
}

/// The units after the first `0x107` up to the next `0x1` (or the end).
fn literal(message: &[u16]) -> Option<&[u16]> {
    let start = message
        .iter()
        .position(|&u| u == LITERAL_START)?
        .saturating_add(1);
    let rest = message.get(start..)?;
    let end = rest
        .iter()
        .position(|&u| u == eden_text::TERM_INTERMEDIATE)
        .unwrap_or(rest.len());
    rest.get(..end)
}
