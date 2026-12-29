//! The shorthand rewrites and the send packing.

use super::*;

/// A non-armour type (a sword).
const SWORD: u8 = 27;

/// "Requires 9 Divine Favor" (`attr`, `0x109` = 9) shortens to `q9`;
/// "vs. Earth damage" to its element; "Damage" to "Dmg". Fails when the q9 step
/// is removed (the requirement stays as it was).
#[test]
fn the_requirement_and_the_element_shorten() {
    let attr = 0x8888;
    let requires = [
        0x777, 0x10a, 0xaa8, 0x10a, 0xaa9, 0x10a, attr, 0x1, 0x101, 0x109, 0x1, 0x1,
    ];
    let out = shorthand(&requires, &[], SWORD, false);
    let mut want = vec![0x108, 0x107];
    want.extend(", q9 ".encode_utf16());
    want.extend([0x1, 0x2, attr]);
    assert_eq!(out, want);

    let earth = 0x9999;
    assert_eq!(
        shorthand(&[0xaac, 0x10a, earth, 0x1], &[], SWORD, false),
        vec![earth]
    );
    assert_eq!(
        shorthand(&[0xa4c], &[], SWORD, false),
        vec![0xa4e],
        "Damage > Dmg"
    );
    assert!(
        shorthand(&[], &[], SWORD, false).is_empty(),
        "expected none"
    );
}

/// The optional `(\x102.)?` of "Value: 122 gold": both forms are removed.
#[test]
fn the_value_line_goes_with_or_without_its_high_part() {
    let head = [
        0x2, 0x102, 0x2, 0xa3e, 0x10a, 0xa8a, 0x10a, 0xa59, 0x1, 0x10b, 0x5, 0x101, 0x6,
    ];
    let mut short = head.to_vec();
    short.extend([0x1, 0x1]);
    let mut long = head.to_vec();
    long.extend([0x102, 0x7, 0x1, 0x1]);
    for value in [short, long] {
        let mut s = vec![0x4444];
        s.extend(&value);
        assert_eq!(shorthand(&s, &[], SWORD, false), vec![0x4444], "{value:x?}");
    }
}

/// The ping message: complete name, separator, shorthand; a part missing is
/// skipped; neither gives none.
#[test]
fn the_message_is_name_then_description() {
    let name = [0x1234, 0x1];
    let msg = ping_message(PART_BOTH, Some(&name), None, Some(&[0xa4c]), SWORD, false)
        .expect("a message");
    assert_eq!(msg, vec![0x1234, 0x1, 0x2, 0x102, 0x2, 0xa4e]);
    assert_eq!(
        ping_message(PART_BOTH, None, Some(&name), None, SWORD, false),
        Some(name.to_vec())
    );
    assert_eq!(
        ping_message(PART_BOTH, None, None, None, SWORD, false),
        None
    );
}

/// `SanitiseForSend` + `Send`: tags dropped, lines joined by ", ", a line
/// that would pass 117 units flushes the buffer, empty lines dropped.
#[test]
fn the_lines_pack_into_sends_of_at_most_120() {
    let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(
        send_chunks("<c=@ItemRare>Sword</c>\nDmg 15-22\n\n"),
        vec![units("Sword, Dmg 15-22")]
    );
    assert_eq!(
        send_chunks("a < b"),
        vec![units("a < b")],
        "an unclosed < stays"
    );
    let long = "x".repeat(100);
    let chunks = send_chunks(&format!("{long}\n{}", "y".repeat(30)));
    assert_eq!(chunks.len(), 2);
    assert!(chunks.iter().all(|c| c.len() <= SEND_BUFFER));
}
