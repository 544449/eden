//! GWToolbox's title tracker (`TitleTrackerWidget::Draw`): per tracked
//! title, its name at the left and its tier at the right over a progress
//! bar, the progress text centred on it, and for Kurzick and Luxon the
//! faction strip along its bottom. **OURS**: an Eden feature taken from
//! GWToolbox; shown from the Options (`EdenPref::TitleTracker`, hidden by
//! default as GWToolbox's widgets). The rules are
//! `eden_client::title_track`'s; the host feeds the rows.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `Widgets/TitleTrackerWidget.cpp`) |
//! |---|---|
//! | [`WIDTH_PX`], [`MIN_BAR_W_PX`] | `SetNextWindowSize(300, 0)` `:369`; `max(avail.x, 280)` `:372` |
//! | [`BAR_BACKGROUND`], [`BAR_FILL`], [`BORDER`] | `progress_bar_background_color` (30,30,30,255), `progress_bar_foreground_color` (110,83,123,255) lightened ×1.5 to the right (`:377`–`:383`, `:422`), `progress_bar_border_color` (80,80,80,255) |
//! | [`strip_colour`] | the faction strip, 1/6 of the bar high: red at 100 %, yellow from 70 %, else green, alpha 150 (`:425`–`:443`) |
//! | a row | the labels' line (`TextShadowed`), the bar, `Dummy` + `Spacing` (`:398`–`:473`) |
//!
//! Eden's divergences: the gradient is drawn in [`GRADIENT_STEPS`] flat
//! strips (Eden's draw list has one colour a quad); text uses the frame's
//! default style and its shadow; no hover tooltip (GWToolbox's names the
//! next tier); the place is Eden's, saved as GWToolbox's widgets' are
//! (`widget_place`; a resize keeps its width). The background, bar, label,
//! tier and overlay colours are settings
//! ([`TitleTrackWidget::set_colours`]; [`BAR_BACKGROUND`] and [`BAR_FILL`]
//! their defaults); the border is not (GWToolbox has no row for it).
//!
//! Source: layout from GWToolbox++ `TitleTrackerWidget.cpp`
//! (`origin/dev` `090f4ef59`).

use std::sync::Arc;

use eden_client::qol::colour::{self, Argb, TitleColours};
use eden_client::ui_strings::{StringKey, UiText};

use super::strings::{StringState, slot_values};
use super::text::{self, LayoutFlags, TextRequest};
use super::widgets::window_frame;
use super::{Control, DrawList, FrameId, FrameView, Rect, Resources, Tree, Unit, skin};

/// The frame name.
pub const FRAME_NAME: &str = "EdenTitleTracker";
/// The window's width, px (`SetNextWindowSize(300, 0)`).
pub const WIDTH_PX: f32 = 300.0;
/// `ImGui`'s window padding, px (`WindowPadding` 8).
const PAD_PX: f32 = 8.0;
/// The least bar width, px (`max(avail.x, 280)`).
pub const MIN_BAR_W_PX: f32 = 280.0;
/// The labels' line, px (`GetTextLineHeight`, GWToolbox's 16 px font).
pub const LINE_PX: f32 = 16.0;
/// `ItemSpacing.y`, px (`ImGui`'s default 4).
const SPACING_PX: f32 = 4.0;
/// Where it opens (**OURS**): the right side, under the minimap's usual
/// place.
pub const DEFAULT_POS: [Unit; 2] = [960.0, 300.0];
/// `progress_bar_background_color`.
pub const BAR_BACKGROUND: [u8; 4] = [30, 30, 30, 255];
/// `progress_bar_foreground_color`.
pub const BAR_FILL: [u8; 4] = [110, 83, 123, 255];
/// `lighten_factor`.
const LIGHTEN: f32 = 1.5;
/// `progress_bar_border_color`.
pub const BORDER: [u8; 4] = [80, 80, 80, 255];
/// The gradient's flat strips (**OURS**).
pub const GRADIENT_STEPS: u16 = 24;
/// The faction strip's share of the bar's height (`bar_size.y / 6`).
const STRIP_SHARE: f32 = 1.0 / 6.0;
/// The strip turns yellow here (`>= 0.7f`).
const STRIP_WARN: f32 = 0.7;

/// One drawn title.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRowView {
    /// The title's name (left).
    pub title: Option<StringKey>,
    /// The tier and its rank (right).
    pub tier: Option<StringKey>,
    /// The progress text (centred on the bar).
    pub overlay: Option<StringKey>,
    /// The bar's fill, 0..=1.
    pub percent: f32,
    /// The faction strip's share (0: none).
    pub secondary: f32,
}

/// The strip's colour at `share`: red when full, yellow from 70 %, else
/// green, alpha 150.
#[must_use]
pub fn strip_colour(share: f32) -> [u8; 4] {
    /// `IM_COL32(…, 150)`.
    const ALPHA: u8 = 150;
    if share >= 1.0 {
        [255, 0, 0, ALPHA]
    } else if share >= STRIP_WARN {
        [255, 255, 0, ALPHA]
    } else {
        [0, 255, 0, ALPHA]
    }
}

/// `BAR_FILL` lightened (`min(c × 1.5, 1)` per channel).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a channel in 0..=255"
)]
fn light(c: [u8; 4]) -> [u8; 4] {
    let l = |v: u8| (f32::from(v) * LIGHTEN).min(255.0) as u8;
    [l(c[0]), l(c[1]), l(c[2]), c[3]]
}

/// `a` to `b` at `t`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a channel in 0..=255"
)]
fn mix(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), m(a[3], b[3])]
}

/// A row's height at `bar_px`: the labels' line, its spacing, the bar,
/// `Dummy`'s spacing and `Spacing()`.
#[must_use]
pub fn row_px(bar_px: f32) -> f32 {
    LINE_PX + SPACING_PX + bar_px.max(LINE_PX) + SPACING_PX * 2.0
}

/// A row's height in frame units for a labels' line
/// of `line` units: [`row_px`]'s parts, the line the text's own (the
/// client font scales with the interface size; GWToolbox's 16 px do not).
fn row_units(line: Unit, unit: f32, bar_px: f32) -> Unit {
    let gap = SPACING_PX / unit;
    line + gap + (bar_px / unit).max(line) + gap * 2.0
}

/// The rows' frame.
#[derive(Debug)]
struct TrackFrame {
    rows: Vec<TrackRowView>,
    bar_px: f32,
    /// The labels' line, units, as measured
    /// ([`TitleTrackWidget::fit`]); 0 until then ([`LINE_PX`]).
    line: Unit,
    /// The colours ([`TitleTrackWidget::set_colours`]).
    colours: TitleColours,
}

/// `key`'s text and version, once landed.
fn resolve(res: &mut Resources, key: Option<StringKey>) -> Option<(Arc<UiText>, u32)> {
    let key = key?;
    let text = match res.strings().get(key) {
        StringState::Ready(t) => t,
        StringState::Pending | StringState::Failed(_) => return None,
    };
    Some((text, res.strings().version(key)))
}

impl TrackFrame {
    /// One line of `line`'s text, its number and literal runs filled from
    /// its slots.
    fn text(
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        line: &(Arc<UiText>, u32),
        (rect, colour): (Rect, Argb),
        flags: u32,
    ) {
        let slots = slot_values(&line.0);
        let req = TextRequest {
            text: line.0.rich(),
            rect,
            style: text::DEFAULT_STYLE,
            extra_effects: text::effect::SHADOW,
            colour: Some(colour::rgba(colour)),
            flags: LayoutFlags(flags | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation: line.1,
        };
        let clip = text::client_clip(view).intersect(view.scale.to_device(rect));
        out.with_clip(clip, |l| {
            let _ = text::text(l, res, &req, view.scale);
        });
    }

    /// The bar: background, the gradient fill, the strip, the border.
    fn bar(
        &self,
        out: &mut DrawList,
        view: &FrameView<'_>,
        bar: Rect,
        row: &TrackRowView,
        unit: f32,
    ) {
        let scale = view.scale;
        skin::solid(out, bar, scale, colour::rgba(self.colours.background));
        let fill = bar.w * row.percent.clamp(0.0, 1.0);
        let start = colour::rgba(self.colours.bar);
        let end = light(start);
        let step = fill / f32::from(GRADIENT_STEPS);
        for i in 0..GRADIENT_STEPS {
            let t = f32::from(i) / f32::from(GRADIENT_STEPS - 1);
            let x = bar.x + step * f32::from(i);
            skin::solid(
                out,
                Rect::new(x, bar.y, step, bar.h),
                scale,
                mix(start, end, t),
            );
        }
        if row.secondary > 0.0 {
            let h = bar.h * STRIP_SHARE;
            let w = bar.w * row.secondary.min(1.0);
            let strip = Rect::new(bar.x, bar.bottom() - h, w, h);
            skin::solid(out, strip, scale, strip_colour(row.secondary));
        }
        let px = 1.0 / unit;
        for edge in [
            Rect::new(bar.x, bar.y, bar.w, px),
            Rect::new(bar.x, bar.bottom() - px, bar.w, px),
            Rect::new(bar.x, bar.y, px, bar.h),
            Rect::new(bar.right() - px, bar.y, px, bar.h),
        ] {
            skin::solid(out, edge, scale, BORDER);
        }
    }
}

impl Control for TrackFrame {
    fn kind(&self) -> &'static str {
        "eden_title_tracker"
    }

    /// A row past a smaller size is clipped, not drawn outside.
    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let unit = view.scale.px_per_unit.max(f32::EPSILON);
        let (pad, gap) = (PAD_PX / unit, SPACING_PX / unit);
        let line = self.line.max(LINE_PX / unit);
        let bar_h = (self.bar_px / unit).max(line);
        let r = view.rect;
        let w = (r.w - pad * 2.0).max(0.0);
        let mut y = r.y + pad;
        for row in &self.rows {
            let labels = Rect::new(r.x + pad, y, w, line);
            let c = self.colours;
            if let Some(t) = resolve(res, row.title) {
                Self::text(out, res, view, &t, (labels, c.label), 0);
            }
            if let Some(t) = resolve(res, row.tier) {
                Self::text(out, res, view, &t, (labels, c.tier), LayoutFlags::RIGHT);
            }
            let bar = Rect::new(r.x + pad, y + line + gap, w, bar_h);
            self.bar(out, view, bar, row, unit);
            if let Some(t) = resolve(res, row.overlay) {
                Self::text(out, res, view, &t, (bar, c.overlay), LayoutFlags::H_CENTRE);
            }
            y += row_units(line, unit, self.bar_px);
        }
    }
}

/// The frame's size for `rows` at `bar_px` with a labels' line of `line`
/// units (0: [`LINE_PX`]), frame units.
#[allow(clippy::cast_precision_loss, reason = "at most 47 rows")]
fn size(tree: &Tree, rows: usize, bar_px: f32, line: Unit) -> [Unit; 2] {
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    let w = WIDTH_PX.max(MIN_BAR_W_PX + PAD_PX * 2.0);
    let line = line.max(LINE_PX / unit);
    let h = PAD_PX * 2.0 / unit + row_units(line, unit, bar_px) * rows as f32;
    [w / unit, h]
}

/// The open tracker.
#[derive(Debug)]
pub struct TitleTrackWidget {
    /// Its frame.
    pub frame: FrameId,
}

impl TitleTrackWidget {
    /// Opens it at [`DEFAULT_POS`], sized for `rows` (device px as
    /// GWToolbox's).
    #[must_use]
    pub fn open(tree: &mut Tree, rows: &[TrackRowView], bar_px: f32) -> Self {
        let [w, h] = size(tree, rows.len(), bar_px, 0.0);
        // Kept on the screen (at a large interface
        // size the default place is past its right edge).
        let rect = super::tree::spec::keep_in_view(
            Rect::new(DEFAULT_POS[0], DEFAULT_POS[1], w, h),
            tree.scale().screen,
        );
        let frame = TrackFrame {
            rows: rows.to_vec(),
            bar_px,
            line: 0.0,
            colours: TitleColours::default(),
        };
        // GWToolbox's widget resizes (`GetWinFlags()`, no
        // `NoResize`; `window_styles::GWTB`), down to `ImGui`'s least size;
        // its body draws in the frame's rect, the body moves it.
        let least = super::window_styles::GWTB_MIN_PX / tree.scale().px_per_unit.max(f32::EPSILON);
        let frame =
            window_frame::add_toolbox_widget(tree, rect, Box::new(frame), [least; 2], FRAME_NAME);
        Self { frame }
    }

    /// The colours, read every frame.
    pub fn set_colours(&self, tree: &mut Tree, colours: TitleColours) {
        if let Some(f) = tree.control_mut::<TrackFrame>(self.frame) {
            f.colours = colours;
        }
    }

    /// The colours it draws in (a probe for tests).
    pub fn colours(&self, tree: &mut Tree) -> Option<TitleColours> {
        tree.control_mut::<TrackFrame>(self.frame)
            .map(|f| f.colours)
    }

    /// Re-projects `rows`, keeping the place the player dragged it to (on
    /// the screen).
    pub fn update(&self, tree: &mut Tree, rows: &[TrackRowView], bar_px: f32) {
        let changed = match tree.control_mut::<TrackFrame>(self.frame) {
            Some(f) if f.rows != rows || (f.bar_px - bar_px).abs() > f32::EPSILON => {
                f.rows = rows.to_vec();
                f.bar_px = bar_px;
                Some(f.line)
            }
            _ => None,
        };
        if let Some(line) = changed
            && let Some(r) = tree.rect(self.frame)
        {
            // The width the player sized it to stays; the height
            // follows the rows (GWToolbox's first-use height 0, the content).
            let [_, h] = size(tree, rows.len(), bar_px, line);
            tree.set_rect(self.frame, Rect::new(r.x, r.y, r.w, h));
        }
    }

    /// At the larger sizes the names are not cut and do not run into the
    /// ranks: each frame with the resources, the labels'
    /// line is the text's measured height, and the widget is at least as
    /// wide as its widest name, a gap and its rank (or its widest progress
    /// text); then kept on the screen (also after an interface size
    /// change). **OURS**: GWToolbox's widget is 300 px whatever its text.
    pub fn fit(&self, tree: &mut Tree, res: &mut Resources) {
        use super::measure::{Measure, text_size};
        let scale = *tree.scale();
        let unit = scale.px_per_unit.max(f32::EPSILON);
        let Some(f) = tree.control_mut::<TrackFrame>(self.frame) else {
            return;
        };
        let m = Measure::line(text::DEFAULT_STYLE).effects(text::effect::SHADOW);
        let mut measure = |key: Option<StringKey>| {
            resolve(res, key).map_or([0.0; 2], |(t, _)| {
                text_size(res, &scale, t.rich(), &slot_values(&t), m)
            })
        };
        let (mut widest, mut line): (Unit, Unit) = (0.0, LINE_PX / unit);
        for row in &f.rows {
            let [tw, th] = measure(row.title);
            let [kw, kh] = measure(row.tier);
            let [ow, _] = measure(row.overlay);
            let gap = if kw > 0.0 { LINE_PX / unit } else { 0.0 };
            widest = widest.max(tw + gap + kw).max(ow);
            line = line.max(th.ceil()).max(kh.ceil());
        }
        let grown = (f.line - line).abs() > 0.01;
        f.line = line;
        let (rows, bar_px) = (f.rows.len(), f.bar_px);
        let Some(r) = tree.rect(self.frame) else {
            return;
        };
        let need_w = (widest + 2.0 * PAD_PX / unit).ceil();
        let [_, h] = size(tree, rows, bar_px, line);
        let fitted = Rect::new(r.x, r.y, r.w.max(need_w), if grown { h } else { r.h });
        if fitted != r {
            tree.set_rect(self.frame, fitted);
        }
    }

    /// The rows it shows (tests, shots).
    #[must_use]
    pub fn rows(&self, tree: &mut Tree) -> Vec<TrackRowView> {
        tree.control_mut::<TrackFrame>(self.frame)
            .map_or_default(|f| f.rows.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::{BAR_FILL, LINE_PX, light, row_px, row_units, strip_colour};

    /// Catches a row's height not following the text's measured line (the
    /// client font at a large interface size), or drifting from GWToolbox's px
    /// rows at the 16 px line.
    #[test]
    fn title_track_rows_follow_the_text_line() {
        let unit = 1.0;
        assert!((row_units(LINE_PX, unit, 24.0) - row_px(24.0)).abs() < 1e-6);
        let tall = row_units(30.0, unit, 24.0);
        assert!((tall - (30.0 + 4.0 + 30.0 + 8.0)).abs() < 1e-6, "{tall}");
    }

    /// Catches the strip's thresholds or the fill's lightening drifting from
    /// GWToolbox's.
    #[test]
    fn the_strip_and_the_fill_are_gwtoolbox_s_colours() {
        assert_eq!(strip_colour(1.0), [255, 0, 0, 150]);
        assert_eq!(strip_colour(0.7), [255, 255, 0, 150]);
        assert_eq!(strip_colour(0.69), [0, 255, 0, 150]);
        assert_eq!(light(BAR_FILL), [165, 124, 184, 255]);
        assert!((row_px(24.0) - 52.0).abs() < 1e-6);
        assert!((row_px(8.0) - row_px(16.0)).abs() < 1e-6, "at least a line");
    }

    /// Unlocked, its grip sizes it; new rows keep the width the
    /// player gave it (the height follows the rows); a saved place past a
    /// smaller screen comes back onto it. Fails when `update` goes back to the
    /// default width, or `Placement::apply` skips `keep_on_screen`.
    #[test]
    fn a_sized_tracker_keeps_its_width_and_stays_on_screen() {
        use super::{TitleTrackWidget, TrackRowView};
        use crate::game::widget_place::{Placement, place_of};
        let mut t = crate::game::test_support::tree([1280, 800]);
        let row = TrackRowView {
            title: None,
            tier: None,
            overlay: None,
            percent: 0.5,
            secondary: 0.0,
        };
        let w = TitleTrackWidget::open(&mut t, std::slice::from_ref(&row), 16.0);
        let mut p = Placement::default();
        let _ = p.apply(&mut t, w.frame, Some([100, 100, 300, 60]), true);
        let [before, after] = crate::game::toolbox::drag_grip(&mut t, w.frame, [60.0, 0.0]);
        assert!((after.w - before.w - 60.0).abs() < 1e-3, "{after:?}");
        w.update(&mut t, &[row.clone(), row.clone()], 16.0);
        let two = t.rect(w.frame).unwrap_or_default();
        assert!((two.w - after.w).abs() < 1e-3, "the width stays: {two:?}");
        assert!(two.h > after.h, "the height follows the rows");
        w.close(&mut t);
        let w = TitleTrackWidget::open(&mut t, &[row], 16.0);
        let mut p = Placement::default();
        let _ = p.apply(&mut t, w.frame, Some([1500, 900, 300, 60]), false);
        let r = t.rect(w.frame).unwrap_or_default();
        assert!(
            r.right() <= 1280.0 + 1e-3 && r.bottom() <= 800.0 + 1e-3,
            "{r:?}"
        );
        assert_eq!(place_of(&t, w.frame).map(|p| p[2]), Some(300));
    }

    /// At a large interface size (a screen fewer
    /// units wide than the default place) it opens on the screen. Fails when
    /// the default place is not kept on screen (past the right edge).
    #[test]
    fn it_opens_on_screen_at_a_large_interface_size() {
        use super::{TitleTrackWidget, TrackRowView};
        use crate::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};
        let mut t = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Level4),
            &crate::game::test_support::heights(),
            [1280, 800],
        ));
        let row = TrackRowView {
            title: None,
            tier: None,
            overlay: None,
            percent: 0.5,
            secondary: 0.0,
        };
        let w = TitleTrackWidget::open(&mut t, &[row], 16.0);
        let r = t.rect(w.frame).unwrap_or_default();
        let [sw, sh] = t.scale().screen;
        assert!(
            r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3,
            "{r:?} on {sw} x {sh}"
        );
    }
}
