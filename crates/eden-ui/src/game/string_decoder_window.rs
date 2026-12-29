//! GWToolbox's String Decoder window
//! (`Windows/StringDecoderWindow.cpp` `Draw`, `upstream/dev`): "Encoded
//! string id:" (hexadecimal), "Encoded string:", the Decode button, then
//! "Map" and the "Decode Map Name" button. A click (or Enter in a box) is a
//! [`StringDecoderAction`]; the host decodes (through the chat, as
//! GWToolbox's `WriteChat`) and writes the id's units back into the string
//! box ([`StringDecoderWindow::set_encoded`]).
//!
//! **OURS**: the id is typed as hex text (GWToolbox's `InputInt` has ± step
//! buttons and decodes on every change; here on Enter or Decode). The map is
//! GWToolbox's `MapPicker` (`StringDecoderWindow.cpp` 66: `{.none_label =
//! nullptr, .include_unavailable_maps = true}`, [`super::widgets::map_picker`]).
//! The window opens at GWToolbox's first-use height ([`SIZE`]) and at its
//! width or wider, so that the "Decode as" list shows the longest language
//! name whole ([`open_width`], **OURS**), its place Eden's; its rows scroll,
//! one control line each, every control centred in its row.
//!
//! (**OURS**): beside Decode a Copy button, under it a "Decode as"
//! language drop list (its rows the client's language names; a pick decodes
//! again), and last the
//! decoded text itself (`DecodedView`, client text, wrapped), which
//! Copy puts on the clipboard (the host's).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::Cell;

use eden_client::ui_art::RichText;

use super::form::{Grow, Placed};
use super::layout::frame_flags;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::drop_list::{self, DropList};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::map_picker::{MapCatalog, MapPicker, PickerSpec};
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// `SetNextWindowSize(256, 128, FirstUseEver)`: the window's size.
pub const SIZE: [Unit; 2] = [256.0, 128.0];
/// A label's column (**OURS**).
const LABEL_W: Unit = 110.0;
/// An edit box's height.
const EDIT_H: Unit = 20.0;
/// "Map"'s column (**OURS**).
const MAP_LABEL_W: Unit = 36.0;
/// The list's width for its native height.
const LANG_W: Unit = 100.0;
/// The widest language name the "Decode as" list shows, one line, in every
/// UI language (**measured**: eden-cli's
/// `the_decode_as_list_fits_the_widest_language_name` over the retail
/// strings and faces; the widest is language 17's "Simplified Chinese"
/// shown in language 17, the widest real one Russian's "Traditional
/// Chinese", 153). The window opens wide enough for it ([`open_width`]).
pub const LANG_NAME_W: Unit = 164.0;
/// The decoded text's height: three lines (**OURS**).
const DECODED_H: Unit = 54.0;
/// The longest string the box takes (GWToolbox's `encoded_size`, 2048).
const ENCODED_MAX: u32 = 2048;
/// `ItemSpacing` (**OURS**).
const GAP: Unit = 6.0;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// A captioned, closable window; its body art shows the corner grip of
/// the axes it resizes in (both, a GWToolbox window's).
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [380.0, 220.0];
/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;

/// The decoded text, wrapped (nothing before a decode).
#[derive(Debug, Default)]
struct DecodedView {
    text: Option<RichText>,
    generation: u32,
}

impl Control for DecodedView {
    fn kind(&self) -> &'static str {
        "string_decoder_decoded"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(rich) = self.text.as_ref() else {
            return;
        };
        let req = TextRequest {
            text: rich,
            rect: view.rect,
            style: text::DEFAULT_STYLE,
            extra_effects: 0,
            colour: Some([0xff; 4]),
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: self.generation,
        };
        let _ = text::frame_text(out, res, &req, view);
    }
}

/// The window's words: GWToolbox's.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// The title (`Name()`).
    pub title: &'a str,
    /// "Encoded string id:", "Encoded string:", "Map".
    pub labels: [&'a str; 3],
    /// "Decode", "Decode Map Name".
    pub buttons: [&'a str; 2],
    /// "Decode as", "Copy".
    pub extra: [&'a str; 2],
}

/// What a click on the window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StringDecoderAction {
    /// Decode: the id box's text and the string box's text.
    Decode {
        /// The id box, as typed.
        id: String,
        /// The string box, as typed.
        encoded: String,
    },
    /// Decode Map Name: the picked map's id (0: none).
    DecodeMap(u32),
    /// The map picker took the notify (its list opened, searched or picked).
    MapPicker,
    /// Copy the decoded text.
    Copy,
    /// Another "Decode as" language was picked: decode again in it.
    Language,
}

/// The open window.
#[derive(Debug)]
pub struct StringDecoderWindow {
    /// The window frame.
    pub window: FrameId,
    id_box: FrameId,
    encoded_box: FrameId,
    map: MapPicker,
    decode: FrameId,
    decode_map: FrameId,
    language: FrameId,
    copy: FrameId,
    decoded: FrameId,
    /// The controls that follow the width, where they lie at the opening
    /// one ([`Self::relayout`] moves them).
    placed: [Placed; 8],
    /// The client width it opened at.
    design_w: Unit,
    /// How much wider the controls were last laid.
    laid: Cell<Unit>,
}

fn authored(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn label(tree: &mut Tree, parent: FrameId, r: Rect, text: LabelText) -> FrameId {
    let l = Label::new(
        text,
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), ANCHOR)
}

fn edit(tree: &mut Tree, parent: FrameId, r: Rect, max: u32) -> FrameId {
    let mut e = EditBox::new();
    e.set_max_char_count(max);
    e.set_submit_on_enter(true);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(e)), ANCHOR)
}

fn button_at(tree: &mut Tree, parent: FrameId, r: Rect, text: &str) -> FrameId {
    let b = Button::new(authored(text), TextSource::Runtime, ButtonSkin::Standard);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(b)), ANCHOR)
}

/// The width it opens at: GWToolbox's first-use width, or wider so that the
/// "Decode as" list shows [`LANG_NAME_W`] whole beside its label
/// (**OURS**). `line` is the frame text's height.
pub fn open_width(line: Unit) -> Unit {
    let [left, _, right, _] = client_border(WINDOW_STYLE);
    let list = drop_list::drop_list_native(LANG_NAME_W, line)[0];
    SIZE[0].max(left + LABEL_W + GAP + list + BAR_WIDTH + CONTENT_GAP + right)
}

impl StringDecoderWindow {
    /// Opens it with `words`; the language list is `languages` (their name
    /// string ids), `selected` picked; the map picker lists `maps`.
    #[allow(clippy::too_many_lines, reason = "one window's frames")]
    pub fn open(
        tree: &mut Tree,
        words: Words<'_>,
        (languages, selected): (&[u32], usize),
        maps: MapCatalog,
    ) -> Self {
        let bh = button::native_height(tree.scale());
        // The bar's native height is one Body line plus its
        // border (32, a button's), not the button's height plus the border.
        let line = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let combo_h = drop_list::drop_list_native(LANG_W, line)[1];
        // One row height for every control; each is centred in its row.
        let row = bh.max(EDIT_H).max(combo_h);
        let y = |i: u8| TOP_PAD + Unit::from(i) * (row + GAP);
        let at = |i: u8, x: Unit, w: Unit, h: Unit| Rect::new(x, y(i) + (row - h) / 2.0, w, h);
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(ORIGIN[0], ORIGIN[1], open_width(line), SIZE[1]);
        let body_w = rect.w - left - right;
        let body_h = SIZE[1] - top_border - bottom;
        // The rows' width beside the body's scroll bar.
        let width = body_w - BAR_WIDTH - CONTENT_GAP;
        let chrome = Window::new(
            RichText::from_text(words.title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("string_decoder_window");
        // A GWToolbox window resizes both ways (`window_styles::GWTB`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [rect.w, rect.h],
            "QolStringDecoder",
        );
        // GWToolbox's rows, one control line each, scrolled when the window
        // is shorter than they are (an `ImGui` window's scroll).
        let body = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, body_w, body_h),
                Box::new(ScrollView::new(0.0)),
            ),
            ANCHOR | frame_flags::RIGHT | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(body, true);
        let field_x = LABEL_W + GAP;
        let field_w = width - field_x;
        label(
            tree,
            body,
            at(0, 0.0, LABEL_W, row),
            authored(words.labels[0]),
        );
        let id_box = edit(tree, body, at(0, field_x, field_w, EDIT_H), 8);
        label(
            tree,
            body,
            at(1, 0.0, LABEL_W, row),
            authored(words.labels[1]),
        );
        let encoded_box = edit(tree, body, at(1, field_x, field_w, EDIT_H), ENCODED_MAX);
        let half = (width - GAP) / 2.0;
        let decode = button_at(tree, body, at(2, 0.0, half, bh), words.buttons[0]);
        let copy = button_at(tree, body, at(2, half + GAP, half, bh), words.extra[1]);
        label(
            tree,
            body,
            at(3, 0.0, LABEL_W, row),
            authored(words.extra[0]),
        );
        label(
            tree,
            body,
            at(4, 0.0, MAP_LABEL_W, row),
            authored(words.labels[2]),
        );
        let map = MapPicker::add(
            tree,
            (
                body,
                at(4, MAP_LABEL_W, width - MAP_LABEL_W, combo_h),
                ANCHOR,
            ),
            maps,
            PickerSpec::ANY_MAP_ID,
            vec![0],
        );
        let decode_map = button_at(tree, body, at(5, 0.0, width, bh), words.buttons[1]);
        let d = DropList::new(
            languages
                .iter()
                .map(|&id| LabelText::client(id))
                .collect::<Vec<_>>(),
            TextSource::Runtime,
            selected,
        );
        let language = tree.add_anchored(
            body,
            FrameSpec::new(at(3, field_x, field_w, combo_h), Box::new(d)),
            ANCHOR,
        );
        let decoded = tree.add_anchored(
            body,
            FrameSpec::new(
                Rect::new(0.0, y(6), width, DECODED_H),
                Box::new(DecodedView::default()),
            ),
            ANCHOR,
        );
        let content = y(6) + DECODED_H + GAP;
        if let Some(v) = tree.control_mut::<ScrollView>(body) {
            v.set_content_height(content);
            v.fit(Rect::new(0.0, 0.0, body_w, body_h));
        }
        // Each at the opening width, and how it takes a wider window
        // (GWToolbox's boxes and list are a share of theirs).
        let share = |at| Grow::Share { at, of: 2 };
        let placed = [
            (id_box, Grow::Fill),
            (encoded_box, Grow::Fill),
            (decode, share(0)),
            (copy, share(1)),
            (language, Grow::Fill),
            (map.bar, Grow::Fill),
            (decode_map, Grow::Fill),
            (decoded, Grow::Fill),
        ]
        .map(|(id, grow)| (id, tree.rect(id).unwrap_or_default(), grow));
        super::toolbox::place(tree, window, super::toolbox::key::STRING_DECODER);
        let w = Self {
            window,
            id_box,
            encoded_box,
            map,
            decode,
            decode_map,
            language,
            copy,
            decoded,
            placed,
            design_w: body_w,
            laid: Cell::new(0.0),
        };
        w.relayout(tree);
        w
    }

    /// The controls at the window's width. The host calls it every frame;
    /// nothing moves until the width changes.
    #[allow(clippy::float_cmp, reason = "exact change detection")]
    pub fn relayout(&self, tree: &mut Tree) {
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let extra = (c.w - self.design_w).max(0.0);
        if self.laid.replace(extra) != extra {
            super::form::lay(tree, &self.placed, extra);
        }
    }

    /// The "Decode as" row picked.
    pub fn language(&self, tree: &mut Tree) -> usize {
        tree.control_mut::<DropList>(self.language)
            .map_or(0, |d| d.selected())
    }

    /// Picks "Decode as" row `i` (a host's restore, a test, a shot).
    pub fn set_language(&self, tree: &mut Tree, i: usize) {
        if let Some(d) = tree.control_mut::<DropList>(self.language) {
            d.set_selected(i);
        }
    }

    /// The decoded text shown (`None`: blank).
    pub fn set_decoded(&self, tree: &mut Tree, text: Option<RichText>) {
        if let Some(v) = tree.control_mut::<DecodedView>(self.decoded) {
            v.text = text;
            v.generation = v.generation.wrapping_add(1);
        }
    }

    fn text_of(tree: &mut Tree, id: FrameId) -> String {
        tree.control_mut::<EditBox>(id)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
    }

    /// The string box's text (GWToolbox's `sprintf` into `encoded`).
    pub fn set_encoded(&self, tree: &mut Tree, text: &str) {
        if let Some(e) = tree.control_mut::<EditBox>(self.encoded_box) {
            let units: Vec<u16> = text.encode_utf16().collect();
            let _ = e.set_text(&units);
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// A tree notify on the window; `None` when it is not the window's.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<StringDecoderAction> {
        // The map picker opens, searches and picks itself (a pick is only
        // read by Decode Map Name, as GWToolbox's `map_id`).
        if self.map.on_notify(tree, notify).is_some() {
            return Some(StringDecoderAction::MapPicker);
        }
        // The language list opens and picks through `route`.
        let list_id = match notify {
            Notify::Activated(id) | Notify::Selected { id, .. } => Some(id),
            _ => None,
        };
        if let Some(id) = list_id
            && (id == self.language
                || tree
                    .control_mut::<drop_list::DropListPopup>(id)
                    .is_some_and(|p| p.owner() == self.language))
        {
            let changed = drop_list::route(tree, notify) == Some(Notify::Activated(self.language));
            return changed.then_some(StringDecoderAction::Language);
        }
        let Notify::Activated(id) = notify else {
            return None;
        };
        if id == self.copy {
            return Some(StringDecoderAction::Copy);
        }
        if id == self.decode || id == self.id_box || id == self.encoded_box {
            return Some(StringDecoderAction::Decode {
                id: Self::text_of(tree, self.id_box),
                encoded: Self::text_of(tree, self.encoded_box),
            });
        }
        if id == self.decode_map {
            return Some(StringDecoderAction::DecodeMap(self.map.map(tree)));
        }
        None
    }

    /// Removes the window (and the map list, if open).
    pub fn close(mut self, tree: &mut Tree) {
        self.map.close(tree);
        tree.remove(self.window);
    }

    /// The map picker (a host's or a shot's pick).
    pub fn map_picker(&mut self) -> &mut MapPicker {
        &mut self.map
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact layout sums")]
mod tests {
    use super::{SIZE, StringDecoderWindow, WINDOW_STYLE, Words};
    use crate::game::{CursorTarget, GameInput, Tree};

    fn open() -> (Tree, StringDecoderWindow) {
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let words = Words {
            title: "String Decoder",
            labels: ["Encoded string id:", "Encoded string:", "Map"],
            buttons: ["Decode", "Decode Map Name"],
            extra: ["Decode as", "Copy"],
        };
        let maps = vec![crate::game::widgets::map_picker::MapRow {
            id: 77,
            name: 0,
            available: true,
        }];
        let w = StringDecoderWindow::open(&mut tree, words, (&[1, 2], 0), maps.into());
        (tree, w)
    }

    /// GWToolbox's first-use height, a width that shows the widest
    /// language name whole in the "Decode as" bar (its text rect at least
    /// [`super::LANG_NAME_W`]), and the corner grip both ways: its art (the
    /// body's style) and its cursor (the diagonal). Catches the window opened
    /// at GWToolbox's 256 again (the name cut), or a one-axis grip art.
    #[test]
    fn it_opens_wide_enough_for_the_language_names_with_a_diagonal_grip() {
        let (mut tree, w) = open();
        let r = tree.abs_rect(w.window).expect("open");
        assert_eq!(r.h, SIZE[1]);
        assert!(r.w >= SIZE[0]);
        let bar = tree.abs_rect(w.language).expect("the list");
        let text = super::drop_list::bar_text_rect(bar, true);
        assert!(
            text.w >= super::LANG_NAME_W,
            "{} < {}",
            text.w,
            super::LANG_NAME_W
        );
        assert!(bar.right() <= r.right(), "{bar:?} past {r:?}");
        let axes = super::super::window_styles::dlg_axes(WINDOW_STYLE);
        assert_eq!(
            axes,
            tree.nonclient(w.window).expect("chrome").resizable(),
            "the art's axes are the grip's"
        );
        let _ = tree.input(GameInput::PointerMoved([r.right() - 3.0, r.bottom() - 3.0]));
        assert_eq!(tree.cursor_target(), CursorTarget::Grip { x: 1, y: 1 });
    }

    /// Dragged wider, the boxes, the lists and the text reach the wider
    /// body's edge and Decode and Copy share it; dragged back, each is where
    /// it opened. Catches the controls staying at the opening width.
    #[test]
    fn the_controls_follow_a_dragged_width() {
        let (mut tree, w) = open();
        let rects = |tree: &Tree| w.placed.map(|f| tree.rect(f.0).expect("frame"));
        let first = rects(&tree);
        crate::game::toolbox::drag_grip(&mut tree, w.window, [100.0, 0.0]);
        w.relayout(&mut tree);
        for (i, (a, b)) in first.iter().zip(rects(&tree)).enumerate() {
            let more = if i == 2 { 50.0 } else { 100.0 };
            assert!(
                (b.right() - a.right() - more).abs() < 0.01,
                "{i}: {a:?} {b:?}"
            );
        }
        crate::game::toolbox::drag_grip(&mut tree, w.window, [-100.0, 0.0]);
        w.relayout(&mut tree);
        for (a, b) in first.iter().zip(rects(&tree)) {
            assert!(
                (a.x - b.x).abs() < 0.01 && (a.w - b.w).abs() < 0.01,
                "{a:?} {b:?}"
            );
        }
    }

    /// Every control of a row shares its centre line: the buttons, the
    /// drop list and the edit boxes. Catches a control placed at its row's top
    /// instead.
    #[test]
    fn a_rows_controls_share_one_centre_line() {
        let (tree, w) = open();
        let centre = |id| {
            let r = tree.abs_rect(id).expect("frame");
            r.y + r.h / 2.0
        };
        assert_eq!(centre(w.decode), centre(w.copy));
        let step = centre(w.encoded_box) - centre(w.id_box);
        assert!(step > 0.0);
        assert_eq!(centre(w.decode) - centre(w.encoded_box), step);
        assert_eq!(centre(w.language) - centre(w.decode), step);
        assert_eq!(centre(w.map.bar) - centre(w.language), step);
    }

    /// GWToolbox's `MapPicker` for "Map": a pick in its list is the map
    /// Decode Map Name decodes (its `map_id`); none picked is 0.
    /// Fails on Decode Map Name not reading the picked map.
    #[test]
    fn decode_map_name_reads_the_picked_map() {
        use crate::game::Notify;
        let (mut tree, mut w) = open();
        let decode = Notify::Activated(w.decode_map);
        assert_eq!(
            w.on_notify(&mut tree, decode),
            Some(super::StringDecoderAction::DecodeMap(0))
        );
        let bar = w.map.bar;
        assert_eq!(
            w.on_notify(&mut tree, Notify::Activated(bar)),
            Some(super::StringDecoderAction::MapPicker)
        );
        assert!(w.map.is_open(&mut tree));
        w.map_picker().set_selected(&mut tree, vec![77]);
        assert_eq!(
            w.on_notify(&mut tree, decode),
            Some(super::StringDecoderAction::DecodeMap(77))
        );
    }
}
