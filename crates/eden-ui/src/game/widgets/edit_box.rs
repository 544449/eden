//! The edit box: the client's edit control as the game UI
//! skins it. Single line.
//!
//! Every number is the client's unless it says otherwise.
//!
//! **What the control must satisfy**:
//! - [`EditBox`] has no public masked mode, and no constructor or style bit
//!   that could select one. The login password is [`CredentialEdit`], a type
//!   of its own that owns a masked box privately; nothing outside this file can
//!   reach that box. The one other masked box is the login's account under pref
//!   flag `0x6b` (`HideAccountName`), through the crate-private
//!   `EditBox::set_account_hidden`; its text stays an ordinary typed account,
//!   not a credential;
//! - the text lives in storage that is zeroed on clear, on drop, on growth
//!   and past the end after a shrink;
//! - one UTF-16 buffer, dropped with the frame, no undo. Its only reader is
//!   `pub(crate)` (`EditBox::typed_units`), for `CharacterName::matches_typed`;
//! - nothing derived from the buffer leaves through `Debug` (configuration
//!   only) or the probe (the kind and [`TextSource::Typed`], `runtime:typed`);
//! - the clipboard: Ctrl+C / Ctrl+X queue a copy of the selection
//!   (cut then deletes it), Ctrl+V queues a paste request. The composition
//!   root drains them ([`crate::game::Tree::take_clipboard_request`]); a paste
//!   comes back as typed characters through [`crate::game::Tree::text`], so the max
//!   length and the style apply to it. The copy travels as [`CopiedText`],
//!   whose `Debug` prints no text.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use egui::epaint::Mesh;

use super::glide::{Ends, Glide, go_rows};
use super::tooltip;
use crate::game::skin;
use crate::game::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest};
use crate::game::tree::input::{Swipe, Swipes};
use crate::game::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use crate::game::{
    Blend, ButtonEvent, ClipboardRequest, Control, CopiedText, DrawList, FrameEvent, FrameId,
    FrameView, KeyEvent, KeyOutcome, MouseButton, Notify, Rect, Resources, TextSource, UiKey, Unit,
};

/// Skin while not focused, or focused and read-only: 32×16 nine-slice.
pub const ART_IDLE: u32 = 134_716;
/// Skin while focused and editable.
pub const ART_FOCUSED: u32 = 134_717;
/// Text colour, straight RGBA (`0xfff0f0f0`).
pub const TEXT_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// Text colour when disabled (`0xffa0a0a0`).
pub const TEXT_DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// The caret material's colour (`0xfff0f0f0`).
pub const CARET_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The selection fill (`0x60a096dc`).
pub const SELECTION_COLOUR: [u8; 4] = [0xa0, 0x96, 0xdc, 0x60];
/// Client border, y-up `{left, bottom, right, top}`: the skin's `{6, 3, 6, 3}`
/// (not the plain edit's `{4, 4, 4, 4}`).
pub const BORDER: [Unit; 4] = [6.0, 3.0, 6.0, 3.0];

/// The native height of an empty skinned edit, what a form's zero height
/// takes: the default text height plus the client border ([`BORDER`]).
pub fn native_height(scale: &crate::game::UiScale) -> Unit {
    let [_, bottom, _, top] = BORDER;
    crate::game::screens::char_select::text_height(u32::MAX, scale) + bottom + top
}
/// Horizontal scroll moves in steps of this many units.
pub const SCROLL_STEP: Unit = 80.0;
/// The max char count's default.
pub const DEFAULT_MAX_CHAR_COUNT: u32 = 0xffff;
/// The line break a box with [`EditBox::set_line_breaks`] stores for Enter.
const NEWLINE: u16 = 0x0a;
/// The box behind a run of invalid characters (char markup 1 → art part 3):
/// `0x80fa3232`, translucent red (the engine's default art).
pub const INVALID_COLOUR: [u8; 4] = [0xfa, 0x32, 0x32, 0x80];

/// A dialog's validity test for the typed text: one `true` per invalid UTF-16
/// unit. A plain `fn`, so it captures nothing and keeps
/// nothing.
pub type Validator = fn(&[u16]) -> Vec<bool>;

/// Style `0xc000`: how a typed character is re-cased (ASCII only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditCase {
    /// `0x0000`: as typed.
    #[default]
    AsTyped,
    /// `0x4000`: `A`–`Z` lower-cased.
    Lower,
    /// `0x8000`: `a`–`z` upper-cased.
    Upper,
    /// `0xc000`: upper-cased at the start and after a separator, lower-cased
    /// elsewhere (names, as in the delete dialog).
    Word,
}

/// The default tab-stop style: the Tab walk and a press on a dialog's
/// background focus only frames with it. [`EditBox::set_tab_stop`].
pub const TAB_STOP_STYLE: u32 = 0x1000;

/// The style bits the edit control reads (character revision, focus, paste). There
/// is deliberately no masked bit (`0x1000000`): that is [`CredentialEdit`]
/// (the one other mask, the login account under pref `0x6b`, is the
/// crate-private `EditBox::set_account_hidden`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent client style bits
pub struct EditStyle {
    /// `0xc000`.
    pub case: EditCase,
    /// `0x100000`: a separator only between two non-separators, as a space.
    pub collapse_spaces: bool,
    /// `0x400000`: no separators at all.
    pub no_spaces: bool,
    /// `0x2000`: letters (the letter test); with [`Self::digits`], letters or digits.
    pub letters: bool,
    /// `0x800000`: digits `0`–`9`.
    pub digits: bool,
    /// `0x2000000`: focus neither selects all nor collapses the selection.
    pub keep_selection: bool,
    /// `0x10000`: Ctrl+V does nothing.
    pub no_paste: bool,
}

impl EditStyle {
    /// From a style word. Bits Eden does not model (the
    /// masked `0x1000000`, multi-line `0x80000`, IME `0x20000`) are ignored.
    pub const fn from_bits(bits: u32) -> Self {
        Self {
            case: match bits & 0xc000 {
                0x4000 => EditCase::Lower,
                0x8000 => EditCase::Upper,
                0xc000 => EditCase::Word,
                _ => EditCase::AsTyped,
            },
            collapse_spaces: bits & 0x10_0000 != 0,
            no_spaces: bits & 0x40_0000 != 0,
            letters: bits & 0x2000 != 0,
            digits: bits & 0x80_0000 != 0,
            keep_selection: bits & 0x200_0000 != 0,
            no_paste: bits & 0x1_0000 != 0,
        }
    }

    /// The whole text is revised again only for these.
    const fn revises_text(self) -> bool {
        !matches!(self.case, EditCase::AsTyped) || self.collapse_spaces
    }
}

/// UTF-16 units in storage that is zeroed before it is let go: on
/// [`Units::wipe`], on drop, on a growth (the old allocation) and past the
/// end after a shrink. So no freed allocation keeps typed text. Every unit of
/// `store` is initialised (zero past `len`), which keeps this free of
/// `unsafe`.
struct Units {
    store: Vec<u16>,
    len: usize,
}

impl Units {
    const fn new() -> Self {
        Self {
            store: Vec::new(),
            len: 0,
        }
    }

    /// Zeroed storage for `n` units.
    fn with_capacity(n: usize) -> Self {
        Self {
            store: vec![0; n],
            len: 0,
        }
    }

    fn from_units(units: impl IntoIterator<Item = u16>) -> Self {
        let mut out = Self::new();
        for u in units {
            out.push(u);
        }
        out
    }

    /// Room for `total` units: a larger zeroed allocation, the text copied
    /// over, the old one wiped.
    fn reserve_total(&mut self, total: usize) {
        if total <= self.store.len() {
            return;
        }
        let grown = total.max(self.store.len().saturating_mul(2)).max(16);
        let mut next = vec![0; grown];
        if let (Some(to), Some(from)) = (next.get_mut(..self.len), self.store.get(..self.len)) {
            to.copy_from_slice(from);
        }
        std::mem::swap(&mut self.store, &mut next);
        // The old allocation is wiped as it drops.
        drop(Self {
            store: next,
            len: self.len,
        });
    }

    fn push(&mut self, u: u16) {
        let at = self.len;
        self.splice(at, at, &[u]);
    }

    /// Replaces `lo..hi` (clamped) with `with`; a vacated tail is zeroed.
    fn splice(&mut self, lo: usize, hi: usize, with: &[u16]) {
        let hi = hi.min(self.len);
        let lo = lo.min(hi);
        let new_len = self
            .len
            .saturating_sub(hi.saturating_sub(lo))
            .saturating_add(with.len());
        self.reserve_total(new_len);
        let to = lo.saturating_add(with.len());
        if hi != to && hi < self.len {
            self.store.copy_within(hi..self.len, to);
        }
        if let Some(dst) = self.store.get_mut(lo..to) {
            dst.copy_from_slice(with);
        }
        if let Some(tail) = self.store.get_mut(new_len..self.len) {
            tail.fill(0);
        }
        self.len = new_len;
    }

    fn truncate(&mut self, n: usize) {
        if n < self.len {
            self.splice(n, self.len, &[]);
        }
    }

    /// Zeroes every unit and empties it, keeping the allocation.
    fn wipe(&mut self) {
        wipe_units(&mut self.store);
        self.len = 0;
    }

    /// The whole allocation, for the zeroing tests.
    #[cfg(test)]
    fn raw(&self) -> &[u16] {
        &self.store
    }
}

/// Zeroes `v`; `black_box` keeps the writes from being elided before a free.
fn wipe_units(v: &mut [u16]) {
    v.fill(0);
    std::hint::black_box(v);
}

impl std::ops::Deref for Units {
    type Target = [u16];
    fn deref(&self) -> &[u16] {
        self.store.get(..self.len).unwrap_or_default()
    }
}

impl Drop for Units {
    fn drop(&mut self) {
        self.wipe();
        #[cfg(test)]
        tests::note_drop(&self.store);
    }
}

/// The single-line edit box. Not called `TextEdit`: a lint
/// matches egui's name.
#[allow(clippy::struct_excessive_bools)] // independent control state and style bits
pub struct EditBox {
    /// The typed text, UTF-16 units, no terminator.
    buf: Units,
    /// An IME composition in progress, drawn at the caret; never committed
    /// by the control (a commit arrives as typed characters).
    preedit: Units,
    /// Caret, a unit index into `buf`.
    caret: usize,
    /// Selection anchor. The selection is `caret..anchor` in either order.
    anchor: usize,
    /// The client's max char count: it counts the terminator.
    max_char_count: u32,
    read_only: bool,
    style: EditStyle,
    /// A clipboard request waiting for the composition root.
    clipboard: Option<ClipboardRequest>,
    /// Bumped on every change to what is drawn: the band cache key, and the
    /// key of `stops`.
    generation: u32,
    /// A press is being dragged.
    dragging: bool,
    /// Typing changed the text of this frame since the tree last asked
    /// ([`Control::take_notify`]).
    changed_notify: Option<FrameId>,
    /// The dialog's validity test, re-run on every change.
    validator: Option<Validator>,
    /// Per unit of `buf`: marked invalid.
    marks: Vec<bool>,
    /// The last draw's scroll offset (units, `<= 0`).
    scroll: Cell<Unit>,
    /// The last draw's caret stops: `(generation, [(unit index, x)])`, x from
    /// the text origin. Owned by this frame, keyed by its generation.
    stops: RefCell<(u32, Vec<(usize, Unit)>)>,
    /// The `px_per_unit` bits the stops were measured at: the glyph layout
    /// steps in device pixels, so a new scale is new stops.
    stops_scale: Cell<u32>,
    /// Style `0x1000000`: set only by [`CredentialEdit`], which
    /// owns this box privately. Not reachable through `EditBox`'s API.
    masked: bool,
    /// [`TAB_STOP_STYLE`]: Tab and a dialog press reach it ([`Control::tab_stop`]).
    tab_stop: bool,
    /// The prompt text ([`Self::set_prompt`]).
    prompt: Option<crate::game::strings::TextSlot>,
    /// Drawn behind the text ([`Self::set_ghost`]).
    ghost: String,
    /// Enter reports [`Notify::Activated`] ([`Self::set_submit_on_enter`]).
    submit: bool,
    /// Style `0x80000`: the text wraps in the client area from the top
    /// ([`Self::set_multi_line`]).
    multi_line: bool,
    /// Enter types a line break in the multi-line box
    /// ([`Self::set_line_breaks`]).
    line_breaks: bool,
    /// The last multi-line layout: the
    /// keys read it.
    lines: RefCell<Wrap>,
    /// The first displayed line.
    top: Cell<usize>,
    /// The x the caret keeps on Up / Down, from its line's start; `sticky_due`
    /// re-takes it from the caret at the next layout.
    sticky: Cell<Unit>,
    sticky_due: Cell<bool>,
    /// The wheel's remainder (120 per detent).
    wheel_acc: f32,
    /// A finger's scrolling of the multi-line box, by lines.
    glide: Glide,
    /// A GWToolbox text size for the text (the Notepad's
    /// [`Self::set_text_px`]); none: the frame's style.
    text_size: crate::game::text_size::SizedLine,
}

/// The multi-line box's last layout, what the keys and the wheel read (the
/// displayed lines, the caret's line and the page), kept as line indices.
#[derive(Clone, Debug, PartialEq)]
struct Wrap {
    /// The text generation it was made for.
    generation: u32,
    /// Each line's first unit index, ascending, the first 0.
    starts: Vec<usize>,
    /// One line's height (units).
    line_h: Unit,
    /// The client area's width (units): End's remembered x.
    width: Unit,
    /// The whole lines that fit in the client area's height, at least one.
    rows: usize,
    /// The caret's line at the layout: the displayed line holding it, else the
    /// last displayed one.
    caret_line: usize,
}

impl Default for Wrap {
    fn default() -> Self {
        Self {
            generation: u32::MAX,
            starts: vec![0],
            line_h: 0.0,
            width: 0.0,
            rows: 1,
            caret_line: 0,
        }
    }
}

impl Wrap {
    fn lines(&self) -> usize {
        self.starts.len().max(1)
    }

    /// The greatest first displayed line: the last page is full;
    /// 0 while every line fits.
    fn max_top(&self) -> usize {
        self.lines().saturating_sub(self.rows)
    }

    /// The displayed lines, first and last, for a wanted first line.
    fn view(&self, top: usize) -> (usize, usize) {
        let top = top.min(self.max_top());
        let bottom = top.saturating_add(self.rows).min(self.lines());
        (top, bottom.saturating_sub(1))
    }

    /// Line `line`'s end: the next line's start, or the text's end `len`.
    fn end(&self, line: usize, len: usize) -> usize {
        self.starts
            .get(line.saturating_add(1))
            .copied()
            .unwrap_or(len)
    }

    /// The first line of a page centred on `line` (grown a line up and a line
    /// down at a time while it fits), clamped.
    fn centred(&self, line: usize) -> usize {
        line.saturating_sub(self.rows.saturating_sub(1) >> 1)
            .min(self.max_top())
    }
}

impl Drop for EditBox {
    fn drop(&mut self) {
        self.buf.wipe();
        self.preedit.wipe();
        #[cfg(test)]
        note_edit_drop(EditDrop {
            credential: self.masked,
            zeroed: self
                .buf
                .raw()
                .iter()
                .chain(self.preedit.raw())
                .all(|&u| u == 0),
        });
    }
}

/// What one dropped edit box recorded (test builds only): whether it was the
/// masked one, and whether its storage was all zero. No length, no content.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditDrop {
    /// A [`CredentialEdit`]'s box.
    pub credential: bool,
    /// Every unit of its storage was zero.
    pub zeroed: bool,
}

#[cfg(test)]
thread_local! {
    static EDIT_DROPS: RefCell<Vec<EditDrop>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn note_edit_drop(d: EditDrop) {
    EDIT_DROPS.with(|v| v.borrow_mut().push(d));
}

/// The edit boxes dropped on this thread since the last call (test builds
/// only): the removal tests' probe.
#[cfg(test)]
pub(crate) fn take_edit_drops() -> Vec<EditDrop> {
    EDIT_DROPS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

impl std::fmt::Debug for EditBox {
    /// Configuration only: nothing derived from the buffer.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditBox")
            .field("max_char_count", &self.max_char_count)
            .field("read_only", &self.read_only)
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

impl Default for EditBox {
    fn default() -> Self {
        Self::new()
    }
}

impl EditBox {
    /// An empty, editable box with the client's default maximum.
    pub fn new() -> Self {
        Self {
            buf: Units::new(),
            preedit: Units::new(),
            caret: 0,
            anchor: 0,
            max_char_count: DEFAULT_MAX_CHAR_COUNT,
            read_only: false,
            style: EditStyle::from_bits(0),
            clipboard: None,
            generation: 0,
            dragging: false,
            changed_notify: None,
            validator: None,
            marks: Vec::new(),
            scroll: Cell::new(0.0),
            stops: RefCell::new((u32::MAX, Vec::new())),
            stops_scale: Cell::new(0),
            masked: false,
            tab_stop: true,
            prompt: None,
            ghost: String::new(),
            submit: false,
            multi_line: false,
            line_breaks: false,
            lines: RefCell::new(Wrap::default()),
            top: Cell::new(0),
            sticky: Cell::new(0.0),
            sticky_due: Cell::new(false),
            wheel_acc: 0.0,
            glide: Glide::default(),
            text_size: crate::game::text_size::SizedLine::default(),
        }
    }

    /// The text drawn at GWToolbox text size `px`
    /// (`NotePadWindow.cpp` 205–206 `PushFont(font, settings.font_size)`
    /// round its `InputTextMultiline`); `None`: the frame's style. A change
    /// re-lays the text out.
    pub fn set_text_px(&mut self, px: Option<u32>) {
        if self.text_size.set(px) {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Multi-line (the guild MOTD's box).
    /// The text wraps at the client area's width from its top left and the view
    /// shows whole lines from its first displayed one. Eden's wrap: greedy at
    /// spaces over the caret stops (a word wider than the line breaks at a
    /// character). Its keys: `multi_key`.
    pub fn set_multi_line(&mut self, on: bool) {
        self.multi_line = on;
        self.changed();
    }

    /// Eden-only, for its own multi-line boxes: Enter types a line break
    /// ([`NEWLINE`], kept in the text, a new wrap line) instead of notifying
    /// the parent. The game's boxes leave it off.
    pub fn set_line_breaks(&mut self, on: bool) {
        self.line_breaks = on;
    }

    /// The prompt text: shown instead of the text while the text is empty, the
    /// box is not focused and the prompt has resolved; drawn as the text is.
    pub fn set_prompt(&mut self, prompt: Option<eden_client::ui_strings::StringKey>) {
        // A kept slot keeps its text until the new prompt lands.
        self.prompt =
            prompt.map(|key| crate::game::strings::TextSlot::renew(self.prompt.take(), key));
    }

    /// The prompt's key, if one is set (a probe).
    #[must_use]
    pub fn prompt_key(&self) -> Option<eden_client::ui_strings::StringKey> {
        self.prompt
            .as_ref()
            .map(crate::game::strings::TextSlot::key)
    }

    /// Enter on the focused box reports [`Notify::Activated`] for it, as in the
    /// client's friends window add boxes. Off by default (the tree's default
    /// button takes Enter).
    pub fn set_submit_on_enter(&mut self, on: bool) {
        self.submit = on;
    }

    /// Whether the box carries [`TAB_STOP_STYLE`] (`true` until set): a box
    /// without it is focused only by a press on itself, never by Tab or a
    /// press on its dialog's background.
    pub fn set_tab_stop(&mut self, tab_stop: bool) {
        self.tab_stop = tab_stop;
    }

    /// The maximum character count `n`, counting the terminator: the box
    /// holds `n − 1` units (chat's `0x79` holds 120). Floored at 1. Text already
    /// over it is cut.
    pub fn set_max_char_count(&mut self, n: u32) {
        self.max_char_count = n.max(1);
        self.truncate_to_capacity();
    }

    /// Sets read-only.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// The login's account box under pref flag `0x6b` (`HideAccountName`):
    /// masked, it draws one
    /// [`MASK_CHAR`] per unit and refuses copy and cut, as the password does.
    /// Crate-private: `screens/login.rs` and the list editor's secret
    /// cells (`list_edit`, GWToolbox's `InputTextSecret`) call it. The client
    /// remakes the box when the flag changes and its caret is not kept; Eden
    /// keeps it (**OURS**).
    pub(crate) fn set_account_hidden(&mut self, hidden: bool) {
        if self.masked != hidden {
            self.masked = hidden;
            self.preedit.wipe();
            self.changed();
        }
    }

    /// The style ([`EditStyle::from_bits`]).
    /// Revises the text already there again.
    pub fn set_style(&mut self, style: EditStyle) {
        self.style = style;
        self.revise_text();
    }

    /// Over the maximum, the text is cut to it. Eden cuts
    /// at a code-point boundary, so a surrogate pair is never split (the
    /// client cuts units).
    fn truncate_to_capacity(&mut self) {
        let cap = self.capacity();
        if self.buf.len() <= cap {
            return;
        }
        let mut at = cap;
        if self.buf.get(at).copied().is_some_and(is_low_surrogate) {
            at = at.saturating_sub(1);
        }
        self.buf.truncate(at);
        self.caret = self.caret.min(at);
        self.anchor = self.anchor.min(at);
        self.changed();
    }

    /// With a case or collapse style, the character revision runs over the
    /// whole text (previous = the revised unit before, next = the original
    /// unit after); a refused unit is dropped and the caret and anchor close
    /// up. Then the cut to the maximum.
    fn revise_text(&mut self) {
        if self.style.revises_text() && self.preedit.is_empty() {
            let mut out = Units::with_capacity(self.buf.len());
            let (mut caret, mut anchor) = (self.caret, self.anchor);
            let mut prev = 0;
            for (i, &u) in self.buf.iter().enumerate() {
                let next = self.buf.get(i.saturating_add(1)).copied().unwrap_or(0);
                if let Some(r) = self.revise(u, prev, next) {
                    out.push(r);
                    prev = r;
                } else {
                    let kept = out.len();
                    if kept < caret {
                        caret = caret.saturating_sub(1);
                    }
                    if kept < anchor {
                        anchor = anchor.saturating_sub(1);
                    }
                }
            }
            (self.caret, self.anchor) = (caret, anchor);
            if *out != *self.buf {
                // The old text is wiped as it drops.
                self.buf = out;
                self.changed();
            }
        }
        self.truncate_to_capacity();
    }

    /// The typed text, UTF-16 units. The readers: the delete dialog
    /// passes it straight to `CharacterName::matches_typed`, the Name page's
    /// check, and the chat's sent line (`chat::SentLine`, whose `Debug` redacts
    /// it).
    pub(crate) fn typed_units(&self) -> &[u16] {
        &self.buf
    }

    /// A number box's value (its text as a whole
    /// number; `None` when empty or not one). Numbers only: no free text
    /// leaves the box this way.
    #[must_use]
    pub fn number(&self) -> Option<u32> {
        String::from_utf16_lossy(&self.buf).trim().parse().ok()
    }

    /// A number box's text set to `n`.
    pub fn set_number(&mut self, n: u32) {
        let units: Vec<u16> = n.to_string().encode_utf16().collect();
        let _ = self.set_text(&units);
    }

    /// A decimal box's value (its text as a float; `None` when empty or
    /// not one).
    #[must_use]
    pub fn decimal(&self) -> Option<f32> {
        String::from_utf16_lossy(&self.buf).trim().parse().ok()
    }

    /// A decimal box's text set to `v` with three decimals (`InputFloat`'s
    /// `"%.3f"`).
    pub fn set_decimal(&mut self, v: f32) {
        let units: Vec<u16> = format!("{v:.3}").encode_utf16().collect();
        let _ = self.set_text(&units);
    }

    /// Whether no unit is typed: the login screen's `BtnLogin` enable
    /// (the login legacy's is valid).
    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// **OURS**: `ghost` in grey behind the text of the focused single-line
    /// box, until the text changes. It is no part of the text.
    pub fn set_ghost(&mut self, ghost: &str) {
        if self.ghost != ghost {
            ghost.clone_into(&mut self.ghost);
        }
    }

    /// What [`Self::set_ghost`] shows.
    #[must_use]
    pub fn ghost(&self) -> &str {
        &self.ghost
    }

    /// Whether the caret is behind the last unit, with nothing selected.
    #[must_use]
    pub fn caret_at_end(&self) -> bool {
        self.caret == self.anchor && self.caret == self.typed_units().len()
    }

    /// The caret at the start and the text shown from it (a
    /// filled single-line box opened at its first character).
    pub fn caret_to_start(&mut self) {
        self.collapse(0);
        self.scroll.set(0.0);
    }

    /// Sets the text: the box emptied, then `units` typed at the caret
    /// (the chat's `"/"`). Returns whether they went in.
    pub(crate) fn set_text(&mut self, units: &[u16]) -> bool {
        self.clear();
        let ok = self.insert(units);
        if self.multi_line {
            // A multi-line box shows the new text
            // from its first line, the caret before it.
            self.collapse(0);
            self.top.set(0);
        }
        ok
    }

    /// Whether `unit` is typed anywhere (the account validity test's `'\\'`).
    pub(crate) fn contains(&self, unit: u16) -> bool {
        self.buf.contains(&unit)
    }

    fn capacity(&self) -> usize {
        usize::try_from(self.max_char_count.saturating_sub(1)).unwrap_or(usize::MAX)
    }

    /// The caret's unit index, for tests.
    #[cfg(test)]
    pub(crate) const fn caret(&self) -> usize {
        self.caret
    }

    fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.ghost.clear();
        self.marks = self.validator.map_or_default(|v| v(&self.buf));
    }

    /// The dialog's validity test (`None`: nothing is ever marked). Invalid
    /// characters are **kept** and drawn over a red box, as the client's
    /// friend-rename dialog and chat input do.
    pub fn set_validator(&mut self, validator: Option<Validator>) {
        self.validator = validator;
        self.changed();
    }

    /// Whether any typed character is marked invalid: the dialog disables
    /// its OK button on it (as the rename dialog does). Derived from the text,
    /// so never a probe field.
    pub fn has_invalid(&self) -> bool {
        self.marks.iter().any(|&m| m)
    }

    fn collapse(&mut self, at: usize) {
        self.caret = at;
        self.anchor = at;
    }

    /// Deletes the selection; the caret lands at its start.
    fn delete_selection(&mut self) -> bool {
        let (lo, hi) = self.selection();
        if lo == hi || hi > self.buf.len() {
            return false;
        }
        self.buf.splice(lo, hi, &[]);
        self.collapse(lo);
        self.changed();
        true
    }

    /// Typed input: refused when read-only or full (the room is
    /// `max − count + selection`, the count holding the terminator); each unit
    /// is revised against its neighbours and replaces the selection, then the
    /// whole text is revised. Returns whether the text changed.
    fn insert(&mut self, units: &[u16]) -> bool {
        let (lo, hi) = self.selection();
        let after = self
            .buf
            .len()
            .saturating_sub(hi.saturating_sub(lo))
            .saturating_add(units.len());
        if self.read_only || units.is_empty() || after > self.capacity() {
            return false;
        }
        let mut prev = lo
            .checked_sub(1)
            .and_then(|i| self.buf.get(i).copied())
            .unwrap_or(0);
        let next = self.buf.get(hi).copied().unwrap_or(0);
        let mut revised = Units::with_capacity(units.len());
        for (i, &u) in units.iter().enumerate() {
            let after_u = units.get(i.saturating_add(1)).copied().unwrap_or(next);
            let Some(r) = self.revise(u, prev, after_u) else {
                return false;
            };
            revised.push(r);
            prev = r;
        }
        self.delete_selection();
        let at = self.caret.min(self.buf.len());
        self.buf.splice(at, at, &revised);
        self.collapse(at.saturating_add(revised.len()));
        self.changed();
        self.revise_text();
        true
    }

    /// [`revise_char`], a line break kept in a box that takes them
    /// ([`Self::set_line_breaks`]).
    fn revise(&self, u: u16, prev: u16, next: u16) -> Option<u16> {
        if u == NEWLINE && self.line_breaks {
            return Some(u);
        }
        revise_char(self.style, u, prev, next)
    }

    /// Deletes the selection as an edit (the text is revised after). Returns
    /// whether the text changed.
    fn delete_edit(&mut self) -> bool {
        if self.read_only || !self.delete_selection() {
            return false;
        }
        self.revise_text();
        true
    }

    /// The selection as a copy request; `None` when it is empty, and always
    /// for the masked box (cut is copy then delete, so it refuses too).
    fn copy_request(&self) -> Option<ClipboardRequest> {
        if self.masked {
            return None;
        }
        let (lo, hi) = self.selection();
        let units = self.buf.get(lo..hi).filter(|s| !s.is_empty())?;
        Some(ClipboardRequest::Copy(CopiedText::new(
            String::from_utf16_lossy(units),
        )))
    }

    /// Moves the caret; the anchor follows unless extending.
    fn move_to(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.buf.len());
        if !extend {
            self.anchor = self.caret;
        }
        self.caret_moved();
    }

    /// A caret move changes the drawn text only while composing (the
    /// composition sits at the caret).
    fn caret_moved(&mut self) {
        if !self.preedit.is_empty() {
            self.changed();
        }
    }

    fn left(&mut self, ctrl: bool, shift: bool) {
        let (lo, hi) = self.selection();
        let at = if ctrl && self.masked {
            0
        } else if ctrl {
            word_prev(&self.buf, self.caret.saturating_sub(1))
        } else if !shift && lo != hi {
            lo
        } else {
            prev_boundary(&self.buf, self.caret)
        };
        self.move_to(at, shift);
    }

    fn right(&mut self, ctrl: bool, shift: bool) {
        let (lo, hi) = self.selection();
        let at = if ctrl && self.masked {
            self.buf.len()
        } else if ctrl {
            word_next(&self.buf, self.caret.saturating_add(1))
        } else if !shift && lo != hi {
            hi
        } else {
            next_boundary(&self.buf, self.caret)
        };
        self.move_to(at, shift);
    }

    /// Backspace: the selection, else the character before the caret.
    fn backspace(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if self.caret == self.anchor {
            self.anchor = prev_boundary(&self.buf, self.caret);
        }
        self.delete_edit()
    }

    /// Delete: the selection, else the character after the caret.
    fn delete(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if self.caret == self.anchor {
            self.anchor = next_boundary(&self.buf, self.caret);
        }
        self.delete_edit()
    }

    /// The text the glyph path draws: the buffer with any composition at the
    /// caret. Built per draw and wiped as it drops.
    fn display_for_glyph(&self) -> Units {
        let at = self.caret.min(self.buf.len());
        let (head, tail) = self.buf.split_at(at);
        let mut v = Units::with_capacity(self.buf.len().saturating_add(self.preedit.len()));
        v.splice(0, 0, head);
        v.splice(v.len(), v.len(), &self.preedit);
        v.splice(v.len(), v.len(), tail);
        v
    }

    /// Empties the box, zeroing the text's storage first (a dialog reset).
    pub fn clear(&mut self) {
        self.buf.wipe();
        self.preedit.wipe();
        self.collapse(0);
        self.dragging = false;
        self.changed();
    }

    /// Caret stops for the current generation, measured with the frame's text
    /// path. Each is a unit index at a code-point boundary and its x.
    fn stops_for(&self, res: &mut Resources, view: &FrameView<'_>, display: &[u16]) {
        let mut stops = self.stops.borrow_mut();
        let scale = view.scale.px_per_unit.to_bits();
        if stops.0 == self.generation && self.stops_scale.get() == scale {
            return;
        }
        self.stops_scale.set(scale);
        let mut v = vec![(0, 0.0)];
        let mut at = 0;
        if self.masked {
            // One '*' per unit: the stops are the mask's,
            // computed, so no string of the mask's length is ever built.
            let [first, step] = mask_metrics(res, view);
            while at < display.len() {
                at = next_boundary(display, at);
                v.push((at, mask_x(first, step, at)));
            }
            *stops = (self.generation, v);
            return;
        }
        // One layout of the whole text: each code point's cut (one
        // character of the lossy string per boundary).
        let all = glyph_text(display);
        let slots = [SlotValue::Glyphs(&all)];
        let req = request(view, &slots, Rect::new(0.0, 0.0, 1.0e6, 1.0e6), [0; 4], 0);
        let mut cuts = text::prefix_widths(res, &req, view.scale).into_iter();
        while at < display.len() {
            at = next_boundary(display, at);
            v.push((at, cuts.next().unwrap_or_default()));
        }
        *stops = (self.generation, v);
    }

    fn x_of(&self, index: usize) -> Unit {
        let stops = self.stops.borrow();
        stops
            .1
            .iter()
            .rev()
            .find(|(i, _)| *i <= index)
            .map_or(0.0, |&(_, x)| x)
    }

    /// The stop nearest `local_x` (frame-local units).
    /// Before the first draw of this generation, the end.
    fn index_at(&self, local_x: Unit) -> usize {
        let stops = self.stops.borrow();
        if stops.0 != self.generation {
            return self.buf.len();
        }
        let x = local_x - BORDER[0] - self.scroll.get();
        let mut best = (self.buf.len(), Unit::INFINITY);
        for &(i, sx) in &stops.1 {
            let d = (sx - x).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0.min(self.buf.len())
    }

    /// Invalid characters: a solid [`INVALID_COLOUR`] box under each run of
    /// marked units, the run's x extent, the line box grown by
    /// `{0, −1, 0, +1}`.
    fn draw_marks(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        req: &TextRequest<'_>,
        client: Rect,
        origin: Unit,
    ) {
        let line_h = text::measure(res, req, view.scale)[1];
        let top = client.y + (client.h - line_h) * 0.5 - 1.0;
        let white = res.white();
        out.with_clip(text::client_clip(view), |out| {
            let mut at = 0;
            while at < self.marks.len() {
                let marked = self.marks.get(at).copied().unwrap_or(false);
                let end = self
                    .marks
                    .iter()
                    .skip(at)
                    .position(|&m| m != marked)
                    .map_or(self.marks.len(), |n| at.saturating_add(n));
                if marked {
                    let x0 = origin + self.x_of(at);
                    let r = Rect::new(x0, top, origin + self.x_of(end) - x0, line_h + 2.0);
                    let dev = view.scale.to_device(r);
                    out.push_quad(
                        dev,
                        [0.0, 0.0, 1.0, 1.0],
                        white,
                        INVALID_COLOUR,
                        Blend::Alpha,
                    );
                }
                at = end;
            }
        });
    }

    /// The multi-line wrap of `display` at `width` over the caret stops
    /// ([`Self::set_multi_line`]): each line's first unit index, ascending,
    /// the first 0. Greedy: a line ends after its last space that still
    /// fits, or before the first stop past the width when it has none, and
    /// always after a [`NEWLINE`].
    fn wrap(&self, display: &[u16], width: Unit) -> Vec<usize> {
        let stops = self.stops.borrow();
        let mut starts = vec![0];
        let (mut start, mut start_x) = (0usize, 0.0);
        let mut space: Option<(usize, Unit)> = None;
        let mut prev = (0usize, 0.0);
        for &(i, x) in stops.1.iter().skip(1) {
            if x - start_x > width && prev.0 > start {
                let (b, bx) = space.filter(|&(b, _)| b > start).unwrap_or(prev);
                starts.push(b);
                start = b;
                start_x = bx;
                space = None;
            }
            let ends_space = i
                .checked_sub(1)
                .and_then(|k| display.get(k))
                .copied()
                .is_some_and(is_space);
            if ends_space {
                space = Some((i, x));
            }
            // A line break ends its line (only a box with line breaks
            // stores one).
            let ends_line = i
                .checked_sub(1)
                .and_then(|k| display.get(k))
                .is_some_and(|&u| u == NEWLINE);
            if ends_line {
                starts.push(i);
                start = i;
                start_x = x;
                space = None;
            }
            prev = (i, x);
        }
        starts
    }

    /// The line holding unit `index` and its start (`starts` from
    /// [`Self::wrap`]).
    fn line_of(starts: &[usize], index: usize) -> (usize, usize) {
        let row = starts.iter().rposition(|&s| s <= index).unwrap_or(0);
        (row, starts.get(row).copied().unwrap_or(0))
    }

    /// The multi-line layout: the wrap at `width`, the whole
    /// lines of `line_h` that fit in `height` (at least one), the first
    /// displayed line clamped so the last page is full, and the remembered
    /// x re-taken from the caret when a key asked for it.
    fn layout_multi(&self, display: &[u16], width: Unit, height: Unit, line_h: Unit) {
        let starts = self.wrap(display, width);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floored, clamped to [1, u16::MAX]; NaN casts to 0, floored at 1"
        )]
        let rows = ((height / line_h).floor().clamp(1.0, f32::from(u16::MAX)) as usize).max(1);
        let mut wrap = Wrap {
            generation: self.generation,
            starts,
            line_h,
            width,
            rows,
            caret_line: 0,
        };
        let (top, bottom) = wrap.view(self.top.get());
        self.top.set(top);
        let (row, _) = Self::line_of(&wrap.starts, self.caret);
        wrap.caret_line = if (top..=bottom).contains(&row) {
            row
        } else {
            bottom
        };
        if self.sticky_due.replace(false) {
            let (_, start) = Self::line_of(&wrap.starts, self.caret);
            self.sticky.set(self.x_of(self.caret) - self.x_of(start));
        }
        *self.lines.borrow_mut() = wrap;
    }

    /// The hit at the remembered x on `line`: the last
    /// caret stop of the line at or left of it, from the line's start. On a
    /// line that wraps into the next, its last unit is the furthest
    /// (assumed: so the caret stays on the line it was sent to).
    fn hit(&self, wrap: &Wrap, line: usize) -> usize {
        let len = self.buf.len();
        let start = wrap.starts.get(line).copied().unwrap_or(0).min(len);
        let end = wrap.end(line, len).min(len);
        let last = line.saturating_add(1) >= wrap.lines();
        let x0 = self.x_of(start);
        let sticky = self.sticky.get();
        let stops = self.stops.borrow();
        stops
            .1
            .iter()
            .filter(|&&(i, x)| i >= start && (i < end || (last && i == end)) && x - x0 <= sticky)
            .map(|&(i, _)| i)
            .max()
            .unwrap_or(start)
    }

    /// The view `steps` lines on, clamped.
    fn go_lines(&self, steps: i32) -> Ends {
        let mut top = self.top.get();
        let ends = go_rows(&mut top, self.lines.borrow().max_top(), steps);
        self.top.set(top);
        ends
    }

    /// After a key the single-line box handles: a caret that
    /// left the view scrolls it one line when it went just below it, else
    /// the view re-centres on it; a caret still in view has its x taken
    /// again at the next layout. Lines from the last layout.
    fn follow_caret(&self) {
        let wrap = self.lines.borrow();
        let (top, bottom) = wrap.view(self.top.get());
        let (row, _) = Self::line_of(&wrap.starts, self.caret);
        if (top..=bottom).contains(&row) {
            self.sticky_due.set(true);
        } else if row == bottom.saturating_add(1) {
            self.top.set(top.saturating_add(1));
        } else {
            self.top.set(wrap.centred(row));
        }
    }

    /// The multi-line box's keys, over the last
    /// layout's lines. `None`: the single-line box's key,
    /// then [`Self::follow_caret`].
    fn multi_key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> Option<KeyOutcome> {
        let (ctrl, shift) = (ev.mods.ctrl, ev.mods.shift);
        let wrap = self.lines.borrow().clone();
        let (top, bottom) = wrap.view(self.top.get());
        let line = wrap.caret_line;
        let len = self.buf.len();
        let start = |l: usize| wrap.starts.get(l).copied().unwrap_or(0).min(len);
        match ev.key {
            // Enter: the client reports it to the parent. Eden stores no newline
            // (it would be revised into a space; the MOTD's `0x200000` refuses
            // it outright), so only the notify is kept. A box with line breaks
            // types one (the base key).
            UiKey::Enter if self.line_breaks => None,
            UiKey::Enter => Some(KeyOutcome::Consumed(Some(Notify::Activated(view.id)))),
            // Escape goes to the parent.
            UiKey::Escape => Some(KeyOutcome::Consumed(Some(Notify::EditEscape(view.id)))),
            UiKey::Up | UiKey::Down => {
                let down = ev.key == UiKey::Down;
                let to = if down {
                    line.saturating_add(1).min(wrap.lines().saturating_sub(1))
                } else {
                    line.saturating_sub(1)
                };
                // On the first line Up hit-tests that line unless the caret
                // is at 0.
                if down || to != line || self.caret != 0 {
                    self.caret = self.hit(&wrap, to);
                }
                let (row, _) = Self::line_of(&wrap.starts, self.caret);
                if !(top..=bottom).contains(&row) {
                    let t = if down && row == bottom.saturating_add(1) {
                        top.saturating_add(1)
                    } else if !down && row.saturating_add(1) == top {
                        top.saturating_sub(1)
                    } else {
                        wrap.centred(row)
                    };
                    self.top.set(t);
                }
                if !shift {
                    self.anchor = self.caret;
                }
                Some(KeyOutcome::Consumed(None))
            }
            UiKey::Home | UiKey::End => {
                let end = ev.key == UiKey::End;
                self.sticky.set(if end { wrap.width } else { 0.0 });
                // With Ctrl, Home / End go to the text's start /
                // end, with no view change.
                let at = match (ctrl, end) {
                    (true, true) => len,
                    (true, false) => 0,
                    // Before a line break, which belongs to its line.
                    (false, true) => {
                        let e = wrap.end(line, len).min(len);
                        let broken =
                            e > start(line) && self.buf.get(e.saturating_sub(1)) == Some(&NEWLINE);
                        if broken { e.saturating_sub(1) } else { e }
                    }
                    (false, false) => start(line),
                };
                self.move_to(at, shift);
                Some(KeyOutcome::Consumed(None))
            }
            UiKey::PageUp => {
                if self.caret != 0 {
                    let t = top.saturating_sub(wrap.rows);
                    self.top.set(t);
                    self.move_to(start(t), shift);
                }
                Some(KeyOutcome::Consumed(None))
            }
            UiKey::PageDown => {
                let t = if bottom.saturating_add(1) < wrap.lines() {
                    bottom.saturating_add(1)
                } else {
                    top
                };
                self.top.set(t);
                self.move_to(start(t), shift);
                Some(KeyOutcome::Consumed(None))
            }
            _ => None,
        }
    }

    /// The multi-line box's text, caret and selection: the displayed wrap
    /// rows, the first displayed one at the client's top.
    fn draw_multi(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        client: Rect,
        display: &[u16],
    ) {
        let editable = !self.read_only;
        let colour = if view.enabled {
            TEXT_COLOUR
        } else {
            TEXT_DISABLED
        };
        let line_h = {
            let probe = [SlotValue::Glyphs("Ag")];
            let req = request(view, &probe, Rect::new(0.0, 0.0, 1.0e6, 1.0e6), [0; 4], 0);
            text::measure(res, &req, view.scale)[1].max(1.0)
        };
        self.layout_multi(display, client.w, client.h, line_h);
        let lines = self.lines.borrow();
        let starts = &lines.starts;
        let (top, bottom) = lines.view(self.top.get());
        let (caret_row, caret_start) = Self::line_of(starts, self.caret);
        let row_top = |r: usize| {
            let rel = r.saturating_sub(top);
            client.y + Unit::from(u16::try_from(rel).unwrap_or(u16::MAX)) * line_h
        };
        // Only the displayed lines are drawn, so no part line shows under the last
        // one.
        let shown = |r: usize| (top..=bottom).contains(&r);
        for (r, &s) in starts.iter().enumerate().filter(|(r, _)| shown(*r)) {
            let e = starts
                .get(r.saturating_add(1))
                .copied()
                .unwrap_or(display.len());
            let glyphs = glyph_text(display.get(s..e).unwrap_or_default());
            let slots = [SlotValue::Glyphs(&glyphs)];
            let rect = Rect::new(client.x, row_top(r), client.w * 2.0, line_h);
            let req = request(view, &slots, rect, colour, self.generation);
            text::client_text(out, res, &req, view, client);
        }
        let white = res.white();
        let (lo, hi) = self.selection();
        out.with_clip(text::client_clip(view), |out| {
            if view.caret_on && editable && lo == hi && self.preedit.is_empty() && shown(caret_row)
            {
                let dp = 1.0 / view.scale.px_per_unit;
                let cx = client.x + self.x_of(self.caret) - self.x_of(caret_start);
                let r = Rect::new(cx - dp, row_top(caret_row), 2.0 * dp, line_h);
                let dev = view.scale.to_device(r);
                out.push_quad(dev, [0.0, 0.0, 1.0, 1.0], white, CARET_COLOUR, Blend::Alpha);
            }
            if lo != hi && self.preedit.is_empty() {
                for (r, &s) in starts.iter().enumerate().filter(|(r, _)| shown(*r)) {
                    let e = starts
                        .get(r.saturating_add(1))
                        .copied()
                        .unwrap_or(display.len());
                    let (a, b) = (lo.max(s), hi.min(e));
                    if a >= b {
                        continue;
                    }
                    let x0 = client.x + self.x_of(a) - self.x_of(s);
                    let x1 = client.x + self.x_of(b) - self.x_of(s);
                    let rect = Rect::new(x0, row_top(r), x1 - x0, line_h);
                    let dev = view.scale.to_device(rect);
                    out.push_quad(
                        dev,
                        [0.0, 0.0, 1.0, 1.0],
                        white,
                        SELECTION_COLOUR,
                        Blend::Alpha,
                    );
                }
            }
        });
    }

    /// The multi-line box's hit: the row under `local`
    /// (frame-local units), then the stop nearest its x on that row. Before
    /// the first draw, the end.
    fn index_at_multi(&self, local: [Unit; 2]) -> usize {
        let lines = self.lines.borrow();
        if lines.generation != self.generation || lines.line_h <= 0.0 {
            return self.buf.len();
        }
        let (top, bottom) = lines.view(self.top.get());
        let y = local[1] - BORDER[3];
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floored, clamped non-negative"
        )]
        let rel = (y / lines.line_h).floor().max(0.0) as usize;
        let row = top.saturating_add(rel).min(bottom);
        let start = lines.starts.get(row).copied().unwrap_or(0);
        let end = lines.end(row, self.buf.len());
        let x = local[0] - BORDER[0] + self.x_of(start);
        let stops = self.stops.borrow();
        let mut best = (end.min(self.buf.len()), Unit::INFINITY);
        for &(i, sx) in stops.1.iter().filter(|(i, _)| (start..=end).contains(i)) {
            let d = (sx - x).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0.min(self.buf.len())
    }

    /// The scroll: bring the caret inside the client area in 80-unit
    /// steps, then clamp to `[width − text width, 0]`.
    fn scroll_to_caret(&self, caret_x: Unit, text_w: Unit, width: Unit) -> Unit {
        let mut s = self.scroll.get();
        let over = caret_x + s - width;
        let under = -(caret_x + s);
        if over > 0.0 {
            s -= (over / SCROLL_STEP).ceil() * SCROLL_STEP;
        } else if under > 0.0 {
            s += (under / SCROLL_STEP).ceil() * SCROLL_STEP;
        }
        s.max(width - text_w).min(0.0)
    }
}

/// One run drawing parameter slot 0, literally.
static RUN: std::sync::LazyLock<RichText> = std::sync::LazyLock::new(|| RichText {
    runs: vec![TextRun {
        content: RunContent::Slot(0),
        style: RunStyle::default(),
        break_before: Break::None,
        indent: 0,
        bullet: false,
    }],
    anchors: Vec::new(),
});

/// A text request for `s` in slot 0.
fn request<'a>(
    view: &FrameView<'_>,
    slots: &'a [SlotValue<'a>],
    rect: Rect,
    colour: [u8; 4],
    generation: u32,
) -> TextRequest<'a> {
    TextRequest {
        text: &RUN,
        rect,
        // Left, centred vertically, no extra effects; the frame's default style
        // in 0xfff0f0f0, or 0xffa0a0a0 disabled.
        style: u32::MAX,
        extra_effects: 0,
        colour: Some(colour),
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots,
        frame: view.id,
        generation,
    }
}

///How far a
/// toolbox edit's client moves down so its middle is the frame's middle as
/// drawn (`toolbox::EDIT_CLEAR`: it reads from row 2 to half a unit above
/// the bottom); the text's cap band centres on it in `text::text_runs`.
const TOOLBOX_TEXT_DROP: Unit =
    (crate::game::toolbox::EDIT_CLEAR[0] - crate::game::toolbox::EDIT_CLEAR[1]) * 0.5;

/// The frame rect less [`BORDER`].
fn client_rect(r: Rect) -> Rect {
    let [left, bottom, right, top] = BORDER;
    Rect::new(
        r.x + left,
        r.y + top,
        (r.w - left - right).max(0.0),
        (r.h - top - bottom).max(0.0),
    )
}

/// The mask glyph: every unit of a masked box shows as `*`.
pub const MASK_CHAR: char = '*';
const MASK_ONE: &str = "*";
const MASK_TWO: &str = "**";

/// `[first, step]` for the mask: the pen after one `*`, and each further
/// `*`'s advance (letter spacing included). Measured on constant strings.
fn mask_metrics(res: &mut Resources, view: &FrameView<'_>) -> [Unit; 2] {
    let mut width = |s: &str| {
        let slots = [SlotValue::Glyphs(s)];
        let req = request(view, &slots, Rect::new(0.0, 0.0, 1.0e6, 1.0e6), [0; 4], 0);
        text::measure(res, &req, view.scale)[0]
    };
    let one = width(MASK_ONE);
    let two = width(MASK_TWO);
    [one, two - one]
}

/// The pen before mask unit `at`.
fn mask_x(first: Unit, step: Unit, at: usize) -> Unit {
    match at.checked_sub(1) {
        None => 0.0,
        Some(n) => first + step * f32::from(u16::try_from(n).unwrap_or(u16::MAX)),
    }
}

/// Draws `count` mask glyphs from `origin` on the client's line: ONE `*` is
/// laid out and baked (its band key holds a constant request: generation 0,
/// origin 0, one item), then its quads are repeated. So no band key, string
/// or layout ever carries the count.
fn draw_mask(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    client: Rect,
    origin: Unit,
    colour: [u8; 4],
    count: usize,
) {
    if count == 0 {
        return;
    }
    let [first, step] = mask_metrics(res, view);
    let slots = [SlotValue::Glyphs(MASK_ONE)];
    let req = request(
        view,
        &slots,
        Rect::new(0.0, 0.0, 1.0e4, client.h),
        colour,
        0,
    );
    let mut one = DrawList::new(out.clip());
    text::text(&mut one, res, &req, view.scale);
    let px = view.scale.px_per_unit;
    let dy = (client.y * px).round();
    let clip = view
        .scale
        .to_device(client.intersect(view.rect).intersect(view.clip));
    out.with_clip(clip, |out| {
        for d in one.into_draws() {
            let mut all = Mesh::with_texture(d.mesh.texture_id);
            for i in 0..count {
                let dx = ((origin + mask_x(first, step, i)) * px).round();
                let mut m = d.mesh.clone();
                m.translate(egui::vec2(dx, dy));
                all.append(m);
            }
            out.push_mesh(all, d.blend);
        }
    });
}

/// The character revision: the unit to store for `u`
/// typed between `prev` and `next` (0 at an end), or `None` to refuse it.
fn revise_char(style: EditStyle, u: u16, prev: u16, next: u16) -> Option<u16> {
    // A control character is stored as a space (the multi-line `\n`
    // exception is not modelled).
    let c = if u < 0x20 || u == 0x7f { 0x20 } else { u };
    let lower = |c: u16| {
        if (0x41..=0x5a).contains(&c) {
            c | 0x20
        } else {
            c
        }
    };
    let upper = |c: u16| {
        if (0x61..=0x7a).contains(&c) {
            c & !0x20
        } else {
            c
        }
    };
    let c = match style.case {
        EditCase::AsTyped => c,
        EditCase::Word if prev != 0 && !is_space(prev) => lower(c),
        EditCase::Lower => lower(c),
        // Word case at the start or after a separator upper-cases.
        EditCase::Upper | EditCase::Word => upper(c),
    };
    if style.no_spaces && is_space(c) {
        return None;
    }
    if style.collapse_spaces && is_space(c) {
        return (prev != 0 && !is_space(prev) && !is_space(next)).then_some(0x20);
    }
    if style.letters || style.digits {
        let alpha = is_letter_unit(c);
        let digit = (0x30..=0x39).contains(&c);
        return ((style.letters && alpha) || (style.digits && digit)).then_some(c);
    }
    Some(c)
}

/// The letter test: fixed code-unit ranges, not Unicode's alphabetic class.
/// Latin-1 `0xc0..=0x17f` is whole (`×` and `÷` included); Greek and Cyrillic
/// `0x391..=0x45f`; Hangul compatibility jamo, syllables; Bopomofo; Hiragana;
/// Katakana; CJK unified and compatibility ideographs; full-width Latin.
fn is_letter_unit(u: u16) -> bool {
    const RANGES: [(u16, u16); 13] = [
        (0x41, 0x5a),
        (0x61, 0x7a),
        (0xc0, 0x17f),
        (0x391, 0x45f),
        (0x3041, 0x3094),
        (0x30a1, 0x30fe),
        (0x3105, 0x3129),
        (0x3131, 0x318e),
        (0x4e00, 0x9fa5),
        (0xac00, 0xd7a3),
        (0xf900, 0xfa6a),
        (0xff21, 0xff3a),
        (0xff41, 0xff5a),
    ];
    RANGES.iter().any(|&(lo, hi)| (lo..=hi).contains(&u))
}

/// `0x09`–`0x0d` and `0x20`, the client's word separators.
/// `units` as the text path draws and measures them: a [`NEWLINE`] is a
/// space at its line's end (the wrap breaks after it).
fn glyph_text(units: &[u16]) -> String {
    String::from_utf16_lossy(units).replace('\n', " ")
}

fn is_space(u: u16) -> bool {
    (0x09..=0x0d).contains(&u) || u == 0x20
}

fn is_low_surrogate(u: u16) -> bool {
    (0xdc00..=0xdfff).contains(&u)
}

fn prev_boundary(b: &[u16], i: usize) -> usize {
    let i = i.min(b.len());
    let one = i.saturating_sub(1);
    if one > 0 && b.get(one).copied().is_some_and(is_low_surrogate) {
        one.saturating_sub(1)
    } else {
        one
    }
}

fn next_boundary(b: &[u16], i: usize) -> usize {
    if i >= b.len() {
        return b.len();
    }
    let one = i.saturating_add(1);
    if b.get(one).copied().is_some_and(is_low_surrogate) {
        one.saturating_add(1).min(b.len())
    } else {
        one
    }
}

/// Ctrl+Left: back over separators, then to the word's start.
fn word_prev(b: &[u16], i: usize) -> usize {
    let mut j = i.min(b.len());
    while j > 0 && b.get(j).copied().is_some_and(is_space) {
        j = j.saturating_sub(1);
    }
    while j > 0 && !b.get(j.saturating_sub(1)).copied().is_some_and(is_space) {
        j = j.saturating_sub(1);
    }
    j
}

/// Ctrl+Right: over the word, then over separators.
fn word_next(b: &[u16], i: usize) -> usize {
    let mut j = i.min(b.len());
    while b.get(j).copied().is_some_and(|u| !is_space(u)) {
        j = j.saturating_add(1);
    }
    while b.get(j).copied().is_some_and(is_space) {
        j = j.saturating_add(1);
    }
    j
}

/// `view` drawn at `scale` (a text size's step).
fn with_scale<'a>(view: &FrameView<'_>, scale: &'a crate::game::UiScale) -> FrameView<'a> {
    FrameView {
        id: view.id,
        rect: view.rect,
        clip: view.clip,
        hovered: view.hovered,
        pressed: view.pressed,
        enabled: view.enabled,
        pointer: view.pointer,
        popup_open: view.popup_open,
        focused: view.focused,
        caret_on: view.caret_on,
        clips_self: view.clips_self,
        own_clip: view.own_clip,
        client: view.client,
        scale,
    }
}

impl EditBox {
    /// [`Control::draw`] at `view`'s scale.
    fn draw_at(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let editable = !self.read_only;
        let art = if view.focused && editable {
            ART_FOCUSED
        } else {
            ART_IDLE
        };
        skin::nine_slice(
            out,
            res,
            art,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );

        let mut client = client_rect(view.rect);
        if out.toolbox_look() && !self.multi_line {
            client.y += TOOLBOX_TEXT_DROP;
        }
        let display = self.display_for_glyph();
        self.stops_for(res, view, &display);
        if self.multi_line && !self.masked {
            self.draw_multi(view, out, res, client, &display);
            return;
        }
        let text_w = self.x_of(display.len());
        let caret_x = self.x_of(self.caret);
        let s = self.scroll_to_caret(caret_x, text_w, client.w);
        self.scroll.set(s);

        let origin = client.x + s;
        let colour = if view.enabled {
            TEXT_COLOUR
        } else {
            TEXT_DISABLED
        };
        let prompt = (self.buf.is_empty() && self.preedit.is_empty() && !view.focused)
            .then(|| {
                self.prompt
                    .as_ref()
                    .and_then(|p| crate::game::strings::shown(p, res.strings()))
            })
            .flatten();
        if let Some((text, generation)) = prompt {
            // A coded name (the party window's selected player) fills its
            // slots, as a label's.
            let slots = text.slots();
            let req = TextRequest {
                text: text.rich(),
                ..request(view, &slots, client, colour, generation)
            };
            text::client_text(out, res, &req, view, client);
        } else if self.masked {
            draw_mask(out, res, view, client, origin, colour, display.len());
        } else {
            let glyphs = String::from_utf16_lossy(&display);
            let rect = Rect::new(origin, client.y, text_w + client.w, client.h);
            let slots = [SlotValue::Glyphs(&glyphs)];
            let req = request(view, &slots, rect, colour, self.generation);
            if self.has_invalid() && self.preedit.is_empty() {
                self.draw_marks(out, res, view, &req, client, origin);
            }
            text::client_text(out, res, &req, view, client);
            if view.focused && !self.ghost.is_empty() && self.preedit.is_empty() {
                let slots = [SlotValue::Glyphs(&self.ghost)];
                let rect = Rect::new(origin + text_w, client.y, client.w, client.h);
                let req = request(view, &slots, rect, super::GREY, self.generation);
                text::client_text(out, res, &req, view, client);
            }
        }

        let white = res.white();
        let (lo, hi) = self.selection();
        out.with_clip(text::client_clip(view), |out| {
            // The caret: editable, no selection, no composition, over the text.
            // It shows only on the focused box and blinks with the UI's one phase:
            // the tree's [`FrameView::caret_on`].
            if view.caret_on && editable && lo == hi && self.preedit.is_empty() {
                let dp = 1.0 / view.scale.px_per_unit;
                let cx = origin + caret_x;
                let mut left = cx - dp;
                if left < client.x {
                    left += dp;
                } else if cx + dp > client.right() {
                    left -= dp;
                }
                let r = Rect::new(left, client.y, 2.0 * dp, client.h);
                let dev = view.scale.to_device(r);
                out.push_quad(dev, [0.0, 0.0, 1.0, 1.0], white, CARET_COLOUR, Blend::Alpha);
            }
            // The selection, over the caret's layer (Eden draws none while
            // composing).
            if lo != hi && self.preedit.is_empty() {
                let x0 = (origin + self.x_of(lo)).max(client.x);
                let x1 = (origin + self.x_of(hi)).min(client.right());
                if x1 > x0 {
                    let r = Rect::new(x0, client.y, x1 - x0, client.h);
                    let dev = view.scale.to_device(r);
                    out.push_quad(
                        dev,
                        [0.0, 0.0, 1.0, 1.0],
                        white,
                        SELECTION_COLOUR,
                        Blend::Alpha,
                    );
                }
            }
        });
    }
}

impl Control for EditBox {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // At the box's text size grown with the interface, when it has one.
        let probe = request(view, &[SlotValue::Glyphs("0")], view.rect, TEXT_COLOUR, 0);
        if let Some(s) = self.text_size.grown_scale(res, &probe, view.scale) {
            self.draw_at(&with_scale(view, &s), out, res);
        } else {
            self.draw_at(view, out, res);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(p) if view.enabled => {
                let at = if self.multi_line {
                    self.index_at_multi(p)
                } else {
                    self.index_at(p[0])
                };
                self.collapse(at);
                self.dragging = true;
                self.caret_moved();
                // Assumed: a press re-takes the x Up / Down
                // keep, as a horizontal key does.
                self.sticky_due.set(self.multi_line);
            }
            FrameEvent::Drag(p) if self.dragging => {
                let at = if self.multi_line {
                    self.index_at_multi([p[0] - view.rect.x, p[1] - view.rect.y])
                } else {
                    self.index_at(p[0] - view.rect.x)
                };
                self.caret = at;
                self.caret_moved();
            }
            FrameEvent::Release { .. } => self.dragging = false,
            _ => {}
        }
        None
    }

    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        // A double click: from the caret back over
        // separators to the word it ends, back to that word's start (the
        // anchor); from the caret on to the end of its word, then over the
        // separators after it (the caret). So a double click on a gap selects
        // the word before it and the gap.
        if ev.button == MouseButton::Primary && ev.pressed && ev.double && self.masked {
            // Eden: the mask has no words to show, so all of it.
            self.anchor = 0;
            self.caret = self.buf.len();
            self.dragging = false;
        } else if ev.button == MouseButton::Primary && ev.pressed && ev.double {
            let caret = self.caret.min(self.buf.len());
            let mut lo = caret;
            while lo > 0 && self.buf.get(lo).copied().is_some_and(is_space) {
                lo = lo.saturating_sub(1);
            }
            while lo > 0
                && !self
                    .buf
                    .get(lo.saturating_sub(1))
                    .copied()
                    .is_some_and(is_space)
            {
                lo = lo.saturating_sub(1);
            }
            let mut hi = caret;
            while self.buf.get(hi).copied().is_some_and(|u| !is_space(u)) {
                hi = hi.saturating_add(1);
            }
            while self.buf.get(hi).copied().is_some_and(is_space) {
                hi = hi.saturating_add(1);
            }
            self.anchor = lo;
            self.caret = hi;
            self.dragging = false;
        }
        None
    }

    fn kind(&self) -> &'static str {
        "edit"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Typed
    }

    fn focusable(&self) -> bool {
        true
    }

    fn tab_stop(&self) -> bool {
        self.tab_stop
    }

    fn takes_text(&self) -> bool {
        true
    }

    fn text_empty(&self) -> bool {
        self.is_empty()
    }

    /// The box clips its content to its own rect.
    fn clips_self(&self) -> bool {
        true
    }

    fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.clipboard.take()
    }

    fn take_notify(&mut self) -> Option<Notify> {
        self.changed_notify.take().map(Notify::EditChanged)
    }

    fn focus_changed(&mut self, _view: &FrameView<'_>, focused: bool) {
        // Focus gained or lost.
        if focused {
            // Select all, caret at the end, unless read-only or style
            // `0x2000000`.
            if !self.read_only && !self.style.keep_selection {
                self.anchor = 0;
                self.caret = self.buf.len();
            }
        } else {
            // The selection collapses to the caret (unless `0x2000000`), and
            // the composition is cancelled, not committed.
            if !self.style.keep_selection {
                self.anchor = self.caret;
            }
            self.dragging = false;
            if !self.preedit.is_empty() {
                self.preedit.wipe();
                self.changed();
            }
        }
    }

    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed {
            return KeyOutcome::Ignored;
        }
        if self.multi_line && !self.masked {
            if let Some(out) = self.multi_key(view, ev) {
                return out;
            }
            let out = self.base_key(view, ev);
            self.follow_caret();
            return out;
        }
        self.base_key(view, ev)
    }

    fn text(&mut self, view: &FrameView<'_>, ch: char) -> bool {
        // The focused edit takes every typed character, used or refused.
        let mut units = [0_u16; 2];
        let units = ch.encode_utf16(&mut units);
        if self.insert(units) {
            self.changed_notify = Some(view.id);
            if self.multi_line {
                // Assumed: typing in the multi-line box follows the caret as
                // the other keys do.
                self.follow_caret();
            }
        }
        true
    }

    /// The multi-line box's wheel: each event
    /// that completes a detent (120) moves the view one line, up for away,
    /// the caret staying; a single-line box does not use the wheel.
    fn wheel(&mut self, _view: &FrameView<'_>, delta: f32) -> bool {
        if !self.multi_line {
            return false;
        }
        self.glide.stop();
        let d =
            super::scroll_bar::detent(&mut self.wheel_acc, delta * super::scroll_bar::WHEEL_DETENT);
        let wrap = self.lines.borrow();
        let (top, _) = wrap.view(self.top.get());
        if d > 0.0 {
            self.top.set(top.saturating_sub(1));
        } else if d < 0.0 {
            self.top.set(top.saturating_add(1).min(wrap.max_top()));
        }
        true
    }

    /// OURS: a finger scrolls the lines, the caret staying as by the wheel; a
    /// tap, or a rest and then a drag, places it.
    fn swipes(&self, _view: &FrameView<'_>, _p: [Unit; 2]) -> Swipes {
        if self.multi_line && !self.masked && self.lines.borrow().max_top() > 0 {
            Swipes::Down
        } else {
            Swipes::No
        }
    }

    fn swipe(&mut self, _view: &FrameView<'_>, ev: Swipe) -> bool {
        let line_h = self.lines.borrow().line_h;
        let mut glide = self.glide;
        let ran = glide.swipe(ev, line_h, |n| self.go_lines(n));
        self.glide = glide;
        ran
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let line_h = self.lines.borrow().line_h;
        let mut glide = self.glide;
        glide.advance(dt, line_h, |n| self.go_lines(n));
        self.glide = glide;
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.glide.runs().then_some(0.0)
    }

    fn ime_preedit(&mut self, _view: &FrameView<'_>, text: &str) -> bool {
        // The masked box keeps no composition: the OS IME is off for it.
        if self.read_only || self.masked {
            return false;
        }
        self.preedit = Units::from_units(text.encode_utf16());
        self.changed();
        true
    }
}

impl EditBox {
    /// A pressed key on the single-line box.
    fn base_key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        // With Alt held no edit key and no shortcut acts, so Ctrl+Alt (AltGr)
        // only types (through text input).
        if ev.mods.alt {
            return KeyOutcome::Ignored;
        }
        let (ctrl, shift) = (ev.mods.ctrl, ev.mods.shift);
        let shortcut = ctrl;
        let mut changed = false;
        match ev.key {
            UiKey::Enter if self.line_breaks && self.multi_line => {
                changed = self.insert(&[NEWLINE]);
            }
            UiKey::Enter if self.submit => {
                return KeyOutcome::Consumed(Some(Notify::Activated(view.id)));
            }
            // These belong to the dialog: the tree's default / cancel buttons
            // and Tab ring act on them, and registered F1–F12 keys beat the
            // focus.
            UiKey::Enter | UiKey::Escape | UiKey::Tab | UiKey::F(_) => {
                return KeyOutcome::Ignored;
            }
            UiKey::Left => self.left(ctrl, shift),
            UiKey::Right => self.right(ctrl, shift),
            UiKey::Home => self.move_to(0, shift),
            UiKey::End => self.move_to(self.buf.len(), shift),
            UiKey::Backspace => changed = self.backspace(),
            UiKey::Delete => changed = self.delete(),
            UiKey::Char(c) if shortcut => match c.to_ascii_lowercase() {
                'a' => {
                    self.anchor = 0;
                    self.caret = self.buf.len();
                }
                'c' => self.clipboard = self.copy_request(),
                'x' if !self.read_only => {
                    if let Some(copy) = self.copy_request() {
                        self.clipboard = Some(copy);
                        changed = self.delete_edit();
                    }
                }
                'v' if !self.read_only && !self.style.no_paste => {
                    self.clipboard = Some(ClipboardRequest::Paste);
                }
                _ => {}
            },
            // Every other key: a focused control takes every key but the
            // top-priority registrations, so none reaches a game hotkey.
            // Typing, AltGr, Up/Down, Insert…
            _ => {}
        }
        KeyOutcome::Consumed(changed.then_some(Notify::EditChanged(view.id)))
    }
}

/// The password field's maximum character count, `0x65`, so 100
/// characters.
pub const PASSWORD_MAX_CHAR_COUNT: u32 = 0x65;

/// The login screen's password field: the edit control with the masked style
/// `0x1000000`. A type of its own, so [`EditBox`] has no public mask (its one
/// crate-private mask is the login account under pref `0x6b`).
///
/// - Draws one [`MASK_CHAR`] per unit; the caret, selection and scroll are
///   measured on the mask.
/// - **No exit from `eden-ui`**: no accessor to its units at any
///   visibility, only `CredentialEdit::is_empty` for `BtnLogin`; Ctrl+C and
///   Ctrl+X are taken and write nothing; Ctrl+V pastes in, under the maximum;
///   the OS IME is off ([`Control::ime_allowed`]) and a composition is dropped;
///   the probe shows [`TextSource::Credential`] ("masked"); it raises no change
///   notify, so not even the keystroke count leaves; `Debug` prints
///   `CredentialEdit { .. }`.
/// - Zeroed on [`CredentialEdit::clear`], on drop, and whenever its storage
///   grows or shrinks.
pub struct CredentialEdit {
    edit: EditBox,
    /// The OS caps-lock state, as last told ([`Control::caps_lock`]).
    caps: bool,
    /// Whether the caps-lock tip is fading in (true) or out.
    tip_on: bool,
    /// The tip's opacity, 0..=1, shared with its [`CapsLockTip`] frame.
    tip: Rc<Cell<f32>>,
}

/// The caps-lock tip's text, a string id.
pub const CAPS_TIP_TEXT: u32 = 0x2a;
/// Its fade, in and out, seconds.
pub const CAPS_TIP_FADE: f32 = 0.15;
/// Its right edge sits this far in from the edit's right edge, its top flush
/// with the edit's top.
pub const CAPS_TIP_INSET: Unit = 16.0;

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 before the cast"
)]
pub(crate) fn scale_alpha(a: u8, opacity: f32) -> u8 {
    (f32::from(a) * opacity.clamp(0.0, 1.0))
        .round()
        .clamp(0.0, 255.0) as u8
}

/// The masked edit's caps-lock warning, a tip-skinned text box. The tree clips
/// a frame's draw to its ancestors, and the tip hangs below the field, so it is
/// a frame of its own that the screen places with its right edge at the field's
/// right edge less [`CAPS_TIP_INSET`] and its top at the field's top. It draws
/// at the opacity its [`CredentialEdit`] fades; it carries nothing typed (its
/// state comes from the platform's caps lock, focus and keys).
#[derive(Debug)]
pub struct CapsLockTip {
    opacity: Rc<Cell<f32>>,
    label: LabelText,
}

impl Control for CapsLockTip {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let opacity = self.opacity.get().clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        // The opacity scales the whole tip: the skin and the text.
        let alpha = |a: u8| scale_alpha(a, opacity);
        let mut colour = text::style_row(u32::MAX).colour;
        colour[3] = alpha(colour[3]);
        let wrap = tooltip::max_width(tooltip::style::NARROW);
        let mut req = TextRequest {
            text: now.rich(),
            rect: Rect::new(0.0, 0.0, wrap, view.scale.screen[1]),
            style: u32::MAX,
            extra_effects: 0,
            colour: Some(colour),
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let [w, h] = tooltip::frame_size(text::measure(res, &req, view.scale));
        let r = Rect::new(view.rect.right() - w, view.rect.y, w, h);
        let tint = [0xff, 0xff, 0xff, alpha(0xff)];
        // Above every frame, as the client's tips are.
        out.on_top(|out| {
            let r = tooltip::draw_box(out, res, r, view.scale, tint, None);
            let [left, top, _, bottom] = tooltip::BORDER;
            req.rect = Rect::new(r.x + left, r.y + top, wrap, h - top - bottom);
            text::text(out, res, &req, view.scale);
        });
    }

    fn kind(&self) -> &'static str {
        "caps-tip"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(CAPS_TIP_TEXT)
    }
}

impl std::fmt::Debug for CredentialEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CredentialEdit { .. }")
    }
}

impl CredentialEdit {
    /// An empty masked field holding `max_char_count − 1` units
    /// ([`PASSWORD_MAX_CHAR_COUNT`] for the login screen).
    pub fn new(max_char_count: u32) -> Self {
        let mut edit = EditBox::new();
        edit.masked = true;
        edit.set_max_char_count(max_char_count);
        Self {
            edit,
            caps: false,
            tip_on: false,
            tip: Rc::new(Cell::new(0.0)),
        }
    }

    /// The second-factor dialog's code field
    /// (digits and no separators, **not** masked — the client
    /// draws the code — with a maximum count of 8). Still a credential to the
    /// tree: its text leaves only through `Self::take_code` and no dump shows
    /// it.
    pub fn code(max_char_count: u32, style_bits: u32) -> Self {
        let mut field = Self::new(max_char_count);
        field.edit.masked = false;
        field.edit.set_style(EditStyle::from_bits(style_bits));
        field
    }

    /// The control for this field's caps-lock tip frame (see [`CapsLockTip`]).
    pub fn caps_tip(&self) -> CapsLockTip {
        CapsLockTip {
            opacity: Rc::clone(&self.tip),
            label: LabelText::client(CAPS_TIP_TEXT),
        }
    }

    /// Zeroes the text, then empties it.
    pub fn clear(&mut self) {
        self.edit.clear();
    }

    /// Whether the field is empty: the one bit that leaves this type besides
    /// the take-and-zero reads below, for `BtnLogin`'s enable in
    /// `screens/login.rs` and for whether the phone's keyboard opens by itself
    /// (`Tree::text_focus`), and nothing else. The tree shows that enable only
    /// as "credential-gated".
    pub(crate) fn is_empty(&self) -> bool {
        self.edit.is_empty()
    }

    /// The password complexity check
    /// (`length(password) > 6`) on the typed text, for
    /// the account-create e-mail page's check row. One bit, as
    /// [`Self::is_empty`]; no text leaves.
    pub(crate) fn longer_than(&self, units: usize) -> bool {
        self.edit.typed_units().len() > units
    }

    /// A digest of the typed text under a
    /// key made once per process (`RandomState`), for comparing two fields
    /// (the page's "retype password" row) without the text leaving: equal
    /// texts give equal digests; the digest is meaningless outside the
    /// process.
    pub(crate) fn text_digest(&self) -> u64 {
        use std::hash::BuildHasher;
        static KEY: std::sync::OnceLock<std::collections::hash_map::RandomState> =
            std::sync::OnceLock::new();
        KEY.get_or_init(std::collections::hash_map::RandomState::new)
            .hash_one(self.edit.typed_units())
    }

    /// A shot page's invented entry (never a real password).
    pub(crate) fn set_text_for_shot(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let _ = self.edit.set_text(&units);
    }

    /// Log In's read: the typed text moved into a redacted
    /// [`eden_core::Password`], then the field zeroed and emptied, as the
    /// client's login collects `{account, password}` and hands them on.
    /// With [`Self::take_code`], the only exit
    /// of the masked text; its one caller is `LoginScreen::take_credentials`.
    pub(crate) fn take_password(&mut self) -> eden_core::Password {
        eden_core::Password::new(self.take_text())
    }

    /// [`Self::take_password`] for a one-time code (`LoginScreen::take_code`).
    pub(crate) fn take_code(&mut self) -> eden_core::OtpCode {
        eden_core::OtpCode::new(self.take_text())
    }

    fn take_text(&mut self) -> String {
        let text = String::from_utf16_lossy(self.edit.typed_units());
        self.edit.clear();
        text
    }
}

impl Control for CredentialEdit {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.edit.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.edit.event(view, ev)
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        self.edit.button(view, ev)
    }

    fn kind(&self) -> &'static str {
        "credential-edit"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Credential
    }

    fn focusable(&self) -> bool {
        true
    }

    fn takes_text(&self) -> bool {
        true
    }

    fn text_empty(&self) -> bool {
        self.is_empty()
    }

    /// As [`EditBox`]'s: clips to its own rect.
    fn clips_self(&self) -> bool {
        true
    }

    fn ime_allowed(&self) -> bool {
        // Android: IME is the only way to type there (the soft keyboard
        // opens only while IME is allowed); the desktop keeps it off.
        cfg!(target_os = "android")
    }

    fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        // Only a paste request can be queued: `copy_request` refuses.
        self.edit.take_clipboard_request()
    }

    fn take_notify(&mut self) -> Option<Notify> {
        let _ = self.edit.take_notify();
        None
    }

    fn focus_changed(&mut self, view: &FrameView<'_>, focused: bool) {
        self.edit.focus_changed(view, focused);
        // Losing focus hides the tip; gaining it shows it from the caps state,
        // which the tree tells right after ([`Self::caps_lock`]).
        if !focused {
            self.tip_on = false;
        }
    }

    fn caps_lock(&mut self, _view: &FrameView<'_>, on: bool) {
        self.caps = on;
        self.tip_on = on;
    }

    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        // A key press shows the tip by the caps lock state.
        if ev.pressed {
            self.tip_on = self.caps;
        }
        match self.edit.key(view, ev) {
            KeyOutcome::Consumed(_) => KeyOutcome::Consumed(None),
            KeyOutcome::Ignored => KeyOutcome::Ignored,
        }
    }

    fn text(&mut self, view: &FrameView<'_>, ch: char) -> bool {
        // Typing into the masked field hides the tip.
        self.tip_on = false;
        self.edit.text(view, ch)
    }

    fn ime_preedit(&mut self, _view: &FrameView<'_>, _text: &str) -> bool {
        false
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let target = if self.tip_on { 1.0 } else { 0.0 };
        let now = self.tip.get();
        let step = dt.max(0.0) / CAPS_TIP_FADE;
        let next = if now < target {
            (now + step).min(target)
        } else {
            (now - step).max(target)
        };
        self.tip.set(next);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        let target = if self.tip_on { 1.0 } else { 0.0 };
        ((self.tip.get() - target).abs() > 0.0).then_some(0.0)
    }
}

#[cfg(test)]
mod tests;
