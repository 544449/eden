//! Window chrome: HUD keys, the toolbox look, collapse, titleless and move-locked
//! windows, grips, the nonclient and content inset, placing a HUD window.
//! (moved out of `tree.rs`'s `impl Tree` as is.)

use crate::game::layout;

use super::{
    super::{
        layout::{FramePosition, WindowKey},
        scale::{Rect, Unit},
    },
    FrameId, HudSlot, ROOT, Tree,
    spec::{FrameSpec, Nonclient, anchored_at},
};

impl Tree {
    /// Adds a frame whose rect follows its parent: `spec.rect` is where it sits
    /// in the parent's CURRENT content rect (top-down, content-relative), and
    /// `flags` ([`frame_flags`](super::super::layout::frame_flags) `LEFT | RIGHT |
    /// TOP | BOTTOM`; both of an axis stretch, neither centres) say which edges
    /// it keeps when the parent is resized, re-scaled or restored. It is
    /// re-resolved on every such change, as the client does each layout pass,
    /// and raised to its control's `min_size`. [`Self::add`] is the fixed path:
    /// it never moves.
    pub fn add_anchored(&mut self, parent: FrameId, spec: FrameSpec, flags: u32) -> FrameId {
        let rect = spec.rect;
        let id = self.add(parent, spec);
        let parent = self.node(id).and_then(|n| n.parent).unwrap_or(ROOT);
        let size = self.content_size(parent);
        self.set_position(id, FramePosition::from_rect(rect, size, flags));
        id
    }

    /// Replaces a frame's anchored placement and re-lays it out. For a HUD
    /// piece ([`Self::set_hud_key`]) it is the default its saved row, when
    /// it has one, overrides.
    pub fn set_position(&mut self, id: FrameId, position: FramePosition) {
        if let Some(slot) = self.hud.get_mut(&id) {
            slot.default = Some(position);
            self.place_hud(id);
        } else if let Some(n) = self.node_mut(id) {
            n.position = Some(position);
        }
        self.relayout();
    }

    /// Keys a HUD piece with its preference-window id row (HUD pieces load the
    /// client's rows, as the client does). The client applies the saved row with no
    /// clamp: here a row not at defaults becomes the piece's anchored placement and
    /// size, against the row's own anchors, so a resize or a re-scale re-resolves
    /// it from them; without one the piece keeps its code's placement
    /// ([`Self::set_position`] updates that default). The row is rewritten only by
    /// customize mode ([`Self::save_hud_position`]), as the client's. The row's
    /// visibility bit is not applied (the pieces' own show rules stand).
    pub fn set_hud_key(&mut self, id: FrameId, key: WindowKey) {
        self.set_hud_key_outset(id, key, [0.0; 4]);
    }

    /// [`Self::set_hud_key`] for a piece whose Eden frame reaches `outset`
    /// `[left, top, right, bottom]` beyond the client's rect (the row places
    /// the client's rect; the frame keeps that margin around it).
    pub fn set_hud_key_outset(&mut self, id: FrameId, key: WindowKey, outset: [Unit; 4]) {
        let Some(n) = self.node(id) else { return };
        // A re-key (observer mode's slot) keeps the code's placement.
        let default = self.hud.get(&id).map_or(n.position, |s| s.default);
        self.hud.insert(
            id,
            HudSlot {
                key,
                default,
                outset,
            },
        );
        self.place_hud(id);
        self.relayout();
    }

    /// A placed window whose height is its content's on every
    /// restore, as the client's party window restores preference-window id
    /// `0x4c` and zeroes the height: a saved row (a layout adopted, a re-scale)
    /// places it but leaves the height its owner set.
    pub fn set_native_height(&mut self, id: FrameId) {
        self.native_height.insert(id);
    }

    /// Window `id` is a toolbox window (a
    /// GWToolbox window drawn with the client's parts): its push buttons'
    /// labels and its edits' text centre by their ink
    /// ([`DrawList::toolbox_look`](super::super::DrawList::toolbox_look)); the
    /// client's own windows and screens keep the client's placement.
    pub fn set_toolbox_look(&mut self, id: FrameId) {
        self.toolbox_look.insert(id);
    }

    /// Whether `id` is a [`Self::set_toolbox_look`] window.
    #[must_use]
    pub fn has_toolbox_look(&self, id: FrameId) -> bool {
        self.toolbox_look.contains(&id)
    }

    /// Closes window `id` as a click on its close box does (the close-UI
    /// key): noted for [`Self::take_closed`]; the returned notify goes to the
    /// hosts.
    pub fn close(&mut self, id: FrameId) -> super::Notify {
        self.closed.insert(id);
        super::Notify::CloseClicked(id)
    }

    /// Whether window `id` was closed (its close box, Escape or
    /// [`Self::close`]) since the last call: the tree's one close record, for
    /// a host that polls rather than matching the notifies.
    pub fn take_closed(&mut self, id: FrameId) -> bool {
        self.closed.remove(&id)
    }

    /// `n`, a [`super::Notify::CloseClicked`] noted for [`Self::take_closed`].
    pub(super) fn note_close(&mut self, n: Option<super::Notify>) -> Option<super::Notify> {
        if let Some(super::Notify::CloseClicked(w)) = n {
            self.closed.insert(w);
        }
        n
    }

    /// Window `id` collapses to its caption on a
    /// double click there (`ImGui`'s title-bar double click, the GWToolbox
    /// windows' collapse; **OURS** for Eden's own frames, never a client
    /// window's).
    pub fn set_collapsible(&mut self, id: FrameId, on: bool) {
        if on {
            self.collapsible.insert(id);
        } else {
            self.collapsible.remove(&id);
            self.set_collapsed(id, false);
        }
    }

    /// GWToolbox's "Show titlebar" off
    /// (`ImGuiWindowFlags_NoTitleBar`): window `id` draws nothing above its
    /// body (the title strip, the title, the close box: the top
    /// [`CAPTION_STRIP`](super::super::widgets::window_frame::CAPTION_STRIP) units), a press there
    /// reaches what lies under it, and a press on the body away from its
    /// children moves it (`ImGui` moves a window by its background). It no
    /// longer collapses (the title bar's double click), and a collapsed one
    /// is restored.
    pub fn set_titleless(&mut self, id: FrameId, on: bool) {
        if on {
            if self.titleless.insert(id) {
                self.set_collapsed(id, false);
            }
        } else {
            self.titleless.remove(&id);
        }
    }

    /// Window `id` cannot be dragged
    /// (GWToolbox's "Lock Position", `ImGuiWindowFlags_NoMove`), or can.
    pub fn set_move_locked(&mut self, id: FrameId, on: bool) {
        if on {
            self.move_locked.insert(id);
        } else {
            self.move_locked.remove(&id);
        }
    }

    /// Whether `id` is a [`Self::set_move_locked`] window.
    #[must_use]
    pub fn is_move_locked(&self, id: FrameId) -> bool {
        self.move_locked.contains(&id)
    }

    /// Whether `id` is a [`Self::set_titleless`] window.
    #[must_use]
    pub fn is_titleless(&self, id: FrameId) -> bool {
        self.titleless.contains(&id)
    }

    /// `Some(collapsed)` when window `id`'s
    /// collapsed state differs from the one this last returned (the first
    /// call included), `None` otherwise: when an auto-resizing window takes
    /// its collapsed or expanded size (GWToolbox's `prev_was_collapsed`).
    pub fn take_collapse_change(&mut self, id: FrameId) -> Option<bool> {
        let now = self.is_collapsed(id);
        (self.collapse_seen.insert(id, now) != Some(now)).then_some(now)
    }

    /// Forgets [`Self::take_collapse_change`]'s state for `id` (the
    /// setting turned off: the next turn on sizes it at once, as
    /// GWToolbox's `collapse_size_initialized = false`).
    pub fn forget_collapse_change(&mut self, id: FrameId) {
        self.collapse_seen.remove(&id);
    }

    /// The layout-file key window `id` is placed by
    /// ([`Self::anchor_window`] / [`Self::set_window_key`]).
    #[must_use]
    pub fn window_key(&self, id: FrameId) -> Option<WindowKey> {
        self.node(id).and_then(|n| n.window)
    }

    /// Window `id`'s resize grips off (an
    /// auto-sized window, `ImGuiWindowFlags_AlwaysAutoResize`), or its own
    /// axes back.
    pub fn set_grips_off(&mut self, id: FrameId, off: bool) {
        let Some(mut nc) = self.nonclient(id) else {
            return;
        };
        if off {
            if let std::collections::btree_map::Entry::Vacant(e) = self.grips_off.entry(id) {
                e.insert(nc.resizable);
                nc.resizable = [false, false];
                self.set_nonclient(id, Some(nc));
            }
        } else if let Some(axes) = self.grips_off.remove(&id) {
            nc.resizable = axes;
            self.set_nonclient(id, Some(nc));
        }
    }

    /// Window `id`'s non-client chrome ([`Self::set_nonclient`]).
    #[must_use]
    pub fn nonclient(&self, id: FrameId) -> Option<Nonclient> {
        self.node(id).and_then(|n| n.nonclient)
    }

    /// Whether window `id` is collapsed.
    #[must_use]
    pub fn is_collapsed(&self, id: FrameId) -> bool {
        self.collapsed.contains_key(&id)
    }

    /// Collapses window `id` to its caption band (its
    /// height the caption's bottom; its children clipped away), or restores
    /// its height; `true` when the state changed. Only a collapsible window
    /// with a caption collapses.
    pub fn set_collapsed(&mut self, id: FrameId, on: bool) -> bool {
        let Some(rect) = self.rect(id) else {
            return false;
        };
        if on {
            if self.collapsed.contains_key(&id) || !self.collapsible.contains(&id) {
                return false;
            }
            let Some(h) = self.collapsed_height(id, rect) else {
                return false;
            };
            // The window does not clip its children: they hide, each one's
            // visibility kept for the restore.
            let children: Vec<(FrameId, bool)> = self
                .children(id)
                .iter()
                .map(|&c| (c, self.node(c).is_some_and(|n| n.visible)))
                .collect();
            for &(c, _) in &children {
                self.set_visible(c, false);
            }
            self.collapsed.insert(id, (rect.h, children));
            self.set_rect(id, Rect::new(rect.x, rect.y, rect.w, h));
            true
        } else {
            let Some((full, children)) = self.collapsed.remove(&id) else {
                return false;
            };
            for (c, visible) in children {
                self.set_visible(c, visible);
            }
            self.set_rect(id, Rect::new(rect.x, rect.y, rect.w, full));
            true
        }
    }

    /// A collapsed window's height: its caption's
    /// bottom, no lower than the
    /// title strip ([`CAPTION_STRIP`](super::super::widgets::window_frame::CAPTION_STRIP)), so
    /// no body sliver shows under it (**OURS**). `None` without a caption.
    fn collapsed_height(&self, id: FrameId, rect: Rect) -> Option<Unit> {
        let caption = self.node(id).and_then(|n| n.nonclient)?.caption;
        Some(
            (caption.y + caption.h)
                .min(super::super::widgets::window_frame::CAPTION_STRIP)
                .min(rect.h),
        )
    }

    /// Window `id`, just placed at its full height, is its title strip again
    /// if it is collapsed; the placed height is the one a restore returns to.
    pub(super) fn recollapse(&mut self, id: FrameId) {
        let Some(full) = self
            .node(id)
            .filter(|_| self.collapsed.contains_key(&id))
            .map(|n| n.rect)
        else {
            return;
        };
        let Some(h) = self.collapsed_height(id, full) else {
            return;
        };
        if let Some(entry) = self.collapsed.get_mut(&id) {
            entry.0 = full.h;
        }
        if let Some(n) = self.node_mut(id) {
            n.rect.h = h;
        }
    }

    /// Whether `id` draws only its title strip (collapsed).
    pub(super) fn draws_title_only(&self, id: FrameId) -> bool {
        self.collapsed.contains_key(&id)
    }

    /// Flips [`Self::set_collapsed`].
    pub fn toggle_collapsed(&mut self, id: FrameId) -> bool {
        let on = !self.is_collapsed(id);
        self.set_collapsed(id, on)
    }

    /// Customize mode's move or resize of a HUD piece: its row is saved
    /// from the new rect, then it is placed. Without the save a row already
    /// loaded (the account's) would win over the new position at once, so a
    /// moved piece snapped back. A frame that is no HUD piece just takes
    /// `position`.
    pub fn save_hud_position(&mut self, id: FrameId, position: FramePosition, force_edge: bool) {
        if self.mobile.is_none()
            && let Some(slot) = self.hud.get(&id).copied()
        {
            let parent = self.node(id).and_then(|n| n.parent).unwrap_or(ROOT);
            let size = self.content_size(parent);
            let r = position.resolve(size);
            let [l, t, rr, b] = slot.outset;
            let client = Rect::new(r.x + l, r.y + t, r.w - l - rr, r.h - t - b);
            let mut row = layout::to_placement(client, size, force_edge);
            if let Some(prev) = self.placements.rows.get(&slot.key) {
                row.visible = prev.visible;
                row.pinned = prev.pinned;
            }
            self.placements.rows.insert(slot.key, row);
        }
        self.set_position(id, position);
    }

    /// The preference-window id a HUD piece is keyed by ([`Self::set_hud_key`]).
    pub fn hud_key(&self, id: FrameId) -> Option<WindowKey> {
        self.hud.get(&id).map(|s| s.key)
    }

    /// A HUD piece's placement: its saved row (not at defaults) as an
    /// anchored position, else its code's.
    pub(super) fn place_hud(&mut self, id: FrameId) {
        use super::super::layout::frame_flags as f;
        let Some(slot) = self.hud.get(&id).copied() else {
            return;
        };
        let parent = self.node(id).and_then(|n| n.parent).unwrap_or(ROOT);
        let size = self.content_size(parent);
        let row = self.placements.rows.get(&slot.key);
        let position = match row.filter(|_| self.mobile.is_none()) {
            Some(row) if !row.at_default => {
                let rect = layout::resolve(row, size, self.min_size(id));
                let anchors =
                    row.frame_position_flags() & (f::LEFT | f::RIGHT | f::TOP | f::BOTTOM);
                // The piece takes the row's size, as the client's frame
                // position set does (a customize-mode resize is kept); a
                // piece with a size query (the skill and weapon bars, the
                // compass, the stat bars) takes it as it answers it.
                let [left, top, right, bottom] = slot.outset;
                let [width, height] = self
                    .node(id)
                    .and_then(|n| n.control.size_query([rect.w, rect.h]))
                    .unwrap_or([rect.w, rect.h]);
                let inner = anchored_at(anchors, rect, [width, height]);
                let at = Rect::new(
                    inner.x - left,
                    inner.y - top,
                    width + left + right,
                    height + top + bottom,
                );
                Some(FramePosition::from_rect(at, size, anchors))
            }
            _ => match self.mobile.as_ref().and_then(|m| m.get(&slot.key)) {
                Some(&r) => {
                    let [left, top, right, bottom] = slot.outset;
                    let at = Rect::new(
                        r.x - left,
                        r.y - top,
                        r.w + left + right,
                        r.h + top + bottom,
                    );
                    Some(FramePosition::from_rect(at, size, f::LEFT | f::TOP))
                }
                None => slot.default,
            },
        };
        if let Some(n) = self.node_mut(id) {
            if position.is_none() && n.position.is_some() {
                // Back to the fixed rect the row moved it from.
                n.rect = n.default_rect;
            }
            n.position = position;
        }
    }

    /// `id`'s anchored [`FramePosition`], if it has one.
    pub fn position(&self, id: FrameId) -> Option<FramePosition> {
        self.node(id).and_then(|n| n.position)
    }

    /// Whether `id` is placed by an anchored [`FramePosition`]
    /// ([`Self::add_anchored`] / [`Self::set_position`]) rather than by its
    /// rect or a window row.
    pub fn is_anchored(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.position.is_some())
    }

    /// Sets a frame's content inset `[left, top, right, bottom]` (frame units):
    /// anchored children resolve inside the frame rect shrunk by it. A frame
    /// whose control reports a [`Control::client_border`](super::control::Control::client_border)
    /// (a skinned window) already has it from [`Self::add`]; this overrides it. Otherwise
    /// the default is 0.
    pub fn set_content_inset(&mut self, id: FrameId, inset: [Unit; 4]) {
        if let Some(n) = self.node_mut(id) {
            n.inset = inset;
        }
        self.relayout();
    }

    /// The frame's content inset `[left, top, right, bottom]` (its
    /// [`Control::client_border`](super::control::Control::client_border) or
    /// [`Self::set_content_inset`]); 0 for an unknown frame.
    pub fn content_inset(&self, id: FrameId) -> [Unit; 4] {
        self.node(id).map_or([0.0; 4], |n| n.inset)
    }

    /// The frame's content size: its rect less the content inset
    /// ([`Self::set_content_inset`]), what anchored children and code
    /// layouts resolve against. `[0, 0]` for an unknown frame.
    pub fn content_size(&self, id: FrameId) -> [Unit; 2] {
        self.node(id).map_or([0.0, 0.0], |n| {
            let [l, t, r, b] = n.inset;
            let rect = self.placed(id).unwrap_or(n.rect);
            [(rect.w - l - r).max(0.0), (rect.h - t - b).max(0.0)]
        })
    }
}
