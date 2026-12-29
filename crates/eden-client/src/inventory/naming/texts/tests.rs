use super::*;

/// Lookups index the tables; past the end and the "no string" id miss.
#[test]
fn lookups_miss_past_the_end_and_on_no_string() {
    let t = ItemTexts::from_words(vec![NO_STRING, 0x1234], vec![0xd748], Some(NO_STRING));
    assert_eq!(t.attribute_text(0), None, "the no-string id");
    assert_eq!(t.attribute_text(1), Some(0x1234));
    assert_eq!(t.attribute_text(2), None);
    assert_eq!(t.description_text(0), Some(0xd748));
    assert_eq!(t.description_text(u32::MAX), None);
}

/// The client's tables: 559 attribute and 373 description texts; the
/// "no string" rows miss and the rest answer.
#[test]
fn the_client_tables_answer_by_index() {
    let t = ItemTexts::client();
    assert_eq!(t.lens(), (559, 373));
    assert_eq!(t.attribute_text(0), None);
    assert_eq!(t.attribute_text(128), None);
    assert_eq!(t.attribute_text(129), Some(0x7d4));
    assert_eq!(t.attribute_text(558), None);
    assert_eq!(t.attribute_text(559), None, "past the table");
    assert_eq!(t.description_text(0), Some(0xd748));
    assert_eq!(t.description_text(365), None);
    assert_eq!(t.description_text(372), Some(0x0001_3b94));
    assert_eq!(t.description_text(373), None, "past the table");
    // Every word is a string id or the no-string marker, never zero.
    assert!(ATTRIBUTES.iter().chain(&DESCRIPTIONS).all(|&w| w != 0));
}
