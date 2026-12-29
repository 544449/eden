//! GWToolbox's Exploitable Corpses widget (`Widgets/ExploitableCorpseWidget.cpp`
//! `Draw`, defaults `ExploitableCorpseWidget.h`): outside outposts, the count
//! of unused corpses in range of the observed agent that a skill can
//! exploit — every player's, and an NPC's only when it is fleshy — shown
//! while the player's bar holds a skill that exploits corpses (or always,
//! with that switch off).
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `living->GetIsAlive` | the status word's dead bit (`agent_stats::STATUS_DEAD`) |
//! | `GetIsUsedCorpse` | the status word's [`USED_CORPSE`] |
//! | `NPC::IsFleshy` (`npc_flags & 0x8`, `CHAR_CLASS_FLAG_*`) | the class flags' [`FLESHY`] (`agent_text::filter::class_flag::DEAD_SELECTABLE`, the same bit of the same word) |
//! | `Skill::ExploitsCorpse` (`special & 0x40000`) | `SkillRecord::flags` & [`EXPLOITS_CORPSE`] |
//!
//! **OURS**: the bar is read every frame (GWToolbox reads it once per
//! explorable visit, `checked_skills`); the range and the text size are
//! GWToolbox's defaults, not settings.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `ExploitableCorpseWidget.cpp` / `.h` and GWCA `NPC.h`, `Skill.h`
//! (`origin/dev` `090f4ef59`). The fleshy bit is the client's class flag. From
//! GWCA: [`RANGE_DEFAULT`] (Spellcast 1248), [`USED_CORPSE`] and
//! [`EXPLOITS_CORPSE`].

use crate::agent_text::filter::class_flag;

/// `Settings::range`'s default, `GW::Constants::Range::Spellcast`
/// (`EdenPref::CorpseRange`).
pub const RANGE_DEFAULT: u32 = 1248;
/// The range's drag bound (`DragFloat("Range", …, 0, Range::Compass)`).
pub const RANGE_MAX: u32 = 5000;
/// The status word's used-corpse bit (GWCA `GetIsUsedCorpse`).
pub const USED_CORPSE: u32 = 0x0004;
/// `NPC::IsFleshy`'s class flag.
pub const FLESHY: u32 = class_flag::DEAD_SELECTABLE;
/// `Skill::ExploitsCorpse`'s bit of the skill's flags.
pub const EXPLOITS_CORPSE: u32 = 0x4_0000;

/// The widget's switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorpsePrefs {
    /// The widget is shown (`visible`).
    pub shown: bool,
    /// `only_show_if_player_has_exploitable_skill`.
    pub only_with_skill: bool,
    /// `range`, game units.
    pub range: u32,
}

impl Default for CorpsePrefs {
    fn default() -> Self {
        Self {
            shown: false,
            only_with_skill: true,
            range: RANGE_DEFAULT,
        }
    }
}

impl CorpsePrefs {
    /// `Draw`'s returns: hidden, in an outpost, or without an exploiting
    /// skill while that is required.
    #[must_use]
    pub const fn drawn(&self, outpost: bool, has_skill: bool) -> bool {
        self.shown && !outpost && (has_skill || !self.only_with_skill)
    }
}

/// `HasExploitableCorpseSkill`: a bar skill's flags carry
/// [`EXPLOITS_CORPSE`].
pub fn has_exploiting_skill(flags: impl IntoIterator<Item = u32>) -> bool {
    flags.into_iter().any(|f| f & EXPLOITS_CORPSE != 0)
}

/// One living agent as the count reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// A player's character (`IsPlayer`).
    pub player: bool,
    /// The status word.
    pub status: u32,
    /// The class flags (`npc_flags`).
    pub class_flags: u32,
    /// Its squared distance from the observed agent.
    pub distance_sq: f32,
}

/// `Draw`'s loop: dead, unused, within `range` (game units), and a player's
/// or a fleshy NPC's.
pub fn count(bodies: impl IntoIterator<Item = Body>, range: u32) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "a range in game units")]
    let range = range as f32;
    let mut n: u32 = 0;
    for b in bodies {
        let dead = b.status & crate::agent_stats::STATUS_DEAD != 0;
        if !dead || b.status & USED_CORPSE != 0 || b.distance_sq > range * range {
            continue;
        }
        if b.player || b.class_flags & FLESHY != 0 {
            n = n.saturating_add(1);
        }
    }
    n
}
