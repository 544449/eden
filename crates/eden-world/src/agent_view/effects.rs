//! The agents' effects and sounds: the cast effect / aura tables, the
//! model effects, the step and contact sounds, the audio sight ray and
//! the casts the session sends to the view.

use eden_client::agent_model::effects::ModelEffects;
use eden_client::agent_model::{AgentLoader, AgentModel};

use super::offline_set::open_loader;
use super::{inner_of, live_mut_of, live_of};
pub(super) use eden_figures::doll_draw::aura_table;

/// What a cast effect's or an aura's ghost takes from its model
/// ([`super::Live::cast_effect`], [`super::Live::aura`]); the model itself goes to the
/// scene, which draws the ghost.
#[derive(Debug, Clone, Copy)]
pub(super) struct EffectModel {
    /// `AgentModel::preferred_link_point`.
    pub(super) preferred_link_point: Option<u32>,
    /// The model's geometry class flags.
    pub(super) geometry_class_flags: u32,
    /// The model's skeleton class flags: where a linked one is drawn
    /// (`link::child_frame`).
    pub(super) skeleton_class_flags: u32,
    /// Its sequence 0, which the ghost plays.
    pub(super) sequence: Option<eden_client::agent_model::ghost::Sequence>,
    /// As a projectile: the model's sequence `0xf60d3909` — the first of that
    /// id, else index 0.
    pub(super) projectile_sequence: Option<eden_client::agent_model::ghost::Sequence>,
    /// That sequence's length, seconds (`0.0`: none).
    pub(super) length: f32,
    /// As a dancer, the ghost's first sequence
    /// of `0x43394f1d`, else index 0 (`emote_fx`).
    pub(super) dance_sequence: Option<eden_client::agent_model::ghost::Sequence>,
    /// As a wading effect, its first sequence of
    /// `eden_client::wading::SEQUENCE_MOVING` / `SEQUENCE_STANDING`, else
    /// index 0 (the ghost's initial sequence).
    pub(super) wade_sequences: [Option<eden_client::agent_model::ghost::Sequence>; 2],
    /// Its particle clouds (the Effect viewer's report).
    pub(super) clouds: usize,
    /// An emitter spawns on the parent model's vertices: a ghost with no
    /// parent shows none of those (the Effect viewer's report).
    pub(super) vertex_clouds: bool,
}

impl EffectModel {
    pub(super) fn of(model: &AgentModel) -> Self {
        Self {
            preferred_link_point: model.preferred_link_point(),
            geometry_class_flags: model.geometry_class_flags(),
            skeleton_class_flags: model.skeleton_class_flags(),
            sequence: model.skeleton().and_then(|s| s.sequence(0).copied()),
            projectile_sequence: model.skeleton().and_then(|s| {
                (0..s.sequence_count())
                    .filter_map(|i| s.sequence(i))
                    .find(|q| q.id() == eden_client::agent_model::projectile::SEQUENCE)
                    .or_else(|| s.sequence(0))
                    .copied()
            }),
            length: model.sequence_seconds(0).unwrap_or(0.0),
            dance_sequence: model.skeleton().and_then(|s| {
                (0..s.sequence_count())
                    .filter_map(|i| s.sequence(i))
                    .find(|q| q.id() == eden_client::agent_model::emote_effects::DANCE_NEW)
                    .or_else(|| s.sequence(0))
                    .copied()
            }),
            wade_sequences: [
                eden_client::wading::SEQUENCE_MOVING,
                eden_client::wading::SEQUENCE_STANDING,
            ]
            .map(|id| {
                model.skeleton().and_then(|s| {
                    (0..s.sequence_count())
                        .filter_map(|i| s.sequence(i))
                        .find(|q| q.id() == id)
                        .or_else(|| s.sequence(0))
                        .copied()
                })
            }),
            clouds: model.clouds().len(),
            vertex_clouds: eden_client::agent_model::clouds::CloudSims::uses_model_vertices(
                model.clouds(),
            ),
        }
    }
}

/// [`super::Live::effect_model`]'s answer.
#[derive(Debug, Clone, Copy)]
pub(super) enum EffectLoad {
    /// Loaded (`None`: refused).
    Done(Option<EffectModel>),
    /// Still loading on the window's worker.
    Loading,
}

/// The model-effect table the agents' hover reads (read
/// once, with the map's agents; with no agent layer, read once through a
/// loader of its own; `None` when it would not load), for the explorer's
/// prop hover (`prop_hover::PropHover::set`).
#[allow(
    clippy::items_after_statements,
    reason = "the fallback cache, local to its arm"
)]
pub fn model_effect_table(
    content: &crate::map_load::content::MapContent,
) -> Option<std::sync::Arc<ModelEffects>> {
    if let Some(inner) = content.agents.inner.as_ref() {
        let live = inner.live.borrow();
        return live
            .effects
            .get_or_init(|| model_effects(&inner.loader))
            .clone();
    }
    static OWN: std::sync::OnceLock<Option<std::sync::Arc<ModelEffects>>> =
        std::sync::OnceLock::new();
    OWN.get_or_init(|| open_loader("prop hover").and_then(|loader| model_effects(&loader)))
        .clone()
}

/// The contact blow's height factor: the blow at `z + h · −0.45` (up is
/// `−z`: 45 % of the victim's height up).
pub(super) const BLOW_HEIGHT: f32 = -0.45;

/// A highlight's damage flash, seconds.
pub(super) const HIGHLIGHT_SECONDS: f32 = 0.15;

/// The contact blow's three models from the game executable beside `EDEN_GAME_DAT`
/// (`eden_client::footstep_sound::contact_blow_files`), read once; `None`
/// (said once) without them: hits draw no blow.
pub(super) fn contact_blow_files()
-> Option<[Option<u32>; eden_client::footstep_sound::CONTACT_BLOWS]> {
    use eden_client::footstep_sound::{CONTACT_BLOWS, read_contact_blow_files};
    static TABLE: std::sync::OnceLock<Option<[Option<u32>; CONTACT_BLOWS]>> =
        std::sync::OnceLock::new();
    *TABLE.get_or_init(|| {
        let exe = eden_base::game_exe::program()?;
        read_contact_blow_files(&exe)
            .inspect_err(|error| {
                eden_base::report(&format_args!(
                    "hits: no contact blow models ({error}); hits draw no blow"
                ));
            })
            .ok()
    })
}

/// The contact sound's tables from the game executable beside `EDEN_GAME_DAT`, read
/// once; `None` (said once) without them: hits play no contact sound.
pub(super) fn contact_sounds() -> Option<eden_client::footstep_sound::ContactSounds> {
    use eden_client::footstep_sound::ContactSounds;
    static TABLE: std::sync::OnceLock<Option<ContactSounds>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            let exe = eden_base::game_exe::program()?;
            ContactSounds::read(&exe)
                .inspect_err(|error| {
                    eden_base::report(&format_args!(
                        "hits: no contact sound tables ({error}); hits play no contact sound"
                    ));
                })
                .ok()
        })
        .clone()
}

/// The effect table from the game executable beside `EDEN_GAME_DAT`
/// (`eden_client::agent_model::cast::EffectTable`), read once; `None` (said
/// once) without it: no cast effect is spawned.
pub(super) fn effect_table() -> Option<&'static eden_client::agent_model::cast::EffectTable> {
    use eden_client::agent_model::cast::EffectTable;
    static TABLE: std::sync::OnceLock<Option<EffectTable>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            let exe = eden_base::game_exe::program()?;
            EffectTable::from_exe(&exe)
                .inspect_err(|error| {
                    eden_base::report(&format_args!(
                        "casts: no effect table ({error}); cast effects are not drawn"
                    ));
                })
                .ok()
        })
        .as_ref()
}

/// The model-effect table (hover, damage flash) from `loader`; `None`
/// (warned) when it will not load: no agent takes an effect.
pub(super) fn model_effects(loader: &AgentLoader) -> Option<std::sync::Arc<ModelEffects>> {
    match loader.load_effects() {
        Ok(effects) => Some(std::sync::Arc::new(effects)),
        Err(error) => {
            tracing::warn!(%error, "model effects not loaded: no hover highlight");
            None
        }
    }
}

/// One sound an agent made: `.dat` file id, flags, game world position, the
/// play's parameter, and the script variables set on it. The variables borrowed
/// when fixed, owned when computed (a miss's). The last field is the model
/// instance the sound follows (its position follows each frame,
/// `crate::audio::Audio::follow_agents`).
pub type AgentSound = (
    u32,
    u32,
    [f32; 3],
    f32,
    std::borrow::Cow<'static, [(u32, i32)]>,
    Option<SoundFollow>,
);

/// The model instance a sound belongs to: as in the client, a model's sounds
/// end with its instance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundFollow {
    /// Agent `agent`'s model instance `instance`, the sound at `local` under
    /// it, placed again every frame (`AgentScene::sound_root`).
    Agent {
        /// The agent.
        agent: u32,
        /// The model instance that started it.
        instance: u32,
        /// The record's model-space position.
        local: [f32; 3],
    },
    /// Map prop `.0`'s model (a placed prop does not move): its looping
    /// sounds stop when its sounds are switched off (`Audio::stop_props`).
    Prop(usize),
}

/// Where an agent's sound ([`SoundFollow::Agent`]) is this frame; `None`
/// once that model instance is gone, or for a prop's.
pub fn sound_root(
    content: Option<&crate::map_load::content::MapContent>,
    follow: SoundFollow,
) -> Option<[f32; 3]> {
    let SoundFollow::Agent {
        agent,
        instance,
        local,
    } = follow
    else {
        return None;
    };
    let live = live_of(content)?;
    live.world.sound_root(agent, instance, local)
}

/// An [`AgentSound`] with no script variables.
pub(super) const NO_SCRIPT_VARS: std::borrow::Cow<'static, [(u32, i32)]> =
    std::borrow::Cow::Borrowed(&[]);

/// The most live ghosts a `161` world effect may add to (Eden's bound: a `161`
/// stream at duration 255 would otherwise hold `rate × 255` models; the
/// client sets no cap).
pub const MAX_WORLD_GHOSTS: usize = 1024;

/// Whether a `161` at `at` may make a ghost beside `ghosts` live ones: a
/// finite point, under [`MAX_WORLD_GHOSTS`].
pub fn world_effect_admits(at: [f32; 2], ghosts: usize) -> bool {
    at.iter().all(|v| v.is_finite()) && ghosts < MAX_WORLD_GHOSTS
}

/// A contact hit's "dead": no health left after the damage. `health` is the
/// victim's look health, which the bars already hold after the hit
/// (`WorldUi::pump_items` applies the damage a frame before the cast feed's
/// `Damage` view arrives); `None` when it has no look.
pub fn contact_dead(health: Option<f32>) -> bool {
    health.is_some_and(|h| h <= 0.0)
}

/// The sounds the agents played since the last call: the footsteps
/// (flags `0x41`) and the models' placed sounds (the animation's new sounds,
/// flags `0x801`, the cast chants among them).
pub fn take_step_sounds(content: Option<&crate::map_load::content::MapContent>) -> Vec<AgentSound> {
    live_mut_of(content).map_or_default(|mut live| std::mem::take(&mut live.step_sounds))
}

/// The camera's `Sight` caster for the audio's
/// occlusion rays (mask `0x1c`; terrain's `0x10` is not built,
/// `camera::sight`), over the instance states the camera last synced.
struct AudioSight<'a>(
    eden_client::walk::camera::sight::CameraSight<'a>,
    /// The map the traced sound takes its surfaces from.
    &'a std::sync::Arc<eden_client::pick::MapPick>,
);

impl eden_audio::occlusion::SightRay for AudioSight<'_> {
    fn hit_fraction(
        &mut self,
        from: eden_audio::Vec3,
        to: eden_audio::Vec3,
        mask: u32,
    ) -> Option<f32> {
        eden_client::walk::camera::sight::sight_intersect(
            self.0.chunk,
            self.0.state,
            [from.x, from.y, from.z],
            [to.x, to.y, to.z],
            mask,
        )
    }

    fn surfaces(&self, centre: eden_audio::Vec3, radius: f32) -> eden_audio::acoustics::Take {
        use eden_audio::acoustics::{Material, Surface};
        let (pick, state) = (std::sync::Arc::clone(self.1), self.0.state.to_vec());
        eden_audio::acoustics::Take(Box::new(move || {
            let near = pick.surfaces_near([centre.x, centre.y, centre.z], radius, &state);
            let ground = near.ground.into_iter().map(|(corners, land)| Surface {
                corners,
                material: Material::of_land(land),
            });
            let solid = near.solid.into_iter().map(|corners| Surface {
                corners,
                material: Material::Wall,
            });
            ground.chain(solid).collect()
        }))
    }

    fn under_ground(&self, at: eden_audio::Vec3) -> bool {
        self.1.under_ground([at.x, at.y, at.z])
    }

    /// The map by where it is held, and every instance's state.
    fn surfaces_version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::sync::Arc::as_ptr(self.1).hash(&mut h);
        self.1.map_rect().map(f32::to_bits).hash(&mut h);
        self.0.state.hash(&mut h);
        h.finish()
    }
}

/// `f` with the loaded map's sight test ([`AudioSight`]); `None` without a
/// map or its `Sight` chunk.
pub fn with_audio_sight<R>(
    content: Option<&crate::map_load::content::MapContent>,
    f: impl FnOnce(Option<&mut dyn eden_audio::occlusion::SightRay>) -> R,
) -> R {
    let inner = inner_of(content);
    let Some((pick, inner)) = inner.and_then(|i| Some((i.pick.as_ref()?, i))) else {
        return f(None);
    };
    let Some(chunk) = pick.sight() else {
        return f(None);
    };
    let live = inner.live.borrow();
    let sight = eden_client::walk::camera::sight::CameraSight {
        chunk,
        state: live.sight.states(),
    };
    let mut sight = AudioSight(sight, pick);
    f(Some(&mut sight))
}

/// The processed cast actions onto their casters' models
/// (`eden_client::agent_model::AgentScene::cast`): the spell warmups' loop and
/// release, the fizzles' return to the default animation.
pub fn cast(
    content: Option<&crate::map_load::content::MapContent>,
    views: &[eden_client::casting::CastView],
) {
    if views.is_empty() {
        return;
    }
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        for view in views {
            use eden_client::casting::CastView;
            live.world.cast(view);
            match *view {
                // Both warmups' caster effects.
                CastView::SpellWarmup {
                    agent,
                    kind,
                    cast_effect,
                    duration,
                    ..
                }
                | CastView::SkillWarmup {
                    agent,
                    kind,
                    cast_effect,
                    duration,
                    ..
                } => live.warmup_effects(inner, agent, cast_effect, kind, duration),
                CastView::Bang { agent, bang } => live.bang(agent, bang),
                // The special-point effect: the same pending ghost as a
                // warmup's, aimed at the source (not drawn).
                CastView::Effect { agent, effect, .. } => live.cast_effect(inner, agent, effect),
                CastView::Aura { agent, aura, on } => live.aura(inner, agent, aura, on),
                CastView::Missile { agent, missile } => live.missile(inner, agent, missile),
                CastView::EffectPoint {
                    at,
                    plane,
                    effect,
                    duration,
                    ..
                } => live.world_effect(inner, at, plane, effect, duration),
                CastView::Attack {
                    agent,
                    duration,
                    dual,
                    ..
                } => live.swing_streaks(agent, duration, dual),
                // The damage effect: the victim's pain, then the
                // attacker's contact hit.
                CastView::Damage {
                    agent,
                    fraction,
                    kind,
                    contact,
                    ..
                } => {
                    // The damage effect: a highlight, the pain, then
                    // the attacker's contact hit.
                    live.highlight(agent);
                    live.pain(agent, fraction);
                    if let Some(link) = contact {
                        live.contact(inner, agent, kind, link);
                    }
                }
                // An attack's contact hit ahead of its damage.
                CastView::Contact {
                    agent,
                    kind,
                    contact,
                } => live.contact(inner, agent, kind, contact),
                // The emote action's links and dancers.
                CastView::Emote { .. } => live.emote_effects(inner),
                // Statements 44 and 37.
                CastView::WeaponsHide { agent, hide } => {
                    if hide {
                        live.weapons_hidden.insert(agent);
                    } else {
                        live.weapons_hidden.remove(&agent);
                    }
                }
                CastView::FadeTarget { agent, target, ms } => {
                    live.fades.entry(agent).or_default().set_target(target, ms);
                }
                CastView::Fizzle { agent, spell } => live.fizzle(inner, agent, spell),
                // The miss effect, linked as a hit.
                CastView::Miss {
                    agent,
                    kind,
                    contact,
                } => {
                    if let Some(link) = contact {
                        live.miss(inner, agent, kind, link);
                    }
                }
                CastView::AttackFizzle { .. }
                | CastView::Pickup { .. }
                | CastView::Stun { .. }
                | CastView::CinematicSequence { .. }
                | CastView::CinematicSequenceStop { .. }
                | CastView::Deformer { .. }
                | CastView::Status { .. } => {}
            }
        }
    }
}
