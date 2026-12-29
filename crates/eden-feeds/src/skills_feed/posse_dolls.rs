//! The posse row's figures.

use std::collections::{BTreeMap, BTreeSet};

use super::{MOCK_AGENT, SkillsHost};

/// The posse dolls' scenes: a subject per viewport the window shows
/// ([`SkillsHost::posse_dolls`]), decoded and built on change (an open or a
/// posse change) on the dolls' worker (`ui_viewport_scene::doll_worker`), as
/// the Inventory doll is; a cell keeps its old scene until the new one arrives.
/// A closed window's scenes are kept: reopened on the same subjects, every card
/// shows at once. A subject loads as the world loads it, its pregame geometry
/// (`ui_viewport_scene::decode_subject`) only for a still when that will not; a
/// subject Eden cannot decode (no kind, no archive) gets no scene and its cell
/// shows the roster's background.
#[derive(Debug, Default)]
pub struct PosseDolls {
    wanted: BTreeMap<eden_ui::game::ViewportId, Option<eden_client::agent_model::AgentKind>>,
    shown: BTreeMap<eden_ui::game::ViewportId, Option<eden_client::agent_model::AgentKind>>,
    /// Each moving doll's animation and when it last moved (the doll's render
    /// animates it).
    moving: BTreeMap<
        eden_ui::game::ViewportId,
        (
            eden_figures::ui_viewport_scene::doll_motion::DollMotion,
            Option<std::time::Instant>,
        ),
    >,
    /// The scenes asked for and not yet arrived, and when the first of
    /// them was asked (the log's open-to-every-card time).
    waiting: (
        BTreeSet<eden_ui::game::ViewportId>,
        Option<std::time::Instant>,
    ),
    /// Scenes kept for a closed window (in `shown`, not in `wanted`).
    hidden: BTreeSet<eden_ui::game::ViewportId>,
}

impl SkillsHost {
    /// The posse dolls this frame: each shown agent's scene
    /// (`eden_ui::game::skills_window::POSSE_DOLLS` + its cell); empty while
    /// the window is closed.
    pub fn posse_dolls(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        let mut dolls: Vec<_> = if self.window.is_none() {
            Vec::new()
        } else {
            self.posse
                .iter()
                .take(eden_ui::game::inventory::posse::CELLS)
                .enumerate()
                .map(|(i, &agent)| {
                    let base = eden_ui::game::skills_window::POSSE_DOLLS;
                    (
                        eden_ui::game::inventory::posse::doll_viewport(base, i),
                        agent,
                    )
                })
                .collect()
        };
        // The Hero window's doll shows the controlled agent.
        if self.hero.is_some() {
            let agent = self.posse.first().copied().unwrap_or(MOCK_AGENT);
            dolls.push((eden_ui::game::hero_window::PORTRAIT_DOLL, agent));
        }
        dolls
    }
}

impl PosseDolls {
    /// This frame's subjects; the scenes follow on the next [`Self::feed`].
    pub fn set_subjects(
        &mut self,
        subjects: Vec<(
            eden_ui::game::ViewportId,
            Option<eden_client::agent_model::AgentKind>,
        )>,
    ) {
        self.wanted = subjects.into_iter().collect();
    }

    /// Keeps the scenes no longer wanted, asks `worker` for the changed
    /// ones and shows those that arrived.
    ///
    /// # Errors
    ///
    /// A GPU condition from a doll's build.
    pub fn feed(
        &mut self,
        viewports: &mut eden_render::ui_viewport::UiViewports,
        worker: &mut eden_figures::ui_viewport_scene::doll_worker::DollWorker,
    ) -> Result<(), eden_render::RenderError> {
        use eden_figures::ui_viewport_scene::doll_worker::DollBuilt;

        use eden_figures::ui_viewport_scene::doll_worker::DollFraming;
        for &id in self.shown.keys() {
            if !self.wanted.contains_key(&id) && self.hidden.insert(id) {
                self.waiting.0.remove(&id);
                if let Some((_, moved)) = self.moving.get_mut(&id) {
                    *moved = None;
                }
            }
        }
        for (&id, kind) in &self.wanted {
            let was_hidden = self.hidden.remove(&id);
            if self.shown.get(&id) == Some(kind) {
                continue;
            }
            // A kept scene of another subject is not shown meanwhile.
            if was_hidden {
                viewports.remove(id.0);
                self.moving.remove(&id);
            }
            self.shown.insert(id, kind.clone());
            if let Some(kind) = kind {
                worker.request(viewports, id, kind.clone(), DollFraming::Portrait);
                if self.waiting.0.is_empty() {
                    self.waiting.1 = Some(std::time::Instant::now());
                }
                self.waiting.0.insert(id);
            } else {
                self.waiting.0.remove(&id);
                worker.forget(id);
                viewports.remove(id.0);
                eden_base::report::ui_demo_report(&format_args!(
                    "skills window: posse doll {id:?} has no subject"
                ));
            }
        }
        // A kept scene's request may still arrive.
        for &id in self.shown.keys() {
            let Some(arrival) = worker.take(id) else {
                continue;
            };
            self.moving.remove(&id);
            match arrival.built? {
                DollBuilt::Portrait(scene) => viewports.show_scene(id.0, scene),
                DollBuilt::AnimatedPortrait(built) => {
                    viewports.show_scene(id.0, built.scene);
                    if let Some(scene) = viewports.scene(id.0) {
                        scene.set_pose(Some(built.pose));
                        scene.set_fov_y_radians(built.fov_y);
                    }
                    if let Some(motion) = built.motion {
                        self.moving.insert(id, (motion, None));
                    }
                }
                DollBuilt::Doll(_) | DollBuilt::Reward(_) | DollBuilt::Nothing => {
                    viewports.remove(id.0);
                }
            }
            // The subject's kind (no names): which decode path refused.
            let kind = match self.shown.get(&id).and_then(Option::as_ref) {
                Some(eden_client::agent_model::AgentKind::Player { .. }) => "player",
                Some(eden_client::agent_model::AgentKind::Npc { .. }) => "npc model",
                Some(eden_client::agent_model::AgentKind::CompositeNpc { .. }) => "composite",
                Some(eden_client::agent_model::AgentKind::GroundItem(_)) => "ground item",
                None => "none",
            };
            eden_base::report::ui_demo_report(&format_args!(
                "skills window: posse doll {id:?} [{kind}] {} (worker: decode {:.1} ms, build {:.1} ms)",
                if arrival.decoded {
                    "loaded"
                } else {
                    "has no decodable subject"
                },
                arrival.decode.as_secs_f64() * 1000.0,
                arrival.build.as_secs_f64() * 1000.0
            ));
            if self.waiting.0.remove(&id)
                && self.waiting.0.is_empty()
                && let Some(asked) = self.waiting.1.take()
            {
                eden_base::report::ui_demo_report(&format_args!(
                    "skills window: every posse doll arrived {:.1} ms after the first ask",
                    asked.elapsed().as_secs_f64() * 1000.0
                ));
            }
        }
        // Each moving doll steps by the time since its last step (none on the
        // first) and takes the pose; a kept one waits.
        let now = std::time::Instant::now();
        for (id, (motion, moved)) in &mut self.moving {
            if self.hidden.contains(id) {
                continue;
            }
            let dt = moved.map_or(0.0, |then| now.duration_since(then).as_secs_f32());
            *moved = Some(now);
            motion.advance(dt);
            if let Some(scene) = viewports.scene(id.0) {
                motion.pose(scene);
            }
        }
        Ok(())
    }
}
