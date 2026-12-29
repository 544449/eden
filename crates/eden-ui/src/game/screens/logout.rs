//! The in-world logout dialog: "Are you sure you want to log out?" over Return
//! To Game, Character Select and Log Out, opened by the bound action `0x87`
//! (F12 by default).
//!
//! A centred, **modal** dialog (nothing beneath it takes a click or a key), a
//! captionless panel: the prompt, string `0x479`, then the buttons with strings
//! `0x136ec` (Escape), `0xe594` and `0x136eb` (Enter). Character Select is there only
//! in the world. It is one column: the text with 10 all round, then each button
//! filling the width, at least 150 wide.
//!
//! [`LogoutDialog::choice`] maps a click to close the dialog, leave for character
//! select or log out.

use super::super::layout::{FramePosition, frame_flags};
use super::super::layout_engine::{
    ControlLayout, DimsType, FixedFrames, LayoutH, LayoutV, Margins,
};
use super::super::measure::{self, Measure};
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{self, Window};
use super::super::{
    FrameId, FrameSpec, Notify, Rect, Resources, STYLE_MODAL, TextSource, Tree, UiScale, Unit,
};

/// The dialog's frame codes.
pub mod code {
    /// The prompt (text control).
    pub const PROMPT: u32 = 0;
    /// Return To Game.
    pub const RETURN: u32 = 1;
    /// Character Select (in the world only).
    pub const CHARACTER_SELECT: u32 = 2;
    /// Log Out.
    pub const LOG_OUT: u32 = 3;
}

/// The client strings.
pub mod text {
    /// "Are you sure you want to log out?"
    pub const PROMPT: u32 = 0x479;
    /// "_Return To Game".
    pub const RETURN: u32 = 0x136ec;
    /// "_Character Select".
    pub const CHARACTER_SELECT: u32 = 0xe594;
    /// "_Log Out".
    pub const LOG_OUT: u32 = 0x136eb;
}

/// The buttons' styles.
pub mod style {
    /// Return To Game: the window's cancel button (`0x2000`).
    pub const RETURN: u32 = 0x64_2000;
    /// Character Select.
    pub const CHARACTER_SELECT: u32 = 0x64_0000;
    /// Log Out: the window's default button (`0x4000`).
    pub const LOG_OUT: u32 = 0x64_4000;
    /// Registers Escape: the window's cancel button.
    pub const CANCEL: u32 = 0x2000;
    /// Registers Enter: the window's default button; skin A.
    pub const DEFAULT: u32 = 0x4000;
}

/// The dialog's code under the root.
pub const DIALOG_CODE: u32 = 1;
/// The dialog's style: centred, and modal ([`STYLE_MODAL`]).
pub const DIALOG_STYLE: u32 = 0x30;
/// The UI state in which the dialog has Character Select: the game frame is up.
pub const IN_WORLD_STATE: u32 = 8;
/// Each button's minimum width.
pub const BUTTON_MIN_W: Unit = 150.0;
/// The prompt's margin on every side.
pub const PROMPT_MARGIN: Unit = 10.0;
/// The buttons' native height at the default scale: a Body line (12) plus
/// the button's client border ([`button::native_height`], which the dialog
/// uses; other scales differ by their line height).
pub const BUTTON_H: Unit = 32.0;
/// The prompt's stand-in size until its string has landed.
const PROMPT_STAND_IN: [Unit; 2] = [BUTTON_MIN_W, BUTTON_H];

/// What a click chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoutChoice {
    /// Close the dialog.
    ReturnToGame,
    /// Leave the world for character select.
    CharacterSelect,
    /// Log out to the login screen.
    LogOut,
}

/// The open dialog's frames.
#[derive(Debug, PartialEq)]
pub struct LogoutDialog {
    /// The window (root child [`DIALOG_CODE`]).
    pub window: FrameId,
    /// The prompt.
    pub prompt: FrameId,
    /// Return To Game.
    pub return_to_game: FrameId,
    /// Character Select, when built.
    pub character_select: Option<FrameId>,
    /// Log Out.
    pub log_out: FrameId,
    /// The prompt's native size as last measured.
    prompt_native: [Unit; 2],
}

/// The skin a style word selects: the default button is skin A.
const fn skin(style_word: u32) -> ButtonSkin {
    if style_word & style::DEFAULT != 0 {
        ButtonSkin::Primary
    } else {
        ButtonSkin::Standard
    }
}

/// The dialog's code layout.
fn code_layout(character_select: bool) -> ControlLayout {
    let mut l = ControlLayout::new();
    l.column(LayoutH::Center, LayoutV::Top, true);
    l.child(code::PROMPT, LayoutH::Left, LayoutV::Top, true)
        .set_margins(Margins::all(PROMPT_MARGIN));
    let buttons: &[u32] = if character_select {
        &[code::RETURN, code::CHARACTER_SELECT, code::LOG_OUT]
    } else {
        &[code::RETURN, code::LOG_OUT]
    };
    for &id in buttons {
        l.child(id, LayoutH::Fill, LayoutV::Top, true)
            .set_dims([BUTTON_MIN_W, 0.0], DimsType::Min);
    }
    l.end();
    l
}

/// The prompt's native size: one line at the frame's default style, once
/// the string has landed.
fn prompt_size(res: &mut Resources, scale: &UiScale) -> [Unit; 2] {
    measure::string_size(res, scale, text::PROMPT, Measure::line(u32::MAX))
        .filter(|s| s[0] > 0.0)
        .unwrap_or(PROMPT_STAND_IN)
}

/// The window's size: the layout's native size plus the client border.
fn window_size(
    layout: &ControlLayout,
    prompt: [Unit; 2],
    character_select: bool,
    button_h: Unit,
) -> [Unit; 2] {
    let mut frames = FixedFrames::new()
        .with(code::PROMPT, prompt)
        .with(code::RETURN, [0.0, button_h])
        .with(code::LOG_OUT, [0.0, button_h]);
    if character_select {
        frames = frames.with(code::CHARACTER_SELECT, [0.0, button_h]);
    }
    let [w, h] = layout
        .size_query([0.0, 0.0], &frames)
        .unwrap_or(PROMPT_STAND_IN);
    let [left, top, right, below] = window_frame::client_border(0);
    [w + left + right, h + top + below]
}

/// Centred on the root.
fn centred(tree: &Tree, size: [Unit; 2]) -> Rect {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let [w, h] = size;
    Rect::new(
        ((screen.w - w) * 0.5).trunc(),
        ((screen.h - h) * 0.5).trunc(),
        w,
        h,
    )
}

impl LogoutDialog {
    /// Opens the dialog over everything (on action `0x87`);
    /// `character_select`: the UI state is [`IN_WORLD_STATE`].
    pub fn open(tree: &mut Tree, res: &mut Resources, character_select: bool) -> Self {
        let layout = code_layout(character_select);
        let prompt_native = prompt_size(res, tree.scale());
        let button_h = button::native_height(tree.scale());
        let size = window_size(&layout, prompt_native, character_select, button_h);
        // Modal ([`STYLE_MODAL`]).
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            centred(tree, size),
            Box::new(Window::untitled()),
            DIALOG_STYLE & STYLE_MODAL != 0,
            (Some(DIALOG_CODE), Some("LogoutDialog")),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let child = |tree: &mut Tree, code: u32, control: Box<dyn super::super::Control>| {
            let id = tree.add_anchored(window, FrameSpec::new(Rect::default(), control), flags);
            tree.set_identity(id, Some(code), None);
            id
        };
        let prompt = child(
            tree,
            code::PROMPT,
            Box::new(Label::new(
                LabelText::client(text::PROMPT),
                TextSource::Authored(text::PROMPT),
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        );
        tree.set_mouse_enabled(prompt, false);
        tree.set_min_size(prompt, prompt_native);
        let button = |tree: &mut Tree, code: u32, id: u32, style_word: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                skin(style_word),
            )
            .with_min_width(BUTTON_MIN_W)
            .with_style(style_word);
            let frame = child(tree, code, Box::new(b));
            tree.set_min_size(frame, [0.0, button_h]);
            frame
        };
        let return_to_game = button(tree, code::RETURN, text::RETURN, style::RETURN);
        let character_select = character_select.then(|| {
            button(
                tree,
                code::CHARACTER_SELECT,
                text::CHARACTER_SELECT,
                style::CHARACTER_SELECT,
            )
        });
        let log_out = button(tree, code::LOG_OUT, text::LOG_OUT, style::LOG_OUT);
        // Validated by its own construction (one column, ended).
        let _ = tree.set_code_layout(window, Some(layout));
        tree.raise_top_level(window);
        Self {
            window,
            prompt,
            return_to_game,
            character_select,
            log_out,
            prompt_native,
        }
    }

    /// Re-sizes the window to the prompt as measured now (its string lands
    /// after the open; a language switch changes it) and centres it on the
    /// screen as it is now (a resized window).
    pub fn relayout(&mut self, tree: &mut Tree, res: &mut Resources) {
        let prompt = prompt_size(res, tree.scale());
        if self.prompt_native.map(f32::to_bits) != prompt.map(f32::to_bits) {
            self.prompt_native = prompt;
            tree.set_min_size(self.prompt, prompt);
        }
        let layout = code_layout(self.character_select.is_some());
        let button_h = button::native_height(tree.scale());
        let rect = centred(
            tree,
            window_size(&layout, prompt, self.character_select.is_some(), button_h),
        );
        // Already there: nothing to move.
        if tree.rect(self.window) == Some(rect) {
            return;
        }
        let root = tree.content_size(tree.root());
        let flags = frame_flags::LEFT | frame_flags::TOP;
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
    }

    /// The choice a notify makes: a click (`Activated`) on one of the
    /// buttons; Escape and Enter reach the cancel and default buttons as
    /// clicks.
    pub fn choice(&self, notify: Notify) -> Option<LogoutChoice> {
        let Notify::Activated(frame) = notify else {
            return None;
        };
        if frame == self.return_to_game {
            Some(LogoutChoice::ReturnToGame)
        } else if Some(frame) == self.character_select {
            Some(LogoutChoice::CharacterSelect)
        } else if frame == self.log_out {
            Some(LogoutChoice::LogOut)
        } else {
            None
        }
    }

    /// Closes the dialog: its frames drop now.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
