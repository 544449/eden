//! An instanced part's placements by ground cell (`Scene::add_instance`, the
//! grass): a per-frame walk tests a cell's box before any of its members, so
//! a map's ~93,000 grass placements cost a few hundred cell tests each walk
//! instead of one test each.
//!
//! The cells are an Eden structure for the same cull the client does by merging its mip-0 grass
//! into 384-unit clusters.
//!
//! Every test a walk runs on a cell must be CONSERVATIVE: a cell it refuses
//! holds no member the member test would keep. A member's box lies inside its
//! cell's box (the cell box is the union), so any "the box is wholly outside
//! a plane / a light box" test holds for the members when it holds for the
//! cell; the keep radius, which measures to a box CENTRE, is tested on a cell
//! by the distance to the cell box's nearest point ([`keep_reaches`]).

use super::{Bounds, SubjectPart, casters::CasterPlace};

/// The ground cell side, world units. `Eden choice:` coarser than the
/// client's 384-unit cluster, so a map-wide part keeps a short cell list.
const PLACE_CELL: f32 = 1024.0;

/// One cell: the union of its members' boxes and their run in
/// [`PlaceCells::order`].
#[derive(Debug, Clone)]
pub(super) struct PlaceCell {
    bounds: Bounds,
    members: std::ops::Range<usize>,
    /// The cell's column: `floor(x / PLACE_CELL)` of its members' box
    /// centres (the cells are in ascending column order).
    column: f32,
    /// Its row, `floor(y / PLACE_CELL)`.
    row: f32,
}

/// A part's placements grouped by ground cell. Built on first use and
/// dropped by whatever changes a placement (`Scene::add_instance`,
/// `Scene::set_posed`).
#[derive(Debug, Clone, Default)]
pub(super) struct PlaceCells {
    cells: Vec<PlaceCell>,
    /// Placement indices (0 = the part itself, k = instance k - 1), cell by
    /// cell, in load order inside a cell.
    order: Vec<usize>,
}

impl PlaceCells {
    /// Groups `part`'s placements by the cell their box centre falls in.
    #[allow(
        clippy::indexing_slicing,
        reason = "k < 2 or 3 into fixed bound arrays"
    )]
    fn of(part: &SubjectPart) -> Self {
        let cell_of = |at: usize| {
            part.place(at).map_or([f32::NAN; 2], |(_, (lo, hi))| {
                [0, 1].map(|k| (lo[k].midpoint(hi[k]) / PLACE_CELL).floor())
            })
        };
        let keys: Vec<[f32; 2]> = (0..=part.instances.len()).map(cell_of).collect();
        let key = |at: &usize| keys.get(*at).copied().unwrap_or([f32::NAN; 2]);
        let mut order: Vec<usize> = (0..keys.len()).collect();
        // Stable: load order inside a cell.
        order.sort_by(|a, b| {
            let (a, b) = (key(a), key(b));
            a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]))
        });
        let mut cells: Vec<PlaceCell> = Vec::new();
        let mut last: Option<[f32; 2]> = None;
        for (slot, &at) in order.iter().enumerate() {
            let Some((_, (lo, hi))) = part.place(at) else {
                continue;
            };
            let here = key(&at);
            let same = last.is_some_and(|k| {
                k[0].total_cmp(&here[0]).is_eq() && k[1].total_cmp(&here[1]).is_eq()
            });
            match cells.last_mut().filter(|_| same) {
                Some(cell) => {
                    cell.bounds.0 = std::array::from_fn(|k| cell.bounds.0[k].min(lo[k]));
                    cell.bounds.1 = std::array::from_fn(|k| cell.bounds.1[k].max(hi[k]));
                    cell.members.end = slot.saturating_add(1);
                }
                None => cells.push(PlaceCell {
                    bounds: (lo, hi),
                    members: slot..slot.saturating_add(1),
                    column: here[0],
                    row: here[1],
                }),
            }
            last = Some(here);
        }
        Self { cells, order }
    }
}

impl SubjectPart {
    /// Placement `at`: 0 = the part itself, k = instance k - 1.
    pub(super) fn place(&self, at: usize) -> Option<CasterPlace> {
        match at.checked_sub(1) {
            None => Some((self.transform, self.bounds)),
            Some(k) => self.instances.get(k).map(|i| (i.transform, i.bounds)),
        }
    }

    /// Every placement in a cell `keep_cell` keeps (a part without instances:
    /// its own placement, untested), in cell order. `keep_cell` must be
    /// conservative (module docs); the caller still tests each member.
    /// `refused` is told each refused cell's member count.
    pub(super) fn places_in<'a>(
        &'a self,
        mut keep_cell: impl FnMut(Bounds) -> bool + 'a,
        mut refused: impl FnMut(usize) + 'a,
    ) -> impl Iterator<Item = CasterPlace> + 'a {
        let (own, cells): (Option<CasterPlace>, &'a PlaceCells) = if self.instances.is_empty() {
            (Some((self.transform, self.bounds)), &EMPTY)
        } else {
            (None, self.cells.get_or_init(|| PlaceCells::of(self)))
        };
        let order = cells.order.as_slice();
        own.into_iter().chain(
            cells
                .cells
                .iter()
                .filter(move |cell| {
                    let kept = keep_cell(cell.bounds);
                    if !kept {
                        refused(cell.members.len());
                    }
                    kept
                })
                .flat_map(move |cell| {
                    order
                        .get(cell.members.clone())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(move |&at| self.place(at))
                }),
        )
    }

    /// [`SubjectPart::places_in`] over only the cells
    /// whose column can hold a placement within `keep` of `eye` (2-D, to the
    /// box centre, [`super::record::within_keep`]): a member's centre lies in
    /// its cell's column, so a column wholly farther than the radius in `x`
    /// holds none the member test keeps. One column of margin each side for
    /// the f32 / f64 rounding of the centre. The walk of a map-wide part's
    /// ~1,700 cells drops to the few columns around the eye.
    #[cfg(test)]
    pub(super) fn places_near<'a>(
        &'a self,
        eye: [f32; 3],
        keep: Option<f32>,
        mut keep_cell: impl FnMut(Bounds) -> bool + 'a,
    ) -> impl Iterator<Item = CasterPlace> + 'a {
        self.places_near_marked(eye, keep, move |bounds| keep_cell(bounds).then_some(false))
            .map(|(place, _)| place)
    }

    /// [`SubjectPart::places_near`] with each kept
    /// cell's mark from `classify` (`None` refuses the cell, `Some(whole)`
    /// keeps it): every member comes out with its cell's `whole`, which the
    /// caller sets when the cell passes its member tests as a whole (the
    /// members' boxes lie inside the cell's).
    pub(super) fn places_near_marked<'a>(
        &'a self,
        eye: [f32; 3],
        keep: Option<f32>,
        classify: impl FnMut(Bounds) -> Option<bool> + 'a,
    ) -> impl Iterator<Item = (CasterPlace, bool)> + 'a {
        let (own, cells): (Option<CasterPlace>, &'a PlaceCells) = if self.instances.is_empty() {
            (Some((self.transform, self.bounds)), &EMPTY)
        } else {
            (None, self.cells.get_or_init(|| PlaceCells::of(self)))
        };
        let all = cells.cells.as_slice();
        let (near, rows) = near_columns(all, eye, keep);
        let near = all.get(near).unwrap_or_default();
        let order = cells.order.as_slice();
        let mut classify = classify;
        own.map(|place| (place, false)).into_iter().chain(
            near.iter()
                .filter(move |cell| rows.is_none_or(|(lo, hi)| cell.row >= lo && cell.row <= hi))
                .filter_map(move |cell| classify(cell.bounds).map(|whole| (cell, whole)))
                .flat_map(move |(cell, whole)| {
                    order
                        .get(cell.members.clone())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(move |&at| self.place(at).map(|place| (place, whole)))
                }),
        )
    }

    /// [`SubjectPart::places_in`] over only the cells whose
    /// column and row can hold a placement within the part's keep radius of
    /// `eye` ([`SubjectPart::places_near`]'s window; no `eye` or no radius:
    /// every cell). A cell outside the window is told to `refused` as a
    /// refused cell is, so a caller counting refused and failed members
    /// counts the same, and the cells it walks come in the same order.
    pub(super) fn places_in_near<'a>(
        &'a self,
        eye: Option<[f32; 3]>,
        mut keep_cell: impl FnMut(Bounds) -> bool + 'a,
        mut refused: impl FnMut(usize) + 'a,
    ) -> impl Iterator<Item = CasterPlace> + 'a {
        let (own, cells): (Option<CasterPlace>, &'a PlaceCells) = if self.instances.is_empty() {
            (Some((self.transform, self.bounds)), &EMPTY)
        } else {
            (None, self.cells.get_or_init(|| PlaceCells::of(self)))
        };
        let all = cells.cells.as_slice();
        let (near, rows) = eye.map_or((0..all.len(), None), |eye| {
            near_columns(all, eye, self.keep_radius)
        });
        let outside: usize = all
            .get(..near.start)
            .unwrap_or_default()
            .iter()
            .chain(all.get(near.end..).unwrap_or_default())
            .map(|cell| cell.members.len())
            .sum();
        if outside > 0 {
            refused(outside);
        }
        let order = cells.order.as_slice();
        own.into_iter().chain(
            all.get(near)
                .unwrap_or_default()
                .iter()
                .filter(move |cell| {
                    let kept = rows.is_none_or(|(lo, hi)| cell.row >= lo && cell.row <= hi)
                        && keep_cell(cell.bounds);
                    if !kept {
                        refused(cell.members.len());
                    }
                    kept
                })
                .flat_map(move |cell| {
                    order
                        .get(cell.members.clone())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(move |&at| self.place(at))
                }),
        )
    }
}

/// [`SubjectPart::places_near`]'s window: the index range of the cells
/// (ascending column order) whose column is within `keep` of `eye`, with one
/// column of margin each side, and the rows likewise (a cell outside them is
/// skipped before its costlier tests); every cell and no rows with no radius.
fn near_columns(
    all: &[PlaceCell],
    eye: [f32; 3],
    keep: Option<f32>,
) -> (std::ops::Range<usize>, Option<(f32, f32)>) {
    match keep {
        Some(radius) => {
            let lo = ((eye[0] - radius) / PLACE_CELL).floor() - 1.0;
            let hi = ((eye[0] + radius) / PLACE_CELL).floor() + 1.0;
            let start = all.partition_point(|cell| cell.column < lo);
            let end = all.partition_point(|cell| cell.column <= hi);
            let rows = (
                ((eye[1] - radius) / PLACE_CELL).floor() - 1.0,
                ((eye[1] + radius) / PLACE_CELL).floor() + 1.0,
            );
            (start..end.max(start), Some(rows))
        }
        None => (0..all.len(), None),
    }
}

/// No cells (a part without instances).
static EMPTY: PlaceCells = PlaceCells {
    cells: Vec::new(),
    order: Vec::new(),
};

/// Whether a cell box can hold a member [`super::record::within_keep`]
/// keeps: the 2-D distance from `eye` to the box's nearest point is inside
/// the radius (a member's centre lies in the box, so it is no nearer).
#[allow(clippy::indexing_slicing, reason = "k is 0 or 1 into [f32; 3]")]
pub(super) fn keep_reaches(eye: [f32; 3], keep: Option<f32>, (min, max): Bounds) -> bool {
    let Some(radius) = keep else {
        return true;
    };
    let gap = |k: usize| {
        let e = f64::from(eye[k]);
        (f64::from(min[k]) - e).max(e - f64::from(max[k])).max(0.0)
    };
    let (dx, dy) = (gap(0), gap(1));
    let r = f64::from(radius);
    dx.mul_add(dx, dy * dy) < r * r
}
