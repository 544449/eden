//! The offline agent set: `EDEN_AGENTS` and its switches read into a
//! synthetic set (or the session's world) on the map's navmesh, the click
//! pick's world, the set's gadget / deformer / tabard previews, and the
//! `EDEN_CAST` debug casts.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use eden_client::agent_model::synthetic::SyntheticAgents;
use eden_client::agent_model::{AgentFrame, AgentKind, AgentLoader, AgentScene};
use eden_client::armory::EQUIP_SLOTS;
use eden_client::footstep_sound::{FootstepSounds, IntrinsicSounds};
use eden_client::pick::{MapPick, WALK_MARKER_MODEL};
use eden_client::walk::camera::sight::state::SightState;
use eden_client::world::AgentId;
use eden_pathing::navmesh::Navmesh;

use super::effects::{aura_table, contact_sounds, effect_table, model_effects};
use super::env_sets::{
    armory_preview, bundle_preview, cape_preview, equip_held, equip_weapons, parse_held,
    parse_kinds, parse_pixel, parse_wire_cape,
};
use super::session_player::SessionPlayer;
use super::{AgentPaint, GHOST_ID_BASE, Inner, Live, MapAgents, timing_reports};
use eden_session::session_world::SessionWorld;

/// Turns the synthetic set on, optionally naming its models.
pub const AGENTS_ENV: &str = "EDEN_AGENTS";

/// The centre the set walks about.
pub const AGENTS_AT_ENV: &str = "EDEN_AGENTS_AT";

/// `<radius>[,<seed>]`: the set scattered (`SyntheticAgents::scattered`).
pub(super) const AGENTS_SCATTER_ENV: &str = "EDEN_AGENTS_SCATTER";

/// How often the scattered set's counts are reported, in pose frames.
pub(super) const SCATTER_REPORT_FRAMES: u32 = 300;

/// `EDEN_ARMORY=<label>[@d1.d2.d3.d4]+…`: Armory pieces previewed on the
/// set's local player at start ([`armory_preview`]).
pub const ARMORY_ENV: &str = "EDEN_ARMORY";

/// `EDEN_GADGET_STATE=<word>`: the set's NPCs are gadgets in that `277`
/// state ([`synthetic_gadgets`]).
const GADGET_STATE_ENV: &str = "EDEN_GADGET_STATE";

/// `EDEN_GADGET_COLOR=<colour>`: those gadgets take that `274`
/// colour id ([`synthetic_gadget_colours`]), an offline repro.
const GADGET_COLOR_ENV: &str = "EDEN_GADGET_COLOR";

/// `EDEN_GADGET_TABARD=b0.b1.b2.b3.b4.emblem.dye` (the wire cape,
/// as `EDEN_CAPE`): those gadgets are a guild team's (`276` with a
/// party tabard), coloured `EDEN_GADGET_COLOR` (else 0).
const GADGET_TABARD_ENV: &str = "EDEN_GADGET_TABARD";

/// `EDEN_AGENT_DEFORMER=<id>@<offset>`: every synthetic NPC holds
/// model deformer `id` frozen at `offset` of its window
/// ([`synthetic_deformer`]): the lip sync's headless A/B
/// (`0x339ec012@0` shut, `@0.4` the most a voice opens it). Eden's check, no
/// client counterpart.
const AGENT_DEFORMER_ENV: &str = "EDEN_AGENT_DEFORMER";

/// `EDEN_BUNDLE=<model file id>`: the set's local player carries a bundle
/// of that model in slot 0 ([`bundle_preview`]).
pub(super) const BUNDLE_ENV: &str = "EDEN_BUNDLE";

/// `EDEN_CAPE=<b0>.<b1>.<b2>.<b3>.<b4>.<emblem>.<dye>`: every player of the
/// set shows that guild cape, the `288`/`289` wire's seven fields
/// ([`cape_preview`]).
pub(super) const CAPE_ENV: &str = "EDEN_CAPE";

/// One headless left click, `px,py` in window pixels.
pub const CLICK_ENV: &str = "EDEN_CLICK";

/// An agent id drawn hovered from the first frame (a headless shot of the
/// hover highlight), whatever the pointer does.
pub const HOVER_ENV: &str = "EDEN_HOVER";

/// `EDEN_CLICK_DELAY=<frames>`: [`CLICK_ENV`]'s click lands that many frames
/// in (a headless click on a drawn frame, `EDEN_SHOT_FRAMES`), not the first.
const CLICK_DELAY_ENV: &str = "EDEN_CLICK_DELAY";

/// `EDEN_CAST=<seconds>[,<frame>[,<effect>[,<aura>]]]`: every drawn agent
/// processes a spell warmup of that duration on that frame (default the
/// first), with that cast effect, and that aura turned on: the offline check of
/// `agent_model::cast`, reported per frame while it plays.
/// `EDEN_CAST=attack:<seconds>[,<frame>[,<status>]]`: an auto-attack of that duration instead
/// (`agent_model::attack`), after that status word (decimal; `589824` = `0x90000`, weapon spell 9:
/// `agent_model::streak`); `EDEN_CAST=dead:0[,<frame>]`: the death status (`agent_model::death`);
/// `EDEN_CAST=missile:<flight>[,<frame>[,<effect>]]`: a projectile of that effect toward
/// [`DEBUG_MISSILE_REACH`] ahead (`agent_model::projectile`); `EDEN_CAST=pickup:0[,<frame>]`: the
/// pick-up (`AgentAnimator::pickup`); `EDEN_CAST=knockdown:<seconds>[,<frame>]`: a knockdown
/// (`agent_model::stun`).
const CAST_ENV: &str = "EDEN_CAST";

/// `EDEN_CAST_EVERY=<n>`: [`CAST_ENV`] goes only to the agents whose id is a
/// multiple of `n` (a quarter of a crowd at 4): a crowd where some cast, for
/// the timing benches. Unset, 0 or malformed: every agent, as before.
const CAST_EVERY_ENV: &str = "EDEN_CAST_EVERY";

/// [`CAST_ENV`]'s effect field as `random[:<seed>]`: each agent casts a
/// seeded pick among the skills' cast effects (below `cast::EFFECT_LIMIT`, from the
/// game executable beside `EDEN_GAME_DAT`), the same pick every run (timing
/// benches). No exe: effect 0.
const CAST_RANDOM_EFFECT: &str = "random";

/// The distinct cast effects of the exe's skills, ascending: the pool of
/// [`CAST_RANDOM_EFFECT`]. Empty without the exe.
fn skill_cast_effects() -> Vec<u32> {
    use eden_client::skill::{SkillData, SkillId};
    let Some(exe) = eden_base::game_exe::program() else {
        return Vec::new();
    };
    let Ok(skills) = SkillData::from_exe(&exe) else {
        return Vec::new();
    };
    let mut pool: Vec<u32> = (0..skills.len())
        .filter_map(|id| u32::try_from(id).ok())
        .filter_map(|id| skills.get(SkillId(id)))
        .filter_map(|skill| skill.effects.first().copied())
        .filter(|&effect| effect != 0 && effect < eden_client::agent_model::cast::EFFECT_LIMIT)
        .collect();
    pool.sort_unstable();
    pool.dedup();
    pool
}

/// [`CAST_ENV`]'s prefix for an auto-attack.
const CAST_ATTACK_PREFIX: &str = "attack:";

/// [`CAST_ENV`]'s prefix for the death status.
const CAST_DEAD_PREFIX: &str = "dead:";

/// [`CAST_ENV`]'s prefix for a projectile.
const CAST_MISSILE_PREFIX: &str = "missile:";

/// [`CAST_ENV`]'s prefix for the pick-up.
const CAST_PICKUP_PREFIX: &str = "pickup:";

/// [`CAST_ENV`]'s prefix for a knockdown (`EDEN_CAST=knockdown:<seconds>[,<frame>]`,
/// the float notify `0x3F`): each agent falls, lies and gets up.
const CAST_KNOCKDOWN_PREFIX: &str = "knockdown:";

/// [`CAST_ENV`]'s prefix for a world effect
/// (`EDEN_CAST=point:<seconds>,<frame>,<effect>`, `161 NotifyEffectPoint`): that effect on the
/// ground [`DEBUG_MISSILE_REACH`] ahead of each agent, `0` seconds its sequence once.
const CAST_POINT_PREFIX: &str = "point:";

/// [`CAST_ENV`]'s prefix for a hit (`EDEN_CAST=hit:<critical 0|1>[,<frame>]`,
/// a `0x10`/`0x11` damage linked to an attack execute): each agent hit by
/// the next one — flash, contact sound, blow, flinch.
const CAST_HIT_PREFIX: &str = "hit:";

/// [`CAST_HIT_PREFIX`]'s health change.
pub(super) const DEBUG_HIT_FRACTION: f32 = -0.1;

/// [`CAST_ENV`]'s prefix for a status word (`EDEN_CAST=status:<word,
/// decimal>[,<frame>]`, `StoC 241`): `status:10` cripples.
const CAST_STATUS_PREFIX: &str = "status:";

/// How far ahead [`CAST_MISSILE_PREFIX`]'s projectile lands (`Eden choice:`
/// an offline check, no client counterpart).
pub(super) const DEBUG_MISSILE_REACH: f32 = 600.0;

/// What [`CAST_ENV`] issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugCastKind {
    /// A spell warmup.
    Spell,
    /// An auto-attack ([`CAST_ATTACK_PREFIX`]).
    Attack,
    /// The death status ([`CAST_DEAD_PREFIX`]).
    Dead,
    /// A projectile ([`CAST_MISSILE_PREFIX`]).
    Missile,
    /// The pick-up ([`CAST_PICKUP_PREFIX`]).
    Pickup,
    /// A knockdown ([`CAST_KNOCKDOWN_PREFIX`]).
    Knockdown,
    /// A world effect ([`CAST_POINT_PREFIX`]).
    Point,
    /// A hit ([`CAST_HIT_PREFIX`]).
    Hit,
    /// A status word ([`CAST_STATUS_PREFIX`]).
    Status(u32),
}

/// [`CAST_ENV`]'s offline warmup (Eden's check, no client counterpart).
#[derive(Debug)]
pub(super) struct DebugCast {
    /// Frames until the warmup is issued.
    pub(super) delay: u32,
    /// Its duration, seconds.
    pub(super) duration: f32,
    /// The cast effect it carries (`0`: none).
    pub(super) effect: u32,
    /// An aura turned on with it (character notify 0x06), if any.
    pub(super) aura: Option<u32>,
    /// What it issues.
    pub(super) kind: DebugCastKind,
    /// Whether it was issued.
    pub(super) issued: bool,
    /// What each agent's animator showed last (state, sequence).
    pub(super) seen: BTreeMap<u32, (Option<u8>, Option<u32>)>,
    /// Frames since it was armed (the particle report's clock).
    pub(super) frames: u32,
    /// [`CAST_EVERY_ENV`]: it goes to the agents whose id this divides.
    pub(super) every: u32,
    /// [`CAST_RANDOM_EFFECT`]: the pool and the seed, when asked for.
    pub(super) random: Option<(Vec<u32>, u64)>,
}

/// [`DebugCast`]'s particle report runs every this many frames.
pub(super) const DEBUG_CAST_PARTICLE_FRAMES: u32 = 30;

impl DebugCast {
    /// `EDEN_CAST=<seconds>[,<frame>]`, if set and well formed.
    fn from_env() -> Option<Self> {
        let text = std::env::var(CAST_ENV).ok()?;
        let (kind, text) = if let Some(rest) = text.strip_prefix(CAST_ATTACK_PREFIX) {
            (DebugCastKind::Attack, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_DEAD_PREFIX) {
            (DebugCastKind::Dead, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_MISSILE_PREFIX) {
            (DebugCastKind::Missile, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_PICKUP_PREFIX) {
            (DebugCastKind::Pickup, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_KNOCKDOWN_PREFIX) {
            (DebugCastKind::Knockdown, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_POINT_PREFIX) {
            (DebugCastKind::Point, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_HIT_PREFIX) {
            (DebugCastKind::Hit, rest)
        } else if let Some(rest) = text.strip_prefix(CAST_STATUS_PREFIX) {
            let word = rest.split(',').next()?.trim().parse().ok()?;
            (DebugCastKind::Status(word), rest)
        } else {
            (DebugCastKind::Spell, text.as_str())
        };
        let mut parts = text.split(',');
        let duration = parts.next()?.trim().parse().ok()?;
        let delay = parts
            .next()
            .and_then(|f| f.trim().parse().ok())
            .unwrap_or(0);
        let effect_text = parts.next().map(str::trim);
        let random = effect_text
            .and_then(|f| f.strip_prefix(CAST_RANDOM_EFFECT))
            .map(|rest| {
                let seed = rest
                    .strip_prefix(':')
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
                (skill_cast_effects(), seed)
            });
        let effect = effect_text.and_then(|f| f.parse().ok()).unwrap_or(0);
        let aura = parts.next().and_then(|f| f.trim().parse().ok());
        Some(Self {
            delay,
            duration,
            effect,
            aura,
            kind,
            issued: false,
            seen: BTreeMap::new(),
            frames: 0,
            every: std::env::var(CAST_EVERY_ENV)
                .ok()
                .and_then(|n| n.trim().parse().ok())
                .filter(|&n| n > 0)
                .unwrap_or(1),
            random,
        })
    }

    /// The effect `agent` casts: [`CAST_RANDOM_EFFECT`]'s seeded pick, else
    /// the one effect (a `SplitMix64` step of the agent id and the seed).
    pub(super) fn effect_for(&self, agent: u32) -> u32 {
        let Some((pool, seed)) = self.random.as_ref().filter(|(pool, _)| !pool.is_empty()) else {
            return self.effect;
        };
        let mut x = u64::from(agent) ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
        let len = u64::try_from(pool.len()).unwrap_or(1);
        x.checked_rem(len)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| pool.get(at).copied())
            .unwrap_or(self.effect)
    }

    /// Before the scene advances: the warmup once due (a spell, no skill
    /// row: the tables' band pick), then one line per animator change.
    /// Returns the agents it was issued to and its effect, for the effect
    /// ghosts.
    #[allow(
        clippy::too_many_lines,
        reason = "the EDEN_CAST offline driver: one frame's warmup, status word \
                  and diagnostic lines, read top to bottom"
    )]
    pub(super) fn frame(&mut self, world: &mut AgentScene) -> (Vec<u32>, u32) {
        use eden_client::casting::CastView;
        let mut issued = Vec::new();
        if !self.issued {
            if self.delay > 0 {
                self.delay = self.delay.saturating_sub(1);
                return (issued, self.effect);
            }
            self.issued = true;
            issued = world
                .agents()
                .map(|(id, _)| id)
                .filter(|&id| id & GHOST_ID_BASE == 0 && id.checked_rem(self.every) == Some(0))
                .collect();
            for &agent in &issued {
                if self.kind == DebugCastKind::Missile {
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: missile of {} s issued",
                        self.duration
                    ));
                    continue;
                }
                if self.kind == DebugCastKind::Point {
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: world effect {} ahead issued",
                        self.effect
                    ));
                    continue;
                }
                if self.kind == DebugCastKind::Hit {
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: hit issued (critical {})",
                        self.duration != 0.0
                    ));
                    continue;
                }
                if self.kind == DebugCastKind::Pickup {
                    world.cast(&CastView::Pickup { agent, item: 0 });
                    eden_base::report(&format_args!("cast: agent {agent}: pick-up issued"));
                    continue;
                }
                if self.kind == DebugCastKind::Knockdown {
                    world.cast(&CastView::Stun {
                        agent,
                        duration: self.duration,
                    });
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: knockdown of {} s issued",
                        self.duration
                    ));
                    continue;
                }
                if self.kind == DebugCastKind::Dead {
                    world.cast(&CastView::Status {
                        agent,
                        status: eden_client::agent_model::death::STATUS_DEAD,
                    });
                    eden_base::report(&format_args!("cast: agent {agent}: death status issued"));
                    continue;
                }
                if let DebugCastKind::Status(status) = self.kind {
                    world.cast(&CastView::Status { agent, status });
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: status {status:#x} issued"
                    ));
                    continue;
                }
                if self.kind == DebugCastKind::Attack {
                    // `attack:<seconds>,<frame>,<status>`: the agent's status
                    // word first (`241`), so a weapon spell picks the streak.
                    if self.effect != 0 {
                        world.cast(&CastView::Status {
                            agent,
                            status: self.effect,
                        });
                    }
                    world.cast(&CastView::Attack {
                        agent,
                        duration: self.duration,
                        dual: false,
                        skill: None,
                    });
                    eden_base::report(&format_args!(
                        "cast: agent {agent}: attack of {} s issued",
                        self.duration
                    ));
                    continue;
                }
                world.cast(&CastView::SpellWarmup {
                    agent,
                    skill: eden_client::skill::SkillId(0),
                    duration: self.duration,
                    foreign_target: false,
                    kind: eden_client::skill::SkillType::SPELL.0,
                    flags: 0,
                    animations: [0; 2],
                    cast_effect: self.effect_for(agent),
                });
                eden_base::report(&format_args!(
                    "cast: agent {agent}: spell warmup of {} s issued, effect {}",
                    self.duration,
                    self.effect_for(agent)
                ));
            }
        }
        let shown: Vec<(u32, Option<u8>, Option<u32>)> = world
            .agents()
            .map(|(id, _)| {
                let a = world.animator(id);
                (
                    id,
                    a.and_then(eden_client::agent_model::AgentAnimator::state),
                    a.and_then(eden_client::agent_model::AgentAnimator::sequence),
                )
            })
            .collect();
        for (id, state, sequence) in shown {
            let new = !self.seen.contains_key(&id);
            if self.seen.insert(id, (state, sequence)) != Some((state, sequence)) {
                eden_base::report(&format_args!(
                    "cast: agent {id}: state {state:?}, sequence {sequence:?}"
                ));
            }
            // What a new agent's model holds (an aura's or effect's: its
            // parts, clouds and lightning).
            if new && let Some(model) = world.placement(id).and_then(|(_, i)| world.model(i)) {
                eden_base::report(&format_args!(
                    "cast: agent {id}: model of {} parts, {:?} action points / frames {}, \
                     {} clouds ({} on model vertices), {} lightnings",
                    model.len(),
                    model.skeleton().map(|s| s.action_points().len()),
                    model
                        .action_point_frames_at(
                            i32::MIN,
                            eden_client::agent_model::Placement {
                                position: [0.0; 3],
                                facing: [1.0, 0.0],
                                scale: 1.0,
                            }
                            .root(),
                        )
                        .len(),
                    model.clouds().len(),
                    if eden_client::agent_model::clouds::CloudSims::uses_model_vertices(
                        model.clouds()
                    ) {
                        "some"
                    } else {
                        "none"
                    },
                    model.lightnings().len()
                ));
            }
        }
        // Every second of frames: each agent's live particles and where the
        // first one is, against the agent's own position.
        self.frames = self.frames.wrapping_add(1);
        if self.frames.is_multiple_of(DEBUG_CAST_PARTICLE_FRAMES) {
            for (id, _) in world.agents().filter(|&(id, _)| id >= GHOST_ID_BASE) {
                let bounds = world.pose_at(id, None).map(|pose| pose.bounds);
                eden_base::report(&format_args!("cast: ghost {id}: rest bounds {bounds:?}"));
            }
            for (id, _) in world.agents() {
                let draws = world.cloud_draws(id);
                let Some(first) = draws.iter().find_map(|d| d.sprites.first()) else {
                    continue;
                };
                let count: usize = draws.iter().map(|d| d.sprites.len()).sum();
                let at = world.placement(id).map(|(p, _)| p.position);
                eden_base::report(&format_args!(
                    "cast: agent {id}: {count} particles, first at {:?} size {} colour {:?}, \
                     agent at {at:?}",
                    first.centre, first.size, first.colour
                ));
            }
        }
        (issued, self.effect)
    }
}

/// Reads `EDEN_AGENTS` and `EDEN_CLICK` and builds the set and the pick for
/// one map; off when both are unset. `party`: agents to stand by the set's
/// local player under their own ids (`SyntheticAgents::add_standing`; the
/// offline flow's heroes, `crate::map_load::content::MapAgentsFrom::MockParty`).
#[allow(clippy::too_many_lines, reason = "one agent load, step by step")]
pub fn load(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    spawn: Option<[f32; 3]>,
    maps: &eden_client::map_content::geometry::MapLoader,
    party: &[(AgentId, AgentKind, [f32; 2])],
) -> MapAgents {
    let agents = std::env::var_os(AGENTS_ENV);
    let click = std::env::var_os(CLICK_ENV);
    if agents.is_none() && click.is_none() {
        return MapAgents {
            inner: None,
            ground: Some(terrain.clone()),
        };
    }
    let parsed = agents.map(|raw| {
        let raw = raw.to_string_lossy();
        parse_kinds(&raw).and_then(|kinds| Ok((kinds, parse_held(&raw)?)))
    });
    let (kinds, held) = match parsed {
        None => (Vec::new(), Vec::new()),
        Some(Ok(parsed)) => parsed,
        Some(Err(message)) => {
            eden_base::report(&format_args!("{AGENTS_ENV}: {message}; no agents"));
            return MapAgents::default();
        }
    };
    let (kinds, mut weapons) = match std::env::var_os(ARMORY_ENV) {
        Some(raw) => armory_preview(kinds, &raw.to_string_lossy()),
        None => (kinds, [None; EQUIP_SLOTS]),
    };
    if let Some(raw) = std::env::var_os(BUNDLE_ENV) {
        bundle_preview(&mut weapons, &raw.to_string_lossy());
    }
    let clicks = match click.map(|raw| parse_pixel(&raw.to_string_lossy())) {
        None => Vec::new(),
        Some(Ok(pixel)) => vec![pixel],
        Some(Err(message)) => {
            eden_base::report(&format_args!("{CLICK_ENV}: {message}; no click"));
            Vec::new()
        }
    };
    let Some(loader) = open_loader(AGENTS_ENV) else {
        return MapAgents::default();
    };
    let centre = match std::env::var_os(AGENTS_AT_ENV) {
        Some(text) => match eden_base::run_env::parse_spawn(&text.to_string_lossy()) {
            Ok((x, y)) => [x, y],
            Err(message) => {
                eden_base::report(&format_args!("{AGENTS_AT_ENV}: {message}; no agents"));
                return MapAgents::default();
            }
        },
        None => spawn.map_or_else(|| map_centre(terrain), |[x, y, _]| [x, y]),
    };
    eden_base::report(&format_args!(
        "map {file_id}: {} synthetic agents about ({}, {})",
        kinds.len(),
        centre[0],
        centre[1]
    ));
    let scatter = match std::env::var_os(AGENTS_SCATTER_ENV) {
        None => None,
        Some(raw) => match parse_scatter(&raw.to_string_lossy()) {
            Ok(scatter) => Some(scatter),
            Err(message) => {
                eden_base::report(&format_args!("{AGENTS_SCATTER_ENV}: {message}; no agents"));
                return MapAgents::default();
            }
        },
    };
    let mut synthetic = (!kinds.is_empty()).then(|| match scatter {
        Some(scatter) => scattered_on_navmesh(file_id, centre, &kinds, maps, scatter),
        None => synthetic_on_navmesh(file_id, centre, &kinds, maps),
    });
    if let Some(set) = synthetic.as_mut() {
        // The i-th kind is agent i + 1 (`SyntheticAgents::build`).
        for (agent, slots) in (1_u32..).zip(&held) {
            if let Some(slots) = slots {
                equip_held(set, agent, slots);
            }
        }
        equip_weapons(set, &weapons);
        if let Some(raw) = std::env::var_os(CAPE_ENV) {
            cape_preview(set, &raw.to_string_lossy());
        }
        let stood = party
            .iter()
            .filter(|(id, kind, offset)| set.add_standing(*id, kind.clone(), *offset))
            .count();
        if !party.is_empty() {
            eden_base::report(&format_args!(
                "map {file_id}: {stood} of {} party agents stand by the player",
                party.len()
            ));
        }
    }
    agents_on(
        file_id,
        terrain,
        maps,
        loader,
        Live {
            synthetic,
            // A scripted click is a single click.
            clicks: clicks.into_iter().map(|pixel| (pixel, false)).collect(),
            forced_hover: std::env::var(HOVER_ENV)
                .ok()
                .and_then(|text| text.trim().parse().ok()),
            click_delay: std::env::var(CLICK_DELAY_ENV)
                .ok()
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(0),
            debug_cast: DebugCast::from_env(),
            footstep_sounds: Some(FootstepSounds::new()),
            intrinsic_sounds: Some(IntrinsicSounds::new()),
            contact_sounds: contact_sounds(),
            ..Live::default()
        },
    )
}

/// Where the session's controlled agent is this frame, in fixed words for
/// the log ([`SessionPlayer::note`]): drawn, or the first reason it is not.
pub(super) fn own_player_state(
    frame: &eden_session::session_world::SessionFrame,
    drawn: &[AgentFrame],
) -> &'static str {
    let Some(reported) = frame.reported else {
        return "no 34 Reporter yet";
    };
    if frame.controlled != Some(reported) {
        return "not in the world yet (no 32 Create)";
    }
    if drawn.iter().any(|f| f.agent_id == reported) {
        return "drawn";
    }
    match frame
        .snapshot
        .agents
        .iter()
        .find(|row| row.id.0 == reported)
    {
        None => "in the world but not in its snapshot",
        Some(row) if frame.kinds.get(row.model_id).is_none() => {
            "no class record (89) for its model id: not drawn"
        }
        Some(_) => "no ground under it: not drawn",
    }
}

/// The session's agents on one map: the model loader,
/// the pick and the walk marker as [`load`] builds them, drawing `world`
/// (`ui_flow::session_world`) instead of a synthetic set — no `EDEN_AGENTS`
/// needed. No agents when the container will not open.
pub fn load_session(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    maps: &eden_client::map_content::geometry::MapLoader,
    world: SessionWorld,
) -> MapAgents {
    let Some(mut loader) = open_loader("session world") else {
        return MapAgents::default();
    };
    // What the session's maps before this one decoded
    // (`agent_model::load_cache`): the party's files are there.
    if let Some(decodes) = world.agent_decodes() {
        loader.share_decodes(&decodes);
    }
    // The skeletons the session warmed since the pregame
    // (`agent_model::warmup`): the first player of a profession takes its
    // skeleton from there instead of expanding it on the frame thread.
    if let Some(warmup) = world.agent_warmup() {
        loader.subscribe(&warmup);
    }
    // The controlled agent's walk and clicks ask the map's navmesh, as the
    // worker's world does (`ui_flow::world_feed`); without one, the
    // straight line.
    let mut session_player = SessionPlayer::default();
    session_player.set_navmesh(match maps.path_map(file_id) {
        Ok(map) => Some(Navmesh::new(map).with_prop_tags(maps.prop_tags(file_id))),
        Err(error) => {
            eden_base::report(&format_args!(
                "map {file_id}: no navmesh for the session player ({error}); the straight line"
            ));
            None
        }
    });
    agents_on(
        file_id,
        terrain,
        maps,
        loader,
        Live {
            session: Some(world),
            session_player,
            footstep_sounds: Some(FootstepSounds::new()),
            intrinsic_sounds: Some(IntrinsicSounds::new()),
            contact_sounds: contact_sounds(),
            ..Live::default()
        },
    )
}

/// The explorer's Effect viewer stage: the model loader, the pick and the
/// effect tables as [`load`] builds them, no agents, and the viewer's dummy
/// standing at `at`, else at the spawn, else the map's centre
/// (`super::viewer_play`). No `EDEN_AGENTS` needed; no agents when the
/// container will not open.
pub fn load_stage(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    maps: &eden_client::map_content::geometry::MapLoader,
    at: Option<[f32; 2]>,
    spawn: Option<[f32; 3]>,
) -> MapAgents {
    let Some(loader) = open_loader("effect viewer") else {
        return MapAgents::default();
    };
    let at = at
        .or_else(|| spawn.map(|[x, y, _]| [x, y]))
        .unwrap_or_else(|| map_centre(terrain));
    eden_base::report(&format_args!(
        "map {file_id}: the effect viewer's dummy at ({}, {})",
        at[0], at[1]
    ));
    agents_on(
        file_id,
        terrain,
        maps,
        loader,
        Live {
            viewer: super::viewer_play::ViewerState::staged(Some(at)),
            intrinsic_sounds: Some(IntrinsicSounds::new()),
            contact_sounds: contact_sounds(),
            ..Live::default()
        },
    )
}

/// Eden's container, read-only and converted, with no archive behind it
/// (or `EDEN_GAME_DAT` alone when there is no container), and the client's
/// animation tables; `None` (reported under `who`) when it will not open.
pub(super) fn open_loader(who: &str) -> Option<AgentLoader> {
    let opened = Instant::now();
    let game_dat = eden_base::profile::game_dat();
    let archive = eden_client::agent_model::archive_unless_container(None, game_dat.as_deref());
    let loader = match AgentLoader::open_container_then_legacy(None, archive) {
        Ok(loader) => loader,
        Err(error) => {
            eden_base::report(&format_args!(
                "{who}: the container will not open: {error}; no agents"
            ));
            eden_base::report_causes(&error);
            return None;
        }
    };
    eden_base::report(&format_args!(
        "{who}: agent models from `{}`, opened in {:?}",
        loader.source_name(),
        opened.elapsed()
    ));
    // A player's skin and hair colours (the base component set) come from the
    // game executable; read once per process (the pregame may have already).
    let exe = eden_base::game_exe::program();
    if exe
        .as_deref()
        .and_then(eden_client::geometry::load_body_colours)
        .is_none()
    {
        eden_base::report(&format_args!(
            "{who}: no body colour tables; players composite uncoloured skin and hair"
        ));
    }
    Some(loader)
}

/// One map's drawn agents: `live` over `loader`, with the map's pick and the
/// walk marker.
fn agents_on(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    maps: &eden_client::map_content::geometry::MapLoader,
    loader: AgentLoader,
    mut live: Live,
) -> MapAgents {
    // The cast and aura tables and the hover's effect table, read here (the
    // map load: a worker in the window), not on a first cast or hover.
    let warmed = Instant::now();
    effect_table();
    aura_table();
    live.effects = std::cell::OnceCell::from(model_effects(&loader));
    live.env_cube = loader.map_environment_cube(file_id);
    live.halves_shader_light = terrain.halves_shader_light();
    if timing_reports() {
        eden_base::report(&format_args!(
            "map {file_id}: agent effect tables read in {:.1} ms",
            warmed.elapsed().as_secs_f64() * 1000.0
        ));
    }
    let marker = AgentKind::Npc {
        model_file_id: WALK_MARKER_MODEL,
    };
    let marker_model = match loader.load(&marker) {
        Ok(model) => Some(model),
        Err(error) => {
            eden_base::report(&format_args!(
                "the walk-target marker {WALK_MARKER_MODEL} will not load: {error}"
            ));
            None
        }
    };
    let pick = load_pick(file_id, maps);
    live.sight = pick
        .as_ref()
        .and_then(MapPick::sight)
        .map_or_default(SightState::new);
    MapAgents {
        inner: Some(Inner {
            terrain: terrain.clone(),
            loader: std::sync::Arc::new(loader),
            pick: pick.map(std::sync::Arc::new),
            marker_model,
            ground: maps.footprint_ground(file_id),
            live: RefCell::new(live),
        }),
        ground: None,
    }
}

/// The set on the map's navmesh; without one, the straight segments.
fn synthetic_on_navmesh(
    file_id: u32,
    centre: [f32; 2],
    kinds: &[AgentKind],
    maps: &eden_client::map_content::geometry::MapLoader,
) -> SyntheticAgents {
    match maps.path_map(file_id) {
        Ok(map) => {
            eden_base::report(&format_args!(
                "map {file_id}: the agents walk its navmesh ({} cells)",
                map.trapezoid_count()
            ));
            SyntheticAgents::on_navmesh(centre, kinds, Navmesh::new(map))
        }
        Err(error) => {
            eden_base::report(&format_args!(
                "map {file_id}: no navmesh ({error}); the agents walk straight segments"
            ));
            SyntheticAgents::around(centre, kinds)
        }
    }
}

/// `<radius>[,<seed>]` of `EDEN_AGENTS_SCATTER`.
pub(super) fn parse_scatter(text: &str) -> Result<(f32, u64), String> {
    let (radius, seed) = text.split_once(',').unwrap_or((text, "1"));
    let radius = radius
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|r| r.is_finite() && *r > 0.0);
    let seed = seed.trim().parse::<u64>().ok();
    radius
        .zip(seed)
        .ok_or_else(|| format!("wants <radius>[,<seed>]; got {text:?}"))
}

/// The scattered set (`EDEN_AGENTS_SCATTER`): around `EDEN_CAMERA`'s focus and
/// to its view's side, else around `centre`. The map's navmesh is needed; a
/// map without one gets the plain set.
fn scattered_on_navmesh(
    file_id: u32,
    centre: [f32; 2],
    kinds: &[AgentKind],
    maps: &eden_client::map_content::geometry::MapLoader,
    (radius, seed): (f32, u64),
) -> SyntheticAgents {
    use eden_client::agent_model::synthetic::Scatter;
    let map = match maps.path_map(file_id) {
        Ok(map) => map,
        Err(error) => {
            eden_base::report(&format_args!(
                "{AGENTS_SCATTER_ENV}: map {file_id} has no navmesh ({error}); the plain set"
            ));
            return SyntheticAgents::around(centre, kinds);
        }
    };
    // The eye is the focus plus (sin yaw, cos yaw) times the ground distance:
    // the view runs back.
    let camera = std::env::var(eden_base::run_env::CAMERA_ENV)
        .ok()
        .and_then(|text| eden_base::run_env::parse_camera(&text).ok());
    let (focus, forward) = camera.map_or((centre, [1.0, 0.0]), |([x, y, _], yaw, _, _)| {
        ([x, y], [-yaw.sin(), -yaw.cos()])
    });
    eden_base::report(&format_args!(
        "{AGENTS_SCATTER_ENV}: radius {radius}, seed {seed}, around ({}, {})",
        focus[0], focus[1]
    ));
    SyntheticAgents::scattered(
        kinds,
        Navmesh::new(map),
        &Scatter {
            focus,
            forward,
            radius,
            seed,
        },
    )
}

/// The map's pick world, saying what it holds or why there is none.
fn load_pick(
    file_id: u32,
    maps: &eden_client::map_content::geometry::MapLoader,
) -> Option<MapPick> {
    let started = Instant::now();
    match maps.pick(file_id) {
        Ok(pick) => {
            let stats = pick.stats();
            eden_base::report(&format_args!(
                "map {file_id}: pick: terrain {}, {} walkable props from {} models, {} prop \
                 planes, map rect {:?}, in {:?}",
                stats.terrain,
                stats.props,
                stats.models,
                stats.planes,
                pick.map_rect(),
                started.elapsed()
            ));
            Some(pick)
        }
        Err(reason) => {
            eden_base::report(&format_args!("map {file_id}: no pick: {reason}"));
            None
        }
    }
}

/// `EDEN_GADGET_STATE=<word>` (the offline repro of a gadget): the synthetic
/// set's NPCs are drawn as gadgets in that `277` state.
pub(super) fn synthetic_gadgets(
    frames: &[AgentFrame],
) -> Vec<(u32, eden_client::qol::select_guard::GadgetWords)> {
    let Some(state) = std::env::var(GADGET_STATE_ENV)
        .ok()
        .and_then(|text| parse_word(&text))
    else {
        return Vec::new();
    };
    frames
        .iter()
        .filter(|f| matches!(f.kind, AgentKind::Npc { .. }))
        .map(|f| {
            let words = eden_client::qol::select_guard::GadgetWords {
                state: Some(state),
                class: None,
            };
            (f.agent_id, words)
        })
        .collect()
}

/// [`AGENT_DEFORMER_ENV`] on the synthetic NPCs, each frame (a model that
/// loads late takes it then): adding the model's deformer `(id, 1.0, 0xc)` (re-added:
/// the window's start) and setting its offset `(id, offset)`.
pub(super) fn synthetic_deformer(world: &mut AgentScene, frames: &[AgentFrame]) {
    use eden_client::agent_model::deformer::{CHAR_DEFORMER_FROZEN, CHAR_DEFORMER_WEIGHT};
    use eden_client::casting::{CastView, DeformerOp};
    let Some((id, offset)) = std::env::var(AGENT_DEFORMER_ENV).ok().and_then(|text| {
        let (id, offset) = text.split_once('@').unwrap_or((text.as_str(), "0"));
        Some((parse_word(id)?, offset.trim().parse::<f32>().ok()?))
    }) else {
        return;
    };
    for f in frames
        .iter()
        .filter(|f| matches!(f.kind, AgentKind::Npc { .. }))
    {
        let agent = f.agent_id;
        world.cast(&CastView::Deformer {
            agent,
            id,
            op: DeformerOp::Add {
                weight: CHAR_DEFORMER_WEIGHT,
                flags: CHAR_DEFORMER_FROZEN,
            },
        });
        world.cast(&CastView::Deformer {
            agent,
            id,
            op: DeformerOp::Offset(offset),
        });
    }
}

/// [`GADGET_COLOR_ENV`] on the synthetic gadgets.
pub(super) fn synthetic_gadget_colours(
    gadgets: &[(u32, eden_client::qol::select_guard::GadgetWords)],
    tabards: &mut BTreeMap<u32, eden_client::tabard::GuildTabard>,
) -> Vec<(u32, AgentPaint)> {
    let colour = std::env::var(GADGET_COLOR_ENV)
        .ok()
        .and_then(|text| parse_word(&text));
    // `EDEN_GADGET_TABARD`, a guild team's cape on them too.
    let tabard = std::env::var(GADGET_TABARD_ENV)
        .ok()
        .and_then(|text| parse_wire_cape(&text))
        .map(eden_client::agent_model::dress::tabard_from_wire);
    let paint = match (colour, tabard) {
        (colour, Some(tabard)) => {
            let colour = colour.unwrap_or(0);
            let key = tabard_key(colour, tabard);
            tabards.insert(key, tabard);
            AgentPaint::Tabard { colour, key }
        }
        (Some(colour), None) => AgentPaint::Colour(colour),
        (None, None) => return Vec::new(),
    };
    gadgets.iter().map(|&(id, _)| (id, paint)).collect()
}

/// A guild team's cape key ([`AgentPaint::Tabard`]), as the UI's
/// tabard cache keys one (`TeamTabard::ui_key`).
pub(super) fn tabard_key(colour: u32, tabard: eden_client::tabard::GuildTabard) -> u32 {
    eden_client::tabard::TeamTabard {
        colour,
        tabard: Some(tabard),
    }
    .ui_key(0)
}

/// A decimal or `0x` hexadecimal word.
fn parse_word(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The middle of the heightfield, in world units.
pub fn map_centre(terrain: &eden_client::map_content::geometry::MapTerrain) -> [f32; 2] {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a grid dimension is at most 32,769, exact in f32"
    )]
    let (columns, rows) = (
        terrain.columns().saturating_sub(1) as f32 * 0.5,
        terrain.rows().saturating_sub(1) as f32 * 0.5,
    );
    let [ox, oy, _] = terrain.origin();
    let [cx, cy, _] = terrain.column_step();
    let [rx, ry, _] = terrain.row_step();
    [
        rows.mul_add(rx, columns.mul_add(cx, ox)),
        rows.mul_add(ry, columns.mul_add(cy, oy)),
    ]
}
