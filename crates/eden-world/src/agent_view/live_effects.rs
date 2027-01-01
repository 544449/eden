//! The drawn agents' casting and effects: cast and world effects, auras, the debug cast, missiles and their flight, weapon streaks, pain, contact blows.

use super::effects::{
    BLOW_HEIGHT, EffectLoad, NO_SCRIPT_VARS, contact_blow_files, contact_dead, effect_table,
    world_effect_admits,
};
use super::offline_set::{DEBUG_HIT_FRACTION, DEBUG_MISSILE_REACH, DebugCastKind};
use super::{
    AgentKind, EffectModel, GEOMETRY_GHOST_ON_AGENT, Ghost, GhostId, Inner, Instant, Live,
    MapPoint, StreakOn, Waiting, fallback_edge, ghost_agent_id, link_agent_id, timing_reports,
};

impl Live {
    /// The pending-ghost queue and its completion for one warmup effect on
    /// `agent` (`agent_model::cast`): The effect table's model for `effect`,
    /// sequence 0 for its length (duration `0.0`), following the caster. A
    /// model with a preferred link point is the model's linked there by the
    /// client: here it follows that action point, and a caster without the
    /// point gets nothing, as the model link links nothing. **Eden's**
    /// (assumed): the linked child's own sequence and lifetime (the client
    /// pushes the parent's sequence into it), the geometry class flag `0x200`
    /// and the skeleton class flag `0x10` (taken as clear: every ghost
    /// follows); the tame model when the content is tame.
    pub(super) fn cast_effect(&mut self, inner: &Inner, agent: u32, effect: u32) {
        let tame = self.content_tame;
        let Some(file) = effect_table().and_then(|t| t.file(effect, tame)) else {
            return;
        };
        if !self.agent_ghost(inner, agent, file) {
            // The pending ghost queue: it plays once its model is back.
            self.waiting_effects.push(Waiting::Cast { agent, effect });
        }
    }

    /// A spell fizzle / a skill fizzle after the default animation: the fizzle
    /// ghost ([`FIZZLE_GHOST`], as a warmup effect's pending ghost) on `agent`,
    /// then for the spell family the effect sound at the agent
    /// ([`FIZZLE_SOUND`]).
    ///
    /// [`FIZZLE_GHOST`]: eden_client::agent_model::cast::FIZZLE_GHOST
    /// [`FIZZLE_SOUND`]: eden_client::agent_model::cast::FIZZLE_SOUND
    pub(super) fn fizzle(&mut self, inner: &Inner, agent: u32, spell: bool) {
        use eden_client::agent_model::cast::{FIZZLE_GHOST, FIZZLE_SOUND, FIZZLE_SOUND_FLAGS};
        if !self.agent_ghost(inner, agent, FIZZLE_GHOST) {
            self.waiting_effects.push(Waiting::Ghost {
                agent,
                file: FIZZLE_GHOST,
            });
        }
        if spell && let Some((placement, _)) = self.world.placement(agent) {
            self.step_sounds.push((
                FIZZLE_SOUND,
                FIZZLE_SOUND_FLAGS,
                placement.position,
                0.0,
                NO_SCRIPT_VARS,
                None,
            ));
        }
    }

    /// The pending ghost's completion of a link-flags-1 ghost:
    /// model `file` on `agent` (see [`Self::cast_effect`]). `false` while its
    /// model loads (the caller queues it); `true` once handled.
    pub(super) fn agent_ghost(&mut self, inner: &Inner, agent: u32, file: u32) -> bool {
        use eden_client::agent_model::ghost::DURATION_SEQUENCE;
        let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
            return false;
        };
        let Some(model) = loaded else {
            return true;
        };
        // The pending ghost's completion: linked at the
        // preferred point unless the geometry class flags hold `0x200`; else
        // a ghost on the agent, following it.
        let link = model
            .preferred_link_point
            .filter(|_| model.geometry_class_flags & GEOMETRY_GHOST_ON_AGENT == 0);
        let position = match link {
            Some(point) => self.world.point(agent, point),
            None => self.world.placement(agent).map(|(p, _)| p.position),
        };
        let Some(position) = position else {
            return true;
        };
        if self.debug_cast.is_some() {
            eden_base::report(&format_args!(
                "cast: agent {agent}: file {file}: link {link:x?}, skeleton class flags {:#x}",
                model.skeleton_class_flags
            ));
        }
        // The ghost starts at sequence 0, time 0.0: the first sequence, one
        // shot, gone after its length.
        let id = self.ghosts.create(
            file,
            position,
            DURATION_SEQUENCE,
            model.sequence.as_ref(),
            model.length,
        );
        // The frame's `follow_ghosts` places it before the draw (once for
        // every ghost: a crowd's casts were one pass each).
        self.ghosts.set_follow(id, agent, link);
        true
    }

    /// A special-point effect and its
    /// pending ghost's completion (link flags `8`): `effect`'s
    /// model as a ghost at `at` on the ground, sequence 0, for `duration` seconds
    /// (`0`: its sequence once), not following anything.
    pub(super) fn world_effect(
        &mut self,
        inner: &Inner,
        at: [f32; 2],
        plane: u16,
        effect: u32,
        duration: u8,
    ) {
        use eden_client::agent_model::ghost::DURATION_SEQUENCE;
        use eden_client::agent_model::projectile::ALTITUDE_RADIUS;
        // A server point is refused when not finite (as
        // `contact_blow` refuses one), and past `MAX_WORLD_GHOSTS` live
        // ghosts a new one is dropped (Eden's bound: the client's spare list is
        // uncapped).
        if !world_effect_admits(at, self.ghosts.len()) {
            tracing::debug!(
                effect,
                ?at,
                ghosts = self.ghosts.len(),
                "world effect: refused"
            );
            return;
        }
        // The effect table: the tame file when the content is tame.
        let tame = self.content_tame;
        let Some(file) = effect_table().and_then(|t| t.file(effect, tame)) else {
            tracing::debug!(effect, "world effect: the effect has no model");
            return;
        };
        let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
            self.waiting_effects.push(Waiting::Point {
                at,
                plane,
                effect,
                duration,
            });
            return;
        };
        let Some(model) = loaded else {
            return;
        };
        let Some(pick) = inner.pick.as_deref() else {
            tracing::debug!(effect, "world effect: no pick (ground) yet");
            return;
        };
        let [x, y] = at;
        let z = pick.altitude(MapPoint::new(x, y, u32::from(plane)), ALTITUDE_RADIUS);
        let seconds = if duration == 0 {
            DURATION_SEQUENCE
        } else {
            f32::from(duration)
        };
        self.ghosts.create(
            file,
            [x, y, z],
            seconds,
            model.sequence.as_ref(),
            model.length,
        );
        if self.debug_cast.is_some() {
            eden_base::report(&format_args!(
                "cast: world effect {effect} file {file} at [{x}, {y}, {z}] for {seconds} s"
            ));
        }
        tracing::debug!(effect, file, x, y, z, "world effect");
    }

    /// The effect or aura model of `.dat` file `file`, loaded once through
    /// [`Live::loads`] (the window's worker). A model the scene already
    /// holds is not loaded again; one loaded here goes to the scene for its
    /// ghosts ([`Live::effect_handoff`]).
    pub(super) fn effect_model(&mut self, inner: &Inner, file: u32) -> EffectLoad {
        if let Some(known) = self.effect_models.get(&file) {
            return EffectLoad::Done(*known);
        }
        let kind = eden_client::agent_model::ModelKey::from(AgentKind::Npc {
            model_file_id: file,
        });
        let model = if let Some(held) = self.world.model_of(&kind) {
            Some(EffectModel::of(held))
        } else {
            let began = Instant::now();
            let Some(loaded) = self.loads.take(&inner.loader, &kind) else {
                return EffectLoad::Loading;
            };
            if timing_reports() {
                eden_base::report(&format_args!(
                    "effect model {file}: {:.1} ms in the frame",
                    began.elapsed().as_secs_f64() * 1000.0
                ));
            }
            match loaded {
                Ok(model) => {
                    let effect = EffectModel::of(&model);
                    self.effect_handoff.insert(file, model);
                    Some(effect)
                }
                Err(error) => {
                    tracing::debug!(file, %error, "effect model refused");
                    if self.debug_cast.is_some() {
                        eden_base::report(&format_args!(
                            "cast: effect model {file} refused: {error}"
                        ));
                    }
                    None
                }
            }
        };
        self.effect_models.insert(file, model);
        EffectLoad::Done(model)
    }

    /// The frame's start: what the model worker finished ([`Live::loads`]),
    /// then [`Live::waiting_effects`] run again: each whose model is back
    /// plays now (the pending ghost's completion); the rest wait on.
    pub(super) fn retry_waiting_effects(&mut self, inner: &Inner) {
        self.loads.poll();
        if self.waiting_effects.is_empty() {
            return;
        }
        for waiting in self.waiting_effects.take() {
            match waiting {
                Waiting::Cast { agent, effect } => self.cast_effect(inner, agent, effect),
                Waiting::Ghost { agent, file } => {
                    if !self.agent_ghost(inner, agent, file) {
                        self.waiting_effects.push(Waiting::Ghost { agent, file });
                    }
                }
                Waiting::Point {
                    at,
                    plane,
                    effect,
                    duration,
                } => self.world_effect(inner, at, plane, effect, duration),
                Waiting::Blow { file, position } => self.place_blow(inner, file, position),
                Waiting::Aura { agent, aura } => self.aura(inner, agent, aura, true),
                Waiting::Missile {
                    agent,
                    missile,
                    since,
                } => self.missile_since(inner, agent, missile, since),
            }
        }
    }

    /// An aura: on, the model linked at its preferred link point, or [`AURA_FALLBACK_POINT`] when
    /// the character has no such point; off, the link removed. **Eden's** (assumed): the link is a
    /// ghost following that action point, looping its sequence 0 until removed (the client pushes
    /// the character's sequence into the child, scales it, and on removal stops the emitters and
    /// lets them fade — here it goes at once); adding a link does not test duplicates, so each add
    /// is its own link and a remove takes every link of the pair. The model's preload readiness: an
    /// aura whose model is still loading, or whose agent is not drawn yet, waits in
    /// [`Live::waiting_effects`] until both are there.
    ///
    /// [`AURA_FALLBACK_POINT`]: eden_client::agent_model::cast::AURA_FALLBACK_POINT
    pub(super) fn aura(&mut self, inner: &Inner, agent: u32, aura: u32, on: bool) {
        use eden_client::agent_model::ghost::DURATION_FOREVER;
        if !on {
            self.waiting_effects.cancel_aura(agent, aura);
            for id in self.auras.remove(&(agent, aura)).unwrap_or_default() {
                self.ghosts.destroy(id);
            }
            return;
        }
        let Some(file) = super::aura_link::aura_file(aura) else {
            return;
        };
        let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
            // Its "on" comes once: it waits for the model, never dropped.
            self.waiting_effects.push(Waiting::Aura { agent, aura });
            return;
        };
        let Some(model) = loaded else {
            return;
        };
        let (point, at) =
            super::aura_link::aura_point(&self.world, agent, model.preferred_link_point);
        let Some(position) = at.or_else(|| self.world.placement(agent).map(|(p, _)| p.position))
        else {
            // In the world but not drawn yet (its own model still loading):
            // the aura waits for it.
            if self.kinds.contains_key(&agent) {
                self.waiting_effects.push(Waiting::Aura { agent, aura });
            }
            return;
        };
        if self.debug_cast.is_some() {
            eden_base::report(&format_args!(
                "cast: agent {agent}: aura {aura} file {file}: point {point:#x}, skeleton class flags {:#x}",
                model.skeleton_class_flags
            ));
        }
        let id = self.ghosts.create(
            file,
            position,
            DURATION_FOREVER,
            model.sequence.as_ref(),
            model.length,
        );
        self.ghosts.set_follow(id, agent, Some(point));
        // Placed by the frame's `follow_ghosts`, as a cast effect's.
        self.auras.entry((agent, aura)).or_default().push(id);
    }

    /// The ghosts' position update: the cast effects and auras stay on their
    /// agents; an agent gone takes its auras. One
    /// linked at a point is drawn as an instance model's animate
    /// draws a linked child (`link::child_frame`): by its
    /// skeleton class flags upright at the agent's feet (`0x40`), under the
    /// agent's facing there (`0x80`), else under the point's bone frame.
    /// Every effect was under the bone frame, so a ring authored around the
    /// caster rose and tilted with the chest.
    pub(super) fn follow_ghosts(&mut self) {
        let world = &self.world;
        let models = &self.effect_models;
        // A water ghost (the wading effect) stands on
        // the surface (`ghost::WATER_SURFACE_LIFT`).
        let water_level = self.water_now.map(|(level, _)| level);
        self.ghosts.follow(water_level, |agent, point, file| {
            let flags = models
                .get(&file)
                .copied()
                .flatten()
                .map_or(0, |m| m.skeleton_class_flags);
            // With no point `GhostList::follow`
            // frames it at the agent's position, to animate at its own clip.
            super::aura_link::ghost_locate(world, agent, point, flags)
        });
        let gone: Vec<(u32, u32)> = self
            .auras
            .keys()
            .filter(|(agent, _)| world.placement(*agent).is_none())
            .copied()
            .collect();
        for key in gone {
            for id in self.auras.remove(&key).unwrap_or_default() {
                self.ghosts.destroy(id);
            }
        }
    }

    /// `CAST_ENV`'s warmup, once due, and its effect ghosts.
    pub(super) fn debug_cast_frame(&mut self, inner: &Inner) {
        let Some(cast) = self.debug_cast.as_mut() else {
            return;
        };
        let aura = cast.aura;
        let (kind, flight) = (cast.kind, cast.duration);
        let (issued, _) = cast.frame(&mut self.world);
        // Each agent's effect ([`CAST_RANDOM_EFFECT`]), in `issued`'s order.
        let picks: Vec<u32> = issued.iter().map(|&agent| cast.effect_for(agent)).collect();
        if kind == DebugCastKind::Hit {
            use eden_client::footstep_sound::{ContactLink, DAMAGE_KIND_CRITICAL, action};
            let kind = if flight == 0.0 {
                0
            } else {
                DAMAGE_KIND_CRITICAL
            };
            for (i, &victim) in issued.iter().enumerate() {
                let attacker = issued
                    .get(i.saturating_add(1))
                    .or(issued.first())
                    .copied()
                    .unwrap_or(victim);
                let link = ContactLink {
                    attacker,
                    action: action::ATTACK_EXECUTE,
                    damage: 0,
                };
                self.highlight(victim);
                self.pain(victim, DEBUG_HIT_FRACTION);
                self.contact(inner, victim, kind, link);
            }
            return;
        }
        if kind == DebugCastKind::Point {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the offline driver's whole seconds, saturating"
            )]
            let seconds = flight.clamp(0.0, f32::from(u8::MAX)) as u8;
            for (agent, effect) in issued.into_iter().zip(picks) {
                let Some((placement, _)) = self.world.placement(agent) else {
                    continue;
                };
                let [fx, fy] = placement.facing_unit();
                let [x, y, _] = placement.position;
                let at = [x + fx * DEBUG_MISSILE_REACH, y + fy * DEBUG_MISSILE_REACH];
                self.world_effect(inner, at, 0, effect, seconds);
            }
            return;
        }
        if kind == DebugCastKind::Missile {
            for (agent, effect) in issued.into_iter().zip(picks) {
                let Some((placement, _)) = self.world.placement(agent) else {
                    continue;
                };
                let [fx, fy] = placement.facing_unit();
                let [x, y, _] = placement.position;
                let missile = eden_client::casting::Missile {
                    at: [x + fx * DEBUG_MISSILE_REACH, y + fy * DEBUG_MISSILE_REACH],
                    plane: 0,
                    flight,
                    effect,
                    word: 0,
                };
                self.missile(inner, agent, missile);
            }
            return;
        }
        if kind == DebugCastKind::Attack {
            for agent in issued {
                self.swing_streaks(agent, flight, false);
            }
            return;
        }
        for (agent, effect) in issued.into_iter().zip(picks) {
            let effects = eden_client::agent_model::cast::warmup_effects(
                effect,
                eden_client::skill::SkillType::SPELL.0,
            );
            for &effect in &effects {
                self.cast_effect(inner, agent, effect);
            }
            if let Some(aura) = aura {
                self.aura(inner, agent, aura, true);
                eden_base::report(&format_args!("cast: agent {agent}: aura {aura} on"));
            }
        }
    }

    /// The missile trigger (`agent_model::projectile`
    /// for the road): the launcher's launch point (`0xaff10225` when its
    /// skeleton has it, else `0x5f19ea9b`, else its feet half its height up),
    /// kept above the ground; the end `24` above the ground at the target;
    /// the effect table's model for `effect`, flown by the projectile creation. A model
    /// still loading launches nothing (the model's preload readiness). **Eden's**
    /// (assumed): the point test asks the animation table, here the skeleton;
    /// the `"$"` agent's item model for effect `0x8f`, the streak and the
    /// sounds are not here.
    pub(super) fn missile(
        &mut self,
        inner: &Inner,
        agent: u32,
        missile: eden_client::casting::Missile,
    ) {
        self.missile_since(inner, agent, missile, Instant::now());
    }

    /// [`Live::missile`] launched at `since`: a model that was still loading
    /// joins the flight where it would be now (**OURS**: the
    /// client launches nothing for a model not ready (the preload test),
    /// but preloads what Eden loads lazily), and one past its flight time
    /// is dropped.
    #[allow(clippy::too_many_lines, reason = "one missile flight, step by step")]
    pub(super) fn missile_since(
        &mut self,
        inner: &Inner,
        agent: u32,
        missile: eden_client::casting::Missile,
        since: Instant,
    ) {
        use eden_client::agent_model::projectile::{
            ALTITUDE_RADIUS, LAUNCH_POINT, LAUNCH_POINT_FALLBACK, Projectile, START_CLEARANCE,
            TARGET_LIFT,
        };
        // Each refusal at warn (effect / file ids only).
        let tame = self.content_tame;
        let Some(file) = effect_table().and_then(|t| t.file(missile.effect, tame)) else {
            tracing::warn!(
                effect = missile.effect,
                "projectile: the effect has no model"
            );
            return;
        };
        let model = match self.effect_model(inner, file) {
            EffectLoad::Done(Some(model)) => model,
            EffectLoad::Done(None) => {
                tracing::warn!(file, "projectile: the effect model did not load");
                return;
            }
            EffectLoad::Loading => {
                self.waiting_effects.push(Waiting::Missile {
                    agent,
                    missile,
                    since,
                });
                return;
            }
        };
        let Some(pick) = inner.pick.as_deref() else {
            tracing::warn!("projectile: no pick (ground) yet");
            return;
        };
        let start = self
            .world
            .point(agent, LAUNCH_POINT)
            .or_else(|| self.world.point(agent, LAUNCH_POINT_FALLBACK))
            .or_else(|| {
                // The model point's fallback: the feet, half the height up.
                let (placement, id) = self.world.placement(agent)?;
                let c = self.world.model(id)?.pick_cylinder();
                let [x, y, z] = placement.position;
                Some([x, y, z - 0.5 * (c.top - c.bottom) * placement.scale])
            });
        let Some(mut start) = start else {
            tracing::warn!(agent, "projectile: the launcher is not drawn");
            return;
        };
        let [sx, sy, _] = start;
        let ground = pick.altitude(MapPoint::new(sx, sy, 0), ALTITUDE_RADIUS);
        if ground < start[2] {
            start[2] = ground - START_CLEARANCE;
        }
        let [tx, ty] = missile.at;
        let at = MapPoint::new(tx, ty, u32::from(missile.plane));
        let end = [tx, ty, pick.altitude(at, ALTITUDE_RADIUS) - TARGET_LIFT];
        let line = pick.camera_ground().map_or_else(
            || vec![[sx, sy, 0.0], [tx, ty, 0.0]],
            |g| eden_client::walk::camera::terrain::line_list(&g, [sx, sy], [tx, ty]),
        );
        let Some(mut projectile) = Projectile::launch(start, end, missile.flight, &line) else {
            tracing::warn!(
                agent,
                ?missile,
                "projectile refused (the client would not create it)"
            );
            return;
        };
        if !projectile.advance(since.elapsed().as_secs_f32()) {
            tracing::debug!(agent, file, "projectile: its model loaded after the flight");
            return;
        }
        let id =
            self.ghosts
                .create_placed(file, projectile.frame(), model.projectile_sequence.as_ref());
        if self.debug_cast.is_some() {
            eden_base::report(&format_args!(
                "cast: agent {agent}: projectile file {file} from {start:?} to {end:?} in {} s, sequence {:x?} (local {:?}), tick {:?}",
                missile.flight,
                model.projectile_sequence.map(|q| q.id()),
                model.projectile_sequence.map(|q| (
                    q.is_local(),
                    q.is_empty(),
                    q.start(),
                    q.end(),
                    q.loop_point()
                )),
                self.ghosts.get(id).and_then(Ghost::tick)
            ));
        }
        tracing::info!(agent, file, flight = missile.flight, "projectile: launched");
        // The projectile's streak starts on the first frame its model is posed
        // (`StreakOn::Launch`, `Live::advance_streaks`).
        let status = self.world.status_word(agent);
        let class = self.world.wield_of(agent).map_or(0, |wield| {
            eden_client::agent_model::streak::projectile_class(wield, status)
        });
        if let Some(streak) = eden_client::agent_model::streak::Streak::new(
            class,
            fallback_edge(&projectile.frame()),
            missile.flight,
        ) {
            self.streaks.push((StreakOn::Launch(id), streak));
        }
        self.projectiles.push((id, projectile));
        // The arrow zip sound from a bow's launch.
        // Assumed timing: with the launch Eden makes (a model still loading
        // delays it, as the flight).
        {
            use eden_client::agent_model::projectile::{
                ARROW_ZIP_MIN_FLIGHT, ARROW_ZIP_SOUND, ARROW_ZIP_VAR, arrow_zip_at,
                arrow_zip_flags, arrow_zip_value,
            };
            if self.world.wield_of(agent) == Some(eden_client::agent_model::wield::WIELD_BOW)
                && missile.flight > ARROW_ZIP_MIN_FLIGHT
            {
                self.step_sounds.push((
                    ARROW_ZIP_SOUND,
                    arrow_zip_flags(false),
                    arrow_zip_at(start, end),
                    0.0,
                    std::borrow::Cow::Owned(vec![(ARROW_ZIP_VAR, arrow_zip_value(missile.flight))]),
                    None,
                ));
            }
        }
    }

    /// Each projectile flies `dt` and is drawn under its frame; one past its
    /// flight is gone.
    pub(super) fn fly_projectiles(&mut self, dt: f32) {
        let ghosts = &mut self.ghosts;
        let mut landed = Vec::new();
        let mut landings = Vec::new();
        self.projectiles.retain_mut(|(id, projectile)| {
            if projectile.advance(dt) {
                ghosts.place(*id, projectile.frame());
                true
            } else {
                // Past `T` by under a second: the model's intrinsic sound at
                // `position(T)`.
                if projectile.time() - projectile.flight() < 1.0
                    && let Some(ghost) = ghosts.get(*id)
                {
                    landings.push((
                        ghost.model_file_id,
                        projectile.position(projectile.flight()),
                    ));
                }
                ghosts.destroy(*id);
                landed.push(*id);
                false
            }
        });
        if let Some(sounds) = self.intrinsic_sounds.as_mut() {
            for (file, at) in landings {
                let kind = eden_client::agent_model::ModelKey::from(AgentKind::Npc {
                    model_file_id: file,
                });
                let Some(model) = self.world.model_of(&kind) else {
                    continue;
                };
                let sound = sounds.sound(model, eden_client::footstep_sound::INTRINSIC_LAND);
                if self.debug_cast.is_some() {
                    eden_base::report(&format_args!(
                        "cast: projectile file {file} landed at {at:?}: intrinsic sound {sound:?}"
                    ));
                }
                if let Some(sound) = sound {
                    self.step_sounds.push((
                        sound,
                        eden_client::footstep_sound::PLAY_FLAGS,
                        at,
                        0.0,
                        NO_SCRIPT_VARS,
                        None,
                    ));
                }
            }
        }
        for id in landed {
            for (on, _) in &mut self.streaks {
                if *on == StreakOn::Ghost(id) {
                    *on = StreakOn::Gone;
                }
            }
        }
        // The scene's copy of each flying ghost's frame is last frame's;
        // the streak's edge is read at this one's.
        for (id, projectile) in &self.projectiles {
            let tick = self.ghosts.get(*id).and_then(Ghost::tick);
            self.world
                .set_placed(ghost_agent_id(*id), Some((projectile.frame(), tick)), false);
        }
    }

    /// Every streak's advance, after the scene's step (a
    /// weapon's link frame is this frame's): each lays toward its model's
    /// two `0x5d820664` points now (a projectile without them: point 0 +-5
    /// in `z`) and fades; one whose model is gone only fades.
    pub(super) fn advance_streaks(&mut self, dt: f32) {
        use eden_client::agent_model::streak::{STREAK_POINT, Streak, edge_from_points};
        let world = &self.world;
        let projectiles = &self.projectiles;
        let ghost_edge = |g: GhostId, p: &eden_client::agent_model::projectile::Projectile| {
            let frame = p.frame();
            let origin = [frame[0][3], frame[1][3], frame[2][3]];
            edge_from_points(&world.points(ghost_agent_id(g), STREAK_POINT), origin)
        };
        self.streaks.retain_mut(|(on, streak)| {
            // The streak creation once the ghost is in the scene, posed: on its
            // two streak points, laying over the flight left.
            if let StreakOn::Launch(g) = *on {
                let Some((_, p)) = projectiles.iter().find(|(id, _)| *id == g) else {
                    return false;
                };
                if world.placement(ghost_agent_id(g)).is_none() {
                    return true;
                }
                let left = (p.flight() - p.time()).max(0.0);
                let Some(started) = Streak::new(streak.class_index(), ghost_edge(g, p), left)
                else {
                    return false;
                };
                *streak = started;
                *on = StreakOn::Ghost(g);
            }
            let edge = match *on {
                StreakOn::Ghost(g) => projectiles
                    .iter()
                    .find(|(id, _)| *id == g)
                    .map(|(_, p)| ghost_edge(g, p)),
                StreakOn::Agent(id) => match world.points(id, STREAK_POINT).as_slice() {
                    [a, b, ..] => Some([*a, *b]),
                    _ => None,
                },
                StreakOn::Launch(_) | StreakOn::Gone => None,
            };
            streak.advance(dt, edge)
        });
    }

    /// Each live streak's textured class, once: its texture file decoded,
    /// recoloured by the class's shift and uploaded.
    pub(super) fn load_streak_textures(&mut self, inner: &Inner, scene: &mut eden_render::Scene) {
        use eden_client::agent_model::streak::recolour_rgba;
        for (_, streak) in &self.streaks {
            let class = streak.class();
            if class.texture == 0 || self.streak_textures.contains_key(&streak.class_index()) {
                continue;
            }
            let atlas = inner
                .loader
                .load_texture(class.texture)
                .and_then(|texture| {
                    let mut pixels = texture.pixels().to_vec();
                    recolour_rgba(class, &mut pixels);
                    scene
                        .queue_atlas(texture.width(), texture.height(), &pixels)
                        .inspect_err(|error| tracing::warn!(%error, "streak texture upload"))
                        .ok()
                });
            self.streak_textures.insert(streak.class_index(), atlas);
        }
    }

    /// The ring sprite (GWToolbox's
    /// `LoadTextureFromFileId(kRingTextureFileId)`), once the rings are first
    /// wanted.
    pub(super) fn load_loot_ring_texture(&mut self, inner: &Inner, scene: &mut eden_render::Scene) {
        if self.loot_rings.is_empty() || self.loot_ring_texture.is_some() {
            return;
        }
        let atlas = inner
            .loader
            .load_texture(eden_client::loot_beacons::RING_TEXTURE_FILE_ID)
            .and_then(|texture| {
                scene
                    .queue_atlas(texture.width(), texture.height(), texture.pixels())
                    .inspect_err(|error| tracing::warn!(%error, "loot ring texture upload"))
                    .ok()
            });
        self.loot_ring_texture = Some(atlas);
    }

    /// A damage effect's pain sound: for a health
    /// change `fraction` on drawn agent `agent`, the client plays the model's own sound
    /// `pain_intrinsic(fraction, a random fraction)` at its position (the status bit
    /// `0x400000`'s local flag is not modelled).
    pub(super) fn pain(&mut self, agent: u32, fraction: f32) {
        let Some(sounds) = self.intrinsic_sounds.as_mut() else {
            return;
        };
        let roll = sounds.roll();
        let Some(which) = eden_client::footstep_sound::pain_intrinsic(fraction, roll) else {
            return;
        };
        let Some((placement, index)) = self.world.placement(agent) else {
            return;
        };
        let Some(model) = self.world.model(index) else {
            return;
        };
        if let Some(file) = sounds.sound(model, which) {
            tracing::debug!(agent, which, file, "pain sound");
            self.step_sounds.push((
                file,
                eden_client::footstep_sound::PLAY_FLAGS,
                placement.position,
                0.0,
                NO_SCRIPT_VARS,
                None,
            ));
        }
    }

    /// A contact hit for a hit on `victim`
    /// linked to `link` and the damage kind `kind` (bit 1 critical):
    /// the contact sound (`eden_client::footstep_sound`; none for a spell's
    /// execute), then the contact blow ([`Live::contact_blow`]) and the
    /// victim's flinch (`AgentScene::flinch`). **Eden's**: the materials are
    /// the victim model's geometry class flags (a composite's body-slot item is
    /// not used); "dead" is [`contact_dead`]: the health after the hit, as the
    /// bars already hold it.
    pub(super) fn contact(
        &mut self,
        inner: &Inner,
        victim: u32,
        kind: u32,
        link: eden_client::footstep_sound::ContactLink,
    ) {
        use eden_client::footstep_sound::{
            DAMAGE_KIND_CRITICAL, contact_play_flags, contact_radius, contact_source, contact_vars,
            material_mask,
        };
        let Some((placement, victim_model)) = self.world.placement(victim) else {
            return;
        };
        let critical = kind & DAMAGE_KIND_CRITICAL != 0;
        let me = self.session_player.agent;
        let local_attacker = me == Some(link.attacker);
        let weapon = self.weapon_sounds.get(&link.attacker).copied().unwrap_or(0);
        if let (Some(sounds), Some(source)) =
            (self.contact_sounds.as_mut(), contact_source(&link, weapon))
        {
            let mask = material_mask(self.world.model(victim_model).map_or(
                0,
                eden_client::agent_model::AgentModel::geometry_class_flags,
            ));
            let attacker = self
                .world
                .placement(link.attacker)
                .and_then(|(_, model)| self.world.model(model));
            let wield = self.world.wield_of(link.attacker).unwrap_or(0);
            let radius = contact_radius(local_attacker, wield);
            let dead = contact_dead(self.looks.get(&victim).map(|look| look.health));
            if let Some(file) = sounds.sound(attacker, source, mask) {
                tracing::debug!(
                    attacker = link.attacker,
                    victim,
                    action = link.action,
                    source,
                    mask,
                    critical,
                    dead,
                    file,
                    "contact sound"
                );
                self.step_sounds.push((
                    file,
                    contact_play_flags(local_attacker || me == Some(victim)),
                    placement.position,
                    radius,
                    std::borrow::Cow::Borrowed(contact_vars(critical, dead)),
                    None,
                ));
            }
        }
        self.contact_blow(
            inner,
            victim,
            link.attacker,
            eden_client::footstep_sound::contact_blow(critical),
        );
        if kind & eden_client::footstep_sound::DAMAGE_FLAG_NO_FLINCH != 0 {
            tracing::debug!(victim, "no flinch: a stun or a death comes with the hit");
        } else if let Some(sequence) = self.world.flinch(victim, critical) {
            tracing::debug!(victim, critical, sequence, "flinch");
            if self.debug_cast.is_some() {
                eden_base::report(&format_args!(
                    "cast: agent {victim}: flinch sequence {sequence}, critical {critical}"
                ));
            }
        }
    }

    /// A miss effect
    /// on `victim` for a miss linked to `link`:
    /// the miss sound (one play, three script variables), then for miss kind 0
    /// the contact blow. The sound is local when the player was missed.
    /// **Eden's**, as [`Self::contact`]'s: the materials are the victim model's
    /// geometry class flags.
    pub(super) fn miss(
        &mut self,
        inner: &Inner,
        victim: u32,
        kind: u32,
        link: eden_client::footstep_sound::ContactLink,
    ) {
        use eden_client::footstep_sound::{
            MISS_BLOW, MISS_SOUND, material_mask, miss_play_flags, miss_vars,
        };
        let Some((placement, victim_model)) = self.world.placement(victim) else {
            return;
        };
        let source = u32::from(self.weapon_sounds.get(&link.attacker).copied().unwrap_or(0));
        let mask = material_mask(self.world.model(victim_model).map_or(
            0,
            eden_client::agent_model::AgentModel::geometry_class_flags,
        ));
        let local = self.session_player.agent == Some(victim);
        self.step_sounds.push((
            MISS_SOUND,
            miss_play_flags(local),
            placement.position,
            0.0,
            std::borrow::Cow::Owned(miss_vars(source, kind, mask).to_vec()),
            None,
        ));
        if kind == 0 {
            self.contact_blow(inner, victim, link.attacker, MISS_BLOW);
        }
    }

    /// A contact blow `(attacker, blow)` on
    /// `victim`: the blow's model (three names, read from
    /// the game executable) as a one-shot ghost at the victim's side facing the
    /// attacker — `victim + n̂(attacker − victim) · 0.5 · R`, `z − 0.45 · h`
    /// (`R` the pick radius, `h` the height, both scaled; a zero axis reads
    /// `1`) — sequence 0, following nothing.
    pub(super) fn contact_blow(&mut self, inner: &Inner, victim: u32, attacker: u32, blow: usize) {
        let Some(file) = contact_blow_files().and_then(|files| files.get(blow).copied().flatten())
        else {
            return;
        };
        let (Some((at, index)), Some((from, _))) =
            (self.world.placement(victim), self.world.placement(attacker))
        else {
            return;
        };
        let Some(cylinder) = self
            .world
            .model(index)
            .map(eden_client::agent_model::AgentModel::pick_cylinder)
        else {
            return;
        };
        let [x, y, z] = at.position;
        let (dx, dy) = (from.position[0] - x, from.position[1] - y);
        let inv = 1.0 / (dx * dx + dy * dy).sqrt();
        let (mut nx, ny) = (dx * inv, dy * inv);
        // `x̂ = 0` takes `ŷ = 0 ? 1 : x̂`, as the client compares them.
        if nx == 0.0 {
            nx = if ny == 0.0 { 1.0 } else { nx };
        }
        let reach = cylinder.radius * at.scale * 0.5;
        let height = (cylinder.top - cylinder.bottom) * at.scale;
        // The client's separate multiply and add, not a fused product.
        #[allow(
            clippy::suboptimal_flops,
            reason = "the client's unfused float arithmetic"
        )]
        let position = [reach * nx + x, reach * ny + y, z + height * BLOW_HEIGHT];
        // **Eden's**: an attacker on the victim's spot gives no direction
        // (the client's `0 · ∞`); no blow is drawn at a non-finite point.
        if !position.iter().all(|c| c.is_finite()) {
            return;
        }
        tracing::debug!(victim, attacker, blow, file, "contact blow");
        if self.debug_cast.is_some() {
            eden_base::report(&format_args!(
                "cast: agent {victim}: contact blow file {file} at {position:?}"
            ));
        }
        self.place_blow(inner, file, position);
    }

    /// [`Live::contact_blow`]'s pending ghost completion (link flags `8`):
    /// the ghost, once the model is back.
    pub(super) fn place_blow(&mut self, inner: &Inner, file: u32, position: [f32; 3]) {
        use eden_client::agent_model::ghost::DURATION_SEQUENCE;
        let EffectLoad::Done(loaded) = self.effect_model(inner, file) else {
            self.waiting_effects.push(Waiting::Blow { file, position });
            return;
        };
        let Some(model) = loaded else {
            return;
        };
        self.ghosts.create(
            file,
            position,
            DURATION_SEQUENCE,
            model.sequence.as_ref(),
            model.length,
        );
    }

    /// A streak `(class, d)` from the attack warmup: a streak on
    /// each swinging weapon's two `0x5d820664` points (no fallback: a weapon
    /// without them draws none) until the hit.
    pub(super) fn swing_streaks(&mut self, agent: u32, duration: f32, dual: bool) {
        use eden_client::agent_model::streak::{
            STREAK_POINT, Streak, swing_class, swing_duration, swing_links,
        };
        let Some(wield) = self.world.wield_of(agent) else {
            return;
        };
        let status = self.world.status_word(agent);
        let class = swing_class(wield, status);
        let d = swing_duration(duration, dual);
        for link in swing_links(wield) {
            let Some(id) = link.map_or(Some(agent), |l| link_agent_id(agent, l)) else {
                continue;
            };
            let points = self.world.points(id, STREAK_POINT);
            if self.debug_cast.is_some() {
                // The ribbon's width is the two points' distance
                // (the streak's creation: the first two, as is).
                let span = match points.as_slice() {
                    [a, b, ..] => format!(
                        "{a:?} {b:?}, {:.2} apart",
                        a.iter()
                            .zip(b)
                            .map(|(p, q)| (p - q) * (p - q))
                            .sum::<f32>()
                            .sqrt()
                    ),
                    _ => "no edge".to_owned(),
                };
                eden_base::report(&format_args!(
                    "cast: agent {agent}: swing streak class {class} on {id:#x} ({} points: {span}; wield \
                     {wield}, status {status:#x})",
                    points.len()
                ));
            }
            if let [a, b, ..] = points.as_slice()
                && let Some(streak) = Streak::new(class, [*a, *b], d)
            {
                self.streaks.push((StreakOn::Agent(id), streak));
            }
        }
    }
}
