//! The books (the Bonus Mission Pack's and the other page books): which book
//! an item is, each book's kind, page count, cover image and subtitle, the
//! table of contents' two page ranges, and the pages' texts the server sends.
//!
//! | here | the client |
//! |---|---|
//! | [`book_of`] | the item's book: its item values for code `0x287`, [`NO_BOOK`] without |
//! | [`pages_owned`] | the item's pages: its item values for code `0x288` (bit `p - 1` for page `p`) |
//! | [`def`] | the book table: 33 rows of kind, subtitle text, cover image, page list |
//! | [`toc_range`] | the table of contents' two pages: the left lists pages `1 .. min(n, 10)`, the right `min(n, 10) .. min(n, 19)`, `n` the page count plus the contents page |
//! | [`PageTexts::title`] | a page's title: its first text when the page is in the book, else its second (its first when that is empty) |
//! | [`Pages`] | `312 BookPage`: the four coded texts of one book's page |
//! | [`OpenBook::open`] | `311 BookOpen`: the same item open again closes the book; another item replaces it |
//! | [`page_image`] | the page table: a page's picture (the left page while the page is open), drawn when the page is in the book |
//! | [`container_picture`] | the page table of a container book: a page's picture, its item model's UI texture |
//! | [`container_model`] | the page table of a container book: a page's item model (a cell's tip names a carried item of it) |
//! | [`page_model`] / [`add_page`] | the page table's item model; a contents entry's add button: disabled when the page is in the book, enabled when a carried item of the page's model is found, else not drawn |
//! | [`add_page_order`] | the add button's notify: `CtoS 102 {book item, page item, page - 1}` |
//! | [`page_removable`] / [`remove_page_order`] | the open page's remove button: shown on a page in the book whose page-table flags carry `4` (book 0's); `CtoS 103 {book item, page - 1, -1, -1}` |
//! | [`enters_mission`] / [`enter_mission_order`] | the open page's Enter Mission button: shown when the book table's flags carry `2` (books 20 to 24); `CtoS 101 {book item}` |
//! | [`turn`] | a page turn: one page on or back, the contents page counted as page 0 |

use std::collections::BTreeMap;
use std::ops::Range;

use crate::agent_model::wield::find_rvals;

/// The item code whose values name the item's book.
pub const BOOK_OPCODE: u32 = 0x287;
/// The item code whose values are the pages in the book.
pub const PAGES_OPCODE: u32 = 0x288;
/// The book an item without [`BOOK_OPCODE`] is: none.
pub const NO_BOOK: u32 = 33;
/// The subtitle text a book without one carries.
pub const NO_SUBTITLE: u32 = 0x187ca;
/// The left contents page lists pages below this.
pub const TOC_LEFT_END: u32 = 10;
/// The right contents page lists pages below this.
pub const TOC_RIGHT_END: u32 = 19;
/// The most pages [`Pages`] keeps (every book's pages, with room).
pub const MAX_PAGES: usize = 1024;

/// The cipher window's 3-D case: its model file, shown on the 3-D model
/// control (fov [`CIPHER_FOV`], far [`CIPHER_FAR`]) from [`CIPHER_EYE`] on
/// the origin, lit by one white light of [`CIPHER_LIGHT`] along
/// [`CIPHER_LIGHT_DIRECTION`] over ambient white × [`CIPHER_AMBIENT`].
pub const CIPHER_MODEL: u32 = 329_762;
/// The cipher case's eye.
pub const CIPHER_EYE: [f32; 3] = [0.0, 39.5, 0.0];
/// The 3-D model control's fov (30°).
#[expect(
    clippy::approx_constant,
    reason = "the six-digit decimal is the value, not FRAC_PI_6: the bits are pinned"
)]
pub const CIPHER_FOV: f32 = 0.523_599;
/// The 3-D model control's far plane.
pub const CIPHER_FAR: f32 = 1000.0;
/// The cipher case's light direction.
pub const CIPHER_LIGHT_DIRECTION: [f32; 3] = [1.0, -1.0, -1.0];
/// The cipher case's light, white × this.
pub const CIPHER_LIGHT: f32 = 0.75;
/// The cipher case's ambient, white × this.
pub const CIPHER_AMBIENT: f32 = 0.1;
/// The sequence the case plays when its page turns (flags 4).
pub const CIPHER_TURN_SEQUENCE: u32 = 0x3050_2bc2;

/// What a book's window draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pages turned in a two-page spread, with a table of contents.
    Book,
    /// A cipher: its pages ring a turning model.
    Cipher,
    /// A container of page items.
    Container,
    /// One scroll.
    Scroll,
}

/// One book's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Def {
    /// Its window.
    pub kind: Kind,
    /// The text under the cover image (the right contents page when it lists
    /// nothing).
    pub subtitle: Option<u32>,
    /// The cover image's file (the same page).
    pub image: Option<u32>,
    /// Its pages, the contents page not counted.
    pub pages: u32,
}

/// The book table by book: kind, subtitle, image, pages.
const DEFS: [Option<(Kind, u32, u32, u32)>; 33] = {
    use Kind::{Book as B, Cipher as C, Container as K, Scroll as S};
    const X: u32 = NO_SUBTITLE;
    [
        Some((B, X, 0, 4)),
        Some((S, X, 0, 3)),
        Some((K, X, 0, 3)),
        Some((C, X, 0, 1)),
        Some((K, X, 0, 7)),
        None,
        Some((K, X, 0, 6)),
        Some((B, X, 0, 13)),
        Some((B, X, 0, 18)),
        Some((B, X, 0, 18)),
        Some((B, X, 0, 16)),
        Some((B, X, 0, 16)),
        Some((C, X, 0, 9)),
        Some((S, X, 0, 1)),
        Some((S, X, 0, 1)),
        Some((S, X, 0, 1)),
        None,
        None,
        None,
        None,
        Some((B, 0x12ce7, 0x52ec3, 6)),
        Some((B, 0x12d8b, 0x52ec5, 6)),
        Some((B, 0x12cac, 0x52ec7, 6)),
        Some((B, 0x12d5d, 0x52ec9, 6)),
        Some((B, 0x1435b, 0x54981, 5)),
        Some((B, X, 0, 11)),
        Some((B, X, 0, 11)),
        Some((B, X, 0, 17)),
        Some((B, X, 0, 17)),
        Some((B, X, 0, 18)),
        Some((B, X, 0, 18)),
        Some((B, X, 0, 13)),
        Some((S, X, 0, 1)),
    ]
};

/// Each book's first page picture (`0`: none); page `p`'s is `2 (p - 1)` on.
const PAGE_ART: [u32; 33] = [
    0, 0, 0, 0, 0, 0, 0, 0x51411, 0x5142b, 0x5142b, 0x5144f, 0x5144f, 0, 0, 0, 0, 0, 0, 0, 0,
    0x525f3, 0x525ff, 0x5260b, 0x52617, 0x54983, 0x54e95, 0x54e95, 0x54eab, 0x54eab, 0x54ecd,
    0x54ecd, 0x54ef1, 0,
];

/// The page items of book 0 (the only page book whose pages are items).
const BOOK0_PAGE_MODELS: [u32; 4] = [26, 27, 28, 29];

/// Page `page`'s picture (1-based; drawn on the left page while it is open).
#[must_use]
pub fn page_image(book: u32, page: u32) -> Option<u32> {
    let base = *PAGE_ART.get(usize::try_from(book).ok()?)?;
    let pages = def(book)?.pages;
    if base == 0 || !(1..=pages).contains(&page) {
        return None;
    }
    page.checked_sub(1)?.checked_mul(2)?.checked_add(base)
}

/// The container books' pages (2, 4, 6): each page's picture, the model file
/// of its item drawn as the item's icon (`0`: none).
const CONTAINER_PICTURES: [(u32, &[u32]); 3] = [
    (2, &[0, 0, 0]),
    (
        4,
        &[
            0x44ca0, 0x252bd, 0x252bd, 0x2ad85, 0x25959, 0x2ae49, 0x252bd,
        ],
    ),
    (6, &[0x2ae40, 0x3246d, 0x25968, 0x2ae43, 0x212ec, 0x2ade3]),
];

/// A container book's page `page` (1-based) picture: the model file whose
/// item icon its cell draws.
#[must_use]
pub fn container_picture(book: u32, page: u32) -> Option<u32> {
    let (_, files) = CONTAINER_PICTURES.iter().find(|(b, _)| *b == book)?;
    let file = *files.get(usize::try_from(page.checked_sub(1)?).ok()?)?;
    (file != 0).then_some(file)
}

/// The container books' pages: each page's item model.
const CONTAINER_MODELS: [(u32, &[u32]); 3] = [
    (2, &[0xba6, 0xba7, 0xba8]),
    (4, &[0x15d1, 0x38e, 0x3c75, 0x4ae4, 0x4ae5, 0x9d1, 0x6011]),
    (6, &[0x676e, 0x6788, 0x6789, 0x6786, 0x68a0, 0x4afa]),
];

/// A container book's page `page` (1-based) item model: a cell not in the
/// book names a carried item of it in its tip.
#[must_use]
pub fn container_model(book: u32, page: u32) -> Option<u32> {
    let (_, models) = CONTAINER_MODELS.iter().find(|(b, _)| *b == book)?;
    models
        .get(usize::try_from(page.checked_sub(1)?).ok()?)
        .copied()
}

/// The model of the item that adds page `page` (1-based) to `book`.
#[must_use]
pub fn page_model(book: u32, page: u32) -> Option<u32> {
    if book != 0 {
        return None;
    }
    BOOK0_PAGE_MODELS
        .get(usize::try_from(page.checked_sub(1)?).ok()?)
        .copied()
}

/// What a contents entry's add-page button shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddPage {
    /// Not drawn: the page is not in the book and no page item is carried.
    #[default]
    Hidden,
    /// The page is in the book: the button drawn disabled.
    Owned,
    /// Item `0` adds the page: the button enabled.
    Addable(u32),
}

/// Page `page`'s add button: in the book, else the carried item `find`s
/// for the page's model.
#[must_use]
pub fn add_page(book: u32, page: u32, mask: u32, find: impl FnOnce(u32) -> Option<u32>) -> AddPage {
    if page_owned(mask, page) {
        return AddPage::Owned;
    }
    page_model(book, page)
        .and_then(find)
        .map_or(AddPage::Hidden, AddPage::Addable)
}

/// The order that adds page `page` (1-based) with `page_item` to the book
/// `book_item`.
#[must_use]
pub fn add_page_order(
    book_item: u32,
    page_item: u32,
    page: u32,
) -> Option<crate::game_order::GameOrder> {
    Some(crate::game_order::GameOrder::BookPageAdd {
        values: [book_item, page_item],
        page: u8::try_from(page.checked_sub(1)?).ok()?,
    })
}

/// The left page's remove button on page `page` (the page in the book): the
/// page table's flag `4`, book 0's pages only.
#[must_use]
pub fn page_removable(book: u32, page: u32) -> bool {
    book == 0 && page >= 1 && usize::try_from(page).is_ok_and(|p| p <= BOOK0_PAGE_MODELS.len())
}

/// The remove button's notify: `CtoS 103 {book item, page - 1, -1, -1}`.
#[must_use]
pub fn remove_page_order(book_item: u32, page: u32) -> Option<crate::game_order::GameOrder> {
    Some(crate::game_order::GameOrder::BookPageRemove {
        a: book_item,
        b: u8::try_from(page.checked_sub(1)?).ok()?,
        c: u16::MAX,
        d: u8::MAX,
    })
}

/// A container's page dragged out onto bag `bag`'s slot `slot`:
/// `CtoS 103 {book item, page - 1, bag, slot}`.
#[must_use]
pub fn drag_out_order(
    book_item: u32,
    page: u32,
    bag: u16,
    slot: u8,
) -> Option<crate::game_order::GameOrder> {
    Some(crate::game_order::GameOrder::BookPageRemove {
        a: book_item,
        b: u8::try_from(page.checked_sub(1)?).ok()?,
        c: bag,
        d: slot,
    })
}

/// The left page's Enter Mission button: the book table's flag `2`, books
/// 20 to 24 (the Bonus Mission Pack's mission books).
#[must_use]
pub const fn enters_mission(book: u32) -> bool {
    matches!(book, 20..=24)
}

/// The Enter Mission button's notify: `CtoS 101 {book item}`.
#[must_use]
pub const fn enter_mission_order(book_item: u32) -> crate::game_order::GameOrder {
    crate::game_order::GameOrder::BookEnterMission { value: book_item }
}

/// The page a turn from `page` goes to in a book of `pages` pages (the
/// contents page counted as page 0): `None` past either end.
#[must_use]
pub fn turn(page: u32, pages: u32, forward: bool) -> Option<u32> {
    if forward {
        let next = page.checked_add(1)?;
        (next <= pages).then_some(next)
    } else {
        page.checked_sub(1)
    }
}

/// `book`'s row; `None` for no book.
#[must_use]
pub fn def(book: u32) -> Option<Def> {
    let (kind, subtitle, image, pages) = (*DEFS.get(usize::try_from(book).ok()?)?)?;
    Some(Def {
        kind,
        subtitle: (subtitle != NO_SUBTITLE).then_some(subtitle),
        image: (image != 0).then_some(image),
        pages,
    })
}

/// The book an item with item codes `codes` is; `None` for none.
#[must_use]
pub fn book_of(codes: &[u32]) -> Option<u32> {
    let book = find_rvals(codes, BOOK_OPCODE, NO_BOOK);
    def(book).map(|_| book)
}

/// The pages in the book (bit `p - 1` for page `p`).
#[must_use]
pub fn pages_owned(codes: &[u32]) -> u32 {
    find_rvals(codes, PAGES_OPCODE, 0)
}

/// Whether page `page` (1-based) is in the book; the contents page always is.
#[must_use]
pub const fn page_owned(mask: u32, page: u32) -> bool {
    match page.checked_sub(1) {
        None => true,
        Some(bit) => bit < 32 && mask >> bit & 1 != 0,
    }
}

/// A contents page: the left (side 0) or the right (side 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The left page.
    Left,
    /// The right page.
    Right,
}

/// The pages `side` lists for a book of `pages` pages.
#[must_use]
pub fn toc_range(side: Side, pages: u32) -> Range<u32> {
    let n = pages.saturating_add(1);
    match side {
        Side::Left => u32::from(n != 0)..n.min(TOC_LEFT_END),
        Side::Right => n.min(TOC_LEFT_END)..n.min(TOC_RIGHT_END),
    }
}

/// One page's four coded texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageTexts(pub [Vec<u16>; 4]);

impl PageTexts {
    /// The page's title: the first text when the page is in the book, else
    /// the second (the first when the second is empty).
    #[must_use]
    pub fn title(&self, owned: bool) -> &[u16] {
        let [first, second, ..] = &self.0;
        if owned || second.is_empty() {
            first
        } else {
            second
        }
    }
}

/// The pages the server sent, by book and page.
#[derive(Clone, Debug, Default)]
pub struct Pages {
    map: BTreeMap<(u32, u32), PageTexts>,
}

impl Pages {
    /// `312`: page `page` of `book`. Past [`MAX_PAGES`] a new page is dropped.
    pub fn add(&mut self, book: u32, page: u32, texts: PageTexts) {
        if self.map.len() >= MAX_PAGES && !self.map.contains_key(&(book, page)) {
            return;
        }
        self.map.insert((book, page), texts);
    }

    /// Page `page` of `book`, once sent.
    #[must_use]
    pub fn get(&self, book: u32, page: u32) -> Option<&PageTexts> {
        self.map.get(&(book, page))
    }
}

/// The open book.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenBook {
    open: Option<(u32, u32)>,
}

/// What a `311` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// `(item, book)` is open now.
    Open(u32, u32),
    /// The same item again: the book closed.
    Closed,
}

impl OpenBook {
    /// `311` for `item`, a `book`: the same item closes it.
    pub fn open(&mut self, item: u32, book: u32) -> Opened {
        if self.open.is_some_and(|(i, _)| i == item) {
            self.open = None;
            return Opened::Closed;
        }
        self.open = Some((item, book));
        Opened::Open(item, book)
    }

    /// Closed (its window closed, or `310`).
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The open `(item, book)`.
    #[must_use]
    pub const fn get(&self) -> Option<(u32, u32)> {
        self.open
    }
}

#[cfg(test)]
mod tests;
