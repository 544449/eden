//! The game layer's input (`ui_demo`): keys, typed text and the
//! IME, the pointer routed between the layers, the wheel, and the clipboard.

use eden_platform::{Clipboard, GameKeyboard};
use eden_ui::game::{
    ClipboardRequest, DeviceRect, GameInput, Modifiers, MouseButton, Notify, Tree, UiKey,
};

use super::Layer;
use crate::world_ui::SCROLL_SOURCE;

/// The caps-lock state a typed letter reveals: an ASCII letter whose case
/// disagrees with Shift was typed with caps lock on. `None` for text with no
/// ASCII letter. Only this `bool` leaves: the text itself goes to the tree.
///
/// The client reads the key state instead (the edit control's caps-lock
/// warning): this only learns the state once a letter is typed. Pending: an OS
/// query in `eden-platform`, which needs a `windows-sys` edge (a manifest
/// change).
pub(super) fn caps_lock_from_text(text: &str, shift: bool) -> Option<bool> {
    let letter = text.chars().find(char::is_ascii_alphabetic)?;
    Some(letter.is_ascii_uppercase() != shift)
}

/// One keyboard input for the game layer, in arrival order. Not `Debug`: the
/// text variants are runtime text, and nothing prints them.
#[derive(Clone, PartialEq)]
pub(super) enum KeyIn {
    Key {
        key: egui::Key,
        pressed: bool,
        repeat: bool,
        modifiers: egui::Modifiers,
    },
    /// Typed text.
    Text(String),
    /// An IME commit: text, unless its composition began in another control.
    Commit(String),
    /// The IME composition in progress.
    Preedit(String),
}

/// Whose IME composition is open, so a composition cannot finish in a
/// control it did not begin in (on focus loss Eden
/// discards it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ImeTrack {
    #[default]
    Idle,
    /// Composing in this control.
    Composing(eden_ui::game::FrameId),
    /// The composing control lost the focus: the OS composition was told to
    /// stop, and a commit that still arrives is dropped.
    Orphaned,
}

impl ImeTrack {
    /// A composition string arrived while `focus` held the keyboard.
    pub(super) fn preedit(&mut self, focus: Option<eden_ui::game::FrameId>, text: &str) {
        if !text.is_empty()
            && let Some(focus) = focus
        {
            *self = Self::Composing(focus);
        }
    }

    /// Whether a commit arriving now goes to `focus`. It ends the composition.
    pub(super) fn commit(&mut self, focus: Option<eden_ui::game::FrameId>) -> bool {
        let accepted = match *self {
            Self::Idle => true,
            Self::Composing(owner) => Some(owner) == focus,
            Self::Orphaned => false,
        };
        *self = Self::Idle;
        accepted
    }

    /// Checks the focus after a frame's input: `true` exactly once when the
    /// composing control lost it, so the OS composition is interrupted.
    ///
    /// An orphan lasts one frame. The interrupt runs in that frame's platform
    /// output, and winit emits the commit it causes (if the IME commits
    /// rather than discards) during that call, so the commit is in the next
    /// frame's input. The next check, after that input, returns to `Idle`, so
    /// an IME that discarded costs no later commit.
    pub(super) fn orphaned_by(&mut self, focus: Option<eden_ui::game::FrameId>) -> bool {
        match *self {
            Self::Composing(owner) if Some(owner) != focus => {
                *self = Self::Orphaned;
                true
            }
            Self::Orphaned => {
                *self = Self::Idle;
                false
            }
            _ => false,
        }
    }
}

impl KeyIn {
    /// A keyboard event the platform withheld from egui (the game layer held
    /// the keyboard). A key egui has no name for carries nothing here.
    pub(super) fn from_game(event: GameKeyboard) -> Option<Self> {
        match event {
            GameKeyboard::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } => key.map(|key| Self::Key {
                key,
                pressed,
                repeat,
                modifiers,
            }),
            GameKeyboard::Text(text) => Some(Self::Text(text)),
            GameKeyboard::ImeCommit(text) => Some(Self::Commit(text)),
            GameKeyboard::ImePreedit(text) => Some(Self::Preedit(text)),
        }
    }
}

/// The keys egui passed on this frame (egui keeps them while it wants the
/// keyboard). Text is not taken from egui: a game control that takes text holds
/// the keyboard, and then text never reaches egui at all.
pub(super) fn egui_keys(events: &[egui::Event], egui_wants_keyboard: bool) -> Vec<KeyIn> {
    if egui_wants_keyboard {
        return Vec::new();
    }
    events
        .iter()
        .filter_map(|event| match *event {
            egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } => Some(KeyIn::Key {
                key,
                pressed,
                repeat,
                modifiers,
            }),
            _ => None,
        })
        .collect()
}

/// Whether `key` is the phone's Back: that key, or Escape, which the platform
/// makes of it while a game control holds the keyboard. Never off `android`.
pub(super) const fn is_back(key: egui::Key, android: bool) -> bool {
    android && matches!(key, egui::Key::BrowserBack | egui::Key::Escape)
}

/// egui's key name in the tree's; `None` for a key the tree has no name for.
pub(super) fn game_ui_key(key: egui::Key) -> Option<UiKey> {
    use egui::Key as K;
    Some(match key {
        K::Tab => UiKey::Tab,
        K::Enter => UiKey::Enter,
        K::Escape => UiKey::Escape,
        // Android: the system Back key is the client's Esc.
        #[cfg(target_os = "android")]
        K::BrowserBack => UiKey::Escape,
        K::Backspace => UiKey::Backspace,
        K::Delete => UiKey::Delete,
        K::ArrowLeft => UiKey::Left,
        K::ArrowRight => UiKey::Right,
        K::ArrowUp => UiKey::Up,
        K::ArrowDown => UiKey::Down,
        K::Home => UiKey::Home,
        K::End => UiKey::End,
        K::PageUp => UiKey::PageUp,
        K::PageDown => UiKey::PageDown,
        K::Space => UiKey::Space,
        // The chat's Shift registration for `"`.
        K::Quote => UiKey::Char('\''),
        _ => {
            let name = key.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                // A letter or a digit: a hotkey name, never typed text.
                (Some(c), None) if c.is_ascii_alphanumeric() => UiKey::Char(c.to_ascii_lowercase()),
                (Some('F'), Some(_)) => UiKey::F(name.get(1..)?.parse().ok()?),
                _ => return None,
            }
        }
    })
}

/// Whether a held press lost its release this frame: the window lost the OS
/// focus (Alt+Tab mid-drag), or the system took a finger back (a touch
/// cancel, which egui-winit ends with no release). The tree cancels its
/// captures (`Tree::cancel_pointer`) and [`route`] drops its own.
pub(super) fn press_lost(events: &[egui::Event]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            egui::Event::WindowFocused(false)
                | egui::Event::Touch {
                    phase: egui::TouchPhase::Cancel,
                    ..
                }
        )
    })
}

/// How far a finger on a scrolling view moves before it is a swipe or a drag
/// (`Tree::set_touch_slop`), device pixels: 0.1 inch on a screen whose shorter
/// side is 3 inches or less, 0.2 at 6 and more, in proportion between.
pub(super) fn swipe_distance(device: [u32; 2], ppp: f32) -> f32 {
    const DISTANCE: [[f32; 2]; 2] = [[3.0, 0.1], [6.0, 0.2]];
    let inch = crate::world_ui::PIXELS_PER_INCH * ppp;
    #[allow(clippy::cast_precision_loss, reason = "window pixels")]
    let side = device[0].min(device[1]) as f32 / inch;
    let [[small, short], [large, long]] = DISTANCE;
    let t = ((side - small) / (large - small)).clamp(0.0, 1.0);
    (short + (long - short) * t) * inch
}

/// egui's pointer button in the tree's naming; `None` for the extra buttons.
pub(super) const fn game_button(button: egui::PointerButton) -> Option<MouseButton> {
    match button {
        egui::PointerButton::Primary => Some(MouseButton::Primary),
        egui::PointerButton::Secondary => Some(MouseButton::Secondary),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

pub(super) const fn game_mods(modifiers: egui::Modifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.shift,
        ctrl: modifiers.ctrl,
        alt: modifiers.alt,
    }
}

/// egui's default `line_scroll_speed`: points per wheel line.
const POINTS_PER_LINE: f32 = 40.0;
/// Lines per page for a page-unit wheel event. Eden's choice.
const LINES_PER_PAGE: f32 = 3.0;

/// A wheel event's vertical delta in **notches** (lines), positive when the
/// wheel turns away from the user (egui's positive y: content moves down).
pub(super) fn wheel_notches(unit: egui::MouseWheelUnit, delta: egui::Vec2) -> f32 {
    match unit {
        egui::MouseWheelUnit::Line => delta.y,
        egui::MouseWheelUnit::Point => delta.y / POINTS_PER_LINE,
        egui::MouseWheelUnit::Page => delta.y * LINES_PER_PAGE,
    }
}

/// A wheel event at `pos` as the tree's input: the gamepad's stick
/// ([`SCROLL_SOURCE`]) scrolls both ways, any other wheel turns.
pub(super) fn wheel_input(
    pos: [f32; 2],
    unit: egui::MouseWheelUnit,
    delta: egui::Vec2,
    source: egui::MouseWheelSource,
) -> GameInput {
    if source == SCROLL_SOURCE {
        return GameInput::PadScroll {
            pos,
            delta: delta.into(),
        };
    }
    GameInput::Wheel {
        pos,
        delta: wheel_notches(unit, delta),
    }
}

/// Routes egui's pointer events to the game tree as device pixels.
///
/// `ppp` is egui's points-to-pixels factor for this frame; it converts input
/// only. `egui_wants` is egui's answer from the previous frame, which is the
/// one a press arriving now was aimed against. `pointer` is the last known
/// device position, kept here because a wheel event carries none.
pub(super) fn route(
    events: &[egui::Event],
    ppp: f32,
    egui_wants: bool,
    capture: &mut Option<Layer>,
    game_has_pointer: &mut bool,
    pointer: &mut Option<[f32; 2]>,
) -> Vec<GameInput> {
    let device = |pos: egui::Pos2| [pos.x * ppp, pos.y * ppp];
    let mut out = Vec::new();
    for event in events {
        if let egui::Event::PointerMoved(pos) | egui::Event::PointerButton { pos, .. } = *event {
            *pointer = Some(device(pos));
        }
        match *event {
            // The wheel goes to the layer that would take a press there: the
            // game capture, else the game layer unless egui wants the pointer.
            egui::Event::MouseWheel {
                unit,
                delta,
                source,
                ..
            } if *capture == Some(Layer::Game) || (capture.is_none() && !egui_wants) => {
                if let Some(pos) = *pointer {
                    out.push(wheel_input(pos, unit, delta, source));
                }
            }
            egui::Event::PointerMoved(pos) => match *capture {
                Some(Layer::Game) => out.push(GameInput::PointerMoved(device(pos))),
                Some(Layer::Egui) => {}
                None if egui_wants => {
                    if std::mem::take(game_has_pointer) {
                        out.push(GameInput::PointerLeft);
                    }
                }
                None => {
                    *game_has_pointer = true;
                    out.push(GameInput::PointerMoved(device(pos)));
                }
            },
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                // The two extra buttons have no game meaning; they neither
                // reach the tree nor start or end a capture.
                let Some(button) = game_button(button) else {
                    continue;
                };
                let input = GameInput::Button {
                    pos: device(pos),
                    button,
                    pressed,
                };
                if pressed {
                    let layer =
                        *capture.get_or_insert(if egui_wants { Layer::Egui } else { Layer::Game });
                    if layer == Layer::Game {
                        out.push(input);
                    }
                } else {
                    if *capture == Some(Layer::Game) || (capture.is_none() && !egui_wants) {
                        out.push(input);
                    }
                    *capture = None;
                }
            }
            // Android: retail's touch mode keeps the hover after a lift
            // (no leave on a touch-up).
            egui::Event::PointerGone
                if !cfg!(target_os = "android")
                    && *capture != Some(Layer::Game)
                    && std::mem::take(game_has_pointer) =>
            {
                out.push(GameInput::PointerLeft);
            }
            // The release will not come; the tree cancels its side.
            egui::Event::WindowFocused(false)
            | egui::Event::Touch {
                phase: egui::TouchPhase::Cancel,
                ..
            } => *capture = None,
            _ => {}
        }
    }
    out
}

/// The most characters one paste feeds the tree. The focused edit refuses
/// what does not fit (retail's paste reads at most the room left, which a
/// per-character feed reproduces); this only bounds the work a huge
/// clipboard can cause. Eden's number: above every edit's maximum length.
pub(super) const PASTE_MAX: usize = 4096;

/// Carries out what the focused edit asked of the OS clipboard.
/// The text moves only between the tree and `clipboard`: it is not logged,
/// kept, or shown to egui. A paste reaches the control that asked for it,
/// as typed characters, so its max length applies at insertion. Returns what
/// the pasted characters notified (the edit's change notify).
pub(super) fn serve_clipboard(tree: &mut Tree, clipboard: &mut dyn Clipboard) -> Vec<Notify> {
    let mut notifies = Vec::new();
    match tree.take_clipboard_request() {
        Some(ClipboardRequest::Copy(text)) => clipboard.write(text.into_string()),
        Some(ClipboardRequest::Paste) => {
            if let Some(text) = clipboard.read() {
                for ch in text.chars().take(PASTE_MAX) {
                    notifies.extend(tree.text(ch).notifies);
                }
            }
        }
        None => {}
    }
    notifies
}

/// The IME placement for a control at `rect` (device pixels), in egui points.
/// The caret rect is the whole control: its index never leaves the tree.
pub(super) fn ime_at(rect: DeviceRect, ppp: f32, interrupt: bool) -> egui::output::IMEOutput {
    let rect = egui::Rect::from_min_size(
        egui::pos2(rect.x / ppp, rect.y / ppp),
        egui::vec2(rect.w / ppp, rect.h / ppp),
    );
    egui::output::IMEOutput {
        purpose: egui::IMEPurpose::Normal,
        rect,
        cursor_rect: rect,
        should_interrupt_composition: interrupt,
    }
}
