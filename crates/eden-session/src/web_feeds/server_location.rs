//! The driver: the server location lookup. The rules are
//! `eden_client::web_feeds::server_location`'s.
//!
//! **Allow-list.** The client's policy grants [`GEO_HOST`], but every request
//! passes the feature's switch as its gate. With the switch off, eden-web refuses
//! before any DNS lookup or socket, and turning it off drops a lookup in flight.
//!
//! **Each frame** the owner calls [`ServerLocationDriver::frame`] with the
//! prefs and the game server's address (from `qol::server_info`'s host).
//! `web_feeds::host` holds it for the live session; the
//! Server Info widget (`world_ui::hud::trade_feed::qol_server_location`)
//! pumps it while shown.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eden_client::web_feeds::server_location::{
    GEO_HOST, GeoPrefs, ServerLocations, TRIES, geo_url, parse_geo,
};
use eden_web::{FeatureSwitch, Limits, Policy, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::USER_AGENT;

/// A reply is a few hundred bytes (OURS).
const MAX_REPLY: usize = 64 * 1024;
/// One download's budget (OURS; GWToolbox's `Resources::Download` default).
const BUDGET: Duration = Duration::from_secs(10);

/// The driver.
pub struct ServerLocationDriver {
    client: WebClient,
    switch: FeatureSwitch,
    /// The addresses seen and their lines.
    pub state: ServerLocations,
    task: Option<JoinHandle<Option<()>>>,
    tx: mpsc::Sender<(String, String, String)>,
    rx: mpsc::Receiver<(String, String, String)>,
    /// Tests: a loopback base URL in place of `https://api.ipgeolocation.io`.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) base_override: Option<String>,
}

impl ServerLocationDriver {
    /// A driver on `handle`, off.
    pub fn new(handle: Handle) -> Self {
        let limits = Limits {
            connect: BUDGET,
            io: BUDGET,
            max_body: MAX_REPLY,
            ..Limits::default()
        };
        Self::with_client(WebClient::new(
            handle,
            Policy::approved().grant(GEO_HOST),
            limits,
            USER_AGENT,
        ))
    }

    pub(super) fn with_client(client: WebClient) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            switch: FeatureSwitch::new(false),
            state: ServerLocations::new(),
            task: None,
            tx,
            rx,
            #[cfg(any(test, feature = "test-support"))]
            base_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn url(&self, prefs: &GeoPrefs, ip: &str) -> Option<String> {
        let url = geo_url(prefs, ip)?;
        #[cfg(any(test, feature = "test-support"))]
        if let Some(base) = &self.base_override {
            let prefix = format!("https://{GEO_HOST}");
            return Some(url.replacen(&prefix, base, 1));
        }
        Some(url)
    }

    /// One frame: take finished replies, then ask for `server_ip` when
    /// wanted.
    pub fn frame(&mut self, now: Instant, prefs: &GeoPrefs, server_ip: Option<&str>) {
        while let Ok((ip, city, country)) = self.rx.try_recv() {
            self.state.fill(&ip, city, country);
        }
        let on = prefs.active_key().is_some();
        self.switch.set(on);
        if !on {
            self.task = None;
            return;
        }
        let Some(ip) = server_ip else { return };
        if self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let Some(url) = self.url(prefs, ip) else {
            return;
        };
        if !self.state.wanted(ip, now) {
            return;
        }
        let client = self.client.clone();
        let gate = self.switch.gate();
        let tx = self.tx.clone();
        let ip = ip.to_owned();
        self.task = Some(self.client.spawn(&self.switch, async move {
            for _ in 0..TRIES {
                match client.get(gate, &url, &[]).await {
                    Ok(r) if r.is_success() => {
                        if let Some((city, country)) = parse_geo(&r.body) {
                            let _ = tx.send((ip, city, country));
                        }
                        return;
                    }
                    // The address stays out of the log (it is in the URL).
                    Ok(r) => tracing::debug!(status = r.status, "server location: refused"),
                    Err(error) => tracing::debug!(%error, "server location: failed"),
                }
            }
        }));
    }

    /// `"city, country"` for `ip`, once known.
    pub fn line(&self, ip: &str) -> Option<String> {
        self.state.line(ip)
    }
}
