//! GWToolbox's Clock widget (`ClockWidget::Draw`): the local time, white with
//! a hard black shadow, on no background, where the user put it and at the
//! size they gave it. **OURS**: an Eden feature ported from GWToolbox, not
//! client behaviour; shown from the Eden: Interface tab
//! (`EdenPref::ClockWidget`). The text is `eden_client::qol::clock`'s; the
//! host decides whether the widget is open and saves where it is.
//!
//! | Here | GWToolbox (`origin/dev`, `ClockWidget.cpp`, `ToolboxWidget.cpp`) |
//! |---|---|
//! | [`DEFAULT_SIZE`] | `SetNextWindowSize(250, 90, FirstUseEver)` :25 |
//! | [`DEFAULT_POS`] | none set: `ImGui`'s first position for a new window, `(60, 60)` |
//! | no background | `PushStyleColor(WindowBg, 0,0,0,0)` :24, `GetWinFlags` (no title bar, no scroll bar) |
//! | the text | `PushFont(…, settings.font_size)` (48 px by default, `ClockWidget.h`), black at +2 px, then white :47–:52 |
//! | moved by its body, resized by its corner, both kept | an `ImGui` window: dragged anywhere, its bottom-right grip, its place saved with the layout |
//!
//! Eden's divergences, recorded: the text is the client's bitmap faces at the
//! size step whose digits are as tall as GWToolbox's font's at that size
//! (`super::alcohol`'s rule); GWToolbox's widgets start locked (`lock_move`,
//! `lock_size`) until "Unlock move all", Eden's clock moves and resizes at
//! once; the place is kept in four Eden prefs, in device pixels as
//! GWToolbox's layout file keeps it ([`ClockPlace`]).
//!
//! Source: transcribed from GWToolbox++ `ClockWidget.cpp` (`origin/dev`).

use super::alcohol::{AlcoholFrame, Step, plain};
use super::text_size::gwtb_unit;
use super::widgets::window_frame;
use super::{Control, DrawList, FrameId, FrameView, Rect, Resources, Tree, Unit};

/// The frame name.
pub const FRAME_NAME: &str = "EdenClock";
/// `SetNextWindowSize(ImVec2(250.0f, 90.0f))`, device px.
pub const DEFAULT_SIZE: [u32; 2] = [250, 90];
/// `ImGui::CreateNewWindow`'s first position, device px.
pub const DEFAULT_POS: [u32; 2] = [60, 60];
/// `ClockWidget::Settings::font_size`'s default, px.
pub const DEFAULT_TEXT_PX: u32 = 48;
/// The text's shadow offset, px (`cur.x + 2`).
const SHADOW_PX: f32 = 2.0;
/// `ImGuiStyle::WindowPadding`'s default, px.
const PADDING_PX: f32 = 8.0;
/// The smallest the widget is resized to, px (`ImGui`'s window minimum, 32).
const MIN_PX: f32 = 32.0;

/// Where the widget is, device px: `[x, y, width, height]`.
pub type ClockPlace = [u32; 4];

/// The first-use place: [`DEFAULT_POS`], [`DEFAULT_SIZE`].
pub const DEFAULT_PLACE: ClockPlace = [
    DEFAULT_POS[0],
    DEFAULT_POS[1],
    DEFAULT_SIZE[0],
    DEFAULT_SIZE[1],
];

/// The widget's one frame.
#[derive(Debug, Default)]
struct ClockFrame {
    text: String,
    /// GWToolbox's `font_size`, px.
    text_px: u32,
    /// Bumped when the text changes (the band key).
    generation: u32,
    step: Step,
}

impl Control for ClockFrame {
    fn kind(&self) -> &'static str {
        "eden_clock"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let unit = gwtb_unit(view.scale);
        let pad = PADDING_PX / unit;
        let r = view.rect;
        let inner = Rect::new(
            r.x + pad,
            r.y + pad,
            (r.w - 2.0 * pad).max(0.0),
            (r.h - 2.0 * pad).max(0.0),
        );
        #[allow(clippy::cast_precision_loss, reason = "a pixel size of 1..=48")]
        let px = self.text_px as f32;
        let _ = AlcoholFrame::line(
            out,
            res,
            view,
            &plain(&self.text),
            inner,
            px,
            SHADOW_PX,
            &self.step,
            self.generation,
            super::alcohol::TEXT,
        );
    }
}

/// The open widget.
#[derive(Debug)]
pub struct ClockWidget {
    /// Its frame.
    pub frame: FrameId,
}

/// `px` device pixels in frame units.
#[allow(clippy::cast_precision_loss, reason = "a screen coordinate")]
fn units(px: u32, unit: f32) -> Unit {
    px as f32 / unit
}

impl ClockWidget {
    /// Opens it at `place` (device px; the size GWToolbox px at Normal,
    /// grown with the interface as the text, [`gwtb_unit`]).
    #[must_use]
    pub fn open(tree: &mut Tree, place: ClockPlace) -> Self {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let size_unit = gwtb_unit(tree.scale());
        let [x, y, w, h] = place;
        let [x, y, w, h] = [
            units(x, unit),
            units(y, unit),
            units(w, size_unit),
            units(h, size_unit),
        ];
        // No title bar: the body moves it; the bottom-right grip sizes it.
        let frame = window_frame::add_toolbox_widget(
            tree,
            Rect::new(x, y, w, h),
            Box::new(ClockFrame::default()),
            [MIN_PX / unit; 2],
            FRAME_NAME,
        );
        Self { frame }
    }

    /// Shows `text` at `text_px`.
    pub fn set(&self, tree: &mut Tree, text: &str, text_px: u32) {
        if let Some(f) = tree.control_mut::<ClockFrame>(self.frame)
            && (f.text != text || f.text_px != text_px)
        {
            text.clone_into(&mut f.text);
            f.text_px = text_px;
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// The text it shows.
    #[must_use]
    pub fn text(&self, tree: &mut Tree) -> Option<String> {
        tree.control_mut::<ClockFrame>(self.frame)
            .map(|f| f.text.clone())
    }

    /// Where it is now, device px; `None` while it is being dragged or sized
    /// (the host saves it once the button is up).
    #[must_use]
    pub fn place(&self, tree: &Tree) -> Option<ClockPlace> {
        if tree.has_capture() {
            return None;
        }
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let size_unit = gwtb_unit(tree.scale());
        let r = tree.rect(self.frame)?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a rounded, clamped screen coordinate"
        )]
        let px = |v: Unit, unit: f32| (v * unit).round().max(0.0) as u32;
        Some([
            px(r.x, unit),
            px(r.y, unit),
            px(r.w, size_unit),
            px(r.h, size_unit),
        ])
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::float_cmp,
        reason = "test fixtures; the sizes are whole units"
    )]

    use super::super::GameInput;
    use super::super::scale::{ScaleInputs, UiScale, UiScaleLevel};
    use super::*;

    fn tree(px_per_unit: f32) -> Tree {
        Tree::new(UiScale {
            inputs: ScaleInputs {
                level: UiScaleLevel::Normal,
                text_adjust: 0,
                dpi_step: 0,
                language: 0,
            },
            chrome: 1.0,
            px_per_unit,
            font_unit: 1.0,
            screen: [1280.0 / px_per_unit, 800.0 / px_per_unit],
            device: [1280, 800],
        })
    }

    /// The clock's place and size differ from GWToolbox's: it
    /// opens at `ImGui`'s first place, GWToolbox's first size, in device
    /// pixels at any UI scale; a saved place opens where it was. Catches a
    /// fixed rect or a size in frame units.
    #[test]
    fn opens_at_gwtoolboxs_first_place_and_size_in_pixels() {
        for unit in [1.0, 1.25] {
            let mut t = tree(unit);
            let w = ClockWidget::open(&mut t, DEFAULT_PLACE);
            assert_eq!(t.find_child_by_name(t.root(), FRAME_NAME), Some(w.frame));
            assert_eq!(
                w.place(&t),
                Some([60, 60, 250, 90]),
                "at {unit} px per unit"
            );
            w.close(&mut t);
        }
        let mut t = tree(1.0);
        let w = ClockWidget::open(&mut t, [300, 400, 120, 50]);
        assert_eq!(w.place(&t), Some([300, 400, 120, 50]));
        w.set(&mut t, "12:34", DEFAULT_TEXT_PX);
        assert_eq!(w.text(&mut t).as_deref(), Some("12:34"));
    }

    /// GWToolbox's widget is an `ImGui` window without a title bar: dragged
    /// by its body it moves, by its bottom-right corner it sizes; the place
    /// is reported once the button is up. Catches a widget that does not move
    /// or size, or a place reported mid-drag.
    #[test]
    fn its_body_moves_it_and_its_corner_sizes_it() {
        let mut t = tree(1.0);
        let w = ClockWidget::open(&mut t, DEFAULT_PLACE);
        let drag = |t: &mut Tree, from: [f32; 2], to: [f32; 2]| {
            t.input(GameInput::PointerMoved(from));
            t.input(GameInput::PointerButton {
                pos: from,
                primary: true,
                pressed: true,
            });
            t.input(GameInput::PointerMoved(to));
            let during = w.place(t);
            t.input(GameInput::PointerButton {
                pos: to,
                primary: true,
                pressed: false,
            });
            during
        };
        assert_eq!(
            drag(&mut t, [100.0, 100.0], [200.0, 150.0]),
            None,
            "mid-drag"
        );
        assert_eq!(w.place(&t), Some([160, 110, 250, 90]), "moved");
        assert_eq!(drag(&mut t, [408.0, 198.0], [458.0, 228.0]), None);
        assert_eq!(w.place(&t), Some([160, 110, 300, 120]), "sized");
    }
}
