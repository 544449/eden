//! GWToolbox's quest-log and world-map quest QOL rules: the double click on a
//! quest row, and the quest's wiki page.
//!
//! | GWToolbox (`9f86760fe`) | Here |
//! |---|---|
//! | `OnQuestLogRow_UICallback` (`Modules/QuestModule.cpp:68-86`): a click on a quest row less than 250 ms after the last one is a double click (the second click's quest) | [`DoubleClick`] |
//! | `HoveredQuestContextMenu`'s wiki (`Widgets/WorldMapWidget.cpp:302-309`): `WikiUrl("") + "Game_link:Quest_" + id` | [`wiki_url`] |
//! | `GuiUtils::WikiUrl` (`Utils/GuiUtils.cpp:254-264`): the prefix, then the title through `SanitizeWikiUrl` (`:300-303`) and `TextUtils::UrlEncode(…, '_')` (`Utils/TextUtils.cpp:221-256`) | [`page_url`] |
//!
//! # Where Eden's rules replace GWToolbox's
//!
//! - **No `RemoveDiacritics`.** GWToolbox folds accented letters to ASCII before encoding
//!   (`TextUtils.cpp:509`, a table); Eden percent-encodes every non-ASCII byte of the UTF-8
//!   title, which the wiki resolves to the same title. Assumed: a page whose wiki title is
//!   the accent-free spelling may need the wiki's redirect.
//! - **No 255-byte cap**: GWToolbox's `char out[256]` truncates a long title; Eden does not.
//! - [`is_wiki_url`] is Eden's: the opener refuses anything but an `https` URL on the wiki's
//!   host.
//!
//! Source: rules transcribed from GWToolbox++ (MIT), `origin/dev` `9f86760fe`.

/// `TIMER_DIFF(last_quest_clicked) < 250`.
pub const DOUBLE_CLICK_MS: u64 = 250;

/// `GuiUtils::GetWikiPrefix`.
pub const WIKI_PREFIX: &str = "https://wiki.guildwars.com/wiki/";

/// `UrlEncode`'s space token in `WikiUrl` (a wiki title's `_` is a space).
const WIKI_SPACE: char = '_';

/// The quest rows' double click: any click within [`DOUBLE_CLICK_MS`] of the previous one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoubleClick {
    last_ms: Option<u64>,
}

impl DoubleClick {
    /// A click at `now_ms`; `true` when it is the second of a double click. Every click restarts
    /// the window (`last_quest_clicked = TIMER_INIT`).
    pub fn click(&mut self, now_ms: u64) -> bool {
        let double = self
            .last_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < DOUBLE_CLICK_MS);
        self.last_ms = Some(now_ms);
        double
    }
}

/// The quest's wiki page (`Game_link:Quest_<id>`).
#[must_use]
pub fn wiki_url(quest: u32) -> String {
    format!("{}Game_link:Quest_{quest}", page_url(""))
}

/// The skill's wiki page (`Game_link:Skill_<id>`).
#[must_use]
pub fn skill_url(skill: u32) -> String {
    format!("{WIKI_PREFIX}Game_link:Skill_{skill}")
}

/// The hero's wiki page (`Game_link:Hero_<id>`).
#[must_use]
pub fn hero_url(hero: u32) -> String {
    format!("{WIKI_PREFIX}Game_link:Hero_{hero}")
}

/// `GuiUtils::SearchWiki(term)` (`Utils/GuiUtils.cpp` 284–297):
/// `GetWikiPrefix + "?search=" + UrlEncode(term)` with `UrlEncode`'s default space token
/// `+` (no `RemoveDiacritics`, as [`page_url`]); `None` for an empty term (GWToolbox opens
/// nothing).
#[must_use]
pub fn search_url(term: &str) -> Option<String> {
    use std::fmt::Write as _;
    if term.is_empty() {
        return None;
    }
    let mut out = format!("{WIKI_PREFIX}{SEARCH}");
    for byte in term.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => out.push(char::from(byte)),
            // Writing to a `String` cannot fail.
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    Some(out)
}

/// [`search_url`]'s query after the prefix.
const SEARCH: &str = "?search=";

/// `WikiUrl(title)`: the wiki's page for `title` (the bare prefix for an empty one), the title
/// sanitized and URL-encoded (module docs).
#[must_use]
pub fn page_url(title: &str) -> String {
    use std::fmt::Write as _;
    if title.is_empty() {
        return WIKI_PREFIX.to_owned();
    }
    let mut out = WIKI_PREFIX.to_owned();
    for byte in sanitize(title).bytes() {
        match byte {
            b' ' => out.push(WIKI_SPACE),
            b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => out.push(char::from(byte)),
            // Writing to a `String` cannot fail.
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// `SanitizeWikiUrl`: every `[…]` (lazily matched) with the spaces and underscores around it
/// removed (`[\s_]*\[.*?\][\s_]*`), e.g. a skill's `[PvP]`. An unclosed `[` is kept.
fn sanitize(title: &str) -> String {
    let gap = |c: char| c.is_whitespace() || c == '_';
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest.get(open..).and_then(|r| r.find(']')) else {
            break;
        };
        let before = rest.get(..open).unwrap_or_default();
        out.push_str(before.trim_end_matches(gap));
        rest = rest
            .get(open.saturating_add(close).saturating_add(1)..)
            .unwrap_or_default()
            .trim_start_matches(gap);
    }
    out.push_str(rest);
    out
}

/// Whether `url` may be handed to the browser: `https`, on the wiki's host exactly, and only
/// the characters [`page_url`] writes (no space, quote or control character an opener's
/// command line could split on); or [`search_url`]'s `?search=` and its term
/// (those characters and `+`).
#[must_use]
pub fn is_wiki_url(url: &str) -> bool {
    let Some(path) = url.strip_prefix(WIKI_PREFIX) else {
        return false;
    };
    let (path, plus) = path
        .strip_prefix(SEARCH)
        .map_or((path, false), |t| (t, true));
    path.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'*' | b'-' | b'.' | b'_' | b'%' | b':')
            || (plus && b == b'+')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_click_within_250_ms_is_a_double_click() {
        let mut d = DoubleClick::default();
        assert!(!d.click(1000), "the first click");
        assert!(d.click(1249));
        assert!(!d.click(1499), "250 ms after the last: not");
        assert!(d.click(1500));
    }

    #[test]
    fn the_wiki_link_names_the_quest() {
        assert_eq!(
            wiki_url(212),
            "https://wiki.guildwars.com/wiki/Game_link:Quest_212"
        );
    }

    /// `WikiUrl`'s encoding: a space is `_`, `*-._` and ASCII letters and digits stay, every
    /// other byte (an apostrophe, a colon, each UTF-8 byte of a non-ASCII letter) is `%XX`;
    /// a bracketed tag and the gap around it go. **Fails if** a space or an apostrophe is left
    /// raw, or a non-ASCII letter is not encoded byte by byte.
    #[test]
    fn a_page_title_is_sanitized_and_url_encoded() {
        let page = |t| page_url(t).trim_start_matches(WIKI_PREFIX).to_owned();
        assert_eq!(page("The Path to Revelations"), "The_Path_to_Revelations");
        assert_eq!(page("Dwayna's Kiss"), "Dwayna%27s_Kiss");
        assert_eq!(page("Crème Brûlée"), "Cr%C3%A8me_Br%C3%BBl%C3%A9e");
        assert_eq!(page("Сундук"), "%D0%A1%D1%83%D0%BD%D0%B4%D1%83%D0%BA");
        assert_eq!(page("Defy Pain [PvP]"), "Defy_Pain");
        assert_eq!(page("A [x] B"), "AB", "the gap on both sides goes");
        assert_eq!(page("Half [open"), "Half_%5Bopen");
        assert_eq!(page_url(""), WIKI_PREFIX);
        for t in [
            "The Path to Revelations",
            "Dwayna's Kiss",
            "Crème Brûlée",
            "a\"b c&d",
        ] {
            assert!(is_wiki_url(&page_url(t)), "{t}");
        }
    }

    /// The opener's guard: only `https` on the wiki's host, only encoded characters.
    /// **Fails if** another scheme or host, or a raw space or quote, gets through.
    #[test]
    fn only_the_wikis_https_urls_may_be_opened() {
        assert!(is_wiki_url(&wiki_url(212)));
        for bad in [
            "http://wiki.guildwars.com/wiki/Game_link:Quest_212",
            "https://wiki.guildwars.com.example.invalid/wiki/x",
            "https://example.invalid/wiki/x",
            "https://wiki.guildwars.com/w/x",
            "https://wiki.guildwars.com/wiki/a b",
            "https://wiki.guildwars.com/wiki/a\"b",
            "https://wiki.guildwars.com/wiki/a&b",
            "file:///C:/Windows",
        ] {
            assert!(!is_wiki_url(bad), "{bad}");
        }
    }

    /// `SearchWiki`'s URL (`+` for a space, `%XX` for the rest) passes the
    /// guard; `+` passes only after `?search=`; an empty term opens nothing. **Fails if** the
    /// space token is `_` or the guard refuses the search form.
    #[test]
    fn an_item_search_url_is_the_wikis_and_opens() {
        let url = search_url("Superior Vigor Rune's").expect("a term");
        assert_eq!(
            url,
            "https://wiki.guildwars.com/wiki/?search=Superior+Vigor+Rune%27s"
        );
        assert!(is_wiki_url(&url));
        assert!(!is_wiki_url("https://wiki.guildwars.com/wiki/a+b"));
        assert!(!is_wiki_url("https://wiki.guildwars.com/wiki/?search=a&b"));
        assert_eq!(search_url(""), None);
    }
}
