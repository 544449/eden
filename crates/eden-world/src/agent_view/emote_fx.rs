//! The Collector's Edition dance effects on the agent view
//! — the emote action's link adds and the collector dancers' ghost,
//! and the character advance's removals. The rules are
//! `eden_client::agent_model::emote_effects`'; this is the ghosts' side.
//!
//! - adding a link: one ghost per model (type 5: two), looping until removed,
//!   following the agent's point (the type's, else `0x8ebf` when the agent has
//!   not it), as an aura's ([`Live::aura`]'s divergences: the child plays its
//!   own sequence 0, no link scale, removed at once). No second link of the
//!   same kind. No preload gate — a model still loading is linked once it is
//!   back, unless the emote ended first.
//! - The dancer: a ghost that stays until removed (its first sequence of id
//!   `0x43394f1d`, else index 0), turned to the agent's facing, not following.
//! - A link or dancer whose bit the agent no longer holds goes (the emote
//!   ended, or the agent left or was redrawn).
//!
//! `EDEN_EMOTE=<emote hex>,<flags>[,<frame>]` (Eden's check, no client
//! counterpart): at that frame (default 30) every drawn agent plays that
//! looping emote with those flags, for the offline shots.

use std::collections::BTreeMap;

use eden_client::agent_model::emote_effects::{
    AGENT_EMOTE_DANCER, AGENT_EMOTE_LINKED, EmoteEffect, LINK_FALLBACK_POINT, LinkKind,
};
use eden_client::agent_model::ghost::{DURATION_FOREVER, GhostId};
use eden_client::casting::{CastView, EMOTE_FLAG_LOOP};

use super::effects::EffectLoad;
use super::{GHOST_ID_BASE, Inner, Live};

/// The offline emote's variable.
const EMOTE_ENV: &str = "EDEN_EMOTE";
/// [`EMOTE_ENV`]'s default frame.
const EMOTE_DEFAULT_FRAME: u32 = 30;
/// The most effects waiting on their model. **Eden's bound**: past it a new
/// one is dropped.
const MAX_WAITING: usize = 64;

/// The emote effects the agent view holds between frames.
#[derive(Debug, Default)]
pub(super) struct EmoteFx {
    /// Each `(agent, kind)` link's ghosts.
    links: BTreeMap<(u32, LinkKind), Vec<GhostId>>,
    /// The dancer table: each agent's dancer.
    dancers: BTreeMap<u32, GhostId>,
    /// Effects whose model is still loading.
    waiting: Vec<(u32, EmoteEffect)>,
    /// [`EMOTE_ENV`]'s emote, until issued.
    debug: Option<DebugEmote>,
    /// [`EMOTE_ENV`] is set.
    debug_read: bool,
    /// [`EMOTE_ENV`] was looked at (unset, it was read
    /// twice every frame).
    debug_checked: bool,
}

/// [`EMOTE_ENV`]'s offline emote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DebugEmote {
    emote: u32,
    flags: u32,
    /// Frames until it is issued.
    delay: u32,
}

impl DebugEmote {
    /// `<emote hex>,<flags>[,<frame>]`, if well formed.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(',').map(str::trim);
        let emote = parts.next()?;
        let emote = u32::from_str_radix(emote.trim_start_matches("0x"), 16).ok()?;
        let flags = parts.next()?.parse().ok()?;
        let delay = match parts.next() {
            Some(frame) => frame.parse().ok()?,
            None => EMOTE_DEFAULT_FRAME,
        };
        Some(Self {
            emote,
            flags,
            delay,
        })
    }
}

/// The bit an effect's ghosts live under.
const fn bit_of(effect: EmoteEffect) -> u32 {
    match effect {
        EmoteEffect::Link { .. } => AGENT_EMOTE_LINKED,
        EmoteEffect::Dancer { .. } | EmoteEffect::RemoveDancer => AGENT_EMOTE_DANCER,
    }
}

impl Live {
    /// The emote effects the scene raised (`AgentScene::take_emote_plans`),
    /// after a `CastView::Emote`.
    pub(super) fn emote_effects(&mut self, inner: &Inner) {
        for plan in self.world.take_emote_plans() {
            for effect in plan.effects {
                self.emote_effect(inner, plan.agent, effect);
            }
        }
    }

    fn emote_effect(&mut self, inner: &Inner, agent: u32, effect: EmoteEffect) {
        let debug = self.emote_fx.debug_read;
        match effect {
            EmoteEffect::RemoveDancer => {
                if let Some(id) = self.emote_fx.dancers.remove(&agent) {
                    self.ghosts.destroy(id);
                }
                self.emote_fx
                    .waiting
                    .retain(|(a, e)| !(*a == agent && matches!(e, EmoteEffect::Dancer { .. })));
            }
            EmoteEffect::Link { kind, file } => {
                if self.emote_fx.links.contains_key(&(agent, kind)) {
                    return;
                }
                let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
                    self.wait_emote_effect(agent, effect);
                    return;
                };
                let Some(model) = loaded else {
                    return;
                };
                let mut ids = Vec::new();
                for point in kind.points(model.preferred_link_point) {
                    let point = if self.world.point(agent, point).is_some() {
                        point
                    } else {
                        LINK_FALLBACK_POINT
                    };
                    let at = self
                        .world
                        .point(agent, point)
                        .or_else(|| self.world.placement(agent).map(|(p, _)| p.position));
                    let Some(position) = at else {
                        continue;
                    };
                    let id = self.ghosts.create(
                        file,
                        position,
                        DURATION_FOREVER,
                        model.sequence.as_ref(),
                        model.length,
                    );
                    self.ghosts.set_follow(id, agent, Some(point));
                    ids.push(id);
                    if debug {
                        eden_base::report(&format_args!(
                            "emote: agent {agent}: link {kind:?} file {file} at point {point:#x}"
                        ));
                    }
                }
                if !ids.is_empty() {
                    self.emote_fx.links.insert((agent, kind), ids);
                }
            }
            EmoteEffect::Dancer { file } => {
                let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
                    self.wait_emote_effect(agent, effect);
                    return;
                };
                let Some(model) = loaded else {
                    return;
                };
                let Some((placement, _)) = self.world.placement(agent) else {
                    return;
                };
                let id = self.ghosts.create(
                    file,
                    placement.position,
                    DURATION_FOREVER,
                    model.dance_sequence.as_ref(),
                    model.length,
                );
                self.ghosts.set_direction(id, placement.facing);
                if let Some(old) = self.emote_fx.dancers.insert(agent, id) {
                    self.ghosts.destroy(old);
                }
                if debug {
                    eden_base::report(&format_args!(
                        "emote: agent {agent}: dancer file {file} (dance sequence {})",
                        model.dance_sequence.is_some()
                    ));
                }
            }
        }
    }

    fn wait_emote_effect(&mut self, agent: u32, effect: EmoteEffect) {
        if self.emote_fx.waiting.len() < MAX_WAITING {
            self.emote_fx.waiting.push((agent, effect));
        }
    }

    /// The frame's emote work: [`EMOTE_ENV`]'s emote when due,
    /// the character advance's removals (`AgentScene::take_emote_removals`),
    /// the effects whose bit went, then those whose model came back.
    pub(super) fn emote_frame(&mut self, inner: &Inner) {
        self.debug_emote_frame(inner);
        let _ = self.world.take_emote_removals();
        let world = &self.world;
        let held = |agent: u32, bit: u32| world.emote_bits(agent) & bit != 0;
        let mut gone = Vec::new();
        self.emote_fx.links.retain(|&(agent, _), ids| {
            let keep = held(agent, AGENT_EMOTE_LINKED);
            if !keep {
                gone.append(ids);
            }
            keep
        });
        self.emote_fx.dancers.retain(|&agent, id| {
            let keep = held(agent, AGENT_EMOTE_DANCER);
            if !keep {
                gone.push(*id);
            }
            keep
        });
        self.emote_fx
            .waiting
            .retain(|(agent, effect)| held(*agent, bit_of(*effect)));
        if self.emote_fx.debug_read && !gone.is_empty() {
            eden_base::report(&format_args!("emote: {} effect ghosts removed", gone.len()));
        }
        for id in gone {
            self.ghosts.destroy(id);
        }
        for (agent, effect) in std::mem::take(&mut self.emote_fx.waiting) {
            self.emote_effect(inner, agent, effect);
        }
    }

    /// [`EMOTE_ENV`]: read once; when due, the emote on every drawn agent.
    fn debug_emote_frame(&mut self, inner: &Inner) {
        if !self.emote_fx.debug_checked {
            self.emote_fx.debug_checked = true;
            let text = std::env::var(EMOTE_ENV);
            self.emote_fx.debug_read = text.is_ok();
            self.emote_fx.debug = text.ok().and_then(|t| DebugEmote::parse(&t));
            if self.emote_fx.debug_read && self.emote_fx.debug.is_none() {
                eden_base::report(&format_args!(
                    "emote: {EMOTE_ENV} is not <emote hex>,<flags>[,<frame>]"
                ));
            }
        }
        let Some(debug) = self.emote_fx.debug.as_mut() else {
            return;
        };
        if debug.delay > 0 {
            debug.delay = debug.delay.saturating_sub(1);
            return;
        }
        let DebugEmote { emote, flags, .. } = *debug;
        self.emote_fx.debug = None;
        let agents: Vec<u32> = self
            .world
            .agents()
            .map(|(id, _)| id)
            .filter(|&id| id & GHOST_ID_BASE == 0)
            .collect();
        for agent in agents {
            self.world.cast(&CastView::Emote {
                agent,
                emote,
                variant: 0,
                flags: flags | EMOTE_FLAG_LOOP,
            });
            eden_base::report(&format_args!(
                "emote: agent {agent}: {emote:#x} flags {flags:#x} issued, bits {:#x}, state {:?}, at {:?}",
                self.world.emote_bits(agent),
                self.world
                    .animator(agent)
                    .and_then(eden_client::agent_model::AgentAnimator::state),
                self.world.placement(agent).map(|(p, _)| p.position)
            ));
        }
        self.emote_effects(inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `EDEN_EMOTE`'s forms.
    #[test]
    fn the_offline_emote_parses() {
        assert_eq!(
            DebugEmote::parse("43394f1d,14"),
            Some(DebugEmote {
                emote: 0x4339_4f1d,
                flags: 14,
                delay: EMOTE_DEFAULT_FRAME
            })
        );
        assert_eq!(
            DebugEmote::parse("0x31939cbb, 1, 5").map(|d| (d.emote, d.delay)),
            Some((0x3193_9cbb, 5))
        );
        assert_eq!(DebugEmote::parse("zz,1"), None);
    }
}
