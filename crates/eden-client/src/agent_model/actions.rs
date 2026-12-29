//! What the server's messages do to a drawn agent: casts, attacks, status
//! words and the class override.

use super::{AgentScene, MAX_STATUSES, attack, cast, death, deformer, rig};

impl AgentScene {
    /// One processed cast action on its caster's model ([`cast`]): a spell
    /// warmup's loop and release, or a fizzle's return to the default
    /// animation. An agent not drawn (or without a skeleton) is skipped.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per CastView kind; splitting the match would only move its arms apart"
    )]
    pub fn cast(&mut self, view: &crate::casting::CastView) {
        use crate::casting::CastView;
        let agent = match *view {
            CastView::SpellWarmup { agent, .. }
            | CastView::Fizzle { agent, .. }
            | CastView::Attack { agent, .. }
            | CastView::Pickup { agent, .. }
            | CastView::Stun { agent, .. }
            | CastView::AttackFizzle { agent }
            | CastView::CinematicSequence { agent, .. }
            | CastView::CinematicSequenceStop { agent }
            | CastView::Deformer { agent, .. } => agent,
            CastView::Status { agent, status } => {
                self.status(agent, status);
                return;
            }
            // The emote action with its effects.
            CastView::Emote {
                agent,
                emote,
                variant,
                flags,
            } => {
                self.emote(agent, emote, (variant, flags));
                return;
            }
            // Models of their own (ghosts, links), and the pain sound: the
            // agent view's.
            CastView::Aura { .. }
            | CastView::WeaponsHide { .. }
            | CastView::FadeTarget { .. }
            | CastView::Effect { .. }
            | CastView::SkillWarmup { .. }
            | CastView::Bang { .. }
            | CastView::Missile { .. }
            | CastView::EffectPoint { .. }
            | CastView::Damage { .. }
            | CastView::Contact { .. }
            | CastView::Miss { .. } => return,
        };
        let Some(held) = self.agents.get_mut(&agent) else {
            return;
        };
        // Parsed only by the arms that play a sequence.
        let (models, at) = (&self.models, held.model);
        let rig = || rig(models, at);
        match *view {
            CastView::SpellWarmup {
                duration,
                foreign_target,
                kind,
                flags,
                animations,
                ..
            } => {
                let Some((model, skeleton)) = rig() else {
                    return;
                };
                let warmup = cast::Warmup {
                    duration,
                    foreign_target,
                    kind,
                    flags,
                    animations,
                };
                held.animator
                    .spell_warmup(model.animations_for(held.wield), &skeleton, &warmup);
            }
            CastView::Fizzle { spell, .. } => held.animator.fizzle(spell),
            CastView::Attack {
                duration,
                dual,
                skill,
                ..
            } => {
                let Some((model, skeleton)) = rig() else {
                    return;
                };
                let attack = attack::Attack {
                    duration,
                    dual,
                    skill,
                };
                let swing = held.animator.attack_warmup(
                    model.animations_for(held.wield),
                    &skeleton,
                    &attack,
                );
                tracing::debug!(
                    agent,
                    d = duration,
                    dual,
                    natural = swing.natural,
                    hit_offset = ?swing.offset,
                    play = ?swing.play,
                    "attack swing played"
                );
            }
            CastView::AttackFizzle { .. } => held.animator.attack_fizzle(),
            // The cinematic's character animations.
            CastView::CinematicSequence {
                anim,
                looped,
                offset,
                ..
            } => {
                let Some((model, skeleton)) = rig() else {
                    return;
                };
                held.animator.cinematic_sequence(
                    model.animations_for(held.wield),
                    &skeleton,
                    anim,
                    (looped, offset),
                );
            }
            CastView::CinematicSequenceStop { .. } => held.animator.cinematic_sequence_stop(),
            // The model's deformer add / remove / offset update on the
            // first sequence of the id (`deformer`).
            CastView::Deformer { id, op, .. } => {
                let Some((model, own)) = rig() else {
                    return;
                };
                let Some(sequence) = deformer::sequence_by_id(&own, id) else {
                    return;
                };
                let deformers = held.animator.deformers_mut();
                match op {
                    crate::casting::DeformerOp::Add { weight, flags } => {
                        if let Some(holder) = model.skeleton_for(Some(sequence)) {
                            deformers.add(&own, &holder, sequence, weight, flags);
                        }
                    }
                    crate::casting::DeformerOp::Remove => deformers.remove(sequence),
                    crate::casting::DeformerOp::Offset(f) => deformers.offset(sequence, f),
                }
            }
            CastView::Pickup { .. } => {
                let Some((model, skeleton)) = rig() else {
                    return;
                };
                held.animator
                    .pickup(model.animations_for(held.wield), &skeleton);
            }
            // The knockdown's fall and get-up (`stun`).
            CastView::Stun { duration, .. } => {
                let Some((model, skeleton)) = rig() else {
                    return;
                };
                held.animator
                    .stun(model.animations_for(held.wield), &skeleton, duration);
            }
            // The others returned above.
            _ => {}
        }
    }

    /// `174`'s `ClassOverride` (`on`) or its revert on
    /// `agent` (`class_override`). The override's redraw (the agent's
    /// kind changed, [`Self::sync_ready`]) plays
    /// `class_override::OVERRIDE_STATE` when the new model has it; a
    /// revert's plays the default animation (a fresh animator's).
    pub fn class_override(&mut self, agent: u32, on: bool) {
        if !on {
            self.class_overridden.remove(&agent);
        } else if self.class_overridden.len() < MAX_STATUSES {
            self.class_overridden.insert(agent);
        }
    }

    /// The contact hit's flinch on drawn agent `victim`
    /// (`AgentAnimator::flinch`, with its last status word): the
    /// sequence blended, if any.
    pub fn flinch(&mut self, victim: u32, critical: bool) -> Option<u32> {
        let status = self.statuses.get(&victim).copied().unwrap_or(0);
        let held = self.agents.get_mut(&victim)?;
        let (model, skeleton) = rig(&self.models, held.model)?;
        held.animator.flinch(
            model.animations_for(held.wield),
            &skeleton,
            critical,
            status,
        )
    }

    /// The effect status's death bit for `agent` ([`death`]): a change of
    /// [`death::STATUS_DEAD`] against the last word kills or raises a drawn
    /// agent; an agent not drawn yet keeps the word for its spawn.
    pub(super) fn status(&mut self, agent: u32, status: u32) {
        let old = self.statuses.get(&agent).copied().unwrap_or(0);
        if self.statuses.len() < MAX_STATUSES || self.statuses.contains_key(&agent) {
            self.statuses.insert(agent, status);
        }
        if (old ^ status) & death::STATUS_DEAD == 0 {
            return;
        }
        let Some(held) = self.agents.get_mut(&agent) else {
            return;
        };
        let Some((model, skeleton)) = rig(&self.models, held.model) else {
            return;
        };
        let set = model.animations_for(held.wield);
        if status & death::STATUS_DEAD != 0 {
            held.animator.death(set, &skeleton);
        } else {
            held.animator.resurrect(set, &skeleton);
        }
    }

    /// This scene with no agent and no model, for a view that draws them all
    /// again: what one message said once stays (the status words, so a dead
    /// agent spawns dead; the overrides not redrawn yet), and so does the
    /// instance count (a sound of an old instance finds no new one).
    #[must_use]
    pub fn emptied(&mut self) -> Self {
        Self {
            statuses: std::mem::take(&mut self.statuses),
            class_overridden: std::mem::take(&mut self.class_overridden),
            instances: self.instances,
            ..Self::default()
        }
    }

    /// Keeps the status words of the agents `known` admits: a word goes with
    /// its agent, so a reused id spawns without the old agent's death or limp,
    /// and the map holds only live agents ([`MAX_STATUSES`] stays the bound for
    /// one instance's live agents).
    pub fn retain_statuses(&mut self, known: impl Fn(u32) -> bool) {
        self.statuses.retain(|&id, _| known(id));
    }

    /// Agent `id`'s last status word (`240`/`241`); `0` before one came.
    #[must_use]
    pub fn status_word(&self, id: u32) -> u32 {
        self.statuses.get(&id).copied().unwrap_or(0)
    }
}
