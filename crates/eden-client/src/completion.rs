//! GWToolbox's Completion window
//! (`Windows/CompletionWindow.cpp`): per character, which missions (normal
//! and hard mode, with their bonus), vanquishes, outposts, elite and `PvE`
//! skills and heroes are done, kept in a local file per account. **OURS** in
//! Eden (an Eden feature ported from GWToolbox); it reads what the session
//! decoded and sends nothing.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`CharacterCompletion::merge_bits`] | `ParseCompletionBuffer` (449–559) for `Mission`, `MissionBonus`, `MissionHM`, `MissionBonusHM`, `Vanquishes`, `MapsUnlocked`: each word OR-ed in (`write[i] \|= buffer[i]`) |
//! | [`CharacterCompletion::merge_skills`] | the same for `Skills` (`unlocked_character_skills`), re-read on `kUpdateSkillsAvailable` (739–776) |
//! | [`CharacterCompletion::merge_heroes`] | `Heroes`: the hero ids of `hero_info` |
//! | [`Areas::from_rows`] | `Initialize`'s map loop (1354–1402), `Initialize_EotN` (1976–1991), `Initialize_Dungeons` (2061–2105) |
//! | [`lines`] | `Draw` (2140–): the sections, each campaign's "(n of m completed)" and its entries; `Mission::CheckProgress` (930–959), `EotNMission::CheckProgress` (1020–1033), `OutpostUnlock` (961–971), `Vanquish` (1253–1265), `PvESkill` (1212–1222), `HeroUnlock` (1041–1050); the hide-completed settings (`CompletionWindow.h` `Settings`) |
//!
//! The inputs: the four mission arrays are `StoC 148`'s
//! (`world_map::icons::MissionBits`, as `timers::enter_prompt` reads them), the
//! vanquish bits `StoC 250`'s, the unlocked maps `148`'s fifth array. The
//! skills are `219 SkillInventory`'s learned set. The heroes are `115 HeroDataAdd`'s.
//! Eden's divergences: the window shows normal and hard mode side by side
//! (GWToolbox: a "Hard mode" checkbox), so an entry counts as done when
//! every shown column is; the entries keep the map / list order (GWToolbox
//! sorts by decoded name); a hero list is a union (GWToolbox overwrites the
//! array's first entries); characters are named by the playing character
//! only (no account roster, no `PvP` / pre-Searing filter). The festival hats
//! ([`hats`]). Not covered: minipets, `PvP` item unlocks, the account-unlock
//! tint of skills, the daily / has-quest colours, the icons, the click's travel
//! and reroll.
//!
//! # Parsing (untrusted: a file on disk)
//!
//! - Minimum valid input: the [`HEADER`] line.
//! - Most it can allocate: [`MAX_CHARACTERS`] characters of [`ARRAYS`]
//!   arrays of at most [`MAX_WORDS`] words, names of at most
//!   [`MAX_NAME_UNITS`] units (the caller reads at most [`MAX_FILE_BYTES`]).
//! - A line that does not parse, a word past the bound or an array before
//!   any character is skipped; a missing or unknown header is an error.
//!
//! Source: behaviour from GWToolbox++ `CompletionWindow.cpp` (`origin/dev` `090f4ef59`); the
//! enum values from GWCA.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::hex_units;
use crate::maps::world_map::icons::{MissionBits, bit};

pub mod data;
// The festival hats.
pub mod hats;
// The Monument to Devotion's minipets.
pub mod minipets;
#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

use data::{campaign, region_type};

/// The file's first line (format and version).
pub const HEADER: &str = "eden-completion 1";
/// The most bytes a caller reads of a file.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// The most characters kept.
pub const MAX_CHARACTERS: usize = 100;
/// The most words in one array (16 384 ids).
pub const MAX_WORDS: usize = 512;
/// The most heroes kept per character.
pub const MAX_HEROES: usize = 64;
/// The most units in a name.
pub const MAX_NAME_UNITS: usize = 64;
/// The arrays a character keeps.
pub const ARRAYS: usize = 8;
/// The section line of a character (then its name).
const CHARACTER_TAG: &str = "character";
/// Each array's tag, in [`CharacterCompletion::arrays`] order.
const TAGS: [&str; ARRAYS] = ["m", "mb", "mh", "mbh", "v", "u", "s", "h"];
/// Bits per word.
const WORD_BITS: u32 = 32;
/// The festival hats' line (after [`TAGS`]: an older file has none,
/// an older reader skips it).
const HATS_TAG: &str = "f";
/// The dedicated minipets' line (after the hats', same rule).
const MINIPETS_TAG: &str = "d";

/// One character's completion (`CharacterCompletion`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CharacterCompletion {
    /// `mission`, `mission_bonus`, `mission_hm`, `mission_bonus_hm`: bit
    /// arrays by map id.
    pub missions: [Vec<u32>; 4],
    /// `vanquishes`, by map id.
    pub vanquishes: Vec<u32>,
    /// `maps_unlocked`, by map id.
    pub unlocked: Vec<u32>,
    /// `skills`, by skill id.
    pub skills: Vec<u32>,
    /// `heroes`: hero ids, sorted.
    pub heroes: BTreeSet<u32>,
    /// `festival_hats`, by [`hats::NAMES`] index.
    pub hats: Vec<u32>,
    /// `minipets_unlocked`, by [`minipets::NAMES`] index.
    pub minipets: Vec<u32>,
}

impl std::fmt::Debug for CharacterCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CharacterCompletion")
            .field("mission_words", &self.missions[0].len())
            .field("skill_words", &self.skills.len())
            .field("heroes", &self.heroes.len())
            .finish_non_exhaustive()
    }
}

/// `write[i] |= buffer[i]`, `write` grown to `buffer`; `true` when a bit
/// was new.
fn or_into(write: &mut Vec<u32>, buffer: &[u32]) -> bool {
    let buffer = buffer.get(..MAX_WORDS).unwrap_or(buffer);
    if write.len() < buffer.len() {
        write.resize(buffer.len(), 0);
    }
    let mut changed = false;
    for (w, &b) in write.iter_mut().zip(buffer) {
        changed |= b & !*w != 0;
        *w |= b;
    }
    changed
}

/// Bit `id` set in `bits` (grown), within [`MAX_WORDS`]; `true` when new.
fn set_bit(bits: &mut Vec<u32>, id: u32) -> bool {
    let Some(i) = usize::try_from(id.checked_div(WORD_BITS).unwrap_or(0))
        .ok()
        .filter(|&i| i < MAX_WORDS)
    else {
        return false;
    };
    if bits.len() <= i {
        bits.resize(i.saturating_add(1), 0);
    }
    let mask = 1u32 << (id % WORD_BITS);
    bits.get_mut(i).is_some_and(|w| {
        let new = *w & mask == 0;
        *w |= mask;
        new
    })
}

impl CharacterCompletion {
    /// The mission, vanquish and unlocked arrays OR-ed in; `true` when a
    /// bit was new.
    pub fn merge_bits(&mut self, bits: &MissionBits) -> bool {
        let mut changed = false;
        let from = [
            &bits.primary,
            &bits.secondary,
            &bits.hard_primary,
            &bits.hard_secondary,
        ];
        for (write, read) in self.missions.iter_mut().zip(from) {
            changed |= or_into(write, read);
        }
        changed |= or_into(&mut self.vanquishes, &bits.vanquish);
        changed |= or_into(&mut self.unlocked, &bits.unlocked);
        changed
    }

    /// The learned skills' bits OR-ed in; `true` when one was new.
    pub fn merge_skills(&mut self, skills: impl IntoIterator<Item = u32>) -> bool {
        let mut changed = false;
        for s in skills {
            changed |= set_bit(&mut self.skills, s);
        }
        changed
    }

    /// The character's heroes added (at most [`MAX_HEROES`]); `true` when
    /// one was new.
    pub fn merge_heroes(&mut self, heroes: impl IntoIterator<Item = u32>) -> bool {
        let mut changed = false;
        for h in heroes {
            if self.heroes.len() < MAX_HEROES {
                changed |= self.heroes.insert(h);
            }
        }
        changed
    }

    /// The hats `indices` ([`hats::in_dialog`]) marked collected;
    /// `true` when one was new.
    pub fn merge_hats(&mut self, indices: impl IntoIterator<Item = usize>) -> bool {
        let mut changed = false;
        for i in indices {
            if let Ok(i) = u32::try_from(i) {
                changed |= set_bit(&mut self.hats, i);
            }
        }
        changed
    }

    /// The minipet `index` ([`minipets::dedicated`]) marked dedicated;
    /// `true` when it was new.
    pub fn mark_minipet(&mut self, index: usize) -> bool {
        u32::try_from(index).is_ok_and(|i| set_bit(&mut self.minipets, i))
    }

    /// The minipets on display ([`minipets::in_dialog`]) as the
    /// dedicated set (GWToolbox clears it first); `true` when it changed.
    pub fn set_minipets(&mut self, indices: impl IntoIterator<Item = usize>) -> bool {
        let mut read = Vec::new();
        for i in indices {
            if let Ok(i) = u32::try_from(i) {
                set_bit(&mut read, i);
            }
        }
        let changed = read != self.minipets;
        self.minipets = read;
        changed
    }

    /// The bit arrays in [`TAGS`] order (all but the heroes).
    fn arrays(&self) -> [&Vec<u32>; ARRAYS - 1] {
        let [m, mb, mh, mbh] = &self.missions;
        [
            m,
            mb,
            mh,
            mbh,
            &self.vanquishes,
            &self.unlocked,
            &self.skills,
        ]
    }

    /// The bit array of `tag`'s index.
    fn array_mut(&mut self, index: usize) -> Option<&mut Vec<u32>> {
        let [m, mb, mh, mbh] = &mut self.missions;
        [
            m,
            mb,
            mh,
            mbh,
            &mut self.vanquishes,
            &mut self.unlocked,
            &mut self.skills,
        ]
        .into_iter()
        .nth(index)
    }
}

/// Why a file was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The first line is not [`HEADER`].
    #[error("not an Eden completion file (or another version)")]
    Header,
}

/// One account's characters (`character_completion`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Completion {
    /// By name (UTF-16; never logged).
    pub characters: BTreeMap<Vec<u16>, CharacterCompletion>,
}

impl std::fmt::Debug for Completion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Completion")
            .field("characters", &self.characters.len())
            .finish()
    }
}

impl Completion {
    /// `character`'s record, made when new (within [`MAX_CHARACTERS`]).
    pub fn character_mut(&mut self, character: &[u16]) -> Option<&mut CharacterCompletion> {
        if character.is_empty() || character.len() > MAX_NAME_UNITS {
            return None;
        }
        if !self.characters.contains_key(character) && self.characters.len() >= MAX_CHARACTERS {
            return None;
        }
        Some(self.characters.entry(character.to_vec()).or_default())
    }

    /// The file's text.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for (name, c) in &self.characters {
            let _ = writeln!(out, "{CHARACTER_TAG} {}", hex_units::encode(name));
            for (tag, words) in TAGS.iter().zip(c.arrays()) {
                if words.is_empty() {
                    continue;
                }
                out.push_str(tag);
                for w in words {
                    let _ = write!(out, " {w:x}");
                }
                out.push('\n');
            }
            if !c.heroes.is_empty() {
                out.push_str(TAGS[ARRAYS - 1]);
                for h in &c.heroes {
                    let _ = write!(out, " {h}");
                }
                out.push('\n');
            }
            for (tag, words) in [(HATS_TAG, &c.hats), (MINIPETS_TAG, &c.minipets)] {
                if !words.is_empty() {
                    out.push_str(tag);
                    for w in words {
                        let _ = write!(out, " {w:x}");
                    }
                    out.push('\n');
                }
            }
        }
        out
    }

    /// A file's text back (module docs: the bounds).
    ///
    /// # Errors
    ///
    /// [`DecodeError::Header`] when the first line is not [`HEADER`].
    pub fn decode(text: &str) -> Result<Self, DecodeError> {
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some(HEADER) {
            return Err(DecodeError::Header);
        }
        let mut out = Self::default();
        let mut at: Option<Vec<u16>> = None;
        for line in lines {
            let mut words = line.split_ascii_whitespace();
            let Some(tag) = words.next() else {
                continue;
            };
            if tag == CHARACTER_TAG {
                at = words
                    .next()
                    .and_then(|w| hex_units::decode_name(w, MAX_NAME_UNITS))
                    .filter(|n| out.character_mut(n).is_some());
                continue;
            }
            let index = if tag == HATS_TAG {
                ARRAYS
            } else if tag == MINIPETS_TAG {
                ARRAYS + 1
            } else if let Some(index) = TAGS.iter().position(|&t| t == tag) {
                index
            } else {
                continue;
            };
            let Some(c) = at.as_ref().and_then(|n| out.characters.get_mut(n)) else {
                continue;
            };
            if index >= ARRAYS {
                let read: Vec<u32> = words
                    .take(MAX_WORDS)
                    .map_while(|w| u32::from_str_radix(w, 16).ok())
                    .collect();
                let into = if index == ARRAYS {
                    &mut c.hats
                } else {
                    &mut c.minipets
                };
                or_into(into, &read);
                continue;
            }
            if index == ARRAYS - 1 {
                c.merge_heroes(words.filter_map(|w| w.parse::<u32>().ok()));
            } else if let Some(array) = c.array_mut(index) {
                let read: Vec<u32> = words
                    .take(MAX_WORDS)
                    .map_while(|w| u32::from_str_radix(w, 16).ok())
                    .collect();
                or_into(array, &read);
            }
        }
        Ok(out)
    }
}

/// One map's columns of [`Areas::from_rows`] (`AreaInfo`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaRow {
    /// Campaign.
    pub campaign: u32,
    /// Region.
    pub region: u32,
    /// Region type.
    pub kind: u32,
    /// Flags.
    pub flags: u32,
    /// Thumbnail (0: none).
    pub thumbnail: u32,
    /// Name id.
    pub name_id: u32,
}

/// The window's map lists, by campaign (`missions`, `outposts`,
/// `vanquishes`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Areas {
    /// Missions by campaign: the area rule's, then the Eye of the North
    /// list and the dungeons (their bonus is their completion).
    pub missions: BTreeMap<u32, Vec<u32>>,
    /// Outposts to unlock by campaign.
    pub outposts: BTreeMap<u32, Vec<u32>>,
    /// Vanquishable areas by campaign.
    pub vanquishes: BTreeMap<u32, Vec<u32>>,
}

/// The campaigns `Initialize`'s map loop walks (`outposts`' keys).
const LOOP_CAMPAIGNS: [u32; 4] = [
    campaign::PROPHECIES,
    campaign::FACTIONS,
    campaign::NIGHTFALL,
    campaign::EYE_OF_THE_NORTH,
];

impl Areas {
    /// `Initialize`'s lists over `rows` (by map id).
    #[must_use]
    pub fn from_rows(rows: &[AreaRow]) -> Self {
        let mut out = Self::default();
        let mut dupes = BTreeSet::new();
        for c in LOOP_CAMPAIGNS {
            out.missions.insert(c, Vec::new());
            out.outposts.insert(c, Vec::new());
            out.vanquishes.insert(c, Vec::new());
            for (map, info) in rows.iter().enumerate().skip(1) {
                let Ok(map) = u32::try_from(map) else {
                    break;
                };
                if info.region == data::REGION_PRESEARING
                    || data::PRESEARING_DUNGEONS.contains(&map)
                    || data::FESTIVAL_OUTPOSTS.contains(&map)
                    || map == data::TITANS_TEARS
                    || info.flags & data::FLAG_NOT_ON_WORLD_MAP != 0
                    || dupes.contains(&info.name_id)
                    || info.campaign != c
                {
                    continue;
                }
                let outpost = match info.kind {
                    region_type::COOPERATIVE_MISSION | region_type::MISSION_OUTPOST => {
                        if info.thumbnail == 0 {
                            continue;
                        }
                        out.missions.entry(c).or_default().push(map);
                        true
                    }
                    region_type::CITY
                    | region_type::COMPETITIVE_MISSION
                    | region_type::OUTPOST
                    | region_type::CHALLENGE
                    | region_type::ARENA => true,
                    region_type::ELITE_MISSION => {
                        if map == data::DOMAIN_OF_ANGUISH {
                            out.outposts.entry(c).or_default().push(map);
                        }
                        false
                    }
                    region_type::EXPLORABLE_ZONE => {
                        if info.flags & data::FLAG_VANQUISHABLE != 0
                            && map != data::TALMARK_WILDERNESS_WAR
                        {
                            out.vanquishes.entry(c).or_default().push(map);
                            dupes.insert(info.name_id);
                        }
                        false
                    }
                    _ => false,
                };
                if outpost && !data::NOT_OUTPOSTS.contains(&map) {
                    out.outposts.entry(c).or_default().push(map);
                    dupes.insert(info.name_id);
                }
            }
        }
        out.missions
            .entry(campaign::EYE_OF_THE_NORTH)
            .or_default()
            .extend(data::EOTN_MISSIONS);
        out.missions
            .insert(campaign::BONUS_MISSION_PACK, data::DUNGEONS.to_vec());
        out
    }
}

/// GWToolbox's `CompletionCheck`
/// (`CompletionWindow.h` 219-226, `e5189c58c`): bits over the normal-mode
/// and hard-mode columns, and `PRIMARY_ONLY` dropping a mission's bonus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompletionCheck(pub u32);

impl CompletionCheck {
    /// `NormalMode`.
    pub const NORMAL: Self = Self(1);
    /// `HardMode`.
    pub const HARD: Self = Self(2);
    /// `Both`.
    pub const BOTH: Self = Self(3);
    /// `PrimaryOnly`: or-ed with the others (`d0c4159dc`).
    pub const PRIMARY_ONLY: Self = Self(4);

    const fn has(self, bits: Self) -> bool {
        self.0 & bits.0 != 0
    }
}

/// GWToolbox's `CompletionContinent::BattleIsles` (`GW::Continent` 3).
const CONTINENT_BATTLE_ISLES: u32 = 3;
/// `MapID::Tomb_of_the_Primeval_Kings`.
const TOMB_OF_THE_PRIMEVAL_KINGS: u32 = 82;

/// `IsAreaComplete(player, map, check, info)` (`CompletionWindow.cpp`
/// 683-713, `e5189c58c`) over `c`: map 0 and
/// the Tomb of the Primeval Kings are complete; an elite mission is; an
/// explorable area is when it is on the Battle Isles (`continent`), off the
/// world map, or vanquished; else every mission column `check` names, its
/// bonus too unless the map is Eye of the North's or `check` has
/// [`CompletionCheck::PRIMARY_ONLY`]. `row` is the map's `AreaInfo` columns.
#[must_use]
pub fn is_area_complete(
    c: &CharacterCompletion,
    map: u32,
    row: &AreaRow,
    continent: u32,
    check: CompletionCheck,
) -> bool {
    if map == 0 || map == TOMB_OF_THE_PRIMEVAL_KINGS {
        return true;
    }
    match row.kind {
        region_type::ELITE_MISSION => return true,
        region_type::EXPLORABLE_ZONE => {
            return continent == CONTINENT_BATTLE_ISLES
                || row.flags & data::FLAG_NOT_ON_WORLD_MAP != 0
                || bit(&c.vanquishes, map);
        }
        _ => {}
    }
    let [nm, nb, hm, hb] = &c.missions;
    let (normal, hard) = (
        check.has(CompletionCheck::NORMAL),
        check.has(CompletionCheck::HARD),
    );
    if (normal && !bit(nm, map)) || (hard && !bit(hm, map)) {
        return false;
    }
    let has_bonus =
        row.campaign != campaign::EYE_OF_THE_NORTH && !check.has(CompletionCheck::PRIMARY_ONLY);
    !(has_bonus && ((normal && !bit(nb, map)) || (hard && !bit(hb, map))))
}

/// The window's sections, in `Draw`'s order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// "Outposts".
    Outposts,
    /// "Missions".
    Missions,
    /// "Vanquishes".
    Vanquishes,
    /// "`PvE` skills".
    PveSkills,
    /// "Elite skills".
    EliteSkills,
    /// "Heroes".
    Heroes,
}

/// The columns: normal mode done, its bonus, hard mode done, its bonus.
pub const COLUMNS: usize = 4;
/// The hard-mode column (a vanquish's).
pub const HARD: usize = 2;

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A map (mission, outpost, vanquish).
    Map(u32),
    /// A skill.
    Skill(u32),
    /// A hero.
    Hero(u32),
}

/// One line of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A section's heading.
    Section(Section),
    /// A campaign's heading: its entries' count and, per column, how many
    /// are done (`None`: the column is not shown).
    Campaign {
        /// The section it heads in ("unlocked" for the outposts, else
        /// "completed").
        section: Section,
        /// GWCA `Campaign`.
        campaign: u32,
        /// The entries.
        total: u32,
        /// Done per column.
        done: [Option<u32>; COLUMNS],
        /// The heading's "x of y" count (`Draw` 2268-2431): the entries
        /// complete, a mission with its bonus; normal mode, then hard mode
        /// (GWToolbox's `hard_mode` box; only a mission's count differs).
        complete: [u32; 2],
    },
    /// An entry and its columns (`None`: not shown).
    Entry {
        /// The entry.
        entry: Entry,
        /// Done per column.
        done: [Option<bool>; COLUMNS],
    },
}

/// One column shown (the others not).
fn one(at: usize, done: bool) -> [Option<bool>; COLUMNS] {
    let mut out = [None; COLUMNS];
    if let Some(slot) = out.get_mut(at) {
        *slot = Some(done);
    }
    out
}

/// Whether an entry with `cols` counts as complete in its heading, normal
/// mode then hard mode: a mission done with its bonus (`is_completed &&
/// bonus`), a vanquish vanquished, else its one column.
fn complete(section: Section, cols: [Option<bool>; COLUMNS]) -> [bool; 2] {
    let at = |i: usize| cols.get(i).copied().flatten().unwrap_or(false);
    match section {
        Section::Missions => [at(0) && at(1), at(HARD) && at(HARD + 1)],
        Section::Vanquishes => [at(HARD); 2],
        _ => [at(0); 2],
    }
}

/// `entry`'s columns for `c`.
fn columns(c: &CharacterCompletion, section: Section, entry: Entry) -> [Option<bool>; COLUMNS] {
    match (section, entry) {
        (Section::Missions, Entry::Map(m)) => {
            let [nm, nb, hm, hb] = &c.missions;
            let (done, hard) = (bit(nm, m), bit(hm, m));
            // `EotNMission`: no bonus, the bonus is the completion.
            let no_bonus = data::EOTN_MISSIONS.contains(&m) || data::DUNGEONS.contains(&m);
            let (bonus, hard_bonus) = if no_bonus {
                (done, hard)
            } else {
                (bit(nb, m), bit(hb, m))
            };
            [Some(done), Some(bonus), Some(hard), Some(hard_bonus)]
        }
        (Section::Outposts, Entry::Map(m)) => one(0, bit(&c.unlocked, m)),
        (Section::Vanquishes, Entry::Map(m)) => one(HARD, bit(&c.vanquishes, m)),
        (_, Entry::Skill(s)) => one(0, bit(&c.skills, s)),
        (_, Entry::Hero(h)) => one(0, c.heroes.contains(&h)),
        _ => [None; COLUMNS],
    }
}

/// Which sections leave their done entries out: GWToolbox's
/// `Settings` (`CompletionWindow.h` 262–269) `hide_completed_missions` (the
/// outposts' "Hide unlocked outposts" box is the same field, `Draw` 2268),
/// `hide_completed_vanquishes`, `hide_unlocked_skills` ("Hide learnt
/// skills": the `PvE` and elite skills), and Eden's heroes (OURS: GWToolbox
/// has no heroes box; `EdenCompletionHideDone` hides every section).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "the hide switches")]
pub struct Hide {
    /// Outposts and missions.
    pub missions: bool,
    /// Vanquishes.
    pub vanquishes: bool,
    /// `PvE` and elite skills.
    pub skills: bool,
    /// Heroes.
    pub heroes: bool,
    /// `hide_account_unlocked_skills` ("Hide unlocked skills"): the
    /// skills the account has unlocked ([`lines_unlocked`]'s set).
    pub unlocked_skills: bool,
    /// `hide_unlocked_achievements`: the Hall of
    /// Monuments' dedicated entries ([`hom_lines`]).
    pub achievements: bool,
    /// `hide_collected_hats` ([`hats::lines`]).
    pub hats: bool,
}

impl Hide {
    /// Every section (`EdenCompletionHideDone`) or none.
    #[must_use]
    pub const fn all(on: bool) -> Self {
        Self {
            missions: on,
            vanquishes: on,
            skills: on,
            heroes: on,
            unlocked_skills: false,
            achievements: on,
            hats: on,
        }
    }

    /// Whether `section` leaves its done entries out.
    #[must_use]
    pub const fn section(self, section: Section) -> bool {
        match section {
            Section::Outposts | Section::Missions => self.missions,
            Section::Vanquishes => self.vanquishes,
            Section::PveSkills | Section::EliteSkills => self.skills,
            Section::Heroes => self.heroes,
        }
    }
}

/// `Draw`'s lines for `c` over `areas`: each section, each campaign's
/// heading and its entries; with `hide_done` an entry done in every shown
/// column is left out (its campaign too when nothing is left).
#[must_use]
pub fn lines(c: &CharacterCompletion, areas: &Areas, hide_done: bool) -> Vec<Line> {
    lines_hiding(c, areas, Hide::all(hide_done))
}

/// [`lines`] with each section's own hide switch ([`Hide`]).
#[must_use]
pub fn lines_hiding(c: &CharacterCompletion, areas: &Areas, hide: Hide) -> Vec<Line> {
    lines_unlocked(c, areas, hide, &BTreeSet::new())
}

/// [`lines_hiding`] with the account's unlocked skills (`29` / `28`,
/// `GetIsSkillUnlocked`): with [`Hide::unlocked_skills`] an unlocked skill is
/// left out, and a campaign left with none (`Draw` 2377–2412).
#[must_use]
pub fn lines_unlocked(
    c: &CharacterCompletion,
    areas: &Areas,
    hide: Hide,
    unlocked: &BTreeSet<u32>,
) -> Vec<Line> {
    let maps = |m: &BTreeMap<u32, Vec<u32>>| -> Vec<(u32, Vec<Entry>)> {
        m.iter()
            .map(|(&k, v)| (k, v.iter().map(|&x| Entry::Map(x)).collect()))
            .collect()
    };
    let fixed = |list: &[(u32, &[u32])], f: fn(u32) -> Entry| -> Vec<(u32, Vec<Entry>)> {
        list.iter()
            .map(|&(k, v)| (k, v.iter().map(|&x| f(x)).collect()))
            .collect()
    };
    let sections = [
        (Section::Outposts, maps(&areas.outposts)),
        (Section::Missions, maps(&areas.missions)),
        (Section::Vanquishes, maps(&areas.vanquishes)),
        (Section::PveSkills, fixed(&data::PVE_SKILLS, Entry::Skill)),
        (
            Section::EliteSkills,
            fixed(&data::ELITE_SKILLS, Entry::Skill),
        ),
        (Section::Heroes, fixed(&data::HEROES, Entry::Hero)),
    ];
    let mut out = Vec::new();
    for (section, campaigns) in sections {
        let hide_done = hide.section(section);
        let hide_unlocked =
            hide.unlocked_skills && matches!(section, Section::PveSkills | Section::EliteSkills);
        let mut body = Vec::new();
        for (campaign, entries) in campaigns {
            if entries.is_empty() {
                continue;
            }
            let mut done: [Option<u32>; COLUMNS] = [None; COLUMNS];
            let mut whole = [0_u32; 2];
            let mut shown = Vec::new();
            for &entry in &entries {
                let cols = columns(c, section, entry);
                for (n, yes) in whole.iter_mut().zip(complete(section, cols)) {
                    *n = n.saturating_add(u32::from(yes));
                }
                for (sum, col) in done.iter_mut().zip(cols) {
                    if let Some(d) = col {
                        *sum = Some(sum.unwrap_or(0).saturating_add(u32::from(d)));
                    }
                }
                let unlocked_out =
                    hide_unlocked && matches!(entry, Entry::Skill(s) if unlocked.contains(&s));
                if !(unlocked_out || (hide_done && cols.iter().flatten().all(|&d| d))) {
                    shown.push(Line::Entry { entry, done: cols });
                }
            }
            if (hide_done || hide_unlocked) && shown.is_empty() {
                continue;
            }
            body.push(Line::Campaign {
                section,
                campaign,
                total: u32::try_from(entries.len()).unwrap_or(u32::MAX),
                done,
                complete: whole,
            });
            body.extend(shown);
        }
        if !body.is_empty() {
            out.push(Line::Section(section));
            out.extend(body);
        }
    }
    out
}

/// How a Hall of Monuments entry's name is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomName {
    /// The client's string of this id.
    Client(u32),
    /// The coded name of this [`minipets::NAMES`] index.
    Minipet(usize),
    /// In English: the client has no string for it.
    English,
}

/// One Hall of Monuments line (`DrawHallOfMonuments`
/// 2537–2720).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomLine {
    /// A monument's header: points gained of its total, entries dedicated
    /// of its listed ones.
    Header {
        /// Which.
        monument: crate::web_feeds::hom::Monument,
        /// `<monument>_points_total` (0 before the code is read).
        points: u32,
        /// Entries dedicated.
        done: u32,
        /// Entries listed.
        total: u32,
    },
    /// One entry.
    Entry {
        /// Its English name (GWToolbox's; the wiki's page).
        name: &'static str,
        /// Its name as shown.
        shown: HomName,
        /// Dedicated.
        done: bool,
    },
}

/// `DrawHallOfMonuments`' lines for `hom` (`None`: not read: nothing
/// dedicated, as GWToolbox's `CheckProgress` before `State::Done`): each
/// monument's header, then its entries; with `hide` a dedicated entry is
/// left out (`hide_unlocked_achievements`). Devotion's entries are
/// the character's dedicated `minipets` ([`minipets::lines`], read from
/// the Hall's devotion dialog, not the web).
#[must_use]
pub fn hom_lines(
    hom: Option<&crate::web_feeds::hom::Hom>,
    minipets: &[u32],
    hide: bool,
) -> Vec<HomLine> {
    use crate::web_feeds::hom::Monument;
    let mut out = Vec::new();
    for m in Monument::ALL {
        let entries: Vec<(&'static str, bool, HomName)> = if m == Monument::Devotion {
            minipets::lines(minipets)
                .into_iter()
                .map(|(name, done, i)| (name, done, HomName::Minipet(i)))
                .collect()
        } else {
            m.entries()
                .into_iter()
                .enumerate()
                .filter_map(|(i, name)| {
                    let shown = m.entry_id(i).map_or(HomName::English, HomName::Client);
                    Some((name?, hom.is_some_and(|h| h.done(m, i)), shown))
                })
                .collect()
        };
        let count = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        out.push(HomLine::Header {
            monument: m,
            points: hom.map_or(0, |h| h.points(m)),
            done: count(entries.iter().filter(|e| e.1).count()),
            total: count(entries.len()),
        });
        out.extend(
            entries
                .into_iter()
                .filter(|&(_, done, _)| !(hide && done))
                .map(|(name, done, shown)| HomLine::Entry { name, shown, done }),
        );
    }
    out
}

/// `name` (a character's, UTF-16) as literal coded text for the window's
/// character row; `None` when it does not encode.
#[must_use]
pub fn character_wire(name: &[u16]) -> Option<crate::ui_strings::WireText> {
    let mut units = crate::qol::lines::literal_body(&String::from_utf16_lossy(name))?;
    units.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&units).then(|| crate::ui_strings::WireText::from_wire(units))
}

/// The `completion` shot page's character (**invented** bits: a few
/// missions, a vanquish, skills and heroes).
#[must_use]
pub fn shot_character() -> CharacterCompletion {
    let mut c = CharacterCompletion::default();
    for m in [11, 12, 14, 15] {
        set_bit(&mut c.missions[0], m);
        set_bit(&mut c.unlocked, m);
    }
    for m in [11, 12] {
        set_bit(&mut c.missions[1], m);
        set_bit(&mut c.missions[2], m);
    }
    set_bit(&mut c.missions[3], 11);
    set_bit(&mut c.vanquishes, 10);
    c.merge_skills([364, 317, 365, 358]);
    c.merge_heroes([38, 5, 8, 20]);
    c
}
