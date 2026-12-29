//! The Target Info window's wiki fetch
//! (`TargetInfoWindow.cpp` `UpdateAgentInfos` / `OnFetchedWikiPage`). The
//! rules and the cache are `eden_client::qol::target_info`'s.
//!
//! - **Switch**: the window's own (`EdenTargetInfoWindow`, off): only while
//!   it is shown does a fetch run (GWToolbox updates the infos from `Draw`).
//!   Off, eden-web refuses before any lookup or socket, and the fetch in
//!   flight is dropped (asked again when it is back on).
//! - **Host**: the Wiki, on the approved list
//!   (`Policy::approved`); the search's redirect to the page is followed
//!   on the wiki only (`redirect_target`).
//! - One fetch at a time, the target's name first (**OURS**).
//! - A page is kept for an hour under its search URL
//!   (`eden_base::http_cache::WIKI`, `TargetInfoWindow.cpp`'s `Download(…,
//!   std::chrono::hours(1))`); a stale one is asked again with its
//!   validators on every hop of the redirect, and a `304` renews it.

use std::sync::mpsc;
use std::time::Duration;

use eden_client::qol::target_info::{
    MAX_PAGE, MAX_REDIRECTS, TargetInfo, redirect_target, search_url,
};
use eden_web::{FeatureSwitch, Limits, Policy, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::USER_AGENT;

/// One page's budget (OURS; GWToolbox's `Resources::Download` default).
const BUDGET: Duration = Duration::from_secs(10);

/// A fetched page: the term and the page (`None`: the fetch failed).
type Fetched = (String, Option<String>);

/// The wiki fetch.
pub struct WikiDriver {
    client: WebClient,
    /// The download cache (`None`: none kept).
    cache: Option<eden_base::http_cache::HttpCache>,
    switch: FeatureSwitch,
    task: Option<JoinHandle<Option<()>>>,
    tx: mpsc::Sender<Fetched>,
    rx: mpsc::Receiver<Fetched>,
}

impl WikiDriver {
    /// A driver on `handle`, off.
    pub fn new(handle: Handle) -> Self {
        let limits = Limits {
            connect: BUDGET,
            io: BUDGET,
            max_body: MAX_PAGE,
            ..Limits::default()
        };
        let (tx, rx) = mpsc::channel();
        Self {
            client: WebClient::new(handle, Policy::approved(), limits, USER_AGENT),
            cache: eden_base::http_cache::HttpCache::process(),
            switch: FeatureSwitch::new(false),
            task: None,
            tx,
            rx,
        }
    }

    /// One frame: the pages that arrived into `info`, then (with `on`) its
    /// next term fetched.
    pub fn frame(&mut self, on: bool, info: &mut TargetInfo) {
        for (term, page) in self.rx.try_iter() {
            info.fetched(&term, page.as_deref());
        }
        self.switch.set(on);
        if !on {
            if self.task.take().is_some() {
                info.fetch_dropped();
            }
            return;
        }
        if self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let Some(term) = info.take_fetch() else {
            return;
        };
        let (client, gate, tx) = (self.client.clone(), self.switch.gate(), self.tx.clone());
        let cache = self.cache.clone();
        self.task = Some(self.client.spawn(&self.switch, async move {
            let page = fetch_page(&client, gate, cache.as_ref(), &term).await;
            let _ = tx.send((term, page));
        }));
    }
}

/// The wiki page of `term`: from `cache` while fresh, else fetched (its
/// redirect followed) and settled into it (`eden_base::http_cache::settle`).
async fn fetch_page(
    client: &WebClient,
    gate: eden_web::Gate,
    cache: Option<&eden_base::http_cache::HttpCache>,
    term: &str,
) -> Option<String> {
    use eden_base::http_cache::WIKI;

    use eden_base::http_cache::conditional;

    use eden_base::http_cache::fresh_at;

    use eden_base::http_cache::now_secs;

    use eden_base::http_cache::settle;
    let search = search_url(term);
    let stored = cache.and_then(|c| c.find(&search));
    if let Some(entry) = &stored
        && fresh_at(
            entry.fetched,
            WIKI.as_secs().try_into().unwrap_or(i64::MAX),
            now_secs(),
        )
    {
        return Some(String::from_utf8_lossy(&entry.body).into_owned());
    }
    let extra = stored.as_ref().map_or_default(conditional);
    let fields: Vec<(&str, &str)> = extra.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let mut url = search.clone();
    for _ in 0..=MAX_REDIRECTS {
        let response = match client.get(gate, &url, &fields).await {
            Ok(r) => r,
            Err(error) => {
                tracing::debug!(%error, "target info: wiki fetch failed");
                return None;
            }
        };
        if (300..400).contains(&response.status)
            && let Some(next) = response.header("location").and_then(redirect_target)
        {
            url = next;
            continue;
        }
        // GWToolbox keeps any page the wiki answers (no `valid`).
        let response = settle(cache, &search, WIKI, stored, response, &|_| true);
        if response.is_success() {
            return Some(String::from_utf8_lossy(&response.body).into_owned());
        }
        tracing::debug!(status = response.status, "target info: wiki refused");
        return None;
    }
    None
}
