//! GWToolbox's Bonds widget (`Widgets/BondsWidget.cpp`): a grid beside the
//! party window, one row per party member's health bar and one column per
//! bond skill on the player's skill bar, showing the player's maintained
//! bonds on each member; a click on a shown bond drops it.
//!
//! | here | `BondsWidget.cpp` (`origin/dev`) |
//! |---|---|
//! | [`BONDS`] | `available_bonds` 47–70 (skill, enabled by default) |
//! | [`columns`] | `FetchBondSkills` 113–128: the bar's skills in slot order that are enabled bonds |
//! | [`BondPrefs::drawn`] | `Draw` 300–305: `visible`, `hide_in_outpost` |
//! | [`cells`] | `GetBondPosition` 270–293 and `Draw`'s buff loop 357–365: one cell per player buff whose skill is a column and whose target has a bar (an ally's only with `show_allies`) |
//! | [`drops`] | `DropBuffs` 130–147: every player buff of that skill on that target |
//! | [`window_x`] | `Draw` 321–336: the grid's left edge, the party window's left less `user_offset` and the grid's width, or its right plus the offset when that leaves the screen |
//!
//! The party's non-maintained effects (refrains on the
//! player and heroes, 387–417) drawn in their bond column, each overlaid in
//! `low_attribute_overlay` when cast below the agent's current attribute
//! level ([`effect_cells`]); the effects are the `65`/`66` buff targets with
//! their level (the buff targets), the levels `58`'s.
//!
//! The per-bond switches (`DrawSettingsInternal` 481-491,
//! `bond_enabled_<id>` 446-464): one bit per [`BONDS`] row in
//! `EdenPref::BondsEnabled` ([`ENABLED_DEFAULT`] GWToolbox's defaults), the
//! Options boxes labelled with the skills' client names ([`NAME_IDS`]), the
//! refrains' help ([`is_refrain`]); [`columns`] keeps the enabled bonds
//! (`FetchBondSkills`). GWToolbox's `bond_enabled_<id>` keys are not read.
//!
//! A press ([`press`], `Draw` 376–436): on a drawn buff it drops it with
//! `click_to_drop`; on any other cell it casts that column's bond on that
//! member with `click_to_cast` (`UseBuff` 98–126: explorable, not
//! observing, the bar slot [`cast_slot`] recharged; the host checks those).
//!
//! **Not ported**: `flip_bonds` (GWToolbox reads it nowhere: its box changes
//! nothing); the `/bonds` command.
//!
//! The drop is the client's own `CtoS 41` (`ItemOrder::CancelBuff`), sent
//! by the composition root only on the player's click.
//!
//! Source: behaviour transcribed from GWToolbox++ `BondsWidget.cpp` /
//! `BondsWidget.h` (`origin/dev` `090f4ef59`). GWCA names are labels only.

/// `available_bonds`: GWCA `SkillID` and whether it is enabled by default.
pub const BONDS: [(u32, bool); 22] = [
    (242, true),   // Balthazars_Spirit
    (250, true),   // Essence_Bond
    (309, true),   // Holy_Veil
    (244, true),   // Life_Attunement
    (270, true),   // Life_Barrier
    (241, true),   // Life_Bond
    (291, true),   // Live_Vicariously
    (290, true),   // Mending
    (263, true),   // Protective_Bond
    (2007, true),  // Purifying_Veil
    (248, true),   // Retribution
    (243, true),   // Strength_of_Honor
    (308, true),   // Succor
    (289, true),   // Vital_Blessing
    (255, true),   // Watchful_Spirit
    (1504, false), // Watchful_Intervention
    (3431, true),  // Heroic_Refrain
    (1576, true),  // Burning_Refrain
    (1578, true),  // Mending_Refrain
    (1580, true),  // Bladeturn_Refrain
    (2075, true),  // Hasty_Refrain
    (1774, false), // Aggressive_Refrain
];

/// The [`BONDS`] rows' enabled bits by default
/// (bit `i` row `i`): all but Watchful Intervention and Aggressive Refrain.
pub const ENABLED_DEFAULT: u32 = default_mask();

/// Every [`BONDS`] row's bit.
pub const ALL_MASK: u32 = (1 << BONDS.len()) - 1;

/// [`ENABLED_DEFAULT`] from [`BONDS`].
const fn default_mask() -> u32 {
    let mut mask = 0_u32;
    let mut bit = 1_u32;
    let mut rest: &[(u32, bool)] = &BONDS;
    while let [(_, on), tail @ ..] = rest {
        if *on {
            mask |= bit;
        }
        bit = bit.wrapping_shl(1);
        rest = tail;
    }
    mask
}

/// Each [`BONDS`] row's skill name string id, in [`BONDS`] order: the
/// Options boxes' labels.
pub const NAME_IDS: [u32; 22] = [
    0x645c, 0x646c, 0x64e4, 0x6460, 0x6496, 0x645a, 0x64c0, // 242 250 309 244 270 241 291
    0x64be, 0x6486, 0xe65c, 0x6468, 0x645e, 0x64e2, 0x64bc, // 290 263 2007 248 243 308 289
    0x6476, 0x9bb5, 0x1359d, 0x9088, 0x9bcd, 0x908a,
    0xf0c9, // 255 1504 3431 1576 1578 1580 2075
    0xc3c5, // 1774
];

/// Whether [`BONDS`] row `i` is a refrain (`refrain_help_text` on its
/// box, `BondsWidget.cpp` 66-69: the last six rows).
#[must_use]
pub const fn is_refrain(i: usize) -> bool {
    i >= BONDS.len().saturating_sub(6) && i < BONDS.len()
}

/// `Settings::user_offset`'s default: the gap to the party window.
pub const USER_OFFSET: f32 = 64.0;
/// Its Options row, px (`BondsWidget.cpp` 460,
/// `DragInt` unbounded; **OURS**: 0–500, the negative "right of the
/// party window" form is not offered).
pub const USER_OFFSET_ROW: [u32; 3] = [64, 0, 500];
/// `Settings::background`'s default, `Colors::ARGB(76, 0, 0, 0)`.
pub const BACKGROUND: [u8; 4] = [0, 0, 0, 76];
/// `low_attribute_overlay`'s default, `Colors::ARGB(76, 0,
/// 0, 0)` (`BondsWidget.h` 27).
pub const LOW_ATTRIBUTE_OVERLAY: [u8; 4] = [0, 0, 0, 76];
/// The hover rectangle, `IM_COL32(255, 255, 255, 255)`.
pub const HOVER: [u8; 4] = [255, 255, 255, 255];

/// The widget's switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct BondPrefs {
    /// The widget is shown (`visible`).
    pub shown: bool,
    /// `click_to_drop`.
    pub click_drop: bool,
    /// `click_to_cast`.
    pub click_cast: bool,
    /// `show_allies`.
    pub allies: bool,
    /// `hide_in_outpost`.
    pub hide_in_outpost: bool,
    /// `user_offset`, px.
    pub offset: u32,
    /// `background`, `0xAARRGGBB`.
    pub background: u32,
    /// `low_attribute_overlay`, `0xAARRGGBB`.
    pub low_attribute: u32,
    /// The enabled bonds, bit `i` [`BONDS`] row `i`.
    pub enabled: u32,
    /// `overlay_party_window` ("Show on top of
    /// health bars", off).
    pub overlay: bool,
    /// `show_weapon_spells` ("Show weapon spells", off): the bar's weapon
    /// spells get columns too ([`columns`]).
    pub weapon_spells: bool,
}

impl Default for BondPrefs {
    fn default() -> Self {
        Self {
            shown: false,
            click_drop: true,
            click_cast: true,
            allies: true,
            hide_in_outpost: false,
            offset: USER_OFFSET_ROW[0],
            background: crate::qol::colour::from_rgba(BACKGROUND),
            low_attribute: crate::qol::colour::from_rgba(LOW_ATTRIBUTE_OVERLAY),
            enabled: ENABLED_DEFAULT,
            overlay: false,
            weapon_spells: false,
        }
    }
}

impl BondPrefs {
    /// `Draw`'s first returns: hidden, or hidden in an outpost.
    #[must_use]
    pub const fn drawn(&self, outpost: bool) -> bool {
        self.shown && !(self.hide_in_outpost && outpost)
    }

    /// The grid takes clicks (`GetWinFlags(0, !(click_to_cast ||
    /// click_to_drop))`); else they pass through.
    #[must_use]
    pub const fn clickable(&self) -> bool {
        self.click_cast || self.click_drop
    }
}

/// `GetAvailableBond(skill)` and its `enabled`: its row's bit in
/// `enabled` (`EdenPref::BondsEnabled`).
#[must_use]
pub fn is_enabled_bond(skill: u32, enabled: u32) -> bool {
    BONDS
        .iter()
        .zip(0_u32..)
        .any(|(&(id, _), i)| id == skill && enabled & (1 << i) != 0)
}

/// `FetchBondSkills`: the bar's enabled bonds and, with `show_weapon_spells`,
/// its weapon spells (`weapon_spell`: the skill's type is a weapon spell),
/// in slot order (a skill on two slots takes the later column, as
/// `bond_map` keeps the last index; both columns stay).
#[must_use]
pub fn columns(bar: &[u32], prefs: &BondPrefs, weapon_spell: impl Fn(u32) -> bool) -> Vec<u32> {
    bar.iter()
        .copied()
        .filter(|&s| is_enabled_bond(s, prefs.enabled) || (prefs.weapon_spells && weapon_spell(s)))
        .collect()
}

/// One of the player's maintained buffs (`GW::Buff`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buff {
    /// `buff_id`.
    pub buff_id: u32,
    /// `skill_id`.
    pub skill: u32,
    /// `target_agent_id`.
    pub target: u32,
}

/// One party member's bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its agent.
    pub agent: u32,
    /// An ally's bar (`party_slot >= allies_start_idx`).
    pub ally: bool,
}

/// A drawn bond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The member's index in `members`.
    pub row: usize,
    /// The column.
    pub column: usize,
    /// The skill.
    pub skill: u32,
    /// The member's agent.
    pub target: u32,
}

/// `Draw`'s buff loop through `GetBondPosition`: each buff whose skill is
/// a column (its last index, `bond_map`) and whose target has a bar.
#[must_use]
pub fn cells(prefs: &BondPrefs, columns: &[u32], members: &[Member], buffs: &[Buff]) -> Vec<Cell> {
    buffs
        .iter()
        .filter_map(|b| {
            let row = members.iter().position(|m| m.agent == b.target)?;
            if members.get(row).is_some_and(|m| m.ally) && !prefs.allies {
                return None;
            }
            let column = columns.iter().rposition(|&s| s == b.skill)?;
            Some(Cell {
                row,
                column,
                skill: b.skill,
                target: b.target,
            })
        })
        .collect()
}

/// One effect on a party member (`GW::Effect` of
/// `GetPartyEffectsArray`: the player's and the heroes').
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyEffect {
    /// The agent it is on.
    pub agent: u32,
    /// `skill_id`.
    pub skill: u32,
    /// `attribute_level`: the level it was cast at.
    pub level: i32,
}

/// `Draw`'s "Player and hero effects that aren't bonds" loop (387–417): each
/// effect not maintained (`maintained(agent, skill)`; GWToolbox tests the
/// skill's `duration0 == 0x20000`) whose skill is a column and whose agent has
/// a bar, with `overlay` when `effect.attribute_level < current(agent,
/// skill)` (the agent's level in the skill's attribute; `None`: no overlay).
#[must_use]
pub fn effect_cells(
    (columns, members): (&[u32], &[Member]),
    effects: &[PartyEffect],
    maintained: impl Fn(u32, u32) -> bool,
    current: impl Fn(u32, u32) -> Option<i32>,
) -> Vec<(Cell, bool)> {
    effects
        .iter()
        .filter(|e| !maintained(e.agent, e.skill))
        .filter_map(|e| {
            let row = members.iter().position(|m| m.agent == e.agent)?;
            let column = columns.iter().rposition(|&s| s == e.skill)?;
            let low = current(e.agent, e.skill).is_some_and(|now| e.level < now);
            Some((
                Cell {
                    row,
                    column,
                    skill: e.skill,
                    target: e.agent,
                },
                low,
            ))
        })
        .collect()
}

/// `DropBuffs(target, skill)`: the buffs a click on that cell drops.
#[must_use]
pub fn drops(buffs: &[Buff], target: u32, skill: u32) -> Vec<u32> {
    buffs
        .iter()
        .filter(|b| b.target == target && b.skill == skill)
        .map(|b| b.buff_id)
        .collect()
}

/// What a press on the grid's `(row, column)` does (`Draw` 376–436).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// Nothing.
    None,
    /// `DropBuffs`: these buffs.
    Drop(Vec<u32>),
    /// `UseBuff(agent, skill)`: cast `skill` at `target`.
    Cast {
        /// The bond.
        skill: u32,
        /// The member.
        target: u32,
    },
}

/// `Draw`'s click: a press on one of the player's drawn buffs (`cells`)
/// is taken by it, dropping it with `click_to_drop` (else nothing); any
/// other press on a member's cell of a column casts that column's bond on
/// the member with `click_to_cast` (`UseBuff`). Out of the columns or rows:
/// nothing.
#[must_use]
pub fn press(
    prefs: &BondPrefs,
    (columns, members): (&[u32], &[Member]),
    (cells, buffs): (&[Cell], &[Buff]),
    (row, column): (usize, usize),
) -> Press {
    if let Some(c) = cells.iter().find(|c| c.row == row && c.column == column) {
        return if prefs.click_drop {
            Press::Drop(drops(buffs, c.target, c.skill))
        } else {
            Press::None
        };
    }
    let (Some(&skill), Some(m)) = (columns.get(column), members.get(row)) else {
        return Press::None;
    };
    if !prefs.click_cast || (m.ally && !prefs.allies) {
        return Press::None;
    }
    Press::Cast {
        skill,
        target: m.agent,
    }
}

/// `UseBuff`'s slot: `GetSkillSlot(skill)`, the first bar slot holding it.
#[must_use]
pub fn cast_slot(bar: &[u32], skill: u32) -> Option<usize> {
    bar.iter().position(|&s| s == skill)
}

/// The grid's left edge (`BondsWidget.cpp` 343-358): with `overlay`, over
/// the bars from their left, `party_left + offset`; else `party_left −
/// offset − width`, or `party_right + offset` when that is left of the
/// screen.
#[must_use]
pub fn window_x(party_left: f32, party_right: f32, width: f32, offset: f32, overlay: bool) -> f32 {
    if overlay {
        return party_left + offset;
    }
    let x = party_left - offset - width;
    if x < 0.0 { party_right + offset } else { x }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_bond_has_one_distinct_name_id() {
        assert_eq!(super::NAME_IDS.len(), super::BONDS.len());
        let mut ids = super::NAME_IDS.to_vec();
        assert!(ids.iter().all(|&id| id != 0));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), super::BONDS.len(), "distinct");
    }
}
