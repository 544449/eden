//! The observer's `ObserveAuto` box (`eden_ui::game::observe_auto`): shown
//! only while observing.
//!
//! **Sends** (the client's): the auto check box's tick `CtoS 32 {1}`, its
//! untick `CtoS 32 {0}`; the box's creation with the pref off `CtoS 32 {0}`.
//! The auto camera (the observer camera mode the tick sets) is not built.
//!
//! **The hide check box** (the client's hide-interface control): ticked, a
//! key press, a button press, a pointer that comes to a new place or a pad's
//! button or stick restarts a 1 s idle timer; when it fires a 10 s countdown
//! runs on the box's label, and at its end the interface and the cursor hide
//! until the next such input. A release, the wheel and the pointer while it
//! turns the camera are none, so a hidden interface stays hidden through a
//! zoom. Unticked, nothing watches the input.
//!
//! The prefs (`0x18`, `0x19`) are kept for the session only, as the observer
//! window's prefs.
//!
//! Eden-original glue; the rules are the client's.

use std::time::{Duration, Instant};

use eden_client::game_order::GameOrder;
use eden_ui::game::observe_auto::{ObserveAuto, Tick};
use eden_ui::game::{Notify, Tree};

/// The hide box's idle wait before its countdown.
const IDLE: Duration = Duration::from_secs(1);
/// The hide box's countdown.
const COUNTDOWN: Duration = Duration::from_secs(10);
/// The idle wait and the countdown: input this long ago hides the interface.
const HIDE_AFTER: Duration = IDLE.saturating_add(COUNTDOWN);

/// The box, the prefs, the idle hide and the sends.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "two check boxes, a tick to take and the hide, each on its own"
)]
pub(crate) struct ObserveAutoHost {
    hud: Option<ObserveAuto>,
    /// The auto-viewpoint pref (`0x18`).
    auto: bool,
    /// The hide-interface pref (`0x19`).
    hide: bool,
    /// Auto was ticked since [`Self::take_ticked`].
    ticked: bool,
    /// When the interface hides (the idle timer plus the countdown); `None`:
    /// not watching.
    hide_at: Option<Instant>,
    /// The box hid the interface.
    hidden: bool,
    /// The countdown on the label, seconds.
    countdown: Option<u32>,
    /// Where the pointer was last.
    pointer: Option<egui::Pos2>,
    orders: Vec<GameOrder>,
    /// The interface's hide (`true`) or show asked of the view.
    interface: Option<bool>,
}

impl ObserveAutoHost {
    /// One frame at `now`: the box exists while `observing`; the countdown's
    /// end hides the interface.
    pub(crate) fn frame(&mut self, tree: &mut Tree, observing: bool, now: Instant) {
        if !observing {
            if let Some(hud) = self.hud.take() {
                hud.close(tree);
            }
            self.hide_at = None;
            self.countdown = None;
            if std::mem::take(&mut self.hidden) {
                self.interface = Some(false);
            }
            return;
        }
        if self.hud.is_none() {
            if !self.auto {
                self.orders
                    .push(GameOrder::ObserverAutoViewpoint { flag: 0 });
            }
            self.hud = Some(ObserveAuto::open(tree, self.auto, self.hide));
            if self.hide {
                self.hide_at = now.checked_add(HIDE_AFTER);
            }
        }
        if self.hide_at.is_some_and(|at| now >= at) {
            self.hide_at = None;
            if !self.hidden {
                self.hidden = true;
                self.interface = Some(true);
            }
        }
        // Whole seconds, the one that runs counted.
        let left = self
            .hide_at
            .map(|at| at.saturating_duration_since(now))
            .filter(|left| *left <= COUNTDOWN)
            .and_then(|left| u32::try_from(left.as_millis().div_ceil(1000)).ok());
        if left != self.countdown {
            self.countdown = left;
            if let Some(hud) = &self.hud {
                hud.set_countdown(tree, left);
            }
        }
    }

    /// Whether `events` hold an input the box waits on; `looking`: the
    /// pointer turns the camera.
    pub(crate) fn wakes(&mut self, events: &[egui::Event], looking: bool) -> bool {
        events.iter().fold(false, |woken, event| {
            woken
                | match *event {
                    egui::Event::PointerMoved(at) => {
                        !looking && self.pointer.replace(at) != Some(at)
                    }
                    egui::Event::PointerButton { pressed, .. }
                    | egui::Event::Key { pressed, .. } => pressed,
                    _ => false,
                }
        })
    }

    /// An input the box waits on, at `now`: the interface shows again and
    /// the idle timer restarts.
    pub(crate) fn input(&mut self, now: Instant) {
        if !self.hide || self.hud.is_none() {
            return;
        }
        if std::mem::take(&mut self.hidden) {
            self.interface = Some(false);
        }
        self.hide_at = now.checked_add(HIDE_AFTER);
    }

    /// A check box's tick or untick at `now`; `true` when taken.
    pub(crate) fn on_notify(&mut self, n: Notify, now: Instant) -> bool {
        let Some(tick) = self.hud.as_ref().and_then(|h| h.notify(n)) else {
            return false;
        };
        match tick {
            Tick::Auto(on) => {
                self.auto = on;
                self.ticked = on;
                self.orders
                    .push(GameOrder::ObserverAutoViewpoint { flag: u8::from(on) });
            }
            Tick::Hide(on) => {
                self.hide = on;
                self.hide_at = now.checked_add(HIDE_AFTER).filter(|_| on);
            }
        }
        true
    }

    /// Whether Auto was ticked since the last call.
    pub(crate) const fn take_ticked(&mut self) -> bool {
        std::mem::replace(&mut self.ticked, false)
    }

    /// Whether the box hid the interface.
    pub(crate) const fn hidden(&self) -> bool {
        self.hidden
    }

    /// The sends since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The interface's hide or show asked since the last call.
    pub(crate) fn take_interface(&mut self) -> Option<bool> {
        self.interface.take()
    }

    /// Whether the auto camera runs: the box is up (observing) with Auto
    /// ticked.
    pub(crate) const fn auto_camera(&self) -> bool {
        self.auto && self.hud.is_some()
    }
}

impl super::super::WorldUi {
    /// The window's events of a frame, `looking` while the pointer turns the
    /// camera, to the observer's hide box ([`ObserveAutoHost::wakes`]).
    pub fn hide_box_events(&mut self, events: &[egui::Event], looking: bool) {
        if self.hud.observe_auto.wakes(events, looking) {
            self.user_input();
        }
    }

    /// A key or a pad's button or stick: the observer's hide box shows the
    /// interface again and waits.
    pub fn user_input(&mut self) {
        self.hud.observe_auto.input(Instant::now());
    }

    /// Whether the observer's hide box hid the interface: the cursor too.
    pub const fn hide_box_hides(&self) -> bool {
        self.hud.observe_auto.hidden()
    }

    /// `time` passes on the hide box's clock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hide_box_wait(&mut self, time: Duration) {
        let at = &mut self.hud.observe_auto.hide_at;
        *at = at.and_then(|at| at.checked_sub(time));
    }

    /// The countdown on the hide box's label.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn hide_box_countdown(&self) -> Option<u32> {
        self.hud.observe_auto.countdown
    }

    /// Whether the observer's Auto was ticked since the last call.
    pub const fn observer_auto_ticked(&mut self) -> bool {
        self.hud.observe_auto.take_ticked()
    }

    /// Whether the observer's auto camera runs ([`ObserveAutoHost::auto_camera`]).
    pub const fn observer_auto_camera(&self) -> bool {
        self.hud.observe_auto.auto_camera()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_ui::test_support::stepped_1024x768 as tree;

    /// Observing opens the box and sends `32 {0}` (pref off); the tick sends
    /// `32 {1}` and is kept for the next box; leaving removes it.
    #[test]
    fn the_box_sends_the_auto_viewpoint_as_the_client() {
        let now = Instant::now();
        let mut tree = tree();
        let mut host = ObserveAutoHost::default();
        host.frame(&mut tree, false, now);
        assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
        host.frame(&mut tree, true, now);
        assert_eq!(
            host.take_orders(),
            [GameOrder::ObserverAutoViewpoint { flag: 0 }]
        );
        let check = host.hud.as_ref().map(ObserveAuto::auto);
        assert!(check.is_some_and(|c| host.on_notify(Notify::CheckedOn(c), now)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::ObserverAutoViewpoint { flag: 1 }]
        );
        host.frame(&mut tree, false, now);
        assert!(host.hud.is_none());
        host.frame(&mut tree, true, now);
        assert!(
            host.take_orders().is_empty(),
            "the pref is on: no 32 at creation"
        );
    }

    /// Ticked, the interface hides 1 + 10 s after the last input, shows on
    /// the next input, and hides again 11 s later; leaving shows it.
    #[test]
    fn the_hide_box_hides_the_interface_after_the_idle_countdown() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_millis(s);
        let mut tree = tree();
        let mut host = ObserveAutoHost::default();
        host.frame(&mut tree, true, t0);
        let hide = host.hud.as_ref().map(ObserveAuto::hide);
        assert!(hide.is_some_and(|c| host.on_notify(Notify::CheckedOn(c), t0)));
        host.frame(&mut tree, true, at(10_999));
        assert_eq!(host.take_interface(), None);
        host.frame(&mut tree, true, at(11_000));
        assert_eq!(host.take_interface(), Some(true));
        host.frame(&mut tree, true, at(12_000));
        assert_eq!(host.take_interface(), None, "hidden once");
        host.input(at(15_000));
        assert_eq!(host.take_interface(), Some(false));
        host.frame(&mut tree, true, at(25_999));
        assert_eq!(host.take_interface(), None);
        host.frame(&mut tree, true, at(26_000));
        assert_eq!(host.take_interface(), Some(true));
        host.frame(&mut tree, false, at(27_000));
        assert_eq!(host.take_interface(), Some(false));
    }
}
