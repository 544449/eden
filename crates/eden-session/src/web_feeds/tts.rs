//! The driver: GWToolbox's TTS voice. It posts a line's provider request
//! ([`VoiceJob`]: `tts.gwtoolbox.com` by default, or the provider the
//! player chose with their key) and hands the MP3 back. The rules are
//! `eden_client::web_feeds::tts`'s. Playing the MP3 (`eden-audio`) is the
//! wiring's. There is no other voice: a line without an MP3 is not said.
//!
//! - **Switch.** One switch: [`TtsDriver::set_enabled`] (NPC speech on). Off,
//!   nothing is posted, and turning it off drops the request in flight at
//!   once.
//! - **One at a time.** While a line is in flight ([`TtsDriver::busy`]) a
//!   new one is not voiced (`GenerateVoice`, 1287–1289); a stopped line's
//!   reply is dropped by the host, not the request.
//! - **Cache.** With a cache folder (`NPCVoiceCache`; the local storage
//!   root), a voiced line is kept at `<folder>/<language>/<key>.mp3`, and a
//!   hit is played without a request (1351–1356), whatever the provider.
//! - **Hosts.** The providers' own hosts only (`https`); Kokoro's is the
//!   address the player typed, `http` or `https` as GWToolbox's `RestClient`
//!   takes it (default `http://localhost:8880`, 1176), reached with its
//!   120 s deadline (1214).
//!
//! `web_feeds::host` holds it for the live session (no
//! cache folder yet); the shell's speech frame (`map_view`) feeds it.

use std::path::PathBuf;
use std::sync::mpsc;

use eden_client::web_feeds::tts::{Provider, ProviderRequest, TIMEOUT, VoiceRequest, language_dir};
use eden_web::{FeatureSwitch, Limits, Policy, Url, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::USER_AGENT;

/// The largest MP3 accepted (512 characters of speech is well under a minute;
/// Google's base64 reply is a third larger).
const MAX_MP3: usize = 8 * 1024 * 1024;

/// The fixed providers' hosts (`GenerateVoiceOpenAI` … `PlayHT`).
const PROVIDER_HOSTS: [&str; 4] = [
    "api.openai.com",
    "api.elevenlabs.io",
    "texttospeech.googleapis.com",
    "api.play.ht",
];

/// A line to voice: its request (the cache key, the language) and the
/// chosen provider's request, or the voice log's line when one cannot be
/// made ("No API Key", …).
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceJob {
    /// The line.
    pub request: VoiceRequest,
    /// The provider's request.
    pub post: Result<ProviderRequest, &'static str>,
}

/// A voiced line.
#[derive(Clone, PartialEq, Eq)]
pub struct Voiced {
    /// The cache key (which line it is).
    pub key: String,
    /// The MP3.
    pub mp3: Vec<u8>,
}

impl std::fmt::Debug for Voiced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voiced")
            .field("bytes", &self.mp3.len())
            .finish_non_exhaustive()
    }
}

/// The driver.
pub struct TtsDriver {
    client: WebClient,
    /// The runtime, for Kokoro's own client (its host and deadline); `None`
    /// in tests, which post through `client`.
    handle: Option<Handle>,
    switch: FeatureSwitch,
    cache: Option<PathBuf>,
    task: Option<JoinHandle<Option<()>>>,
    tx: mpsc::Sender<Voiced>,
    rx: mpsc::Receiver<Voiced>,
    /// The voice-log lines (`VoiceLog`) the requests wrote, each with the
    /// cache key of the line it needs still wanted (empty: none).
    log_tx: mpsc::Sender<(String, String)>,
    log_rx: mpsc::Receiver<(String, String)>,
    /// Tests: a loopback URL instead of the request's.
    #[cfg(test)]
    pub(super) url_override: Option<String>,
}

/// `limit` for both deadlines.
fn limits(limit: std::time::Duration) -> Limits {
    Limits {
        connect: limit,
        io: limit,
        max_body: MAX_MP3,
        ..Limits::default()
    }
}

impl TtsDriver {
    /// A driver on `handle`, caching under `cache` when given. It is off
    /// until [`Self::set_enabled`].
    pub fn new(handle: Handle, cache: Option<PathBuf>) -> Self {
        let policy = PROVIDER_HOSTS
            .iter()
            .fold(Policy::approved(), |p, host| p.grant(host));
        let client = WebClient::new(handle.clone(), policy, limits(TIMEOUT), USER_AGENT);
        Self {
            handle: Some(handle),
            ..Self::with_client(client, cache)
        }
    }

    pub(super) fn with_client(client: WebClient, cache: Option<PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel();
        let (log_tx, log_rx) = mpsc::channel();
        Self {
            client,
            handle: None,
            switch: FeatureSwitch::new(false),
            cache,
            task: None,
            tx,
            rx,
            log_tx,
            log_rx,
            #[cfg(test)]
            url_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn url(&self, post: &ProviderRequest) -> String {
        #[cfg(test)]
        if let Some(url) = &self.url_override {
            return url.clone();
        }
        post.url.clone()
    }

    /// The client for `post`: Kokoro's own (the player's host, `http` or
    /// `https` as typed, its deadline), else the providers'.
    fn client_for(&self, post: &ProviderRequest) -> WebClient {
        match (&self.handle, post.provider) {
            (Some(handle), Provider::Kokoro) => {
                let host = Url::parse(&post.url).map_or_default(|u| u.host);
                let policy = Policy::approved().grant(&host);
                WebClient::new(handle.clone(), policy, limits(post.timeout), USER_AGENT)
                    .allow_http()
            }
            _ => self.client.clone(),
        }
    }

    /// Turns the source on or off; off drops the request in flight.
    pub fn set_enabled(&mut self, on: bool) {
        self.switch.set(on);
        if !on {
            self.task = None;
        }
    }

    /// A line is in flight (`generating_voice`): until its reply, or its
    /// failure, no other line is voiced.
    pub fn busy(&self) -> bool {
        self.task.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Voices `job`; `false` when the source is off or a line is in flight
    /// ([`Self::busy`]).
    pub fn speak(&mut self, job: &VoiceJob) -> bool {
        if !self.switch.is_on() || self.busy() {
            return false;
        }
        let request = &job.request;
        let key = request.cache_key();
        let path = self
            .cache
            .as_ref()
            .map(|dir| dir.join(language_dir(request.language)).join(&key));
        let post = job.post.clone().map(|p| {
            let url = self.url(&p);
            (self.client_for(&p), ProviderRequest { url, ..p })
        });
        let gate = self.switch.gate();
        let tx = self.tx.clone();
        let log_tx = self.log_tx.clone();
        let pending_tx = self.log_tx.clone();
        let log = move |line: String| {
            let _ = log_tx.send((String::new(), line));
        };
        self.task = Some(self.client.spawn(&self.switch, async move {
            if let Some(path) = path.clone() {
                let cached = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
                if let Ok(Ok(mp3)) = cached
                    && !mp3.is_empty()
                {
                    let _ = tx.send(Voiced { key, mp3 });
                    return;
                }
            }
            // The provider's `GenerateVoice*` and `PostJson` (1063–1085).
            let mp3 = match post {
                Err(line) => {
                    log(line.to_owned());
                    Vec::new()
                }
                Ok((client, post)) => {
                    let headers: Vec<(&str, &str)> =
                        post.headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
                    let posted = client
                        .post(
                            gate,
                            &post.url,
                            "application/json",
                            post.body.as_bytes(),
                            &headers,
                        )
                        .await;
                    match posted {
                        Ok(r) if r.is_success() => match post.provider.audio(r.body) {
                            Ok((mp3, line)) => {
                                log(line);
                                mp3
                            }
                            Err(line) => {
                                log(line.to_owned());
                                Vec::new()
                            }
                        },
                        Ok(r) => {
                            tracing::debug!(status = r.status, "tts: voice refused");
                            log(post.status_line(r.status));
                            if !r.body.is_empty() {
                                log(format!(
                                    "Error response: {}",
                                    String::from_utf8_lossy(&r.body)
                                ));
                            }
                            Vec::new()
                        }
                        Err(error) => {
                            tracing::debug!(%error, "tts: voice failed");
                            log(post.failed_line(&error.to_string()));
                            Vec::new()
                        }
                    }
                }
            };
            if mp3.is_empty() {
                // Only for a line still wanted (`IsPending` first, 1361–1368).
                let _ = pending_tx.send((key, "Failed to generate voice data".to_owned()));
                return;
            }
            if let Some(path) = path {
                let data = mp3.clone();
                let shown = path.display().to_string();
                let written = tokio::task::spawn_blocking(move || {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir)?;
                    }
                    std::fs::write(path, data)
                })
                .await;
                // GWToolbox plays nothing it could not write (1378–1384).
                if !matches!(written, Ok(Ok(()))) {
                    log(format!("Failed to write audio data to file: {shown}"));
                    return;
                }
            }
            let _ = tx.send(Voiced { key, mp3 });
        }));
        true
    }

    /// A voiced line, if one is ready.
    pub fn poll(&self) -> Option<Voiced> {
        self.rx.try_recv().ok()
    }

    /// The voice-log lines written since the last call, each with the key
    /// of the line it needs still wanted (empty: none).
    pub fn take_logs(&self) -> Vec<(String, String)> {
        self.log_rx.try_iter().collect()
    }
}
