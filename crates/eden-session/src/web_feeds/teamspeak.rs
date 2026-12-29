//! The driver of GWToolbox's Teamspeak 3 module: the `ClientQuery` socket
//! (`eden_web::local_tcp`, 127.0.0.1 only) and the invite POST, one job
//! at a time on the live runtime (GWToolbox's worker tasks). The rules are
//! `eden_client::web_feeds::teamspeak`'s.
//!
//! - [`TeamspeakDriver::connect`]: `Connect` (`TeamspeakModule.cpp` 355);
//!   `user` makes its failures chat lines (`ConnectBlocking`'s `failed`).
//! - [`TeamspeakDriver::refresh`]: `GetServerInfo` (248).
//! - [`TeamspeakDriver::command`]: `/ts`: `GetServerInfoBlocking`, then
//!   `OnGotServerInfo` (399-424).
//! - [`TeamspeakDriver::set_enabled`]: off drops the job and the socket
//!   (`pending_disconnect`, `DeleteSocket`).
//!
//! Held by `web_feeds::host`; pumped by `world_ui::teamspeak`.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::Duration;

use eden_client::eden_text::EdenText;
use eden_client::web_feeds::teamspeak::{self as ts, Server};
use eden_web::local_tcp::LocalTcp;
use eden_web::{FeatureSwitch, Limits, Policy, WebClient};
use tokio::runtime::Handle;

/// The invite POST's deadline (OURS: `Resources::Post` has curl's).
const INVITE_TIMEOUT: Duration = Duration::from_secs(10);
/// The invite answer's most bytes (OURS).
const MAX_INVITE: usize = 64 * 1024;

/// What a job reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TsEvent {
    /// A local chat line (`Log::Flash` / `Log::Error`).
    Line(EdenText),
    /// "Failed to get teamspeak invite link (n)".
    InviteFailed(u8),
    /// A party chat line to send (`SendChat('#', …)`).
    Party(String),
    /// The server read (`current_server`), or none.
    Server(Option<Server>),
}

/// The status button's state (`DrawSettingsInternal` 488-497).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsStatus {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Connect { user: bool },
    Refresh,
    Command,
}

/// A finished job: the socket back (if still open) and its events.
type Done = (Option<LocalTcp>, Vec<TsEvent>);

/// The driver.
pub struct TeamspeakDriver {
    client: WebClient,
    switch: FeatureSwitch,
    /// The socket while no job holds it.
    conn: Option<LocalTcp>,
    /// Whether a job runs, and which.
    running: Option<Job>,
    queue: VecDeque<Job>,
    /// Events not from a job.
    ready: Vec<TsEvent>,
    key: String,
    /// `ClientQuery`'s port ([`ts::PORT`]; a test's own).
    port: u16,
    connected: bool,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
}

impl TeamspeakDriver {
    /// An off driver on `handle`.
    pub fn new(handle: Handle) -> Self {
        Self::with_client(invite_client(handle))
    }

    pub(super) fn with_client(client: WebClient) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            switch: FeatureSwitch::new(false),
            conn: None,
            running: None,
            queue: VecDeque::new(),
            ready: Vec::new(),
            key: String::new(),
            port: ts::PORT,
            connected: false,
            tx,
            rx,
        }
    }

    /// "Enable Teamspeak 3 integration": off closes the socket at once.
    pub fn set_enabled(&mut self, on: bool) {
        if self.switch.is_on() == on {
            return;
        }
        self.switch.set(on);
        if !on {
            self.conn = None;
            self.running = None;
            self.queue.clear();
            self.connected = false;
            // A job's late answer is for the old switch.
            let (tx, rx) = mpsc::channel();
            (self.tx, self.rx) = (tx, rx);
        }
    }

    /// The `ClientQuery` API key.
    pub fn set_key(&mut self, key: &str) {
        key.clone_into(&mut self.key);
    }

    /// The status button's state.
    pub fn status(&self) -> TsStatus {
        if self.connected {
            TsStatus::Connected
        } else if self.running.is_some_and(|j| j != Job::Refresh) {
            TsStatus::Connecting
        } else {
            TsStatus::Disconnected
        }
    }

    /// `Connect(user_invoked)`.
    pub fn connect(&mut self, user: bool) {
        self.queue.push_back(Job::Connect { user });
    }

    /// `GetServerInfo`.
    pub fn refresh(&mut self) {
        if !self.queue.contains(&Job::Refresh) && self.running != Some(Job::Refresh) {
            self.queue.push_back(Job::Refresh);
        }
    }

    /// `/ts`; off, its "isn't connected" line at the next frame.
    pub fn command(&mut self) {
        if self.switch.is_on() {
            self.queue.push_back(Job::Command);
        } else {
            self.ready.push(TsEvent::Line(EdenText::Ts3NotConnected));
        }
    }

    /// The status button's "Click to disconnect" (`pending_disconnect`).
    pub fn disconnect(&mut self) -> Vec<TsEvent> {
        self.conn = None;
        self.connected = false;
        vec![TsEvent::Server(None)]
    }

    /// One frame: the finished job's events; the next job started.
    pub fn frame(&mut self) -> Vec<TsEvent> {
        let mut out = std::mem::take(&mut self.ready);
        while let Ok((conn, events)) = self.rx.try_recv() {
            self.running = None;
            self.connected = conn.is_some();
            self.conn = conn;
            out.extend(events);
        }
        if self.running.is_none()
            && let Some(job) = self.queue.pop_front()
        {
            self.start(job);
        }
        out
    }

    fn start(&mut self, job: Job) {
        self.running = Some(job);
        let gate = self.switch.gate();
        let conn = self.conn.take();
        let at = (self.key.clone(), self.port);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let task = async move {
            let mut events = Vec::new();
            let at = (at.0.as_str(), at.1);
            let conn = match job {
                Job::Connect { user } => {
                    let conn = connect(gate, conn, at, user, &mut events).await;
                    server_info(gate, conn, at, &mut events).await.0
                }
                Job::Refresh => server_info(gate, conn, at, &mut events).await.0,
                Job::Command => {
                    let (conn, server) = server_info(gate, conn, at, &mut events).await;
                    got_server_info(&client, gate, conn.is_some(), server, &mut events).await;
                    conn
                }
            };
            let _ = tx.send((conn, events));
        };
        drop(self.client.spawn(&self.switch, task));
    }
}

/// `PollSocket`: `None` for a failed send or an empty answer.
async fn poll(conn: &mut LocalTcp, request: &str) -> Option<ts::Answer> {
    let chunks = conn
        .poll(request.as_bytes(), ts::is_error_chunk)
        .await
        .ok()?;
    ts::answer(&chunks)
}

/// `ConnectBlocking`: the open socket, or a new authorised one; `user`
/// makes its failures chat lines.
async fn connect(
    gate: eden_web::Gate,
    conn: Option<LocalTcp>,
    (key, port): (&str, u16),
    user: bool,
    events: &mut Vec<TsEvent>,
) -> Option<LocalTcp> {
    if conn.is_some() {
        return conn;
    }
    // `failed`: the line only when the player asked (none when off).
    let mut fail = |text: Option<EdenText>| -> Option<LocalTcp> {
        if let (true, Some(text)) = (user, text) {
            events.push(TsEvent::Line(text));
        }
        events.push(TsEvent::Server(None));
        None
    };
    if !gate.is_open() {
        return fail(None);
    }
    if key.is_empty() {
        return fail(Some(EdenText::Ts3NoApiKey));
    }
    let deadline = Duration::from_millis(ts::DEADLINE_MS);
    let Ok(mut conn) = LocalTcp::connect(gate, port, deadline).await else {
        return fail(Some(EdenText::Ts3ConnectFailed));
    };
    if poll(&mut conn, "").await.is_none() {
        return fail(Some(EdenText::Ts3AuthFailed));
    }
    if poll(&mut conn, &ts::auth_request(key)).await.is_none() {
        return fail(Some(EdenText::Ts3AuthFailed));
    }
    if user {
        events.push(TsEvent::Line(EdenText::Ts3Connected));
    }
    Some(conn)
}

/// `GetServerInfoBlocking`: the socket (if open) and the server read.
async fn server_info(
    gate: eden_web::Gate,
    conn: Option<LocalTcp>,
    at: (&str, u16),
    events: &mut Vec<TsEvent>,
) -> (Option<LocalTcp>, Option<Server>) {
    let Some(mut conn) = connect(gate, conn, at, false, events).await else {
        return (None, None);
    };
    let server = read_server(&mut conn).await;
    events.push(TsEvent::Server(server.clone()));
    (Some(conn), server)
}

async fn read_server(conn: &mut LocalTcp) -> Option<Server> {
    let a = poll(conn, ts::REQ_CONNECT_INFO).await?;
    let (host, port) = ts::connect_info(&a.content)?;
    let a = poll(conn, ts::REQ_WHOAMI).await?;
    let (client_id, channel_id) = ts::whoami(&a.content)?;
    let a = poll(conn, ts::REQ_SERVER_NAME).await?;
    let name = ts::server_name(&a.content)?;
    let a = poll(conn, ts::REQ_CLIENT_LIST).await?;
    Some(Server {
        client_id,
        channel_id,
        name,
        host,
        port,
        users: ts::user_count(&a.content),
    })
}

/// `OnGotServerInfo`: the two party lines, then the invite's.
async fn got_server_info(
    client: &WebClient,
    gate: eden_web::Gate,
    connected: bool,
    server: Option<Server>,
    events: &mut Vec<TsEvent>,
) {
    if !connected {
        events.push(TsEvent::Line(EdenText::Ts3NotConnected));
        return;
    }
    let Some(server) = server.filter(|s| !s.host.is_empty()) else {
        events.push(TsEvent::Line(EdenText::Ts3NoServer));
        return;
    };
    for line in ts::chat_lines(&server) {
        events.push(TsEvent::Party(line));
    }
    events.push(invite(client, gate, &server).await);
}

/// `GetServerInviteLink`: the invite's party line, or its failure
/// (Teamspeak 3 and 5 alike).
pub(super) async fn invite(client: &WebClient, gate: eden_web::Gate, server: &Server) -> TsEvent {
    let body = ts::invite_body(server);
    let answer = client
        .post(
            gate,
            ts::INVITE_URL,
            "application/json",
            body.as_bytes(),
            &[],
        )
        .await;
    let link = match answer {
        Ok(r) if (200..300).contains(&r.status) => {
            ts::invite_link(&String::from_utf8_lossy(&r.body))
        }
        _ => Err(1),
    };
    match link {
        Ok(link) => TsEvent::Party(ts::invite_line(&link)),
        Err(n) => TsEvent::InviteFailed(n),
    }
}

/// The invite POST's client: Teamspeak's invite host granted only.
pub(super) fn invite_client(handle: Handle) -> WebClient {
    let policy = Policy::approved().grant(ts::INVITE_HOST);
    let limits = Limits {
        connect: INVITE_TIMEOUT,
        io: INVITE_TIMEOUT,
        max_body: MAX_INVITE,
        ..Limits::default()
    };
    WebClient::new(handle, policy, limits, super::USER_AGENT)
}

#[cfg(test)]
mod tests;
