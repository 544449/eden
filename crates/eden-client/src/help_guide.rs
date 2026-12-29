//! The Help window's rules: what each row opens ([`HelpLink`]) and how a
//! location reads ([`location_text`]). The window holds no help text of its
//! own; every row opens the browser.

use crate::agent_text::filter::MissionMap;
use crate::client_urls;
use crate::quest_path::qol::{page_url, search_url, skill_url, wiki_url};
use crate::ui_strings::StringKey;

/// The wiki's main page, by title: a search for nothing.
const MAIN_PAGE: &str = "Main_Page";

/// "Online Help"'s links in order: the text and the row of
/// [`client_urls::URLS`] it opens.
pub const FIXED_LINKS: [(u32, u32); 5] = [
    (0x10de5, 5),    // Guild Wars Official Site
    (0x10de3, 6),    // Game Manuals
    (0x1120e, 0x15), // Update Notes
    (0x10de2, 4),    // Fan Sites
    (0x1652b, 0x29), // Account Termination for Cheating
];

/// "All %str1% Skills", `%str1%` the profession.
const ALL_SKILLS_TEXT: u32 = 0x1120d;
/// "%str1% (%str2%)": a location's name and type.
const LOCATION_TEXT: u32 = 0x111fb;
/// "...": a location type with no name on its side.
const NO_TYPE_TEXT: u32 = 3;
/// The mission type of an explorable area.
const EXPLORABLE_TYPE: u32 = 2;

/// The type names by mission type: `(type, in the outpost, in the instance)`.
const TYPE_TEXTS: [(u32, u32, u32); 20] = [
    (0, 0x11200, 0x111ff),
    (1, 0x11207, 0x11206),
    (EXPLORABLE_TYPE, NO_TYPE_TEXT, 0x11201),
    (3, NO_TYPE_TEXT, 0x11202),
    (4, 0x11203, NO_TYPE_TEXT),
    (5, 0x11205, 0x11204),
    (6, 0x11205, 0x11204),
    (7, 0x11205, 0x11204),
    (8, 0x11205, 0x11204),
    (9, 0x11205, 0x11204),
    (10, 0x11208, NO_TYPE_TEXT),
    (11, 0x1120a, 0x11209),
    (12, 0x11207, 0x11206),
    (13, 0x1120b, NO_TYPE_TEXT),
    (14, NO_TYPE_TEXT, NO_TYPE_TEXT),
    (15, 0x111fe, NO_TYPE_TEXT),
    (16, 0x111fd, 0x111fc),
    (17, NO_TYPE_TEXT, NO_TYPE_TEXT),
    (18, NO_TYPE_TEXT, 0x11676),
    (19, 0x12f24, NO_TYPE_TEXT),
];

/// A guild's name. Player text: its `Debug` hides it, so no log holds one.
#[derive(Clone, PartialEq, Eq)]
pub struct GuildName(pub String);

impl std::fmt::Debug for GuildName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GuildName(..)")
    }
}

/// What a row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpLink {
    /// A fixed link: its row of [`client_urls::URLS`].
    Page(u32),
    /// A quest, by id.
    Quest(u32),
    /// A skill, by id.
    Skill(u32),
    /// A profession's skills, by id.
    Profession(u8),
    /// A map.
    Location(Location),
    /// A guild, by name.
    Guild(GuildName),
}

/// A map as a location row: its mission id, mission type and side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The mission id.
    pub mission: u32,
    /// Its name's string id.
    pub name: u32,
    /// The mission type.
    pub kind: u32,
    /// The outpost side, not the instance.
    pub outpost: bool,
}

impl Location {
    /// The place at `map` of `mission`, named `name`; `None` while loading.
    #[must_use]
    pub const fn at((mission, name): (u32, u32), kind: u32, map: MissionMap) -> Option<Self> {
        let outpost = match map {
            MissionMap::Outpost => true,
            MissionMap::Explorable => false,
            MissionMap::Loading => return None,
        };
        Some(Self {
            mission,
            name,
            kind,
            outpost,
        })
    }
}

impl HelpLink {
    /// The address it opens, in text language `language`; `None` for a fixed
    /// link with no page.
    #[must_use]
    pub fn url(&self, language: u32) -> Option<String> {
        let game_link = |page: String| format!("{}Game_link:{page}", page_url(""));
        Some(match *self {
            Self::Page(id) => return client_urls::url(id, language),
            Self::Quest(id) => wiki_url(id),
            Self::Skill(id) => skill_url(id),
            Self::Profession(id) => game_link(format!("Skills_for_profession_{id}")),
            Self::Location(l) => {
                let kind = if l.outpost {
                    "Outpost"
                } else if l.kind == EXPLORABLE_TYPE {
                    "Explorable"
                } else {
                    "Mission"
                };
                game_link(format!("{kind}_{}", l.mission))
            }
            Self::Guild(ref name) => {
                let wiki = page_url("");
                let title = page_url(&name.0);
                format!("{wiki}Guild:{}", title.strip_prefix(&wiki)?)
            }
        })
    }
}

/// The host part of an address: all a row's tip shows.
#[must_use]
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or_default()
}

/// "All X Skills" for `profession`; `None` for none (0) or an unknown one.
#[must_use]
pub fn all_skills_text(profession: u8) -> Option<StringKey> {
    let name = crate::labels::profession_string_id(profession).filter(|_| profession != 0)?;
    StringKey::nested(ALL_SKILLS_TEXT, &[name])
}

/// A location's text: the map's name and its type's.
#[must_use]
pub fn location_text(place: Location) -> Option<StringKey> {
    let kind = TYPE_TEXTS
        .iter()
        .find(|t| t.0 == place.kind)
        .map_or(NO_TYPE_TEXT, |t| if place.outpost { t.1 } else { t.2 });
    StringKey::nested(LOCATION_TEXT, &[place.name, kind])
}

/// The wiki page the search row opens for `typed`: a search, or the main
/// page for an empty text. The text is the player's: never logged.
#[must_use]
pub fn wiki_search(typed: &str) -> String {
    search_url(typed.trim()).unwrap_or_else(|| page_url(MAIN_PAGE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest_path::qol::is_wiki_url;

    /// Each row's address: the fixed links are the client's own pages, the
    /// rest are wiki titles the opener lets through, a location's title by
    /// its side and type. **Fails if** a link's table row is off by one, or
    /// an instance of another type reads as an explorable.
    #[test]
    fn each_row_opens_its_page() {
        let fixed = FIXED_LINKS.map(|(_, id)| HelpLink::Page(id).url(0).expect("a page"));
        assert_eq!(
            fixed,
            [
                "http://www.guildwars.com/en",
                "http://wiki.guildwars.com/wiki/Category:Guides",
                "http://wiki.guildwars.com/wiki/Game_updates",
                "http://wiki.guildwars.com/wiki/List_of_fansites",
                "https://help.guildwars.com/hc/en-us/articles/115015910888-Error-Code-45",
            ]
        );
        let place = |kind, outpost| {
            HelpLink::Location(Location {
                mission: 7,
                name: 1,
                kind,
                outpost,
            })
        };
        for (link, page) in [
            (HelpLink::Quest(5), "Quest_5"),
            (HelpLink::Skill(6), "Skill_6"),
            (HelpLink::Profession(3), "Skills_for_profession_3"),
            (place(2, true), "Outpost_7"),
            (place(2, false), "Explorable_7"),
            (place(5, false), "Mission_7"),
        ] {
            let url = link.url(0).expect("a page");
            assert_eq!(
                url,
                format!("https://wiki.guildwars.com/wiki/Game_link:{page}")
            );
            assert!(is_wiki_url(&url), "{url}");
            assert_eq!(host(&url), "wiki.guildwars.com");
        }
    }

    /// A guild's page is its name, spaces as `_`, the rest escaped; its
    /// `Debug` names no guild. **Fails if** the name is put in raw or printed.
    #[test]
    fn a_guild_opens_its_page_and_stays_out_of_the_logs() {
        let link = HelpLink::Guild(GuildName("An Edén Guild".to_owned()));
        let url = link.url(0).expect("a page");
        assert_eq!(
            url,
            "https://wiki.guildwars.com/wiki/Guild:An_Ed%C3%A9n_Guild"
        );
        assert!(is_wiki_url(&url));
        assert!(!format!("{link:?}").contains("Ed"));
    }

    /// The type name follows the side; a type the table lacks, or with no
    /// name on that side, reads "...". **Fails if** the sides are swapped.
    #[test]
    fn a_location_names_its_type_by_side() {
        let text = |kind, outpost| {
            location_text(Location {
                mission: 7,
                name: 1,
                kind,
                outpost,
            })
        };
        let want = |kind| StringKey::nested(LOCATION_TEXT, &[1, kind]);
        assert_eq!(text(5, true), want(0x11205));
        assert_eq!(text(5, false), want(0x11204));
        assert_eq!(text(4, false), want(NO_TYPE_TEXT));
        assert_eq!(text(99, true), want(NO_TYPE_TEXT));
    }

    /// An empty search is the main page. **Fails if** it opens `?search=`.
    #[test]
    fn an_empty_search_opens_the_main_page() {
        let main = "https://wiki.guildwars.com/wiki/Main_Page";
        assert_eq!(wiki_search(""), main);
        assert_eq!(wiki_search("  "), main);
        let found = wiki_search("a b");
        assert!(found.ends_with("?search=a+b") && is_wiki_url(&found));
        assert_eq!(all_skills_text(0), None, "no secondary profession");
    }
}
