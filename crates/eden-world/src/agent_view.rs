//! `EDEN_AGENTS`: synthetic agents walking about the map viewer, offline —
//! and the viewer's **click-to-move** pick (`EDEN_CLICK`, or a left click).
//!
//! The join of four things, deciding nothing itself:
//!
//! - `eden_client::agent_model::synthetic` issues server-shaped `WorldEvent`s
//!   into the client's `World` (a `Replica::View`, advanced on frame time);
//! - `eden_client::agent_model` maps each snapshot row onto a model
//!   (`frames_from`) and poses it (`AgentScene`);
//! - `eden_client::pick` casts a click's ray at the agents and the map and
//!   keeps the walk-target marker, which is drawn as one more agent-model
//!   instance (model 9097);
//! - `eden_render::agent::AgentLayer` draws it: one upload per model, one
//!   instance per agent, one palette per part per frame.
//!
//! ```text
//! EDEN_AGENTS=1                   the demo set (`synthetic::demo_scene`): the armoured player + NPC models
//! EDEN_AGENTS=270415,p100000      NPC model file ids, or `p<hex appearance word>` players
//! EDEN_AGENTS=p98392185@658.5.1   a player dressed in composite items `<item>.<color>.<material>`, `+`-joined
//! EDEN_AGENTS=p98392185@658.5.1#24.1234.0.0.20000006   ... holding items `<item type>.<file id>.<material>.<color>.<hex flags>`, `+`-joined
//! EDEN_AGENTS=i1234.2000         a ground item: model file, hex item flags (`2000`: no sparkle)
//! EDEN_AGENTS_AT=x,y              the centre they walk about (default: the spawn, else the map centre)
//! EDEN_AGENTS_SCATTER=<radius>[,<seed>]   scattered over the map's walkable ground around `EDEN_CAMERA`'s focus, as town players
//! EDEN_AGENT_LOADS=frame|background   where new agent models decode (default: window background, shots frame)
//! EDEN_ARMORY=<label>[@d1.d2.d3.d4]+…   the local player in Armory pieces, weapons in hand (OURS, [`armory_preview`])
//! EDEN_BUNDLE=<model file id>     the local player carries a bundle (a flag: 94192) (OURS, [`bundle_preview`]); `.<hex flags>.<hex colour>.<material>` dyes it
//! EDEN_CAPE=b0.b1.b2.b3.b4.e.d    every player shows that guild cape, the 288/289 wire fields (OURS, [`cape_preview`])
//! EDEN_CAPE=random[:<seed>]       every player its own seeded random cape (OURS, [`cape_preview`])
//! EDEN_GADGET_STATE=<word>        the set's NPCs are gadgets in that `277` state (OURS, [`synthetic_gadgets`])
//! EDEN_GADGET_COLOR=<colour>      ... and take that `274` colour id (OURS, [`synthetic_gadget_colours`])
//! EDEN_GADGET_TABARD=b0.b1.b2.b3.b4.e.d   ... and are a guild team's: its emblem on blit 2 (OURS)
//! EDEN_CLICK=px,py                one left click at that window pixel, on the first frame
//! EDEN_CLICK_DELAY=n              ... or n frames in (a shot's EDEN_SHOT_FRAMES)
//! ```
//!
//! With either variable set a left click on the map is a walk click too
//! (not while the triage capture is aiming). A walk click that passes the
//! dedup is the local player's `World::order_move` in the synthetic set's
//! world: the set's player is predicted onto the path, and the set, standing
//! in for the server, answers the order. **Offline**: the `CtoS 62` is
//! reported, never sent. The set walks the map's navmesh when it has one.
//!
//! **The keyboard walks the player by its binds**:
//! while the set has a local player and no text box has focus, the map view
//! holds the keyboard; each key's key code goes through [`eden_client::keybinds::KeyBinds`] (the
//! client's defaults, patched by Eden's local `eden-keybinds.txt`) into
//! [`GameKeys`], whose walk keys the set's player reads each frame. The
//! camera is the client's (follow, or the GM debug camera on Ctrl+Shift+F).
//!
//! With `EDEN_SHOT`, `EDEN_ANIM_T` poses them at that clock ([`hold`]), so a
//! shot is a function of its inputs.
//!
//! **Models load from Eden's container** (`%LOCALAPPDATA%\Eden\eden.container`)
//! through `AgentLoader::open_container_then_legacy`:
//! read-only, converted, no socket. With no container, `EDEN_GAME_DAT` serves
//! instead (`archive_unless_container`); with neither the
//! set is off and the store's error is reported. The ground under the agents, and the
//! pick's terrain and props, are the map loader's, which still reads
//! `EDEN_GAME_DAT`.
//!
//! **Eden's dev settings** ([`DevSettings`]; OURS, no client
//! counterpart, nothing sent; read from `eden-dev.txt`): "Demo NPCs" leaves the
//! set's own agents out of the
//! drawn frames (the sync despawns them); "Props" hides the map's prop parts
//! (`PropClock::show_props`); "Party select takes control" makes a selected
//! stood agent the set's local player ([`select`](selection::select)).
//!
//! **One field on the map's content, and nothing on the map clock**: the
//! per-frame state lives in a `RefCell` inside [`MapAgents`], so `main.rs`
//! carries one field and four calls (it may not grow).

use std::cell::{Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::time::Instant;

use eden_client::agent_model::effects::{
    EFFECT_DAMAGE, EFFECT_HOVER, ModelEffects, SOLID_TEXTURE_SIDE, effect_key,
};
use eden_client::agent_model::facing::DrawnFacings;
use eden_client::agent_model::ghost::{Ghost, GhostId, GhostList};
use eden_client::agent_model::ground_item::ItemDye;
use eden_client::agent_model::link::LINK_COUNT;
use eden_client::agent_model::synthetic::SyntheticAgents;
use eden_client::agent_model::{
    AgentFrame, AgentKind, AgentLoader, AgentModel, AgentScene, Placement, frames_from,
};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::keybinds::GameKeys;
use eden_client::pick::model::{LazyPosed, PosedModel};
use eden_client::pick::walk::pick_agent_with;
use eden_client::pick::{
    AgentTarget, ClickOutcome, GhostView, MapPick, Order, PickCamera, WalkClick,
};
use eden_client::ui_strings::WireText;
use eden_client::walk::camera::sight::state::SightState;
use eden_client::walk::camera::{FollowCamera, FollowTarget};
use eden_client::world::{AgentId, OrderMove};
use eden_pathing::MapPoint;
use eden_render::agent::AgentLayer;
use eden_render::select_ring::{CONSIDER_FRIENDLY, RingState, SelectionRing};

pub use eden_mapdraw::particle_draw::ScenePool;

pub use eden_mapdraw::particle_draw::bolt_vertex;

pub use eden_mapdraw::particle_draw::dim_sprites;

pub use eden_mapdraw::particle_draw::modulate_batch;

pub use eden_mapdraw::particle_draw::particles_on;

use eden_base::world_types::HoverPointer;
pub use eden_mapdraw::particle_draw::sprite;
use eden_session::session_world::SessionWorld;

use eden_base::world_types::TagAgent;

use api::AgentStages;
use eden_base::world_types::TagView;
use effects::{AgentSound, EffectModel};
use input::ClickView;
use offline_set::DebugCast;
use selection::{AgentLook, PrintLayers, Selection};

/// A ghost's agent ids: this base plus its [`GhostId`], clear of the
/// synthetic set's `1..=n`.
const GHOST_ID_BASE: u32 = 0xF000_0000;
/// The bits of a [`GhostId`] a ghost's agent id keeps: below [`LINK_ID_BASE`].
const GHOST_ID_MASK: u32 = 0x07FF_FFFF;
/// A linked item's agent ids (`eden_client::agent_model::link`): this base
/// plus `agent · LINK_COUNT + link`, inside the ghosts' range so every
/// "not an agent" filter (`id < GHOST_ID_BASE`) skips them too.
const LINK_ID_BASE: u32 = 0xF800_0000;

/// A ghost's facing: `+y`, which [`Placement::root`] draws as the identity
/// (an unfollowing ghost never turns).
const GHOST_FACING: [f32; 2] = [0.0, 1.0];

/// The geometry class flag of an effect model that goes on the agent as a
/// ghost, not as a link.
const GEOMETRY_GHOST_ON_AGENT: u32 = 0x200;

/// One map's synthetic agents and pick, or none (both variables unset).
#[derive(Debug, Default)]
pub struct MapAgents {
    pub inner: Option<Inner>,
    /// The map's heightfield when no agent set
    /// holds it (a plain viewer, both variables unset), for
    /// [`MapAgents::fog_ground`].
    ground: Option<eden_client::map_content::geometry::MapTerrain>,
}

/// The agent view of the loaded map, where one is up.
fn inner_of(content: Option<&crate::map_load::content::MapContent>) -> Option<&Inner> {
    content.and_then(|c| c.agents.inner.as_ref())
}

/// That view's running state, to read.
fn live_of(content: Option<&crate::map_load::content::MapContent>) -> Option<Ref<'_, Live>> {
    inner_of(content).map(|inner| inner.live.borrow())
}

/// That view's running state, to change.
fn live_mut_of(content: Option<&crate::map_load::content::MapContent>) -> Option<RefMut<'_, Live>> {
    inner_of(content).map(|inner| inner.live.borrow_mut())
}

#[derive(Debug)]
pub struct Inner {
    terrain: eden_client::map_content::geometry::MapTerrain,
    /// Shared with the window's model worker ([`model_loads`]).
    loader: std::sync::Arc<AgentLoader>,
    /// The click pick's world, or `None` when it would not load.
    /// Shared with the traced sound's worker (`effects::AudioSight`).
    pick: Option<std::sync::Arc<MapPick>>,
    /// The walk-target marker's model (9097), loaded once: its sequence and
    /// length make the ghost (`None`: the ghost has neither).
    marker_model: Option<AgentModel>,
    /// The ground footprints lie on (`None`: the map's terrain will not load,
    /// and no print lands).
    ground: Option<eden_client::map_content::foliage::FoliageTerrain>,
    live: RefCell<Live>,
}

/// Everything that changes per frame.
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent once-latches and toggles, not a mode"
)]
pub struct Live {
    synthetic: Option<SyntheticAgents>,
    /// The cast effects' and auras' models by `.dat` file, loaded once
    /// through [`Live::loads`] (`None`: refused) ([`Live::cast_effect`],
    /// [`Live::aura`]).
    effect_models: BTreeMap<u32, Option<EffectModel>>,
    /// Effect models loaded for [`Live::effect_models`], handed to the next
    /// sync that asks for their kind (their ghosts' draw), so none decodes
    /// twice.
    effect_handoff: BTreeMap<u32, AgentModel>,
    /// The casts and auras whose model is still loading
    /// (the pending ghost queue), retried each frame.
    waiting_effects: effect_queue::EffectQueue,
    /// The auras on, by `(agent, EAura)`: each link add's ghost.
    auras: BTreeMap<(u32, u32), Vec<GhostId>>,
    /// The projectiles in flight, each drawn as a placed ghost
    /// ([`Live::missile`], [`Live::fly_projectiles`]).
    projectiles: Vec<(GhostId, eden_client::agent_model::projectile::Projectile)>,
    /// The projectiles' streaks (`agent_model::streak`), each on its
    /// projectile's ghost while it flies, then fading where it was left.
    streaks: Vec<(StreakOn, eden_client::agent_model::streak::Streak)>,
    /// A textured streak class's texture, recoloured by its shift and
    /// uploaded once (the streak's colour-adjusted texture); `None`:
    /// it would not load.
    streak_textures: BTreeMap<usize, Option<eden_render::AtlasId>>,
    /// The quest path's ribbon on the ground (`eden_maps::maps_hud::ribbon`),
    /// drawn with the streaks.
    quest_ribbon: Vec<eden_render::scene::particles::ParticleVertex>,
    /// The ribbon is depth tested (`EdenPref::QuestLineOcclude`;
    /// off, GWToolbox's default, it draws over the world).
    quest_ribbon_occludes: bool,
    /// The hovered skill's rings and the AoE effects'
    /// discs on the ground (`overlays::overlay_batches`:
    /// always depth tested).
    ground_rings: Vec<eden_render::scene::particles::ParticleVertex>,
    /// The ground items this frame (`SessionFrame::loot`),
    /// for GWToolbox's Loot Beacons (`eden_maps::maps_hud::loot_beacons`).
    loot: Vec<eden_client::loot_beacons::LootDrop>,
    /// …their beams (untextured) and rings (the ring sprite), set each frame
    /// by the maps HUD, drawn with the streaks.
    loot_beams: Vec<eden_render::scene::particles::ParticleVertex>,
    loot_rings: Vec<eden_render::scene::particles::ParticleVertex>,
    /// …the ring sprite (`loot_beacons::RING_TEXTURE_FILE_ID`) uploaded once
    /// the rings are first wanted; `Some(None)`: it would not load.
    #[allow(clippy::option_option, reason = "not tried / refused / loaded")]
    loot_ring_texture: Option<Option<eden_render::AtlasId>>,
    /// The renderer / camera QOL switches (`view_qol`).
    view_qol: view_qol::ViewQol,
    /// The emotes' links and dancers (`emote_fx`).
    emote_fx: emote_fx::EmoteFx,
    /// The quest NPCs' bangs (`npc_bang`).
    npc_bangs: npc_bang::NpcBangs,
    /// The offline `174` (`avatar_demo`).
    avatar_demo: avatar_demo::AvatarDemo,
    /// The client's character shadows (`agent_shadows`).
    shadow_feed: agent_shadows::ShadowFeed,
    world: AgentScene,
    /// New model kinds loading off the frame thread in the window.
    loads: model_loads::ModelLoads,
    layer: AgentLayer,
    last: Option<Instant>,
    /// A clock to jump to before the next pose (`EDEN_ANIM_T`).
    hold: Option<f32>,
    /// "Freeze world" (`DevSettings::freeze`): the world's step is 0 s.
    frozen: bool,
    reported: bool,
    /// This map's stage mapper, made on the first model upload.
    stages: Option<eden_mapdraw::stage_map::StageMapper>,
    /// This map's `DX9S` mapper for agent parts, made on the first model
    /// upload under the scene's rig.
    dx9s: Option<eden_mapdraw::dx9s_map::scene::Dx9sMapper>,
    /// The map's `MapTerrain::halves_shader_light`, which that mapper takes.
    halves_shader_light: bool,
    /// Seconds on the global model clock, for the `DX9S` parts' animated
    /// `grTexTrans`.
    model_clock: f32,
    /// `DDS ` cube maps uploaded for translated `dcl_cube` samplers, by
    /// `.dat` id, across models.
    uploaded_cubes: BTreeMap<u32, eden_render::dx9s::cube::CubeId>,
    /// This map's environment cube (`AgentLoader::
    /// map_environment_cube`), uploaded with the first model under
    /// `ENVIRONMENT_CUBE_SLOT`: a player's blit-slot-4 layers read it.
    env_cube: Option<eden_client::agent_model::model::CubeTexture>,
    /// Base textures uploaded, by `.dat` id, across models.
    uploaded: BTreeMap<u32, eden_render::AtlasId>,
    /// Composite atlases uploaded, by `(model, slot)`.
    composited: BTreeMap<(usize, usize), eden_render::AtlasId>,
    /// Which of each uploaded model's parts draw a composite atlas.
    composited_parts: BTreeMap<usize, Vec<bool>>,
    /// Each uploaded model's parts drawn back to front among themselves
    /// ([`Live::sibling_bounds`]).
    siblings: BTreeMap<usize, siblings::Siblings>,
    /// Which clouds of each model are fires, by model, while fires give
    /// light.
    fires: BTreeMap<usize, Vec<Option<crate::day_lights::CarriedFlame>>>,
    /// Which clouds of each effect's model give light, by model.
    sparks: BTreeMap<usize, Vec<Option<crate::day_lights::CloudFlame>>>,
    /// Its glowing parts, by model ([`glows`]).
    glowing: BTreeMap<usize, Vec<glows::GlowPart>>,
    /// Where they are, by drawn agent, ghosts and linked items too.
    glow_places: eden_core::ids::IdMap<glows::Placed>,
    /// The map's mod2x while glows give light this frame; `None`: none do.
    glow_mod2x: Option<bool>,
    /// The model-effect table, read with the map (`offline_set::agents_on`; `None`
    /// inside: it would not load, and no agent takes an effect).
    effects: std::cell::OnceCell<Option<std::sync::Arc<ModelEffects>>>,
    /// The agent drawn with the hover effect ([`Live::effect_frame`]).
    hover_drawn: Option<u32>,
    /// Each agent drawn with a model-effect key, and the key
    /// ([`Live::effect_frame`]: hover 5, damage flash 8, or both).
    effects_drawn: eden_core::ids::IdMap<u32>,
    /// The highlight flashes: agent → seconds until trigger
    /// `0xd` removes model effect 8 ([`Live::highlight`]).
    flashes: BTreeMap<u32, f32>,
    /// [`offline_set::HOVER_ENV`]'s agent, drawn hovered in place of the pointer's.
    forced_hover: Option<u32>,
    /// Binary model effects' replacement techniques, by `.amat` file id
    /// (`None`: it will not load or pick).
    effect_passes: BTreeMap<u32, Option<std::sync::Arc<[eden_client::dx9s_material::Dx9sPass]>>>,
    /// The walk state and its marker.
    walk: WalkClick,
    /// The agent view's ghosts (the marker's, today).
    ghosts: GhostList,
    /// Clicks waiting for the next frame's camera, in window pixels, each
    /// with its double flag.
    clicks: Vec<([u32; 2], bool)>,
    /// The OS's double-click memory for the map's left presses
    /// (`eden_client::buffs::DoubleClick`). **OURS**: fed the game view's
    /// presses only, where Windows sees every press in the window.
    double_click: eden_client::buffs::DoubleClick,
    /// Mouse walking is off: the Options box "Disable mouse walking" is checked
    /// ([`input::apply_mouse_prefs`]).
    mouse_walk_off: bool,
    /// The pad's left and right sticks this frame
    /// ([`input::apply_pad_sticks`]).
    pub pad_sticks: [[f32; 2]; 2],
    /// The mobile interface's stick, 1 long or none, `y` forward
    /// ([`input::apply_touch`]).
    touch_walk: [f32; 2],
    /// Its swipes' look since the camera last took it.
    touch_look: [f32; 2],
    /// The selected agent and its ring's clock.
    selection: Selection,
    /// Whether the ring images (9089, 9091) went to the surface.
    ring_images: bool,
    /// Whether the prop planes' triangles went to the surface (a ring on a
    /// prop plane, the prop geometry query).
    ring_planes: bool,
    /// Each drawn agent's path plane this frame (its `MapPoint`'s), from
    /// the world snapshot.
    planes: BTreeMap<u32, u32>,
    /// Every agent of the session's table this frame, drawn or not
    /// (the agent enumeration: the observer mission map's dots); empty offline.
    table: Vec<eden_base::world_types::TableAgent>,
    /// The map's footprints.
    footprints: eden_client::footprints::Footprints,
    /// The footstep sounds' table and draw (the client's footstep sound); `None` without
    /// the exe's table.
    footstep_sounds: Option<eden_client::footstep_sound::FootstepSounds>,
    /// The intrinsic sound's table and draw (a projectile's landing); `None`
    /// without the exe's table.
    intrinsic_sounds: Option<eden_client::footstep_sound::IntrinsicSounds>,
    /// The contact sound's tables and draw (a hit's contact hit); `None`
    /// without the exe's tables ([`effects::contact_sounds`]).
    contact_sounds: Option<eden_client::footstep_sound::ContactSounds>,
    /// Each drawn agent's weapon sound, this frame's
    /// (`AgentKinds::weapon_sound`).
    weapon_sounds: BTreeMap<u32, u8>,
    /// The agents a cinematic's statement 44 unarmed
    /// (slots 0 and 1 unequipped, so no weapon links and the empty-handed
    /// wield) until it shows them again. **Eden**: cleared when the instance
    /// changes, since the agents are re-created there.
    weapons_hidden: std::collections::BTreeSet<u32>,
    /// The agents' statement-37 fades
    /// (`eden_client::cinematic::fade::CharFade`).
    fades: BTreeMap<u32, eden_client::cinematic::fade::CharFade>,
    /// The agents' sounds since [`effects::take_step_sounds`] (the footsteps', the
    /// models' placed sounds): [`AgentSound`]s.
    step_sounds: Vec<AgentSound>,
    /// The footprint normal maps and each model's generated prints.
    prints: PrintLayers,
    /// The keyboard's walk and the free camera's mode ([`input::on_key`]).
    pub keys: GameKeys,
    /// The walk's held mouse buttons ([`MouseWalk`]).
    mouse: MouseWalk,
    /// A walk key went down since [`input::take_world_input`].
    walk_key_down: bool,
    /// Each drawn agent's eased facing ([`DrawnFacings`]).
    facings: DrawnFacings,
    /// The client's follow camera, once the player is drawn
    /// ([`Live::follow_frame`]).
    camera: Option<FollowCamera>,
    /// The pick's `Sight` instance states for the camera's pull-in, zero at
    /// the map's load and re-read from the session's `273`s
    /// (`SessionWorld::sync_sight`). Here, not in
    /// the pick: the frame holds the pick shared.
    sight: SightState,
    /// This frame's simulated frames and their `dt` ([`Live::simulate`]),
    /// until [`Live::step`] draws them.
    pub prepared: Option<(Vec<AgentFrame>, f32)>,
    /// The drawn agents' linked items this frame, `(agent, link, model
    /// file)` ([`drawn_links`], [`Live::link_frames`]).
    links: Vec<(u32, usize, u32, ItemDye)>,
    /// The drawn gadgets this frame, their last `277` state word and
    /// their class word ([`drawn_gadgets`], [`Live::mark_gadgets`]).
    gadgets: Vec<(u32, eden_client::qol::select_guard::GadgetWords)>,
    /// This frame's recolours of drawn agents' blit textures: a
    /// gadget's `274` / `276` colour (`AgentKinds::gadget_colour`), a ground
    /// or linked item's dye ([`Live::paint_agents`]).
    paints: Vec<(u32, AgentPaint)>,
    /// Each painted agent: its paint, the blit slot recoloured
    /// and the copy that slot samples now ([`agent_blit`]).
    painted: BTreeMap<u32, AgentPainted>,
    /// The recoloured copies of a model texture ([`AgentPaint::copy_key`]).
    tints: std::collections::HashMap<CopyKey, eden_render::AtlasId>,
    /// The guild capes [`AgentPaint::Tabard`] names, by key.
    paint_tabards: BTreeMap<u32, eden_client::tabard::GuildTabard>,
    /// The characters' water state (`eden_client::wading`), the
    /// surface and `mode` this frame ([`api::set_water`]), the session's mission
    /// ([`api::set_mission`]), each wading player's effect ghost, and the effects
    /// whose model still loads.
    wading: eden_client::wading::Wading,
    water_now: Option<(f32, u8)>,
    /// Where the player stands, while they move ([`api::player_walks`]).
    walks: Option<[f32; 3]>,
    /// [`dim_sprites`]' share this frame (`crate::day_clock::DayClock::dim`).
    dim: f32,
    mission: Option<u32>,
    wade_ghosts: BTreeMap<u32, GhostId>,
    wade_pending: Vec<(u32, (u32, u32))>,
    /// Each drawn agent's parts its visibility tracks hide now, an entry
    /// per agent whose tracks name a part ([`Live::hide_vis_parts`]).
    vis_hidden: BTreeMap<u32, Vec<eden_render::PartId>>,
    /// The effects' parts whose own program cannot draw, by model and part:
    /// hidden, as they would be plain white ([`apply_part_programs`]).
    undrawn: std::collections::BTreeSet<(usize, usize)>,
    /// The ground items being picked up this frame (`345`,
    /// `AgentKinds::pickups`), never picked nor sent ([`qol_guard`]).
    pickups: eden_client::qol::select_guard::Pickups,
    /// The session's world (`ui_flow::session_world`), drawn in place of a
    /// synthetic set ([`offline_set::load_session`]).
    pub session: Option<SessionWorld>,
    /// The session instance last drawn: a new one (a redirect) restarts the
    /// facings.
    session_instance: u64,
    /// The session's controlled agent as the local player: its walk, its
    /// clicks ([`SessionPlayer`]).
    session_player: SessionPlayer,
    /// The poses the last frame drew, by agent ([`Live::agent_targets`]).
    drawn_poses: eden_core::ids::IdMap<eden_client::agent_model::AgentPose>,
    /// This frame's pick targets, built at most once ([`Live::agent_targets`]).
    targets: std::cell::OnceCell<(Vec<AgentTarget>, Vec<LazyPosed>)>,
    /// This frame's agent stage times ([`api::take_agent_stages`]).
    stage_times: AgentStages,
    /// Frames to hold the queued clicks for (`offline_set::CLICK_DELAY_ENV`).
    click_delay: u32,
    /// The camera the last frame was drawn with ([`Live::shown_click_view`]).
    shown_view: Option<input::ClickView>,
    /// `offline_set::CAST_ENV`'s warmup: frames until it is issued, its duration, and
    /// the last state reported per agent.
    debug_cast: Option<DebugCast>,
    /// The explorer's Effect viewer on the set's player ([`viewer_play`]).
    viewer: viewer_play::ViewerState,
    /// The session's agents' coded names, this frame's (`SessionFrame::names`,
    /// shared).
    names: std::sync::Arc<BTreeMap<u32, WireText>>,
    /// The name plates' guild-tagged names (`SessionFrame::plates`).
    plates: BTreeMap<u32, WireText>,
    /// The ground items' types this frame
    /// (`SessionFrame::item_types`), for the drop sounds.
    item_types: BTreeMap<u32, u8>,
    /// Each drawn agent's kind, this frame's (players, and the synthetic
    /// set's tag text).
    kinds: BTreeMap<u32, AgentKind>,
    /// The hover agent.
    hover: Option<u32>,
    /// The game view's prepare's frame counter ([`hover_step`]).
    hover_counter: u32,
    /// A new target pins the hover until the pointer moves.
    hover_pin: HoverPin,
    /// The clickable name tag under the pointer, as the
    /// world UI last saw it ([`selection::set_tag_under`]), and its hover
    /// edges.
    tag_under: Option<u32>,
    tag_hover: eden_client::agent_text::TagHover,
    /// A cinematic plays ([`api::set_cinematic`]): the
    /// agent view's UI is hidden (a cinematic's start hides the UI):
    /// no overhead bar, no hover, no pick.
    cinematic: bool,
    /// (OURS): the view is detached from the character
    /// ([`api::set_detached`]): the debug camera is held on, no click, key, stick
    /// or held button orders anything, and no agent is drawn. And the parts
    /// hidden for it (a despawned agent's go back to the pool hidden).
    detached: bool,
    detached_parts: std::collections::HashSet<eden_render::PartId>,
    /// The observer camera drew the last frame ([`Live::observer_frame`]).
    observer_run: bool,
    /// The observer box's Auto tick ([`input::set_observer_auto`]).
    observer_auto_on: bool,
    /// Where the pointer is for the hover ([`input::set_pointer`]).
    pointer: HoverPointer,
    /// The camera the last frame was drawn through, for the name tags.
    camera_view: Option<PickCamera>,
    /// Where the pointer's ray met the map on the last frame over it, for
    /// the walk's click-hold steering ([`Live::pointer_frame`]).
    pointer_ground: Option<[f32; 2]>,
    /// Something is dragged onto the world: the next click is its drop
    /// ([`api::set_world_drop`]).
    world_drop: bool,
    /// The drop's ground point, until [`api::take_world_drop`].
    #[allow(
        clippy::option_option,
        reason = "no drop / a drop that met nothing / a point"
    )]
    world_drop_point: Option<Option<[f32; 2]>>,
    /// Game orders for the link ([`api::take_orders`]): `CtoS 193`.
    pub orders: Vec<ItemOrder>,
    /// Agents a left click hit since [`selection::take_agent_clicks`], each with its
    /// double flag.
    agent_clicks: Vec<(u32, bool)>,
    /// The dev settings as of the last [`input::walk_frame`] ([`Live::apply_dev`]):
    /// "Demo NPCs" off leaves the set's own agents out of the drawn frames;
    /// "Party select takes control" ([`selection::select`]).
    dev: DevSettings,
    /// Each drawn agent as the name tags typed it on the last frame
    /// ([`selection::set_agent_looks`]): the rings' colours and the bars' inputs.
    looks: BTreeMap<u32, AgentLook>,
    /// The agents a refused selection was logged for (once).
    refused: std::collections::BTreeSet<u32>,
    /// the current map as the tags read it (`None`: offline, explorable).
    look_map: Option<eden_client::agent_text::filter::MissionMap>,
    /// Every living's character bar and the bob phase.
    bars: eden_client::char_bar::CharBars,
    /// The bar and arrow images were handed to the renderer.
    marker_images: bool,
    /// The last frame the bars advanced.
    last_markers: Option<Instant>,
    /// The observer's camera agent and its `172`'s count
    /// ([`input::set_observer_follow`]).
    observer_follow: Option<(u32, u64)>,
    /// The observer's `173` marker as its camera point
    /// (`z − 100` applied) and the viewpoint's count
    /// ([`input::set_observer_marker`]).
    observer_marker: Option<([f32; 3], u64)>,
    /// The marker of [`Self::observer_marker`].
    observer_marker_id: Option<u32>,
    /// The viewpoint the viewer chose in the free camera and how long the
    /// server has not shown it, seconds ([`input::observer_pick`]).
    observer_pick: Option<(input::ObserverPick, f32)>,
    /// Observing, a stick was tilted on the last frame.
    observer_stick: bool,
    /// The session's observer flag ([`input::set_observer_follow`]): the camera is the
    /// observer's, never the follow camera on the `409` agent.
    pub observing: bool,
    /// The session's tame-content flag ([`api::set_home_territory`]): every effect
    /// draws its tame model (`EffectTable::file`).
    content_tame: bool,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("agents", &self.world.len())
            .field("layer", &self.layer.stats())
            .field("walk", &self.walk.walk_target())
            .field("ghosts", &self.ghosts.len())
            .field("selection", &self.selection)
            .finish_non_exhaustive()
    }
}

/// The view's top-down footprint (the cull grid's input,
/// `eden_client::props::effects::Footprint`) for the camera the prop clock
/// builds: `eye` to `focus`, out to the client's far plane.
fn view_footprint(
    eye: [f32; 3],
    focus: [f32; 3],
    (aspect, fov_y): (f32, f32),
) -> Option<eden_client::props::effects::Footprint> {
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let camera = eden_render::camera::camera(
        eye,
        focus,
        eden_base::run_env::MAP_GAME_UP,
        fov_y,
        aspect,
        near,
        far,
    )
    .ok()?;
    eden_client::props::effects::Footprint::new(&camera.to_col_major_array(), eye, far)
}

/// The frame's props then agents: `PropClock::animate`, then this map's
/// agents advanced by frame time and posed into `scene`.
pub fn animate(
    clock: &mut crate::map_load::clock::MapClock,
    content: &crate::map_load::content::MapContent,
    scene: &mut eden_render::Scene,
    orbit: &eden_render::controls::Orbit,
    viewport: &eden_render::controls::Viewport,
) {
    use eden_client::map_content::vis::{
        AGENT_CULL_CELLS, AGENT_LEVEL, PROP_LEVEL, prop_cull_cells,
    };
    let (aspect, fov_y) = (viewport.aspect(), viewport.fov_y_radians());
    let eye = orbit.eye();
    crate::day_lights::begin(clock, (eye, orbit.focus()), (aspect, fov_y));
    // The client's working sets this frame: the cull over the visibility pass's
    // planes for this eye (`map_view::vis::cull` ran first), masked by the
    // view's top-down footprint. The
    // horizon cull off, or the eye buried: no set, everything kept.
    let vis = clock
        .vis
        .as_ref()
        .filter(|_| !clock.vis_buried)
        .map(|(_, vis)| vis);
    let footprint = view_footprint(eye, orbit.focus(), (aspect, fov_y));
    let fog = clock
        .haze
        .map_or([0.0, 1.0, 0.0, 0.0], |(_, params)| params);
    let props_set = vis.and_then(|vis| {
        vis.working_cells(PROP_LEVEL, eye, prop_cull_cells(fog), footprint.as_ref())
    });
    let agents_set = vis.and_then(|vis| {
        let set = vis.working_cells(AGENT_LEVEL, eye, AGENT_CULL_CELLS, footprint.as_ref())?;
        Some((vis, set))
    });
    // A map prop in the props' working set: one
    // of its cells kept, or on the always list (appended to both sets); one
    // with no bin record is never culled, as the draw cull keeps it.
    let kept = |prop: usize| {
        let (Some(vis), Some(set)) = (vis, props_set.as_ref()) else {
            return true;
        };
        content.props.prop_bin(prop).is_none_or(|bin| {
            bin.always
                || vis
                    .prop_cells(bin.position, bin.radius)
                    .is_some_and(|cells| set.holds(cells))
        })
    };
    // The weather's wind for the props' cloth this frame
    // (ticked in `aim_map` before this); none while it shows nothing. The
    // agents read the same force back through `wind_force` below.
    clock.props.set_shared_wind(clock.weather.wind());
    clock
        .props
        .set_map_weather_hidden(clock.weather.hides_map_own());
    clock
        .props
        .animate(scene, (eye, orbit.focus()), (aspect, fov_y), &kept);
    // No prop occludes for a cinematic's camera. Nor
    // with the occluder fade switched off (the explorer, or the list's "prop
    // fade" row); the fades still step, so a prop faded before the switch
    // comes back to opaque.
    clock
        .props
        .set_cinematic(clock.cinematic || !clock.occluder_fade);
    // The client's occluder fade on the drawn segment.
    clock
        .props
        .occlude(scene, &content.props, (orbit.eye(), orbit.focus()), &kept);
    // The scattered foliage's own copy.
    clock.props.occlude_foliage(
        scene,
        &content.foliage,
        (orbit.eye(), orbit.focus()),
        (aspect, fov_y),
    );
    clock.props.set_dim(clock.day.dim());
    let mod2x = content.lighting.mod2x;
    clock
        .props
        .feed_effects(scene, eye, mod2x, clock.lights.shown());
    clock.props.show_fires(scene, content, clock.lights.shown());
    // The props' geoset LODs, with maximum
    // detail off; on, a reduced one goes back to LOD 0.
    let lod_rule = |distance_sq, size| {
        eden_client::map_content::detail::model_lod_for(false, distance_sq, size)
    };
    let rule: Option<&dyn Fn(f32, (f32, f32)) -> u8> =
        (!eden_client::map_content::detail::max_detail()).then_some(&lod_rule);
    scene.select_lods(eye, rule);
    eden_ui::game::work::part("props");
    if let Some(inner) = content.agents.inner.as_ref() {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a validated viewport's whole-pixel size"
        )]
        let window = [viewport.width_px() as u32, viewport.height_px() as u32];
        let view = ClickView {
            camera: PickCamera {
                eye: orbit.eye(),
                target: orbit.focus(),
                up: orbit.basis().up(),
                fov_y_radians: fov_y,
                aspect,
                far: eden_render::camera::CLIENT_Z_FAR,
            },
            window,
        };
        {
            let mut live = inner.live.borrow_mut();
            live.dim = clock.day.dim();
            live.glow_mod2x = clock.lights.shown().map(|_| mod2x);
        }
        inner.animate(
            scene,
            &view,
            mod2x,
            (
                clock.props.wind_force(),
                agents_set.as_ref().map(|(vis, set)| (*vis, set)),
            ),
        );
    }
    fires::finish_lights(&mut clock.lights, scene, content);
    eden_ui::game::work::part("agents");
}

/// The headless shot's clocks, held at `seconds`: the props', the water's,
/// and the agents'.
pub fn hold(
    clock: &mut crate::map_load::clock::MapClock,
    content: &crate::map_load::content::MapContent,
    seconds: f32,
) {
    clock.props.hold_at(seconds);
    clock.water_hold = Some(seconds);
    if let Some(inner) = content.agents.inner.as_ref() {
        inner.live.borrow_mut().hold = Some(seconds);
    }
}

/// Agent `id` posed for the model fallback: the pose it was drawn with, else
/// this frame's. `LazyPosed` calls this only for an agent the ray touches.
fn posed_model(
    world: &AgentScene,
    drawn: &eden_core::ids::IdMap<eden_client::agent_model::AgentPose>,
    id: u32,
) -> Option<PosedModel> {
    let (_, index) = world.placement(id)?;
    let model = world.model(index)?;
    match drawn.get(&id) {
        Some(pose) => Some(PosedModel::new(model, pose)),
        None => world.pose(id).map(|pose| PosedModel::new(model, &pose)),
    }
}

impl Inner {
    /// One frame: advance the world, apply the clicks, sync the drawn set,
    /// pose everything.
    fn animate(
        &self,
        scene: &mut eden_render::Scene,
        view: &ClickView,
        mod2x: bool,
        (wind, vis): (
            [f32; 3],
            Option<(
                &eden_client::map_content::vis::MapVis,
                &eden_client::map_content::vis::WorkingCells,
            )>,
        ),
    ) {
        let mut live = self.live.borrow_mut();
        live.camera_view = Some(view.camera);
        live.world.set_wind(wind);
        // The window's `walk_frame` already stepped the world this frame
        // (before the camera, as the client); a shot did not.
        if live.prepared.is_none() {
            let began = Instant::now();
            let dt = live.frame_dt();
            self.simulate(&mut live, dt);
            live.stage_times.advance = live.stage_times.advance.saturating_add(began.elapsed());
        }
        let before = live.stage_times;
        if let Err(error) = live.step(self, scene, view, (mod2x, vis)) {
            eden_base::report(&format_args!("agents: an upload failed: {error}"));
        }
        live.report_slow_step(before);
        if !live.reported {
            live.reported = true;
            live.report();
        }
    }

    /// The agent view's advance's half of the frame for this map: [`Live::simulate`] on
    /// its ground (the pick's planes, else the terrain).
    fn simulate(&self, live: &mut Live, dt: f32) {
        let ground = eden_base::ground::Ground::of(&self.terrain);
        let height = |p: MapPoint| ground.position((p.x, p.y)).map(|[_, _, z]| z);
        live.simulate(dt, self.pick.as_deref(), &height);
    }
}

/// Whether `EDEN_FRAME_TIMING=1` (the slow-frame mode, `frame_timing`) asks
/// for the agent view's own timing lines: a click's pick and frame, a slow
/// agent frame.
fn timing_reports() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os(eden_base::frame_timing::FRAME_TIMING_ENV).is_some_and(|v| v == "1")
    })
}

/// `EDEN_FRAME_TIMING=1`: one new model's frame-thread cost, its load by
/// phase (`AgentModel::load_phases`) and its upload.
fn report_model_load(model: Option<&AgentModel>, index: usize, upload: std::time::Duration) {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let Some(p) = model.map(AgentModel::load_phases) else {
        return;
    };
    eden_base::report(&format_args!(
        "agent model {index}: load {:.1} ms (skeleton {:.1}, geometry {:.1}, textures {:.1}, \
         atlases {:.1} [blit {:.1}, sources {}/{} decoded], additional {:.1}), upload {:.1} ms",
        ms(p.total),
        ms(p.skeleton),
        ms(p.geometry),
        ms(p.textures),
        ms(p.atlases),
        ms(p.blit),
        p.sources.saturating_sub(p.source_hits),
        p.sources,
        ms(p.additional),
        ms(upload),
    ));
}

/// `EDEN_FRAME_TIMING=1`: an agent frame over this is reported on its own,
/// with its split (a headless shot's frames have no window frame to report).
const SLOW_AGENT_FRAME: std::time::Duration = std::time::Duration::from_millis(4);

impl Live {
    /// [`api::set_detached`] on the view's state.
    pub fn set_detached(&mut self, on: bool) {
        if self.detached == on {
            return;
        }
        if on {
            self.cancel_action();
            self.clicks.clear();
            self.hover = None;
            self.tag_under = None;
        }
        self.keys.set_debug_camera(on);
        self.detached = on;
    }

    /// Cancel action (Escape on "Cancel
    /// Action"; [`eden_client::keybinds::GameKey::CancelAction`], which turned autorun off): the
    /// session's player sends `CtoS 40 OrderCancel`
    /// (any further condition on the player is not modelled) and stops (`CtoS
    /// 71`). The synthetic set has no server: nothing.
    fn cancel_action(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if self.session_player.agent.is_none() {
            return;
        }
        tracing::info!("cancel action: CtoS 40 queued");
        self.orders.push(ItemOrder::Game(GameOrder::OrderCancel));
        SessionPlayer::order_stop(session);
        // As the client on removing control: the walk sends nothing (the held
        // left button's steering included) until a button press or a walk key.
        self.walker_mut().drop_own_control();
        self.pointer_ground = None;
    }

    /// [`input::walks`]: a local player (the walk itself is suspended by
    /// [`GameKeys`] while the debug camera is on), or observing: the match
    /// never creates the observer's own agent, and its keys fly the camera.
    pub fn holds_keyboard(&self) -> bool {
        self.observing || self.has_player()
    }

    /// Whether there is a local player.
    pub fn has_player(&self) -> bool {
        self.player_id().is_some()
    }

    /// The local player: the synthetic set's, else the session's controlled
    /// agent once it is in the world ([`SessionPlayer`]).
    pub fn player_id(&self) -> Option<u32> {
        match self.synthetic.as_ref() {
            Some(set) => set.local_player().map(|p| p.0),
            None => self.session.as_ref().and(self.session_player.agent),
        }
    }

    /// The selection's frame against what is drawn now ([`Selection::frame`]).
    fn selection_frame(&mut self, dt: f32) {
        self.unselectable_look();
        let world = &self.world;
        self.selection.frame(dt, |id| world.placement(id).is_some());
    }

    /// A selected gadget whose `277` state turned unselectable
    /// loses its selected look, and only that ([`Selection::unshown`],
    /// marking a gadget unselectable); it could not have been selected
    /// in that state. The class word plays no part (the client never changes it
    /// on a live gadget).
    fn unselectable_look(&mut self) {
        if let Some(agent) = self.selection.agent
            && !eden_client::qol::select_guard::gadget_selectable(self.gadget_state(agent).state)
        {
            self.selection.unshown = true;
        }
    }

    /// The ghost drawn agent `id` is, if it is one.
    fn ghost_of(&self, id: u32) -> Option<&Ghost> {
        if id >= LINK_ID_BASE {
            return None;
        }
        self.ghosts.get(GhostId(id.checked_sub(GHOST_ID_BASE)?))
    }

    /// The drawn agents' linked items as frames of their own: each the
    /// item's model file at its agent's position (for the sync; it is posed
    /// under its link frame, [`Live::pose_frame`]).
    fn link_frames(&self, frames: &[AgentFrame]) -> Vec<AgentFrame> {
        self.links
            .iter()
            .filter_map(|&(agent, link, model_file_id, _)| {
                let parent = frames.iter().find(|f| f.agent_id == agent)?;
                Some(AgentFrame {
                    agent_id: link_agent_id(agent, link)?,
                    kind: AgentKind::Npc { model_file_id },
                    placement: Placement {
                        position: parent.placement.position,
                        facing: GHOST_FACING,
                        scale: 1.0,
                    },
                    state: None,
                    wield: eden_client::agent_model::sequences::DEFAULT_WIELD,
                    cape: None,
                })
            })
            .collect()
    }

    fn ghost_frames(&self) -> Vec<AgentFrame> {
        self.ghosts
            .iter()
            .map(|(id, ghost)| AgentFrame {
                agent_id: ghost_agent_id(id),
                kind: AgentKind::Npc {
                    model_file_id: ghost.model_file_id,
                },
                placement: Placement {
                    position: ghost.position,
                    // A turned ghost (a dancer) faces so.
                    facing: ghost.turned().unwrap_or(GHOST_FACING),
                    scale: 1.0,
                },
                state: None,
                wield: eden_client::agent_model::sequences::DEFAULT_WIELD,
                cape: None,
            })
            .collect()
    }

    fn report(&self) {
        let stats = self.layer.stats();
        eden_base::report(&format_args!(
            "agents: {} drawn, from {} models",
            stats.agents, stats.models
        ));
        if let Some(dx9s) = self.dx9s.as_ref() {
            eden_base::report(&format_args!("{}", dx9s.line_of("agent parts", true)));
            // The parts whose translated passes read an animated grTexTrans.
            let mut animated = 0_usize;
            for (id, index) in self.world.agents() {
                let Some(model) = self.world.model(index) else {
                    continue;
                };
                let tick = self
                    .world
                    .pose_tick(id)
                    .unwrap_or(eden_client::part_stages::NO_SEQUENCE_TICK);
                let parts = (0..self.layer.parts_of(id).len())
                    .filter(|&i| {
                        model
                            .part_dx9s_tex_trans(i, 0, tick)
                            .iter()
                            .any(Option::is_some)
                    })
                    .count();
                animated = animated.saturating_add(parts);
            }
            eden_base::report(&format_args!(
                "dx9s: {animated} agent parts read an animated grTexTrans"
            ));
        }
        if let Some(stages) = self.stages.as_ref().filter(|s| !s.uv.is_empty()) {
            eden_base::report(&format_args!("agents: {}", stages.uv.line()));
        }
        for (id, model) in self.world.agents() {
            let (Some(pose), Some(anim)) = (self.world.pose(id), self.world.animator(id)) else {
                continue;
            };
            // The model deformers held (transform, tick, weight).
            let deformers: Vec<(usize, i32, f32)> = anim
                .deformers()
                .entries()
                .iter()
                .map(|e| (e.transform, e.play.tick(), e.weight))
                .collect();
            eden_base::report(&format_args!(
                "  agent {id}: model {model}, state {:?} sequence {:?} (id {:#x?}), box {:?}, deformers {deformers:?}",
                anim.state(),
                anim.sequence(),
                self.world.sequence_id(id),
                pose.bounds,
            ));
        }
    }
}

/// The model effects whose techniques are asked for with the model
/// ([`warm_part_effects`]): the hover alone and the damage flash alone, as
/// [`Live::effect_frame`] keys them.
const WARMED_EFFECTS: [[u8; 2]; 2] = [[EFFECT_HOVER, 0], [0, EFFECT_DAMAGE]];

/// Binary model effects' replacement techniques, by `.amat` file id.
type EffectPasses = BTreeMap<u32, Option<std::sync::Arc<[eden_client::dx9s_material::Dx9sPass]>>>;

/// (OURS: when Eden builds a pipeline is not the client's
/// matter): agent model `index`'s part `i` (template part `id`) has the
/// replacement techniques of [`WARMED_EFFECTS`] translated and their
/// pipelines started on workers, as [`Live::restage_binary_effect`] would
/// set them on a hover or a hit. The template draws on as it is.
fn warm_part_effects(
    (dx9s, passes): (
        &mut eden_mapdraw::dx9s_map::scene::Dx9sMapper,
        &mut EffectPasses,
    ),
    (loader, effects): (&AgentLoader, &ModelEffects),
    scene: &eden_render::Scene,
    (model, index, i, id): (&AgentModel, usize, usize, eden_render::PartId),
    (uploaded, cubes, atlases): UploadedTextures<'_>,
) {
    let Some(technique) = model.part_dx9s(i) else {
        return;
    };
    // A blob part keeps its own passes under an effect (its glow is a
    // stage-path pass).
    let Some(amat) = technique.amat_file else {
        return;
    };
    let blit = |slot: u8| composited_atlas(atlases, index, slot);
    let (global, tick) = AT_LOAD;
    for ids in WARMED_EFFECTS {
        let Some(record) = effects.binary(effect_key(&ids), amat) else {
            continue;
        };
        let Some(effect) = passes
            .entry(record.amat)
            .or_insert_with(|| loader.load_effect_passes(record.amat))
            .clone()
        else {
            continue;
        };
        let replaced = technique.replaced(effect, &record.layers, &|n| effects.named(n));
        let constant = |name: &str| {
            record
                .constants
                .iter()
                .find(|(n, _)| n == name)
                .map(|&(_, value)| value)
                .or_else(|| model.part_constant(i, name, global, tick))
        };
        dx9s.warm_agent_technique(
            scene,
            id,
            (model, i, &replaced),
            (uploaded, cubes, &blit),
            &constant,
        );
    }
}

/// What recolours an agent's blit texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AgentPaint {
    /// A gadget's colour id (blit 2, else blit 1,
    /// the colour-id shift); `0` reverts.
    Colour(u32),
    /// A ground item's dye (blit 1, the item colour shift, over the whole
    /// texture); an identity dye is none.
    Item(ItemDye),
    /// A linked item's dye: as [`Self::Item`]'s, but inside its model's dye
    /// mask alone (`AgentModel::dye_mask`), as a composite is dyed.
    Held(ItemDye),
    /// A gadget's `276` on a guild party (the gadget's team
    /// with the party tabard): blit 2 takes the guild's emblem; with no blit-2
    /// texture, the colour. The cape is [`Live::paint_tabards`]' `key`.
    Tabard { colour: u32, key: u32 },
}

/// What a recoloured copy is made of: the texture's file, the dye mask's
/// where the paint stays inside one, and the paint.
type CopyKey = (u32, Option<u32>, AgentPaint);

impl AgentPaint {
    /// The copy of `texture` it makes on a model with the dye mask `mask`.
    /// Two models may share a texture and not the mask.
    fn copy_key(self, texture: u32, mask: Option<u32>) -> CopyKey {
        let mask = mask.filter(|_| matches!(self, Self::Held(_)));
        (texture, mask, self)
    }

    /// Whether it recolours nothing (the model's own texture).
    fn is_none(self) -> bool {
        match self {
            Self::Colour(colour) => colour == 0,
            Self::Item(dye) | Self::Held(dye) => dye.is_identity(),
            Self::Tabard { .. } => false,
        }
    }

    /// The blit slots it takes the texture from, in order.
    const fn blits(self) -> &'static [u8] {
        match self {
            Self::Colour(_) => &[2, 1],
            Self::Item(_) | Self::Held(_) => &[1],
            Self::Tabard { .. } => &[2],
        }
    }
}

/// The dyes of this frame's ground items (a non-composite one's
/// model blit 1; a composite piece is dyed by the compositor) and linked
/// items (`links`, by their drawn ids).
fn item_paints(
    frames: &[AgentFrame],
    links: &[(u32, usize, u32, ItemDye)],
) -> Vec<(u32, AgentPaint)> {
    let ground = frames.iter().filter_map(|frame| match &frame.kind {
        AgentKind::GroundItem(item)
            if item.flags & eden_client::agent_model::dress::ITEM_FLAG_COMPOSITE == 0 =>
        {
            Some((frame.agent_id, AgentPaint::Item(item.dye())))
        }
        _ => None,
    });
    let linked = links.iter().filter_map(|&(agent, link, _, dye)| {
        Some((link_agent_id(agent, link)?, AgentPaint::Held(dye)))
    });
    ground.chain(linked).collect()
}

/// One painted agent ([`Live::paint_agents`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AgentPainted {
    /// The paint applied.
    paint: AgentPaint,
    /// The agent's model index, for the revert after it left the world.
    model: usize,
    /// The blit slot recoloured and its copy; `None` when the model names
    /// neither blit 2 nor 1 (nothing to recolour).
    copy: Option<(u8, eden_render::AtlasId)>,
}

/// Agent `agent`'s texture in blit slot `slot`: its recoloured
/// copy (a gadget's colour, an item's dye: the instance's own blit
/// texture), else its model `index`'s composite atlas.
fn agent_blit(
    painted: &BTreeMap<u32, AgentPainted>,
    atlases: &BTreeMap<(usize, usize), eden_render::AtlasId>,
    (agent, index): (u32, usize),
    slot: u8,
) -> Option<eden_render::AtlasId> {
    painted
        .get(&agent)
        .and_then(|painted| painted.copy)
        .filter(|&(blit, _)| blit == slot)
        .map(|(_, atlas)| atlas)
        .or_else(|| composited_atlas(atlases, index, slot))
}

/// What a streak lays from ([`Live::advance_streaks`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreakOn {
    /// A projectile's streak before its ghost is posed: created on the
    /// ghost's streak points on its first posed frame, then [`Self::Ghost`].
    Launch(GhostId),
    /// A flying projectile's ghost.
    Ghost(GhostId),
    /// A drawn agent: a swinging weapon (a linked item) or an unarmed body.
    Agent(u32),
    /// Its model is gone: it only fades.
    Gone,
}

/// A streak's fallback edge (a streak without the streak points): point 0, the
/// model's origin, `±5` in `z`.
fn fallback_edge(
    frame: &eden_client::agent_model::projectile::Frame,
) -> eden_client::agent_model::streak::Edge {
    let origin = [frame[0][3], frame[1][3], frame[2][3]];
    eden_client::agent_model::streak::edge_from_points(&[], origin)
}

/// One streak's triangles as a particle batch: the streak's
/// material, one layer of its class's texture (white for a solid class,
/// its colour in the vertices) modulated by the vertex colour, blended
/// `SRCALPHA / INVSRCALPHA`, alpha test `>= 1`, no depth write.
fn streak_batch(
    stages: &eden_mapdraw::stage_map::StageMapper,
    streak: &eden_client::agent_model::streak::Streak,
    texture: Option<eden_render::AtlasId>,
) -> Option<eden_render::scene::particles::ParticleBatch> {
    /// The alpha test: `GEQUAL 1`.
    const ALPHA_REF: u8 = 1;
    let class = streak.class();
    // The recoloured texture under its own file id; a solid class (or one
    // that would not load) samples white.
    let uploaded: BTreeMap<u32, eden_render::AtlasId> = texture
        .map(|atlas| (class.texture, atlas))
        .into_iter()
        .collect();
    let texture = texture.map(|_| class.texture);
    let [r, g, b] = eden_client::agent_model::streak::class_colour(class);
    let triangles = streak
        .triangles()
        .map(|v| eden_render::scene::particles::ParticleVertex {
            position: v.position,
            colour: [r, g, b, v.alpha],
            uv: v.uv,
        });
    modulate_batch(
        stages,
        (texture, &uploaded),
        true,
        Some(eden_render::AlphaTest {
            greater_equal: true,
            reference: f32::from(ALPHA_REF) / 255.0,
        }),
        triangles,
    )
}

/// A ghost's agent id.
const fn ghost_agent_id(ghost: GhostId) -> u32 {
    GHOST_ID_BASE | (ghost.0 & GHOST_ID_MASK)
}

/// The linked items of the drawn `frames` (`AgentKinds::links`), `(agent,
/// link, model file)`, under each agent's status word
/// (`weapon_skin::skinned`). A
/// `hidden` agent's items from equip slots 0 and 1 are not drawn.
fn drawn_links(
    frames: &[AgentFrame],
    kinds: &eden_client::agent_model::AgentKinds,
    status: &dyn Fn(u32) -> u32,
    hidden: &std::collections::BTreeSet<u32>,
) -> Vec<(u32, usize, u32, ItemDye)> {
    use eden_client::agent_model::weapon_skin::skinned;
    frames
        .iter()
        .flat_map(|frame| {
            let agent = frame.agent_id;
            let unarmed = hidden.contains(&agent);
            skinned(kinds.links(agent), status(agent))
                .into_iter()
                .enumerate()
                .filter_map(move |(link, item)| {
                    let item = item?;
                    (!(unarmed && WIELD_SLOTS.contains(&item.slot))).then_some((
                        agent,
                        link,
                        item.file_id,
                        item.dye,
                    ))
                })
        })
        .collect()
}

/// The slots that hiding weapons empties: equip slot 0 (the weapon) and 1 (the
/// off-hand), the wielded ones (an unequip, then a wield).
const WIELD_SLOTS: [usize; 2] = [0, 1];

#[cfg(test)]
mod agentfx_tests;
#[cfg(test)]
mod effect_revert_tests;

impl Live {
    /// Each frame, the statement-44 agents drawn
    /// empty-handed (slots 0 and 1 unequipped: the wield and weapon sound of no
    /// weapon), then the statement-37 fades step by `dt`.
    fn unarm_and_fade(&mut self, frames: &mut [AgentFrame], dt: f32) {
        use eden_client::agent_model::wield::{DAMAGE_TYPE_DEFAULT, weapon_sound, wield_of};
        for frame in frames.iter_mut() {
            if self.weapons_hidden.contains(&frame.agent_id) {
                frame.wield = wield_of(None, None);
                self.weapon_sounds
                    .insert(frame.agent_id, weapon_sound(None, DAMAGE_TYPE_DEFAULT));
            }
        }
        for fade in self.fades.values_mut() {
            fade.advance(dt);
        }
    }
}

/// Each agent of `snapshot` on a prop plane, with that plane (its
/// `MapPoint`'s).
fn planes_of(snapshot: &eden_client::world::WorldSnapshot) -> BTreeMap<u32, u32> {
    snapshot
        .agents
        .iter()
        .filter(|row| row.point.plane != 0)
        .map(|row| (row.id.0, row.point.plane))
        .collect()
}

/// Every agent of `snapshot`'s agent table, drawn or not, each at its point.
fn table_of(
    snapshot: &eden_client::world::WorldSnapshot,
    kinds: &eden_client::agent_model::AgentKinds,
) -> Vec<eden_base::world_types::TableAgent> {
    snapshot
        .agents
        .iter()
        .map(|row| eden_base::world_types::TableAgent {
            id: row.id.0,
            position: [row.point.x, row.point.y],
            player: matches!(kinds.for_row(row), Some(AgentKind::Player { .. })),
        })
        .collect()
}

/// The gadgets of `snapshot`, each with its last
/// `277` state word (`AgentKinds::gadget_state`) and its class word
/// (`AgentKinds::gadget_class_word` of the row's model id, the untagged class).
fn drawn_gadgets(
    snapshot: &eden_client::world::WorldSnapshot,
    kinds: &eden_client::agent_model::AgentKinds,
) -> Vec<(u32, eden_client::qol::select_guard::GadgetWords)> {
    snapshot
        .agents
        .iter()
        .filter(|row| matches!(row.kind, eden_client::world::AgentKind::Gadget(_)))
        .map(|row| {
            let words = eden_client::qol::select_guard::GadgetWords {
                state: kinds.gadget_state(row.id.0),
                class: kinds.gadget_class_word(row.model_id),
            };
            (row.id.0, words)
        })
        .collect()
}

/// Agent `agent`'s link `link`'s drawn id; `None` past the range.
fn link_agent_id(agent: u32, link: usize) -> Option<u32> {
    let index = agent
        .checked_mul(u32::try_from(LINK_COUNT).ok()?)?
        .checked_add(u32::try_from(link).ok()?)?;
    (index < LINK_ID_BASE.wrapping_neg()).then_some(LINK_ID_BASE | index)
}

fn link_of(id: u32) -> Option<(u32, usize)> {
    let index = id.checked_sub(LINK_ID_BASE)?;
    let count = u32::try_from(LINK_COUNT).ok()?;
    Some((
        index.checked_div(count)?,
        usize::try_from(index.checked_rem(count)?).ok()?,
    ))
}

pub mod api;
pub mod effects;
pub mod input;
pub mod offline_set;
pub mod selection;

// The offline set's `EDEN_*` parsers and previews,
// and Eden's dev settings.
// The casting / effect methods of Live.
use eden_figures::doll_draw::AT_LOAD;

use eden_figures::doll_draw::PoseJob;

use eden_figures::doll_draw::UploadedTextures;

use eden_figures::doll_draw::agent_part;

use eden_figures::doll_draw::apply_part_programs;

use eden_figures::doll_draw::apply_part_state;

#[cfg(test)]
pub(crate) use eden_figures::doll_draw::DollUploads;
use eden_figures::doll_draw::composited_atlas;

pub use eden_figures::doll_draw::aura_link;
pub use eden_figures::doll_draw::load_doll_model_parts;

pub use eden_figures::doll_draw::siblings;
mod live_effects;
// The walk / follow-camera methods of Live.
mod live_follow;
// The GPU feed / upload methods of Live.
mod live_upload;
// The scene sync / paint methods of Live.
mod live_draw;
// The posing methods of Live.
mod live_pose;
// The selection methods of Live.
mod live_select;
// The step / simulate methods of Live.
mod live_step;
// The wading / footstep / footprint methods of Live.
mod live_ground;
// The click / pointer / hover methods of Live.
mod live_pointer;
// The effect restaging methods of Live.
mod live_restage;
// The target / tag / ring methods of Live.
mod dev_settings;
mod live_targets;
pub use dev_settings::DevSettings;
mod agent_shadows;
mod env_sets;
pub use agent_shadows::apply_shadow_quality;
mod avatar_demo;
mod effect_queue;
mod emote_fx;
mod fires;
mod glows;
mod npc_bang;
mod pose_cull;
pub mod viewer_play;
use effect_queue::Waiting;
mod hover;
mod overlays;
mod view_qol;
pub use hover::{HoverPin, hover_step};
pub mod hud;
mod model_loads;
mod mouse_walk;
use mouse_walk::MouseWalk;
// The `/transmo`, a name tag's own hover.
mod qol_hover;
use qol_hover::tag_hover_step;
mod qol_transmo;
pub use qol_transmo::transmo as qol_transmo;
// No pick, hover or `CtoS 193` of an unselectable agent.
mod qol_guard;
mod session_player;
use session_player::SessionPlayer;
mod triage;

#[cfg(test)]
mod look_tests;

#[cfg(test)]
mod mouse_walk_tests;

#[cfg(test)]
mod follow_tests;

#[cfg(test)]
mod free_cam_tests;
#[cfg(test)]
mod observer_free_tests;

#[cfg(test)]
mod click_tests;

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact sums of exact binary fractions")]
mod tests;

#[cfg(test)]
mod cast_pick_tests;
