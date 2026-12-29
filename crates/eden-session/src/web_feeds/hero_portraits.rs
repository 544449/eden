//! The Completion window's hero portraits' driver. The rules
//! are `eden_client::web_feeds::hero_portraits`'s.
//!
//! - **Switch**: the feature's own ([`PortraitDriver::frame`]'s `on`,
//!   `EdenCompletionHeroPortraits`, default off). Off, eden-web refuses before
//!   any lookup or socket, and turning it off drops the fetch in flight.
//! - **Each frame** the owner hands the heroes whose rows show; each one not
//!   yet asked for is asked ONCE per session: its cached file under the
//!   storage root's `img/heros` first (no network), else GWToolbox's remote
//!   (one redirect to `raw.githubusercontent.com` followed), written to the
//!   cache. The bytes come back through [`PortraitDriver::frame`]'s return.
//! - One fetch at a time (GWToolbox loads them lazily, one per row drawn).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use eden_client::web_feeds::hero_portraits::{
    MAX_PORTRAIT, PORTRAIT_HOST, RAW_HOST, cache_path, portrait_url, redirect_target,
};
use eden_web::{FeatureSwitch, Limits, Policy, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::USER_AGENT;

/// One download's budget (OURS; GWToolbox's `Resources::Download` default).
const BUDGET: Duration = Duration::from_secs(10);

/// A JPEG's start of image and first marker prefix.
const JPEG_START: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// Whether cached `bytes` can be a portrait (the portraits are JPEGs): an
/// empty or foreign file is fetched again, not served.
fn looks_like_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&JPEG_START)
}

/// The driver.
pub struct PortraitDriver {
    client: WebClient,
    switch: FeatureSwitch,
    cache: Option<PathBuf>,
    /// Heroes asked for this session (fetched, cached or failed).
    asked: BTreeSet<u32>,
    task: Option<JoinHandle<Option<()>>>,
    /// The hero `task` fetches: asked again if the switch drops the task.
    in_flight: Option<u32>,
    tx: mpsc::Sender<(u32, Vec<u8>)>,
    rx: mpsc::Receiver<(u32, Vec<u8>)>,
    /// Tests: a loopback base in place of `https://github.com`.
    #[cfg(test)]
    pub(super) base_override: Option<String>,
}

impl PortraitDriver {
    /// A driver on `handle`, caching under `cache` (the storage root), off.
    pub fn new(handle: Handle, cache: Option<PathBuf>) -> Self {
        let limits = Limits {
            connect: BUDGET,
            io: BUDGET,
            max_body: MAX_PORTRAIT,
            ..Limits::default()
        };
        Self::with_client(
            WebClient::new(
                handle,
                Policy::approved().grant(PORTRAIT_HOST).grant(RAW_HOST),
                limits,
                USER_AGENT,
            ),
            cache,
        )
    }

    pub(super) fn with_client(client: WebClient, cache: Option<PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            switch: FeatureSwitch::new(false),
            cache,
            asked: BTreeSet::new(),
            task: None,
            in_flight: None,
            tx,
            rx,
            #[cfg(test)]
            base_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn url(&self, hero: u32) -> String {
        let url = portrait_url(hero);
        #[cfg(test)]
        if let Some(base) = &self.base_override {
            return url.replacen(&format!("https://{PORTRAIT_HOST}"), base, 1);
        }
        url
    }

    /// One frame: the portraits that arrived, then (with `on`) the next of
    /// `wanted` not asked for yet.
    pub fn frame(&mut self, on: bool, wanted: &[u32]) -> Vec<(u32, Vec<u8>)> {
        let arrived: Vec<(u32, Vec<u8>)> = self.rx.try_iter().collect();
        self.switch.set(on);
        if !on {
            // A fetch the switch cuts short sends nothing: its hero is asked
            // again once the switch is back on.
            if self.task.take().is_some_and(|t| !t.is_finished())
                && let Some(hero) = self.in_flight.take()
            {
                self.asked.remove(&hero);
            }
            return arrived;
        }
        if self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return arrived;
        }
        let Some(&hero) = wanted.iter().find(|h| !self.asked.contains(h)) else {
            return arrived;
        };
        self.asked.insert(hero);
        self.in_flight = Some(hero);
        let path = self.cache.as_ref().map(|root| cache_path(root, hero));
        let (client, gate, tx, url) = (
            self.client.clone(),
            self.switch.gate(),
            self.tx.clone(),
            self.url(hero),
        );
        self.task = Some(self.client.spawn(&self.switch, async move {
            if let Some(path) = path.clone() {
                let cached = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
                if let Ok(Ok(bytes)) = cached
                    && looks_like_jpeg(&bytes)
                {
                    let _ = tx.send((hero, bytes));
                    return;
                }
            }
            let mut response = match client.get(gate, &url, &[]).await {
                Ok(r) => r,
                Err(error) => {
                    tracing::debug!(%error, hero, "hero portrait: failed");
                    return;
                }
            };
            // GitHub's raw path answers with a redirect to its raw host.
            if (300..400).contains(&response.status)
                && let Some(next) = response
                    .header("location")
                    .and_then(|l| redirect_target(l, hero))
                    .map(str::to_owned)
            {
                response = match client.get(gate, &next, &[]).await {
                    Ok(r) => r,
                    Err(error) => {
                        tracing::debug!(%error, hero, "hero portrait: redirect failed");
                        return;
                    }
                };
            }
            if !response.is_success() || response.body.is_empty() {
                tracing::debug!(status = response.status, hero, "hero portrait: refused");
                return;
            }
            if let Some(path) = path {
                let data = response.body.clone();
                // Whole or not at all: a write cut short must not leave a
                // file every later session would serve.
                let written = tokio::task::spawn_blocking(move || {
                    eden_client::setup::settings::write_atomic(&path, &data)
                })
                .await;
                if !matches!(written, Ok(Ok(()))) {
                    tracing::debug!(hero, "hero portrait: not cached");
                }
            }
            let _ = tx.send((hero, response.body));
        }));
        arrived
    }
}

#[cfg(test)]
mod portrait_tests {
    use std::net::TcpListener;

    use super::{PortraitDriver, looks_like_jpeg};

    /// A cached file is served only when it starts as a JPEG: a torn, empty
    /// or foreign file is fetched again. **Fails if** any non-empty file is
    /// served.
    #[test]
    fn only_a_jpeg_cache_is_served() {
        assert!(looks_like_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]));
        assert!(!looks_like_jpeg(&[]));
        assert!(!looks_like_jpeg(b"<html>404</html>"));
        assert!(!looks_like_jpeg(&[0xFF, 0xD8]));
    }

    /// A fetch the switch cuts short is asked again once it is back on.
    /// The loopback listener never answers, so the fetch is in flight when the
    /// switch turns off. **Fails if** the hero stays marked asked.
    #[test]
    fn a_portrait_cut_short_by_the_switch_is_asked_again() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
        let port = listener.local_addr().expect("port").port();
        let mut driver =
            PortraitDriver::with_client(super::super::loopback::loopback_client(), None);
        driver.base_override = Some(format!("http://127.0.0.1:{port}"));
        let _ = driver.frame(true, &[5]);
        assert_eq!(driver.in_flight, Some(5));
        let _ = driver.frame(false, &[5]);
        assert!(!driver.asked.contains(&5), "asked again later");
        let _ = driver.frame(true, &[5]);
        assert!(driver.task.is_some(), "the fetch starts again");
        drop(listener);
    }
}
