//! The character-select screen's delete-character dialog ([`delete_layout`],
//! `open`). The screen opens and closes it (`CharSelectScreen::open_delete`)
//! and holds its typed-name guard.
//!
//! **Runtime text.** The character name is drawn only through
//! `SlotValue::Glyphs(card.name.as_str_for_glyph())`, called inline in the
//! request ([`DeletePrompt`]). The dialog's edit text never leaves the
//! [`EditBox`].

use std::sync::Arc;

use eden_client::CharacterName;
use eden_client::pregame::{CharacterCard, PregameCharacters};
use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::Measure;
use super::super::strings::{TextSlot, shown};
use super::super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::super::ui_art::RichText;
use super::super::widgets::button::{self, Button};
use super::super::widgets::edit_box::{self, EditBox, EditStyle};
use super::super::widgets::window_frame::{self, Window};
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree, UiScale,
    Unit,
};
use super::char_select::{button_skin, line_request, measure_key, text_height};

/// The prompt string; its `%str1%` is the name.
pub const PROMPT: u32 = 0x1d5;
/// Its code.
pub const PROMPT_CODE: u32 = 0;
/// The edit field's code.
pub const EDIT_CODE: u32 = 1;
/// The edit field's style.
pub const EDIT_STYLE: u32 = 0x2_c300;
/// The Delete button's code; created disabled.
pub const DELETE_CODE: u32 = 2;
/// Delete's style: registers Enter.
pub const DELETE_STYLE: u32 = 0x4_4300;
/// Delete's label.
pub const DELETE_TEXT: u32 = 0x1c0;
/// Cancel's code.
pub const CANCEL_CODE: u32 = 3;
/// Cancel's style: registers Escape.
pub const CANCEL_STYLE: u32 = 0x4_2300;
/// Cancel's label.
pub const CANCEL_TEXT: u32 = 0x18;
/// The dialog's default text style: its text height is the layout's gap.
pub const DIALOG_STYLE: u32 = 8;
/// The dialog's code: a captionless skinned panel under the select screen,
/// centred on the root.
pub const DIALOG_CODE: u32 = 0xf;

/// The open delete dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeleteIds {
    /// The dialog window (a root child).
    pub window: FrameId,
    /// Code 0.
    pub prompt: FrameId,
    /// Code 1.
    pub edit: FrameId,
    /// Code 2.
    pub delete: FrameId,
    /// Code 3.
    pub cancel: FrameId,
    /// The roster slot it deletes.
    pub slot: usize,
}

/// The delete dialog's prompt: the client string (`If you are certain you wish
/// to delete "%str1%," …`) resolves with its `%str1%` as `RunContent::Slot(0)`,
/// filled here at the draw call with the name. The band is keyed by the slot's
/// generation, never by the name.
#[derive(Debug)]
pub struct DeletePrompt {
    name: PromptName,
    prompt: TextSlot,
}

/// Whose name the prompt shows.
#[derive(Debug)]
enum PromptName {
    /// A roster card's.
    Card(Arc<PregameCharacters>, usize),
    /// A given name (the mercenary roster's delete box, the same box with its
    /// own prompt).
    Given(CharacterName),
}

impl Control for DeletePrompt {
    fn kind(&self) -> &'static str {
        "label"
    }
    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let name = match &self.name {
            PromptName::Card(roster, slot) => match roster.characters().get(*slot) {
                Some(card) => &card.name,
                None => return,
            },
            PromptName::Given(name) => name,
        };
        let Some((prompt, generation)) = shown(&self.prompt, res.strings()) else {
            return;
        };
        // The real name with the Obfuscator on, as GWToolbox leaves it.
        let slots = [SlotValue::Glyphs(name.as_str_for_glyph())];
        let req = prompt_request(prompt.rich(), view.rect, view.id, generation, &slots);
        text::frame_text(out, res, &req, view);
    }
}

/// The prompt's request: left-aligned and wrapping.
fn prompt_request<'a>(
    text: &'a RichText,
    rect: Rect,
    frame: FrameId,
    generation: u32,
    slots: &'a [SlotValue<'a>],
) -> TextRequest<'a> {
    TextRequest {
        flags: LayoutFlags(0),
        ..line_request(text, rect, 0, frame, generation, slots)
    }
}

/// The native sizes [`delete_layout`] asks for.
pub mod native {
    use super::Unit;
    /// The width the prompt and the edit are asked at.
    pub const ASK_W: Unit = 300.0;
    /// Each button's minimum width.
    pub const BUTTON_MIN_W: Unit = 120.0;
    /// The content's minimum width.
    pub const MIN_W: Unit = 240.0;
}

/// The delete dialog's frame size and its children's rects in its content
/// rect (the tree adds `window_frame::client_border(0)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeleteLayout {
    /// The dialog frame: the content plus the client border.
    pub size: [Unit; 2],
    /// Prompt (code 0).
    pub prompt: Rect,
    /// Edit (code 1).
    pub edit: Rect,
    /// Delete (code 2).
    pub delete: Rect,
    /// Cancel (code 3).
    pub cancel: Rect,
}

/// The dialog's sizes. `h` = its default text height, style 8:
///
/// - native: width `max(prompt, edit, 240)`, both asked at 300 wide; height
///   `prompt + h + edit + h + the taller button`;
/// - placement: the prompt left and top at its native size, a gap `h`, the edit
///   full width, a gap `h`, then Cancel (code 3) and Delete (code 2) right to
///   left on the bottom, each at least 120 wide, no gap between them.
///
/// `prompt` is its measured `[width, height]` at 300 wide; `None` takes 300
/// and two Body lines (until its string loads: the English prompt with a fixture name wraps
/// to two lines at 300 from `Normal` up, and to three at `Small`, with the retail
/// archive). The prompt's own style is Body. The four parts keep the default
/// style, and only `h` is style 8. The edit's and the buttons' native heights are
/// a Body line plus their borders ([`edit_box::native_height`],
/// [`button::native_height`]).
pub fn delete_layout(scale: &UiScale, prompt: Option<[Unit; 2]>) -> DeleteLayout {
    use native::{ASK_W, BUTTON_MIN_W, MIN_W};
    let edit_h = edit_box::native_height(scale);
    let button_h = button::native_height(scale);
    let h = text_height(DIALOG_STYLE, scale);
    // Two lines at `text.rs`'s pitch, one line + 2.
    let two_lines = text_height(u32::MAX, scale) * 2.0 + 2.0;
    let [pw, ph] = prompt.unwrap_or([ASK_W, two_lines]);
    let w = pw.max(MIN_W);
    let content_h = ph + h + edit_h + h + button_h;
    let bottom = content_h - button_h;
    let cancel = Rect::new(w - BUTTON_MIN_W, bottom, BUTTON_MIN_W, button_h);
    let delete = Rect::new(cancel.x - BUTTON_MIN_W, bottom, BUTTON_MIN_W, button_h);
    let [left, top, right, below] = window_frame::client_border(0);
    DeleteLayout {
        size: [w + left + right, content_h + top + below],
        prompt: Rect::new(0.0, 0.0, pw, ph),
        edit: Rect::new(0.0, ph + h, w, edit_h),
        delete,
        cancel,
    }
}

/// The prompt's `[width, height]` for `card` laid out at [`native::ASK_W`].
pub(super) fn measure_prompt(
    res: &mut Resources,
    scale: &UiScale,
    card: &CharacterCard,
) -> Option<[Unit; 2]> {
    measure_prompt_text(res, scale, card, PROMPT)
}

/// [`measure_prompt`] with the prompt string `text` (the account-name
/// confirm's `0xe590`).
pub fn measure_prompt_text(
    res: &mut Resources,
    scale: &UiScale,
    card: &CharacterCard,
    text: u32,
) -> Option<[Unit; 2]> {
    let slots = [SlotValue::Glyphs(card.name.as_str_for_glyph())];
    let key = StringKey::Id(text);
    // As `prompt_request` draws it: left, wrapping, the hard shadow.
    let m = Measure::wrapped(0, native::ASK_W).effects(effect::SHADOW);
    measure_key(res, scale, key, &slots, m)
}

/// The dialog's frame, centred on the root.
fn dialog_rect(tree: &Tree, size: [Unit; 2]) -> Rect {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let [w, h] = size;
    Rect::new(
        ((screen.w - w) * 0.5).trunc(),
        ((screen.h - h) * 0.5).trunc(),
        w,
        h,
    )
}

/// Re-lays the open dialog `d` with its prompt measured at `prompt` (a
/// language switch changes the prompt).
pub(crate) fn relayout(tree: &mut Tree, d: &DeleteIds, prompt: [Unit; 2]) {
    let scale = *tree.scale();
    let layout = delete_layout(&scale, Some(prompt));
    let flags = frame_flags::LEFT | frame_flags::TOP;
    let rect = dialog_rect(tree, layout.size);
    let root = tree.content_size(tree.root());
    tree.set_position(d.window, FramePosition::from_rect(rect, root, flags));
    let content = tree.content_size(d.window);
    for (id, r) in [
        (d.prompt, layout.prompt),
        (d.edit, layout.edit),
        (d.delete, layout.delete),
        (d.cancel, layout.cancel),
    ] {
        tree.set_position(id, FramePosition::from_rect(r, content, flags));
    }
}

/// Opens the dialog for roster `slot` of `roster`: prompt, edit (key
/// focus), Delete (created disabled), Cancel, placed by [`delete_layout`]
/// with `prompt` (`None`: the stand-in size). A ROOT child (the client's belongs
/// to the select screen), so its Enter/Escape registrations and Esc-close work.
pub(super) fn open(
    tree: &mut Tree,
    roster: &Arc<PregameCharacters>,
    slot: usize,
    prompt: Option<[Unit; 2]>,
) -> DeleteIds {
    let name = PromptName::Card(Arc::clone(roster), slot);
    open_with(tree, name, &DELETE_BOX, slot, prompt, "CharDelete")
}

/// The box's strings and its edit: the delete box's, or the account-name
/// confirm's.
struct BoxTexts {
    prompt: u32,
    accept: u32,
    edit_style: u32,
    /// The edit's max char count (terminator included), if set.
    max_chars: Option<u32>,
}

const DELETE_BOX: BoxTexts = BoxTexts {
    prompt: PROMPT,
    accept: DELETE_TEXT,
    edit_style: EDIT_STYLE,
    max_chars: None,
};

/// The account-name page's confirm: the same children, codes, button styles and
/// sizes as this box, with `0xe590` naming roster card `slot`, an edit of style
/// `0x92e300` holding 20 units with the terminator, and Accept Name (`0xe58e`)
/// created disabled.
pub fn open_account_name(
    tree: &mut Tree,
    roster: &Arc<PregameCharacters>,
    slot: usize,
    prompt: Option<[Unit; 2]>,
) -> DeleteIds {
    let texts = BoxTexts {
        prompt: eden_client::vendor::acct_name::text::CONFIRM,
        accept: eden_client::vendor::acct_name::text::ACCEPT,
        edit_style: eden_client::vendor::acct_name::CONFIRM_EDIT_STYLE,
        max_chars: u32::try_from(eden_client::vendor::acct_name::NAME_UNITS + 1).ok(),
    };
    let name = PromptName::Card(Arc::clone(roster), slot);
    open_with(tree, name, &texts, slot, prompt, "AcctNameConfirm")
}

/// The same delete box over a given `name` with the prompt `text`: the
/// mercenary roster's remove, whose box is this one again (same children,
/// styles, sizes and guard).
pub fn open_named(
    tree: &mut Tree,
    text: u32,
    name: CharacterName,
    prompt: Option<[Unit; 2]>,
) -> DeleteIds {
    let texts = BoxTexts {
        prompt: text,
        ..DELETE_BOX
    };
    open_with(
        tree,
        PromptName::Given(name),
        &texts,
        0,
        prompt,
        "MercenaryDelete",
    )
}

fn open_with(
    tree: &mut Tree,
    name: PromptName,
    texts: &BoxTexts,
    slot: usize,
    prompt: Option<[Unit; 2]>,
    identity: &'static str,
) -> DeleteIds {
    let layout = delete_layout(tree.scale(), prompt);
    let rect = dialog_rect(tree, layout.size);
    // Not resizable; no floor, so a re-measure may shrink it.
    let window = window_frame::add_dialog(
        tree,
        tree.root(),
        rect,
        Box::new(Window::untitled()),
        false,
        (None, Some(identity)),
    );
    let child = |tree: &mut Tree, rect: Rect, control: Box<dyn Control>, code: u32| {
        // Content-relative, kept at the content's top-left.
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let id = tree.add_anchored(window, FrameSpec::new(rect, control), flags);
        tree.set_identity(id, Some(code), None);
        id
    };
    let prompt = child(
        tree,
        layout.prompt,
        Box::new(DeletePrompt {
            name,
            prompt: TextSlot::new(StringKey::Id(texts.prompt)),
        }),
        PROMPT_CODE,
    );
    tree.set_mouse_enabled(prompt, false);
    let mut edit_box = EditBox::new();
    edit_box.set_style(EditStyle::from_bits(texts.edit_style));
    if let Some(max) = texts.max_chars {
        edit_box.set_max_char_count(max);
    }
    let edit = child(tree, layout.edit, Box::new(edit_box), EDIT_CODE);
    let del = child(
        tree,
        layout.delete,
        Box::new(
            Button::new(
                LabelText::client(texts.accept),
                TextSource::Authored(texts.accept),
                button_skin(DELETE_STYLE),
            )
            .with_style(DELETE_STYLE),
        ),
        DELETE_CODE,
    );
    tree.set_enabled(del, false);
    let cancel = child(
        tree,
        layout.cancel,
        Box::new(
            Button::new(
                LabelText::client(CANCEL_TEXT),
                TextSource::Authored(CANCEL_TEXT),
                button_skin(CANCEL_STYLE),
            )
            .with_style(CANCEL_STYLE),
        ),
        CANCEL_CODE,
    );
    tree.raise_top_level(window);
    // Takes key focus (except on mobile).
    tree.set_key_focus(Some(edit));
    DeleteIds {
        window,
        prompt,
        edit,
        delete: del,
        cancel,
        slot,
    }
}
