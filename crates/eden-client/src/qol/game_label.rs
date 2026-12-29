//! The Game view's full-screen label: the area name when a map loads and the
//! server's banners, and GWToolbox's switch that hides the first
//! (`GameSettings.cpp` 1229, `block_enter_area_message`).
//!
//! | here | what it is |
//! |---|---|
//! | [`LabelSpec`] | a label: text, sub text, the sub text's style, colour, and the delay, the hold, the fade (seconds) |
//! | [`mission_label`] | the area label: none in an explorable map unless the displayed type is 2, 14 or 18 (mask `0x44004`), none for mission `0x286`; the name is the mission's name string, the type's line [`subtitle_id`], style 9, colour 0, delay 3, hold 6, fade 2 |
//! | [`banner`] | `StoC 61`: title, text, style 8 when the text is non-empty and the `int` is not 0 (else 9), the colour, no delay, the duration (−1 → 4), fade 2 |
//! | [`mission_banner`] | `StoC 378`: the mission's text (`431`'s) as the title, no text, green `0xff00ff00` when the byte is non-zero, else red `0xffff0000` |
//! | [`Phase`] | the two lines start clear; at the delay the text fades in over the fade; one second later the sub text; at the hold the whole label fades out and goes. A new label fades every shown one out over 1 s |
//!
//! Layout: the sub text above, the text under it 12 units lower, the pair
//! centred. The text's style is 10.
//!
//! **Not built**: a guild hall's line (displayed type 4: the hall guild's name
//! and tag, string `0x1fe` with `7` …) and a guild capture's line: no subtitle
//! there. Assumed: colour 0 (the area label's) leaves the style's colour;
//! the current map 0 is an outpost.

/// The text's style.
pub const TEXT_STYLE: u32 = 10;
/// The sub text's style with a strong line (`8`), else `9`.
pub const SUB_STYLE_STRONG: u32 = 8;
/// See [`SUB_STYLE_STRONG`].
pub const SUB_STYLE: u32 = 9;
/// Between the sub text and the text, units.
pub const LINE_GAP: f32 = 12.0;
/// The sub text fades in this long after the text.
pub const SUB_TEXT_AFTER: f32 = 1.0;
/// A label a new one replaces fades out over this (a 1 s fade
/// to 0).
pub const REPLACED_FADE: f32 = 1.0;
/// A banner's duration when the message gives none (`<= 0` → 4).
pub const BANNER_HOLD: f32 = 4.0;
/// Every label's fade.
pub const FADE: f32 = 2.0;
/// The mission label's delay and hold.
pub const MISSION_DELAY: f32 = 3.0;
/// See [`MISSION_DELAY`].
pub const MISSION_HOLD: f32 = 6.0;
/// The mission that is never labelled.
pub const NO_LABEL_MISSION: u32 = 0x286;
/// The displayed types an explorable map is labelled for (bits of
/// `0x44004`: 2, 14, 18).
const EXPLORABLE_TYPES: u32 = 0x0004_4004;
/// The mission banner's colours.
pub const BANNER_GREEN: u32 = 0xff00_ff00;
/// See [`BANNER_GREEN`].
pub const BANNER_RED: u32 = 0xffff_0000;

/// A line of the label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelLine {
    /// A client string by id.
    Id(u32),
    /// A coded string from the wire.
    Coded(Vec<u16>),
}

/// What a label shows and for how long.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelSpec {
    /// The text (style [`TEXT_STYLE`]); `None` draws nothing there.
    pub text: Option<LabelLine>,
    /// The sub text, above the text.
    pub sub_text: Option<LabelLine>,
    /// The sub text's style.
    pub sub_style: u32,
    /// The colour as `0xAARRGGBB`; 0 leaves the style's (assumed).
    pub colour: u32,
    /// Before the text fades in, seconds.
    pub delay: f32,
    /// From there to the fade out, seconds.
    pub hold: f32,
    /// Every fade, seconds.
    pub fade: f32,
}

/// The subtitle string for a displayed mission type; `None` for 3, 4
/// (a guild hall, not built), 16, 17 and past 19.
#[must_use]
pub const fn subtitle_id(displayed_type: u32) -> Option<u32> {
    Some(match displayed_type {
        0 => 0x333,
        1 | 12 | 15 => 0x5c82,
        2 | 14 => 0x5c81,
        5 | 6 => 0x7acb,
        7 => 0x332,
        8 => 0x4bd,
        9 => 0x334,
        10 => 0x7df0,
        11 => 0x7aca,
        13 => 0x7df1,
        18 => 0x11677,
        19 => 0x12f25,
        _ => return None,
    })
}

/// The area label for `mission` (`outpost`: the current map is 0),
/// its displayed type and its name's string id; `None` when no label
/// shows.
#[must_use]
pub fn mission_label(
    mission: u32,
    outpost: bool,
    displayed_type: u32,
    name_id: Option<u32>,
) -> Option<LabelSpec> {
    let explorable_type = displayed_type <= 18 && (1 << displayed_type) & EXPLORABLE_TYPES != 0;
    if (!outpost && !explorable_type) || mission == NO_LABEL_MISSION {
        return None;
    }
    Some(LabelSpec {
        text: name_id.map(LabelLine::Id),
        sub_text: subtitle_id(displayed_type).map(LabelLine::Id),
        sub_style: SUB_STYLE,
        colour: 0,
        delay: MISSION_DELAY,
        hold: MISSION_HOLD,
        fade: FADE,
    })
}

/// The banner label of a banner's `(title, text, int, colour)` (an
/// empty line is none).
#[must_use]
pub fn banner(title: &[u16], text: &[u16], flag: u32, colour: u32) -> LabelSpec {
    let line =
        |s: &[u16]| (s.first().is_some_and(|&u| u != 0)).then(|| LabelLine::Coded(s.to_vec()));
    let sub_text = line(text);
    let strong = sub_text.is_some() && flag != 0;
    LabelSpec {
        text: line(title),
        sub_text,
        sub_style: if strong { SUB_STYLE_STRONG } else { SUB_STYLE },
        colour,
        delay: 0.0,
        hold: BANNER_HOLD,
        fade: FADE,
    }
}

/// Cinematic statement 76's banner: the sub style 9 (the `int` is 0), colour
/// `0xffffffff`, held `c / 1000` seconds (`<= 0` → [`BANNER_HOLD`]), no delay,
/// the usual fade.
#[must_use]
pub fn cinematic_banner(title: &[u16], text: &[u16], ms: u16) -> LabelSpec {
    let seconds = f32::from(ms) / MS_PER_SECOND;
    LabelSpec {
        hold: if seconds > 0.0 { seconds } else { BANNER_HOLD },
        ..banner(title, text, 0, CINEMATIC_BANNER_COLOUR)
    }
}

/// Statement 76's colour (`−1`).
pub const CINEMATIC_BANNER_COLOUR: u32 = 0xffff_ffff;
/// `c / 1000.0`.
const MS_PER_SECOND: f32 = 1000.0;

/// The mission banner: the mission's text as the title.
#[must_use]
pub fn mission_banner(text: &[u16], style: u8) -> LabelSpec {
    banner(
        text,
        &[],
        0,
        if style == 0 { BANNER_RED } else { BANNER_GREEN },
    )
}

/// What a label does at time `t` (seconds since it was made), each step
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The text fades in.
    TextIn,
    /// The sub text fades in.
    SubTextIn,
    /// The label fades out and goes.
    Out,
}

impl LabelSpec {
    /// The steps due by `t` that `done` (how many already ran) has not run,
    /// in order.
    #[must_use]
    pub fn due(&self, t: f32, done: usize) -> Vec<Phase> {
        let at = [
            (Phase::TextIn, self.delay),
            (Phase::SubTextIn, self.delay + SUB_TEXT_AFTER),
            (Phase::Out, self.delay + self.hold),
        ];
        at.iter()
            .skip(done)
            .take_while(|&&(_, when)| t >= when)
            .map(|&(p, _)| p)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mission label: an outpost is labelled with its name and type
    /// line; an explorable map only for types 2, 14, 18; mission `0x286`
    /// never; the timings 3 / 6 / 2. Fails when the mask or the `0x286` test is
    /// dropped.
    #[test]
    fn the_map_label_is_the_clients() {
        let l = mission_label(449, true, 0, Some(0x1234)).expect("an outpost");
        assert_eq!(l.text, Some(LabelLine::Id(0x1234)));
        assert_eq!(l.sub_text, Some(LabelLine::Id(0x333)));
        assert_eq!((l.delay, l.hold, l.fade, l.sub_style), (3.0, 6.0, 2.0, 9));
        assert!(mission_label(100, false, 0, Some(1)).is_none());
        let x = mission_label(100, false, 2, Some(1)).expect("type 2");
        assert_eq!(x.sub_text, Some(LabelLine::Id(0x5c81)));
        assert!(mission_label(100, false, 18, Some(1)).is_some());
        assert!(mission_label(100, false, 19, Some(1)).is_none());
        assert!(mission_label(NO_LABEL_MISSION, true, 0, Some(1)).is_none());
        assert_eq!(subtitle_id(4), None);
        assert_eq!(subtitle_id(19), Some(0x12f25));
    }

    /// The banner label: style 8 only with a text and a non-zero `int`;
    /// the duration 4; `378`'s colour by its byte. The steps: the text at
    /// the delay, the sub text a second later, out at the hold. Fails when the
    /// sub text comes at the delay.
    #[test]
    fn banners_and_steps_follow_the_label() {
        let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let b = banner(&u("A"), &u("B"), 1, 0xff12_3456);
        assert_eq!((b.sub_style, b.hold, b.delay), (8, 4.0, 0.0));
        assert_eq!(banner(&u("A"), &u("B"), 0, 0).sub_style, 9);
        assert_eq!(banner(&u("A"), &[], 1, 0).sub_text, None);
        assert_eq!(mission_banner(&u("X"), 1).colour, BANNER_GREEN);
        assert_eq!(mission_banner(&u("X"), 0).colour, BANNER_RED);
        let m = mission_label(449, true, 0, None).expect("label");
        assert_eq!(m.due(2.9, 0), []);
        assert_eq!(m.due(3.0, 0), [Phase::TextIn]);
        assert_eq!(m.due(4.5, 1), [Phase::SubTextIn]);
        assert_eq!(
            m.due(20.0, 0),
            [Phase::TextIn, Phase::SubTextIn, Phase::Out]
        );
        assert_eq!(m.due(20.0, 3), []);
    }

    /// Statement 76's banner. Its sub style is 9 (the `int` is 0), it is white,
    /// and it is held `c / 1000` s, with 0 meaning 4 s. Fails when it is held
    /// `c` seconds.
    #[test]
    fn a_cinematic_banner_holds_its_milliseconds() {
        let b = cinematic_banner(&[0x108, 0x107, 0x41, 1], &[0x108, 0x107, 0x42, 1], 2500);
        assert_eq!(b.sub_style, SUB_STYLE);
        assert_eq!(b.colour, CINEMATIC_BANNER_COLOUR);
        assert!((b.hold - 2.5).abs() < 1e-6);
        assert_eq!(b.delay, 0.0);
        assert_eq!(cinematic_banner(&[0x41], &[], 0).hold, BANNER_HOLD);
        assert_eq!(
            cinematic_banner(&[], &[], 0).text,
            None,
            "an empty title is none"
        );
    }
}
