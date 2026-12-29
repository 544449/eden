//! GWToolbox's Twitch module (`Modules/TwitchModule.cpp`, `IRC.cpp`),
//! sans-IO: the login, the IRC replies read into chat lines and answers,
//! the whisper to "Twitch" sent to the channel, and the OAuth device flow's
//! requests and answers. The host owns the sockets
//! (`eden_web::WebClient::tls_lines`, the HTTPS POSTs).
//!
//! - `TwitchModule::Connect` (395-436) / `IRC::start` (114-163): [`login`].
//! - `IRC::parse_irc_reply` (308-683): [`parse`]; `PING` answered `PONG`.
//! - The hooks (359-363): `376` [`Irc::handle`] joins the channel; `JOIN`,
//!   `PART`, `PRIVMSG` write chat lines (`WriteChat` 179-214); `NOTICE`
//!   "Login authentication failed" asks for a token refresh, "Invalid NICK"
//!   fails.
//! - `SendChatCallback` (320-347): [`whisper_content`] and [`privmsg`].
//! - `StartWhisperCallback` (308-319): [`whisper_name`].
//! - `GetOauthToken` (96-176) / `RefreshOauthToken` (72-94): the bodies
//!   and [`device_auth`] / [`token`].
//!
//! **Sends**: with "Enable Twitch integration" (off), a TLS socket to
//! Twitch's chat with the player's token; whispers to "Twitch" go to the
//! channel; "Click Here to get a Twitch Oauth Token" posts to Twitch's
//! sign-in service.
//!
//! **OURS**: TLS to port 6697 (GWToolbox: plain TCP to 6667, the token in
//! clear); a prefixed `PONG` counts as the answer (GWToolbox's parse only
//! takes an unprefixed one, so its link drops after two minutes).
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT)
//! `TwitchModule.cpp`, `IRC.cpp`.

use std::fmt::Write as _;

use crate::eden_text::EdenText;
use crate::qol::builds::json::{self, Value};

/// GWToolbox's Twitch app id (`client_id`).
pub const CLIENT_ID: &str = "8vlivyypw5qmaxtknh44t98h9uun6l";
/// `irc_server`.
pub const IRC_HOST: &str = "irc.chat.twitch.tv";
/// OURS: Twitch's TLS port.
pub const IRC_PORT: u16 = 6697;
/// The sign-in host.
pub const ID_HOST: &str = "id.twitch.tv";
/// `GetOauthToken`'s device URL.
pub const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
/// …and token URL.
pub const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
/// The scopes asked for.
pub const SCOPES: &str = "chat:edit chat:read";
/// `irc_alias`: the sender of the lines and the whisper name.
pub const ALIAS: &str = "Twitch";
/// `irc_password`'s default.
pub const TOKEN_PLACEHOLDER: &str = "oauth:<your_token_here>";
/// The device flow gives up after 30 s (`TIMER_DIFF > 30000`).
pub const DEVICE_WAIT_MS: u64 = 30_000;
/// `IRC::ping`'s timeout (60 s): a ping when nothing was heard for that
/// long, a close when its answer does not come in that long.
pub const PING_MS: u64 = 60_000;
/// A line's cap (the reads are 1023 bytes; Twitch's lines are under 8 KiB).
pub const LINE_MAX: usize = 8191;
/// `WriteChat`'s message cap (`wchar_t[255]`).
pub const CHAT_MAX: usize = 254;
/// The form body's content type (`Resources::Post`: not JSON).
pub const FORM: &str = "application/x-www-form-urlencoded";

/// `TextUtils::UrlEncode`: letters, digits and `*-._` kept, space `+`,
/// the rest `%XX`.
#[must_use]
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// The device request's body (102).
#[must_use]
pub fn device_body() -> String {
    format!(
        "client_id={}&scopes={}",
        url_encode(CLIENT_ID),
        url_encode(SCOPES)
    )
}

/// A token poll's body (136).
#[must_use]
pub fn poll_body(device_code: &str) -> String {
    format!(
        "client_id={}&scopes={}&device_code={}\
         &grant_type=urn:ietf:params:oauth:grant-type:device_code",
        url_encode(CLIENT_ID),
        url_encode(SCOPES),
        url_encode(device_code)
    )
}

/// The refresh request's body (80).
#[must_use]
pub fn refresh_body(refresh_token: &str) -> String {
    format!(
        "client_id={}&grant_type=refresh_token&refresh_token={}",
        url_encode(CLIENT_ID),
        url_encode(refresh_token)
    )
}

/// `DeviceAuthResponse`. `Debug` prints neither the code nor the page (its
/// address can carry a code).
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceAuth {
    /// The page the player signs in on (opened in the browser).
    pub verification_uri: String,
    /// The code the polls carry.
    pub device_code: String,
    /// Seconds between polls.
    pub interval: u32,
}

impl std::fmt::Debug for DeviceAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceAuth")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Why the device answer is refused (its `Log::Warning`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceError {
    /// "Failed to parse Twitch auth response" (112).
    Parse,
    /// "Invalid or missing response fields for Twitch auth" (117).
    Invalid,
}

fn text(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        None => Some(String::new()),
        Some(f) => f.as_str().map(str::to_owned),
    }
}

/// The device answer read (110-120).
///
/// # Errors
///
/// As [`DeviceError`].
pub fn device_auth(body: &str) -> Result<DeviceAuth, DeviceError> {
    let v = json::parse(body).map_err(|_| DeviceError::Parse)?;
    let interval = match v.get("interval") {
        None => Some(0),
        Some(n) => n.as_u32(),
    };
    let (Some(verification_uri), Some(device_code), Some(interval)) = (
        text(&v, "verification_uri"),
        text(&v, "device_code"),
        interval,
    ) else {
        return Err(DeviceError::Parse);
    };
    if verification_uri.is_empty() || device_code.is_empty() || interval == 0 {
        return Err(DeviceError::Invalid);
    }
    Ok(DeviceAuth {
        verification_uri,
        device_code,
        interval,
    })
}

/// `TokenResponse`. `Debug` prints neither token.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Token {
    /// The new token.
    pub access_token: String,
    /// Its refresh token.
    pub refresh_token: String,
    /// The poll's error (`authorization_pending`, `slow_down`, …).
    pub error: String,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// A token answer read; `None` when it does not parse.
#[must_use]
pub fn token(body: &str) -> Option<Token> {
    let v = json::parse(body).ok()?;
    Some(Token {
        access_token: text(&v, "access_token")?,
        refresh_token: text(&v, "refresh_token")?,
        error: text(&v, "error")?,
    })
}

/// A token `Connect` uses (410: not empty, not the placeholder).
#[must_use]
pub fn usable_token(token: &str) -> bool {
    !token.is_empty() && token != TOKEN_PLACEHOLDER
}

/// `IRC::start`'s login: `PASS` with the token (`oauth:` added when
/// missing, 424), `USER` and `NICK` "unused".
#[must_use]
pub fn login(token: &str) -> String {
    let prefix = if token.starts_with("oauth:") {
        ""
    } else {
        "oauth:"
    };
    format!("PASS {prefix}{token}\r\nUSER unused\r\nNICK unused\r\n")
}

/// `PRIVMSG #channel :content`.
#[must_use]
pub fn privmsg(channel: &str, content: &str) -> String {
    format!("PRIVMSG #{channel} :{content}\r\n")
}

/// `IRC::ping`'s ping.
pub const PING: &str = "PING\r\n";

/// One reply, split as `parse_irc_reply` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply<'a> {
    /// The prefix's nick (`:nick!ident@host`), when prefixed.
    pub nick: Option<&'a str>,
    /// The command.
    pub cmd: &'a str,
    /// The rest: for `PRIVMSG` and `NOTICE` past the target (`:text`).
    pub params: &'a str,
}

/// `parse_irc_reply`'s split.
#[must_use]
pub fn parse(line: &str) -> Option<Reply<'_>> {
    let (nick, rest) = match line.strip_prefix(':') {
        Some(rest) => {
            let (host, rest) = rest.split_once(' ')?;
            let nick = host.split('!').next().unwrap_or(host);
            (Some(nick), rest)
        }
        None => (None, line),
    };
    let (cmd, params) = rest.split_once(' ').unwrap_or((rest, ""));
    let params = if nick.is_some() && matches!(cmd, "PRIVMSG" | "NOTICE") {
        let (_, p) = params.split_once(' ')?;
        p
    } else {
        params
    };
    Some(Reply { nick, cmd, params })
}

/// What the rows say about the lines (`show_messages`,
/// `notify_on_user_join` / `_leave`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    /// "Show messages in chat window".
    pub messages: bool,
    /// "Notify on user join".
    pub join: bool,
    /// "Notify on user leave".
    pub leave: bool,
}

/// What a reply asks of the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Bytes to send.
    Send(String),
    /// A chat line: sender, message ([`chat_line`]'s).
    Chat(String, String),
    /// A line of the module's own for chat, with its `%str1%` / `%str2%`
    /// (the host words it in the player's language, then [`chat_line`]).
    Notice(EdenText, [String; 2]),
    /// "Login authentication failed": close, then refresh the token once.
    AuthFailed,
    /// "Invalid NICK": close, "Twitch Failed to connect - Invalid Username".
    InvalidNick,
    /// A pong heard.
    Pong,
}

/// `WriteChat(message, nick)`: the sender (`nick @ Twitch`, or `Twitch`)
/// and the message, an emote (`\x01ACTION …\x01`) between `*`s, cut at the
/// first `\x01` and at [`CHAT_MAX`]; `None` when empty.
#[must_use]
pub fn chat_line(message: &str, nick: Option<&str>) -> Option<(String, String)> {
    let sender = nick.map_or_else(|| ALIAS.to_owned(), |n| format!("{n} @ {ALIAS}"));
    let (emote, body) = match message.strip_prefix("\u{1}ACTION ") {
        Some(rest) => (true, rest),
        None => (false, message),
    };
    let body = body.split('\u{1}').next().unwrap_or_default();
    let mut text = String::new();
    let mut units = 0_usize;
    if emote {
        text.push('*');
        units = 1;
    }
    for c in body.chars() {
        let next = units.saturating_add(c.len_utf16());
        if c == '\0' || next > CHAT_MAX {
            break;
        }
        units = next;
        text.push(c);
    }
    if emote {
        text.push('*');
    }
    (!text.is_empty()).then_some((sender, text))
}

/// The session: who we are and where.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Irc {
    /// `irc_username` (from `376`).
    pub username: String,
    /// `irc_channel` (lower case; the username when empty).
    pub channel: String,
}

impl Irc {
    /// A session for `channel` (`Connect` lowers it, 418-422).
    #[must_use]
    pub fn new(channel: &str) -> Self {
        Self {
            username: String::new(),
            channel: channel.trim().to_lowercase(),
        }
    }

    /// One line from the server.
    pub fn handle(&mut self, line: &str, show: Show) -> Vec<Effect> {
        let Some(r) = parse(line) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let rest = r.params.strip_prefix(['#', ':']).unwrap_or(r.params);
        match (r.nick, r.cmd) {
            (None, "PING") => out.push(Effect::Send(format!("PONG {rest}\r\n"))),
            (_, "PONG") => out.push(Effect::Pong),
            (Some(_), "376") => {
                r.params
                    .split(' ')
                    .next()
                    .unwrap_or_default()
                    .clone_into(&mut self.username);
                if self.channel.is_empty() {
                    self.channel.clone_from(&self.username);
                }
                out.push(Effect::Send(format!("JOIN #{}\r\n", self.channel)));
                out.push(Effect::Send(
                    "CAP REQ :twitch.tv/membership twitch.tv/commands\r\n".to_owned(),
                ));
            }
            (Some(nick), "JOIN") if !r.params.is_empty() && show.messages => {
                if nick == self.username && rest == self.username {
                    out.push(Effect::Notice(
                        EdenText::Ts3ConnectedButton,
                        <[String; 2]>::default(),
                    ));
                } else if nick == self.username {
                    let words = [rest.to_owned(), self.username.clone()];
                    out.push(Effect::Notice(EdenText::TwitchConnectedTo, words));
                } else if show.join {
                    let words = [nick.to_owned(), String::new()];
                    out.push(Effect::Notice(EdenText::TwitchJoined, words));
                }
            }
            (Some(nick), "PART") if !r.params.is_empty() && show.messages && show.leave => {
                let words = [nick.to_owned(), String::new()];
                out.push(Effect::Notice(EdenText::TwitchLeft, words));
            }
            (Some(nick), "PRIVMSG") if !r.params.is_empty() && show.messages => {
                out.extend(chat_line(rest, Some(nick)).map(|(s, t)| Effect::Chat(s, t)));
            }
            (_, "NOTICE") => match rest {
                "Login authentication failed" => out.push(Effect::AuthFailed),
                "Invalid NICK" => out.push(Effect::InvalidNick),
                _ => {}
            },
            _ => {}
        }
        out
    }

    /// `SendChatCallback`'s echo of a sent `content` (`OnMessage` as us).
    #[must_use]
    pub fn echo(&self, content: &str, show: Show) -> Option<(String, String)> {
        show.messages
            .then(|| chat_line(content, Some(&self.username)))
            .flatten()
    }
}

/// `SendChatCallback`: a whisper's message when it is to [`ALIAS`].
#[must_use]
pub fn whisper_content<'a>(to: &str, message: &'a str) -> Option<&'a str> {
    (to == ALIAS).then_some(message)
}

/// `StartWhisperCallback`: a name holding ` @ Twitch` becomes `Twitch`.
#[must_use]
pub fn whisper_name(name: &str) -> Option<&'static str> {
    name.contains(&format!(" @ {ALIAS}")).then_some(ALIAS)
}

#[cfg(test)]
mod tests;
