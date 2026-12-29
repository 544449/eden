//! GWToolbox's `/scwiki` and `/hom` — the two chat commands that leave Eden for
//! the user's browser. This module builds and vets the URLs and reads the Hall
//! of Monuments answer; the composition root opens them (`eden-cli`
//! `maps_hud::wiki`) and fetches (`eden_link::hom`).
//!
//! | GWToolbox | here |
//! |---|---|
//! | `CmdSCWiki` (`ChatCommands.cpp` 2705–2721): no term opens `Main_Page`, else `index.php?search=` + the terms joined by `+` | [`scwiki_url`] |
//! | `CmdHom` (2835–2854): `me` is the player, a name with a space and under 20 characters is taken, else the target if it is a player | [`hom_name`] |
//! | `GetAchievements` (2826–2833): an empty name or one of 20+ characters is the error line | [`hom_name_ok`] |
//! | `AsyncGetAccountAchievements` (`HallOfMonumentsModule.cpp` 290–336): GET `https://hom.guildwars2.com/character/` + `EscapeUrl(UcWords(name))`, the code `legacy_bits":"([^"]+)` | [`hom_character_path`], [`legacy_bits`] |
//! | `OpenInBrowser` (343–349): `https://hom.guildwars2.com/en/#details=<code>&page=main` | [`hom_url`] |
//!
//! Eden differs:
//! - `/scwiki`'s terms are percent-encoded before the `+` join (GWToolbox
//!   appends them raw); every URL goes through an allow-list ([`is_web_url`])
//!   of the two hosts and the characters this module writes, as the quest
//!   wiki's does (`crate::quest_path::qol::is_wiki_url`).
//! - On a failed fetch or an answer without the code GWToolbox still calls
//!   `OpenInBrowser` (with an empty code); here nothing opens.
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatCommands.cpp` and
//! `HallOfMonumentsModule.cpp`.

use std::fmt::Write as _;

/// `CmdSCWiki`'s host's main page.
pub const SCWIKI_MAIN: &str = "https://wiki.fbgmguild.com/wiki/Main_Page";
/// `CmdSCWiki`'s search, before the terms.
pub const SCWIKI_SEARCH: &str = "https://wiki.fbgmguild.com/index.php?search=";
/// The Hall of Monuments host (`HallOfMonumentsModule.cpp` 298, 345).
pub const HOM_HOST: &str = "hom.guildwars2.com";
/// `AsyncGetAccountAchievements`' path, before the name.
pub const HOM_CHARACTER_PATH: &str = "/character/";
/// `OpenInBrowser`'s page, before the code.
pub const HOM_PAGE: &str = "https://hom.guildwars2.com/en/#details=";
/// `OpenInBrowser`'s page, after the code.
pub const HOM_PAGE_TAIL: &str = "&page=main";
/// `GetAchievements`: a name must be shorter than this.
pub const HOM_NAME_MAX: usize = 20;
/// The largest code accepted from an answer (a hom code is 64-odd characters;
/// anything longer is refused rather than opened).
pub const LEGACY_BITS_MAX: usize = 512;

/// Percent-encodes everything but the RFC 3986 unreserved characters.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `CmdSCWiki`: the main page without terms, else the search for them.
#[must_use]
pub fn scwiki_url(terms: &[String]) -> String {
    if terms.is_empty() {
        return SCWIKI_MAIN.to_owned();
    }
    let joined: Vec<String> = terms.iter().map(|t| escape(t)).collect();
    format!("{SCWIKI_SEARCH}{}", joined.join("+"))
}

/// `TextUtils::UcWords`: each word's first letter upper case.
fn uc_words(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut start = true;
    for c in name.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = c == ' ';
    }
    out
}

/// `AsyncGetAccountAchievements`' path for `name`.
#[must_use]
pub fn hom_character_path(name: &str) -> String {
    format!("{HOM_CHARACTER_PATH}{}", escape(&uc_words(name)))
}

/// `GetAchievements`' check: not empty and shorter than [`HOM_NAME_MAX`]
/// characters (`std::wstring::size`, UTF-16 units).
#[must_use]
pub fn hom_name_ok(name: &str) -> bool {
    let units = name.encode_utf16().count();
    units > 0 && units < HOM_NAME_MAX
}

/// What `/hom` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomName {
    /// A name to fetch (still to pass [`hom_name_ok`]).
    Name(String),
    /// No name and no player targeted: GWToolbox does nothing.
    Nothing,
}

/// `GetRemainingArgsWstr(message, 1)`: the typed line after the command's
/// word and the spaces behind it, as typed (`next_word`, `ChatCommands.cpp`
/// 91–100: one run of non-space, then the spaces).
#[must_use]
pub fn rest_of_line(typed: &[u16]) -> String {
    let text = String::from_utf16_lossy(typed);
    let line = text.strip_prefix('/').unwrap_or(&text);
    let gap = |c: char| c == ' ' || c == '\t';
    line.trim_start_matches(gap)
        .split_once(gap)
        .map_or("", |(_, rest)| rest.trim_start_matches(gap))
        .to_owned()
}

/// `CmdHom`: `rest` is the line after the command (`GetRemainingArgsWstr`),
/// `me` the player's name, `target` the targeted player's name (none when
/// the target is not a player).
#[must_use]
pub fn hom_name(rest: &str, me: Option<&str>, target: Option<&str>) -> HomName {
    if !rest.is_empty() {
        if rest == "me" {
            return HomName::Name(me.unwrap_or_default().to_owned());
        }
        if rest.contains(' ') && rest.encode_utf16().count() < HOM_NAME_MAX {
            return HomName::Name(rest.to_owned());
        }
    }
    target.map_or(HomName::Nothing, |t| HomName::Name(t.to_owned()))
}

/// The answer's code: `legacy_bits":"([^"]+)`, the first match; `None`
/// without one or past [`LEGACY_BITS_MAX`].
#[must_use]
pub fn legacy_bits(body: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"legacy_bits\":\"";
    let at = body.windows(KEY.len()).position(|w| w == KEY)?;
    let rest = body.get(at.saturating_add(KEY.len())..)?;
    let end = rest.iter().position(|&b| b == b'"')?;
    let code = rest.get(..end)?;
    if code.is_empty() || code.len() > LEGACY_BITS_MAX {
        return None;
    }
    std::str::from_utf8(code).ok().map(str::to_owned)
}

/// `OpenInBrowser`'s page for `code`.
#[must_use]
pub fn hom_url(code: &str) -> String {
    format!("{HOM_PAGE}{code}{HOM_PAGE_TAIL}")
}

/// Whether `url` may be handed to the browser: one of the two forms above,
/// `https` on the host exactly, with only the characters they write (no
/// space, quote or control character an opener's command line could split
/// on). The hom code is base64 (`+`, `/`, `=`) or URL-safe base64 (`-`, `_`).
#[must_use]
pub fn is_web_url(url: &str) -> bool {
    if url == SCWIKI_MAIN {
        return true;
    }
    if let Some(terms) = url.strip_prefix(SCWIKI_SEARCH) {
        return !terms.is_empty()
            && terms.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'%' | b'+' | b'-' | b'.' | b'_' | b'~')
            });
    }
    if let Some(code) = url
        .strip_prefix(HOM_PAGE)
        .and_then(|rest| rest.strip_suffix(HOM_PAGE_TAIL))
    {
        return !code.is_empty()
            && code.len() <= LEGACY_BITS_MAX
            && code.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_')
            });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// `CmdSCWiki`: no term is the main page; terms join by `+`, each
    /// escaped. Adversarial: a quote, an ampersand, a space inside a term never
    /// reach the URL raw.
    #[test]
    fn scwiki_builds_the_main_page_or_the_search() {
        assert_eq!(scwiki_url(&[]), SCWIKI_MAIN);
        assert_eq!(
            scwiki_url(&words("ursan blessing")),
            "https://wiki.fbgmguild.com/index.php?search=ursan+blessing"
        );
        let odd = scwiki_url(&["a\"b&c d".to_owned()]);
        assert_eq!(
            odd,
            "https://wiki.fbgmguild.com/index.php?search=a%22b%26c%20d"
        );
        assert!(is_web_url(&odd));
    }

    /// `CmdHom`'s name rule, and `GetAchievements`' check.
    #[test]
    fn hom_takes_me_a_spaced_name_or_the_target() {
        assert_eq!(
            hom_name("me", Some("Ann Example"), None),
            HomName::Name("Ann Example".into())
        );
        assert_eq!(
            hom_name("Bob Example", None, Some("Tgt Player")),
            HomName::Name("Bob Example".into())
        );
        assert_eq!(
            hom_name("Bob", None, Some("Tgt Player")),
            HomName::Name("Tgt Player".into())
        );
        assert_eq!(hom_name("", None, None), HomName::Nothing);
        assert_eq!(
            hom_name("A Very Long Name Indeed", None, None),
            HomName::Nothing,
            "20 or more is not taken as typed"
        );
        assert!(hom_name_ok("Ann Example"));
        assert!(!hom_name_ok(""));
        assert!(!hom_name_ok("Abcdefghij Klmnopqrs"), "20 units");
    }

    /// `GetRemainingArgsWstr(message, 1)`: the rest as typed.
    #[test]
    fn the_rest_of_the_line_keeps_inner_spacing() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(rest_of_line(&units("/hom  Ann  Example")), "Ann  Example");
        assert_eq!(rest_of_line(&units("/hom")), "");
        assert_eq!(rest_of_line(&units("/hom   ")), "");
    }

    /// The fetch path takes `UcWords` and escapes; the answer's code is the
    /// first `legacy_bits`; the page is `details=<code>&page=main`.
    #[test]
    fn hom_path_code_and_page() {
        assert_eq!(
            hom_character_path("ann example"),
            "/character/Ann%20Example"
        );
        let body = br#"{"x":1,"legacy_bits":"AbC+/=9","legacy_bits":"zz"}"#;
        assert_eq!(legacy_bits(body).as_deref(), Some("AbC+/=9"));
        assert_eq!(legacy_bits(br#"{"legacy_bits":""}"#), None);
        assert_eq!(legacy_bits(b"no code"), None);
        let url = hom_url("AbC+/=9");
        assert_eq!(
            url,
            "https://hom.guildwars2.com/en/#details=AbC+/=9&page=main"
        );
        assert!(is_web_url(&url));
    }

    /// Only the two forms pass. Adversarial: another host, `http`, a code
    /// with a space or quote, a search with a raw space, a `.invalid` host.
    #[test]
    fn only_the_two_forms_pass_the_allow_list() {
        assert!(is_web_url(SCWIKI_MAIN));
        assert!(!is_web_url("http://wiki.fbgmguild.com/wiki/Main_Page"));
        assert!(!is_web_url("https://wiki.fbgmguild.com/index.php?search="));
        assert!(!is_web_url(
            "https://wiki.fbgmguild.com/index.php?search=a b"
        ));
        assert!(!is_web_url(
            "https://hom.guildwars2.com/en/#details=a b&page=main"
        ));
        assert!(!is_web_url(
            "https://hom.guildwars2.com/en/#details=a\"&page=main"
        ));
        assert!(!is_web_url(
            "https://example.invalid/en/#details=abc&page=main"
        ));
        assert!(!is_web_url(&hom_url(&"a".repeat(LEGACY_BITS_MAX + 1))));
    }
}
