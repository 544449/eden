//! The control side of a frame: the view a control is handed, the `Control` trait and
//! the root's control.

use std::any::Any;

use super::{
    super::{
        CursorKind, DrawList, Resources, UiSound, ViewportId,
        inspect::TextSource,
        scale::{Rect, UiScale, Unit},
    },
    FrameId,
    input::{
        ButtonEvent, ClipboardRequest, FrameEvent, KeyEvent, KeyOutcome, MouseButton, Notify,
        Swipe, Swipes,
    },
};

/// A frame as its control sees it for one draw or event.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent observable states, not a mode
pub struct FrameView<'a> {
    /// The frame.
    pub id: FrameId,
    /// Absolute rect, frame units.
    pub rect: Rect,
    /// The ancestors' rects intersected, frame units.
    pub clip: Rect,
    /// Under the pointer (enabled or not), or captured with the pointer inside.
    pub hovered: bool,
    /// Captured by a press with the pointer inside.
    pub pressed: bool,
    /// Enabled, and every ancestor enabled.
    pub enabled: bool,
    /// The pointer, absolute frame units, while this frame is hovered (for a
    /// control's own sub-hit-tests, e.g. link anchors); `None` otherwise.
    pub pointer: Option<[Unit; 2]>,
    /// This frame owns an open popup ([`Tree::open_popup`](super::Tree::open_popup)): a droplist
    /// draws open.
    pub popup_open: bool,
    /// This frame has the KEYBOARD focus ([`Tree::key_focus`](super::Tree::key_focus)): an edit
    /// draws its caret. Separate from the focused window.
    pub focused: bool,
    /// `focused` AND the tree's global blink phase is on: the edit caret
    /// shows only then ([`Tree::blink_on`](super::Tree::blink_on)).
    pub caret_on: bool,
    /// The frame narrows the CLIENT viewport to its own rect
    /// ([`Control::clips_self`]). Its text clips at `rect ∩ clip`; any other
    /// frame's text clips at `clip`, its parent's, and may spill past the frame.
    pub clips_self: bool,
    /// With [`Self::clips_self`], the frame's client rect, absolute frame
    /// units: `rect` less the content inset (the client border). Clip client
    /// content at `own_clip ∩ clip`; `None` when the frame does not clip.
    pub own_clip: Option<Rect>,
    /// The frame's client rect, absolute frame units: `rect` less the
    /// content inset (the client border); `rect` without one.
    pub client: Rect,
    /// The scale.
    pub scale: &'a UiScale,
}

impl<'a> FrameView<'a> {
    /// An idle, enabled view of `rect` clipped to itself: for control tests.
    /// Build views with this rather than a literal, so a new field does not
    /// break them.
    pub fn new(id: FrameId, rect: Rect, scale: &'a UiScale) -> Self {
        Self {
            id,
            rect,
            clip: rect,
            hovered: false,
            pressed: false,
            enabled: true,
            pointer: None,
            popup_open: false,
            focused: false,
            caret_on: false,
            clips_self: false,
            own_clip: None,
            client: rect,
            scale,
        }
    }
}

/// A control: one Rust type per client control family. `Any` is for
/// [`Tree::control_mut`](super::Tree::control_mut)'s downcast.
pub trait Control: std::fmt::Debug + Any {
    /// Appends this frame's draws. Children draw after, on top.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources);
    /// Handles an event; a returned notify goes back to the caller of
    /// [`Tree::input`](super::Tree::input) (synchronous).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let _ = (view, ev);
        None
    }
    /// Minimum size, frame units.
    fn min_size(&self) -> [Unit; 2] {
        [0.0, 0.0]
    }
    /// The size query: the size the frame takes when asked for `size`; `None`
    /// takes it as asked.
    fn size_query(&self, size: [Unit; 2]) -> Option<[Unit; 2]> {
        let _ = size;
        None
    }
    /// An Eden-authored kind tag for the probe. Never derived from text.
    fn kind(&self) -> &'static str {
        "frame"
    }
    /// Where this frame's text comes from, for the probe.
    fn text_source(&self) -> TextSource {
        TextSource::None
    }
    /// A 3D viewport frame that takes camera input (the character doll): the
    /// tree then queues its [`ViewportEvent`](crate::game::ViewportEvent)s.
    /// `None` for every other control.
    fn camera_viewport(&self) -> Option<ViewportId> {
        None
    }
    /// The extent this control's art draws for a frame at `frame` (absolute
    /// frame units), when it differs from the frame rect: a dialog's skin
    /// overhangs it. For the inspector only; hit-testing
    /// does not use it.
    fn skin_rect(&self, frame: Rect) -> Option<Rect> {
        let _ = frame;
        None
    }
    /// A skinned window's client border,
    /// top-down `[left, top, right, bottom]`, frame units: the tree takes it
    /// as the frame's content inset when the frame is added, so no caller
    /// sets one by hand. `None` (the default): no inset.
    fn client_border(&self) -> Option<[Unit; 4]> {
        None
    }
    /// Where this top-level dialog's close box is (frame-local,
    /// its centre) when the dialog takes an unused Escape
    /// ([`Tree::key`](super::Tree::key) step 4), which then presses it. The default asks the
    /// window chrome the frame draws ([`Self::window`]):
    /// [`Window`](super::super::widgets::window_frame::Window) answers from its style; a frame
    /// with none takes no Escape.
    fn escape_point(&self, size: [Unit; 2]) -> Option<[Unit; 2]> {
        self.window().and_then(|w| w.escape_point(size))
    }
    /// Whether a press can give this control the KEYBOARD focus, and Tab can
    /// reach it (an edit box, a list).
    fn focusable(&self) -> bool {
        false
    }
    /// Whether the Tab walk and a press on its dialog's background focus it; a
    /// focusable control that is not one takes the focus only from a press on
    /// itself.
    fn tab_stop(&self) -> bool {
        self.focusable()
    }
    /// The keyboard focus arrived (`true`) or left.
    fn focus_changed(&mut self, view: &FrameView<'_>, focused: bool) {
        let _ = (view, focused);
    }
    /// A key, while this control has the keyboard focus ([`Tree::key`](super::Tree::key)).
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        let _ = (view, ev);
        KeyOutcome::Ignored
    }
    /// A typed character, while this control has the keyboard focus
    /// ([`Tree::text`](super::Tree::text)). Return whether it was used. Runtime text: keep it in
    /// the control.
    fn text(&mut self, view: &FrameView<'_>, ch: char) -> bool {
        let _ = (view, ch);
        false
    }
    /// The IME composition string changed (empty: it ended), while this
    /// control has the keyboard focus ([`Tree::ime_preedit`](super::Tree::ime_preedit)). Runtime
    /// text, as [`Self::text`]. Return whether it was used.
    fn ime_preedit(&mut self, view: &FrameView<'_>, text: &str) -> bool {
        let _ = (view, text);
        false
    }
    /// Every button transition this frame gets, all three buttons: a press
    /// goes to the frame under the pointer, which keeps a capture for that
    /// button, and its release to the same frame with `inside`.
    /// For the primary button it comes after the
    /// [`FrameEvent`]. Carries the double-click flag.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let _ = (view, ev);
        None
    }
    /// The wheel turned while this frame was the topmost one under the
    /// pointer. It does NOT bubble: a container sees it
    /// only where nothing covers it, and a control that wants its children's
    /// wheel forwards it itself. `delta` as [`GameInput::Wheel`](super::input::GameInput::Wheel).
    /// Return whether it was used (for such forwarding; the tree ignores it).
    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        let _ = (view, delta);
        false
    }
    /// The gamepad cursor's stick scrolls over this frame
    /// ([`GameInput::PadScroll`](super::input::GameInput::PadScroll)): the
    /// wheel's upward half, unless the control scrolls sideways too.
    fn pad_scroll(&mut self, view: &FrameView<'_>, delta: [f32; 2]) -> bool {
        self.wheel(view, delta[1])
    }
    /// What a finger that moves from the absolute point `p` over this frame or
    /// its children scrolls; [`Swipes::No`] unless there is something to.
    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        let _ = (view, p);
        Swipes::No
    }
    /// A finger scrolls this frame ([`Self::swipes`]). Returns whether a
    /// glide was running.
    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        let _ = (view, ev);
        false
    }
    /// One frame tick of `dt` seconds ([`Tree::advance`](super::Tree::advance)): animation, key and
    /// button repeat, a caret blink.
    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let _ = (view, dt);
        None
    }
    /// Seconds until this control next needs [`Self::advance`]: `Some(0.0)`
    /// while it animates every frame, `None` while nothing is timed. Lets
    /// the composition root sleep ([`Tree::next_tick`](super::Tree::next_tick)).
    fn next_tick(&self) -> Option<f32> {
        None
    }
    /// The pointer moved while a secondary or middle press on this frame is
    /// held: ABSOLUTE frame units, and whether it is over the frame. The
    /// primary button's moves are [`FrameEvent::Drag`].
    fn held_move(
        &mut self,
        view: &FrameView<'_>,
        button: MouseButton,
        pos: [Unit; 2],
        inside: bool,
    ) -> Option<Notify> {
        let _ = (view, button, pos, inside);
        None
    }
    /// A notify raised by the last [`Self::text`] (an edit's change), taken
    /// once by [`Tree::text`](super::Tree::text).
    fn take_notify(&mut self) -> Option<Notify> {
        None
    }
    /// Whether this control takes typed text (an edit box): while it holds
    /// the keyboard focus the OS IME may be on
    /// ([`Tree::key_focus_takes_text`](super::Tree::key_focus_takes_text)).
    fn takes_text(&self) -> bool {
        false
    }
    /// Whether nothing is typed in it, of a control that takes text
    /// ([`Tree::text_focus`](super::Tree::text_focus)).
    fn text_empty(&self) -> bool {
        true
    }
    /// The OS caps-lock toggle state ([`Tree::set_caps_lock`](super::Tree::set_caps_lock)), told to
    /// the focused control on every change and right after it gains the focus
    /// (after `focus_changed(true)`): the masked edit's caps-lock warning.
    /// Never derived from typed text.
    fn caps_lock(&mut self, view: &FrameView<'_>, on: bool) {
        let _ = (view, on);
    }
    /// Whether the OS IME (and its candidate window) may run while this
    /// control holds the keyboard focus
    /// ([`Tree::key_focus_ime_allowed`](super::Tree::key_focus_ime_allowed)). A masked credential
    /// edit says `false`: the candidate window would be an exit from `eden-ui`.
    fn ime_allowed(&self) -> bool {
        self.takes_text()
    }
    /// Moves the UI sounds this control queued since the last frame into
    /// `out`, oldest first. [`Tree::frame`](super::Tree::frame) drains every control,
    /// shown or not, in paint order into [`GameFrame::sounds`](crate::game::GameFrame::sounds); a
    /// removed control's undrained sounds are dropped with it.
    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        let _ = out;
    }
    /// A clipboard request made during the last [`Self::key`],
    /// taken once ([`Tree::take_clipboard_request`](super::Tree::take_clipboard_request)).
    fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        None
    }
    /// Added to the children's origin, frame units: a scrolled view's offset.
    /// Hit-test, paint and [`Tree::abs_rect`](super::Tree::abs_rect) follow it.
    fn child_offset(&self) -> [Unit; 2] {
        [0.0, 0.0]
    }
    /// The clip the children get, given this frame's absolute rect (it is
    /// intersected with that rect and the ancestors' clip).
    fn child_clip(&self, rect: Rect) -> Rect {
        rect
    }
    /// Whether the frame narrows the client viewport to its own rect
    /// ([`FrameView::clips_self`]). Other frames keep their parent's.
    fn clips_self(&self) -> bool {
        false
    }
    /// The control's own hit area inside its non-client bands (a dialog's
    /// title buttons, in the order grip, close, …, caption). `local` is
    /// frame-local, `size` the frame's size. A claimed point is
    /// `Element::Client`: presses, capture and `Drag` reach the control. The
    /// grips still win over it.
    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        let _ = (local, size);
        false
    }
    /// Whether the frame is a customize-mode handle (the place): its
    /// non-client elements are `place_regions`, not the window grips, and
    /// a press on any of them takes the key focus.
    fn place_handle(&self) -> bool {
        false
    }
    /// The window chrome this frame draws, when
    /// it is a window or wraps one (a toolbox window's own control), for
    /// [`super::super::toolbox::apply_layout`]'s close box.
    fn window_mut(&mut self) -> Option<&mut super::super::widgets::window_frame::Window> {
        None
    }
    /// [`Self::window_mut`], read only: the chrome the tree asks for Escape
    /// ([`Self::escape_point`]) and the close-UI key for its close box.
    fn window(&self) -> Option<&super::super::widgets::window_frame::Window> {
        None
    }
    /// Whether a point inside the frame rect is the frame's (the compass's disc
    /// is not its whole rect). `false` lets the event reach what lies under it,
    /// as a frame without the mouse does. `local` is frame-local, `size` the
    /// frame's size. Default: every point.
    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        let _ = (local, size);
        true
    }
    /// The cursor at `p` (as [`FrameView::pointer`]), before the frame's own
    /// ([`Tree::set_cursor`](super::Tree::set_cursor)): the hand on a link in its
    /// text. Default: none.
    fn cursor_at(&self, p: [Unit; 2]) -> Option<CursorKind> {
        let _ = p;
        None
    }
    /// Whether the wheel's frame search may stop here. `false` lets the wheel
    /// reach what lies under it (a name tag takes the left button only).
    /// Default: `true`.
    fn takes_wheel(&self) -> bool {
        true
    }
    /// Whether a right or middle press may stop here. A frame takes the left
    /// button alone at first: the press goes through an ordinary window to what
    /// lies under it, in the end the game view, whose drag turns the camera.
    /// Only a frame that uses such a button answers `true`. Default: a camera
    /// viewport.
    fn takes_other_buttons(&self) -> bool {
        self.camera_viewport().is_some()
    }
    /// OURS: whether a press on it inside a borderless window's top drag strip
    /// moves the window instead (`eden-cli` `window_chrome::game_takes`). For
    /// an Eden-only extra the client does not have, sitting where the user
    /// drags (the login logo's click rect). Default: `false`, a control keeps
    /// its press.
    fn yields_drag_strip(&self) -> bool {
        false
    }
    /// A button's style word, read by [`Tree::add`](super::Tree::add):
    /// [`button::style::DEFAULT`] registers it as its parent's default button
    /// (Enter, Space), [`button::style::CANCEL`] as its cancel button (Escape).
    /// Default: 0, no registration.
    ///
    /// [`button::style::DEFAULT`]: super::super::widgets::button::style::DEFAULT
    /// [`button::style::CANCEL`]: super::super::widgets::button::style::CANCEL
    fn button_style(&self) -> u32 {
        0
    }
    /// The button's mnemonic, lower case: the letter or digit after the
    /// first `'_'` of its label (registered plain and with Alt). Default: none.
    fn mnemonic(&self) -> Option<char> {
        None
    }
    /// The key focus this control holds only stands in for the client's
    /// focus-free key registrations (Eden's divergence: the card ring takes
    /// the focus for its arrows). A key it ignores goes on as if nothing were
    /// focused. Default: `false`.
    fn focus_is_navigation(&self) -> bool {
        false
    }
    /// A message this frame subscribed to ([`Tree::subscribe`](super::Tree::subscribe), delivered
    /// by [`Tree::broadcast`](super::Tree::broadcast)); downcast `msg` to the message type.
    fn message(&mut self, view: &FrameView<'_>, msg: &dyn Any) -> Option<Notify> {
        let _ = (view, msg);
        None
    }
}

#[derive(Debug)]
pub(super) struct Root;

impl Control for Root {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn kind(&self) -> &'static str {
        "root"
    }
}
