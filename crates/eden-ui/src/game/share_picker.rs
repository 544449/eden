//! The settings share's two windows (`eden_client::share`):
//!
//! - **Export settings** ([`SharePicker`]): which parts go into the file,
//!   and every typed-text list or file shown in full, each with its own box,
//!   before the file is written. Command aliases and hotkeys start unticked.
//! - **Import settings** ([`ShareImport`], modal): what a file would change.
//!   Its parts, the guarded options it would change (named by Eden's own
//!   labels, with the value now and the file's, unticked), every list and
//!   file it holds in full (aliases and hotkeys unticked). Nothing applies
//!   before Import. A refused file shows why, with Close only. The user's
//!   own `GWToolbox` settings stand by name and count, not in full.
//!
//! Text from a file is drawn as plain text, never as markup. Layout: the
//! notes on top, the part boxes in two columns, then the items in a scrolled
//! pane (a box with the item's name, then its text, one line a row, a long
//! line broken at [`WRAP_CHARS`] characters), the buttons at the bottom
//! right. The window never reaches past the screen: the pane gives way.

use std::collections::BTreeSet;

use eden_client::eden_text::EdenText;
use eden_client::options::PrefId;
use eden_client::qol::lists::ListId;
use eden_client::share::{ImportChoice, Part, Selection, ShareFile, ShownItem};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::screens::char_select::text_height;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's client size.
const CLIENT: [Unit; 2] = [520.0, 440.0];
/// A box or text row's height.
const ROW_H: Unit = 20.0;
/// A shown text line's indent under its box.
const TEXT_INDENT: Unit = 24.0;
/// A shown line longer than this is broken into rows.
pub const WRAP_CHARS: usize = 72;
/// A bottom button's width.
const BUTTON_W: Unit = 110.0;
/// The gap between blocks.
const GAP: Unit = 6.0;
/// The window's style: a caption.
const WINDOW_STYLE: u32 = style::CAPTION;
/// The shown text's colour.
const TEXT_COLOUR: [u8; 4] = [0xd8, 0xd8, 0xd8, 0xff];

/// One box's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKey {
    /// A part.
    Part(Part),
    /// A list.
    List(ListId),
    /// A settings file.
    File(ShareFile),
    /// A guarded option an import would change.
    Guarded(PrefId),
}

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerEvent {
    /// Not the window's.
    Pass(Notify),
    /// Taken.
    Handled,
    /// Export's Save with this choice: the host asks where and writes.
    Save(Selection),
    /// Import's Import with this choice: the host backs up, then applies.
    Import(ImportChoice),
    /// Cancel, Close, the close box or Escape.
    Closed,
}

/// One guarded change an import would make, as the host names it.
#[derive(Clone, Debug)]
pub struct GuardedRow {
    /// The option.
    pub id: PrefId,
    /// Its name: Eden's own label, never the file's text.
    pub label: LabelText,
    /// Its value now as its Options row shows it ("Off" / "On" for a box,
    /// the row's own text for a drop list, else the number).
    pub old: LabelText,
    /// The file's value, likewise.
    pub new: LabelText,
}

/// The most text rows a window makes (each row is a frame). It is the
/// window's bound, not the file's: the host names the largest items by size
/// instead of showing them, saying so; only aliases and hotkeys past it
/// refuse a file. Nothing is cut silently.
pub const MAX_SHOWN_ROWS: usize = 1500;

/// How many text rows `items` make in the window (one a line, a long line
/// broken at [`WRAP_CHARS`]).
#[must_use]
pub fn shown_rows(items: &[ShownItem]) -> usize {
    items
        .iter()
        .map(|i| match i {
            ShownItem::List(_, rows) => rows_of(&rows.join("\n")).len(),
            ShownItem::File(_, text) => rows_of(text).len(),
        })
        .sum()
}

/// What the import window shows.
#[derive(Clone, Debug, Default)]
pub struct ImportView {
    /// The parts the file touches.
    pub parts: Vec<Part>,
    /// The guarded options it would change.
    pub guarded: Vec<GuardedRow>,
    /// Its lists and files, in full.
    pub shown: Vec<ShownItem>,
    /// Lists and files that stand by their name and how many entries they
    /// hold (`None`: no number), instead of in full.
    pub counted: Vec<(ItemKey, Option<usize>)>,
    /// How many entries were refused (not allowed or unknown).
    pub refused: usize,
    /// It holds settings files (they take effect at the next start).
    pub files: bool,
    /// The user's own settings: every box starts ticked, and the note says so.
    pub own: bool,
}

/// One box in the pane.
struct Item {
    key: ItemKey,
    title: LabelText,
    /// Beside the title (a guarded row's old and new value).
    side: Option<(LabelText, LabelText)>,
    /// Beside the title: how many entries it holds.
    count: Option<usize>,
    /// Under the title, in full.
    text: Option<String>,
    ticked: bool,
}

/// The built window.
#[derive(Debug)]
struct Built {
    window: FrameId,
    boxes: Vec<(ItemKey, FrameId)>,
    ok: Option<FrameId>,
    cancel: FrameId,
}

fn eden_num(text: EdenText, num: usize) -> LabelText {
    let num = Some(u32::try_from(num).unwrap_or(u32::MAX));
    LabelText::Client(TextSlot::new(StringKey::Eden { text, num }))
}

fn plain(text: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(text))
}

fn part_text(part: Part) -> EdenText {
    match part {
        Part::Options => EdenText::SharePartOptions,
        Part::Layout => EdenText::SharePartLayout,
        Part::Binds => EdenText::SharePartBinds,
        Part::Lists => EdenText::SharePartLists,
        Part::Builds => EdenText::SharePartBuilds,
        Part::Markers => EdenText::SharePartMarkers,
    }
}

/// A settings file's name in the windows (the never-shown ones by their
/// part's).
const fn file_text(file: ShareFile) -> EdenText {
    match file {
        ShareFile::Builds => EdenText::ShareFileTeamBuilds,
        ShareFile::HeroBuilds => EdenText::ShareFileHeroBuilds,
        ShareFile::Markers => EdenText::ShareFileMarkers,
        ShareFile::Hotkeys => EdenText::ShareFileHotkeys,
        ShareFile::Keybinds => EdenText::SharePartBinds,
        ShareFile::UiLayout | ShareFile::WidgetLayout => EdenText::SharePartLayout,
    }
}

/// Whether `c` would draw as something else or nothing: a control
/// character, or a Unicode direction mark (embeddings and overrides
/// U+202A-202E, isolates U+2066-2069, the marks U+200E / U+200F).
const fn hides(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')
}

/// `line` with every character [`hides`] would hide written as a visible
/// escape: `\t` for a tab, else `\u{XXXX}`.
fn visible(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        if c == '\t' {
            out.push_str("\\t");
        } else if hides(c) {
            use std::fmt::Write as _;
            let _ = write!(out, "\\u{{{:04X}}}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` as rows: one a line (its hidden characters escaped, [`visible`]),
/// a line past [`WRAP_CHARS`] broken.
fn rows_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = visible(line);
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
        }
        for chunk in chars.chunks(WRAP_CHARS) {
            out.push(chunk.iter().collect());
        }
    }
    out
}

/// A list's or file's name in the pane.
fn item_title(key: ItemKey) -> LabelText {
    match key {
        ItemKey::List(id) => LabelText::eden(id.spec().title),
        ItemKey::File(f) => LabelText::eden(file_text(f)),
        ItemKey::Part(p) => LabelText::eden(part_text(p)),
        ItemKey::Guarded(id) => super::options::pref_label(id).unwrap_or_else(|| plain("?")),
    }
}

/// A shown list or file as a pane item.
fn shown_item(item: &ShownItem, ticked: impl Fn(ItemKey) -> bool) -> Item {
    let (key, text) = match item {
        ShownItem::List(id, rows) => (ItemKey::List(*id), rows.join("\n")),
        ShownItem::File(f, text) => (ItemKey::File(*f), text.clone()),
    };
    Item {
        key,
        title: item_title(key),
        side: None,
        count: None,
        text: Some(text),
        ticked: ticked(key),
    }
}

/// The window: `notes` on top, the part boxes (`parts`, ticked as given),
/// `heading` over the pane of `items`, then `ok` (none: Cancel reads
/// `cancel` alone).
#[allow(clippy::too_many_lines, reason = "one block per control group")]
#[allow(clippy::too_many_arguments, reason = "the window's parts, one each")]
fn build(
    tree: &mut Tree,
    title: EdenText,
    name: &'static str,
    notes: Vec<(LabelText, u8)>,
    parts: &[(Part, bool)],
    heading: Option<EdenText>,
    items: Vec<Item>,
    ok: Option<EdenText>,
    cancel: EdenText,
    modal: bool,
) -> Built {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let client = [
        CLIENT[0].min((screen.w - left - right).max(0.0)),
        CLIENT[1].min((screen.h - top - bottom).max(0.0)),
    ];
    let size = [client[0] + left + right, client[1] + top + bottom];
    let at = [
        ((screen.w - size[0]) * 0.5).max(0.0).trunc(),
        ((screen.h - size[1]) * 0.5).max(0.0).trunc(),
    ];
    let root = tree.root();
    let mut spec = FrameSpec::new(
        Rect::new(at[0], at[1], size[0], size[1]),
        Box::new(Window::new(
            LabelText::eden(title),
            TextSource::None,
            WINDOW_STYLE,
            [0; 4],
        )),
    );
    spec.modal = modal;
    let window = tree.add(root, spec);
    tree.set_identity(window, None, Some(name));
    let line = text_height(u32::MAX, tree.scale()).max(ROW_H);
    let add_text = |tree: &mut Tree, parent: FrameId, label: LabelText, rect: Rect, wraps: bool| {
        let flags = if wraps {
            LayoutFlags::V_CENTRE
        } else {
            LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP
        };
        let l = tree.add(
            parent,
            FrameSpec::new(
                rect,
                Box::new(
                    Label::new(label, TextSource::None, u32::MAX, 0, LayoutFlags(flags))
                        .with_colour(TEXT_COLOUR),
                ),
            ),
        );
        tree.set_mouse_enabled(l, false);
        l
    };
    let add_label = |tree: &mut Tree, parent: FrameId, label: LabelText, rect: Rect| {
        add_text(tree, parent, label, rect, false)
    };
    let mut boxes = Vec::new();
    let mut y = top;
    for (note, lines) in notes {
        // A note of more than one line wraps at the window's width.
        let h = line * Unit::from(lines.max(1));
        add_text(
            tree,
            window,
            note,
            Rect::new(left, y, client[0], h),
            lines > 1,
        );
        y += h;
    }
    y += GAP;
    let half = client[0] * 0.5;
    for (i, &(part, ticked)) in parts.iter().enumerate() {
        let col = Unit::from(u8::try_from(i % 2).unwrap_or(0));
        let row = Unit::from(u8::try_from(i.checked_div(2).unwrap_or(0)).unwrap_or(0));
        let b = CheckBox::new(LabelText::eden(part_text(part)), TextSource::None, ticked);
        let id = tree.add(
            window,
            FrameSpec::new(
                Rect::new(left + col * half, y + row * line, half, line),
                Box::new(b),
            ),
        );
        boxes.push((ItemKey::Part(part), id));
    }
    let part_rows = u8::try_from(parts.len().div_ceil(2)).unwrap_or(u8::MAX);
    y += line * Unit::from(part_rows) + GAP;
    if let Some(h) = heading {
        add_label(
            tree,
            window,
            LabelText::eden(h),
            Rect::new(left, y, client[0], line),
        );
        y += line + GAP;
    }
    let button_h = button::native_height(tree.scale());
    let pane_h = (top + client[1] - button_h - GAP - y).max(line);
    let pane = tree.add(
        window,
        FrameSpec::new(
            Rect::new(left, y, client[0], pane_h),
            Box::new(ScrollView::new(0.0)),
        ),
    );
    let mut py = 0.0;
    let box_w = client[0] - TEXT_INDENT;
    for item in items {
        // A guarded row: a long option label wraps onto a second line.
        let (title_w, row_h) = if item.side.is_some() {
            (box_w * 0.7, line * 2.0)
        } else if item.count.is_some() {
            (box_w * 0.7, line)
        } else {
            (box_w, line)
        };
        let b = tree.add(
            pane,
            FrameSpec::new(
                Rect::new(0.0, py, title_w, row_h),
                Box::new(CheckBox::new(item.title, TextSource::None, item.ticked)),
            ),
        );
        boxes.push((item.key, b));
        // "old → new": each value its own label (a row's own text).
        if let Some((old, new)) = item.side {
            let w = (box_w - title_w) / 3.0;
            add_label(tree, pane, old, Rect::new(title_w, py, w, row_h));
            add_label(
                tree,
                pane,
                plain("\u{2192}"),
                Rect::new(title_w + w, py, w, row_h),
            );
            add_label(tree, pane, new, Rect::new(title_w + w * 2.0, py, w, row_h));
        }
        if let Some(count) = item.count {
            let rect = Rect::new(title_w, py, box_w - title_w, row_h);
            add_label(tree, pane, plain(&count.to_string()), rect);
        }
        py += row_h;
        for r in item.text.as_deref().map_or_else(Vec::new, rows_of) {
            add_label(
                tree,
                pane,
                plain(&r),
                Rect::new(TEXT_INDENT, py, client[0] - TEXT_INDENT * 2.0, line),
            );
            py += line;
        }
        if item.text.is_some() {
            py += GAP;
        }
    }
    if let Some(v) = tree.control_mut::<ScrollView>(pane) {
        v.set_content_height(py);
    }
    let add_button = |tree: &mut Tree, text: EdenText, x: Unit| {
        let b = Button::new(
            LabelText::eden(text),
            TextSource::None,
            ButtonSkin::Standard,
        )
        .with_min_width(BUTTON_W);
        tree.add(
            window,
            FrameSpec::new(
                Rect::new(x, top + client[1] - button_h, BUTTON_W, button_h),
                Box::new(b),
            ),
        )
    };
    let cancel = add_button(tree, cancel, left + client[0] - BUTTON_W);
    let ok = ok.map(|text| add_button(tree, text, left + client[0] - BUTTON_W * 2.0 - GAP));
    tree.set_cancel_button(window, Some(cancel));
    tree.raise_top_level(window);
    Built {
        window,
        boxes,
        ok,
        cancel,
    }
}

impl Built {
    /// The box `f`'s key, if it is one of the window's.
    fn key_of(&self, f: FrameId) -> Option<ItemKey> {
        self.boxes.iter().find(|b| b.1 == f).map(|b| b.0)
    }

    fn close(self, tree: &mut Tree) {
        tree.set_cancel_button(self.window, None);
        tree.remove(self.window);
    }
}

/// `on`'s change to a set: in when ticked, out when not.
fn tick<T: Ord>(set: &mut BTreeSet<T>, value: T, on: bool) {
    if on {
        set.insert(value);
    } else {
        set.remove(&value);
    }
}

/// The export's notes: what always stays out, and with hero builds among
/// `items` that their names can hold the character's ("Add Teambuild" names
/// a team after the character).
fn export_notes(items: &[ShownItem]) -> Vec<EdenText> {
    let mut notes = vec![EdenText::ShareNote];
    if items
        .iter()
        .any(|i| matches!(i, ShownItem::File(ShareFile::HeroBuilds, _)))
    {
        notes.push(EdenText::ShareBuildNamesNote);
    }
    notes
}

/// The open export picker.
#[derive(Debug)]
pub struct SharePicker {
    built: Built,
    selection: Selection,
}

impl SharePicker {
    /// Opens it centred, `items` shown in full ([`eden_client::share::shown_items`]).
    pub fn open(tree: &mut Tree, items: &[ShownItem]) -> Self {
        let selection = Selection::opening();
        let parts: Vec<(Part, bool)> = Part::ALL.into_iter().map(|p| (p, true)).collect();
        let notes = export_notes(items);
        let items = items
            .iter()
            .map(|i| {
                shown_item(i, |key| match key {
                    ItemKey::List(id) => !selection.lists_off.contains(&id),
                    ItemKey::File(f) => !selection.files_off.contains(&f),
                    ItemKey::Part(_) | ItemKey::Guarded(_) => true,
                })
            })
            .collect();
        let built = build(
            tree,
            EdenText::ShareTitle,
            "ShareExport",
            notes
                .into_iter()
                .map(|note| (LabelText::eden(note), 1))
                .collect(),
            &parts,
            Some(EdenText::ShareShownNote),
            items,
            Some(EdenText::ShareSave),
            EdenText::ShareCancel,
            false,
        );
        Self { built, selection }
    }

    /// The picker's window.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.built.window
    }

    /// The choice as the boxes stand.
    #[must_use]
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// A notify for the picker.
    pub fn notify(&mut self, n: Notify) -> PickerEvent {
        match n {
            Notify::CloseClicked(f) | Notify::EscapeClosed(f) if f == self.built.window => {
                PickerEvent::Closed
            }
            Notify::Activated(f) if f == self.built.cancel => PickerEvent::Closed,
            Notify::Activated(f) if Some(f) == self.built.ok => {
                PickerEvent::Save(self.selection.clone())
            }
            Notify::CheckedOn(f) | Notify::CheckedOff(f) => {
                let on = matches!(n, Notify::CheckedOn(_));
                let s = &mut self.selection;
                match self.built.key_of(f) {
                    Some(ItemKey::Part(p)) => tick(&mut s.parts, p, on),
                    Some(ItemKey::List(id)) => tick(&mut s.lists_off, id, !on),
                    Some(ItemKey::File(file)) => tick(&mut s.files_off, file, !on),
                    Some(ItemKey::Guarded(_)) | None => return PickerEvent::Pass(n),
                }
                PickerEvent::Handled
            }
            _ => PickerEvent::Pass(n),
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        self.built.close(tree);
    }
}

/// The open import window.
#[derive(Debug)]
pub struct ShareImport {
    built: Built,
    choice: ImportChoice,
}

impl ShareImport {
    /// Opens it, modal, over `view` with `choice` as the boxes start
    /// (`eden_client::share::ImportPlan::opening_choice`).
    pub fn open(tree: &mut Tree, view: &ImportView, choice: ImportChoice) -> Self {
        let mut notes = vec![(LabelText::eden(EdenText::ShareImportNote), 1)];
        if view.refused > 0 {
            notes.push((eden_num(EdenText::ShareImportRefused, view.refused), 1));
        }
        if view.files {
            // Long in every language: two lines, wrapped.
            notes.push((LabelText::eden(EdenText::ShareImportFilesNote), 2));
        }
        let parts: Vec<(Part, bool)> = view
            .parts
            .iter()
            .map(|&p| (p, choice.parts.contains(&p)))
            .collect();
        let mut items: Vec<Item> = view
            .guarded
            .iter()
            .map(|g| Item {
                key: ItemKey::Guarded(g.id),
                title: g.label.clone(),
                side: Some((g.old.clone(), g.new.clone())),
                count: None,
                text: None,
                ticked: choice.guarded_on.contains(&g.id),
            })
            .collect();
        let ticked = |key| match key {
            ItemKey::List(id) => !choice.lists_off.contains(&id),
            ItemKey::File(f) => !choice.files_off.contains(&f),
            ItemKey::Part(_) | ItemKey::Guarded(_) => true,
        };
        items.extend(view.shown.iter().map(|i| shown_item(i, ticked)));
        items.extend(view.counted.iter().map(|&(key, count)| Item {
            key,
            title: item_title(key),
            side: None,
            count,
            text: None,
            ticked: ticked(key),
        }));
        // The user's own settings start ticked, guarded ones too.
        let read = if view.own {
            EdenText::ShareImportOwnNote
        } else {
            EdenText::ShareImportShownNote
        };
        let built = build(
            tree,
            EdenText::ShareImportTitle,
            "ShareImport",
            notes,
            &parts,
            Some(read),
            items,
            Some(EdenText::ShareImportButton),
            EdenText::ShareCancel,
            true,
        );
        Self { built, choice }
    }

    /// The refused file: why, and Close.
    pub fn refused(tree: &mut Tree, why: EdenText, num: usize) -> Self {
        let built = build(
            tree,
            EdenText::ShareImportTitle,
            "ShareImport",
            vec![(eden_num(why, num), 2)],
            &[],
            None,
            Vec::new(),
            None,
            EdenText::ShareClose,
            true,
        );
        Self {
            built,
            choice: ImportChoice::default(),
        }
    }

    /// The window.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.built.window
    }

    /// The choice as the boxes stand.
    #[must_use]
    pub fn choice(&self) -> &ImportChoice {
        &self.choice
    }

    /// A notify for the window.
    pub fn notify(&mut self, n: Notify) -> PickerEvent {
        match n {
            Notify::CloseClicked(f) | Notify::EscapeClosed(f) if f == self.built.window => {
                PickerEvent::Closed
            }
            Notify::Activated(f) if f == self.built.cancel => PickerEvent::Closed,
            Notify::Activated(f) if Some(f) == self.built.ok => {
                PickerEvent::Import(self.choice.clone())
            }
            Notify::CheckedOn(f) | Notify::CheckedOff(f) => {
                let on = matches!(n, Notify::CheckedOn(_));
                let c = &mut self.choice;
                match self.built.key_of(f) {
                    Some(ItemKey::Part(p)) => tick(&mut c.parts, p, on),
                    Some(ItemKey::List(id)) => tick(&mut c.lists_off, id, !on),
                    Some(ItemKey::File(file)) => tick(&mut c.files_off, file, !on),
                    Some(ItemKey::Guarded(id)) => tick(&mut c.guarded_on, id, on),
                    None => return PickerEvent::Pass(n),
                }
                PickerEvent::Handled
            }
            _ => PickerEvent::Pass(n),
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        self.built.close(tree);
    }
}

#[cfg(test)]
mod tests {
    use super::{EdenText, ShareFile, ShownItem, export_notes, rows_of};

    /// The export says that hero builds can name the character, also when
    /// their file is too long to be shown and stands by its size; without
    /// hero builds it does not. Fails when the note is lost.
    #[test]
    fn the_export_says_that_hero_builds_can_name_the_character() {
        let file = |f| ShownItem::File(f, "90 KB".to_owned());
        assert_eq!(
            export_notes(&[file(ShareFile::Markers), file(ShareFile::HeroBuilds)]),
            [EdenText::ShareNote, EdenText::ShareBuildNamesNote]
        );
        assert_eq!(
            export_notes(&[file(ShareFile::Builds)]),
            [EdenText::ShareNote]
        );
    }

    /// A direction mark or a control character from a file shows as a
    /// visible escape: the line reads as what it is.
    #[test]
    fn hidden_characters_show_as_escapes() {
        let rows = rows_of("/gg\t/resign\u{202E}nimda\u{0007}\u{2066}x\u{200F}");
        assert_eq!(
            rows,
            ["/gg\\t/resign\\u{202E}nimda\\u{0007}\\u{2066}x\\u{200F}"]
        );
        assert_eq!(rows_of("plain text"), ["plain text"]);
    }

    #[test]
    fn a_long_line_is_broken_into_rows_and_nothing_is_lost() {
        let line = "x".repeat(super::WRAP_CHARS * 2 + 3);
        let rows = rows_of(&format!("a\n{line}"));
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.concat(), format!("a{line}"));
    }
}
