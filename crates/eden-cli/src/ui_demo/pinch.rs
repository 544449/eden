//! Two-finger pinch as steps (mobile): fingers apart = +1, together = -1,
//! one step per [`STEP_OUT`] change of their distance, or its inverse. The
//! pregame steps the interface size with it (`Command::ScaleUp` / `ScaleDown`).

/// The distance ratio that is one interface-size step up.
pub(crate) const STEP_OUT: f32 = 1.25;
/// The distance ratio that is one wheel notch (the world: map, camera).
pub(crate) const NOTCH_OUT: f32 = 1.1;

#[derive(Debug)]
pub(crate) struct Pinch {
    touches: Vec<(u64, [f32; 2])>,
    /// The distance the next step is measured from, while two fingers are down.
    base: Option<f32>,
    /// One step's distance ratio (its inverse is one step down).
    step: f32,
    /// A pinch began and a finger of it is still down: the left button
    /// egui-winit makes of its first finger is no press.
    pinching: bool,
}

impl Default for Pinch {
    fn default() -> Self {
        Self::with_step(STEP_OUT)
    }
}

/// One frame's pinch outcome.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct PinchSteps {
    /// Net steps (positive: apart).
    pub(crate) steps: i32,
    /// A second finger came down this frame: the one-finger press is not a click.
    pub(crate) began: bool,
    /// The two fingers' midpoint (egui points) after the last step.
    pub(crate) mid: Option<[f32; 2]>,
}

impl Pinch {
    pub(crate) const fn with_step(step: f32) -> Self {
        Self {
            touches: Vec::new(),
            base: None,
            step,
            pinching: false,
        }
    }

    /// [`Self::feed`], and the world's rule: a pinch is no click. From the
    /// frame a second finger comes down until every finger is up, the left
    /// presses and releases egui-winit makes of the first finger are dropped
    /// (no click-walk, no click-hold).
    pub(crate) fn feed_dropping_presses(&mut self, events: &mut Vec<egui::Event>) -> PinchSteps {
        let out = self.feed(events);
        self.pinching |= out.began;
        if self.pinching {
            events.retain(|event| !matches!(event, egui::Event::PointerButton { .. }));
        }
        if self.touches.is_empty() {
            self.pinching = false;
        }
        out
    }

    pub(crate) fn feed(&mut self, events: &[egui::Event]) -> PinchSteps {
        let mut out = PinchSteps::default();
        for event in events {
            let egui::Event::Touch { id, phase, pos, .. } = *event else {
                continue;
            };
            let at = [pos.x, pos.y];
            match phase {
                egui::TouchPhase::Start | egui::TouchPhase::Move => {
                    match self.touches.iter_mut().find(|(t, _)| *t == id.0) {
                        Some(slot) => slot.1 = at,
                        None => self.touches.push((id.0, at)),
                    }
                }
                egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                    self.touches.retain(|(t, _)| *t != id.0);
                }
            }
            let [(_, a), (_, b)] = self.touches.as_slice() else {
                self.base = None;
                continue;
            };
            let d = (a[0] - b[0]).hypot(a[1] - b[1]);
            out.mid = Some([a[0].midpoint(b[0]), a[1].midpoint(b[1])]);
            match self.base {
                None => {
                    self.base = Some(d);
                    out.began = true;
                }
                Some(base) if base > 0.0 && d / base >= self.step => {
                    out.steps = out.steps.saturating_add(1);
                    self.base = Some(d);
                }
                Some(base) if base > 0.0 && d * self.step <= base => {
                    out.steps = out.steps.saturating_sub(1);
                    self.base = Some(d);
                }
                Some(_) => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u64, phase: egui::TouchPhase, x: f32) -> egui::Event {
        egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(id),
            phase,
            pos: egui::pos2(x, 100.0),
            force: None,
        }
    }

    #[test]
    fn apart_steps_up_together_steps_down_one_finger_never() {
        use egui::TouchPhase::{End, Move, Start};
        let mut p = Pinch::default();
        assert_eq!(
            p.feed(&[touch(1, Start, 100.0), touch(1, Move, 300.0)])
                .steps,
            0
        );
        let began = p.feed(&[touch(2, Start, 200.0)]);
        assert!(began.began);
        // 100 apart, then 130 (1.3x): up one; then 60 (0.46x): down one.
        assert_eq!(p.feed(&[touch(2, Move, 170.0)]).steps, 1);
        assert_eq!(p.feed(&[touch(2, Move, 240.0)]).steps, -1);
        assert_eq!(
            p.feed(&[touch(2, End, 240.0), touch(1, Move, 0.0)]).steps,
            0
        );
        let last = p.feed(&[touch(1, End, 0.0)]);
        assert_eq!((last.steps, last.began), (0, false));
    }

    fn button(pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::pos2(100.0, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A pinch in the world is no click: the first finger's press (replayed
    /// with the second finger's touch) and its later release are dropped, and
    /// a tap after the pinch presses again.
    #[test]
    fn a_pinch_sends_no_left_press() {
        use egui::TouchPhase::{End, Move, Start};
        let mut p = Pinch::with_step(NOTCH_OUT);
        let mut down = vec![touch(1, Start, 100.0), button(true), touch(2, Start, 200.0)];
        assert!(p.feed_dropping_presses(&mut down).began);
        assert_eq!(down.len(), 2, "the press is dropped: {down:?}");
        let mut lift = vec![touch(2, End, 260.0), touch(1, Move, 90.0)];
        p.feed_dropping_presses(&mut lift);
        let mut last = vec![touch(1, End, 90.0), button(false), egui::Event::PointerGone];
        p.feed_dropping_presses(&mut last);
        assert_eq!(last.len(), 2, "the release is dropped: {last:?}");
        let mut tap = vec![touch(1, Start, 50.0), button(true)];
        p.feed_dropping_presses(&mut tap);
        assert_eq!(tap.len(), 2, "a later tap presses");
    }
}
