//! GWToolbox's
//! `/scwiki` and `/hom` in the world. Neither sends anything to the game:
//!
//! - `/scwiki [terms]` (`CmdSCWiki`): the page `eden_client::qol::web::scwiki_url`
//!   builds, queued for the view's opener (`eden_session::web_cmds`).
//! - `/hom [name|me]` (`CmdHom`): the name `web::hom_name` picks (the typed
//!   one, the player's for `me`, else the targeted player's), checked as
//!   `GetAchievements` checks it (else its error line), then the one HTTPS
//!   fetch (`eden_session::web_cmds::WebCmds::hom`); the answer's code opens the
//!   Hall of Monuments page. **Logged without the name** (a character's).
//!
//! Eden-original glue; the rules are `eden_client::qol::web`'s.

use eden_client::eden_text::EdenText;
use eden_client::qol::web::{self, HomName};

use crate::world_ui::WorldUi;
use eden_session::web_cmds::HomStarted;

impl WorldUi {
    /// `CmdPricecheck` (`TradeWindow.cpp` 158–173): the syntax line without an
    /// item, else a search of the trade feed whose first 12 results print to
    /// the trade channel (`hud::trade_feed`). Without the live session's driver
    /// (offline, mock) nothing is asked.
    pub(super) fn cmd_pc(&mut self, item: Option<&str>) {
        let Some(item) = item else {
            self.cmd_line(EdenText::CmdPcSyntax);
            return;
        };
        let started = self.web_feeds.price_check(item);
        tracing::info!(started, "/pc: trade search queued");
    }

    /// `/pc` found nothing: "No results found for" and the query.
    pub(in crate::world_ui) fn pc_no_results(&mut self, query: &str) {
        let language = self.chat_language();
        let line = format!(
            "{} {query}",
            eden_client::eden_text::template(EdenText::CmdPcNoResults, language)
        );
        self.cmd_text(&line);
    }

    /// `CmdSCWiki`: the main page, or the search for `terms`.
    pub(super) fn cmd_scwiki(&mut self, terms: &[String]) {
        tracing::info!(terms = terms.len(), "/scwiki: the wiki page queued");
        self.web.open(web::scwiki_url(terms));
    }

    /// `CmdHom`: the name, `GetAchievements`' check, then the fetch.
    pub(super) fn cmd_hom(&mut self, rest: &str) {
        let me = self.qol_player_name(None);
        let target = self
            .selected
            .and_then(|agent| self.party_host.player_of(agent))
            .and_then(|slot| self.qol_player_name(Some(slot)));
        let HomName::Name(name) = web::hom_name(rest, me.as_deref(), target.as_deref()) else {
            return;
        };
        if !web::hom_name_ok(&name) {
            self.cmd_line(EdenText::CmdHomBadName);
            return;
        }
        let started = self.web.hom(&name);
        tracing::info!(?started, "/hom: Hall of Monuments fetch");
        if started == HomStarted::Offline {
            tracing::info!("/hom: no fetcher in this run (offline or mock); nothing asked");
        }
    }

    /// The `/scwiki` / `/hom` pages to open now, for the view
    /// (`MapsHud::open_web`).
    pub fn take_web_urls(&mut self) -> Vec<String> {
        self.web.take_urls()
    }

    /// The web links clicked in chat, for the view (`MapsHud::open_links`).
    pub fn take_link_urls(&mut self) -> Vec<String> {
        self.web.take_link_urls()
    }

    /// The wiki pages to open now (the Skill List's Wiki), for the view
    /// (`MapsHud::open_wikis`).
    pub fn take_wiki_urls(&mut self) -> Vec<String> {
        let mut urls = self.web.take_wiki_urls();
        // The item menu's "Guild Wars Wiki" searches.
        urls.extend(self.inventory_host.take_wiki_urls());
        urls
    }

    /// Whether Eden fills the
    /// screen, the client's `ScreenBorderless` (pref `0x25`) at 2, "windowed
    /// fullscreen". It stands in for the client's graphics mode 0, where
    /// the client's full-screen hide minimises
    /// the window before its URL launch.
    pub fn fills_screen(&self) -> bool {
        /// `ScreenBorderless`'s "windowed fullscreen".
        const WINDOWED_FULLSCREEN: u32 = 2;
        self.options
            .prefs()
            .get(eden_client::options::PrefId::Value(
                eden_client::options::value::SCREEN_BORDERLESS,
            ))
            == WINDOWED_FULLSCREEN
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::WorldUi;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// `/scwiki` queues its page and sends nothing; `/hom` without a player
    /// name for `me` is `GetAchievements`' error line, and with nothing typed
    /// and no target nothing at all. A test run lends no fetcher, so a valid
    /// name asks nothing and opens nothing. No browser: the pages are only
    /// taken here, never opened.
    #[test]
    fn scwiki_queues_its_page_and_hom_checks_the_name() {
        let mut ui = WorldUi::default();
        assert!(ui.chat_command(&u("/scwiki ursan blessing")));
        assert!(ui.chat_command(&u("/scwiki")));
        assert_eq!(
            ui.take_web_urls(),
            vec![
                eden_client::qol::web::scwiki_url(&["ursan".to_owned(), "blessing".to_owned()]),
                eden_client::qol::web::SCWIKI_MAIN.to_owned(),
            ]
        );
        assert!(ui.requests.is_empty(), "nothing on the wire");

        let queued = ui.chat.queued();
        assert!(ui.chat_command(&u("/hom me")));
        assert_eq!(
            ui.chat.queued(),
            queued + 1,
            "no name for me: the error line"
        );
        assert!(ui.chat_command(&u("/hom")));
        assert_eq!(
            ui.chat.queued(),
            queued + 1,
            "nothing typed, no target: nothing"
        );
        assert!(ui.chat_command(&u("/hom Ann Example")));
        assert_eq!(ui.chat.queued(), queued + 1);
        assert!(ui.take_web_urls().is_empty(), "no fetcher in a test run");
        assert!(ui.requests.is_empty(), "nothing on the wire");
    }
}
