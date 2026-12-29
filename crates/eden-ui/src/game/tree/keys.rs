//! Keyboard: window and key focus, default and cancel buttons, keys, Tab rings, text, IME, the
//! clipboard request.

use super::{
    DeviceRect, FrameId, ROOT, Tree, Unit, input::ClipboardRequest, input::FrameEvent,
    input::KeyEvent, input::KeyOutcome, input::KeyResult, input::Notify, input::TextFocus,
    input::UiKey,
};
use crate::game::window_styles::WindowKind;

impl Tree {
    /// The active top-level window: the one last pressed or raised
    /// ([`Self::raise_top_level`]), while it is shown. **Assumed**: a plain press activates a
    /// window, as opening a dialog does in the client.
    pub fn focused_window(&self) -> Option<FrameId> {
        self.active.filter(|a| self.shown(*a))
    }

    /// The control with the KEYBOARD focus (typed text and keys go to it),
    /// while it is shown and enabled. Separate from [`Self::focused_window`].
    pub fn key_focus(&self) -> Option<FrameId> {
        self.key_focus
            .filter(|f| self.shown(*f) && self.enabled(*f))
    }

    /// Moves the keyboard focus. `None` clears it; a frame that is not
    /// focusable, shown and enabled clears it too. The old control hears
    /// `focus_changed(false)` and the new one `focus_changed(true)`.
    pub fn set_key_focus(&mut self, id: Option<FrameId>) {
        let id = id.filter(|f| self.can_focus(*f));
        if self.key_focus == id {
            return;
        }
        self.blink_on = true;
        self.blink_time = 0.0;
        if let Some(old) = self.key_focus.take() {
            self.call_raw(old, |c, v| c.focus_changed(v, false));
        }
        self.key_focus = id;
        if let Some(new) = id {
            let caps = self.caps_lock;
            self.call(new, |c, v| {
                c.focus_changed(v, true);
                c.caps_lock(v, caps);
            });
        }
    }

    /// Sets the keyboard focus without requiring a focusable control (that
    /// rule is for presses only). The old focus hears it leave (an edit hides
    /// its caret), the new one hears it arrive. A focused frame without a key
    /// hook drops the keys it gets ([`Self::key`] step 3).
    pub fn set_key_focus_frame(&mut self, id: FrameId) {
        if !self.shown(id) || !self.enabled(id) || self.key_focus == Some(id) {
            return;
        }
        self.blink_on = true;
        self.blink_time = 0.0;
        if let Some(old) = self.key_focus.take() {
            self.call_raw(old, |c, v| c.focus_changed(v, false));
        }
        self.key_focus = Some(id);
        let caps = self.caps_lock;
        self.call(id, |c, v| {
            c.focus_changed(v, true);
            c.caps_lock(v, caps);
        });
    }

    /// OURS: a left press on `pressed` in one dialog ends the typing in
    /// another's edit, so the keys are the game's again. The client moves the
    /// focus only to a tab stop, and leaves it in the edit of a dialog behind
    /// where the pressed one has none. An edit outside the dialogs (the
    /// chat's) keeps it, as the client has it, and so does a press on what is
    /// no dialog (the HUD, a list that dropped down).
    pub(super) fn leave_text_of_other_dialog(&mut self, pressed: FrameId) {
        let dialog = |t: &Self, id| {
            t.top_level(id).filter(|&w| {
                t.nonclient(w)
                    .is_some_and(|nc| nc.kind != WindowKind::Customize)
            })
        };
        let Some(edit) = self.key_focus().filter(|_| self.key_focus_takes_text()) else {
            return;
        };
        if let (Some(from), Some(to)) = (dialog(self, edit), dialog(self, pressed))
            && from != to
        {
            self.set_key_focus(None);
        }
    }

    pub(super) fn can_focus(&self, id: FrameId) -> bool {
        self.shown(id) && self.enabled(id) && self.node(id).is_some_and(|n| n.control.focusable())
    }

    /// The top-level window a frame belongs to (itself, for a root child).
    pub(super) fn top_level(&self, id: FrameId) -> Option<FrameId> {
        let mut cur = id;
        loop {
            match self.parent(cur) {
                Some(ROOT) => return Some(cur),
                Some(p) => cur = p,
                None => return None,
            }
        }
    }

    /// A window's default button (Enter), activated by an Enter the focused
    /// control does not use
    /// (`None` clears it). `window` may be a top-level window or a frame inside
    /// one (a dialog panel on a screen): Enter goes to the frontmost
    /// top-level's own registration, else to the newest one inside it
    /// (**Assumed**: the client keys registrations by layer).
    pub fn set_default_button(&mut self, window: FrameId, button: Option<FrameId>) {
        match button {
            Some(b) => self.default_buttons.insert(window, vec![b]),
            None => self.default_buttons.remove(&window),
        };
    }

    /// A window's cancel button (Escape), activated by an Escape no popup and
    /// no focused control uses.
    pub fn set_cancel_button(&mut self, window: FrameId, button: Option<FrameId>) {
        match button {
            Some(b) => self.cancel_buttons.insert(window, vec![b]),
            None => self.cancel_buttons.remove(&window),
        };
    }

    /// A key, in the client's order. `consumed == false` means the UI did not use it and it goes
    /// on to the game's hotkeys.
    ///
    /// One target per key, and nothing passes it on:
    ///
    /// 1. Escape closes the newest popup.
    /// 2. Enter / Escape: the frontmost window's default / cancel button (they
    ///    win EVEN over a focused control).
    /// 3. The focused control takes every other key. Its `key` hook runs;
    ///    if the hook ignores it, Tab / Shift+Tab moves to the
    ///    next / previous tab stop of its window in child order, wrapping
    ///    (nothing with Ctrl or Alt), and anything else is dropped. The key is
    ///    consumed either way: game hotkeys never fire while a control has the
    ///    focus.
    /// 4. With no focus, Escape reaches the frontmost dialog's own
    ///    registration: only a dialog with the close box has one
    ///    ([`super::control::Control::escape_point`]), and Escape presses that box (its
    ///    host closes it as for a click), unless [`Self::set_close_on_escape`] turned that
    ///    off.
    /// 5. Anything else goes on to the game (`consumed == false`).
    ///
    /// An auto-repeat that a button (step 2) would take is dropped. A key's
    /// release goes to whoever took its press, and is consumed; a release the
    /// UI never saw a press for is not.
    ///
    /// **Assumed**: a "dialog" is a shown, enabled top-level window with a
    /// caption (`Nonclient`); the tab scope is its whole subtree.
    pub fn key(&mut self, ev: KeyEvent) -> KeyResult {
        let mut out = self.key_inner(ev);
        self.drop_gated(&mut out.notifies);
        out
    }

    pub(super) fn key_inner(&mut self, ev: KeyEvent) -> KeyResult {
        let mut out = KeyResult::default();
        if ev.pressed {
            self.activity(&mut out.notifies);
        }
        if !ev.pressed {
            let Some(owner) = self.key_owner.remove(&ev.key) else {
                return out;
            };
            out.consumed = true;
            if let Some(f) = owner
                && let Some(KeyOutcome::Consumed(n)) = self.call(f, |c, v| c.key(v, ev))
            {
                out.notifies.extend(n);
            }
            return out;
        }
        if ev.key == UiKey::Escape && self.escape() {
            self.key_owner.insert(ev.key, None);
            out.consumed = true;
            return out;
        }
        if matches!(ev.key, UiKey::Enter | UiKey::Escape)
            && let Some(b) = self.registered_button(ev.key == UiKey::Enter)
        {
            out.consumed = true;
            if !ev.repeat {
                self.key_owner.insert(ev.key, Some(b));
                self.press_registered(b, &mut out.notifies);
            }
            return out;
        }
        // A button's mnemonic with Alt (whatever holds the focus).
        if let Some(b) = self.mnemonic_key(ev, true) {
            out.consumed = true;
            if !ev.repeat {
                self.key_owner.insert(ev.key, Some(b));
                self.press_registered(b, &mut out.notifies);
            }
            return out;
        }
        if let Some(f) = self.key_focus() {
            let outcome = self.call(f, |c, v| c.key(v, ev));
            let navigation = self
                .node(f)
                .is_some_and(|n| n.control.focus_is_navigation());
            let ignored = !matches!(outcome, Some(KeyOutcome::Consumed(_)));
            // A navigation focus passes on what it does not use.
            if !(navigation && ignored && ev.key != UiKey::Tab) {
                out.consumed = true;
                self.key_owner.insert(ev.key, Some(f));
                match outcome {
                    Some(KeyOutcome::Consumed(n)) => out.notifies.extend(n),
                    _ if ev.key == UiKey::Tab && !ev.mods.ctrl && !ev.mods.alt => {
                        self.tab_from(f, ev.mods.shift);
                    }
                    _ => {}
                }
                return out;
            }
        }
        // A button's mnemonic alone: with nothing focused.
        if let Some(b) = self.mnemonic_key(ev, false) {
            out.consumed = true;
            if !ev.repeat {
                self.key_owner.insert(ev.key, Some(b));
                self.press_registered(b, &mut out.notifies);
            }
            return out;
        }
        // A default button takes Space too: with nothing focused, Space presses
        // the frontmost default button.
        if ev.key == UiKey::Space
            && let Some(b) = self.registered_button(true)
        {
            out.consumed = true;
            if !ev.repeat {
                self.key_owner.insert(ev.key, Some(b));
                self.press_registered(b, &mut out.notifies);
            }
            return out;
        }
        if ev.key == UiKey::Escape
            && self.close_on_escape
            && let Some((w, at)) = self.frontmost_dialog()
        {
            out.consumed = true;
            if !ev.repeat {
                self.key_owner.insert(ev.key, Some(w));
                // Escape presses the dialog's close box, so it
                // closes as a click there does (the tree's close record
                // included); [`Notify::EscapeClosed`] when the press told
                // nothing (a chrome that swallows it).
                let before = out.notifies.len();
                for e in [FrameEvent::Press(at), FrameEvent::Release { inside: true }] {
                    let n = self.call(w, |c, v| c.event(v, e)).flatten();
                    if let Some(n) = self.note_close(n) {
                        out.notifies.push(n);
                    }
                }
                if out.notifies.len() == before {
                    self.closed.insert(w);
                    out.notifies.push(Notify::EscapeClosed(w));
                }
            }
        }
        out
    }

    /// The default or cancel button a press of `key`
    /// reaches by its registration ([`Self::key`] step 2 and Space): Enter /
    /// Escape whatever holds the focus, Space only with nothing focused. It
    /// beats every game action bound to the same key: a host that runs game
    /// keys ahead of the tree must leave this key to it.
    #[must_use]
    pub fn registered_key_target(&self, key: UiKey) -> Option<FrameId> {
        match key {
            UiKey::Enter => self.registered_button(true),
            UiKey::Escape => self.registered_button(false),
            UiKey::Space if self.typing_focus().is_none() => self.registered_button(true),
            _ => None,
        }
    }

    /// OURS (the phone's Back): whether an Escape pressed now closes
    /// something: the newest popup, a registered cancel button's box, or the
    /// frontmost dialog. An edit of that dialog, which would keep the Escape,
    /// gives up the focus.
    pub fn back_closes(&mut self) -> bool {
        if !self.popups.is_empty() || self.registered_button(false).is_some() {
            return true;
        }
        let dialog = self.frontmost_dialog().is_some();
        if dialog {
            self.set_key_focus(None);
        }
        dialog
    }

    /// The button whose mnemonic a press of `key` with `mods` reaches
    /// ([`Self::key`]): Alt and the letter whatever holds the focus, the
    /// letter alone with nothing focused. Like [`Self::registered_key_target`],
    /// it beats every game action bound to the same key.
    #[must_use]
    pub fn mnemonic_target(&self, key: UiKey, mods: super::input::Modifiers) -> Option<FrameId> {
        let ev = KeyEvent {
            key,
            pressed: true,
            mods,
            repeat: false,
        };
        self.mnemonic_key(ev, true).or_else(|| {
            self.typing_focus()
                .is_none()
                .then(|| self.mnemonic_key(ev, false))
                .flatten()
        })
    }

    /// The key focus, unless it only stands in for focus-free registrations
    /// ([`Control::focus_is_navigation`]).
    ///
    /// [`Control::focus_is_navigation`]: super::control::Control::focus_is_navigation
    fn typing_focus(&self) -> Option<FrameId> {
        self.key_focus().filter(|&f| {
            !self
                .node(f)
                .is_some_and(|n| n.control.focus_is_navigation())
        })
    }

    /// The button `ev` presses by its mnemonic: with `alt`, Alt alone held;
    /// else no modifier. The frontmost shown, enabled one inside the topmost
    /// modal.
    fn mnemonic_key(&self, ev: KeyEvent, alt: bool) -> Option<FrameId> {
        let UiKey::Char(c) = ev.key else {
            return None;
        };
        let m = ev.mods;
        if m.ctrl || m.shift || m.alt != alt {
            return None;
        }
        let c = c.to_lowercase().next()?;
        self.paint_order().into_iter().rev().find(|&b| {
            self.node(b)
                .is_some_and(|n| n.control.mnemonic() == Some(c))
                && self.shown(b)
                && self.enabled(b)
                && self.gate_open(b)
                && self.in_modal(b)
        })
    }

    /// A registered key presses its button as a click does (a press and a
    /// release inside, at its centre), so a control that latches its click
    /// (rather than notifying) sees the key too; [`Notify::Activated`] when the
    /// click told nothing.
    fn press_registered(&mut self, b: FrameId, out: &mut Vec<Notify>) {
        let at = self.rect(b).map_or([0.0; 2], |r| [r.w * 0.5, r.h * 0.5]);
        let before = out.len();
        for e in [FrameEvent::Press(at), FrameEvent::Release { inside: true }] {
            let n = self.call(b, |c, v| c.event(v, e)).flatten();
            if let Some(n) = self.note_close(n) {
                out.push(n);
            }
        }
        if out.len() == before {
            out.push(Notify::Activated(b));
        }
    }

    /// Tab: the next (or previous) tab stop of `f`'s window.
    pub(super) fn tab_from(&mut self, f: FrameId, back: bool) {
        let Some(window) = self.top_level(f) else {
            return;
        };
        let ring = self.tab_ring(window);
        let n = ring.len();
        let at = ring.iter().position(|r| *r == f);
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => n.saturating_sub(1),
            (Some(i), false) => i.saturating_add(1).checked_rem(n).unwrap_or(0),
            (Some(i), true) => i.checked_sub(1).unwrap_or(n.saturating_sub(1)),
        };
        if let Some(&to) = ring.get(next) {
            self.set_key_focus(Some(to));
        }
    }

    /// The default (`enter`) or cancel button that takes the key: the
    /// frontmost shown window's that has a shown, enabled one.
    pub(super) fn registered_button(&self, enter: bool) -> Option<FrameId> {
        let table = if enter {
            &self.default_buttons
        } else {
            &self.cancel_buttons
        };
        // Inside the topmost modal, or dropped.
        let usable = |w: FrameId, b: FrameId| {
            self.shown(w)
                && self.shown(b)
                && self.enabled(b)
                && self.gate_open(b)
                && self.in_modal(b)
        };
        // A window's newest usable registration.
        let newest = |w: FrameId, buttons: &Vec<FrameId>| {
            buttons.iter().rev().copied().find(|&b| usable(w, b))
        };
        self.children(ROOT).iter().rev().find_map(|&top| {
            // The top-level window's own registration, else the newest one
            // made on a frame inside it (a screen's dialog panel).
            table
                .get(&top)
                .and_then(|buttons| newest(top, buttons))
                .or_else(|| {
                    table
                        .iter()
                        .rev()
                        .filter(|&(&w, _)| w != top && self.is_under(w, top))
                        .find_map(|(&w, buttons)| newest(w, buttons))
                })
        })
    }

    /// The frontmost shown, enabled dialog (a top-level window with a caption)
    /// inside the topmost modal, if one is up.
    pub(super) fn frontmost_dialog(&self) -> Option<(FrameId, [Unit; 2])> {
        self.children(ROOT).iter().rev().copied().find_map(|w| {
            let n = self.node(w)?;
            let rect = self.placed(w)?;
            let size = [rect.w, rect.h];
            let at = n.control.escape_point(size)?;
            (self.shown(w) && self.enabled(w) && n.nonclient.is_some() && self.in_modal(w))
                .then_some((w, at))
        })
    }

    /// Whether Escape closes the frontmost dialog when nothing else takes it:
    /// the inverse of GWCA's `DoNotCloseWindowsOnEscape` preference. On by
    /// default (**Assumed**).
    pub fn set_close_on_escape(&mut self, on: bool) {
        self.close_on_escape = on;
    }

    /// A window's tab stops in child order (depth first): its shown, enabled,
    /// focusable descendants with [`Control::tab_stop`](super::control::Control::tab_stop).
    pub(super) fn tab_ring(&self, window: FrameId) -> Vec<FrameId> {
        let mut ring = Vec::new();
        let mut stack = vec![window];
        while let Some(id) = stack.pop() {
            if id != window
                && self.can_focus(id)
                && self.node(id).is_some_and(|n| n.control.tab_stop())
            {
                ring.push(id);
            }
            stack.extend(self.children(id).iter().rev());
        }
        ring
    }

    /// A typed character for the focused control: `consumed` says whether it
    /// was used, and `notifies` carries what the control raised for it
    /// (`Control::take_notify`, e.g. [`Notify::EditChanged`]),
    /// synchronously. The character never leaves eden-ui otherwise.
    pub fn text(&mut self, ch: char) -> KeyResult {
        let Some(f) = self.key_focus() else {
            return KeyResult::default();
        };
        let consumed = self.call(f, |c, v| c.text(v, ch)).unwrap_or(false);
        let notifies = self
            .node_mut(f)
            .and_then(|n| n.control.take_notify())
            .into_iter()
            .collect();
        KeyResult { consumed, notifies }
    }

    /// The IME composition string for the focused control (empty: it ended).
    /// Returns whether a control took it. Runtime text, as [`Self::text`].
    /// Dropped when the focused control does not allow the IME
    /// ([`Self::key_focus_ime_allowed`]).
    pub fn ime_preedit(&mut self, text: &str) -> bool {
        match self.key_focus() {
            Some(f) if self.key_focus_ime_allowed() => {
                self.call(f, |c, v| c.ime_preedit(v, text)).unwrap_or(false)
            }
            _ => false,
        }
    }

    /// Whether a game-UI control holds the keyboard focus: the first party in the
    /// keyboard order. While it does, the composition root gives keys, typed text and
    /// IME to [`Self::key`] / [`Self::text`] / [`Self::ime_preedit`] and not
    /// to egui.
    pub fn keyboard_captured(&self) -> bool {
        self.key_focus().is_some()
    }

    /// The focused control's rect in device pixels, for placing the OS IME
    /// candidate window (a deviation).
    pub fn key_focus_rect(&self) -> Option<DeviceRect> {
        let f = self.key_focus()?;
        Some(self.scale.to_device(self.abs_rect(f)?))
    }

    /// Whether the focused control takes typed text (`Control::takes_text`):
    /// the OS IME is allowed only then. Keys still
    /// follow [`Self::keyboard_captured`].
    pub fn key_focus_takes_text(&self) -> bool {
        self.key_focus()
            .and_then(|f| self.node(f))
            .is_some_and(|n| n.control.takes_text())
    }

    /// OURS (the phone's keyboard): the focused control, if it takes typed text.
    pub fn text_focus(&self) -> Option<TextFocus> {
        let f = self.key_focus()?;
        let control = &self.node(f)?.control;
        control.takes_text().then(|| TextFocus {
            empty: control.text_empty(),
            covered: self.screen().is_some_and(|s| self.is_under(f, s))
                && self
                    .frontmost_dialog()
                    .is_some_and(|(w, _)| !self.is_under(f, w)),
        })
    }

    /// OURS (the phone's keyboard): whether a primary press landed on a text
    /// box since the last call. A box that has the focus already tells no
    /// other way that it was tapped.
    pub fn take_text_tap(&mut self) -> bool {
        std::mem::take(&mut self.text_tap)
    }

    /// Whether the OS IME may run for the focused control
    /// (`Control::ime_allowed`): the shell writes `platform_output.ime` only
    /// while this is true. A masked
    /// credential edit takes text but answers `false`.
    pub fn key_focus_ime_allowed(&self) -> bool {
        self.key_focus()
            .and_then(|f| self.node(f))
            .is_some_and(|n| n.control.ime_allowed())
    }

    /// What the focused control asked of the clipboard during the last
    /// [`Self::key`], else what the frame of the last middle / secondary
    /// release asked (a right-click copy), taken once.
    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        let pressed = self.clipboard_from.take();
        [self.key_focus(), pressed]
            .into_iter()
            .flatten()
            .find_map(|f| self.node_mut(f)?.control.take_clipboard_request())
    }
}
