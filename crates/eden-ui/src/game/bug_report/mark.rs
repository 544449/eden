//! The bug report's mark: a point or a rectangle on the grabbed frame, in
//! its physical pixels; the full-screen overlay that takes it (the grabbed
//! frame shown at the screen's size, so the mark lands exactly on the
//! archived picture whatever the camera did since), and the preview that
//! shows it in the window.

use super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, KeyEvent, KeyOutcome,
    MouseButton, Notify, Rect, Resources, TextureRef, UiKey, Unit,
};

/// A press and release closer than this (units) is a click: a point.
pub const CLICK_SLOP: Unit = 4.0;
/// The mark's line width, units.
const LINE_W: Unit = 2.0;
/// A point's cross arm, units.
const CROSS_ARM: Unit = 8.0;
/// The mark's colour, straight RGBA.
const MARK_COLOUR: [u8; 4] = [255, 48, 48, 255];

/// A mark on the grabbed frame, its physical pixels (top-left origin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A click: one pixel.
    Point([u32; 2]),
    /// A drag: `[x0, y0, x1, y1]`, `x0 < x1`, `y0 < y1`, the far edges
    /// excluded.
    Rect([u32; 4]),
}

/// The frame pixel under `local` (units from the top-left of a `size` area
/// showing a frame of `extent` pixels), clamped into the frame.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a position clamped into the frame's pixels"
)]
pub fn frame_pixel(local: [Unit; 2], size: [Unit; 2], extent: [u32; 2]) -> [u32; 2] {
    let axis = |v: Unit, s: Unit, e: u32| -> u32 {
        if s <= 0.0 || e == 0 {
            return 0;
        }
        ((v / s * e as f32).floor().max(0.0) as u32).min(e.saturating_sub(1))
    };
    [
        axis(local[0], size[0], extent[0]),
        axis(local[1], size[1], extent[1]),
    ]
}

/// The mark a press at `from` and a release at `to` (both local units of a
/// `size` area showing an `extent` frame) make: a point under the release
/// within [`CLICK_SLOP`], else the rectangle they span.
#[must_use]
pub fn mark_from_drag(from: [Unit; 2], to: [Unit; 2], size: [Unit; 2], extent: [u32; 2]) -> Mark {
    if (to[0] - from[0]).hypot(to[1] - from[1]) < CLICK_SLOP {
        return Mark::Point(frame_pixel(to, size, extent));
    }
    let a = frame_pixel(from, size, extent);
    let b = frame_pixel(to, size, extent);
    Mark::Rect([
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]).saturating_add(1),
        a[1].max(b[1]).saturating_add(1),
    ])
}

/// The largest rect of the frame's aspect centred in `area`.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "frame pixels")]
pub fn fit(area: Rect, extent: [u32; 2]) -> Rect {
    if extent[0] == 0 || extent[1] == 0 {
        return area;
    }
    let s = (area.w / extent[0] as f32).min(area.h / extent[1] as f32);
    let (w, h) = (extent[0] as f32 * s, extent[1] as f32 * s);
    Rect::new(
        area.x + (area.w - w) * 0.5,
        area.y + (area.h - h) * 0.5,
        w,
        h,
    )
}

/// Where `mark` lies over `image` (units) showing an `extent` frame: a
/// point as a zero-size rect at its pixel's centre, a rectangle as its
/// span.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "frame pixels")]
pub fn mark_rect(image: Rect, extent: [u32; 2], mark: Mark) -> Rect {
    let sx = image.w / extent[0].max(1) as f32;
    let sy = image.h / extent[1].max(1) as f32;
    match mark {
        Mark::Point([x, y]) => Rect::new(
            image.x + (x as f32 + 0.5) * sx,
            image.y + (y as f32 + 0.5) * sy,
            0.0,
            0.0,
        ),
        Mark::Rect([x0, y0, x1, y1]) => Rect::new(
            image.x + x0 as f32 * sx,
            image.y + y0 as f32 * sy,
            x1.saturating_sub(x0) as f32 * sx,
            y1.saturating_sub(y0) as f32 * sy,
        ),
    }
}

/// Draws `r` (units) as the mark: a rectangle's outline, or a cross for a
/// zero-size rect.
fn draw_mark(view: &FrameView<'_>, out: &mut DrawList, res: &Resources, r: Rect) {
    let bars = if r.w <= 0.0 && r.h <= 0.0 {
        [
            Rect::new(r.x - CROSS_ARM, r.y - LINE_W * 0.5, 2.0 * CROSS_ARM, LINE_W),
            Rect::new(r.x - LINE_W * 0.5, r.y - CROSS_ARM, LINE_W, 2.0 * CROSS_ARM),
            Rect::default(),
            Rect::default(),
        ]
    } else {
        [
            Rect::new(r.x, r.y, r.w, LINE_W),
            Rect::new(r.x, r.y + r.h - LINE_W, r.w, LINE_W),
            Rect::new(r.x, r.y, LINE_W, r.h),
            Rect::new(r.x + r.w - LINE_W, r.y, LINE_W, r.h),
        ]
    };
    for bar in bars.into_iter().filter(|b| b.w > 0.0 && b.h > 0.0) {
        out.push_quad(
            view.scale.to_device(bar),
            [0.0, 0.0, 1.0, 1.0],
            res.white(),
            MARK_COLOUR,
            Blend::Alpha,
        );
    }
}

/// Draws texture `tex` (an `extent` frame) fitted into `area`; returns where.
fn draw_frame(
    view: &FrameView<'_>,
    out: &mut DrawList,
    tex: TextureRef,
    area: Rect,
    extent: [u32; 2],
) -> Rect {
    let image = fit(area, extent);
    out.push_quad(
        view.scale.to_device(image),
        [0.0, 0.0, 1.0, 1.0],
        tex,
        [255; 4],
        Blend::Opaque,
    );
    image
}

/// The window's preview: the grabbed frame (a scaled copy) and the mark.
#[derive(Debug)]
pub struct Preview {
    tex: Option<TextureRef>,
    /// The grabbed frame's pixels (the mark's space).
    extent: [u32; 2],
    mark: Option<Mark>,
}

impl Preview {
    /// The preview of an `extent` frame shown from `tex` (none: blank).
    #[must_use]
    pub fn new(tex: Option<TextureRef>, extent: [u32; 2]) -> Self {
        Self {
            tex,
            extent,
            mark: None,
        }
    }

    /// Shows `mark`.
    pub fn set_mark(&mut self, mark: Option<Mark>) {
        self.mark = mark;
    }

    /// Its texture, to free with the window.
    #[must_use]
    pub fn texture(&self) -> Option<TextureRef> {
        self.tex
    }
}

impl Control for Preview {
    fn kind(&self) -> &'static str {
        "bug_report_preview"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(tex) = self.tex else {
            return;
        };
        let image = draw_frame(view, out, tex, view.rect, self.extent);
        if let Some(mark) = self.mark {
            draw_mark(view, out, res, mark_rect(image, self.extent, mark));
        }
    }
}

/// The marking overlay: the grabbed frame over the whole screen. A click
/// marks a point, a drag a rectangle; Esc or a right press cancels. Either
/// way it notifies `Activated` once, and [`Self::take`] has the answer.
#[derive(Debug)]
pub struct MarkOverlay {
    tex: TextureRef,
    extent: [u32; 2],
    /// The press and the pointer since, local units.
    drag: Option<([Unit; 2], [Unit; 2])>,
    /// `Some(None)`: cancelled.
    #[allow(clippy::option_option, reason = "not answered / cancelled / a mark")]
    result: Option<Option<Mark>>,
}

impl MarkOverlay {
    /// The overlay showing `tex`, an `extent` frame.
    #[must_use]
    pub fn new(tex: TextureRef, extent: [u32; 2]) -> Self {
        Self {
            tex,
            extent,
            drag: None,
            result: None,
        }
    }

    /// The answer: `Some(Some(mark))`, `Some(None)` cancelled, `None` not yet.
    pub fn take(&mut self) -> Option<Option<Mark>> {
        self.result.take()
    }

    /// Its texture, to free when it closes.
    #[must_use]
    pub fn texture(&self) -> TextureRef {
        self.tex
    }

    fn cancel(&mut self, view: &FrameView<'_>) -> Notify {
        self.drag = None;
        self.result = Some(None);
        Notify::Activated(view.id)
    }
}

impl Control for MarkOverlay {
    fn kind(&self) -> &'static str {
        "bug_report_mark"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // Stretched over the screen as the window showed it.
        out.push_quad(
            view.scale.to_device(view.rect),
            [0.0, 0.0, 1.0, 1.0],
            self.tex,
            [255; 4],
            Blend::Opaque,
        );
        if let Some((a, b)) = self.drag {
            let r = Rect::new(
                view.rect.x + a[0].min(b[0]),
                view.rect.y + a[1].min(b[1]),
                (b[0] - a[0]).abs(),
                (b[1] - a[1]).abs(),
            );
            let r = if r.w.hypot(r.h) < CLICK_SLOP {
                Rect::new(view.rect.x + b[0], view.rect.y + b[1], 0.0, 0.0)
            } else {
                r
            };
            draw_mark(view, out, res, r);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                self.drag = Some((local, local));
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some((_, b)) = self.drag.as_mut() {
                    *b = [abs[0] - view.rect.x, abs[1] - view.rect.y];
                }
                None
            }
            FrameEvent::Release { .. } => {
                let (a, b) = self.drag.take()?;
                let size = [view.rect.w, view.rect.h];
                self.result = Some(Some(mark_from_drag(a, b, size, self.extent)));
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (ev.pressed && ev.button == MouseButton::Secondary).then(|| self.cancel(view))
    }

    fn focusable(&self) -> bool {
        true
    }

    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if ev.pressed && ev.key == UiKey::Escape {
            return KeyOutcome::Consumed(Some(self.cancel(view)));
        }
        KeyOutcome::Ignored
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}
