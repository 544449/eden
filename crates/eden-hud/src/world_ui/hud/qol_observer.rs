//! GWToolbox's Observer Module
//! (`eden_client::qol::observer_stats`) and its Observer Parties window on
//! the world UI.
//!
//! - While the module is active (`EdenObserverModule`, off; observing, or
//!   any explorable area with `EdenObserverExplorable`), each frame every
//!   party of the party table (`PartyHost::party_ids`) and its members (the
//!   party roster's bars, `PartyHost::party_bars`) are synced
//!   into the tracker (`SynchroniseParties`), and the item feed's agent
//!   notifies and status words feed it (the hit agent's maximum health from
//!   the party bars). A map change resets it (GWToolbox resets at the match's
//!   first countdown).
//! - The window (`EdenObserverPartyWindow`, off) is a table
//!   (`game::daily_quests` on `game::widgets::table_columns`: columns
//!   grown to their text, a header drag sizes one, the table scrolls
//!   sideways) with GWToolbox's columns in its order (`ObserverPartyWindow`
//!   `DrawHeaders` labels, `text_long` / `text_short` / `text_tiny`
//!   widths): the player number, then per party a block of Prf, Name, the
//!   guild's Tag / Rtg / Rnk, the stats and `MaxHP`, each while its Options
//!   switch is on (`show_*`, GWToolbox d67747b9b's defaults); a row of the
//!   parties' totals, then a row per member index. A party is named by its
//!   guild, `name [tag]` (`ObservableParty`); without one, by its panel's
//!   header, else its number (GWToolbox: its first member's team). The blocks
//!   sit side by side as GWToolbox draws them; one under another when the
//!   screen is too narrow.
//! - The Observer Player and Target windows (`windows`), on
//!   the per-skill and per-agent breakdowns; a started skill's target type
//!   comes from the skill table.
//!
//! Source: GWToolbox++ `ObserverModule.cpp`,
//! `ObserverPartyWindow.cpp` (`origin/dev` `090f4ef59`).

use eden_client::agent_stats::STATUS_DEAD;
use eden_client::agent_text::filter::MissionMap;
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::observer_export;
use eden_client::qol::observer_stats::{ObserverPrefs, ObserverStats, SharedStats};
use eden_client::ui_strings::StringKey;
use eden_link::game::ItemMessage;
use eden_ui::game::Tree;
use eden_ui::game::daily_quests::{
    CellText, Column, DailyQuestsWindow, DailyView, DayRow, OBSERVER_PARTIES_NAME, screen_room_px,
};
use eden_ui::game::strings::{StringState, Strings};

use super::super::WorldUi;

mod export;
pub(super) mod windows;

/// The tracker, its window, the map it runs on.
#[derive(Debug, Default)]
pub(super) struct QolObserver {
    stats: ObserverStats,
    /// The Observer Parties table.
    window: Option<DailyQuestsWindow>,
    /// Its close box was pressed since the last frame.
    closed: bool,
    mission: Option<u32>,
    /// The Player and Target windows.
    windows: windows::ObserverWindows,
    /// The Export window.
    export: export::ExportHost,
    /// The party members' guilds, by agent
    /// (`pump_guild`, from the session's guild table).
    guilds: std::collections::BTreeMap<u32, MemberGuild>,
    /// The room (px) and columns at which the
    /// side-by-side blocks, as drawn (grown to their text), passed the
    /// room: stacked until either changes.
    too_wide: Option<(u32, PartyColumns)>,
    /// The header menu's picks since the last frame.
    menu_picks: Vec<eden_ui::game::Notify>,
    /// The window was reopened stacked for that: the frames until it is
    /// narrowed to its columns (measured by this frame's draw: the next).
    narrow: u8,
    /// With "Trim henchman names" on: the tracked agents' landed names as
    /// `DisplayName` gives them, by agent ([`WorldUi::qol_observer_names`]).
    /// Empty with it off: the windows show the names as coded.
    names: std::collections::BTreeMap<u32, String>,
}

impl QolObserver {
    /// A tree notify for the module's windows (the Export window's).
    pub(super) fn on_notify(&mut self, tree: &mut Tree, notify: eden_ui::game::Notify) -> bool {
        if self.window.as_ref().is_some_and(|w| w.closes(notify)) {
            self.closed = true;
            return true;
        }
        // A pick waits for the frame (it has the tree).
        if self.window.as_ref().is_some_and(|w| w.menu_owns(notify)) {
            self.menu_picks.push(notify);
            return true;
        }
        self.export.on_notify(tree, notify)
    }
}

/// The table's columns after Name, in `ObserverPartyWindow`'s order
/// (`DrawHeaders` 66-153): each its switch (`show_*`), its header
/// (`ObserverLabel`) and GWToolbox's width (`text_tiny` 40, `text_short` 55 px
/// at font scale 1).
const COLUMNS: [(EdenPref, EdenText, u32); 17] = [
    (EdenPref::ObsPartyKills, EdenText::ObsHeadKills, TINY),
    (EdenPref::ObsPartyDeaths, EdenText::ObsHeadDeaths, TINY),
    (EdenPref::ObsPartyKdr, EdenText::ObsHeadKdr, TINY),
    (EdenPref::ObsPartyCancels, EdenText::ObsHeadCancels, TINY),
    (
        EdenPref::ObsPartyInterrupts,
        EdenText::ObsHeadInterrupts,
        TINY,
    ),
    (
        EdenPref::ObsPartyKnockdowns,
        EdenText::ObsHeadKnockdowns,
        TINY,
    ),
    (
        EdenPref::ObsPartyAttacksReceived,
        EdenText::ObsHeadAttacksReceived,
        TINY,
    ),
    (
        EdenPref::ObsPartyAttacksDealt,
        EdenText::ObsHeadAttacksDealt,
        TINY,
    ),
    (
        EdenPref::ObsPartyCritsReceived,
        EdenText::ObsHeadCritsReceived,
        TINY,
    ),
    (
        EdenPref::ObsPartyCritsDealt,
        EdenText::ObsHeadCritsDealt,
        TINY,
    ),
    (
        EdenPref::ObsPartySkillsReceived,
        EdenText::ObsHeadSkillsReceived,
        TINY,
    ),
    (
        EdenPref::ObsPartySkillsDealt,
        EdenText::ObsHeadSkillsDealt,
        TINY,
    ),
    (
        EdenPref::ObsPartySkillsUsed,
        EdenText::ObsHeadSkillsUsed,
        TINY,
    ),
    (
        EdenPref::ObsPartyDamageDealt,
        EdenText::ObsHeadDamageDealt,
        SHORT,
    ),
    (
        EdenPref::ObsPartyDamageReceived,
        EdenText::ObsHeadDamageReceived,
        SHORT,
    ),
    (
        EdenPref::ObsPartyHealingDealt,
        EdenText::ObsHeadHealingDealt,
        SHORT,
    ),
    (
        EdenPref::ObsPartyHealingReceived,
        EdenText::ObsHeadHealingReceived,
        SHORT,
    ),
];
/// `text_tiny`, px.
const TINY: u32 = 40;
/// `text_short`, px.
const SHORT: u32 = 55;
/// The Name column's width (`text_long`), px.
const NAME_PX: u32 = 200;

/// Which columns show (`ObserverPartyWindow`'s `show_*`;
/// and the player number, the profession and the
/// max HP columns).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PartyColumns {
    shown: [bool; 17],
    /// `show_player_number` (on).
    number: bool,
    /// `show_profession` (on).
    profession: bool,
    /// `show_player_guild_tag` (on), `_rating` (off), `_rank` (off).
    guild: [bool; 3],
    /// `show_max_hp` (off).
    max_hp: bool,
}

/// The guild columns after Name (`DrawHeaders` 50-63): each its switch,
/// its header (`ObserverLabel`) and its width.
const GUILD_COLUMNS: [(EdenPref, EdenText, u32); 3] = [
    (EdenPref::ObsPartyGuildTag, EdenText::ObsHeadGuildTag, SHORT),
    (
        EdenPref::ObsPartyGuildRating,
        EdenText::ObsHeadGuildRating,
        TINY,
    ),
    (
        EdenPref::ObsPartyGuildRank,
        EdenText::ObsHeadGuildRank,
        TINY,
    ),
];

impl Default for PartyColumns {
    fn default() -> Self {
        Self {
            shown: [true; 17],
            number: true,
            profession: true,
            guild: [true, false, false],
            max_hp: false,
        }
    }
}

impl PartyColumns {
    /// From the Options.
    pub(super) fn from_prefs(prefs: &eden_client::options::OptionsPrefs) -> Self {
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        Self {
            shown: COLUMNS.map(|(p, _, _)| on(p)),
            number: on(EdenPref::ObsPartyPlayerNumber),
            profession: on(EdenPref::ObsPartyProfession),
            guild: GUILD_COLUMNS.map(|(p, _, _)| on(p)),
            max_hp: on(EdenPref::ObsPartyMaxHp),
        }
    }

    /// The shown columns' indices into [`COLUMNS`].
    fn indices(self) -> impl Iterator<Item = usize> {
        (0..COLUMNS.len()).filter(move |&i| self.shown.get(i).copied().unwrap_or(false))
    }

    /// The header menu's lines ([`menu_columns`]'
    /// headers), each whether its column shows.
    fn menu(self) -> Vec<(EdenText, bool)> {
        let on = [self.number, self.profession]
            .into_iter()
            .chain(self.guild)
            .chain(self.shown)
            .chain([self.max_hp]);
        menu_columns()
            .into_iter()
            .zip(on)
            .map(|((_, text), on)| (text, on))
            .collect()
    }

    /// The shown guild columns' indices into [`GUILD_COLUMNS`] (0 tag, 1
    /// rating, 2 rank).
    fn guild_indices(self) -> impl Iterator<Item = usize> {
        (0..GUILD_COLUMNS.len()).filter(move |&i| self.guild.get(i).copied().unwrap_or(false))
    }

    /// One party's block of columns (`DrawHeaders`' order): Prf, Name, Tag,
    /// Rtg, Rnk, the stats, `MaxHP`.
    fn block(self) -> Vec<Column> {
        let mut out = Vec::new();
        if self.profession {
            out.push(Column {
                header: EdenText::ObsHeadProfession,
                width_px: SHORT,
            });
        }
        out.push(Column {
            header: EdenText::ObsHeadName,
            width_px: NAME_PX,
        });
        out.extend(
            self.guild_indices()
                .filter_map(|i| GUILD_COLUMNS.get(i))
                .map(|&(_, header, width_px)| Column { header, width_px }),
        );
        out.extend(
            self.indices()
                .filter_map(|i| COLUMNS.get(i))
                .map(|&(_, header, width_px)| Column { header, width_px }),
        );
        if self.max_hp {
            out.push(Column {
                header: EdenText::ObsHeadMaxHp,
                width_px: TINY,
            });
        }
        out
    }
}

/// The header menu's columns, each its switch and
/// header, in `DrawHeaders`' order: #, Prf, Tag, Rtg, Rnk, the stats, `MaxHP`.
fn menu_columns() -> Vec<(EdenPref, EdenText)> {
    [
        (EdenPref::ObsPartyPlayerNumber, EdenText::ObsHeadNumber),
        (EdenPref::ObsPartyProfession, EdenText::ObsHeadProfession),
    ]
    .into_iter()
    .chain(GUILD_COLUMNS.map(|(p, h, _)| (p, h)))
    .chain(COLUMNS.map(|(p, h, _)| (p, h)))
    .chain([(EdenPref::ObsPartyMaxHp, EdenText::ObsHeadMaxHp)])
    .collect()
}

/// Column `i`'s cell over `s` (`DrawPartyMember` / `DrawParty`: the
/// counts, KDR to two decimals; attacks and skills as GWToolbox d67747b9b
/// shows them, the finished ones).
fn cell(s: &SharedStats, i: usize) -> Option<StringKey> {
    let n = |v: u32| StringKey::Eden {
        text: EdenText::ObsNumber,
        num: Some(v),
    };
    Some(match i {
        0 => n(s.kills),
        1 => n(s.deaths),
        2 => {
            let h = s.kdr_hundredths();
            StringKey::EdenArgs {
                text: EdenText::ObsKdr,
                nums: [
                    h.div_euclid(100),
                    h.div_euclid(10).rem_euclid(10),
                    h.rem_euclid(10),
                ],
                strs: [None, None],
            }
        }
        3 => n(s.cancels),
        4 => n(s.interrupts),
        5 => n(s.knockdowns),
        6 => n(s.attacks_received.finished),
        7 => n(s.attacks_dealt.finished),
        8 => n(s.crits_received),
        9 => n(s.crits_dealt),
        10 => n(s.skills_received.finished),
        11 => n(s.skills_dealt.finished),
        12 => n(s.skills_used.finished),
        13 => n(s.damage_dealt),
        14 => n(s.damage_received),
        15 => n(s.healing_dealt),
        16 => n(s.healing_received),
        _ => return None,
    })
}

/// `ToolboxUtils::GetProfessionAcronym` by profession (none, W, R,
/// Mo, N, Me, E, A, Rt, P, D).
const ACRONYMS: [&str; 11] = ["", "W", "R", "Mo", "N", "Me", "E", "A", "Rt", "P", "D"];

/// `ObservableAgent::profession`: `"W/Mo"`, `"W"` without a secondary,
/// nothing without a primary.
fn profession_text((primary, secondary): (u8, u8)) -> Option<String> {
    let acronym = |p: u8| {
        ACRONYMS
            .get(usize::from(p))
            .copied()
            .filter(|a| !a.is_empty())
    };
    let first = acronym(primary)?;
    Some(acronym(secondary).map_or_else(|| first.to_owned(), |s| format!("{first}/{s}")))
}

/// One party member's row data.
#[derive(Debug)]
pub(super) struct Member {
    /// The name as shown (`DisplayName`).
    pub(super) name: CellText,
    /// The stats.
    pub(super) stats: SharedStats,
    /// `(primary, secondary)`, if known.
    pub(super) professions: Option<(u8, u8)>,
    /// `GetCachedMaxHP`: the maximum health last seen, if any.
    pub(super) max_hp: Option<u32>,
    /// Its guild (`GetObservableGuildById(guild_id)`), if any.
    pub(super) guild: Option<MemberGuild>,
}

/// A guild as `ObservableGuild` holds it: the tag (literal), the rating and the
/// ladder rank.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct MemberGuild {
    /// The tag.
    pub(super) tag: String,
    /// The rating.
    pub(super) rating: u32,
    /// The ladder rank.
    pub(super) rank: u32,
}

/// A count's cell.
const fn number(n: u32) -> CellText {
    CellText::Key(StringKey::Eden {
        text: EdenText::ObsNumber,
        num: Some(n),
    })
}

/// The guild cells: a member's (`wrapped_tag`, rating, rank; blank without
/// a guild) or, `member` `None`, a party's (`DrawParty`: no tag, it is in
/// the name; its first member's guild's rating and rank, 0 without one).
fn guild_cells(
    party: &Party,
    member: Option<&Member>,
    shown: PartyColumns,
) -> Vec<Option<CellText>> {
    let party_guild = party.members.first().and_then(|m| m.guild.as_ref());
    let guild = member.map_or(party_guild, |m| m.guild.as_ref());
    let is_party = member.is_none();
    shown
        .guild_indices()
        .map(|i| match (i, guild) {
            (0, _) if is_party => None,
            (0, Some(g)) => Some(CellText::Text(format!("[{}]", g.tag))),
            (1, g) if is_party || g.is_some() => Some(number(g.map_or(0, |g| g.rating))),
            (2, g) if is_party || g.is_some() => Some(number(g.map_or(0, |g| g.rank))),
            _ => None,
        })
        .collect()
}

/// One party: its name, its totals, its members.
#[derive(Debug)]
pub(super) struct Party {
    /// The display name.
    pub(super) name: CellText,
    /// The totals.
    pub(super) totals: SharedStats,
    /// The members in party order.
    pub(super) members: Vec<Member>,
}

/// A party's block's cells: its totals' row (`member` `None`,
/// `DrawParty`) or a member's (`DrawPartyMember`); `None` past the party's
/// members (`DrawBlankPartyMember`).
fn block_cells(party: &Party, member: Option<usize>, shown: PartyColumns) -> Vec<Option<CellText>> {
    let row = match member {
        None => None,
        Some(i) => match party.members.get(i) {
            Some(m) => Some(m),
            None => return shown.block().iter().map(|_| None).collect(),
        },
    };
    let mut out = Vec::new();
    if shown.profession {
        out.push(
            row.and_then(|m| m.professions)
                .and_then(profession_text)
                .map(CellText::Text),
        );
    }
    out.push(Some(row.map_or(&party.name, |m| &m.name).clone()));
    out.extend(guild_cells(party, row, shown));
    let stats = row.map_or(&party.totals, |m| &m.stats);
    out.extend(shown.indices().map(|i| cell(stats, i).map(CellText::Key)));
    if shown.max_hp {
        // `DrawParty` leaves it blank; a member without one shows "-".
        out.push(row.map(|m| {
            m.max_hp
                .filter(|&hp| hp > 0)
                .map_or_else(|| CellText::Text("-".to_owned()), number)
        }));
    }
    out
}

/// A player number's cell (`"# 1."`), none on a party's row.
fn number_cell(member: Option<usize>) -> Option<StringKey> {
    let n = u32::try_from(member?.saturating_add(1)).ok()?;
    Some(StringKey::Eden {
        text: EdenText::ObsPlayerNumber,
        num: Some(n),
    })
}

/// The device px the side-by-side table takes (GWToolbox's widths at font
/// scale 1): the number column, then a block per party.
fn side_by_side_px(parties: usize, shown: PartyColumns) -> u32 {
    let block: u32 = shown.block().iter().map(|c| c.width_px).sum();
    let parties = u32::try_from(parties).unwrap_or(u32::MAX);
    TINY.saturating_add(block.saturating_mul(parties))
}

/// The table (`ObserverPartyWindow::Draw`): the
/// player number column, then each party's block side by side, a row for
/// the parties' totals then a row per member index (a party with fewer
/// members leaves its block blank), as GWToolbox draws it, while `room_px`
/// (device px) holds it; else (no clipped text on a narrow screen) one block,
/// the parties one under another.
pub(super) fn party_view(parties: &[Party], shown: PartyColumns, room_px: u32) -> DailyView {
    let side = parties.len() > 1 && side_by_side_px(parties.len(), shown) <= room_px;
    let blocks = if side { parties.len() } else { 1 };
    let columns: Vec<Column> = (0..blocks).flat_map(|_| shown.block()).collect();
    let mut rows = Vec::new();
    let mut push = |member: Option<usize>, cells: Vec<Option<CellText>>| {
        rows.push(DayRow {
            day: number_cell(member).filter(|_| shown.number),
            date: String::new(),
            cells,
            icon: None,
            skill_border: None,
            layers: Vec::new(),
            frame: 0,
        });
    };
    if side {
        let most = parties.iter().map(|p| p.members.len()).max().unwrap_or(0);
        for member in std::iter::once(None).chain((0..most).map(Some)) {
            let cells = parties
                .iter()
                .flat_map(|p| block_cells(p, member, shown))
                .collect();
            push(member, cells);
        }
    } else {
        for p in parties {
            for member in std::iter::once(None).chain((0..p.members.len()).map(Some)) {
                push(member, block_cells(p, member, shown));
            }
        }
    }
    DailyView {
        date_px: if shown.number { TINY } else { 0 },
        columns,
        rows,
        line_px: 0,
    }
}

impl WorldUi {
    fn qol_observer_prefs(&self) -> ObserverPrefs {
        let on = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
        ObserverPrefs {
            enabled: on(EdenPref::ObserverModule),
            explorable: on(EdenPref::ObserverExplorable),
        }
    }

    fn qol_observer_active(&self) -> bool {
        let explorable = self.name_context.map == Some(MissionMap::Explorable);
        self.qol_observer_prefs()
            .active(explorable, self.hud.observer())
    }

    /// One item message: the notifies and the deaths.
    pub(in crate::world_ui) fn qol_observer_item(&mut self, m: &ItemMessage) {
        if !self.qol_observer_active() {
            return;
        }
        match *m {
            ItemMessage::AgentNotify {
                id,
                agent,
                src,
                value,
                float,
            } => {
                let max = self.party_host.stats().get(agent).map_or(0, |h| h.max);
                // A started skill's `TargetType`.
                let target_type = if float {
                    None
                } else {
                    self.skill_host
                        .data()
                        .and_then(|d| d.get(eden_client::skill::SkillId(value)).map(|r| r.target))
                };
                self.hud.qol_observer.stats.notify_targeted(
                    id,
                    agent,
                    src,
                    value,
                    float,
                    max,
                    target_type,
                );
            }
            ItemMessage::AgentStatus { agent, status, .. } => {
                self.hud
                    .qol_observer
                    .stats
                    .state(agent, status & STATUS_DEAD != 0);
            }
            _ => {}
        }
    }

    /// The session's map: a change resets the tracker.
    pub(in crate::world_ui) fn qol_observer_mission(&mut self, mission: Option<u32>) {
        if self.hud.qol_observer.mission != mission {
            self.hud.qol_observer.stats.reset();
        }
        self.hud.qol_observer.mission = mission;
    }

    /// Each frame: the parties synced, then the window.
    pub(in crate::world_ui) fn qol_observer(&mut self, tree: &mut Tree) {
        // The party table's parties.
        let parties = self.party_host.party_ids();
        if self.qol_observer_active() {
            for &party in &parties {
                for bar in self.party_host.party_bars(party).unwrap_or_default() {
                    if let Some(agent) = bar.agent {
                        self.hud.qol_observer.stats.set_party(agent, party);
                    }
                }
            }
        }
        // The Player and Target windows.
        self.qol_observer_windows(tree);
        // The Export window.
        self.qol_observer_export(tree);
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::ObserverPartyWindow))
            != 0;
        if !shown {
            if let Some(w) = self.hud.qol_observer.window.take() {
                w.close(tree);
            }
            return;
        }
        if std::mem::take(&mut self.hud.qol_observer.closed) {
            if let Some(w) = self.hud.qol_observer.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::ObserverPartyWindow), 0);
            return;
        }
        // The header menu's picks flip their switches.
        for n in std::mem::take(&mut self.hud.qol_observer.menu_picks) {
            let window = self.hud.qol_observer.window.as_ref();
            let row = window.and_then(|w| w.menu_pick(tree, n));
            if let Some((pref, _)) = row.and_then(|r| menu_columns().get(r).copied()) {
                let on = self.options.prefs().get(PrefId::Eden(pref)) != 0;
                self.options.set_pref(PrefId::Eden(pref), u32::from(!on));
            }
        }
        let shown = PartyColumns::from_prefs(self.options.prefs());
        let room = room_px(tree);
        // Side by side by GWToolbox's widths, unless as drawn they passed
        // this room.
        let fits = if self.hud.qol_observer.too_wide == Some((room, shown)) {
            0
        } else {
            room
        };
        let view = party_view(&self.qol_observer_rows(&parties), shown, fits);
        let host = &mut self.hud.qol_observer;
        // A change of columns opens it again (the table keeps its opening's),
        // its header menu too where it was.
        let mut menu_at = None;
        if let Some(w) = host.window.take_if(|w| w.columns(tree) != view.columns) {
            menu_at = w.menu_at(tree);
            w.close(tree);
            if fits == 0 {
                host.narrow = 2;
            }
        }
        if let Some(w) = host.window.as_ref() {
            w.update(tree, &view);
        } else {
            let w = open_parties(tree, &view);
            if let Some(at) = menu_at {
                w.ask_menu(tree, at);
            }
            host.window = Some(w);
        }
        if let Some(w) = host.window.as_ref() {
            w.header_menu(tree, &shown.menu());
        }
        // As tall as its rows until the user
        // sizes it.
        if let Some(w) = host.window.as_ref() {
            if host.narrow > 0 {
                host.narrow = host.narrow.saturating_sub(1);
                if host.narrow == 0 {
                    w.narrow_to_columns(tree);
                }
            }
            w.fit_height(tree);
            let side = view.columns.len() > shown.block().len();
            if side && f64::from(w.content_px(tree)) > f64::from(room) {
                host.too_wide = Some((room, shown));
            }
        }
    }

    /// Each frame while the window shows, the
    /// party members' guilds (`159`'s `0x1E` index, the guild table's
    /// record: `ObserverModule::GetObservableGuildById`).
    pub fn qol_observer_guilds(&mut self, world: &eden_session::session_world::SessionWorld) {
        let guilds = &mut self.hud.qol_observer.guilds;
        guilds.clear();
        if self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::ObserverPartyWindow))
            == 0
        {
            return;
        }
        for party in self.party_host.party_ids() {
            for agent in self
                .party_host
                .party_bars(party)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|b| b.agent)
            {
                let index = world.agent_guild(agent);
                if index == 0 {
                    continue;
                }
                let guild = world.with_guild(|g| {
                    g.record(index).map(|r| MemberGuild {
                        tag: plain_text(&r.tag.0),
                        rating: r.rating,
                        rank: r.ladder,
                    })
                });
                if let Some(g) = guild.flatten() {
                    guilds.insert(agent, g);
                }
            }
        }
    }

    /// `ObserverPartyWindow::Draw`'s parties: each its name, its totals and
    /// its members (their stats, professions and the max health last seen).
    fn qol_observer_rows(&self, parties: &[u32]) -> Vec<Party> {
        let stats = &self.hud.qol_observer.stats;
        parties
            .iter()
            .map(|&party| Party {
                name: self.qol_observer_party(party),
                totals: stats.party(party).copied().unwrap_or_default(),
                members: self
                    .party_host
                    .party_bars(party)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|bar| {
                        let agent = bar.agent?;
                        Some(Member {
                            name: self.qol_observer_name(agent, bar.name),
                            stats: stats.agent(agent).map_or_default(|a| a.stats),
                            professions: self.party_host.professions_of(agent),
                            max_hp: self.party_host.stats().get(agent).map(|h| h.max),
                            guild: self.hud.qol_observer.guilds.get(&agent).cloned(),
                        })
                    })
                    .collect(),
            })
            .collect()
    }

    /// `party`'s name (`ObservableParty::display_name`): its guild's name and
    /// tag, else the header of its panel, else its number.
    fn qol_observer_party(&self, party: u32) -> CellText {
        let observed = &self.hud.observed;
        if let Some((name, tag)) = observed.guild(party) {
            return CellText::Text(format!("{name} [{tag}]"));
        }
        observed
            .header_key(party)
            .map_or_else(|| CellText::Text(format!("#{party}")), CellText::Key)
    }

    /// `agent`'s name as the observer windows show it (`DisplayName`): the
    /// trimmed text with "Trim henchman names" on and its name landed,
    /// else `key` as coded.
    fn qol_observer_name(&self, agent: u32, key: StringKey) -> CellText {
        self.hud
            .qol_observer
            .names
            .get(&agent)
            .map_or(CellText::Key(key), |n| CellText::Text(n.clone()))
    }

    /// With "Trim henchman names" on (`EdenObserverTrimHench`) and the module
    /// active: each tracked or party agent's landed name through
    /// `DisplayName` (`observer_export::display_name`), for
    /// [`Self::qol_observer_name`]. A name still pending is left out (shown as
    /// coded until it lands). Off, the map is emptied.
    pub(in crate::world_ui) fn qol_observer_names(&mut self, strings: &mut Strings) {
        let trim = self
            .options
            .prefs()
            .on(PrefId::Eden(EdenPref::ObserverTrimHench));
        if !trim || !self.qol_observer_active() {
            self.hud.qol_observer.names.clear();
            return;
        }
        let mut keys: Vec<(u32, StringKey)> = self
            .party_host
            .party_ids()
            .into_iter()
            .flat_map(|p| self.party_host.party_bars(p).unwrap_or_default())
            .filter_map(|bar| Some((bar.agent?, bar.name)))
            .collect();
        keys.extend(
            self.hud
                .qol_observer
                .stats
                .agents()
                .filter_map(|(a, _)| Some((a, self.party_host.name_of(a)?))),
        );
        let mut names = std::collections::BTreeMap::new();
        for (agent, key) in keys {
            if let StringState::Ready(text) = strings.get(key) {
                let name = eden_ui::game::strings::plain_text(&text);
                names
                    .entry(agent)
                    .or_insert_with(|| observer_export::display_name(&name, true));
            }
        }
        self.hud.qol_observer.names = names;
    }
}

/// A record's literal text (`WStringToString`), up to its terminator.
fn plain_text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

/// The room the table may take, device px (`screen_room_px`: the window opens
/// at most that wide).
fn room_px(tree: &Tree) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a screen width, px, not negative"
    )]
    let px = screen_room_px(tree) as u32;
    px
}

/// The shot page `hud_qol_observer`'s window and its parties, laid out
/// again at each level (side by side while the room holds them as drawn).
#[derive(Debug)]
pub(super) struct PartiesShot {
    parties: Vec<Party>,
    window: DailyQuestsWindow,
    /// The header's columns menu shown (its page).
    menu: bool,
}

impl PartiesShot {
    /// The window over the invented match.
    pub(super) fn open(tree: &mut Tree) -> Self {
        Self::over(tree, shot_parties())
    }

    /// The window over `parties`.
    fn over(tree: &mut Tree, parties: Vec<Party>) -> Self {
        let view = party_view(&parties, PartyColumns::default(), room_px(tree));
        let window = open_parties(tree, &view);
        Self {
            parties,
            window,
            menu: false,
        }
    }

    /// The page `hud_qol_observer_menu`: the header
    /// right-clicked over its third column.
    pub(super) fn open_menu(tree: &mut Tree) -> Self {
        let mut shot = Self::open(tree);
        shot.menu = true;
        shot
    }

    /// At this level: side by side while GWToolbox's widths fit the room,
    /// stacked when, measured, they do not (the live window's rule, one
    /// frame sooner); as tall as its rows.
    pub(super) fn fit(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        let shown = PartyColumns::default();
        let room = room_px(tree);
        for fits in [room, 0] {
            let view = party_view(&self.parties, shown, fits);
            if self.window.columns(tree) != view.columns {
                let old = std::mem::replace(&mut self.window, open_parties(tree, &view));
                old.close(tree);
            }
            self.window.fit(tree, res);
            let side = view.columns.len() > shown.block().len();
            if !side || f64::from(self.window.content_px(tree)) <= f64::from(room) {
                break;
            }
        }
        self.window.narrow_to_columns(tree);
        self.window.fit_height(tree);
        if self.menu
            && self.window.menu_at(tree).is_none()
            && let Some(r) = tree.rect(self.window.window)
        {
            self.window
                .ask_menu(tree, [r.x + r.w * 0.3, r.y + r.h * 0.25]);
            self.window.header_menu(tree, &shown.menu());
            self.window.fit(tree, res);
        }
    }

    /// Closed.
    pub(super) fn close(self, tree: &mut Tree) {
        self.window.close(tree);
    }
}

/// The Observer Parties window over `view`.
fn open_parties(tree: &mut Tree, view: &DailyView) -> DailyQuestsWindow {
    let w = DailyQuestsWindow::open_wide(
        tree,
        view,
        [
            EdenText::OptionsObserverPartyWindow,
            EdenText::ObsHeadNumber,
        ],
        OBSERVER_PARTIES_NAME,
    );
    w.fit_height(tree);
    w
}

/// The shot page's **invented** match (two parties of two, named by
/// professions; a kill, an interrupt, a knock-down, a critical hit).
fn shot_parties() -> Vec<Party> {
    use eden_client::qol::observer_stats::id;
    let mut s = ObserverStats::default();
    let members = [(1, 11, 1), (1, 12, 3), (2, 21, 4), (2, 22, 6)];
    for &(party, agent, _) in &members {
        s.set_party(agent, party);
    }
    let f = |v: f32| v.to_bits();
    s.notify(id::ATTACK_STARTED, 11, 21, 0, false, 0);
    s.notify(id::CRITICAL, 21, 11, f(-0.2), true, 480);
    s.notify(id::ATTACK_FINISHED, 11, 0, 0, false, 0);
    s.notify(id::SKILL_STARTED, 22, 11, 7, false, 0);
    s.notify(id::SKILL_STOPPED, 22, 0, 0, false, 0);
    s.notify(id::INTERRUPTED, 22, 0, 0, false, 0);
    s.notify(id::DAMAGE, 21, 12, f(-0.9), true, 480);
    s.state(21, true);
    s.notify(id::KNOCKED_DOWN, 12, 0, f(2.0), true, 0);
    [1, 2]
        .into_iter()
        .map(|party| Party {
            name: CellText::Text(format!("#{party}")),
            totals: s.party(party).copied().unwrap_or_default(),
            members: members
                .iter()
                .filter(|m| m.0 == party)
                .map(|&(_, agent, profession)| Member {
                    name: CellText::Key(StringKey::Id(
                        eden_client::profession_string_id(profession).unwrap_or(0),
                    )),
                    stats: s.agent(agent).map_or_default(|a| a.stats),
                    professions: Some((profession, 0)),
                    max_hp: Some(480),
                    guild: Some(MemberGuild {
                        tag: "EG".to_owned(),
                        rating: 1200,
                        rank: 7,
                    }),
                })
                .collect(),
        })
        .collect()
}

/// `428`: `party` of `token`, called `name` (tests).
#[cfg(test)]
fn team_base(party: u16, token: u32, name: &str) -> eden_link::game::ItemMessage {
    use eden_link::game::{ItemMessage, MiscMessage};
    ItemMessage::TeamParty(MiscMessage::TeamPartyBase {
        a: party,
        b: token,
        c: 6,
        color: 1,
        territory: 1,
        name: eden_link::guild::EncodedText(name.encode_utf16().collect()),
    })
}

/// `a` takes half of `b`'s health, and `b` dies (tests).
#[cfg(test)]
fn hit_and_death(a: u32, b: u32) -> Vec<eden_link::game::ItemMessage> {
    use eden_link::game::ItemMessage;
    vec![
        ItemMessage::AgentNotify {
            id: eden_client::qol::observer_stats::id::DAMAGE,
            agent: b,
            src: a,
            value: (-0.5_f32).to_bits(),
            float: true,
        },
        ItemMessage::AgentStatus {
            agent: b,
            status: eden_client::agent_stats::STATUS_DEAD,
            init: false,
        },
    ]
}

/// The feed of `party` with players 1, 2, ... as `agents` (tests).
#[cfg(test)]
fn members(party: u16, agents: &[u32]) -> Vec<eden_feeds::party_feed::PartyFeedItem> {
    use eden_feeds::party_feed::PartyFeedItem;
    use eden_link::game::{PartyEvent, PartyMessage};
    let message = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let mut feed = vec![message(PartyMessage::MembershipBegin { party })];
    for (player, &agent) in (1_u16..).zip(agents) {
        feed.push(PartyFeedItem::PlayerAgent {
            player: u32::from(player),
            agent,
        });
        feed.push(message(PartyMessage::MemberAdd {
            party,
            player,
            flags: 1,
        }));
    }
    feed.push(message(PartyMessage::MembershipEnd { party }));
    feed
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use eden_client::agent_text::filter::MissionMap;
    use eden_client::eden_text::EdenText;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::StringKey;
    use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage};
    use eden_ui::game::Tree;
    use eden_ui::game::daily_quests::CellText;

    use super::{hit_and_death, team_base};
    use crate::world_ui::WorldUi;

    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use eden_base::world_types::NameContext;

    const TOKEN: u32 = 0x6174_7431;
    const PARTY: u16 = 4;
    const A: u32 = 77;
    const B: u32 = 78;

    /// A match party of two players (`428`) in an explorable area.
    fn ui_with_party(tree: &mut Tree) -> WorldUi {
        let mut ui = WorldUi::default();
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Explorable),
            ..NameContext::default()
        });
        ui.pump_items(vec![team_base(PARTY, TOKEN, "Team")], tree);
        ui.pump_party(super::members(PARTY, &[A, B]), None, tree);
        ui
    }

    /// The Observer Module on the world UI: off by default nothing counts;
    /// on (here in any explorable area), the match's parties are synced,
    /// the hit and the death feed the tracker, and the Observer Parties
    /// window lists the party and its two members. Fails when the party sync is
    /// dropped or the status words are not fed.
    #[test]
    fn the_observer_module_counts_a_match_and_lists_it() {
        let mut tree = tree();
        let mut ui = ui_with_party(&mut tree);
        ui.qol_observer(&mut tree);
        ui.pump_items(hit_and_death(A, B), &mut tree);
        assert!(ui.hud.qol_observer.stats.agent(B).is_none(), "off");
        for p in [EdenPref::ObserverModule, EdenPref::ObserverExplorable] {
            ui.set_option_pref(PrefId::Eden(p), 1);
        }
        ui.qol_observer(&mut tree);
        ui.pump_items(hit_and_death(A, B), &mut tree);
        let stats = &ui.hud.qol_observer.stats;
        assert_eq!(stats.agent(B).map(|a| a.stats.deaths), Some(1));
        assert_eq!(stats.agent(A).map(|a| a.stats.kills), Some(1));
        assert_eq!(stats.agent(A).map(|a| a.stats.damage_dealt), Some(265));
        assert_eq!(
            stats.party(u32::from(PARTY)).map(|p| (p.kills, p.deaths)),
            Some((1, 1))
        );
        assert!(ui.hud.qol_observer.window.is_none(), "hidden by default");
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverPartyWindow), 1);
        ui.qol_observer(&mut tree);
        let view = ui
            .hud
            .qol_observer
            .window
            .as_ref()
            .expect("open")
            .view(&mut tree);
        assert_eq!(view.rows.len(), 3, "the party and its two members");
        let cell = |row: usize, col: usize| {
            view.rows
                .get(row)
                .and_then(|r| r.cells.get(col))
                .cloned()
                .flatten()
        };
        assert_eq!(
            cell(0, 1),
            Some(CellText::Text("#4".to_owned())),
            "the party's row first (Prf, then Name)"
        );
        // Dmg+ (after Prf, Name and Tag, the 14th stat column): 265.
        assert_eq!(
            cell(1, 16),
            Some(CellText::Key(StringKey::Eden {
                text: EdenText::ObsNumber,
                num: Some(265),
            }))
        );
    }

    /// A party's row has its guild's name and tag (`ObservableParty`), its
    /// rows are its members: an ally of its team (`170`, a Guild Lord) is
    /// none. Fails when `party_bars` takes the team agents (a nameless fourth
    /// row).
    #[test]
    fn a_party_is_named_by_its_guild_and_lists_its_members_alone() {
        const LORD: u32 = 79;
        let text = |s: &str| eden_link::guild::EncodedText(s.encode_utf16().collect());
        let mut tree = tree();
        let mut ui = ui_with_party(&mut tree);
        ui.pump_items(
            vec![
                ItemMessage::TeamParty(MiscMessage::TeamPartyGuild {
                    a: PARTY,
                    tabard: ([0; 5], 0, 0),
                    values: [0, 0],
                    name: text("Example Guild"),
                    tag: text("EG"),
                }),
                ItemMessage::Service(CharacterMisc::TeamDisplay {
                    agent: LORD,
                    values: [TOKEN, 0x2000_0000], // a monster's class
                }),
            ],
            &mut tree,
        );
        let team = ui.party_host.party_roster(u32::from(PARTY)).expect("it").1;
        assert_eq!(team.iter().flatten().count(), 1, "the ally joined");
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverPartyWindow), 1);
        ui.qol_observer(&mut tree);
        let window = ui.hud.qol_observer.window.as_ref().expect("open");
        let view = window.view(&mut tree);
        assert_eq!(view.rows.len(), 3, "the party and its two members");
        assert_eq!(
            view.rows.first().and_then(|r| r.cells.get(1)).cloned(),
            Some(Some(CellText::Text("Example Guild [EG]".to_owned()))),
        );
    }

    /// One frame of the observed parties' HUD while observing, player `A` of
    /// the team in view.
    fn observing_frame(ui: &mut WorldUi, tree: &mut Tree) {
        use eden_client::world::AgentKind;
        use eden_world::agent_view::hud::Identity;
        let agent = eden_base::world_types::TagAgent {
            id: A,
            position: [0.0; 3],
            facing: [1.0, 0.0],
            height: 0.0,
            hovered: false,
            selected: false,
            player: true,
            name: None,
            plate: None,
            kind: None,
            pickable: true,
        };
        let identity = Identity {
            model_id: 0x3000_0001,
            kind: AgentKind::Living,
            team_token: TOKEN,
            class_flags: 0,
            primary: 0,
        };
        let mut service = eden_client::ui_strings::StringService::unavailable();
        ui.set_instance_observer(542, 1);
        ui.observed_frame(tree, &mut service, &[agent], &[(A, identity)].into(), None);
    }

    /// Observing, a party's name is the guild's plain text, and without a
    /// guild its panel's header as a string key: never the header's coded
    /// units as text. Fails when the name comes from `team_parties`' header
    /// units.
    #[test]
    fn an_observed_party_is_named_by_its_guild_else_its_panels_header() {
        let text = |s: &str| eden_link::guild::EncodedText(s.encode_utf16().collect());
        // A guild's party has flag 2 in `429`.
        for (flags, guild) in [(2, true), (0, false)] {
            let mut tree = tree();
            let mut ui = ui_with_party(&mut tree);
            let mut messages = vec![MiscMessage::TeamPartyBase {
                a: PARTY,
                b: TOKEN,
                c: flags,
                color: 1,
                territory: 1,
                name: text("Team"),
            }];
            if guild {
                messages.push(MiscMessage::TeamPartyGuild {
                    a: PARTY,
                    tabard: ([0; 5], 0, 0),
                    values: [0, 0],
                    name: text("Example Guild"),
                    tag: text("EG"),
                });
            }
            let messages = messages.into_iter().map(ItemMessage::TeamParty).collect();
            ui.pump_items(messages, &mut tree);
            observing_frame(&mut ui, &mut tree);
            let party = u32::from(PARTY);
            let header = ui.hud.observed.header_key(party);
            assert!(header.is_some(), "guild {guild}: the panel has a header");
            let want = if guild {
                Some(CellText::Text("Example Guild [EG]".to_owned()))
            } else {
                header.map(CellText::Key)
            };
            ui.set_option_pref(PrefId::Eden(EdenPref::ObserverPartyWindow), 1);
            ui.qol_observer(&mut tree);
            let window = ui.hud.qol_observer.window.as_ref().expect("open");
            let view = window.view(&mut tree);
            let name = view.rows.first().and_then(|r| r.cells.get(1)).cloned();
            assert_eq!(name.flatten(), want, "guild {guild}");
        }
    }

    /// A pick in the header's columns
    /// menu flips that column's Options switch (the one source of truth):
    /// "Prf" off, the table reopens without the column and the menu opens
    /// again where it was. Fails when the picks are not taken in the frame.
    #[test]
    fn the_header_menu_flips_a_columns_switch() {
        use eden_ui::game::GameInput;
        use eden_ui::game::widgets::drop_list::row_rect;
        let mut tree = tree();
        let mut ui = ui_with_party(&mut tree);
        for p in [
            EdenPref::ObserverModule,
            EdenPref::ObserverExplorable,
            EdenPref::ObserverPartyWindow,
        ] {
            ui.set_option_pref(PrefId::Eden(p), 1);
        }
        ui.qol_observer(&mut tree);
        let w = ui.hud.qol_observer.window.as_ref().expect("open");
        let at = tree
            .rect(w.window)
            .map(|r| [r.x + 40.0, r.y + 40.0])
            .expect("a window");
        w.ask_menu(&mut tree, at);
        ui.qol_observer(&mut tree);
        let w = ui.hud.qol_observer.window.as_ref().expect("open");
        let menu_at = w.menu_at(&tree).expect("the menu");
        let k = tree.scale().px_per_unit;
        // The menu's top-left; its rows lie from there (`row_rect`).
        let popup = eden_ui::game::Rect::new(menu_at[0], menu_at[1], 100.0, 100.0);
        // Row 1: "Prf".
        let row = row_rect(popup, 1);
        let p = [(row.x + row.w * 0.5) * k, (row.y + row.h * 0.5) * k];
        let _ = tree.input(GameInput::PointerMoved(p));
        let mut notifies = Vec::new();
        for pressed in [true, false] {
            notifies.extend(tree.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            }));
        }
        let taken = notifies
            .into_iter()
            .filter(|&n| ui.hud.qol_observer.on_notify(&mut tree, n))
            .count();
        assert_eq!(taken, 1, "the pick");
        ui.qol_observer(&mut tree);
        assert_eq!(
            ui.options
                .prefs()
                .get(PrefId::Eden(EdenPref::ObsPartyProfession)),
            0,
            "the switch flipped"
        );
        let w = ui.hud.qol_observer.window.as_ref().expect("reopened");
        let headers: Vec<EdenText> = w.columns(&mut tree).iter().map(|c| c.header).collect();
        assert!(
            !headers.contains(&EdenText::ObsHeadProfession),
            "{headers:?}"
        );
        assert_eq!(
            w.menu_at(&tree),
            Some(menu_at),
            "the menu again, where it was"
        );
    }

    /// Each party's block is `DrawHeaders`' columns in its order (Prf, Name, Tag, the stats;
    /// Rtg, Rnk and `MaxHP` while switched on); the parties side by side while the room holds
    /// them, a row per member index (a shorter party's block blank, the player numbers in the
    /// first column), else one under another; a cell is its count (KDR to two decimals).
    /// Fails when `party_view` always stacks.
    #[test]
    fn the_table_lays_gwtoolboxs_columns_side_by_side_when_there_is_room() {
        use super::{Member, Party, PartyColumns, SharedStats, party_view};
        let s = SharedStats {
            kills: 3,
            deaths: 2,
            damage_dealt: 265,
            ..SharedStats::default()
        };
        let member = |n| Member {
            name: CellText::Key(StringKey::Id(n)),
            stats: s,
            professions: Some((1, 3)),
            max_hp: Some(480),
            guild: None,
        };
        let parties = [
            Party {
                name: CellText::Text("A".to_owned()),
                totals: s,
                members: vec![member(1), member(2)],
            },
            Party {
                name: CellText::Text("B".to_owned()),
                totals: s,
                members: vec![member(3)],
            },
        ];
        let shown = PartyColumns::default();
        let wide = party_view(&parties, shown, 10_000);
        let block = 3 + 17;
        assert_eq!(wide.columns.len(), 2 * block, "two blocks");
        assert_eq!(
            wide.columns.first().map(|c| c.header),
            Some(EdenText::ObsHeadProfession)
        );
        assert_eq!(wide.rows.len(), 3, "the totals, then two member rows");
        let second = wide.rows.get(2).expect("member 2");
        assert!(second.day.is_some(), "its number");
        assert_eq!(
            second.cells.get(1).cloned().flatten(),
            Some(CellText::Key(StringKey::Id(2)))
        );
        assert!(
            second
                .cells
                .get(block..)
                .is_some_and(|b| b.iter().all(Option::is_none)),
            "B has no second member"
        );
        let first = wide.rows.get(1).expect("member 1");
        assert_eq!(
            first.cells.first().cloned().flatten(),
            Some(CellText::Text("W/Mo".to_owned()))
        );
        assert_eq!(
            first.cells.get(5).cloned().flatten(),
            Some(CellText::Key(StringKey::EdenArgs {
                text: EdenText::ObsKdr,
                nums: [1, 5, 0],
                strs: [None, None],
            })),
            "3 / 2 = 1.50"
        );
        let narrow = party_view(&parties, shown, 300);
        assert_eq!(narrow.columns.len(), block, "one block");
        assert_eq!(narrow.rows.len(), 5, "A, its two, B, its one");
        let mut off = shown;
        off.profession = false;
        off.max_hp = true;
        let view = party_view(&parties, off, 300);
        assert_eq!(
            view.columns.first().map(|c| c.header),
            Some(EdenText::ObsHeadName)
        );
        assert_eq!(
            view.columns.last().map(|c| c.header),
            Some(EdenText::ObsHeadMaxHp)
        );
    }

    /// The blocks sit side by side on a wide
    /// screen; at a width GWToolbox's widths fit but the text as drawn does
    /// not, one under another; never side by side wider than the room.
    /// Fails when `PartiesShot::fit` has no measured fallback.
    #[test]
    fn the_parties_sit_side_by_side_only_where_they_fit_as_drawn() {
        use super::{PartiesShot, Party, PartyColumns, SharedStats, room_px, side_by_side_px};
        let shown = PartyColumns::default();
        let block = shown.block().len();
        // (side by side, drawn px, room px) at `width`.
        // Parties named longer than the Name column's 200 px.
        let party = |name: &str| Party {
            name: CellText::Text(name.repeat(40)),
            totals: SharedStats::default(),
            members: Vec::new(),
        };
        let lay = |width: u32| {
            let mut tree = eden_ui::game::test_support::tree([width, 800]);
            let mut res = eden_ui::game::test_support::resources();
            eden_ui::game::test_support::insert_ascii_faces(&mut res);
            let mut shot = PartiesShot::over(&mut tree, vec![party("A"), party("B")]);
            shot.fit(&mut tree, &mut res);
            let side = shot.window.columns(&mut tree).len() > block;
            let out = (side, shot.window.content_px(&tree), room_px(&tree));
            shot.close(&mut tree);
            out
        };
        let (side, drawn, room) = lay(5000);
        assert!(side, "wide: side by side");
        assert!(f64::from(drawn) <= f64::from(room));
        let estimate = side_by_side_px(2, shown);
        assert!(
            f64::from(drawn) > f64::from(estimate),
            "the text grows the columns"
        );
        // A width whose room lies between the estimate and the drawn width.
        let margin = 5000_u32.saturating_sub(room);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a screen width, px"
        )]
        let between =
            (f64::from(estimate).midpoint(f64::from(drawn)) as u32).saturating_add(margin);
        let (side, drawn, room) = lay(between);
        assert!(room >= estimate, "{room} px holds the estimate");
        assert!(!side, "stacked: {drawn} px drawn in {room} px");
        assert!(!lay(1280).0, "narrow: stacked");
    }

    /// The guild columns (`DrawPartyMember` /
    /// `DrawParty`): a member's `[TAG]`, rating and rank, blank without a
    /// guild; the party's row no tag (it is in the name) but its first
    /// member's guild's rating and rank. Fails when `guild_cells` reads the
    /// member's guild on the party row.
    #[test]
    fn the_guild_columns_show_a_members_tag_rating_and_rank() {
        use super::{Member, MemberGuild, Party, PartyColumns, SharedStats, party_view};
        let member = |n, guild| Member {
            name: CellText::Key(StringKey::Id(n)),
            stats: SharedStats::default(),
            professions: None,
            max_hp: None,
            guild,
        };
        let eg = MemberGuild {
            tag: "EG".to_owned(),
            rating: 1200,
            rank: 7,
        };
        let parties = [Party {
            name: CellText::Text("Team [EG]".to_owned()),
            totals: SharedStats::default(),
            members: vec![member(1, Some(eg)), member(2, None)],
        }];
        let shown = PartyColumns {
            profession: false,
            guild: [true; 3],
            ..PartyColumns::default()
        };
        let view = party_view(&parties, shown, 10_000);
        let headers: Vec<EdenText> = view.columns.iter().take(4).map(|c| c.header).collect();
        assert_eq!(
            headers,
            [
                EdenText::ObsHeadName,
                EdenText::ObsHeadGuildTag,
                EdenText::ObsHeadGuildRating,
                EdenText::ObsHeadGuildRank
            ]
        );
        let guild = |row: usize| -> Vec<Option<CellText>> {
            view.rows
                .get(row)
                .map_or_default(|r| r.cells.iter().skip(1).take(3).cloned().collect())
        };
        let n = |num| {
            Some(CellText::Key(StringKey::Eden {
                text: EdenText::ObsNumber,
                num: Some(num),
            }))
        };
        assert_eq!(guild(0), [None, n(1200), n(7)], "the party's row");
        assert_eq!(
            guild(1),
            [Some(CellText::Text("[EG]".to_owned())), n(1200), n(7)]
        );
        assert_eq!(guild(2), [None, None, None], "no guild");
    }
}
