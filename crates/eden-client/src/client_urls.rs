//! The client's URL table and the page builder over it: what a dialog's URL
//! option, or the login screen's links, open.
//!
//! **The ids follow the live client build.** The server and
//! the dialogs send a row's id, so [`URLS`] must be the table of the build the
//! server speaks to. A build that adds a row moves every later id; the kinds
//! and the formats stay.
//!
//! [`UrlKind`]'s names are Eden's, from what each kind formats. [`id`] names
//! the rows whose use is known.

/// How a row's URL is built. The client's kind word is given on each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlKind {
    /// 0: `http://www.guildwars.com/<text>/<lang>`, or
    /// `http://www.guildwars.com/<lang>` with no text.
    Site,
    /// 1: `https://account.arena.net/<text>`.
    Account,
    /// 2: `http://www.guildwars.com/herald/default.php?id=<text>&lang=<lang>`.
    Herald,
    /// 3: the text itself.
    Literal,
    /// 4: `https://help.guildwars.com/hc/<locale>/<text>`, the locale
    /// `en-us` for language 0, else the language's code.
    Help,
    /// 5: `http://wiki.guildwars.com/wiki/<text>`, `Main_Page` with no text.
    Wiki,
    /// 6: the publisher's support page of the language.
    Support,
    /// 7: as [`UrlKind::Herald`] (the same format, a second kind).
    HeraldNews,
    /// 8: the "no URL" row; builds nothing.
    None,
}

use UrlKind as K;

/// The account site, which many rows open as it is.
const ACCOUNT_SITE: (UrlKind, &str) = (K::Literal, "https://account.arena.net");

/// The URL rows by url id: `(kind, text)`.
pub const URLS: [(UrlKind, &str); 54] = [
    (K::None, ""),
    (K::Help, ""),
    (K::Help, ""),
    (K::Literal, "https://discord.gg/guildwars"),
    (K::Wiki, "List_of_fansites"),
    (K::Site, ""),
    (K::Wiki, "Category:Guides"),
    (K::Help, ""),
    (K::Help, ""),
    (K::Help, ""),
    (K::Help, ""),
    ACCOUNT_SITE,
    (K::Account, "password-reset"),
    ACCOUNT_SITE,
    (
        K::Literal,
        "https://help.guildwars.com/hc/articles/52878988782867",
    ),
    (K::Help, ""),
    (K::Help, ""),
    (
        K::Literal,
        "https://help.guildwars.com/hc/en-us/articles/360001804087",
    ),
    (K::Help, ""),
    (K::Literal, "https://help.guildwars.com/hc"),
    (K::Support, ""),
    (K::Wiki, "Game_updates"),
    (K::Wiki, ""),
    (K::Herald, "2"),
    (K::Herald, "4"),
    (K::Herald, "5"),
    (K::Herald, "1"),
    (K::Herald, "3"),
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    ACCOUNT_SITE,
    (K::Literal, "http://hom.guildwars2.com"),
    (K::Help, "articles/115015910888-Error-Code-45"),
    (K::HeraldNews, "11"),
    (K::HeraldNews, "12"),
    (K::HeraldNews, "13"),
    (K::HeraldNews, "14"),
    (K::HeraldNews, "15"),
    (K::HeraldNews, "16"),
    (K::HeraldNews, "17"),
    (K::HeraldNews, "18"),
    (K::Literal, "http://store.guildwars.com"),
    (K::HeraldNews, "20"),
    (K::HeraldNews, "21"),
    (K::HeraldNews, "23"),
];

/// The language code each text language puts in a URL.
pub const LANGUAGE_ABBREV: [&str; 11] = [
    "en", "en", "fr", "de", "en", "es", "en", "en", "en", "en", "en",
];

/// The url ids whose use is known.
pub mod id {
    /// The "no URL" row.
    pub const NONE: u32 = 0;
    /// The second factor's and the account chooser's link.
    pub const ACCOUNT_SITE: u32 = 0x0b;
    /// The login screen's "forgot password".
    pub const PASSWORD_RESET: u32 = 0x0c;
    /// The login screen's support link.
    pub const SUPPORT: u32 = 0x13;
    /// The account-create link.
    pub const ACCOUNT_CREATE: u32 = 0x1c;
}

/// The publisher's support page for text language `language`
/// ([`UrlKind::Support`]: the client's choice by language).
const fn support_url(language: usize) -> &'static str {
    match language {
        2 => {
            "http://fr.support.ncsoft.com/cgi-bin/nceurope_fr.cfg/php/enduser/std_adp.php?p_faqid=5215"
        }
        3 => {
            "http://de.support.ncsoft.com/cgi-bin/nceurope_de.cfg/php/enduser/std_adp.php?p_faqid=2536"
        }
        4 => {
            "http://it.support.ncsoft.com/cgi-bin/nceurope_it.cfg/php/enduser/std_adp.php?p_faqid=2482"
        }
        5 => {
            "http://es.support.ncsoft.com/cgi-bin/nceurope_es.cfg/php/enduser/std_adp.php?p_faqid=5235"
        }
        8 => "http://guildwars.plaync.jp/account/forget_pw.aspx",
        _ => "http://help.ncsoft.com/cgi-bin/ncsoft.cfg/php/enduser/std_adp.php?p_faqid=4401",
    }
}

/// The URL of row `id` for text language `language`. `None` for the "no URL"
/// row, an id past the table or a language past the abbreviations (each an
/// assertion in the client).
#[must_use]
pub fn url(id: u32, language: u32) -> Option<String> {
    let &(kind, text) = URLS.get(usize::try_from(id).ok()?)?;
    let language = usize::try_from(language).ok()?;
    let abbrev = LANGUAGE_ABBREV.get(language)?;
    Some(match kind {
        UrlKind::None => return None,
        UrlKind::Site if text.is_empty() => format!("http://www.guildwars.com/{abbrev}"),
        UrlKind::Site => format!("http://www.guildwars.com/{text}/{abbrev}"),
        UrlKind::Account => format!("https://account.arena.net/{text}"),
        UrlKind::Herald | UrlKind::HeraldNews => {
            format!("http://www.guildwars.com/herald/default.php?id={text}&lang={abbrev}")
        }
        UrlKind::Literal => text.to_owned(),
        UrlKind::Help => {
            let locale = if language == 0 { "en-us" } else { abbrev };
            format!("https://help.guildwars.com/hc/{locale}/{text}")
        }
        UrlKind::Wiki => {
            let page = if text.is_empty() { "Main_Page" } else { text };
            format!("http://wiki.guildwars.com/wiki/{page}")
        }
        UrlKind::Support => support_url(language).to_owned(),
    })
}

/// Whether `url` is one the table builds, in any language: the allow-list
/// for handing a dialog's URL to the browser.
#[must_use]
pub fn is_client_url(url: &str) -> bool {
    (0u32..).take(URLS.len()).any(|id| {
        (0u32..)
            .take(LANGUAGE_ABBREV.len())
            .any(|language| self::url(id, language).as_deref() == Some(url))
    })
}

/// The client's wiki-URL test: the URL names a wiki
/// (`"wiki."` anywhere in it). The client asks before opening with its own
/// "don't ask again" flag for these (pref flag `0x44`, else `0x43`).
#[must_use]
pub fn is_wiki_related(url: &str) -> bool {
    url.contains("wiki.")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind builds its page, with the language's part, and the refusals
    /// (no URL, past the table, past the languages) build nothing.
    #[test]
    fn the_url_table_builds_the_clients_pages() {
        let en = |id| url(id, 0);
        assert_eq!(en(id::NONE), None);
        assert_eq!(en(54), None);
        assert_eq!(url(1, 11), None);
        assert_eq!(en(5).as_deref(), Some("http://www.guildwars.com/en"));
        assert_eq!(
            url(23, 2).as_deref(),
            Some("http://www.guildwars.com/herald/default.php?id=2&lang=fr")
        );
        assert_eq!(
            url(42, 3).as_deref(),
            Some("http://www.guildwars.com/herald/default.php?id=11&lang=de")
        );
        assert_eq!(en(3).as_deref(), Some("https://discord.gg/guildwars"));
        assert_eq!(
            en(1).as_deref(),
            Some("https://help.guildwars.com/hc/en-us/")
        );
        assert_eq!(
            url(41, 5).as_deref(),
            Some("https://help.guildwars.com/hc/es/articles/115015910888-Error-Code-45")
        );
        assert_eq!(
            en(22).as_deref(),
            Some("http://wiki.guildwars.com/wiki/Main_Page")
        );
        assert_eq!(
            en(4).as_deref(),
            Some("http://wiki.guildwars.com/wiki/List_of_fansites")
        );
        assert!(url(20, 2).is_some_and(|u| u.contains("fr.support")));
        assert!(en(20).is_some_and(|u| u.starts_with("http://help.ncsoft.com/")));
        // The allow-list is the table's own output, nothing near it.
        assert!(is_client_url("http://wiki.guildwars.com/wiki/Game_updates"));
        assert!(!is_client_url("http://wiki.guildwars.com/wiki/Other"));
        assert!(!is_client_url("https://account.arena.net.example.invalid"));
        assert!(!is_client_url(""));
        assert!(is_wiki_related("http://wiki.guildwars.com/wiki/Main_Page"));
        assert!(!is_wiki_related("https://account.arena.net"));
    }

    /// The rows Eden names open the account site, its password reset and the
    /// help centre.
    #[test]
    fn the_named_ids_open_their_pages() {
        let en = |id| url(id, 0);
        assert_eq!(
            en(id::ACCOUNT_SITE).as_deref(),
            Some("https://account.arena.net")
        );
        assert_eq!(
            en(id::PASSWORD_RESET).as_deref(),
            Some("https://account.arena.net/password-reset")
        );
        assert_eq!(
            en(id::SUPPORT).as_deref(),
            Some("https://help.guildwars.com/hc")
        );
        assert_eq!(
            en(id::ACCOUNT_CREATE).as_deref(),
            Some("https://account.arena.net")
        );
    }
}
