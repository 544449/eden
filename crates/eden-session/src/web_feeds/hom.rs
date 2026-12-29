//! The Hall of Monuments fetch's driver. The rules are
//! `eden_client::web_feeds::hom`'s.
//!
//! - **Switch**: the feature's own ([`HomDriver::frame`]'s `on`,
//!   `EdenCompletionHomFetch`, default off: an automatic fetch from another
//!   host). Off, eden-web refuses before any lookup or socket, and turning it
//!   off drops the fetch in flight.
//! - **Each frame** the owner hands the character the Completion window
//!   shows; each one is asked ONCE per session (GWToolbox fetches on
//!   `CheckProgress(fetch_hom)`), one fetch at a time, off the frame thread.
//!   The result comes back through [`HomDriver::frame`]: the decoded code,
//!   or `None` on any failure (the window then shows every entry).

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::Duration;

use eden_client::web_feeds::hom::{HOM_HOST, Hom, MAX_PAGE, decode, hom_url, legacy_bits};
use eden_web::{FeatureSwitch, Limits, Policy, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::USER_AGENT;

/// One download's budget (OURS; GWToolbox's `Resources::Download` default).
const BUDGET: Duration = Duration::from_secs(10);

/// A fetch's result: the character's name and its decoded code (`None`:
/// failed).
pub type HomResult = (String, Option<Hom>);

/// The fetch's driver.
pub struct HomDriver {
    client: WebClient,
    switch: FeatureSwitch,
    /// Characters asked for this session (fetched or failed).
    asked: BTreeSet<String>,
    task: Option<JoinHandle<Option<()>>>,
    /// The character `task` fetches: asked again if the switch drops it.
    in_flight: Option<String>,
    tx: mpsc::Sender<HomResult>,
    rx: mpsc::Receiver<HomResult>,
    /// Tests: a loopback base in place of `https://hom.guildwars2.com`.
    #[cfg(test)]
    pub(super) base_override: Option<String>,
}

impl HomDriver {
    /// A driver on `handle`, off.
    pub fn new(handle: Handle) -> Self {
        let limits = Limits {
            connect: BUDGET,
            io: BUDGET,
            max_body: MAX_PAGE,
            ..Limits::default()
        };
        Self::with_client(WebClient::new(
            handle,
            Policy::approved().grant(HOM_HOST),
            limits,
            USER_AGENT,
        ))
    }

    pub(super) fn with_client(client: WebClient) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            switch: FeatureSwitch::new(false),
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
    fn url(&self, name: &str) -> String {
        let url = hom_url(name);
        #[cfg(test)]
        if let Some(base) = &self.base_override {
            return url.replacen(&format!("https://{HOM_HOST}"), base, 1);
        }
        url
    }

    /// One frame: the results that arrived, then (with `on`) `wanted`'s
    /// fetch when it was not asked for yet.
    pub fn frame(&mut self, on: bool, wanted: Option<&str>) -> Vec<HomResult> {
        let arrived: Vec<HomResult> = self.rx.try_iter().collect();
        self.switch.set(on);
        if !on {
            // A fetch the switch cuts short sends nothing: ask it again later.
            if self.task.take().is_some_and(|t| !t.is_finished())
                && let Some(name) = self.in_flight.take()
            {
                self.asked.remove(&name);
            }
            return arrived;
        }
        if self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return arrived;
        }
        let Some(name) = wanted.filter(|n| !n.is_empty() && !self.asked.contains(*n)) else {
            return arrived;
        };
        self.asked.insert(name.to_owned());
        self.in_flight = Some(name.to_owned());
        let (client, gate, tx, url, name) = (
            self.client.clone(),
            self.switch.gate(),
            self.tx.clone(),
            self.url(name),
            name.to_owned(),
        );
        self.task = Some(self.client.spawn(&self.switch, async move {
            let hom = match client.get(gate, &url, &[]).await {
                Ok(r) if r.is_success() => String::from_utf8(r.body)
                    .ok()
                    .and_then(|page| legacy_bits(&page).and_then(decode)),
                Ok(r) => {
                    tracing::debug!(status = r.status, "hom: refused");
                    None
                }
                Err(error) => {
                    tracing::debug!(%error, "hom: failed");
                    None
                }
            };
            let _ = tx.send((name, hom));
        }));
        arrived
    }
}
