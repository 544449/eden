//! The input types: the pointer and key events the host feeds the tree, what a key
//! press returned, and the notices and frame events a control sends and receives.

use super::{super::scale::Unit, FrameId};

/// Device-pixel input, converted from `egui::Event` by the composition root.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameInput {
    /// The pointer moved to a device-pixel position.
    PointerMoved([f32; 2]),
    /// A button went down or up: shorthand for [`GameInput::Button`] with
    /// `primary` → [`MouseButton::Primary`], else [`MouseButton::Secondary`].
    PointerButton {
        /// Device-pixel position.
        pos: [f32; 2],
        /// The primary button (else the secondary).
        primary: bool,
        /// Down (true) or up.
        pressed: bool,
    },
    /// Any of the three buttons went down or up.
    Button {
        /// Device-pixel position.
        pos: [f32; 2],
        /// Which button.
        button: MouseButton,
        /// Down (true) or up.
        pressed: bool,
    },
    /// The pointer left the window.
    PointerLeft,
    /// The mouse wheel turned (`egui::Event::MouseWheel`; `pos` × ppp).
    Wheel {
        /// Device-pixel position.
        pos: [f32; 2],
        /// Wheel delta, passed through to
        /// [`ViewportEvent::Wheel`](crate::game::ViewportEvent::Wheel).
        delta: f32,
    },
    /// The gamepad cursor's stick scrolls: a wheel both ways at once.
    PadScroll {
        /// Device-pixel position.
        pos: [f32; 2],
        /// To the right and up, in the wheel's notches.
        delta: [f32; 2],
    },
}

/// A mouse button: 0 left, 1 middle, 2 right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouseButton {
    /// Left (0).
    Primary,
    /// Middle (1).
    Middle,
    /// Right (2).
    Secondary,
}

impl MouseButton {
    /// Its number.
    pub const fn index(self) -> usize {
        match self {
            Self::Primary => 0,
            Self::Middle => 1,
            Self::Secondary => 2,
        }
    }
}

/// One button transition as [`Control::button`](super::control::Control::button) sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonEvent {
    /// Which button.
    pub button: MouseButton,
    /// Down (true) or up.
    pub pressed: bool,
    /// Frame-local position (units from the frame's top-left).
    pub pos: [Unit; 2],
    /// The pointer is over the frame (its rect and clip). **Deviation**: the
    /// client tests "the captured frame IS the topmost frame under the
    /// pointer", which a covering child, popup or window makes false; Eden's
    /// composite controls keep child frames over themselves, so it tests the
    /// geometry.
    pub inside: bool,
    /// A press that is the second of a double click
    /// ([`DOUBLE_CLICK_TIME`](super::spec::DOUBLE_CLICK_TIME)).
    pub double: bool,
}

/// A keyboard key, as the UI rules name them; everything else is `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UiKey {
    /// Tab (focus traversal; Shift+Tab backward).
    Tab,
    /// Enter / Return (a dialog's default button).
    Enter,
    /// Escape (popups, then a dialog's cancel button).
    Escape,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Space.
    Space,
    /// A character key, for hotkeys (typed text arrives through [`Tree::text`](super::Tree::text)).
    Char(char),
    /// F1..F24.
    F(u8),
    /// Any other key, by the composition root's own code.
    Other(u32),
}

/// Modifier keys held with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Ctrl.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
}

/// One key transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// The key.
    pub key: UiKey,
    /// Down (true) or up.
    pub pressed: bool,
    /// Held modifiers.
    pub mods: Modifiers,
    /// An OS auto-repeat.
    pub repeat: bool,
}

/// The text box that has the keyboard focus, as the phone's on-screen keyboard
/// needs to know it ([`Tree::text_focus`](super::Tree::text_focus)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextFocus {
    /// Nothing is typed in it.
    pub empty: bool,
    /// It is a box of the screen itself, and a dialog stands before the screen.
    pub covered: bool,
}

/// What a control did with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Not handled: it goes on to the dialog, then the game.
    Ignored,
    /// Handled, with an optional notify.
    Consumed(Option<Notify>),
}

/// The [`Tree::broadcast`](super::Tree::broadcast) message of every input that UI hiding listens
/// for: a key press (repeats included), any pointer button press, a pointer move to a new position.
/// Not key or button releases, not the wheel. Sent before the input is dispatched, hidden
/// subscribers included ([`Tree::subscribe`](super::Tree::subscribe)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputActivity;

/// What [`Tree::key`](super::Tree::key) did: `consumed == false` means the key belongs to the
/// next party (game hotkeys).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyResult {
    /// The UI used the key.
    pub consumed: bool,
    /// Notifies raised by it.
    pub notifies: Vec<Notify>,
}

/// What a focused edit asks of the OS clipboard: the
/// composition root drains it after each [`Tree::key`](super::Tree::key) with
/// [`Tree::take_clipboard_request`](super::Tree::take_clipboard_request).
#[derive(Debug, PartialEq, Eq)]
pub enum ClipboardRequest {
    /// Write this text to the OS clipboard.
    Copy(CopiedText),
    /// Read the OS clipboard and feed it back through [`Tree::text`](super::Tree::text).
    Paste,
}

/// Copied runtime text on its way to the OS clipboard. It has no `Display`,
/// `Deref`, `AsRef` or serialisation, `Debug` prints no text, and the one way
/// out is [`CopiedText::into_string`], for the clipboard write.
#[derive(PartialEq, Eq)]
pub struct CopiedText(String);

impl CopiedText {
    /// Wraps the copied text (the edit control's selection).
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The text, for the OS clipboard only: never a log, probe or UI string.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::fmt::Debug for CopiedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CopiedText([redacted])")
    }
}

/// Control notifies plus layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notify {
    /// A push control was clicked.
    Activated(FrameId),
    /// The second press of a double click on a list row, after the press's
    /// own [`Notify::Activated`].
    DoubleClicked(FrameId),
    /// A check control turned on.
    CheckedOn(FrameId),
    /// A check control turned off.
    CheckedOff(FrameId),
    /// A window was moved by its caption (sent at the drop).
    Moved(FrameId),
    /// A window was resized by a grip (sent at the drop).
    Resized(FrameId),
    /// A close button was clicked.
    CloseClicked(FrameId),
    /// An edit control's text changed. Carries no text.
    EditChanged(FrameId),
    /// A multi-line edit took Escape; its parent decides (the guild MOTD
    /// clicks Cancel).
    EditEscape(FrameId),
    /// A dialog took an Escape nothing else did, and the tree hid it
    /// ([`Tree::key`](super::Tree::key) step 4).
    EscapeClosed(FrameId),
    /// A selector's selection changed (the character ring). An index, never a
    /// name.
    Selected {
        /// The selector.
        id: FrameId,
        /// The new selection.
        index: u32,
    },
    /// A name tag took a press for its agent: the selection a world click
    /// makes. An id, never a name.
    SelectAgent {
        /// The agent.
        agent: u32,
    },
    /// A left press on a clickable name tag, as a world pick of the agent: the
    /// selection AND the click's default world action (an item's pick-up, an
    /// NPC's talk on a double click). `double`: the press's double-click bit.
    /// An id, never a name.
    ClickAgent {
        /// The agent.
        agent: u32,
        /// The second press of a double click.
        double: bool,
    },
    /// A double click on an agent's bar: the agent selected and its default
    /// world action run, as a world click does. An id, never a name.
    ActAgent {
        /// The agent.
        agent: u32,
    },
}

/// What a finger moving over a control scrolls
/// ([`Control::swipes`](super::control::Control::swipes)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swipes {
    /// Nothing.
    No,
    /// It is on the control's scroll bar, which takes it as a press.
    Bar,
    /// The content, up and down.
    Down,
    /// The content, sideways.
    Across,
}

/// A finger on a scrolling control, along the axis it scrolls
/// ([`Control::swipe`](super::control::Control::swipe)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swipe {
    /// It came down: a glide stops.
    Touch,
    /// It moved this many units (+ = down or right): the content follows.
    Move(Unit),
    /// It lifted at this many units per second: the content glides on.
    Lift(f32),
}

/// What a control sees. The tree owns hover, capture and drag; controls own
/// their state machines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameEvent {
    /// The pointer entered (or, while captured, re-entered) the frame.
    Enter,
    /// The pointer left the frame.
    Leave,
    /// Primary press, frame-local position (units from the frame's top-left).
    Press([Unit; 2]),
    /// The pointer moved while this frame holds the capture (a slider thumb):
    /// ABSOLUTE frame units, after any Enter/Leave, on every move.
    Drag([Unit; 2]),
    /// Primary release of a press this frame captured.
    Release {
        /// Whether the pointer is over the frame at release.
        inside: bool,
    },
}
