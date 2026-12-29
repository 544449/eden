//! Enabled, the credential gate, the UI and interface toggles, hidden controls,
//! visible and mouse enabled.
//! (moved out of `tree.rs`'s `impl Tree` as is.)

use super::{
    super::layout::{WindowKey, WindowPlacement},
    CredentialGate, FrameId, Node, ROOT, Tree,
    input::{InputActivity, Notify},
    spec::Nonclient,
};

impl Tree {
    /// Enables or disables a frame. A disabled frame (or one under a disabled
    /// ancestor) still blocks the pointer but gets no events.
    pub fn set_enabled(&mut self, id: FrameId, enabled: bool) {
        if let Some(n) = self.node_mut(id) {
            n.enabled = enabled;
        }
        if !enabled {
            self.drop_state_under(id);
        }
    }

    /// Gates frame `id` on a credential-derived bit (`BtnLogin` is
    /// enabled iff both login fields are non-empty). A closed gate only (a) draws the frame
    /// disabled, (b) keeps it from taking Enter/Esc as a registered button and (c) drops its
    /// [`Notify::Activated`]. Everything else is ungated: it gets every event as an enabled frame,
    /// and hover, capture, focus, sounds, the probe
    /// ([`Enabled::CredentialGated`](super::super::inspect::Enabled::CredentialGated)) and `Debug`
    /// are the same open or closed. Frame-only: children are not gated. A click on a closed gate
    /// still asks for its sound, where the client's disabled button is silent.
    pub fn set_credential_gate(&mut self, id: FrameId, open: bool) {
        if let Some(n) = self.node_mut(id) {
            n.gate = Some(CredentialGate(open));
        }
    }

    /// Whether `id` carries a credential gate ([`Self::set_credential_gate`]),
    /// never whether it is open.
    pub(crate) fn is_credential_gated(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.gate.is_some())
    }

    /// `false` only for a frame whose credential gate is closed.
    pub(super) fn gate_open(&self, id: FrameId) -> bool {
        self.node(id)
            .and_then(|n| n.gate)
            .is_none_or(|CredentialGate(open)| open)
    }

    /// Marks frame `id` as UI or not. Frames are UI by default; the client
    /// clears it only on its scenes, so the pregame scene outlives
    /// [`Self::set_ui_shown`]`(false)`.
    pub fn set_ui(&mut self, id: FrameId, is_ui: bool) {
        if let Some(n) = self.node_mut(id) {
            n.ui = is_ui;
        }
    }

    /// Whether frame `id` is UI ([`Self::set_ui`]).
    pub fn is_ui(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.ui)
    }

    /// The Hide UI countdown. Hidden: every UI frame neither draws nor hit-tests nor takes keys or
    /// ticks, as if hidden, while its non-UI descendants (the scene) draw on;
    /// [`GameFrame::cursor`](crate::game::GameFrame::cursor) is
    /// [`CursorKind::Hidden`](crate::game::cursor::CursorKind::Hidden). Hiding cancels the pointer
    /// capture and the hover; key focus is kept for the return. Broadcasts still reach hidden
    /// frames. The next [`InputActivity`] shows the UI again before it is dispatched (assumed: the
    /// input then reaches the frames).
    pub fn set_ui_shown(&mut self, shown: bool) {
        if self.ui_shown == shown {
            return;
        }
        if !shown {
            // While still shown, so the controls hear it. Releases outside
            // raise no activation; nothing to hand back.
            let mut out = self.cancel_pointer();
            self.set_hover(None, &mut out);
        }
        self.ui_shown = shown;
    }

    /// Whether the UI is shown ([`Self::set_ui_shown`]).
    pub fn ui_shown(&self) -> bool {
        self.ui_shown
    }

    /// The interface toggle, Ctrl+Shift+H: hidden, every UI frame neither
    /// draws nor hit-tests, as under [`Self::set_ui_shown`]`(false)`, and
    /// non-UI frames (the scene) draw on. Unlike it, **the cursor stays** and
    /// input does not show the UI again: only the toggle does. The two hide
    /// independently. Hiding cancels the pointer capture and the hover.
    pub fn set_interface_hidden(&mut self, hidden: bool) {
        if self.interface_hidden == hidden {
            return;
        }
        if hidden {
            let mut out = self.cancel_pointer();
            self.set_hover(None, &mut out);
        }
        self.interface_hidden = hidden;
    }

    /// Whether the interface toggle hides the UI
    /// ([`Self::set_interface_hidden`]).
    pub fn interface_hidden(&self) -> bool {
        self.interface_hidden
    }

    pub(super) fn ui_visible(&self, n: &Node) -> bool {
        !n.ui || (self.ui_shown && !self.interface_hidden && !self.hidden_as_control(n))
    }

    /// The cinematic's control hide. The client hides every HUD piece and
    /// window the game holds. Eden's game children are the root's UI children,
    /// less the frames the cinematic draws ([`Self::set_not_a_control`]).
    /// Hidden, such a frame and its subtree neither draw nor hit-test; each
    /// frame's own shown state is untouched, so clearing it restores every
    /// window as it was. Hiding cancels the pointer capture and the hover, as
    /// [`Self::set_interface_hidden`].
    pub fn set_controls_hidden(&mut self, hidden: bool) {
        if self.controls_hidden == hidden {
            return;
        }
        if hidden {
            let mut out = self.cancel_pointer();
            self.set_hover(None, &mut out);
        }
        self.controls_hidden = hidden;
    }

    /// Whether the game controls are hidden ([`Self::set_controls_hidden`]).
    pub fn controls_hidden(&self) -> bool {
        self.controls_hidden
    }

    /// Top-level frame `id` is not a game control (the cinematic's
    /// letterbox, subtitles and skip button): [`Self::set_controls_hidden`]
    /// leaves it and its subtree shown.
    pub fn set_not_a_control(&mut self, id: FrameId) {
        if let Some(n) = self.node_mut(id) {
            n.game_control = false;
        }
    }

    /// (OURS; the client has no such
    /// mode): while `keep` is given, a top-level game control whose authored
    /// name is not one of `keep` hides as under
    /// [`Self::set_controls_hidden`]. A frame with no name stays (popups,
    /// tooltips, drag icons, the main window's breakout buttons). `None`
    /// shows every window as it was. Hiding cancels the pointer capture and
    /// the hover.
    pub fn set_hud_kept(&mut self, keep: Option<&'static [&'static str]>) {
        if self.hud_kept.is_some() == keep.is_some() {
            return;
        }
        if keep.is_some() {
            let mut out = self.cancel_pointer();
            self.set_hover(None, &mut out);
        }
        self.hud_kept = keep;
    }

    /// Whether `n` sits under a top-level game control while the controls
    /// are hidden, or under one [`Self::set_hud_kept`] does not keep.
    fn hidden_as_control(&self, n: &Node) -> bool {
        if !self.controls_hidden && self.hud_kept.is_none() {
            return false;
        }
        let mut top = n;
        while let Some(parent) = top.parent.and_then(|p| self.node(p)) {
            if parent.parent.is_none() {
                let dropped = self
                    .hud_kept
                    .is_some_and(|keep| top.name.is_some_and(|name| !keep.contains(&name)));
                return top.game_control && (self.controls_hidden || dropped);
            }
            top = parent;
        }
        false
    }

    /// An [`InputActivity`]: shows the UI, then broadcasts it to every
    /// subscriber, hidden ones included.
    pub(super) fn activity(&mut self, out: &mut Vec<Notify>) {
        self.ui_shown = true;
        self.broadcast(&InputActivity, |_, n| out.push(n));
    }

    /// Drops the [`Notify::Activated`] of every closed-gated frame.
    pub(super) fn drop_gated(&self, out: &mut Vec<Notify>) {
        out.retain(|n| !matches!(n, Notify::Activated(id) if !self.gate_open(*id)));
    }

    /// Shows or hides a frame and its subtree. A window's saved row records it.
    pub fn set_visible(&mut self, id: FrameId, visible: bool) {
        let Some(n) = self.node_mut(id) else { return };
        n.visible = visible;
        if let Some(key) = n.window {
            self.write_row_visible(key, visible);
        }
        self.set_shown(id, visible);
    }

    /// Sets `key`'s saved row's visible bit (a row at its defaults when
    /// there is none).
    pub(super) fn write_row_visible(&mut self, key: WindowKey, visible: bool) {
        self.placements
            .rows
            .entry(key)
            .and_modify(|r| r.visible = visible)
            .or_insert(WindowPlacement {
                visible,
                ..WindowPlacement::reset(true)
            });
    }

    /// Shows or hides a frame and its subtree without touching its window's
    /// saved row: a game control the game shows and hides by its own state
    /// (the Trade button while a trade partner is selected) keeps the row's
    /// visible bit, which only the player's window choice sets.
    pub fn set_shown(&mut self, id: FrameId, shown: bool) {
        let Some(n) = self.node_mut(id) else { return };
        n.visible = shown;
        if !shown {
            self.drop_state_under(id);
        }
        self.close_stale_popups();
    }

    /// Whether a frame takes mouse input. A frame that does not is SKIPPED by
    /// the hit test, so press, hover, wheel, cursor and tooltips all reach what
    /// is under it; its children stay hittable. Frames take it by default; the
    /// client's text, image and decoration frames opt out.
    pub fn set_mouse_enabled(&mut self, id: FrameId, enabled: bool) {
        if id == ROOT {
            return;
        }
        if let Some(n) = self.node_mut(id) {
            n.mouse = enabled;
        }
    }

    /// Replaces frame `id`'s non-client chrome (a widget's
    /// lock switch turns its move/size handles on and off).
    pub fn set_nonclient(&mut self, id: FrameId, nonclient: Option<Nonclient>) {
        if id != ROOT
            && let Some(n) = self.node_mut(id)
        {
            n.nonclient = nonclient;
        }
    }

    /// Retired: every ancestor whose control uses the wheel
    /// now takes what the hovered frame leaves unused, with no opt-in; kept
    /// a no-op for the callers that opted in.
    pub fn set_wheel_catch(&mut self, id: FrameId, on: bool) {
        let _ = (id, on);
    }

    /// Whether the frame takes mouse input ([`Self::set_mouse_enabled`]).
    pub fn mouse_enabled(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.mouse)
    }

    /// Whether the frame itself is marked visible.
    pub fn visible(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.visible)
    }

    /// Whether the frame itself is marked enabled (its own flag, as
    /// [`Self::set_enabled`] set it; an ancestor may still disable it).
    pub fn is_enabled(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.enabled)
    }
}
