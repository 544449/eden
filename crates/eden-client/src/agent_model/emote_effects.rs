//! The Collector's Edition dance effects of an emote: the emote flags' class
//! link effects, the Factions collector dancers, the `/dancenew` fallback to
//! `/dance`, and the agent bits that keep them until the emote ends.
//!
//! The emote action, past the gates [`super::sequences::AgentAnimator::emote_admits`]
//! keeps:
//!
//! 1. Without flag 8, an agent marked as dancing loses its dancer and the mark.
//! 2. The emote plays as itself, except `/dancenew` (`0x43394f1d`), by
//!    profession:
//!    - Assassin or Ritualist with flag 2: the collector dancers play it and
//!      stop when they apply; else `/dance` (`0x31939cbb`) plays;
//!    - profession 9 or 10 with flag 4, no class override and no effect mark:
//!      effect 272500 (class 9) or 272495 is linked (slot 1, scale 1.0, mode
//!      3), the mark set, and it stops;
//!    - anyone else: `/dance`.
//! 3. With flag 1, no class override and no effect mark: the emote hand
//!    table's effect for the class (else 144780) is linked (slot 5, scale
//!    1.0, mode 3) and the mark set.
//! 4. The chosen emote's sequence plays on the state for ever.
//!
//! The collector dancers: none under a class override; true at once while marked
//! as dancing; else for an Assassin or a Ritualist a ghost (file by sex, playing
//! `0x43394f1d` for ever), facing as the agent, added to the dancer table, and
//! the dancer mark set. The view's advance: once a mark is set and the state is
//! neither 12 nor 13, the link removes `(5, 0)` and `(1, 0)` for the effect mark
//! and the dancer's remove for the dancer mark, then both marks clear.
//!
//! **Eden's** (recorded):
//! - The profession is the player appearance word's (slot 3), used as the
//!   class's profession too (assumed: a player's primary does not change). Its
//!   sex is slot 6. An agent that is not a player (no class read) gets none of
//!   this.
//! - No class override exists in Eden yet.
//! - The looping emote's reinstall is the animator's.

use super::sequences::{EMOTE_FLAG_KEEP_SAME, EMOTE_LOOP_STATE, EMOTE_STATE};
use super::{AgentKind, AgentScene};
use crate::world::CharAnimation;

/// `/dancenew`'s emote id (GWToolbox `GameSettings.cpp` 2283 names it).
pub const DANCE_NEW: u32 = 0x4339_4f1d;
/// `/dance`'s: what `/dancenew` plays without a Collector's Edition effect.
pub const DANCE: u32 = 0x3193_9cbb;

/// Emote flag `1`: the class hand effect (link type 5).
pub const EMOTE_FLAG_HANDS: u32 = 0x1;
/// Emote flag `2`: an Assassin's or a Ritualist's dancers on `/dancenew`.
pub const EMOTE_FLAG_DANCERS: u32 = 0x2;
/// Emote flag `4`: a Paragon's or a Dervish's class effect on `/dancenew`
/// (link type 1).
pub const EMOTE_FLAG_CLASS_EFFECT: u32 = 0x4;

/// An emote link is on (removed when the emote ends).
pub const AGENT_EMOTE_LINKED: u32 = 0x40;
/// The agent has a dancer in the dancer table.
pub const AGENT_EMOTE_DANCER: u32 = 0x80;

/// Profession7 (GWCA `Profession::Assassin`).
pub const ASSASSIN: u8 = 7;
/// Profession8 (GWCA `Ritualist`).
pub const RITUALIST: u8 = 8;
/// Profession9 (GWCA `Paragon`).
pub const PARAGON: u8 = 9;
/// Profession10 (GWCA `Dervish`).
pub const DERVISH: u8 = 10;

/// The path-to-id conversion of a two-unit file name:
/// `n0 + n1 * 0xff00 − 0xff00ff` (`eden_assets::animation::merge::file_id_from_name`).
/// Every caller passes a [`names`] constant (both units above `0xff`), so
/// nothing wraps; the client's own `u32` arithmetic would.
const fn file_id(name: [u16; 2]) -> u32 {
    (name[0] as u32)
        .wrapping_add((name[1] as u32).wrapping_mul(0xff00))
        .wrapping_sub(0x00ff_00ff)
}

/// The names the emote action and the collector dancers pass, as the
/// client's data holds them (`u16` pairs, NUL-terminated).
pub mod names {
    /// The hands' name by profession − 1 (professions 1..=10).
    pub const HANDS: [[u16; 2]; 10] = [
        [0x388c, 0x0102],
        [0x388d, 0x0102],
        [0x388b, 0x0102],
        [0x388a, 0x0102],
        [0x3887, 0x0102],
        [0xafe9, 0x0102],
        [0xafe8, 0x0102],
        [0xafee, 0x0102],
        [0x374d, 0x0104],
        [0x374c, 0x0104],
    ];
    /// The hands' name for a profession outside 1..=10 (the same name as
    /// profession 3's, the Monk).
    pub const HANDS_DEFAULT: [u16; 2] = [0x388b, 0x0102];
    /// A Paragon's `/dancenew` effect.
    pub const PARAGON_EFFECT: [u16; 2] = [0x2d73, 0x0104];
    /// A Dervish's.
    pub const DERVISH_EFFECT: [u16; 2] = [0x2d6e, 0x0104];
    /// An Assassin's dancer, sex 0 / other.
    pub const ASSASSIN_DANCER: [[u16; 2]; 2] = [[0xf5a2, 0x0102], [0xf5a7, 0x0102]];
    /// A Ritualist's.
    pub const RITUALIST_DANCER: [[u16; 2]; 2] = [[0xf5a8, 0x0102], [0xf5a9, 0x0102]];
}

/// The link type of the two links (the view's link add).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkKind {
    /// Type 1: one model at its own preferred link point.
    Preferred = 1,
    /// Type 5: two models, at [`HANDS_POINTS`].
    Hands = 5,
}

/// Link type 5's points, model 0 then model 1 (action points `0x0932b878` /
/// `0x5f19ea9b`, `link::LINK_POINTS` 0 and 1).
pub const HANDS_POINTS: [u32; 2] = [super::link::LINK_POINTS[0], super::link::LINK_POINTS[1]];

/// The link point when the agent's table has not the chosen one (or the child
/// names none): `0x8ebf`.
pub const LINK_FALLBACK_POINT: u32 = super::cast::AURA_FALLBACK_POINT;

impl LinkKind {
    /// The points the link's models hang at, before the fallback:
    /// `preferred` is the child model's preferred link point.
    #[must_use]
    pub fn points(self, preferred: Option<u32>) -> Vec<u32> {
        match self {
            Self::Preferred => vec![preferred.unwrap_or(LINK_FALLBACK_POINT)],
            Self::Hands => HANDS_POINTS.to_vec(),
        }
    }
}

/// What the emote action reads of the agent's class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmoteClass {
    /// The profession.
    pub profession: u8,
    /// The player appearance's field 6.
    pub sex: u8,
    /// A class override composite is on.
    pub overridden: bool,
}

impl EmoteClass {
    /// A player's, from its appearance word.
    #[must_use]
    pub fn of_player(appearance: u32) -> Self {
        use eden_assets::composite::appearance::{AppearanceSlot, unpack};
        let field = |slot| u8::try_from(unpack(slot, appearance)).unwrap_or(0);
        Self {
            profession: field(AppearanceSlot::Profession),
            sex: field(AppearanceSlot::Sex),
            overridden: false,
        }
    }
}

/// One thing the agent view does for an emote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmoteEffect {
    /// A link `(kind, 0, file, 1.0, 3)`: no preload wait (`3 & 2`), no second
    /// link of the same `(kind, 0)` (`3 & 1`).
    Link {
        /// The link type.
        kind: LinkKind,
        /// The model's `.dat` file id.
        file: u32,
    },
    /// The collector dancers' ghost: `file` playing [`DANCE_NEW`] until
    /// destroyed, at the agent, facing as the agent.
    Dancer {
        /// The model's `.dat` file id.
        file: u32,
    },
    /// The dancer table's remove `(agent)`: its dancer destroyed.
    RemoveDancer,
}

/// One emote's effects on one agent ([`AgentScene::take_emote_plans`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmotePlan {
    /// The agent.
    pub agent: u32,
    /// What it does, in order.
    pub effects: Vec<EmoteEffect>,
}

/// What the view's advance removes once the emote ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmoteRemoval {
    /// The link removes `(5, 0)` and `(1, 0)`.
    pub links: bool,
    /// The dancer.
    pub dancer: bool,
}

/// One agent's emote marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmoteEffects {
    bits: u32,
}

/// The most plans [`AgentScene`] keeps untaken. **Eden's bound**: past it a
/// plan is dropped (a view that never takes them cannot grow them).
pub const MAX_EMOTE_PLANS: usize = 256;

impl EmoteEffects {
    /// The bits held (`AGENT_EMOTE_*`).
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.bits
    }

    /// The emote action past its gates (module docs) for an agent of
    /// `class` (`None`: not read, nothing happens): the emote to play and the
    /// effects, in order.
    pub fn process(
        &mut self,
        class: Option<EmoteClass>,
        emote: u32,
        flags: u32,
    ) -> (u32, Vec<EmoteEffect>) {
        let mut effects = Vec::new();
        let Some(class) = class else {
            return (emote, effects);
        };
        if flags & EMOTE_FLAG_KEEP_SAME == 0 && self.bits & AGENT_EMOTE_DANCER != 0 {
            effects.push(EmoteEffect::RemoveDancer);
            self.bits &= !AGENT_EMOTE_DANCER;
        }
        let mut play = emote;
        if emote == DANCE_NEW {
            let p = class.profession;
            let free = !class.overridden && self.bits & AGENT_EMOTE_LINKED == 0;
            if matches!(p, ASSASSIN | RITUALIST) && flags & EMOTE_FLAG_DANCERS != 0 {
                if self.create_dancers(class, &mut effects) {
                    return (DANCE_NEW, effects);
                }
                play = DANCE;
            } else if matches!(p, PARAGON | DERVISH) && flags & EMOTE_FLAG_CLASS_EFFECT != 0 && free
            {
                let name = if p == PARAGON {
                    names::PARAGON_EFFECT
                } else {
                    names::DERVISH_EFFECT
                };
                effects.push(EmoteEffect::Link {
                    kind: LinkKind::Preferred,
                    file: file_id(name),
                });
                self.bits |= AGENT_EMOTE_LINKED;
                return (DANCE_NEW, effects);
            } else {
                play = DANCE;
            }
        }
        if flags & EMOTE_FLAG_HANDS != 0 && !class.overridden && self.bits & AGENT_EMOTE_LINKED == 0
        {
            let name = usize::from(class.profession)
                .checked_sub(1)
                .and_then(|i| names::HANDS.get(i))
                .copied()
                .unwrap_or(names::HANDS_DEFAULT);
            effects.push(EmoteEffect::Link {
                kind: LinkKind::Hands,
                file: file_id(name),
            });
            self.bits |= AGENT_EMOTE_LINKED;
        }
        (play, effects)
    }

    /// The collector dancers: whether the agent dances with them.
    fn create_dancers(&mut self, class: EmoteClass, effects: &mut Vec<EmoteEffect>) -> bool {
        if class.overridden {
            return false;
        }
        if self.bits & AGENT_EMOTE_DANCER != 0 {
            return true;
        }
        let pair = match class.profession {
            ASSASSIN => names::ASSASSIN_DANCER,
            RITUALIST => names::RITUALIST_DANCER,
            _ => return false,
        };
        let name = if class.sex == 0 { pair[0] } else { pair[1] };
        effects.push(EmoteEffect::Dancer {
            file: file_id(name),
        });
        self.bits |= AGENT_EMOTE_DANCER;
        true
    }

    /// The view's advance check for an agent in `state`: what goes once
    /// the state is no emote state (12, 13).
    pub fn advance(&mut self, state: Option<CharAnimation>) -> Option<EmoteRemoval> {
        let held = self.bits & (AGENT_EMOTE_LINKED | AGENT_EMOTE_DANCER);
        let emoting = state.is_some_and(|s| s == EMOTE_STATE || s == EMOTE_LOOP_STATE);
        if held == 0 || emoting {
            return None;
        }
        self.bits &= !(AGENT_EMOTE_LINKED | AGENT_EMOTE_DANCER);
        Some(EmoteRemoval {
            links: held & AGENT_EMOTE_LINKED != 0,
            dancer: held & AGENT_EMOTE_DANCER != 0,
        })
    }
}

impl AgentScene {
    /// The `CastView::Emote` arm: the emote action on `agent`'s model —
    /// the gates, the effects ([`EmoteEffects::process`], kept for
    /// [`Self::take_emote_plans`]), then the play. Nothing is linked on a
    /// corpse; the bit is set all the same.
    pub(super) fn emote(&mut self, agent: u32, emote: u32, (variant, flags): (u32, u32)) {
        let Self {
            agents,
            models,
            emote_plans,
            ..
        } = self;
        let Some(held) = agents.get_mut(&agent) else {
            return;
        };
        let Some((key, Some(model))) = models.get(held.model) else {
            return;
        };
        let Some(skeleton) = model.skeleton() else {
            return;
        };
        let set = model.animations_for(held.wield);
        if !held.animator.emote_admits(set, emote, flags) {
            return;
        }
        let class = match key.kind {
            AgentKind::Player { appearance, .. } => Some(EmoteClass::of_player(appearance)),
            _ => None,
        };
        let (play, mut effects) = held.emote_effects.process(class, emote, flags);
        if held.animator.is_corpse() {
            effects.retain(|e| !matches!(e, EmoteEffect::Link { .. }));
        }
        held.animator
            .play_emote(set, &skeleton, play, (variant, flags));
        if !effects.is_empty() && emote_plans.len() < MAX_EMOTE_PLANS {
            emote_plans.push(EmotePlan { agent, effects });
        }
    }

    /// The emote effects raised since the last call, in order.
    pub fn take_emote_plans(&mut self) -> Vec<EmotePlan> {
        std::mem::take(&mut self.emote_plans)
    }

    /// The view's advance removals, every drawn agent's
    /// ([`EmoteEffects::advance`]).
    pub fn take_emote_removals(&mut self) -> Vec<(u32, EmoteRemoval)> {
        self.agents
            .iter_mut()
            .filter_map(|(&agent, held)| {
                let state = held.animator.state();
                Some((agent, held.emote_effects.advance(state)?))
            })
            .collect()
    }

    /// `agent`'s emote bits (`AGENT_EMOTE_*`), `0` when not drawn.
    #[must_use]
    pub fn emote_bits(&self, agent: u32) -> u32 {
        self.agents
            .get(&agent)
            .map_or(0, |held| held.emote_effects.bits())
    }
}

#[cfg(test)]
mod tests;
