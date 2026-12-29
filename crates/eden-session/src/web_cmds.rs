//! `/scwiki`
//! and `/hom`'s side outside the world — the pages to open and the one Hall
//! of Monuments fetch in flight. The world (`world_ui::chat_cmds::web`)
//! queues a page or a name; [`WebCmds::take_urls`] hands the view the pages
//! to open (`MapsHud::open_web`, the quest wiki's opener and its allow-list).
//!
//! The fetch is `eden_link::hom`'s, on its own thread (GWToolbox's
//! `Resources::EnqueueWorkerTask`), with the fetcher the live flow lends
//! once (`ui_flow::live`, the live permit, as `crate::trader_quotes`); an
//! offline or mock run lends none, so nothing there can fetch. At most one
//! fetch is in flight (GWToolbox's single `hom_achievements`).
//!
//! Eden-original wiring; the rules are `eden_client::qol::web`'s.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};

use eden_client::qol::web;
use eden_link::hom::HomFetcher;

/// One blocking fetch of a path: the body, or `None` for a failure (already
/// logged).
pub type Fetch = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The live flow's fetcher, lent once per process.
static FETCH: OnceLock<Fetch> = OnceLock::new();

/// Lends the live flow's fetcher (opens nothing).
pub fn install(fetcher: HomFetcher) {
    let _ = FETCH.set(Arc::new(move |path: &str| fetcher.fetch(path).ok()));
}

/// What [`WebCmds::hom`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomStarted {
    /// The fetch is on its way.
    Started,
    /// One is already in flight: this one is dropped.
    Busy,
    /// No fetcher (an offline or mock run): nothing is asked.
    Offline,
}

/// The pages to open and the fetch in flight.
#[derive(Default)]
pub struct WebCmds {
    /// Pages for the view's opener, in order.
    urls: Vec<String>,
    /// The wiki's own pages (`Game_link:Skill_<id>`), for the quest wiki's
    /// opener (`is_wiki_url`), not `/scwiki`'s.
    wiki: Vec<String>,
    /// Web links clicked in chat (any `http://` / `https://` address).
    links: Vec<String>,
    /// The fetch in flight.
    pending: Option<Receiver<Option<Vec<u8>>>>,
    /// The fetcher (tests); `None` is the lent [`FETCH`].
    fetch: Option<Fetch>,
}

impl std::fmt::Debug for WebCmds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebCmds")
            .field("urls", &self.urls.len())
            .field("pending", &self.pending.is_some())
            .finish_non_exhaustive()
    }
}

impl WebCmds {
    /// With a fetcher of the caller's (tests).
    #[cfg(test)]
    pub fn with_fetch(fetch: Fetch) -> Self {
        Self {
            fetch: Some(fetch),
            ..Self::default()
        }
    }

    /// `/scwiki`'s page, for the opener.
    pub fn open(&mut self, url: String) {
        self.urls.push(url);
    }

    /// A wiki page (`Game_link:…`), for the quest wiki's opener.
    pub fn open_wiki(&mut self, url: String) {
        self.wiki.push(url);
    }

    /// A web link clicked in chat, for the link opener (`Wiki::open_link`).
    pub fn open_link(&mut self, url: String) {
        self.links.push(url);
    }

    /// The chat links queued since the last call ([`Self::open_link`]).
    pub fn take_link_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.links)
    }

    /// The wiki pages queued since the last call ([`Self::open_wiki`]).
    pub fn take_wiki_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wiki)
    }

    /// `/hom`'s fetch of `name` (already `web::hom_name_ok`).
    pub fn hom(&mut self, name: &str) -> HomStarted {
        if self.pending.is_some() {
            return HomStarted::Busy;
        }
        let Some(fetch) = self.fetch.clone().or_else(|| FETCH.get().cloned()) else {
            return HomStarted::Offline;
        };
        let path = web::hom_character_path(name);
        let (done, pending) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("hom".to_owned())
            .spawn(move || {
                // A closed receiver (the world is gone) needs no answer.
                let _ = done.send(fetch(&path));
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(pending);
                HomStarted::Started
            }
            Err(_) => HomStarted::Offline,
        }
    }

    /// The pages to open now: the queued ones, then a finished fetch's
    /// (`OnAchievementsLoaded` → `OpenInBrowser`; nothing without a code).
    pub fn take_urls(&mut self) -> Vec<String> {
        if let Some(pending) = self.pending.as_ref() {
            let outcome = match pending.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            };
            if let Some(outcome) = outcome {
                self.pending = None;
                if let Some(code) = outcome.as_deref().and_then(web::legacy_bits) {
                    self.urls.push(web::hom_url(&code));
                } else {
                    tracing::info!("/hom: no Hall of Monuments code; nothing opened");
                }
            }
        }
        std::mem::take(&mut self.urls)
    }

    /// Whether a fetch is in flight (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn fetching(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::*;

    /// Waits (bounded) for the fetch thread, then takes the pages.
    fn settle(web: &mut WebCmds) -> Vec<String> {
        let start = Instant::now();
        let mut out = Vec::new();
        while start.elapsed() < Duration::from_secs(5) {
            out.extend(web.take_urls());
            if !web.fetching() {
                break;
            }
            std::thread::yield_now();
        }
        out
    }

    /// A fetch answers the character's path; its code becomes the page.
    /// No socket: the fetcher is a closure.
    #[test]
    fn a_fetched_code_becomes_the_hom_page_once() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let mut web = WebCmds::with_fetch(Arc::new(move |path: &str| {
            seen.lock().ok()?.push(path.to_owned());
            Some(br#"{"legacy_bits":"Abc9"}"#.to_vec())
        }));
        assert_eq!(web.hom("ann example"), HomStarted::Started);
        assert_eq!(
            settle(&mut web),
            vec!["https://hom.guildwars2.com/en/#details=Abc9&page=main".to_owned()]
        );
        assert_eq!(
            *asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec!["/character/Ann%20Example".to_owned()]
        );
        assert!(web.take_urls().is_empty(), "opened once");
    }

    /// A failure, or an answer without a code, opens nothing (OURS: GWToolbox
    /// opens an empty code).
    #[test]
    fn a_failed_fetch_or_no_code_opens_nothing() {
        for answer in [None, Some(b"<html></html>".to_vec())] {
            let mut web = WebCmds::with_fetch(Arc::new(move |_: &str| answer.clone()));
            assert_eq!(web.hom("Ann Example"), HomStarted::Started);
            assert!(settle(&mut web).is_empty(), "nothing settles");
        }
    }

    /// One fetch at a time; queued `/scwiki` pages pass through in order.
    #[test]
    fn one_fetch_at_a_time_and_pages_in_order() {
        let gate = Arc::new(Mutex::new(()));
        let held = gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let wait = Arc::clone(&gate);
        let mut web = WebCmds::with_fetch(Arc::new(move |_: &str| {
            drop(wait.lock());
            None
        }));
        assert_eq!(web.hom("Ann Example"), HomStarted::Started);
        assert_eq!(web.hom("Bob Example"), HomStarted::Busy);
        web.open("a".to_owned());
        web.open("b".to_owned());
        assert_eq!(web.take_urls(), vec!["a".to_owned(), "b".to_owned()]);
        drop(held);
        assert!(settle(&mut web).is_empty(), "nothing settles");
    }
}
