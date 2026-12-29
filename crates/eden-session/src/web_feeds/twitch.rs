//! The driver of GWToolbox's Twitch module: the chat socket
//! (`eden_web::WebClient::tls_lines`) and the sign-in POSTs, on the live
//! runtime. The rules are `eden_client::web_feeds::twitch`'s.
//!
//! - [`TwitchDriver::connect`]: `Connect` (`TwitchModule.cpp` 395-436).
//! - [`TwitchDriver::disconnect`]: `Disconnect` / `IRC::disconnect` (the
//!   `QUIT`, then the socket closed).
//! - [`TwitchDriver::frame`]: `Update` (438-455): the replies handled, the
//!   ping (`IRC::ping`), the pending refresh and connect, the device flow's
//!   polls (`GetOauthToken`'s loop, 130-165).
//! - [`TwitchDriver::get_token`]: "Click Here to get a Twitch Oauth Token".
//! - [`TwitchDriver::whisper`]: `SendChatCallback` (320-347).
//!
//! Held by `web_feeds::host`; pumped by `world_ui::twitch`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eden_client::eden_text::EdenText;
use eden_client::web_feeds::twitch::{
    self as tw, DeviceAuth, DeviceError, Effect, Irc, Show, Token,
};
use eden_web::{FeatureSwitch, Limits, LineSender, Policy, WebClient};
use tokio::runtime::Handle;

/// A sign-in POST's deadline (`Resources::Post` has curl's).
const POST_TIMEOUT: Duration = Duration::from_secs(10);
/// A sign-in answer's most bytes
const MAX_ANSWER: usize = 64 * 1024;
/// A closed socket's `QUIT` gets this long to go out.
const CLOSE_AFTER: Duration = Duration::from_millis(500);

/// What the world is told. `Debug` does not print the page to open: its
/// address carries the sign-in's code.
#[derive(Clone, PartialEq, Eq)]
pub enum TwEvent {
    /// A chat line on GWCA1: sender, message (`WriteChat`).
    Chat(String, String),
    /// A local line (`Log::*`).
    Line(EdenText),
    /// A chat line of the module's own, with its `%str1%` / `%str2%`.
    Notice(EdenText, [String; 2]),
    /// A local line of the service's own words (`Log::Warning(response)`).
    Text(String),
    /// A page to open (`ShellExecuteA(verification_uri)`).
    Open(String),
    /// A new token and refresh token to save (`StoreOauthToken`).
    Token(Token),
}

impl std::fmt::Debug for TwEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Chat(sender, text) => f.debug_tuple("Chat").field(sender).field(text).finish(),
            Self::Line(text) => f.debug_tuple("Line").field(text).finish(),
            Self::Notice(text, _) => f.debug_tuple("Notice").field(text).finish(),
            Self::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Self::Open(_) => f.write_str("Open(..)"),
            Self::Token(token) => f.debug_tuple("Token").field(token).finish(),
        }
    }
}

/// What the tasks report.
enum Got {
    /// A socket's line, by its generation.
    Line(u32, String),
    /// A socket closed, by its generation.
    Closed(u32),
    Device(Result<DeviceAuth, String>),
    Poll(Option<Token>),
    /// A refresh's answer, with the token and refresh token it was for.
    Refresh(Option<Token>, String, String),
}

/// `GetOauthToken`'s loop.
struct Fetch {
    device_code: String,
    interval: u64,
    started: Instant,
    next: Instant,
    polling: bool,
}

/// The driver.
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct TwitchDriver {
    client: WebClient,
    /// "Enable Twitch integration".
    on: FeatureSwitch,
    /// This connection's switch.
    socket: FeatureSwitch,
    /// Its outgoing queue.
    out: Option<LineSender>,
    /// The socket's generation (a closed one's late lines are dropped).
    generation: u32,
    /// A socket being closed after its `QUIT`.
    closing: Option<(FeatureSwitch, Instant)>,
    /// `connected` (`IRC::is_connected`: the socket is up).
    connected: bool,
    irc: Irc,
    show: Show,
    /// The saved token, refresh token and channel.
    token: String,
    refresh: String,
    channel: String,
    ping_sent: Option<Instant>,
    pong: Option<Instant>,
    /// `fetch_oauth_token`: the device flow, or a refresh, in flight.
    fetch: Option<Fetch>,
    refreshing: bool,
    token_refresh_attempted: bool,
    pending_refresh: bool,
    pending_connect: bool,
    /// The chat host (a test's own).
    host: String,
    port: u16,
    tx: mpsc::Sender<Got>,
    rx: mpsc::Receiver<Got>,
}

impl TwitchDriver {
    /// An off driver on `handle`: Twitch's chat and sign-in hosts only.
    pub fn new(handle: Handle) -> Self {
        let policy = Policy::approved().grant(tw::IRC_HOST).grant(tw::ID_HOST);
        let limits = Limits {
            connect: POST_TIMEOUT,
            io: POST_TIMEOUT,
            max_body: MAX_ANSWER,
            ..Limits::default()
        };
        Self::with_client(WebClient::new(handle, policy, limits, super::USER_AGENT))
    }

    pub(super) fn with_client(client: WebClient) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            on: FeatureSwitch::new(false),
            socket: FeatureSwitch::new(false),
            out: None,
            generation: 0,
            closing: None,
            connected: false,
            irc: Irc::default(),
            show: Show {
                messages: true,
                join: true,
                leave: true,
            },
            token: String::new(),
            refresh: String::new(),
            channel: String::new(),
            ping_sent: None,
            pong: None,
            fetch: None,
            refreshing: false,
            token_refresh_attempted: false,
            pending_refresh: false,
            pending_connect: false,
            host: tw::IRC_HOST.to_owned(),
            port: tw::IRC_PORT,
            tx,
            rx,
        }
    }

    /// A test's chat server.
    #[cfg(test)]
    pub(super) fn set_server(&mut self, host: &str, port: u16) {
        self.host = host.to_owned();
        self.port = port;
    }

    /// The switch; off closes the socket.
    pub fn set_enabled(&mut self, on: bool) {
        self.on.set(on);
        if !on {
            self.disconnect();
        }
    }

    /// The rows' settings each frame.
    pub fn set_settings(&mut self, show: Show, token: &str, refresh: &str, channel: &str) {
        self.show = show;
        token.clone_into(&mut self.token);
        refresh.clone_into(&mut self.refresh);
        channel.clone_into(&mut self.channel);
    }

    /// `IsConnected`.
    pub const fn connected(&self) -> bool {
        self.connected
    }

    /// The token edited (`irc_password`'s `InputText`, 495-498).
    pub fn token_edited(&mut self) {
        self.token_refresh_attempted = false;
    }

    /// The switch or the button: `pending_connect` (with the refresh
    /// allowed again, 462, 474).
    pub fn request_connect(&mut self) {
        self.token_refresh_attempted = false;
        self.pending_connect = true;
    }

    /// `Connect`.
    fn connect(&mut self) {
        if !self.on.is_on() || self.connected {
            return;
        }
        if self.fetch.is_some() || self.refreshing || !tw::usable_token(&self.token) {
            return;
        }
        self.irc = Irc::new(&self.channel);
        self.generation = self.generation.wrapping_add(1);
        self.socket.set(false);
        self.socket = FeatureSwitch::new(true);
        let (out, mut queue) = eden_web::line_queue();
        let _ = out.send(tw::login(&self.token).into_bytes());
        self.out = Some(out);
        self.connected = true;
        self.ping_sent = None;
        self.pong = None;
        let (client, gate, tx) = (self.client.clone(), self.on.gate(), self.tx.clone());
        let (host, port, g) = (self.host.clone(), self.port, self.generation);
        let task = async move {
            let Ok(mut lines) = client.tls_lines(gate, &host, port).await else {
                let _ = tx.send(Got::Closed(g));
                return;
            };
            while let Ok(Some(line)) = lines.next_line(&mut queue, tw::LINE_MAX).await {
                if tx
                    .send(Got::Line(g, String::from_utf8_lossy(&line).into_owned()))
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx.send(Got::Closed(g));
        };
        drop(self.client.spawn(&self.socket, task));
    }

    /// `Disconnect`: `QUIT Leaving`, then the socket closed (a moment later,
    /// so the `QUIT` goes out).
    pub fn disconnect(&mut self) {
        if let Some(out) = self.out.take() {
            let _ = out.send(b"QUIT Leaving\r\n".to_vec());
        }
        let socket = std::mem::replace(&mut self.socket, FeatureSwitch::new(false));
        if let Some((old, _)) = self.closing.replace((socket, Instant::now())) {
            old.set(false);
        }
        self.generation = self.generation.wrapping_add(1);
        self.connected = false;
    }

    /// `SendChatCallback`: a whisper to "Twitch" while connected goes to the
    /// channel and is echoed; `false` when it is not ours.
    pub fn whisper(&mut self, to: &str, message: &str) -> (bool, Vec<TwEvent>) {
        let Some(content) = tw::whisper_content(to, message).filter(|_| self.connected) else {
            return (false, Vec::new());
        };
        let sent = self.out.as_ref().is_some_and(|o| {
            o.send(tw::privmsg(&self.irc.channel, content).into_bytes())
                .is_ok()
        });
        let events = if sent {
            self.irc
                .echo(content, self.show)
                .map(|(s, t)| TwEvent::Chat(s, t))
                .into_iter()
                .collect()
        } else {
            vec![TwEvent::Line(EdenText::TwitchSendFailed)]
        };
        (true, events)
    }

    /// `GetOauthToken`: the device request; the page opens, then the polls.
    pub fn get_token(&mut self) {
        if self.fetch.is_some() || self.refreshing {
            return;
        }
        let now = Instant::now();
        self.fetch = Some(Fetch {
            device_code: String::new(),
            interval: 0,
            started: now,
            next: now,
            polling: true,
        });
        let (client, tx) = (self.client.clone(), self.tx.clone());
        drop(self.client.spawn(&FeatureSwitch::new(true), async move {
            let body = tw::device_body();
            let answer = client
                .post(always(), tw::DEVICE_URL, tw::FORM, body.as_bytes(), &[])
                .await;
            let got = match answer {
                Ok(r) if (200..300).contains(&r.status) => {
                    tw::device_auth(&String::from_utf8_lossy(&r.body)).map_err(|e| match e {
                        DeviceError::Parse => String::new(),
                        DeviceError::Invalid => "invalid".to_owned(),
                    })
                }
                Ok(r) => Err(format!("!{}", String::from_utf8_lossy(&r.body))),
                Err(e) => Err(format!("!{e}")),
            };
            let _ = tx.send(Got::Device(got));
        }));
    }

    /// `RefreshOauthToken`.
    fn refresh(&mut self, events: &mut Vec<TwEvent>) {
        if self.fetch.is_some() || self.refreshing || !self.on.is_on() {
            return;
        }
        if self.refresh.is_empty() {
            events.push(TwEvent::Line(EdenText::TwitchExpired));
            return;
        }
        self.refreshing = true;
        let (client, tx) = (self.client.clone(), self.tx.clone());
        let (token, refresh) = (self.token.clone(), self.refresh.clone());
        drop(self.client.spawn(&FeatureSwitch::new(true), async move {
            let body = tw::refresh_body(&refresh);
            let answer = client
                .post(always(), tw::TOKEN_URL, tw::FORM, body.as_bytes(), &[])
                .await;
            let got = match answer {
                Ok(r) if (200..300).contains(&r.status) => {
                    tw::token(&String::from_utf8_lossy(&r.body))
                }
                _ => None,
            };
            let _ = tx.send(Got::Refresh(got, token, refresh));
        }));
    }

    /// One frame (`Update`): the events since the last.
    pub fn frame(&mut self, now: Instant) -> Vec<TwEvent> {
        let mut events = Vec::new();
        if let Some((socket, at)) = self.closing.as_ref()
            && now.duration_since(*at) > CLOSE_AFTER
        {
            socket.set(false);
            self.closing = None;
        }
        while let Ok(got) = self.rx.try_recv() {
            self.got(got, now, &mut events);
        }
        if std::mem::take(&mut self.pending_refresh) {
            self.refresh(&mut events);
        }
        if std::mem::take(&mut self.pending_connect) {
            self.connect();
        }
        if self.connected {
            self.ping(now);
        }
        self.poll(now);
        events
    }

    #[allow(clippy::arithmetic_side_effects, reason = "intervals of seconds")]
    fn got(&mut self, got: Got, now: Instant, events: &mut Vec<TwEvent>) {
        match got {
            Got::Closed(g) if g == self.generation => {
                self.connected = false;
                self.out = None;
            }
            Got::Line(g, line) if g == self.generation => self.line(&line, now, events),
            Got::Closed(_) | Got::Line(..) => {}
            Got::Device(Ok(auth)) => {
                events.push(TwEvent::Open(auth.verification_uri));
                if let Some(f) = self.fetch.as_mut() {
                    f.device_code = auth.device_code;
                    f.interval = u64::from(auth.interval);
                    f.next = now + Duration::from_secs(f.interval);
                    f.polling = false;
                }
            }
            Got::Device(Err(why)) => {
                self.fetch = None;
                events.push(match why.strip_prefix('!') {
                    Some(text) => TwEvent::Text(text.to_owned()),
                    None if why.is_empty() => TwEvent::Line(EdenText::TwitchAuthParse),
                    None => TwEvent::Line(EdenText::TwitchAuthInvalid),
                });
            }
            Got::Poll(token) => self.polled(token, now, events),
            Got::Refresh(token, for_token, for_refresh) => {
                self.refreshing = false;
                if self.token != for_token || self.refresh != for_refresh {
                    return;
                }
                match token.filter(|t| !t.access_token.is_empty() && !t.refresh_token.is_empty()) {
                    Some(t) => {
                        self.store(t, events);
                        self.pending_connect = self.on.is_on();
                    }
                    None => events.push(TwEvent::Line(EdenText::TwitchRefreshFailed)),
                }
            }
        }
    }

    /// `StoreOauthToken` (60-70).
    fn store(&mut self, t: Token, events: &mut Vec<TwEvent>) {
        self.token.clone_from(&t.access_token);
        self.refresh.clone_from(&t.refresh_token);
        events.push(TwEvent::Token(t));
        events.push(TwEvent::Line(EdenText::TwitchTokenUpdated));
    }

    /// The hooks.
    fn line(&mut self, line: &str, now: Instant, events: &mut Vec<TwEvent>) {
        if tw::parse(line).is_some_and(|r| r.cmd == "376") {
            // `OnConnected`.
            self.token_refresh_attempted = false;
        }
        for effect in self.irc.handle(line, self.show) {
            match effect {
                Effect::Send(s) => {
                    if let Some(out) = self.out.as_ref() {
                        let _ = out.send(s.into_bytes());
                    }
                }
                Effect::Chat(s, t) => events.push(TwEvent::Chat(s, t)),
                Effect::Notice(text, words) => events.push(TwEvent::Notice(text, words)),
                Effect::Pong => self.pong = Some(now),
                Effect::AuthFailed => {
                    self.disconnect();
                    if self.token_refresh_attempted {
                        events.push(TwEvent::Line(EdenText::TwitchRenewRejected));
                    } else {
                        self.token_refresh_attempted = true;
                        self.pending_refresh = true;
                    }
                }
                Effect::InvalidNick => {
                    events.push(TwEvent::Line(EdenText::TwitchInvalidNick));
                    self.disconnect();
                }
            }
        }
    }

    /// `IRC::ping`.
    fn ping(&mut self, now: Instant) {
        let timeout = Duration::from_millis(tw::PING_MS);
        if let (Some(pong), Some(sent)) = (self.pong, self.ping_sent)
            && pong > sent
        {
            self.ping_sent = None;
        }
        match self.ping_sent {
            None if self.pong.is_none_or(|p| now.duration_since(p) > timeout) => {
                if let Some(out) = self.out.as_ref() {
                    let _ = out.send(tw::PING.as_bytes().to_vec());
                }
                self.ping_sent = Some(now);
            }
            Some(sent) if now.duration_since(sent) > timeout => {
                self.ping_sent = None;
                self.out = None;
                self.socket.set(false);
                self.generation = self.generation.wrapping_add(1);
                self.connected = false;
            }
            _ => {}
        }
    }

    /// The device flow's next poll, or its end after 30 s.
    fn poll(&mut self, now: Instant) {
        let Some(f) = self.fetch.as_mut() else {
            return;
        };
        if f.polling || now < f.next {
            return;
        }
        if now.duration_since(f.started) > Duration::from_millis(tw::DEVICE_WAIT_MS) {
            self.fetch = None;
            return;
        }
        f.polling = true;
        let body = tw::poll_body(&f.device_code);
        let (client, tx) = (self.client.clone(), self.tx.clone());
        drop(self.client.spawn(&FeatureSwitch::new(true), async move {
            let answer = client
                .post(always(), tw::TOKEN_URL, tw::FORM, body.as_bytes(), &[])
                .await;
            let got = answer
                .ok()
                .and_then(|r| tw::token(&String::from_utf8_lossy(&r.body)));
            let _ = tx.send(Got::Poll(got));
        }));
    }

    /// A poll's answer (146-164; the main task 166-174).
    #[allow(clippy::arithmetic_side_effects, reason = "intervals of seconds")]
    fn polled(&mut self, token: Option<Token>, now: Instant, events: &mut Vec<TwEvent>) {
        let Some(f) = self.fetch.as_mut() else {
            return;
        };
        f.polling = false;
        f.next = now + Duration::from_secs(f.interval);
        let Some(t) = token else {
            return;
        };
        if !t.access_token.is_empty() {
            self.fetch = None;
            self.store(t, events);
            self.token_refresh_attempted = false;
            self.disconnect();
            self.pending_connect = self.on.is_on();
            return;
        }
        match t.error.as_str() {
            "" | "authorization_pending" => {}
            "slow_down" => {
                f.interval += 5;
                f.next = now + Duration::from_secs(f.interval);
            }
            other => {
                events.push(TwEvent::Text(other.to_owned()));
                self.fetch = None;
            }
        }
    }
}

/// The sign-in POSTs' gate: the player's click, not the switch (GWToolbox
/// gets a token with the integration off too).
fn always() -> eden_web::Gate {
    FeatureSwitch::new(true).gate()
}

#[cfg(test)]
mod tests;
