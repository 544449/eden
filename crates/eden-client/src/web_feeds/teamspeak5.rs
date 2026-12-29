//! GWToolbox's Teamspeak 5 module (`Modules/Teamspeak5Module.cpp`),
//! sans-IO: the "Remote Apps" handshake, the websocket messages read into
//! the servers, and the `/ts5` lines (the same as Teamspeak 3's,
//! [`super::teamspeak::chat_lines`]). The host owns the websocket
//! (`eden_web::WebClient::local_websocket`, 127.0.0.1 only) and the invite
//! POST.
//!
//! - `SendTeamspeakHandshake` (255-268): [`handshake`].
//! - `OnWebsocketMessage` (420-454): [`Ts5::apply`]: `auth` (347-371),
//!   `serverPropertiesUpdated` (373-383), `connectStatusChanged`
//!   (385-407), `clientMoved` (409-418); each may carry a new API key.
//! - `OnTeamspeakCommand` (226-253): [`Ts5::current`] then the lines.
//!
//! **Sends**: with "Enable Teamspeak 5 integration" (off), the websocket
//! to this machine's Teamspeak 5; `/ts5` sends three party chat lines and
//! posts the server to Teamspeak's invite service.
//!
//! **OURS**: the handshake names Eden, not GWToolbox (Teamspeak shows the
//! app to the player).
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT)
//! `Teamspeak5Module.cpp`.

use std::collections::BTreeMap;

use super::json_string;
use super::teamspeak::Server;
use crate::qol::builds::json::{self, Value};

/// `ws_port` (5899).
pub const DEFAULT_PORT: u32 = 5899;
/// No server (`0xffffffff`).
pub const NO_SERVER: u32 = u32::MAX;
/// The app's identity in the handshake (OURS: Eden's).
pub const IDENTIFIER: &str = "eden.gw-client";
/// …its version.
pub const VERSION: &str = "1.0.0";
/// …its name.
pub const NAME: &str = "Eden Teamspeak 5";
/// …its description (`gwtoolbox_teamspeak5_description`, said for Eden).
pub const DESCRIPTION: &str = "Allows Eden retrieve info from Teamspeak 5";

/// `HandshakeEnvelope` with `api_key`.
#[must_use]
pub fn handshake(api_key: &str) -> String {
    format!(
        "{{\"type\":\"auth\",\"payload\":{{\"identifier\":{},\"version\":{},\"name\":{},\
         \"description\":{},\"content\":{{\"apiKey\":{}}}}}}}",
        json_string(IDENTIFIER),
        json_string(VERSION),
        json_string(NAME),
        json_string(DESCRIPTION),
        json_string(api_key),
    )
}

/// A field read as glaze does: missing is the default; the wrong type
/// fails the payload.
fn text(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        None => Some(String::new()),
        Some(f) => f.as_str().map(str::to_owned),
    }
}

fn num(v: &Value, key: &str, default: u32) -> Option<u32> {
    match v.get(key) {
        None => Some(default),
        Some(f) => f.as_u32(),
    }
}

/// `ServerProperties`.
fn properties(v: Option<&Value>) -> Option<(String, String, u32, u32)> {
    let Some(v) = v else {
        return Some((String::new(), String::new(), 0, 0));
    };
    Some((
        text(v, "ip")?,
        text(v, "name")?,
        num(v, "port", 0)?,
        num(v, "clientsOnline", 0)?,
    ))
}

/// The servers Teamspeak 5 reported (`connected_servers`, `current_server`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ts5 {
    /// By connection id; the port in [`Server::port`] as digits.
    pub servers: BTreeMap<u32, Server>,
    /// The current connection ([`NO_SERVER`] for none).
    pub current: u32,
}

impl Default for Ts5 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ts5 {
    /// None yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            servers: BTreeMap::new(),
            current: NO_SERVER,
        }
    }

    /// `GetCurrentServer`.
    #[must_use]
    pub fn current(&self) -> Option<&Server> {
        self.servers.get(&self.current)
    }

    /// `UpsertServer`.
    fn upsert(&mut self, id: u32, (host, name, port, users): (String, String, u32, u32)) {
        let s = self.servers.entry(id).or_default();
        s.host = host;
        s.name = name;
        s.port = port.to_string();
        s.users = users;
    }

    /// `RemoveServer`.
    fn remove(&mut self, id: u32) {
        self.servers.remove(&id);
        if self.current == id {
            self.current = NO_SERVER;
        }
    }

    /// `OnWebsocketMessage`: one message applied; the API key it carries
    /// (GWToolbox saves it as the module's).
    pub fn apply(&mut self, message: &str) -> Option<String> {
        let envelope = json::parse(message).ok()?;
        let kind = envelope.get("type").and_then(Value::as_str)?.to_owned();
        let p = envelope.get("payload")?;
        let key = match kind.as_str() {
            "auth" => self.auth(p),
            "serverPropertiesUpdated" => {
                let id = num(p, "connectionId", 0)?;
                let props = properties(p.get("properties"))?;
                let key = text(p, "apiKey")?;
                self.upsert(id, props);
                Some(key)
            }
            "connectStatusChanged" => {
                let id = num(p, "connectionId", 0)?;
                let status = num(p, "status", 0)?;
                let client = num(p, "clientId", 0)?;
                let key = text(p, "apiKey")?;
                if let Some(s) = self.servers.get_mut(&id) {
                    s.client_id = client.to_string();
                }
                match status {
                    0 => self.remove(id),
                    1 => self.current = id,
                    _ => {}
                }
                Some(key)
            }
            "clientMoved" => {
                let id = num(p, "connectionId", 0)?;
                let client = num(p, "clientId", 0)?;
                let channel = text(p, "newChannelId")?;
                let key = text(p, "apiKey")?;
                let s = self.servers.get_mut(&id)?;
                if s.client_id != client.to_string() {
                    return None;
                }
                s.channel_id = channel;
                Some(key)
            }
            _ => None,
        };
        key.filter(|k| !k.is_empty())
    }

    /// `OnTeamspeakAuth`: every connection by its index, my channel, the
    /// current one.
    fn auth(&mut self, p: &Value) -> Option<String> {
        let key = text(p, "apiKey")?;
        let current = num(p, "currentConnectionId", NO_SERVER)?;
        let connections = match p.get("connections") {
            None => &[][..],
            Some(c) => c.items(),
        };
        self.current = NO_SERVER;
        for (i, c) in connections.iter().enumerate() {
            let id = u32::try_from(i).ok()?;
            let props = properties(c.get("properties"))?;
            let client = num(c, "clientId", 0)?;
            self.upsert(id, props);
            let channel = c
                .get("clientInfos")
                .map_or_default(Value::items)
                .iter()
                .find(|ci| num(ci, "id", 0) == Some(client))
                .and_then(|ci| text(ci, "channelId"));
            if let Some(s) = self.servers.get_mut(&id) {
                s.client_id = client.to_string();
                if let Some(channel) = channel {
                    s.channel_id = channel;
                }
            }
        }
        self.current = current;
        Some(key)
    }
}

#[cfg(test)]
mod tests;
