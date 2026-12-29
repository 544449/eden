//! The root frame's caption buttons: `BtnMin`, `BtnRestore`, `BtnExit`.
//!
//! | Rule | Here |
//! |---|---|
//! | Three 20 × 20 frames, top right: min / restore / exit | [`CaptionButton::rect`] |
//! | Shown iff not mobile and (fullscreen or borderless) | [`shown`] |
//! | One 128 × 32 sheet of six 21 × 21 cells, normal and pushed per button | [`SHEET`] |
//! | Pushed while held down over itself; no hover art | [`CaptionButtons`] |
//! | A click is a release over the pressed button | [`CaptionButtons::release`] |
//!
//! **What each click does is the host's**, and Eden's differs from the
//! client's: `BtnRestore` toggles maximise (the client leaves borderless or
//! fullscreen for a decorated window) and `BtnExit` asks the window's close
//! path (the client quits at once).
//!
//! These are drawn and hit-tested by the host over its game-UI layer, not built as
//! frames in a content's tree: every game-UI host's tree is its content's, and the
//! root that owns these in the client is the window's.

use crate::game::{Blend, DrawList, Rect, Resources, UiScale, Unit};

/// The button sheet, the archive file id.
pub const SHEET: u32 = 143_762;
/// The sheet's size, texels.
pub const SHEET_SIZE: [f32; 2] = [128.0, 32.0];
/// One cell, texels; the six lie in one row at `x = 21 · i`.
pub const CELL: f32 = 21.0;

/// `[UiRoot]`'s `DefSize` width, units.
const FORM_WIDTH: Unit = 1024.0;
/// Each button's size, units (`[UiRoot]` fields 2 and 3).
pub const BUTTON: Unit = 20.0;

/// One of the three.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptionButton {
    /// `BtnMin`.
    Minimise,
    /// `BtnRestore`. **Eden: maximise / restore** (module docs).
    Restore,
    /// `BtnExit`.
    Close,
}

impl CaptionButton {
    /// Left to right, as `[UiRoot]` places them.
    pub const ALL: [Self; 3] = [Self::Minimise, Self::Restore, Self::Close];

    /// The form row's name.
    pub const fn form_name(self) -> &'static str {
        match self {
            Self::Minimise => "BtnMin",
            Self::Restore => "BtnRestore",
            Self::Close => "BtnExit",
        }
    }

    /// The form row's `x` (`[UiRoot]`, `DefSize` 1024).
    const fn form_x(self) -> Unit {
        match self {
            Self::Minimise => 964.0,
            Self::Restore => 984.0,
            Self::Close => 1004.0,
        }
    }

    /// The frame in root units on a root of `screen` units: anchored top
    /// right, so `x = W + x_form − 1024`, `y = 0`, 20 × 20.
    pub fn rect(self, screen: [Unit; 2]) -> Rect {
        Rect::new(screen[0] + self.form_x() - FORM_WIDTH, 0.0, BUTTON, BUTTON)
    }

    /// The sheet cell: `pushed + (Restore 2 | Minimise 4 | Close 0)`.
    pub const fn cell(self, pushed: bool) -> u32 {
        match (self, pushed) {
            (Self::Close, false) => 0,
            (Self::Close, true) => 1,
            (Self::Restore, false) => 2,
            (Self::Restore, true) => 3,
            (Self::Minimise, false) => 4,
            (Self::Minimise, true) => 5,
        }
    }

    /// The cell's texel rect in the sheet as `[u0, v0, u1, v1]`.
    pub fn uv(self, pushed: bool) -> [f32; 4] {
        #[allow(clippy::cast_precision_loss, reason = "a cell index, 0..=5")]
        let x = self.cell(pushed) as f32 * CELL;
        [
            x / SHEET_SIZE[0],
            0.0,
            (x + CELL) / SHEET_SIZE[0],
            CELL / SHEET_SIZE[1],
        ]
    }

    /// The button under `p` (root units), by the client's hit rule
    /// ([`Rect::hit`]).
    pub fn at(p: [Unit; 2], screen: [Unit; 2]) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.rect(screen).hit(p))
    }
}

/// The three's width from the root's right edge
/// (`[UiRoot]` `DefSize` 1024 − `BtnMin` 964): what a top-right frame
/// moves left by while they show (OURS).
pub const fn span() -> Unit {
    FORM_WIDTH - CaptionButton::Minimise.form_x()
}

/// Whether the three show: `!mobile && (fullscreen || borderless)` in the
/// client. **Eden has no fullscreen mode**, so: borderless, and not mobile.
pub const fn shown(borderless: bool, mobile: bool) -> bool {
    !mobile && borderless
}

/// The three buttons' press state: which one is held, and whether the
/// pointer is still over it (drawn pushed only then).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptionButtons {
    held: Option<CaptionButton>,
    over: bool,
}

impl CaptionButtons {
    /// A primary press at `p`: takes it (and the pointer until its release)
    /// when it lands on a button.
    pub fn press(&mut self, p: [Unit; 2], screen: [Unit; 2]) -> bool {
        self.held = CaptionButton::at(p, screen);
        self.over = self.held.is_some();
        self.over
    }

    /// The pointer moved to `p` while a button is held.
    pub fn moved(&mut self, p: [Unit; 2], screen: [Unit; 2]) {
        if let Some(held) = self.held {
            self.over = held.rect(screen).hit(p);
        }
    }

    /// The primary release at `p`: the click, when it is over the button
    /// that was pressed. Ends the hold either way.
    pub fn release(&mut self, p: [Unit; 2], screen: [Unit; 2]) -> Option<CaptionButton> {
        let held = self.held.take()?;
        self.over = false;
        held.rect(screen).hit(p).then_some(held)
    }

    /// The release will not come (the window lost the focus).
    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Whether a press is held (the pointer belongs to the buttons).
    pub const fn captured(&self) -> bool {
        self.held.is_some()
    }

    /// Whether `button` draws pushed.
    pub fn pushed(&self, button: CaptionButton) -> bool {
        self.over && self.held == Some(button)
    }

    /// Draws the three over whatever `out` holds, at `scale`. Nothing when
    /// the sheet cannot be read.
    pub fn draw(&self, scale: &UiScale, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, _)) = res.image(SHEET) else {
            return;
        };
        for button in CaptionButton::ALL {
            let rect = scale.to_device(button.rect(scale.screen));
            out.push_quad(
                rect,
                button.uv(self.pushed(button)),
                tex,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "multiples of 20 and of 1/128: exact in f32"
)]
mod tests {
    use super::{BUTTON, CaptionButton, CaptionButtons, SHEET, shown};
    use crate::game::ui_art::UiImage;
    use crate::game::{Blend, DeviceRect, DrawList, ScaleInputs, UiScale, UiScaleLevel};
    use std::sync::Arc;

    const SCREEN: [f32; 2] = [1280.0, 800.0];

    /// The client's predicate, without fullscreen: borderless and not mobile.
    ///
    /// Fails if `shown` returns `!mobile` (shown when not borderless).
    #[test]
    fn shown_iff_borderless_and_not_mobile() {
        assert!(shown(true, false));
        assert!(
            !shown(false, false),
            "a decorated window has the OS buttons"
        );
        assert!(!shown(true, true));
        assert!(!shown(false, true));
    }

    /// `[UiRoot]`: flush in the top-right corner, min / restore / exit left
    /// to right, 20 units each.
    ///
    /// Fails if minimise and close are swapped in `form_x`: the corner is the
    /// minimise button.
    #[test]
    fn the_three_sit_in_the_top_right_corner_in_the_forms_order() {
        let [min, restore, close] = CaptionButton::ALL.map(|b| b.rect(SCREEN));
        assert_eq!(CaptionButton::ALL[2], CaptionButton::Close);
        assert_eq!((close.x, close.right()), (SCREEN[0] - BUTTON, SCREEN[0]));
        assert_eq!(restore.right(), close.x);
        assert_eq!(min.right(), restore.x);
        assert_eq!(min.x, SCREEN[0] - 3.0 * BUTTON);
        for r in [min, restore, close] {
            assert_eq!((r.y, r.w, r.h), (0.0, BUTTON, BUTTON));
        }
    }

    /// The hit at each button's edges by the client's rule (`x` half-open,
    /// `y` in `(top, bottom]`): one unit outside is not a button.
    ///
    /// Fails if `at` hits by `x` only: a point below the buttons hits.
    #[test]
    fn a_point_one_unit_outside_is_no_button() {
        let close = CaptionButton::Close.rect(SCREEN);
        let min = CaptionButton::Minimise.rect(SCREEN);
        let at = |x, y| CaptionButton::at([x, y], SCREEN);
        assert_eq!(at(close.x, 10.0), Some(CaptionButton::Close));
        assert_eq!(at(close.x - 1.0, 10.0), Some(CaptionButton::Restore));
        assert_eq!(at(min.x, 10.0), Some(CaptionButton::Minimise));
        assert_eq!(at(min.x - 1.0, 10.0), None);
        assert_eq!(at(close.right() - 0.5, BUTTON), Some(CaptionButton::Close));
        assert_eq!(at(close.right() - 0.5, BUTTON + 1.0), None);
        assert_eq!(at(close.right(), 10.0), None);
        // Adversarial: off-screen and not-a-number points.
        assert_eq!(at(-5.0, 10.0), None);
        assert_eq!(at(f32::NAN, 10.0), None);
        assert_eq!(at(close.x, f32::NAN), None);
    }

    /// A click is a press and a release on the same button; dragging off
    /// releases nothing, and the press draws pushed only while over.
    ///
    /// Fails if `release` returns the held button wherever it is released: the
    /// drag-off clicks.
    #[test]
    fn a_click_is_a_press_and_release_on_the_same_button() {
        let close = CaptionButton::Close.rect(SCREEN);
        let on = [close.x + 5.0, 10.0];
        let off = [close.x + 5.0, 40.0];
        let mut b = CaptionButtons::default();
        assert!(b.press(on, SCREEN));
        assert!(b.pushed(CaptionButton::Close));
        assert_eq!(b.release(on, SCREEN), Some(CaptionButton::Close));
        assert!(!b.captured());

        assert!(b.press(on, SCREEN));
        b.moved(off, SCREEN);
        assert!(!b.pushed(CaptionButton::Close), "drawn up while off");
        assert!(b.captured(), "the press still holds the pointer");
        assert_eq!(b.release(off, SCREEN), None);

        // Pressed on one, released on its neighbour: no click.
        let restore = CaptionButton::Restore.rect(SCREEN);
        assert!(b.press(on, SCREEN));
        assert_eq!(b.release([restore.x + 5.0, 10.0], SCREEN), None);

        // Adversarial: a release with no press, and a press off the buttons.
        assert_eq!(b.release(on, SCREEN), None);
        assert!(!b.press(off, SCREEN));
        assert!(!b.captured());
        b.press(on, SCREEN);
        b.cancel();
        assert_eq!(b.release(on, SCREEN), None);
    }

    /// The sheet's cells: exit 0/1, restore 2/3, min 4/5.
    ///
    /// Fails if the restore/min bases are swapped.
    #[test]
    fn each_button_draws_its_cell_of_the_sheet() {
        assert_eq!(CaptionButton::Close.cell(false), 0);
        assert_eq!(CaptionButton::Close.cell(true), 1);
        assert_eq!(CaptionButton::Restore.cell(false), 2);
        assert_eq!(CaptionButton::Restore.cell(true), 3);
        assert_eq!(CaptionButton::Minimise.cell(false), 4);
        assert_eq!(CaptionButton::Minimise.cell(true), 5);
        assert_eq!(
            CaptionButton::Minimise.uv(true),
            [105.0 / 128.0, 0.0, 1.0 - 2.0 / 128.0, 21.0 / 32.0]
        );
    }

    /// Two device pixels per unit on a 1280 × 800 window.
    fn scale() -> UiScale {
        UiScale {
            inputs: ScaleInputs::desktop(UiScaleLevel::Normal),
            chrome: 2.0,
            px_per_unit: 2.0,
            font_unit: 0.5,
            screen: [640.0, 400.0],
            device: [1280, 800],
        }
    }

    /// Drawn: three alpha quads at the scaled rects; nothing without the
    /// sheet.
    #[test]
    fn the_buttons_draw_from_the_sheet_and_not_without_it() {
        let scale = scale();
        let clip = DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 800.0,
        };
        let mut res = crate::game::test_support::resources();
        let mut out = DrawList::new(clip);
        CaptionButtons::default().draw(&scale, &mut out, &mut res);
        assert!(out.draws().is_empty(), "no sheet, no draw");

        res.insert_image(UiImage {
            file_id: SHEET,
            width: 128,
            height: 32,
            rgba: Arc::from(vec![0xff_u8; 128 * 32 * 4]),
        });
        let mut out = DrawList::new(clip);
        CaptionButtons::default().draw(&scale, &mut out, &mut res);
        let draws = out.draws();
        assert_eq!(draws.len(), 1, "one texture, one blend: one mesh");
        assert_eq!(draws[0].blend, Blend::Alpha);
        assert_eq!(draws[0].mesh.vertices.len(), 12, "three quads");
        let xs = draws[0].mesh.vertices.iter().map(|v| v.pos.x);
        let (left, right) = xs.fold((f32::MAX, f32::MIN), |(l, r), x| (l.min(x), r.max(x)));
        // 3 × 20 units at 2 px each, flush right (the scale's half-pixel
        // bias aside).
        assert!((right - 1280.0).abs() < 1.0, "flush right: {right}");
        assert!(
            (right - left - 120.0).abs() < 0.01,
            "120 px wide: {left}..{right}"
        );
    }
}
