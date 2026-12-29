//! Window placement: saving and placing windows, defaults and anchors, the scale, keeping windows
//! in view, the resize mode, the placements file.

use super::{
    FrameId, FramePosition, LayoutFile, Node, ROOT, Rect, ResizeMode, Tree, UiScale, Unit,
    WindowKey, WindowPlacement, layout, spec::KEEP_WINDOWS_IN_VIEW, spec::anchored_at,
    spec::keep_in,
};

impl Tree {
    pub(super) fn parent_size(&self, id: FrameId) -> [Unit; 2] {
        let r = self
            .node(id)
            .and_then(|n| n.parent)
            .and_then(|p| self.placed(p))
            .unwrap_or_default();
        [r.w, r.h]
    }

    pub(super) fn save_placement(&mut self, id: FrameId) {
        let Some(n) = self.node(id) else { return };
        let mut placed = self.placed(id).unwrap_or(n.rect);
        // A collapsed window is saved at the height it opens to.
        if let Some(&(full, _)) = self.collapsed.get(&id) {
            placed.h = full;
        }
        let Some(key) = n.window else {
            // A window placed by its form with no preference-window id
            // keeps the form's anchors where it was dropped, so a resize
            // re-resolves it from there. Not saved.
            if let Some(pos) = n.default_position {
                let (rect, size) = (placed, self.parent_size(id));
                if let Some(n) = self.node_mut(id) {
                    n.default_position = Some(FramePosition::from_rect(rect, size, pos.flags));
                }
            }
            return;
        };
        // A drop places the row; its visible bit stays the row's (the pref's).
        let (rect, shown) = (placed, n.visible);
        // The mobile interface saves no row: the window stays there until
        // the world closes.
        if let Some(places) = self.mobile.as_mut() {
            places.insert(key, rect);
            return;
        }
        let visible = self.placements.rows.get(&key).map_or(shown, |r| r.visible);
        let screen = self.parent_size(id);
        let row = match self.placements.rows.get(&key) {
            Some(prev) if !prev.at_default => layout::keep_anchor(rect, screen, prev),
            prev => {
                let mut row = layout::to_placement(rect, screen, false);
                row.pinned = prev.is_some_and(|r| r.pinned);
                row
            }
        };
        self.placements
            .rows
            .insert(key, WindowPlacement { visible, ..row });
    }

    /// Places a window from its saved row, or at its default. A window
    /// with no key but a form anchor ([`Self::set_default_anchor`]) re-resolves
    /// that anchor on a resize (keeping its first rect would leave a
    /// bottom-anchored chat below a smaller window).
    ///
    /// Then a top-level one is fitted to the screen ([`fit_to_screen`]) on
    /// every placement, restore, adopted layout and re-scale. The saved row
    /// is not touched, so a larger screen brings the window back where it was.
    ///
    /// A collapsed window is placed at its full height and stays collapsed;
    /// only its title strip is kept on the screen.
    pub(in crate::game) fn place_window(&mut self, id: FrameId) {
        if let Some(full) = self.collapsed.get(&id).map(|c| c.0)
            && let Some(n) = self.node_mut(id)
        {
            n.rect.h = full;
        }
        self.place_window_unclamped(id);
        self.recollapse(id);
        if !KEEP_WINDOWS_IN_VIEW || !self.is_top_level(id) {
            return;
        }
        let area = self.keep_area(id);
        if let Some(n) = self.node_mut(id)
            && (n.window.is_some() || n.default_position.is_some())
            && n.position.is_none()
        {
            n.rect = fit_to_screen(n, area);
        }
    }

    /// The room top-level window `id` is kept in: the screen; a GWToolbox
    /// window's (`WindowKind::Toolbox`, `ToolboxFixed`) less `ImGui`'s safe padding on each
    /// side ([`crate::game::toolbox::safe_area`], grown with the
    /// interface), the GWToolbox windows' one rule
    /// ([`crate::game::toolbox::fit_in`]).
    #[must_use]
    pub fn keep_area(&self, id: FrameId) -> Rect {
        let [w, h] = self.scale.screen;
        let screen = Rect::new(0.0, 0.0, w, h);
        let toolbox = self.node(id).and_then(|n| n.nonclient).is_some_and(|nc| {
            use crate::game::window_styles::WindowKind;
            matches!(nc.kind, WindowKind::Toolbox | WindowKind::ToolboxFixed)
        });
        if toolbox {
            crate::game::toolbox::safe_area(screen, &self.scale)
        } else {
            screen
        }
    }

    /// A top-level window ([`Nonclient`](super::spec::Nonclient), not
    /// HUD-placed) fitted to the screen ([`fit_to_screen`]) after the tree
    /// sets its rect: the hosts never fit their own windows.
    pub(super) fn fit_window(&mut self, id: FrameId) {
        if !KEEP_WINDOWS_IN_VIEW || !self.is_top_level(id) {
            return;
        }
        let area = self.keep_area(id);
        if let Some(n) = self.node_mut(id)
            && n.nonclient.is_some()
            && n.position.is_none()
        {
            n.rect = fit_to_screen(n, area);
        }
    }

    fn place_window_unclamped(&mut self, id: FrameId) {
        let Some(key) = self.node(id).and_then(|n| n.window) else {
            // Its own (content) size, against the anchored edges.
            if let Some(n) = self.node(id)
                && let Some(pos) = n.default_position
            {
                let rect = anchored_at(pos.flags, self.default_of(id), [n.rect.w, n.rect.h]);
                if let Some(n) = self.node_mut(id) {
                    n.rect = rect;
                }
            }
            return;
        };
        let row = self.placements.rows.get(&key).copied();
        // The mobile interface restores no row.
        let row = row.filter(|_| self.mobile.is_none());
        let mobile = self.mobile.as_ref().and_then(|m| m.get(&key).copied());
        let screen = self.parent_size(id);
        let min = self.min_size(id);
        let default = self.default_of(id);
        let keep_height = self.native_height.contains(&id);
        // Its own height: the row's top edge stays, no minimum raise.
        let min = if keep_height { [min[0], 0.0] } else { min };
        let Some(n) = self.node_mut(id) else { return };
        // Only a resizable axis takes a saved size; a fixed axis keeps the
        // window's own (content) size, saved row or default alike; assumed:
        // from the placed top-left.
        let own = |n: &Node, mut rect: Rect| {
            if let Some(nc) = n.nonclient {
                // A saved size past the frame's maximum is cut to it, top-left
                // kept, as the grip stops at it (a row saved before the
                // maximum existed).
                rect.w = rect.w.min(nc.max[0].max(min[0]));
                rect.h = rect.h.min(nc.max[1].max(min[1]));
                if !nc.resizable[0] {
                    rect.w = n.rect.w;
                }
                if !nc.resizable[1] {
                    rect.h = n.rect.h;
                }
            }
            if keep_height {
                rect.h = n.rect.h;
            }
            rect
        };
        // Position only: the row's visible bit is the pref's, not the
        // frame's. A window restored from its row is shown as its host made
        // it.
        match row {
            Some(r) if !r.at_default => n.rect = own(n, layout::resolve(&r, screen, min)),
            Some(_) | None => n.rect = own(n, mobile.unwrap_or(default)),
        }
    }

    /// Turns the mobile interface's placement on and places `places`
    /// ([`super::super::mobile_hud::place`]): saved rows are neither read nor
    /// written from then on, and a piece or window without a place here
    /// stands at its code's default.
    pub fn set_mobile_places(&mut self, places: &[(WindowKey, Rect)]) {
        self.mobile
            .get_or_insert_default()
            .extend(places.iter().copied());
        self.place_all();
    }

    /// Turns the mobile interface's placement off: the rows count again.
    pub fn end_mobile_places(&mut self) {
        if self.mobile.take().is_some() {
            self.place_all();
        }
    }

    /// Where the mobile interface places `key`, if it does.
    pub fn mobile_place(&self, key: WindowKey) -> Option<Rect> {
        self.mobile.as_ref()?.get(&key).copied()
    }

    /// Whether the mobile interface places the HUD ([`Self::set_mobile_places`]).
    pub fn is_mobile(&self) -> bool {
        self.mobile.is_some()
    }

    /// A window's default rect: its [`FrameSpec::rect`](super::spec::FrameSpec::rect), or, after
    /// [`Self::set_default_anchor`], that rect's anchored edges re-resolved
    /// against the parent's current size and raised to the minimum.
    pub(super) fn default_of(&self, id: FrameId) -> Rect {
        let Some(n) = self.node(id) else {
            return Rect::default();
        };
        let Some(pos) = n.default_position else {
            return n.default_rect;
        };
        let r = pos.resolve(self.parent_size(id));
        let min = self.min_size(id);
        let (w, h) = (r.w.max(min[0]), r.h.max(min[1]));
        Rect::new(r.x, r.bottom() - h, w, h)
    }

    /// Makes `id` a placed window keyed `key` (its preference-window id row) whose
    /// default keeps the `flags` edges ([`Self::set_default_anchor`]): at
    /// defaults it re-resolves on every resize, as the client places a window
    /// at defaults from its form spec each pass; once moved, its saved row's
    /// anchors re-resolve instead.
    pub fn anchor_window(&mut self, id: FrameId, key: WindowKey, flags: u32) {
        if let Some(n) = self.node_mut(id) {
            n.window = Some(key);
        }
        self.opened(id, key);
        self.set_default_anchor(id, flags);
    }

    /// A remembered dialog's open sets its row's visible bit
    /// ([`layout::REMEMBERED_DIALOGS`]); any other window's row is left alone,
    /// and all are on the mobile interface: its windows are pages of one menu,
    /// not the ones the desktop reopens.
    pub(super) fn opened(&mut self, id: FrameId, key: WindowKey) {
        if self.mobile.is_none() && self.node(id).is_some() && layout::is_remembered_dialog(key) {
            self.write_row_visible(key, true);
        }
    }

    /// The live placed windows keyed in `keys`, in
    /// frame-id order.
    #[must_use]
    pub fn windows_keyed(&self, keys: std::ops::RangeInclusive<u16>) -> Vec<FrameId> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let key = n.as_ref()?.window?;
                keys.contains(&key.0).then(|| self.id_at(i))
            })
            .collect()
    }

    /// Keys a window already anchored by its form
    /// (`forms::add_form_window`) `key`, its
    /// preference-window id row, keeping the form's anchor as its default: a saved
    /// row then places it (and is re-resolved on a resize), a drop saves one.
    pub fn set_window_key(&mut self, id: FrameId, key: WindowKey) {
        if let Some(n) = self.node_mut(id) {
            n.window = Some(key);
        }
        self.opened(id, key);
        self.place_window(id);
        self.relayout();
    }

    /// Sets a window's DEFAULT size (its spec rect's) and its
    /// current size to `size`: a window whose content sets its size after
    /// it is added keeps that size when its default placement is resolved
    /// ([`Self::set_default_anchor`]); a saved row still wins.
    pub fn set_default_size(&mut self, id: FrameId, size: [Unit; 2]) {
        if let Some(n) = self.node_mut(id) {
            n.default_rect.w = size[0];
            n.default_rect.h = size[1];
            n.rect.w = size[0];
            n.rect.h = size[1];
        }
        self.fit_window(id);
        self.relayout();
    }

    /// A window's DEFAULT rect, for one whose content sets its size after it
    /// is added: at its defaults it moves there (the edges of
    /// [`Self::set_default_anchor`] are kept); a saved row still wins.
    pub fn set_default_rect(&mut self, id: FrameId, rect: Rect) {
        let size = self.parent_size(id);
        if let Some(n) = self.node_mut(id) {
            n.default_rect = rect;
            n.rect = rect;
            if let Some(pos) = &mut n.default_position {
                *pos = FramePosition::from_rect(rect, size, pos.flags);
            }
        }
        self.place_window(id);
        self.fit_window(id);
        self.relayout();
    }

    /// A window's DEFAULT size (its spec rect's,
    /// or [`Self::set_default_size`]'s): the size its builder gave it.
    #[must_use]
    pub fn default_size(&self, id: FrameId) -> Option<[Unit; 2]> {
        self.node(id).map(|n| [n.default_rect.w, n.default_rect.h])
    }

    /// Moves a placed window to `rect` as a drag's drop would: its saved row
    /// takes the place (so a resize re-resolves it from there). A window with
    /// no key just moves.
    pub fn set_window_rect(&mut self, id: FrameId, rect: Rect) {
        if !rect.is_finite() {
            return;
        }
        if let Some(n) = self.node_mut(id) {
            n.rect = rect;
        }
        self.fit_window(id);
        self.save_placement(id);
        self.relayout();
    }

    /// Keeps a window's DEFAULT against the given parent edges
    /// ([`frame_flags`](super::layout::frame_flags); e.g. `RIGHT | TOP` keeps
    /// its distance from the right and top edges, so it stays on screen at a
    /// large `UiScale`). The default is `FrameSpec::rect` as placed on the
    /// parent's CURRENT size. It is re-resolved while the window is at defaults:
    /// on [`Self::set_scale`], [`Self::apply_placements`] and
    /// [`Self::reset_window`]. A saved row still wins. This stands in for the
    /// forms file's lock letters.
    pub fn set_default_anchor(&mut self, id: FrameId, flags: u32) {
        let size = self.parent_size(id);
        if let Some(n) = self.node_mut(id) {
            n.default_position = Some(FramePosition::from_rect(n.default_rect, size, flags));
        }
        self.place_window(id);
        self.relayout();
    }

    pub(super) fn place_all(&mut self) {
        for i in 0..self.nodes.len() {
            let id = self.id_at(i);
            self.place_window(id);
        }
        let hud: Vec<FrameId> = self.hud.keys().copied().collect();
        for id in hud {
            self.place_hud(id);
        }
        self.relayout();
    }

    /// Re-scales: the root takes the new logical screen and every window
    /// placement is re-resolved in frame units.
    ///
    /// An empty or non-finite screen (a minimised surface, 0 × 0) or scale is
    /// ignored: the last one is kept, so no layout pass runs against it.
    pub fn set_scale(&mut self, scale: UiScale) {
        let [w, h] = scale.screen;
        let usable = |v: Unit| v.is_finite() && v >= 1.0;
        if !(usable(w) && usable(h) && scale.px_per_unit.is_finite() && scale.px_per_unit > 0.0) {
            return;
        }
        self.scale = scale;
        if let Some(r) = self.node_mut(ROOT) {
            r.rect = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
        }
        // Every placed window fitted to the new screen (`place_window`).
        self.place_all();
        // A window with no saved row or anchor (one its builder placed, e.g.
        // centred) is fitted to the new screen too.
        self.fit_unplaced();
    }

    /// The top-level windows [`Self::place_window`] leaves alone (no key,
    /// no default anchor) fitted to the screen ([`Self::fit_window`]).
    fn fit_unplaced(&mut self) {
        let ids: Vec<FrameId> = self.children(ROOT).to_vec();
        for id in ids {
            self.fit_window(id);
        }
        self.relayout();
    }

    /// Whether `id` is a child of the root.
    pub(super) fn is_top_level(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.parent == Some(ROOT))
    }

    /// Where windows can be grabbed to resize them.
    pub fn resize_mode(&self) -> ResizeMode {
        self.placements.resize_mode
    }

    /// Sets where windows can be grabbed to resize them. It lives
    /// in the layout file, so it is saved with the placements and restored by
    /// [`Self::apply_placements`]. Hit-testing, [`Self::grip_rects`] and
    /// [`Self::cursor_target`] follow it at once.
    pub fn set_resize_mode(&mut self, mode: ResizeMode) {
        self.placements.resize_mode = mode;
    }

    /// The saved placements (and the resize mode).
    pub fn placements(&self) -> &LayoutFile {
        &self.placements
    }

    /// Table `key`'s saved width of column `id`,
    /// units ([`LayoutFile::columns`]).
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "at most COLUMN_LIMIT")]
    pub fn column_width(&self, key: WindowKey, id: u32) -> Option<Unit> {
        self.placements.columns.get(&(key, id)).map(|&w| w as Unit)
    }

    /// Saves table `key`'s column `id` at `width`
    /// units (rounded, bounded), or forgets it (`None`); the layout host
    /// writes the file on its next frame.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "rounded and clamped into 1..=COLUMN_LIMIT"
    )]
    pub fn set_column_width(&mut self, key: WindowKey, id: u32, width: Option<Unit>) {
        match width {
            Some(w) => {
                let w = w.round().clamp(1.0, layout::COLUMN_LIMIT as Unit) as u32;
                self.placements.columns.insert((key, id), w);
            }
            None => {
                self.placements.columns.remove(&(key, id));
            }
        }
    }

    /// Adopts a layout file and places every window from it; a top-level one
    /// is kept in view (`Self::place_window`).
    pub fn apply_placements(&mut self, file: &LayoutFile) {
        self.placements = file.clone();
        self.place_all();
        self.drop_hidden_state();
    }

    pub(super) fn drop_hidden_state(&mut self) {
        if self.hovered.is_some_and(|h| !self.shown(h)) {
            self.hovered = None;
        }
        self.cancel_captures(|t, f| !t.shown(f));
    }

    /// Every saved place back to its default, the windows and HUD pieces with
    /// one moved there; what is shown and pinned stays so.
    pub fn reset_places(&mut self) {
        for row in self.placements.rows.values_mut() {
            *row = WindowPlacement {
                pinned: row.pinned,
                ..WindowPlacement::reset(row.visible)
            };
        }
        self.place_all();
    }

    /// The window returns to its default and is shown. Returns whether the
    /// record changed. An absent row is already the default.
    pub fn reset_window(&mut self, key: WindowKey) -> bool {
        let reset = WindowPlacement::reset(true);
        let changed = self.placements.rows.get(&key).is_some_and(|r| *r != reset);
        if changed {
            self.placements.rows.insert(key, reset);
        }
        for i in 0..self.nodes.len() {
            let id = self.id_at(i);
            if self.node(id).is_some_and(|n| n.window == Some(key)) {
                let rect = self.default_of(id);
                if let Some(n) = self.node_mut(id) {
                    n.rect = rect;
                    n.visible = true;
                }
                self.recollapse(id);
            }
        }
        let hud: Vec<FrameId> = self
            .hud
            .iter()
            .filter(|(_, s)| s.key == key)
            .map(|(&id, _)| id)
            .collect();
        for id in hud {
            self.place_hud(id);
        }
        self.relayout();
        changed
    }
}

/// A window's rect fitted to the `screen`, as the client's dialogs are: one
/// larger than the screen (a saved row from a bigger screen, a least size past
/// it, which [`Tree::min_size`] cuts at the screen) is cut to it on a resizable
/// axis, then moved inside it ([`keep_in`], the room [`Tree::keep_area`]). A
/// fixed axis keeps the window's content size.
fn fit_to_screen(n: &Node, area: Rect) -> Rect {
    let mut r = n.rect;
    let resizable = n.nonclient.map_or([false; 2], |nc| nc.resizable);
    if resizable[0] {
        r.w = r.w.min(area.w);
    }
    if resizable[1] {
        r.h = r.h.min(area.h);
    }
    keep_in(r, area)
}
