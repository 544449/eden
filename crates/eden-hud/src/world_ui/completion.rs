//! GWToolbox's Completion window
//! (`eden_client::completion`) in the world. Only a click on a map sends
//! something, its travel.
//!
//! - **The record**: about once a second ([`CAPTURE_FRAMES`]) the playing
//!   character's mission, vanquish and unlocked bits (the maps'), learned
//!   skills (the skills window's `219`) and heroes (the party's `115`) are
//!   OR-ed into its record (GWToolbox re-reads on map load and on the complete
//!   / skills messages; the OR makes the extra reads harmless). After a
//!   character change an input is taken only once it differs from what the last
//!   character left (a stale world is not credited to the new character).
//! - **The file**: `Completion/<key>.txt` under Eden's local data
//!   directory, `<key>` the account inventory's digest of the account
//!   `Guid`; written when a record gained a bit. A test build touches no
//!   file. Never `eden.container`, no name in a path or a log.
//! - **The window** (`EdenCompletionWindow`, hidden by default) is the table
//!   window (`DailyQuestsWindow::open_titled`): a character row (its click
//!   shows the next kept character, GWToolbox's "Choose Character"), then
//!   each section's campaigns and entries in four columns (normal mode, its
//!   bonus, hard mode, its bonus). `EdenCompletionHideDone` hides what is
//!   done. Its close box turns the option off. A "Hard
//!   mode" box above the header swaps the map rows' marks to the hard-mode
//!   set ([`map_icons`]); the rows scale with the interface size ([`row_px`]).
//! - A click on a skill, a hero, a hat or a Hall of Monuments entry opens its
//!   wiki page ([`EntryLink`]; `OnClick` of each). A click on a mission, a
//!   vanquish or an outpost travels to the nearest unlocked outpost
//!   (`Mission::OnClick`, all three), as `/tp` does; while another character
//!   is shown it rerolls to that one and travels there.
//! - With `EdenCompletionThisAccount` off
//!   (GWToolbox's `only_show_account_chars`, on) the character row also steps
//!   through the other accounts' characters (their files in the directory,
//!   read with the account's; this account's name wins a clash).
//!
//! Eden-original glue; the rules are `eden_client::completion`'s.

use eden_client::agent_text::filter::MissionMap;
use eden_client::completion::{self, AreaRow, Areas, COLUMNS, Completion, Entry, Line, Section};
use eden_client::daily_quests::WikiName;
use eden_client::eden_text::{EdenText, resolve_words};
use eden_client::maps::world_map::icons::MissionBits;
use eden_client::options::{EdenPref, PrefId};
use eden_client::quest_path::qol::{hero_url, page_url, skill_url};
use eden_client::session::flow::AccountId;
use eden_client::skill::{SkillData, SkillId};
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_ui::game::daily_quests::{Column, DailyQuestsWindow, DailyView, DayRow};
use eden_ui::game::{Notify, Tree};

/// The Completion window's hide switches out of the Options
/// rows: GWToolbox's per-section boxes, each also set by Eden's
/// `EdenCompletionHideDone` (all sections, OURS).
fn completion_hide(get: impl Fn(EdenPref) -> u32) -> completion::Hide {
    let all = get(EdenPref::CompletionHideDone) != 0;
    let on = |p| all || get(p) != 0;
    completion::Hide {
        missions: on(EdenPref::CompletionHideMissions),
        vanquishes: on(EdenPref::CompletionHideVanquishes),
        skills: on(EdenPref::CompletionHideSkills),
        heroes: all,
        // `hide_account_unlocked_skills` (not in "hide done": GWToolbox's
        // own box only).
        unlocked_skills: get(EdenPref::CompletionHideUnlocked) != 0,
        // `hide_unlocked_achievements`.
        achievements: all || get(EdenPref::CompletionHideAchievements) != 0,
        // `hide_collected_hats`.
        hats: all || get(EdenPref::CompletionHideHats) != 0,
    }
}

use super::account_inv::{account_file, other_files, read, root};
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;

/// The directory's name in Eden's local data directory.
pub(crate) const DIR: &str = "Completion";
/// Frames between two reads of the inputs.
pub(crate) const CAPTURE_FRAMES: u32 = 60;
/// The window's frame name.
pub(crate) const FRAME_NAME: &str = "EdenCompletion";
/// The name column's width, px.
const NAME_PX: u32 = 280;
/// A state column's width, px.
const CELL_PX: u32 = 120;
/// A row's height, px: GWToolbox's list row
/// (`Mission::Draw`, `CompletionWindow.cpp` 817-841: `icon_size` 48 halved,
/// at font scale 1), its icon that square.
const ROW_PX: u32 = 24;
/// The state columns' headers.
const COLUMN_TEXTS: [EdenText; COLUMNS] = [
    EdenText::CompletionNormal,
    EdenText::CompletionBonus,
    EdenText::CompletionHard,
    EdenText::CompletionHardBonus,
];

/// What a row's click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryLink {
    /// Travels to the nearest unlocked outpost of this map.
    Travel(u32),
    /// `Game_link:Skill_<id>`.
    Skill(u32),
    /// `Game_link:Hero_<id>`.
    Hero(u32),
    /// The page of this English name.
    Named(&'static str),
    /// The page of this hat's name (`hats::NAMES` index).
    Hat(usize),
}

/// The wiki's page for `name`; none for an empty one.
fn name_page(name: &str) -> Option<String> {
    (!name.is_empty()).then(|| page_url(name))
}

/// What the last character left in the inputs, at a character change.
#[derive(Debug, Default)]
struct Stale {
    bits: Option<MissionBits>,
    #[allow(clippy::option_option, reason = "not read / none learned / the list")]
    learned: Option<Option<Vec<u32>>>,
    heroes: Option<Vec<u32>>,
}

/// The window's state.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent host switches")]
pub(crate) struct CompletionHost {
    account: Option<AccountId>,
    all: Completion,
    /// Whether the account's file did not read: then not saved over.
    held: Held,
    /// The other accounts' characters (read with the account's).
    others: Completion,
    /// `only_show_account_chars` (the view was built with it).
    this_account: bool,
    /// The account's unlocked skills the view was built with.
    unlocked: std::collections::BTreeSet<u32>,
    /// Each character's Hall of Monuments, as fetched
    /// this session (by name).
    hom: std::collections::BTreeMap<String, eden_client::web_feeds::hom::Hom>,
    /// The character the record was last taken for.
    playing: Option<Vec<u16>>,
    stale: Stale,
    /// The character shown (`chosen_player_name`; `None`: the playing one).
    chosen: Option<Vec<u16>>,
    areas: Option<Areas>,
    frames: u32,
    window: Option<DailyQuestsWindow>,
    /// The view needs building again.
    dirty: bool,
    /// The hide options the view was built with.
    hide: completion::Hide,
    /// The pref `HdUi` the view was built with.
    hd_ui: bool,
    clicked: bool,
    closed: bool,
    /// The shown character's name text.
    wire: Option<(Vec<u16>, WireHandle)>,
    shot: bool,
    /// The heroes whose portrait image is in the resources
    /// (`eden_client::web_feeds::hero_portraits::image_id`).
    portraits: std::collections::BTreeSet<u32>,
    /// The heroes whose rows the last view showed.
    hero_rows: Vec<u32>,
    /// What each of the last view's rows does, in row order.
    links: Vec<Option<EntryLink>>,
    /// The "Hard mode" box (GWToolbox's `hard_mode`, not
    /// kept: off at each start).
    hard_mode: bool,
    /// The row height the view was built with ([`row_px`]).
    row_px: u32,
    /// The NPC dialog generation and option count last read for the
    /// Festival Hat Keeper's buttons (an appended option keeps the generation).
    hat_dialog: Option<(u32, usize)>,
    /// The map (`GW::Map::GetMapID`), for the dedications' Hall check.
    mission: Option<u32>,
    /// Each hat's name text (`hats::NAMES` order), submitted once.
    hat_names: Vec<Option<WireHandle>>,
    /// Each minipet's (`minipets::NAMES` order), submitted once.
    minipet_names: Vec<Option<WireHandle>>,
    /// The language the view was built with (a heading without a client
    /// string is plain text).
    language: Option<Language>,
    /// What the last write would have written (a test build's disk).
    #[cfg(test)]
    written: Option<String>,
}

/// A row's height (and its icon's side), px, at the
/// interface size's `chrome` factor (`UiScale::chrome`, 1 at Normal):
/// [`ROW_PX`] scaled as GWToolbox scales its rows by `FontScale()`.
fn row_px(chrome: f32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a few tens of px, chrome positive"
    )]
    let px = (ROW_PX as f32 * chrome).round().max(1.0) as u32;
    px
}

/// Each `EHero`'s name id (`eden_client::party::hero_name_ids`).
#[expect(
    clippy::unnecessary_wraps,
    reason = "callers chain it with ? beside other lookups"
)]
pub(super) fn hero_names() -> Option<&'static [u32]> {
    Some(eden_client::party::hero_name_ids())
}

/// The area rule's map columns out of the exe's tables.
fn area_rows(missions: &MissionNames) -> Vec<AreaRow> {
    let tables = eden_maps::maps_hud::map_tables();
    (0..missions.len())
        .map(|m| {
            let m16 = u16::try_from(m).unwrap_or(u16::MAX);
            let (kind, flags) = missions.kind_flags(m16).unwrap_or_default();
            AreaRow {
                campaign: missions.chapter(m16).unwrap_or_default(),
                region: missions.region(m16).unwrap_or_default(),
                kind,
                flags,
                thumbnail: tables.thumbnails.get(m).copied().unwrap_or_default(),
                name_id: missions.name_id(m16).unwrap_or_default(),
            }
        })
        .collect()
}

/// GWToolbox's `WorldMapIcon` file ids
/// (`CompletionWindow_Constants.h` 13–60), the base icons only.
mod map_icon {
    pub(super) const KRYTA_MISSION: u32 = 0x2_AC23;
    pub(super) const KRYTA_CITY: u32 = 0x2_AC2F;
    pub(super) const KRYTA_OUTPOST: u32 = 0x2_AC2D;
    pub(super) const CANTHA_MISSION: u32 = 0x2_AC35;
    pub(super) const CANTHA_CITY: u32 = 0x2_AC43;
    pub(super) const CANTHA_OUTPOST: u32 = 0x2_AC41;
    pub(super) const ELONA_MISSION: u32 = 0x3_8048;
    pub(super) const ELONA_CITY: u32 = 0x3_22AD;
    pub(super) const ELONA_OUTPOST: u32 = 0x3_22AB;
    pub(super) const TORMENT_MISSION: u32 = 0x3_8058;
    pub(super) const TORMENT_CITY: u32 = 0x3_22B1;
    pub(super) const TORMENT_OUTPOST: u32 = 0x3_22AF;
    pub(super) const EOTN_DUNGEON: u32 = 0x5_0830;
    pub(super) const EOTN_MISSION: u32 = 0x5_0831;
    pub(super) const HARD_MODE: u32 = 0x4_5563;
    // The completion marks (same enum).
    pub(super) const KRYTA_PRIMARY: u32 = 0x2_AC27;
    pub(super) const KRYTA_SECONDARY: u32 = 0x2_AC29;
    pub(super) const CANTHA_PRIMARY: u32 = 0x2_AC39;
    pub(super) const CANTHA_EXPERT: u32 = 0x2_AC3B;
    pub(super) const CANTHA_MASTER: u32 = 0x2_AC3D;
    pub(super) const ELONA_PRIMARY: u32 = 0x3_804C;
    pub(super) const ELONA_EXPERT: u32 = 0x3_804E;
    pub(super) const ELONA_MASTER: u32 = 0x3_8050;
    pub(super) const HARD_MODE_ALL: u32 = 0x4_556D;
    // The "Hard mode" box's set (same enum).
    pub(super) const HARD_MODE_PRIMARY: u32 = 0x4_5567;
    pub(super) const HARD_MODE_EXPERT: u32 = 0x4_5569;
    pub(super) const HARD_MODE_MASTER: u32 = 0x4_556B;
    pub(super) const EOTN_HARD_MODE_DUNGEON: u32 = 0x5_0832;
    pub(super) const EOTN_HARD_MODE_MISSION: u32 = 0x5_0833;
}

/// GWCA `Continent` values.
mod continent {
    pub(super) const KRYTA: u32 = 0;
    pub(super) const CANTHA: u32 = 2;
    pub(super) const ELONA: u32 = 4;
    pub(super) const REALM_OF_TORMENT: u32 = 5;
}

/// GWCA `RegionType` values this rule reads beyond
/// `completion::data::region_type`'s.
mod region_extra {
    pub(super) const EOTN_MISSION: u32 = 17;
    pub(super) const DUNGEON: u32 = 18;
}

/// A map row's icon, GWToolbox's `GetOutpostIcons`
/// (`CompletionWindow.cpp` 95–255) by continent and region type: an
/// explorable area the Hard Mode helm; a mission, a city, an outpost or a
/// challenge its continent's world-map icon; the Eye of the North's
/// dungeons and missions theirs. One icon, the base one; GWToolbox stacks the
/// completion overlays (primary / expert / master) and the hard mode set on
/// top, which the row's columns already show.
fn map_icon(continent: u32, kind: u32) -> Option<u32> {
    use completion::data::region_type as rt;
    use map_icon as i;
    if kind == rt::EXPLORABLE_ZONE {
        return Some(i::HARD_MODE);
    }
    let mission = matches!(kind, rt::MISSION_OUTPOST | rt::COOPERATIVE_MISSION);
    let outpost = matches!(kind, rt::OUTPOST | rt::CHALLENGE);
    let city = kind == rt::CITY;
    let pick = |m, c, o| {
        if mission {
            Some(m)
        } else if city {
            Some(c)
        } else if outpost {
            Some(o)
        } else {
            None
        }
    };
    match continent {
        continent::KRYTA => match kind {
            region_extra::DUNGEON => Some(i::EOTN_DUNGEON),
            region_extra::EOTN_MISSION => Some(i::EOTN_MISSION),
            _ => pick(i::KRYTA_MISSION, i::KRYTA_CITY, i::KRYTA_OUTPOST),
        },
        continent::CANTHA => pick(i::CANTHA_MISSION, i::CANTHA_CITY, i::CANTHA_OUTPOST),
        continent::ELONA => pick(i::ELONA_MISSION, i::ELONA_CITY, i::ELONA_OUTPOST),
        continent::REALM_OF_TORMENT => {
            pick(i::TORMENT_MISSION, i::TORMENT_CITY, i::TORMENT_OUTPOST)
        }
        _ => None,
    }
}

/// A map row's icon stack in draw order and its sheet
/// frame, GWToolbox's `GetOutpostIcons` with `GetMissionState`
/// (`ToolboxUtils.cpp` 978-1012), normal mode. `done` is the row's columns
/// (normal, bonus, hard, hard bonus; `None`: not shown).
///
/// - A mission (all columns shown): Prophecies' primary = done and
///   secondary = bonus, drawn UNDER the mission icon; Factions' and
///   Nightfall's primary = done or bonus, expert = done, master = bonus,
///   drawn over it (the Realm of Torment with Elona's marks).
/// - An Eye of the North mission or dungeon: its sheet's second sprite once
///   done (`EotNMission::CheckProgress`).
/// - A vanquish (the hard column alone): the gold helm once vanquished
///   (`Vanquish::CheckProgress`, state 7).
/// - An outpost: the base icon alone.
///
/// With `hard_mode` (the window's "Hard mode" box,
/// GWToolbox's `hard_mode`, `CompletionWindow.cpp` 940-958) a mission's and
/// an Eye of the North row's state is read from the hard columns, an Eye of
/// the North sheet is its hard-mode one, and a mission's stack is the helm
/// set (`hardModeMissionIcons`, 104-124: the marks, then the gold helm when
/// all are done, else the plain helm; no master mark in Kryta). A vanquish,
/// an outpost and a city are the same in both modes.
fn map_icons(
    continent: u32,
    campaign: u32,
    kind: u32,
    done: [Option<bool>; COLUMNS],
    hard_mode: bool,
) -> (Vec<u32>, u32) {
    use completion::data::campaign as camp;
    use completion::data::region_type as rt;
    use map_icon as i;
    let Some(base) = map_icon(continent, kind) else {
        return (Vec::new(), 0);
    };
    let [normal, bonus, hard, hard_bonus] = done;
    let Some(complete) = normal else {
        // A vanquish row.
        let helm = if hard == Some(true) {
            i::HARD_MODE_ALL
        } else {
            base
        };
        return (vec![helm], 0);
    };
    let Some(bonus) = bonus else {
        return (vec![base], 0);
    };
    let (complete, bonus) = if hard_mode {
        (hard.unwrap_or(false), hard_bonus.unwrap_or(false))
    } else {
        (complete, bonus)
    };
    if matches!(kind, region_extra::DUNGEON | region_extra::EOTN_MISSION) {
        let sheet = match (hard_mode, kind) {
            (false, _) => base,
            (true, region_extra::DUNGEON) => i::EOTN_HARD_MODE_DUNGEON,
            (true, _) => i::EOTN_HARD_MODE_MISSION,
        };
        return (vec![sheet], u32::from(complete));
    }
    let (primary, expert, master) = if matches!(campaign, camp::FACTIONS | camp::NIGHTFALL) {
        (complete || bonus, complete, bonus)
    } else {
        (complete, bonus, false)
    };
    if hard_mode && matches!(kind, rt::MISSION_OUTPOST | rt::COOPERATIVE_MISSION) {
        let has_master = continent != continent::KRYTA;
        let mut out: Vec<u32> = [
            (i::HARD_MODE_PRIMARY, primary),
            (i::HARD_MODE_EXPERT, expert),
            (i::HARD_MODE_MASTER, has_master && master),
        ]
        .into_iter()
        .filter_map(|(m, on)| on.then_some(m))
        .collect();
        let all = if has_master {
            master
        } else {
            primary && expert
        };
        out.push(if all { i::HARD_MODE_ALL } else { i::HARD_MODE });
        return (out, 0);
    }
    let marks = match continent {
        continent::KRYTA => {
            let mut out = Vec::new();
            if primary {
                out.push(i::KRYTA_PRIMARY);
            }
            if expert {
                out.push(i::KRYTA_SECONDARY);
            }
            out.push(base);
            return (out, 0);
        }
        continent::CANTHA => [i::CANTHA_PRIMARY, i::CANTHA_EXPERT, i::CANTHA_MASTER],
        _ => [i::ELONA_PRIMARY, i::ELONA_EXPERT, i::ELONA_MASTER],
    };
    let mut out = vec![base];
    out.extend(
        marks
            .into_iter()
            .zip([primary, expert, master])
            .filter_map(|(m, on)| on.then_some(m)),
    );
    (out, 0)
}

/// A section's heading text.
const fn section_text(s: Section) -> EdenText {
    match s {
        Section::Outposts => EdenText::CompletionOutposts,
        Section::Missions => EdenText::CompletionMissions,
        Section::Vanquishes => EdenText::CompletionVanquishes,
        Section::PveSkills => EdenText::CompletionPveSkills,
        Section::EliteSkills => EdenText::CompletionEliteSkills,
        Section::Heroes => EdenText::CompletionHeroes,
    }
}

/// A campaign's heading as `Draw` labels its `CollapsingHeader` (2283-2431):
/// the client's campaign name (`Resources::GetCampaignName`), then
/// "(x of y unlocked)" for the outposts or "(x of y completed)", then the
/// share as `%.0f%%`.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the heading builders share one shape"
)]
fn campaign_heading(section: Section, c: u32, complete: u32, total: u32) -> Option<StringKey> {
    let text = if section == Section::Outposts {
        EdenText::CompletionCampaignUnlocked
    } else {
        EdenText::CompletionCampaign
    };
    Some(StringKey::EdenIds {
        text,
        nums: [complete, total, percent(complete, total), 0, 0],
        ids: [completion::data::campaign::name_id(c), None],
    })
}

/// `%.0f` of `part / whole * 100` (printf's round half to even); 0 for
/// nothing (GWToolbox prints `nan` there, never reached: an empty campaign
/// has no heading).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "whole is not zero here"
)]
fn percent(part: u32, whole: u32) -> u32 {
    if whole == 0 {
        return 0;
    }
    let scaled = u64::from(part).saturating_mul(100);
    let whole = u64::from(whole);
    let (q, r) = (scaled / whole, scaled % whole);
    let twice = r.saturating_mul(2);
    let up = twice > whole || (twice == whole && q % 2 == 1);
    u32::try_from(q.saturating_add(u64::from(up))).unwrap_or(u32::MAX)
}

/// An Eden text key.
#[allow(clippy::unnecessary_wraps, reason = "the cells' optional key")]
const fn eden(text: EdenText, num: Option<u32>) -> Option<StringKey> {
    Some(StringKey::Eden { text, num })
}

impl CompletionHost {
    /// The map joined (`None` before one).
    pub(crate) const fn set_mission(&mut self, mission: Option<u32>) {
        self.mission = mission;
    }

    /// The playing character's record, if taken.
    pub(crate) fn playing_record(&self) -> Option<&completion::CharacterCompletion> {
        self.all.characters.get(self.playing.as_ref()?)
    }

    /// The logged-in account: its file read.
    fn set_account(&mut self, account: AccountId) {
        self.account = Some(account);
        let dir = root(DIR);
        self.others = Completion::default();
        for path in dir
            .as_ref()
            .map_or_default(|r| other_files(r, &account_file(r, account)))
        {
            let Some(text) = read(&path, completion::MAX_FILE_BYTES) else {
                continue;
            };
            match Completion::decode(&text) {
                Ok(c) => {
                    for (name, record) in c.characters {
                        self.others.characters.entry(name).or_insert(record);
                    }
                }
                Err(e) => eden_base::report(&format_args!("{}: {e}", path.display())),
            }
        }
        self.held = Held::default();
        self.all = dir
            .and_then(|r| {
                self.held.load(
                    &account_file(&r, account),
                    completion::MAX_FILE_BYTES,
                    Completion::decode,
                )
            })
            .unwrap_or_default();
        self.dirty = true;
    }

    /// The records to their file.
    fn save(&mut self) {
        if let (Some(account), Some(r)) = (self.account, root(DIR)) {
            // Once a held file reads, its record is taken in and the next
            // capture saves over it.
            match self.held.before_save(
                &account_file(&r, account),
                completion::MAX_FILE_BYTES,
                Completion::decode,
            ) {
                Saved::Unreadable(_) => return,
                Saved::Loaded(c) => {
                    self.all = c;
                    return;
                }
                Saved::Absent => {}
            }
        }
        let text = self.all.encode();
        #[cfg(test)]
        {
            self.written = Some(text.clone());
        }
        if let (Some(account), Some(r)) = (self.account, root(DIR)) {
            write(&account_file(&r, account), &text);
        }
    }

    /// The shot page: an invented character, the window open.
    pub(crate) fn open_shot(&mut self) {
        let name: Vec<u16> = "Alpha".encode_utf16().collect();
        let mut all = Completion::default();
        if let Some(c) = all.character_mut(&name) {
            *c = completion::shot_character();
        }
        self.all = all;
        self.chosen = Some(name);
        self.shot = true;
        self.dirty = true;
    }

    /// Closes the window (a shot page's reset).
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.shot = false;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// One input read: `bits`, `learned` and `heroes` into `character`'s
    /// record; `true` when it gained a bit.
    fn capture(
        &mut self,
        character: &[u16],
        bits: &MissionBits,
        learned: Option<Vec<u32>>,
        heroes: Vec<u32>,
    ) -> bool {
        if self.playing.as_deref() != Some(character) {
            if self.playing.is_some() {
                self.stale = Stale {
                    bits: Some(bits.clone()),
                    learned: Some(learned.clone()),
                    heroes: Some(heroes.clone()),
                };
            }
            self.playing = Some(character.to_vec());
            self.dirty = true;
        }
        let stale = &mut self.stale;
        if stale.bits.as_ref().is_some_and(|b| b != bits) {
            stale.bits = None;
        }
        if stale.learned.as_ref().is_some_and(|l| *l != learned) {
            stale.learned = None;
        }
        if stale.heroes.as_ref().is_some_and(|h| *h != heroes) {
            stale.heroes = None;
        }
        let (fresh_bits, fresh_learned, fresh_heroes) = (
            stale.bits.is_none(),
            stale.learned.is_none(),
            stale.heroes.is_none(),
        );
        let Some(c) = self.all.character_mut(character) else {
            return false;
        };
        let mut changed = false;
        if fresh_bits {
            changed |= c.merge_bits(bits);
        }
        if fresh_learned && let Some(l) = learned {
            changed |= c.merge_skills(l);
        }
        if fresh_heroes {
            changed |= c.merge_heroes(heroes);
        }
        changed
    }

    /// The playing character's kept skill bits (GWToolbox's
    /// `GetCharacterCompletion(my_name)->skills`); `None` without a record.
    pub(super) fn playing_skills(&self) -> Option<&[u32]> {
        let name = self.playing.as_ref()?;
        self.all.characters.get(name).map(|c| c.skills.as_slice())
    }

    /// The character shown: the chosen one, else the playing one.
    fn shown(&self) -> Option<&[u16]> {
        self.chosen.as_deref().or(self.playing.as_deref())
    }

    /// `name`'s record: this account's, else (with
    /// `only_show_account_chars` off) another account's.
    fn record_of(&self, name: &[u16]) -> Option<&completion::CharacterCompletion> {
        self.all.characters.get(name).or_else(|| {
            (!self.this_account)
                .then(|| self.others.characters.get(name))
                .flatten()
        })
    }

    /// The next kept character after the shown one (wrapping); the
    /// other accounts' after this one's unless `only_show_account_chars`.
    fn next_character(&mut self) {
        let mut keys: Vec<&Vec<u16>> = self.all.characters.keys().collect();
        if !self.this_account {
            keys.extend(
                self.others
                    .characters
                    .keys()
                    .filter(|k| !self.all.characters.contains_key(*k)),
            );
        }
        let at = self
            .shown()
            .and_then(|s| keys.iter().position(|k| k.as_slice() == s));
        let next = at
            .map_or(0, |i| i.saturating_add(1))
            .checked_rem(keys.len())
            .unwrap_or(0);
        self.chosen = keys.get(next).map(|k| (*k).clone());
        self.dirty = true;
    }

    /// The window's view of the shown character.
    fn view(&mut self, service: &mut StringService, skills: Option<&SkillData>) -> DailyView {
        let missions = eden_base::game_tables::exe_tables().0;
        let areas = self
            .areas
            .get_or_insert_with(|| Areas::from_rows(&area_rows(&missions)))
            .clone();
        let name = self.shown().map(<[u16]>::to_vec);
        let record = name
            .as_ref()
            .and_then(|n| self.record_of(n))
            .cloned()
            .unwrap_or_default();
        let mut rows = vec![self.character_row(service, name.as_deref())];
        let lines = completion::lines_unlocked(&record, &areas, self.hide, &self.unlocked);
        // The shown heroes, whose portraits are wanted.
        self.hero_rows = lines
            .iter()
            .filter_map(|l| match l {
                Line::Entry {
                    entry: Entry::Hero(h),
                    ..
                } => Some(*h),
                _ => None,
            })
            .collect();
        // The character row's click is its own.
        self.links = vec![None];
        self.links.extend(lines.iter().map(|l| match l {
            Line::Entry { entry, .. } => match *entry {
                Entry::Skill(s) => Some(EntryLink::Skill(s)),
                Entry::Hero(h) => Some(EntryLink::Hero(h)),
                Entry::Map(m) => Some(EntryLink::Travel(m)),
            },
            _ => None,
        }));
        let portraits = &self.portraits;
        let (hard_mode, hd_ui) = (self.hard_mode, self.hd_ui);
        rows.extend(
            lines
                .into_iter()
                .map(|l| line_row(l, &missions, (skills, hd_ui), portraits, hard_mode)),
        );
        // The festival hats (`Draw` 2450–2530),
        // before the Hall of Monuments.
        if self.hat_names.is_empty() {
            self.hat_names = submit_names(service, completion::hats::NAMES.iter().copied());
        }
        let names = &self.hat_names;
        let hats = completion::hats::lines(&record.hats, self.hide.hats);
        self.links.extend(hats.iter().map(|l| match *l {
            completion::hats::HatLine::Hat { index, .. } => Some(EntryLink::Hat(index)),
            completion::hats::HatLine::Header { .. } => None,
        }));
        rows.extend(hats.into_iter().map(|line| hat_row(line, names)));
        // The Hall of Monuments, last (GWToolbox's
        // `DrawHallOfMonuments` after the other sections).
        rows.extend(self.hall_rows(service, name.as_deref(), &record.minipets));
        DailyView {
            date_px: NAME_PX,
            columns: COLUMN_TEXTS
                .iter()
                .map(|&header| Column {
                    header,
                    width_px: CELL_PX,
                })
                .collect(),
            rows,
            line_px: self.row_px,
        }
    }

    /// The Hall of Monuments' rows for the character `name`, and their links.
    fn hall_rows(
        &mut self,
        service: &mut StringService,
        name: Option<&[u16]>,
        minipets: &[u32],
    ) -> Vec<DayRow> {
        if self.minipet_names.is_empty() {
            let names = completion::minipets::NAMES.iter().map(|n| n.0);
            self.minipet_names = submit_names(service, names);
        }
        let hom = name.and_then(|n| self.hom.get(&String::from_utf16_lossy(n)));
        let hom = completion::hom_lines(hom, minipets, self.hide.achievements);
        self.links.extend(hom.iter().map(|l| match *l {
            completion::HomLine::Entry { name, .. } => Some(EntryLink::Named(name)),
            completion::HomLine::Header { .. } => None,
        }));
        let language = service.language();
        hom.iter()
            .map(|l| hom_row(l, &self.minipet_names, language))
            .collect()
    }

    /// The character row: the name, then "Next character".
    fn character_row(&mut self, service: &mut StringService, name: Option<&[u16]>) -> DayRow {
        let key = name.and_then(|n| {
            if let Some((kept, h)) = self.wire.as_ref()
                && kept.as_slice() == n
            {
                return Some(StringKey::Wire(*h));
            }
            let h = service.submit_wire(completion::character_wire(n)?);
            if let Some((_, old)) = self.wire.replace((n.to_vec(), h)) {
                service.release(old);
            }
            Some(StringKey::Wire(h))
        });
        let mut cells = vec![None; COLUMNS];
        if let Some(first) = cells.first_mut() {
            *first = eden(EdenText::CompletionNext, None);
        }
        plain_row(key, String::new(), cells)
    }
}

/// A table row of `cells`, without an icon or layers.
fn plain_row(day: Option<StringKey>, date: String, cells: Vec<Option<StringKey>>) -> DayRow {
    DayRow {
        day,
        date,
        cells: cells.into_iter().map(|c| c.map(Into::into)).collect(),
        icon: None,
        skill_border: None,
        layers: Vec::new(),
        frame: 0,
    }
}

/// A hat's or a monument line's row: `done` marked in the first column.
fn marked_row(day: Option<StringKey>, date: String, done: bool) -> DayRow {
    let mut cells = vec![None; COLUMNS];
    if done && let Some(first) = cells.first_mut() {
        *first = eden(EdenText::CompletionDone, None);
    }
    plain_row(day, date, cells)
}

/// Coded names handed to the string service, in order.
fn submit_names<'a>(
    service: &mut StringService,
    names: impl Iterator<Item = &'a [u16]>,
) -> Vec<Option<WireHandle>> {
    names
        .map(|n| eden_client::agent_text::names::wire_name(n).map(|w| service.submit_wire(w)))
        .collect()
}

/// A festival-hat line as a table row: a
/// heading's counts (`"Halloween Hats (2 of 13 collected) - 15%"`), a hat's
/// name (its coded name, `names`) with the done mark.
fn hat_row(line: completion::hats::HatLine, names: &[Option<WireHandle>]) -> DayRow {
    use completion::hats::HatLine;
    let (day, date, done) = match line {
        HatLine::Header {
            festival,
            done,
            total,
        } => {
            let pct = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            let key = StringKey::EdenIds {
                text: EdenText::CompletionHats,
                nums: [done, total, pct, 0, 0],
                ids: [Some(festival.name_id()), None],
            };
            (Some(key), String::new(), false)
        }
        HatLine::Hat { index, done } => match names.get(index).copied().flatten() {
            Some(h) => (Some(StringKey::Wire(h)), String::new(), done),
            None => (None, format!("  #{index}"), done),
        },
    };
    marked_row(day, date, done)
}

/// A Hall of Monuments line as a table row: a header's
/// counts (`"Valor (2 of 8 points gained, 1 of 33 dedicated) - 3%"`), an
/// entry's name (a minipet's out of `minipets`) with the done mark.
fn hom_row(
    line: &completion::HomLine,
    minipets: &[Option<WireHandle>],
    language: Language,
) -> DayRow {
    use completion::HomName;
    let (day, date, done) = match *line {
        completion::HomLine::Header {
            monument,
            points,
            done,
            total,
        } => {
            let pct = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            let text = EdenText::CompletionMonument;
            let nums = [points, monument.total_points(), done, total, pct];
            if let Some(id) = monument.name_id() {
                let ids = [Some(id), None];
                let key = StringKey::EdenIds { text, nums, ids };
                (Some(key), String::new(), false)
            } else {
                let words = [monument.name(), ""];
                (None, resolve_words(text, nums, words, language), false)
            }
        }
        completion::HomLine::Entry { name, shown, done } => {
            let key = match shown {
                HomName::Client(id) => Some(StringKey::Id(id)),
                HomName::Minipet(i) => minipets.get(i).copied().flatten().map(StringKey::Wire),
                HomName::English => None,
            };
            let date = key.map_or_else(|| format!("  {name}"), |_| String::new());
            (key, date, done)
        }
    };
    marked_row(day, date, done)
}

/// One line as a table row; `hd_ui`: a skill's HD icon where it has one.
fn line_row(
    line: Line,
    missions: &MissionNames,
    (skills, hd_ui): (Option<&SkillData>, bool),
    portraits: &std::collections::BTreeSet<u32>,
    hard_mode: bool,
) -> DayRow {
    match line {
        Line::Section(s) => plain_row(
            eden(section_text(s), None),
            String::new(),
            vec![None; COLUMNS],
        ),
        Line::Campaign {
            section,
            campaign,
            total,
            done,
            complete,
        } => plain_row(
            campaign_heading(
                section,
                campaign,
                if hard_mode { complete[1] } else { complete[0] },
                total,
            ),
            String::new(),
            done.iter()
                .map(|d| d.and_then(|n| eden(EdenText::CompletionCount, Some(n))))
                .collect(),
        ),
        Line::Entry { entry, done } => {
            let (id, name) = match entry {
                Entry::Map(m) => (m, u16::try_from(m).ok().and_then(|m| missions.name_id(m))),
                Entry::Skill(s) => (s, skills.and_then(|d| d.get(SkillId(s))).map(|r| r.name_id)),
                Entry::Hero(h) => (
                    h,
                    usize::try_from(h)
                        .ok()
                        .and_then(|i| hero_names()?.get(i).copied()),
                ),
            };
            let key = name.filter(|&n| n != 0).map(StringKey::Id);
            let date = if key.is_some() {
                String::new()
            } else {
                id.to_string()
            };
            // A skill row's icon, the skill's own `.dat`
            // icon (GWToolbox `GetSkillImage`, `CompletionWindow.cpp` 1134);
            // a map row's world-map icon ([`map_icon`]). The heroes' portraits
            // are a network fetch. A map row's stack ([`map_icons`]).
            let (mut stack, frame) = match entry {
                Entry::Map(m) => u16::try_from(m)
                    .ok()
                    .and_then(|m| {
                        let continent = missions.continent(m)?;
                        let (kind, _) = missions.kind_flags(m)?;
                        let campaign = missions.chapter(m).unwrap_or_default();
                        Some(map_icons(continent, campaign, kind, done, hard_mode))
                    })
                    .unwrap_or_default(),
                _ => (Vec::new(), 0),
            };
            let icon = match entry {
                Entry::Skill(s) => skills.and_then(|d| d.icon_file_id(SkillId(s), hd_ui, false)),
                // The map's world-map icon, the stack's
                // first.
                Entry::Map(_) => (!stack.is_empty()).then(|| stack.remove(0)),
                // The hero's portrait, once fetched and
                // decoded (GWToolbox's `HeroUnlock::GetLoadedIcons`, 1057-1070).
                Entry::Hero(h) => portraits
                    .contains(&h)
                    .then(|| eden_client::web_feeds::hero_portraits::image_id(h)),
            };
            let mut out = plain_row(
                key,
                date,
                done.iter()
                    .map(|d| {
                        d.unwrap_or(false)
                            .then(|| eden(EdenText::CompletionDone, None))
                            .flatten()
                    })
                    .collect(),
            );
            out.icon = icon;
            out.layers = stack;
            out.frame = frame;
            // A skill row draws as the skill bar's icon
            // control, with the elite border on an elite.
            if let Entry::Skill(s) = entry {
                out.skill_border = skills
                    .and_then(|d| d.get(SkillId(s)))
                    .map(|r| u32::from(r.flags.has(eden_client::skill::SkillFlags::ELITE)));
            }
            out
        }
    }
}

impl super::WorldUi {
    /// The shot pass: the window's page only.
    pub(super) fn completion_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.completion.shot {
            self.completion_frame(tree, service, &MissionBits::default());
        }
    }

    /// Each frame (with the maps' bits): the record, its write, the window.
    #[allow(
        clippy::too_many_lines,
        reason = "one frame's record, write and window"
    )]
    pub fn completion_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        bits: &MissionBits,
    ) {
        if let Some(account) = self.account_inv.account()
            && self.completion.account != Some(account)
            && !self.completion.shot
        {
            self.completion.set_account(account);
        }
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        let host = &mut self.completion;
        host.frames = host.frames.wrapping_add(1);
        if !host.shot
            && instance != MissionMap::Loading
            && host.frames.is_multiple_of(CAPTURE_FRAMES)
            && let Some(character) = self.account_inv.character().map(<[u16]>::to_vec)
        {
            let learned = self.skills.player_learned();
            let heroes: Vec<u32> = self.party_host.hero_ids().collect();
            let other = host.playing.as_ref() != Some(&character);
            let gained = host.capture(&character, bits, learned, heroes);
            if gained {
                host.save();
                host.dirty = true;
            }
            if other || gained {
                self.playstyle.progress_changed();
            }
        }
        // `OnFestivalHatButton` on each change of
        // the open NPC dialog (GWToolbox: on each button's arrival).
        let dialog = self.hud.npc_dialog();
        let host = &mut self.completion;
        match dialog {
            Some(d) if !host.shot && host.hat_dialog != Some((d.generation, d.options.len())) => {
                host.hat_dialog = Some((d.generation, d.options.len()));
                let hats = completion::hats::in_dialog(d);
                // `OnCycleDisplayedMinipetsButton`.
                let minipets = completion::minipets::in_dialog(d);
                if (!hats.is_empty() || minipets.is_some())
                    && let Some(character) = self.account_inv.character()
                    && host.all.character_mut(character).is_some_and(|c| {
                        let new = c.merge_hats(hats);
                        minipets.is_some_and(|m| c.set_minipets(m)) || new
                    })
                {
                    host.save();
                    host.dirty = true;
                }
            }
            Some(_) => {}
            None => host.hat_dialog = None,
        }
        // `OnSendDialog`: a button sent in the Hall of Monuments
        // marks the minipet it dedicates.
        let sent = self.hud.take_sent_dialog_texts();
        let host = &mut self.completion;
        if !host.shot
            && host.mission == Some(completion::minipets::HALL_OF_MONUMENTS)
            && let Some(character) = self.account_inv.character()
            && let Some(c) = host.all.character_mut(character)
        {
            let mut new = false;
            for i in sent.iter().filter_map(completion::minipets::dedicated) {
                new |= c.mark_minipet(i);
            }
            if new {
                host.save();
                host.dirty = true;
            }
        }
        let prefs = self.options.prefs();
        let on = host.shot || prefs.get(PrefId::Eden(EdenPref::CompletionWindow)) != 0;
        let hide = completion_hide(|p| prefs.get(PrefId::Eden(p)));
        let this_account = prefs.get(PrefId::Eden(EdenPref::CompletionThisAccount)) != 0;
        let hd_ui = prefs.flag(eden_client::options::flag::HD_UI);
        // "View as list" off is GWToolbox's icon grid.
        let icons = prefs.get(PrefId::Eden(EdenPref::CompletionShowAsList)) == 0;
        // The shown character's Hall of Monuments,
        // fetched once a session with its switch (off), off-thread; a
        // failure leaves the section unread (every entry shown).
        let fetch = on && prefs.get(PrefId::Eden(EdenPref::CompletionHomFetch)) != 0;
        let shown = host.shown().map(String::from_utf16_lossy);
        for (name, hom) in self.web_feeds.hom_frame(fetch, shown.as_deref()) {
            if let Some(hom) = hom {
                host.hom.insert(name, hom);
                host.dirty = true;
            }
        }
        // The unlocked set only grows (`29` then `28`s): a new count
        // rebuilds the view while the box is on.
        let unlocked = self.hud.skill_tome.unlocked();
        if hide.unlocked_skills && unlocked.len() != host.unlocked.len() {
            host.unlocked = unlocked.iter().map(|s| s.0).collect();
            host.dirty = true;
        }
        if std::mem::take(&mut host.closed) {
            self.options
                .set_pref(PrefId::Eden(EdenPref::CompletionWindow), 0);
            self.completion.close(tree);
            return;
        }
        let host = &mut self.completion;
        if !on {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        if std::mem::take(&mut host.clicked)
            && let Some(w) = host.window.as_ref()
            && let Some((row, _)) = w.take_click(tree)
        {
            if row == 0 {
                host.next_character();
            } else if let Some(link) = host.links.get(row).copied().flatten() {
                self.completion_click(service, link);
            }
        }
        let host = &mut self.completion;
        if let Some(w) = host.window.as_ref() {
            w.set_icons(tree, icons);
        }
        let row = row_px(tree.scale().chrome);
        if host.window.is_some()
            && !host.dirty
            && hide == host.hide
            && hd_ui == host.hd_ui
            && row == host.row_px
            && this_account == host.this_account
            && host.language == Some(service.language())
        {
            return;
        }
        // Back to this account's characters, the shown one off the list.
        if this_account
            && host
                .chosen
                .as_ref()
                .is_some_and(|c| !host.all.characters.contains_key(c))
        {
            host.chosen = None;
        }
        host.this_account = this_account;
        host.hide = hide;
        host.hd_ui = hd_ui;
        host.row_px = row;
        host.language = Some(service.language());
        host.dirty = false;
        let skills = self.skill_host.data();
        let host = &mut self.completion;
        let view = host.view(service, skills.as_ref());
        if let Some(w) = host.window.as_ref() {
            w.update(tree, &view);
        } else {
            // GWToolbox's "Hard mode" box on the
            // window's top line (`CompletionWindow.cpp` 2199).
            host.window = Some(DailyQuestsWindow::open_checked(
                tree,
                &view,
                [EdenText::CompletionTitle, EdenText::CompletionCharacter],
                FRAME_NAME,
                Some((EdenText::CompletionHard, host.hard_mode)),
            ));
            if let Some(w) = host.window.as_ref() {
                w.set_icons(tree, icons);
                w.click_names(tree);
            }
        }
    }

    /// `OnClick`: a map's travel, else the entry's wiki page, a hat's once
    /// its English name has been decoded.
    fn completion_click(&mut self, service: &mut StringService, link: EntryLink) {
        let name = match link {
            EntryLink::Travel(map) => return self.completion_travel(map),
            EntryLink::Skill(s) => return self.web.open_wiki(skill_url(s)),
            EntryLink::Hero(h) => return self.web.open_wiki(hero_url(h)),
            EntryLink::Named(name) => Some(WikiName::Text(name)),
            EntryLink::Hat(i) => completion::hats::NAMES
                .get(i)
                .and_then(|n| eden_client::agent_text::names::wire_name(n))
                .map(WikiName::Coded),
        };
        if let Some(name) = name {
            self.open_wiki_name(service, name, name_page);
        }
    }

    /// `Mission::OnClick`: the playing character travels near `map`; another
    /// one shown is rerolled to, and travels there.
    fn completion_travel(&mut self, map: u32) {
        let chosen = self.completion.chosen.clone();
        match chosen.filter(|c| self.account_inv.character() != Some(c)) {
            Some(name) => self.reroll_travel(&name, map),
            None => self.travel_near(map),
        }
    }

    /// A click on `map`'s row while `chosen` is shown.
    #[cfg(test)]
    pub(super) fn test_click_map(&mut self, map: u32, chosen: Option<&str>) {
        self.completion.chosen = chosen.map(|c| c.encode_utf16().collect());
        let mut service = StringService::unavailable();
        self.completion_click(&mut service, EntryLink::Travel(map));
    }

    /// Each frame (with the resources): the window's least width holds its Hard
    /// mode box on one line ([`DailyQuestsWindow::fit_check`]);
    /// [`DailyQuestsWindow::fit`].
    pub fn completion_fit(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.completion.window.as_ref() {
            w.fit_check(tree, res);
            // The columns measured now (the window widens to them this
            // frame), a column drag saved, the side bar fitted.
            w.fit(tree, res);
        }
    }

    /// Each frame (with the resources): while the window shows
    /// and `EdenCompletionHeroPortraits` (off) is on, the shown heroes'
    /// portraits are fetched (`web_feeds::host`), decoded
    /// (`eden_ui::game::jpeg`) into the resources, and the view rebuilt with
    /// them. A portrait that does not decode is left out (logged, no text).
    pub fn completion_portraits(&mut self, res: &mut eden_ui::game::Resources) {
        use eden_client::web_feeds::hero_portraits::image_id;
        let host = &mut self.completion;
        let on = host.window.is_some()
            && self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::CompletionHeroPortraits))
                != 0;
        let arrived = self.web_feeds.portraits_frame(on, &host.hero_rows);
        for (hero, bytes) in arrived {
            match eden_ui::game::jpeg::decode(image_id(hero), &bytes) {
                Ok(image) => {
                    res.insert_image(image);
                    host.portraits.insert(hero);
                    host.dirty = true;
                }
                Err(error) => tracing::debug!(hero, %error, "hero portrait: not decoded"),
            }
        }
    }

    /// The window's row clicks and close box.
    pub(super) fn completion_notify(&mut self, n: Notify) -> bool {
        let Some(w) = self.completion.window.as_ref() else {
            return false;
        };
        if w.is_click(n) {
            self.completion.clicked = true;
            return true;
        }
        if w.closes(n) {
            self.completion.closed = true;
            return true;
        }
        // The box re-reads the rows (`CheckProgress`).
        if let Some(on) = w.checked(n) {
            self.completion.hard_mode = on;
            self.completion.dirty = true;
            return true;
        }
        false
    }
}

/// The record of `name` (tests).
#[cfg(test)]
impl CompletionHost {
    fn record(&self, name: &str) -> Option<&completion::CharacterCompletion> {
        let n: Vec<u16> = name.encode_utf16().collect();
        self.all.characters.get(&n)
    }
}

#[cfg(test)]
mod tests;
