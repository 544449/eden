//! The material price viewer's two GETs, and the Trade window's
//! favor (`GET {SITE}/favor`), on the live flow's
//! runtime through `eden-web`, as the trade feed's price checker
//! fetches (`crate::trader_quotes`): `GET {SITE}/trader_quotes` and `GET
//! {SITE}/pricing_history/{id}/{from}/{to}`
//! (`eden_client::qol::material_prices`). `kamadan.gwtoolbox.com` is on
//! the approved list. A request is made only while the window is
//! open (its gate); an offline, mock or shot run lends no client, so nothing
//! there can fetch. Bodies are capped at [`MAX_BYTES`]; nothing of a body is
//! logged.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use eden_client::qol::material_prices::{HistoryRange, SITE, history_path};
use eden_web::{Gate, Limits, Policy, WebClient};
use tokio::runtime::Handle;

/// The largest body accepted (the JSON reader's own bound).
pub const MAX_BYTES: usize = eden_client::qol::builds::json::MAX_INPUT;
/// A request's deadlines (the price checker's `SetTimeoutSec(10)`).
const BUDGET: Duration = Duration::from_secs(10);
/// Sent as `User-Agent`.
const USER_AGENT: &str = concat!("Eden/", env!("CARGO_PKG_VERSION"));

/// What was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `/trader_quotes`.
    Quotes,
    /// `/favor`.
    Favor,
    /// `/pricing_history/{id}/{from}/{to}`.
    History(String, HistoryRange),
}

impl Request {
    /// The request's URL.
    pub fn url(&self) -> String {
        match self {
            Self::Quotes => format!("{SITE}/trader_quotes"),
            Self::Favor => format!("{SITE}/favor"),
            Self::History(id, range) => format!("{SITE}{}", history_path(id, *range)),
        }
    }
}

/// The client, lent by the live flow, and the requests in flight.
#[derive(Default)]
pub struct Fetcher {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for Fetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("material_prices::Fetcher { .. }")
    }
}

#[derive(Default)]
struct Inner {
    client: Option<(Handle, WebClient)>,
    pending: Vec<(Request, Receiver<Option<Vec<u8>>>)>,
}

static FETCHER: OnceLock<Fetcher> = OnceLock::new();

/// The process's fetcher (no client until the live flow lends one).
pub fn fetcher() -> &'static Fetcher {
    FETCHER.get_or_init(Fetcher::default)
}

/// The live flow's client, lent once per process, on `handle`.
pub fn install(handle: &Handle) {
    let limits = Limits {
        connect: BUDGET,
        io: BUDGET,
        max_body: MAX_BYTES,
        ..Limits::default()
    };
    let client = WebClient::new(handle.clone(), Policy::approved(), limits, USER_AGENT);
    let mut inner = fetcher()
        .inner
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if inner.client.is_none() {
        inner.client = Some((handle.clone(), client));
    }
}

impl Fetcher {
    /// Starts `request` behind `open` (the window shown); `false` when there
    /// is no client or the same request is in flight.
    pub fn request(&self, request: Request, open: bool) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.pending.iter().any(|(r, _)| *r == request) {
            return false;
        }
        let Some((handle, client)) = inner.client.clone() else {
            return false;
        };
        let (done, pending) = mpsc::channel();
        let url = request.url();
        drop(handle.spawn(Box::pin(async move {
            let body = match Box::pin(client.get(Gate::new(open), &url, &[])).await {
                Ok(response) if response.is_success() => Some(response.body),
                Ok(response) => {
                    tracing::debug!(status = response.status, "material prices: refused");
                    None
                }
                Err(error) => {
                    tracing::debug!(%error, "material prices: fetch failed");
                    None
                }
            };
            let _ = done.send(body);
        })));
        inner.pending.push((request, pending));
        true
    }

    /// The requests that finished: each with its body, `None` on a failure.
    pub fn take_done(&self) -> Vec<(Request, Option<Vec<u8>>)> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let mut done = Vec::new();
        inner.pending.retain(|(request, rx)| match rx.try_recv() {
            Ok(body) => {
                done.push((request.clone(), body));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                done.push((request.clone(), None));
                false
            }
        });
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both URLs are under the approved site; without a client nothing is
    /// asked. Fails with a URL off `kamadan.gwtoolbox.com`.
    #[test]
    fn the_requests_stay_on_the_site_and_need_a_client() {
        let range = HistoryRange {
            from_ms: 1,
            to_ms: 2,
        };
        assert_eq!(
            Request::Quotes.url(),
            "https://kamadan.gwtoolbox.com/trader_quotes"
        );
        assert_eq!(
            Request::History("0b03a2".to_owned(), range).url(),
            "https://kamadan.gwtoolbox.com/pricing_history/0b03a2/1/2"
        );
        assert_eq!(Request::Favor.url(), "https://kamadan.gwtoolbox.com/favor");
        let f = Fetcher::default();
        assert!(!f.request(Request::Quotes, true), "no client lent");
        assert_eq!(f.take_done(), Vec::new());
    }
}
