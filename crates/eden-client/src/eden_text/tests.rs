use super::{EdenText, slot, table, template};
use crate::ui_strings::Language;

/// Every language slot with a table.
const SLOTS: [u8; 12] = [
    slot::ENGLISH,
    slot::KOREAN,
    slot::FRENCH,
    slot::GERMAN,
    slot::ITALIAN,
    slot::SPANISH,
    slot::TRADITIONAL_CHINESE,
    slot::SIMPLIFIED_CHINESE,
    slot::JAPANESE,
    slot::POLISH,
    slot::RUSSIAN,
    slot::BORKISH,
];

/// English is required, every other language optional (a
/// missing line falls back to English). Prints, per language, the ids with
/// no line, for translating in batches:
/// `cargo test -p eden-client --lib missing_translations -- --nocapture`.
/// Fails on an id with no English.
#[test]
fn missing_translations() {
    for slot in SLOTS {
        let t = table(Language(slot)).unwrap_or_else(|| panic!("slot {slot} has no table"));
        let missing: Vec<EdenText> = EdenText::ALL
            .iter()
            .copied()
            .filter(|text| t.get(text.index()).is_none_or(|s| s.is_empty()))
            .collect();
        if slot == slot::ENGLISH {
            assert!(missing.is_empty(), "no English: {missing:?}");
        } else if !missing.is_empty() {
            println!("slot {slot}: {} missing: {missing:?}", missing.len());
        }
    }
}

/// The placeholders (`%num1%`, `%num2%`, `%str1%`, ...) in `text`, sorted.
fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        let tail = &rest[at..];
        let body = &tail[1..];
        let digits = body
            .strip_prefix("num")
            .or_else(|| body.strip_prefix("str"))
            .map_or(0, |d| d.bytes().take_while(u8::is_ascii_digit).count());
        let end = digits.saturating_add(4);
        if digits > 0 && tail.as_bytes().get(end) == Some(&b'%') {
            found.push(&tail[..=end]);
            rest = &tail[end.saturating_add(1)..];
        } else {
            rest = body;
        }
    }
    found.sort_unstable();
    found
}

/// Every language's line carries exactly the placeholders of its English
/// line (`%num1%`, `%num2%`, `%str1%`, ... as a set with repeats); a
/// language with no line falls back to English and is not checked.
/// **Fails if** a translation drops, adds or renames a placeholder.
#[test]
fn every_language_line_has_the_english_placeholders() {
    let english = table(Language(slot::ENGLISH)).expect("English");
    let mut wrong = Vec::new();
    for slot in SLOTS {
        let t = table(Language(slot)).expect("a table");
        for &text in EdenText::ALL {
            let at = text.index();
            let Some(mine) = t.get(at).filter(|s| !s.is_empty()) else {
                continue;
            };
            let theirs = english.get(at).map_or_else(Vec::new, |s| placeholders(s));
            if placeholders(mine) != theirs {
                wrong.push(format!("{text:?} in slot {slot}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "placeholders differ from English: {wrong:?}"
    );
}

/// A mapped row is a plain label (no
/// placeholder in any language, so the client's string can stand for it) and
/// keeps its reviewed id. Fails on a mapped row with `%num1%`.
#[test]
fn client_mapped_rows_are_plain_labels() {
    assert_eq!(EdenText::MaterialsBuy.client_id(), Some(964));
    assert_eq!(EdenText::CompletionHard.client_id(), Some(58699));
    assert_eq!(EdenText::AccountInvBagBackpack.client_id(), None);
    let mapped: Vec<EdenText> = EdenText::ALL
        .iter()
        .copied()
        .filter(|t| t.client_id().is_some())
        .collect();
    assert!(mapped.len() >= 30, "the reviewed shortlist");
    for t in mapped {
        for lang in 0..=17_u8 {
            let text = template(t, Language(lang));
            assert!(
                !text.contains('%') && !text.contains("{}"),
                "{t:?} in {lang}"
            );
        }
    }
}

/// **The item menu's market rows are translated**: every language with a
/// table has its own line for "Sell Item on GWMarket" and "Search on GWMarket",
/// not the English fallback. Fails on a language's line missing (it falls back
/// to English).
#[test]
fn the_item_menu_market_rows_are_not_english_in_any_other_language() {
    for text in [
        EdenText::ItemMenuSellOnMarket,
        EdenText::ItemMenuSearchOnMarket,
    ] {
        let english = template(text, Language(slot::ENGLISH));
        for slot in SLOTS.into_iter().filter(|&s| s != slot::ENGLISH) {
            let shown = template(text, Language(slot));
            assert_ne!(shown, english, "{text:?} is English in slot {slot}");
        }
    }
    assert_eq!(
        template(EdenText::ItemMenuSellOnMarket, Language(slot::GERMAN)),
        "Gegenstand auf GWMarket verkaufen"
    );
}

/// The Options' language list names each language in itself, whatever the
/// language shown. Fails on a translated name.
#[test]
fn a_language_s_own_name_is_the_same_in_every_language() {
    let names: Vec<EdenText> = EdenText::ALL
        .iter()
        .copied()
        .filter(|t| format!("{t:?}").starts_with("LanguageName"))
        .collect();
    assert_eq!(names.len(), SLOTS.len());
    for name in names {
        let own = template(name, Language(slot::ENGLISH));
        for slot in SLOTS {
            assert_eq!(template(name, Language(slot)), own, "{name:?} in {slot}");
        }
    }
}
