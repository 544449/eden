//! The world-map quest menu's "Guild Wars Wiki" (GWToolbox `HoveredQuestContextMenu`,
//! `WorldMapWidget.cpp:302-309`): the quest's wiki page
//! (`eden_client::quest_path::qol::wiki_url`) opened in the user's browser.
//! `/scwiki` and `/hom`'s pages go through
//! the same opener ([`Wiki::open_web`], `eden_client::qol::web::is_web_url`'s allow-list;
//! they are the other allowed browser launches). A web link clicked in chat
//! goes through it too ([`Wiki::open_link`]): any `http://` / `https://` address.
//!
//! The launch is the [`UrlOpener`] seam. [`Browser`] hands the URL to the OS
//! ([`eden_platform::open_url`]), which opens whatever it is given: [`Wiki`]'s methods check
//! each address first. **A test build never launches anything**: [`Browser::open`] refuses
//! there, so a test that reaches it sees an error instead of a browser.
//!
//! Eden-original wiring; the URL is GWToolbox's (`qol`).

use eden_client::quest_path::qol::{is_wiki_url, wiki_url};

/// Opens a URL outside Eden.
pub trait UrlOpener: std::fmt::Debug {
    /// Hands `url` over; an error when it could not be.
    fn open(&mut self, url: &str) -> std::io::Result<()>;
}

/// The user's browser, through the OS's URL handler.
#[derive(Debug, Default)]
pub struct Browser;

impl UrlOpener for Browser {
    #[cfg(not(any(test, feature = "test-support")))]
    fn open(&mut self, url: &str) -> std::io::Result<()> {
        eden_platform::open_url(url)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn open(&mut self, url: &str) -> std::io::Result<()> {
        Err(std::io::Error::other(format!(
            "a test build never opens a browser ({url})"
        )))
    }
}

/// The menu's opener: the browser, or (tests) a stand-in.
#[derive(Debug)]
pub struct Wiki {
    opener: Box<dyn UrlOpener>,
    /// A URL went to the browser since the last
    /// [`Wiki::take_launched`].
    launched: bool,
}

impl Default for Wiki {
    fn default() -> Self {
        Self {
            opener: Box::new(Browser),
            launched: false,
        }
    }
}

impl Wiki {
    /// An opener of the caller's (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with(opener: Box<dyn UrlOpener>) -> Self {
        Self {
            opener,
            launched: false,
        }
    }

    /// Whether a URL went to the browser since the last
    /// call. The window host then does what the client's
    /// full-screen hide does before
    /// its URL launch: it minimises the window when the game fills the
    /// screen.
    pub fn take_launched(&mut self) -> bool {
        std::mem::take(&mut self.launched)
    }

    /// Opens `url` when it is the wiki's (`is_wiki_url`); anything else is refused. A search page
    /// holds the player's words: the address is never logged.
    pub fn open(&mut self, url: &str) {
        if !is_wiki_url(url) {
            tracing::warn!("wiki: not the wiki's https URL; refused");
            return;
        }
        self.launch(url, "wiki");
    }

    /// Hands `url`, already checked, to the browser; `what` names it in the
    /// log, the address never.
    fn launch(&mut self, url: &str, what: &str) {
        match self.opener.open(url) {
            Ok(()) => self.launched = true,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "{what}: the browser would not open");
            }
        }
    }

    /// The quest's page.
    pub fn open_quest(&mut self, quest: u32) {
        self.open(&wiki_url(quest));
    }

    /// A `/scwiki` or `/hom` page, when it is
    /// one of `eden_client::qol::web::is_web_url`'s forms; anything else is
    /// refused. `/scwiki`'s holds the player's words: the address is never
    /// logged.
    pub fn open_web(&mut self, url: &str) {
        if !eden_client::qol::web::is_web_url(url) && !client_page_allowed(url) {
            tracing::warn!(
                "web: not a /scwiki or /hom https URL, nor a client page on an approved host; refused"
            );
            return;
        }
        self.launch(url, "web");
    }
}

impl Wiki {
    /// A web link clicked in chat: any `http://` / `https://` address, as
    /// GWCA's open of a template link's name (`UIMgr.cpp` 276-279), no
    /// confirm. A control character, a space or a `"` refuses it (the
    /// system may put the address into the browser's command line). The
    /// address is player text: never logged.
    pub fn open_link(&mut self, url: &str) {
        let web = url.starts_with("http://") || url.starts_with("https://");
        if !web
            || url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '"')
        {
            tracing::warn!("chat link: not an http(s) address; refused");
            return;
        }
        self.launch(url, "chat link");
    }
}

/// Whether `url` — a page an NPC dialog's URL option asked
/// for — may be handed to the browser: one the client's own table builds
/// (`eden_client::client_urls::is_client_url`) **and** on a host of
/// `eden_web::Policy::client_pages` — the approved list and the table's own.
fn client_page_allowed(url: &str) -> bool {
    eden_client::client_urls::is_client_url(url)
        && eden_web::Url::parse(url)
            .is_ok_and(|parsed| eden_web::Policy::client_pages().allows(&parsed.host))
}

impl super::MapsHud {
    /// The "Guild Wars Wiki" picks: each quest's page in the browser.
    pub(super) fn quest_menu_wikis(&mut self) {
        for quest in std::mem::take(&mut self.world.quest_wikis) {
            self.wiki.open_quest(quest);
        }
    }

    /// The world's `/scwiki` / `/hom` pages
    /// (`eden_session::web_cmds`), through the same opener.
    pub fn open_web(&mut self, urls: Vec<String>) {
        for url in urls {
            self.wiki.open_web(&url);
        }
    }

    /// Chat's clicked web links ([`Wiki::open_link`]).
    pub fn open_links(&mut self, urls: Vec<String>) {
        for url in urls {
            self.wiki.open_link(&url);
        }
    }

    /// The wiki's own pages (the Skill List's `Game_link:Skill_<id>`), as the
    /// quests' ([`Wiki::open`]).
    pub fn open_wikis(&mut self, urls: Vec<String>) {
        for url in urls {
            self.wiki.open(&url);
        }
    }

    /// Whether the wiki opener sent a URL to the browser
    /// since the last call ([`Wiki::take_launched`]).
    pub fn take_url_launched(&mut self) -> bool {
        self.wiki.take_launched()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// Records what it is asked to open.
    #[derive(Debug, Default)]
    struct Seen(Rc<RefCell<Vec<String>>>);

    impl UrlOpener for Seen {
        fn open(&mut self, url: &str) -> std::io::Result<()> {
            self.0.borrow_mut().push(url.to_owned());
            Ok(())
        }
    }

    /// The quest menu offers "Guild Wars Wiki" after GWToolbox's other two, and its pick
    /// opens the quest's `Game_link` page, once. **Fails if** the entry is missing or the pick
    /// is not opened.
    #[test]
    fn the_quest_menus_wiki_entry_opens_the_quests_page() {
        use eden_client::eden_text::EdenText;
        use eden_client::ui_strings::StringKey;
        let entries = super::super::world::menu::quest_entries();
        assert_eq!(
            entries.last(),
            Some(&(
                super::super::world::menu::MENU_WIKI,
                StringKey::Eden {
                    text: EdenText::MapQuestWiki,
                    num: None
                }
            ))
        );
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut hud = super::super::MapsHud {
            wiki: Wiki::with(Box::new(Seen(Rc::clone(&seen)))),
            ..super::super::MapsHud::default()
        };
        hud.world.quest_wikis.push(212);
        hud.quest_menu_wikis();
        hud.quest_menu_wikis();
        assert_eq!(
            *seen.borrow(),
            vec!["https://wiki.guildwars.com/wiki/Game_link:Quest_212".to_owned()]
        );
        assert_eq!(hud.take_orders().len(), 0, "nothing on the wire");
    }

    /// Only the wiki's https URLs reach the opener. **Fails if** the guard is skipped.
    #[test]
    fn a_url_off_the_wiki_never_reaches_the_opener() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut wiki = Wiki::with(Box::new(Seen(Rc::clone(&seen))));
        wiki.open("http://wiki.guildwars.com/wiki/Game_link:Quest_212");
        wiki.open("https://example.invalid/wiki/x");
        wiki.open("https://wiki.guildwars.com/wiki/a b");
        assert_eq!(*seen.borrow(), Vec::<String>::new());
        wiki.open_quest(7);
        assert_eq!(seen.borrow().len(), 1);
    }

    /// A wiki search page reaches the opener whole, its `?search=` too.
    /// **Fails if** the guard refuses or cuts the query.
    #[test]
    fn a_wiki_search_reaches_the_opener_with_its_query() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut wiki = Wiki::with(Box::new(Seen(Rc::clone(&seen))));
        let url = eden_client::quest_path::qol::search_url("Rune").expect("a term");
        assert!(url.contains("?search="), "{url}");
        wiki.open(&url);
        assert_eq!(*seen.borrow(), [url]);
    }

    /// `/scwiki` and `/hom` pages reach the opener; the
    /// quest wiki's, a `.invalid` host and a raw space do not.
    /// **Fails if** `open_web` skips `is_web_url`.
    #[test]
    fn only_scwiki_and_hom_pages_reach_the_opener_through_open_web() {
        use eden_client::qol::web;
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut hud = super::super::MapsHud {
            wiki: Wiki::with(Box::new(Seen(Rc::clone(&seen)))),
            ..super::super::MapsHud::default()
        };
        let search = web::scwiki_url(&["ursan".to_owned()]);
        let hom = web::hom_url("Abc9");
        hud.open_web(vec![
            search.clone(),
            "https://example.invalid/index.php?search=x".to_owned(),
            "https://wiki.fbgmguild.com/index.php?search=a b".to_owned(),
            "https://wiki.guildwars.com/wiki/Game_link:Quest_212".to_owned(),
            hom.clone(),
        ]);
        assert_eq!(*seen.borrow(), vec![search, hom]);
    }

    /// A Skill List row's Wiki (`Game_link:Skill_<id>`) is queued apart from
    /// `/scwiki`'s pages and opened as the quests' are; `open_web` refuses it.
    /// **Fails if** the page goes back through `open_web`.
    #[test]
    fn a_skill_lists_wiki_opens_as_the_quests() {
        // `skill_list::wiki_url(1)`.
        let url = "https://wiki.guildwars.com/wiki/Game_link:Skill_1".to_owned();
        let mut web = eden_session::web_cmds::WebCmds::default();
        web.open_wiki(url.clone());
        assert!(web.take_urls().is_empty(), "not a /scwiki page");
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut hud = super::super::MapsHud {
            wiki: Wiki::with(Box::new(Seen(Rc::clone(&seen)))),
            ..super::super::MapsHud::default()
        };
        hud.open_wikis(web.take_wiki_urls());
        hud.open_wikis(web.take_wiki_urls());
        assert_eq!(*seen.borrow(), vec![url.clone()], "opened once");
        assert!(hud.take_url_launched());
        hud.open_web(vec![url]);
        assert_eq!(seen.borrow().len(), 1, "open_web still refuses it");
    }

    /// Chat's web links reach the opener whatever their host, as GWCA opens
    /// them; a non-web scheme or a space does not. **Fails if** the links go
    /// through the wiki/HoM allow-list or skip the scheme test.
    #[test]
    fn any_http_link_from_chat_reaches_the_opener() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut hud = super::super::MapsHud {
            wiki: Wiki::with(Box::new(Seen(Rc::clone(&seen)))),
            ..super::super::MapsHud::default()
        };
        hud.open_links(vec![
            "https://example.invalid/a?b=c".to_owned(),
            "http://example.invalid/".to_owned(),
            "file:///c:/x".to_owned(),
            "https://example.invalid/a b".to_owned(),
        ]);
        assert_eq!(
            *seen.borrow(),
            ["https://example.invalid/a?b=c", "http://example.invalid/"]
        );
        assert!(hud.take_url_launched());
    }

    /// A chat link holding a `"` is refused: the system may put the address
    /// into the browser's command line. One holding a `,` opens whole.
    /// **Fails if** the quote reaches the opener or the comma does not.
    #[test]
    fn a_chat_link_with_a_quote_is_refused_and_one_with_a_comma_opens() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut hud = super::super::MapsHud {
            wiki: Wiki::with(Box::new(Seen(Rc::clone(&seen)))),
            ..super::super::MapsHud::default()
        };
        hud.open_links(vec![
            "https://example.invalid/a,b?c=1,2".to_owned(),
            "https://example.invalid/\"x\"".to_owned(),
        ]);
        assert_eq!(*seen.borrow(), ["https://example.invalid/a,b?c=1,2"]);
    }

    /// The real opener in a test build refuses instead of launching.
    #[test]
    fn a_test_build_never_launches_the_browser() {
        assert!(Browser.open("https://wiki.guildwars.com/wiki/x").is_err());
    }
}
