//! GWToolbox's party damage meter (`Widgets/PartyDamage.cpp`): each
//! party member's damage dealt (and healing), its share of the party's,
//! and the recent damage. **OURS** in Eden: local only, nothing is sent
//! (GWToolbox's `/dmg` report to party chat is not ported).
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `Widgets/PartyDamage.cpp`) |
//! |---|---|
//! | [`PartyDamage::hit`] | `DamagePacketCallback` `:384`–`:491` |
//! | [`PartyDamage::map_loaded`] | `MapLoadedCallback` `:326`–`:344`: reset on entering an explorable from an outpost |
//! | [`PartyDamage::advance`] | `Update` `:595`–`:603`: the recent values clear after `recent_max_time` (7000 ms) |
//! | [`PartyDamage::combat_ms`] | `GetEffectiveCombatTime` `:43`, segments split at a 5 s gap (`:477`–`:481`) |
//! | [`share`] | `GetPercentageOfTotal` `:121` |
//! | [`format_value`] | `FormatValueString` `:642` |
//! | [`healthlog`], [`PartyDamage::max_hp_maps`] | `hp_map_nm` / `_hm` (`:102`–`:104`), `healthlog.json` (`:806`–`:863`) |
//!
//! The rule (`DamagePacketCallback`): only the three damage kinds (`P156`
//! damage, critical, armor-ignoring); the cause a party member that is an
//! ally (`Ally_NonAttackable`); damage counts on a target that is not a
//! player and not an ally, spirit/pet or minion; healing on an ally, a
//! spirit/pet or a minion. The amount is `min(hp or 1 − hp, |value|) ×
//! max_hp`, the max from the target (`0 < max < 100000`, and cached by its
//! model, separately in hard mode), else the cache, else `level × 20 + 100`.
//!
//! The data (as for Eden's health bars, `crate::agent_stats`): character notify
//! `0x10`–`0x12` are the damage deltas, a float fraction of the maximum, with
//! the source agent; the health fraction, maximum (`0x2A`) and level (`0x24`)
//! are the bars'. The relations are `crate::agent_text::filter::Relation`'s
//! (`1` ally … `5` minion), equal to GWCA's `Allegiance` values.
//!
//! Entries are kept by the cause's agent, GWToolbox's by party slot. As there,
//! a member who leaves keeps his total ("departed", in the party's total) and
//! has it again when a member of his name comes, over a map change too.
//! Eden's divergence: a name that comes after the member's first hit still
//! brings the old total (GWToolbox leaves it departed).
//!
//! Source: transcribed from GWToolbox++ `PartyDamage.{h,cpp}` (`origin/dev`
//! `090f4ef59`). GWCA names are labels only.

// "Show Condition DPS".
pub mod conditions;
pub mod healthlog;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::agent_text::filter::Relation;
use crate::ui_strings::WireText;

/// `Settings::recent_max_time`, ms.
pub const RECENT_MS: u64 = 7000;
/// Its Options row, ms (`PartyDamage.cpp` 924,
/// `DragInt("Timeout", …, 1000, 10 * 1000)`): default, min, max.
pub const RECENT_MS_ROW: [u32; 3] = [7000, 1000, 10_000];
/// `Settings::width`, the bars' width, px (`PartyDamage.cpp` 920,
/// `DragFloat("Width", …, 50.0, 0.0)`, no maximum; **OURS**: 1000).
pub const WIDTH_PX_ROW: [u32; 3] = [100, 50, 1000];
/// "Party window offset" (`Settings::user_offset`,
/// `DragInt`, default 0, `PartyDamage.h` 66), stored biased by this so the
/// pref (unsigned) holds GWToolbox's signed value: stored − bias.
pub const OFFSET_BIAS: u32 = 500;
/// …its stored range (**OURS**: GWToolbox's drag has none), ±500 units.
pub const OFFSET_MAX: u32 = 1000;

/// GWToolbox's signed offset from its stored pref.
#[must_use]
pub const fn offset_of(stored: u32) -> i32 {
    let v = if stored > OFFSET_MAX {
        OFFSET_MAX
    } else {
        stored
    };
    // Both at most 1000: no wrap.
    v.cast_signed().wrapping_sub(OFFSET_BIAS.cast_signed())
}

/// A gap longer than this ends a combat segment (`elapsed > 5000`).
pub const SEGMENT_GAP_MS: u64 = 5000;
/// The largest maximum health taken from the target (`max_hp < 100000`).
const MAX_HP_LIMIT: u32 = 100_000;
/// The fallback maximum: `level × 20 + 100`.
const HP_PER_LEVEL: u32 = 20;
const HP_BASE: u32 = 100;

/// One hit: a damage-kind notify (character notify `0x10`–`0x12`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The cause (`src`).
    pub cause: u32,
    /// The target.
    pub target: u32,
    /// The delta, a fraction of the target's maximum (negative: damage).
    pub value: f32,
}

/// What the rule reads of the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Its relation to the player (`None`: unknown: not counted).
    pub relation: Option<Relation>,
    /// A player character (`login_number != 0`).
    pub player: bool,
    /// Its health fraction before the hit.
    pub hp: f32,
    /// Its maximum health, 0 unknown.
    pub max_hp: u32,
    /// Its level.
    pub level: u32,
    /// Its model (GWToolbox's `player_number` key for the cache).
    pub model: u32,
}

/// One member's numbers (`PlayerDamage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Damage dealt.
    pub damage: u32,
    /// Damage in the last [`RECENT_MS`].
    pub recent_damage: u32,
    /// Healing done.
    pub healing: u32,
    /// Healing in the last [`RECENT_MS`].
    pub recent_healing: u32,
    last_damage: u64,
    last_healing: u64,
}

impl Entry {
    /// `other`'s numbers added.
    fn add(&mut self, other: &Self) {
        self.damage = self.damage.saturating_add(other.damage);
        self.recent_damage = self.recent_damage.saturating_add(other.recent_damage);
        self.healing = self.healing.saturating_add(other.healing);
        self.recent_healing = self.recent_healing.saturating_add(other.recent_healing);
        self.last_damage = self.last_damage.max(other.last_damage);
        self.last_healing = self.last_healing.max(other.last_healing);
    }
}

/// A member's row: the numbers, and the member's name once known.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    entry: Entry,
    name: Option<WireText>,
}

/// The meter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartyDamage {
    entries: BTreeMap<u32, Row>,
    /// The rows of those who left, oldest first (`departed_damage`).
    departed: Vec<Row>,
    total: u32,
    total_healing: u32,
    first_ms: u64,
    last_ms: u64,
    accumulated_ms: u64,
    in_explorable: bool,
    /// Maximum health by model, normal and hard mode (`hp_map_nm` / `_hm`).
    max_by_model: [BTreeMap<u32, u32>; 2],
}

/// `GetPercentageOfTotal`: `value` as a percent of `total` (0 with none).
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float math")]
pub fn share(value: u32, total: u32) -> f32 {
    if total == 0 {
        0.0
    } else {
        100.0 * value as f32 / total as f32
    }
}

/// GWToolbox's `show_dps` (`Draw` `:766`): `llround(value × 1000 /
/// combat_ms)`, 0 with no combat time.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "GWToolbox's own double math; a non-negative rate"
)]
pub fn dps(value: u32, combat_ms: u64) -> u32 {
    if combat_ms == 0 {
        0
    } else {
        // A rate averages over at least a second: two hits a few ms apart
        // would otherwise read as hundreds of thousands a second.
        (f64::from(value) * 1000.0 / combat_ms.max(MIN_COMBAT_MS) as f64).round() as u32
    }
}

/// The shortest combat time a DPS is averaged over, ms (OURS).
pub const MIN_COMBAT_MS: u64 = 1000;

/// `FormatValueString`: `"%.0f"`, `"%.2f k"`, `"%.1f k"`, `"%.2f m"`.
#[must_use]
pub fn format_value(value: f32) -> String {
    if value < 1000.0 {
        format!("{value:.0}")
    } else if value < 10_000.0 {
        format!("{:.2} k", value / 1000.0)
    } else if value < 1_000_000.0 {
        format!("{:.1} k", value / 1000.0)
    } else {
        format!("{:.2} m", value / 1_000_000.0)
    }
}

impl PartyDamage {
    /// The party's damage (with departed members').
    #[must_use]
    pub const fn total(&self) -> u32 {
        self.total
    }

    /// The party's healing.
    #[must_use]
    pub const fn total_healing(&self) -> u32 {
        self.total_healing
    }

    /// `cause`'s numbers.
    #[must_use]
    pub fn entry(&self, cause: u32) -> Option<&Entry> {
        self.entries.get(&cause).map(|row| &row.entry)
    }

    /// Another instance gives the agent ids out again: every row waits for
    /// its member's name.
    pub fn new_instance(&mut self) {
        self.members(&[]);
    }

    /// `ReconcileDamageIndices`, and `Update`'s names: `members` are the
    /// party's agents in its order, each with its name once known. The row of
    /// one who is no member departs; a member whose name becomes known takes
    /// the oldest departed row of that name into its own.
    pub fn members(&mut self, members: &[(u32, Option<&WireText>)]) {
        let departed = &mut self.departed;
        self.entries.retain(|agent, row| {
            let stays = members.iter().any(|(member, _)| member == agent);
            if !stays && (row.entry.damage > 0 || row.entry.healing > 0) {
                departed.push(std::mem::take(row));
            }
            stays
        });
        for &(agent, name) in members {
            let Some(name) = name else {
                continue;
            };
            let row = self.entries.entry(agent).or_default();
            if row.name.is_some() {
                continue;
            }
            row.name = Some(name.clone());
            if let Some(at) = departed.iter().position(|d| d.name.as_ref() == Some(name)) {
                row.entry.add(&departed.remove(at).entry);
            }
        }
    }

    /// Whether the last map was an
    /// explorable (`in_explorable`).
    #[must_use]
    pub const fn in_explorable(&self) -> bool {
        self.in_explorable
    }

    /// `MapLoadedCallback`: `explorable` (`None` while loading).
    pub fn map_loaded(&mut self, explorable: Option<bool>) {
        match explorable {
            Some(false) => self.in_explorable = false,
            Some(true) if !self.in_explorable => {
                self.in_explorable = true;
                self.reset();
            }
            _ => {}
        }
    }

    /// The maximum health learnt by model, normal then hard mode
    /// (`hp_map_nm` / `_hm`, saved as [`healthlog`]).
    #[must_use]
    pub const fn max_hp_maps(&self) -> &healthlog::HealthMaps {
        &self.max_by_model
    }

    /// `LoadSettings`: the maps read from [`healthlog`].
    pub fn load_max_hp_maps(&mut self, maps: healthlog::HealthMaps) {
        self.max_by_model = maps;
    }

    /// `ResetDamage`.
    pub fn reset(&mut self) {
        let in_explorable = self.in_explorable;
        let max_by_model = std::mem::take(&mut self.max_by_model);
        *self = Self {
            in_explorable,
            max_by_model,
            ..Self::default()
        };
    }

    /// `DamagePacketCallback` for one hit at `now_ms`: `in_party` whether the
    /// cause is a party member (not a pet or another ally), `cause` its
    /// relation, `hard_mode` the party's mode. `true` when it counted.
    pub fn hit(
        &mut self,
        hit: Hit,
        in_party: bool,
        cause: Option<Relation>,
        target: Target,
        hard_mode: bool,
        now_ms: u64,
    ) -> bool {
        let heal = hit.value > 0.0;
        let damage = hit.value < 0.0;
        if !(heal || damage) || !in_party || cause != Some(Relation::Ally) {
            return false;
        }
        let friendly = matches!(
            target.relation,
            Some(Relation::Ally | Relation::SpiritPet | Relation::Minion)
        );
        if damage && (target.player || friendly || target.relation.is_none()) {
            return false;
        }
        if heal && !friendly {
            return false;
        }
        let magnitude = if heal { 1.0 - target.hp } else { target.hp }.min(hit.value.abs());
        let Some(cache) = self.max_by_model.get_mut(usize::from(hard_mode)) else {
            return false;
        };
        let max = if target.max_hp > 0 && target.max_hp < MAX_HP_LIMIT {
            cache.insert(target.model, target.max_hp);
            target.max_hp
        } else {
            cache.get(&target.model).copied().unwrap_or_else(|| {
                target
                    .level
                    .saturating_mul(HP_PER_LEVEL)
                    .saturating_add(HP_BASE)
            })
        };
        // `std::lround(magnitude * max)`.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a non-negative fraction of a health total"
        )]
        let amount = (magnitude.max(0.0) * max as f32).round() as u32;
        let entry = &mut self.entries.entry(hit.cause).or_default().entry;
        if damage {
            entry.damage = entry.damage.saturating_add(amount);
            entry.recent_damage = entry.recent_damage.saturating_add(amount);
            entry.last_damage = now_ms;
            self.total = self.total.saturating_add(amount);
            if self.first_ms == 0 {
                self.first_ms = now_ms;
            } else if now_ms.saturating_sub(self.last_ms) > SEGMENT_GAP_MS {
                self.accumulated_ms = self
                    .accumulated_ms
                    .saturating_add(self.last_ms.saturating_sub(self.first_ms));
                self.first_ms = now_ms;
            }
            self.last_ms = now_ms;
        } else {
            entry.healing = entry.healing.saturating_add(amount);
            entry.recent_healing = entry.recent_healing.saturating_add(amount);
            entry.last_healing = now_ms;
            self.total_healing = self.total_healing.saturating_add(amount);
        }
        true
    }

    /// `Update`: recent values older than [`RECENT_MS`] clear.
    pub fn advance(&mut self, now_ms: u64) {
        self.advance_within(now_ms, RECENT_MS);
    }

    /// [`Self::advance`] with `recent_max_time` (the
    /// `EdenDamageTimeout` row) in place of its default.
    pub fn advance_within(&mut self, now_ms: u64, recent_ms: u64) {
        for Row { entry: e, .. } in self.entries.values_mut() {
            if now_ms.saturating_sub(e.last_damage) > recent_ms {
                e.recent_damage = 0;
            }
            if now_ms.saturating_sub(e.last_healing) > recent_ms {
                e.recent_healing = 0;
            }
        }
    }

    /// `GetEffectiveCombatTime`, ms.
    #[must_use]
    pub const fn combat_ms(&self) -> u64 {
        if self.first_ms == 0 {
            self.accumulated_ms
        } else {
            self.accumulated_ms
                .saturating_add(self.last_ms.saturating_sub(self.first_ms))
        }
    }
}
