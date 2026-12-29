//! Custom servers: `eden.toml`'s `[servers]` table and the
//! client's `-authsrv` and `-portal`, checked into one typed [`Servers`] value before any
//! link exists.
//!
//! | `[servers]` key | Form | Meaning |
//! |---|---|---|
//! | `auth` | `"host[:port]"` | the auth server (`-authsrv` overrides it) |
//! | `portal` | `"host[:port]"`, `"http://host[:port][/prefix]"` or `"https://host[:port][/prefix]"` | the portal (`-portal` overrides it). Plain HTTP (port 6601 unless written), or HTTPS **whose certificate is not verified** (port 443 unless written). The prefix is `/Spawned/WebGate` unless one is written (`/` alone: none) |
//! | `file` | `["host[:port]", …]` | the file servers, in this order, in place of the retail twelve; one port for all (the client's when none is written) |
//! | `key` | `"exe"`, or 272 hex digits | the 136-byte client key blob `{u32 1, u32 g, N[64], B[64]}`, little-endian |
//! | `key_file` | a path | the blob as 136 raw bytes, or the open tyria's `keys.txt` (`generator`, `prime`, `server_public` as decimals) |
//!
//! An absent table and no `-authsrv` is retail: [`Servers::retail`], which
//! changes nothing.
//!
//! # Refused, never guessed ([`Servers::resolve`])
//!
//! 1. A custom auth or portal host with **no key** set: the retail handshake
//!    (the executable's key blob) is never sent to a custom host by accident.
//!    `key = "exe"` says it is meant.
//! 2. A custom key with the **retail auth host**: a foreign key is never
//!    offered to the retail server.
//! 3. A custom auth host and a custom key with the **retail portal**: the
//!    sign-in typed for that server would go to the retail portal (Eden's
//!    own rule, not the client's).
//! 4. Custom file servers with the **retail auth host**, or with ports that
//!    differ: assets for a retail session come from the retail hosts.
//!
//! A custom key is checked as a group before it is accepted
//! (`eden_account::crypto::DhParams::from_client_key_blob`: version 1, an odd
//! modulus of full size, generator and server public in range).
//!
//! # Hostile input
//!
//! - **Minimum valid input:** nothing (retail).
//! - **Maximum allocation:** the settings strings themselves; a key file is
//!   read by the caller under [`MAX_KEY_FILE_BYTES`]; a decimal is at most
//!   [`MAX_DECIMAL_DIGITS`] digits into a 64-byte value.
//! - **Bad input:** every malformed host, port, hex string, decimal or key is
//!   a [`ServersError`]; no variant carries a key byte.
//!
//! `HostOverride::from_config` is called here and nowhere else in production
//! (`eden_network::http`'s audit: the config parse is its one site).
//!
//! Source: OpenTyria `tools/patch-gw.py` (Unlicense) for the `keys.txt` field names and the blob
//! layout they fill.

use std::fmt;

use eden_account::crypto::{CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams};
use eden_portal::{HostConfig, HostOverride};

/// The largest key file the caller should read, in bytes.
pub const MAX_KEY_FILE_BYTES: usize = 64 * 1024;
/// The most digits a `keys.txt` decimal may have (a 512-bit value has 155).
pub const MAX_DECIMAL_DIGITS: usize = 160;
/// `key`'s value for "send the executable's own key blob to this host".
pub const KEY_FROM_EXE: &str = "exe";
/// The key blob's version word.
const KEY_BLOB_VERSION: u32 = 1;

/// Why `[servers]` / `-authsrv` was refused. No variant carries a key byte.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ServersError {
    /// A host is empty, has a character a host name cannot, or a bad port.
    #[error("[servers] {key}: not a host[:port]")]
    Host {
        /// The key (or `-authsrv`).
        key: &'static str,
    },
    /// `portal` carries a path that is not a plain prefix.
    #[error("[servers] portal: the path prefix may hold only letters, digits, / . _ ~ and -")]
    PortalPrefix,
    /// Both `key` and `key_file` are set.
    #[error("[servers]: set key or key_file, not both")]
    TwoKeys,
    /// `key` is neither `"exe"` nor 272 hex digits.
    #[error("[servers] key: neither \"exe\" nor 272 hex digits (the 136-byte blob)")]
    KeyHex,
    /// The key file is neither 136 bytes nor a `keys.txt`.
    #[error(
        "[servers] key_file: neither a 136-byte blob nor generator / prime / server_public lines"
    )]
    KeyFile,
    /// The key is not a usable group (version, modulus, generator, public).
    #[error("[servers] key: not a usable key blob ({reason})")]
    KeyInvalid {
        /// The crypto check that failed, as its text (no key byte).
        reason: String,
    },
    /// Rule 1: a custom host with no key.
    #[error(
        "[servers]: a custom auth or portal host needs a key (key / key_file), or key = \"exe\" \
         to send the executable's own key to it"
    )]
    CustomHostWithoutKey,
    /// Rule 2: a custom key with the retail auth host.
    #[error("[servers]: a custom key needs a custom auth host (auth or -authsrv)")]
    CustomKeyWithRetailAuth,
    /// Rule 4: custom file servers with the retail auth host.
    #[error("[servers]: custom file servers need a custom auth host (auth or -authsrv)")]
    CustomFileWithRetailAuth,
    /// Rule 4: the file servers do not share one port.
    #[error("[servers] file: every host must use the same port (or none)")]
    FilePorts,
    /// Rule 3: a custom auth host and key with the retail portal.
    #[error("[servers]: a custom auth host with a custom key needs a custom portal too")]
    CustomAuthWithRetailPortal,
}

/// A host and an optional port, as written in the configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPort {
    host: String,
    port: Option<u16>,
}

impl HostPort {
    /// Parses `host`, `host:port`, `[v6]` or `[v6]:port`.
    fn parse(key: &'static str, text: &str) -> Result<Self, ServersError> {
        let bad = || ServersError::Host { key };
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (inner, after) = rest.split_once(']').ok_or_else(bad)?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(bad()),
            };
            (inner, port)
        } else {
            match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            }
        };
        let name_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'));
        if !name_ok {
            return Err(bad());
        }
        let port = match port {
            Some(port) => Some(
                port.parse::<u16>()
                    .ok()
                    .filter(|&p| p != 0)
                    .ok_or_else(bad)?,
            ),
            None => None,
        };
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }

    /// The host name or address literal (no brackets).
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, when one was written.
    #[must_use]
    pub const fn port(&self) -> Option<u16> {
        self.port
    }
}

/// A 136-byte client key blob that did **not** come from the executable: the
/// server operator's, for a custom server. Checked as a group when built.
#[derive(Clone, PartialEq, Eq)]
pub struct CustomKey([u8; CLIENT_KEY_BLOB_LEN]);

impl CustomKey {
    /// The blob, checked ([`DhParams::from_client_key_blob`]).
    ///
    /// # Errors
    ///
    /// [`ServersError::KeyInvalid`].
    pub fn from_blob(blob: [u8; CLIENT_KEY_BLOB_LEN]) -> Result<Self, ServersError> {
        DhParams::from_client_key_blob(&blob).map_err(|error| ServersError::KeyInvalid {
            reason: error.to_string(),
        })?;
        Ok(Self(blob))
    }

    /// The blob from 272 hex digits.
    ///
    /// # Errors
    ///
    /// [`ServersError::KeyHex`], [`ServersError::KeyInvalid`].
    pub fn from_hex(text: &str) -> Result<Self, ServersError> {
        let digits = text.as_bytes();
        if digits.len() != CLIENT_KEY_BLOB_LEN * 2 {
            return Err(ServersError::KeyHex);
        }
        let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
        for (byte, pair) in blob.iter_mut().zip(digits.as_chunks::<2>().0) {
            let pair = std::str::from_utf8(pair).map_err(|_| ServersError::KeyHex)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| ServersError::KeyHex)?;
        }
        Self::from_blob(blob)
    }

    /// The blob from a key file's bytes: exactly 136 raw bytes, or
    /// the open tyria's `keys.txt` — `generator`, `prime` and `server_public`
    /// as `name = decimal` lines (other lines, `server_private` among them,
    /// are not read), written into the blob as its `tools/patch-gw.py` does:
    /// version 1, `g`, `prime` and `server_public` little-endian.
    ///
    /// # Errors
    ///
    /// [`ServersError::KeyFile`], [`ServersError::KeyInvalid`].
    pub fn from_file_bytes(bytes: &[u8]) -> Result<Self, ServersError> {
        if let Ok(blob) = <[u8; CLIENT_KEY_BLOB_LEN]>::try_from(bytes) {
            return Self::from_blob(blob);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ServersError::KeyFile)?;
        let (mut generator, mut prime, mut public) = (None, None, None);
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let slot = match name.trim() {
                "generator" => &mut generator,
                "prime" => &mut prime,
                "server_public" => &mut public,
                _ => continue,
            };
            *slot = Some(decimal_le(value.trim()).ok_or(ServersError::KeyFile)?);
        }
        let (Some(generator), Some(prime), Some(public)) = (generator, prime, public) else {
            return Err(ServersError::KeyFile);
        };
        // `g` is the blob's second `u32`: nothing above its low four bytes.
        let (g, rest) = generator.split_at(4);
        if rest.iter().any(|&b| b != 0) {
            return Err(ServersError::KeyFile);
        }
        let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
        blob[0..4].copy_from_slice(&KEY_BLOB_VERSION.to_le_bytes());
        blob[4..8].copy_from_slice(g);
        blob[8..8 + DH_VALUE_LEN].copy_from_slice(&prime);
        blob[8 + DH_VALUE_LEN..].copy_from_slice(&public);
        Self::from_blob(blob)
    }

    /// The blob, for the links' key exchange.
    #[must_use]
    pub const fn blob(&self) -> &[u8; CLIENT_KEY_BLOB_LEN] {
        &self.0
    }
}

impl fmt::Debug for CustomKey {
    /// Nothing of the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CustomKey { .. }")
    }
}

/// A decimal as a 64-byte little-endian value; `None` when it is empty, not
/// all digits, longer than [`MAX_DECIMAL_DIGITS`] or does not fit.
fn decimal_le(text: &str) -> Option<[u8; DH_VALUE_LEN]> {
    if text.is_empty() || text.len() > MAX_DECIMAL_DIGITS {
        return None;
    }
    let mut value = [0u8; DH_VALUE_LEN];
    for c in text.chars() {
        let mut carry = c.to_digit(10)?;
        for byte in &mut value {
            let wide = u32::from(*byte).checked_mul(10)?.checked_add(carry)?;
            *byte = u8::try_from(wide & 0xff).ok()?;
            carry = wide >> 8;
        }
        if carry != 0 {
            return None;
        }
    }
    Some(value)
}

/// Which key blob the links offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChoice {
    /// The executable's, to the retail hosts (nothing configured).
    Retail,
    /// The executable's, to a custom host, because `key = "exe"` says so.
    ExeToCustomHost,
    /// The server operator's blob.
    Custom(CustomKey),
}

/// `[servers]`, `-authsrv` and `-portal` as written, before any check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServersInput {
    /// `-authsrv`'s value.
    pub authsrv: Option<String>,
    /// The `-portal` value (`crate::Args::portal`): overrides `portal`,
    /// read in the same grammar (the client's own value is a bare host).
    pub portal_arg: Option<String>,
    /// `auth`.
    pub auth: Option<String>,
    /// `portal`.
    pub portal: Option<String>,
    /// `file`.
    pub file: Vec<String>,
    /// `key`.
    pub key: Option<String>,
    /// `key_file`'s bytes, read by the caller (at most
    /// [`MAX_KEY_FILE_BYTES`]).
    pub key_file: Option<Vec<u8>>,
}

/// The servers a live run dials and the key it offers, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Servers {
    auth: Option<HostPort>,
    portal: Option<Portal>,
    file: Vec<HostPort>,
    key: KeyChoice,
}

/// `portal`, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Portal {
    host: HostPort,
    /// The written path prefix; `None`: the client's `/Spawned/WebGate`.
    prefix: Option<String>,
    /// `https://`: TLS, the certificate not verified.
    unverified_tls: bool,
}

impl Servers {
    /// Retail: nothing custom.
    #[must_use]
    pub const fn retail() -> Self {
        Self {
            auth: None,
            portal: None,
            file: Vec::new(),
            key: KeyChoice::Retail,
        }
    }

    /// Parses and checks `input` (module docs: the three refusals).
    ///
    /// # Errors
    ///
    /// [`ServersError`].
    pub fn resolve(input: &ServersInput) -> Result<Self, ServersError> {
        let auth = match (&input.authsrv, &input.auth) {
            (Some(arg), _) => Some(HostPort::parse("-authsrv", arg)?),
            (None, Some(auth)) => Some(HostPort::parse("auth", auth)?),
            (None, None) => None,
        };
        let portal = input
            .portal_arg
            .as_deref()
            .or(input.portal.as_deref())
            .map(parse_portal)
            .transpose()?;
        let file = input
            .file
            .iter()
            .map(|host| HostPort::parse("file", host))
            .collect::<Result<Vec<_>, _>>()?;
        let key = match (&input.key, &input.key_file) {
            (Some(_), Some(_)) => return Err(ServersError::TwoKeys),
            (Some(key), None) if key == KEY_FROM_EXE => Some(KeyChoice::ExeToCustomHost),
            (Some(key), None) => Some(KeyChoice::Custom(CustomKey::from_hex(key)?)),
            (None, Some(bytes)) => Some(KeyChoice::Custom(CustomKey::from_file_bytes(bytes)?)),
            (None, None) => None,
        };
        if !file.is_empty() && auth.is_none() {
            return Err(ServersError::CustomFileWithRetailAuth);
        }
        if file
            .iter()
            .zip(file.iter().skip(1))
            .any(|(a, b)| a.port != b.port)
        {
            return Err(ServersError::FilePorts);
        }
        let custom_host = auth.is_some() || portal.is_some();
        let key = match key {
            None if custom_host => return Err(ServersError::CustomHostWithoutKey),
            None => KeyChoice::Retail,
            Some(KeyChoice::Custom(_)) if auth.is_none() => {
                return Err(ServersError::CustomKeyWithRetailAuth);
            }
            Some(KeyChoice::Custom(_)) if portal.is_none() => {
                return Err(ServersError::CustomAuthWithRetailPortal);
            }
            // `key = "exe"` with nothing custom is retail, said twice.
            Some(KeyChoice::ExeToCustomHost) if !custom_host => KeyChoice::Retail,
            Some(key) => key,
        };
        Ok(Self {
            auth,
            portal,
            file,
            key,
        })
    }

    /// Whether nothing is custom.
    #[must_use]
    pub fn is_retail(&self) -> bool {
        *self == Self::retail()
    }

    /// The custom auth server, when one is set.
    #[must_use]
    pub const fn auth(&self) -> Option<&HostPort> {
        self.auth.as_ref()
    }

    /// The custom portal host, when one is set.
    #[must_use]
    pub fn portal(&self) -> Option<&HostPort> {
        self.portal.as_ref().map(|p| &p.host)
    }

    /// The run log's line when the custom portal is reached over HTTPS
    /// without verifying its certificate (said once,
    /// plainly): the host only — never the URL's path or anything of the
    /// key. `None` for retail and for a plain-HTTP portal.
    #[must_use]
    pub fn portal_certificate_note(&self) -> Option<String> {
        let portal = self.portal.as_ref().filter(|p| p.unverified_tls)?;
        Some(format!(
            "the custom portal {} is reached over HTTPS and its certificate is NOT verified",
            portal.host.host()
        ))
    }

    /// The run log's line when the custom portal is reached over plain HTTP
    /// on a host that is not this machine: the sign-in crosses the network
    /// unencrypted. The host only. `None` for retail, a loopback portal and
    /// an HTTPS portal.
    #[must_use]
    pub fn portal_plain_http_note(&self) -> Option<String> {
        let portal = self.portal.as_ref().filter(|p| !p.unverified_tls)?;
        if self.portal_hosts().is_loopback() {
            return None;
        }
        Some(format!(
            "the custom portal {} is reached over plain HTTP: the sign-in is not encrypted",
            portal.host.host()
        ))
    }

    /// The custom file servers.
    #[must_use]
    pub fn file(&self) -> &[HostPort] {
        &self.file
    }

    /// The custom file servers as the asset download takes them: the hosts
    /// in order and their one port (`None`: the client's). `None`: retail.
    #[must_use]
    pub fn file_hosts(&self) -> Option<(Vec<String>, Option<u16>)> {
        let port = self.file.first()?.port;
        Some((self.file.iter().map(|h| h.host.clone()).collect(), port))
    }

    /// Names the custom file servers to the asset download
    /// (`eden_store::set_custom_file_hosts`), once per process, before any
    /// network source exists. `false`: retail (none set), or already named.
    pub fn install_file_hosts(&self) -> bool {
        self.file_hosts()
            .is_some_and(|(hosts, port)| eden_store::set_custom_file_hosts(hosts, port))
    }

    /// Which key blob the links offer.
    #[must_use]
    pub const fn key(&self) -> &KeyChoice {
        &self.key
    }

    /// The server operator's key blob, when one is set.
    #[must_use]
    pub const fn custom_key(&self) -> Option<&CustomKey> {
        match &self.key {
            KeyChoice::Custom(key) => Some(key),
            KeyChoice::Retail | KeyChoice::ExeToCustomHost => None,
        }
    }

    /// The portal's hosts: retail, or the custom host (the port or the default,
    /// `/Spawned/WebGate`).
    #[must_use]
    pub fn portal_hosts(&self) -> HostConfig {
        self.portal.as_ref().map_or_else(HostConfig::retail, |p| {
            HostConfig::custom(
                HostOverride::from_config(p.host.host.clone()),
                p.host.port,
                p.prefix.clone(),
                p.unverified_tls,
            )
        })
    }
}

/// `portal`: `host[:port]`, optionally after `http://` or `https://` and
/// before a path prefix.
fn parse_portal(text: &str) -> Result<Portal, ServersError> {
    let scheme = |name: &str| {
        text.get(..name.len())
            .filter(|s| s.eq_ignore_ascii_case(name))
            .map(|_| text.get(name.len()..).unwrap_or_default())
    };
    let (rest, unverified_tls) = match (scheme("https://"), scheme("http://")) {
        (Some(rest), _) => (rest, true),
        (None, Some(rest)) => (rest, false),
        (None, None) => (text, false),
    };
    let (host, prefix) = match rest.split_once('/') {
        None => (rest, None),
        Some((host, path)) => {
            let path = path.trim_end_matches('/');
            let plain = path
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '~' | '-'));
            if !plain || path.split('/').any(|part| part == ".." || part == ".") {
                return Err(ServersError::PortalPrefix);
            }
            let prefix = if path.is_empty() {
                String::new()
            } else {
                format!("/{path}")
            };
            (host, Some(prefix))
        }
    };
    Ok(Portal {
        host: HostPort::parse("portal", host)?,
        prefix,
        unverified_tls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic group that passes the blob's checks: `g = 4`, an odd
    /// full-size modulus, a server public below it. No build's.
    fn blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
        let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
        blob[0] = 1;
        blob[4] = 4;
        for b in &mut blob[8..72] {
            *b = 0xfb;
        }
        for b in &mut blob[72..136] {
            *b = 0x35;
        }
        blob
    }

    fn hex(blob: &[u8]) -> String {
        use std::fmt::Write as _;
        blob.iter().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
    }

    fn input(auth: Option<&str>, portal: Option<&str>, key: Option<String>) -> ServersInput {
        ServersInput {
            auth: auth.map(str::to_owned),
            portal: portal.map(str::to_owned),
            key,
            ..ServersInput::default()
        }
    }

    /// The three refusals, and the retail default: no `[servers]` is
    /// retail; a custom host with no key, a custom key with the retail auth
    /// host, and a custom auth + key with the retail portal are refused;
    /// `key = "exe"` lets the executable's key go to a custom host;
    /// `-authsrv` overrides `auth`. Hosts are `.invalid` / loopback only.
    #[test]
    fn custom_servers_are_refused_unless_host_and_key_agree() {
        let key = || Some(hex(&blob()));
        let none = Servers::resolve(&ServersInput::default()).expect("retail");
        assert!(none.is_retail());
        assert_eq!(none.portal_hosts(), HostConfig::retail());
        assert_eq!(
            Servers::resolve(&input(Some("auth.invalid"), None, None)),
            Err(ServersError::CustomHostWithoutKey)
        );
        assert_eq!(
            Servers::resolve(&input(None, Some("127.0.0.1:6601"), None)),
            Err(ServersError::CustomHostWithoutKey)
        );
        assert_eq!(
            Servers::resolve(&input(None, None, key())),
            Err(ServersError::CustomKeyWithRetailAuth)
        );
        assert_eq!(
            Servers::resolve(&input(None, Some("127.0.0.1"), key())),
            Err(ServersError::CustomKeyWithRetailAuth)
        );
        assert_eq!(
            Servers::resolve(&input(Some("auth.invalid"), None, key())),
            Err(ServersError::CustomAuthWithRetailPortal)
        );
        let custom = Servers::resolve(&input(
            Some("auth.invalid:6112"),
            Some("http://127.0.0.1:6601/Spawned/WebGate"),
            key(),
        ))
        .expect("host, portal and key");
        let auth = custom.auth().expect("auth");
        assert_eq!((auth.host(), auth.port()), ("auth.invalid", Some(6112)));
        assert_eq!(custom.custom_key().map(CustomKey::blob), Some(&blob()));
        assert!(custom.portal_hosts().is_loopback());
        let exe = Servers::resolve(&input(
            Some("auth.invalid"),
            None,
            Some(KEY_FROM_EXE.to_owned()),
        ))
        .expect("key = exe");
        assert_eq!(exe.key(), &KeyChoice::ExeToCustomHost);
        assert_eq!(exe.custom_key(), None);
        let arg = ServersInput {
            authsrv: Some("[::1]:7000".to_owned()),
            ..input(Some("auth.invalid"), Some("localhost"), key())
        };
        let arg = Servers::resolve(&arg).expect("-authsrv");
        assert_eq!(arg.auth().map(HostPort::host), Some("::1"));
        // `-portal` overrides `portal` (a bare host is plain HTTP on 6601).
        let arg = ServersInput {
            portal_arg: Some("portal.invalid".to_owned()),
            ..input(Some("auth.invalid"), Some("127.0.0.1"), key())
        };
        let arg = Servers::resolve(&arg).expect("-portal");
        assert_eq!(
            arg.portal().map(|p| (p.host(), p.port())),
            Some(("portal.invalid", None))
        );
        // Malformed: hosts, the portal's scheme and prefix, the key.
        for bad in ["", "a b", "host:0", "host:99999", "user@host", "[::1"] {
            assert_eq!(
                Servers::resolve(&input(Some(bad), None, key())),
                Err(ServersError::Host { key: "auth" }),
                "{bad}"
            );
        }
        assert_eq!(
            Servers::resolve(&input(None, Some("http://portal.invalid/a?b"), key())),
            Err(ServersError::PortalPrefix)
        );
        assert_eq!(
            Servers::resolve(&input(None, Some("http://portal.invalid/../x"), key())),
            Err(ServersError::PortalPrefix)
        );
        assert_eq!(
            Servers::resolve(&input(Some("auth.invalid"), None, Some("abcd".to_owned()))),
            Err(ServersError::KeyHex)
        );
        let mut even = blob();
        even[8] = 0xfa;
        assert!(matches!(
            CustomKey::from_blob(even),
            Err(ServersError::KeyInvalid { .. })
        ));
    }

    /// `https://` for a custom portal is TLS without
    /// certificate verification, said in one log line that names the host
    /// only (never the prefix); `http://` and retail say nothing and name
    /// no unverified portal. The prefix written in the URL is used.
    #[test]
    fn an_https_portal_is_unverified_tls_and_says_so_once() {
        let with = |portal: &str| {
            Servers::resolve(&input(
                Some("auth.invalid"),
                Some(portal),
                Some(hex(&blob())),
            ))
            .expect("a custom portal")
        };
        let tls = with("https://portal.invalid:8443/secret-gate/");
        let note = tls.portal_certificate_note().expect("the line");
        assert!(
            note.contains("portal.invalid") && note.contains("NOT verified"),
            "{note}"
        );
        assert!(
            !note.contains("secret-gate") && !note.contains("8443"),
            "{note}"
        );
        let hosts = tls.portal_hosts();
        let portal = hosts.unverified_portal().expect("the configured portal");
        assert_eq!((portal.host(), portal.port()), ("portal.invalid", 8443));
        assert_eq!(
            with("HTTPS://portal.invalid")
                .portal_hosts()
                .unverified_portal()
                .map(|p| p.port()),
            Some(443)
        );
        for plain in [
            "http://portal.invalid:6601",
            "portal.invalid",
            "http://portal.invalid/gate",
        ] {
            let servers = with(plain);
            assert_eq!(servers.portal_certificate_note(), None, "{plain}");
            assert_eq!(servers.portal_hosts().unverified_portal(), None, "{plain}");
        }
        assert_eq!(Servers::retail().portal_certificate_note(), None);
        assert_eq!(Servers::retail().portal_hosts().unverified_portal(), None);
    }

    /// A plain-HTTP custom portal on a host that is not this machine is
    /// said once, by host only; retail, a loopback portal and HTTPS say
    /// nothing. **Fails if** that portal goes unannounced.
    #[test]
    fn a_plain_http_portal_off_this_machine_says_so() {
        let with = |portal: &str| {
            Servers::resolve(&input(
                Some("auth.invalid"),
                Some(portal),
                Some(hex(&blob())),
            ))
            .expect("a custom portal")
        };
        for remote in ["http://portal.invalid:6601/gate", "portal.invalid"] {
            let note = with(remote).portal_plain_http_note().expect(remote);
            assert!(note.contains("portal.invalid"), "{note}");
            assert!(!note.contains("gate") && !note.contains("6601"), "{note}");
        }
        for quiet in [
            "http://127.0.0.1:6601",
            "localhost",
            "http://[::1]",
            "https://portal.invalid",
        ] {
            assert_eq!(with(quiet).portal_plain_http_note(), None, "{quiet}");
        }
        assert_eq!(Servers::retail().portal_plain_http_note(), None);
    }

    /// Custom file servers go to the asset download
    /// only together with a custom auth host and on one port; none set is
    /// retail (`None`: the retail twelve stay). Hosts are `.invalid` only.
    #[test]
    fn custom_file_servers_need_a_custom_auth_and_one_port() {
        let files = |auth: Option<&str>, file: &[&str]| ServersInput {
            file: file.iter().map(|&h| h.to_owned()).collect(),
            ..input(auth, Some("127.0.0.1"), Some(hex(&blob())))
        };
        assert_eq!(Servers::retail().file_hosts(), None);
        assert_eq!(
            Servers::resolve(&files(Some("auth.invalid"), &[])).map(|s| s.file_hosts()),
            Ok(None)
        );
        assert_eq!(
            Servers::resolve(&ServersInput {
                file: vec!["file1.invalid".to_owned()],
                ..ServersInput::default()
            }),
            Err(ServersError::CustomFileWithRetailAuth)
        );
        assert_eq!(
            Servers::resolve(&files(
                Some("auth.invalid"),
                &["file1.invalid:6112", "file2.invalid"]
            )),
            Err(ServersError::FilePorts)
        );
        assert_eq!(
            Servers::resolve(&files(Some("auth.invalid"), &["bad host"])),
            Err(ServersError::Host { key: "file" })
        );
        let two = Servers::resolve(&files(
            Some("auth.invalid"),
            &["file1.invalid:7000", "file2.invalid:7000"],
        ))
        .expect("two hosts, one port");
        assert_eq!(
            two.file_hosts(),
            Some((
                vec!["file1.invalid".to_owned(), "file2.invalid".to_owned()],
                Some(7000)
            ))
        );
        let plain = Servers::resolve(&files(Some("auth.invalid"), &["file1.invalid"]));
        assert_eq!(
            plain.map(|s| s.file_hosts()),
            Ok(Some((vec!["file1.invalid".to_owned()], None)))
        );
    }

    /// A key file is the 136 raw bytes or a `keys.txt`: decimals written
    /// little-endian into the blob (`generator = 4`, a prime of 64 `0xfb`
    /// bytes is not prime but passes the blob's own checks, which is all
    /// this proves). `server_private` is not read.
    #[test]
    fn a_key_file_is_a_blob_or_keys_txt_decimals() {
        assert_eq!(
            CustomKey::from_file_bytes(&blob()).map(|k| *k.blob()),
            Ok(blob())
        );
        // 0x0102 = 258 little-endian is [2, 1, 0, …].
        assert_eq!(
            decimal_le("258").map(|v| (v[0], v[1], v[2])),
            Some((2, 1, 0))
        );
        assert_eq!(decimal_le(""), None);
        assert_eq!(decimal_le("12a"), None);
        assert_eq!(
            decimal_le(&"9".repeat(MAX_DECIMAL_DIGITS)),
            None,
            "over 512 bits"
        );
        // The synthetic blob's N and B as decimals, by long division.
        let decimal = |le: &[u8]| {
            let mut value = le.to_vec();
            let mut digits = Vec::new();
            while value.iter().any(|&b| b != 0) {
                let mut rem = 0u32;
                for b in value.iter_mut().rev() {
                    let wide = (rem << 8) | u32::from(*b);
                    *b = u8::try_from(wide.div_euclid(10)).unwrap_or(0);
                    rem = wide % 10;
                }
                digits.push(char::from_digit(rem, 10).unwrap_or('0'));
            }
            digits.iter().rev().collect::<String>()
        };
        let text = format!(
            "generator      = 4\nprime          = {}\nserver_private = 7\nserver_public  = {}\n",
            decimal(&blob()[8..72]),
            decimal(&blob()[72..136]),
        );
        assert_eq!(
            CustomKey::from_file_bytes(text.as_bytes()).map(|k| *k.blob()),
            Ok(blob())
        );
        assert_eq!(
            CustomKey::from_file_bytes(b"generator = 4\n"),
            Err(ServersError::KeyFile)
        );
        assert_eq!(
            format!("{:?}", CustomKey::from_blob(blob())),
            "Ok(CustomKey { .. })"
        );
    }
}
