//! Painting: the frame's draw list, text inks, cursors and the paint walk.

use super::{
    Capture, CursorKind, CursorTarget, DrawList, FrameId, GameFrame, ROOT, Rect, Resources, Tree,
    Unit, child_origin, client_rect, control::FrameView, cursor, draw_child_clip, element_target,
    opacity_byte, own_clip,
};
use crate::game::work;

/// What [`Tree::paint_ink_alone`] measured.
#[derive(Debug, Default)]
pub struct AloneInk {
    /// Each owner-drawn tip, as how many of its strings left ink.
    pub tips: Vec<usize>,
    /// Every string drawn.
    pub inks: Vec<crate::game::overflow::TextInk>,
}

impl Tree {
    /// Draws every shown frame: parents before children, later siblings on top.
    pub fn frame(&mut self, res: &mut Resources) -> GameFrame {
        self.frame_with(res, |_, _, _| {})
    }

    /// [`Self::frame`], plus `overlay` painted after the popups and before
    /// the uploads are drained: the tooltip (a
    /// style-`0x20` popup newer than every other, never hit-tested).
    pub fn frame_with(
        &mut self,
        res: &mut Resources,
        overlay: impl FnOnce(&Tree, &mut DrawList, &mut Resources),
    ) -> GameFrame {
        // The frame's one layout pass, if a change is waiting for it.
        self.settle_layout();
        self.close_stale_popups();
        work::part("frame layout");
        let screen = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let mut list = DrawList::new(self.scale.to_device(screen));
        // Draw order: the root tree, then popups, then the overlay.
        self.paint(ROOT, [0.0, 0.0], screen, 1.0, &mut list, res);
        let root_opacity = self.opacity(ROOT);
        for p in &self.popups {
            self.paint(p.id, [0.0, 0.0], screen, root_opacity, &mut list, res);
            work::part(self.name(p.id).unwrap_or("a popup"));
        }
        overlay(self, &mut list, res);
        work::part("tips");
        let (uploads, frees, string_requests) = res.drain();
        let layers = list.take_layers();
        let (draws, viewports, scene_textures) = list.into_parts();
        // Every control, shown or not, in paint order.
        let mut sounds = Vec::new();
        for id in self.paint_order() {
            if let Some(n) = self.node_mut(id) {
                n.control.take_sounds(&mut sounds);
            }
        }
        GameFrame {
            draws,
            uploads,
            frees,
            // Hiding the UI hides the cursor.
            cursor: if self.ui_shown {
                self.drag_cursor
                    .unwrap_or_else(|| cursor::select(self.cursor_target()))
            } else {
                CursorKind::Hidden
            },
            viewports,
            scene_textures,
            layers,
            string_requests,
            sounds,
        }
    }

    /// OURS, a measurement: the strings root child `id`'s subtree paints
    /// alone and its owner-drawn tips ([`DrawList::top_runs`]). The tip and
    /// label sweep's input: a tip with no inked string, a button with none.
    pub fn paint_ink_alone(&mut self, res: &mut Resources, id: FrameId) -> AloneInk {
        self.settle_layout();
        let screen = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let Some(root) = self.node(ROOT) else {
            return AloneInk::default();
        };
        let inner = draw_child_clip(root, screen, screen);
        let origin = child_origin(root, [screen.x, screen.y]);
        let opacity = self.opacity(ROOT);
        let mut list = DrawList::recording(self.scale.to_device(screen));
        self.paint(id, origin, inner, opacity, &mut list, res);
        AloneInk {
            tips: list.top_runs(),
            inks: list.take_text_inks(),
        }
    }

    /// OURS, a measurement: the triangles root child `id`'s subtree paints
    /// alone, as [`Self::frame`] paints it, device pixels (a cached layer's
    /// moved back to the screen). The HUD hit sweep's ink: where a frame
    /// paints nothing, a press should pass it. The draws are dropped.
    pub fn paint_alone(&mut self, res: &mut Resources, id: FrameId) -> Vec<super::super::GameDraw> {
        self.settle_layout();
        let screen = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let Some(root) = self.node(ROOT) else {
            return Vec::new();
        };
        let inner = draw_child_clip(root, screen, screen);
        let origin = child_origin(root, [screen.x, screen.y]);
        let opacity = self.opacity(ROOT);
        let mut list = DrawList::new(self.scale.to_device(screen));
        self.paint(id, origin, inner, opacity, &mut list, res);
        let layers = list.take_layers();
        let (mut draws, _, _) = list.into_parts();
        for l in layers {
            for d in l.draws.iter() {
                let mut d = d.clone();
                for v in &mut d.mesh.vertices {
                    v.pos.x += l.rect.x;
                    v.pos.y += l.rect.y;
                }
                draws.push(d);
            }
        }
        draws
    }

    /// Paints the tree as [`Self::frame`] does (no overlay) into a
    /// recording list and returns where each string's ink landed: the
    /// overflow census's text input (`overflow::census`). The draws are
    /// dropped; uploads and string requests wait for the next frame.
    pub fn paint_text_inks(&mut self, res: &mut Resources) -> Vec<super::super::overflow::TextInk> {
        self.settle_layout();
        self.close_stale_popups();
        let screen = self.node(ROOT).map_or_else(Rect::default, |n| n.rect);
        let mut list = DrawList::recording(self.scale.to_device(screen));
        self.paint(ROOT, [0.0, 0.0], screen, 1.0, &mut list, res);
        let root_opacity = self.opacity(ROOT);
        for p in &self.popups {
            self.paint(p.id, [0.0, 0.0], screen, root_opacity, &mut list, res);
        }
        list.take_text_inks()
    }

    /// Sets a frame's own cursor; `None` is the default. It shows while the pointer
    /// is over the frame's client area, or the frame holds the capture.
    pub fn set_cursor(&mut self, id: FrameId, cursor: Option<CursorKind>) {
        if let Some(n) = self.node_mut(id) {
            n.cursor = cursor;
        }
    }

    /// A drag that holds no button (a kit's tool drag, the bag base's use):
    /// its source's cursor shows wherever the pointer is, as a held drag's
    /// does through the capture; `None` ends it.
    pub fn set_drag_cursor(&mut self, cursor: Option<CursorKind>) {
        self.drag_cursor = cursor;
    }

    /// What the cursor rules see: while a button is held, the CAPTURED frame or
    /// element (the owner does not change until release); otherwise the hit
    /// under the last pointer position.
    pub fn cursor_target(&self) -> CursorTarget {
        let of = |id: FrameId| {
            let n = self.node(id)?;
            let at = self.pointer.and_then(|p| n.control.cursor_at(p));
            at.or(n.cursor)
        };
        let own = |id: FrameId| CursorTarget::Client { own: of(id) };
        match self.capture {
            Some(Capture::Control { id, .. }) => return own(id),
            Some(Capture::Nonclient { element, .. }) => return element_target(element, None),
            None => {}
        }
        match self.pointer.and_then(|p| self.hit(p)) {
            None | Some((ROOT, _)) => CursorTarget::Outside,
            Some((id, element)) => element_target(element, of(id)),
        }
    }

    /// Paints `id` and its subtree; `opacity` = the parent's effective
    /// opacity ([`Self::effective_opacity`]).
    #[allow(clippy::too_many_arguments)] // the recursion's carried state
    pub(super) fn paint(
        &self,
        id: FrameId,
        origin: [Unit; 2],
        clip: Rect,
        opacity: f32,
        list: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some(n) = self.node(id) else { return };
        if !n.visible {
            return;
        }
        // Faded out: hidden with its subtree.
        let opacity = (opacity * n.opacity).clamp(0.0, 1.0);
        let byte = opacity_byte(opacity);
        if byte == 0 {
            return;
        }
        let rect = n.rect.translate(origin);
        // A frame wholly outside its clip (a list row
        // scrolled out of its view) draws nothing visible: its own draw is
        // skipped, and its subtree too when it clips its children. A frame
        // touching the clip, or of no size inside it, still draws.
        let outside = rect.right() <= clip.x
            || rect.x >= clip.right()
            || rect.bottom() <= clip.y
            || rect.y >= clip.bottom();
        if outside && n.control.clips_self() {
            return;
        }
        // A closed credential gate is drawn disabled, and only drawn so.
        let enabled = self.enabled(id) && self.gate_open(id);
        // As in the client, hover does not depend on the enabled state
        // ([`Self::hover_target`]); each control decides what it draws.
        let hovered = self.is_hovered(id);
        // A toolbox window's subtree draws
        // with the toolbox look; restored after its children.
        let was_toolbox = self
            .has_toolbox_look(id)
            .then(|| list.set_toolbox_look(true));
        // A window without its title bar draws
        // nothing above its body; its children keep the parent's clip.
        //A collapsed one draws its
        // title strip only (no body sliver, no bottom curls).
        let strip = rect.y + super::super::widgets::window_frame::CAPTION_STRIP;
        let own = if self.titleless.contains(&id) {
            clip.intersect(Rect::new(
                clip.x,
                strip,
                clip.w,
                (clip.bottom() - strip).max(0.0),
            ))
        } else if self.draws_title_only(id) {
            clip.intersect(Rect::new(clip.x, clip.y, clip.w, (strip - clip.y).max(0.0)))
        } else {
            clip
        };
        let view = FrameView {
            id,
            rect,
            clip: own,
            hovered,
            pressed: self.is_pressed(id),
            enabled,
            pointer: self.pointer.filter(|_| hovered),
            popup_open: self.popup_of(id).is_some(),
            focused: self.key_focus == Some(id),
            caret_on: self.key_focus == Some(id) && self.blink_on,
            clips_self: n.control.clips_self(),
            own_clip: own_clip(n, rect),
            client: client_rect(n, rect),
            scale: &self.scale,
        };
        // A hidden UI frame skips only its own draw: a non-UI child (the
        // pregame scene) still draws.
        if self.ui_visible(n) && !outside {
            // The models' alpha byte scales what the control drew.
            let mark = (byte < u8::MAX).then(|| (list.mark(), list.layer_count()));
            list.with_clip(self.scale.to_device(own), |l| {
                n.control.draw(&view, l, res);
            });
            if let Some((mark, layers)) = mark {
                list.fade_from(mark, f32::from(byte) / 255.0);
                list.fade_layers_from(layers, f32::from(byte) / 255.0);
            }
        }
        let inner = draw_child_clip(n, rect, clip);
        let inner_origin = child_origin(n, [rect.x, rect.y]);
        for (i, c) in n.children.iter().enumerate() {
            self.paint(*c, inner_origin, inner, opacity, list, res);
            // Each window is a part of the frame's work; neighbours of one
            // name (the name tags have none) are one part.
            let next = n.children.get(i.saturating_add(1));
            if id == ROOT && next.is_none_or(|next| self.name(*next) != self.name(*c)) {
                work::part(self.name(*c).unwrap_or("frames without a name"));
            }
        }
        if let Some(was) = was_toolbox {
            list.set_toolbox_look(was);
        }
    }
}
