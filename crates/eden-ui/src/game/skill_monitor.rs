//! The skill monitor under the target bar (`SkillMonitor`): a pure projection
//! of a monitor's rows (`eden_client::casting`). The target bar is
//! [`super::target`].
//!
//! - [`MonitorWindow`]: the selection's skill monitor, default rect `400,54 224x32` top: centred
//!   across
//! - [`MonitorFrame`]: the rows, one per skill: the icon square on the left (`w / h > 1.2`), the
//!   progress bar with the skill's name to its right, skins 205419–205422
//!
//! Layout: a monitor's rows each take the window's size: a warmup row at the
//! origin, an instant row at `(s/2, −s/2)`, `s = min(w, h)`, so half a row
//! right and down; the newest draws on top.
//!
//! The monitor rows' flashes:
//! on execute or instant 155927, on an
//! interrupt 155929 and 155931, faded `0 → 0.8` over 0.2 s and out over
//! 1.1 s (`eden_client::casting::UsageEntry::flash`). Drawn as a 16 × 16
//! nine-slice (margins 8 across, 4 down) over the ICON square, op 4
//! (`AddAlpha`), layer 5, placed by [`MonitorFrame::split`].
//!
//! Eden's divergences: no skin cross-fade, no monitor cross-fade on a target
//! change. A row's skill tip: [`MonitorWindow::hovered`]; a press on a row:
//! [`MonitorWindow::pressed`] (the host's `CtoS 36` alert).

use eden_client::casting::{EntrySkin, UsageEntry};
use eden_client::skillbar::{SkillId, SkillRows};
use eden_client::ui_strings::StringKey;

use super::screens::loading::{art as bar_art, fill_quads, frame_grid};
use super::skillbar::slot::draw_skill_icon;
use super::skin::{NineSlice, SliceAxis, image_uv};
use super::strings::{TextSlot, shown};
use super::target::centred;
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit,
};

/// `SkillMonitor`'s default size (`[GmView]` `SkillMonitor = 400,54,224,32,t`).
pub const MONITOR_SIZE: [Unit; 2] = [224.0, 32.0];
/// Its top (the same row).
pub const MONITOR_TOP: Unit = 54.0;

/// One row as the monitor draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowView {
    /// The skill.
    pub skill: SkillId,
    /// Its icon file.
    pub icon: Option<u32>,
    /// The icon border cell.
    pub border_cell: u32,
    /// The skill's name id.
    pub name: u32,
    /// The fill `0..=1`.
    pub fraction: f32,
    /// The skin.
    pub skin: EntrySkin,
    /// The opacity.
    pub alpha: f32,
    /// An instant-band row, drawn at `(s/2, −s/2)` ([`MonitorFrame::row_rect`]).
    pub boost_row: bool,
    /// The flash's alpha (`UsageEntry::flash`): [`FLASH_EXECUTED`] over an
    /// executed row, [`FLASH_INTERRUPTED`] over an interrupted one.
    pub flash: f32,
}

/// The execute / instant flash.
pub const FLASH_EXECUTED: [u32; 1] = [155_927];
/// The interrupt flashes.
pub const FLASH_INTERRUPTED: [u32; 2] = [155_929, 155_931];
/// The flash art's size.
const FLASH_ART: [Unit; 2] = [16.0, 16.0];
/// The flash's nine-slice margins, x then y.
const FLASH_MARGINS: [Unit; 2] = [8.0, 4.0];
/// The client: a row wider than this aspect puts the icon on the left.
const ICON_LEFT_ASPECT: Unit = 1.2;

impl RowView {
    /// A monitor entry at `now`, its art from `rows`.
    pub fn of(e: &UsageEntry, now: f64, rows: &dyn SkillRows) -> Self {
        let row = rows.row(e.skill);
        Self {
            skill: e.skill,
            icon: rows.icon_file(e.skill, false, false),
            border_cell: eden_client::skillbar::view::border_cell(row.as_ref()),
            name: row.map_or(0, |r| r.name),
            fraction: e.fraction(now),
            skin: e.skin,
            alpha: e.alpha(now),
            boost_row: e.boost_row,
            flash: e.flash(now),
        }
    }
}

/// The shown agent's rows, each the frame's size, the newest on top.
#[derive(Debug, Default)]
pub struct MonitorFrame {
    rows: Vec<(RowView, TextSlot)>,
    /// The skill of the row the last press landed on, until taken
    /// ([`MonitorWindow::pressed`]).
    pressed: Option<SkillId>,
    /// The rows' size (`None`: the frame's).
    size: Option<[Unit; 2]>,
}

impl MonitorFrame {
    /// The rows' own rect in the frame `frame`: at its origin. The monitor's
    /// frame is larger than its rows ([`MonitorFrame::frame_size`]).
    fn base(&self, frame: Rect) -> Rect {
        let [w, h] = self.size.unwrap_or([frame.w, frame.h]);
        Rect::new(frame.x, frame.y, w, h)
    }

    /// A frame whose rows are `size`, not the frame's own.
    #[must_use]
    pub fn sized(size: [Unit; 2]) -> Self {
        Self {
            size: Some(size),
            ..Self::default()
        }
    }

    /// The rows to draw, the newest last (on top).
    pub fn set_rows(&mut self, rows: &[RowView]) {
        let same = self.rows.len() == rows.len()
            && self
                .rows
                .iter()
                .zip(rows)
                .all(|((a, _), b)| a.name == b.name);
        if same {
            for ((slot_row, _), row) in self.rows.iter_mut().zip(rows) {
                *slot_row = *row;
            }
        } else {
            self.rows = rows
                .iter()
                .map(|r| (*r, TextSlot::new(StringKey::Id(r.name))))
                .collect();
        }
    }

    /// The topmost row under `p` (absolute) in the frame `frame`: its skill
    /// and rect. The newest row is on top.
    fn row_at(&self, frame: Rect, p: [Unit; 2]) -> Option<(SkillId, Rect)> {
        let base = self.base(frame);
        self.rows.iter().rev().find_map(|(row, _)| {
            let at = Self::row_rect(base, row.boost_row);
            at.hit(p).then_some((row.skill, at))
        })
    }

    /// The frame's size for rows of `size`: grown by a boost row's offset
    /// (half a row each way), so every row lies in the frame the tree
    /// hit-tests; [`Control::hit_test`] leaves the rest to the world.
    #[must_use]
    pub fn frame_size([w, h]: [Unit; 2]) -> [Unit; 2] {
        let half = w.min(h) * 0.5;
        [w + half, h + half]
    }

    /// A row's rect in the frame `frame`: the frame's size, at the origin for a
    /// warmup row, at `(s/2, −s/2)` (`s = min(w, h)`) for an instant-band row.
    /// Downwards on screen: half a row right and half a row down.
    #[must_use]
    pub fn row_rect(frame: Rect, boost_row: bool) -> Rect {
        if !boost_row {
            return frame;
        }
        let half = frame.w.min(frame.h) * 0.5;
        Rect::new(frame.x + half, frame.y + half, frame.w, frame.h)
    }

    /// The icon square and the bar's rect in a row `r`. The icon is `s = min(w,
    /// h)` square at the row's top-left. The bar is its native height `bar_h`
    /// (`default_text_height + 2`, at most `h`): for `w / h > 1.2` it takes `w
    /// − s` to the icon's right, centred vertically; otherwise it is `s` wide
    /// under the icon (the client can also put it above the row; Eden's monitor
    /// is wide, so that is not kept). The bar's frame art draws
    /// outside this rect (`BAR_FRAME_OUTSET`).
    #[must_use]
    pub fn split(row: Rect, bar_h: Unit) -> (Rect, Rect) {
        let side = row.h.min(row.w);
        let icon = Rect::new(row.x, row.y, side, side);
        let bar = if row.w / row.h > ICON_LEFT_ASPECT {
            let h = bar_h.min(row.h);
            Rect::new(
                row.x + side,
                row.y + (row.h - h) * 0.5,
                (row.w - side).max(0.0),
                h,
            )
        } else {
            Rect::new(row.x, row.y + side, side, bar_h)
        };
        (icon, bar)
    }

    /// The flash's nine-slice over the icon square: 16 × 16 art,
    /// margins `{8, 4, 8, 4}`, op 4, layer 5.
    fn flash_grid(icon: Rect) -> NineSlice {
        let [mx, my] = FLASH_MARGINS;
        let [dx, dy] = FLASH_ART;
        NineSlice {
            x: SliceAxis::new(icon.x, icon.x + icon.w, mx, mx, dx),
            y: SliceAxis::new(icon.y, icon.y + icon.h, my, my, dy),
        }
    }

    fn draw_row(
        row: &RowView,
        name: &TextSlot,
        base: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let a = alpha_byte(row.alpha);
        let tint = [0xff, 0xff, 0xff, a];
        let bar_h = super::screens::char_select::text_height(u32::MAX, view.scale) + 2.0;
        let (icon, bar) = Self::split(Self::row_rect(base, row.boost_row), bar_h);
        draw_skill_icon(row.icon, row.border_cell, icon, tint, out, res, view.scale);
        let skin = bar_art::BAR_SKINS.get(row.skin as usize).copied();
        if let Some((tex, size)) = skin.and_then(|f| res.image(f)) {
            let [u0, v0, u1, v1] = image_uv([0, 0], size, size);
            for q in fill_quads(bar.w, row.fraction, [u0, u1]) {
                let rect = Rect::new(bar.x + q.x[0], bar.y, q.x[1] - q.x[0], bar.h);
                out.push_quad(
                    view.scale.to_device(rect),
                    [q.u[0], v0, q.u[1], v1],
                    tex,
                    tint,
                    Blend::Alpha,
                );
            }
        }
        if let Some((text, generation)) = shown(name, res.strings()) {
            let mut req = TextRequest {
                text: text.rich(),
                rect: bar,
                style: u32::MAX,
                extra_effects: effect::SOFT_SHADOW,
                colour: Some([0xf0, 0xf0, 0xf0, a]),
                // The name's cap band on the bar's middle (`CAP_BAND`), not the
                // face's line box, which left it high.
                flags: LayoutFlags(
                    LayoutFlags::H_CENTRE
                        | LayoutFlags::V_CENTRE
                        | LayoutFlags::NO_WRAP
                        | LayoutFlags::CAP_BAND,
                ),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation,
            };
            let [dx, _] = text::ink_centring(res, &req, view.scale);
            req.rect = Rect::new(bar.x + dx, bar.y, bar.w, bar.h);
            let _ = text::frame_text(out, res, &req, view);
        }
        if let Some((tex, _)) = res.image(bar_art::BAR_FRAME) {
            out.push_mesh(frame_grid(bar).mesh(view.scale, tex, tint), Blend::Alpha);
        }
        // The flash: a nine-slice over the icon, op 4.
        if row.flash > 0.0 {
            let files: &[u32] = match row.skin {
                EntrySkin::Interrupted => &FLASH_INTERRUPTED,
                _ => &FLASH_EXECUTED,
            };
            let glow = [0xff, 0xff, 0xff, alpha_byte(row.flash * row.alpha)];
            for &file in files {
                if let Some((tex, _)) = res.image(file) {
                    let grid = Self::flash_grid(icon);
                    out.push_mesh(grid.mesh(view.scale, tex, glow), Blend::AddAlpha);
                }
            }
        }
    }
}

/// An alpha `0..=1` as a byte.
fn alpha_byte(alpha: f32) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let byte = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

impl Control for MonitorFrame {
    fn kind(&self) -> &'static str {
        "skill_monitor"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let base = self.base(view.rect);
        for (row, name) in &self.rows {
            Self::draw_row(row, name, base, view, out, res);
        }
    }

    /// The cast bar's, the one window this frame is itself
    /// ([`super::skill_warmup::warmup_height`]); the monitor's rows are a child.
    fn size_query(&self, [w, h]: [Unit; 2]) -> Option<[Unit; 2]> {
        Some([w, super::skill_warmup::warmup_height(w, h)])
    }

    /// Only a row takes the pointer: the frame's empty part (a boost row
    /// alone leaves the top-left free) lets a press reach the world.
    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.row_at(Rect::new(0.0, 0.0, size[0], size[1]), local)
            .is_some()
    }

    /// A press on a row: the host decides what it does
    /// (`eden_client::casting::SkillMonitors::row_pressed`).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        let p = [view.rect.x + x, view.rect.y + y];
        self.pressed = self.row_at(view.rect, p).map(|(skill, _)| skill);
        self.pressed.map(|_| Notify::Activated(view.id))
    }
}

/// The monitor's placed rect: each row's size. It draws nothing.
#[derive(Debug)]
struct MonitorBox;

impl Control for MonitorBox {
    fn kind(&self) -> &'static str {
        "skill_monitor_box"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The open skill monitor.
#[derive(Debug)]
pub struct MonitorWindow {
    /// The placed frame, one row's rect: resizing it resizes the rows.
    pub frame: FrameId,
    /// The rows ([`MonitorFrame`]), past that rect by a boost row's offset.
    rows: FrameId,
}

impl MonitorWindow {
    /// Opens the monitor under the root.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        // `SkillMonitor` locks `t`.
        let place = centred(screen.w, MONITOR_SIZE, MONITOR_TOP);
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(place, Box::new(MonitorBox)),
            super::layout::frame_flags::TOP,
        );
        tree.set_mouse_enabled(frame, false);
        let [w, h] = MonitorFrame::frame_size(MONITOR_SIZE);
        let rows = tree.add(
            frame,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, h),
                Box::new(MonitorFrame::sized(MONITOR_SIZE)),
            ),
        );
        // Mouse on: each row carries the skill tip.
        tree.set_identity(frame, None, Some("SkillMonitor"));
        // Its saved row, preference-window id `0x18`.
        tree.set_hud_key(frame, super::layout::hud::SKILL_MONITOR);
        Self { frame, rows }
    }

    /// The row under the pointer, for its tip: the skill tip with no rank (the
    /// range text), owned by the row's frame at the tip's default placement.
    /// The newest row is on top. `None` when the pointer is elsewhere.
    pub fn hovered(&self, tree: &mut Tree) -> Option<(SkillId, Rect)> {
        if tree.hovered() != Some(self.rows) {
            return None;
        }
        let p = tree.pointer()?;
        let r = tree.abs_rect(self.rows)?;
        let m = tree.control_mut::<MonitorFrame>(self.rows)?;
        m.row_at(r, p)
    }

    /// The skill of the row notify `n` (a press on this monitor) landed
    /// on; `None` for any other notify.
    pub fn pressed(&self, tree: &mut Tree, n: Notify) -> Option<SkillId> {
        if !matches!(n, Notify::Activated(id) if id == self.rows) {
            return None;
        }
        tree.control_mut::<MonitorFrame>(self.rows)?.pressed.take()
    }

    /// Shows `rows` (oldest first), each as large as the placed frame.
    pub fn sync(&self, tree: &mut Tree, rows: &[RowView]) {
        let size = tree.rect(self.frame).map_or(MONITOR_SIZE, |r| [r.w, r.h]);
        let [w, h] = MonitorFrame::frame_size(size);
        tree.set_rect(self.rows, Rect::new(0.0, 0.0, w, h));
        if let Some(m) = tree.control_mut::<MonitorFrame>(self.rows) {
            m.size = Some(size);
            m.set_rows(rows);
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests;
