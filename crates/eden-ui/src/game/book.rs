//! The client's Book window (a page book): its contents (two pages side by
//! side, the book's name over each, the pages listed with their numbers and
//! add buttons, and the cover image with its subtitle on a right page that
//! lists nothing) and its open pages (the book's name and the page's picture
//! and its Enter Mission and remove buttons on the left; the page's title,
//! text and number on the right, or the empty page with its add button when
//! the page is not in the book); the close
//! and contents bookmarks; page turns at the spread's corners.
//!
//! - [`BookWindow`]: the book, at the screen's middle.
//! - The spread: two sheets `512 × 450` at its origin; a sheet's pages are `256 × 450` at `0` and
//!   `256`; frame space is y-up.
//! - [`PAGE_BORDER`]: a page's border (left, foot, right, top): what a page holds sits inside it,
//!   the art covers the whole page.
//! - [`RULE_ART`]: the rule under the book's name (the contents and the left page) and under the
//!   page's title (the right page), placed at the top filling across.
//! - [`LEFT_ART`] / [`LEFT_EMPTY_ART`] / [`RIGHT_ART`]: the page backgrounds: the left page's art
//!   3, art 4 when its list is empty, the right page's art 6; `256 × 450` from the texture's
//!   corner.
//! - [`CLOSE_ART`] / [`CONTENTS_ART`]: the bookmarks (close, at `506, 380`; contents, at
//!   `-58, 380`; y up from the foot, so 34 from the top): image lists of 3 cells `64 × 36` (up,
//!   hover, pushed or disabled).
//! - [`BookNotify`]: what was pressed: close; the contents bookmark and an entry turn to a page
//!   (the flip warp); the add button.
//! - [`BookModel::left`] / [`BookModel::right`]: a page range per side
//!   ([`eden_client::book::toc_range`]).
//! - The contents page: the book's name, the list, the cover image and the subtitle (style `0xd`,
//!   centred across); the image and subtitle only on a page whose range is empty.
//! - The contents size: the book's name at the top filling across; a half line; the list 32 above
//!   the foot, at the top, filling across; else the image centred at the top, a half line, the
//!   subtitle at the top filling across.
//! - [`COVER`] / [`COVER_UV`]: the cover: `240 × 330` from the texture's
//!   `(0, 0)–(0.9375, 0.64453125)`.
//! - An entry: the add button, the title (a text button, colour `0x054b50`, hover `0x09828b`), the
//!   dot leader `" ."` × 33, the page number; a cipher book shows neither leader nor number.
//! - An entry's size: the add button at the left, centred (placed shown or not: a hidden button
//!   keeps its room), 2 more; the number at the right, 4 wider, a half line before it; the title at
//!   the left, at most two lines high; the leader filling what is left when that is wider than two
//!   lines.
//! - [`ADD_ART`]: the add button: `22 × 22`, an image list of 15 cells `32 × 32` in `256 × 64`,
//!   cell `art × 3 + state`, drawn 5 out at the left and bottom and 6 at the right and top;
//!   [`AddPage`]: in the book art 3 state 0, addable art 4 (cipher 2) by up / hover / pushed, else
//!   not drawn.
//! - An open page: the left: the book's name at the top filling across, the picture ([`COVER`])
//!   centred in what is left; the right: the page's title at the top filling across, a half line,
//!   the page number at the foot centred, 32 off the foot, the text at the top filling across.
//! - The open page's styles: the book's name and the page's title `0xd` ([`PAGE_TITLE_STYLE`]), the
//!   number `0xe` ([`NUMBER_STYLE`]).
//! - The left page's buttons: from the foot up, centred, at least [`BUTTON_MIN_W`] wide, before the
//!   picture: Enter Mission ([`ENTER_MISSION_TEXT`], shown by the book's flag 2, enabled outside a
//!   mission), remove ([`REMOVE_TEXT`], a page in the book with the page's flag 4).
//! - The empty page: a page not in the book: no title or text; the number at the foot centred;
//!   [`EMPTY_TOP`] down, [`EMPTY_ART`] ([`EMPTY_SIZE`]) centred, [`EMPTY_GAP`], [`EMPTY_TEXT`]
//!   centred, [`EMPTY_GAP`], then the add button and [`ADD_TEXT`] ([`ADD_GAP`] apart) centred
//!   across as one row, both shown only with the page's item carried.
//! - [`ScrollWindow`]: a scroll book (book type 3): a `400 × 500` frame drawing [`SCROLL_ART`] (art
//!   7) from the texture's corner; the close bookmark at [`SCROLL_CLOSE_AT`]; page 1: its text
//!   shown when it has one, in a view that scrolls it, at the frame less 80 top and foot and 30
//!   each side.
//! - [`CORNER`]: the flip's hit area: `64 × 64` at the spread's four corners; a left corner turns
//!   back, a right one on.
//! - [`BookModel::flip_from`]: the flip to a page ([`flip`]): the window built at the new page with
//!   the turn sweeping over it, its sound; [`BookWindow::open_turning`] builds the spread it leaves
//!   too: the sheet's faces show the new spread's pages shifted into place, the spread left shows
//!   beside the sheet, each page in its own clipping view.
//!
//! Assumed: the book's frame sits centred on the Game view's `Book` point; an
//! entry's title and an open page's text take the book text style (`0xc`); the
//! leader sits at the right of its room, cut at its frame; an entry is as high
//! as its add button at least; a corner turns on a press and release (the
//! client drags the page over).

pub mod cipher;
pub mod container;
pub use cipher::{CipherModel, CipherWindow};
pub use container::{ContainerCell, ContainerModel, ContainerWindow};
pub use eden_client::book::AddPage;
use eden_client::ui_art::RichText;

use super::layout_engine::{FrameMargins, MarginParams};
use super::measure::{Measure, label_size};
use super::skills_window::parts::{GAP_LINE, GAP_MARGINS, draw_gap};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::text_button::TEXT_BUTTON_EFFECTS;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiSound, Unit,
};

pub mod flip;

/// The window's name and code.
pub const WINDOW_NAME: &str = "Book";
/// See [`WINDOW_NAME`].
pub const WINDOW_CODE: u32 = 10;
/// The spread's size.
pub const SPREAD: [Unit; 2] = [512.0, 450.0];
/// A page's width.
pub const PAGE_W: Unit = 256.0;
/// How far the contents bookmark hangs past the spread's left edge.
pub const BOOKMARK_OVERHANG: Unit = 58.0;
/// A bookmark's cell.
pub const BOOKMARK: [u32; 2] = [64, 36];
/// The close bookmark's bottom-left, spread units, y up from the foot.
pub const CLOSE_AT: [Unit; 2] = [506.0, 380.0];
/// The contents bookmark's bottom-left, spread units, y up from the foot.
pub const CONTENTS_AT: [Unit; 2] = [-58.0, 380.0];
/// A page's border: `[left, foot, right, top]`, the left page's and the right page's (the contents'
/// halves too). The art covers the whole page; what it holds is laid out inside.
pub const PAGE_BORDER: [[Unit; 4]; 2] = [[20.0, 12.0, 8.0, 24.0], [8.0, 20.0, 20.0, 24.0]];
/// The rule under a page's heading.
pub const RULE_ART: u32 = 329_728;
/// The left page's art.
pub const LEFT_ART: u32 = 329_742;
/// The left page's art when it lists nothing.
pub const LEFT_EMPTY_ART: u32 = 329_744;
/// The right page's art.
pub const RIGHT_ART: u32 = 329_746;
/// The close bookmark's cells.
pub const CLOSE_ART: u32 = 329_767;
/// The contents bookmark's cells.
pub const CONTENTS_ART: u32 = 332_772;
/// The add button's cells.
pub const ADD_ART: u32 = 329_741;
/// The add button's size.
pub const ADD_BUTTON: Unit = 22.0;
/// A contents entry's margin above and below its parts (none left and right).
pub const ENTRY_MARGIN: Unit = 4.0;
/// An add button cell.
pub const ADD_CELL: [u32; 2] = [32, 32];
/// The cover image's (and a page picture's) size.
pub const COVER: [Unit; 2] = [240.0, 330.0];
/// The part of the texture the cover draws.
pub const COVER_UV: [f32; 4] = [0.0, 0.0, 0.9375, 0.644_531_25];
/// A page-turn corner's side.
pub const CORNER: Unit = 64.0;
/// The book's name's style.
pub const TITLE_STYLE: u32 = 0xe;
/// The subtitle's style.
pub const SUBTITLE_STYLE: u32 = 0xd;
/// The book text's style (leaders, numbers, titles).
pub const TEXT_STYLE: u32 = 0xc;
/// An entry title's colour.
pub const ENTRY_COLOUR: [u8; 4] = [0x05, 0x4b, 0x50, 0xff];
/// An entry title's colour under the pointer.
pub const HOVER_COLOUR: [u8; 4] = [0x09, 0x82, 0x8b, 0xff];
/// The dot leader.
pub const LEADER: &str = " . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . .";
/// The list's (and an open page's text's) distance above the page's foot.
pub const LIST_FOOT: Unit = 32.0;
/// An open page's titles (the book's name on the left, the page's on the
/// right) and the empty page's two texts.
pub const PAGE_TITLE_STYLE: u32 = 0xd;
/// An open page's number.
pub const NUMBER_STYLE: u32 = 0xe;
/// The empty page's picture (art 5) and its size from the texture's corner.
pub const EMPTY_ART: u32 = 329_765;
/// [`EMPTY_ART`]'s size.
pub const EMPTY_SIZE: [Unit; 2] = [103.0, 101.0];
/// The empty page's text under its picture.
pub const EMPTY_TEXT: u32 = 0x1113d;
/// The text beside the empty page's add button.
pub const ADD_TEXT: u32 = 0x1113c;
/// The left page's remove button.
pub const REMOVE_TEXT: u32 = 0x1113e;
/// The left page's Enter Mission button.
pub const ENTER_MISSION_TEXT: u32 = 0x7acd;
/// The left page's buttons' least width.
pub const BUTTON_MIN_W: Unit = 100.0;
/// The empty page's room above its picture.
pub const EMPTY_TOP: Unit = 100.0;
/// The empty page's gap under its picture and under its text.
pub const EMPTY_GAP: Unit = 20.0;
/// The gap between the empty page's add button and its text.
pub const ADD_GAP: Unit = 10.0;

/// One listed page.
#[derive(Clone, Debug)]
pub struct TocEntry {
    /// Its number.
    pub page: u32,
    /// Its title (`None`: not sent yet, drawn empty).
    pub title: Option<LabelText>,
    /// Its add button.
    pub add: AddPage,
}

/// The open page.
#[derive(Clone, Debug, Default)]
pub struct OpenPage {
    /// Its number.
    pub page: u32,
    /// Its title.
    pub title: Option<LabelText>,
    /// Its text.
    pub body: Option<LabelText>,
    /// Its picture's file (the left page).
    pub picture: Option<u32>,
    /// In the book; else the empty page.
    pub owned: bool,
    /// The empty page's add button.
    pub add: AddPage,
    /// The left page's remove button shown.
    pub remove: bool,
}

/// What the window shows.
#[derive(Clone, Debug, Default)]
pub struct BookModel {
    /// The book's name (the item's).
    pub title: Option<LabelText>,
    /// The cover image's file.
    pub image: Option<u32>,
    /// The subtitle text.
    pub subtitle: Option<u32>,
    /// The left page's entries.
    pub left: Vec<TocEntry>,
    /// The right page's entries.
    pub right: Vec<TocEntry>,
    /// Leaders and numbers shown (not a cipher).
    pub numbered: bool,
    /// The book's pages (the contents not counted).
    pub pages: u32,
    /// The open page; `None`: the contents.
    pub open: Option<OpenPage>,
    /// The open page's Enter Mission button: `None` not shown, else enabled.
    pub mission: Option<bool>,
    /// The page turned from (`0`: the contents): the window opens on a
    /// [`flip::Flip`] to this one. `None`: no turn.
    pub flip_from: Option<u32>,
}

/// A turn in flight over the spread: its fold ([`flip::Flip::fold`],
/// which places the pages' [`PageClip`]s), the shading at the fold, its
/// sounds.
#[derive(Debug)]
struct Sheet {
    flip: flip::Flip,
    sounds: Vec<UiSound>,
}

/// One page's view: the frames of a page clipped to the part of the spread
/// it shows, the page's art under them; `origin` is the page's left edge
/// in the frame (a face shows its page shifted).
#[derive(Debug)]
struct PageClip {
    art: u32,
    origin: Unit,
}

impl Control for PageClip {
    fn kind(&self) -> &'static str {
        "book_page_view"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let (a, b) = (self.origin.max(0.0), (self.origin + PAGE_W).min(r.w));
        if b <= a {
            return;
        }
        let Some((tex, size)) = res.image(self.art) else {
            return;
        };
        let texels = |s: u32| Unit::from(u16::try_from(s.max(1)).unwrap_or(u16::MAX));
        let (tw, th) = (texels(size[0]), texels(size[1]));
        let uv = [
            (a - self.origin) / tw,
            0.0,
            (b - self.origin) / tw,
            SPREAD[1] / th,
        ];
        let rect = Rect::new(r.x + a, r.y, b - a, SPREAD[1]);
        out.push_quad(view.scale.to_device(rect), uv, tex, [255; 4], Blend::Alpha);
    }

    fn clips_self(&self) -> bool {
        true
    }
}

/// A spread's two pages, their [`PageClip`]s and the page it opens at
/// (`0`: the contents).
#[derive(Debug)]
struct SpreadPages {
    pages: [Page; 2],
    clips: [FrameId; 2],
    page: u32,
}

/// A page's view: the span of the spread it shows `[from, to)` and its
/// page's left edge, in spread units across.
type View = ([Unit; 2], Unit);

/// The left page's art for `model`: the empty contents' own.
fn left_art(model: &BookModel) -> u32 {
    if model.open.is_none() && model.left.is_empty() {
        LEFT_EMPTY_ART
    } else {
        LEFT_ART
    }
}

impl Control for Sheet {
    fn kind(&self) -> &'static str {
        "book_sheet"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.flip.done() {
            return;
        }
        let r = view.rect;
        if let Some(s) = self.flip.fold().shadows {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "an opacity in 0..=1, scaled to 0..=255"
            )]
            let alpha = (s.opacity * 255.0).round().clamp(0.0, 255.0) as u8;
            let (after, before) = if s.mirrored {
                (flip::SHADOW_REVEAL_ART, flip::SHADOW_LIFT_ART)
            } else {
                (flip::SHADOW_LIFT_ART, flip::SHADOW_REVEAL_ART)
            };
            let uv = if s.mirrored {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 1.0, 1.0]
            };
            for (art, x) in [(after, s.fold), (before, s.fold - s.w)] {
                if let Some((tex, _)) = res.image(art) {
                    let rect = Rect::new(r.x + x, r.y, s.w, SPREAD[1]);
                    out.push_quad(
                        view.scale.to_device(rect),
                        uv,
                        tex,
                        [255, 255, 255, alpha],
                        Blend::Alpha,
                    );
                }
            }
        }
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if let Some(s) = self.flip.advance(dt) {
            self.sounds.push(s);
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        (!self.flip.done()).then_some(0.0)
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// What the window asks of its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookNotify {
    /// The close bookmark.
    Close,
    /// Turn to page `0` (`0`: the contents).
    Goto(u32),
    /// The add button of page `0`.
    AddPage(u32),
    /// The remove button of page `0`.
    RemovePage(u32),
    /// The Enter Mission button.
    EnterMission,
    /// Not the window's.
    Pass,
}

/// The two pages' art; a press at a corner turns the page.
#[derive(Debug)]
struct Spread {
    left: u32,
    pressed: Option<[Unit; 2]>,
}

/// The corner at spread point `p`: `Some(true)` a right one (on),
/// `Some(false)` a left one (back).
fn corner([x, y]: [Unit; 2]) -> Option<bool> {
    let side = if (0.0..CORNER).contains(&x) {
        false
    } else if (SPREAD[0] - CORNER..SPREAD[0]).contains(&x) {
        true
    } else {
        return None;
    };
    ((0.0..CORNER).contains(&y) || (SPREAD[1] - CORNER..SPREAD[1]).contains(&y)).then_some(side)
}

/// `file` over `rect`, `[w, h]` from the texture's corner.
fn draw_art(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, file: u32, rect: Rect) {
    let Some((tex, size)) = res.image(file) else {
        return;
    };
    let span = |e: Unit, s: u32| e / Unit::from(u16::try_from(s.max(1)).unwrap_or(u16::MAX));
    let uv = [0.0, 0.0, span(rect.w, size[0]), span(rect.h, size[1])];
    out.push_quad(view.scale.to_device(rect), uv, tex, [255; 4], Blend::Alpha);
}

impl Control for Spread {
    fn kind(&self) -> &'static str {
        "book_spread"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let (x, h) = (r.x + BOOKMARK_OVERHANG, SPREAD[1]);
        draw_art(out, res, view, self.left, Rect::new(x, r.y, PAGE_W, h));
        draw_art(
            out,
            res,
            view,
            RIGHT_ART,
            Rect::new(x + PAGE_W, r.y, PAGE_W, h),
        );
    }

    /// The book's frame is the spread; the bookmarks hang outside it, so the strips beside them
    /// pass a press.
    fn hit_test(&self, [x, _]: [Unit; 2], _size: [Unit; 2]) -> bool {
        (BOOKMARK_OVERHANG..BOOKMARK_OVERHANG + SPREAD[0]).contains(&x)
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press([x, y]) => {
                self.pressed = Some([x - BOOKMARK_OVERHANG, y]);
                None
            }
            FrameEvent::Release { inside } => {
                let at = self.pressed.take()?;
                let on = corner(at).filter(|_| inside)?;
                Some(Notify::Selected {
                    id: view.id,
                    index: u32::from(on),
                })
            }
            _ => None,
        }
    }
}

/// A bookmark: its cell by state.
#[derive(Debug)]
struct Bookmark {
    art: u32,
}

impl Control for Bookmark {
    fn kind(&self) -> &'static str {
        "book_bookmark"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, size)) = res.image(self.art) else {
            return;
        };
        let cell = if !view.enabled || view.pressed {
            2
        } else {
            u32::from(view.hovered)
        };
        let uv = super::skin::image_uv([0, cell.saturating_mul(BOOKMARK[1])], BOOKMARK, size);
        out.push_quad(
            view.scale.to_device(view.rect),
            uv,
            tex,
            [255; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

/// An entry's add button.
#[derive(Debug)]
struct AddButton {
    add: AddPage,
}

impl AddButton {
    /// Its cell; `None`: not drawn.
    fn cell(&self, enabled: bool, pressed: bool, hovered: bool) -> Option<u32> {
        match self.add {
            AddPage::Hidden => None,
            AddPage::Owned => Some(3 * 3),
            AddPage::Addable(_) => {
                let state = if !enabled || pressed {
                    2
                } else {
                    u32::from(hovered)
                };
                Some((4 * 3_u32).saturating_add(state))
            }
        }
    }
}

impl Control for AddButton {
    fn kind(&self) -> &'static str {
        "book_add"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(cell) = self.cell(view.enabled, view.pressed, view.hovered) else {
            return;
        };
        let Some((tex, size)) = res.image(ADD_ART) else {
            return;
        };
        let per_row = size[0].checked_div(ADD_CELL[0]).unwrap_or(0).max(1);
        let at = [
            cell.checked_rem(per_row)
                .unwrap_or(0)
                .saturating_mul(ADD_CELL[0]),
            cell.checked_div(per_row)
                .unwrap_or(0)
                .saturating_mul(ADD_CELL[1]),
        ];
        let uv = super::skin::image_uv(at, ADD_CELL, size);
        let r = view.rect;
        let rect = Rect::new(r.x - 5.0, r.y - 6.0, r.w + 11.0, r.h + 11.0);
        out.push_quad(view.scale.to_device(rect), uv, tex, [255; 4], Blend::Alpha);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

/// An entry's title: a text button in its colour, lighter under the pointer.
#[derive(Debug)]
struct TextButton {
    label: Label,
}

impl Control for TextButton {
    fn kind(&self) -> &'static str {
        "book_entry"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.label.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Enter => self.label.set_colour(Some(HOVER_COLOUR)),
            FrameEvent::Leave => self.label.set_colour(Some(ENTRY_COLOUR)),
            FrameEvent::Release { inside: true } => return Some(Notify::Activated(view.id)),
            _ => {}
        }
        None
    }
}

/// The cover image (or a page's picture) at [`COVER`].
#[derive(Debug)]
struct Picture {
    file: u32,
}

impl Control for Picture {
    fn kind(&self) -> &'static str {
        "book_picture"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, _)) = res.image(self.file) else {
            return;
        };
        out.push_quad(
            view.scale.to_device(view.rect),
            COVER_UV,
            tex,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// The empty page's picture: [`EMPTY_ART`] from the texture's corner.
#[derive(Debug)]
struct EmptyArt;

impl Control for EmptyArt {
    fn kind(&self) -> &'static str {
        "book_empty_art"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_art(out, res, view, EMPTY_ART, view.rect);
    }
}

/// The rule under a heading ([`RULE_ART`]).
#[derive(Debug)]
struct Rule;

impl Rule {
    /// Its height: the line and its margins.
    const H: Unit = GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1];
}

impl Control for Rule {
    fn kind(&self) -> &'static str {
        "book_rule"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_gap(view, out, res, RULE_ART);
    }
}

/// One entry's frames.
#[derive(Debug)]
struct Row {
    add: FrameId,
    title: Option<(FrameId, LabelText)>,
    leader: Option<FrameId>,
    number: Option<(FrameId, LabelText)>,
}

/// One page's frames.
#[derive(Debug, Default)]
struct Page {
    title: Option<(FrameId, LabelText)>,
    /// The rule under the title.
    rule: Option<FrameId>,
    rows: Vec<Row>,
    image: Option<FrameId>,
    subtitle: Option<(FrameId, LabelText)>,
    body: Option<(FrameId, LabelText)>,
    number: Option<(FrameId, LabelText)>,
    /// The empty page: its picture, its text, its add button and the text
    /// beside that.
    empty: Option<Empty>,
    /// The left page's buttons from the foot up and their labels.
    buttons: Vec<(FrameId, u32)>,
}

/// The empty page's frames.
#[derive(Debug)]
struct Empty {
    art: FrameId,
    text: (FrameId, LabelText),
    add: Option<(FrameId, (FrameId, LabelText))>,
}

/// The Book window.
#[derive(Debug)]
pub struct BookWindow {
    /// The window frame.
    pub window: FrameId,
    /// The close bookmark.
    pub close: FrameId,
    /// The contents bookmark.
    pub contents: FrameId,
    pages: [Page; 2],
    /// The pages' views ([`PageClip`]).
    clips: [FrameId; 2],
    /// The spread a turn leaves, shown beside the sheet while it turns.
    from: Option<SpreadPages>,
    /// The turn's sheet while it was built with one.
    sheet: Option<FrameId>,
    /// The page shown (`0`: the contents) and the book's pages.
    at: (u32, u32),
    /// The entries' buttons and what they ask.
    links: Vec<(FrameId, BookNotify)>,
}

/// A label at `style` in `colour`, left and middle.
fn label(
    tree: &mut Tree,
    parent: FrameId,
    text: LabelText,
    style: u32,
    colour: Option<[u8; 4]>,
) -> FrameId {
    let mut l = Label::new(
        text,
        TextSource::Runtime,
        style,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE),
    );
    if let Some(c) = colour {
        l = l.with_colour(c);
    }
    let f = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(l)));
    tree.set_mouse_enabled(f, false);
    f
}

/// The dot leader: one line, at the right, cut at its frame.
fn leader(tree: &mut Tree, parent: FrameId) -> FrameId {
    let l = Label::new(
        RichText::from_text(LEADER),
        TextSource::Runtime,
        TEXT_STYLE,
        0,
        LayoutFlags(LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    )
    .clipped();
    let f = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(l)));
    tree.set_mouse_enabled(f, false);
    f
}

/// A wrapped label at `style`, centred across (`centre`) or from the left,
/// cut at its frame.
fn heading(tree: &mut Tree, parent: FrameId, text: LabelText, style: u32, centre: bool) -> FrameId {
    let flags = if centre { LayoutFlags::H_CENTRE } else { 0 };
    let l = Label::new(text, TextSource::Runtime, style, 0, LayoutFlags(flags)).clipped();
    let f = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(l)));
    tree.set_mouse_enabled(f, false);
    f
}

/// The book's title (`None`: none) as a heading at `style` in `parent`.
fn title_heading(
    tree: &mut Tree,
    parent: FrameId,
    model: &BookModel,
    style: u32,
) -> Option<(FrameId, LabelText)> {
    model
        .title
        .clone()
        .map(|t| (heading(tree, parent, t.clone(), style, false), t))
}

/// `f` moved to `r` (left alone when already there).
fn put(tree: &mut Tree, f: FrameId, r: Rect) {
    if tree.rect(f) != Some(r) {
        tree.set_rect(f, r);
    }
}

/// `t`'s one-line size at `style`.
fn line_size(tree: &Tree, res: &mut Resources, t: &LabelText, style: u32) -> [Unit; 2] {
    let scale = *tree.scale();
    label_size(res, &scale, t, &[], Measure::line(style)).unwrap_or_default()
}

/// The rule under a page's title.
fn title_rule(tree: &mut Tree, parent: FrameId) -> FrameId {
    still(tree, parent, Box::new(Rule))
}

/// A frame of `control` under `parent`, the pointer passing through it.
fn still(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    let f = tree.add(parent, FrameSpec::new(Rect::default(), control));
    tree.set_mouse_enabled(f, false);
    f
}

/// `res`'s native size of a label `t` at `style` in width `w`.
fn wrapped(res: &mut Resources, tree: &Tree, t: &LabelText, style: u32, w: Unit) -> [Unit; 2] {
    let scale = *tree.scale();
    label_size(res, &scale, t, &[], Measure::wrapped(style, w)).unwrap_or_default()
}

impl BookWindow {
    /// The window at the screen's middle, showing `model`.
    pub fn open(tree: &mut Tree, model: BookModel) -> Self {
        Self::open_turning(tree, model, None)
    }

    /// [`Self::open`], with `from` the spread a turn leaves
    /// ([`BookModel::flip_from`]'s): shown beside the turning sheet.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the opener hands its models over"
    )]
    pub fn open_turning(tree: &mut Tree, model: BookModel, from: Option<BookModel>) -> Self {
        let root = tree.root();
        let size = [SPREAD[0] + 2.0 * BOOKMARK_OVERHANG, SPREAD[1]];
        let left = left_art(&model);
        let window = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, size[0], size[1]),
                Box::new(Spread {
                    left,
                    pressed: None,
                }),
            ),
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        let mark = |tree: &mut Tree, art: u32, at: [Unit; 2]| {
            let h = Unit::from(u16::try_from(BOOKMARK[1]).unwrap_or(0));
            let r = Rect::new(
                at[0] + BOOKMARK_OVERHANG,
                SPREAD[1] - at[1] - h,
                Unit::from(u16::try_from(BOOKMARK[0]).unwrap_or(0)),
                h,
            );
            tree.add(window, FrameSpec::new(r, Box::new(Bookmark { art })))
        };
        let close = mark(tree, CLOSE_ART, CLOSE_AT);
        let contents = mark(tree, CONTENTS_ART, CONTENTS_AT);
        tree.set_enabled(contents, model.open.is_some());
        let mut links = Vec::new();
        let new = Self::build_pages(tree, window, &model, left, &mut links);
        // The spread turned from, shown beside the turning sheet; its
        // buttons ask nothing.
        let old = from.as_ref().map(|m| {
            let pages = Self::build_pages(tree, window, m, left_art(m), &mut Vec::new());
            for f in pages.clips {
                tree.set_shown(f, false);
            }
            pages
        });
        let page = new.page;
        let sheet = model
            .flip_from
            .and_then(|from| flip::Flip::turn(from, page))
            .map(|(flip, sound)| {
                let r = Rect::new(BOOKMARK_OVERHANG, 0.0, SPREAD[0], SPREAD[1]);
                let sheet = Sheet {
                    flip,
                    sounds: vec![sound],
                };
                let f = tree.add(window, FrameSpec::new(r, Box::new(sheet)));
                tree.set_mouse_enabled(f, false);
                f
            });
        Self {
            window,
            close,
            contents,
            pages: new.pages,
            clips: new.clips,
            from: old,
            sheet,
            at: (page, model.pages),
            links,
        }
    }

    /// The frames of `model`'s two pages, each inside its own clipping
    /// frame ([`PageClip`]) under `window`; the entries' and buttons'
    /// notifies into `links`.
    fn build_pages(
        tree: &mut Tree,
        window: FrameId,
        model: &BookModel,
        left: u32,
        links: &mut Vec<(FrameId, BookNotify)>,
    ) -> SpreadPages {
        let clip = |tree: &mut Tree, art: u32| {
            let f = tree.add(
                window,
                FrameSpec::new(Rect::default(), Box::new(PageClip { art, origin: 0.0 })),
            );
            tree.set_mouse_enabled(f, false);
            f
        };
        let clips = [clip(tree, left), clip(tree, RIGHT_ART)];
        let pages = if let Some(open) = &model.open {
            Self::open_pages(tree, clips, model, open, links)
        } else {
            Self::contents_pages(tree, clips, model, links)
        };
        SpreadPages {
            pages,
            clips,
            page: model.open.as_ref().map_or(0, |o| o.page),
        }
    }

    /// [`Self::build_pages`]' spread of an open page: the left page's
    /// title, rule, picture and buttons, the right page's text or its
    /// empty face.
    fn open_pages(
        tree: &mut Tree,
        clips: [FrameId; 2],
        model: &BookModel,
        open: &OpenPage,
        links: &mut Vec<(FrameId, BookNotify)>,
    ) -> [Page; 2] {
        let mut buttons = Vec::new();
        let mut button = |tree: &mut Tree, text: u32, notify: BookNotify, enabled: bool| {
            let b = tree.add(
                clips[0],
                FrameSpec::new(
                    Rect::default(),
                    Box::new(Button::new(
                        LabelText::client(text),
                        TextSource::Authored(text),
                        ButtonSkin::Standard,
                    )),
                ),
            );
            tree.set_enabled(b, enabled);
            links.push((b, notify));
            buttons.push((b, text));
        };
        if let Some(enabled) = model.mission {
            button(tree, ENTER_MISSION_TEXT, BookNotify::EnterMission, enabled);
        }
        if open.owned && open.remove {
            button(tree, REMOVE_TEXT, BookNotify::RemovePage(open.page), true);
        }
        let left = Page {
            title: title_heading(tree, clips[0], model, PAGE_TITLE_STYLE),
            rule: Some(title_rule(tree, clips[0])),
            image: open
                .picture
                .filter(|_| open.owned)
                .map(|file| still(tree, clips[0], Box::new(Picture { file }))),
            buttons,
            ..Page::default()
        };
        [left, Self::open_right(tree, clips[1], open, links)]
    }

    /// [`Self::open_pages`]' right page in `clip`: the page's number, then
    /// its title, rule and text when owned, else the empty face (with its
    /// add button when the page can be added).
    fn open_right(
        tree: &mut Tree,
        clip: FrameId,
        open: &OpenPage,
        links: &mut Vec<(FrameId, BookNotify)>,
    ) -> Page {
        let number: LabelText = RichText::from_text(&open.page.to_string()).into();
        let number = Some((
            heading(tree, clip, number.clone(), NUMBER_STYLE, true),
            number,
        ));
        if open.owned {
            Page {
                title: open
                    .title
                    .clone()
                    .map(|t| (heading(tree, clip, t.clone(), PAGE_TITLE_STYLE, false), t)),
                rule: Some(title_rule(tree, clip)),
                body: open
                    .body
                    .clone()
                    .map(|t| (heading(tree, clip, t.clone(), TEXT_STYLE, false), t)),
                number,
                ..Page::default()
            }
        } else {
            let text = LabelText::client(EMPTY_TEXT);
            let add = match open.add {
                AddPage::Addable(_) => {
                    let b = tree.add(
                        clip,
                        FrameSpec::new(Rect::default(), Box::new(AddButton { add: open.add })),
                    );
                    links.push((b, BookNotify::AddPage(open.page)));
                    let t = LabelText::client(ADD_TEXT);
                    Some((
                        b,
                        (heading(tree, clip, t.clone(), PAGE_TITLE_STYLE, false), t),
                    ))
                }
                AddPage::Hidden | AddPage::Owned => None,
            };
            Page {
                number,
                empty: Some(Empty {
                    art: still(tree, clip, Box::new(EmptyArt)),
                    text: (
                        heading(tree, clip, text.clone(), PAGE_TITLE_STYLE, false),
                        text,
                    ),
                    add,
                }),
                ..Page::default()
            }
        }
    }

    /// [`Self::build_pages`]' contents spread: each page's title, rule and
    /// entry rows (add button, title, leader and number), the right one,
    /// with no entries, the cover's picture and subtitle.
    fn contents_pages(
        tree: &mut Tree,
        clips: [FrameId; 2],
        model: &BookModel,
        links: &mut Vec<(FrameId, BookNotify)>,
    ) -> [Page; 2] {
        let mut page = |tree: &mut Tree, parent: FrameId, entries: &[TocEntry], cover: bool| {
            let title = title_heading(tree, parent, model, TITLE_STYLE);
            let rows = entries
                .iter()
                .map(|e| {
                    let add = tree.add(
                        parent,
                        FrameSpec::new(Rect::default(), Box::new(AddButton { add: e.add })),
                    );
                    tree.set_enabled(add, matches!(e.add, AddPage::Addable(_)));
                    links.push((add, BookNotify::AddPage(e.page)));
                    let title = e.title.clone().map(|t| {
                        let l = Label::new(
                            t.clone(),
                            TextSource::Runtime,
                            TEXT_STYLE,
                            TEXT_BUTTON_EFFECTS,
                            LayoutFlags(LayoutFlags::V_CENTRE),
                        )
                        .with_colour(ENTRY_COLOUR);
                        let f = tree.add(
                            parent,
                            FrameSpec::new(Rect::default(), Box::new(TextButton { label: l })),
                        );
                        links.push((f, BookNotify::Goto(e.page)));
                        (f, t)
                    });
                    Row {
                        add,
                        title,
                        leader: model.numbered.then(|| leader(tree, parent)),
                        number: model.numbered.then(|| {
                            let t: LabelText = RichText::from_text(&e.page.to_string()).into();
                            (label(tree, parent, t.clone(), TEXT_STYLE, None), t)
                        }),
                    }
                })
                .collect();
            let (image, subtitle) = if cover && entries.is_empty() {
                (
                    model
                        .image
                        .map(|file| still(tree, parent, Box::new(Picture { file }))),
                    model.subtitle.map(|id| {
                        let t = LabelText::client(id);
                        (heading(tree, parent, t.clone(), SUBTITLE_STYLE, true), t)
                    }),
                )
            } else {
                (None, None)
            };
            Page {
                title,
                rule: Some(title_rule(tree, parent)),
                rows,
                image,
                subtitle,
                ..Page::default()
            }
        };
        [
            page(tree, clips[0], &model.left, false),
            page(tree, clips[1], &model.right, true),
        ]
    }

    /// The turn held still with its fold at `x` across the spread (a still
    /// picture of it); no turn, nothing.
    pub fn hold_turn(&self, tree: &mut Tree, x: Unit) {
        if let Some(s) = self.sheet.and_then(|f| tree.control_mut::<Sheet>(f)) {
            s.flip.hold(x);
        }
    }

    /// The window centred on the screen and its pages laid out (the contents, the entries and the
    /// open pages).
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let w = SPREAD[0] + 2.0 * BOOKMARK_OVERHANG;
        let at = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - SPREAD[1]) * 0.5).trunc(),
            w,
            SPREAD[1],
        );
        if tree.rect(self.window) != Some(at) {
            tree.set_rect(self.window, at);
        }
        let (new, old) = self.views(tree);
        let origins = Self::place_views(tree, self.clips, new);
        Self::layout_pages(tree, res, &self.pages, self.at.0 != 0, origins);
        if let Some(from) = &self.from {
            let origins = Self::place_views(tree, from.clips, old);
            Self::layout_pages(tree, res, &from.pages, from.page != 0, origins);
        }
    }

    /// Each page's view `(span, origin)` in spread units across: what part
    /// of the spread it shows and where its page's left edge sits; the
    /// spread turned to, then the one turned from. At rest the pages show
    /// whole in place; while the sheet turns ([`flip::Fold`]) the spread
    /// turned to shows on the sheet's faces, the one turned from beside it.
    fn views(&self, tree: &mut Tree) -> ([View; 2], [View; 2]) {
        const NONE: View = ([0.0, 0.0], 0.0);
        let whole = [-BOOKMARK_OVERHANG, SPREAD[0] + BOOKMARK_OVERHANG];
        let turn = self
            .sheet
            .and_then(|f| tree.control_mut::<Sheet>(f))
            .map(|s| s.flip)
            .filter(|f| !f.done());
        let Some(turn) = turn else {
            return ([(whole, 0.0), (whole, PAGE_W)], [NONE; 2]);
        };
        let fold = turn.fold();
        let new = fold.faces.map_or([NONE; 2], |[x0, at, a]| {
            [([x0, x0 + a], x0), ([at, at + a], at - (PAGE_W - a))]
        });
        let [s0, s1] = fold.still;
        let old = [([s0, s1.min(PAGE_W)], 0.0), ([s0.max(PAGE_W), s1], PAGE_W)];
        (new, old)
    }

    /// The page views `clips` placed for `views`, shown when they show
    /// anything; each page's left edge in its view's frame.
    fn place_views(tree: &mut Tree, clips: [FrameId; 2], views: [View; 2]) -> [Unit; 2] {
        let mut origins = [0.0; 2];
        for ((([a, b], origin), clip), slot) in views.into_iter().zip(clips).zip(&mut origins) {
            let r = Rect::new(BOOKMARK_OVERHANG + a, 0.0, (b - a).max(0.0), SPREAD[1]);
            let local = BOOKMARK_OVERHANG + origin - r.x;
            if tree.rect(clip) != Some(r) {
                tree.set_rect(clip, r);
            }
            tree.set_shown(clip, r.w > 0.0);
            if let Some(c) = tree.control_mut::<PageClip>(clip) {
                c.origin = local;
            }
            *slot = local;
        }
        origins
    }

    /// `pages` laid out in their views, each page's left edge at `origins` (the contents, the
    /// entries and the open pages); `open`: an open page, else the contents.
    fn layout_pages(
        tree: &mut Tree,
        res: &mut Resources,
        pages: &[Page; 2],
        open: bool,
        origins: [Unit; 2],
    ) {
        let text_h = line_size(tree, res, &RichText::from_text("A").into(), TEXT_STYLE)[1];
        for ((page, [left, foot, right, top]), origin) in pages.iter().zip(PAGE_BORDER).zip(origins)
        {
            let x0 = origin + left;
            let shift = |at: Rect| Rect::new(at.x + x0, at.y + top, at.w, at.h);
            let inner = [PAGE_W - left - right, SPREAD[1] - top - foot];
            let mut margins = FrameMargins::new(inner);
            if let Some((frame, text)) = &page.title {
                let rect = margins.place(0x130, MarginParams::NATIVE, |[w, _]| {
                    wrapped(res, tree, text, TITLE_STYLE, w)
                });
                put(tree, *frame, shift(rect));
            }
            if let Some(frame) = page.rule {
                let rect = margins.place(0x130, MarginParams::NATIVE, |[w, _]| [w, Rule::H]);
                put(tree, frame, shift(rect));
            }
            if open {
                Self::layout_open(tree, res, &mut margins, page, text_h, shift);
                continue;
            }
            margins.trim(text_h * 0.5, 0x10);
            if page.rows.is_empty() {
                if let Some(frame) = page.image {
                    let rect = margins.place(0x112, MarginParams::NATIVE, |_| COVER);
                    put(tree, frame, shift(rect));
                    margins.trim(text_h * 0.5, 0x10);
                }
                if let Some((frame, text)) = &page.subtitle {
                    let rect = margins.place(0x30, MarginParams::NATIVE, |[w, _]| {
                        wrapped(res, tree, text, SUBTITLE_STYLE, w)
                    });
                    put(tree, *frame, shift(rect));
                }
            } else {
                margins.trim(LIST_FOOT, 0x1);
                let y = top + inner[1] - margins.top();
                let list_w = margins.size()[0];
                let mut dy = 0.0;
                for row in &page.rows {
                    dy += Self::row(tree, res, row, Rect::new(x0, y + dy, list_w, 0.0), text_h);
                }
            }
        }
    }

    /// [`Self::layout_pages`]' open page `page` in `margins`: its buttons
    /// and picture, then its empty face, else its number and text.
    fn layout_open(
        tree: &mut Tree,
        res: &mut Resources,
        margins: &mut FrameMargins,
        page: &Page,
        text_h: Unit,
        shift: impl Fn(Rect) -> Rect,
    ) {
        let scale = *tree.scale();
        for (frame, text) in &page.buttons {
            let label = super::measure::string_size(res, &scale, *text, Measure::line(u32::MAX))
                .unwrap_or_default();
            let params = MarginParams::new(0x4, [BUTTON_MIN_W, 0.0]);
            let rect = margins.place(0x103, params, |_| button::native_size(label, 0, 0.0));
            put(tree, *frame, shift(rect));
        }
        if let Some(frame) = page.image {
            let rect = margins.place(0x2, MarginParams::NATIVE, |_| COVER);
            put(tree, frame, shift(rect));
        }
        if let Some(empty) = &page.empty {
            Self::layout_empty(tree, res, margins, page, empty, shift);
            return;
        }
        margins.trim(text_h * 0.5, 0x10);
        if let Some((frame, text)) = &page.number {
            let rect = margins.place(0x3, MarginParams::NATIVE, |_| {
                line_size(tree, res, text, NUMBER_STYLE)
            });
            put(tree, *frame, shift(rect));
        }
        margins.trim(LIST_FOOT, 0x1);
        if let Some((frame, text)) = &page.body {
            let rect = margins.place(0x30, MarginParams::NATIVE, |[w, h]| {
                let size = wrapped(res, tree, text, TEXT_STYLE, w);
                [size[0], size[1].min(h)]
            });
            put(tree, *frame, shift(rect));
        }
    }

    /// [`Self::layout_open`]'s empty page: its number, the empty art and
    /// text, then the add button and its text, centred.
    fn layout_empty(
        tree: &mut Tree,
        res: &mut Resources,
        margins: &mut FrameMargins,
        page: &Page,
        empty: &Empty,
        shift: impl Fn(Rect) -> Rect,
    ) {
        if let Some((frame, text)) = &page.number {
            let rect = margins.place(0x3, MarginParams::NATIVE, |_| {
                line_size(tree, res, text, NUMBER_STYLE)
            });
            put(tree, *frame, shift(rect));
        }
        margins.trim(EMPTY_TOP, 0x10);
        let rect = margins.place(0x112, MarginParams::NATIVE, |_| EMPTY_SIZE);
        put(tree, empty.art, shift(rect));
        margins.trim(EMPTY_GAP, 0x10);
        let (frame, text) = &empty.text;
        let rect = margins.place(0x112, MarginParams::NATIVE, |[w, _]| {
            wrapped(res, tree, text, PAGE_TITLE_STYLE, w)
        });
        put(tree, *frame, shift(rect));
        margins.trim(EMPTY_GAP, 0x10);
        if let Some((add, (frame, text))) = &empty.add {
            let w = margins.size()[0];
            let ts = wrapped(res, tree, text, PAGE_TITLE_STYLE, w - ADD_BUTTON - ADD_GAP);
            margins.trim((w - (ADD_BUTTON + ts[0] + ADD_GAP)) * 0.5, 0x4);
            let rect = margins.place(0x94, MarginParams::NATIVE, |_| [ADD_BUTTON; 2]);
            put(tree, *add, shift(rect));
            margins.trim(ADD_GAP, 0x4);
            margins.trim((ADD_BUTTON - ts[1]) * 0.5, 0x10);
            let rect = margins.place(0x14, MarginParams::NATIVE, |_| ts);
            put(tree, *frame, shift(rect));
        }
    }

    /// One entry laid out in `at` (its width, from its top); its height.
    fn row(tree: &mut Tree, res: &mut Resources, row: &Row, at: Rect, text_h: Unit) -> Unit {
        let scale = *tree.scale();
        let measure = |res: &mut Resources, t: &LabelText, m: Measure| {
            label_size(res, &scale, t, &[], m).unwrap_or_default()
        };
        let mut x0 = ADD_BUTTON + 2.0;
        let mut x1 = at.w;
        let number = row.number.as_ref().map(|(f, t)| {
            let s = measure(res, t, Measure::line(TEXT_STYLE));
            let w = s[0] + 4.0;
            x1 -= w;
            let r = (*f, x1, w, s[1]);
            x1 -= text_h * 0.5;
            r
        });
        let title = row.title.as_ref().map(|(f, t)| {
            let one = measure(res, t, Measure::line(TEXT_STYLE));
            let w = one[0].min((x1 - x0).max(0.0));
            let s = measure(res, t, Measure::wrapped(TEXT_STYLE, w.max(1.0)));
            let h = s[1].min(2.0 * text_h);
            let r = (*f, x0, w, h);
            x0 += w;
            r
        });
        let h = [
            number.map(|n| n.3),
            title.map(|t| t.3),
            Some(text_h),
            Some(ADD_BUTTON),
        ]
        .into_iter()
        .flatten()
        .fold(0.0, Unit::max);
        let mut put = |f: FrameId, x: Unit, w: Unit, fh: Unit| {
            let r = Rect::new(at.x + x, at.y + ENTRY_MARGIN + (h - fh) * 0.5, w, fh);
            if tree.rect(f) != Some(r) {
                tree.set_rect(f, r);
            }
        };
        put(row.add, 0.0, ADD_BUTTON, ADD_BUTTON);
        if let Some((f, x, w, fh)) = number {
            put(f, x, w, fh);
        }
        if let Some((f, x, w, fh)) = title {
            put(f, x, w, fh);
        }
        if let Some(f) = row.leader {
            let room = x1 - x0;
            let shown = number.is_some() && room > 2.0 * text_h;
            if shown {
                let lx = x0 + text_h * 0.5;
                put(f, lx, (x1 - lx).max(0.0), text_h);
            }
            tree.set_shown(f, shown);
        }
        h + 2.0 * ENTRY_MARGIN
    }

    /// A notify for the window.
    #[must_use]
    pub fn notify(&self, n: Notify) -> BookNotify {
        let (page, pages) = self.at;
        match n {
            Notify::Activated(f) if f == self.close => BookNotify::Close,
            Notify::Activated(f) if f == self.contents => BookNotify::Goto(0),
            Notify::Activated(f) => self
                .links
                .iter()
                .find(|(l, _)| *l == f)
                .map_or(BookNotify::Pass, |(_, n)| *n),
            Notify::Selected { id, index } if id == self.window => {
                eden_client::book::turn(page, pages, index == 1)
                    .map_or(BookNotify::Pass, BookNotify::Goto)
            }
            _ => BookNotify::Pass,
        }
    }

    /// The open page's left buttons from the foot up (Enter Mission, then
    /// remove) and their labels.
    #[must_use]
    pub fn left_buttons(&self) -> &[(FrameId, u32)] {
        &self.pages[0].buttons
    }

    /// The window removed.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// A scroll book's window: its art's size.
pub const SCROLL: [Unit; 2] = [400.0, 500.0];
/// The scroll's art (art 7), [`SCROLL`] from the texture's corner.
pub const SCROLL_ART: u32 = 329_768;
/// The scroll's close bookmark's bottom-left, y up from the foot (so 14
/// from the top).
pub const SCROLL_CLOSE_AT: [Unit; 2] = [391.0, 450.0];
/// The scroll's text inset: at each side, and at the top and the foot.
pub const SCROLL_INSET: [Unit; 2] = [30.0, 80.0];

/// The scroll's art.
#[derive(Debug)]
struct ScrollArt;

impl Control for ScrollArt {
    fn kind(&self) -> &'static str {
        "book_scroll"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        draw_art(
            out,
            res,
            view,
            SCROLL_ART,
            Rect::new(r.x, r.y, SCROLL[0], SCROLL[1]),
        );
    }

    /// The scroll's frame is the art's size; the close bookmark hangs past its right, so the strip
    /// beside it passes a press.
    fn hit_test(&self, [x, _]: [Unit; 2], _size: [Unit; 2]) -> bool {
        x < SCROLL[0]
    }
}

/// A scroll book's window (books of [`eden_client::book::Kind::Scroll`]):
/// its art, its one page's text and the close bookmark.
#[derive(Debug)]
pub struct ScrollWindow {
    /// The window frame.
    pub window: FrameId,
    /// The close bookmark.
    pub close: FrameId,
    /// The view, the text in it and the text.
    body: Option<(FrameId, FrameId, LabelText)>,
}

impl ScrollWindow {
    /// The window at the screen's middle, showing `body` (page 1's text).
    pub fn open(tree: &mut Tree, body: Option<LabelText>) -> Self {
        let root = tree.root();
        let w = SCROLL_CLOSE_AT[0] + Unit::from(u16::try_from(BOOKMARK[0]).unwrap_or(0));
        let window = tree.add(
            root,
            FrameSpec::new(Rect::new(0.0, 0.0, w, SCROLL[1]), Box::new(ScrollArt)),
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        let close = tree.add(
            window,
            FrameSpec::new(
                Rect::new(
                    SCROLL_CLOSE_AT[0],
                    SCROLL[1]
                        - SCROLL_CLOSE_AT[1]
                        - Unit::from(u16::try_from(BOOKMARK[1]).unwrap_or(0)),
                    Unit::from(u16::try_from(BOOKMARK[0]).unwrap_or(0)),
                    Unit::from(u16::try_from(BOOKMARK[1]).unwrap_or(0)),
                ),
                Box::new(Bookmark { art: CLOSE_ART }),
            ),
        );
        let body = body.map(|t| {
            let view = tree.add(
                window,
                FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
            );
            (view, heading(tree, view, t.clone(), TEXT_STYLE, false), t)
        });
        Self {
            window,
            close,
            body,
        }
    }

    /// The scroll centred on the screen, its view inset by
    /// [`SCROLL_INSET`]; the text wraps at the view's width, less the bar
    /// while it scrolls.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let width = SCROLL_CLOSE_AT[0] + Unit::from(u16::try_from(BOOKMARK[0]).unwrap_or(0));
        let at = Rect::new(
            ((screen.w - SCROLL[0]) * 0.5).trunc(),
            ((screen.h - SCROLL[1]) * 0.5).trunc(),
            width,
            SCROLL[1],
        );
        if tree.rect(self.window) != Some(at) {
            tree.set_rect(self.window, at);
        }
        let Some((view, text, label)) = &self.body else {
            return;
        };
        let [x, y] = SCROLL_INSET;
        let inset = Rect::new(x, y, SCROLL[0] - 2.0 * x, SCROLL[1] - 2.0 * y);
        put(tree, *view, inset);
        let full = wrapped(res, tree, label, TEXT_STYLE, inset.w)[1];
        let wrap_w = super::announcement::wrap_width(inset.w, inset.h, full);
        let height = if wrap_w < inset.w {
            wrapped(res, tree, label, TEXT_STYLE, wrap_w)[1]
        } else {
            full
        };
        put(tree, *text, Rect::new(0.0, 0.0, wrap_w, height));
        if let Some(v) = tree.control_mut::<ScrollView>(*view) {
            v.set_content_height(height);
        }
    }

    /// The body's view (a probe).
    #[must_use]
    pub fn body(&self) -> Option<FrameId> {
        self.body.as_ref().map(|b| b.0)
    }

    /// The body's text frame (a probe).
    #[must_use]
    pub fn body_text(&self) -> Option<FrameId> {
        self.body.as_ref().map(|b| b.1)
    }

    /// A notify for the window.
    #[must_use]
    pub fn notify(&self, n: Notify) -> BookNotify {
        match n {
            Notify::Activated(f) if f == self.close => BookNotify::Close,
            _ => BookNotify::Pass,
        }
    }

    /// The window removed.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
