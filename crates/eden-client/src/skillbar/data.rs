//! The skill-table columns the bar, the order path and the tooltip read.
//!
//! The table itself is `crate::skill`'s (read from
//! the game executable at runtime). The bar reads it only through [`SkillRows`], so a
//! synthetic table drives every test here and the skill table's handle is adapted
//! to it in one place.

/// The skill table's own id (`crate::skill`).
pub use crate::skill::SkillId;

/// The empty slot, on the table's own id type (an inherent impl may sit in
/// any module of its crate; it moves to `crate::skill` if that grows one).
impl SkillId {
    /// No skill: the empty slot.
    pub const NONE: Self = Self(0);

    /// Whether this is the empty slot's id (0).
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Skill flag bits the bar reads.
pub mod flag {
    /// Elite: the gold border.
    pub const ELITE: u32 = 0x4;
    /// A PvE-only skill (GWCA `IsPvE`).
    pub const PVE_ONLY: u32 = 0x8_0000;
    /// Unplayable in `PvP` (GWCA `!IsPlayable`).
    pub const UNPLAYABLE_PVP: u32 = 0x200_0000;
    /// Casting it keeps client movement.
    pub const KEEPS_MOVEMENT: u32 = 0x80_0000;
}

/// Skill type values the order path tests.
pub mod skill_type {
    /// No type: refused.
    pub const NONE: u32 = 0;
    /// `Attack`: sent as `CtoS 0x27`.
    pub const ATTACK: u32 = 0x0E;
    /// Refused alongside `NONE` (types above it pass).
    pub const REFUSED: u32 = 0x11;
}

/// The columns of one `Skill` row the bar reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkillRow {
    /// The campaign (chapter) bit index; 0 = core.
    pub campaign: u32,
    /// The skill type.
    pub kind: u32,
    /// The flag word ([`flag`]).
    pub flags: u32,
    /// Combo / target requirement bits.
    pub combo_req: u32,
    /// The weapon requirement mask (`attackCompat`).
    pub weapon_req: u32,
    /// The profession.
    pub profession: u8,
    /// The attribute.
    pub attribute: u8,
    /// The title.
    pub title: u8,
    /// The alias (`PvP`) id; the skill row count = none.
    pub alias: u32,
    /// The combo kind provided.
    pub combo: u8,
    /// The target type.
    pub target: u8,
    /// Overcast.
    pub overcast: u8,
    /// An index into the energy table, not the cost.
    pub energy_index: u8,
    /// Health sacrifice, percent.
    pub sacrifice: u8,
    /// Adrenaline needed, in points (25 a strike).
    pub adrenaline: u16,
    /// Activation, seconds.
    pub activation: f32,
    /// Description parameter 3 (`0x20000` marks upkeep).
    pub duration: u32,
    /// Recharge, seconds; `0x7FFF_FFFF` = none.
    pub recharge: u32,
    /// The icon file id.
    pub icon: u32,
    /// The HD icon file id (the HD UI pref), 0 = none.
    pub icon_hd: u32,
    /// The "tame content" icon file id, 0 = none.
    pub icon_tame: u32,
    /// The name string id.
    pub name: u32,
    /// The skill's own cast-animation hashes, 0 = none.
    pub animations: [u32; 2],
    /// The cast effect, played on a warmup when it is below `0x81d`; 0 = none.
    pub cast_effect: u32,
}

impl SkillRow {
    /// `flags & 4`: elite.
    #[must_use]
    pub const fn is_elite(&self) -> bool {
        self.flags & flag::ELITE != 0
    }
}

/// The client's constant skill table, as the bar sees it (the skill).
pub trait SkillRows {
    /// The row of `skill`, or `None` when the table has no such id.
    fn row(&self, skill: SkillId) -> Option<SkillRow>;

    /// The icon file the slot draws. The table's own routine (one copy,
    /// `crate::skill::SkillData::icon_file_id`).
    fn icon_file(&self, skill: SkillId, hd_ui: bool, tame_content: bool) -> Option<u32>;
}
