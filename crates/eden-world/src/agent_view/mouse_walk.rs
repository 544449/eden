//! The walk's mouse state from the map's pointer events: the left button down
//! on the game view (bit 1) and the middle and right buttons held (bits 2 and
//! 4). The walk reads it: left and right together walk forward, the right
//! button turns the turn keys into strafes, the left alone held steers
//! (`eden_client::walk`).
//!
//! The game view's mouse-down: a left press while another button is held does
//! not reach the left mouse-down — it closes the interaction dialogs and sets
//! bit 1 only, so it orders no click-move.
//! [`MouseWalk::left_clicks`] gives the presses that do: **the click is the
//! press** (the left mouse-down acts on the press), not a press and release
//! as a widget's click, so rapidly repeated clicks each move.
//!
//! **Observing** (the session's observer flag), the mouse moves no one: the
//! camera's look still starts and ends, but the walk's bits are never written
//! ([`MouseWalk::walk_bits`]), and a left press stops after its agent pick
//! ([`ground_click_walks`]). The look and the agent click stay.

use eden_client::walk::{MOUSE_WALK_LEFT, MOUSE_WALK_LOOK, MOUSE_WALK_MIDDLE, MOUSE_WALK_RIGHT};

/// The walk's held mouse buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct MouseWalk {
    bits: u32,
    /// A button went down on the game view in the last
    /// [`Self::frame`] (the keys get their control back: [`Self::button_went_down`]).
    went_down: bool,
    /// A left press on the game view while a look button was held, since
    /// [`Self::take_pressed`]: the game view's mouse-down closes the
    /// interaction dialogs only there. A lone left press goes to the left
    /// mouse-down, a right or middle press to the camera's look: neither
    /// closes them.
    pressed: bool,
    /// A left press that goes to the left mouse-down (no look
    /// button held) whose pick has not run yet. The client sets bit 1 there only after
    /// the pick found no agent; Eden picks later in the frame than the walk reads the
    /// bits, so until [`Self::agent_press`] or [`Self::press_picked`] the walk does
    /// not see it ([`Self::walk_bits`]). Without this, a right press in the same frame
    /// as a left press on an agent read as both buttons: a walk forward along the
    /// camera, then a stop, which ended the server's walk to the agent.
    pending: bool,
}

/// A button's bit in the held-buttons word: left `1 << 0`, middle `1 << 1`, right
/// `1 << 2` (the client's button index; egui's extra buttons have none).
const fn bit(button: egui::PointerButton) -> u32 {
    match button {
        egui::PointerButton::Primary => MOUSE_WALK_LEFT,
        egui::PointerButton::Middle => MOUSE_WALK_MIDDLE,
        egui::PointerButton::Secondary => MOUSE_WALK_RIGHT,
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => 0,
    }
}

/// The left mouse-down's step after its agent pick: a press no agent took
/// starts the walk (the click-move, its marker and the click-hold) only when not
/// observing and with mouse walking on.
pub(super) const fn ground_click_walks(observing: bool, mouse_walk_off: bool) -> bool {
    !observing && !mouse_walk_off
}

impl MouseWalk {
    /// The buttons held on the game view (tests; the walk reads
    /// [`Self::walk_bits`]).
    #[cfg(test)]
    pub(super) const fn bits(self) -> u32 {
        self.bits
    }

    /// The walk's held buttons, or none while observing
    /// (module docs). **Eden's choice:** none, not the bits held when
    /// observing began (as `GameKeys::set_observing` releases the keys).
    pub(super) const fn walk_bits(self, observing: bool) -> u32 {
        if observing {
            0
        } else if self.pending {
            self.bits & !MOUSE_WALK_LEFT
        } else {
            self.bits
        }
    }

    /// Whether a button went down on the game view in the
    /// last frame, not observing.
    pub(super) const fn button_went_down(self, observing: bool) -> bool {
        self.went_down && !observing
    }

    /// Whether a button went down on the game view
    /// since the last call.
    pub(super) const fn take_pressed(&mut self) -> bool {
        let pressed = self.pressed;
        self.pressed = false;
        pressed
    }

    /// The mouse look's look: the right button held since its press on the game
    /// view, whatever the left does meanwhile (a left release does not end the
    /// look).
    pub(super) const fn looking(self) -> bool {
        self.bits & MOUSE_WALK_RIGHT != 0
    }

    /// The mouse look's zoom: the middle button held without the right.
    pub(super) const fn zooming(self) -> bool {
        !self.looking() && self.bits & MOUSE_WALK_MIDDLE != 0
    }

    /// The left presses among `events` that reach the left mouse-down, in
    /// order, where they were: each on the game view (`on_map`) with no
    /// look button held at that moment. Read before [`Self::frame`] takes
    /// the same events.
    pub(super) fn left_clicks(
        self,
        events: &[egui::Event],
        on_map: impl Fn(egui::Pos2) -> bool,
    ) -> Vec<egui::Pos2> {
        let mut bits = self.bits;
        let mut clicks = Vec::new();
        for event in events {
            let &egui::Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } = event
            else {
                continue;
            };
            let bit = bit(button);
            if !pressed {
                bits &= !bit;
            } else if on_map(pos) {
                if bit == MOUSE_WALK_LEFT && bits & MOUSE_WALK_LOOK == 0 {
                    clicks.push(pos);
                }
                bits |= bit;
            }
        }
        clicks
    }

    /// The frame's last walk click selected an agent: it never reaches the walk, so
    /// bit 1 is not set — the left held on an agent and then the right is the look
    /// alone, not the both-buttons walk.
    pub(super) const fn agent_press(&mut self) {
        self.bits &= !MOUSE_WALK_LEFT;
        self.pending = false;
    }

    /// This frame's clicks were picked (the left mouse-down ran);
    /// a left press no agent took is the walk's bit 1 from now on,
    /// one an agent took was cleared by [`Self::agent_press`].
    pub(super) const fn press_picked(&mut self) {
        self.pending = false;
    }

    /// One frame's pointer events, in order. A press counts only `on_map`
    /// (the client's game view gets it); a release always (the view keeps
    /// the press). With no button down at all, every bit clears — Eden's
    /// guard against a release the window never saw.
    pub(super) fn frame(&mut self, events: &[egui::Event], on_map: bool, any_down: bool) {
        self.went_down = false;
        for event in events {
            let egui::Event::PointerButton {
                button, pressed, ..
            } = event
            else {
                continue;
            };
            let bit = bit(*button);
            if *pressed {
                if on_map {
                    self.pressed |= bit == MOUSE_WALK_LEFT && self.bits & MOUSE_WALK_LOOK != 0;
                    self.went_down = true;
                    if bit == MOUSE_WALK_LEFT {
                        // The left mouse-down's press (no look held): its pick
                        // decides bit 1; one during a look sets it at once.
                        self.pending = self.bits & MOUSE_WALK_LOOK == 0;
                    }
                    self.bits |= bit;
                }
            } else {
                self.bits &= !bit;
                if bit == MOUSE_WALK_LEFT {
                    self.pending = false;
                }
            }
        }
        if !any_down {
            self.bits = 0;
            self.pending = false;
        }
    }
}
