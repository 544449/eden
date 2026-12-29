//! Popups: opening, closing (by owner, from an index, the stale ones), Escape, and their hit test.

use super::{
    ControlFlow, Element, FrameId, Node, Popup, ROOT, Rect, Search, Tree, Unit, control::Control,
};

impl Tree {
    /// Opens a popup of `size` dropping from `owner` (a droplist's list):
    /// below the owner's rect, left edges aligned, or above it when it does
    /// not fit below and does fit above (**OURS**:
    /// right edges aligned when it does not fit to the right and does to the
    /// left, `Self::popup_x`). It draws after every window, is
    /// hit-tested first, and its children are added with [`Self::add`]. An
    /// owner's earlier popup is closed first. `None` for an unknown owner.
    ///
    /// **Assumed**: the below-else-above placement.
    pub fn open_popup(
        &mut self,
        owner: FrameId,
        size: [Unit; 2],
        control: Box<dyn Control>,
    ) -> Option<FrameId> {
        let anchor = self.abs_rect(owner)?;
        self.close_popups_of(owner);
        let screen_h = self.node(ROOT).map_or(0.0, |n| n.rect.h);
        let x = self.popup_x(anchor, size[0]);
        let below = anchor.bottom();
        let above = anchor.y - size[1];
        let y = if below + size[1] > screen_h && above >= 0.0 {
            above
        } else {
            below
        };
        let inset = control.client_border().unwrap_or([0.0; 4]);
        let id = self.alloc(Node {
            // The root is the parent for rects and clipping, but the popup is
            // not one of its children: it is painted and hit in its own pass.
            parent: Some(ROOT),
            children: Vec::new(),
            rect: Rect::new(x, y, size[0], size[1]),
            default_rect: Rect::new(x, y, size[0], size[1]),
            control,
            enabled: true,
            visible: true,
            nonclient: None,
            window: None,
            position: None,
            inset,
            default_position: None,
            code: None,
            name: None,
            cursor: None,
            mouse: true,
            min: [0.0, 0.0],
            gate: None,
            ui: true,
            game_control: true,
            layer: 0,
            opacity: 1.0,
            fade: None,
        });
        self.popups.push(Popup { id, owner, anchor });
        Some(id)
    }

    /// (**OURS**): a popup `w` wide dropping from
    /// `anchor` starts at its left edge, or ends at its right edge when it
    /// runs past the screen's right that way and not the other.
    fn popup_x(&self, anchor: Rect, w: Unit) -> Unit {
        let screen_w = self.node(ROOT).map_or(0.0, |n| n.rect.w);
        let left = anchor.right() - w;
        if anchor.x + w > screen_w && left >= 0.0 {
            left
        } else {
            anchor.x
        }
    }

    /// `popup` `w` wide, placed again against its
    /// owner's rect (`Self::popup_x`); a menu grown to its entries opens to
    /// the left when it no longer fits to the right.
    pub fn set_popup_width(&mut self, popup: FrameId, w: Unit) {
        let Some(anchor) = self.popups.iter().find(|p| p.id == popup).map(|p| p.anchor) else {
            return;
        };
        let Some(r) = self.rect(popup) else {
            return;
        };
        let x = self.popup_x(anchor, w);
        self.set_rect(popup, Rect::new(x, r.y, w, r.h));
    }

    /// Closes a popup (and any opened after it). Returns whether one was open.
    pub fn close_popup(&mut self, popup: FrameId) -> bool {
        let Some(i) = self.popups.iter().position(|p| p.id == popup) else {
            return false;
        };
        self.close_popups_from(i);
        true
    }

    /// The open popup dropping from `owner`, if any.
    pub fn popup_of(&self, owner: FrameId) -> Option<FrameId> {
        self.popups.iter().find(|p| p.owner == owner).map(|p| p.id)
    }

    /// Esc: closes the newest popup. Returns whether it consumed the key (the
    /// composition root passes Esc on only when this is `false`).
    pub fn escape(&mut self) -> bool {
        match self.popups.len().checked_sub(1) {
            Some(i) => {
                self.close_popups_from(i);
                true
            }
            None => false,
        }
    }

    pub(super) fn close_popups_of(&mut self, owner: FrameId) {
        if let Some(i) = self.popups.iter().position(|p| p.owner == owner) {
            self.close_popups_from(i);
        }
    }

    pub(super) fn close_popups_from(&mut self, i: usize) {
        for p in self.popups.split_off(i).into_iter().rev() {
            self.remove(p.id);
        }
    }

    /// Closes every popup whose owner is gone, hidden, or no longer at the
    /// rect it opened from (its window moved or resized). Inside
    /// [`Tree::batch_layout`] it waits for the batch's relayout.
    pub(super) fn close_stale_popups(&mut self) {
        if self.layout_held.depth > 0 {
            self.layout_held.popups = true;
            return;
        }
        let stale = self
            .popups
            .iter()
            .position(|p| !self.shown(p.owner) || self.abs_rect(p.owner) != Some(p.anchor));
        if let Some(i) = stale {
            self.close_popups_from(i);
        }
    }

    /// The popup (index) under `p`, newest first.
    pub(super) fn popup_hit(
        &self,
        p: [Unit; 2],
        wheel: Search,
    ) -> Option<(usize, FrameId, Element)> {
        let screen = self.node(ROOT)?.rect;
        self.popups.iter().enumerate().rev().find_map(|(i, pp)| {
            match self.hit_in(pp.id, [0.0, 0.0], screen, p, wheel) {
                ControlFlow::Break(Some((f, e))) => Some((i, f, e)),
                ControlFlow::Break(None) | ControlFlow::Continue(()) => None,
            }
        })
    }
}
