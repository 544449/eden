//! GWToolbox's Observer Export window's match file
//! (`Windows/ObserverExportWindow.cpp`, `origin/dev`): `ToJSON_V_1_0`
//! (172–623) over the Observer Module's data ([`ObserverStats`]), named
//! and stamped as `ExportToJSON` (708–765) does.
//!
//! | here | `ObserverExportWindow.cpp` |
//! |---|---|
//! | [`export_v1`] | `ToJSON_V_1_0` + `ExportToJSON`'s `Version::V_1_0` arm (`verson` "1.0", `exported_at_local`, `filename`) |
//! | [`Json`] | `glz::generic`: an object is a `std::map`, so its keys are written sorted; compact (`glz::write_json`) |
//! | [`file_name`] | the name with `"` removed, spaces as `_`, `TextUtils::SanitiseFilename` (`TextUtils.cpp` 417–439), `.json` |
//! | [`stamp`] | `std::format("{:04}-{:02}-{:02}T{:02}-{:02}-{:02}", …)` of `GetLocalTime` |
//! | the party's name | `ObservableParty` (`ObserverModule.cpp` 2546–2569): the guild's name (`display_name` `name [tag]`), else the first member's sanitized name + `'s team` |
//!
//! **Written only from what Eden tracks**; GWToolbox's other keys are left
//! out, never filled with a stand-in: the guilds, the match's end
//! (`match_finished`, `winning_party_id`, the durations, `is_victorious`),
//! the map's name / type / flags (only `map_id`), per-agent `guild_id` and
//! `profession`, the crit / knock-down / skill-count totals Eden's
//! [`SharedStats`] does not keep, the team stats, `skills_received*`, the
//! damage / healing by skill, the death / resurrection events, morale /
//! shrine / tower events, health snapshots and the skills' table fields.
//! A party's guild is the team-party table's `430` record (the observer HUD's),
//! not GWToolbox's lookup of its first member's guild.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `ObserverExportWindow.cpp`, `ObserverModule.cpp`, `TextUtils.cpp`
//! (`origin/dev` `090f4ef59`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::observer_stats::{AgentRecord, Counts, ObserverStats, SharedStats};

/// GWToolbox's version string (`json["verson"]`, its key's spelling).
pub const VERSION: &str = "1.0";
/// The folder the file goes in, under Eden's local data root
/// (`Resources::GetPath(L"observer")`).
pub const FOLDER: &str = "observer";
/// The file's extension.
pub const EXTENSION: &str = ".json";
/// "Match Type"'s choices (`Draw` 743), stored as written.
pub const MATCH_TYPES: [&str; 6] = ["AT A", "AT B", "AT C", "MAT", "Ladder", "Scrim"];
/// The choice that shows "MAT Round" (`Draw` 769, index 3).
pub const MAT_TYPE: usize = 3;
/// "MAT Round"'s choices (`Draw` 770).
pub const MAT_ROUNDS: [&str; 5] = [
    "Qualification Stage",
    "Playoff",
    "Quarterfinals",
    "Semi-finals",
    "Finals",
];

/// The text a stored pick names: `0` none (`""`, "Select..."), else
/// `choices[pick - 1]`.
#[must_use]
pub fn picked(choices: &[&'static str], pick: u32) -> &'static str {
    usize::try_from(pick)
        .ok()
        .and_then(|p| p.checked_sub(1))
        .and_then(|i| choices.get(i))
        .copied()
        .unwrap_or("")
}

/// A stored "Match Date" (`YYYYMMDD`, 0 none) as its text, `YYYY-MM-DD`.
#[must_use]
#[allow(clippy::integer_division, reason = "decimal digits")]
pub fn date_text(stored: u32) -> Option<String> {
    (stored != 0).then(|| {
        let (y, md) = (stored / 10_000, stored % 10_000);
        format!("{y:04}-{:02}-{:02}", md / 100, md % 100)
    })
}

/// "Match Date"'s text as stored: `YYYY-MM-DD` (month 1-12, day 1-31) as
/// `YYYYMMDD`; any other text is not stored (it is written only into this
/// session's files).
#[must_use]
pub fn date_value(text: &str) -> Option<u32> {
    let b = text.as_bytes();
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let s = text.get(r)?;
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    if b.len() != 10 || b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return None;
    }
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    #[allow(clippy::arithmetic_side_effects, reason = "four, two and two digits")]
    let stored = y * 10_000 + m * 100 + d;
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y != 0).then_some(stored)
}

/// `SanitiseFilename`'s dropped characters.
const INVALID: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
/// `SanitiseFilename`'s reserved device names (an exact, case-insensitive
/// match gets a `_`).
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
/// `FILETIME` ticks per second.
const TICKS_PER_SECOND: u64 = 10_000_000;
/// Seconds from 1601-01-01 to 1970-01-01.
const FILETIME_TO_UNIX: u64 = 11_644_473_600;
/// Seconds per day.
const SECONDS_PER_DAY: u64 = 86_400;

/// A JSON value (`glz::generic`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A string.
    Str(String),
    /// An array.
    Array(Vec<Json>),
    /// An object, its keys sorted.
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// An object from `pairs`.
    #[must_use]
    pub fn object<const N: usize>(pairs: [(&str, Json); N]) -> Self {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    /// The value, compact.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => out.push_str(&n.to_string()),
            Self::Str(s) => quote(s, out),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    quote(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

/// A JSON string: `"` and `\` escaped, control characters as `\uXXXX`
/// (`\n`, `\t`, `\r`, `\b`, `\f` by name).
fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn int(n: impl Into<i64>) -> Json {
    Json::Int(n.into())
}

fn ids(ids: impl IntoIterator<Item = u32>) -> Json {
    Json::Array(ids.into_iter().map(int).collect())
}

fn by_id<T>(map: &BTreeMap<u32, T>, f: impl Fn(&T) -> Json) -> Json {
    Json::Object(map.iter().map(|(k, v)| (k.to_string(), f(v))).collect())
}

/// `action_to_json`.
fn action(c: &Counts) -> Json {
    Json::object([
        ("started", int(c.started)),
        ("stopped", int(c.stopped)),
        ("interrupted", int(c.interrupted)),
        ("finished", int(c.finished)),
        ("integrity", int(c.integrity())),
    ])
}

/// `shared_stats_to_json`, the keys Eden keeps.
fn shared(s: &SharedStats) -> BTreeMap<String, Json> {
    let pairs = [
        ("kills", int(s.kills)),
        ("deaths", int(s.deaths)),
        ("kdr_str", Json::Str(s.kdr())),
        ("cancelled_count", int(s.cancels)),
        ("interrupted_count", int(s.interrupts)),
        ("knocked_down_count", int(s.knockdowns)),
        ("total_party_crits_dealt", int(s.crits_dealt)),
        ("total_party_crits_received", int(s.crits_received)),
        (
            "total_attacks_dealt_to_other_parties",
            action(&s.attacks_dealt),
        ),
        (
            "total_attacks_received_from_other_parties",
            action(&s.attacks_received),
        ),
        ("total_skills_used", action(&s.skills_used)),
        (
            "total_skills_used_on_other_parties",
            action(&s.skills_dealt),
        ),
        (
            "total_skills_received_from_other_parties",
            action(&s.skills_received),
        ),
        ("total_damage_dealt", int(s.damage_dealt)),
        ("total_damage_received", int(s.damage_received)),
        ("total_healing_dealt", int(s.healing_dealt)),
        ("total_healing_received", int(s.healing_received)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// An agent's `stats`: the shared keys, then its breakdowns.
fn agent_stats(a: &AgentRecord) -> Json {
    let mut stats = shared(&a.stats);
    let d = &a.detail;
    let mut put = |k: &str, v: Json| {
        stats.insert(k.to_owned(), v);
    };
    put("skill_ids_used", ids(d.skills_used.keys().copied()));
    put(
        "skills_used",
        Json::Object(
            d.skills_used
                .iter()
                .map(|(&skill, c)| {
                    let mut one = match action(c) {
                        Json::Object(m) => m,
                        _ => BTreeMap::new(),
                    };
                    one.insert("skill_id".to_owned(), int(skill));
                    (skill.to_string(), Json::Object(one))
                })
                .collect(),
        ),
    );
    put(
        "skills_used_on_agents",
        by_id(&d.skills_used_on, |skills| by_id(skills, action)),
    );
    put(
        "damage_dealt_to_agents",
        by_id(&d.damage_dealt_to, |&n| int(n)),
    );
    put(
        "damage_received_from_agents",
        by_id(&d.damage_received_from, |&n| int(n)),
    );
    put(
        "healing_dealt_to_agents",
        by_id(&d.healing_dealt_to, |&n| int(n)),
    );
    put(
        "healing_received_from_agents",
        by_id(&d.healing_received_from, |&n| int(n)),
    );
    Json::Object(stats)
}

/// A party as the host knows it: its guild (`None` without one) and its
/// members, in the party window's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyInfo {
    /// The party id.
    pub id: u32,
    /// The guild's `(name, tag)` (the team-party table's `430`).
    pub guild: Option<(String, String)>,
    /// The members' agent ids (`agent_ids`).
    pub members: Vec<u32>,
}

/// An agent as the host knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentInfo {
    /// The agent id.
    pub id: u32,
    /// Its decoded name (`RawName`), once known.
    pub name: Option<String>,
    /// Its `(primary, secondary)` professions, once known.
    pub professions: Option<(u32, u32)>,
}

/// The match's inputs besides the module's data.
#[derive(Clone, Copy, Debug)]
pub struct Match<'a> {
    /// The parties, by id.
    pub parties: &'a [PartyInfo],
    /// The agents the host can name.
    pub agents: &'a [AgentInfo],
    /// The map (`map_id`), if known.
    pub map_id: Option<u32>,
    /// The skills' decoded names, where known.
    pub skill_names: &'a BTreeMap<u32, String>,
    /// `Settings::match_type` ([`MATCH_TYPES`], `""` none).
    pub match_type: &'a str,
    /// `Settings::match_date` (`LoadSettings`: today, `YYYY-MM-DD`).
    pub match_date: &'a str,
    /// `Settings::mat_round` ([`MAT_ROUNDS`], `""` none).
    pub mat_round: &'a str,
    /// `exported_at_local` ([`stamp`]).
    pub exported_at_local: &'a str,
    /// `Settings::trim_hench_names`
    /// (`EdenPref::ObserverTrimHench`).
    pub trim_hench_names: bool,
}

/// The file: its JSON text and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    /// The document, compact.
    pub json: String,
    /// The file's name ([`file_name`]).
    pub file_name: String,
}

/// `TextUtils::SanitizePlayerName` on text.
fn sanitized(name: &str) -> String {
    let units: Vec<u16> = name.encode_utf16().collect();
    String::from_utf16_lossy(&super::attention::sanitize_name(&units))
}

/// `ObservableAgent::DisplayName` (`ObserverModule.cpp` 2313-2342): with
/// `trim_hench_names`, the first `[`..`]` span cut (a henchman's
/// "\[Henchman\]"); then the outer spaces trimmed. The export and the
/// observer windows show it.
#[must_use]
pub fn display_name(name: &str, trim_hench_names: bool) -> String {
    let mut name = name.to_owned();
    if trim_hench_names
        && let (Some(begin), Some(end)) = (name.find('['), name.find(']'))
        && begin <= end
    {
        name.replace_range(begin..=end, "");
    }
    name.trim_matches(' ').to_owned()
}

/// `ToJSON_V_1_0` + `ExportToJSON` (`Version::V_1_0`).
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "`ToJSON_V_1_0`: one JSON field per line, in GWToolbox's order"
)]
pub fn export_v1(stats: &ObserverStats, m: &Match<'_>) -> Export {
    let info = |agent: u32| m.agents.iter().find(|a| a.id == agent);
    let raw = |agent: u32| info(agent).and_then(|a| a.name.clone()).unwrap_or_default();
    let party_info = |party: u32| m.parties.iter().find(|p| p.id == party);
    // `(name, display_name)`: the guild's name and `name [tag]`, else the
    // first member's sanitized name + "'s team" for both, else empty.
    let party_names = |party: u32| -> (String, String) {
        let p = party_info(party);
        if let Some((name, tag)) = p.and_then(|p| p.guild.clone()) {
            let display = format!("{name} [{tag}]");
            return (name, display);
        }
        match p.and_then(|p| p.members.first()) {
            Some(&first) => {
                let team = format!("{}'s team", sanitized(&raw(first)));
                (team.clone(), team)
            }
            None => (String::new(), String::new()),
        }
    };

    let party_ids: Vec<u32> = stats.parties().map(|(id, _)| id).collect();
    let mut parties = BTreeMap::new();
    let mut names = Vec::new();
    for (id, s) in stats.parties() {
        let (name, display_name) = party_names(id);
        names.push(display_name.clone());
        let members = party_info(id).map_or_default(|p| p.members.clone());
        let mut party = BTreeMap::new();
        party.insert("party_id".to_owned(), int(id));
        party.insert("name".to_owned(), Json::Str(name));
        party.insert("display_name".to_owned(), Json::Str(display_name));
        party.insert("is_defeated".to_owned(), Json::Bool(stats.is_defeated(id)));
        party.insert("agent_ids".to_owned(), ids(members));
        party.insert("stats".to_owned(), Json::Object(shared(s)));
        parties.insert(id.to_string(), Json::Object(party));
    }

    let agent_ids: Vec<u32> = stats.agents().map(|(id, _)| id).collect();
    let mut agents = BTreeMap::new();
    let mut skills_seen = std::collections::BTreeSet::new();
    for (id, a) in stats.agents() {
        skills_seen.extend(a.detail.skills_used.keys().copied());
        let raw_name = raw(id);
        let mut agent = BTreeMap::new();
        agent.insert("agent_id".to_owned(), int(id));
        agent.insert(
            "display_name".to_owned(),
            Json::Str(display_name(&raw_name, m.trim_hench_names)),
        );
        agent.insert("sanitized_name".to_owned(), Json::Str(sanitized(&raw_name)));
        agent.insert(
            "debug_name".to_owned(),
            Json::Str(format!("({id}) \"{raw_name}\"")),
        );
        agent.insert("raw_name".to_owned(), Json::Str(raw_name));
        let party = a.party.unwrap_or(0);
        agent.insert("party_id".to_owned(), int(party));
        let index = party_info(party)
            .and_then(|p| p.members.iter().position(|&m| m == id))
            .unwrap_or(0);
        agent.insert(
            "party_index".to_owned(),
            int(i64::try_from(index).unwrap_or(0)),
        );
        if let Some((primary, secondary)) = info(id).and_then(|i| i.professions) {
            agent.insert("primary".to_owned(), int(primary));
            agent.insert("secondary".to_owned(), int(secondary));
        }
        agent.insert("stats".to_owned(), agent_stats(a));
        agents.insert(id.to_string(), Json::Object(agent));
    }

    let mut skills = BTreeMap::new();
    for &skill in &skills_seen {
        let mut one = BTreeMap::new();
        one.insert("skill_id".to_owned(), int(skill));
        if let Some(name) = m.skill_names.get(&skill) {
            one.insert("name".to_owned(), Json::Str(name.clone()));
        }
        skills.insert(skill.to_string(), Json::Object(one));
    }

    let name = names.join(" vs ");
    let file_name = file_name(&name);
    let map = m
        .map_id
        .map_or(Json::Null, |id| Json::object([("map_id", int(id))]));
    let doc = Json::object([
        ("match_type", Json::Str(m.match_type.to_owned())),
        ("match_date", Json::Str(m.match_date.to_owned())),
        ("mat_round", Json::Str(m.mat_round.to_owned())),
        ("map", map),
        (
            "skills",
            Json::object([
                ("ids", ids(skills_seen.iter().copied())),
                ("by_id", Json::Object(skills)),
            ]),
        ),
        (
            "parties",
            Json::object([("ids", ids(party_ids)), ("by_id", Json::Object(parties))]),
        ),
        (
            "agents",
            Json::object([("ids", ids(agent_ids)), ("by_id", Json::Object(agents))]),
        ),
        ("name", Json::Str(name)),
        ("verson", Json::Str(VERSION.to_owned())),
        (
            "exported_at_local",
            Json::Str(m.exported_at_local.to_owned()),
        ),
        ("filename", Json::Str(file_name.clone())),
    ]);
    Export {
        json: doc.text(),
        file_name,
    }
}

/// `ExportToJSON`'s file name for `name`: `"` removed, spaces as `_`,
/// `SanitiseFilename`, then [`EXTENSION`].
#[must_use]
pub fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|&c| c != '"')
        .map(|c| if c == ' ' { '_' } else { c })
        .collect();
    format!("{}{EXTENSION}", sanitise_filename(&name))
}

/// `TextUtils::SanitiseFilename` (`TextUtils.cpp` 417–439): the invalid
/// characters and control characters dropped, a reserved device name
/// suffixed with `_`, trailing spaces and dots trimmed.
#[must_use]
pub fn sanitise_filename(s: &str) -> String {
    let mut out: String = s
        .chars()
        .filter(|&c| !INVALID.contains(&c) && u32::from(c) > 0x1f)
        .collect();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&out)) {
        out.push('_');
    }
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    out
}

/// `(exported_at_local, match_date)` for a local `FILETIME`:
/// `YYYY-MM-DDTHH-MM-SS` and `YYYY-MM-DD` (`GetLocalTime`).
#[must_use]
pub fn stamp(local_filetime: u64) -> (String, String) {
    let unix = local_filetime
        .checked_div(TICKS_PER_SECOND)
        .unwrap_or(0)
        .saturating_sub(FILETIME_TO_UNIX);
    let days = i64::try_from(unix.checked_div(SECONDS_PER_DAY).unwrap_or(0)).unwrap_or(0);
    let (y, mo, d) = crate::daily_quests::civil(days);
    let (h, mi, se) = super::clock::time_of_day(local_filetime);
    let date = format!("{y:04}-{mo:02}-{d:02}");
    (format!("{date}T{h:02}-{mi:02}-{se:02}"), date)
}

#[cfg(test)]
mod tests;
