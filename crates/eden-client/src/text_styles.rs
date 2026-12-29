//! The UI's text styles: each style's font face, effect bits and colour, by
//! style id.

use std::cell::Cell;
use std::sync::OnceLock;

/// One text style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextStyle {
    /// The font face index.
    pub face: u32,
    /// Effect bits (`eden_ui::game::text::effect`).
    pub effects: u32,
    /// Straight RGBA; alpha is always `0xff`.
    pub colour: [u8; 4],
}

/// The style a text takes over an empty style table (a test's): Eden's own,
/// face 0, no effects, light grey.
pub const FALLBACK_STYLE: TextStyle = TextStyle {
    face: 0,
    effects: 0,
    colour: [0xe0, 0xe0, 0xe0, 0xff],
};

const fn style(face: u32, effects: u32, [r, g, b]: [u8; 3]) -> TextStyle {
    TextStyle {
        face,
        effects,
        colour: [r, g, b, 0xff],
    }
}

/// The client's text styles, by id.
const TABLE: [TextStyle; 15] = [
    style(0, 0, [0xf0, 0xf0, 0xf0]),
    style(1, 0, [0xff, 0xff, 0xff]),
    style(0, 0, [0xb4, 0xb4, 0xb4]),
    style(0, 0x42, [0xff, 0xea, 0xb8]),
    style(0, 0x42, [0xa0, 0xa0, 0xa0]),
    style(0, 0x42, [0xff, 0xf5, 0xdf]),
    style(2, 0x40, [0xff, 0xf1, 0xd7]),
    style(3, 0x40, [0xff, 0xf5, 0xdf]),
    style(4, 0x40, [0xff, 0xea, 0xb8]),
    style(6, 0x10, [0xeb, 0xd7, 0xa0]),
    style(7, 0x10, [0xff, 0xeb, 0xb4]),
    style(5, 0x40, [0xf0, 0xf0, 0xf0]),
    style(0, 0, [0x0f, 0x0f, 0x0f]),
    style(3, 0, [0x00, 0x0a, 0x20]),
    style(4, 0, [0x00, 0x15, 0x47]),
];

thread_local! {
    /// A test's made-up styles ([`use_test_text_styles`]), this thread only.
    static TEST_TABLE: Cell<Option<&'static [TextStyle]>> = const { Cell::new(None) };
}

/// The text styles by id: this thread's test styles, else the client's.
#[must_use]
pub fn text_styles() -> &'static [TextStyle] {
    TEST_TABLE.get().unwrap_or(&TABLE)
}

/// Makes made-up styles this thread's: for tests (here and in other crates),
/// which read no exe. Not the client's rows: 15 styles over invented faces
/// (style 0 in face 0, style 8 in face 5), style 3 bold, style 6 with a soft
/// shadow, colours invented.
#[doc(hidden)]
pub fn use_test_text_styles() {
    /// The made-up colour of style `i`.
    const fn colour(i: u8) -> [u8; 4] {
        [
            0x80u8.saturating_add(i.saturating_mul(8)),
            0x70u8.saturating_add(i.saturating_mul(4)),
            0x60u8.saturating_add(i),
            0xff,
        ]
    }
    /// The made-up face of each style.
    const FACES: [u32; 15] = [0, 2, 1, 1, 2, 0, 3, 3, 5, 7, 6, 4, 2, 1, 5];
    static MADE_UP: OnceLock<Vec<TextStyle>> = OnceLock::new();
    let made_up = MADE_UP.get_or_init(|| {
        (0u8..15)
            .zip(FACES)
            .map(|(i, face)| TextStyle {
                face,
                effects: match i {
                    3 => 0x01,
                    6 => 0x40,
                    _ => 0,
                },
                colour: colour(i),
            })
            .collect()
    });
    TEST_TABLE.set(Some(made_up.as_slice()));
}

#[cfg(test)]
mod tests {
    use super::text_styles;

    /// Without test styles the client's 15 stand, every one opaque: style 1
    /// is face 1 in white, styles 3..=5 share face 0 and their effects, and
    /// every face 0..=7 is some style's.
    #[test]
    fn the_client_styles_stand_without_test_styles() {
        let styles = text_styles();
        assert_eq!(styles.len(), 15);
        assert!(styles.iter().all(|s| s.colour[3] == 0xff));
        let face_colour = styles.get(1).map(|s| (s.face, s.colour));
        assert_eq!(face_colour, Some((1, [0xff; 4])));
        let three_to_five = styles.get(3..=5).unwrap_or(&[]);
        assert_eq!(three_to_five.len(), 3);
        assert!(
            three_to_five
                .iter()
                .all(|s| (s.face, s.effects) == (0, 0x42))
        );
        for face in 0..=7 {
            assert!(styles.iter().any(|s| s.face == face), "{face}");
        }
    }
}
