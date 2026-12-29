//! The instanced parts' visible placements, far to near.

use super::cull::{all_within_keep, inside_frustum, outside_frustum, within_keep};
use super::fade::{drawn_band, keep_opacity, model_opacity, writes_whole};
use super::painter::{painter_depth, sphere_round, view_distance_sq};
use crate::mesh::Transform;
use crate::scene::Scene;

impl Scene {
    /// The instanced parts (`Scene::add_instance`, the grass): their visible
    /// placements far to near, the union box and the instance list, for the
    /// camera `key` names. Whole ground cells are tested first
    /// (`scene::cells`), then each member.
    #[allow(clippy::indexing_slicing, reason = "k < 3 into [f32; 3] bounds")]
    #[allow(
        clippy::too_many_lines,
        reason = "`sorted_groups`'s steps in order, each named"
    )]
    pub(super) fn sorted_groups(
        &self,
        key: SortedKey,
        view_proj: &[f32; 16],
        eye: [f32; 3],
    ) -> SortedGroups {
        let fade_in = self.fade_in_opacity;
        let cull = self.cull;
        let parts = self.parts.as_slice();
        let walked: Vec<usize> = parts
            .iter()
            .enumerate()
            // Its grass is drawn by the stage program alone.
            .filter(|(_, part)| {
                !part.instances.is_empty() && !part.hidden && part.stage_waits.is_empty()
            })
            .map(|(at, _)| at)
            .collect();
        // Each part's walk reads only that part and the camera, and
        // the results are collected in part order, so the lists are the same
        // on any number of threads.
        let loaded: usize = walked
            .iter()
            .filter_map(|&at| parts.get(at))
            .map(|part| part.instances.len())
            .sum();
        let workers = self
            .pass
            .device()
            .workers()
            .filter(|_| loaded >= WORKERS_MIN_PLACEMENTS);
        let rows = crate::render_workers::map_on(workers, &walked, |&at| {
            // What the walk touched ([`InstancedCensus`]).
            let census = std::cell::Cell::new(InstancedCensus::default());
            let bump = |f: &dyn Fn(&mut InstancedCensus)| {
                let mut c = census.get();
                f(&mut c);
                census.set(c);
            };
            let row = parts.get(at).and_then(|part| {
                bump(&|c| {
                    c.parts = c.parts.saturating_add(1);
                    c.placements = c
                        .placements
                        .saturating_add(part.instances.len().saturating_add(1));
                });
                let fade = if part.fade_in { fade_in } else { 1.0 };
                let by_depth = drawn_band(eye, part).sorted_by_distance();
                // A kept cell wholly inside the keep
                // radius and the frustum passes its members without their
                // own tests (both tests are monotone in the box, so a member
                // inside the cell box gets the same verdict).
                let in_cell = |(min, max): ([f32; 3], [f32; 3])| {
                    let kept = crate::scene::cells::keep_reaches(eye, part.keep_radius, (min, max))
                        && (!cull || !outside_frustum(view_proj, min, max));
                    bump(&|c| {
                        c.cells = c.cells.saturating_add(1);
                        c.cells_kept = c.cells_kept.saturating_add(usize::from(kept));
                    });
                    kept.then(|| {
                        all_within_keep(eye, part.keep_radius, (min, max))
                            && (!cull || inside_frustum(view_proj, min, max))
                    })
                };
                let seen: Vec<Placement> = part
                    .places_near_marked(eye, part.keep_radius, in_cell)
                    .inspect(|_| bump(&|c| c.tested = c.tested.saturating_add(1)))
                    .filter(|&((_, (min, max)), whole)| {
                        whole
                            || (within_keep(eye, part.keep_radius, (min, max))
                                && (!cull || !outside_frustum(view_proj, min, max)))
                    })
                    .map(|(place, _)| place)
                    .map(|(transform, bounds)| Placement {
                        transform,
                        bounds,
                        opacity: keep_opacity(eye, part.keep_radius, part.keep_fade, bounds) * fade,
                        distance: if by_depth {
                            painter_depth(view_proj, sphere_round(bounds))
                        } else {
                            view_distance_sq(eye, bounds)
                        },
                    })
                    .collect();
                // Far first, ties in walk order: the stable `total_cmp` sort
                // this replaces, on integer keys. A whole-writing part of the
                // opaque group goes NEAR first instead, as `queue_order` puts
                // that group's draws: depth decides its picture.
                let near_first = part.band.front_to_back()
                    && writes_whole(part.appearance.blend)
                    && model_opacity(eye, part) >= 1.0;
                let mut keyed: Vec<(i32, usize)> = seen
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (total_key(p.distance), i))
                    .collect();
                keyed.sort_unstable_by(|a, b| {
                    let by = if near_first {
                        a.0.cmp(&b.0)
                    } else {
                        b.0.cmp(&a.0)
                    };
                    by.then(a.1.cmp(&b.1))
                });
                let seen: Vec<Placement> = keyed
                    .iter()
                    .filter_map(|&(_, i)| seen.get(i).copied())
                    .collect();
                if seen.is_empty() {
                    return None;
                }
                bump(&|c| {
                    c.parts_drawn = c.parts_drawn.saturating_add(1);
                    c.kept = c.kept.saturating_add(seen.len());
                });
                let bounds = seen.iter().fold(
                    ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
                    |(lo, hi), p| {
                        (
                            std::array::from_fn(|k| lo[k].min(p.bounds.0[k])),
                            std::array::from_fn(|k| hi[k].max(p.bounds.1[k])),
                        )
                    },
                );
                let list = seen
                    .iter()
                    .map(|p| crate::mesh::DrawInstance {
                        transform: p.transform,
                        opacity: p.opacity,
                    })
                    .collect();
                Some((at, seen, bounds, list))
            });
            (census.get(), row)
        });
        let mut census = InstancedCensus::default();
        let mut groups = Vec::with_capacity(rows.len());
        for (one, row) in rows {
            census.add(one);
            groups.extend(row);
        }
        SortedGroups {
            key,
            groups,
            census,
        }
    }

    /// The instanced parts' last walk ([`InstancedCensus`]);
    /// `None` before the first record.
    #[must_use]
    pub fn instanced_census(&self) -> Option<InstancedCensus> {
        self.sorted.as_ref().map(|sorted| sorted.census)
    }

    /// The parts the last record found visible, and the
    /// parts loaded (the per-frame visibility walk's length).
    #[must_use]
    pub const fn visible_census(&self) -> (usize, usize) {
        (self.last_shown.0, self.parts.len())
    }
}

/// `f32::total_cmp`'s order as an integer key (its own bit transform).
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "bit reinterpretation"
)]
pub(in crate::scene) const fn total_key(x: f32) -> i32 {
    let bits = x.to_bits() as i32;
    bits ^ ((((bits >> 31) as u32) >> 1) as i32)
}

/// What one walk of the instanced parts (the scattered
/// foliage) touched: a measurement, not behaviour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstancedCensus {
    /// Instanced parts walked (every one not hidden).
    pub parts: usize,
    /// Their placements, loaded.
    pub placements: usize,
    /// Ground cells tested, and kept (keep radius + frustum).
    pub cells: usize,
    /// See [`InstancedCensus::cells`].
    pub cells_kept: usize,
    /// Placements tested one by one (the kept cells' members).
    pub tested: usize,
    /// Placements drawn, and the parts drawing them.
    pub kept: usize,
    /// See [`InstancedCensus::kept`].
    pub parts_drawn: usize,
}

impl InstancedCensus {
    /// `other`'s counts added to this one's (one per part's walk).
    const fn add(&mut self, other: Self) {
        self.parts = self.parts.saturating_add(other.parts);
        self.placements = self.placements.saturating_add(other.placements);
        self.cells = self.cells.saturating_add(other.cells);
        self.cells_kept = self.cells_kept.saturating_add(other.cells_kept);
        self.tested = self.tested.saturating_add(other.tested);
        self.kept = self.kept.saturating_add(other.kept);
        self.parts_drawn = self.parts_drawn.saturating_add(other.parts_drawn);
    }
}

/// The fewest loaded instanced placements worth waking the
/// workers: at the capture camera the walk costs ~2.4 ns per loaded placement
/// (0.83 ms / 348k), so below this it saves less than a wake costs (assumed ~40
/// us, not measured).
pub(super) const WORKERS_MIN_PLACEMENTS: usize = 16_384;

/// What the instanced parts' sorted lists were built for: the view-projection
/// and eye (bit patterns), the fade-in opacity and the cull switch.
pub(super) type SortedKey = ([u32; 16], [u32; 3], u32, bool);

/// The instanced parts' visible placements, far to near, as the last record
/// built them: per part its index in `Scene::parts`, the placements, their
/// union box and the instance list the mesh pass takes. Reused while the key
/// matches; taken by every change to a placement (`load`, `load_instance`,
/// `add_instance`, `clear_subject`, `set_hidden`, `set_keep_radius`,
/// `set_keep_fade`, `set_fade_in`, `set_posed`).
#[derive(Debug, Clone)]
pub(in crate::scene) struct SortedGroups {
    pub(super) key: SortedKey,
    #[allow(
        clippy::type_complexity,
        reason = "one row per instanced part, read in one place"
    )]
    pub(super) groups: Vec<(
        usize,
        Vec<Placement>,
        ([f32; 3], [f32; 3]),
        Vec<crate::mesh::DrawInstance>,
    )>,
    census: InstancedCensus,
}

/// Where one draw of a part is: its model matrix, world box, opacity and
/// painter distance.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placement {
    pub(super) transform: Transform,
    pub(super) bounds: ([f32; 3], [f32; 3]),
    pub(super) opacity: f32,
    pub(super) distance: f32,
}
