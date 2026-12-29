//! GWToolbox's Server Info widget
//! (`Widgets/ServerInfoWidget.cpp`).
//!
//! GWToolbox draws two lines: the game server's address
//! (`CharContext::host`, `sockaddr_sprint` without the port) and its "city,
//! country", which it asks a third-party geolocation service for (`Update`:
//! an HTTPS request to `api.ipgeolocation.io` carrying the address).
//! - **the address is line 1** ([`ServerHost::line`]:
//!   the server info widget shows the game server address, a second
//!   surface beside the loading screen's `ServerIp`). Drawn,
//!   never logged.
//! - **the geolocation lookup is not built**: it would send the server's
//!   address to a third party.
//!
//! Line 2 is instead the region the game names for the instance: the district
//! list's entry for `{territory, language, district}`
//! (`world_map::district::Entry::key`), e.g. the region, its language and the
//! district number.
//!
//! Source: the widget's switch and default (hidden) from GWToolbox++
//! (`origin/dev` `090f4ef59`); the text is the game's
//! (`world_map::district`).

use crate::maps::world_map::district::Entry;
use crate::qol::party_search::Here;
use crate::ui_strings::StringKey;

/// The widget's line for the instance `here`: its district entry, or the
/// region-and-language entry for district 0; `None` for an unknown
/// territory.
#[must_use]
pub fn region_key(here: &Here) -> Option<StringKey> {
    let language = u32::from(here.language);
    let entry = if here.district == 0 {
        Entry::region(here.region, language)
    } else {
        Entry::district(here.region, language, u32::from(here.district))
    };
    entry.key()
}

/// The game server's IPv4 address (the join carries
/// `AF_INET` only, `session::flow::GameJoin::server`). Drawn, never logged:
/// `Debug` redacts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ServerHost(pub [u8; 4]);

impl ServerHost {
    /// Line 1, as GWToolbox's `sockaddr_sprint(.., inc_port = false)`
    /// prints it (`"%d.%d.%d.%d"`).
    #[must_use]
    pub fn line(self) -> String {
        let [a, b, c, d] = self.0;
        format!("{a}.{b}.{c}.{d}")
    }
}

impl std::fmt::Debug for ServerHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerHost([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::world_map::district::{DISTRICT_N, ENTRY, REGION_INTERNATIONAL, first_entry};

    fn here(region: i32, language: u8, district: u16) -> Here {
        Here {
            region,
            language,
            district,
            max_party_size: 0,
        }
    }

    /// The line is the district list's own entry for the instance: with a
    /// district its number, without one the region and language; an
    /// unknown territory draws nothing. Catches the district dropped or the
    /// region/language swapped.
    #[test]
    fn the_line_is_the_district_lists_entry() {
        let key = region_key(&here(2, 3, 4)).expect("Europe");
        assert_eq!(
            key,
            Entry::district(2, 3, 4).key().expect("an entry"),
            "district 4"
        );
        match key {
            StringKey::DistrictEntry { id, tail, num, .. } => {
                assert_eq!((id, tail, num), (ENTRY, DISTRICT_N, Some(4)));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(region_key(&here(0, 0, 0)), first_entry(0, 0));
        match region_key(&here(-2, 0, 1)) {
            Some(StringKey::DistrictEntry { region, .. }) => {
                assert_eq!(region, REGION_INTERNATIONAL);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(region_key(&here(9, 0, 1)), None);
    }

    /// Line 1 is the dotted quad in wire order, no port (a TEST-NET-1
    /// address); `Debug` never prints it. Catches the octets reversed (a
    /// host-order read) or the address in a log line.
    #[test]
    fn the_address_line_is_the_dotted_quad() {
        let host = ServerHost([192, 0, 2, 10]);
        assert_eq!(host.line(), "192.0.2.10");
        assert!(!format!("{host:?}").contains("192"));
    }
}
