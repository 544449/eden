//! The client's Book window (`eden_ui::game::book`) on the world UI.
//!
//! - **The wire** (the item feed): `311 BookOpen {item, speech}` opens the
//!   item's book at its contents; the same item again closes it.
//!   `312 BookPage` keeps a page's four texts (the open book follows).
//!   `310 BookEnterMission` closes the book.
//! - **Close.** The close bookmark, `310`, and the close-all-panels key.
//! - **The contents.** The book's name is the item's coded name `(item, 0)`;
//!   an entry's title is its page's ([`eden_client::book::PageTexts::title`]);
//!   its add button by [`eden_client::book::add_page`] (a carried item of
//!   the page's model), sending `CtoS 102`.
//! - **A page.** An entry, a corner or the contents bookmark turns to a page
//!   (the window built again): its title, its third text as the page's text
//!   and its picture when the page is in the book, else the empty page with
//!   its add button; the left page's remove button
//!   ([`eden_client::book::page_removable`], `CtoS 103`) and Enter Mission
//!   button ([`eden_client::book::enters_mission`], `CtoS 101`).
//! - **A scroll** ([`eden_client::book::Kind::Scroll`]) opens the scroll
//!   window with its page 1's third text.
//! - **A container** ([`eden_client::book::Kind::Container`]) opens the
//!   container window titled with the book's name, a cell per page with its
//!   item's picture, greyed when the page is not in the book; a cell's tip
//!   is the page's first text, else a carried page item's name; a page in the
//!   book dragged onto a bag slot leaves it for that slot
//!   ([`eden_client::book::drag_out_order`], `CtoS 103`). Enter
//!   Mission follows the map while a page book is open.
//! - **A cipher** ([`eden_client::book::Kind::Cipher`]) opens the cipher
//!   window on the highest page in the book (else page 1): its title, its
//!   third text, and its remove button when it is in the book.
//!
//! Eden-original glue; the rules are the modules named above.

use eden_client::book::{self, AddPage, Kind, OpenBook, PageTexts, Pages, Side};
use eden_client::game_order::GameOrder;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::book::{
    BookModel, BookNotify, BookWindow, CipherModel, CipherWindow, ContainerCell, ContainerModel,
    ContainerWindow, OpenPage, ScrollWindow, TocEntry,
};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Resources, Tree};

use eden_client::agent_model::AgentKind;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::book::cipher::MODEL_VIEWPORT;

use super::super::{WorldRequest, WorldUi};
use eden_figures::ui_viewport_scene::doll_worker::DollBuilt;

use eden_figures::ui_viewport_scene::doll_worker::DollFraming;

use eden_figures::ui_viewport_scene::doll_worker::DollWorker;
use eden_figures::ui_viewport_scene::reward_model::RewardModel;

use eden_figures::ui_viewport_scene::reward_model::Stage;

/// The window a book opens by its kind.
#[derive(Debug)]
enum View {
    Book(Box<BookWindow>),
    Scroll(ScrollWindow),
    Container(ContainerWindow),
    Cipher(Box<CipherWindow>),
}

impl View {
    fn notify(&self, n: Notify) -> BookNotify {
        match self {
            Self::Book(w) => w.notify(n),
            Self::Scroll(w) => w.notify(n),
            Self::Container(w) => w.notify(n),
            Self::Cipher(w) => w.notify(n),
        }
    }

    fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        match self {
            Self::Book(w) => w.layout(tree, res),
            Self::Scroll(w) => w.layout(tree, res),
            Self::Container(w) => w.layout(tree),
            Self::Cipher(w) => w.layout(tree, res),
        }
    }

    fn close(self, tree: &mut Tree) {
        match self {
            Self::Book(w) => (*w).close(tree),
            Self::Scroll(w) => w.close(tree),
            Self::Container(w) => w.close(tree),
            Self::Cipher(w) => (*w).close(tree),
        }
    }
}

/// The open book, its window and the texts it holds.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the host's independent flags"
)]
pub(crate) struct BookHost {
    open: OpenBook,
    pages: Pages,
    /// The page shown (`0`: the contents).
    page: u32,
    /// The page a turn left, until the window built again shows the turn.
    turned_from: Option<u32>,
    /// The map is an explorable area or mission (Enter Mission off).
    instance: bool,
    window: Option<View>,
    /// The window's coded texts, released when it goes.
    wires: Vec<WireHandle>,
    /// The contents' addable pages and the items that add them.
    adds: Vec<(u32, u32)>,
    /// An order the window asked for, sent on the next frame.
    order: Option<GameOrder>,
    /// The window wants building (opened, turned, or a page of it came).
    dirty: bool,
    /// The open cipher's pages (its mask) as last shown.
    cipher_mask: u32,
    /// The open page book's or container's pages as last built: its
    /// item's pages changing (a page added or removed) builds it again on
    /// the page shown.
    built_mask: u32,
    /// The cipher's remove button: its page rolls up on the next frame.
    cipher_roll: bool,
    /// The cipher case's model to ask for: its sequence (none: standing).
    #[allow(
        clippy::option_option,
        reason = "nothing to ask / standing / a sequence"
    )]
    cipher_ask: Option<Option<u32>>,
    /// The cipher case's shown model.
    cipher_model: Option<RewardModel>,
    /// The cipher case's frame's aspect.
    cipher_aspect: f32,
    /// The cipher shot page is open.
    shot: bool,
}

impl BookHost {
    /// One book message; `book_of` an item's book.
    fn message(&mut self, m: &MiscMessage, book_of: impl FnOnce(u32) -> Option<u32>) {
        match m {
            MiscMessage::BookOpen {
                values: [item, _speech],
            } => {
                let Some(b) = book_of(*item) else {
                    tracing::debug!(item, "StoC 311 for an item without a book");
                    return;
                };
                let opened = self.open.open(*item, b);
                tracing::info!(book = b, ?opened, "StoC 311 book");
                self.page = 0;
                self.turned_from = None;
                self.dirty = true;
            }
            MiscMessage::BookPage { book, page, texts } => {
                let t = PageTexts(texts.clone().map(|t| t.0));
                self.pages.add(*book, u32::from(*page), t);
                self.dirty |= self.open.get().is_some_and(|(_, b)| b == *book);
            }
            MiscMessage::BookEnterMission { .. } => {
                self.open.close();
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// The window's notifies: `true` when it was the window's.
    pub(crate) fn on_notify(&mut self, notify: Notify) -> bool {
        match self.window.as_ref().map(|w| w.notify(notify)) {
            Some(BookNotify::Close) => self.open.close(),
            Some(BookNotify::Goto(page)) => {
                self.turned_from = (page != self.page).then_some(self.page);
                self.page = page;
            }
            Some(BookNotify::AddPage(page)) => {
                let item = self.adds.iter().find(|(p, _)| *p == page).map(|a| a.1);
                self.order = self
                    .open
                    .get()
                    .zip(item)
                    .and_then(|((book_item, _), item)| book::add_page_order(book_item, item, page));
                return true;
            }
            Some(BookNotify::RemovePage(page)) => {
                self.cipher_roll = matches!(self.window, Some(View::Cipher(_)));
                self.order = self
                    .open
                    .get()
                    .and_then(|(book_item, _)| book::remove_page_order(book_item, page));
                return true;
            }
            Some(BookNotify::EnterMission) => {
                self.order = self
                    .open
                    .get()
                    .map(|(book_item, _)| book::enter_mission_order(book_item));
                return true;
            }
            Some(BookNotify::Pass) | None => return false,
        }
        self.dirty = true;
        true
    }

    /// The window and its texts gone.
    fn drop_window(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        release_all(service, self.wires.drain(..));
    }

    /// The open book's window (a probe).
    #[cfg(test)]
    pub(super) fn window(&self) -> Option<&BookWindow> {
        match self.window.as_ref()? {
            View::Book(w) => Some(&**w),
            _ => None,
        }
    }

    /// The open scroll's window (a probe).
    #[cfg(test)]
    pub(super) fn scroll(&self) -> Option<&ScrollWindow> {
        match self.window.as_ref()? {
            View::Scroll(w) => Some(w),
            _ => None,
        }
    }

    /// The open cipher's window (a probe).
    #[cfg(test)]
    pub(super) fn cipher(&self) -> Option<&CipherWindow> {
        match self.window.as_ref()? {
            View::Cipher(w) => Some(&**w),
            _ => None,
        }
    }

    /// The open container's window (a probe).
    #[cfg(test)]
    pub(super) fn container(&self) -> Option<&ContainerWindow> {
        match self.window.as_ref()? {
            View::Container(w) => Some(w),
            _ => None,
        }
    }
}

/// `text` as a client label held by `wires`.
fn wire_label(
    service: &mut StringService,
    wires: &mut Vec<WireHandle>,
    text: &[u16],
) -> Option<LabelText> {
    wire_key(service, wires, text).map(|k| LabelText::Client(TextSlot::new(k)))
}

/// `text` as a client string held by `wires`.
fn wire_key(
    service: &mut StringService,
    wires: &mut Vec<WireHandle>,
    text: &[u16],
) -> Option<StringKey> {
    let wire = eden_client::agent_text::names::wire_name(text)?;
    let h = service.submit_wire(wire);
    wires.push(h);
    Some(StringKey::Wire(h))
}

impl WorldUi {
    /// A container page let go: over a bag slot it leaves the book for
    /// that slot (`CtoS 103` with the bag and slot); elsewhere nothing.
    /// `true` when the notify was a container cell's.
    pub(in crate::world_ui) fn book_drop_notify(
        &mut self,
        tree: &mut Tree,
        notify: Notify,
    ) -> bool {
        let Notify::Activated(cell) = notify else {
            return false;
        };
        let Some(View::Container(w)) = self.hud.book.window.as_ref() else {
            return false;
        };
        if !w.holds_cell(cell) {
            return false;
        }
        let Some((page, point)) = w.take_drop(tree, cell) else {
            return true;
        };
        let target = self.inventory_host.bag_slot_under(tree, point);
        let order =
            self.hud
                .book
                .open
                .get()
                .zip(target)
                .and_then(|((book_item, _), (bag, slot))| {
                    book::drag_out_order(book_item, page, bag.0, slot)
                });
        tracing::info!(page, ?target, "book: container page dropped");
        if order.is_some() {
            self.hud.book.order = order;
        }
        true
    }

    /// One item message: `310`–`312`.
    pub(in crate::world_ui) fn book_item(&mut self, m: &ItemMessage) {
        if let ItemMessage::Book(m) = m {
            let inv = &self.inventory_host;
            self.hud
                .book
                .message(m, |item| inv.item_codes(item).and_then(book::book_of));
        }
    }

    /// The close-all-panels key: `true` when a book closed.
    pub(in crate::world_ui) fn book_close_key(&mut self) -> bool {
        let host = &mut self.hud.book;
        let open = host.open.get().is_some();
        host.open.close();
        host.dirty |= open;
        open
    }

    /// Each frame: the window follows the open book and its page; its
    /// layout; an order it asked for.
    pub fn book_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if let Some(order) = self.hud.book.order.take() {
            tracing::info!(?order, "book order");
            self.requests.push(WorldRequest::game(order));
        }
        let dragged = match self.hud.book.window.as_ref() {
            Some(View::Container(w)) => w.dragged(tree).and_then(|(_, icon)| icon),
            _ => None,
        };
        self.inventory_host.set_book_drag(dragged);
        let instance =
            self.name_context.map == Some(eden_client::agent_text::filter::MissionMap::Explorable);
        let host = &mut self.hud.book;
        // Enter Mission follows the map: an open page book is built again.
        if host.instance != instance {
            host.instance = instance;
            host.dirty |= matches!(host.window, Some(View::Book(_)));
        }
        // A page added or removed: the page book or container built again
        // on the page shown.
        if let (Some(View::Book(_) | View::Container(_)), Some((item, _))) =
            (host.window.as_ref(), host.open.get())
        {
            let mask = self
                .inventory_host
                .item_codes(item)
                .map_or(0, book::pages_owned);
            host.dirty |= mask != host.built_mask;
        }
        if host.dirty {
            host.dirty = false;
            if build_window(host, &self.inventory_host, tree, res, service, instance) {
                return;
            }
        }
        // The cipher: its remove button rolls the page up; its pages
        // changing swap the shown page in rolled up; a roll up plays the
        // case's turn.
        if let (Some(View::Cipher(w)), Some((item, b))) = (host.window.as_mut(), host.open.get()) {
            if std::mem::take(&mut host.cipher_roll) {
                w.roll_up(tree);
            }
            let mask = self
                .inventory_host
                .item_codes(item)
                .map_or(0, book::pages_owned);
            if mask != host.cipher_mask {
                let was = cipher_page(host.cipher_mask);
                host.cipher_mask = mask;
                if cipher_page(mask) != was {
                    let model = cipher_model(&host.pages, &mut host.wires, service, b, mask);
                    w.set_page(tree, model);
                }
            }
            if w.take_rolled() {
                host.cipher_ask = Some(Some(book::CIPHER_TURN_SEQUENCE));
            }
        }
        if let Some(w) = host.window.as_mut() {
            w.layout(tree, res);
        }
        host.cipher_aspect = match host.window.as_ref() {
            Some(View::Cipher(w)) => tree
                .rect(w.frames().0)
                .filter(|r| r.h > 0.0)
                .map_or(0.0, |r| r.w / r.h),
            _ => 0.0,
        };
    }
}

/// The window built again for the open book (none when it closed); `true`
/// when a cipher or container window opened, laid out already (the frame
/// stops there).
fn build_window(
    host: &mut BookHost,
    inv: &eden_feeds::inventory_feed::InventoryHost,
    tree: &mut Tree,
    res: &mut Resources,
    service: &mut StringService,
    instance: bool,
) -> bool {
    host.drop_window(tree, service);
    host.adds.clear();
    let scroll = host
        .open
        .get()
        .and_then(|(_, b)| book::def(b).filter(|d| d.kind == Kind::Scroll).map(|_| b));
    if let Some(b) = scroll {
        let body = host
            .pages
            .get(b, 1)
            .and_then(|t| wire_label(service, &mut host.wires, &t.0[2]));
        host.window = Some(View::Scroll(ScrollWindow::open(tree, body)));
        return false;
    }
    let Some((item, b)) = host.open.get() else {
        return false;
    };
    let mask = inv.item_codes(item).map_or(0, book::pages_owned);
    host.built_mask = mask;
    let title = inv.item_name(item, 0).map(|n| {
        let h = service.submit_wire(n);
        host.wires.push(h);
        LabelText::Client(TextSlot::new(StringKey::Wire(h)))
    });
    if book::def(b).is_some_and(|d| d.kind == Kind::Cipher) {
        let model = cipher_model(&host.pages, &mut host.wires, service, b, mask);
        host.cipher_mask = mask;
        host.cipher_roll = false;
        host.cipher_ask = Some(None);
        host.window = Some(View::Cipher(Box::new(CipherWindow::open(tree, model))));
        if let Some(w) = host.window.as_mut() {
            w.layout(tree, res);
        }
        return true;
    }
    if let Some(d) = book::def(b).filter(|d| d.kind == Kind::Container) {
        let model = container_window_model(host, inv, service, b, d.pages, mask, title);
        host.window = Some(View::Container(ContainerWindow::open(tree, &model)));
        if let Some(w) = host.window.as_mut() {
            w.layout(tree, res);
        }
        return true;
    }
    let at = Book {
        id: b,
        mask,
        page: host.page,
        instance,
    };
    open_page_book(host, inv, tree, service, at, title);
    false
}

/// The container window's model for book `b` (`count` pages, those in the
/// book `mask`), titled `title` (else empty).
fn container_window_model(
    host: &mut BookHost,
    inv: &eden_feeds::inventory_feed::InventoryHost,
    service: &mut StringService,
    b: u32,
    count: u32,
    mask: u32,
    title: Option<LabelText>,
) -> ContainerModel {
    ContainerModel {
        title: title
            .unwrap_or_else(|| LabelText::Authored(eden_client::ui_art::RichText::from_text(""))),
        cells: (1..=count)
            .map(|page| {
                let owned = book::page_owned(mask, page);
                // The page's first text, else a carried page item's name.
                let tip = if owned {
                    host.pages
                        .get(b, page)
                        .and_then(|t| wire_key(service, &mut host.wires, &t.0[0]))
                } else {
                    book::container_model(b, page)
                        .and_then(|m| inv.carried_by_model(m).first().map(|(id, _)| *id))
                        .and_then(|id| inv.item_name(id, 0))
                        .map(|n| {
                            let h = service.submit_wire(n);
                            host.wires.push(h);
                            StringKey::Wire(h)
                        })
                };
                ContainerCell {
                    page,
                    icon: book::container_picture(b, page),
                    owned,
                    tip,
                }
            })
            .collect(),
    }
}

/// The page book's window for `at` titled `title`, its turn's leaving
/// spread beside it; its addable pages kept.
fn open_page_book(
    host: &mut BookHost,
    inv: &eden_feeds::inventory_feed::InventoryHost,
    tree: &mut Tree,
    service: &mut StringService,
    at: Book,
    title: Option<LabelText>,
) {
    let find = |model| inv.carried_by_model(model).first().map(|(id, _)| *id);
    // A turn: the spread it leaves, shown beside the sheet.
    let turned_from = host.turned_from.take();
    let from = turned_from.and_then(|page| {
        let at = Book { page, ..at };
        let wires = &mut host.wires;
        book_model(&host.pages, wires, service, at, title.clone(), find)
    });
    if let Some(mut model) = book_model(&host.pages, &mut host.wires, service, at, title, find) {
        model.flip_from = turned_from;
        host.adds = model
            .left
            .iter()
            .chain(&model.right)
            .map(|e| (e.page, e.add))
            .chain(model.open.as_ref().map(|o| (o.page, o.add)))
            .filter_map(|(page, add)| match add {
                AddPage::Addable(i) => Some((page, i)),
                _ => None,
            })
            .collect();
        let w = BookWindow::open_turning(tree, model, from);
        host.window = Some(View::Book(Box::new(w)));
    } else {
        tracing::debug!(book = at.id, "book: a cipher (no window yet)");
    }
}

/// The cipher's page shown for `mask`: the highest page in the book, else
/// page 1; and whether it is in the book.
const fn cipher_page(mask: u32) -> (u32, bool) {
    // At most 32: the bits below the highest set one, plus it.
    let page = u32::BITS.saturating_sub(mask.leading_zeros());
    if page == 0 { (1, false) } else { (page, true) }
}

/// The cipher window's model for book `b` with pages `mask`.
fn cipher_model(
    pages: &Pages,
    wires: &mut Vec<WireHandle>,
    service: &mut StringService,
    b: u32,
    mask: u32,
) -> CipherModel {
    let (page, owned) = cipher_page(mask);
    let texts = pages.get(b, page);
    CipherModel {
        page,
        owned,
        title: texts.and_then(|t| wire_label(service, wires, t.title(owned))),
        body: texts.and_then(|t| wire_label(service, wires, &t.0[2])),
    }
}

/// The shot page: a cipher window through the host (its case's model too).
pub const CIPHER_SHOT_PAGE: &str = "hud_book_cipher";

impl BookHost {
    /// [`CIPHER_SHOT_PAGE`]: book 3 open on its page 2, in the book, client
    /// words standing in for its title and text.
    pub(crate) fn open_cipher_shot(&mut self, tree: &mut Tree) {
        let _ = self.open.open(0, 3);
        self.shot = true;
        self.cipher_mask = 0;
        self.cipher_ask = Some(None);
        let model = CipherModel {
            page: 2,
            owned: true,
            title: Some(LabelText::client(eden_ui::game::book::ENTER_MISSION_TEXT)),
            body: Some(LabelText::client(0x14f)),
        };
        let w = CipherWindow::open(tree, model);
        // A still: faded in.
        tree.set_opacity(w.window, 1.0);
        self.window = Some(View::Cipher(Box::new(w)));
    }

    /// The renderer was lost with the case's scene: an open cipher asks for
    /// its case again, standing unless a turn is asked already.
    pub(super) fn new_renderer(&mut self) {
        self.cipher_model = None;
        if matches!(self.window, Some(View::Cipher(_))) {
            self.cipher_ask.get_or_insert(None);
        }
    }

    /// The cipher shot page laid out (each frame; the shots run no
    /// `book_frame`).
    pub(crate) fn layout_shot(&mut self, tree: &mut Tree, res: &mut Resources) {
        if self.shot
            && let Some(View::Cipher(w)) = self.window.as_mut()
        {
            w.layout(tree, res);
            self.cipher_aspect = tree
                .rect(w.frames().0)
                .filter(|r| r.h > 0.0)
                .map_or(0.0, |r| r.w / r.h);
        }
    }

    /// The cipher shot page closed.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot)
            && let Some(w) = self.window.take()
        {
            w.close(tree);
            self.open.close();
        }
    }

    /// Each frame (`WorldUi::feed_viewports`): the cipher case's model is
    /// asked of the dolls' worker (standing at open, its turn on a roll up;
    /// the old one closes first), shown when it arrives and animated while
    /// the cipher is open; it goes with the window.
    ///
    /// # Errors
    ///
    /// A GPU condition building or showing the scene.
    pub(crate) fn feed(
        &mut self,
        viewports: &mut UiViewports,
        worker: &mut DollWorker,
    ) -> Result<(), eden_render::RenderError> {
        let open = matches!(self.window, Some(View::Cipher(_)));
        if !open {
            self.cipher_ask = None;
            if self.cipher_model.take().is_some() {
                RewardModel::close(viewports, Stage::Cipher);
            }
            return Ok(());
        }
        if let Some(sequence) = self.cipher_ask.take() {
            worker.request(
                viewports,
                MODEL_VIEWPORT,
                AgentKind::Npc {
                    model_file_id: book::CIPHER_MODEL,
                },
                DollFraming::Cipher { sequence },
            );
        }
        if let Some(arrival) = worker.take(MODEL_VIEWPORT) {
            if let DollBuilt::Reward(built) = arrival.built? {
                if self.cipher_model.take().is_some() {
                    RewardModel::close(viewports, Stage::Cipher);
                }
                self.cipher_model = Some(RewardModel::show(viewports, built).0);
                tracing::debug!("cipher: the case shown");
            } else {
                tracing::warn!("cipher: the case's model did not load");
            }
        }
        if let Some(model) = self.cipher_model.as_mut() {
            model.animate(viewports, self.cipher_aspect);
        }
        Ok(())
    }
}

/// The open book: which, its pages (bit `p - 1`), the page shown.
#[derive(Clone, Copy, Debug)]
struct Book {
    id: u32,
    mask: u32,
    page: u32,
    /// In an explorable area or mission (Enter Mission off).
    instance: bool,
}

/// What the window shows of `at`; `None` for a book whose window is not a
/// page book. `find` a carried item of a model.
fn book_model(
    pages: &Pages,
    wires: &mut Vec<WireHandle>,
    service: &mut StringService,
    at: Book,
    title: Option<LabelText>,
    find: impl Fn(u32) -> Option<u32>,
) -> Option<BookModel> {
    let Book {
        id: b,
        mask,
        page,
        instance,
    } = at;
    let def = book::def(b)?;
    if def.kind != Kind::Book {
        return None;
    }
    let open = (page != 0).then(|| {
        let owned = book::page_owned(mask, page);
        let texts = pages.get(b, page);
        OpenPage {
            page,
            title: texts.and_then(|t| wire_label(service, wires, t.title(owned))),
            body: texts
                .filter(|_| owned)
                .and_then(|t| wire_label(service, wires, &t.0[2])),
            picture: book::page_image(b, page).filter(|_| owned),
            owned,
            add: book::add_page(b, page, mask, &find),
            remove: book::page_removable(b, page),
        }
    });
    let mut entries = |side| {
        book::toc_range(side, def.pages)
            .map(|p| TocEntry {
                page: p,
                title: pages
                    .get(b, p)
                    .and_then(|t| wire_label(service, wires, t.title(book::page_owned(mask, p)))),
                add: book::add_page(b, p, mask, &find),
            })
            .collect::<Vec<_>>()
    };
    let (left, right) = if open.is_some() {
        (Vec::new(), Vec::new())
    } else {
        (entries(Side::Left), entries(Side::Right))
    };
    Some(BookModel {
        title,
        image: def.image,
        subtitle: def.subtitle,
        left,
        right,
        numbered: true,
        pages: def.pages,
        mission: book::enters_mission(b).then_some(!instance),
        open,
        flip_from: None,
    })
}

#[cfg(test)]
mod tests;
