//! GWToolbox's Playstyle
//! Restrictions profile, the shareable ruleset of a self-imposed challenge run
//! (`PlaystyleRestrictionsWindow.h` `Profile`, `e5189c58c`): its fields and
//! defaults, its file (`playstyle_restrictions.json`, glaze JSON:
//! `WriteProfile` prettified, `ReadProfile` ignoring unknown keys) and the id
//! lists' text field (`DrawIdList`: the ids joined by `,`, read back with
//! `strtoul` until a non-number).
//!
//! A missing or ill-typed member keeps its default (glaze reads into a
//! default-built `Profile`); a file that does not parse leaves the caller's
//! profile as it was (`ReadProfile` returns `false`).
//!
//! Source: schema transcribed from GWToolbox++
//! `PlaystyleRestrictionsWindow.{h,cpp}`. `AreaInfo`'s enter-button and maps-to
//! flags are GWCA's.

use super::builds::json::{self, JsonError, Value};
use super::builds::save::{Out, text};
use crate::completion::CompletionCheck;
use crate::completion::data::campaign;

/// GWToolbox's file name in its data folder (`profile_filename`).
pub const FILE_NAME: &str = "playstyle_restrictions.json";

/// `RequiredTitle`: a title that must reach `min_tier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequiredTitle {
    /// `GW::Constants::TitleID`.
    pub title_id: u32,
    /// The lowest tier that passes.
    pub min_tier: u32,
}

/// `Profile`, in declaration order (the file's member order).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "the profile's switches")]
pub struct Profile {
    /// `profile_name`.
    pub profile_name: String,
    /// `author`.
    pub author: String,
    /// `notes`.
    pub notes: String,
    /// `campaign_order` (`GW::Constants::Campaign`).
    pub campaign_order: Vec<u32>,
    /// `enforce_campaign_order`.
    pub enforce_campaign_order: bool,
    /// `block_mission_skipping`.
    pub block_mission_skipping: bool,
    /// `require_campaign_titles_maxed`.
    pub require_campaign_titles_maxed: bool,
    /// `require_hard_mode`.
    pub require_hard_mode: bool,
    /// `require_mission_bonuses`.
    pub require_mission_bonuses: bool,
    /// `gate_presearing_exit`.
    pub gate_presearing_exit: bool,
    /// `required_presearing_titles`.
    pub required_presearing_titles: Vec<RequiredTitle>,
    /// `min_level_for_gated_areas`.
    pub min_level_for_gated_areas: u32,
    /// `restrict_heroes_to_unlocked_campaigns`.
    pub restrict_heroes_to_unlocked_campaigns: bool,
    /// `max_party_heroes` (0: uncapped).
    pub max_party_heroes: u32,
    /// `lock_hero_skillbars`.
    pub lock_hero_skillbars: bool,
    /// `hero_allow_list` (hero ids, always permitted).
    pub hero_allow_list: Vec<u32>,
    /// `hero_block_list`.
    pub hero_block_list: Vec<u32>,
    /// `restrict_skills_to_unlocked_campaigns`.
    pub restrict_skills_to_unlocked_campaigns: bool,
    /// `single_attribute_line`.
    pub single_attribute_line: bool,
    /// `lock_skillbar`.
    pub lock_skillbar: bool,
    /// `block_elite_tomes`.
    pub block_elite_tomes: bool,
    /// `block_consumables`.
    pub block_consumables: bool,
    /// `block_scrolls`.
    pub block_scrolls: bool,
    /// `lockpicks_hard_mode_only`.
    pub lockpicks_hard_mode_only: bool,
    /// `block_purchased_runes` (major / superior only).
    pub block_purchased_runes: bool,
    /// `block_zaishen_coin_purchase`.
    pub block_zaishen_coin_purchase: bool,
    /// `blocked_item_model_ids`.
    pub blocked_item_model_ids: Vec<u32>,
    /// `block_xunlai_chest`.
    pub block_xunlai_chest: bool,
}

impl Default for Profile {
    /// The struct's initialisers: "Unnamed profile", campaigns 1-4 in order,
    /// Legendary Defender of Ascalon (22) and Survivor (9) at tier 1, every
    /// switch off, no caps.
    fn default() -> Self {
        Self {
            profile_name: "Unnamed profile".to_owned(),
            author: String::new(),
            notes: String::new(),
            campaign_order: vec![1, 2, 3, 4],
            enforce_campaign_order: false,
            block_mission_skipping: false,
            require_campaign_titles_maxed: false,
            require_hard_mode: false,
            require_mission_bonuses: false,
            gate_presearing_exit: false,
            required_presearing_titles: vec![
                RequiredTitle {
                    title_id: 22,
                    min_tier: 1,
                },
                RequiredTitle {
                    title_id: 9,
                    min_tier: 1,
                },
            ],
            min_level_for_gated_areas: 0,
            restrict_heroes_to_unlocked_campaigns: false,
            max_party_heroes: 0,
            lock_hero_skillbars: false,
            hero_allow_list: Vec::new(),
            hero_block_list: Vec::new(),
            restrict_skills_to_unlocked_campaigns: false,
            single_attribute_line: false,
            lock_skillbar: false,
            block_elite_tomes: false,
            block_consumables: false,
            block_scrolls: false,
            lockpicks_hard_mode_only: false,
            block_purchased_runes: false,
            block_zaishen_coin_purchase: false,
            blocked_item_model_ids: Vec::new(),
            block_xunlai_chest: false,
        }
    }
}

/// `DrawIdList`'s text: the ids joined by `,`.
#[must_use]
pub fn join_ids(ids: &[u32]) -> String {
    ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

/// `DrawIdList`'s read-back: a decimal number (`strtoul`: leading blanks
/// skipped), then one separator character, repeated; the first thing that
/// is not a number ends the list. A number past `u32` saturates.
#[must_use]
pub fn parse_ids(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let trimmed = rest.trim_start();
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return out;
        }
        let (number, after) = trimmed.split_at(digits);
        out.push(number.parse().unwrap_or(u32::MAX));
        let mut chars = after.chars();
        if chars.next().is_none() {
            return out;
        }
        rest = chars.as_str();
    }
}

fn ids(v: &Value) -> Vec<u32> {
    v.items().iter().filter_map(Value::as_u32).collect()
}

/// `ReadProfile`: `text` over a default profile. Unknown members are
/// ignored; a member of the wrong type keeps its default.
///
/// # Errors
///
/// The text is not JSON, or not an object.
pub fn parse(text: &str) -> Result<Profile, JsonError> {
    let root = json::parse(text)?;
    if !matches!(root, Value::Object(_)) {
        return Err(JsonError::Unexpected(0));
    }
    let mut p = Profile::default();
    let text_of = |k: &str, into: &mut String| {
        if let Some(v) = root.get(k).and_then(Value::as_str) {
            v.clone_into(into);
        }
    };
    text_of("profile_name", &mut p.profile_name);
    text_of("author", &mut p.author);
    text_of("notes", &mut p.notes);
    let flag = |k: &str, into: &mut bool| {
        if let Some(v) = root.get(k).and_then(Value::as_bool) {
            *into = v;
        }
    };
    let num = |k: &str, into: &mut u32| {
        if let Some(v) = root.get(k).and_then(Value::as_u32) {
            *into = v;
        }
    };
    let list = |k: &str, into: &mut Vec<u32>| {
        if let Some(v) = root.get(k).filter(|v| matches!(v, Value::Array(_))) {
            *into = ids(v);
        }
    };
    list("campaign_order", &mut p.campaign_order);
    flag("enforce_campaign_order", &mut p.enforce_campaign_order);
    flag("block_mission_skipping", &mut p.block_mission_skipping);
    flag(
        "require_campaign_titles_maxed",
        &mut p.require_campaign_titles_maxed,
    );
    flag("require_hard_mode", &mut p.require_hard_mode);
    flag("require_mission_bonuses", &mut p.require_mission_bonuses);
    flag("gate_presearing_exit", &mut p.gate_presearing_exit);
    if let Some(v) = root
        .get("required_presearing_titles")
        .filter(|v| matches!(v, Value::Array(_)))
    {
        p.required_presearing_titles = v
            .items()
            .iter()
            .map(|t| RequiredTitle {
                title_id: t.get("title_id").and_then(Value::as_u32).unwrap_or(0),
                min_tier: t.get("min_tier").and_then(Value::as_u32).unwrap_or(1),
            })
            .collect();
    }
    num(
        "min_level_for_gated_areas",
        &mut p.min_level_for_gated_areas,
    );
    flag(
        "restrict_heroes_to_unlocked_campaigns",
        &mut p.restrict_heroes_to_unlocked_campaigns,
    );
    num("max_party_heroes", &mut p.max_party_heroes);
    flag("lock_hero_skillbars", &mut p.lock_hero_skillbars);
    list("hero_allow_list", &mut p.hero_allow_list);
    list("hero_block_list", &mut p.hero_block_list);
    flag(
        "restrict_skills_to_unlocked_campaigns",
        &mut p.restrict_skills_to_unlocked_campaigns,
    );
    flag("single_attribute_line", &mut p.single_attribute_line);
    flag("lock_skillbar", &mut p.lock_skillbar);
    flag("block_elite_tomes", &mut p.block_elite_tomes);
    flag("block_consumables", &mut p.block_consumables);
    flag("block_scrolls", &mut p.block_scrolls);
    flag("lockpicks_hard_mode_only", &mut p.lockpicks_hard_mode_only);
    flag("block_purchased_runes", &mut p.block_purchased_runes);
    flag(
        "block_zaishen_coin_purchase",
        &mut p.block_zaishen_coin_purchase,
    );
    list("blocked_item_model_ids", &mut p.blocked_item_model_ids);
    flag("block_xunlai_chest", &mut p.block_xunlai_chest);
    Ok(p)
}

/// `WriteProfile`: the profile as GWToolbox writes it (glaze, prettified,
/// declaration order).
#[must_use]
pub fn to_json(p: &Profile) -> String {
    let list = |v: &[u32]| Out::Array(v.iter().map(|&n| Out::Num(u64::from(n))).collect());
    let titles = Out::Array(
        p.required_presearing_titles
            .iter()
            .map(|t| {
                Out::Object(vec![
                    ("title_id", Out::Num(u64::from(t.title_id))),
                    ("min_tier", Out::Num(u64::from(t.min_tier))),
                ])
            })
            .collect(),
    );
    let num = |n: u32| Out::Num(u64::from(n));
    text(&Out::Object(vec![
        ("profile_name", Out::Str(&p.profile_name)),
        ("author", Out::Str(&p.author)),
        ("notes", Out::Str(&p.notes)),
        ("campaign_order", list(&p.campaign_order)),
        (
            "enforce_campaign_order",
            Out::Bool(p.enforce_campaign_order),
        ),
        (
            "block_mission_skipping",
            Out::Bool(p.block_mission_skipping),
        ),
        (
            "require_campaign_titles_maxed",
            Out::Bool(p.require_campaign_titles_maxed),
        ),
        ("require_hard_mode", Out::Bool(p.require_hard_mode)),
        (
            "require_mission_bonuses",
            Out::Bool(p.require_mission_bonuses),
        ),
        ("gate_presearing_exit", Out::Bool(p.gate_presearing_exit)),
        ("required_presearing_titles", titles),
        (
            "min_level_for_gated_areas",
            num(p.min_level_for_gated_areas),
        ),
        (
            "restrict_heroes_to_unlocked_campaigns",
            Out::Bool(p.restrict_heroes_to_unlocked_campaigns),
        ),
        ("max_party_heroes", num(p.max_party_heroes)),
        ("lock_hero_skillbars", Out::Bool(p.lock_hero_skillbars)),
        ("hero_allow_list", list(&p.hero_allow_list)),
        ("hero_block_list", list(&p.hero_block_list)),
        (
            "restrict_skills_to_unlocked_campaigns",
            Out::Bool(p.restrict_skills_to_unlocked_campaigns),
        ),
        ("single_attribute_line", Out::Bool(p.single_attribute_line)),
        ("lock_skillbar", Out::Bool(p.lock_skillbar)),
        ("block_elite_tomes", Out::Bool(p.block_elite_tomes)),
        ("block_consumables", Out::Bool(p.block_consumables)),
        ("block_scrolls", Out::Bool(p.block_scrolls)),
        (
            "lockpicks_hard_mode_only",
            Out::Bool(p.lockpicks_hard_mode_only),
        ),
        ("block_purchased_runes", Out::Bool(p.block_purchased_runes)),
        (
            "block_zaishen_coin_purchase",
            Out::Bool(p.block_zaishen_coin_purchase),
        ),
        ("blocked_item_model_ids", list(&p.blocked_item_model_ids)),
        ("block_xunlai_chest", Out::Bool(p.block_xunlai_chest)),
    ]))
}

/// What the travel gate reads of the
/// playing character (GWToolbox reads the game's completion and title
/// tracks).
pub struct Progress<'a> {
    /// `CompletionWindow::IsAreaComplete(map, check)` with
    /// [`mission_check`]'s check.
    pub mission_complete: &'a dyn Fn(u32) -> bool,
    /// A title's `(current_title_tier_index, max_title_tier_index)`;
    /// `None`: no track.
    pub title_tier: &'a dyn Fn(u32) -> Option<(u32, u32)>,
}

impl std::fmt::Debug for Progress<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Progress").finish_non_exhaustive()
    }
}

/// Why a travel is refused (`GetMapBlockReason`, `d67747b9b` 205-222).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapBlock {
    /// "your profile requires more titles before leaving pre-Searing".
    PreSearing,
    /// "%s is not unlocked yet under your profile's campaign order": the
    /// destination's campaign.
    Campaign(u32),
}

/// `IsMissionComplete`'s check (136-143): `Both` with hard mode required,
/// else `NormalMode`; `PrimaryOnly` or-ed in without mission bonuses.
#[must_use]
pub const fn mission_check(p: &Profile) -> CompletionCheck {
    let base = if p.require_hard_mode {
        CompletionCheck::BOTH
    } else {
        CompletionCheck::NORMAL
    };
    if p.require_mission_bonuses {
        base
    } else {
        CompletionCheck(base.0 | CompletionCheck::PRIMARY_ONLY.0)
    }
}

/// `FinalMission` (78-87): Hell's Precipice, Imperial Sanctum, Abaddon's
/// Gate, A Time for Heroes.
const fn final_mission(c: u32) -> Option<u32> {
    match c {
        campaign::PROPHECIES => Some(124),
        campaign::FACTIONS => Some(226),
        campaign::NIGHTFALL => Some(496),
        campaign::EYE_OF_THE_NORTH => Some(765),
        _ => None,
    }
}

/// `CampaignTitles` (89-104).
const fn campaign_titles(c: u32) -> &'static [u32] {
    use crate::title_track::title as t;
    match c {
        campaign::PROPHECIES => &[
            t::PROTECTOR_TYRIA,
            t::GUARDIAN_TYRIA,
            t::VANQUISHER_TYRIA,
            t::SKILL_HUNTER_TYRIA,
            t::TYRIAN_CARTO,
        ],
        campaign::FACTIONS => &[
            t::PROTECTOR_CANTHA,
            t::GUARDIAN_CANTHA,
            t::VANQUISHER_CANTHA,
            t::SKILL_HUNTER_CANTHA,
            t::CANTHAN_CARTO,
        ],
        campaign::NIGHTFALL => &[
            t::PROTECTOR_ELONA,
            t::GUARDIAN_ELONA,
            t::VANQUISHER_ELONA,
            t::SKILL_HUNTER_ELONA,
            t::ELONIAN_CARTO,
            t::SUNSPEAR,
            t::LIGHTBRINGER,
        ],
        campaign::EYE_OF_THE_NORTH => &[
            t::ASURAN,
            t::DELDRIMOR,
            t::VANGUARD,
            t::NORN,
            t::MASTER_OF_THE_NORTH,
        ],
        _ => &[],
    }
}

/// `IsCampaignUnlocked` (161-178): Core and the Bonus Mission Pack always;
/// a campaign first in (or missing from) the order always; else the one
/// before it must be complete (its final mission), with its titles maxed
/// when the profile asks.
#[must_use]
pub fn is_campaign_unlocked(p: &Profile, c: u32, progress: &Progress<'_>) -> bool {
    if c == campaign::CORE || c == campaign::BONUS_MISSION_PACK {
        return true;
    }
    let order = &p.campaign_order;
    let Some(at) = order.iter().position(|&o| o == c) else {
        return true;
    };
    let Some(&previous) = at.checked_sub(1).and_then(|i| order.get(i)) else {
        return true;
    };
    if !final_mission(previous).is_some_and(|m| (progress.mission_complete)(m)) {
        return false;
    }
    !p.require_campaign_titles_maxed
        || campaign_titles(previous)
            .iter()
            .all(|&t| (progress.title_tier)(t).is_some_and(|(tier, max)| tier >= max))
}

/// `GetMapBlockReason` (205-222) for a travel from a map in pre-Searing
/// (`here_pre_searing`) to one whose row says `dest_pre_searing` and
/// `dest_campaign`. The caller passes no row as allowed (`!area`).
#[must_use]
pub fn map_block(
    p: &Profile,
    here_pre_searing: bool,
    dest_pre_searing: bool,
    dest_campaign: u32,
    progress: &Progress<'_>,
) -> Option<MapBlock> {
    // `HasRequiredPreSearingTitles` (180-186).
    let titles = || {
        p.required_presearing_titles
            .iter()
            .all(|r| (progress.title_tier)(r.title_id).is_some_and(|(tier, _)| tier >= r.min_tier))
    };
    if p.gate_presearing_exit && here_pre_searing && !dest_pre_searing && !titles() {
        return Some(MapBlock::PreSearing);
    }
    if p.enforce_campaign_order && !is_campaign_unlocked(p, dest_campaign, progress) {
        return Some(MapBlock::Campaign(dest_campaign));
    }
    None
}

/// `HeroCampaign` (`d67747b9b` 106-131):
/// a hero's campaign; the mercenaries and anything unlisted are core.
#[must_use]
pub const fn hero_campaign(hero: u32) -> u32 {
    match hero {
        1..=15 => campaign::NIGHTFALL,
        16 => campaign::BONUS_MISSION_PACK,
        17..=27 => campaign::EYE_OF_THE_NORTH,
        36 | 37 => campaign::FACTIONS,
        38 | 39 => campaign::PROPHECIES,
        _ => campaign::CORE,
    }
}

/// Why a hero add is refused (`OnUIMessage` `kPartyAddHero`, 405-426).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroBlock {
    /// "that hero is on your profile's blocked list".
    Blocked,
    /// "your profile caps the hero roster".
    Cap,
    /// "that hero's campaign isn't unlocked yet".
    Campaign,
}

/// `kPartyAddHero`'s rules for `hero` with `party_heroes` heroes in the
/// party (`GetPartyHeroCount`): the allow list exempts, then the block
/// list, the cap, the hero's campaign.
#[must_use]
pub fn hero_block(
    p: &Profile,
    hero: u32,
    party_heroes: usize,
    progress: &Progress<'_>,
) -> Option<HeroBlock> {
    if p.hero_allow_list.contains(&hero) {
        return None;
    }
    if p.hero_block_list.contains(&hero) {
        return Some(HeroBlock::Blocked);
    }
    let cap = usize::try_from(p.max_party_heroes).unwrap_or(usize::MAX);
    if cap != 0 && party_heroes >= cap {
        return Some(HeroBlock::Cap);
    }
    if p.restrict_heroes_to_unlocked_campaigns
        && !is_campaign_unlocked(p, hero_campaign(hero), progress)
    {
        return Some(HeroBlock::Campaign);
    }
    None
}

/// Why a bar breaks the profile
/// (`GetSkillbarViolation`, 264-293).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarBreach {
    /// "your profile locks the skillbar".
    Locked,
    /// "your profile locks hero skillbars".
    HeroLocked,
    /// "that bar uses %s skills, which aren't unlocked yet": the campaign.
    Campaign(u32),
    /// "your profile allows only one attribute line".
    OneAttribute,
}

/// `AnySkillbarRuleEnabled` (295-299) without the enforce switch.
#[must_use]
pub const fn any_skillbar_rule(p: &Profile) -> bool {
    p.lock_skillbar
        || p.lock_hero_skillbars
        || p.restrict_skills_to_unlocked_campaigns
        || p.single_attribute_line
}

/// `GetSkillbarViolation(agent, template)`: the player's (`player`) or a
/// hero's bar `skills`; `skill` gives a skill's `(campaign, attribute)`
/// (`None`: no skill).
#[must_use]
pub fn skillbar_violation(
    p: &Profile,
    player: bool,
    skills: &[u32],
    skill: &dyn Fn(u32) -> Option<(u32, u8)>,
    progress: &Progress<'_>,
) -> Option<BarBreach> {
    if player {
        if p.lock_skillbar {
            return Some(BarBreach::Locked);
        }
    } else if p.lock_hero_skillbars {
        return Some(BarBreach::HeroLocked);
    }
    let mut line = None;
    for (c, attribute) in skills.iter().filter_map(|&s| skill(s)) {
        if p.restrict_skills_to_unlocked_campaigns && !is_campaign_unlocked(p, c, progress) {
            return Some(BarBreach::Campaign(c));
        }
        if p.single_attribute_line && attribute != crate::skill::ATTRIBUTE_NONE {
            if line.is_some_and(|l| l != attribute) {
                return Some(BarBreach::OneAttribute);
            }
            line = Some(attribute);
        }
    }
    None
}

/// What the item rules read of an item
/// (`GW::Item`'s `model_id`, `model_file_id`, `type` and modifiers).
#[derive(Clone, Copy, Debug)]
pub struct ItemFacts<'a> {
    /// `model_id`.
    pub model_id: u32,
    /// `model_file_id`.
    pub file_id: u32,
    /// The item-type id.
    pub item_type: u8,
    /// The modifier words.
    pub codes: &'a [u32],
}

impl ItemFacts<'_> {
    /// `GetModifier(id)`: the first word whose identifier is `id`.
    fn modifier(&self, id: u32) -> Option<u32> {
        self.codes.iter().copied().find(|&c| c >> 16 == id)
    }
}

/// Item types 8, 9, 31: the client's "Upgrade component", "Consumable",
/// "Scroll" (`client_ids`).
const RUNE_MOD: u8 = 8;
const USABLE: u8 = 9;
const SCROLL: u8 = 31;
/// The lockpick's model id (GWCA `ItemID::Lockpick`; `client_ids`).
pub(crate) const LOCKPICK: u32 = 22751;

/// Why an item order is refused (`GetItemUseBlockReason` 240-262, the
/// `kEquipItem` and `kSendMerchantTransactItem` arms 435-465, and
/// `kShowXunlaiChest` 398-403).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemBlock {
    /// "that item is on your profile's blocked list".
    BlockedList,
    /// "your profile only allows lockpicks in Hard Mode".
    LockpickHardMode,
    /// "your profile blocks elite tomes".
    EliteTome,
    /// "your profile blocks scrolls".
    Scroll,
    /// "your profile blocks consumables".
    Consumable,
    /// "your profile blocks buying Zaishen Coins".
    ZaishenCoin,
    /// "your profile only allows major/superior runes picked up as loot".
    Rune,
    /// "your profile blocks the Xunlai Chest".
    Xunlai,
}

/// `GetItemUseBlockReason` (`kSendUseItem`): the blocked list, lockpicks
/// outside Hard Mode, elite tomes (`0x2788`'s use id 26..36), scrolls,
/// consumables.
#[must_use]
pub fn item_use_block(p: &Profile, item: &ItemFacts<'_>, hard_mode: bool) -> Option<ItemBlock> {
    if p.blocked_item_model_ids.contains(&item.model_id) {
        return Some(ItemBlock::BlockedList);
    }
    if p.lockpicks_hard_mode_only && item.model_id == LOCKPICK && !hard_mode {
        return Some(ItemBlock::LockpickHardMode);
    }
    let elite_tome = item
        .modifier(0x2788)
        .is_some_and(|m| (26..36).contains(&(m & 0xffff)));
    if p.block_elite_tomes && elite_tome {
        return Some(ItemBlock::EliteTome);
    }
    if p.block_scrolls && item.item_type == SCROLL {
        return Some(ItemBlock::Scroll);
    }
    if p.block_consumables && item.item_type == USABLE {
        return Some(ItemBlock::Consumable);
    }
    None
}

/// `kEquipItem`: the blocked list only.
#[must_use]
pub fn equip_block(p: &Profile, item: &ItemFacts<'_>) -> Option<ItemBlock> {
    p.blocked_item_model_ids
        .contains(&item.model_id)
        .then_some(ItemBlock::BlockedList)
}

/// `kSendMerchantTransactItem` for one received item: a Zaishen coin
/// (`GetIsZcoin`: file 31202..31204), a major / superior rune
/// (`IsMajorOrSuperiorRune`: `0x21e8`'s tier byte >= 2, or vigor's
/// `0x27e9` / `0x27ea`), the blocked list.
#[must_use]
pub fn buy_block(p: &Profile, item: &ItemFacts<'_>) -> Option<ItemBlock> {
    if p.block_zaishen_coin_purchase && (31202..=31204).contains(&item.file_id) {
        return Some(ItemBlock::ZaishenCoin);
    }
    let major = item.modifier(0x21e8).map_or_else(
        || item.modifier(0x27e9).is_some() || item.modifier(0x27ea).is_some(),
        |m| (m & 0xff) >= 2,
    );
    if p.block_purchased_runes && item.item_type == RUNE_MOD && major {
        return Some(ItemBlock::Rune);
    }
    equip_block(p, item)
}

/// One map's columns `IsMissionEntryBlocked` reads
/// (GWCA's `AreaInfo`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaStory {
    /// `campaign`.
    pub campaign: u32,
    /// `flags`.
    pub flags: u32,
    /// `min_level`.
    pub min_level: u32,
    /// `mission_maps_to`.
    pub maps_to: u32,
    /// `mission_chronology`.
    pub chronology: u32,
}

/// `GetHasEnterButton`: flag `0x100` or `0x40000`.
const ENTER_BUTTON: u32 = 0x100 | 0x4_0000;
/// `GetHasMissionMapsTo`.
const MISSION_MAPS_TO: u32 = 0x800_0000;

/// `IsMissionEntryBlocked` (`d67747b9b` 356-380) on map `here` (`areas` by
/// map id): a map with an Enter Mission button is blocked when its
/// destination (`mission_maps_to`, else itself) is (`map_blocked`, i.e.
/// `GetMapBlockReason`), when "story order" finds an earlier mission of its
/// campaign not complete (`HasSkippedMissions` 188-203), or when the
/// player's `level` is under the profile's minimum on an area with a level
/// requirement. `None` level: no character, not blocked.
#[must_use]
pub fn mission_entry_blocked(
    p: &Profile,
    here: u32,
    areas: &[AreaStory],
    level: Option<u32>,
    map_blocked: &dyn Fn(u32) -> bool,
    progress: &Progress<'_>,
) -> bool {
    let Some(area) = usize::try_from(here).ok().and_then(|i| areas.get(i)) else {
        return false;
    };
    if area.flags & ENTER_BUTTON == 0 {
        return false;
    }
    let target = if area.flags & MISSION_MAPS_TO == 0 {
        here
    } else {
        area.maps_to
    };
    if map_blocked(target) {
        return true;
    }
    let skipped = || {
        (0u32..).zip(areas).any(|(m, other)| {
            other.campaign == area.campaign
                && other.chronology != 0
                && other.chronology < area.chronology
                && !(progress.mission_complete)(m)
        })
    };
    if p.block_mission_skipping && skipped() {
        return true;
    }
    p.min_level_for_gated_areas != 0
        && area.min_level != 0
        && level.is_some_and(|l| l < p.min_level_for_gated_areas)
}

#[cfg(test)]
mod tests {
    use super::{AreaStory, mission_entry_blocked};
    use super::{BarBreach, HeroBlock, hero_block, skillbar_violation};
    use super::{ItemBlock, ItemFacts, buy_block, item_use_block};
    use super::{MapBlock, Progress, map_block, mission_check};
    use super::{Profile, join_ids, parse, parse_ids, to_json};
    use crate::completion::CompletionCheck;

    /// No mission done and no title track.
    fn locked() -> Progress<'static> {
        fn not_done(_: u32) -> bool {
            false
        }
        fn no_track(_: u32) -> Option<(u32, u32)> {
            None
        }
        Progress {
            mission_complete: &not_done,
            title_tier: &no_track,
        }
    }

    /// `GetMapBlockReason`: the campaign order needs the previous
    /// campaign's final mission (and its titles when asked); the
    /// pre-Searing gate needs the profile's titles; both off, nothing.
    #[test]
    fn travel_is_blocked_like_get_map_block_reason() {
        let locked = locked();
        let mut p = Profile::default();
        assert_eq!(map_block(&p, true, false, 2, &locked), None, "rules off");
        p.enforce_campaign_order = true;
        assert_eq!(
            map_block(&p, false, false, 2, &locked),
            Some(MapBlock::Campaign(2))
        );
        assert_eq!(map_block(&p, false, false, 1, &locked), None, "first");
        assert_eq!(map_block(&p, false, false, 0, &locked), None, "Core");
        assert_eq!(map_block(&p, false, false, 5, &locked), None, "BMP");
        let hells = |m: u32| m == 124;
        let maxed = |_: u32| Some((7, 7));
        let done = Progress {
            mission_complete: &hells,
            title_tier: &maxed,
        };
        assert_eq!(map_block(&p, false, false, 2, &done), None);
        assert_eq!(
            map_block(&p, false, false, 3, &done),
            Some(MapBlock::Campaign(3))
        );
        p.require_campaign_titles_maxed = true;
        let short = |_: u32| Some((6, 7));
        let unmaxed = Progress {
            mission_complete: &hells,
            title_tier: &short,
        };
        assert_eq!(
            map_block(&p, false, false, 2, &unmaxed),
            Some(MapBlock::Campaign(2))
        );
        p.enforce_campaign_order = false;
        p.gate_presearing_exit = true;
        assert_eq!(
            map_block(&p, true, false, 1, &locked),
            Some(MapBlock::PreSearing)
        );
        assert_eq!(map_block(&p, true, true, 1, &locked), None, "inside");
        assert_eq!(map_block(&p, false, false, 1, &locked), None, "post");
        let tier1 = |_: u32| Some((1, 5));
        let earned = Progress {
            mission_complete: locked.mission_complete,
            title_tier: &tier1,
        };
        assert_eq!(map_block(&p, true, false, 1, &earned), None);
        assert_eq!(mission_check(&p), CompletionCheck(5));
        p.require_hard_mode = true;
        p.require_mission_bonuses = true;
        assert_eq!(mission_check(&p), CompletionCheck::BOTH);
    }

    /// `kPartyAddHero`'s order: allow list, block list, cap, the
    /// hero's campaign (Olias is Nightfall's; a mercenary is core).
    #[test]
    fn hero_adds_are_blocked_like_party_add_hero() {
        let locked = locked();
        let mut p = Profile::default();
        assert_eq!(hero_block(&p, 14, 7, &locked), None, "rules off");
        p.hero_block_list = vec![14];
        assert_eq!(hero_block(&p, 14, 0, &locked), Some(HeroBlock::Blocked));
        p.hero_allow_list = vec![14];
        p.max_party_heroes = 3;
        assert_eq!(hero_block(&p, 14, 3, &locked), None, "allowed");
        assert_eq!(hero_block(&p, 1, 3, &locked), Some(HeroBlock::Cap));
        assert_eq!(hero_block(&p, 1, 2, &locked), None);
        p.restrict_heroes_to_unlocked_campaigns = true;
        assert_eq!(hero_block(&p, 1, 0, &locked), Some(HeroBlock::Campaign));
        assert_eq!(hero_block(&p, 28, 0, &locked), None, "mercenary: core");
        assert_eq!(
            hero_block(&p, 38, 0, &locked),
            None,
            "Devona: Prophecies, first"
        );
    }

    /// `GetSkillbarViolation`: the locks by owner, a locked
    /// campaign's skill, a second attribute line (no-attribute skills free).
    #[test]
    fn bars_break_the_profile_like_get_skillbar_violation() {
        let locked = locked();
        // Skill 1: Prophecies, attribute 5; 2: Factions, 5; 3: core, 6;
        // 4: core, no attribute.
        let skill = |s: u32| match s {
            1 => Some((1, 5)),
            2 => Some((2, 5)),
            3 => Some((0, 6)),
            4 => Some((0, crate::skill::ATTRIBUTE_NONE)),
            _ => None,
        };
        let mut p = Profile::default();
        let bar = [1, 2, 3, 4, 0, 0, 0, 0];
        assert_eq!(skillbar_violation(&p, true, &bar, &skill, &locked), None);
        p.lock_hero_skillbars = true;
        assert_eq!(skillbar_violation(&p, true, &bar, &skill, &locked), None);
        assert_eq!(
            skillbar_violation(&p, false, &bar, &skill, &locked),
            Some(BarBreach::HeroLocked)
        );
        p.lock_skillbar = true;
        assert_eq!(
            skillbar_violation(&p, true, &bar, &skill, &locked),
            Some(BarBreach::Locked)
        );
        p = Profile {
            restrict_skills_to_unlocked_campaigns: true,
            ..Profile::default()
        };
        assert_eq!(
            skillbar_violation(&p, true, &bar, &skill, &locked),
            Some(BarBreach::Campaign(2))
        );
        p = Profile {
            single_attribute_line: true,
            ..Profile::default()
        };
        assert_eq!(
            skillbar_violation(&p, true, &bar, &skill, &locked),
            Some(BarBreach::OneAttribute)
        );
        let one = [1, 2, 4, 0, 0, 0, 0, 0];
        assert_eq!(skillbar_violation(&p, false, &one, &skill, &locked), None);
    }

    /// The file round-trips; unknown members are ignored and missing ones
    /// keep their defaults.
    #[test]
    fn a_profile_round_trips_and_reads_partial_files() {
        let mut p = Profile {
            author: "Qz \"tester\"".to_owned(),
            max_party_heroes: 3,
            hero_block_list: vec![1, 25],
            lock_skillbar: true,
            ..Profile::default()
        };
        p.campaign_order.reverse();
        let text = to_json(&p);
        assert!(
            text.starts_with("{\n   \"profile_name\": \"Unnamed profile\","),
            "{text}"
        );
        assert_eq!(parse(&text).unwrap(), p);
        let partial =
            parse(r#"{"lock_skillbar": true, "unknown": [1], "max_party_heroes": "x"}"#).unwrap();
        assert!(partial.lock_skillbar);
        assert_eq!(partial.max_party_heroes, 0, "wrong type keeps the default");
        assert_eq!(partial.campaign_order, vec![1, 2, 3, 4]);
        assert!(parse("[1]").is_err());
    }

    /// `DrawIdList`: joined by `,`; read back up to the first non-number,
    /// any one separator between numbers.
    #[test]
    fn id_lists_read_like_strtoul() {
        assert_eq!(join_ids(&[3, 14, 15]), "3,14,15");
        assert_eq!(parse_ids("3,14,15"), vec![3, 14, 15]);
        assert_eq!(parse_ids(" 3; 14 x 15"), vec![3, 14]);
        assert_eq!(parse_ids("x,1"), Vec::<u32>::new());
        assert_eq!(parse_ids("7,"), vec![7]);
        assert_eq!(parse_ids(""), Vec::<u32>::new());
    }

    /// `GetItemUseBlockReason`'s order, `kEquipItem`'s list and
    /// `kSendMerchantTransactItem`'s coins, runes and list.
    #[test]
    fn items_are_blocked_like_gwtoolbox() {
        let item = |model_id, file_id, item_type, codes| ItemFacts {
            model_id,
            file_id,
            item_type,
            codes,
        };
        let mut p = Profile::default();
        let tome = item(21796, 0, 9, &[0x2788_001a]);
        assert_eq!(item_use_block(&p, &tome, false), None, "rules off");
        p.block_consumables = true;
        assert_eq!(
            item_use_block(&p, &tome, false),
            Some(ItemBlock::Consumable)
        );
        p.block_elite_tomes = true;
        assert_eq!(item_use_block(&p, &tome, false), Some(ItemBlock::EliteTome));
        p.lockpicks_hard_mode_only = true;
        let pick = item(22751, 0, 18, &[]);
        assert_eq!(
            item_use_block(&p, &pick, false),
            Some(ItemBlock::LockpickHardMode)
        );
        assert_eq!(item_use_block(&p, &pick, true), None);
        p.block_scrolls = true;
        assert_eq!(
            item_use_block(&p, &item(5853, 0, 31, &[]), true),
            Some(ItemBlock::Scroll)
        );
        p.blocked_item_model_ids = vec![22751];
        assert_eq!(
            item_use_block(&p, &pick, true),
            Some(ItemBlock::BlockedList)
        );
        p.block_zaishen_coin_purchase = true;
        p.block_purchased_runes = true;
        assert_eq!(
            buy_block(&p, &item(0, 31203, 11, &[])),
            Some(ItemBlock::ZaishenCoin)
        );
        let superior = item(1, 0, 8, &[0x21e8_2303]);
        let minor = item(2, 0, 8, &[0x21e8_0001]);
        let vigor = item(3, 0, 8, &[0x27e9_0000]);
        assert_eq!(buy_block(&p, &superior), Some(ItemBlock::Rune));
        assert_eq!(buy_block(&p, &minor), None, "minor runes may be bought");
        assert_eq!(buy_block(&p, &vigor), Some(ItemBlock::Rune));
        assert_eq!(buy_block(&p, &pick), Some(ItemBlock::BlockedList));
    }

    /// `IsMissionEntryBlocked`: no button, nothing; the
    /// destination's block; an earlier mission of the campaign not done; the
    /// level gate only on an area with a requirement.
    #[test]
    fn mission_entry_is_blocked_like_gwtoolbox() {
        let none = |_: u32| false;
        let first_done = |m: u32| m == 1;
        let no_titles = |_: u32| None;
        let progress = Progress {
            mission_complete: &first_done,
            title_tier: &no_titles,
        };
        let mission = |chronology, flags| AreaStory {
            campaign: 1,
            flags,
            min_level: 0,
            maps_to: 0,
            chronology,
        };
        let areas = [
            AreaStory::default(),
            mission(1, 0x100),
            mission(2, 0x100),
            mission(3, 0x100),
            AreaStory {
                min_level: 20,
                ..mission(0, 0x4_0000)
            },
        ];
        let mut p = Profile::default();
        assert!(!mission_entry_blocked(
            &p,
            3,
            &areas,
            Some(1),
            &none,
            &progress
        ));
        assert!(mission_entry_blocked(
            &p,
            3,
            &areas,
            Some(1),
            &|m| m == 3,
            &progress
        ));
        assert!(
            !mission_entry_blocked(&p, 0, &areas, Some(1), &|_| true, &progress),
            "no button"
        );
        p.block_mission_skipping = true;
        assert!(
            mission_entry_blocked(&p, 3, &areas, Some(20), &none, &progress),
            "2 skipped"
        );
        assert!(
            !mission_entry_blocked(&p, 2, &areas, Some(20), &none, &progress),
            "1 done"
        );
        p.min_level_for_gated_areas = 10;
        assert!(mission_entry_blocked(
            &p,
            4,
            &areas,
            Some(9),
            &none,
            &progress
        ));
        assert!(!mission_entry_blocked(
            &p,
            4,
            &areas,
            Some(10),
            &none,
            &progress
        ));
        assert!(
            !mission_entry_blocked(&p, 4, &areas, None, &none, &progress),
            "no character"
        );
    }
}
