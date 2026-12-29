//! Hit testing: the modal, hover, the hit searches and regions, grips, the hit path and paint order, facts, calls into controls, hover changes.

use super::{
    Capture, ControlFlow, Element, FrameId, Node, ROOT, Rect, ResizeMode, Search, TextSource, Tree,
    Unit, caption_rect, child_origin, client_rect, control::Control, control::FrameView,
    draw_child_clip, grip_at, grip_regions, input::FrameEvent, input::Notify, opacity_byte,
    own_clip, place_regions, spec::Nonclient,
};
use crate::game::window_styles::WindowKind;

impl Tree {
    /// The topmost modal frame that is shown (`FrameSpec::modal`), or `None`.
    ///
    /// While one is up: a pointer search that misses it ends with no frame, and
    /// key registrations outside it are dropped, the focused control exempt.
    /// Adding one takes the key focus, and removing it gives the focus back.
    /// **Assumed**: a hidden modal frame does not count (the search walks shown
    /// frames).
    pub fn modal(&self) -> Option<FrameId> {
        self.modals
            .iter()
            .rev()
            .map(|m| m.frame)
            .find(|m| self.shown(*m))
    }

    /// Whether `id` was made modal ([`FrameSpec::modal`](super::spec::FrameSpec::modal)).
    pub(super) fn is_modal(&self, id: FrameId) -> bool {
        self.modals.iter().any(|m| m.frame == id)
    }

    /// Whether `f` may take a key registration: no modal is up, or `f` is the
    /// topmost modal or inside it.
    pub(super) fn in_modal(&self, f: FrameId) -> bool {
        self.modal().is_none_or(|m| self.is_under(f, m))
    }

    /// The frame under the pointer, if any.
    pub fn hovered(&self) -> Option<FrameId> {
        self.hovered
    }

    /// The topmost frame under `p` and the element hit: popups first, newest
    /// first, then the root tree.
    pub(super) fn hit(&self, p: [Unit; 2]) -> Option<(FrameId, Element)> {
        self.hit_search(p, Search::Any)
    }

    /// [`Self::hit`] for a right or middle press: frames that do
    /// not take one ([`Control::takes_other_buttons`]) are skipped, not
    /// blocking, so the press reaches what lies under them.
    pub(super) fn hit_other(&self, p: [Unit; 2]) -> Option<(FrameId, Element)> {
        self.hit_search(p, Search::OtherButton)
    }

    /// [`Self::hit`] for the wheel: frames that do not take it
    /// ([`Control::takes_wheel`]) are skipped, not blocking.
    pub(super) fn hit_wheel(&self, p: [Unit; 2]) -> Option<(FrameId, Element)> {
        self.hit_search(p, Search::Wheel)
    }

    /// [`Self::hit`], `wheel`: the wheel's search ([`Self::hit_wheel`]).
    pub(super) fn hit_search(&self, p: [Unit; 2], wheel: Search) -> Option<(FrameId, Element)> {
        if let Some((_, f, e)) = self.popup_hit(p, wheel) {
            return Some((f, e));
        }
        match self.hit_in(ROOT, [0.0, 0.0], self.node(ROOT)?.rect, p, wheel) {
            ControlFlow::Break(found) => found,
            ControlFlow::Continue(()) => None,
        }
    }

    /// One frame's subtree under `p`: `Break(Some(hit))`; `Continue` when
    /// nothing in it is under `p`; `Break(None)` when a shown modal frame
    /// did not hit — the search then ends with no frame, so nothing beneath a
    /// modal dialog is reached.
    pub(super) fn hit_in(
        &self,
        id: FrameId,
        origin: [Unit; 2],
        clip: Rect,
        p: [Unit; 2],
        wheel: Search,
    ) -> ControlFlow<Option<(FrameId, Element)>> {
        match self.hit_frame(id, origin, clip, p, wheel) {
            ControlFlow::Continue(()) if self.is_modal(id) && self.shown(id) => {
                ControlFlow::Break(None)
            }
            flow => flow,
        }
    }

    /// [`Self::hit_in`] before this frame's own modal stop (a stop deeper in
    /// the subtree is already a `Break(None)`).
    pub(super) fn hit_frame(
        &self,
        id: FrameId,
        origin: [Unit; 2],
        clip: Rect,
        p: [Unit; 2],
        wheel: Search,
    ) -> ControlFlow<Option<(FrameId, Element)>> {
        let Some(n) = self.node(id).filter(|n| n.visible) else {
            return ControlFlow::Continue(());
        };
        // Faded out ([`Self::shown`]); a parent's own 0 already stopped here.
        if n.opacity < 1.0 && opacity_byte(self.effective_opacity(id)) == 0 {
            return ControlFlow::Continue(());
        }
        let abs = self.placed(id).unwrap_or(n.rect).translate(origin);
        if !clip.hit(p) {
            return ControlFlow::Continue(());
        }
        // Every shown frame is searched, and a frame's hit clip is its parent's
        // client clip: a child is hit outside its parent's rect unless a
        // clipping frame above cuts it (the draw clip).
        let inner = draw_child_clip(n, abs, clip);
        let inner_origin = child_origin(n, [abs.x, abs.y]);
        for c in n.children.iter().rev() {
            self.hit_in(*c, inner_origin, inner, p, wheel)?;
        }
        if !abs.hit(p) {
            // Only Edges mode's bands and a customize handle's squares reach
            // outside the frame rect.
            return n
                .nonclient
                .filter(|nc| {
                    (self.grip_mode(id, n, *nc) == ResizeMode::Edges || n.control.place_handle())
                        && self.ui_visible(n)
                })
                .and_then(|nc| self.grip_under((id, n), nc, abs, p))
                .map_or(ControlFlow::Continue(()), |g| {
                    ControlFlow::Break(Some((id, g)))
                });
        }
        // The search is topmost first, so a child covering the grip or the
        // caption wins (walked above); then the window's own order: grip,
        // close, …, caption.
        let local = [p[0] - abs.x, p[1] - abs.y];
        // No title strip, the body moves it.
        let titleless = self.titleless.contains(&id);
        if !n.mouse
            || match wheel {
                Search::Any => false,
                Search::Wheel => !n.control.takes_wheel(),
                Search::OtherButton => !n.control.takes_other_buttons(),
            }
            || !self.ui_visible(n)
            || !n.control.hit_test(local, [abs.w, abs.h])
            || (titleless && local[1] < super::super::widgets::window_frame::CAPTION_STRIP)
        {
            // Skipped, not blocking: what is under it gets the event.
            return ControlFlow::Continue(());
        }
        let element = n.nonclient.map_or(Element::Client, |nc| {
            if let Some(g) = self.grip_under((id, n), nc, abs, p) {
                g
            } else if !self.move_locked.contains(&id)
                && (titleless
                    || (!n.control.claims_point(local, [abs.w, abs.h])
                        && caption_rect(nc.caption, abs.w).hit(local)))
            {
                Element::Caption
            } else {
                Element::Client
            }
        });
        ControlFlow::Break(Some((id, element)))
    }

    /// A frame's grip regions in precedence order: a customize handle's
    /// [`place_regions`], else the window grips ([`grip_regions`]).
    pub(super) fn regions(&self, id: FrameId, n: &Node, abs: Rect) -> Vec<(Rect, Element)> {
        match n.nonclient {
            Some(_) if n.control.place_handle() => place_regions(abs),
            Some(nc) => grip_regions(abs, nc.resizable, self.grip_mode(id, n, nc)),
            None => Vec::new(),
        }
    }

    /// A window's grip mode: a GWToolbox window drawn in the dialog skin
    /// (the bands sit on its border) and not collapsed always resizes from
    /// its edges too (`ImGui`'s `ConfigWindowsResizeFromEdges`, on in
    /// GWToolbox); any other takes the layout's [`ResizeMode`].
    pub(super) fn grip_mode(&self, id: FrameId, n: &Node, nc: Nonclient) -> ResizeMode {
        let skin = n.control.window().is_some_and(|w| !w.bare());
        if nc.kind == WindowKind::Toolbox && skin && !self.is_collapsed(id) {
            ResizeMode::Edges
        } else {
            self.placements.resize_mode
        }
    }

    /// The grip of `n` (frame `id`) under `p` (absolute frame units), if any.
    pub(super) fn grip_under(
        &self,
        (id, n): (FrameId, &Node),
        nc: Nonclient,
        abs: Rect,
        p: [Unit; 2],
    ) -> Option<Element> {
        if n.control.place_handle() {
            place_regions(abs)
                .into_iter()
                .find(|(r, _)| r.hit(p))
                .map(|(_, e)| e)
        } else {
            grip_at(abs, nc.resizable, self.grip_mode(id, n, nc), p)
        }
    }

    /// Hit path, root first, innermost last (for [`super::inspect::probe`]).
    pub(crate) fn hit_path(&self, p: [Unit; 2]) -> Vec<FrameId> {
        let mut path = Vec::new();
        if let Some((f, _)) = self.hit(p) {
            let mut cur = Some(f);
            while let Some(c) = cur {
                path.push(c);
                cur = self.node(c).and_then(|n| n.parent);
            }
        }
        path.reverse();
        path
    }

    /// Every live frame in paint order: the root tree (parents before
    /// children, later siblings after), then each popup's subtree, oldest first.
    pub(crate) fn paint_order(&self) -> Vec<FrameId> {
        self.paint_order_into(|_| true)
    }

    /// [`Self::paint_order`] without the frames `enter` refuses and all that
    /// is under them.
    pub(super) fn paint_order_into(&self, enter: impl Fn(&Node) -> bool) -> Vec<FrameId> {
        let mut out = Vec::new();
        let starts = std::iter::once(ROOT).chain(self.popups.iter().map(|p| p.id));
        for start in starts {
            let mut stack = vec![start];
            while let Some(id) = stack.pop() {
                if let Some(n) = self.node(id).filter(|n| enter(n)) {
                    out.push(id);
                    stack.extend(n.children.iter().rev());
                }
            }
        }
        out
    }

    /// Whether frame `id` narrows its children's draw clip
    /// ([`Control::clips_self`], [`draw_child_clip`]).
    pub(crate) fn clips_children(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.control.clips_self())
    }

    /// The probe facts of one frame: kind, absolute rect, hovered, pressed,
    /// enabled, text source.
    pub(crate) fn facts(
        &self,
        id: FrameId,
    ) -> Option<(&'static str, Rect, bool, bool, bool, TextSource)> {
        let n = self.node(id)?;
        let enabled = self.enabled(id);
        Some((
            n.control.kind(),
            self.abs_rect(id)?,
            self.is_hovered(id) && enabled,
            self.is_pressed(id),
            enabled,
            n.control.text_source(),
        ))
    }

    pub(super) fn is_hovered(&self, id: FrameId) -> bool {
        match self.capture {
            Some(Capture::Control { id: c, inside }) => c == id && inside,
            _ => self.hovered == Some(id),
        }
    }

    pub(super) fn is_pressed(&self, id: FrameId) -> bool {
        matches!(self.capture, Some(Capture::Control { id: c, inside: true }) if c == id)
    }

    /// Calls `f` on an enabled, shown frame's control with its current view:
    /// the one place every control hook is reached through.
    pub(super) fn call<R>(
        &mut self,
        id: FrameId,
        f: impl FnOnce(&mut dyn Control, &FrameView<'_>) -> R,
    ) -> Option<R> {
        if !self.enabled(id) || !self.shown(id) {
            return None;
        }
        self.call_raw(id, f)
    }

    /// As [`Self::call`] without the shown/enabled check (a focus loss must
    /// reach a control that was just hidden or disabled).
    pub(super) fn call_raw<R>(
        &mut self,
        id: FrameId,
        f: impl FnOnce(&mut dyn Control, &FrameView<'_>) -> R,
    ) -> Option<R> {
        let rect = self.abs_rect(id)?;
        let clip = self.clip_of(id);
        let (hovered, pressed) = (self.is_hovered(id), self.is_pressed(id));
        let pointer = self.pointer.filter(|_| hovered);
        let popup_open = self.popup_of(id).is_some();
        let focused = self.key_focus == Some(id);
        let scale = &self.scale;
        let i = self.live(id)?;
        let node = self.nodes.get_mut(i).and_then(Option::as_mut)?;
        let view = FrameView {
            id,
            rect,
            clip,
            hovered,
            pressed,
            enabled: true,
            pointer,
            popup_open,
            focused,
            caret_on: focused && self.blink_on,
            clips_self: node.control.clips_self(),
            own_clip: own_clip(node, rect),
            client: client_rect(node, rect),
            scale,
        };
        Some(f(node.control.as_mut(), &view))
    }

    /// Delivers `ev` to an enabled frame's control.
    pub(super) fn send(&mut self, id: FrameId, ev: FrameEvent, out: &mut Vec<Notify>) {
        let n = self.call(id, |c, v| c.event(v, ev)).flatten();
        if let Some(n) = self.note_close(n) {
            out.push(n);
        }
    }

    pub(super) fn set_hover(&mut self, new: Option<FrameId>, out: &mut Vec<Notify>) {
        if self.hovered == new {
            return;
        }
        if let Some(old) = self.hovered.take() {
            self.send(old, FrameEvent::Leave, out);
            self.viewport_leave(old);
        }
        self.hovered = new;
        if let Some(n) = new {
            self.send(n, FrameEvent::Enter, out);
        }
    }

    /// The non-root frame under `p`, for hover, enabled or not, as in the
    /// client. A disabled frame gets no events here ([`Self::send`]), but draws
    /// hovered ([`FrameView::hovered`]).
    pub(super) fn hover_target(&self, p: [Unit; 2]) -> Option<FrameId> {
        self.hit(p).map(|(f, _)| f).filter(|f| *f != ROOT)
    }
}
