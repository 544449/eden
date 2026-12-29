//! GWToolbox's saved team builds (`Windows/BuildsWindow.cpp`,
//! `Windows/HeroBuildsWindow.cpp`, `Utils/TeamBuild.{h,cpp}`): the two build
//! files, what a build row shows, whether it may load, and its chat code.
//!
//! **The files** are GWToolbox's own (`BuildsWindow.h` `BuildsFile`,
//! `HeroBuildsWindow.h` `HeroBuildsFile`, glaze JSON, unknown keys ignored):
//! - `builds.json`: `teambuilds[] {name, ui_id, show_numbers, builds[]
//!   {name, code, pcons[]}}` and `preferred_skill_orders[]` ([`save`]);
//!   `LoadFromJson` 403–425 reads each as a player-builds team
//!   (`has_hero_slots = false`).
//! - `herobuilds.json`: `teambuilds[] {name, ui_id, mode, group, builds[]
//!   {name, code, hero_id, show_panel, behavior, disabled_skills}}` (and
//!   `groups[]`); `builds[0]` is the player, the rest heroes
//!   (`TeamBuild.h`, `has_hero_slots`).
//!
//! A team's file entry with a field missing takes glaze's default for it
//! (the struct's initialiser: `show_numbers` **true** in `builds.json`,
//! `behavior` 1). Eden **reads** the files from its own data folder; it
//! **writes** them there in GWToolbox's format
//! ([`save`]), never into GWToolbox's folder. The editors are not ported:
//! the one thing Eden changes is `builds.json`'s `preferred_skill_orders`
//! (the Options list, `eden-cli` `hud/builds.rs`).
//!
//! **Rules ported**:
//! - [`Build::chat_code`]: `Build::GetChatBuildCode` (`TeamBuild.cpp`
//!   355–370): `[name;code]` cut to 120 characters, the bare name without a
//!   code.
//! - [`can_load`]: `DrawPlayerBuildsContent` 677–688: a player build loads
//!   when its decoded primary is the player's (none: never); a hero build
//!   when its hero is the player's (Eden: already in the party).
//! - [`Build::is_loadable`]: `Build::Load` 401–405 (a code, or a hero).
//!
//! **OURS**: the fallback display name (`GetFallbackBuildName`, the elite
//! skill's name) and a hero build's `" (hero name)"` suffix are the host's
//! (they need the client's strings); the cut counts characters (GWToolbox's
//! `substr` counts UTF-8 bytes).
//!
//! Source: file schema and rules transcribed from GWToolbox++ (`origin/dev`
//! `090f4ef59`).

pub mod json;
// The files written in GWToolbox's format.
pub mod save;
// The Hero Builds editor's hero order.
pub mod heroes;
// The hero team editor's model.
pub mod edit;
// GWToolbox's `[TB;code]` team code.
pub mod team_code;

/// `BuildsWindow::LoadSettings` 488–491 (`order_by_name`): the
/// teams sorted by name, case-insensitive (`_stricmp`), a tie keeping the
/// file's order.
pub fn order_by_name(teams: &mut [TeamBuild]) {
    teams.sort_by_cached_key(|t| t.name.to_lowercase());
}

/// `HeroBuildsWindow::Draw` 322–330 (`filter_by_profession`):
/// with the filter on and the player's primary known (`player_primary`, 0
/// none), a team whose first build decodes to another primary
/// (`first_decoded`) is left out; one whose first build has no code or does
/// not decode stays.
#[must_use]
pub fn shown_by_profession(filter: bool, first_decoded: Option<u32>, player_primary: u32) -> bool {
    !filter || player_primary == 0 || first_decoded.is_none_or(|p| p == player_primary)
}

#[cfg(test)]
mod tests;

use json::Value;

/// `GetChatBuildCode`'s `kMaxLen`: the client's chat line limit.
pub const CHAT_MAX: usize = 120;
/// `GW::Constants::HeroID::NoHero`.
pub const NO_HERO: u32 = 0;
/// `Build::behavior`'s default (`HeroBehavior::Guard`).
pub const DEFAULT_BEHAVIOR: u32 = 1;
/// The most teams and builds per team kept from a file (OURS bounds).
pub const MAX_TEAMS: usize = 1024;
/// See [`MAX_TEAMS`].
pub const MAX_BUILDS: usize = 64;

/// One build (`struct Build`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Build {
    /// Its name (the player's text).
    pub name: String,
    /// Its skill template code.
    pub code: String,
    /// `HeroID` (`EHero`); [`NO_HERO`] for a player build.
    pub hero: u32,
    /// `show_panel`.
    pub show_panel: bool,
    /// `behavior` (`HeroBehavior`).
    pub behavior: u32,
    /// `disabled_skills`: one bit per bar slot.
    pub disabled_skills: u8,
    /// `pcons` (the Pcons window's `ini` names).
    pub pcons: Vec<String>,
}

impl Build {
    /// `IsPlayerBuild`.
    #[must_use]
    pub const fn is_player(&self) -> bool {
        self.hero == NO_HERO
    }

    /// `Build::Load`'s guard: a code, or a hero to add.
    #[must_use]
    pub fn is_loadable(&self) -> bool {
        !self.code.is_empty() || !self.is_player()
    }

    /// `LoadPcons` (`TeamBuild.cpp` 110–145,
    /// `e5189c58c`): the Pcons window's enabled set after a player build
    /// loads: exactly the build's pcons (each other pcon off); `None` when
    /// the build names none. Assumed: every pcon counts as visible (Eden hides
    /// none from the window), and a name Eden does not know is left out.
    #[must_use]
    pub fn pcons_mask(&self) -> Option<u32> {
        if self.pcons.is_empty() {
            return None;
        }
        Some(
            self.pcons
                .iter()
                .filter_map(|key| crate::pcons::Pcon::from_key(key))
                .fold(0, |mask, p| mask | p.bit()),
        )
    }

    /// `SendPcons` (`BuildsWindow.cpp` 169–193): the
    /// second line after the build's, `"[Pcons] "` and the build's pcons'
    /// abbreviations (English, GWToolbox's `abbrev`) comma-joined in the
    /// Pcons window's `order`; `None` when it names none Eden knows.
    #[must_use]
    pub fn pcons_line(&self, order: &[crate::pcons::Pcon]) -> Option<String> {
        let names: Vec<String> = order
            .iter()
            .filter(|p| self.pcons.iter().any(|k| k == p.key()))
            .map(|p| {
                crate::eden_text::resolve(p.label(), None, crate::ui_strings::Language::ENGLISH)
            })
            .collect();
        (!names.is_empty()).then(|| format!("[Pcons] {}", names.join(", ")))
    }

    /// `Build::GetChatBuildCode` with `display` (`DisplayName`): the
    /// display cut to 120 without a code, else `[display;code]` with the
    /// display cut so the line stays within 120.
    #[must_use]
    pub fn chat_code(&self, display: &str) -> String {
        /// `'['`, `';'`, `']'`.
        const OVERHEAD: usize = 3;
        let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        if self.code.is_empty() {
            return cut(display, CHAT_MAX);
        }
        let code_len = self.code.chars().count();
        let room = CHAT_MAX.saturating_sub(code_len.saturating_add(OVERHEAD));
        format!("[{};{}]", cut(display, room), self.code)
    }
}

/// One team build (`struct TeamBuild`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamBuild {
    /// Its name.
    pub name: String,
    /// `ui_id`.
    pub ui_id: String,
    /// `show_numbers` (player builds).
    pub show_numbers: bool,
    /// `mode`: 0 keep, 1 normal, 2 hard (hero builds).
    pub mode: u32,
    /// `group` (hero builds).
    pub group: String,
    /// `has_hero_slots`: `builds[0]` is the player, the rest heroes.
    pub hero_slots: bool,
    /// Its builds.
    pub builds: Vec<Build>,
}

/// `BuildSkillTemplateString(tbuild, idx)`
/// (`BuildsWindow.cpp` 145–166): `[team n;code]` without a name, the name
/// without a code, `[n - name;code]` with `show_numbers`, else
/// `[name;code]`; `None` with neither.
#[must_use]
pub fn template_string(team: &TeamBuild, idx: usize) -> Option<String> {
    let b = team.builds.get(idx)?;
    let n = idx.saturating_add(1);
    match (b.name.is_empty(), b.code.is_empty()) {
        (true, true) => None,
        (true, false) => Some(format!("[{} {n};{}]", team.name, b.code)),
        (false, true) => Some(b.name.clone()),
        (false, false) if team.show_numbers => Some(format!("[{n} - {};{}]", b.name, b.code)),
        (false, false) => Some(format!("[{};{}]", b.name, b.code)),
    }
}

/// `Send(tbuild)` (`BuildsWindow.cpp` 251–256), a
/// team row's Send: the team's name (when it has one), then each build's
/// [`template_string`] and, with `auto_send_pcons`, its pcons line
/// ([`Build::pcons_line`] in `order`), in the order they go to team chat.
#[must_use]
pub fn team_lines(team: &TeamBuild, pcons: bool, order: &[crate::pcons::Pcon]) -> Vec<String> {
    let mut out = Vec::new();
    if !team.name.is_empty() {
        out.push(team.name.clone());
    }
    for (i, b) in team.builds.iter().enumerate() {
        let Some(line) = template_string(team, i) else {
            continue;
        };
        out.push(line);
        if pcons && let Some(p) = b.pcons_line(order) {
            out.push(p);
        }
    }
    out
}

/// Why a build file gave no teams.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BuildsError {
    /// Not JSON.
    #[error("not JSON: {0}")]
    Json(#[from] json::JsonError),
    /// JSON, but not an object.
    #[error("not a build file")]
    NotAnObject,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn number(v: &Value, key: &str, default: u32) -> u32 {
    v.get(key).and_then(Value::as_u32).unwrap_or(default)
}

fn flag(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn teams(text_in: &str, team: impl Fn(&Value) -> TeamBuild) -> Result<Vec<TeamBuild>, BuildsError> {
    let root = json::parse(text_in)?;
    if !matches!(root, Value::Object(_)) {
        return Err(BuildsError::NotAnObject);
    }
    Ok(root
        .get("teambuilds")
        .map_or_default(Value::items)
        .iter()
        .take(MAX_TEAMS)
        .map(team)
        .collect())
}

/// `BuildsWindow::LoadFromJson`: `builds.json`'s team builds.
///
/// # Errors
///
/// [`BuildsError`]: not JSON, or not an object.
pub fn parse_builds(file: &str) -> Result<Vec<TeamBuild>, BuildsError> {
    teams(file, |t| TeamBuild {
        name: text(t, "name"),
        ui_id: text(t, "ui_id"),
        show_numbers: flag(t, "show_numbers", true),
        hero_slots: false,
        builds: t
            .get("builds")
            .map_or_default(Value::items)
            .iter()
            .take(MAX_BUILDS)
            .map(|b| Build {
                name: text(b, "name"),
                code: text(b, "code"),
                behavior: DEFAULT_BEHAVIOR,
                pcons: b
                    .get("pcons")
                    .map_or_default(Value::items)
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                ..Build::default()
            })
            .collect(),
        ..TeamBuild::default()
    })
}

/// `HeroBuildsWindow::LoadFromFile`: `herobuilds.json`'s team builds.
///
/// # Errors
///
/// [`BuildsError`]: not JSON, or not an object.
pub fn parse_hero_builds(file: &str) -> Result<Vec<TeamBuild>, BuildsError> {
    teams(file, |t| TeamBuild {
        name: text(t, "name"),
        ui_id: text(t, "ui_id"),
        mode: number(t, "mode", 0),
        group: text(t, "group"),
        hero_slots: true,
        builds: t
            .get("builds")
            .map_or_default(Value::items)
            .iter()
            .take(MAX_BUILDS)
            .map(|b| Build {
                name: text(b, "name"),
                code: text(b, "code"),
                hero: number(b, "hero_id", NO_HERO),
                show_panel: flag(b, "show_panel", false),
                behavior: number(b, "behavior", DEFAULT_BEHAVIOR),
                disabled_skills: u8::try_from(number(b, "disabled_skills", 0)).unwrap_or(0),
                pcons: Vec::new(),
            })
            .collect(),
        ..TeamBuild::default()
    })
}

/// Who a build would load onto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadTarget {
    /// The controlled character.
    Player,
    /// A hero of mine already in the party: its agent.
    Hero(u32),
}

/// `DrawPlayerBuildsContent`'s `can_load`: a player build whose decoded
/// primary (`decoded`, `None`: the code does not decode) is
/// `player_primary` (0: none, never); a hero build whose hero is one of
/// mine in the party (`hero_agent`: its agent). **OURS**: GWToolbox adds
/// an unlocked hero that is not in the party (`IsHeroUnlocked`, then
/// `AddHero`); Eden loads only onto a hero already there.
#[must_use]
pub fn can_load(
    build: &Build,
    decoded: Option<u32>,
    player_primary: u32,
    hero_agent: Option<u32>,
) -> Option<LoadTarget> {
    decoded?;
    if build.is_player() {
        (player_primary != 0 && decoded == Some(player_primary)).then_some(LoadTarget::Player)
    } else {
        hero_agent.map(LoadTarget::Hero)
    }
}
