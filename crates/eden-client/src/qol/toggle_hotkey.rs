//! GWToolbox's `Toggle` hotkey's two automatic targets,
//! Clicker and `CoinDrop` (`HotkeyToggle.cpp` 41–190, `HotkeysWindow.cpp`
//! 557–561 and 670–677).
//!
//! A press toggles (`Toggle`); while on, every frame runs `Execute`: nothing
//! while the chat is typed in; off when the hotkey cannot be used; then at
//! most one use per interval (Clicker: `clicker_delay_ms`, default 20, the
//! slider's 1..=1000; `CoinDrop`: 500 ms) and, for the Clicker, never while
//! its last click's button-up has not come back (`processing`, cleared on
//! `WM_LBUTTONUP`). The Clicker's use is a left press and release at the
//! pointer; `CoinDrop`'s is `DropGold(1)` (`CtoS 47`) in an explorable area,
//! and off anywhere else. Both share one toggle slot (GWToolbox keys them
//! by `togglekey`, always `VK_LBUTTON`): turning one on turns the other off.
//!
//! Eden differs: each target has its own switch (`EdenPref::HotkeyClicker`,
//! `EdenPref::HotkeyCoinDrop`, off); with it off a press does nothing, and
//! turning it off stops a running toggle. The click is Eden's own input (a
//! press and release fed to the window's input), never a synthetic OS input as
//! GWToolbox's `SendInput`.

/// `HotkeysWindow::settings.clicker_delay_ms`'s default.
pub const CLICKER_DELAY_DEFAULT: u32 = 20;
/// Its slider's range.
pub const CLICKER_DELAY_RANGE: [u32; 2] = [1, 1000];
/// `CoinDrop`'s `interval`.
pub const COIN_DROP_MS: u64 = 500;

/// `ToggleTarget` (Pcons and Tick are not automatic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `Clicker` (ini `ToggleID` 0).
    Clicker,
    /// `CoinDrop` (ini `ToggleID` 2).
    CoinDrop,
}

/// The two switches (`EdenPref::HotkeyClicker`, `EdenPref::HotkeyCoinDrop`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    /// Clicker on.
    pub clicker: bool,
    /// `CoinDrop` on.
    pub coin_drop: bool,
}

impl Allowed {
    const fn permits(self, target: Target) -> bool {
        match target {
            Target::Clicker => self.clicker,
            Target::CoinDrop => self.coin_drop,
        }
    }
}

/// One frame's inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// `GW::Chat::GetIsTyping`.
    pub typing: bool,
    /// `TBHotkey::CanUse`.
    pub can_use: bool,
    /// `GetInstanceType == Explorable`.
    pub explorable: bool,
    /// `clicker_delay_ms`.
    pub clicker_ms: u32,
}

/// What a frame does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// A left press and release at the pointer.
    Click,
    /// `DropGold(1)`.
    DropGold,
    /// The toggle went off (GWToolbox's "%s is disabled" flash).
    Stopped(Target),
}

/// The toggle slot (`HotkeyToggle::toggled[VK_LBUTTON]`, `ongoing`,
/// `last_use`, `processing`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Toggles {
    on: Option<(usize, Target)>,
    last_use: Option<u64>,
    processing: bool,
}

impl Toggles {
    /// `HotkeyToggle::Toggle` for hotkey `hotkey`: `Some(on)` (the flash's
    /// "active" / "disabled"), `None` when its switch is off.
    pub fn toggle(&mut self, hotkey: usize, target: Target, allowed: Allowed) -> Option<bool> {
        if !allowed.permits(target) {
            return None;
        }
        let on = self.on.map(|(h, _)| h) != Some(hotkey);
        self.on = on.then_some((hotkey, target));
        self.last_use = None;
        Some(on)
    }

    /// The running toggle, if any.
    #[must_use]
    pub const fn running(&self) -> Option<(usize, Target)> {
        self.on
    }

    /// Stops it (the hotkey list changed: its index no longer names it).
    pub fn stop(&mut self) {
        self.on = None;
        self.last_use = None;
    }

    /// `WM_LBUTTONUP`: the click came back.
    pub fn mouse_up(&mut self) {
        self.processing = false;
    }

    /// `HotkeyToggle::Execute` at `now` (ms).
    pub fn step(&mut self, now: u64, f: Facts, allowed: Allowed) -> Option<Act> {
        let (_, target) = self.on?;
        if !allowed.permits(target) {
            self.stop();
            return Some(Act::Stopped(target));
        }
        if f.typing {
            return None;
        }
        if !f.can_use {
            self.stop();
            return Some(Act::Stopped(target));
        }
        let interval = match target {
            Target::Clicker => u64::from(f.clicker_ms),
            Target::CoinDrop => COIN_DROP_MS,
        };
        if self
            .last_use
            .is_some_and(|l| now.saturating_sub(l) < interval)
            || self.processing
        {
            return None;
        }
        match target {
            Target::Clicker => {
                self.processing = true;
                self.last_use = Some(now);
                Some(Act::Click)
            }
            Target::CoinDrop if !f.explorable => {
                self.stop();
                Some(Act::Stopped(target))
            }
            Target::CoinDrop => {
                self.last_use = Some(now);
                Some(Act::DropGold)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FACTS: Facts = Facts {
        typing: false,
        can_use: true,
        explorable: true,
        clicker_ms: CLICKER_DELAY_DEFAULT,
    };

    /// With both switches off (their default) a press does nothing and no
    /// frame clicks or drops.
    #[test]
    fn nothing_fires_while_the_switches_are_off() {
        let mut t = Toggles::default();
        let off = Allowed::default();
        assert_eq!(t.toggle(0, Target::Clicker, off), None);
        assert_eq!(t.toggle(1, Target::CoinDrop, off), None);
        for now in (0..2000).step_by(10) {
            assert_eq!(t.step(now, FACTS, off), None);
        }
        // On, then the switch turned off: it stops.
        let on = Allowed {
            clicker: true,
            coin_drop: true,
        };
        assert_eq!(t.toggle(0, Target::Clicker, on), Some(true));
        assert_eq!(t.step(0, FACTS, off), Some(Act::Stopped(Target::Clicker)));
        assert_eq!(t.step(100, FACTS, on), None);
    }

    /// The Clicker waits for its button-up and its interval; `CoinDrop` goes
    /// every 500 ms and stops outside an explorable.
    #[test]
    fn clicker_and_coin_drop_keep_their_intervals() {
        let on = Allowed {
            clicker: true,
            coin_drop: true,
        };
        let mut t = Toggles::default();
        assert_eq!(t.toggle(0, Target::Clicker, on), Some(true));
        assert_eq!(t.step(0, FACTS, on), Some(Act::Click));
        assert_eq!(t.step(100, FACTS, on), None);
        t.mouse_up();
        assert_eq!(t.step(110, FACTS, on), Some(Act::Click));
        t.mouse_up();
        assert_eq!(t.step(120, FACTS, on), None);
        assert_eq!(t.toggle(0, Target::Clicker, on), Some(false));
        assert_eq!(t.step(200, FACTS, on), None);
        assert_eq!(t.toggle(3, Target::CoinDrop, on), Some(true));
        assert_eq!(t.step(1000, FACTS, on), Some(Act::DropGold));
        assert_eq!(t.step(1499, FACTS, on), None);
        assert_eq!(t.step(1500, FACTS, on), Some(Act::DropGold));
        let outpost = Facts {
            explorable: false,
            ..FACTS
        };
        assert_eq!(
            t.step(2000, outpost, on),
            Some(Act::Stopped(Target::CoinDrop))
        );
        assert_eq!(t.running(), None);
    }
}
