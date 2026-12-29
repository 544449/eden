//! GWToolbox's Observer Player and Observer Target windows
//! (`Windows/ObserverPlayerWindow.cpp`, `ObserverTargetWindow.cpp`, `origin/dev`
//! `090f4ef59`) on the Observer Module's data
//! (`eden_client::qol::observer_stats`), each hidden by default
//! (`ToolboxUIElement::visible`; `EdenObserverPlayerWindow`,
//! `EdenObserverTargetWindow`), its close box turning its switch off.
//!
//! | here | GWToolbox |
//! |---|---|
//! | `player_ids` | `ObserverPlayerWindow::GetTracking` / `GetComparison` (36–79): the observed agent and the target while the module is active, else the last ones |
//! | `target_ids` |`ObserverTargetWindow::Prepare` (8–41): the target and the observed agent swapped; the same agent → none (the Player window's case) |
//! | `rows` | `ObserverPlayerWindow::Draw` (187–405) with the `Settings` defaults (`ObserverPlayerWindow.h` 39–51): the name, HP, the damage and healing summary, the Allies (healing) and Opponents (damage) tables, the skills used (`DrawHeaders` / `DrawAction` / `DrawSkills` 82–183: C, I, F, damage; attempts and integrity off), then the skills used on the compared agent and "Stats with" it |
//!
//! The words are GWToolbox's own (English, as its window); the titles are
//! the Options rows' texts.
//!
//! One text line per row in Eden's list window, the two numeric columns on the
//! right (the tables' second and third columns, a skill's damage); no settings
//! for the columns (GWToolbox's defaults); an agent without a name shows "Agent
//! `<id>`", a skill without the skill table "Skill `<id>`"; the words are in
//! the UI's language (GWToolbox's are English). **Not built:** the energy line
//! (GWToolbox caches the observed agent's energy from its living record; Eden
//! keeps no other agent's energy).
//!
//! Source: GWToolbox++
//! `ObserverPlayerWindow.{h,cpp}`, `ObserverTargetWindow.{h,cpp}` (`origin/dev`
//! `090f4ef59`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use eden_client::eden_text::{EdenText, resolve, resolve_args};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::observer_stats::{AgentRecord, Counts, DEFAULT_MAX_HP, ObserverStats};
use eden_client::skill::SkillId;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::Tree;
use eden_ui::game::list_window::{ListRow, ListWindow, Piece};

use crate::world_ui::WorldUi;

/// Which window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `ObserverPlayerWindow`.
    Player,
    /// `ObserverTargetWindow`.
    Target,
}

impl Kind {
    const fn pref(self) -> EdenPref {
        match self {
            Self::Player => EdenPref::ObserverPlayerWindow,
            Self::Target => EdenPref::ObserverTargetWindow,
        }
    }

    const fn title(self) -> EdenText {
        match self {
            Self::Player => EdenText::OptionsObserverPlayerWindow,
            Self::Target => EdenText::OptionsObserverTargetWindow,
        }
    }

    const fn frame_name(self) -> &'static str {
        match self {
            Self::Player => "QolObserverPlayer",
            Self::Target => "QolObserverTarget",
        }
    }

    /// Its saved place and size.
    const fn key(self) -> eden_ui::game::WindowKey {
        use eden_ui::game::toolbox::key;
        match self {
            Self::Player => key::OBSERVER_PLAYER,
            Self::Target => key::OBSERVER_TARGET,
        }
    }
}

impl WorldUi {
    /// Each frame: the agents each window follows, then each window open
    /// (by its switch) with its rows, or closed.
    pub(super) fn qol_observer_windows(&mut self, tree: &mut Tree) {
        let active = self.qol_observer_active();
        // `GetObservingAgent()`: the observer camera's agent, else the
        // controlled one; `GetTarget()`: the manual target.
        let observing = if self.hud.observer() {
            self.hud.observer_follow().map(|(a, _)| a)
        } else {
            self.party_host.controlled()
        };
        let target = self.party_host.selected();
        let w = &mut self.hud.qol_observer.windows;
        w.player.ids = player_ids(active, observing, target, w.player.ids);
        w.target.ids = target_ids(active, observing, target, w.target.ids);
        for kind in [Kind::Player, Kind::Target] {
            self.qol_observer_window(tree, kind);
        }
    }

    fn qol_observer_window(&mut self, tree: &mut Tree, kind: Kind) {
        let on = self.options.prefs().get(PrefId::Eden(kind.pref())) != 0;
        if !on {
            if let Some(w) = self.hud.qol_observer.windows.get(kind).window.take() {
                w.close(tree);
            }
            return;
        }
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        if self.hud.qol_observer.windows.get(kind).window.is_none() {
            let title = resolve(kind.title(), None, language);
            self.hud.qol_observer.windows.get(kind).window = Some(ListWindow::open(
                tree,
                &title,
                kind.frame_name(),
                kind.key(),
            ));
        }
        let [tracking, compared] = self.hud.qol_observer.windows.get(kind).ids;
        let data = self.skill_host.data();
        let party = &self.party_host;
        let names = &self.hud.qol_observer.names;
        // `DisplayName`: trimmed once landed with "Trim henchman names" on.
        let agent = |a: u32| match names.get(&a) {
            Some(n) => Piece::Plain(n.clone()),
            None => party
                .name_of(a)
                .map_or_else(|| unnamed_agent(a, language), Piece::Key),
        };
        let skill = |s: u32| {
            data.as_ref().and_then(|d| d.get(SkillId(s))).map_or_else(
                || unnamed_skill(s, language),
                |r| Piece::Key(StringKey::Id(r.name_id)),
            )
        };
        let health = |a: u32| party.stats().get(a).map(|h| (h.fraction(), h.max));
        let look = Lookup {
            agent: &agent,
            skill: &skill,
            health: &health,
            language,
        };
        // The Player window's Options rows. The Target
        // window keeps GWToolbox's defaults (its own `Settings` instance
        // under its own name; no rows for it).
        let set = match kind {
            Kind::Player => {
                PlayerSettings::from_prefs(|p| self.options.prefs().get(PrefId::Eden(p)))
            }
            Kind::Target => PlayerSettings::default(),
        };
        let rows = rows(&self.hud.qol_observer.stats, tracking, compared, &look, set);
        let closed = self
            .hud
            .qol_observer
            .windows
            .get(kind)
            .window
            .as_mut()
            .is_some_and(|w| {
                w.set(tree, rows);
                w.take_closed(tree)
            });
        if closed {
            self.options.set_pref(PrefId::Eden(kind.pref()), 0);
        }
    }
}

/// A heading row's colour (the list's name colour).
pub(super) const HEADING: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];
/// A plain row's colour.
const TEXT: [u8; 4] = [0xff; 4];
/// The shot page's window size (every row and number shows).
const SHOT_SIZE: [f32; 2] = [400.0, 680.0];

/// One window and the agents it last showed (`previously_tracked_agent_id`,
/// `previously_compared_agent_id`).
#[derive(Debug, Default)]
pub(super) struct ObserverWindow {
    pub(super) window: Option<ListWindow>,
    pub(super) ids: [Option<u32>; 2],
}

/// The Player and Target windows.
#[derive(Debug, Default)]
pub(super) struct ObserverWindows {
    pub(super) player: ObserverWindow,
    pub(super) target: ObserverWindow,
}

impl ObserverWindows {
    const fn get(&mut self, kind: Kind) -> &mut ObserverWindow {
        match kind {
            Kind::Player => &mut self.player,
            Kind::Target => &mut self.target,
        }
    }
}

/// `ObserverPlayerWindow::GetTracking` / `GetComparison`: while the module
/// is active, the observed agent (`GetObservingAgent`) is tracked and the
/// target compared, each kept from `prev` when there is none; inactive,
/// `prev`.
#[must_use]
pub(super) fn player_ids(
    active: bool,
    observing: Option<u32>,
    target: Option<u32>,
    prev: [Option<u32>; 2],
) -> [Option<u32>; 2] {
    if !active {
        return prev;
    }
    [observing.or(prev[0]), target.or(prev[1])]
}

/// `ObserverTargetWindow::Prepare`: the target tracked and the observed
/// agent compared (each kept from `prev` when there is none); the same
/// agent for both clears both; inactive, `prev`.
#[must_use]
pub(super) fn target_ids(
    active: bool,
    observing: Option<u32>,
    target: Option<u32>,
    prev: [Option<u32>; 2],
) -> [Option<u32>; 2] {
    if !active {
        return prev;
    }
    let next = [target.or(prev[0]), observing.or(prev[1])];
    if next[0] == next[1] {
        return [None, None];
    }
    next
}

/// What the rows name and measure, from the world UI.
pub(super) struct Lookup<'a> {
    /// An agent's name (`DisplayName`).
    pub(super) agent: &'a dyn Fn(u32) -> Piece,
    /// A skill's name (`ObservableSkill::Name`).
    pub(super) skill: &'a dyn Fn(u32) -> Piece,
    /// An agent's health fraction and maximum (`living->hp`,
    /// `GetCachedMaxHP`), where known.
    pub(super) health: &'a dyn Fn(u32) -> Option<(f32, u32)>,
    /// The words' language (GWToolbox's are English).
    pub(super) language: Language,
}

impl Lookup<'_> {
    /// Eden's string `text`, `%num1%` = `num`, in the rows' language.
    fn say(&self, text: EdenText, num: Option<u32>) -> String {
        resolve(text, num, self.language)
    }
}

/// An agent with no name: "Agent `<id>`" in `language`.
pub(super) fn unnamed_agent(a: u32, language: Language) -> Piece {
    Piece::Plain(resolve(EdenText::ObsAgent, Some(a), language))
}

/// A skill the skill table does not name: "Skill `<id>`" in `language`.
pub(super) fn unnamed_skill(s: u32, language: Language) -> Piece {
    Piece::Plain(resolve(EdenText::ObsSkill, Some(s), language))
}

fn line(text: Vec<Piece>, colour: [u8; 4], columns: [String; 2]) -> ListRow {
    ListRow {
        agent: None,
        selected: false,
        bar: None,
        health: None,
        text,
        colour,
        pips: 0,
        columns,
    }
}

fn plain(text: impl Into<String>) -> ListRow {
    line(vec![Piece::Plain(text.into())], TEXT, Default::default())
}

fn heading(text: impl Into<String>) -> ListRow {
    line(vec![Piece::Plain(text.into())], HEADING, Default::default())
}

/// `ObserverPlayerWindow::Settings` (`.h` 38–50),
/// GWToolbox's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "the player column switches")]
pub(crate) struct PlayerSettings {
    /// `show_tracking`: the tracked agent's skills.
    pub tracking: bool,
    /// `show_comparison`: the skills used on the compared agent.
    pub comparison: bool,
    /// `show_skills_used_on_self`: the comparison when it is the tracked
    /// agent itself.
    pub on_self: bool,
    /// `show_attempts` ("Atm", off).
    pub attempts: bool,
    /// `show_cancels` ("C").
    pub cancels: bool,
    /// `show_interrupts` ("I").
    pub interrupts: bool,
    /// `show_finishes` ("F").
    pub finishes: bool,
    /// `show_integrity` ("Dbg", off).
    pub integrity: bool,
    /// `show_damage`: the skills' damage column.
    pub damage: bool,
    /// `show_damage_details`: the summary, the two tables, "Stats with".
    pub damage_details: bool,
}

impl PlayerSettings {
    /// The settings out of the Options rows (`EdenPref::ObsPlayer*`).
    pub(crate) fn from_prefs(get: impl Fn(EdenPref) -> u32) -> Self {
        let on = |p| get(p) != 0;
        Self {
            tracking: on(EdenPref::ObsPlayerTracking),
            comparison: on(EdenPref::ObsPlayerComparison),
            on_self: on(EdenPref::ObsPlayerOnSelf),
            attempts: on(EdenPref::ObsPlayerAttempts),
            cancels: on(EdenPref::ObsPlayerCancels),
            interrupts: on(EdenPref::ObsPlayerInterrupts),
            finishes: on(EdenPref::ObsPlayerFinishes),
            integrity: on(EdenPref::ObsPlayerIntegrity),
            damage: on(EdenPref::ObsPlayerDamage),
            damage_details: on(EdenPref::ObsPlayerDamageDetails),
        }
    }
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            tracking: true,
            comparison: true,
            on_self: true,
            attempts: false,
            cancels: true,
            interrupts: true,
            finishes: true,
            integrity: false,
            damage: true,
            damage_details: true,
        }
    }
}

/// `DrawHeaders`: Name, then each shown count's label (`ObserverLabel`:
/// Atm, C, I, F, Dbg), then Damage on the right.
fn skill_header(set: PlayerSettings, look: &Lookup<'_>) -> ListRow {
    let mut text = look.say(EdenText::ObsHeadName, None);
    for (on, label) in [
        (set.attempts, EdenText::ObsHeadAttempts),
        (set.cancels, EdenText::ObsHeadCancels),
        (set.interrupts, EdenText::ObsHeadInterrupts),
        (set.finishes, EdenText::ObsHeadFinishes),
        (set.integrity, EdenText::ObsHeadIntegrity),
    ] {
        if on {
            text.push_str("  ");
            text.push_str(&look.say(label, None));
        }
    }
    let damage = if set.damage {
        look.say(EdenText::ObsHeadDamage, None)
    } else {
        String::new()
    };
    line(vec![Piece::Plain(text)], HEADING, [damage, String::new()])
}

/// `DrawSkills`: "# i. Name" (i counting every skill id), then `DrawAction`'s
/// shown counts (attempts, cancels, interrupts, finishes, integrity), the
/// damage on the right.
fn skill_rows(
    skills: &BTreeMap<u32, Counts>,
    look: &Lookup<'_>,
    set: PlayerSettings,
) -> Vec<ListRow> {
    skills
        .iter()
        .zip(1u32..)
        .map(|((&skill, c), i)| {
            let mut counts = String::new();
            for (on, n) in [
                (set.attempts, i64::from(c.started)),
                (set.cancels, i64::from(c.stopped)),
                (set.interrupts, i64::from(c.interrupted)),
                (set.finishes, i64::from(c.finished)),
                (set.integrity, c.integrity()),
            ] {
                if on {
                    let _ = write!(counts, "  {n}");
                }
            }
            let damage = if set.damage {
                c.damage.to_string()
            } else {
                String::new()
            };
            line(
                vec![
                    Piece::Plain(format!("{} ", look.say(EdenText::ObsPlayerNumber, Some(i)))),
                    (look.skill)(skill),
                    Piece::Plain(counts),
                ],
                TEXT,
                [damage, String::new()],
            )
        })
        .collect()
}

/// One of the two tables (`Allies:` healing, `Opponents:` damage): a
/// heading, the column header, then a row per agent with what the tracked
/// agent dealt to it and received from it (0 when none).
fn table(
    rows: &mut Vec<ListRow>,
    title: EdenText,
    heads: [EdenText; 2],
    agents: &BTreeSet<u32>,
    dealt: &BTreeMap<u32, u32>,
    received: &BTreeMap<u32, u32>,
    look: &Lookup<'_>,
) {
    if agents.is_empty() {
        return;
    }
    rows.push(plain(""));
    rows.push(heading(look.say(title, None)));
    rows.push(line(
        vec![Piece::Plain(look.say(EdenText::ObsHeadPlayer, None))],
        HEADING,
        heads.map(|h| look.say(h, None)),
    ));
    for &a in agents {
        let n = |m: &BTreeMap<u32, u32>| m.get(&a).copied().unwrap_or(0);
        let mut r = line(
            vec![(look.agent)(a)],
            TEXT,
            [n(dealt).to_string(), n(received).to_string()],
        );
        r.agent = Some(a);
        rows.push(r);
    }
}

/// `ObserverPlayerWindow::Draw`'s body for `tracking` (none unless the
/// module observes it) and `compared`, by `set`.
#[must_use]
pub(super) fn rows(
    stats: &ObserverStats,
    tracking: Option<u32>,
    compared: Option<u32>,
    look: &Lookup<'_>,
    set: PlayerSettings,
) -> Vec<ListRow> {
    let Some((t, record)) = tracking.and_then(|t| stats.agent(t).map(|r| (t, r))) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut name = line(vec![(look.agent)(t)], HEADING, Default::default());
    name.agent = Some(t);
    rows.push(name);
    if let Some((fraction, max)) = (look.health)(t) {
        let max = if max == 0 { DEFAULT_MAX_HP } else { max };
        // `static_cast<uint32_t>(living->hp * max_hp)`.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "GWToolbox's own float math, clamped"
        )]
        let cur = (fraction.clamp(0.0, 1.0) * max as f32) as u32;
        rows.push(plain(resolve_args(
            EdenText::ObsPlayerHp,
            [cur, max, 0],
            [None, None],
            look.language,
        )));
    }
    let d = &record.detail;
    if set.damage_details {
        damage_details(&mut rows, stats, record, look);
    }
    if set.tracking {
        rows.push(heading(look.say(EdenText::ObsPlayerSkills, None)));
        rows.push(skill_header(set, look));
        rows.extend(skill_rows(&d.skills_used, look, set));
    }
    // `show_comparison && compared && !(!show_skills_used_on_self &&
    // compared == tracking)`.
    if let Some(c) = compared.filter(|&c| stats.agent(c).is_some())
        && set.comparison
        && (set.on_self || c != t)
    {
        compared_rows(&mut rows, record, c, look, set);
    }
    rows
}

/// `show_damage_details`' part: the summary and the Allies / Opponents
/// tables.
fn damage_details(
    rows: &mut Vec<ListRow>,
    stats: &ObserverStats,
    record: &AgentRecord,
    look: &Lookup<'_>,
) {
    let s = &record.stats;
    let d = &record.detail;
    rows.push(heading(look.say(EdenText::ObsPlayerSummary, None)));
    for (text, n) in [
        (EdenText::ObsPlayerTotalDamageDealt, s.damage_dealt),
        (EdenText::ObsPlayerTotalDamageReceived, s.damage_received),
        (EdenText::ObsPlayerTotalHealingDealt, s.healing_dealt),
        (EdenText::ObsPlayerTotalHealingReceived, s.healing_received),
    ] {
        rows.push(plain(look.say(text, Some(n))));
    }
    let all: BTreeSet<u32> = [
        &d.damage_dealt_to,
        &d.damage_received_from,
        &d.healing_dealt_to,
        &d.healing_received_from,
    ]
    .into_iter()
    .flat_map(|m| m.keys().copied())
    .collect();
    // Same party as the tracked agent: an ally; else an opponent; an agent
    // the module does not observe: neither.
    let (allies, opponents): (BTreeSet<u32>, BTreeSet<u32>) = all
        .into_iter()
        .filter(|&a| stats.agent(a).is_some())
        .partition(|&a| stats.agent(a).map(|r| r.party) == Some(record.party));
    table(
        rows,
        EdenText::ObsPlayerAllies,
        [
            EdenText::ObsHeadHealingDealt,
            EdenText::ObsHeadHealingReceived,
        ],
        &allies,
        &d.healing_dealt_to,
        &d.healing_received_from,
        look,
    );
    table(
        rows,
        EdenText::ObsPlayerOpponents,
        [
            EdenText::ObsHeadDamageDealt,
            EdenText::ObsHeadDamageReceived,
        ],
        &opponents,
        &d.damage_dealt_to,
        &d.damage_received_from,
        look,
    );
}

/// The shot page `hud_qol_observer_player`: the Player window over an
/// **invented** match (agents named by professions, skills by the skill
/// table where it reads, else their ids): the tracked Warrior hit the
/// Ranger with a skill and an attack, healed its Monk, had a skill
/// interrupted; compared with the Ranger. Opened larger than GWToolbox's
/// first-use 300 × 250 so every row shows.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shot page hands its tables over"
)]
pub(in crate::world_ui::hud) fn shot_window(
    tree: &mut Tree,
    title: &str,
    data: Option<eden_client::skill::SkillData>,
) -> ListWindow {
    use eden_client::qol::observer_stats::id;
    let language = Language::ENGLISH;
    let mut s = ObserverStats::default();
    let members = [(1, 11, 1), (1, 12, 3), (2, 21, 2)];
    for &(party, agent, _) in &members {
        s.set_party(agent, party);
    }
    let f = |v: f32| v.to_bits();
    // Two invented skill ids (0x0E, 0x17), named by the skill table.
    s.notify(id::SKILL_STARTED, 11, 21, 0x0E, false, 0);
    s.notify(id::DAMAGE, 21, 11, f(-0.12), true, 480);
    s.notify(id::SKILL_FINISHED, 11, 0, 0, false, 0);
    s.notify(id::ATTACK_STARTED, 11, 21, 0, false, 0);
    s.notify(id::CRITICAL, 21, 11, f(-0.08), true, 480);
    s.notify(id::ATTACK_FINISHED, 11, 0, 0, false, 0);
    s.notify(id::SKILL_STARTED, 11, 21, 0x17, false, 0);
    s.notify(id::SKILL_STOPPED, 11, 0, 0, false, 0);
    s.notify(id::INTERRUPTED, 11, 0, 0, false, 0);
    s.notify(id::ARMOR_IGNORING, 12, 11, f(0.1), true, 480);
    s.notify(id::DAMAGE, 11, 21, f(-0.05), true, 600);
    let profession = |a: u32| {
        members
            .iter()
            .find(|m| m.1 == a)
            .and_then(|m| eden_client::profession_string_id(m.2))
    };
    let agent = |a: u32| {
        profession(a).map_or_else(
            || unnamed_agent(a, language),
            |p| Piece::Key(StringKey::Id(p)),
        )
    };
    let skill = |k: u32| {
        data.as_ref().and_then(|d| d.get(SkillId(k))).map_or_else(
            || unnamed_skill(k, language),
            |r| Piece::Key(StringKey::Id(r.name_id)),
        )
    };
    let health = |a: u32| (a == 11).then_some((0.75, 600));
    let look = Lookup {
        agent: &agent,
        skill: &skill,
        health: &health,
        language,
    };
    let mut w = ListWindow::open(tree, title, Kind::Player.frame_name(), Kind::Player.key());
    if let Some(r) = tree.rect(w.window) {
        tree.set_rect(
            w.window,
            eden_ui::game::Rect {
                y: 100.0,
                w: SHOT_SIZE[0],
                h: SHOT_SIZE[1],
                ..r
            },
        );
    }
    w.set(
        tree,
        rows(&s, Some(11), Some(21), &look, PlayerSettings::default()),
    );
    w
}

/// The compared agent's part: the skills used on it and "Stats with" it
/// (`LazyGet*`, 0 when none).
fn compared_rows(
    rows: &mut Vec<ListRow>,
    record: &AgentRecord,
    c: u32,
    look: &Lookup<'_>,
    set: PlayerSettings,
) {
    let d = &record.detail;
    rows.push(plain(""));
    rows.push(line(
        vec![
            Piece::Plain(format!(
                "{} ",
                look.say(EdenText::ObsPlayerSkillsUsedOn, None)
            )),
            (look.agent)(c),
        ],
        HEADING,
        Default::default(),
    ));
    rows.push(skill_header(set, look));
    if let Some(on) = d.skills_used_on.get(&c) {
        rows.extend(skill_rows(on, look, set));
    }
    // `show_damage_details`.
    if !set.damage_details {
        return;
    }
    let n = |m: &BTreeMap<u32, u32>| m.get(&c).copied().unwrap_or(0);
    rows.push(plain(""));
    rows.push(line(
        vec![
            Piece::Plain(format!("{} ", look.say(EdenText::ObsPlayerStatsWith, None))),
            (look.agent)(c),
        ],
        HEADING,
        Default::default(),
    ));
    for (text, m) in [
        (EdenText::ObsPlayerDamageDealt, &d.damage_dealt_to),
        (EdenText::ObsPlayerDamageReceived, &d.damage_received_from),
        (EdenText::ObsPlayerHealingDealt, &d.healing_dealt_to),
        (EdenText::ObsPlayerHealingReceived, &d.healing_received_from),
    ] {
        rows.push(plain(format!("  {}", look.say(text, Some(n(m))))));
    }
}

#[cfg(test)]
mod tests;
