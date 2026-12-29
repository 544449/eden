//! Pointer input: the input entry and its routing, viewports, moves, double clicks, presses and releases, the look, drags.

use super::{
    Capture, Control, DeviceRect, Element, FrameId, FramePosition, ROOT, Rect, Tree, Unit,
    ViewportEvent, ViewportId, cap_size, control::FrameView, grip_in_view, input::ButtonEvent,
    input::FrameEvent, input::GameInput, input::MouseButton, input::Notify, resize,
    spec::DOUBLE_CLICK_SLOP, spec::DOUBLE_CLICK_TIME, spec::DRAG_THRESHOLD_SQ,
    spec::KEEP_WINDOWS_IN_VIEW, spec::keep_in,
};

impl Tree {
    /// Hit-test, capture from press to release, 4-unit drag threshold,
    /// no snap, no screen clamp, size floored at 10 then min.
    pub fn input(&mut self, ev: GameInput) -> Vec<Notify> {
        let mut out = Vec::new();
        // Hit tests read the laid rects.
        self.settle_layout();
        self.close_stale_popups();
        let active = match ev {
            GameInput::PointerMoved(px) => self.last_px != Some(px),
            GameInput::PointerButton { pressed, .. } | GameInput::Button { pressed, .. } => pressed,
            GameInput::PointerLeft | GameInput::Wheel { .. } | GameInput::PadScroll { .. } => false,
        };
        if active {
            self.activity(&mut out);
        }
        self.route(ev, &mut out);
        self.close_stale_popups();
        self.drop_gated(&mut out);
        out
    }

    pub(super) fn route(&mut self, ev: GameInput, out: &mut Vec<Notify>) {
        match ev {
            GameInput::PointerMoved(px) => {
                let p = self.scale.to_frame(px);
                self.pointer_at(p, out);
                self.viewport_motion(px);
            }
            GameInput::PointerButton {
                pos,
                primary,
                pressed,
            } => {
                let button = if primary {
                    MouseButton::Primary
                } else {
                    MouseButton::Secondary
                };
                self.route(
                    GameInput::Button {
                        pos,
                        button,
                        pressed,
                    },
                    out,
                );
            }
            GameInput::Button {
                pos,
                button,
                pressed,
            } => {
                let p = self.scale.to_frame(pos);
                self.pointer_at(p, out);
                self.viewport_motion(pos);
                let double = pressed && self.double_click(button, pos);
                // A mouse look froze the cursor where it began
                // ([`Self::look_point`]): a button goes to what is there.
                let p = self.look_at.unwrap_or(p);
                if !pressed {
                    self.world_held &= !(1_u8 << button.index());
                }
                match (button, pressed) {
                    (MouseButton::Primary, true) => self.on_press(p, double, out),
                    (MouseButton::Primary, false) => self.on_release(p, out),
                    (_, true) => self.on_other_press(p, button, double, out),
                    (_, false) => self.on_other_release(p, button, out),
                }
                self.update_look(button, pressed, p);
            }
            GameInput::Wheel { pos, delta } => {
                self.on_scroll(pos, delta, out, |c, v| c.wheel(v, delta));
            }
            GameInput::PadScroll { pos, delta } => {
                self.on_scroll(pos, delta[1], out, |c, v| c.pad_scroll(v, delta));
            }
            GameInput::PointerLeft => {
                self.pointer = None;
                self.last_px = None;
                match self.capture {
                    Some(Capture::Control { id, inside: true }) => {
                        self.capture = Some(Capture::Control { id, inside: false });
                        self.send(id, FrameEvent::Leave, out);
                    }
                    Some(_) => {}
                    None if self.pointer_held() => {}
                    None => self.set_hover(None, out),
                }
            }
        }
    }

    /// A scroll at `pos`: `turn` hands it to the frame under the pointer,
    /// `delta` (upward) goes to a camera viewport.
    fn on_scroll(
        &mut self,
        pos: [f32; 2],
        delta: f32,
        out: &mut Vec<Notify>,
        turn: impl Fn(&mut dyn Control, &FrameView<'_>) -> bool,
    ) {
        let p = self.scale.to_frame(pos);
        self.pointer_at(p, out);
        self.viewport_motion(pos);
        // The topmost frame under the pointer, never the focus or a capture,
        // even with a button held, and NO bubbling: a frame that ignores it
        // drops it. The search skips frames that do not take the wheel
        // ([`Self::hit_wheel`]). During a mouse look, at the frozen point.
        let at = self.look_at.unwrap_or(p);
        let Some(id) = self.hit_wheel(at).map(|(f, _)| f).filter(|f| *f != ROOT) else {
            return;
        };
        if let Some(vid) = self.camera_viewport(id) {
            if self.enabled(id) {
                self.viewport_events
                    .push(ViewportEvent::Wheel { id: vid, delta });
            }
            return;
        }
        if self.call(id, &turn) == Some(true) {
            return;
        }
        // OURS: a wheel the hovered
        // frame leaves unused goes up its ancestors to the first
        // whose control uses it (a scroll view, a list, the chat
        // log), the top-level window the last asked; mouse-disabled
        // frames are skipped. The client never bubbles,
        // but its lists' rows take no wheel,
        // so the list under them scrolls there; Eden's rows are
        // frames that would drop it.
        let mut at = self.parent(id);
        while let Some(frame) = at.filter(|f| *f != ROOT) {
            if self.node(frame).is_some_and(|n| n.mouse) && self.call(frame, &turn) == Some(true) {
                return;
            }
            at = self.parent(frame);
        }
    }

    /// The frame's camera viewport, if its control takes camera input.
    pub(super) fn camera_viewport(&self, id: FrameId) -> Option<ViewportId> {
        self.node(id)?.control.camera_viewport()
    }

    /// The camera viewport the buttons held on it capture, with the client's
    /// held-button mask (`1 << button`: left 1, middle
    /// 2, right 4) over the buttons whose press went to it: the primary's
    /// control capture, and each middle / secondary press's target
    /// (`on_other_press`), not only the primary drag.
    pub(super) fn viewport_held(&self) -> Option<(ViewportId, u8)> {
        let primary = match self.capture {
            Some(Capture::Control { id, .. }) => Some((id, MouseButton::Primary)),
            _ => None,
        };
        let others = [MouseButton::Middle, MouseButton::Secondary]
            .into_iter()
            .filter_map(|b| Some((self.button_target.get(b.index()).copied().flatten()?, b)));
        let mut held: Option<(ViewportId, u8)> = None;
        for (frame, button) in primary.into_iter().chain(others) {
            let Some(vid) = self.camera_viewport(frame) else {
                continue;
            };
            let bit = 1_u8 << button.index();
            match held.as_mut() {
                Some((v, mask)) if *v == vid => *mask |= bit,
                Some(_) => {}
                None => held = Some((vid, bit)),
            }
        }
        held
    }

    /// Queues `Drag` for a captured camera viewport, else `Hover` for a
    /// hovered one, then remembers `px` for the next delta.
    pub(super) fn viewport_motion(&mut self, px: [f32; 2]) {
        if let Some((vid, buttons)) = self.viewport_held() {
            if let Some(last) = self.last_px {
                let delta = [px[0] - last[0], px[1] - last[1]];
                if delta != [0.0, 0.0] {
                    self.viewport_events.push(ViewportEvent::Drag {
                        id: vid,
                        delta,
                        buttons,
                    });
                }
            }
            self.last_px = Some(px);
            return;
        }
        match self.capture {
            Some(Capture::Control { .. } | Capture::Nonclient { .. }) => {}
            None => {
                if self.last_px != Some(px)
                    && let Some(h) = self.hovered
                    && let Some(vid) = self.camera_viewport(h)
                    && let Some(r) = self.abs_rect(h)
                {
                    // The slot's own origin (`DrawList::push_viewport`):
                    // snapped without `to_device`'s D3D9 centre bias.
                    let d = self.scale.to_device(r);
                    let bias = super::super::scale::PIXEL_CENTRE_BIAS;
                    let origin = DeviceRect {
                        x: d.x - bias,
                        y: d.y - bias,
                        ..d
                    }
                    .snap_covered();
                    self.viewport_events.push(ViewportEvent::Hover {
                        id: vid,
                        pos: [px[0] - origin.x, px[1] - origin.y],
                    });
                }
            }
        }
        self.last_px = Some(px);
    }

    pub(super) fn viewport_leave(&mut self, id: FrameId) {
        if let Some(vid) = self.camera_viewport(id) {
            self.viewport_events.push(ViewportEvent::Leave { id: vid });
        }
    }

    /// Camera input queued since the last call, for
    /// the composition root to feed to each viewport's camera.
    pub fn take_viewport_events(&mut self) -> Vec<ViewportEvent> {
        std::mem::take(&mut self.viewport_events)
    }

    /// Every event carries the pointer: move there first.
    pub(super) fn pointer_at(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) {
        let moved = self.pointer != Some(p);
        self.pointer = Some(p);
        self.on_move(p, out);
        if moved {
            self.held_moves(p, out);
        }
    }

    pub(super) fn on_move(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) {
        if self.finger.is_some() {
            self.finger_move(p, out);
            return;
        }
        match self.capture {
            Some(Capture::Control { id, inside }) => {
                let now = self.over(id, p);
                if now != inside {
                    self.capture = Some(Capture::Control { id, inside: now });
                    self.send(
                        id,
                        if now {
                            FrameEvent::Enter
                        } else {
                            FrameEvent::Leave
                        },
                        out,
                    );
                }
                self.send(id, FrameEvent::Drag(p), out);
            }
            Some(Capture::Nonclient { .. }) => self.drag(p),
            // Hover is frozen while any button is held, the game view's too.
            None if self.pointer_held() => {}
            None => {
                let t = self.hover_target(p);
                self.set_hover(t, out);
            }
        }
    }

    /// Each secondary / middle capture gets a real move, with `inside`.
    pub(super) fn held_moves(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) {
        for button in [MouseButton::Middle, MouseButton::Secondary] {
            if let Some(id) = self.button_target.get(button.index()).copied().flatten() {
                let inside = self.over(id, p);
                if let Some(Some(n)) = self.call(id, |c, v| c.held_move(v, button, p, inside)) {
                    out.push(n);
                }
            }
        }
    }

    /// Whether this press is the second of a double click: same button,
    /// within [`DOUBLE_CLICK_TIME`] on the tree clock and
    /// [`DOUBLE_CLICK_SLOP`] device pixels of the previous press, whatever
    /// frame it lands on (the OS decides for the client's one window). A
    /// double click does not start another: the third press is single.
    pub(super) fn double_click(&mut self, button: MouseButton, px: [f32; 2]) -> bool {
        let now = self.clock;
        let double = self.last_press.is_some_and(|(b, at, t)| {
            b == button
                && (px[0] - at[0]).abs() <= DOUBLE_CLICK_SLOP
                && (px[1] - at[1]).abs() <= DOUBLE_CLICK_SLOP
                && now - t <= DOUBLE_CLICK_TIME
        });
        self.last_press = if double {
            None
        } else {
            Some((button, px, now))
        };
        double
    }

    /// Popup dismissal on a press of any button, before it is dispatched: a popup survives only
    /// if the hit frame is inside it or is its owner (the owner toggles it itself). The rest
    /// close, and the press still goes on to the hit frame.
    pub(super) fn popup_press(&mut self, hit: Option<FrameId>) {
        let keep = hit.and_then(|h| {
            self.popups
                .iter()
                .rposition(|pp| pp.owner == h || self.is_under(h, pp.id))
        });
        self.close_popups_from(keep.map_or(0, |i| i.saturating_add(1)));
    }

    /// Whether any button holds a capture on a game-UI frame.
    pub(super) fn any_held(&self) -> bool {
        self.capture.is_some()
            || self.finger.is_some()
            || self.button_target.iter().any(Option::is_some)
    }

    /// Whether any button is held, on a game-UI frame or on the game view
    /// ([`Self::world_held`]): the hover does not follow the pointer then
    /// (in the client, with any button held only the captured frames get the
    /// move).
    pub(super) fn pointer_held(&self) -> bool {
        self.any_held() || self.world_held != 0
    }

    /// The buttons held on the game view, `1 << index`. The composition root
    /// hands the tree the presses no frame takes and their releases (the
    /// client's game view is a frame, so its presses are in the held mask).
    pub const fn world_held(&self) -> u8 {
        self.world_held
    }

    /// Where a mouse look froze the pointer, if one holds it: a
    /// right or middle press on the game view or on a camera viewport (the
    /// pregame orbit) starts it, the last such release ends it. The
    /// client's look is the UI's mouse-delta mode, which keeps the cursor
    /// where the press hit; Eden's hidden cursor
    /// keeps moving, so while a look holds no move changes the hover, a
    /// press or the wheel lands at this point, and over the game view the
    /// game-UI layer does not want the pointer ([`Self::wants_pointer`]).
    pub const fn look_point(&self) -> Option<[Unit; 2]> {
        self.look_at
    }

    /// The look after a button's transition at `p` ([`Self::look_point`]).
    pub(super) fn update_look(&mut self, button: MouseButton, pressed: bool, p: [Unit; 2]) {
        let looks = |t: &Self, b: MouseButton| {
            t.world_held & (1 << b.index()) != 0
                || t.button_target
                    .get(b.index())
                    .copied()
                    .flatten()
                    .is_some_and(|f| t.camera_viewport(f).is_some())
        };
        let any = [MouseButton::Middle, MouseButton::Secondary]
            .into_iter()
            .any(|b| looks(self, b));
        if !any {
            self.look_at = None;
        } else if pressed && button != MouseButton::Primary && self.look_at.is_none() {
            self.look_at = Some(p);
        }
    }

    pub(super) fn send_button(&mut self, id: FrameId, ev: ButtonEvent, out: &mut Vec<Notify>) {
        if let Some(Some(n)) = self.call(id, |c, v| c.button(v, ev)) {
            out.push(n);
        }
    }

    pub(super) fn local(&self, id: FrameId, p: [Unit; 2]) -> [Unit; 2] {
        self.abs_rect(id).map_or(p, |r| [p[0] - r.x, p[1] - r.y])
    }

    /// A secondary or middle press takes the left press's path: the frame under the pointer
    /// that takes this button
    /// ([`Control::takes_other_buttons`](super::control::Control::takes_other_buttons)), its
    /// window raised, popups dismissed, and a capture for THIS button (the release goes back
    /// to it). Never a keyboard-focus change, and no window move or resize.
    pub(super) fn on_other_press(
        &mut self,
        p: [Unit; 2],
        button: MouseButton,
        double: bool,
        out: &mut Vec<Notify>,
    ) {
        let hit = self.hit_other(p).map(|(f, _)| f);
        if let Some(h) = hit.filter(|f| *f != ROOT) {
            self.raise_top_level(h);
        }
        self.popup_press(hit);
        if hit.is_none_or(|f| f == ROOT) {
            // The game view holds the button.
            self.world_held |= 1 << button.index();
        }
        let Some(id) = hit.filter(|f| *f != ROOT && self.enabled(*f)) else {
            return;
        };
        if let Some(slot) = self.button_target.get_mut(button.index()) {
            *slot = Some(id);
        }
        self.count_press(p);
        let ev = ButtonEvent {
            button,
            pressed: true,
            pos: self.local(id, p),
            inside: self.over(id, p),
            double,
        };
        self.send_button(id, ev, out);
    }

    /// Its release goes to the frame its press went to.
    pub(super) fn on_other_release(
        &mut self,
        p: [Unit; 2],
        button: MouseButton,
        out: &mut Vec<Notify>,
    ) {
        let Some(id) = self
            .button_target
            .get_mut(button.index())
            .and_then(Option::take)
        else {
            return;
        };
        let ev = ButtonEvent {
            button,
            pressed: false,
            pos: self.local(id, p),
            inside: self.over(id, p),
            double: false,
        };
        self.clipboard_from = Some(id);
        self.send_button(id, ev, out);
    }

    pub(super) fn on_press(&mut self, p: [Unit; 2], double: bool, out: &mut Vec<Notify>) {
        // A finger whose lift never came.
        self.finger = None;
        self.released = None;
        if self.capture.is_some() {
            return;
        }
        // Raise, dismiss popups, then dispatch to the hit frame.
        let hit = self.hit(p);
        let hit_id = hit.map(|(f, _)| f);
        if let Some(h) = hit_id.filter(|f| *f != ROOT) {
            self.raise_top_level(h);
        }
        self.popup_press(hit_id);
        let Some((id, element)) = hit else {
            return;
        };
        if id == ROOT {
            // A left press on the game view clears the keyboard focus.
            self.set_key_focus(None);
            // The game view holds the button.
            self.world_held |= 1 << MouseButton::Primary.index();
            return;
        }
        if element == Element::Client && self.finger_press(id, p, double) {
            return;
        }
        self.press_on(id, element, p, double, out);
    }

    /// A left press at `p` on `element` of frame `id`: focus, capture and the
    /// press itself.
    pub(super) fn press_on(
        &mut self,
        id: FrameId,
        element: Element,
        p: [Unit; 2],
        double: bool,
        out: &mut Vec<Notify>,
    ) {
        self.leave_text_of_other_dialog(id);
        if !self.enabled(id) {
            return;
        }
        // A press on a dialog itself focuses its first tab stop, only while
        // NOTHING holds the focus: an edit keeps it when another window is
        // clicked to the front. Another dialog's edit has just lost it, above.
        if self.children(ROOT).contains(&id) && self.key_focus().is_none() {
            let first = self.tab_ring(id).first().copied();
            if first.is_some() {
                self.set_key_focus(first);
            }
        }
        match element {
            Element::Client => {
                // A LEFT press on a tab-stop control focuses it; on any other
                // frame the focus stays.
                if self.can_focus(id) {
                    self.set_key_focus(Some(id));
                    self.text_tap |= self.key_focus_takes_text();
                }
                self.set_hover(Some(id), out);
                self.capture = Some(Capture::Control { id, inside: true });
                self.count_press(p);
                let local = self.local(id, p);
                self.send(id, FrameEvent::Press(local), out);
                let ev = ButtonEvent {
                    button: MouseButton::Primary,
                    pressed: true,
                    pos: local,
                    inside: true,
                    double,
                };
                self.send_button(id, ev, out);
            }
            // A double click on a collapsible
            // window's caption collapses or restores it (no drag).
            Element::Caption
                if double && self.collapsible.contains(&id) && !self.titleless.contains(&id) =>
            {
                self.toggle_collapsed(id);
            }
            Element::Caption | Element::Grip { .. } => {
                if self.node(id).is_some_and(|n| n.control.place_handle()) {
                    self.set_key_focus(Some(id));
                }
                self.set_hover(None, out);
                let start_rect = self.rect(id).unwrap_or_default();
                self.count_press(p);
                self.capture = Some(Capture::Nonclient {
                    window: id,
                    element,
                    start: self.clamp_cursor(p),
                    start_rect,
                    active: false,
                });
                if element == Element::Caption {
                    self.stack_start(id);
                }
            }
        }
    }

    fn count_press(&mut self, p: [Unit; 2]) {
        self.presses = (self.presses.0.wrapping_add(1), p);
    }

    pub(super) fn on_release(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) {
        self.released = Some(p);
        if self.finger_lift(p, out) {
            return;
        }
        match self.capture.take() {
            Some(Capture::Control { id, inside }) => {
                // Re-arm the capture so the control's view still says pressed/inside.
                self.capture = Some(Capture::Control { id, inside });
                self.send(id, FrameEvent::Release { inside }, out);
                let ev = ButtonEvent {
                    button: MouseButton::Primary,
                    pressed: false,
                    pos: self.local(id, p),
                    inside,
                    double: false,
                };
                self.send_button(id, ev, out);
                self.capture = None;
                if !inside {
                    self.hovered = None;
                    self.viewport_leave(id);
                }
            }
            Some(Capture::Nonclient {
                window,
                element,
                active: true,
                ..
            }) => {
                out.push(if element == Element::Caption {
                    Notify::Moved(window)
                } else {
                    Notify::Resized(window)
                });
                self.save_placement(window);
                self.stack_drop(out);
                self.raise_stack(window);
            }
            Some(Capture::Nonclient { .. }) | None => {}
        }
        self.stack.clear();
        // Another button still held keeps the hover frozen.
        if self.pointer_held() {
            return;
        }
        let t = self.hover_target(p);
        self.set_hover(t, out);
    }

    /// The client normalises the cursor to the root and clamps it to `[0, 1]`,
    /// so the grab point never leaves the screen.
    pub(super) fn clamp_cursor(&self, p: [Unit; 2]) -> [Unit; 2] {
        let s = self.scale.screen;
        [
            p[0].clamp(0.0, s[0].max(0.0)),
            p[1].clamp(0.0, s[1].max(0.0)),
        ]
    }

    pub(super) fn drag(&mut self, p: [Unit; 2]) {
        let Some(Capture::Nonclient {
            window,
            element,
            start,
            start_rect,
            ..
        }) = self.capture
        else {
            return;
        };
        let p = self.clamp_cursor(p);
        let d = [p[0] - start[0], p[1] - start[1]];
        if d[0] * d[0] + d[1] * d[1] <= DRAG_THRESHOLD_SQ {
            return;
        }
        let min = self.min_size(window);
        let max = self
            .node(window)
            .and_then(|n| n.nonclient)
            .map_or([Unit::INFINITY; 2], |nc| {
                [nc.max[0].max(min[0]), nc.max[1].max(min[1])]
            });
        let grip_rect = |x, y| cap_size(resize(start_rect, d, x, y, min), x, y, max);
        let rect = match element {
            Element::Client => return,
            // A snap group's member snaps and carries the stack under it.
            Element::Caption if self.snap_groups.contains_key(&window) => {
                self.stack_drag(window, start_rect, start_rect.translate(d))
            }
            Element::Caption if KEEP_WINDOWS_IN_VIEW && self.is_top_level(window) => {
                keep_in(start_rect.translate(d), self.keep_area(window))
            }
            Element::Caption => start_rect.translate(d),
            // A top-level window's grip stops at the screen edge
            // (the grab point sits inside the corner, so the clamped cursor
            // alone would let the frame run a few units past it).
            Element::Grip { x, y } if KEEP_WINDOWS_IN_VIEW && self.is_top_level(window) => {
                grip_in_view(grip_rect(x, y), start_rect, self.keep_area(window))
            }
            Element::Grip { x, y } => grip_rect(x, y),
        };
        // A drag never stores a non-finite rect.
        if !rect.is_finite() {
            return;
        }
        self.capture = Some(Capture::Nonclient {
            window,
            element,
            start,
            start_rect,
            active: true,
        });
        // An anchored frame (a panel inside another window,
        // e.g. the world map's info panel) keeps the dragged rect as its
        // anchored placement; else the relayout below puts it back.
        let anchored = self
            .node(window)
            .filter(|_| !self.hud.contains_key(&window))
            .and_then(|n| n.position.map(|p| (p.flags, n.parent.unwrap_or(ROOT))));
        let position = anchored.map(|(flags, parent)| {
            let [l, t, _, _] = self.content_inset(parent);
            let local = Rect::new(rect.x - l, rect.y - t, rect.w, rect.h);
            FramePosition::from_rect(local, self.content_size(parent), flags)
        });
        if let Some(n) = self.node_mut(window) {
            n.rect = rect;
            if position.is_some() {
                n.position = position;
            }
        }
        self.relayout();
    }
}
