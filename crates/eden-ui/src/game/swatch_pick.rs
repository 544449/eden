//! The client's swatch picker, shared by the guild tabard's colour page and the
//! Armory's match picker: one button per colour, each the swatch art's cell 3
//! recoloured (the colours set; the caller stages the images, or hands a
//! stager), laid out by [`pick_cell`]; the checked and the hovered swatch lit
//! (cell 2 at full size), the rest idle (cell 0 at 0.85,
//! `screens::char_create::body::draw_swatch`); the checked (or pushed) button
//! also shows the animated selection ([`art::selection_ring`]) over its cell; a
//! press checks a swatch and notifies `Selected { index }`.

use super::screens::char_create::art;
use super::screens::char_create::body::{draw_swatch, inside};
use super::{Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit};

/// A small count as frame units.
fn units(n: u32) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// The picker's layout: swatch `i` of `count` in `rows` rows inside a `w × h`
/// area, area-local. `columns = ceil(count / rows)`, square cells
/// `side = min(w / columns, h)`, laid left to right from the top-left.
#[must_use]
pub fn pick_cell(area: [Unit; 2], i: u32, count: u32, rows: u32) -> Rect {
    let rows = rows.max(1);
    let columns = count.div_ceil(rows).max(1);
    let [w, h] = area;
    let side = (w / units(columns)).min(h).max(0.0);
    let (col, row) = (
        i.checked_rem(columns).unwrap_or(0),
        i.checked_div(columns).unwrap_or(0),
    );
    Rect::new(units(col) * side, units(row) * side, side, side)
}

/// Stages swatch image `key` when it is not yet (a caller that colours its
/// swatches lazily).
pub type Stager = fn(&mut Resources, u32);

/// The picker (module docs).
#[derive(Debug)]
pub struct SwatchPick {
    /// Each swatch's staged image key, picker order.
    pub keys: Vec<u32>,
    /// The picker's rows.
    pub rows: u32,
    /// The checked swatch.
    pub checked: Option<u32>,
    /// Stages a key not yet staged, at draw.
    pub stage: Option<Stager>,
    /// The selection ring's scroll ([`art::ring_phase`]).
    phase: f32,
}

impl SwatchPick {
    /// A picker of `keys` in `rows` rows, none checked.
    #[must_use]
    pub fn new(keys: Vec<u32>, rows: u32) -> Self {
        Self {
            keys,
            rows,
            checked: None,
            stage: None,
            phase: 0.0,
        }
    }

    /// The swatch count.
    fn count(&self) -> u32 {
        u32::try_from(self.keys.len()).unwrap_or(u32::MAX)
    }

    /// Swatch `i` in a frame `w × h`, frame-local.
    #[must_use]
    pub fn cell(&self, i: u32, w: Unit, h: Unit) -> Rect {
        pick_cell([w, h], i, self.count(), self.rows)
    }

    /// The rows giving the largest cells (at most `max_side`) for `count`
    /// swatches in a `w × h` area, and the area's size those cells fill —
    /// Eden picks a picker's rows for the space it has (**OURS**; the client
    /// is given them).
    #[must_use]
    pub fn fit(count: u32, w: Unit, h: Unit, max_side: Unit) -> (u32, [Unit; 2]) {
        let count = count.max(1);
        let side = |rows: u32| {
            let columns = count.div_ceil(rows);
            (w / units(columns))
                .min(h / units(rows))
                .clamp(1.0, max_side)
        };
        let rows = (1..=count)
            .max_by(|&a, &b| side(a).total_cmp(&side(b)).then(b.cmp(&a)))
            .unwrap_or(1);
        let s = side(rows);
        (rows, [units(count.div_ceil(rows)) * s, units(rows) * s])
    }
}

impl Control for SwatchPick {
    fn kind(&self) -> &'static str {
        "swatch_pick"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let cell = |i: u32| self.cell(i, r.w, r.h).translate([r.x, r.y]);
        let hovered = view
            .pointer
            .and_then(|p| (0..self.count()).find(|&i| inside(cell(i), p)));
        for (i, &key) in (0..).zip(&self.keys) {
            if let Some(stage) = self.stage
                && res.image(key).is_none()
            {
                stage(res, key);
            }
            let lit = self.checked == Some(i) || hovered == Some(i);
            draw_swatch(out, res, key, cell(i), lit, view, [0xff; 4]);
        }
        // The checked swatch's animated selection, on top.
        if let Some(i) = self.checked.filter(|&i| i < self.count()) {
            art::selection_ring(out, res, cell(i), view.scale, self.phase, 0xff);
        }
    }

    /// The selection ring's scroll.
    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if self.checked.is_some() {
            self.phase = art::ring_phase(self.phase, dt);
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.checked.is_some().then_some(0.0)
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(p) = ev else {
            return None;
        };
        if !view.enabled {
            return None;
        }
        let index =
            (0..self.count()).find(|&i| inside(self.cell(i, view.rect.w, view.rect.h), p))?;
        self.checked = Some(index);
        Some(Notify::Selected { id: view.id, index })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FrameSpec, test_support};
    use super::*;

    /// The checked swatch's selection ring scrolls at the ring's rate; no
    /// checked swatch, no ticks.
    #[test]
    fn the_checked_swatch_rings_and_scrolls() {
        let mut tree = test_support::tree([800, 600]);
        let root = tree.root();
        let id = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 128.0, 128.0),
                Box::new(SwatchPick::new(vec![1, 2, 3, 4], 2)),
            ),
        );
        assert_eq!(
            tree.control_mut::<SwatchPick>(id)
                .expect("pick")
                .next_tick(),
            None
        );
        tree.control_mut::<SwatchPick>(id).expect("pick").checked = Some(1);
        assert_eq!(tree.next_tick(), Some(0.0));
        tree.advance(0.5);
        let phase = tree.control_mut::<SwatchPick>(id).expect("pick").phase;
        assert!((phase - art::ring_phase(0.0, 0.5)).abs() < 1e-6 && phase > 0.0);
    }
}
