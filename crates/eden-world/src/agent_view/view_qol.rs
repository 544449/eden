//! The renderer / camera QOL on the agent view: the screen
//! shake (`StoC` 69–71) onto the follow camera with GWToolbox's switch,
//! the free camera's height fix, and the drop filter handed to the
//! session world. The rules are `eden_client::walk::camera::shake` and
//! `eden_client::drop_filter`'s; this is wiring only.
//!
//! Each drawn drop's sparkle (a completed drop's
//! model 23098, `eden_client::drop_sparkle`) as a ghost on the drop, decided
//! once when the drop is first drawn (GWToolbox's switch "applies to drops
//! that appear after this setting has been changed"), gone with the drop.
//!
//! `174`'s class overrides fed to the scene
//! (`eden_client::agent_model::class_override`), the switch to the session.

use std::collections::BTreeMap;

use eden_client::agent_model::ghost::{DURATION_FOREVER, GhostId};
use eden_client::agent_model::{AgentFrame, AgentKind};
use eden_client::drop_sparkle::{SPARKLE_FILE_ID, sparkles};
use eden_client::walk::camera::shake::{ShakeMessage, Source, resolve, stopped};
use eden_link::game::ShakeAt;

use super::effects::EffectLoad;
use super::{Inner, Live};

/// The QOL switches the agent view holds between frames.
#[derive(Clone, Debug, Default)]
pub(super) struct ViewQol {
    /// `stop_screen_shake`.
    pub(super) stop_screen_shake: bool,
    /// `block_sparkly_drops_effect`.
    pub(super) block_drop_sparkle: bool,
    /// The drops' sparkles.
    sparkles: Sparkles,
}

/// Each drawn drop's sparkle, by agent: `None` for a drop decided without one.
#[derive(Clone, Debug, Default)]
struct Sparkles {
    by_agent: BTreeMap<u32, Option<GhostId>>,
    /// The drops whose drop sound played (once,
    /// whatever their sparkle's model is doing).
    sounded: std::collections::BTreeSet<u32>,
}

/// One frame's sparkle work ([`Sparkles::step`]).
#[derive(Debug, Default, PartialEq)]
struct SparkleStep {
    /// The new drops that sparkle, and where they stand.
    create: Vec<(u32, [f32; 3])>,
    /// Every new drop, sparkling or not, and where
    /// it stands (its drop completion sound).
    dropped: Vec<(u32, [f32; 3])>,
    /// The sparkles whose drop is no longer drawn (the item agent's destructor).
    destroy: Vec<GhostId>,
}

impl Sparkles {
    /// The frame's drops against the known ones: a drop gone takes its
    /// sparkle; a new one is decided now ([`sparkles`]): without one it is
    /// recorded at once, with one it waits for [`Sparkles::placed`].
    fn step(&mut self, frames: &[AgentFrame], block: bool) -> SparkleStep {
        let drops: BTreeMap<u32, (&AgentFrame, u32)> = frames
            .iter()
            .filter_map(|f| match &f.kind {
                AgentKind::GroundItem(item) => Some((f.agent_id, (f, item.flags))),
                _ => None,
            })
            .collect();
        let mut step = SparkleStep::default();
        self.by_agent.retain(|agent, ghost| {
            let kept = drops.contains_key(agent);
            if !kept && let Some(id) = ghost {
                step.destroy.push(*id);
            }
            kept
        });
        self.sounded.retain(|agent| drops.contains_key(agent));
        for (&agent, &(frame, flags)) in &drops {
            if self.sounded.insert(agent) {
                step.dropped.push((agent, frame.placement.position));
            }
            if self.by_agent.contains_key(&agent) {
                continue;
            }
            if sparkles(block, flags) {
                step.create.push((agent, frame.placement.position));
            } else {
                self.by_agent.insert(agent, None);
            }
        }
        step
    }

    /// Drop `agent`'s sparkle is `ghost` (`None`: its model refused).
    fn placed(&mut self, agent: u32, ghost: Option<GhostId>) {
        self.by_agent.insert(agent, ghost);
    }
}

/// One `69`–`71` as the camera's rules take it: the agent's or the point's
/// position looked up in `placement`.
fn message(
    (bits, at): eden_session::session_world::CameraShake,
    placement: impl Fn(u32) -> Option<[f32; 3]>,
) -> ShakeMessage {
    let source = match at {
        ShakeAt::Camera => Source::Camera,
        ShakeAt::Agent(agent) => Source::Agent {
            at: placement(agent),
        },
        ShakeAt::Point(xy, _) => Source::Point(xy.map(f32::from_bits)),
    };
    // A non-finite word is no shake: an infinite duration never decays and a
    // NaN magnitude puts NaN in the camera.
    let finite = |word: u32| {
        let v = f32::from_bits(word);
        if v.is_finite() { v } else { 0.0 }
    };
    ShakeMessage {
        magnitude: finite(bits[0]),
        seconds: finite(bits[1]),
        source,
    }
}

impl Live {
    /// The session's shakes since the last frame onto the camera,
    /// less those `StopScreenShake` stops.
    pub(super) fn feed_shakes(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let shakes = session.take_camera_shakes();
        if shakes.is_empty() {
            return;
        }
        let viewpoint = self.own_position();
        let world = &self.world;
        let stop = self.view_qol.stop_screen_shake;
        let Some(camera) = self.camera.as_mut() else {
            return;
        };
        for shake in shakes {
            let m = message(shake, |agent| {
                world.placement(agent).map(|(p, _)| p.position)
            });
            if stopped(&m, stop) {
                continue;
            }
            if let Some((magnitude, seconds)) = resolve(&m, viewpoint) {
                camera.shake(magnitude, seconds);
            }
        }
    }

    /// The drop completion's sparkle on each drop this frame draws, as a
    /// ghost following the drop (the item's render animates it with the
    /// item), looping until the drop goes. One whose model still loads is
    /// decided again next frame.
    pub(super) fn sparkle_drops(&mut self, inner: &Inner, frames: &[AgentFrame]) {
        let block = self.view_qol.block_drop_sparkle;
        let step = self.view_qol.sparkles.step(frames, block);
        for id in step.destroy {
            self.ghosts.destroy(id);
        }
        // On a completed drop the client plays a sound for the item's type, at the item
        // (`eden_client::pickup_sound::drop_file`).
        for &(agent, at) in &step.dropped {
            let file = eden_client::pickup_sound::drop_file(self.item_types.get(&agent).copied());
            self.step_sounds.push((
                file,
                eden_client::pickup_sound::FLAGS,
                at,
                0.0,
                super::effects::NO_SCRIPT_VARS,
                None,
            ));
        }
        for (agent, at) in step.create {
            let EffectLoad::Done(loaded) = self.effect_model(inner, SPARKLE_FILE_ID) else {
                return;
            };
            let ghost = loaded.map(|model| {
                let id = self.ghosts.create(
                    SPARKLE_FILE_ID,
                    at,
                    DURATION_FOREVER,
                    model.sequence.as_ref(),
                    model.length,
                );
                self.ghosts.set_follow(id, agent, None);
                id
            });
            self.view_qol.sparkles.placed(agent, ghost);
        }
    }

    /// The Options window's QOL prefs (`crate::map_view`, each frame).
    pub(super) fn apply_view_qol(&mut self, prefs: eden_client::options::CameraPrefs) {
        self.view_qol.stop_screen_shake = prefs.stop_screen_shake;
        self.view_qol.block_drop_sparkle = prefs.block_drop_sparkle;
        if let Some(camera) = self.camera.as_mut() {
            camera.set_debug_keep_height(prefs.free_cam_keep_height);
            camera.set_debug_smoothing(prefs.free_cam_smoothing);
            camera.set_free_cam_speed(prefs.free_cam_speed);
            camera.set_max_distance(prefs.max_distance);
        }
        if let Some(session) = self.session.as_ref() {
            session.set_drop_rules(prefs.drops);
            session.set_avatar_block(prefs.block_avatar_form);
        }
    }

    /// The session's `174` overrides since the last frame onto
    /// the scene, before its sync redraws the agents
    /// (`AgentScene::class_override`: state 15 on the new model).
    pub(super) fn feed_class_overrides(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        for (agent, on) in session.take_class_overrides() {
            self.world.class_override(agent, on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drop_frame(agent: u32, flags: u32, x: f32) -> AgentFrame {
        use eden_client::agent_model::Placement;
        use eden_client::agent_model::ground_item::GroundItem;
        AgentFrame {
            agent_id: agent,
            kind: AgentKind::GroundItem(GroundItem {
                file_id: 1234,
                flags,
                color: 0,
                material: 0,
                sex: 0,
            }),
            placement: Placement {
                position: [x, 0.0, 0.0],
                facing: [1.0, 0.0],
                scale: 1.0,
            },
            state: None,
            wield: 0,
            cape: None,
        }
    }

    /// A new drop sparkles unless its item flag `0x2000` is set or the
    /// switch is on, decided once (a later switch leaves it); a drop gone
    /// takes its sparkle; an NPC never gets one. **Fails if** a drop is
    /// decided twice, a gone drop keeps its sparkle, or the rule is ignored.
    #[test]
    fn a_drop_sparkles_once_and_its_sparkle_goes_with_it() {
        use eden_client::drop_sparkle::ITEM_FLAG_NO_SPARKLE;
        let mut s = Sparkles::default();
        let npc = AgentFrame {
            kind: AgentKind::Npc { model_file_id: 9 },
            ..drop_frame(3, 0, 0.0)
        };
        let frames = [
            drop_frame(1, 0, 5.0),
            drop_frame(2, ITEM_FLAG_NO_SPARKLE, 6.0),
            npc,
        ];
        let step = s.step(&frames, false);
        assert_eq!(step.create, vec![(1, [5.0, 0.0, 0.0])]);
        assert!(step.destroy.is_empty(), "nothing to destroy");
        // Both drops sound once, the NPC never.
        assert_eq!(
            step.dropped,
            vec![(1, [5.0, 0.0, 0.0]), (2, [6.0, 0.0, 0.0])]
        );
        // Still loading: asked again next frame, its sound not again.
        let again = s.step(&frames, false);
        assert_eq!(again.create.len(), 1);
        assert!(again.dropped.is_empty(), "sounded once");
        s.placed(1, Some(GhostId(40)));
        // Decided: the switch turned on later leaves both.
        assert_eq!(s.step(&frames, true), SparkleStep::default());
        // Drop 1 picked up: its sparkle goes; a new drop, blocked.
        let later = [
            drop_frame(2, ITEM_FLAG_NO_SPARKLE, 6.0),
            drop_frame(4, 0, 1.0),
        ];
        let step = s.step(&later, true);
        assert_eq!(step.destroy, vec![GhostId(40)]);
        assert!(step.create.is_empty(), "blocked");
        assert_eq!(
            step.dropped,
            vec![(4, [1.0, 0.0, 0.0])],
            "blocked, still heard"
        );
        assert_eq!(s.by_agent.get(&4), Some(&None));
    }

    /// A non-finite magnitude or duration from the wire is no shake, so an
    /// infinite one cannot run for good nor a NaN reach the camera.
    /// **Fails if** the bits pass unchecked.
    #[test]
    fn a_non_finite_shake_is_no_shake() {
        for (magnitude, seconds) in [
            (f32::NAN, 1.0),
            (2.0, f32::INFINITY),
            (f32::NEG_INFINITY, f32::NAN),
        ] {
            let m = message(
                ([magnitude.to_bits(), seconds.to_bits()], ShakeAt::Camera),
                |_| None,
            );
            assert!(m.magnitude.is_finite() && m.seconds.is_finite(), "{m:?}");
            assert!(
                m.magnitude.to_bits() == 0 || m.seconds.to_bits() == 0,
                "{m:?}"
            );
        }
    }

    /// The link's bits become the rules' message: the magnitude first, the
    /// seconds second, an agent's position looked up, a point's bits read as
    /// floats.
    #[test]
    fn a_link_shake_becomes_the_cameras_message() {
        let bits = [5.0_f32.to_bits(), 0.75_f32.to_bits()];
        let m = message((bits, ShakeAt::Agent(9)), |a| {
            (a == 9).then_some([1.0, 2.0, 3.0])
        });
        assert_eq!(m.magnitude.to_bits(), 5.0_f32.to_bits());
        assert_eq!(m.seconds.to_bits(), 0.75_f32.to_bits());
        assert_eq!(
            m.source,
            Source::Agent {
                at: Some([1.0, 2.0, 3.0])
            }
        );
        let p = message(
            (
                bits,
                ShakeAt::Point([10.0_f32.to_bits(), (-4.0_f32).to_bits()], 0),
            ),
            |_| None,
        );
        assert_eq!(p.source, Source::Point([10.0, -4.0]));
        assert_eq!(
            message((bits, ShakeAt::Camera), |_| None).source,
            Source::Camera
        );
    }
}
