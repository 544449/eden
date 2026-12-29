//! The client's damage monitor: a row per skill that hurt the player, each the
//! skill's icon, the "xN" hit count from the second hit, and the skill's name.
//! The rows are `eden_client::damage_monitor`'s.
//!
//! | Here | Client |
//! |---|---|
//! | [`DamageWindow::open`] | the `[GmView]` row `0x0f`: `50,200 300×250`, locks `tl`, min `50×50` |
//! | [`row_parts`] | the bottom trimmed by half the text height; the icon `32×32` at the top of the side; the count `max(25, native)` wide, centred; a text height's gap; the name, hidden under 100 wide |
//! | the side | the icon right when the row's right edge passes ¾ of the screen, else left |
//! | the labels | text style 7, colour `0xFFFF8080`, the shadow effect |
//! | [`DamageWindow::tip`] | the icon's skill tip `{skill, 0, 1}` (the context-free range description), placed by [`tip_placement`] |
//!
//! Only the icons take the pointer (the rows and labels do not).

use eden_client::damage_monitor::{ICON, row_height};
use eden_client::ui_strings::StringKey;

use super::skillbar::slot::draw_skill_icon;
use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::widgets::tooltip::{TipPlacement, side};
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit};

/// The default rect at 1024 × 768 (`[GmView]` `DamageMonitor`).
pub const DEFAULT_RECT: Rect = Rect::new(50.0, 200.0, 300.0, 250.0);
/// The labels' text style.
pub const TEXT_STYLE: u32 = 7;
/// The labels' colour, RGBA.
pub const TEXT_COLOUR: [u8; 3] = [0xff, 0x80, 0x80];
/// The hit count's format (`x%num1%`).
pub const COUNT_STRING: u32 = 0xd817;
/// The count's least width.
pub const COUNT_MIN_W: Unit = 25.0;
/// The name hides when less is left.
pub const NAME_MIN_W: Unit = 100.0;
/// A row on this side of ¾ of the screen puts its icon right.
pub const RIGHT_SIDE: Unit = 0.75;

/// One row as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowView {
    /// The skill (0: a free row, not drawn).
    pub skill: u32,
    /// The icon file.
    pub icon: Option<u32>,
    /// The icon border cell.
    pub border_cell: u32,
    /// The skill's name id.
    pub name: u32,
    /// The hits (the count shows from 2).
    pub hits: u32,
    /// The opacity.
    pub alpha: f32,
}

/// The icon's skill tip place: it hangs down beside the icon, on the side
/// away from it. Icon left: the icon's top-right corner holds the tip's
/// top-left (anchor `0xc`, pivot `0xa`); icon right: the reverse. No offset.
#[must_use]
pub const fn tip_placement(right: bool) -> TipPlacement {
    let (near, far) = (side::TOP | side::LEFT, side::TOP | side::RIGHT);
    let (anchor, pivot) = if right { (near, far) } else { (far, near) };
    TipPlacement {
        anchor,
        pivot,
        offset: [0.0, 0.0],
    }
}

/// A row's parts in frame space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowParts {
    /// The icon.
    pub icon: Rect,
    /// The count's band (its width is the count's).
    pub count: Rect,
    /// The name's band (`None`: hidden, under [`NAME_MIN_W`]).
    pub name: Option<Rect>,
}

/// Row `i`'s parts in a frame `w` wide at `origin` (top left), `text_h` the
/// default text height, `count_w` the count's native width, `right` the
/// icon's side.
#[must_use]
pub fn row_parts(
    origin: [Unit; 2],
    w: Unit,
    i: usize,
    text_h: Unit,
    count_w: Unit,
    right: bool,
) -> RowParts {
    let half = text_h * 0.5;
    #[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
    let top = origin[1] + i as Unit * row_height(text_h);
    // The bottom trimmed by half a text height: the band is the icon's.
    let band = ICON;
    let count_w = count_w.max(COUNT_MIN_W);
    let name_w = (w - (ICON + half) - count_w - text_h).max(0.0);
    let (icon_x, count_x, name_x) = if right {
        let icon_x = origin[0] + w - ICON;
        let count_x = icon_x - half - count_w;
        (icon_x, count_x, count_x - text_h - name_w)
    } else {
        let icon_x = origin[0];
        let count_x = icon_x + ICON + half;
        (icon_x, count_x, count_x + count_w + text_h)
    };
    RowParts {
        icon: Rect::new(icon_x, top, ICON, ICON),
        count: Rect::new(count_x, top, count_w, band),
        name: (name_w >= NAME_MIN_W).then(|| Rect::new(name_x, top, name_w, band)),
    }
}

/// A row with its labels.
#[derive(Debug)]
struct Shown {
    row: RowView,
    name: TextSlot,
    count: Option<TextSlot>,
}

/// The rows' frame.
#[derive(Debug, Default)]
pub struct DamageFrame {
    rows: Vec<Shown>,
    /// The icon side (set from the frame's place).
    right: bool,
    /// The default text height at the last sync (for the hit test).
    held_text_h: Unit,
}

impl DamageFrame {
    fn text_h(view: &FrameView<'_>) -> Unit {
        super::screens::char_select::text_height(u32::MAX, view.scale)
    }

    fn label<'a>(
        rect: Rect,
        rich: &'a eden_client::ui_art::RichText,
        a: u8,
        right: bool,
        view: &FrameView<'_>,
        generation: u32,
    ) -> TextRequest<'a> {
        let mut flags = LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP;
        if right {
            flags |= LayoutFlags::RIGHT;
        }
        let [r, g, b] = TEXT_COLOUR;
        TextRequest {
            text: rich,
            rect,
            style: TEXT_STYLE,
            extra_effects: effect::SHADOW,
            colour: Some([r, g, b, a]),
            flags: LayoutFlags(flags),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        }
    }

    /// The icon under `local` (frame-relative): the row's index.
    fn icon_at(&self, size: [Unit; 2], text_h: Unit, local: [Unit; 2]) -> Option<usize> {
        self.rows.iter().enumerate().find_map(|(i, s)| {
            if s.row.skill == 0 || s.row.alpha <= 0.0 {
                return None;
            }
            let r = row_parts([0.0, 0.0], size[0], i, text_h, 0.0, self.right).icon;
            let inside =
                local[0] >= r.x && local[0] < r.right() && local[1] >= r.y && local[1] < r.bottom();
            inside.then_some(i)
        })
    }
}

/// An opacity `0..=1` as a byte.
fn alpha_byte(alpha: f32) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let byte = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

impl Control for DamageFrame {
    fn kind(&self) -> &'static str {
        "damage_monitor"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let text_h = Self::text_h(view);
        let origin = [view.rect.x, view.rect.y];
        for (i, s) in self.rows.iter().enumerate() {
            if s.row.skill == 0 {
                continue;
            }
            let a = alpha_byte(s.row.alpha);
            if a == 0 {
                continue;
            }
            let count = s.count.as_ref().and_then(|slot| shown(slot, res.strings()));
            let count_w = count.as_ref().map_or(0.0, |(t, g)| {
                let req = Self::label(view.rect, t.rich(), a, false, view, *g);
                text::measure(res, &req, view.scale)[0]
            });
            let parts = row_parts(origin, view.rect.w, i, text_h, count_w, self.right);
            draw_skill_icon(
                s.row.icon,
                s.row.border_cell,
                parts.icon,
                [0xff, 0xff, 0xff, a],
                out,
                res,
                view.scale,
            );
            if let Some((t, g)) = &count {
                let req = Self::label(parts.count, t.rich(), a, self.right, view, *g);
                let _ = text::frame_text(out, res, &req, view);
            }
            if let Some(rect) = parts.name
                && let Some((t, g)) = shown(&s.name, res.strings())
            {
                let req = Self::label(rect, t.rich(), a, self.right, view, g);
                let _ = text::frame_text(out, res, &req, view);
            }
        }
    }

    /// Only a shown icon takes the pointer.
    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        // The scale is not known here: the text height of the last sync.
        self.icon_at(size, self.held_text_h, local).is_some()
    }
}

/// The open monitor.
#[derive(Debug)]
pub struct DamageWindow {
    /// The frame.
    pub frame: FrameId,
}

impl DamageWindow {
    /// Opens the monitor at its default place.
    #[must_use]
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(DEFAULT_RECT, Box::new(DamageFrame::default())),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
        );
        tree.set_identity(frame, None, Some("DamageMonitor"));
        // Its saved row, preference-window id `0x08`.
        tree.set_hud_key(frame, super::layout::hud::DAMAGE_MONITOR);
        Self { frame }
    }

    /// The frame's height and the default text height (the host's capacity).
    #[must_use]
    pub fn metrics(&self, tree: &Tree) -> Option<(Unit, Unit)> {
        let r = tree.rect(self.frame)?;
        Some((
            r.h,
            super::screens::char_select::text_height(u32::MAX, tree.scale()),
        ))
    }

    /// The row whose icon is under the pointer.
    #[must_use]
    pub fn held(&self, tree: &mut Tree) -> Option<usize> {
        if tree.hovered() != Some(self.frame) {
            return None;
        }
        let p = tree.pointer()?;
        let r = tree.abs_rect(self.frame)?;
        let text_h = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let m = tree.control_mut::<DamageFrame>(self.frame)?;
        m.icon_at([r.w, r.h], text_h, [p[0] - r.x, p[1] - r.y])
    }

    /// The hovered icon's skill tip: its skill, the icon (screen rect) and
    /// where the tip goes ([`tip_placement`]).
    #[must_use]
    pub fn tip(&self, tree: &mut Tree) -> Option<(u32, Rect, TipPlacement)> {
        let i = self.held(tree)?;
        let r = tree.abs_rect(self.frame)?;
        let text_h = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let m = tree.control_mut::<DamageFrame>(self.frame)?;
        let skill = m.rows.get(i)?.row.skill;
        let icon = row_parts([r.x, r.y], r.w, i, text_h, 0.0, m.right).icon;
        Some((skill, icon, tip_placement(m.right)))
    }

    /// Shows `rows` (top first).
    pub fn sync(&self, tree: &mut Tree, rows: &[RowView]) {
        let screen_w = tree.scale().screen[0];
        let right = tree
            .abs_rect(self.frame)
            .is_some_and(|r| r.x + r.w > screen_w * RIGHT_SIDE);
        let text_h = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let Some(m) = tree.control_mut::<DamageFrame>(self.frame) else {
            return;
        };
        m.right = right;
        m.held_text_h = text_h;
        m.rows.truncate(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let count_key = (row.hits > 1)
                .then(|| StringKey::numbered(COUNT_STRING, &[row.hits]))
                .flatten();
            match m.rows.get_mut(i) {
                Some(s) => {
                    if s.row.name != row.name {
                        s.name = TextSlot::new(StringKey::Id(row.name));
                    }
                    if s.count.as_ref().map(TextSlot::key) != count_key {
                        s.count = count_key.map(|k| TextSlot::renew(s.count.take(), k));
                    }
                    s.row = *row;
                }
                None => m.rows.push(Shown {
                    row: *row,
                    name: TextSlot::new(StringKey::Id(row.name)),
                    count: count_key.map(TextSlot::new),
                }),
            }
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests;
