//! The price service — the cache and clock of
//! `eden_client::qol::trader_quotes` fed by one HTTPS GET of GWToolbox's
//! trader quotes, which runs as a task on the live flow's runtime
//! (GWToolbox's `Resources::Download` worker; the result is applied on the
//! next lookup, as its `EnqueueMainTask` does).
//!
//! **The fetch** (`PriceCheckerModule.cpp` 37 the URL, 542–575
//! `FetchPrices`; `Resources.cpp`'s `SetTimeoutSec(10)`): `GET
//! https://kamadan.gwtoolbox.com/trader_quotes` through `eden-web`
//! `kamadan.gwtoolbox.com` is on the approved list, so
//! no live-dial permit is needed. Certificates are verified (GWToolbox turns
//! that off); redirects are not followed; the body is capped at
//! [`MAX_QUOTES_BYTES`]. Through the download cache for 5 minutes
//! (`eden_base::http_cache::PRICES`), a body kept only when it reads as quotes
//! (GWToolbox keeps one that `glz::validate_json` accepts).
//!
//! The live flow lends the fetcher once (`ui_flow::live`); an offline,
//! mock or headless-shot run lends none, so nothing there can fetch. With
//! `EdenTraderValueForMats` off (GWToolbox's default) a lookup answers
//! `None` and asks for nothing, and the fetch's [`Gate`] is closed, so
//! `eden-web` refuses before a socket. At most one fetch is in flight.
//!
//! Not built: GWToolbox's pre-searing branch (`PriceCheckerModule.cpp`
//! 39–44, 292–368, 544–565: a CSV of `docs.google.com`, a host outside
//! the approved list).
//!
//! The item tip's salvage section (`inventory_feed::tip`)
//! calls [`QuoteService::trader_sell_price`] once per listed material per
//! tip build (not per frame), with the prefs read into
//! [`PriceSwitches::from_prefs`], and rebuilds the shown tip when
//! [`QuoteService::generation`] moves. Loot Beacons' gold-value rule calls
//! [`QuoteService::loot_value`] once per drawn drop per frame while the
//! module and a value tier are on.

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use eden_client::qol::trader_quotes::{PriceSwitches, TraderQuotes};
use eden_web::{Gate, Limits, Policy, WebClient};
use tokio::runtime::Handle;

/// `trader_quotes_url` (`PriceCheckerModule.cpp` 37).
pub const QUOTES_URL: &str = "https://kamadan.gwtoolbox.com/trader_quotes";
/// `SetTimeoutSec(10)` (`Resources.cpp`).
const BUDGET: Duration = Duration::from_secs(10);
/// The largest quote body accepted (Eden's number: GWToolbox has none; the
/// body is about 100 KiB).
pub const MAX_QUOTES_BYTES: usize = 4 * 1024 * 1024;
/// Sent as `User-Agent` (GWToolbox sends `GWToolboxpp/<version>`).
const USER_AGENT: &str = concat!("Eden/", env!("CARGO_PKG_VERSION"));

/// One fetch behind the feature's gate: the body, or `None` for a failure
/// (logged at DEBUG as its classification, nothing of the body).
type FetchFuture = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>>;
/// What starts a [`FetchFuture`].
type FetchFn = Arc<dyn Fn(Gate) -> FetchFuture + Send + Sync>;

/// The fetch and the runtime it runs on (the composition root's: eden-web
/// never builds one).
#[derive(Clone)]
struct Fetcher {
    handle: Handle,
    fetch: FetchFn,
}

/// The process's service.
static SERVICE: OnceLock<QuoteService> = OnceLock::new();

/// The process's price service (no fetcher until the live flow lends one).
pub fn service() -> &'static QuoteService {
    SERVICE.get_or_init(|| QuoteService::new(None))
}

/// The live flow's fetcher, lent once per process, on `handle` (opens
/// nothing).
pub fn install(handle: &Handle) {
    let client = WebClient::new(handle.clone(), Policy::approved(), limits(), USER_AGENT);
    service().lend(Fetcher {
        handle: handle.clone(),
        fetch: web_fetch(
            client,
            QUOTES_URL,
            eden_base::http_cache::HttpCache::process(),
        ),
    });
}

/// The fetch's deadlines and cap.
fn limits() -> Limits {
    Limits {
        connect: BUDGET,
        io: BUDGET,
        max_body: MAX_QUOTES_BYTES,
        ..Limits::default()
    }
}

/// `GET url` through `client` (and `cache`): a 2xx body, else `None`.
fn web_fetch(
    client: WebClient,
    url: &'static str,
    cache: Option<eden_base::http_cache::HttpCache>,
) -> FetchFn {
    Arc::new(move |gate| {
        let (client, cache) = (client.clone(), cache.clone());
        Box::pin(async move {
            let valid = |body: &[u8]| eden_client::qol::trader_quotes::parse_quotes(body).is_ok();
            let fetched = eden_base::http_cache::get(
                &client,
                gate,
                cache.as_ref(),
                url,
                eden_base::http_cache::PRICES,
                &valid,
            )
            .await;
            match fetched {
                Ok(response) if response.is_success() => Some(response.body),
                Ok(response) => {
                    tracing::debug!(status = response.status, "trader quotes: fetch refused");
                    None
                }
                Err(error) => {
                    tracing::debug!(%error, "trader quotes: fetch failed");
                    None
                }
            }
        })
    })
}

/// The cache, the fetcher and the fetch in flight.
pub struct QuoteService {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for QuoteService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QuoteService { .. }")
    }
}

struct Inner {
    quotes: TraderQuotes,
    fetch: Option<Fetcher>,
    pending: Option<Receiver<Option<Vec<u8>>>>,
    /// `clock()`'s zero.
    epoch: Instant,
    /// The last lookup's `PriceSwitches::fetches`: the fetch's gate.
    open: bool,
}

impl QuoteService {
    fn new(fetch: Option<Fetcher>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                quotes: TraderQuotes::new(),
                fetch,
                pending: None,
                epoch: Instant::now(),
                open: false,
            }),
        }
    }

    fn lend(&self, fetch: Fetcher) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.fetch.is_none() {
            inner.fetch = Some(fetch);
        }
    }

    /// GWToolbox's `GetTraderSellPrice(MaterialSlot)` for a salvage line.
    pub fn trader_sell_price(&self, material: u8, switches: PriceSwitches) -> Option<u32> {
        self.with(Some(switches), |quotes, now| {
            quotes.trader_sell_price(material, switches, now)
        })
    }

    /// GWToolbox's `GetPriceByItem(item, &name, index)` for the item
    /// tip's trader price section.
    pub fn price_by_item(
        &self,
        item: &eden_client::inventory::Item,
        index: usize,
        switches: PriceSwitches,
    ) -> Option<eden_client::qol::trader_quotes::ItemPrice> {
        self.with(Some(switches), |quotes, now| {
            quotes.price_by_item(item, index, switches, now)
        })
    }

    /// GWToolbox's `GetPriceByItem(item)` for Loot Beacons' gold-value
    /// rule (`maps_hud::loot_beacons`), by the drop's `key`.
    pub fn loot_value(
        &self,
        key: eden_client::qol::trader_quotes::QuoteKey,
        switches: PriceSwitches,
    ) -> Option<u32> {
        self.with(Some(switches), |quotes, now| {
            quotes.loot_value(key, switches, now)
        })
    }

    /// A shot's **fake** quote table, as if fetched (headless shots
    /// only: no request is made for it).
    pub fn receive_for_shot(&self, body: &[u8]) {
        self.with(None, |quotes, _| {
            if let Err(error) = quotes.received(body) {
                tracing::debug!(?error, "trader quotes: the shot's body refused");
            }
        });
    }

    /// Bumped by every accepted quote body (applies a finished fetch first).
    pub fn generation(&self) -> u32 {
        self.with(None, |quotes, _| quotes.generation())
    }

    /// One lookup under the lock: a finished fetch first, then `lookup`, then
    /// the request it raised. `switches` (a priced lookup's) sets the gate.
    fn with<R>(
        &self,
        switches: Option<PriceSwitches>,
        lookup: impl FnOnce(&mut TraderQuotes, u64) -> R,
    ) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(switches) = switches {
            inner.open = switches.fetches();
        }
        inner.collect();
        let now = u64::try_from(inner.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        let answer = lookup(&mut inner.quotes, now);
        inner.start();
        answer
    }
}

impl Inner {
    /// A finished fetch into the cache (`FetchPrices`' callback, 363–370).
    fn collect(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let outcome = match pending.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        self.pending = None;
        match outcome {
            Some(body) => {
                if let Err(error) = self.quotes.received(&body) {
                    tracing::debug!(?error, "trader quotes: body refused");
                }
            }
            None => self.quotes.failed(),
        }
    }

    /// The request a lookup raised, as a task on the fetcher's runtime.
    /// Without a fetcher the request is dropped (nothing to ask; the clock
    /// waits an interval).
    fn start(&mut self) {
        if !self.quotes.take_request() || self.pending.is_some() {
            return;
        }
        let Some(fetcher) = self.fetch.clone() else {
            return;
        };
        let gate = Gate::new(self.open);
        let (done, pending) = mpsc::channel();
        let fetch = (fetcher.fetch)(gate);
        drop(fetcher.handle.spawn(async move {
            // A closed receiver (the service is gone) needs no answer.
            let _ = done.send(fetch.await);
        }));
        self.pending = Some(pending);
    }
}

#[cfg(test)]
mod tests;
