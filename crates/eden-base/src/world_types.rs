//! Plain data the windows, the drawn agents, the maps and the session hand
//! each other. It uses other crates only, so that any of them can become a
//! crate of its own above it.

use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::PregameCharacters;
use eden_client::agent_model::AgentKind;
use eden_client::agent_text::filter::{CharType, MissionMap};
use eden_client::pick::PickCamera;
use eden_client::qol::toast::{ChatBody, Instance, ToastPrefs, Trigger};
use eden_client::ui_strings::WireText;

/// **OURS**: the instance type for the name filters. Eden has no
/// instance type yet (a map is a file id), so the viewer's world counts as
/// explorable — the masks' explorable rows, and no outpost player colours.
pub const VIEWER_MAP: MissionMap = MissionMap::Explorable;

/// One drawn agent as the name tags see it (`crate::agent_view::selection::tag_view`).
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the agent's independent flags"
)]
pub struct TagAgent {
    /// The agent.
    pub id: u32,
    /// Where it is drawn (the agent's position), game space.
    pub position: [f32; 3],
    /// Its facing, for the targeting actions' origin.
    pub facing: [f32; 2],
    /// The agent's height: scale × the bound-1 cylinder's `top − bottom` (0
    /// without a model), for the floaters' anchors.
    pub height: f32,
    /// The hover agent (name flag `0x10`).
    pub hovered: bool,
    /// The selection (`0x80`: Eden's selection is the client's manual one,
    /// which is the evaluated target while there is no auto target).
    pub selected: bool,
    /// A player.
    pub player: bool,
    /// Its coded name (the session's records); `None`: see `kind`.
    pub name: Option<WireText>,
    /// The name plate's, when it differs: a guild member's with the tag
    /// (the character's coded name); only the plate shows it.
    pub plate: Option<WireText>,
    /// A synthetic agent's kind, named by `synthetic_name` (OURS).
    pub kind: Option<AgentKind>,
    /// A gadget's selectable bits pass (`select_guard::gadget_pickable`:
    /// its `277` state and its class word); true for any other agent.
    pub pickable: bool,
}

/// The name tags' input for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TagView {
    /// The camera the frame is drawn through.
    pub camera: PickCamera,
    /// The viewpoint position: the controlled agent's drawn
    /// position, set by its own advance; `None` without one.
    pub viewpoint: Option<[f32; 3]>,
    /// The path plane that agent stands on (0: the terrain, else a bridge or stairs).
    pub viewpoint_plane: u32,
    /// The offline set's local player (the session's is `409`'s, the party
    /// feed's); `None` without one.
    pub own: Option<u32>,
    /// The drawn agents, ghosts excluded.
    pub agents: Vec<TagAgent>,
    /// Every agent of the session's table, drawn or not (the agent enumeration;
    /// the observer mission map's dots); empty offline, where every agent is
    /// drawn.
    pub table: Vec<TableAgent>,
}

/// What GWToolbox's timers read of the session each frame
/// (`crate::ui_flow::session_world::SessionWorld::timer_clock`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimerClock {
    /// Which instance (the session world's counter, one per map entered).
    pub instance: u64,
    /// `GW::Map::GetInstanceTime()`: the drawn copies' clock, ms, once `31
    /// Connect` seeded it.
    pub instance_ms: Option<u32>,
    /// The ping times: (current, average) ms.
    pub ping: (u32, u32),
    /// `GetFoesKilled`, `GetFoesToKill` (`252`).
    pub vanquish: (u32, u32),
    /// `405 LoadMap`'s map file and spawn point
    /// (GWToolbox's `InstanceLoadFile`).
    pub load: Option<(u32, [f32; 2])>,
}

/// One agent of the session's agent table ([`TagView::table`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableAgent {
    /// The agent.
    pub id: u32,
    /// The agent's position: its point on the game plane.
    pub position: [f32; 2],
    /// A player's character.
    pub player: bool,
}

/// What the name tags read of the session besides the drawn agents
/// (`WorldUi::set_name_context`); the default is the offline set's: no
/// records, the explorable masks.
#[derive(Clone, Debug, Default)]
pub struct NameContext {
    /// The instance type: the instance's type; `None`: [`VIEWER_MAP`].
    pub map: Option<MissionMap>,
    /// The drawn agents' records (team token, tagged model id, class
    /// flags): the relation read's inputs.
    /// Shared with `hud_frame` (`map_view::world_draw`),
    /// never written after it is built.
    pub identities: std::rc::Rc<BTreeMap<u32, Identity>>,
    /// The controlled agent's record, drawn or not: the player's team token.
    pub own: Option<Identity>,
    /// Every session agent's coded name, drawn or not (the party window's
    /// rows).
    /// The session frame's shared map.
    pub names: std::sync::Arc<BTreeMap<u32, WireText>>,
}

/// Where the pointer is for the hover pick (the game view's prepare).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoverPointer {
    /// Over the map at this window pixel; `buttons`: a mouse button is held
    /// (the hover then does not change).
    Over {
        /// The pixel.
        pixel: [u32; 2],
        /// A button is down.
        buttons: bool,
    },
    /// Over a game frame, an egui panel or off the window: the hover stays
    /// (Assumed: the pick runs only for the game frame). A hidden cursor (a
    /// mouse look) clears the client's pick, but a button is then held, so the
    /// hover stays there too.
    #[default]
    Elsewhere,
}

/// One fired `FlagHero` hotkey, with the player's place and
/// the selection's, for `crate::maps_hud::MapsHud::flag_hotkey`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlagHotkey {
    /// 0 all, else the hero (1-based).
    pub hero: u32,
    /// Degrees.
    pub degree: f32,
    /// Units.
    pub distance: f32,
    /// The controlled agent's `x, y`.
    pub player: [f32; 2],
    /// Its facing, radians.
    pub facing: f32,
    /// The selected living agent's `x, y`, when it is not the player.
    pub target: Option<[f32; 2]>,
}

/// One drawn agent as the pick-type test and the consider colour read it
/// (`WorldUi::agent_types`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent agent flags GWToolbox reads, not a mode"
)]
pub struct AgentType {
    /// the pick-type test's inputs (`name_tags::char_type`).
    pub ty: CharType,
    /// Its player's party size (an outpost's consider colour).
    pub party_size: u32,
    /// The consider colour, `0xAARRGGBB`.
    pub consider: u32,
    /// Its team's colour, on a map that has teams
    /// ([`eden_client::agent_text::filter::team_dot_colour`]).
    pub team: Option<u32>,
    /// The name flag word (`name_tags::typed_name_word`).
    pub word: u32,
    /// The character's health: the health fraction (1 without a record).
    pub health: f32,
    /// A living character (not a gadget or an item).
    pub living: bool,
    /// A ground item's or gadget's type word: its pick-type test is the item's
    /// / the gadget's ([`eden_client::target_cycle::object_test`]), not
    /// [`eden_client::agent_text::filter::char_test_type`].
    pub object: Option<u32>,
    /// GWToolbox's Agent Appearance identifier
    /// (`RefreshMatches`, per type: `WorldUi::appearance_identifier`).
    pub identifier: u32,
    /// GWToolbox's `GetAgentProfession`: the agent's primary (`183` /
    /// `166`), else its NPC class's (`86`); 0 = none.
    pub profession: u8,
    /// The boss glow (GWCA `GetHasBossGlow`): the agent is in the glow set
    /// (`WorldUi::boss_kill_pass`).
    pub boss: bool,
    /// It wields a weapon (`WorldUi::set_armed`).
    pub weapon: bool,
    /// In combat (the character's alert set's 4 s,
    /// `WorldUi::note_alerts`).
    pub combat: bool,
    /// Its coded name as an Agent Appearance
    /// rule compares it (`WireText::enc_name_hash`; 0: no name), set by the
    /// name tags for a drawn agent.
    pub enc_name: u64,
}

/// One agent as the HUD reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The type-tagged model id (`32`'s field 1).
    pub model_id: u32,
    /// The agent type.
    pub kind: eden_client::world::AgentKind,
    /// The team token.
    pub team_token: u32,
    /// Its NPC class's flags (`86`); 0 for a player or an unknown class.
    pub class_flags: u32,
    /// Its NPC class's primary profession (`86`); 0 for a player or an unknown
    /// class.
    pub primary: u8,
}

/// A guild as the Info window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoGuild {
    /// The guild index.
    pub index: u16,
    /// The record's coded name and tag.
    pub name: Vec<u16>,
    pub tag: Vec<u16>,
    /// Faction and the faction points.
    pub faction: u32,
    pub points: u32,
}

/// What GWToolbox's Info window reads of one agent that the
/// session's world holds (each `None` when unknown).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InfoAgentFacts {
    /// The shown copy's velocity now, units per second.
    pub velocity: Option<[f32; 2]>,
    /// Its point's path plane (`MapPoint::plane`).
    pub plane: Option<u32>,
    /// Its NPC class record (`86`'s model file and flags, `87`'s first piece).
    pub npc: Option<eden_client::qol::transmo::ClassRecord>,
    /// Its guild.
    pub guild: Option<InfoGuild>,
    /// A player's sex by its appearance (the title's coded name), else 0.
    pub sex: u32,
    /// Its NPC class's `86` words and coded class name.
    pub class: Option<(ClassWords, Option<eden_client::ui_strings::WireText>)>,
    /// The drawn model's pick cylinder under the agent's
    /// scale (the model's bounding cylinder): radius, height.
    pub bounds: Option<[f32; 2]>,
    /// The drawn pose: the state (`CharAnimation`), the
    /// playing sequence's id (`None` at rest), its speed scale and its length
    /// in seconds at the authored speed (`None` at rest).
    pub animation: Option<(u32, Option<u32>, f32, Option<f32>)>,
    /// The lead weapon's item type.
    pub weapon: Option<u8>,
}

/// `86 ClassMonster`'s words of one NPC class (GWCA's `NPC` names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassWords {
    /// The relation's ally / NPC / minion bits.
    pub flags: u32,
    /// `skin_file_id`.
    pub skin_file_id: u32,
    /// The character adjustment.
    pub adjustment: u32,
    /// `appearance`.
    pub appearance: u32,
    /// GWCA's `primary` (GWToolbox's NPC profession).
    pub primary: u8,
}

/// What the viewer chose to observe: its own selection, never the server's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObserverPick {
    /// An agent (`CtoS 66` / `68`).
    Agent(u32),
    /// A marker (`CtoS 67`).
    Marker(u32),
    /// The Auto box's tick.
    Auto,
}

/// One frame of the mobile interface's stick and swipe zone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TouchInput {
    /// The stick's direction, 1 long or none, `y` forward.
    pub walk: [f32; 2],
    /// The camera's look, as a mouse's, `y` up.
    pub look: [f32; 2],
    /// Autorun goes on.
    pub autorun: bool,
    /// The stick is pulled back: autorun ends.
    pub stop: bool,
}

/// An NPC as GWToolbox's voice reads it (`SessionWorld::voice_npc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceNpc {
    /// `NPC::model_file_id`: the file whose death sound names the voice.
    pub model_file_id: u32,
    /// `model_files[0]` (0 without pieces).
    pub first_piece: u32,
    /// `NPC::appearance` (an Asura's gender bit).
    pub appearance: u32,
    /// `player_number`: the NPC id a custom voice names.
    pub npc_id: u32,
}

/// A cinematic's write to the camera manager's shake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShakeOrder {
    /// Statement 21: a camera shake `(m, s)`.
    Shake {
        /// `m`.
        magnitude: f32,
        /// `s`.
        seconds: f32,
    },
    /// Statement 22: the shaky camera `(a, b, s)`.
    Shaky {
        /// `a`.
        a: f32,
        /// `b`.
        b: f32,
        /// `s`.
        seconds: f32,
    },
}

impl ShakeOrder {
    /// The order on the manager's one shake (`FollowCamera`'s).
    pub fn apply(self, camera: &mut eden_client::walk::camera::FollowCamera) {
        match self {
            Self::Shake { magnitude, seconds } => camera.shake(magnitude, seconds),
            Self::Shaky { a, b, seconds } => camera.shake_shaky(a, b, seconds),
        }
    }
}

/// One sound order of a cinematic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CineAudio {
    /// A sound play `(file, flags)`, then the volume set when given.
    Play {
        /// The `.dat` file.
        file: u32,
        /// The play flags (`cinematic::sound_flags`).
        flags: u32,
        /// The volume below 100 %.
        volume: Option<f32>,
        /// Statement 19's speaker, whose lip sync the voice drives
        /// (`crate::audio`).
        speaker: Option<u16>,
        /// Where the sound plays (game world, −Z up); `None`: no position.
        at: Option<[f32; 3]>,
    },
    /// The volume scale `(ty, scale, ms)`.
    Duck {
        /// sound type.
        ty: u32,
        /// The scale.
        scale: f32,
        /// The ramp, ms.
        ms: u32,
    },
    /// The script's end: every played sound stopped (500 ms), every type's scale back
    /// to 1.0 (250 ms).
    End,
}

/// One frame's notification input. Holds players' words: `Debug` prints
/// the triggers only.
pub struct ToastInput {
    /// The switches.
    pub prefs: ToastPrefs,
    /// The instance type.
    pub instance: Instance,
    /// The triggers raised, oldest first, a chat trigger with its line.
    pub events: Vec<(Trigger, Option<ChatBody>)>,
    /// The controlled agent and whether its dead bit is set; `None` without
    /// one, its record, or while loading.
    pub me: Option<(u32, bool)>,
    /// The Options' "Send test notification" was pressed.
    pub test: bool,
}

impl std::fmt::Debug for ToastInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let triggers: Vec<Trigger> = self.events.iter().map(|(t, _)| *t).collect();
        f.debug_struct("ToastInput")
            .field("instance", &self.instance)
            .field("triggers", &triggers)
            .field("me", &self.me)
            .finish_non_exhaustive()
    }
}

/// What the shell does with the window this frame
/// (`crate::qol_window`).
#[derive(Clone, PartialEq, Eq)]
pub struct QolWindowInput {
    /// `set_window_title_as_charname`.
    pub title_on: bool,
    /// The playing character's name, once its `89` arrived.
    pub name: Option<Vec<u16>>,
    /// A cause whose switch is on came up since the last frame.
    pub flash: bool,
    /// A cause whose foreground switch is on came up
    /// (`FocusWindow`).
    pub focus: bool,
    /// `/resize width height` (`CmdResize`), once.
    pub resize: Option<(i32, i32)>,
}

impl std::fmt::Debug for QolWindowInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QolWindowInput")
            .field("title_on", &self.title_on)
            .field("named", &self.name.is_some())
            .field("flash", &self.flash)
            .field("focus", &self.focus)
            .field("resize", &self.resize)
            .finish()
    }
}

/// The character the screens last played: its card in the roster they
/// played it from. Its name (never read out, only compared) is what rebuilt
/// screens select, as the select frame's card update selects the server's
/// current character by name (the "(selection)" row).
#[derive(Clone, Debug)]
pub struct PlayedCard {
    /// The roster at Play.
    pub roster: Arc<PregameCharacters>,
    /// The played card in it.
    pub index: usize,
}

/// The Options' *Post-processing* (flag `0x2c`), set by
/// `options::apply_graphics`; unset is on (the client's default).
pub const POST_PROCESS_SWITCH: &str = "EDEN_POST_PROCESS";

/// The first in-memory file id (OURS).
pub const MEMORY_FILE_BASE: u32 = 0xF000_0000;
