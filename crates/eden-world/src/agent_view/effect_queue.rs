//! The cast effects and auras waiting for their model: the role of the
//! pending ghost queue, in Eden's shape.
//!
//! In the window an effect's model decodes on the agent-models worker
//! (`model_loads`). Until it is back the effect waits here and is run again
//! each frame. A cast effect then plays late, as the client's pending ghost
//! also waits for the model's preload to be ready. An aura's "on" comes once, so a
//! waiting aura is never dropped for its model, and its "off" cancels it.

use std::collections::VecDeque;

/// The most effects waiting. Past it the oldest goes (reported once).
pub(super) const MAX_WAITING: usize = 512;

/// One effect waiting for its model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Waiting {
    /// `effect` cast on `agent` (`Live::cast_effect`).
    Cast { agent: u32, effect: u32 },
    /// Model `file` on `agent` (`Live::agent_ghost`, the fizzle's).
    Ghost { agent: u32, file: u32 },
    /// `aura` turned on on `agent` (`Live::aura`).
    Aura { agent: u32, aura: u32 },
    /// `effect` at a world point for `duration` seconds
    /// (`Live::world_effect`).
    Point {
        at: [f32; 2],
        plane: u16,
        effect: u32,
        duration: u8,
    },
    /// A contact blow's model `file` at `position` (`Live::contact_blow`).
    Blow { file: u32, position: [f32; 3] },
    /// A projectile launched by `agent` at `since` (`Live::missile`): it
    /// joins its flight where it would be by now.
    Missile {
        agent: u32,
        missile: eden_client::casting::Missile,
        since: std::time::Instant,
    },
}

/// The effects waiting, oldest first.
#[derive(Debug, Default)]
pub(super) struct EffectQueue {
    waiting: VecDeque<Waiting>,
    /// Whether [`MAX_WAITING`] dropped one (said once).
    overflowed: bool,
}

impl EffectQueue {
    /// `effect` waits, behind those already waiting. Full, the oldest that is
    /// not an aura's "on" goes: an "on" comes once, so the high-rate blows
    /// and points may not push it out. With only auras waiting the
    /// oldest goes, so the bound holds.
    pub(super) fn push(&mut self, effect: Waiting) {
        if self.waiting.len() >= MAX_WAITING {
            let oldest = self
                .waiting
                .iter()
                .position(|w| !matches!(w, Waiting::Aura { .. }))
                .unwrap_or(0);
            self.waiting.remove(oldest);
            if !self.overflowed {
                self.overflowed = true;
                eden_base::report(&format_args!(
                    "agent effects: over {MAX_WAITING} waiting for their models; the oldest dropped"
                ));
            }
        }
        self.waiting.push_back(effect);
    }

    /// An aura's "off": its waiting "on"s go, as removing a link takes every
    /// link of the pair.
    pub(super) fn cancel_aura(&mut self, agent: u32, aura: u32) {
        self.waiting
            .retain(|held| *held != Waiting::Aura { agent, aura });
    }

    /// Everything waiting, oldest first; what still waits is pushed again.
    pub(super) fn take(&mut self) -> Vec<Waiting> {
        self.waiting.drain(..).collect()
    }

    /// Whether nothing waits.
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{EffectQueue, MAX_WAITING, Waiting};

    /// Fails when an aura's "off" leaves its waiting "on", takes another
    /// pair's, or the queue reorders.
    #[test]
    fn an_aura_off_cancels_only_its_own_waiting_on() {
        let mut queue = EffectQueue::default();
        queue.push(Waiting::Aura { agent: 1, aura: 5 });
        queue.push(Waiting::Cast {
            agent: 1,
            effect: 620,
        });
        queue.push(Waiting::Aura { agent: 2, aura: 5 });
        queue.push(Waiting::Aura { agent: 1, aura: 5 });
        queue.cancel_aura(1, 5);
        assert_eq!(
            queue.take(),
            vec![
                Waiting::Cast {
                    agent: 1,
                    effect: 620
                },
                Waiting::Aura { agent: 2, aura: 5 },
            ]
        );
        assert!(queue.is_empty(), "taken");
    }

    /// An aura's one-time "on" survives a flood of blows (map entry
    /// into a fight with the worker backlogged). **Fails if** the full queue
    /// drops the oldest entry whatever it is.
    #[test]
    fn a_waiting_aura_outlives_a_flood_of_blows() {
        let mut queue = EffectQueue::default();
        queue.push(Waiting::Aura { agent: 1, aura: 5 });
        for _ in 0..MAX_WAITING.saturating_mul(2) {
            queue.push(Waiting::Blow {
                file: 9,
                position: [0.0; 3],
            });
        }
        let waiting = queue.take();
        assert_eq!(waiting.len(), MAX_WAITING, "bounded");
        assert_eq!(waiting.first(), Some(&Waiting::Aura { agent: 1, aura: 5 }));
    }

    /// Fails when the queue grows past its bound or drops the newest instead of
    /// the oldest.
    #[test]
    fn the_queue_is_bounded_and_drops_the_oldest() {
        let mut queue = EffectQueue::default();
        let total = u32::try_from(MAX_WAITING).expect("small").saturating_add(2);
        for agent in 0..total {
            queue.push(Waiting::Cast { agent, effect: 1 });
        }
        let held = queue.take();
        assert_eq!(held.len(), MAX_WAITING);
        assert_eq!(
            held.first(),
            Some(&Waiting::Cast {
                agent: 2,
                effect: 1
            })
        );
        assert_eq!(
            held.last(),
            Some(&Waiting::Cast {
                agent: total.saturating_sub(1),
                effect: 1
            })
        );
    }
}
