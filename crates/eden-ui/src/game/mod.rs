//! The client-faithful game UI: a retained frame tree drawn in the client's own
//! units, skins, blends and bitmap text.
//!
//! | Module | What it is |
//! |---|---|
//! | [`scale`] | frame units, the six `UiScale` levels and the client's scale model |
//! | [`tree`] | the frame tree: hit-test, capture, drag and resize, z-order, paint order |
//! | [`agent_text`] | the in-world name tags: placement, avoidance, the click that selects |
//! | [`layout`] | window placement, the anchor and restore rules, the local layout file |
//! | [`layout_engine`] | Row/Column/Child/Gap nodes placing coded children in a content rect, as the client's windows are laid out |
//! | [`inspect`] | `Probe` and `Snapshot`, the one diagnostics channel out |
//! | [`overflow`] | the overflow census: content past its window, text past its frame, unreachable scroll content |
//! | [`strings`] | client strings: `StringKey` states controls read while drawing |
//! | [`forms`] | the forms binding: default rects, anchor letters, minimums, children bound by name |
//! | [`widgets`] | the shared controls, one file each: drop list, list box, slider, check box, ... |
//! | [`screens`] | the pregame screens: login and character select |
//! | [`party`] | the outpost party window |
//! | [`inventory`] | the Inventory Bags window |
//! | [`card_ring`] | the character-select Selector ring |
//! | [`card_select`] | the card carousel the ring and the creation pages share |
//! | [`content`] | frame content models: textured geometry, per-pass texture transforms, content layers |
//! | [`compass`] | the compass |
//! | [`world_map`] | the world map |
//! | [`world_map_info`] | the world map's location info panel |
//! | this module | the draw list ([`DrawList`], [`GameFrame`]), blends and the texture registry ([`Resources`]) |
//!
//! Draw-list positions are **device pixels**, never through egui's
//! `pixels_per_point`. Colours are straight RGBA carried in `Color32`'s bytes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::task::Poll;

use egui::epaint::{Color32, Mesh, TextureId};

pub mod active_quest;
pub mod agent_text;
pub mod alcohol;
pub mod announcement;
pub mod armory;
pub mod auto_tourn;
pub mod battle_guide;
pub mod bonds;
pub mod book;
pub mod bundle;
pub mod button_row;
pub mod card_ring;
pub mod card_select;
pub mod chat;
pub mod cinematic;
pub mod clock_widget;
pub mod compass;
pub mod content;
pub mod cursor;
// GWToolbox's Builds and Hero Builds windows.
pub mod builds;
// The Hero Builds team editor.
pub mod hero_team_editor;
// The Playstyle Restrictions window.
pub mod daily_quests;
pub mod damage_monitor;
// GWToolbox's Day and Night window.
pub mod day_night_window;
pub mod demo;
pub mod district;
pub mod district_dialog;
pub mod dlg_msg;
pub mod playstyle_window;
// GWToolbox's Door Monitor window.
pub mod door_monitor_window;
// GWToolbox's Drop Tracker window.
pub mod agent_dialogue;
pub mod drop_tracker;
pub mod dye;
pub mod effects;
pub mod favor;
pub mod floaters;
pub mod forms;
pub mod friends_window;
pub mod game_clock;
pub mod guild_window;
pub mod hair_stylist;
pub mod help_window;
// GWToolbox's Game Preferences window.
pub mod flag_numbers;
pub mod game_prefs_window;
pub mod hero_flags;
pub mod hero_panel;
pub mod hero_window;
pub mod input_guide;
pub mod unlock_blurb;
// The party's defeat dialog.
pub mod inspect;
pub mod inventory;
pub mod item_drop;
pub mod item_split;
pub mod layer;
pub mod layout;
pub mod layout_engine;
pub mod line_widget;
pub mod list_window;
pub mod measure;
pub mod mercenary_roster;
// The settings share's export picker.
pub mod mission;
pub mod mission_map;
pub mod mobile_hud;
pub mod select_mission;
pub mod share_picker;
// The client's speech bubbles (the monolog).
pub mod monolog;
pub mod notepad;
pub mod notify_text;
pub mod npc_dialog;
// The observer's auto-viewpoint box.
pub mod observe_auto;
pub mod observed_parties;
pub mod party_context;
pub mod redirect_dialog;
// The observer export window.
pub mod observer_export_window;
pub mod observer_window;
pub mod options;
pub mod overflow;
// GWToolbox's Packet Logger window.
pub mod packet_logger_window;
pub mod party;
pub mod party_damage;
pub mod party_minions;
// GWToolbox's Performance window.
pub mod pcons;
pub mod pet_panel;
// The pathing map's items on the map surfaces (OURS).
pub mod pathing;
// GWToolbox's Current Playbook widget and Playbooks window.
pub mod playbook_editor;
pub mod playbook_widget;
pub mod playbooks_window;
// GWToolbox's profession and skill pickers.
pub mod pickers;
// The Vanquish overlay's skull button on the mission map (OURS, a GWToolbox mod).
pub mod performance_window;
pub mod vanquish_button;
// The in-game frame profiler.
pub mod profiler_window;
pub mod proximity_interactions;
// The client's Party Search window.
pub mod party_list_window;
// The client's report window.
pub mod report_window;
// GWToolbox's Party Search window.
pub mod party_search_window;
pub mod place;
// GWToolbox's Skill List window.
pub mod skill_list_window;
// GWToolbox's String Decoder window.
pub mod pvp_item;
pub mod string_decoder_window;
// GWToolbox's Trade window (the trade feed).
pub mod trade_window;
// The material price viewer (OURS).
pub mod material_prices;
// GWToolbox's Materials window.
pub mod materials;
// GWToolbox's Info window.
pub mod info_window;
// GWToolbox's GWMarket window.
pub mod market_shop;
pub mod market_window;
// GWToolbox's Hotkeys window.
pub mod hotkeys_window;
// GWToolbox's Agent Appearance window.
pub mod agent_appearance_window;
/// GWToolbox's Audio Settings window.
pub mod audio_window;
/// Eden's bug report window (`/bug`).
pub mod bug_report;
/// GWToolbox's weather settings window.
pub mod weather_window;
// GWToolbox's Faction Leaderboard window.
pub mod faction_leaderboard_window;
pub mod feat_board;
// The client's network status light (`DnStat`).
pub mod net_status;
// User-placed widgets.
pub mod widget_place;
// GWToolbox's widget text sizes and main window.
pub mod main_window;
pub mod text_size;
// The Options colour control.
pub mod swatch_pick;
// The Options list editor.
pub mod list_edit;
// The Game view's full-screen label.
pub mod game_label;
// The dropped-pack notice.
pub mod drop_toast;
// The reward screen.
pub mod reward_screen;
// The Hint window.
pub mod hint;
// GWToolbox's Timer and Latency widgets.
pub mod quest_log;
// GWToolbox's `/quest` lines.
pub mod quest_ping;
// GWToolbox's Reroll window.
pub mod reroll_window;
pub mod salvage;
pub mod salvage_all;
pub mod scale;
pub mod score_chart;
pub mod screens;
pub mod transact_quantity;
// GWToolbox's Skill Monitor widget.
pub mod skill_history;
pub mod skill_monitor;
pub mod skill_place;
pub mod skill_stats;
// The client's cast bar (`SkillWarmup`).
#[cfg(test)]
mod btn_style_tests;
#[cfg(test)]
mod resize3d_tests;
pub mod skill_warmup;
pub mod skillbar;
// GWToolbox's skill bar effect monitor.
pub mod skillbar_effects;
pub mod skills_window;
pub mod skin;
pub mod start_menu;
pub mod stat_globe;
pub mod strings;
// The shared table columns (widths, drag, side bar).
pub mod target;
pub mod templates;
// The UI tests' shared fixture (feature `test-support` for
// other crates' tests).
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod text;
pub mod timer_widget;
pub mod title_track;
// The toolbox windows' shared place (OURS).
pub mod toolbox;
// The toolbox windows' shared form metrics.
pub mod form;
pub mod jpeg;
pub mod travel_confirm;
pub mod travel_window;
pub mod tree;
pub mod upgrade;
pub mod upkeep;
pub mod vendor;
pub mod viewport;
pub mod weapon_bar;
pub mod widgets;
pub mod window_styles;
pub mod work;
pub mod world_map;
pub mod world_map_info;
pub mod xp_bar;

pub use cursor::{CursorImages, CursorKind, CursorTarget, SystemCursor};
pub use inspect::{Enabled, Probe, ProbeRow, Snapshot, TextSource};
pub use layout::{HAnchor, LayoutFile, ResizeMode, VAnchor, WindowKey, WindowPlacement};
pub use scale::{DeviceRect, Rect, ScaleInputs, UiScale, UiScaleLevel, Unit};
pub use tree::{
    FrameId, Tree, control::Control, control::FrameView, input::ButtonEvent,
    input::ClipboardRequest, input::CopiedText, input::FrameEvent, input::GameInput,
    input::InputActivity, input::KeyEvent, input::KeyOutcome, input::KeyResult, input::Modifiers,
    input::MouseButton, input::Notify, input::TextFocus, input::UiKey, spec::FrameSpec,
    spec::Nonclient, spec::STYLE_MODAL,
};
pub use ui_art::{FaceHeights, UiGlyph, UiGlyphFace, UiImage};
pub use viewport::{STYLE_CAMERA_INPUT, ViewportFrame};

/// The 1 × 1 opaque-white texture solid fills sample. Every [`Resources`]
/// queues its upload when it is built; [`Resources::white`] returns it.
pub const WHITE: TextureRef = TextureRef(0);

/// A game-UI-layer texture. Becomes `TextureId::User(self.0)`; `0` is [`WHITE`],
/// the rest are numbered `1..` by [`Resources`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureRef(pub u64);

impl TextureRef {
    /// The egui id the adapter flattens (`epaint_adapter.rs` `texture_id`).
    pub const fn texture_id(self) -> TextureId {
        TextureId::User(self.0)
    }
}

/// Texture-stage op → blend. Texels are STRAIGHT alpha; colours straight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    /// op 0.
    Opaque,
    /// op 1: ONE/ZERO, alpha >= 0x80.
    CutOut,
    /// op 2: ONE/ZERO, alpha <= 0x7f.
    CutOutInverse,
    /// op 3: ONE/ONE.
    Add,
    /// op 4: SRCALPHA/ONE, alpha >= 1.
    AddAlpha,
    /// op 7: SRCALPHA/INVSRCALPHA, alpha >= 1.
    Alpha,
    /// op 13: DESTCOLOR/ZERO.
    Multiply,
    /// op 14: DESTCOLOR/SRCCOLOR = 2·src·dst (every hover overlay).
    Mod2x,
    /// op 15: ZERO/INVSRCCOLOR = dst·(1 − src) (the world map's detail and
    /// cloud-shadow models).
    Darken,
}

impl Blend {
    /// The blend for a client texture-stage op; `None` for an op the UI does not use.
    pub const fn from_tex_op(op: u32) -> Option<Self> {
        match op {
            0 => Some(Self::Opaque),
            1 => Some(Self::CutOut),
            2 => Some(Self::CutOutInverse),
            3 => Some(Self::Add),
            4 => Some(Self::AddAlpha),
            7 => Some(Self::Alpha),
            13 => Some(Self::Multiply),
            14 => Some(Self::Mod2x),
            15 => Some(Self::Darken),
            _ => None,
        }
    }
}

/// One draw. Mesh vertices are DEVICE pixels; colours are the model colour,
/// stored with `Color32::from_rgba_premultiplied(r, g, b, a)` purely as a byte
/// carrier (straight values). DXTL art → white (no modulate).
#[derive(Clone, Debug)]
pub struct GameDraw {
    /// Triangles, device pixels.
    pub mesh: Mesh,
    /// Scissor, device pixels.
    pub clip: DeviceRect,
    /// Blend state.
    pub blend: Blend,
}

/// (**OURS**): a run of draws the composition root renders into
/// `tex` only when `generation` changes, drawn as one premultiplied quad at
/// `rect` before `draws[at]` ([`layer::LayerCache`]).
#[derive(Clone, Debug)]
pub struct GameLayer {
    /// Index into `GameFrame.draws` the layer draws before.
    pub at: usize,
    /// The texture it is rendered into.
    pub tex: TextureRef,
    /// Bumped whenever `draws` change.
    pub generation: u64,
    /// Where the texture draws: whole device pixels, unbiased; it may reach
    /// past the screen (a run is built with a margin).
    pub rect: DeviceRect,
    /// The quad's clip: whole device pixels, unbiased.
    pub clip: DeviceRect,
    /// The quad's opacity: a fading frame's.
    pub alpha: u8,
    /// The run, device pixels relative to `rect`'s corner.
    pub draws: Arc<[GameDraw]>,
}

/// A [`Resources::register`]ed texture as kept for a new renderer: its size,
/// its straight RGBA8 and whether it samples nearest.
type KeptTexture = ([u32; 2], Arc<[u8]>, bool);

/// A texture to upload before drawing: straight RGBA8, row-major, top row first.
#[derive(Clone, Debug)]
pub struct GameUpload {
    /// Its id.
    pub tex: TextureRef,
    /// Width, height.
    pub size: [u32; 2],
    /// `size[0] * size[1] * 4` bytes.
    pub rgba: Arc<[u8]>,
    /// Sampled nearest ([`Resources::register_nearest`]).
    pub nearest: bool,
    /// A patch at this texel offset ([`Resources::patch`]; `size` its
    /// extent), else the whole texture.
    pub patch: Option<[u32; 2]>,
}

/// One frame's output: draws in paint order, plus texture uploads and frees.
#[derive(Clone, Debug, Default)]
pub struct GameFrame {
    /// Draws, first painted first.
    pub draws: Vec<GameDraw>,
    /// Uploads to apply before the draws.
    pub uploads: Vec<GameUpload>,
    /// Textures to release after the frame.
    pub frees: Vec<TextureRef>,
    /// The cursor for this frame ([`Tree::cursor_target`]).
    pub cursor: cursor::CursorKind,
    /// 3D scene slots in paint order (mechanism A).
    pub viewports: Vec<GameViewport>,
    /// Scenes to render into textures before the UI pass (mechanism B).
    pub scene_textures: Vec<GameSceneTexture>,
    /// Cached draw runs in paint order ([`GameLayer`]).
    pub layers: Vec<GameLayer>,
    /// Client strings first asked for this frame, for the composition root's
    /// `StringService`. Keys only, no text.
    pub string_requests: Vec<eden_client::ui_strings::StringKey>,
    /// UI sounds the controls queued since the last frame, in paint order, for the composition root
    /// to play.
    pub sounds: Vec<UiSound>,
}

/// A UI sound to play: an archive sound file. eden-ui plays nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UiSound {
    /// The sound's archive file id.
    pub file_id: u32,
}

/// Opaque id the composition root assigns and resolves to a scene; eden-ui
/// holds no scene type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewportId(pub u32);

/// One scene slot in paint order: draw the scene BEFORE `GameFrame.draws[at]`
/// (`at == draws.len()`: after all).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameViewport {
    /// The scene.
    pub id: ViewportId,
    /// Index into `GameFrame.draws` the scene draws before.
    pub at: usize,
    /// Device rect, the whole pixels it covers ([`DeviceRect::snap_covered`]).
    pub rect: DeviceRect,
    /// `rect` ∩ the frame's clip.
    pub clip: DeviceRect,
}

/// A scene rendered by the composition root into `tex` before the UI pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameSceneTexture {
    /// The scene.
    pub id: ViewportId,
    /// Its render-target texture ([`Resources::scene_texture`]).
    pub tex: TextureRef,
    /// Texels, e.g. 128 × 128.
    pub size: [u32; 2],
}

/// Camera input the tree routes to a camera-input viewport frame
/// ([`Control::camera_viewport`]) and queues for the composition root
/// ([`Tree::take_viewport_events`]). In the client only the doll takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewportEvent {
    /// The pointer is over the viewport; `pos` in viewport-local device px.
    Hover {
        /// The scene.
        id: ViewportId,
        /// Position from the viewport rect's snapped top-left.
        pos: [f32; 2],
    },
    /// The pointer moved while the viewport holds the capture.
    Drag {
        /// The scene.
        id: ViewportId,
        /// Device-pixel movement since the last event.
        delta: [f32; 2],
        /// The buttons whose press the viewport holds, as a
        /// mask: [`DRAG_LEFT`] 1,
        /// [`DRAG_MIDDLE`] 2, [`DRAG_RIGHT`] 4.
        buttons: u8,
    },
    /// The wheel turned over the hovered viewport.
    Wheel {
        /// The scene.
        id: ViewportId,
        /// Wheel delta as the composition root gave it.
        delta: f32,
    },
    /// The pointer left the viewport.
    Leave {
        /// The scene.
        id: ViewportId,
    },
}

/// [`ViewportEvent::Drag`]'s `buttons`: the left (primary) button.
pub const DRAG_LEFT: u8 = 1;
/// [`ViewportEvent::Drag`]'s `buttons`: the middle button.
pub const DRAG_MIDDLE: u8 = 2;
/// [`ViewportEvent::Drag`]'s `buttons`: the right (secondary) button.
pub const DRAG_RIGHT: u8 = 4;

impl ViewportEvent {
    /// The scene the event is for.
    pub fn id(&self) -> ViewportId {
        match *self {
            Self::Hover { id, .. }
            | Self::Drag { id, .. }
            | Self::Wheel { id, .. }
            | Self::Leave { id } => id,
        }
    }
}

/// Accumulates [`GameDraw`]s in paint order. Consecutive quads with the same
/// texture, blend and clip share one mesh (triangle order is paint order).
#[derive(Debug)]
pub struct DrawList {
    draws: Vec<GameDraw>,
    clip: DeviceRect,
    viewports: Vec<GameViewport>,
    scene_textures: Vec<GameSceneTexture>,
    /// Cached runs ([`GameLayer`]).
    layers: Vec<GameLayer>,
    /// Draws before this index belong before a viewport slot: no later quad
    /// may merge into them, or it would paint before the scene.
    barrier: usize,
    /// Every string drawn into this list, on a [`Self::recording`] list:
    /// the overflow census's text input. A list a control draws off-screen
    /// (a card face) never records.
    text_inks: Option<Vec<overflow::TextInk>>,
    /// The frames now drawing are inside a
    /// toolbox window ([`Tree::set_toolbox_look`]), so push buttons and
    /// edits centre their text by its ink; the client's own screens keep
    /// the client's placement. Set by the paint walk.
    toolbox_look: bool,
    /// [`Self::on_top`]'s draws: after every other draw of the list.
    top: Vec<GameDraw>,
    /// On a [`Self::recording`] list: the `text_inks` indices drawn inside
    /// each [`Self::on_top`] run that drew (an owner-drawn tip's strings).
    top_inks: Vec<std::ops::Range<usize>>,
    /// The list's own clip (the screen for a frame's list): an on-top draw's.
    whole: DeviceRect,
}

impl DrawList {
    /// An empty list clipped to `clip`.
    pub fn new(clip: DeviceRect) -> Self {
        Self {
            draws: Vec::new(),
            clip,
            viewports: Vec::new(),
            scene_textures: Vec::new(),
            layers: Vec::new(),
            barrier: 0,
            text_inks: None,
            toolbox_look: false,
            top: Vec::new(),
            top_inks: Vec::new(),
            whole: clip,
        }
    }

    /// Runs `f` with its draws kept apart and drawn after every other draw
    /// of the list, at the list's own clip: an owner-drawn tip stays above
    /// the frames drawn after its owner. **OURS**: in the client a tip is
    /// drawn above every window.
    pub fn on_top(&mut self, f: impl FnOnce(&mut DrawList)) {
        let saved = std::mem::take(&mut self.draws);
        let barrier = std::mem::replace(&mut self.barrier, 0);
        let clip = std::mem::replace(&mut self.clip, self.whole);
        let inks = self.text_inks.as_ref().map_or(0, Vec::len);
        f(self);
        let drawn = std::mem::replace(&mut self.draws, saved);
        if let Some(all) = &self.text_inks
            && !drawn.is_empty()
        {
            self.top_inks.push(inks..all.len());
        }
        self.top.extend(drawn);
        self.barrier = barrier;
        self.clip = clip;
    }

    /// The draws [`Self::on_top`] holds back, in order.
    pub fn top_draws(&self) -> &[GameDraw] {
        &self.top
    }

    /// [`Self::new`], recording where each drawn string's ink lands
    /// ([`overflow::TextInk`], [`Self::take_text_inks`]).
    pub fn recording(clip: DeviceRect) -> Self {
        Self {
            text_inks: Some(Vec::new()),
            ..Self::new(clip)
        }
    }

    /// Whether the frame drawing is inside a toolbox window
    /// ([`Self::set_toolbox_look`]).
    #[must_use]
    pub fn toolbox_look(&self) -> bool {
        self.toolbox_look
    }

    /// Sets [`Self::toolbox_look`]; returns what it was.
    pub fn set_toolbox_look(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.toolbox_look, on)
    }

    /// Whether it is a [`Self::recording`] list.
    pub(crate) fn records_text(&self) -> bool {
        self.text_inks.is_some()
    }

    /// Records one drawn string on a [`Self::recording`] list.
    pub(crate) fn push_text_ink(&mut self, ink: overflow::TextInk) {
        if let Some(inks) = &mut self.text_inks {
            inks.push(ink);
        }
    }

    /// On a [`Self::recording`] list: each [`Self::on_top`] run so far that
    /// drew (an owner-drawn tip), as how many of its strings left ink. A 0
    /// is a tip box with no text.
    #[must_use]
    pub fn top_runs(&self) -> Vec<usize> {
        let Some(all) = &self.text_inks else {
            return Vec::new();
        };
        self.top_inks
            .iter()
            .map(|r| {
                all.get(r.clone()).map_or(0, |inks| {
                    inks.iter()
                        .filter(|i| i.visible.w > 0.0 && i.visible.h > 0.0)
                        .count()
                })
            })
            .collect()
    }

    /// The strings recorded so far, taken (empty unless
    /// [`Self::recording`]).
    pub fn take_text_inks(&mut self) -> Vec<overflow::TextInk> {
        self.text_inks.as_mut().map_or_default(std::mem::take)
    }

    /// A 3D scene slot (mechanism A): the composition root draws scene `id`
    /// BEFORE `draws[at]`, `at` = the draws so far. The rect is the whole
    /// device pixels it covers ([`DeviceRect::snap_covered`]); the clip is that
    /// ∩ the current clip.
    pub fn push_viewport(&mut self, id: ViewportId, rect: DeviceRect) {
        // A scene is one slot per frame. `eden_render::
        // ui_viewport::record_segments` refuses a second slot of the same
        // scene and the whole frame fails. The first painter keeps it; a later
        // one draws without the scene.
        if self.viewports.iter().any(|v| v.id == id) {
            return;
        }
        // `rect` and the clip come from `to_device`, which adds
        // the D3D9 centre bias to positions; the client aligns the unbiased
        // rect. Snapped with the bias, a scene grew a pixel right and down
        // (a full 1280 × 800 screen slotted 1281 × 801). Like the draws'
        // clips (`eden-cli` `UiFrame::from_game_ui`), the slot takes it back.
        let bias = scale::PIXEL_CENTRE_BIAS;
        let unbias = |r: DeviceRect| DeviceRect {
            x: r.x - bias,
            y: r.y - bias,
            ..r
        };
        let rect = unbias(rect).snap_covered();
        self.viewports.push(GameViewport {
            id,
            at: self.draws.len(),
            rect,
            clip: unbias(self.clip).intersect(rect),
        });
        self.barrier = self.draws.len();
    }

    /// A scene rendered into `tex` before the UI pass (mechanism B), drawn
    /// here as an ordinary image quad in paint order.
    #[allow(clippy::too_many_arguments)] // one argument per scene-texture field
    pub fn push_scene_texture(
        &mut self,
        id: ViewportId,
        tex: TextureRef,
        size: [u32; 2],
        rect: DeviceRect,
        uv: [f32; 4],
        colour: [u8; 4],
        blend: Blend,
    ) {
        if !self.scene_textures.iter().any(|s| s.id == id) {
            self.scene_textures.push(GameSceneTexture { id, tex, size });
        }
        self.push_quad(rect, uv, tex, colour, blend);
    }

    /// A cached run drawn here, in paint order; no later quad
    /// merges into an earlier draw.
    pub fn push_layer(&mut self, layer: GameLayer) {
        self.layers.push(GameLayer {
            at: self.draws.len(),
            ..layer
        });
        self.barrier = self.draws.len();
    }

    /// How many layers so far, for [`Self::fade_layers_from`].
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// [`Self::fade_from`] for the layers pushed since `count`: the quad
    /// fades as a whole.
    pub fn fade_layers_from(&mut self, count: usize, opacity: f32) {
        for layer in self.layers.iter_mut().skip(count) {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a byte scaled by 0..=1"
            )]
            let alpha = (f32::from(layer.alpha) * opacity.clamp(0.0, 1.0)).round() as u8;
            layer.alpha = alpha;
        }
    }

    /// The layers, taken.
    pub fn take_layers(&mut self) -> Vec<GameLayer> {
        std::mem::take(&mut self.layers)
    }

    /// The viewport slots so far.
    pub fn viewports(&self) -> &[GameViewport] {
        &self.viewports
    }

    /// Draws, viewport slots and scene textures, consuming the list.
    pub fn into_parts(mut self) -> (Vec<GameDraw>, Vec<GameViewport>, Vec<GameSceneTexture>) {
        self.draws.append(&mut self.top);
        (self.draws, self.viewports, self.scene_textures)
    }

    /// The current clip.
    pub fn clip(&self) -> DeviceRect {
        self.clip
    }

    /// The draws so far.
    pub fn draws(&self) -> &[GameDraw] {
        &self.draws
    }

    /// The draws, consuming the list.
    pub fn into_draws(mut self) -> Vec<GameDraw> {
        self.draws.append(&mut self.top);
        self.draws
    }

    /// Where the vertices stand now (draw, vertex), for
    /// [`Self::visible_bounds_since`]; a later quad may merge into the last
    /// draw, so the mark is inside it.
    pub fn vertex_mark(&self) -> [usize; 2] {
        self.draws
            .len()
            .checked_sub(1)
            .zip(self.draws.last())
            .map_or([0, 0], |(i, d)| [i, d.mesh.vertices.len()])
    }

    /// The bounds of every vertex added since `mark`, each draw's within its
    /// scissor: what of it can show. `None` when nothing visible was added.
    pub fn visible_bounds_since(&self, [draw, vertex]: [usize; 2]) -> Option<DeviceRect> {
        let mut out: Option<DeviceRect> = None;
        for (i, d) in self.draws.iter().enumerate().skip(draw) {
            let skip = if i == draw { vertex } else { 0 };
            let mut lo = [f32::INFINITY; 2];
            let mut hi = [f32::NEG_INFINITY; 2];
            for v in d.mesh.vertices.iter().skip(skip) {
                lo = [lo[0].min(v.pos.x), lo[1].min(v.pos.y)];
                hi = [hi[0].max(v.pos.x), hi[1].max(v.pos.y)];
            }
            if lo[0] > hi[0] {
                continue;
            }
            let ink = DeviceRect {
                x: lo[0],
                y: lo[1],
                w: hi[0] - lo[0],
                h: hi[1] - lo[1],
            }
            .intersect(d.clip);
            if ink.w <= 0.0 || ink.h <= 0.0 {
                continue;
            }
            out = Some(out.map_or(ink, |o| overflow::union(o, ink)));
        }
        out
    }

    /// One textured quad. `uv` is `[u0, v0, u1, v1]`; `colour` straight RGBA.
    pub fn push_quad(
        &mut self,
        dev: DeviceRect,
        uv: [f32; 4],
        tex: TextureRef,
        colour: [u8; 4],
        blend: Blend,
    ) {
        let [r, g, b, a] = colour;
        let colour = Color32::from_rgba_premultiplied(r, g, b, a);
        let pos = egui::Rect::from_min_size(egui::pos2(dev.x, dev.y), egui::vec2(dev.w, dev.h));
        let uv = egui::Rect::from_min_max(egui::pos2(uv[0], uv[1]), egui::pos2(uv[2], uv[3]));
        let id = tex.texture_id();
        let clip = self.clip;
        if self.draws.len() > self.barrier
            && let Some(last) = self.draws.last_mut()
            && last.blend == blend
            && last.clip == clip
            && last.mesh.texture_id == id
        {
            last.mesh.add_rect_with_uv(pos, uv, colour);
            return;
        }
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(pos, uv, colour);
        self.draws.push(GameDraw { mesh, clip, blend });
    }

    /// A prepared mesh (device pixels) at the current clip.
    pub fn push_mesh(&mut self, mesh: Mesh, blend: Blend) {
        if mesh.is_empty() {
            return;
        }
        self.draws.push(GameDraw {
            mesh,
            clip: self.clip,
            blend,
        });
    }

    /// Where the next draws start, for [`Self::fade_from`]; no later quad
    /// merges into a draw before it.
    pub fn mark(&mut self) -> usize {
        self.barrier = self.draws.len();
        self.barrier
    }

    /// Scales the alpha of every vertex drawn since `mark` by `opacity`: a
    /// frame's frame fade over what its control drew. Straight colours, so
    /// this fades [`Blend::Alpha`] draws; others keep their weight.
    #[allow(
        clippy::many_single_char_names,
        reason = "k and the r, g, b, a channels"
    )]
    pub fn fade_from(&mut self, mark: usize, opacity: f32) {
        let k = opacity.clamp(0.0, 1.0);
        for draw in self.draws.iter_mut().skip(mark) {
            for v in &mut draw.mesh.vertices {
                let [r, g, b, a] = v.color.to_array();
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a byte scaled by 0..=1"
                )]
                let a = (f32::from(a) * k).round() as u8;
                v.color = Color32::from_rgba_premultiplied(r, g, b, a);
            }
        }
    }

    /// Runs `f` with the clip narrowed to `clip` ∩ the current clip.
    pub fn with_clip(&mut self, clip: DeviceRect, f: impl FnOnce(&mut DrawList)) {
        let saved = self.clip;
        self.clip = saved.intersect(clip);
        f(self);
        self.clip = saved;
    }
}

#[derive(Clone, Debug)]
enum ImageSlot {
    /// Registered, with the decoded image kept for a new renderer
    /// ([`Resources::new_renderer`]).
    Loaded(TextureRef, [u32; 2], Arc<ui_art::UiImage>),
    Failed,
}

/// Art reads a frame may make once the window turns the budget on
/// ([`Resources::set_decode_budget`]): opening the inventory, a merchant or
/// the Skills window asks for dozens of icons in one frame. Eden's number,
/// as the Armory window's (`agent_view/armory/icons.rs`).
pub const DECODES_PER_FRAME: u32 = 8;

/// Texture registry and face cache. The only holder of the art loader.
///
/// [`Resources::synthetic`] builds one with no archive, fed by
/// [`Resources::insert_image`] / [`Resources::insert_face`], for tests.
///
/// # The decode budget
///
/// Without one (the default, every still picture) an image, item icon or
/// recoloured image decodes on its first use. With one, a frame makes at
/// most that many art reads (an inserted image counts as one: it stands in
/// for the archive); a use over it answers `None` for this frame, remembers
/// nothing, and [`Resources::images_waiting`] tells the window to draw
/// again. Re-registering what a renderer switch dropped reads nothing and
/// costs nothing.
///
/// With a budget no image, item icon or recoloured image waits for a
/// download either: one whose file is on its way is `None` in the same way,
/// at no cost to the budget, until the file is here.
pub struct Resources {
    art: Option<ui_art::UiArt>,
    /// Art reads per frame ([`DECODES_PER_FRAME`]); `None`: no budget.
    decode_budget: Option<u32>,
    /// What this frame may still read.
    decodes_left: u32,
    /// A read was put off this frame.
    deferred: bool,
    /// The last ended frame put a read off ([`Self::images_waiting`]).
    waiting: bool,
    /// Staged images that are a decoded image again
    /// ([`Self::new_renderer`]), not an inserted one: free to register.
    restaged: std::collections::BTreeSet<u32>,
    images: BTreeMap<u32, ImageSlot>,
    /// Item icons by model file, dye and the sex a composite item is drawn
    /// for ([`Resources::item_icon`]).
    icons: BTreeMap<(u32, ui_art::ItemDye, u8), ImageSlot>,
    /// The controlled character's sex ([`Resources::set_icon_sex`]).
    icon_sex: u8,
    /// Images recoloured by a colour id ([`Resources::image_colour_shifted`]).
    shifted: BTreeMap<(u32, u32), ImageSlot>,
    staged: BTreeMap<u32, Arc<ui_art::UiImage>>,
    faces: BTreeMap<(u32, i32, u32), Option<Arc<ui_art::UiGlyphFace>>>,
    /// Bumped when a face key gets its first face or an inserted one: part
    /// of every cached layout's key ([`text::LayoutCache`]).
    faces_version: u64,
    heights: BTreeMap<u32, ui_art::FaceHeights>,
    sheets: text::SheetCache,
    layouts: text::LayoutCache,
    strings: strings::Strings,
    scene_targets: BTreeMap<ViewportId, (TextureRef, [u32; 2])>,
    /// [`Self::register`]ed textures, uploaded again by a new renderer.
    kept: BTreeMap<TextureRef, KeptTexture>,
    next: u64,
    uploads: Vec<GameUpload>,
    frees: Vec<TextureRef>,
    /// Frames drained and renderers begun ([`Self::layer_clock`]).
    clock: (u64, u64),
    /// The frame's time in seconds, set by the host ([`Self::set_frame_time`]).
    frame_time: f32,
}

/// The frame time [`Resources`] assumes until the host sets one: 60 Hz.
pub const DEFAULT_FRAME_TIME: f32 = 1.0 / 60.0;

impl std::fmt::Debug for Resources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resources")
            .field("archive", &self.art.is_some())
            .field("images", &self.images.len())
            .field("faces", &self.faces.len())
            .field("next", &self.next)
            .field("pending_uploads", &self.uploads.len())
            .finish_non_exhaustive()
    }
}

impl Resources {
    /// Backed by the art loader.
    pub fn new(art: ui_art::UiArt) -> Self {
        let mut r = Self::empty();
        r.art = Some(art);
        r
    }

    /// No archive: images and faces come only from `insert_*`; `heights` answers
    /// [`Self::heights`] for every language.
    pub fn synthetic(heights: ui_art::FaceHeights) -> Self {
        let mut r = Self::empty();
        r.heights.insert(0, heights);
        r
    }

    fn empty() -> Self {
        Self {
            art: None,
            decode_budget: None,
            decodes_left: 0,
            deferred: false,
            waiting: false,
            restaged: std::collections::BTreeSet::new(),
            images: BTreeMap::new(),
            icons: BTreeMap::new(),
            icon_sex: 0,
            shifted: BTreeMap::new(),
            staged: BTreeMap::new(),
            faces: BTreeMap::new(),
            faces_version: 0,
            heights: BTreeMap::new(),
            sheets: text::SheetCache::default(),
            layouts: text::LayoutCache::default(),
            strings: strings::Strings::default(),
            scene_targets: BTreeMap::new(),
            kept: BTreeMap::new(),
            next: 1,
            uploads: vec![white_upload()],
            frees: Vec::new(),
            clock: (0, 0),
            frame_time: DEFAULT_FRAME_TIME,
        }
    }

    /// Supplies an image for [`Self::image`] to register on first use.
    pub fn insert_image(&mut self, image: ui_art::UiImage) {
        self.images.remove(&image.file_id);
        self.restaged.remove(&image.file_id);
        self.staged.insert(image.file_id, Arc::new(image));
    }

    /// Stages an image a loader thread decoded (the
    /// world map's tiles, `maps_hud::tiles`): [`Self::image`] registers it on
    /// first use, inside the decode budget (so the uploads stay bounded),
    /// without an art read.
    pub fn stage_image(&mut self, image: Arc<ui_art::UiImage>) {
        if self.images.contains_key(&image.file_id) {
            return;
        }
        self.staged.insert(image.file_id, image);
    }

    /// Drops the image staged or registered as `file_id`, its texture freed.
    pub fn drop_image(&mut self, file_id: u32) {
        self.staged.remove(&file_id);
        self.restaged.remove(&file_id);
        if let Some(ImageSlot::Loaded(tex, _, _)) = self.images.remove(&file_id) {
            self.frees.push(tex);
        }
    }

    /// Whether [`Self::image`] can answer `file_id`
    /// without reading the art: registered, failed or staged.
    pub fn image_known(&self, file_id: u32) -> bool {
        self.images.contains_key(&file_id) || self.staged.contains_key(&file_id)
    }

    /// Whether `file_id` has its texture (or failed):
    /// [`Self::image`] answers it with no upload.
    pub fn image_registered(&self, file_id: u32) -> bool {
        self.images.contains_key(&file_id)
    }

    /// Whether a decode budget runs (a window), so a
    /// slow read may go to a loader thread instead.
    pub fn budgeted(&self) -> bool {
        self.decode_budget.is_some()
    }

    /// Turns the per-frame decode budget on (`Some`, the window's
    /// [`DECODES_PER_FRAME`]) or off (`None`, a still picture). See the
    /// type's docs.
    pub fn set_decode_budget(&mut self, per_frame: Option<u32>) {
        self.decode_budget = per_frame;
        self.decodes_left = per_frame.unwrap_or(0);
    }

    /// The last frame put an image off for the budget: draw another.
    pub fn images_waiting(&self) -> bool {
        self.waiting
    }

    /// Whether this frame may make one more art read (and counts it); a
    /// refusal marks the frame as having put one off.
    fn may_decode(&mut self) -> bool {
        if self.decode_budget.is_none() {
            return true;
        }
        if let Some(left) = self.decodes_left.checked_sub(1) {
            self.decodes_left = left;
            return true;
        }
        self.deferred = true;
        false
    }

    /// The art loader's answer `read`, or `Pending` for a file on its way
    /// (only with a budget: [`Self::may_decode`] counted it, and gets it
    /// back; the frame has put it off).
    fn read_art(
        &mut self,
        read: impl FnOnce(&mut ui_art::UiArt, bool) -> Poll<Option<Arc<ui_art::UiImage>>>,
    ) -> Poll<Option<Arc<ui_art::UiImage>>> {
        let window = self.budgeted();
        let Some(art) = self.art.as_mut() else {
            return Poll::Ready(None);
        };
        let got = read(art, window);
        if got.is_pending() {
            self.decodes_left = self.decodes_left.saturating_add(1);
            self.deferred = true;
        }
        got
    }

    /// [`Self::read_art`] of image `file_id`.
    fn read_image(&mut self, file_id: u32) -> Poll<Option<Arc<ui_art::UiImage>>> {
        self.read_art(|art, window| {
            if window {
                art.poll_image(file_id).map(Result::ok)
            } else {
                Poll::Ready(art.image(file_id).ok())
            }
        })
    }

    /// Supplies the face [`Self::face`] returns for this requested key.
    pub fn insert_face(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
        value: Arc<ui_art::UiGlyphFace>,
    ) {
        self.faces.insert((language, size_step, face), Some(value));
        self.faces_version = self.faces_version.wrapping_add(1);
    }

    /// The texture for `file_id`; queues a [`GameUpload`] on first use. `None` if
    /// it cannot be read (remembered, not retried), or not this frame (the
    /// decode budget, a download: nothing remembered).
    pub fn image(&mut self, file_id: u32) -> Option<(TextureRef, [u32; 2])> {
        if let Some(slot) = self.images.get(&file_id) {
            return match *slot {
                ImageSlot::Loaded(t, s, _) => Some((t, s)),
                ImageSlot::Failed => None,
            };
        }
        let free = self.restaged.remove(&file_id);
        let read = self.staged.contains_key(&file_id) || self.art.is_some();
        if read && !free && !self.may_decode() {
            return None;
        }
        let img = match self.staged.remove(&file_id) {
            Some(img) => Some(img),
            None => match self.read_image(file_id) {
                Poll::Ready(img) => img,
                Poll::Pending => return None,
            },
        };
        let (slot, got) = match img {
            Some(img) if rgba_len(img.width, img.height) == Some(img.rgba.len()) => {
                let size = [img.width, img.height];
                let tex = self.alloc(size, Arc::clone(&img.rgba));
                (ImageSlot::Loaded(tex, size, img), Some((tex, size)))
            }
            _ => (ImageSlot::Failed, None),
        };
        self.images.insert(file_id, slot);
        got
    }

    /// The controlled character's sex index: a composite item's icon is its
    /// geometry for it (`UiArt::set_icon_sex`).
    pub fn set_icon_sex(&mut self, sex: u8) {
        self.icon_sex = sex;
        if let Some(art) = self.art.as_mut() {
            art.set_icon_sex(sex);
        }
    }

    /// An item's UI icon from its model file with its dye
    /// (`UiArt::item_icon`); queues a [`GameUpload`] on first use. `None` if it
    /// cannot be read (remembered), or not this frame (the decode budget, a
    /// download).
    pub fn item_icon(
        &mut self,
        model_file: u32,
        dye: ui_art::ItemDye,
    ) -> Option<(TextureRef, [u32; 2])> {
        let key = (model_file, dye, self.icon_sex);
        if let Some(slot) = self.icons.get(&key) {
            return match *slot {
                ImageSlot::Loaded(t, s, _) => Some((t, s)),
                ImageSlot::Failed => None,
            };
        }
        if self.art.is_some() && !self.may_decode() {
            return None;
        }
        let img = match self.read_art(|art, window| {
            if window {
                art.poll_item_icon(model_file, dye).map(Result::ok)
            } else {
                Poll::Ready(art.item_icon(model_file, dye).ok())
            }
        }) {
            Poll::Ready(img) => img,
            Poll::Pending => return None,
        };
        let (slot, got) = match img {
            Some(img) if rgba_len(img.width, img.height) == Some(img.rgba.len()) => {
                let size = [img.width, img.height];
                let tex = self.alloc(size, Arc::clone(&img.rgba));
                (ImageSlot::Loaded(tex, size, img), Some((tex, size)))
            }
            _ => (ImageSlot::Failed, None),
        };
        self.icons.insert(key, slot);
        got
    }

    /// The decoded image behind [`Self::item_icon`] (its texels, for a crop),
    /// once it loaded.
    pub fn item_icon_image(
        &mut self,
        model_file: u32,
        dye: ui_art::ItemDye,
    ) -> Option<Arc<ui_art::UiImage>> {
        self.item_icon(model_file, dye)?;
        match self.icons.get(&(model_file, dye, self.icon_sex))? {
            ImageSlot::Loaded(_, _, img) => Some(Arc::clone(img)),
            ImageSlot::Failed => None,
        }
    }

    /// [`Self::item_icon`] (undyed) greyed ([`ui_art::UiImage::greyed`]),
    /// made once.
    pub fn item_icon_greyed(&mut self, model_file: u32) -> Option<(TextureRef, [u32; 2])> {
        // Apart from the colour ids' and hue keys: bit 29, then the sex.
        let key = (model_file, 0x2000_0000 | u32::from(self.icon_sex));
        if let Some(slot) = self.shifted.get(&key) {
            return match *slot {
                ImageSlot::Loaded(t, s, _) => Some((t, s)),
                ImageSlot::Failed => None,
            };
        }
        let base = self.item_icon_image(model_file, ui_art::ItemDye::default())?;
        let img = Arc::new(base.greyed());
        let size = [img.width, img.height];
        let tex = self.alloc(size, Arc::clone(&img.rgba));
        self.shifted.insert(key, ImageSlot::Loaded(tex, size, img));
        Some((tex, size))
    }

    /// `file_id` recoloured by colour id `color`
    /// ([`ui_art::UiImage::colour_shifted`]); queues a [`GameUpload`] on first
    /// use. `None` if the image cannot be read (remembered), or not this frame
    /// (the decode budget: the shift counts as a read; a download).
    pub fn image_colour_shifted(
        &mut self,
        file_id: u32,
        color: u32,
    ) -> Option<(TextureRef, [u32; 2])> {
        self.image_derived((file_id, color), |img| img.colour_shifted(color))
    }

    /// `file_id` with its colours adjusted by `hue` (radians) and `saturation`
    /// ([`ui_art::UiImage::hue_adjusted`]), as [`Self::image_colour_shifted`]
    /// caches and uploads it.
    pub fn image_hue_adjusted(
        &mut self,
        file_id: u32,
        [hue, saturation]: [f32; 2],
    ) -> Option<(TextureRef, [u32; 2])> {
        // Apart from the colour ids' keys (small numbers): the top bit set.
        let tag = 0x8000_0000 | (hue.to_bits() ^ saturation.to_bits().rotate_left(16)) >> 1;
        self.image_derived((file_id, tag), |img| img.hue_adjusted(hue, saturation))
    }

    /// (**OURS**): hero `number`'s numbered flag, cut
    /// from the flag sheet ([`flag_numbers::sheet_flag`]), made once.
    pub fn numbered_flag(&mut self, number: u8, on_marker: bool) -> Option<(TextureRef, [u32; 2])> {
        let digits = self.pixels(flag_numbers::DIGITS)?;
        let tag = 0x4000_0000 | u32::from(number) << 1 | u32::from(on_marker);
        self.image_derived((flag_numbers::FLAG_SHEET, tag), |sheet| {
            flag_numbers::sheet_flag(sheet, &digits, number, on_marker).unwrap_or_else(|| {
                ui_art::UiImage {
                    file_id: sheet.file_id,
                    width: 1,
                    height: 1,
                    rgba: vec![0; 4].into(),
                }
            })
        })
    }

    /// A derived image of `key.0` under `key`, made by `derive` once.
    fn image_derived(
        &mut self,
        key: (u32, u32),
        derive: impl FnOnce(&ui_art::UiImage) -> ui_art::UiImage,
    ) -> Option<(TextureRef, [u32; 2])> {
        let file_id = key.0;
        if let Some(slot) = self.shifted.get(&key) {
            return match *slot {
                ImageSlot::Loaded(t, s, _) => Some((t, s)),
                ImageSlot::Failed => None,
            };
        }
        if !self.may_decode() {
            return None;
        }
        let base = match self.held(file_id) {
            Some(img) => Some(img),
            None => match self.read_image(file_id) {
                Poll::Ready(img) => img,
                Poll::Pending => return None,
            },
        };
        let (slot, got) = match base {
            Some(img) if rgba_len(img.width, img.height) == Some(img.rgba.len()) => {
                let img = Arc::new(derive(&img));
                let size = [img.width, img.height];
                let tex = self.alloc(size, Arc::clone(&img.rgba));
                (ImageSlot::Loaded(tex, size, img), Some((tex, size)))
            }
            _ => (ImageSlot::Failed, None),
        };
        self.shifted.insert(key, slot);
        got
    }

    /// The texture-pack list changed: every image read from
    /// the art loader is dropped and its texture freed, so its next use
    /// reads it again (the loader forgets its own copies by
    /// `texmod_hook::generation`). Nothing without an art loader (a
    /// synthetic registry's images cannot be read again).
    pub fn forget_images(&mut self) {
        if self.art.is_none() {
            return;
        }
        let images = std::mem::take(&mut self.images);
        let shifted = std::mem::take(&mut self.shifted);
        for slot in images.into_values().chain(shifted.into_values()) {
            if let ImageSlot::Loaded(tex, _, _) = slot {
                self.frees.push(tex);
            }
        }
    }

    /// A new renderer holds none of this registry's textures (the shell's
    /// switch between hosts): every image, glyph band and scene target
    /// registers again on its next use, its upload queued, the white texel
    /// first; queued uploads and frees for the old renderer are dropped. What
    /// costs to read stays: the art loader, the decoded images, the glyph
    /// faces and heights, and the client strings. Ids are never reused.
    pub fn new_renderer(&mut self) {
        self.clock.1 = self.clock.1.wrapping_add(1);
        for (file_id, slot) in std::mem::take(&mut self.images) {
            match slot {
                ImageSlot::Loaded(_, _, img) => {
                    self.staged.insert(file_id, img);
                    self.restaged.insert(file_id);
                }
                ImageSlot::Failed => {
                    self.images.insert(file_id, ImageSlot::Failed);
                }
            }
        }
        // Icons register again from the art loader's cache, recoloured
        // images from the staged originals.
        self.icons.clear();
        self.shifted.clear();
        // The glyph bands are registered (kept), and only the old cache knows
        // them: they go with it instead of being uploaded again and kept for
        // good. Two frame ends return every band: those not drawn this
        // frame, then the rest.
        let mut old = std::mem::take(&mut self.sheets);
        let mut bands = old.end_frame();
        bands.extend(old.end_frame());
        for tex in bands {
            self.kept.remove(&tex);
        }
        self.scene_targets.clear();
        self.frees.clear();
        self.uploads = vec![white_upload()];
        // A registered texture's id is held by its caller: the same id again.
        for (&tex, (size, rgba, nearest)) in &self.kept {
            self.uploads.push(GameUpload {
                tex,
                size: *size,
                rgba: Arc::clone(rgba),
                nearest: *nearest,
                patch: None,
            });
        }
    }

    /// The time the frame being drawn took, seconds: the strings' sweep
    /// counts it at the frame's end ([`strings::SWEEP_AFTER`]).
    pub fn set_frame_time(&mut self, dt: f32) {
        self.frame_time = dt;
    }

    /// `(frames drained, renderers begun)`: a cached
    /// [`GameLayer`] run is reused only on the frame after its last draw and
    /// on the same renderer (its textures are then all still live).
    pub fn layer_clock(&self) -> (u64, u64) {
        self.clock
    }

    /// A reused layer run's glyph bands stay baked this frame,
    /// as if drawn (`textures` sorted).
    pub fn keep_textures(&mut self, textures: &[TextureRef]) {
        self.sheets.keep(textures);
    }

    /// A new texture id for a [`GameLayer`], no upload (the
    /// composition root renders into it).
    pub fn layer_texture(&mut self) -> TextureRef {
        let tex = TextureRef(self.next);
        self.next = self.next.saturating_add(1);
        tex
    }

    /// Reserves (once per `id` and size) a render-target texture for a scene
    /// (mechanism B). No upload is queued: the composition root renders
    /// into it. A new size for the same `id` frees the old target.
    pub fn scene_texture(&mut self, id: ViewportId, size: [u32; 2]) -> TextureRef {
        if let Some(&(tex, s)) = self.scene_targets.get(&id) {
            if s == size {
                return tex;
            }
            self.frees.push(tex);
        }
        let tex = TextureRef(self.next);
        self.next = self.next.saturating_add(1);
        self.scene_targets.insert(id, (tex, size));
        tex
    }

    /// An image's straight RGBA pixels, WITHOUT registering a texture or
    /// queuing an upload: cursor art goes to the OS, not the GPU. A staged
    /// (synthetic) image is cloned, not consumed. Not cached here. **Waits
    /// for a download** in a window too: its callers keep a `None`.
    pub fn pixels(&mut self, file_id: u32) -> Option<Arc<ui_art::UiImage>> {
        self.held(file_id)
            .or_else(|| self.art.as_mut().and_then(|a| a.image(file_id).ok()))
    }

    /// The decoded image held for `file_id`, staged or registered (a staged
    /// one leaves `staged` when it registers).
    fn held(&self, file_id: u32) -> Option<Arc<ui_art::UiImage>> {
        if let Some(img) = self.staged.get(&file_id) {
            return Some(Arc::clone(img));
        }
        match self.images.get(&file_id) {
            Some(ImageSlot::Loaded(_, _, img)) => Some(Arc::clone(img)),
            _ => None,
        }
    }

    /// A glyph face, cached by the requested key.
    pub fn face(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
    ) -> Option<Arc<ui_art::UiGlyphFace>> {
        let key = (language, size_step, face);
        if let Some(f) = self.faces.get(&key) {
            return f.clone();
        }
        let got = self
            .art
            .as_mut()
            .and_then(|a| a.face(language, size_step, face).ok());
        self.faces.insert(key, got.clone());
        self.faces_version = self.faces_version.wrapping_add(1);
        got
    }

    /// [`Self::face`] after loading the ranges that hold `chars`
    /// (`UiArt::face_covering`: a missed range is loaded then). The grown face
    /// replaces the cached one. A range that will not load keeps the face as it was; without an
    /// archive it is [`Self::face`].
    pub fn face_covering(
        &mut self,
        language: u32,
        size_step: i32,
        face: u32,
        chars: &[char],
    ) -> Option<Arc<ui_art::UiGlyphFace>> {
        let Some(art) = self.art.as_mut() else {
            return self.face(language, size_step, face);
        };
        match art.face_covering(language, size_step, face, chars) {
            Ok(got) => {
                let was = self
                    .faces
                    .insert((language, size_step, face), Some(Arc::clone(&got)));
                if !matches!(was, Some(Some(_))) {
                    self.faces_version = self.faces_version.wrapping_add(1);
                }
                Some(got)
            }
            Err(_) => self.face(language, size_step, face),
        }
    }

    /// Registers a texture (glyph bands) and queues its upload. The
    /// caller keeps the id, so the pixels are kept too: a new renderer gets
    /// the upload again under the same id (the card
    /// selection's cached specular drew an id the offscreen shot's new
    /// renderer never got, `UnknownUiTexture(User 1)`).
    pub fn register(&mut self, size: [u32; 2], rgba: Arc<[u8]>) -> TextureRef {
        self.register_with(size, rgba, false)
    }

    /// [`Self::register`], sampled nearest: one hard-edged square per texel
    /// (the Vanquish overlay's fog cells).
    pub fn register_nearest(&mut self, size: [u32; 2], rgba: Arc<[u8]>) -> TextureRef {
        self.register_with(size, rgba, true)
    }

    fn register_with(&mut self, size: [u32; 2], rgba: Arc<[u8]>, nearest: bool) -> TextureRef {
        let tex = self.alloc_with(size, Arc::clone(&rgba), nearest);
        self.kept.insert(tex, (size, rgba, nearest));
        tex
    }

    /// A new id with its upload queued (the registry's own images, which
    /// register again after a new renderer).
    fn alloc(&mut self, size: [u32; 2], rgba: Arc<[u8]>) -> TextureRef {
        self.alloc_with(size, rgba, false)
    }

    fn alloc_with(&mut self, size: [u32; 2], rgba: Arc<[u8]>, nearest: bool) -> TextureRef {
        let tex = TextureRef(self.next);
        self.next = self.next.saturating_add(1);
        self.uploads.push(GameUpload {
            tex,
            size,
            rgba,
            nearest,
            patch: None,
        });
        tex
    }

    /// Replaces registered texture `tex`'s pixels with `full` (its size
    /// unchanged) and queues only the rectangle `[x, y, w, h]` for upload:
    /// the Vanquish overlay's newly explored fog cells. `false` (nothing
    /// queued) for a texture not registered here, another size, or a
    /// rectangle outside it.
    pub fn patch(&mut self, tex: TextureRef, full: Arc<[u8]>, rect: [u32; 4]) -> bool {
        let Some((size, rgba, nearest)) = self.kept.get_mut(&tex) else {
            return false;
        };
        let [x, y, w, h] = rect;
        let fits = x.checked_add(w).is_some_and(|r| r <= size[0])
            && y.checked_add(h).is_some_and(|b| b <= size[1])
            && w > 0
            && h > 0
            && rgba_len(size[0], size[1]) == Some(full.len());
        if !fits {
            return false;
        }
        let row = |r: u32| -> Option<&[u8]> {
            let start = rgba_len(size[0], r.checked_add(y)?)?.checked_add(rgba_len(x, 1)?)?;
            full.get(start..start.checked_add(rgba_len(w, 1)?)?)
        };
        let mut sub = Vec::with_capacity(rgba_len(w, h).unwrap_or(0));
        for r in 0..h {
            let Some(bytes) = row(r) else {
                return false;
            };
            sub.extend_from_slice(bytes);
        }
        *rgba = full;
        let nearest = *nearest;
        self.uploads.push(GameUpload {
            tex,
            size: [w, h],
            rgba: sub.into(),
            nearest,
            patch: Some([x, y]),
        });
        true
    }

    /// The baked glyph-sheet cache (`text.rs`): one bake and upload per key.
    pub fn sheets(&mut self) -> &mut text::SheetCache {
        &mut self.sheets
    }

    /// The archive file ids of the UI images loaded (the Info
    /// window's "Loaded Textures by File"), in id order.
    pub fn image_file_ids(&self) -> Vec<u32> {
        self.images.keys().copied().collect()
    }

    /// Client-string states: controls ask here while drawing.
    pub fn strings(&mut self) -> &mut strings::Strings {
        &mut self.strings
    }

    /// [`WHITE`], for solid fills.
    pub fn white(&self) -> TextureRef {
        WHITE
    }

    /// Queues a texture release. The id is not reused. [`WHITE`] is never freed.
    pub fn free(&mut self, tex: TextureRef) {
        if tex == WHITE {
            return;
        }
        self.images
            .retain(|_, s| !matches!(s, ImageSlot::Loaded(t, _, _) if *t == tex));
        self.shifted
            .retain(|_, s| !matches!(s, ImageSlot::Loaded(t, _, _) if *t == tex));
        // A freed scene target is not handed out again (the ring frees
        // targets as cards leave view).
        self.scene_targets.retain(|_, (t, _)| *t != tex);
        self.kept.remove(&tex);
        self.frees.push(tex);
    }

    /// Face 0's cell heights per step (the chrome factor's input).
    pub fn heights(&self, language: u32) -> ui_art::FaceHeights {
        if let Some(a) = &self.art {
            return a.face_heights(language);
        }
        self.heights
            .get(&language)
            .or_else(|| self.heights.get(&0))
            .cloned()
            .unwrap_or(ui_art::FaceHeights {
                per_step: vec![12],
                base: 12,
            })
    }

    /// Ends a frame: bands the frame did not draw are freed
    /// (`SheetCache::end_frame`), string entries unasked for a sweep period
    /// are dropped (`Strings::end_frame`), the decode budget refills, then
    /// the queued uploads, frees and string requests are taken.
    pub(crate) fn drain(
        &mut self,
    ) -> (
        Vec<GameUpload>,
        Vec<TextureRef>,
        Vec<eden_client::ui_strings::StringKey>,
    ) {
        for tex in self.sheets.end_frame() {
            self.free(tex);
        }
        self.layouts.end_frame();
        self.clock.0 = self.clock.0.wrapping_add(1);
        self.strings.end_frame(self.frame_time);
        self.waiting = std::mem::take(&mut self.deferred);
        self.decodes_left = self.decode_budget.unwrap_or(0);
        (
            std::mem::take(&mut self.uploads),
            std::mem::take(&mut self.frees),
            self.strings.drain_requests(),
        )
    }
}

/// The [`WHITE`] texel's upload, queued first on every renderer.
fn white_upload() -> GameUpload {
    GameUpload {
        tex: WHITE,
        size: [1, 1],
        rgba: Arc::from([u8::MAX; 4].as_slice()),
        nearest: false,
        patch: None,
    }
}

fn rgba_len(w: u32, h: u32) -> Option<usize> {
    usize::try_from(w)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)?
        .checked_mul(4)
}

/// The art and markup types, owned by
/// `eden-client` so `eden-ui` never names `eden-assets`.
pub use eden_client::ui_art;

// The keyed windows' save → reload round trip.
#[cfg(test)]
mod layout_windows_tests;

// The HUD pieces' saved rows.
#[cfg(test)]
mod layout_hud_tests;

#[cfg(test)]
mod tests;
