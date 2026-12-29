//! The mission HUD windows: the
//! Mission Goals blurbs (`Blurb`), the `MissionStatus` window (party countdown,
//! game clock, score boxes) and the `MissionProgress` bars. Pure projections of
//! `eden_client::mission_hud`'s state: each window is one [`HudPanel`] listing
//! rows the host builds.
//!
//! | Here | Window |
//! |---|---|
//! | [`BLURB_RECT`] | `Blurb`, `262,110 500x100` top; width capped at 500 |
//! | [`STATUS_RECT`] | `MissionStatus`, `279,150 466x208` top; parts stacked with 10-unit gaps |
//! | [`PROGRESS_RECT`] | `MissionProgress`, `8,124 218x100` top-left; bars at least 150 long, 16 thick |
//!
//! A score box ([`ScoreView`]) draws the 52×52 icon from 332780 (cell = the
//! icon id, 9 to a row; `0x12` none), the label and clock in text style 8, the
//! value in style 10 when flags `0x01` (else 0), and the highlight overlay (the
//! tooltip panel) with flags `0x04`. A progress bar is at least 150 long and 16
//! thick, its fill in the server's first colour under the progress frame art
//! (205424).
//!
//! The Mission Goals entries ([`Row::Blurb`]): a heading in style 8 cream, an
//! entry in style 7 after the open bullet, the block as wide as its widest entry
//! (at most 500) and centred, entries stacked from the top with no gap or inset;
//! an entry's colour is its style's. Assumed: the bullet's border adds 2 to its
//! width; an entry's lines start at the left.
//!
//! Eden's divergences: the value flash, the client's own progress skin and
//! colours, the bars' fades (in 0.2 s, out 0.4 s) and the urgent-at-30 s styling
//! (the "Enter" button flashes) are not drawn; the windows are not movable. The
//! progress window (`HudPanel::draw_progress`): no inset, each bar's name one
//! bordered line over the bar, bars 3 apart. The status window
//! (`HudPanel::draw_status`): clock panels ([`Row::Clock`], label and digits in
//! style 8, outline, the style's colour) and the score boxes at their slots
//! ([`ScoreView::pos`]). A clock's buttons ([`ClockButton`]) are frames of
//! their own under its digits ([`PanelWindow::layout`]).

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::measure::{Measure, string_size};
use super::strings::{Shown, TextSlot, shown};
use super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::widgets::button::{self, Button, ButtonSkin};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, UiScale, Unit,
};

/// Forms file 96337 `[GmView]` `Blurb = 262, 110, 500, 100, t, 200, 50`, at
/// 1024 × 768 (centred across).
pub const BLURB_RECT: Rect = Rect::new(262.0, 110.0, 500.0, 100.0);
/// `[GmView]` `MissionStatus = 279, 150, 466, 208, t` (centred across).
pub const STATUS_RECT: Rect = Rect::new(279.0, 150.0, 466.0, 208.0);
/// `[GmView]` `MissionProgress = 8, 124, 218, 100, lt, 100, 50` (top-left).
pub const PROGRESS_RECT: Rect = Rect::new(8.0, 124.0, 218.0, 100.0);
/// A progress bar's thickness.
pub const BAR_H: Unit = 16.0;
/// The gap between rows (10 under each clock).
pub const GAP: Unit = 10.0;
/// A progress bar's least length.
pub const BAR_MIN_W: Unit = 150.0;
/// The tooltip panel's dark frame (template file 143005), the score box's
/// highlight overlay.
const PANEL_ART: u32 = 143_005;

/// One row of a panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A client or wire string, centred.
    Text {
        /// The string.
        key: StringKey,
        /// `0xAARRGGBB`.
        colour: u32,
    },
    /// Literal digits (a clock), centred.
    Literal {
        /// The text.
        text: String,
        /// `0xAARRGGBB`.
        colour: u32,
    },
    /// A progress bar.
    Bar {
        /// `0..=1`.
        fraction: f32,
        /// `0xAARRGGBB`.
        colour: u32,
    },
    /// A score box: the icon, the value, the label, the clock and the highlight
    /// overlay.
    Score(ScoreView),
    /// A `MissionStatus` clock panel.
    Clock(ClockView),
    /// A Mission Goals entry: the blurb's text, several lines; with flags bit 1
    /// (`heading`) in text style 8 and `0xffffeab8`, else in style 7 after a
    /// bullet (image 1, the open one).
    Blurb {
        /// The text.
        key: StringKey,
        /// Flags bit `0x1`.
        heading: bool,
    },
}

/// A clock panel as the `MissionStatus` window draws it: the label over the
/// digits, both in text style 8 with an outline, in the style's colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockView {
    /// Which clock: [`CLOCK_REDIRECT`], [`CLOCK_PARTY_WAIT`] or
    /// [`CLOCK_GAME`].
    pub child: u8,
    /// The label, if the clock has one.
    pub label: Option<StringKey>,
    /// The digits, if the clock shows a time.
    pub digits: Option<String>,
    /// In the tooltip panel's frame: a party clock always, a game clock with
    /// its highlight flag.
    pub framed: bool,
    /// Its buttons, from the top.
    pub buttons: Vec<ClockButton>,
}

/// A button under a clock's digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockButton {
    /// What it does.
    pub press: ClockPress,
    /// It takes clicks.
    pub enabled: bool,
}

/// What a clock's button does, in the order they stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockPress {
    /// The tournament's window.
    Information,
    /// Into the tournament's match.
    Enter,
    /// The party no longer waits.
    Cancel,
}

impl ClockPress {
    /// The button's client string.
    #[must_use]
    pub const fn label(self) -> u32 {
        match self {
            Self::Information => 0xf6a3,
            Self::Enter => 0x4ba,
            Self::Cancel => 0x18,
        }
    }
}

/// The redirect / countdown clock.
pub const CLOCK_REDIRECT: u8 = 1;
/// The party-wait clock.
pub const CLOCK_PARTY_WAIT: u8 = 2;
/// The game clock.
pub const CLOCK_GAME: u8 = 3;

/// A score box as the panel draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreView {
    /// Its score position: the box's slot.
    pub pos: u8,
    /// The icon's cell in 332780 (`0x12`: none).
    pub icon: u8,
    /// The icon's colour id tint.
    pub icon_colour: u8,
    /// The label and its `0xAARRGGBB` (none: no label).
    pub label: Option<(StringKey, u32)>,
    /// The value and its colour (none: no value).
    pub value: Option<(StringKey, u32)>,
    /// Flags bit `0x01`: the value in text style 10.
    pub large: bool,
    /// Flags bit `0x04`: the highlight overlay.
    pub highlight: bool,
    /// The clock's text (flags bit `0x02`), elapsed time in the short format.
    pub clock: Option<String>,
}

/// The score icons: `.dat` 332780, 18 cells of 52×52 in a 512×128 sheet,
/// 9 to a row.
pub const SCORE_ICONS: u32 = 332_780;
/// A score icon's side.
pub const SCORE_ICON: Unit = 52.0;
/// The cells in a row (512 / 52).
const SCORE_ICONS_PER_ROW: u8 = 9;
/// No icon.
pub const SCORE_NO_ICON: u8 = 0x12;
/// The label's and the clock's text style.
const SCORE_TEXT_STYLE: u32 = 8;
/// The value's large style (flags `0x01`).
const SCORE_LARGE_STYLE: u32 = 10;
/// The value's plain style (`0`).
const SCORE_VALUE_STYLE: u32 = 0;
/// The gap under the label.
const SCORE_LABEL_GAP: Unit = 4.0;

/// The row's text slots, kept across syncs while its keys hold.
#[derive(Debug)]
struct Line {
    row: Row,
    slots: Vec<TextSlot>,
}

impl Row {
    /// The row's string keys, in slot order.
    fn keys(&self) -> Vec<StringKey> {
        match self {
            Self::Text { key, .. } | Self::Blurb { key, .. } => vec![*key],
            Self::Score(s) => s.label.iter().chain(&s.value).map(|&(k, _)| k).collect(),
            Self::Clock(c) => c.label.iter().copied().collect(),
            Self::Literal { .. } | Self::Bar { .. } => Vec::new(),
        }
    }
}

/// A panel of rows, at an opacity, with no background: the client's `Blurb`
/// and `MissionStatus` windows have no backdrop.
#[derive(Debug, Default)]
pub struct HudPanel {
    lines: Vec<Line>,
    alpha: f32,
}

/// `0xAARRGGBB` → RGBA bytes, the alpha scaled by `alpha`.
fn rgba(argb: u32, alpha: f32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let a = (f32::from(a) * alpha.clamp(0.0, 1.0)).round() as u8;
    [r, g, b, a]
}

impl HudPanel {
    #[allow(clippy::too_many_arguments, reason = "one text request's fields")]
    fn text(
        rich: &RichText,
        slots: &[SlotValue<'_>],
        generation: u32,
        at: Rect,
        colour: [u8; 4],
        style: u32,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let req = TextRequest {
            text: rich,
            rect: at,
            style,
            extra_effects: effect::SHADOW,
            colour: Some(colour),
            flags: LayoutFlags(
                LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
            ),
            hovered_anchor: None,
            slots,
            frame: view.id,
            generation,
        };
        let _ = text::frame_text(out, res, &req, view);
    }

    /// One score box in `at`: the label docked at the top (native height), 4,
    /// then the value (else the clock) and the 52² icon side by side, value
    /// first, the pair centred; without an icon the value alone, centred; the
    /// highlight overlay over the value's rect (assumed). Returns the box's
    /// height. The icon is recoloured by its colour id (a colour shift of the
    /// cell's texture); the label is centred (assumed).
    fn score(
        &self,
        s: &ScoreView,
        slots: &[TextSlot],
        at: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) -> Unit {
        let mut y = at.y;
        let mut slot = slots.iter();
        let label_h = super::screens::char_select::text_height(SCORE_TEXT_STYLE, view.scale);
        if let Some((_, colour)) = s.label {
            let c = rgba(colour, self.alpha);
            if let Some((t, g)) = slot.next().and_then(|sl| shown(sl, res.strings())) {
                let r = Rect::new(at.x, y, at.w, label_h);
                let slots = t.slots();
                Self::text(t.rich(), &slots, g, r, c, SCORE_TEXT_STYLE, view, out, res);
            }
            y += label_h + SCORE_LABEL_GAP;
        }
        // The second line: the value, else the clock. A value's wire runs
        // (a score's number) fill its slots.
        let value = s
            .value
            .and_then(|_| slot.next().and_then(|sl| shown(sl, res.strings())));
        let value_slots = value.as_ref().map_or_default(|(t, _)| t.slots());
        let clock = s.clock.as_deref().map(RichText::from_text);
        #[allow(
            clippy::type_complexity,
            reason = "one local: the second line's text, slots, style, colour, flags"
        )]
        let second: Option<(&RichText, &[SlotValue<'_>], u32, [u8; 4], u32)> =
            match (&s.value, &value, &clock) {
                (Some((_, colour)), Some((t, g)), _) => {
                    let style = if s.large {
                        SCORE_LARGE_STYLE
                    } else {
                        SCORE_VALUE_STYLE
                    };
                    Some((t.rich(), &value_slots, *g, rgba(*colour, self.alpha), style))
                }
                (None, _, Some(rich)) => Some((
                    rich,
                    &[],
                    0,
                    rgba(0xffff_ffff, self.alpha),
                    SCORE_TEXT_STYLE,
                )),
                _ => None,
            };
        let icon = s.icon < SCORE_NO_ICON;
        let icon_w = if icon { SCORE_ICON } else { 0.0 };
        let measured = second.map(|(rich, slots, g, colour, style)| {
            let req = TextRequest {
                text: rich,
                rect: Rect::new(0.0, 0.0, (at.w - icon_w).max(0.0), 0.0),
                style,
                extra_effects: effect::SHADOW,
                colour: Some(colour),
                flags: LayoutFlags(LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots,
                frame: view.id,
                generation: g,
            };
            text::measure(res, &req, view.scale)
        });
        let [vw, vh] = measured.unwrap_or([0.0, 0.0]);
        let left = at.x + ((at.w - vw - icon_w) * 0.5).trunc();
        let value_rect = Rect::new(left, y, vw, vh);
        if s.highlight && second.is_some() {
            let tint = rgba(0xffff_ffff, self.alpha);
            super::skin::nine_slice(
                out,
                res,
                PANEL_ART,
                value_rect,
                view.scale,
                tint,
                Blend::Alpha,
            );
        }
        if let Some((rich, slots, g, colour, style)) = second {
            Self::text(rich, slots, g, value_rect, colour, style, view, out, res);
        }
        if icon
            && let Some((tex, size)) =
                res.image_colour_shifted(SCORE_ICONS, u32::from(s.icon_colour))
        {
            let cell = u32::from(s.icon);
            let per_row = u32::from(SCORE_ICONS_PER_ROW);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a 52-unit cell origin"
            )]
            let side = SCORE_ICON as u32;
            #[allow(
                clippy::arithmetic_side_effects,
                clippy::integer_division,
                reason = "the cell's column and row in a small sheet"
            )]
            let origin = [cell % per_row * side, cell / per_row * side];
            let uv = super::skin::image_uv(origin, [side, side], size);
            let rect = Rect::new(left + vw, y, SCORE_ICON, SCORE_ICON);
            let tint = rgba(0xffff_ffff, self.alpha);
            out.push_quad(view.scale.to_device(rect), uv, tex, tint, Blend::Alpha);
        }
        y += vh.max(icon_w);
        y - at.y
    }

    /// A clock panel's label and digits, measured: `(label, digits)` sizes.
    fn clock_sizes(
        c: &ClockView,
        slot: Option<&TextSlot>,
        frame: FrameId,
        scale: &UiScale,
        res: &mut Resources,
    ) -> ([Unit; 2], [Unit; 2]) {
        let label = slot.and_then(|s| shown(s, res.strings()));
        let measure = |res: &mut Resources,
                       rich: &RichText,
                       slots: &[SlotValue<'_>],
                       g: u32,
                       w: Unit,
                       flags: u32| {
            let req = TextRequest {
                text: rich,
                rect: Rect::new(0.0, 0.0, w, 0.0),
                style: CLOCK_STYLE,
                extra_effects: effect::OUTLINE,
                colour: None,
                flags: LayoutFlags(flags),
                hovered_anchor: None,
                slots,
                frame,
                generation: g,
            };
            text::measure(res, &req, scale)
        };
        let l = label.map_or([0.0, 0.0], |(t, g)| {
            measure(res, t.rich(), &t.slots(), g, CLOCK_LABEL_MAX_W, 0)
        });
        let d = c.digits.as_ref().map_or([0.0, 0.0], |d| {
            measure(
                res,
                &RichText::from_text(d),
                &[],
                0,
                0.0,
                LayoutFlags::NO_WRAP,
            )
        });
        (l, d)
    }

    /// The `MissionStatus` window's places, no inset: the score boxes take
    /// 466 × 208 when the room is not taller than wide, else 308 × 316. Wider
    /// than tall: the clocks side by side at the top at their native sizes —
    /// one alone centred, else 5 either side of the centre — and the
    /// tallest + 10 kept; otherwise stacked redirect, game, party wait from the top,
    /// centred across, 10 under each. The score boxes, when shown, are centred
    /// across under them. A clock: the label (at most 300 wide), 4, the digits,
    /// 4 and the buttons, one under the other; the panel's height leaves the
    /// second 4 out.
    ///
    /// Returns the clocks at their places in `r`, and the height they take.
    fn place_clocks(
        &self,
        frame: FrameId,
        r: Rect,
        scale: &UiScale,
        res: &mut Resources,
    ) -> (Vec<PlacedClock<'_>>, Unit) {
        let manager = score_room(r);
        let wide = manager[1] < manager[0];
        // The clocks, measured, in placing order: redirect, game, party wait.
        let mut clocks = Vec::new();
        for child in [CLOCK_REDIRECT, CLOCK_GAME, CLOCK_PARTY_WAIT] {
            for line in &self.lines {
                if let Row::Clock(c) = &line.row
                    && c.child == child
                {
                    let (l, d) = Self::clock_sizes(c, line.slots.first(), frame, scale, res);
                    let gap = if l[1] > 0.0 && d[1] > 0.0 {
                        CLOCK_LINE_GAP
                    } else {
                        0.0
                    };
                    let [left, top, right, bottom] = clock_border(c);
                    let buttons: Vec<[Unit; 2]> = c
                        .buttons
                        .iter()
                        .map(|b| button_size(b.press, scale, res))
                        .collect();
                    let widest = buttons.iter().fold(l[0].max(d[0]), |w, b| w.max(b[0]));
                    let size = [
                        widest + left + right,
                        buttons.iter().fold(l[1] + gap + d[1], |h, b| h + b[1]) + top + bottom,
                    ];
                    clocks.push((c, line, l, d, gap, size, buttons));
                }
            }
        }
        let centre = r.x + r.w * 0.5;
        let mut used: Unit = 0.0;
        let count = clocks.len();
        let has_first = clocks.iter().any(|c| c.0.child != CLOCK_PARTY_WAIT);
        let mut placed = Vec::new();
        for (c, line, l, d, gap, size, buttons) in &clocks {
            let (c, line, size) = (*c, *line, *size);
            let at = if wide {
                // One clock: centred; else the redirect clock left of the centre,
                // the game clock right of it, the party-wait clock right of the
                // redirect clock or left of the game clock.
                let left = centre - size[0] - CLOCK_SIDE_GAP;
                let right = centre + CLOCK_SIDE_GAP;
                let x = if count == 1 {
                    centre - size[0] * 0.5
                } else {
                    match c.child {
                        CLOCK_REDIRECT => left,
                        CLOCK_GAME => right,
                        _ if !has_first => centre - size[0] * 0.5,
                        _ if clocks.iter().any(|o| o.0.child == CLOCK_REDIRECT) => right,
                        _ => left,
                    }
                };
                used = used.max(size[1] + CLOCK_GAP);
                Rect::new(x, r.y, size[0], size[1])
            } else {
                let at = Rect::new(centre - size[0] * 0.5, r.y + used, size[0], size[1]);
                used += size[1] + CLOCK_GAP;
                at
            };
            // The panel starts on a whole pixel, else its one-pixel border
            // fades at the top and the left.
            let at = Rect::new(scale.whole_pixel(at.x), scale.whole_pixel(at.y), at.w, at.h);
            // The panel's sides are alike: the centre is the text's too.
            let top = at.y + clock_border(c)[1];
            let label = Rect::new(centre_in(at, l[0]), top, l[0], l[1]);
            let digits = Rect::new(centre_in(at, d[0]), top + l[1] + gap, d[0], d[1]);
            let mut y = digits.bottom() + CLOCK_LINE_GAP;
            let buttons = buttons
                .iter()
                .map(|&[w, h]| {
                    let rect = Rect::new(centre_in(at, w), y, w, h);
                    y += h;
                    rect
                })
                .collect();
            placed.push(PlacedClock {
                clock: c,
                line,
                at,
                label,
                digits,
                buttons,
            });
        }
        (placed, used)
    }

    /// The `MissionStatus` window: the clocks where [`Self::place_clocks`]
    /// has them, the score boxes under them.
    fn draw_status(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let (clocks, used) = self.place_clocks(view.id, r, view.scale, res);
        let mut colour = text::style_row(CLOCK_STYLE).colour;
        colour[3] = rgba(0xff00_0000, self.alpha)[3];
        for p in &clocks {
            let c = p.clock;
            if c.framed {
                let tint = rgba(0xffff_ffff, self.alpha);
                super::skin::nine_slice(out, res, PANEL_ART, p.at, view.scale, tint, Blend::Alpha);
            }
            if let Some((t, g)) = p.line.slots.first().and_then(|s| shown(s, res.strings())) {
                clock_text(t.rich(), &t.slots(), g, p.label, colour, 0, view, out, res);
            }
            if let Some(digits) = &c.digits {
                clock_text(
                    &RichText::from_text(digits),
                    &[],
                    0,
                    p.digits,
                    colour,
                    LayoutFlags::NO_WRAP,
                    view,
                    out,
                    res,
                );
            }
        }
        // The score boxes show only without the redirect and party-wait clocks.
        let shown_scores = !clocks.iter().any(|c| c.clock.child != CLOCK_GAME);
        if !shown_scores {
            return;
        }
        let manager = score_room(r);
        let m = Rect::new(
            r.x + ((r.w - manager[0]) * 0.5),
            r.y + used,
            manager[0],
            manager[1],
        );
        for line in &self.lines {
            if let Row::Score(s) = &line.row
                && let Some([x, y]) = score_slot(s.pos, m)
            {
                let at = Rect::new(x, y, SCORE_W, SCORE_ROW_H);
                let _ = self.score(s, &line.slots, at, view, out, res);
            }
        }
    }
}

/// A clock panel at its place, absolute frame units.
struct PlacedClock<'a> {
    clock: &'a ClockView,
    line: &'a Line,
    /// The panel.
    at: Rect,
    label: Rect,
    digits: Rect,
    /// [`ClockView::buttons`]' rects.
    buttons: Vec<Rect>,
}

/// The score boxes' room in the window `r`.
fn score_room(r: Rect) -> [Unit; 2] {
    if r.h <= r.w { SCORES_WIDE } else { SCORES_TALL }
}

/// A clock's button at its native size, at least [`CLOCK_BUTTON_W`] wide.
fn button_size(press: ClockPress, scale: &UiScale, res: &mut Resources) -> [Unit; 2] {
    let m = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW);
    let [w, h] = string_size(res, scale, press.label(), m).map_or_else(
        || [CLOCK_BUTTON_W, button::native_height(scale)],
        |label| button::native_size(label, CLOCK_BUTTON_STYLE, 0.0),
    );
    [w.max(CLOCK_BUTTON_W), h]
}

/// A clock's buttons: their style and least width.
const CLOCK_BUTTON_STYLE: u32 = 0x4_0300;
const CLOCK_BUTTON_W: Unit = 100.0;

/// The room a clock's frame takes around its text.
const fn clock_border(c: &ClockView) -> [Unit; 4] {
    if c.framed {
        super::widgets::tooltip::BORDER
    } else {
        [0.0; 4]
    }
}

/// The x that centres `w` in `at`.
fn centre_in(at: Rect, w: Unit) -> Unit {
    at.x + (at.w - w) * 0.5
}

/// A clock panel's line in `rect`: style 8, outline, centred across.
#[allow(clippy::too_many_arguments, reason = "one text request's fields")]
fn clock_text(
    rich: &RichText,
    slots: &[SlotValue<'_>],
    generation: u32,
    rect: Rect,
    colour: [u8; 4],
    flags: u32,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let req = TextRequest {
        text: rich,
        rect,
        style: CLOCK_STYLE,
        extra_effects: effect::OUTLINE,
        colour: Some(colour),
        flags: LayoutFlags(LayoutFlags::H_CENTRE | flags),
        hovered_anchor: None,
        slots,
        frame: view.id,
        generation,
    };
    let _ = text::frame_text(out, res, &req, view);
}

/// The score boxes' places (Assumed: no layout flag is set): a box is 150 wide,
/// its top on its row's top; positions 1, 0, 2 left to right from `w/2 − 233`,
/// 8 apart (a three-way row), positions 4, 5 from `w/2 − 154` (a two-way row,
/// the same line), position 3 centred on the row 108 below. The top-left of box
/// `pos` in the boxes' rect `m`, or `None` past position 5.
fn score_slot(pos: u8, m: Rect) -> Option<[Unit; 2]> {
    let c = m.x + m.w * 0.5;
    let step = SCORE_W + SCORE_GAP;
    let three = c - (1.5 * SCORE_W + SCORE_GAP);
    let two = c - (SCORE_W + SCORE_GAP * 0.5);
    let middle = c - SCORE_W * 0.5;
    let second_row = m.y + SCORE_ROW_H + SCORE_GAP;
    Some(match pos {
        1 => [three, m.y],
        0 => [three + step, m.y],
        2 => [three + 2.0 * step, m.y],
        4 => [two, m.y],
        5 => [two + step, m.y],
        3 => [middle, second_row],
        _ => return None,
    })
}

/// The clock panels' text style.
const CLOCK_STYLE: u32 = 8;
/// A clock label's widest.
const CLOCK_LABEL_MAX_W: Unit = 300.0;
/// Under a clock's label.
const CLOCK_LINE_GAP: Unit = 4.0;
/// Under / beside a clock.
const CLOCK_GAP: Unit = 10.0;
/// Two clocks side by side sit this far either side of the centre
/// (when the room is wider than tall).
const CLOCK_SIDE_GAP: Unit = 5.0;
/// The score boxes' size, room not taller than wide
/// …
const SCORES_WIDE: [Unit; 2] = [466.0, 208.0];
/// … and taller.
const SCORES_TALL: [Unit; 2] = [308.0, 316.0];
/// A score box's width …
const SCORE_W: Unit = 150.0;
/// … its row's height (the native-size room) …
const SCORE_ROW_H: Unit = 100.0;
/// … and the gap between boxes and rows (`± 8`).
const SCORE_GAP: Unit = 8.0;

/// The Mission Goals window's widest.
pub const BLURB_MAX_W: Unit = 500.0;
/// An entry's text styles: heading (flags bit 1) and bullet entry.
const BLURB_HEADING_STYLE: u32 = 8;
const BLURB_ENTRY_STYLE: u32 = 7;
/// The heading's colour; an entry sets none and draws in its style's.
const BLURB_HEADING_COLOUR: u32 = 0xffff_eab8;
/// The bullet (`quest_log`'s step bullet): art, cell, native side, its
/// border's right edge (assumed to add to the width).
const BULLET_ART: u32 = 108_147;
const BULLET_SIDE: Unit = 10.0;
const BULLET_BORDER: Unit = 2.0;

impl HudPanel {
    /// The Mission Goals entries: the window is as wide as its widest entry (at
    /// most [`BLURB_MAX_W`]) and centred (anchored at the top), the entries
    /// stacked from its top, each a bullet (or
    /// none for a heading) at the top-left and the text filling the rest
    #[allow(clippy::many_single_char_names, reason = "rect and border sides")]
    fn draw_blurbs(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let max_w = r.w.min(BLURB_MAX_W);
        let mut sized = Vec::new();
        for line in &self.lines {
            let Row::Blurb { heading, .. } = line.row else {
                continue;
            };
            let Some((t, g)) = line.slots.first().and_then(|s| shown(s, res.strings())) else {
                continue;
            };
            let lead = if heading {
                0.0
            } else {
                BULLET_SIDE + BULLET_BORDER
            };
            let (style, colour) = if heading {
                (
                    BLURB_HEADING_STYLE,
                    Some(rgba(BLURB_HEADING_COLOUR, self.alpha)),
                )
            } else {
                let mut c = text::style_row(BLURB_ENTRY_STYLE).colour;
                c[3] = rgba(0xff00_0000, self.alpha)[3];
                (BLURB_ENTRY_STYLE, Some(c))
            };
            let slots = t.slots();
            let req = TextRequest {
                text: t.rich(),
                rect: Rect::new(0.0, 0.0, (max_w - lead).max(0.0), 0.0),
                style,
                extra_effects: 0,
                colour,
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation: g,
            };
            let [w, h] = text::measure(res, &req, view.scale);
            sized.push((t, g, heading, lead, style, colour, w, h));
        }
        let block = sized
            .iter()
            .map(|s| s.3 + s.6)
            .fold(0.0_f32, f32::max)
            .min(max_w);
        let x0 = r.x + ((r.w - block) * 0.5).trunc();
        let mut y = r.y;
        for (t, g, heading, lead, style, colour, w, h) in &sized {
            if !heading {
                let cell = super::skin::ImageCell {
                    index: 1,
                    cell: [13, 13],
                    sheet: [32, 16],
                };
                super::skin::image(
                    out,
                    res,
                    BULLET_ART,
                    Some(cell),
                    Rect::new(x0, y, BULLET_SIDE, BULLET_SIDE),
                    view.scale,
                    rgba(0xffff_ffff, self.alpha),
                    Blend::Alpha,
                );
            }
            let slots = t.slots();
            let req = TextRequest {
                text: t.rich(),
                rect: Rect::new(x0 + lead, y, (block - lead).max(*w), *h),
                style: *style,
                extra_effects: 0,
                colour: *colour,
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation: *g,
            };
            let _ = text::frame_text(out, res, &req, view);
            y += h.max(if *heading { 0.0 } else { BULLET_SIDE });
        }
    }

    /// The `MissionProgress` window: each bar with its name (a [`Row::Text`]
    /// then its [`Row::Bar`]), stacked from the top [`PROGRESS_GAP`] apart, as
    /// wide as the window, no inset. The name stands at the top at its native
    /// height, the bar under it, [`BAR_H`] tall.
    fn draw_progress(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let mut y = r.y;
        let mut started = false;
        let mut after_name = false;
        for line in &self.lines {
            let (rich, generation, colour) = match &line.row {
                Row::Text { colour, .. } => {
                    match line.slots.first().and_then(|s| shown(s, res.strings())) {
                        Some((t, g)) => (Some(t), g, *colour),
                        None => (None, 0, *colour),
                    }
                }
                // A literal has no wire runs: no slots.
                Row::Literal { text, colour } => {
                    (Some(Shown::Digits(RichText::from_text(text))), 0, *colour)
                }
                Row::Bar { fraction, colour } => {
                    if started && !after_name {
                        y += PROGRESS_GAP;
                    }
                    started = true;
                    after_name = false;
                    // As wide as the window.
                    let back = Rect::new(r.x, y, r.w, BAR_H);
                    super::skin::solid(out, back, view.scale, rgba(0x8000_0000, self.alpha));
                    let fill = Rect::new(back.x, y, back.w * fraction.clamp(0.0, 1.0), BAR_H);
                    super::skin::solid(out, fill, view.scale, rgba(*colour, self.alpha));
                    if let Some((tex, _)) = res.image(super::screens::loading::art::BAR_FRAME) {
                        let tint = rgba(0xffff_ffff, self.alpha);
                        let grid = super::screens::loading::frame_grid(back);
                        out.push_mesh(grid.mesh(view.scale, tex, tint), Blend::Alpha);
                    }
                    y += BAR_H;
                    continue;
                }
                Row::Score(_) | Row::Clock(_) | Row::Blurb { .. } => continue,
            };
            if started {
                y += PROGRESS_GAP;
            }
            started = true;
            after_name = true;
            // The name: left, top, one line, with a border of `{5, 5, 5, 2}`
            // (left, top, right, bottom); without a colour it draws in the
            // style's. Its native height is one line (assumed: the default
            // style's line height) plus the border.
            let [left, top, right, bottom] = PROGRESS_NAME_BORDER;
            let line_h = super::screens::char_select::text_height(text::DEFAULT_STYLE, view.scale);
            if let Some(rich) = rich {
                let colour = if colour >> 24 == 0 {
                    let mut c = text::style_row(text::DEFAULT_STYLE).colour;
                    c[3] = rgba(0xff00_0000, self.alpha)[3];
                    c
                } else {
                    rgba(colour, self.alpha)
                };
                let at = Rect::new(r.x + left, y + top, (r.w - left - right).max(0.0), line_h);
                let slots = rich.slots();
                let req = TextRequest {
                    text: rich.rich(),
                    rect: at,
                    style: u32::MAX,
                    extra_effects: 0,
                    colour: Some(colour),
                    flags: LayoutFlags(LayoutFlags::NO_WRAP),
                    hovered_anchor: None,
                    slots: &slots,
                    frame: view.id,
                    generation,
                };
                let _ = text::frame_text(out, res, &req, view);
            }
            y += top + line_h + bottom;
        }
    }
}

/// Between two progress bars.
const PROGRESS_GAP: Unit = 3.0;
/// The progress name's border: left, top, right, bottom.
const PROGRESS_NAME_BORDER: [Unit; 4] = [5.0, 5.0, 5.0, 2.0];

impl Control for HudPanel {
    fn kind(&self) -> &'static str {
        "mission_panel"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.alpha <= 0.0 || self.lines.is_empty() {
            return;
        }
        if self
            .lines
            .iter()
            .any(|l| matches!(l.row, Row::Blurb { .. }))
        {
            self.draw_blurbs(view, out, res);
            return;
        }
        if self
            .lines
            .iter()
            .any(|l| matches!(l.row, Row::Clock(_) | Row::Score(_)))
        {
            self.draw_status(view, out, res);
            return;
        }
        self.draw_progress(view, out, res);
    }
}

/// An open panel window.
#[derive(Debug)]
pub struct PanelWindow {
    /// The frame.
    pub frame: FrameId,
    /// The clocks' buttons: the clock's child, what it does, its frame.
    buttons: Vec<(u8, ClockPress, FrameId)>,
}

/// Which window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// `Blurb`, "Mission Goals".
    Blurb,
    /// `MissionStatus`.
    Status,
    /// `MissionProgress`.
    Progress,
}

impl PanelWindow {
    /// Opens `which` at its default rect.
    pub fn open(tree: &mut Tree, which: Panel) -> Self {
        use super::layout::frame_flags::{LEFT, TOP};
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        // The `[GmView]` anchors: `t`, `t`, `lt`, kept
        // on a resize.
        let (rect, name, locks) = match which {
            Panel::Blurb => (centred(BLURB_RECT, screen.w), "Blurb", TOP),
            Panel::Status => (centred(STATUS_RECT, screen.w), "MissionStatus", TOP),
            Panel::Progress => (PROGRESS_RECT, "MissionProgress", LEFT | TOP),
        };
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(HudPanel::default())),
            locks,
        );
        tree.set_mouse_enabled(frame, false);
        tree.set_identity(frame, None, Some(name));
        // Its saved row.
        let key = match which {
            Panel::Blurb => super::layout::hud::BLURB,
            Panel::Status => super::layout::hud::MISSION_STATUS,
            Panel::Progress => super::layout::hud::MISSION_PROGRESS,
        };
        tree.set_hud_key(frame, key);
        Self {
            frame,
            buttons: Vec::new(),
        }
    }

    /// Shows `rows` at `alpha`; each line keeps its text slots, re-keyed.
    pub fn sync(&mut self, tree: &mut Tree, rows: Vec<Row>, alpha: f32) {
        self.sync_buttons(tree, &rows);
        let Some(p) = tree.control_mut::<HudPanel>(self.frame) else {
            return;
        };
        p.alpha = alpha;
        let old = std::mem::take(&mut p.lines);
        let mut old = old.into_iter();
        p.lines = rows
            .into_iter()
            .map(|row| {
                // The line's slots move to the new keys, so a changed count
                // holds its old text until it lands (the `strings` hold).
                let mut prev = old.next().map(|p| p.slots.into_iter());
                let slots = row
                    .keys()
                    .into_iter()
                    .map(|k| TextSlot::renew(prev.as_mut().and_then(Iterator::next), k))
                    .collect();
                Line { row, slots }
            })
            .collect();
    }

    /// One frame for each of the clocks' buttons; one that stays keeps its
    /// own, so that a press on it goes on.
    fn sync_buttons(&mut self, tree: &mut Tree, rows: &[Row]) {
        let mut old = std::mem::take(&mut self.buttons);
        for row in rows {
            let Row::Clock(clock) = row else { continue };
            for b in &clock.buttons {
                let kept = old
                    .iter()
                    .position(|&(child, press, _)| (child, press) == (clock.child, b.press));
                let frame = match kept {
                    Some(i) => old.remove(i).2,
                    None => tree.add(
                        self.frame,
                        FrameSpec::new(
                            Rect::default(),
                            Box::new(Button::new(
                                LabelText::client(b.press.label()),
                                TextSource::Runtime,
                                ButtonSkin::of_style(CLOCK_BUTTON_STYLE),
                            )),
                        ),
                    ),
                };
                tree.set_enabled(frame, b.enabled);
                self.buttons.push((clock.child, b.press, frame));
            }
        }
        for (_, _, frame) in old {
            tree.remove(frame);
        }
    }

    /// Puts the clocks' buttons under their digits: after [`Self::sync`],
    /// once the frame's strings are there to be measured.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        if self.buttons.is_empty() {
            return;
        }
        let scale = *tree.scale();
        let Some(r) = tree.abs_rect(self.frame) else {
            return;
        };
        let Some(p) = tree.control_mut::<HudPanel>(self.frame) else {
            return;
        };
        let (clocks, _) = p.place_clocks(self.frame, r, &scale, res);
        let places: Vec<(u8, ClockPress, Rect)> = clocks
            .iter()
            .flat_map(|p| {
                let buttons = p.clock.buttons.iter().zip(&p.buttons);
                buttons.map(|(b, &rect)| (p.clock.child, b.press, rect))
            })
            .collect();
        for (child, press, at) in places {
            if let Some(frame) = self.button(child, press) {
                tree.set_rect(frame, Rect::new(at.x - r.x, at.y - r.y, at.w, at.h));
            }
        }
    }

    /// The frame of clock `child`'s button.
    #[must_use]
    pub fn button(&self, child: u8, press: ClockPress) -> Option<FrameId> {
        let mut buttons = self.buttons.iter();
        buttons
            .find(|&&(c, p, _)| (c, p) == (child, press))
            .map(|&(_, _, frame)| frame)
    }

    /// The clock and what its pressed button does; `None` for any other
    /// notify.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<(u8, ClockPress)> {
        let Notify::Activated(pressed) = n else {
            return None;
        };
        let mut buttons = self.buttons.iter();
        buttons
            .find(|&&(_, _, frame)| frame == pressed)
            .map(|&(child, press, _)| (child, press))
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

/// `rect` centred across `screen_w`, its top kept.
fn centred(rect: Rect, screen_w: Unit) -> Rect {
    Rect::new(
        ((screen_w - rect.w) * 0.5).trunc().max(0.0),
        rect.y,
        rect.w,
        rect.h,
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::{
        CLOCK_PARTY_WAIT, CLOCK_REDIRECT, ClockButton, ClockPress, ClockView, HudPanel, Panel,
        PanelWindow, Row, clock_border,
    };
    use crate::game::test_support as t;

    fn wait(presses: &[ClockPress]) -> Vec<Row> {
        vec![Row::Clock(ClockView {
            child: CLOCK_REDIRECT,
            label: None,
            digits: Some("00:05".into()),
            framed: true,
            buttons: presses
                .iter()
                .map(|&press| ClockButton {
                    press,
                    enabled: true,
                })
                .collect(),
        })]
    }

    /// **A COUNTDOWN CAN BE CANCELLED**: its button stands centred under the
    /// digits inside the panel, takes a real click though the panel itself
    /// lets clicks through, keeps its frame while the time runs, is grey when
    /// told, and goes with the clock.
    /// Fails with no button, one beside the panel, or one no click reaches.
    #[test]
    fn a_clocks_button_takes_a_click_under_its_digits() {
        let mut res = t::resources();
        t::insert_ascii_faces(&mut res);
        let mut tree = t::tree([1280, 800]);
        let mut w = PanelWindow::open(&mut tree, Panel::Status);
        w.sync(&mut tree, wait(&[ClockPress::Cancel]), 1.0);
        w.layout(&mut tree, &mut res);
        let cancel = w.button(CLOCK_REDIRECT, ClockPress::Cancel).expect("shown");
        let r = tree.abs_rect(cancel).expect("placed");
        assert!(r.w >= 100.0, "{r:?}");
        let window = tree.abs_rect(w.frame).expect("open");
        let scale = *tree.scale();
        let panel = tree.control_mut::<HudPanel>(w.frame).expect("the panel");
        let (clocks, _) = panel.place_clocks(w.frame, window, &scale, &mut res);
        let (at, digits) = clocks.first().map(|c| (c.at, c.digits)).expect("a clock");
        assert!(
            r.y >= digits.bottom() && r.bottom() <= at.bottom(),
            "{r:?} {at:?}"
        );
        assert!((r.x + r.w * 0.5 - at.x - at.w * 0.5).abs() < 0.01);

        let d = tree.scale().to_device(r);
        let pressed: Vec<_> = t::click(&mut tree, [d.x + d.w * 0.5, d.y + d.h * 0.5])
            .into_iter()
            .filter_map(|n| w.notify(n))
            .collect();
        assert_eq!(pressed, [(CLOCK_REDIRECT, ClockPress::Cancel)]);

        w.sync(
            &mut tree,
            wait(&[ClockPress::Information, ClockPress::Cancel]),
            1.0,
        );
        w.layout(&mut tree, &mut res);
        let kept = w.button(CLOCK_REDIRECT, ClockPress::Cancel);
        assert_eq!(kept, Some(cancel), "the same frame");
        let other = w
            .button(CLOCK_REDIRECT, ClockPress::Information)
            .and_then(|f| tree.abs_rect(f))
            .expect("the other");
        let below = tree.abs_rect(cancel).expect("placed");
        assert!(
            (below.y - other.bottom()).abs() < 0.01,
            "{other:?} {below:?}"
        );

        w.sync(&mut tree, wait(&[]), 1.0);
        assert_eq!(w.button(CLOCK_REDIRECT, ClockPress::Cancel), None);
        assert_eq!(tree.abs_rect(cancel), None, "its frame went");
    }

    /// **A PARTY'S CLOCK STANDS IN THE TOOLTIP PANEL, A PLAIN ONE IN
    /// NOTHING**: the framed clock's box is larger by the panel's border.
    /// Fails with the guild battle countdown without its dark frame, or its
    /// text on the frame's edge.
    #[test]
    fn a_framed_clock_takes_the_panels_border() {
        let clock = |framed| ClockView {
            child: CLOCK_PARTY_WAIT,
            label: None,
            digits: Some("00:07".into()),
            framed,
            buttons: Vec::new(),
        };
        assert_eq!(
            clock_border(&clock(true)),
            super::super::widgets::tooltip::BORDER
        );
        assert_eq!(clock_border(&clock(false)), [0.0; 4]);
    }
}
