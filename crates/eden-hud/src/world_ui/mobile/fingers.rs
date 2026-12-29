//! The mobile interface's fingers: each one goes to the movement stick, the
//! camera's swipe zone or the pointer the interface and the world read.
//! Called with a frame's events before anything else reads them, and only
//! while the mobile interface is on.

use egui::{Event, PointerButton, Pos2, TouchPhase};

use eden_ui::game::mobile_hud::stick::{Finger, Stick, Swipe, swipe_length};

/// The stick's area: the left part of the window, its whole height.
pub const STICK_WIDTH: f32 = 0.3;
/// The swipe zone's share of the height, from the top, right of the stick's.
const SWIPE_HEIGHT: f32 = 0.8;
/// How far a finger on the swipe zone moves before it is the camera's look,
/// not a tap or a hold: in points, which are dp on Android (8 dp, the
/// system's own touch slop).
const TOUCH_SLOP: f32 = 8.0;

/// The window a frame's events are in, in the events' own points.
pub(crate) struct Window<'a> {
    /// Its size.
    pub size: [f32; 2],
    /// One inch.
    pub inch: f32,
    /// One interface unit.
    pub unit: f32,
    /// The stick's radius.
    pub radius: f32,
    /// Whether no part of the interface is at a point.
    pub free: &'a dyn Fn([f32; 2]) -> bool,
    /// The world's next click places a flag: a tap on the stick's area is one.
    pub placing: bool,
    /// The pointer's finger scrolls a list: a new finger starts nothing.
    pub swiping: bool,
    /// Milliseconds on a clock that only goes forward.
    pub now_ms: f64,
}

impl Window<'_> {
    fn on_stick(&self, at: [f32; 2]) -> bool {
        at[0] < self.size[0] * STICK_WIDTH && (self.free)(at)
    }

    fn on_swipe(&self, at: [f32; 2]) -> bool {
        at[0] >= self.size[0] * STICK_WIDTH
            && at[1] < self.size[1] * SWIPE_HEIGHT
            && (self.free)(at)
    }
}

/// Who has which finger.
#[derive(Debug, Default)]
pub(crate) struct Fingers {
    stick: Stick,
    swipe: Swipe,
    /// The touch that is the pointer: the first on neither.
    pointer: Option<u64>,
    /// The touches on the swipe zone, which the pinch reads too.
    zone: Vec<u64>,
    /// The device of the zone's last touch (a hold's cancel names it).
    zone_device: Option<egui::TouchDeviceId>,
    /// The last frame's clock, ms.
    last_ms: f64,
}

/// What a frame's fingers did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Moves {
    /// The camera's look, the mouse look's units, `y` up.
    pub look: [f32; 2],
    /// A double tap on the stick: autorun on.
    pub autorun: bool,
}

impl Fingers {
    /// The stick.
    pub(crate) const fn stick(&self) -> &Stick {
        &self.stick
    }

    /// Takes the fingers of the stick and the swipe zone out of a frame's
    /// `events`. What is left reads as if the other fingers were the only
    /// ones.
    pub(crate) fn feed(&mut self, events: &mut Vec<Event>, window: &Window<'_>) -> Moves {
        #[allow(clippy::cast_possible_truncation, reason = "one frame's seconds")]
        let dt = ((window.now_ms - self.last_ms) / 1000.0) as f32;
        self.last_ms = window.now_ms;
        let held = self.swipe.advance(dt);
        let frame = std::mem::take(events);
        if let Some((id, at)) = held {
            self.hold(id, at, events);
        }
        let mut out = Moves::default();
        // The pointer events the window library made of the last touch
        // follow it: they are its first finger's, whoever has it here.
        let mut touched: Option<Pos2> = None;
        for event in frame {
            match event {
                Event::Touch { id, phase, pos, .. } => {
                    touched = Some(pos);
                    let at = [pos.x, pos.y];
                    match phase {
                        TouchPhase::Start => self.down(id.0, at, event, events, window),
                        TouchPhase::Move => {
                            if self.stick.holds(Finger::Touch(id.0)) {
                                self.stick.moved(Finger::Touch(id.0), at);
                            } else {
                                let length =
                                    swipe_length(window.size[0].min(window.size[1]) / window.inch);
                                let was = self.swipe.swiping();
                                let [x, y] =
                                    self.swipe.moved(id.0, at, TOUCH_SLOP, length * window.inch);
                                if !was && self.swipe.swiping() {
                                    note("look");
                                }
                                out.look = [out.look[0] + x, out.look[1] + y];
                                if self.pointer == Some(id.0) {
                                    events.push(Event::PointerMoved(pos));
                                } else if self.zone.contains(&id.0) {
                                    events.push(event);
                                }
                            }
                        }
                        TouchPhase::End | TouchPhase::Cancel => {
                            let lifted = phase == TouchPhase::End;
                            let touch = Finger::Touch(id.0);
                            if lifted && self.tapped(touch, events, window) {
                                events.push(Event::PointerGone);
                            } else if self.stick.holds(touch) {
                                out.autorun |= self.stick.release(touch, lifted, window.now_ms);
                            } else if self.pointer == Some(id.0) {
                                self.pointer = None;
                                if lifted {
                                    events.push(press(pos, false));
                                }
                                events.push(Event::PointerGone);
                            } else if self.zone.contains(&id.0) {
                                self.zone.retain(|&z| z != id.0);
                                events.push(event);
                                let click = self.swipe.release(id.0, lifted);
                                if let Some([x, y]) = click.filter(|_| self.pointer.is_none()) {
                                    note("tap");
                                    let at = Pos2::new(x, y);
                                    events.extend(click_at(at));
                                    events.push(Event::PointerGone);
                                }
                            }
                        }
                    }
                }
                Event::PointerMoved(pos) if touched == Some(pos) => {}
                Event::PointerButton { pos, .. } if touched == Some(pos) => {}
                Event::PointerGone if touched.is_some() => {}
                _ => {
                    touched = None;
                    self.mouse(event, events, window);
                }
            }
        }
        out
    }

    /// `finger` is up from the stick after a tap that places a flag: a click
    /// where it came down, and no part of a double tap.
    fn tapped(&mut self, finger: Finger, events: &mut Vec<Event>, window: &Window<'_>) -> bool {
        let tap = self.stick.tap(finger, window.unit, window.now_ms);
        let Some([x, y]) = tap.filter(|_| window.placing && self.pointer.is_none()) else {
            return false;
        };
        self.stick = Stick::default();
        events.extend(click_at(Pos2::new(x, y)));
        true
    }

    /// Touch `id` came down.
    fn down(
        &mut self,
        id: u64,
        at: [f32; 2],
        event: Event,
        events: &mut Vec<Event>,
        window: &Window<'_>,
    ) {
        if window.swiping {
            return;
        }
        if window.on_stick(at)
            && self
                .stick
                .press(Finger::Touch(id), at, window.radius, window.now_ms)
        {
            return;
        }
        if window.on_swipe(at) {
            // A second finger on the zone: the two are a pinch.
            if !self.swipe.press(id, at) {
                self.swipe = Swipe::default();
            }
            if let Event::Touch { device_id, .. } = &event {
                self.zone_device = Some(*device_id);
            }
            self.zone.push(id);
            events.push(event);
        } else if self.pointer.is_none() {
            self.pointer = Some(id);
            let at = Pos2::new(at[0], at[1]);
            events.extend([Event::PointerMoved(at), press(at, true)]);
        }
    }

    /// Zone touch `id`, still past the hold, is the held left button at
    /// `at`, as a mouse's click-and-hold: the pointer from now (its moves
    /// move it, its lift releases), unless another finger is the pointer.
    /// The pinch lets it go.
    fn hold(&mut self, id: u64, at: [f32; 2], events: &mut Vec<Event>) {
        let pos = Pos2::new(at[0], at[1]);
        self.zone.retain(|&z| z != id);
        if let Some(device_id) = self.zone_device {
            events.push(Event::Touch {
                device_id,
                id: egui::TouchId(id),
                phase: TouchPhase::Cancel,
                pos,
                force: None,
            });
        }
        if self.pointer.is_some() {
            return;
        }
        note("hold");
        self.pointer = Some(id);
        events.extend([Event::PointerMoved(pos), press(pos, true)]);
    }

    /// An event that is no touch's: a mouse button on the stick's area
    /// holds the stick as a finger does.
    fn mouse(&mut self, event: Event, events: &mut Vec<Event>, window: &Window<'_>) {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } if button != PointerButton::Extra1 && button != PointerButton::Extra2 => {
                let finger = Finger::Mouse(button as u8);
                let at = [pos.x, pos.y];
                let taken = if pressed {
                    window.on_stick(at)
                        && self.stick.press(finger, at, window.radius, window.now_ms)
                } else {
                    let held = self.stick.holds(finger);
                    if button != PointerButton::Primary || !self.tapped(finger, events, window) {
                        self.stick.release(finger, true, window.now_ms);
                    }
                    held
                };
                if !taken {
                    events.push(event);
                }
            }
            Event::PointerMoved(pos) => {
                for button in [
                    PointerButton::Primary,
                    PointerButton::Secondary,
                    PointerButton::Middle,
                ] {
                    self.stick
                        .moved(Finger::Mouse(button as u8), [pos.x, pos.y]);
                }
                events.push(event);
            }
            // The releases go elsewhere from here on.
            Event::WindowFocused(false) => {
                if self.pointer.is_some() {
                    events.push(Event::PointerGone);
                }
                *self = Self::default();
                events.push(event);
            }
            _ => events.push(event),
        }
    }
}

/// What a finger became, for a debug log (never where).
fn note(what: &str) {
    tracing::debug!("touch: {what}");
}

/// A whole click of the pointer at `pos`.
fn click_at(pos: Pos2) -> [Event; 3] {
    [
        Event::PointerMoved(pos),
        press(pos, true),
        press(pos, false),
    ]
}

/// The pointer's left button at `pos`.
fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[cfg(test)]
mod tests;
