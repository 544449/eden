use eden_client::ui_strings::StringService;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_link::guild::EncodedText;
use eden_ui::game::Notify;

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::on_1024x768 as tree;
use eden_ui::game::test_support::stepped_resources as res;

fn open(item: u32) -> MiscMessage {
    MiscMessage::BookOpen { values: [item, 0] }
}

fn page(book: u32, page: u8) -> MiscMessage {
    // A coded literal (one character), terminated.
    let t = || EncodedText(vec![0x108, 0x107, 0x41, 1]);
    MiscMessage::BookPage {
        book,
        page,
        texts: [t(), t(), t(), t()],
    }
}

/// `311` opens the item's book; the same item again closes it; an item
/// without a book opens nothing; `310` closes. **Fails if** the toggle goes.
#[test]
fn the_same_item_again_closes_the_book() {
    let mut ui = WorldUi::default();
    let host = &mut ui.hud.book;
    host.message(&open(7), |_| None);
    assert_eq!(host.open.get(), None);
    host.message(&open(7), |_| Some(20));
    assert_eq!(host.open.get(), Some((7, 20)));
    host.message(&open(7), |_| Some(20));
    assert_eq!(host.open.get(), None);
    host.message(&open(8), |_| Some(21));
    host.message(&MiscMessage::BookEnterMission { value: 0 }, |_| None);
    assert_eq!(host.open.get(), None);
}

/// The open book's window lists its pages, titled once `312` sends them;
/// the close bookmark closes it and frees its texts. **Fails if** a page
/// title is not freed or the window stays.
#[test]
fn a_page_titles_its_entry_and_the_bookmark_closes() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(20));
    ui.book_item(&ItemMessage::Book(page(20, 1)));
    ui.book_item(&ItemMessage::Book(page(21, 1)));
    ui.book_frame(&mut tree, &mut res, &mut service);
    let w = ui.hud.book.window().expect("open");
    let (window, close) = (w.window, w.close);
    assert_eq!(tree.find_child_by_name(tree.root(), "Book"), Some(window));
    assert_eq!(service.wires(), 1, "book 20's page 1, not book 21's");
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(close), None));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.hud.book.window().is_none());
    assert_eq!(tree.rect(window), None);
    assert_eq!(service.wires(), 0);
}

/// A scroll opens the scroll window with its page 1's third text; its
/// bookmark closes it. **Fails if** a scroll opens no window or the page
/// read is not page 1.
#[test]
fn a_scroll_shows_its_page_and_closes() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(13));
    ui.book_item(&ItemMessage::Book(page(13, 1)));
    ui.book_frame(&mut tree, &mut res, &mut service);
    let s = ui.hud.book.scroll().expect("scroll");
    assert!(s.body().is_some());
    assert_eq!(service.wires(), 1);
    let close = s.close;
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(close), None));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.hud.book.scroll().is_none());
    assert_eq!(service.wires(), 0);
}

/// A container (book 4, seven pages) opens a cell per page; its close box
/// closes it. **Fails if** a container opens no window or the wrong count.
#[test]
fn a_container_shows_a_cell_per_page_and_closes() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(4));
    ui.book_frame(&mut tree, &mut res, &mut service);
    let c = ui.hud.book.container().expect("container");
    assert_eq!(c.cells().len(), 7);
    assert_eq!(c.tip(0), None, "not in the book, no page item carried");
    let window = c.window;
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::CloseClicked(window), None)
    );
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.hud.book.container().is_none());
}

/// A cipher (book 12) with no page in the book shows page 1, its title and
/// text once `312` sends them, its remove button off, the case asked
/// standing; the remove button rolls the page up and asks the case's turn;
/// the bookmark closes it. **Fails if** a cipher opens no window, shows
/// another page, the remove does not roll, or the bookmark leaves it open.
#[test]
fn a_cipher_shows_page_one_and_its_bookmark_closes() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(12));
    ui.book_item(&ItemMessage::Book(page(12, 1)));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.hud.book.window().is_none());
    let c = ui.hud.book.cipher().expect("cipher");
    assert_eq!(c.page(), 1);
    assert!(!tree.is_enabled(c.remove()));
    assert_eq!(service.wires(), 2, "the page's title and text");
    assert_eq!(ui.hud.book.cipher_ask, Some(None), "the case, standing");
    // The remove button: the page rolls up and the case plays its turn.
    let remove = c.remove();
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(remove), None));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert_eq!(
        ui.hud.book.cipher_ask,
        Some(Some(eden_client::book::CIPHER_TURN_SEQUENCE))
    );
    let _ = tree.advance(0.5);
    ui.book_frame(&mut tree, &mut res, &mut service);
    let c = ui.hud.book.cipher().expect("cipher");
    assert!(c.open_amount(&mut tree) < 1.0, "rolling up");
    let close = c.close;
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(close), None));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.hud.book.cipher().is_none());
    assert_eq!(service.wires(), 0);
    assert!(!ui.book_close_key());
}

/// A right corner turns the contents to page 1 (the window built again,
/// the contents bookmark on, the turn animating); the bookmark turns back.
/// A page not in the book shows no text. **Fails if** a turn leaves the
/// window as it was or opening the book animates a turn.
#[test]
fn a_corner_turns_to_a_page_and_the_bookmark_back() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(20));
    ui.book_item(&ItemMessage::Book(page(20, 1)));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert_eq!(tree.next_tick(), None, "opening is no turn");
    let window = ui.hud.book.window().expect("open").window;
    let on = Notify::Selected {
        id: window,
        index: 1,
    };
    assert!(ui.hud.on_notify(&mut tree, on, None));
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert_eq!(ui.hud.book.page, 1);
    assert_eq!(tree.next_tick(), Some(0.0), "the turn animates");
    let w = ui.hud.book.window().expect("open");
    assert!(tree.is_enabled(w.contents));
    // Page 1 is not in the book: its title only, and the contents turned
    // from (shown beside the sheet) holds page 1's entry title.
    assert_eq!(
        service.wires(),
        2,
        "the open page's title and the turned-from entry's"
    );
    let contents = w.contents;
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(contents), None)
    );
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert_eq!(ui.hud.book.page, 0);
    assert!(!tree.is_enabled(ui.hud.book.window().expect("open").contents));
}

/// A mission book's open page has Enter Mission (no remove: not book 0);
/// its click sends `CtoS 101 {book item}` on the next frame; it follows
/// the map while the book is open. **Fails if** the button or its order
/// goes, or a map change leaves it as it was.
#[test]
fn enter_mission_sends_its_order() {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(20));
    ui.hud.book.page = 1;
    ui.book_frame(&mut tree, &mut res, &mut service);
    let buttons = ui.hud.book.window().expect("open").left_buttons().to_vec();
    assert_eq!(buttons.len(), 1);
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(buttons[0].0), None)
    );
    ui.requests.clear();
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.requests.iter().any(|r| matches!(
        r,
        eden_feeds::world_request::WorldRequest::Item(ItemOrder::Game(
            GameOrder::BookEnterMission { value: 7 }
        ))
    )));
    assert!(tree.is_enabled(buttons[0].0), "in an outpost");
    ui.name_context.map = Some(eden_client::agent_text::filter::MissionMap::Explorable);
    ui.book_frame(&mut tree, &mut res, &mut service);
    let b = ui.hud.book.window().expect("open").left_buttons()[0].0;
    assert!(!tree.is_enabled(b), "off once the map turns explorable");
    ui.name_context.map = Some(eden_client::agent_text::filter::MissionMap::Outpost);
    ui.book_frame(&mut tree, &mut res, &mut service);
    let b = ui.hud.book.window().expect("open").left_buttons()[0].0;
    assert!(tree.is_enabled(b), "on again back in an outpost");
}

/// The open page book's pages changing (a page removed) builds it again on
/// the page shown; a container's cell let go over no bag slot is taken and
/// orders nothing. **Fails if** a removed page stays drawn as in the book,
/// or a drop away from the bags sends `CtoS 103`.
#[test]
fn a_page_removed_rebuilds_and_a_stray_drop_orders_nothing() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.book.message(&open(7), |_| Some(20));
    ui.hud.book.page = 1;
    ui.book_frame(&mut tree, &mut res, &mut service);
    let before = ui.hud.book.window().expect("open").window;
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert_eq!(ui.hud.book.window().expect("open").window, before, "kept");
    // As if built while page 1 was in the book: the item now says not.
    ui.hud.book.built_mask = 1;
    ui.book_frame(&mut tree, &mut res, &mut service);
    let after = ui.hud.book.window().expect("open").window;
    assert_ne!(after, before, "built again");
    assert_eq!((ui.hud.book.page, ui.hud.book.built_mask), (1, 0));

    ui.hud.book.message(&open(7), |_| Some(20));
    ui.hud.book.message(&open(8), |_| Some(4));
    ui.book_frame(&mut tree, &mut res, &mut service);
    let cell = ui.hud.book.container().expect("container").cells()[0];
    assert!(ui.book_drop_notify(&mut tree, Notify::Activated(cell)));
    assert!(!ui.book_drop_notify(&mut tree, Notify::Activated(before)));
    ui.requests.clear();
    ui.book_frame(&mut tree, &mut res, &mut service);
    assert!(ui.requests.is_empty(), "{:?}", ui.requests);
}

/// A renderer lost under an open cipher: its case is asked for again, a turn
/// already asked stays a turn, and a closed cipher asks for nothing.
/// **Fails if** the ask is missing, or replaces the turn.
#[test]
fn a_new_renderer_asks_the_ciphers_case_again() {
    let res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let host = &mut ui.hud.book;
    host.new_renderer();
    assert_eq!(host.cipher_ask, None, "closed");
    host.open_cipher_shot(&mut tree);
    host.cipher_ask = None;
    host.new_renderer();
    assert_eq!(host.cipher_ask, Some(None), "standing");
    host.cipher_ask = Some(Some(7));
    host.new_renderer();
    assert_eq!(host.cipher_ask, Some(Some(7)), "the turn");
}
