//! The one HTTPS GET of GWToolbox's `/hom`
//! (`HallOfMonumentsModule::AsyncGetAccountAchievements`,
//! `HallOfMonumentsModule.cpp` 290–336), over `eden-network`'s
//! [`HttpTransport`]. The path
//! and the read of the answer are `eden_client::qol::web`'s; this module only
//! moves the bytes.
//!
//! **Who may call it**: the composition root, on the player's typed `/hom`
//! only, and only with the user's live-dial permit — [`HomFetcher::live`]
//! takes the run's [`LiveDial`], and a transport without one refuses every
//! non-loopback host before name resolution (`NetworkError::DialRefused`,
//! loopback only). No test reaches a real host: they hand
//! [`HomFetcher::with_transport`] a double, or the real transport without a
//! permit at a `.invalid` host.
//!
//! | GWToolbox `Resources::Download` | Eden |
//! |---|---|
//! | GET, `SetTimeoutSec(10)` | [`BUDGET`] for the whole request |
//! | `IsSuccessful()` (a 2xx) else `false` | a non-2xx is `NetworkError::Status` |
//! | `SetVerifyPeer(false)`, `SetVerifyHost(false)` | verified, always |
//! | `SetFollowLocation(true)` | a redirect is a failure (the seam follows none) |
//! | no body cap | [`MAX_HOM_BYTES`]; a larger body is a failure |
//!
//! A failure is logged once, at DEBUG, as its classification: no path (it
//! carries a character's name), no body.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `HallOfMonumentsModule.cpp` / `Resources.cpp`.

use core::time::Duration;
use std::sync::Arc;

use eden_core::Opaque;
use eden_network::http::{HttpMethod, HttpRequest, HttpTransport, Origin, live_transport};

use crate::net::LiveDial;

pub use eden_network::http::NetworkError as HomFetchError;

/// `AsyncGetAccountAchievements`' host.
pub const HOM_HOST: &str = "hom.guildwars2.com";
/// `InitRestClient`'s `SetTimeoutSec(10)`.
pub const BUDGET: Duration = Duration::from_secs(10);
/// The largest answer accepted (Eden's number: GWToolbox has none).
pub const MAX_HOM_BYTES: usize = 1024 * 1024;
/// The 2xx range `IsSuccessful` admits.
const SUCCESS: core::ops::Range<u16> = 200..300;

/// The Hall of Monuments' origin and the transport that reaches it.
#[derive(Clone, Debug)]
pub struct HomFetcher {
    transport: Arc<dyn HttpTransport>,
    origin: Origin,
}

impl HomFetcher {
    /// The fetcher for the user's live run: `https://` [`HOM_HOST`] over a
    /// transport lent `permit`, with `build_id`'s user agent. Opens nothing.
    #[must_use]
    pub fn live(build_id: u32, permit: &LiveDial) -> Self {
        Self::with_transport(live_transport(build_id, permit), Origin::secure(HOM_HOST))
    }

    /// Any transport and origin (tests: a double, a `.invalid` host).
    #[must_use]
    pub fn with_transport(transport: Arc<dyn HttpTransport>, origin: Origin) -> Self {
        Self { transport, origin }
    }

    /// One blocking GET of `path` (`eden_client::qol::web::hom_character_path`),
    /// at most [`BUDGET`]: the body of a 2xx answer.
    ///
    /// # Errors
    ///
    /// The transport's classification, or `Status` for any other answer;
    /// logged at DEBUG.
    pub fn fetch(&self, path: &str) -> Result<Vec<u8>, HomFetchError> {
        let request = HttpRequest {
            method: HttpMethod::Get,
            origin: &self.origin,
            path,
            query: None,
            headers: &[],
            body: Opaque::new(&[], "hom request body"),
            max_response_bytes: MAX_HOM_BYTES,
            budget: BUDGET,
        };
        let answer = self.transport.execute(&request).and_then(|response| {
            if SUCCESS.contains(&response.status) {
                Ok(response.body)
            } else {
                Err(HomFetchError::Status(response.status))
            }
        });
        if let Err(error) = &answer {
            tracing::debug!(?error, "hom: fetch failed");
        }
        answer
    }
}

#[cfg(test)]
mod tests;
