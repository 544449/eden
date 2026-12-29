use super::*;

/// An item code `(opcode, value)`.
const fn code(opcode: u32, value: u32) -> u32 {
    opcode << 20 | value
}

/// The item values name the book; a row-less book is none. **Fails if** the
/// code or the table moves.
#[test]
fn the_item_values_name_the_book() {
    assert_eq!(book_of(&[code(BOOK_OPCODE, 20)]), Some(20));
    assert_eq!(book_of(&[]), None);
    assert_eq!(book_of(&[code(BOOK_OPCODE, 5)]), None);
    assert_eq!(book_of(&[code(BOOK_OPCODE, 40)]), None);
    let d = def(20).expect("a book");
    assert_eq!(d.kind, Kind::Book);
    assert_eq!(
        (d.subtitle, d.image, d.pages),
        (Some(0x12ce7), Some(0x52ec3), 6)
    );
    let d = def(7).expect("a book");
    assert_eq!((d.subtitle, d.image), (None, None));
    assert_eq!(def(12).map(|d| d.kind), Some(Kind::Cipher));
}

/// The contents' two pages: nine on the left, nine on the right.
#[test]
fn the_contents_split_at_ten_and_nineteen() {
    assert_eq!(toc_range(Side::Left, 6), 1..7);
    assert_eq!(toc_range(Side::Right, 6), 7..7);
    assert_eq!(toc_range(Side::Left, 18), 1..10);
    assert_eq!(toc_range(Side::Right, 18), 10..19);
    assert_eq!(toc_range(Side::Right, 40), 10..19);
}

/// A page's title and whether it is in the book.
#[test]
fn a_page_missing_from_the_book_shows_its_second_text() {
    let t = PageTexts([vec![1], vec![2], vec![], vec![]]);
    assert_eq!(t.title(true), [1]);
    assert_eq!(t.title(false), [2]);
    let t = PageTexts([vec![1], vec![], vec![], vec![]]);
    assert_eq!(t.title(false), [1]);
    let mask = pages_owned(&[code(PAGES_OPCODE, 0b101)]);
    assert!(page_owned(mask, 0) && page_owned(mask, 1) && page_owned(mask, 3));
    assert!(!page_owned(mask, 2) && !page_owned(mask, 40));
}

/// The same item again closes the book.
#[test]
fn the_same_item_again_closes_the_book() {
    let mut o = OpenBook::default();
    assert_eq!(o.open(9, 20), Opened::Open(9, 20));
    assert_eq!(o.open(10, 21), Opened::Open(10, 21));
    assert_eq!(o.open(10, 21), Opened::Closed);
    assert_eq!(o.get(), None);
}

/// A page's picture runs two files apart from its book's first, within the
/// book; book 0's pages are items, its add button follows the carried item.
/// **Fails if** the page table or the add rule moves.
#[test]
fn page_pictures_and_add_buttons_follow_the_page_table() {
    assert_eq!(page_image(20, 1), Some(0x525f3));
    assert_eq!(page_image(20, 6), Some(0x525f3 + 10));
    assert_eq!(page_image(20, 7), None);
    assert_eq!(page_image(0, 1), None);
    assert_eq!(page_model(0, 2), Some(27));
    assert_eq!(page_model(20, 1), None);
    assert_eq!(add_page(0, 1, 0b1, |_| None), AddPage::Owned);
    assert_eq!(
        add_page(0, 2, 0b1, |m| (m == 27).then_some(9)),
        AddPage::Addable(9)
    );
    assert_eq!(add_page(0, 3, 0b1, |_| None), AddPage::Hidden);
    assert_eq!(add_page(20, 1, 0, |_| Some(9)), AddPage::Hidden);
    assert_eq!(
        add_page_order(5, 9, 2),
        Some(crate::game_order::GameOrder::BookPageAdd {
            values: [5, 9],
            page: 1
        })
    );
    assert_eq!(add_page_order(5, 9, 0), None);
}

/// A turn goes one page on or back, the contents being page 0, never past
/// the last page.
#[test]
fn a_turn_stays_inside_the_book() {
    assert_eq!(turn(0, 6, true), Some(1));
    assert_eq!(turn(6, 6, true), None);
    assert_eq!(turn(1, 6, false), Some(0));
    assert_eq!(turn(0, 6, false), None);
}

/// The open page's two left buttons: remove on book 0's pages (`CtoS 103`
/// with `-1, -1` as a u16 and a u8; a container page dragged out names its
/// bag and slot instead), Enter Mission on books 20 to 24 (`CtoS 101`).
/// **Fails if** the flags or the orders move.
#[test]
fn the_left_page_buttons_follow_the_flags_and_send_their_orders() {
    assert!(page_removable(0, 1) && page_removable(0, 4));
    assert!(!page_removable(0, 5) && !page_removable(0, 0) && !page_removable(7, 1));
    assert!(enters_mission(20) && enters_mission(24));
    assert!(!enters_mission(0) && !enters_mission(7) && !enters_mission(25));
    assert_eq!(
        remove_page_order(9, 3),
        Some(crate::game_order::GameOrder::BookPageRemove {
            a: 9,
            b: 2,
            c: u16::MAX,
            d: u8::MAX,
        })
    );
    assert_eq!(remove_page_order(9, 0), None);
    assert_eq!(
        drag_out_order(9, 4, 7, 12),
        Some(crate::game_order::GameOrder::BookPageRemove {
            a: 9,
            b: 3,
            c: 7,
            d: 12,
        })
    );
    assert_eq!(drag_out_order(9, 0, 7, 12), None);
    assert_eq!(
        enter_mission_order(9),
        crate::game_order::GameOrder::BookEnterMission { value: 9 }
    );
}

/// A container page's picture is its item's model file, one per page; book
/// 2's pages draw none. **Fails if** a page runs past its book's count.
#[test]
fn a_container_page_draws_its_item_model() {
    assert_eq!(container_picture(4, 1), Some(0x44ca0));
    assert_eq!(container_picture(4, 7), Some(0x252bd));
    assert_eq!(container_picture(6, 6), Some(0x2ade3));
    assert_eq!(container_picture(2, 1), None);
    assert_eq!(container_picture(4, 0), None);
    for b in [2, 4, 6] {
        let d = def(b).expect("book");
        assert_eq!(d.kind, Kind::Container);
        assert_eq!(container_picture(b, d.pages + 1), None);
        assert!(container_model(b, d.pages).is_some());
        assert_eq!(container_model(b, d.pages + 1), None);
    }
    assert_eq!(container_model(4, 1), Some(0x15d1));
    assert_eq!(container_model(6, 6), Some(0x4afa));
}
