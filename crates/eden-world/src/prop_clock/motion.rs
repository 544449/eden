//! The props' animation, wind and cloth, frame by frame.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eden_base::run_env::MAP_GAME_UP;
use eden_client::props::animation::{FrameStep, PropAnimation};
use eden_mapdraw::particle_draw::ScenePool;

use super::PropClock;
use super::binding::offline_flow;
use super::effects::MAX_PENDING_SOUNDS;
use super::occlusion::outside_frustum;

/// Frames between two cost lines in the log.
const REPORT_EVERY: u32 = 600;

/// Effect instances the bind line names.
pub(super) const REPORT_PLACEMENTS: usize = 12;

/// An untextured cloth piece's flat colour.
const CLOTH_COLOUR: [f32; 3] = [0.62, 0.66, 0.74];

#[derive(Debug, Default)]
pub(super) struct Cost {
    frames: u32,
    total: Duration,
    worst: Duration,
    pub(super) posed: usize,
    culled: usize,
}

impl PropClock {
    /// `270 PropAnimation {tag, anim, b}`: prop `tag` plays sequence
    /// `PROP_ANIMATIONS[anim]` under `prop_animation_flags(b)`, now or once the
    /// map's props are bound. An `anim` past the table is reported and dropped
    /// (the client reads past it).
    pub fn server_animation(&mut self, tag: u16, anim: u8, b: u32) {
        use eden_client::props::animation::{PROP_ANIMATIONS, prop_animation_flags};
        let Some(&sequence) = PROP_ANIMATIONS.get(usize::from(anim)) else {
            eden_base::report(&format_args!(
                "270 PropAnimation: tag {tag} names animation {anim}, past the table"
            ));
            return;
        };
        self.set_server_animation(tag, sequence, prop_animation_flags(b));
    }

    /// Keeps and applies one prop's server sequence.
    pub(super) fn set_server_animation(&mut self, tag: u16, sequence: u32, flags: u32) {
        self.server.insert(tag, (sequence, flags));
        // The prop's emitters and bolts follow the sequence too.
        let effects = self.effects.set_animation(tag, sequence, flags);
        let applied = self.animation.set_animation(tag, sequence, flags) || effects;
        eden_base::report(&format_args!(
            "prop tag {tag}: sequence {sequence:#x} flags {flags} {}",
            if applied {
                "set"
            } else {
                "kept for the map's props"
            }
        ));
    }

    /// (the explorer's button): turns the offline idle on or off now. Off:
    /// every prop the idle set plays its model's first sequence; on: every free
    /// tagged prop plays its idle again (a prop the server set, or one with an
    /// override, keeps what it plays). Returns how many props changed. A live
    /// session's props are the server's either way.
    pub fn set_offline_idle(&mut self, on: bool) -> usize {
        self.idle_switch = Some(on);
        if !offline_flow() {
            return 0;
        }
        if on {
            self.animation.play_idle()
        } else {
            self.animation.drop_idle()
        }
    }

    /// (the explorer's properties window): map prop `prop_index` plays `with`
    /// over the global rule. `false`: the prop is not posed per frame (a still
    /// model has no sequence to set), or its model cannot play it.
    pub fn set_prop_override(
        &mut self,
        prop_index: usize,
        with: eden_client::props::animation::SequenceOverride,
    ) -> bool {
        let idle_on = offline_flow() && self.offline_idle();
        self.animation
            .instance_of_prop(prop_index)
            .is_some_and(|at| self.animation.set_override(at, with, idle_on))
    }

    /// A new instance (`405`): the old map's `270`s and `271`s are dropped.
    pub fn clear_server_animations(&mut self) {
        self.server.clear();
        self.colours.clear();
        self.teams.clear();
    }

    /// The posed props as last posed (the triage ray crosses them).
    pub const fn animation(&self) -> &PropAnimation {
        &self.animation
    }

    /// The posed props, for the Prop window's clip
    /// controls (`PropAnimation::set_once` / `set_paused` / `seek`).
    pub const fn animation_mut(&mut self) -> &mut PropAnimation {
        &mut self.animation
    }

    /// The map's wind force this frame (`eden_client::map_content::wind`), for the
    /// agents' cloth.
    pub fn wind_force(&self) -> [f32; 3] {
        self.effects.wind_force()
    }

    /// Shared wind: the next advance's wind for the props' cloth
    /// (`None`: the map's own, unchanged).
    pub const fn set_shared_wind(&mut self, wind: Option<eden_client::weather::wind::SharedWind>) {
        self.effects.set_shared_wind(wind);
    }

    /// Shared wind: the map's own wind record.
    pub fn client_wind(&self) -> eden_client::weather::wind::ClientWind {
        self.effects.client_wind()
    }

    /// The map's unit wind direction, the cloud sheet's scroll.
    pub fn wind_direction(&self) -> [f32; 3] {
        self.effects.wind_direction()
    }

    /// Whether the window must keep repainting for the props.
    pub fn animates(&self) -> bool {
        self.animation.animates() || !self.uv.is_empty() || self.effects.animates()
    }

    /// Uploads every effect model's cloth pieces into the cloth layer (each
    /// with its draw state and stage program, and its translated `DX9S`
    /// technique when it has one, as an agent's cloth and every other prop
    /// part do: its pass's blend and alpha test cut the banner's transparent
    /// border and its program weights the gloss plate by the albedo's alpha,
    /// `Dx9sMapper::apply_prop_cloth`) and spawns one instance per prop
    /// carrying cloth, keyed by its effect instance.
    pub(super) fn upload_cloth(
        &mut self,
        scene: &mut eden_render::Scene,
        stages: &mut eden_mapdraw::stage_map::StageMapper,
    ) {
        let mut dx9s = scene.dx9s_rig().ok().flatten().map(|rig| {
            eden_mapdraw::dx9s_map::scene::Dx9sMapper::new(&rig).halving(self.halves_shader_light)
        });
        // No effect model's cube is uploaded: a cube sampler refuses its
        // pass, which keeps the piece on the stage path.
        let no_cubes = BTreeMap::new();
        let models: Vec<usize> = (0..self.effects.models().count()).collect();
        for m in models {
            let Some(model) = self.effects.model(m) else {
                continue;
            };
            if model.cloths().is_empty() {
                continue;
            }
            let pieces: Vec<usize> = model.cloths().iter().map(|(part, _)| *part).collect();
            let parts: Vec<eden_render::agent::AgentPart<'_>> = pieces
                .iter()
                .filter_map(|&i| {
                    let (desc, vertices, indices, min, max, _, texture, alpha_test) =
                        model.part(i)?;
                    let state = model
                        .part_state(i)
                        .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
                    Some(eden_render::agent::AgentPart {
                        geometry: eden_render::PartGeometry {
                            desc,
                            vertices,
                            indices,
                            min,
                            max,
                        },
                        appearance: eden_render::PartAppearance {
                            base_colour: CLOTH_COLOUR,
                            atlas: eden_mapdraw::map_frame::part_atlas(
                                texture,
                                &self.effect_textures,
                            ),
                            blend: eden_mapdraw::part_draw::part_blend(state),
                            alpha_test: eden_mapdraw::map_frame::cut_out(alpha_test),
                        },
                    })
                })
                .collect();
            if parts.len() != pieces.len() {
                continue;
            }
            let Ok(ids) = self
                .cloth
                .add_model(scene, (eden_render::Subject::Props, m), parts)
                .map(<[_]>::to_vec)
            else {
                continue;
            };
            for (id, &i) in ids.into_iter().zip(&pieces) {
                let state = model
                    .part_state(i)
                    .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
                eden_mapdraw::part_draw::apply_draw_state(scene, id, state);
                stages.apply(
                    scene,
                    id,
                    model.part_stages(i, stages.mod2x()),
                    &self.effect_textures,
                );
                if let Some(dx9s) = dx9s.as_mut() {
                    dx9s.apply_prop_cloth(
                        scene,
                        id,
                        (model, i),
                        (&self.effect_textures, &no_cubes),
                    );
                }
            }
        }
        if let Some(dx9s) = dx9s.as_ref() {
            eden_base::report(&format_args!(
                "{}",
                dx9s.line_of("prop cloth pieces", scene.dx9s_enabled())
            ));
        }
        for pose in self.effects.cloth_poses() {
            let id = u32::try_from(pose.instance).unwrap_or(u32::MAX);
            self.cloth.spawn(scene, id, pose.model);
        }
        // New cloth parts: every pose goes to them next frame.
        self.effects.invalidate_cloth_poses();
    }

    /// The last frame's CPU time in [`PropClock::animate`] (poses, UV
    /// scrolls, the effects' advance) and [`PropClock::feed_effects`] (cloth
    /// poses, the sprites handed to the scene), for `EDEN_FRAME_TIMING`.
    pub const fn last_costs(&self) -> (Duration, Duration) {
        self.spent
    }

    /// The Dev panel's "Freeze world": every step is 0 s while `on`.
    pub const fn set_frozen(&mut self, on: bool) {
        self.frozen = on;
    }

    /// Poses the next frame at clock `seconds` (the headless shot). A frame
    /// held where the last one was is that frame again.
    pub fn hold_at(&mut self, seconds: f32) {
        self.hold = Some(seconds);
    }

    /// One frame: advance, pose what is kept and changing, hand it to the
    /// scene. `eye`/`focus` are the orbit's, `aspect` and `fov_y` the frame's
    /// -- the camera `Scene::chosen_pose_camera` builds. `kept(map prop
    /// index)`: the prop is in the client's working set (module docs).
    pub fn animate(
        &mut self,
        scene: &mut eden_render::Scene,
        (eye, focus): ([f32; 3], [f32; 3]),
        (aspect, fov_y): (f32, f32),
        kept: &dyn Fn(usize) -> bool,
    ) {
        if self.animation.is_empty() && self.uv.is_empty() && !self.effects.animates() {
            self.spent.0 = Duration::ZERO;
            return;
        }
        // The props' clock as one Tracy zone.
        let _zone = eden_render::profile::zone("prop clock");
        let started = Instant::now();
        let hold = self.hold.take();
        // Held there already: nothing is to catch up. (At 0 a prime steps
        // nothing anyway.)
        let again = hold.is_some_and(|seconds| seconds > 0.0) && self.held == hold;
        self.held = hold;
        let prime = hold.filter(|_| !again);
        // A held frame is posed at the held clock alone: no wall-clock step
        // on top of the prime (held multi-frame shots).
        let dt = self
            .last
            .filter(|_| hold.is_none() && !self.frozen)
            .map_or(0.0, |last| started.duration_since(last).as_secs_f32());
        self.last = Some(started);
        let direction = [focus[0] - eye[0], focus[1] - eye[1], focus[2] - eye[2]];
        let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
        let view_proj =
            eden_render::camera::camera(eye, focus, MAP_GAME_UP, fov_y, aspect, near, far)
                .ok()
                .map(|camera| camera.to_col_major_array());
        // A scattered prop's box against the frustum: Eden's stand-in for the
        // client's chunk cull (its chunk's plane bit, footprint mask), which
        // these clocks do not read (`uv_clock` module docs).
        let visible = |bounds| view_proj.is_none_or(|m| !outside_frustum(&m, bounds));
        // The scattered emitters' keep radii are measured from the eye, and
        // one out of the view's footprint pauses (`props::effects` module docs).
        let footprint =
            view_proj.and_then(|m| eden_client::props::effects::Footprint::new(&m, eye, far));
        self.effects_view = view_proj;
        self.effects.set_eye(eye);
        {
            // Each shown instance's clouds, lightning and
            // cloth on the render workers.
            let pool = scene.prepare_workers().map(ScenePool);
            let workers = pool
                .as_ref()
                .map(|pool| -> &dyn eden_client::agent_model::workers::AgentWorkers { pool });
            // A prime steps every map prop, kept or not: so does its repeat.
            let kept = |prop| again || kept(prop);
            match prime {
                Some(seconds) => self
                    .effects
                    .prime_in_on(seconds, footprint.as_ref(), workers),
                None => self
                    .effects
                    .advance_in_on(dt, footprint.as_ref(), &kept, workers),
            }
        }
        if !self.animation.is_empty() {
            if let Some(seconds) = prime {
                self.animation.prime(seconds);
            }
            // The poses on the render workers, then handed out
            // in order.
            let stats = {
                let pool = scene.prepare_workers().map(ScenePool);
                let workers = pool
                    .as_ref()
                    .map(|pool| -> &dyn eden_client::agent_model::workers::AgentWorkers { pool });
                self.animation.pose_on(
                    FrameStep {
                        dt,
                        view_direction: Some(direction),
                    },
                    kept,
                    workers,
                )
            };
            let (ids, templates, sorted) = (&self.ids, &self.templates, &self.sorted);
            self.animation
                .emit_posed(|instance, part, palette, (min, max)| {
                    if let Some(&id) = ids.get(instance).and_then(|parts| parts.get(part)) {
                        scene.set_posed(id, palette, min, max);
                        let template = templates.get(instance).and_then(|t| t.get(part));
                        if let Some(rest) = template.and_then(|t| sorted.get(t)) {
                            let _live = scene.set_sort_bound(id, rest.posed(palette));
                        }
                    }
                });
            self.cost
                .record(started.elapsed(), stats.posed, stats.culled);
            // A set sequence's visibility tracks, stepped by the poses above
            // (`PropAnimation::part_hidden`); the dev menu's "Props" off
            // keeps every part hidden.
            if self.props_off.is_none() {
                self.apply_vis(scene);
            }
        }
        // The placed sounds this frame's clocks crossed
        // (a held shot clock starts none).
        if hold.is_none() {
            let animation = &self.animation;
            let started = self.effects.take_sounds(
                animation.sound_windows(),
                |prop| animation.instance_of_prop(prop).is_some(),
                kept,
            );
            self.sounds.extend(started);
            let over = self.sounds.len().saturating_sub(MAX_PENDING_SOUNDS);
            self.sounds.drain(..over);
        }
        // The ambient loops follow the props' sound switches.
        self.start_ambient();
        // After the poses: a posed prop's scroll reads this frame's sequence
        // time.
        let animation = &self.animation;
        let clock_kept = |placed, bounds| match placed {
            eden_client::uv_clock::Placed::Prop(prop) => kept(prop),
            eden_client::uv_clock::Placed::Foliage(_) => visible(bounds),
            // A pregame scene model is animated every frame.
            eden_client::uv_clock::Placed::Scene(_) => true,
        };
        self.uv.advance(scene, (dt, hold), clock_kept, |instance| {
            animation.moving_tick(instance)
        });
        self.spent.0 = started.elapsed();
    }
}

impl Cost {
    fn record(&mut self, spent: Duration, posed: usize, culled: usize) {
        self.frames = self.frames.saturating_add(1);
        self.total = self.total.saturating_add(spent);
        self.worst = self.worst.max(spent);
        self.posed = self.posed.saturating_add(posed);
        self.culled = self.culled.saturating_add(culled);
        if self.frames >= REPORT_EVERY {
            let frames = self.frames.max(1);
            let per_frame = |n: usize| n.checked_div(usize::try_from(frames).unwrap_or(1));
            tracing::info!(
                frames,
                mean_us = self.total.as_micros().checked_div(u128::from(frames)),
                worst_us = self.worst.as_micros(),
                posed_per_frame = per_frame(self.posed),
                culled_per_frame = per_frame(self.culled),
                "prop animation CPU cost"
            );
            *self = Self::default();
        }
    }
}
