//! Identity and lookup (code, name, child, find), parent / children / siblings, the
//! captures, rects and clips, the pointer queries and the minimum sizes.

use std::any::Any;

use super::{
    super::scale::{Rect, Unit},
    Capture, FrameId, ROOT, Tree,
    control::Control,
    geometry::{child_origin, draw_child_clip, frame_name_hash},
    input::{ButtonEvent, FrameEvent, MouseButton, Notify},
    opacity_byte,
};

impl Tree {
    /// Gives a frame its identity: the child code (what [`Self::child`] looks
    /// up) and an AUTHORED name (the form key, e.g. `"GmView-Dialog"`; never
    /// runtime text).
    ///
    /// The code is an authored number, NOT a position among the siblings.
    pub fn set_identity(&mut self, id: FrameId, code: Option<u32>, name: Option<&'static str>) {
        if let Some(n) = self.node_mut(id) {
            n.code = code;
            n.name = name;
        }
    }

    /// The frame's child code, if it has one.
    pub fn code(&self, id: FrameId) -> Option<u32> {
        self.node(id).and_then(|n| n.code)
    }

    /// The frame's authored name, if it has one.
    pub fn name(&self, id: FrameId) -> Option<&'static str> {
        self.node(id).and_then(|n| n.name)
    }

    /// The authored name of the window that `notify`'s frame is in, if it has
    /// one.
    pub fn notify_window(&self, notify: Notify) -> Option<&'static str> {
        let mut id = match notify {
            Notify::Activated(id)
            | Notify::DoubleClicked(id)
            | Notify::CheckedOn(id)
            | Notify::CheckedOff(id)
            | Notify::Moved(id)
            | Notify::Resized(id)
            | Notify::CloseClicked(id)
            | Notify::EditChanged(id)
            | Notify::EditEscape(id)
            | Notify::EscapeClosed(id)
            | Notify::Selected { id, .. } => id,
            Notify::SelectAgent { .. } | Notify::ClickAgent { .. } | Notify::ActAgent { .. } => {
                return None;
            }
        };
        while let Some(parent) = self.parent(id).filter(|parent| *parent != ROOT) {
            id = parent;
        }
        self.name(id)
    }

    /// The direct child of `parent` with that code. With duplicate codes, the
    /// first in sibling order.
    pub fn child(&self, parent: FrameId, code: u32) -> Option<FrameId> {
        self.children(parent)
            .iter()
            .copied()
            .find(|c| self.code(*c) == Some(code))
    }

    /// The direct child whose name hashes equal, so the match is
    /// case-insensitive like the client's. Takes `&'static str` so only
    /// authored names are ever looked up. There is no path lookup; descend with
    /// repeated calls.
    pub fn find_child_by_name(&self, parent: FrameId, name: &'static str) -> Option<FrameId> {
        self.find_child_by_hash(parent, frame_name_hash(name))
    }

    /// As [`Self::find_child_by_name`], by a precomputed [`frame_name_hash`].
    pub fn find_child_by_hash(&self, parent: FrameId, hash: u32) -> Option<FrameId> {
        self.children(parent)
            .iter()
            .copied()
            .find(|c| self.name(*c).is_some_and(|n| frame_name_hash(n) == hash))
    }

    /// GWCA's `GetFrameByLabel` (`UIMgr.cpp` 1229–1240): the first
    /// live frame, in frame-id order, whose
    /// authored name hashes to `hash` ([`frame_name_hash`], the case-insensitive string hash).
    #[must_use]
    pub fn find_by_hash(&self, hash: u32) -> Option<FrameId> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| Some((i, n.as_ref()?)))
            .find(|(_, n)| n.name.is_some_and(|name| frame_name_hash(name) == hash))
            .map(|(i, _)| self.id_at(i))
    }

    /// The parent (`None` for the root; the root for a popup).
    pub fn parent(&self, id: FrameId) -> Option<FrameId> {
        self.node(id).and_then(|n| n.parent)
    }

    /// Direct children in sibling order, which is paint order (a raised
    /// window moves to the end). A popup is not listed under the root.
    pub fn children(&self, id: FrameId) -> &[FrameId] {
        self.node(id).map_or(&[], |n| n.children.as_slice())
    }

    /// The next sibling in [`Self::children`] order.
    pub fn next_sibling(&self, id: FrameId) -> Option<FrameId> {
        let sibs = self.children(self.parent(id)?);
        let i = sibs.iter().position(|c| *c == id)?;
        sibs.get(i.checked_add(1)?).copied()
    }

    /// The previous sibling in [`Self::children`] order.
    pub fn prev_sibling(&self, id: FrameId) -> Option<FrameId> {
        let sibs = self.children(self.parent(id)?);
        let i = sibs.iter().position(|c| *c == id)?;
        sibs.get(i.checked_sub(1)?).copied()
    }

    pub(super) fn drop_state_under(&mut self, id: FrameId) {
        if self.hovered.is_some_and(|h| self.is_under(h, id)) {
            self.hovered = None;
        }
        if self.key_focus.is_some_and(|f| self.is_under(f, id)) {
            self.set_key_focus(None);
        }
        self.cancel_captures(|t, f| t.is_under(f, id));
    }

    /// Ends every capture (all three buttons) as the client does: each captured
    /// frame gets its release with `inside` false, so no frame misses its up. A
    /// window move or resize in progress stops where it is. For the composition
    /// root on a window focus loss; hiding or disabling a frame does it for
    /// that subtree. Returns the notifies the releases raised.
    pub fn cancel_pointer(&mut self) -> Vec<Notify> {
        // The game view's buttons and a look go too.
        self.world_held = 0;
        self.look_at = None;
        let mut out = self.cancel_captures(|_, _| true);
        self.drop_gated(&mut out);
        out
    }

    pub(super) fn cancel_captures(
        &mut self,
        which: impl Fn(&Tree, FrameId) -> bool,
    ) -> Vec<Notify> {
        if self.finger.as_ref().is_some_and(|f| which(self, f.frame())) {
            self.finger = None;
        }
        let mut out = Vec::new();
        let up = |button| ButtonEvent {
            button,
            pressed: false,
            pos: [0.0, 0.0],
            inside: false,
            double: false,
        };
        match self.capture {
            Some(Capture::Control { id, .. }) if which(self, id) => {
                self.capture = Some(Capture::Control { id, inside: false });
                let pos = self.pointer.map_or([0.0, 0.0], |p| self.local(id, p));
                let release = FrameEvent::Release { inside: false };
                let n = self.call_raw(id, |c, v| c.event(v, release)).flatten();
                if let Some(n) = self.note_close(n) {
                    out.push(n);
                }
                let ev = ButtonEvent {
                    pos,
                    ..up(MouseButton::Primary)
                };
                if let Some(Some(n)) = self.call_raw(id, |c, v| c.button(v, ev)) {
                    out.push(n);
                }
                self.capture = None;
            }
            Some(Capture::Nonclient { window, .. }) if which(self, window) => {
                self.capture = None;
            }
            _ => {}
        }
        for button in [MouseButton::Middle, MouseButton::Secondary] {
            let Some(id) = self.button_target.get(button.index()).copied().flatten() else {
                continue;
            };
            if !which(self, id) {
                continue;
            }
            if let Some(slot) = self.button_target.get_mut(button.index()) {
                *slot = None;
            }
            let pos = self.pointer.map_or([0.0, 0.0], |p| self.local(id, p));
            if let Some(Some(n)) =
                self.call_raw(id, |c, v| c.button(v, ButtonEvent { pos, ..up(button) }))
            {
                out.push(n);
            }
        }
        out
    }

    pub(super) fn is_under(&self, f: FrameId, ancestor: FrameId) -> bool {
        let mut cur = Some(f);
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.node(c).and_then(|n| n.parent);
        }
        false
    }

    /// The control, downcast.
    pub fn control_mut<C: Control + 'static>(&mut self, id: FrameId) -> Option<&mut C> {
        let control: &mut dyn Any = self.node_mut(id)?.control.as_mut();
        control.downcast_mut::<C>()
    }

    /// The window chrome frame `id` draws
    /// ([`Control::window_mut`]), its own or the one its control wraps.
    pub fn window_chrome_mut(
        &mut self,
        id: FrameId,
    ) -> Option<&mut super::super::widgets::window_frame::Window> {
        self.node_mut(id)?.control.window_mut()
    }

    /// [`Self::window_chrome_mut`], read only ([`Control::window`]).
    #[must_use]
    pub fn window_chrome(
        &self,
        id: FrameId,
    ) -> Option<&super::super::widgets::window_frame::Window> {
        self.node(id)?.control.window()
    }

    /// The parent-relative rect, as laid ([`Self::placed`]).
    pub fn rect(&self, id: FrameId) -> Option<Rect> {
        self.placed(id)
    }

    /// Sets the parent-relative rect.
    pub fn set_rect(&mut self, id: FrameId, rect: Rect) {
        // A non-finite rect is never stored.
        if id != ROOT
            && rect.is_finite()
            && let Some(n) = self.node_mut(id)
        {
            n.rect = rect;
        }
        self.fit_window(id);
        self.relayout();
        self.close_stale_popups();
    }

    /// [`Self::set_rect`] for a frame its host places every picture (a name
    /// tag). No layout reads where a frame stands, so a move at the same
    /// size leaves the tree's layout as it is, and the same rect again does
    /// nothing. A frame the layout itself places (an anchor, its parent's
    /// code layout) or a window goes through [`Self::set_rect`].
    pub fn move_rect(&mut self, id: FrameId, rect: Rect) {
        let Some(n) = self.node(id) else { return };
        #[expect(clippy::float_cmp, reason = "any other size is laid out")]
        let same_size = n.rect.w == rect.w && n.rect.h == rect.h;
        let placed_by_layout = n.position.is_some()
            || n.nonclient.is_some()
            || n.parent.is_some_and(|p| self.code_layouts.contains_key(&p));
        if !same_size || placed_by_layout || id == ROOT {
            self.set_rect(id, rect);
        } else if rect.is_finite()
            && n.rect != rect
            && let Some(n) = self.node_mut(id)
        {
            n.rect = rect;
            self.close_stale_popups();
        }
    }

    /// The absolute rect, frame units.
    pub fn abs_rect(&self, id: FrameId) -> Option<Rect> {
        let mut r = self.placed(id)?;
        let mut cur = self.node(id)?.parent;
        while let Some(p) = cur {
            let n = self.node(p)?;
            let at = self.placed(p).unwrap_or(n.rect);
            r = r.translate(child_origin(n, [at.x, at.y]));
            cur = n.parent;
        }
        Some(r)
    }

    /// The clip a frame is hit and drawn under (the root's rect for a
    /// top-level frame): each clipping ancestor
    /// ([`Control::clips_self`]) narrows it to its child clip and client
    /// rect; any other ancestor passes its parent's clip on (`draw_child_clip`).
    ///
    /// One root-ward walk for the ancestors, then their
    /// absolute rects top-down (each its parent's [`child_origin`] plus its
    /// own rect, as [`Self::abs_rect`] sums them), not an `abs_rect` walk per
    /// ancestor.
    pub(super) fn clip_of(&self, id: FrameId) -> Rect {
        let mut clip = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let mut chain = Vec::new();
        let mut cur = self.node(id).and_then(|n| n.parent);
        while let Some((p, n)) = cur.and_then(|p| Some((p, self.node(p)?))) {
            chain.push((n, self.placed(p).unwrap_or(n.rect)));
            cur = n.parent;
        }
        // `cur` set at the end: a parent link to a missing node, which
        // `abs_rect` answers with `None` for every frame below it.
        if cur.is_some() {
            return clip;
        }
        let mut origin = [0.0, 0.0];
        for (n, rect) in chain.into_iter().rev() {
            let abs = rect.translate(origin);
            clip = draw_child_clip(n, abs, clip);
            origin = child_origin(n, [abs.x, abs.y]);
        }
        clip
    }

    pub(super) fn enabled(&self, id: FrameId) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.node(c) {
                Some(n) if n.enabled => cur = n.parent,
                _ => return false,
            }
        }
        true
    }

    /// Visible with every ancestor, not faded out ([`Self::effective_opacity`]
    /// draws as byte 0), and not a UI frame while the UI is hidden (a non-UI
    /// frame under a hidden UI parent still shows).
    pub fn shown(&self, id: FrameId) -> bool {
        if self.node(id).is_some_and(|n| !self.ui_visible(n)) {
            return false;
        }
        let mut cur = Some(id);
        let mut k = 1.0;
        while let Some(c) = cur {
            match self.node(c) {
                Some(n) if n.visible => {
                    k *= n.opacity;
                    cur = n.parent;
                }
                _ => return false,
            }
        }
        opacity_byte(k) != 0
    }

    /// Whether `p` (frame units) is over frame `id`: shown, inside its rect and its clip.
    pub(super) fn over(&self, id: FrameId, p: [Unit; 2]) -> bool {
        self.shown(id) && self.abs_rect(id).is_some_and(|r| r.hit(p)) && self.clip_of(id).hit(p)
    }

    /// The pointer is captured: a press of any button is held on a game-UI frame.
    pub fn has_capture(&self) -> bool {
        self.any_held()
    }

    /// How many presses of any button game-UI frames were sent, and where the
    /// last one was, absolute. For a host that acts on a press once a frame:
    /// [`Self::has_capture`] is also true while a finger scrolls, which
    /// presses nothing, and never seen for a tap, whose press comes with its
    /// release ([`super::finger`]).
    pub const fn presses(&self) -> (u32, [Unit; 2]) {
        self.presses
    }

    /// Where the left button's last press was let go, absolute; `None` once it
    /// is pressed again, or when its press was taken back
    /// ([`Self::cancel_pointer`], its frame gone). For a host that ends a drag
    /// once a frame: a finger's pointer is gone by then ([`Self::pointer`]).
    pub const fn released(&self) -> Option<[Unit; 2]> {
        self.released
    }

    /// The pointer's last position, absolute frame units (a cursor drag
    /// image follows it); `None` before the first move.
    pub fn pointer(&self) -> Option<[Unit; 2]> {
        self.pointer
    }

    /// Whether a frame other than the root lies under `point` (frame units):
    /// `false` means the world is there (an item dropped on it goes to the
    /// ground).
    pub fn frame_under(&self, point: [Unit; 2]) -> bool {
        self.hit(point).is_some_and(|(f, _)| f != ROOT)
    }

    /// The frame a left press at this device position hits, and its name (for
    /// tests).
    pub fn hit_name(&self, device_px: [f32; 2]) -> Option<(FrameId, Option<&'static str>)> {
        self.hit(self.scale.to_frame(device_px))
            .map(|(f, _)| (f, self.name(f)))
    }

    /// Whether the game-UI layer takes a `button` press at this device
    /// position: [`Self::wants_pointer`], except that a right or middle
    /// press skips the frames that do not take one
    /// ([`Control::takes_other_buttons`]: over a window the camera orbits).
    pub fn wants_press(&self, device_px: [f32; 2], button: MouseButton) -> bool {
        if button == MouseButton::Primary {
            return self.wants_pointer(device_px);
        }
        if self.look_at.is_some() {
            return self.any_held();
        }
        self.any_held()
            || self.modal().is_some()
            || self
                .hit_other(self.scale.to_frame(device_px))
                .is_some_and(|(f, _)| f != ROOT)
    }

    /// Whether the game-UI layer takes the pointer at this device position: it holds
    /// a capture, a modal frame is up ([`Self::modal`]: a click outside it
    /// reaches nothing beneath it, the world included), or a frame other than
    /// the root is under it.
    pub fn wants_pointer(&self, device_px: [f32; 2]) -> bool {
        // A look on the game view keeps the pointer there; one on
        // a camera viewport is a capture.
        if self.look_at.is_some() {
            return self.any_held();
        }
        let p = self.scale.to_frame(device_px);
        self.any_held()
            || self.modal().is_some()
            || self.hit(p).is_some_and(|(f, _)| f != ROOT)
            || self.over_window_skin(p)
    }

    /// Whether `p` lies on a shown top-level window's drawn skin
    /// ([`Control::skin_rect`]: the dialog's art overhangs its frame rect by 3
    /// at the sides, 12 above, which is the upper part of the title strip, and
    /// 5 below). No frame takes a press there (the client's hit test is the
    /// frame rect), but the game-UI layer keeps it from the world, which would
    /// walk (**OURS**).
    fn over_window_skin(&self, p: [Unit; 2]) -> bool {
        self.children(ROOT).iter().any(|&w| {
            self.node(w).is_some_and(|n| {
                self.shown(w)
                    && self.ui_visible(n)
                    && self
                        .placed(w)
                        .and_then(|r| n.control.skin_rect(r))
                        .is_some_and(|s| s.hit(p))
            })
        })
    }

    /// Whether the game-UI layer takes the wheel at this device position: a modal
    /// frame is up, or a wheel-taking frame ([`Control::takes_wheel`]) other
    /// than the root is under it. A capture does not count: the wheel goes
    /// to the frame under the pointer even with a button held. Over a name tag
    /// the wheel is the game view's.
    pub fn wants_wheel(&self, device_px: [f32; 2]) -> bool {
        // During a look on the game view, the game view's.
        if self.look_at.is_some() && !self.any_held() {
            return false;
        }
        self.modal().is_some()
            || self
                .hit_wheel(self.scale.to_frame(device_px))
                .is_some_and(|(f, _)| f != ROOT)
    }

    /// Frame `id`'s answer to the size query for `size`
    /// (`Control::size_query`); `size` itself when it has none.
    #[must_use]
    pub fn size_query(&self, id: FrameId, size: [Unit; 2]) -> [Unit; 2] {
        self.node(id)
            .and_then(|n| n.control.size_query(size))
            .unwrap_or(size)
    }

    /// A frame's least size: the largest of its own, its control's and its
    /// window's. A top-level window's is cut at the screen: the client's
    /// dialogs are fitted to the screen whatever the form's least size, so no
    /// window is held larger than the screen (its placement and grip then fit
    /// it).
    pub(super) fn min_size(&self, id: FrameId) -> [Unit; 2] {
        let Some(n) = self.node(id) else {
            return [0.0, 0.0];
        };
        let c = n.control.min_size();
        let nc = n.nonclient.map_or([0.0, 0.0], |nc| nc.min);
        let min = [c[0].max(nc[0]).max(n.min[0]), c[1].max(nc[1]).max(n.min[1])];
        if n.parent != Some(ROOT) {
            return min;
        }
        let screen = self.scale.screen;
        [min[0].min(screen[0]), min[1].min(screen[1])]
    }

    /// Sets a frame's own minimum size (a form's `SizeMin`).
    /// The tree uses the largest of it, the control's [`Control::min_size`] and a window's
    /// [`Nonclient::min`](super::spec::Nonclient::min), on every relayout and resize. `[0, 0]`
    /// clears it.
    pub fn set_min_size(&mut self, id: FrameId, min: [Unit; 2]) {
        if let Some(n) = self.node_mut(id) {
            n.min = min;
        }
        self.relayout();
    }

    /// The size a grip drag on `id` stops at: the largest of its own
    /// minimum, its control's and its window's (what [`Self::set_min_size`]
    /// describes).
    pub fn resize_min(&self, id: FrameId) -> [Unit; 2] {
        self.min_size(id)
    }
}
