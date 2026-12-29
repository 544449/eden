//! GWToolbox's server location lookup (`Widgets/ServerInfoWidget.cpp`,
//! `upstream/dev` `e49e6ad6f`, 98–133). The game server's address goes to
//! `api.ipgeolocation.io`, and its "city, country" is shown under the address
//! in the Server Info widget. Sans-IO: the URL, the reply's parse and when to
//! ask. Eden's widget (`qol::server_info`) shows the client's own region
//! line; this is the optional geolocation line beside it.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`geo_url`] | `https://api.ipgeolocation.io/ipgeo?apiKey=<key>&ip=<ip>` (108) |
//! | [`parse_geo`] | `ipgeo_api::GeoResponse { city, country_name }` (21–26), unknown keys ignored |
//! | [`ServerLocations::wanted`] | `Update` (98–102): no country yet, last asked over 60 s ago |
//! | [`TRIES`] | up to 5 downloads per ask (110–114) |
//! | [`ServerLocations::line`] | `"%s, %s"` city, country (151) |
//!
//! **Default off.** This is a third-party host, so it has its own switch, off
//! by default, and connects nothing while off.
//!
//! **Key.** The request carries GWToolbox's embedded `IPGEO_API_KEY` (19), as
//! `ServerInfoWidget.cpp` builds it. A key the player enters replaces it.
//!
//! The address is sent to the third party only with the switch on. It is
//! never logged.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::qol::builds::json::{self, Value};

/// The geolocation host.
pub const GEO_HOST: &str = "api.ipgeolocation.io";
/// Downloads per ask.
pub const TRIES: usize = 5;
/// The wait between asks for the same address.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);
/// `IPGEO_API_KEY` (`ServerInfoWidget.cpp` 19): GWToolbox's key, used
/// unless the player gives one.
pub const GWTOOLBOX_KEY: &str = "161f3834252a4ec6988e49bb75ccd902";
/// The longest key accepted (OURS).
const MAX_KEY: usize = 128;
/// The longest city or country kept, in characters (OURS).
const MAX_NAME: usize = 128;

/// The lookup's prefs. `Debug` does not print the player's key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct GeoPrefs {
    /// Ask the geolocation service (off).
    pub enabled: bool,
    /// The player's own `ipgeolocation.io` key (empty: GWToolbox's).
    pub api_key: String,
}

impl std::fmt::Debug for GeoPrefs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoPrefs")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

impl GeoPrefs {
    /// The key to ask with, when the lookup may run: the player's (when it
    /// is a well-formed key), else GWToolbox's. `None` while off, or with a
    /// malformed key of the player's.
    #[must_use]
    pub fn active_key(&self) -> Option<&str> {
        if !self.enabled {
            return None;
        }
        let key = self.api_key.trim();
        if key.is_empty() {
            return Some(GWTOOLBOX_KEY);
        }
        (key.len() <= MAX_KEY
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then_some(key)
    }
}

/// The lookup URL for `ip` with `key`: `None` unless `ip` is an IP
/// address and the prefs allow a lookup.
#[must_use]
pub fn geo_url(prefs: &GeoPrefs, ip: &str) -> Option<String> {
    let key = prefs.active_key()?;
    let ip: IpAddr = ip.parse().ok()?;
    Some(format!("https://{GEO_HOST}/ipgeo?apiKey={key}&ip={ip}"))
}

/// `GeoResponse`: (city, country), each possibly empty; `None` for a reply
/// that is not a JSON object.
#[must_use]
pub fn parse_geo(body: &[u8]) -> Option<(String, String)> {
    let text = std::str::from_utf8(body).ok()?;
    let value = json::parse(text).ok()?;
    if !matches!(value, Value::Object(_)) {
        return None;
    }
    let field = |k: &str| {
        value
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(MAX_NAME)
            .collect::<String>()
    };
    Some((field("city"), field("country_name")))
}

/// What is known of one address (`ServerInfo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Known {
    city: String,
    country: String,
    asked: Option<Instant>,
}

/// The addresses seen (`servers_by_ip`).
#[derive(Clone, Debug, Default)]
pub struct ServerLocations {
    by_ip: BTreeMap<String, Known>,
}

impl ServerLocations {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether to ask for `ip` now: no country yet, and not asked in the
    /// last minute. Asking is recorded.
    pub fn wanted(&mut self, ip: &str, now: Instant) -> bool {
        let known = self.by_ip.entry(ip.to_owned()).or_default();
        if !known.country.is_empty() {
            return false;
        }
        if known
            .asked
            .is_some_and(|t| now.saturating_duration_since(t) < RETRY_AFTER)
        {
            return false;
        }
        known.asked = Some(now);
        true
    }

    /// A reply for `ip`: an empty city or country keeps the old one.
    pub fn fill(&mut self, ip: &str, city: String, country: String) {
        let known = self.by_ip.entry(ip.to_owned()).or_default();
        if known.city.is_empty() && !city.is_empty() {
            known.city = city;
        }
        if known.country.is_empty() && !country.is_empty() {
            known.country = country;
        }
    }

    /// `"city, country"` for `ip`, once a country is known.
    #[must_use]
    pub fn line(&self, ip: &str) -> Option<String> {
        let known = self.by_ip.get(ip)?;
        (!known.country.is_empty()).then(|| format!("{}, {}", known.city, known.country))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> GeoPrefs {
        GeoPrefs {
            enabled: true,
            api_key: "abc123".to_owned(),
        }
    }

    /// Off by default; on, GWToolbox's key unless the player gives one; a
    /// malformed key or a non-address asks nothing.
    ///
    /// Fails when `enabled` is ignored.
    #[test]
    fn the_lookup_is_off_by_default_and_uses_gwtoolbox_s_key() {
        assert_eq!(geo_url(&GeoPrefs::default(), "192.0.2.1"), None);
        assert_eq!(
            geo_url(
                &GeoPrefs {
                    enabled: false,
                    ..on()
                },
                "192.0.2.1"
            ),
            None
        );
        assert_eq!(
            geo_url(
                &GeoPrefs {
                    api_key: String::new(),
                    ..on()
                },
                "192.0.2.1"
            )
            .as_deref(),
            Some(
                "https://api.ipgeolocation.io/ipgeo?apiKey=161f3834252a4ec6988e49bb75ccd902&ip=192.0.2.1"
            ),
            "GWToolbox's key"
        );
        assert_eq!(
            geo_url(
                &GeoPrefs {
                    api_key: "a&b".to_owned(),
                    ..on()
                },
                "192.0.2.1"
            ),
            None
        );
        assert_eq!(geo_url(&on(), "192.0.2.1&x=1"), None);
        assert_eq!(
            geo_url(&on(), "192.0.2.1").as_deref(),
            Some("https://api.ipgeolocation.io/ipgeo?apiKey=abc123&ip=192.0.2.1")
        );
    }

    /// `Debug` never prints the player's key. Fails with a derived `Debug`.
    #[test]
    fn debug_never_prints_the_key() {
        assert_eq!(format!("{:?}", on()), "GeoPrefs { enabled: true, .. }");
    }

    /// The reply's two fields; the table asks once a minute until a country
    /// is known, then never; the line.
    #[test]
    fn replies_fill_the_line_and_stop_the_asking() {
        assert_eq!(
            parse_geo(br#"{"ip":"192.0.2.1","city":"Town","country_name":"Land","x":[1]}"#),
            Some(("Town".to_owned(), "Land".to_owned()))
        );
        assert_eq!(parse_geo(b"[]"), None);
        assert_eq!(parse_geo(b"not json"), None);
        let t0 = Instant::now();
        let mut t = ServerLocations::new();
        assert!(t.wanted("192.0.2.1", t0));
        assert!(!t.wanted("192.0.2.1", t0 + Duration::from_secs(59)));
        assert!(t.wanted("192.0.2.1", t0 + RETRY_AFTER));
        assert_eq!(t.line("192.0.2.1"), None);
        t.fill("192.0.2.1", "Town".to_owned(), "Land".to_owned());
        assert_eq!(t.line("192.0.2.1").as_deref(), Some("Town, Land"));
        assert!(
            !t.wanted("192.0.2.1", t0 + RETRY_AFTER * 3),
            "known: never again"
        );
    }
}
