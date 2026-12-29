//! The retained frame tree: rects in frame units, z-order, hit-test, pointer
//! capture, caption drag and grip resize, paint order.
//!
//! What the tree reproduces:
//!
//! - Hit: topmost in paint order wins; inside the frame rect AND its clip (the ancestors' rects),
//!   half-open as [`Rect::hit`] (the client).
//! - Press captures until release, whatever layer the pointer crosses (**OURS**).
//! - Click on release, inside (the control's own state machine; the tree reports
//!   `Release { inside }`).
//! - Caption moves, grips resize; threshold `dx² + dy² > 16` checked on every move; no snap; no
//!   screen clamp; the cursor itself is clamped to the screen (the client; **Eden's divergence**:
//!   [`KEEP_WINDOWS_IN_VIEW`](spec::KEEP_WINDOWS_IN_VIEW) keeps a top-level window inside the root
//!   on a drag and a re-scale).
//! - Resize: size floored at 10, then raised to the minimum; a left/top grip keeps the opposite
//!   edge (the client).
//! - Saved on drop: a window with a saved record KEEPS its anchors ([`layout::keep_anchor`]) (the
//!   game's dialog placement, not a re-derive on every save).
//! - A window at defaults (no record, or reset) derives its anchors on its first save
//!   ([`layout::to_placement`]) (**Assumed**).
//! - Frame opacity and fades ([`Tree::fade`], [`Tree::set_opacity`]): linear, ticked by
//!   [`Tree::advance`]; a frame draws at the product of its ancestors' opacities, and one whose
//!   byte `floor(255·k)` is 0 is hidden (draw, hit, hover) (the client).
//!
//! A window's hit elements lie INSIDE its frame rect. Children first, then ONE resize grip, a
//! [`GRIP_SIZE`](spec::GRIP_SIZE) box in the bottom-right corner, then the caption band. No
//! edge grips, and the skin overhang takes no clicks. **Assumed**: a press raises its top-level
//! window above its siblings.
//!
//! Input follows the client. **Not reproduced**: Escape
//! cancelling an item drag (no drag and drop yet), one-shot frame timers
//! (controls count down in [`Control::advance`]) and modal frames.
//! **Assumed**: every top-level window is the default dialog (a press on it
//! focuses its first tab stop; its tab scope is its whole subtree). Only a
//! dialog with the close box registers Escape ([`Control::escape_point`]).

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use super::cursor::{self, CursorKind, CursorTarget};
use super::inspect::TextSource;
use super::layout::{self, FramePosition, LayoutFile, ResizeMode, WindowKey, WindowPlacement};
use super::layout_engine::{ControlLayout, LayoutError, LayoutFrames};
use super::scale::{DeviceRect, Rect, UiScale, Unit};
use super::{DrawList, GameFrame, Resources, ViewportEvent, ViewportId};

/// A frame's id: its arena slot (low 32 bits) and the slot's generation
/// (high 32 bits). A removed frame's slot is reused under the next
/// generation, so a stale id resolves to nothing, never to the new frame.
/// `FrameId(0)` is the root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameId(pub u64);

#[allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    reason = "const fns: u32 halves of a u64, masked or shifted first"
)]
impl FrameId {
    /// The id of slot `slot` in generation `generation`.
    pub const fn new(slot: u32, generation: u32) -> Self {
        Self(((generation as u64) << 32) | slot as u64)
    }

    /// An id no frame of the tree has (generation 0, a slot far past any
    /// tree's): a key for something drawn outside the tree.
    pub const fn synthetic(slot: u32) -> Self {
        Self::new(slot, 0)
    }

    /// The arena slot.
    pub const fn slot(self) -> u32 {
        (self.0 & 0xffff_ffff) as u32
    }

    /// The slot's generation.
    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Which frames a hit search may stop at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// Every mouse-enabled frame (a move, a left press).
    Any,
    /// Frames that take the wheel ([`Control::takes_wheel`]).
    Wheel,
    /// Frames that take a right or middle press
    /// ([`Control::takes_other_buttons`]).
    OtherButton,
}
/// [`Tree::advance`] ticks at most this many seconds at once.
pub const MAX_TICK: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Element {
    Client,
    Caption,
    /// `x`: −1 left, 1 right, 0 none; `y`: −1 top, 1 bottom, 0 none.
    Grip {
        x: i8,
        y: i8,
    },
}

#[derive(Clone, Copy, Debug)]
enum Capture {
    Control {
        id: FrameId,
        inside: bool,
    },
    Nonclient {
        window: FrameId,
        element: Element,
        start: [Unit; 2],
        start_rect: Rect,
        active: bool,
    },
}

/// A HUD piece's preference-window id row and the placement its code
/// gives it ([`Tree::set_hud_key`]).
#[derive(Clone, Copy, Debug)]
struct HudSlot {
    key: WindowKey,
    /// The code's anchored placement (`None`: the fixed rect).
    default: Option<FramePosition>,
    /// Eden's frame beyond the client's rect `[left, top, right, bottom]`
    /// ([`Tree::set_hud_key_outset`]).
    outset: [Unit; 4],
}

#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent frame flags, not a mode
struct Node {
    parent: Option<FrameId>,
    children: Vec<FrameId>,
    rect: Rect,
    default_rect: Rect,
    control: Box<dyn Control>,
    enabled: bool,
    visible: bool,
    nonclient: Option<Nonclient>,
    window: Option<WindowKey>,
    /// Anchored placement against the parent's content rect; `None` = the fixed
    /// `rect` (the client's `LEFT | TOP` at the rect's own offsets).
    position: Option<FramePosition>,
    /// Content rect inset `[left, top, right, bottom]` from the frame rect;
    /// anchored children resolve inside it.
    inset: [Unit; 4],
    /// A window default kept against these parent edges ([`Tree::set_default_anchor`]).
    default_position: Option<FramePosition>,
    /// The authored code: a child is looked up by `(parent, code)`.
    code: Option<u32>,
    /// Authored frame name.
    name: Option<&'static str>,
    /// The frame's own cursor (`None` = default).
    cursor: Option<CursorKind>,
    /// Takes mouse input ([`Tree::set_mouse_enabled`]).
    mouse: bool,
    /// The frame's own minimum ([`Tree::set_min_size`]).
    min: [Unit; 2],
    /// [`Tree::set_credential_gate`]; `None` = not gated.
    gate: Option<CredentialGate>,
    /// The "is UI" flag ([`Tree::set_ui`]): hidden by
    /// [`Tree::set_ui_shown`]`(false)`.
    ui: bool,
    /// A top-level frame the game owns as a control (its HUD
    /// pieces, windows, GWToolbox's widgets), hidden by
    /// [`Tree::set_controls_hidden`]; `false` for a frame the cinematic draws
    /// ([`Tree::set_not_a_control`]).
    game_control: bool,
    /// Setting the frame's layer ([`Tree::set_layer`]); siblings paint by layer, then
    /// creation order.
    layer: i32,
    /// The frame's own opacity (1.0 at create).
    opacity: f32,
    /// A running [`Tree::fade`].
    fade: Option<Fade>,
}

/// [`Tree::fade`] flag: remove the frame when the fade ends.
pub const FADE_DESTROY: u32 = 0x1;
/// [`Tree::fade`] flag: give the frame the key focus when the fade ends.
pub const FADE_FOCUS: u32 = 0x2;
/// [`Tree::fade`] flag: start from the source opacity (without it the fade
/// continues from the frame's current opacity).
pub const FADE_FROM_SOURCE: u32 = 0x4;

/// A running fade (seconds, elapsed, flags, source, target).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    seconds: f32,
    elapsed: f32,
    flags: u32,
    source: f32,
    target: f32,
}

impl Fade {
    /// Elapsed time matching `opacity` on the source→target line: `seconds ·
    /// (opacity − source) / (target − source)`, or `seconds` when the line is
    /// flat or untimed.
    #[allow(clippy::float_cmp, reason = "the client's exact test")]
    fn elapsed_at(&self, opacity: f32) -> f32 {
        if self.seconds > 0.0 && self.target != self.source {
            self.seconds * ((opacity - self.source) / (self.target - self.source))
        } else {
            self.seconds
        }
    }
}

/// The alpha byte an effective opacity draws with (the floor of `k · 255`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "k clamped to 0..=1"
)]
fn opacity_byte(k: f32) -> u8 {
    (k.clamp(0.0, 1.0) * 255.0).floor() as u8
}

/// A credential-derived enable (the login button): open or closed. Its
/// `Debug` never shows which, so `Tree`'s derived `Debug` carries no bit.
#[derive(Clone, Copy)]
struct CredentialGate(bool);

impl std::fmt::Debug for CredentialGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CredentialGate(..)")
    }
}

/// The frame tree.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent tree states, not a mode
pub struct Tree {
    nodes: Vec<Option<Node>>,
    /// Each slot's generation, beside `nodes` ([`FrameId`]).
    generations: Vec<u32>,
    /// Empty slots a new frame takes before the arena grows.
    free: Vec<u32>,
    scale: UiScale,
    hovered: Option<FrameId>,
    capture: Option<Capture>,
    /// [`Tree::set_touch_slop`].
    touch_slop: Option<f32>,
    /// The finger on a scrolling view ([`finger`]).
    finger: Option<finger::Finger>,
    /// [`Tree::presses`].
    presses: (u32, [Unit; 2]),
    /// [`Tree::released`].
    released: Option<[Unit; 2]>,
    placements: LayoutFile,
    /// The mobile interface's places ([`Tree::set_mobile_places`]); `None`
    /// without it.
    mobile: Option<BTreeMap<WindowKey, Rect>>,
    /// The HUD pieces keyed by their preference-window id row
    /// ([`Tree::set_hud_key`]).
    hud: BTreeMap<FrameId, HudSlot>,
    /// The buttons held on the game view (a press no frame took:
    /// the root), `1 << index` ([`Tree::world_held`]).
    world_held: u8,
    /// Where a mouse look froze the pointer ([`Tree::look_point`]).
    look_at: Option<[Unit; 2]>,
    /// Windows whose restore keeps their own height
    /// ([`Tree::set_native_height`]).
    native_height: BTreeSet<FrameId>,
    /// The windows that snap to each other, by group
    /// ([`Tree::set_snap_group`]).
    snap_groups: BTreeMap<FrameId, u8>,
    /// The members a caption drag carries, with their rects at the press
    /// ([`snap`]).
    stack: Vec<(FrameId, Rect)>,
    /// The GWToolbox-layout windows that collapse to
    /// their caption ([`Tree::set_collapsible`]), and the collapsed ones
    /// with their full height ([`Tree::set_collapsed`]).
    collapsible: BTreeSet<FrameId>,
    collapsed: BTreeMap<FrameId, (Unit, Vec<(FrameId, bool)>)>,
    /// The windows whose subtrees draw with
    /// the toolbox look ([`Tree::set_toolbox_look`]).
    toolbox_look: BTreeSet<FrameId>,
    /// The windows closed (close box, Escape or [`Tree::close`]) since their
    /// host last asked ([`Tree::take_closed`]).
    closed: BTreeSet<FrameId>,
    /// The windows drawn without their title
    /// strip ([`Tree::set_titleless`]).
    titleless: BTreeSet<FrameId>,
    /// Each auto-resizing window's collapsed
    /// state when last sized ([`Tree::take_collapse_change`]).
    collapse_seen: BTreeMap<FrameId, bool>,
    /// The frames with a running fade ([`Tree::fade`]): the fade pass and
    /// [`Tree::next_tick`] visit these, not every frame ever made.
    fading: BTreeSet<FrameId>,
    /// The auto-sized windows' own resizable
    /// axes, kept for the restore ([`Tree::set_grips_off`]).
    grips_off: BTreeMap<FrameId, [bool; 2]>,
    /// The windows their caption (or
    /// body, titleless) does not move ([`Tree::set_move_locked`]).
    move_locked: BTreeSet<FrameId>,
    pointer: Option<[Unit; 2]>,
    /// Open popups, oldest first (drawn in this order, hit newest first).
    popups: Vec<Popup>,
    /// Modal frames, oldest first, each with the key focus it took
    /// ([`Tree::modal`]).
    modals: Vec<Modal>,
    /// Camera input queued for the composition root.
    viewport_events: Vec<ViewportEvent>,
    /// The last device-pixel pointer position, for [`ViewportEvent::Drag`] deltas.
    last_px: Option<[f32; 2]>,
    /// The last raised top-level frame ([`Tree::focused_window`]).
    active: Option<FrameId>,
    /// The KEYBOARD focus ([`Tree::key_focus`]), separate from `active`.
    key_focus: Option<FrameId>,
    /// A window's default buttons (Enter, Space) and cancel buttons (Esc),
    /// oldest first: every button create registers, and the newest shown,
    /// enabled one takes the key (a paged dialog's Next and Create, one shown
    /// at a time).
    default_buttons: BTreeMap<FrameId, Vec<FrameId>>,
    /// See `default_buttons`.
    cancel_buttons: BTreeMap<FrameId, Vec<FrameId>>,
    /// Seconds of [`Tree::advance`] so far (the double-click clock).
    clock: f64,
    /// The last press that could start a double click: button, device px, time.
    last_press: Option<(MouseButton, [f32; 2], f64)>,
    /// A primary press landed on a text box ([`Tree::take_text_tap`]).
    text_tap: bool,
    /// The frame each button's press went to, for its release.
    button_target: [Option<FrameId>; 3],
    /// The frame the last middle / secondary release went to: its clipboard
    /// request is drained too ([`Tree::take_clipboard_request`]; OURS, for a
    /// right-click copy).
    clipboard_from: Option<FrameId>,
    /// Message subscriptions: a set per message type.
    subs: BTreeMap<TypeId, BTreeSet<FrameId>>,
    /// Who took each held key's press (`None`: consumed by the tree itself);
    /// its release goes there.
    key_owner: BTreeMap<UiKey, Option<FrameId>>,
    /// Code layouts by frame ([`Tree::set_code_layout`]).
    code_layouts: BTreeMap<FrameId, ControlLayout>,
    /// [`Tree::batch_layout`]'s depth and the relayout and stale-popup check
    /// it holds.
    layout_held: Held,
    /// Whole-tree layout passes run ([`Tree::layout_passes`]).
    layout_passes: u64,
    /// A layout pass is due ([`Tree::settle_layout`]).
    layout_dirty: bool,
    /// [`Tree::set_close_on_escape`].
    close_on_escape: bool,
    /// The global UI blink phase ([`Tree::blink_on`]).
    blink_on: bool,
    /// Seconds since the phase last flipped.
    blink_time: f32,
    /// The current screen ([`Tree::set_screen`]): the root's bottom child.
    screen: Option<FrameId>,
    /// The OS caps-lock toggle ([`Tree::set_caps_lock`]).
    caps_lock: bool,
    /// Whether the UI is shown ([`Tree::set_ui_shown`]).
    ui_shown: bool,
    /// Ctrl+Shift+H's own hiding of the UI ([`Tree::set_interface_hidden`]).
    interface_hidden: bool,
    /// Whether the game's controls are hidden ([`Tree::set_controls_hidden`]).
    controls_hidden: bool,
    /// (OURS): [`Tree::set_hud_kept`]'s names.
    hud_kept: Option<&'static [&'static str]>,
    /// A drag source's cursor over everything ([`Tree::set_drag_cursor`]).
    drag_cursor: Option<CursorKind>,
}

/// The global blink phase flips once more than this many seconds have
/// passed: a 1 s period, half on.
pub const BLINK_HALF_PERIOD: f32 = 0.5;

/// A frame's children by code, whether shown and their native size, for the layout
/// engine.
struct TreeFrames<'a> {
    tree: &'a Tree,
    parent: FrameId,
}

impl LayoutFrames for TreeFrames<'_> {
    fn shown(&self, code: u32) -> Option<bool> {
        self.tree
            .child(self.parent, code)
            .map(|c| self.tree.visible(c))
    }

    // **Not reproduced**: the per-control native size; the minimum size stands
    // in.
    fn native_size(&self, code: u32, _avail: [Unit; 2]) -> [Unit; 2] {
        self.tree
            .child(self.parent, code)
            .map_or([0.0; 2], |c| self.tree.min_size(c))
    }
}

/// [`Tree::batch_layout`]'s state.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// Nested batches open.
    depth: u32,
    /// The stale-popup check was asked for inside the batch.
    popups: bool,
}

/// An open popup: its frame, the frame it drops from, and that frame's
/// absolute rect when it opened (a move or resize of the owner closes it).
#[derive(Clone, Copy, Debug)]
struct Popup {
    id: FrameId,
    owner: FrameId,
    anchor: Rect,
}

/// One modal frame and the key focus its creation took
/// (creating a modal frame takes the focus; destroying it gives the focus
/// back).
#[derive(Clone, Copy, Debug)]
struct Modal {
    frame: FrameId,
    focus: Option<FrameId>,
}

const ROOT: FrameId = FrameId(0);

#[cfg(test)]
thread_local! {
    /// How many frames this thread's clock visited (a test of its cost).
    static CLOCK_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether `id` names a frame of the arena `nodes` / `generations`.
fn is_live(nodes: &[Option<Node>], generations: &[u32], id: FrameId) -> bool {
    let Ok(i) = usize::try_from(id.slot()) else {
        return false;
    };
    generations.get(i) == Some(&id.generation()) && nodes.get(i).is_some_and(Option::is_some)
}

impl Tree {
    /// A tree holding only the root, sized to the logical screen.
    pub fn new(scale: UiScale) -> Self {
        let rect = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
        let root = Node {
            parent: None,
            children: Vec::new(),
            rect,
            default_rect: rect,
            control: Box::new(Root),
            enabled: true,
            visible: true,
            nonclient: None,
            window: None,
            position: None,
            inset: [0.0; 4],
            default_position: None,
            code: None,
            name: None,
            cursor: None,
            mouse: true,
            min: [0.0, 0.0],
            gate: None,
            ui: true,
            game_control: true,
            layer: 0,
            opacity: 1.0,
            fade: None,
        };
        Self {
            nodes: vec![Some(root)],
            generations: vec![0],
            free: Vec::new(),
            scale,
            hovered: None,
            capture: None,
            touch_slop: None,
            finger: None,
            presses: (0, [0.0; 2]),
            released: None,
            placements: LayoutFile::default(),
            mobile: None,
            hud: BTreeMap::new(),
            world_held: 0,
            look_at: None,
            native_height: BTreeSet::new(),
            snap_groups: BTreeMap::new(),
            stack: Vec::new(),
            collapsible: BTreeSet::new(),
            collapsed: BTreeMap::new(),
            toolbox_look: BTreeSet::new(),
            closed: BTreeSet::new(),
            titleless: BTreeSet::new(),
            collapse_seen: BTreeMap::new(),
            fading: BTreeSet::new(),
            grips_off: BTreeMap::new(),
            move_locked: BTreeSet::new(),
            pointer: None,
            popups: Vec::new(),
            modals: Vec::new(),
            viewport_events: Vec::new(),
            last_px: None,
            active: None,
            key_focus: None,
            default_buttons: BTreeMap::new(),
            cancel_buttons: BTreeMap::new(),
            clock: 0.0,
            last_press: None,
            text_tap: false,
            button_target: [None; 3],
            clipboard_from: None,
            subs: BTreeMap::new(),
            key_owner: BTreeMap::new(),
            code_layouts: BTreeMap::new(),
            layout_held: Held::default(),
            layout_passes: 0,
            layout_dirty: false,
            close_on_escape: true,
            blink_on: true,
            blink_time: 0.0,
            screen: None,
            caps_lock: false,
            ui_shown: true,
            drag_cursor: None,
            interface_hidden: false,
            controls_hidden: false,
            hud_kept: None,
        }
    }

    /// The OS caps-lock toggle state, fed by the composition root from the
    /// platform (never from typed text). A change is told to the focused
    /// control ([`Control::caps_lock`]).
    pub fn set_caps_lock(&mut self, on: bool) {
        if self.caps_lock == on {
            return;
        }
        self.caps_lock = on;
        if let Some(f) = self.key_focus() {
            self.call(f, |c, v| c.caps_lock(v, on));
        }
    }

    /// The last [`Self::set_caps_lock`] state.
    pub fn caps_lock(&self) -> bool {
        self.caps_lock
    }

    /// Replaces the whole UI with a new screen (the pregame switch, login →
    /// character select → login). First
    /// [`Self::clear_screen`] tears the old one down; then `spec` is added as
    /// the root's only child, anchored to all four screen edges (so it
    /// follows a resize and a re-scale), `build` adds its children and sets
    /// its focus, default and cancel buttons, and finally hover is re-taken
    /// at the pointer, so the frame under a still pointer lights without a
    /// move. `spec.rect` is ignored: the screen is the root's rect.
    ///
    /// The screen stays the root's bottom child: a press on it activates it
    /// but never raises it over a dialog the screen opened (a top-level
    /// frame added later, which the next switch removes with it).
    ///
    /// Returns the screen and the notifies the teardown raised.
    /// **Assumed**: the screen change applies the tree's own cancel rules to
    /// everything.
    pub fn set_screen(
        &mut self,
        spec: FrameSpec,
        build: impl FnOnce(&mut Tree, FrameId),
    ) -> (FrameId, Vec<Notify>) {
        let mut out = self.clear_screen();
        let full = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let edges = layout::frame_flags::LEFT
            | layout::frame_flags::RIGHT
            | layout::frame_flags::TOP
            | layout::frame_flags::BOTTOM;
        let id = self.add_anchored(ROOT, FrameSpec { rect: full, ..spec }, edges);
        self.screen = Some(id);
        build(self, id);
        if let Some(p) = self.pointer {
            self.on_move(p, &mut out);
        }
        self.drop_gated(&mut out);
        (id, out)
    }

    /// Tears down every frame under the root (the screen and whatever it
    /// opened) by [`Self::remove`]: every capture is cancelled as
    /// [`Self::cancel_pointer`] does (so no click completes across the
    /// switch), popups close, the focused control hears `focus_changed(false)`
    /// before it is dropped, hover leaves, and the double-click memory is
    /// forgotten. A key held across it is consumed on release and never
    /// reaches the next screen. Returns the notifies.
    pub fn clear_screen(&mut self) -> Vec<Notify> {
        let mut out = self.cancel_pointer();
        self.set_hover(None, &mut out);
        for c in self.children(ROOT).to_vec() {
            self.remove(c);
        }
        self.screen = None;
        self.active = None;
        self.last_press = None;
        out
    }

    /// The current screen ([`Self::set_screen`]), if any.
    pub fn screen(&self) -> Option<FrameId> {
        self.screen
    }

    /// The root frame.
    pub fn root(&self) -> FrameId {
        ROOT
    }

    /// The current scale.
    pub fn scale(&self) -> &UiScale {
        &self.scale
    }

    fn node(&self, id: FrameId) -> Option<&Node> {
        self.nodes.get(self.live(id)?).and_then(Option::as_ref)
    }

    fn node_mut(&mut self, id: FrameId) -> Option<&mut Node> {
        let i = self.live(id)?;
        self.nodes.get_mut(i).and_then(Option::as_mut)
    }

    /// `id`'s slot when the slot is still in `id`'s generation (its frame
    /// may have been removed; [`Self::node`] tells).
    fn live(&self, id: FrameId) -> Option<usize> {
        let i = usize::try_from(id.slot()).ok()?;
        (self.generations.get(i) == Some(&id.generation())).then_some(i)
    }

    /// The id of the frame in slot `i` now.
    fn id_at(&self, i: usize) -> FrameId {
        let slot = u32::try_from(i).unwrap_or(u32::MAX);
        FrameId::new(slot, self.generations.get(i).copied().unwrap_or(0))
    }

    /// Puts `node` in a free slot, else a new one; its id.
    fn alloc(&mut self, node: Node) -> FrameId {
        if let Some(slot) = self.free.pop()
            && let Ok(i) = usize::try_from(slot)
            && let Some(cell) = self.nodes.get_mut(i)
        {
            *cell = Some(node);
            return self.id_at(i);
        }
        let i = self.nodes.len();
        self.nodes.push(Some(node));
        self.generations.push(0);
        self.id_at(i)
    }

    /// Frees the slots of `ids` (removed frames): each moves to its next
    /// generation and is reused; one whose generation would wrap is never
    /// reused, so no id ever names two frames.
    fn release(&mut self, ids: &[FrameId]) {
        for &id in ids {
            let Some(i) = self.live(id) else { continue };
            if self.nodes.get(i).is_some_and(Option::is_some) {
                continue;
            }
            let Some(g) = self.generations.get_mut(i) else {
                continue;
            };
            let Some(next) = g.checked_add(1) else {
                continue;
            };
            *g = next;
            self.free.push(id.slot());
        }
    }

    /// Runs `f`, then the stale-popup check once when `f` asked for it.
    /// The layout is lazy ([`Self::settle_layout`]), so a window placing
    /// many rows costs one pass however it sets them; the batch only holds
    /// the popup check. Batches nest; the outermost one checks.
    pub fn batch_layout<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.layout_held.depth = self.layout_held.depth.saturating_add(1);
        let out = f(self);
        self.layout_held.depth = self.layout_held.depth.saturating_sub(1);
        if self.layout_held.depth == 0 && std::mem::take(&mut self.layout_held).popups {
            self.close_stale_popups();
        }
        out
    }

    /// The whole-tree layout passes run so far (a counter for measuring:
    /// per frame, the difference).
    #[must_use]
    pub const fn layout_passes(&self) -> u64 {
        self.layout_passes
    }

    /// A rect, inset, anchor, minimum, code layout or visibility changed:
    /// the tree is due a layout pass. The pass is lazy: it runs at
    /// [`Self::settle_layout`] (the input, the paint, the frame's advance),
    /// and a read before it resolves the frames it asks for through their
    /// parents ([`Self::placed`]), so every read sees the laid rects.
    fn relayout(&mut self) {
        self.layout_dirty = true;
    }

    /// Runs the layout pass the tree is due, if any.
    pub fn settle_layout(&mut self) {
        if std::mem::take(&mut self.layout_dirty) {
            self.layout_pass();
        }
    }

    /// `id`'s parent-relative rect as the layout pass places it: the stored
    /// rect once laid; while a pass is due, its anchor or its parent's code
    /// layout resolved against its parent's own placed rect (the pass's
    /// rule, [`Self::layout_pass`]), nothing stored.
    #[expect(
        clippy::many_single_char_names,
        reason = "layout maths in the usual x, y, w, h, l, t, r, b names"
    )]
    pub(super) fn placed(&self, id: FrameId) -> Option<Rect> {
        let n = self.node(id)?;
        if !self.layout_dirty {
            return Some(n.rect);
        }
        let Some(parent) = n.parent else {
            return Some(n.rect);
        };
        let Some(pn) = self.node(parent) else {
            return Some(n.rect);
        };
        let prect = self.placed(parent).unwrap_or(pn.rect);
        let [l, t, r, b] = pn.inset;
        let size = [(prect.w - l - r).max(0.0), (prect.h - t - b).max(0.0)];
        let mut rect = n.rect;
        if let Some(pos) = n.position {
            let anchored = self.anchored(id, pos, size, [l, t]);
            if anchored.is_finite() {
                rect = anchored;
            }
        }
        if let Some(layout) = self.code_layouts.get(&parent) {
            let frames = TreeFrames { tree: self, parent };
            let content = Rect::new(l, t, size[0], size[1]);
            let laid = layout.size(content, &frames).unwrap_or_default();
            if let Some(p) = laid
                .iter()
                .find(|p| p.rect.is_finite() && self.child(parent, p.id) == Some(id))
            {
                rect = p.rect;
            }
        }
        Some(rect)
    }

    /// Frame `c`'s rect from its anchor `pos` in a parent content of `size`
    /// at the parent's content inset `[l, t]`. A frame raised to its minimum
    /// keeps the y-up origin: the left and bottom edges (assumed, as
    /// `layout::resolve`).
    fn anchored(&self, c: FrameId, pos: FramePosition, size: [Unit; 2], [l, t]: [Unit; 2]) -> Rect {
        let resolved = pos.resolve(size);
        let min = self.min_size(c);
        let width = resolved.w.max(min[0]);
        let height = resolved.h.max(min[1]);
        Rect::new(
            resolved.x + l,
            resolved.bottom() - height + t,
            width,
            height,
        )
    }

    /// Re-resolves every anchored frame, parents first.
    fn layout_pass(&mut self) {
        self.layout_dirty = false;
        self.layout_passes = self.layout_passes.wrapping_add(1);
        let mut stack = vec![ROOT];
        stack.extend(self.popups.iter().map(|p| p.id));
        while let Some(id) = stack.pop() {
            let Some(n) = self.node(id) else { continue };
            let size = self.content_size(id);
            let [l, t, _, _] = n.inset;
            let children = n.children.clone();
            for c in children {
                if let Some(cn) = self.node(c)
                    && let Some(pos) = cn.position
                {
                    let rect = self.anchored(c, pos, size, [l, t]);
                    if rect.is_finite()
                        && let Some(cn) = self.node_mut(c)
                    {
                        cn.rect = rect;
                    }
                }
                stack.push(c);
            }
            // The code layout places after the anchors, so it wins; the
            // children pop later and see their new rects.
            let content = Rect::new(l, t, size[0], size[1]);
            let placed = self.code_layouts.get(&id).map(|layout| {
                let frames = TreeFrames {
                    tree: self,
                    parent: id,
                };
                // Validated in `set_code_layout`.
                layout.size(content, &frames).unwrap_or_default()
            });
            for p in placed.unwrap_or_default() {
                if let Some(c) = self.child(id, p.id)
                    && p.rect.is_finite()
                    && let Some(cn) = self.node_mut(c)
                {
                    cn.rect = p.rect;
                }
            }
        }
    }

    /// Gives `frame` a code layout, filled by the window: on every relayout
    /// (resize, re-scale, restore) it places the children whose codes it names
    /// ([`Self::set_identity`]), after the anchors, so it wins over an anchored
    /// position. `None` removes it.
    ///
    /// # Errors
    ///
    /// The layout's [`ControlLayout::validate`] error; nothing is stored.
    pub fn set_code_layout(
        &mut self,
        frame: FrameId,
        layout: Option<ControlLayout>,
    ) -> Result<(), LayoutError> {
        // The children keep where the old layout put them (a removed
        // layout leaves them there): laid before it changes.
        self.settle_layout();
        match layout {
            Some(l) => {
                l.validate()?;
                self.code_layouts.insert(frame, l);
            }
            None => {
                self.code_layouts.remove(&frame);
            }
        }
        self.relayout();
        Ok(())
    }

    /// Adds a frame on top of its siblings. A window with a saved placement
    /// takes it. An unknown parent adds under the root.
    pub fn add(&mut self, parent: FrameId, spec: FrameSpec) -> FrameId {
        let parent = if self.node(parent).is_some() {
            parent
        } else {
            ROOT
        };
        // A skinned window's client border is its content inset.
        let inset = spec.control.client_border().unwrap_or([0.0; 4]);
        let modal = spec.modal;
        let button_style = spec.control.button_style();
        let id = self.alloc(Node {
            parent: Some(parent),
            children: Vec::new(),
            rect: spec.rect,
            default_rect: spec.rect,
            control: spec.control,
            enabled: spec.enabled,
            visible: true,
            nonclient: spec.nonclient,
            window: spec.window,
            position: None,
            inset,
            default_position: None,
            code: None,
            name: None,
            cursor: None,
            mouse: true,
            min: [0.0, 0.0],
            gate: None,
            ui: true,
            game_control: true,
            layer: 0,
            opacity: 1.0,
            fade: None,
        });
        self.link(parent, id);
        if let Some(key) = self.node(id).and_then(|n| n.window) {
            self.opened(id, key);
        }
        self.place_window(id);
        // A new button registers its keys by style.
        if button_style & super::widgets::button::style::DEFAULT != 0 {
            self.default_buttons.entry(parent).or_default().push(id);
        }
        if button_style & super::widgets::button::style::CANCEL != 0 {
            self.cancel_buttons.entry(parent).or_default().push(id);
        }
        if modal {
            // The focus is kept for the modal frame's removal, then cleared.
            self.modals.push(Modal {
                frame: id,
                focus: self.key_focus,
            });
            self.set_key_focus(None);
        }
        id
    }

    /// Links `id` into `parent`'s children before the first sibling of a HIGHER
    /// layer, so siblings run by (layer, link order); they paint in that list
    /// order, and the hit test walks it from the top.
    fn link(&mut self, parent: FrameId, id: FrameId) {
        let layer = self.node(id).map_or(0, |n| n.layer);
        let at = self.node(parent).map(|p| {
            p.children
                .iter()
                .position(|c| self.node(*c).is_some_and(|n| n.layer > layer))
                .unwrap_or(p.children.len())
        });
        if let (Some(at), Some(p)) = (at, self.node_mut(parent)) {
            p.children.insert(at, id);
        }
    }

    /// Setting the frame's layer: frame `id` paints and hit-tests with its siblings by
    /// layer (default 0; lower is under), then by creation or raise order.
    /// A change re-links it last among its new layer (as a fresh link; **Assumed**:
    /// the client re-links the same way). The root has no siblings and keeps 0.
    pub fn set_layer(&mut self, id: FrameId, layer: i32) {
        let Some(parent) = self.node(id).and_then(|n| n.parent) else {
            return;
        };
        let Some(n) = self.node_mut(id) else { return };
        if n.layer == layer {
            return;
        }
        n.layer = layer;
        if let Some(p) = self.node_mut(parent) {
            p.children.retain(|c| *c != id);
        }
        self.link(parent, id);
    }

    /// Frame `id`'s layer ([`Self::set_layer`]); 0 for an unknown frame.
    pub fn layer(&self, id: FrameId) -> i32 {
        self.node(id).map_or(0, |n| n.layer)
    }

    /// Removes a frame and its subtree, dropping every control in it. The
    /// root cannot be removed. Nothing of the subtree survives it:
    /// a capture inside it is cancelled (the
    /// control hears its release with `inside` false first), the keyboard
    /// focus inside it is cleared (`focus_changed(false)` first), hover
    /// inside it is dropped, popups it owns close, its default and cancel
    /// buttons, subscriptions and code layouts go, and queued camera events
    /// for its viewports are dropped. A key held on one of its frames keeps
    /// that (stale: its slot is reused only under a new generation) id as its
    /// owner, so its release is consumed and delivered to nobody. The
    /// subtree's slots are freed for new frames.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass per table the subtree is listed in"
    )]
    pub fn remove(&mut self, id: FrameId) {
        if id == ROOT || self.node(id).is_none() {
            return;
        }
        // A remembered dialog's close clears its row's visible bit, but not
        // on the mobile interface ([`Self::opened`]).
        if self.mobile.is_none()
            && let Some(key) = self
                .node(id)
                .and_then(|n| n.window)
                .filter(|&k| layout::is_remembered_dialog(k))
        {
            self.write_row_visible(key, false);
        }
        let under = |t: &Tree, f: FrameId| t.is_under(f, id);
        if let Some(i) = self
            .popups
            .iter()
            .position(|p| p.id != id && under(self, p.owner))
        {
            self.close_popups_from(i);
        }
        let _ = self.cancel_captures(under);
        if self.key_focus.is_some_and(|f| under(self, f)) {
            self.set_key_focus(None);
        }
        let mut cameras = BTreeSet::new();
        let mut stack = vec![id];
        while let Some(f) = stack.pop() {
            cameras.extend(self.camera_viewport(f));
            stack.extend(self.children(f));
        }
        self.viewport_events.retain(|e| !cameras.contains(&e.id()));
        if let Some(parent) = self.node(id).and_then(|n| n.parent)
            && let Some(p) = self.node_mut(parent)
        {
            p.children.retain(|c| *c != id);
        }
        let mut stack = vec![id];
        let mut freed = Vec::new();
        while let Some(f) = stack.pop() {
            if let Some(i) = self.live(f)
                && let Some(n) = self.nodes.get_mut(i).and_then(Option::take)
            {
                stack.extend(n.children);
                freed.push(f);
            }
            self.hud.remove(&f);
            self.native_height.remove(&f);
            self.collapsible.remove(&f);
            self.collapsed.remove(&f);
            self.toolbox_look.remove(&f);
            self.closed.remove(&f);
            self.titleless.remove(&f);
            self.collapse_seen.remove(&f);
            self.fading.remove(&f);
            self.grips_off.remove(&f);
            self.move_locked.remove(&f);
            self.snap_groups.remove(&f);
            self.stack.retain(|&(s, _)| s != f);
        }
        if self.hovered.is_some_and(|h| self.node(h).is_none()) {
            self.hovered = None;
        }
        let captured = match self.capture {
            Some(Capture::Control { id, .. }) => Some(id),
            Some(Capture::Nonclient { window, .. }) => Some(window),
            None => None,
        };
        if captured.is_some_and(|c| self.node(c).is_none()) {
            self.capture = None;
        }
        let (nodes, generations) = (&self.nodes, &self.generations);
        let alive = |id: &FrameId| is_live(nodes, generations, *id);
        self.popups.retain(|p| alive(&p.id));
        // A removed modal gives back the focus it took (the newest removed
        // one's, when a subtree held several).
        let mut restore = None;
        self.modals.retain(|m| {
            let kept = alive(&m.frame);
            if !kept {
                restore = Some(m.focus);
            }
            kept
        });
        if self.active.is_some_and(|a| self.node(a).is_none()) {
            self.active = None;
        }
        if self.key_focus.is_some_and(|f| self.node(f).is_none()) {
            self.key_focus = None;
        }
        for table in [&mut self.default_buttons, &mut self.cancel_buttons] {
            table.retain(|w, buttons| {
                buttons.retain(alive);
                alive(w) && !buttons.is_empty()
            });
        }
        for slot in self
            .button_target
            .iter_mut()
            .chain(std::iter::once(&mut self.clipboard_from))
        {
            if slot.is_some_and(|f| !alive(&f)) {
                *slot = None;
            }
        }
        for set in self.subs.values_mut() {
            set.retain(alive);
        }
        self.code_layouts.retain(|f, _| alive(f));
        self.release(&freed);
        if let Some(focus) = restore {
            self.set_key_focus(focus);
        }
    }

    /// The frame's drawn skin extent (absolute frame units), if its control
    /// reports one ([`Control::skin_rect`]).
    pub fn skin_rect(&self, id: FrameId) -> Option<Rect> {
        let frame = self.abs_rect(id)?;
        self.node(id)?.control.skin_rect(frame)
    }

    /// The frame's resize-grip hit regions, absolute frame units, from the same
    /// code the hit-test uses (empty for a frame that is not resizable). Note a
    /// child covering a region still wins the hit there.
    pub fn grip_rects(&self, id: FrameId) -> Vec<Rect> {
        let Some(n) = self.node(id) else {
            return Vec::new();
        };
        let Some(abs) = self.abs_rect(id) else {
            return Vec::new();
        };
        self.regions(id, n, abs)
            .into_iter()
            .map(|(r, _)| r)
            .collect()
    }

    /// The frame's control yields a borderless window's drag strip
    /// ([`Control::yields_drag_strip`]).
    pub fn yields_drag_strip(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.control.yields_drag_strip())
    }

    /// Whether the frame is resizable in x and in y (its `Nonclient`).
    pub fn resizable(&self, id: FrameId) -> [bool; 2] {
        self.node(id)
            .and_then(|n| n.nonclient)
            .map_or([false, false], |nc| nc.resizable)
    }

    /// Depth below the root (the root is 0).
    pub fn depth(&self, id: FrameId) -> u16 {
        let mut d: u16 = 0;
        let mut cur = self.parent(id);
        while let Some(p) = cur {
            d = d.saturating_add(1);
            cur = self.parent(p);
        }
        d
    }

    /// Moves `id`'s top-level ancestor (a child of the root) to the top.
    pub fn raise_top_level(&mut self, id: FrameId) {
        let mut cur = id;
        while let Some(p) = self.node(cur).and_then(|n| n.parent) {
            if p == ROOT {
                break;
            }
            cur = p;
        }
        if cur == ROOT {
            return;
        }
        // The screen stays under the dialogs it opened (`set_screen`).
        let is_screen = self.screen == Some(cur);
        // A popup is not one of the root's children: it already draws last.
        let Some(r) = self.node_mut(ROOT) else { return };
        if !r.children.contains(&cur) {
            return;
        }
        if !is_screen {
            // To the top of its own layer: a raise never crosses layers.
            r.children.retain(|c| *c != cur);
            self.link(ROOT, cur);
            self.raise_stack(cur);
        }
        self.active = Some(cur);
    }

    /// Seconds until some shown, enabled control next needs
    /// [`Self::advance`] (the smallest [`Control::next_tick`]); `None` when
    /// nothing is timed, so the composition root can sleep until input.
    pub fn next_tick(&self) -> Option<f32> {
        // A focused text control shows the caret: the next flip is timed.
        let blink = self
            .key_focus_takes_text()
            .then(|| (BLINK_HALF_PERIOD - self.blink_time).max(0.0));
        // A running fade changes the opacity every frame.
        let fading = (!self.fading.is_empty()).then_some(0.0);
        // A finger down is timed, and its speed sampled.
        let finger = self.finger.is_some().then_some(0.0);
        self.paint_order()
            .into_iter()
            .filter(|f| self.shown(*f) && self.enabled(*f))
            .filter_map(|f| self.node(f)?.control.next_tick())
            .map(|s| s.max(0.0))
            .chain(blink)
            .chain(fading)
            .chain(finger)
            .reduce(f32::min)
    }

    /// The client's ONE global UI blink phase: [`Self::advance`] adds `dt`, and once more than
    /// [`BLINK_HALF_PERIOD`] has passed it flips and restarts (the overshoot is dropped). A
    /// keyboard-focus change turns it on and restarts it; typing does not. Controls read it as
    /// [`FrameView::caret_on`](control::FrameView::caret_on).
    pub fn blink_on(&self) -> bool {
        self.blink_on
    }

    /// Advances the tree's clock by `dt` seconds (negative or NaN count as 0,
    /// and at most [`MAX_TICK`])
    /// and ticks every shown, enabled frame in paint order
    /// ([`Control::advance`]). Call once per frame, before [`Self::frame`].
    /// The clock also times double clicks.
    pub fn advance(&mut self, dt: f32) -> Vec<Notify> {
        // A stall longer than this is ticked as this: a control's catch-up
        // loop must not run unbounded.
        let dt = if dt.is_nan() {
            0.0
        } else {
            dt.clamp(0.0, MAX_TICK)
        };
        self.clock += f64::from(dt);
        self.blink_time += dt;
        if self.blink_time > BLINK_HALF_PERIOD {
            self.blink_on = !self.blink_on;
            self.blink_time = 0.0;
        }
        self.advance_fades(dt);
        // The controls tick at their laid rects.
        self.settle_layout();
        let mut out = Vec::new();
        self.finger_tick(dt, &mut out);
        // A hidden frame and all under it take no tick ([`Self::call`]): not
        // even visited, as an open window's unshown pages are most of a tree.
        for id in self.paint_order_into(|n| n.visible) {
            #[cfg(test)]
            CLOCK_VISITS.set(CLOCK_VISITS.get().saturating_add(1));
            if let Some(Some(n)) = self.call(id, |c, v| c.advance(v, dt)) {
                out.push(n);
            }
        }
        self.close_stale_popups();
        self.drop_gated(&mut out);
        out
    }
}

// The input types (`input`).
pub mod input;
// The control trait and view (`control`).
pub mod control;
// The frame spec and window-chrome constants (`spec`).
pub mod spec;
// The window-chrome methods of Tree.
mod window;
// The visibility methods of Tree.
mod visibility;
// The identity, lookup and rect methods of Tree.
mod query;
// The message-subscription methods of Tree.
mod messages;
// The popup methods of Tree.
mod popup;
// The opacity / fade methods of Tree.
mod fade;
// The hit-test / hover methods of Tree.
mod hit;
// The pointer-input methods of Tree.
mod pointer;
// A finger on a scrolling view (`finger`).
pub mod finger;
// The keyboard / focus methods of Tree.
mod keys;
// The placement methods of Tree.
mod placement;
// The snap groups (`snap`).
pub mod snap;
// The paint methods of Tree.
mod paint;
pub use paint::AloneInk;
// The frame geometry (`geometry`).
mod geometry;
pub use geometry::{PLACE_GRIP_HALF, frame_name_hash};
use geometry::{
    cap_size, caption_rect, child_origin, client_rect, draw_child_clip, element_target, grip_at,
    grip_in_view, grip_regions, own_clip, place_regions, resize,
};

use control::{Control, Root};
use input::{MouseButton, Notify, UiKey};
use spec::{FrameSpec, Nonclient};

#[cfg(test)]
mod tests;
