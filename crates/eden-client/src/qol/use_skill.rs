//! GWToolbox's
//! `/useskill` (`Modules/ChatCommands.cpp`, `origin/dev` `090f4ef59`:
//! `CmdUseSkill` 1502–1523, `SkillToUse::Update` 2229–2261, called from
//! `ChatCommands::Update` 2113 when the frame's delta is not 0).
//!
//! **Started only by the player's typed line**: [`UseSkill::command`] is the
//! one way a slot is set. The command is ignored unless the map is ready
//! (`IsMapReady` 125–128: not loading, not observing, the game window
//! active). Then:
//!
//! | argument | GWToolbox | here |
//! |---|---|---|
//! | none | the syntax line, nothing changes | [`parse_arg`] `None` |
//! | `stop`, `off` (any case) | `slot = 0` | [`UseSkillArg::Stop`] |
//! | a number `0..=8` | `slot = (slot == n) ? 0 : n`, delay 0 (so `0` and the running slot stop) | [`UseSkillArg::Slot`] |
//! | anything else, or past 8 | the syntax line | `None` |
//!
//! **Each frame** ([`UseSkill::update`], `SkillToUse::Update`): no slot →
//! nothing; outside an explorable area or while observing → stopped; inside
//! the recast delay → nothing; no valid skillbar → stopped; an empty slot,
//! Mystic Healing or Cautery Signet → stopped; else, when the skill is ready
//! (no adrenaline cost and recharged, or the slot's adrenaline equal to the
//! cost) and nothing is queued on the bar (a shout, stance or pet attack
//! does not wait for the queue), the slot is cast at the current target —
//! the client's own cast (the skill order, as a key press) — and the
//! next try waits `max(activation + aftercast, 0.25)` seconds.
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatCommands.cpp` and GWCA
//! (`SkillID::Mystic_Healing` 1527, `Cautery_Signet` 1588).

#[cfg(test)]
mod tests;

use crate::skill::SkillType;

/// The highest slot `/useskill` takes (`num > 8` is the syntax line).
pub const MAX_SLOT: u32 = 8;
/// The recast delay's floor, seconds (`std::max(…, 0.25f)`).
pub const MIN_RECAST_DELAY: f32 = 0.25;
/// Mystic Healing (the client's skill 1527): never cast in a loop.
pub const MYSTIC_HEALING: u32 = 1527;
/// Cautery Signet (the client's skill 1588): never cast in a loop.
pub const CAUTERY_SIGNET: u32 = 1588;

/// A parsed `/useskill` argument; a syntax error is `None` ([`parse_arg`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseSkillArg {
    /// `stop` / `off`.
    Stop,
    /// A slot number, `0..=8` (`0` stops).
    Slot(u32),
}

/// `CmdUseSkill`'s argument (`argv[1]`; the rest are ignored): `None` is
/// the syntax line.
#[must_use]
pub fn parse_arg(args: &[String]) -> Option<UseSkillArg> {
    let first = args.first()?;
    let lower = first.to_lowercase();
    if lower == "stop" || lower == "off" {
        return Some(UseSkillArg::Stop);
    }
    let n = crate::qol::dialog::parse_uint(first, 10)?;
    (n <= MAX_SLOT).then_some(UseSkillArg::Slot(n))
}

/// What the loop reads of the player's bar slot each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotFacts {
    /// The slot's skill; 0 = empty.
    pub skill: u32,
    /// Milliseconds of recharge left (`GetRecharge`; 0 = ready).
    pub recharge_ms: u32,
    /// The slot's adrenaline.
    pub adrenaline: u32,
    /// The skill's adrenaline cost; 0 = none.
    pub adrenaline_cost: u32,
    /// The skill's type.
    pub kind: SkillType,
    /// Activation, seconds.
    pub activation: f32,
    /// Aftercast, seconds.
    pub aftercast: f32,
    /// Something is queued on the bar (`cast_array.size`).
    pub queued: bool,
}

/// What the loop reads of the world each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// An explorable area (`InstanceType::Explorable`).
    pub explorable: bool,
    /// Observing a match.
    pub observing: bool,
    /// The player's bar; `None`: no valid skillbar.
    pub bar: Option<BarSlot>,
}

/// The bar's slot the loop casts, as far as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarSlot {
    /// The slot's facts.
    Known(SlotFacts),
    /// The slot holds a skill whose row is not in the skill table: nothing
    /// is cast this frame (GWToolbox reads the row unchecked).
    NoRow,
}

/// GWToolbox's `SkillToUse`: the slot (1..=8, 0 = off), the recast delay
/// and the time of the last cast.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UseSkill {
    slot: u32,
    delay: f32,
    cast_at: f64,
}

impl UseSkill {
    /// The running slot, 1..=8; 0 = off.
    #[must_use]
    pub const fn slot(&self) -> u32 {
        self.slot
    }

    /// `CmdUseSkill` past its syntax check (the caller checks
    /// `IsMapReady`).
    pub fn command(&mut self, arg: UseSkillArg) {
        match arg {
            UseSkillArg::Stop => self.slot = 0,
            UseSkillArg::Slot(n) => {
                self.slot = if self.slot == n { 0 } else { n };
                self.delay = 0.0;
            }
        }
    }

    /// `SkillToUse::Update` at `now` (seconds, any monotonic origin): the
    /// bar index `0..8` to cast this frame at the current target, if any.
    pub fn update(&mut self, now: f64, facts: &Facts) -> Option<u8> {
        if self.slot == 0 {
            return None;
        }
        if !facts.explorable || facts.observing {
            self.slot = 0;
            return None;
        }
        if now - self.cast_at < f64::from(self.delay) {
            return None;
        }
        let Some(bar) = facts.bar else {
            self.slot = 0;
            return None;
        };
        let BarSlot::Known(s) = bar else {
            return None;
        };
        if s.skill == 0 || s.skill == MYSTIC_HEALING || s.skill == CAUTERY_SIGNET {
            self.slot = 0;
            return None;
        }
        let ready = (s.adrenaline_cost == 0 && s.recharge_ms == 0)
            || (s.adrenaline_cost > 0 && s.adrenaline == s.adrenaline_cost);
        if !ready {
            return None;
        }
        let waits = !matches!(
            s.kind,
            SkillType::SHOUT | SkillType::STANCE | SkillType::PET_ATTACK
        );
        if waits && s.queued {
            return None;
        }
        self.delay = (s.activation + s.aftercast).max(MIN_RECAST_DELAY);
        self.cast_at = now;
        u8::try_from(self.slot.saturating_sub(1)).ok()
    }
}
