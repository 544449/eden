//! What a slot shows, derived and never stored: the icon's effect precedence, the
//! recharge sweep's clock, the stipulation badges, and the icon and border choice.
//!
//! Pure functions over the bar and the skill row, so the effect precedence
//! is tested headless; `eden_ui::game::skillbar` draws what they return.

use std::ops::RangeInclusive;
use std::sync::Arc;

use super::data::flag;
use super::press::style;
use super::sealed::SealedDeck;
use super::state::{REMAINING_PERMANENT, Slot, u32_to_f32};
use super::{MapKind, SkillId, SkillRow};
use crate::agent_text::filter::MISSION_TEAM_FLAG;
use crate::maps::world_map::tables::MapTables;
use crate::skill::SkillFlags;

/// `Skill::recharge` meaning "no recharge" (`0x7FFFFFFF`).
pub const NO_RECHARGE: u32 = 0x7FFF_FFFF;
/// ms → s in the slot's pair.
const MS_PER_SECOND: f32 = 1000.0;

/// The `{remaining, total}` pair, seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RechargePair {
    /// Seconds left; `+INF` permanent.
    pub remaining: f32,
    /// The arc's denominator; `+INF` permanent.
    pub total: f32,
}

/// The slot's recharge pair. **The arc's denominator** is `max(remaining,
/// Skill::recharge)`, so a server-extended recharge renders a full arc.
///
///  One `f32`-rounded quotient; `total` is the larger of the table recharge and
/// what is left.
#[must_use]
pub fn recharge_pair(slot: &Slot, now_ms: u32, row: Option<&SkillRow>) -> RechargePair {
    if slot.skill.is_none() {
        return RechargePair::default();
    }
    let ms = slot.remaining_ms(now_ms);
    if ms == 0 {
        return RechargePair::default();
    }
    if ms == REMAINING_PERMANENT {
        return RechargePair {
            remaining: f32::INFINITY,
            total: f32::INFINITY,
        };
    }
    let remaining = u32_to_f32(ms) / MS_PER_SECOND;
    let nominal = row.map_or(NO_RECHARGE, |r| r.recharge);
    let total = if nominal == NO_RECHARGE {
        remaining
    } else {
        let d = u32_to_f32(nominal);
        if d < remaining { remaining } else { d }
    };
    RechargePair { remaining, total }
}

/// The recharge sweep's clock: a local animation advanced by the **frame
/// delta**, never re-reading the deadline, that ends on its own (`230` needs no
/// UI message).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RechargeClock {
    elapsed: f32,
    total: f32,
}

impl RechargeClock {
    /// `elapsed = (rem != total) ? max(0, total − rem) : 0` — the guard makes
    /// the permanent `(INF, INF)` pair 0, not NaN. `None` when nothing is left
    /// (no sweep).
    #[must_use]
    #[allow(clippy::float_cmp, reason = "the client compares the pair exactly")]
    pub fn start(pair: RechargePair) -> Option<Self> {
        if pair.remaining.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        let elapsed = if pair.remaining == pair.total {
            0.0
        } else {
            (pair.total - pair.remaining).max(0.0)
        };
        // The elapsed time stays within the duration.
        (elapsed <= pair.total).then_some(Self {
            elapsed,
            total: pair.total,
        })
    }

    /// Advances by `dt` (f32): `elapsed = min(elapsed + dt, total)`; `true`
    /// while still running. On `false` the sweep ends and the effects are chosen
    /// again.
    pub fn advance(&mut self, dt: f32) -> bool {
        let e = dt + self.elapsed;
        self.elapsed = if self.total <= e { self.total } else { e };
        self.elapsed < self.total
    }

    /// Seconds left, `total − elapsed`; `+INF` for the permanent pair.
    /// Eden's (GWToolbox's recharge countdown reads it).
    #[must_use]
    pub fn remaining(&self) -> f32 {
        if self.total.is_finite() {
            (self.total - self.elapsed).max(0.0)
        } else {
            f32::INFINITY
        }
    }

    /// The wedge's start angle as a fraction of a turn, `elapsed / total`:
    /// the **remaining** wedge runs from there to 1, clockwise from the middle
    /// of the top edge.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.total > 0.0 && self.total.is_finite() {
            self.elapsed / self.total
        } else {
            0.0
        }
    }
}

/// The adrenaline charge pair: only for a filled slot in an explorable area;
/// the fill shows only while `have < need`.
#[must_use]
pub fn adrenaline_charge(slot: &Slot, map: MapKind, row: Option<&SkillRow>) -> Option<(u32, u32)> {
    if slot.skill.is_none() || map != MapKind::Explorable {
        return None;
    }
    let need = u32::from(row.map_or(0, |r| r.adrenaline));
    let have = slot.adrenaline_displayed;
    (have < need).then_some((have, need))
}

/// The charge fill: `clamp(have / need, 0, 1)`.
#[must_use]
pub fn adrenaline_ratio(have: u32, need: u32) -> f32 {
    if need == 0 {
        return 1.0;
    }
    (u32_to_f32(have) / u32_to_f32(need)).clamp(0.0, 1.0)
}

/// The ready gate: a casting style, a skill, and an explorable area.
#[must_use]
pub fn ready_gate(slot_style: u32, slot: &Slot, map: MapKind) -> bool {
    slot_style & style::CAST != 0 && !slot.skill.is_none() && map == MapKind::Explorable
}

/// What holds before the effect precedence runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per effect child, as the icon keeps them"
)]
pub struct EffectInputs {
    /// The skill is not accessible.
    pub inaccessible: bool,
    /// A sweep is running.
    pub recharging: bool,
    /// The slot's key is pending.
    pub pending: bool,
    /// `have < need`.
    pub charging: bool,
    /// A requirement fails.
    pub requirements_failed: bool,
    /// [`ready_gate`].
    pub ready_gate: bool,
}

/// What the effect precedence shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per effect child, as the icon keeps them"
)]
pub struct Effects {
    /// The inaccessible effect shown.
    pub inaccessible: bool,
    /// The recharge effect shown.
    pub recharge: bool,
    /// The pending effect shown.
    pub pending: bool,
    /// The charge effect shown.
    pub charge: bool,
    /// The ready effect exists.
    pub ready: bool,
}

/// The effect precedence: inaccessible hides recharge and pending; recharge
/// hides pending; the charge hides only under inaccessible or pending; ready
/// only when allowed and nothing else — failed requirements included — shows.
#[must_use]
pub const fn choose_effects(i: EffectInputs) -> Effects {
    /// `f` bits: charge, inaccessible, pending, recharge, failed.
    const CHARGE: u32 = 1;
    const INACCESSIBLE: u32 = 2;
    const PENDING: u32 = 4;
    const RECHARGE: u32 = 8;
    const FAILED: u32 = 0x10;
    let mut f = 0;
    let mut e = Effects {
        inaccessible: false,
        recharge: false,
        pending: false,
        charge: false,
        ready: false,
    };
    if i.inaccessible {
        e.inaccessible = true;
        f = INACCESSIBLE;
    }
    if i.recharging && f == 0 {
        e.recharge = true;
        f = RECHARGE;
    }
    if i.pending && f == 0 {
        e.pending = true;
        f = PENDING;
    }
    if i.charging && f & !RECHARGE == 0 {
        e.charge = true;
        f |= CHARGE;
    }
    if i.requirements_failed {
        f |= FAILED;
    }
    e.ready = i.ready_gate && f == 0;
    e
}

/// The missions that load a fixed character template.
const TEMPLATE_MISSIONS: RangeInclusive<u32> = 0x2d1..=0x2d5;
/// The sealed missions (the Codex Arena's outpost and its battles).
const SEALED_OUTPOST: u32 = 0x31c;
/// See [`SEALED_OUTPOST`].
const SEALED_BATTLES: RangeInclusive<u32> = 0x337..=0x344;
/// The Bonus Mission Pack's campaign in the mission data.
const BONUS_CAMPAIGN: u32 = 5;
/// The mission kind of an arena.
const KIND_ARENA: u32 = 1;
/// The level cap of an arena for finished characters.
const FULL_LEVEL: u32 = 20;

/// What the accessibility rule reads of the mission.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the rule's independent inputs"
)]
pub struct MissionFacts {
    /// A `PvP` map.
    pub pvp_map: bool,
    /// Elites banned here (an arena for lower levels).
    pub elite_banned: bool,
    /// A template mission.
    pub template: bool,
    /// A sealed mission.
    pub sealed: bool,
    /// The day's skill pool of a sealed mission, once the server has sent its
    /// number: nothing else is accessible there.
    pub deck: Option<Arc<SealedDeck>>,
    /// The mission is one of the Bonus Mission Pack's: it gives the player its
    /// costume, its bar and its skills.
    pub costume: bool,
    /// The controlled agent's primary profession (0: not known): another
    /// profession's elites are not accessible in a sealed mission.
    pub primary: u8,
    /// The PvP chapter mask while creating a character or for a prebuilt one,
    /// else the PvM one; every bit while the server has named none.
    pub chapter_mask: u32,
}

impl Default for MissionFacts {
    /// No map: every skill is accessible.
    fn default() -> Self {
        Self {
            pvp_map: false,
            elite_banned: false,
            template: false,
            sealed: false,
            deck: None,
            costume: false,
            primary: 0,
            chapter_mask: u32::MAX,
        }
    }
}

impl MissionFacts {
    /// What `tables` says of `mission`, every campaign open and no pool.
    #[must_use]
    pub fn of(tables: &MapTables, mission: Option<u32>) -> Self {
        let Some(mission) = mission else {
            return Self::default();
        };
        let zone = tables.zone(mission);
        let row = usize::try_from(mission).ok();
        let cap = row.and_then(|m| tables.level_caps.get(m));
        let campaign = row.and_then(|m| tables.outposts.get(m)).map(|o| o[0]);
        Self {
            costume: campaign == Some(BONUS_CAMPAIGN),
            pvp_map: zone.is_some_and(|z| z.flags & MISSION_TEAM_FLAG != 0),
            elite_banned: zone.is_some_and(|z| z.kind == KIND_ARENA)
                && cap.is_some_and(|&c| c != FULL_LEVEL),
            template: TEMPLATE_MISSIONS.contains(&mission),
            sealed: mission == SEALED_OUTPOST || SEALED_BATTLES.contains(&mission),
            ..Self::default()
        }
    }
}

/// Whether `skill` is accessible: where you are and what the skill is — never
/// what you own and never energy. `false` = the inaccessible overlay, which hides
/// recharge, pending and ready.
#[must_use]
pub fn skill_is_accessible(skill: SkillId, row: Option<&SkillRow>, m: &MissionFacts) -> bool {
    let Some(row) = row else { return true };
    if m.pvp_map && row.flags & (flag::PVE_ONLY | flag::UNPLAYABLE_PVP) != 0 {
        return false;
    }
    if row.flags & flag::ELITE != 0 && m.elite_banned {
        return false;
    }
    if m.template {
        return true;
    }
    if let Some(deck) = m.deck.as_ref().filter(|_| m.sealed) {
        // The pool has the originals of the `PvP` versions.
        let original = if row.flags & SkillFlags::PVP_ALIASED != 0 {
            SkillId(row.alias)
        } else {
            skill
        };
        let own_elite = row.flags & flag::ELITE == 0 || row.profession == m.primary;
        return own_elite && deck.contains(original);
    }
    row.campaign == 0 || m.chapter_mask.wrapping_shr(row.campaign) & 1 != 0
}

/// The mixed number of `v`: `q` = the float-to-unsigned of `v · 4`, raised to 1
/// below 2; `(whole, quarter) = (q >> 2, q & 3)`. `None` for `v <= 0` (renders
/// empty).
///
///  An f32 multiply, then the float-to-unsigned: a tooltip number, not a gate.
#[must_use]
pub fn mixed_quarters(v: f32) -> Option<(u32, u32)> {
    /// Quarters per second.
    const QUARTERS_PER_SECOND: f32 = 4.0;
    /// Below this many quarters the value is raised to one.
    const MIN_QUARTERS: u32 = 2;
    /// `q >> 2` is the whole seconds.
    const QUARTER_BITS: u32 = 2;
    /// `q & 3` is the quarter.
    const QUARTER_MASK: u32 = 3;
    if v.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let mut q = eden_compat::table_math::f32_to_u32(v * QUARTERS_PER_SECOND);
    if q < MIN_QUARTERS {
        q = 1;
    }
    Some((q >> QUARTER_BITS, q & QUARTER_MASK))
}

/// The border atlas cell of a bar icon: 0 normal, 1 elite (`flags & 4` alone);
/// an empty slot uses cell 0.
#[must_use]
pub fn border_cell(row: Option<&SkillRow>) -> u32 {
    u32::from(row.is_some_and(|r| r.flags & flag::ELITE != 0))
}

/// A slot's badges (`{kind, link, weapon, failed}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stipulations {
    /// The combo kind this skill provides; [`NO_COMBO`] = none.
    pub kind: u32,
    /// The required combo link that fails; [`NO_COMBO`] = none.
    pub link: u32,
    /// The required weapon that fails; [`NO_WEAPON`] = none.
    pub weapon: u32,
    /// Either requirement fails.
    pub failed: bool,
}

/// "No combo badge" in `kind` / `link`.
pub const NO_COMBO: u32 = 6;
/// "No weapon badge".
pub const NO_WEAPON: u32 = 9;

impl Stipulations {
    /// Whether any badge or the failure shows.
    #[must_use]
    pub const fn shown(&self) -> bool {
        !(self.kind == NO_COMBO && self.link == NO_COMBO && self.weapon == NO_WEAPON)
    }
}

/// The provided combo badge: from the skill's combo (`1→1` lead, `2→2`
/// off-hand, `3→0` dual), else from the type (`4→4` hex, `6→3` enchantment,
/// `0x19→5` weapon spell), else none.
#[must_use]
pub const fn provided_combo(row: &SkillRow) -> u32 {
    match row.combo {
        combo_kind::LEAD => link_badge::LEAD,
        combo_kind::OFF_HAND => link_badge::OFF_HAND,
        combo_kind::DUAL => link_badge::DUAL,
        _ => match row.kind {
            skill_kind::HEX => link_badge::HEX,
            skill_kind::ENCHANTMENT => link_badge::ENCHANTMENT,
            skill_kind::WEAPON_SPELL => link_badge::WEAPON_SPELL,
            _ => NO_COMBO,
        },
    }
}

/// The combo a skill provides.
mod combo_kind {
    /// Lead attack.
    pub(super) const LEAD: u8 = 1;
    /// Off-hand attack.
    pub(super) const OFF_HAND: u8 = 2;
    /// Dual attack.
    pub(super) const DUAL: u8 = 3;
}

/// Skill types that provide a badge (names GWCA).
mod skill_kind {
    /// Hex spell.
    pub(super) const HEX: u32 = 4;
    /// Enchantment spell.
    pub(super) const ENCHANTMENT: u32 = 6;
    /// Weapon spell.
    pub(super) const WEAPON_SPELL: u32 = 0x19;
}

/// The combo-link badges (images: files 164476 / 164477).
pub mod link_badge {
    /// Dual attack.
    pub const DUAL: u32 = 0;
    /// Lead attack.
    pub const LEAD: u32 = 1;
    /// Off-hand attack.
    pub const OFF_HAND: u32 = 2;
    /// Target enchanted.
    pub const ENCHANTMENT: u32 = 3;
    /// Target hexed.
    pub const HEX: u32 = 4;
    /// Weapon spell (provided only).
    pub const WEAPON_SPELL: u32 = 5;
}

/// Weapon-requirement bits (`attackCompat`).
pub mod weapon_bit {
    /// Axe.
    pub const AXE: u32 = 0x01;
    /// Bow.
    pub const BOW: u32 = 0x02;
    /// Dagger.
    pub const DAGGER: u32 = 0x08;
    /// Hammer.
    pub const HAMMER: u32 = 0x10;
    /// Scythe.
    pub const SCYTHE: u32 = 0x20;
    /// Spear.
    pub const SPEAR: u32 = 0x40;
    /// Sword.
    pub const SWORD: u32 = 0x80;
    /// Every melee weapon.
    pub const MELEE: u32 = AXE | DAGGER | HAMMER | SCYTHE | SWORD;
    /// Every ranged weapon (bow, spear, and the staff bit `4`).
    pub const RANGED: u32 = BOW | 0x04 | SPEAR;
}

/// The weapon badges (images: file 158160).
pub mod weapon_badge {
    /// Axe.
    pub const AXE: u32 = 0;
    /// Bow.
    pub const BOW: u32 = 1;
    /// Dagger.
    pub const DAGGER: u32 = 2;
    /// Hammer.
    pub const HAMMER: u32 = 3;
    /// Any melee weapon.
    pub const MELEE: u32 = 4;
    /// Any ranged weapon.
    pub const RANGED: u32 = 5;
    /// Scythe.
    pub const SCYTHE: u32 = 6;
    /// Spear.
    pub const SPEAR: u32 = 7;
    /// Sword.
    pub const SWORD: u32 = 8;
}

/// Weapon bits, tried from the lowest set one.
const WEAPON_BADGES: [(u32, u32); 7] = [
    (weapon_bit::AXE, weapon_badge::AXE),
    (weapon_bit::BOW, weapon_badge::BOW),
    (weapon_bit::DAGGER, weapon_badge::DAGGER),
    (weapon_bit::HAMMER, weapon_badge::HAMMER),
    (weapon_bit::SCYTHE, weapon_badge::SCYTHE),
    (weapon_bit::SPEAR, weapon_badge::SPEAR),
    (weapon_bit::SWORD, weapon_badge::SWORD),
];

/// The required weapon badge for a weapon mask: melee `0xB9`, ranged `0x46`,
/// else the lowest set bit; `4` alone (staff) and 0 are none.
#[must_use]
pub fn required_weapon(mask: u32) -> u32 {
    if mask == 0 {
        return NO_WEAPON;
    }
    if mask & weapon_bit::MELEE == weapon_bit::MELEE {
        return weapon_badge::MELEE;
    }
    if mask & weapon_bit::RANGED == weapon_bit::RANGED {
        return weapon_badge::RANGED;
    }
    WEAPON_BADGES
        .iter()
        .find(|&&(bit, _)| mask & bit != 0)
        .map_or(NO_WEAPON, |&(_, badge)| badge)
}

/// What the badges read besides the skill row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StipulationInputs {
    /// The icon's agent is the controlled agent.
    pub controlled: bool,
    /// The selected target is valid and its relation is 2 or 3.
    pub foe_target: bool,
    /// Its combo state.
    pub target_combo: u32,
    /// Its status: `0x80` enchanted, `0x800` hexed.
    pub target_status: u32,
    /// The weapon-type bit of the equipped weapon (0 = none); `None` for an
    /// observer (skipped).
    pub weapon_bit: Option<u32>,
}

/// The stipulations of a bar icon: a requirement badge shows only when the
/// requirement fails.
#[must_use]
pub fn stipulations(row: &SkillRow, i: StipulationInputs) -> Stipulations {
    let kind = provided_combo(row);
    let (link, link_fail) = required_link(row.combo_req, i);
    let wanted = required_weapon(row.weapon_req);
    let weapon_fail =
        wanted != NO_WEAPON && i.weapon_bit.is_some_and(|bit| row.weapon_req & bit == 0);
    Stipulations {
        kind,
        link: if link_fail { link } else { NO_COMBO },
        weapon: if weapon_fail { wanted } else { NO_WEAPON },
        failed: link_fail || weapon_fail,
    }
}

/// The required combo link: `(link, failed)`. Only for the
/// controlled agent, only against the selected foe.
fn required_link(combo_req: u32, i: StipulationInputs) -> (u32, bool) {
    let req = combo_req & combo_req::MASK;
    if !i.controlled || req == 0 {
        return (NO_COMBO, false);
    }
    let mut have = 0;
    if i.foe_target {
        let c = i.target_combo;
        let bit = |on: bool, b: u32| if on { b } else { 0 };
        have = bit(c == u32::from(combo_kind::DUAL), combo_req::DUAL)
            | bit(c == u32::from(combo_kind::LEAD), combo_req::LEAD)
            | bit(c == u32::from(combo_kind::OFF_HAND), combo_req::OFF_HAND)
            | bit(
                i.target_status & target_status::ENCHANTED != 0,
                combo_req::ENCHANTED,
            )
            | bit(
                i.target_status & target_status::HEXED != 0,
                combo_req::HEXED,
            );
        have &= req;
    }
    let link = if req & combo_req::LEAD != 0 {
        link_badge::LEAD
    } else if req & combo_req::OFF_HAND != 0 {
        link_badge::OFF_HAND
    } else if req & combo_req::DUAL != 0 {
        link_badge::DUAL
    } else if req & combo_req::ENCHANTED != 0 {
        link_badge::ENCHANTMENT
    } else {
        link_badge::HEX
    };
    (link, req & !have != 0)
}

/// Requirement bits.
mod combo_req {
    /// Follows a dual attack.
    pub(super) const DUAL: u32 = 0x1;
    /// Follows a lead attack.
    pub(super) const LEAD: u32 = 0x2;
    /// Follows an off-hand attack.
    pub(super) const OFF_HAND: u32 = 0x4;
    /// Target enchanted.
    pub(super) const ENCHANTED: u32 = 0x8;
    /// Target hexed.
    pub(super) const HEXED: u32 = 0x10;
    /// All five.
    pub(super) const MASK: u32 = 0x1F;
}

/// The status bits the requirement reads.
mod target_status {
    /// Enchanted.
    pub(super) const ENCHANTED: u32 = 0x80;
    /// Hexed.
    pub(super) const HEXED: u32 = 0x800;
}
