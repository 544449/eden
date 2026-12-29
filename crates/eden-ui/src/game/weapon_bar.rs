//! The weapon bar (`"WeaponBar"`): four slots, each the set's lead and off-hand
//! item images, the highlighted one drawn at full scale and the others at 0.75.
//! A projection of `eden_client::weapon_bar`'s bar and the sets' items.
//!
//! | Here | What it is |
//! |---|---|
//! | [`WeaponBarWindow`] | the weapon bar, right-bottom at `824,710 200x58`; a slot per pref |
//! | [`WeaponBarFrame`] | the four slots, `1.0` active, `0.75` inactive; a left press picks one |
//!
//! The scale eases linearly at `2 × dt` (0.125 s), set without an ease
//! on the first projection.
//!
//! The slot is a 52-unit square
//! with the atlas [`SLOT_ART`] (144758)'s left disc, its right disc faded in
//! by the slot's scale, then the off-hand's
//! icon and the lead's, both centred (`draw_model`); the hotkey glyph
//! ([`hotkey_cell`], art [`HOTKEY_ART`]) is a 24-unit quad at the
//! slot's bottom-left corner. The slots overlap:
//! they are laid out in a row, a
//! 2 × 2 grid or a column by the bar's aspect ([`slot_rect`]), and the
//! active one sits on layer 1 above the others.
//! Eden's divergences, recorded: the slots are drawn by one frame (not four children).
//! Within a layer, siblings paint (and hit, topmost first) in link order: creation order
//! (`Slot1`..`Slot4`, each made only when its preference is set),
//! and a slot leaving layer 1 is re-linked after every layer-0
//! sibling: the last deactivated slot is the topmost inactive one.

use eden_client::ui_art::ItemDye;

use super::inventory::SlotItem;
use super::skin::{self, ImageCell};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, UiScale, Unit,
};

/// The default rect at 1024 × 768, right-bottom anchored.
pub const BAR_RECT: Rect = Rect::new(824.0, 710.0, 200.0, 58.0);
/// The layout's reference size.
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// The inactive slots' scale.
pub const INACTIVE_SCALE: f32 = 0.75;

/// One slot as drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotView {
    /// The slot exists (pref flag).
    pub enabled: bool,
    /// The lead and off-hand items.
    pub items: [Option<SlotItem>; 2],
    /// The key code bound to the slot's `ActivateWeaponSet` action, for the
    /// hotkey glyph ([`hotkey_cell`]); `None`: no key.
    pub hotkey: Option<u8>,
}

/// The hotkey glyph sheet: 128 × 128, five columns of
/// 24 × 24 cells — "1".."9", "10", then "F1".."F12".
pub const HOTKEY_ART: u32 = 143_032;
/// Its cells, texels.
const HOTKEY_CELL: [u32; 2] = [24, 24];
/// Its sheet, texels.
const HOTKEY_SHEET: [u32; 2] = [128, 128];
/// The blank glyph cell, shown for a key with no glyph.
pub const HOTKEY_BLANK: u32 = 0x18;
/// The slot quad's side, `52 × 52` (UVs `0..1`); the hotkey glyph's quad is
/// `24 × 24`.
const MODEL_SIDE: Unit = 52.0;
/// See [`MODEL_SIDE`].
const HOTKEY_MODEL: Unit = 24.0;
/// The slot's background atlas: two discs side by side, the slot's
/// two background stages.
pub const SLOT_ART: u32 = 144_758;
/// The background stages sample the atlas at `scale (0.5, 1)`,
/// the second also translated by `1` (the right half).
const SLOT_ART_HALF: f32 = 0.5;
/// The item icon's used width (`0.8125` of its image).
const ICON_U: f32 = 0.8125;
/// Both item icons are translated by `(-0.09375, 0)` in texture space: each is
/// drawn that far right, centred.
const ICON_SHIFT: f32 = 0.093_75;

#[allow(clippy::cast_precision_loss, reason = "small counts")]
fn to_unit(v: u32) -> Unit {
    v as Unit
}

/// The right disc's alpha for display scale `s`: the disc's colour is
/// `{ff, ff, ff, (s − 0.75) · 4 · 255}`.
fn highlight_alpha(s: f32) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let a = ((s - INACTIVE_SCALE) * 4.0 * 255.0).clamp(0.0, 255.0) as u8;
    a
}

/// The weapon slot's layers, each laid over the last by its texture's alpha:
/// the atlas's left disc, its right disc (modulated
/// by [`highlight_alpha`]), then the off-hand's item icon
/// and, over it, the lead's; both shifted by [`ICON_SHIFT`]. A two-handed
/// lead leaves the off-hand out.
pub(super) fn draw_model(
    slot: &SlotView,
    square: Rect,
    display_scale: f32,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    if let Some((tex, _)) = res.image(SLOT_ART) {
        let lit = highlight_alpha(display_scale);
        for (half, alpha) in [(0.0, 0xff), (SLOT_ART_HALF, lit)] {
            if alpha == 0 {
                continue;
            }
            out.push_quad(
                scale.to_device(square),
                [half, 0.0, half + SLOT_ART_HALF, 1.0],
                tex,
                [0xff, 0xff, 0xff, alpha],
                Blend::Alpha,
            );
        }
    }
    let [lead, off] = slot.items;
    for item in [off, lead] {
        let Some(item) = item else {
            continue;
        };
        let dye = ItemDye {
            flags: item.flags,
            color: item.color,
            material: item.material,
        };
        if let Some((tex, _)) = res.item_icon(item.file_id, dye) {
            let quad = Rect::new(
                square.x + square.w * ICON_SHIFT,
                square.y,
                square.w * ICON_U,
                square.h,
            );
            out.push_quad(
                scale.to_device(quad),
                [0.0, 0.0, ICON_U, 1.0],
                tex,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }
}

/// The hotkey glyph cell for key code `key`: `'1'..'9'` (`0x31..0x39`) and
/// `0x60..0x68` → 0..8, `'0'` (`0x30`) and `0x5f` → 9, `F1..F12`
/// (`0x20..0x2b`) → 10..21,
/// anything else (and a gamepad or the mobile menu) → [`HOTKEY_BLANK`]. The
/// cell's UVs are scaled by `0.1875` and offset by
/// `(cell % 5, cell / 5) + 0.0390625`.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "each subtraction is inside its arm's range"
)]
pub const fn hotkey_cell(key: u8) -> u32 {
    let k = key as u32;
    match k {
        0x31..=0x39 => k - 0x31,
        0x60..=0x68 => k - 0x60,
        0x30 | 0x5f => 9,
        0x20..=0x2b => k - 0x16,
        _ => HOTKEY_BLANK,
    }
}

/// The display scale's rate toward its target, per second (`2 × dt` each
/// tick).
pub const SCALE_RATE: f32 = 2.0;

/// The four slots and the highlight.
#[derive(Debug, Default)]
pub struct WeaponBarFrame {
    slots: [SlotView; 4],
    highlighted: u8,
    /// The slot a press picked, until taken.
    picked: Option<u8>,
    /// Each slot's display scale; `None` until the first sync (set
    /// from the model, no ease).
    scales: Option<[f32; 4]>,
    /// The slots' sibling link order, bottom first; `None`: creation order
    /// (`Slot1`..`Slot4` in turn).
    links: Option<[u8; 4]>,
    /// The mobile interface's layout: side by side, a quarter of the width
    /// each, without overlap.
    quarters: bool,
}

impl WeaponBarFrame {
    /// Slot `i`'s target scale.
    fn target(&self, i: u8) -> f32 {
        if i == self.highlighted {
            1.0
        } else {
            INACTIVE_SCALE
        }
    }
    /// The rect of slot `i` in the bar `r`:
    /// the bar's aspect `w / h` picks the grid nearest
    /// it of `0.25` (one column), `1` (2 × 2) and `4` (one row); the slots are
    /// squares of the largest side that fits with each further slot
    /// `0.75 · side` on,
    /// `side = min(w / (c − (c − 1) · 0.25), h / (r − (r − 1) · 0.25))`;
    /// slot `i` at column `i % c`, row `i / c`, from the top left,
    /// `0.75 · side` apart (they overlap).
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "cols ≥ 1 from `grid`; slot i < 4"
    )]
    pub fn slot_rect(r: Rect, i: u8) -> Rect {
        let (cols, rows) = Self::grid(r);
        let fit = |extent: Unit, n: u32| {
            let n = to_unit(n);
            extent / (n - (n - 1.0) * (1.0 - INACTIVE_SCALE))
        };
        let side = if r.h == 0.0 {
            0.0
        } else {
            fit(r.w, cols).min(fit(r.h, rows))
        };
        let step = side * INACTIVE_SCALE;
        let i = u32::from(i);
        Rect::new(
            r.x + step * to_unit(i % cols),
            r.y + step * to_unit(i / cols),
            side,
            side,
        )
    }

    /// Slot `i`'s rect in the bar `r`: a quarter of the width each in the
    /// mobile interface, else [`Self::slot_rect`].
    fn cell(quarters: bool, r: Rect, i: u8) -> Rect {
        if quarters {
            let w = r.w * 0.25;
            Rect::new(r.x + w * Unit::from(i), r.y, w, r.h)
        } else {
            Self::slot_rect(r, i)
        }
    }

    /// The grid (columns, rows) for the bar `r`.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "cols is 1 or 2: rows = 4 / cols exactly"
    )]
    fn grid(r: Rect) -> (u32, u32) {
        if r.h == 0.0 {
            return (4, 1);
        }
        let aspect = r.w / r.h;
        let (to_column, to_square, to_row) = (
            (aspect - 0.25).abs(),
            (aspect - 1.0).abs(),
            (aspect - 4.0).abs(),
        );
        let (cols, best) = if to_square < to_column {
            (2, to_square)
        } else {
            (1, to_column)
        };
        if best <= to_row {
            (cols, 4 / cols)
        } else {
            (4, 1)
        }
    }

    /// Slot `i`'s display scale.
    fn display_scale(&self, i: u8) -> f32 {
        self.scales
            .and_then(|s| s.get(usize::from(i)).copied())
            .unwrap_or_else(|| self.target(i))
    }

    /// The slots' link order, bottom first.
    fn links(&self) -> [u8; 4] {
        self.links.unwrap_or([0, 1, 2, 3])
    }

    /// Slot `i` dropped back to layer 0: a frame whose layer changed is
    /// re-linked before the first sibling on a higher layer — past every
    /// layer-0 slot, whichever order the layer changes arrive in.
    fn lower(&mut self, i: u8) {
        let mut order: Vec<u8> = self.links().into_iter().filter(|&s| s != i).collect();
        order.push(i);
        if let Ok(links) = <[u8; 4]>::try_from(order) {
            self.links = Some(links);
        }
    }

    /// The enabled slots, bottom of the stack first: the inactive ones in
    /// link order (layer 0), then the active one (layer 1).
    fn stack(&self) -> impl Iterator<Item = u8> + '_ {
        let active = self.highlighted;
        self.links()
            .into_iter()
            .filter(move |&i| i != active)
            .chain(std::iter::once(active))
            .filter(|&i| self.slots.get(usize::from(i)).is_some_and(|s| s.enabled))
    }

    /// Slot `i`'s model square: the slot rect scaled by its display scale about
    /// its centre (translate `(1 − s) · dims / 2`, scale `s ·
    /// min(w, h) / 52`), which is also its hit area.
    fn model_square(&self, r: Rect, i: u8) -> Rect {
        let cell = Self::cell(self.quarters, r, i);
        let side = cell.w.min(cell.h) * self.display_scale(i);
        Rect::new(
            cell.x + (cell.w - side) * 0.5,
            cell.y + (cell.h - side) * 0.5,
            side,
            side,
        )
    }

    /// Takes the slot the last press picked.
    pub fn take_picked(&mut self) -> Option<u8> {
        self.picked.take()
    }
}

impl Control for WeaponBarFrame {
    fn kind(&self) -> &'static str {
        "weapon_bar"
    }

    /// The bar's preferred size: the grid's four cells, snapped to their
    /// overlapping squares (`n · side − (n − 1) · side · 0.25` per axis). A
    /// hidden set keeps its cell, so the shapes stay 4 × 1, 2 × 2 and 1 × 4.
    #[allow(clippy::similar_names, reason = "a side and the size")]
    fn size_query(&self, size: [Unit; 2]) -> Option<[Unit; 2]> {
        let r = Rect::new(0.0, 0.0, size[0], size[1]);
        let (cols, rows) = Self::grid(r);
        let side = Self::slot_rect(r, 0).w;
        let span = |n: u32| {
            let n = to_unit(n);
            side * (n - (n - 1.0) * (1.0 - INACTIVE_SCALE))
        };
        Some([span(cols), span(rows)])
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        for i in self.stack() {
            let Some(slot) = self.slots.get(usize::from(i)) else {
                continue;
            };
            let square = self.model_square(view.rect, i);
            draw_model(slot, square, self.display_scale(i), out, res, view.scale);
            // The hotkey glyph: `0..24` from the model's origin,
            // the square's bottom-left corner (y-up model space).
            let index = slot.hotkey.map_or(HOTKEY_BLANK, hotkey_cell);
            if index != HOTKEY_BLANK {
                let side = square.w * HOTKEY_MODEL / MODEL_SIDE;
                let glyph = ImageCell {
                    index,
                    cell: HOTKEY_CELL,
                    sheet: HOTKEY_SHEET,
                };
                skin::image(
                    out,
                    res,
                    HOTKEY_ART,
                    Some(glyph),
                    Rect::new(square.x, square.y + square.h - side, side, side),
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
        }
    }

    /// Only a shown slot's model square is hit (in the client the slots are
    /// frames of their own); the bar's rest lets a press reach the world.
    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        let r = Rect::new(0.0, 0.0, size[0], size[1]);
        self.stack().any(|i| self.model_square(r, i).hit(local))
    }

    /// A left press inside a slot's model square
    /// picks it, the topmost first.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(point) = ev else {
            return None;
        };
        let local = Rect::new(0.0, 0.0, view.rect.w, view.rect.h);
        let order: Vec<u8> = self.stack().collect();
        let i = order.into_iter().rev().find(|&i| {
            let sq = self.model_square(local, i);
            point[0] > sq.x && point[0] < sq.x + sq.w && point[1] > sq.y && point[1] < sq.y + sq.h
        })?;
        self.picked = Some(i);
        Some(Notify::Activated(view.id))
    }

    /// The tick: each scale moves toward its target by
    /// [`SCALE_RATE`]` × dt` (linear, 0.125 s from 0.75 to 1).
    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let targets: [f32; 4] =
            std::array::from_fn(|i| self.target(u8::try_from(i).unwrap_or(u8::MAX)));
        if let Some(scales) = self.scales.as_mut() {
            let step = SCALE_RATE * dt.max(0.0);
            for (s, t) in scales.iter_mut().zip(targets) {
                *s = if *s < t {
                    (*s + step).min(t)
                } else {
                    (*s - step).max(t)
                };
            }
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        let scales = self.scales?;
        (0u8..)
            .zip(scales)
            .any(|(i, s)| (s - self.target(i)).abs() > f32::EPSILON)
            .then_some(0.0)
    }
}

/// The open bar.
#[derive(Debug)]
pub struct WeaponBarWindow {
    /// The frame.
    pub frame: FrameId,
    /// The mobile interface's layout.
    quarters: bool,
}

impl WeaponBarWindow {
    /// Opens the bar at its right-bottom default rect; under the mobile
    /// interface ([`Tree::is_mobile`]) in its layout.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let quarters = tree.is_mobile();
        let [rw, rh] = REFERENCE;
        let rect = Rect::new(
            (screen.w - (rw - BAR_RECT.x)).max(0.0),
            (screen.h - (rh - BAR_RECT.y)).max(0.0),
            BAR_RECT.w,
            BAR_RECT.h,
        );
        // Locks `rb`: the bar keeps its right and bottom distances when the
        // window resizes (the form's position).
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(
                rect,
                Box::new(WeaponBarFrame {
                    quarters,
                    ..WeaponBarFrame::default()
                }),
            ),
            super::layout::frame_flags::RIGHT | super::layout::frame_flags::BOTTOM,
        );
        tree.set_identity(frame, Some(0x7f), Some("WeaponBar"));
        // Its saved row, preference-window id `0x26`.
        tree.set_hud_key(frame, super::layout::hud::WEAPON_BAR);
        Self { frame, quarters }
    }

    /// Shows `slots` with `highlighted` at full scale.
    pub fn sync(&self, tree: &mut Tree, slots: [SlotView; 4], highlighted: u8) {
        if let Some(b) = tree.control_mut::<WeaponBarFrame>(self.frame) {
            b.slots = slots;
            // Not on the first sync: every slot starts on layer 0, so the
            // first layer setting changes nothing.
            if b.scales.is_some() && b.highlighted != highlighted {
                b.lower(b.highlighted);
            }
            b.highlighted = highlighted;
            if b.scales.is_none() {
                b.scales = Some(std::array::from_fn(|i| {
                    b.target(u8::try_from(i).unwrap_or(u8::MAX))
                }));
            }
        }
    }

    /// Slot `i`'s rect in the bar's rect `at`.
    #[must_use]
    pub fn slot_rect(&self, at: Rect, i: u8) -> Rect {
        WeaponBarFrame::cell(self.quarters, at, i)
    }

    /// The slot a press picked, if this notify is the bar's.
    pub fn picked(&self, tree: &mut Tree, n: Notify) -> Option<u8> {
        match n {
            Notify::Activated(id) if id == self.frame => tree
                .control_mut::<WeaponBarFrame>(self.frame)
                .and_then(WeaponBarFrame::take_picked),
            _ => None,
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod hit_tests {
    use super::{SlotView, WeaponBarWindow};

    /// Only a shown slot's model square takes a press; the bar's rest (two of
    /// four sets shown) lets it reach the world. Fails without `hit_test` (the
    /// whole bar takes the press).
    #[test]
    fn only_a_slot_takes_a_press() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let bar = WeaponBarWindow::open(&mut tree);
        let shown = SlotView {
            enabled: true,
            ..SlotView::default()
        };
        bar.sync(
            &mut tree,
            [shown, shown, SlotView::default(), SlotView::default()],
            0,
        );
        let r = tree.abs_rect(bar.frame).expect("placed");
        let k = tree.scale().px_per_unit;
        #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
        let px = |x: f32, y: f32| [(x * k) as i32, (y * k) as i32];
        let path = |at| crate::game::inspect::probe(&tree, at).0;
        let slot = bar.slot_rect(r, 0);
        let on = px(slot.x + slot.w / 2.0, slot.y + slot.h / 2.0);
        assert_eq!(path(on).last().map(|row| row.id), Some(bar.frame), "a slot");
        let empty = px(r.right() - 2.0, r.y + r.h / 2.0);
        assert!(
            path(empty).iter().all(|row| row.id != bar.frame),
            "the bar's empty end"
        );
    }
}
