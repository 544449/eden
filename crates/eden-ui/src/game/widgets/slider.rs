//! The slider.
//!
//! - Slider: track nine-slice 134729 / 205451 `{32, 16}`, thumb whole
//!   image 134730 / 205452 `{32, 32}`. The track is 16 thick, the thumb 32 tall
//!   and 32 wide.

use super::{WHITE, contains};
use crate::game::skin;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameView, KeyEvent, KeyOutcome, Notify, Rect, Resources,
    UiKey, Unit,
};

// ---- slider -------------------------------------------------------------------

/// Track art, enabled / disabled.
pub const SLIDER_TRACK: [u32; 2] = [134_729, 205_451];
/// Thumb art, enabled / disabled.
pub const SLIDER_THUMB: [u32; 2] = [134_730, 205_452];
/// The slider's metrics `{16, 32, 32}`: the track's thickness, the
/// thumb's height and its width.
pub const SLIDER_METRICS: [Unit; 3] = [16.0, 32.0, 32.0];

/// A horizontal slider's native size over `min..=max`: `m = max(metric 0,
/// metric 1)`, `{m · (max − min) / 2, m}`.
pub fn slider_native(min: u32, max: u32) -> [Unit; 2] {
    let m = SLIDER_METRICS[0].max(SLIDER_METRICS[1]);
    #[allow(clippy::cast_precision_loss, reason = "slider ranges are small")]
    let span = max.saturating_sub(min) as Unit;
    [m * span * 0.5, m]
}

/// The track rect: full width, [`SLIDER_METRICS`]`[0]` tall, centred.
pub fn track_rect(r: Rect) -> Rect {
    let h = SLIDER_METRICS[0];
    Rect {
        x: r.x,
        y: r.y + (r.h - h) / 2.0,
        w: r.w,
        h,
    }
}

/// The thumb rect at `value`: `{0, h/2 − m1/2, m2, h/2 + m1/2}` translated
/// by `value × (width − m2)`.
pub fn thumb_rect(r: Rect, value: f32) -> Rect {
    let [_, h, w] = SLIDER_METRICS;
    Rect {
        x: r.x + value.clamp(0.0, 1.0) * (r.w - w).max(0.0),
        y: r.y + (r.h - h) / 2.0,
        w,
        h,
    }
}

/// The value that puts the thumb's left edge `grab` units left of `x`,
/// clamped to 0..=1.
pub fn value_at(r: Rect, x: Unit, grab: Unit) -> f32 {
    let travel = r.w - SLIDER_METRICS[2];
    if travel <= 0.0 {
        return 0.0;
    }
    ((x - grab - r.x) / travel).clamp(0.0, 1.0)
}

/// A slider: a value in 0..=1, set by dragging the thumb or
/// clicking the track.
#[derive(Debug)]
pub struct Slider {
    value: f32,
    /// While dragging: the pointer's offset from the thumb's left edge.
    grab: Option<Unit>,
    /// `max − min`: an arrow key moves one of these; 0, no key moves it.
    steps: u32,
}

impl Slider {
    /// A slider at `value` (clamped).
    pub fn new(value: f32) -> Self {
        Self {
            value: value.clamp(0.0, 1.0),
            grab: None,
            steps: 0,
        }
    }

    /// Sets the range's step count (`max − min`) the arrow keys move by.
    pub fn set_steps(&mut self, steps: u32) {
        self.steps = steps;
    }

    /// The value, 0..=1.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Sets the value (clamped).
    pub fn set_value(&mut self, value: f32) {
        self.value = value.clamp(0.0, 1.0);
    }

    /// A press at `p`: on the thumb it grabs it; on the track the thumb jumps
    /// to centre on the pointer and is grabbed there, no paging.
    pub fn press(&mut self, r: Rect, p: [Unit; 2]) {
        let thumb = thumb_rect(r, self.value);
        let grab = if contains(thumb, p) {
            p[0] - thumb.x
        } else {
            SLIDER_METRICS[2] / 2.0
        };
        self.grab = Some(grab);
        self.value = value_at(r, p[0], grab);
    }

    /// The pointer moved to `p` while pressed.
    pub fn drag(&mut self, r: Rect, p: [Unit; 2]) {
        if let Some(grab) = self.grab {
            self.value = value_at(r, p[0], grab);
        }
    }

    /// The press ended.
    pub fn release(&mut self) {
        self.grab = None;
    }
}

impl Control for Slider {
    fn kind(&self) -> &'static str {
        "slider"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let i = usize::from(!view.enabled);
        let track = SLIDER_TRACK.get(i).copied().unwrap_or(SLIDER_TRACK[0]);
        let thumb = SLIDER_THUMB.get(i).copied().unwrap_or(SLIDER_THUMB[0]);
        let scale = view.scale;
        skin::nine_slice(
            out,
            res,
            track,
            track_rect(view.rect),
            scale,
            WHITE,
            Blend::Alpha,
        );
        skin::image(
            out,
            res,
            thumb,
            None,
            thumb_rect(view.rect, self.value),
            scale,
            WHITE,
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !view.enabled {
            self.release();
            return None;
        }
        // A press or a drag that moved the thumb notifies at once; the
        // release notifies too. The client tells press, drag and release apart;
        // Eden's one `Activated` stands for all three.
        let before = self.value;
        match ev {
            // Press is frame-local.
            FrameEvent::Press(p) => self.press(view.rect, [view.rect.x + p[0], view.rect.y + p[1]]),
            FrameEvent::Release { .. } => {
                self.release();
                return Some(Notify::Activated(view.id));
            }
            FrameEvent::Drag(p) => self.drag(view.rect, p),
            FrameEvent::Enter | FrameEvent::Leave => {}
        }
        #[allow(clippy::float_cmp, reason = "an unchanged value is bit-equal")]
        let moved = self.value != before;
        moved.then_some(Notify::Activated(view.id))
    }

    /// Down / Right step one on, Left / Up one back (clamped); any other key goes
    /// on (Tab). A moved thumb notifies as a drag does.
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed || !view.enabled || self.steps == 0 {
            return KeyOutcome::Ignored;
        }
        #[allow(clippy::cast_precision_loss, reason = "slider ranges are small")]
        let step = 1.0 / self.steps as f32;
        let before = self.value;
        match ev.key {
            UiKey::Down | UiKey::Right => self.set_value(before + step),
            UiKey::Left | UiKey::Up => self.set_value(before - step),
            _ => return KeyOutcome::Ignored,
        }
        #[allow(clippy::float_cmp, reason = "an unchanged value is bit-equal")]
        let moved = self.value != before;
        KeyOutcome::Consumed(moved.then_some(Notify::Activated(view.id)))
    }
}
