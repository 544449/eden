//! Who may be reached: the approved hosts, the
//! grants a feature adds behind its own default-off switch, and the URL
//! parse the check runs on. Everything here runs before any name resolution.

use crate::error::{Error, Result};

/// Approved: every subdomain of this, on a label boundary.
pub const APPROVED_SUFFIX: &str = "gwtoolbox.com";
/// Approved: these hosts exactly.
pub const APPROVED_HOSTS: [&str; 2] = ["wiki.guildwars.com", "gwmarket.net"];
/// The hosts of the client's own URL table
/// (`eden_client::client_urls`) that the approved list does not name, so a
/// page opens the same as in the client. Only for handing a page the client itself
/// would open to the BROWSER ([`Policy::client_pages`]); Eden fetches
/// nothing from them.
pub const CLIENT_PAGE_HOSTS: [&str; 12] = [
    "www.guildwars.com",
    "account.arena.net",
    "help.guildwars.com",
    "store.guildwars.com",
    "hom.guildwars2.com",
    "discord.gg",
    "help.ncsoft.com",
    "fr.support.ncsoft.com",
    "de.support.ncsoft.com",
    "it.support.ncsoft.com",
    "es.support.ncsoft.com",
    "guildwars.plaync.jp",
];
/// The longest URL accepted.
pub const MAX_URL: usize = 2048;
/// The longest host name (RFC 1035 §2.3.4).
pub const MAX_HOST: usize = 253;

/// A feature's switch, handed to every call. Closed: the call fails with
/// [`Error::Off`] before anything is resolved or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate(bool);

impl Gate {
    /// The feature's switch as it stands.
    #[must_use]
    pub const fn new(enabled: bool) -> Self {
        Self(enabled)
    }

    /// Whether calls may proceed.
    #[must_use]
    pub const fn is_open(self) -> bool {
        self.0
    }
}

/// The hosts a client may reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// Extra hosts, exact, lower-case.
    grants: Vec<String>,
}

impl Policy {
    /// The approved hosts and nothing else.
    #[must_use]
    pub fn approved() -> Self {
        Self::default()
    }

    /// The approved hosts and [`CLIENT_PAGE_HOSTS`]: where a page of the
    /// client's own URL table may be opened in the browser.
    #[must_use]
    pub fn client_pages() -> Self {
        CLIENT_PAGE_HOSTS
            .iter()
            .fold(Self::approved(), |policy, host| policy.grant(host))
    }

    /// Also `host`, exactly (a feature's own host, behind its own
    /// default-off switch).
    #[must_use]
    pub fn grant(mut self, host: &str) -> Self {
        self.grants.push(host.to_ascii_lowercase());
        self
    }

    /// Whether `host` (lower-case) may be reached.
    #[must_use]
    pub fn allows(&self, host: &str) -> bool {
        let approved_sub = host
            .strip_suffix(APPROVED_SUFFIX)
            .is_some_and(|head| head.len() > 1 && head.ends_with('.'));
        approved_sub || APPROVED_HOSTS.contains(&host) || self.grants.iter().any(|g| g == host)
    }
}

/// A parsed `scheme://host[:port]/path?query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    /// `https` / `wss` (`true`) or `http` / `ws`.
    pub secure: bool,
    /// `ws` / `wss`.
    pub websocket: bool,
    /// The host, lower-case.
    pub host: String,
    /// The port.
    pub port: u16,
    /// Path and query, starting with `/`.
    pub target: String,
}

impl Url {
    /// Parses `text`. No user info, no IPv6 literal, no fragment; a host of
    /// letters, digits, `-` and `.`.
    ///
    /// # Errors
    ///
    /// [`Error::BadUrl`].
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > MAX_URL {
            return Err(Error::BadUrl("too long"));
        }
        let (scheme, rest) = text.split_once("://").ok_or(Error::BadUrl("no scheme"))?;
        let (secure, websocket, default_port) = match scheme.to_ascii_lowercase().as_str() {
            "https" => (true, false, 443),
            "wss" => (true, true, 443),
            "http" => (false, false, 80),
            "ws" => (false, true, 80),
            _ => return Err(Error::BadUrl("unknown scheme")),
        };
        let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(cut);
        if target.contains('#') {
            return Err(Error::BadUrl("fragment"));
        }
        if authority.contains('@') {
            return Err(Error::BadUrl("user info"));
        }
        if authority.starts_with('[') {
            return Err(Error::BadUrl("IPv6 literal"));
        }
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .ok()
                    .filter(|&p| p != 0)
                    .ok_or(Error::BadUrl("bad port"))?,
            ),
            None => (authority, default_port),
        };
        let host_ok = !host.is_empty()
            && host.len() <= MAX_HOST
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        if !host_ok {
            return Err(Error::BadUrl("bad host"));
        }
        if target.bytes().any(|b| b <= b' ' || b == 0x7f) {
            return Err(Error::BadUrl("control or space in the path"));
        }
        let target = if target.starts_with('/') {
            target.to_owned()
        } else {
            format!("/{target}")
        };
        Ok(Self {
            secure,
            websocket,
            host: host.to_ascii_lowercase(),
            port,
            target,
        })
    }

    /// The `Host` header's value.
    #[must_use]
    pub fn host_header(&self) -> String {
        let default = if self.secure { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}
