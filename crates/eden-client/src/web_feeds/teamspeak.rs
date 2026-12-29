//! GWToolbox's Teamspeak 3 module (`Modules/TeamspeakModule.cpp`), sans-IO:
//! the `ClientQuery` requests and answers, the server read from them, the
//! invite request, and the `/ts` chat lines. The host owns the socket
//! (`eden_web::local_tcp`, 127.0.0.1 only) and the invite POST.
//!
//! - `PollSocket` (140-165): [`answer`] over the chunks read; a chunk that
//!   is an error line ([`is_error_chunk`]) ends it.
//! - `GetServerInfoBlocking` (167-246): [`REQ_CONNECT_INFO`] then
//!   [`connect_info`], [`REQ_WHOAMI`] then [`whoami`], [`REQ_SERVER_NAME`]
//!   then [`server_name`], [`REQ_CLIENT_LIST`] then [`user_count`].
//! - `ConnectBlocking` (257-353): the welcome, then [`auth_request`].
//! - `GetServerInviteLink` (366-397): [`invite_body`] posted to
//!   [`INVITE_URL`]; [`invite_link`] of the answer.
//! - `OnGotServerInfo` (399-424): [`chat_lines`] (party chat, `#`).
//!
//! **Sends**: with "Enable Teamspeak 3 integration" (off), the socket to
//! this machine's Teamspeak 3; `/ts` or `/ts3` sends the server's name,
//! user count and address to party chat and posts them to Teamspeak's
//! invite service for its link.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT)
//! `TeamspeakModule.cpp`.

use super::json_string;
use crate::qol::builds::json;

/// `ClientQuery`'s port on 127.0.0.1 (`teamspeak3_port`).
pub const PORT: u16 = 25639;
/// Each socket operation's deadline (`SO_RCVTIMEO` / `SO_SNDTIMEO`), ms.
pub const DEADLINE_MS: u64 = 500;
/// The server is read again this often while the Options show it
/// (`check_interval`), ms.
pub const CHECK_INTERVAL_MS: u64 = 5000;
/// `serverconnectinfo`.
pub const REQ_CONNECT_INFO: &str = "serverconnectinfo\r\n";
/// `whoami`.
pub const REQ_WHOAMI: &str = "whoami\r\n";
/// `servervariable virtualserver_name`.
pub const REQ_SERVER_NAME: &str = "servervariable virtualserver_name\r\n";
/// `clientlist`.
pub const REQ_CLIENT_LIST: &str = "clientlist\r\n";
/// Teamspeak's invite service.
pub const INVITE_URL: &str = "https://invites.teamspeak.com/servers/create";
/// Its host (granted only to this module).
pub const INVITE_HOST: &str = "invites.teamspeak.com";
/// A chat line's most UTF-16 units (`wchar_t buf[120]`, `_countof - 1`).
pub const LINE_MAX: usize = 119;

/// `server_name_key`.
const SERVER_NAME_KEY: &str = "virtualserver_name=";

/// `ClientQueryResponse`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// The error line's `id=`.
    pub error_id: String,
    /// Its `msg=`.
    pub error_text: String,
    /// The lines before it.
    pub content: String,
}

/// `TS3Server`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Server {
    /// `my_client_id`.
    pub client_id: String,
    /// `my_channel_id`.
    pub channel_id: String,
    /// The virtual server's name.
    pub name: String,
    /// Its address.
    pub host: String,
    /// Its port (digits).
    pub port: String,
    /// `user_count`.
    pub users: u32,
}

/// `ParseError`: an `error id=… msg=…` line's id and text.
#[must_use]
pub fn parse_error(text: &str) -> Option<(String, String)> {
    if !text.starts_with("error") {
        return None;
    }
    let id_at = text.find("id=")?.checked_add(3)?;
    let msg_at = text.find(" msg=")?;
    let id = text.get(id_at..msg_at)?.to_owned();
    let msg = text.get(msg_at.checked_add(5)?..)?.to_owned();
    Some((id, msg))
}

/// Whether a chunk read is the error line that ends an answer.
#[must_use]
pub fn is_error_chunk(chunk: &[u8]) -> bool {
    parse_error(&String::from_utf8_lossy(chunk)).is_some()
}

/// `PollSocket`'s answer from the chunks read: an error chunk ends it,
/// the rest is the content; `None` when both are empty.
#[must_use]
pub fn answer(chunks: &[Vec<u8>]) -> Option<Answer> {
    let mut out = Answer::default();
    for chunk in chunks {
        let text = String::from_utf8_lossy(chunk);
        if let Some((id, msg)) = parse_error(&text) {
            out.error_id = id;
            out.error_text = msg;
            break;
        }
        out.content.push_str(&text);
    }
    // OURS: ClientQuery ends each line with "\n\r"; GWToolbox keeps it, so
    // its digit and one-line checks fail. Trimmed here.
    let trim = |s: &mut String| s.truncate(s.trim_end_matches(['\n', '\r']).len());
    trim(&mut out.content);
    trim(&mut out.error_text);
    (!out.content.is_empty() || !out.error_id.is_empty()).then_some(out)
}

/// `SplitFields`: `line` as `<first><a><second><b>`, `<a>` up to the
/// first space.
#[must_use]
pub fn split_fields<'a>(line: &'a str, first: &str, second: &str) -> Option<(&'a str, &'a str)> {
    let space = line.find(' ')?;
    if !line.starts_with(first) || space == first.len() || !line.get(space..)?.starts_with(second) {
        return None;
    }
    Some((
        line.get(first.len()..space)?,
        line.get(space.checked_add(second.len())?..)?,
    ))
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `serverconnectinfo`'s host and port (`ip=… port=…`, digits).
#[must_use]
pub fn connect_info(content: &str) -> Option<(String, String)> {
    let (host, port) = split_fields(content, "ip=", " port=")?;
    digits(port).then(|| (host.to_owned(), port.to_owned()))
}

/// `whoami`'s client and channel ids (`clid=… cid=…`, digits).
#[must_use]
pub fn whoami(content: &str) -> Option<(String, String)> {
    let (client, channel) = split_fields(content, "clid=", " cid=")?;
    (digits(client) && digits(channel)).then(|| (client.to_owned(), channel.to_owned()))
}

/// `virtualserver_name=…` on one line, `\s` read as a space.
#[must_use]
pub fn server_name(content: &str) -> Option<String> {
    let name = content.strip_prefix(SERVER_NAME_KEY)?;
    (!name.is_empty() && !content.contains('\n')).then(|| name.replace("\\s", " "))
}

/// `clientlist`'s clients: each `clid=`.
#[must_use]
pub fn user_count(content: &str) -> u32 {
    u32::try_from(content.matches("clid=").count()).unwrap_or(u32::MAX)
}

/// `auth apikey=…`.
#[must_use]
pub fn auth_request(key: &str) -> String {
    format!("auth apikey={key}\r\n")
}

/// `teamspeak_invite_api::CreateRequest` for `server`'s channel.
#[must_use]
pub fn invite_body(server: &Server) -> String {
    let address = format!("{}:{}", server.host, server.port);
    format!(
        "{{\"address\":{},\"name\":{},\"password\":\"\",\"channel_id\":{},\
         \"channel_name\":{},\"expires_in_days\":1}}",
        json_string(&address),
        json_string(&server.name),
        json_string(&server.channel_id),
        json_string(&server.channel_id),
    )
}

/// The invite's link (`https://tmspk.gg/<id>`); `Err(n)`: GWToolbox's
/// "Failed to get teamspeak invite link (n)" (2: not JSON, 3: no id).
///
/// # Errors
///
/// As above.
pub fn invite_link(body: &str) -> Result<String, u8> {
    let value = json::parse(body).map_err(|_| 2u8)?;
    match value.get("id").and_then(json::Value::as_str) {
        Some(id) if !id.is_empty() => Ok(format!("https://tmspk.gg/{id}")),
        _ => Err(3),
    }
}

/// `text` cut to [`LINE_MAX`] UTF-16 units (`swprintf` into `buf[120]`).
#[must_use]
pub fn cut(text: &str) -> String {
    let mut used = 0usize;
    text.chars()
        .take_while(|c| {
            used = used.saturating_add(c.len_utf16());
            used <= LINE_MAX
        })
        .collect()
}

/// `OnGotServerInfo`'s first two party lines: the name and user count,
/// then the Teamspeak 3 link.
#[must_use]
pub fn chat_lines(server: &Server) -> [String; 2] {
    [
        cut(&format!("{} ({} users)", server.name, server.users)),
        cut(&format!(
            "TS3: [https://invite.teamspeak.com/{}/?port={};xx]",
            server.host, server.port
        )),
    ]
}

/// …the third, once the invite answered.
#[must_use]
pub fn invite_line(link: &str) -> String {
    cut(&format!("TS5: [{link};xx]"))
}

#[cfg(test)]
mod tests;
