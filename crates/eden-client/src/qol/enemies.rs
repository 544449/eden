//! GWToolbox's Enemy Window (`Windows/EnemyWindow.cpp`): the living enemies
//! near the observed agent, nearest first, each with its health, what it
//! last cast and when, its regeneration pips and its enchanted / hexed /
//! conditioned marks.
//!
//! | here | `EnemyWindow.cpp` (`origin/dev`) |
//! |---|---|
//! | [`EnemyTracker::update`] | `Draw` 222–262: an outpost clears; every living enemy at or under the health threshold is kept, its cast stamped, its squared distance taken; the rest go; sorted by distance |
//! | [`EnemyTracker::rows`] | `DrawEnemies` 111–113: a row past `range²` is skipped |
//! | [`name_line`] | `WriteEnemyName` 63–75 |
//! | [`regen_pips`] | `GetHealthRegenPips` 87–96 and the column's `0 < pips < 11` (198–201) |
//! | [`since_text`] | the last-cast column (203–212): `m:ss`, `-` before a cast |
//! | [`status`] | `DrawStatusTriangle` calls (178–191) |
//! | [`bar_colour`] | the progress bar's colour (146–152): casting or not |
//!
//! Nothing here sends: the window's row click selects its agent through the
//! name tags' path (`ChangeTarget`).
//!
//! Source: behaviour transcribed from GWToolbox++ `EnemyWindow.cpp` /
//! `EnemyWindow.h` (`origin/dev` `090f4ef59`). The status bits are the
//! client's. [`RANGE_DEFAULT`] (Spellcast 1248) is GWCA's.

/// `Settings::range`'s default, `GW::Constants::Range::Spellcast`.
pub const RANGE_DEFAULT: u32 = 1248;
/// The range's drag bound (`DragFloat("Range", …, 0, 5000.f)`).
pub const RANGE_MAX: u32 = 5000;
/// `Settings::enemies_threshhold`'s default as a percent: every health
/// shows (`EdenPref::EnemyHpPercent`).
pub const HP_PERCENT_DEFAULT: u32 = 100;
/// The threshold's drag bound (`DragFloat("Percent", …, 0, 1.f)`).
pub const HP_PERCENT_MAX: u32 = 100;
/// `Settings::last_skill_threshold`'s default, milliseconds: the skill's
/// name stays on the line this long after its cast
/// (`EdenPref::EnemyLastSkillMs`).
pub const LAST_SKILL_MS_DEFAULT: u32 = 3000;
/// Its drag bound (`DragFloat("Milliseconds", …, 0, 60000.f)`).
pub const LAST_SKILL_MS_MAX: u32 = 60_000;
/// The regeneration column's most pips (`pips < 11`).
pub const MAX_PIPS: u32 = 10;
/// One pip is two health per second (`GetHealthRegenPips`).
pub const HEALTH_PER_PIP: f32 = 2.0;
/// The status word's bits the marks read.
pub mod status {
    /// Conditioned.
    pub const CONDITIONED: u32 = 0x0002;
    /// Enchanted.
    pub const ENCHANTED: u32 = 0x0080;
    /// Hexed.
    pub const HEXED: u32 = 0x0800;
}
/// `WriteEnemyName`'s text colour, `IM_COL32(253, 255, 255, 255)`.
pub const NAME_COLOUR: [u8; 4] = [253, 255, 255, 255];
/// The bar while casting, `ImVec4(0.165, 0.196, 0.294, 1)`.
pub const BAR_CASTING: [u8; 4] = [42, 50, 75, 255];
/// The bar otherwise, `ImVec4(0.6117647, 0, 0, 1)`.
pub const BAR_IDLE: [u8; 4] = [156, 0, 0, 255];

/// The window's switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnemyPrefs {
    /// The window is shown (`visible`).
    pub shown: bool,
    /// `show_enemy_level`.
    pub level: bool,
    /// `show_enemy_last_skill`.
    pub last_skill: bool,
    /// `range`, game units.
    pub range: u32,
    /// `enemies_threshhold`, percent.
    pub hp_percent: u32,
    /// `last_skill_threshold`, milliseconds.
    pub last_skill_ms: u32,
}

impl Default for EnemyPrefs {
    fn default() -> Self {
        Self {
            shown: false,
            level: true,
            last_skill: true,
            range: RANGE_DEFAULT,
            hp_percent: HP_PERCENT_DEFAULT,
            last_skill_ms: LAST_SKILL_MS_DEFAULT,
        }
    }
}

impl EnemyPrefs {
    /// `enemies_threshhold` as the health fraction.
    #[must_use]
    pub fn hp_threshold(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "a percent")]
        let p = self.hp_percent.min(HP_PERCENT_MAX) as f32;
        p / 100.0
    }
}

/// One agent as this frame sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// The agent.
    pub agent: u32,
    /// `allegiance == Enemy`.
    pub enemy: bool,
    /// `GetIsAlive`.
    pub alive: bool,
    /// `hp`, a fraction.
    pub hp: f32,
    /// The skill it is casting (`living->skill`), if any.
    pub casting: Option<u32>,
    /// Its squared distance from the observed agent.
    pub distance_sq: f32,
}

/// One tracked enemy (`EnemyInfo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracked {
    /// The agent.
    pub agent: u32,
    /// When it last cast, milliseconds on the caller's clock.
    pub last_cast: Option<u64>,
    /// What it last cast.
    pub last_skill: Option<u32>,
    /// Its squared distance.
    pub distance_sq: f32,
}

/// `EnemyWindow`'s `enemies`, kept across frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnemyTracker {
    enemies: Vec<Tracked>,
}

impl EnemyTracker {
    /// `ClearEnemies` (a map change).
    pub fn clear(&mut self) {
        self.enemies.clear();
    }

    /// `Draw` 222–262 at `now_ms`: in an outpost the list is cleared first;
    /// `seen` (`None`: no observed agent) is then walked, the living enemies
    /// at or under `hp_threshold` ([`EnemyPrefs::hp_threshold`]) kept, a
    /// caster stamped; those not seen go; nearest first (a stable sort, as
    /// `std::ranges::sort` on equal keys is not, **OURS**).
    pub fn update(&mut self, now_ms: u64, outpost: bool, seen: Option<&[Seen]>, hp_threshold: f32) {
        if outpost {
            self.clear();
        }
        let Some(seen) = seen else {
            return;
        };
        let mut all = Vec::new();
        for s in seen {
            if !s.enemy || !s.alive || s.hp > hp_threshold {
                continue;
            }
            all.push(s.agent);
            if !self.enemies.iter().any(|e| e.agent == s.agent) {
                self.enemies.push(Tracked {
                    agent: s.agent,
                    last_cast: None,
                    last_skill: None,
                    distance_sq: f32::MAX,
                });
            }
            if let Some(e) = self.enemies.iter_mut().find(|e| e.agent == s.agent) {
                if let Some(skill) = s.casting {
                    e.last_cast = Some(now_ms);
                    e.last_skill = Some(skill);
                }
                e.distance_sq = s.distance_sq;
            }
        }
        self.enemies.retain(|e| all.contains(&e.agent));
        self.enemies
            .sort_by(|a, b| a.distance_sq.total_cmp(&b.distance_sq));
    }

    /// The rows `DrawEnemies` draws: within `range` (`distance >
    /// range * range` skipped), nearest first.
    pub fn rows(&self, range: u32) -> impl Iterator<Item = &Tracked> {
        #[allow(clippy::cast_precision_loss, reason = "a range in game units")]
        let range = range as f32;
        self.enemies
            .iter()
            .filter(move |e| e.distance_sq <= range * range)
    }
}

/// `WriteEnemyName`'s pieces: whether the level leads and whether the last
/// skill trails (`show_enemy_last_skill`, cast under `last_skill_threshold`
/// ago).
#[must_use]
pub fn name_line(prefs: &EnemyPrefs, e: &Tracked, now_ms: u64) -> (bool, Option<u32>) {
    let within = u64::from(prefs.last_skill_ms);
    let skill = e
        .last_skill
        .zip(e.last_cast)
        .filter(|&(_, at)| prefs.last_skill && now_ms.saturating_sub(at) < within)
        .map(|(skill, _)| skill);
    (prefs.level, skill)
}

/// `GetHealthRegenPips`, kept only as the column draws it: `max × rate`
/// health per second over [`HEALTH_PER_PIP`], rounded up, shown when
/// `0 < pips <= MAX_PIPS`.
#[must_use]
pub fn regen_pips(max_hp: u32, rate: f32) -> Option<u32> {
    if max_hp == 0 || rate == 0.0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "health points")]
    let per_second = max_hp as f32 * rate;
    let pips = (per_second / HEALTH_PER_PIP).ceil();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a pip count, checked to 1..=10 first"
    )]
    let shown = (pips >= 1.0 && pips <= MAX_PIPS as f32).then_some(pips as u32);
    shown
}

/// The pips' text, `>` each.
#[must_use]
pub fn pips_text(pips: u32) -> String {
    ">".repeat(usize::try_from(pips).unwrap_or(0))
}

/// The last-cast column: `m:ss` since the cast, `-` before one.
#[must_use]
pub fn since_text(e: &Tracked, now_ms: u64) -> String {
    match e.last_cast {
        Some(at) => {
            let seconds = now_ms.saturating_sub(at).checked_div(1000).unwrap_or(0);
            let minutes = seconds.checked_div(60).unwrap_or(0);
            format!("{minutes}:{:02}", seconds.checked_rem(60).unwrap_or(0))
        }
        None => "-".to_owned(),
    }
}

/// The health bar's colour.
#[must_use]
pub const fn bar_colour(casting: bool) -> [u8; 4] {
    if casting { BAR_CASTING } else { BAR_IDLE }
}
