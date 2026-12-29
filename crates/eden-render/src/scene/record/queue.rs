//! The render-queue order of the draws.

use super::batch::batch_painter;
use super::instanced::Placement;
use super::painter::{Footprint, PainterKey, WHOLE_SCREEN, far_first};
use crate::mesh::{DrawBand, MeshDraw};

/// The draws in render-queue order: by the band's frame phase, then the band
/// (the bucket is the primary key and nothing sorts
/// across buckets), inside a painter-sorted bucket FAR to NEAR, inside the
/// opaque group (bands 1 to 3) NEAR to FAR, as the client sorts it, so the
/// depth test rejects hidden fragments early. Inside any other bucket, and on
/// ties, the caller's order is kept (the sort is stable).
///
/// The far-to-near order is per PART, as the client's is per submodel
/// (each plant of a grass cluster is one, with its own world matrix and
/// distance: [`plant_order`]). [`batch_painter`] then regroups each painter
/// bucket by pipeline without changing a pixel.
pub(super) fn queue_order<'a>(
    draws: &[Queued<'a>],
    workers: Option<&crate::render_workers::RenderWorkers>,
) -> Vec<Ordered<'a>> {
    fn entry<'a>(q: &Queued<'a>) -> Ordered<'a> {
        (q.0, (q.3, (q.1, q.2)))
    }
    // Small keys sorted, the draws then gathered once: the stable sort moved
    // each large draw many times (a 100-player crowd).
    let mut keys: Vec<(DrawBand, PainterKey, usize)> = draws
        .iter()
        .enumerate()
        .map(|(i, q)| (q.0.band, q.1, i))
        .collect();
    keys.sort_by(|(a, da, _), (b, db, _)| {
        (a.phase(), *a).cmp(&(b.phase(), *b)).then_with(|| {
            if a.sorted_by_distance() {
                far_first(*da, *db)
            } else if a.front_to_back() {
                // The opaque group: near first.
                da.0.total_cmp(&db.0)
            } else {
                std::cmp::Ordering::Equal
            }
        })
    });
    let draws: Vec<Queued<'a>> = keys
        .iter()
        .filter_map(|&(.., i)| draws.get(i).copied())
        .collect();
    // Each band's bucket is a slice of the sorted list
    // (a bucket `Vec` grew per band per frame).
    let buckets: Vec<&[Queued<'_>]> = draws.chunk_by(|a, b| a.0.band == b.0.band).collect();
    // Each painter bucket is scheduled on its own (nothing sorts
    // across buckets) and the results are taken in bucket order, so the
    // order does not depend on the thread count.
    let workers = workers.filter(|_| draws.len() >= WORKERS_MIN_PAINTED);
    let schedules = crate::render_workers::map_on(workers, &buckets, |bucket| {
        bucket
            .first()
            .is_some_and(|first| first.0.band.sorted_by_distance())
            .then(|| {
                let prints: Vec<(MeshDraw<'_>, Footprint)> =
                    bucket.iter().map(|q| (q.0, q.2)).collect();
                batch_painter(&prints)
            })
    });
    let mut ordered = Vec::with_capacity(draws.len());
    for (bucket, schedule) in buckets.iter().zip(schedules) {
        if let Some(schedule) = schedule {
            let mut taken = vec![false; bucket.len()];
            ordered.extend(schedule.into_iter().filter_map(|i| {
                let fresh = taken.get_mut(i).filter(|t| !**t)?;
                *fresh = true;
                bucket.get(i).map(entry)
            }));
        } else {
            ordered.extend(bucket.iter().map(entry));
        }
    }
    ordered
}

/// Takes the painter-sorted band of the grass out of `draws` and returns it far
/// to near by plant ([`crate::scene::grass_order`]). `kinds` are the instanced parts'
/// placements, far to near, and the instance list each one's draw names. Only
/// kinds that blend over and write depth: any other hides nothing. A draw of
/// the band that is no kind (a plant alone of its kind) goes among the runs by
/// its own distance.
pub(super) fn plant_order<'a>(
    draws: &mut Vec<Queued<'a>>,
    kinds: &[(&'a [Placement], &'a [crate::mesh::DrawInstance])],
) -> Vec<Ordered<'a>> {
    let kind_of = |q: &Queued<'a>| {
        let hides = q.0.band.sorted_by_distance()
            && q.0.depth.write
            && q.0.blend.is_some_and(crate::Blend::is_over);
        let list = q.3.filter(|_| hides)?;
        kinds.iter().find(|(_, held)| std::ptr::eq(*held, list))
    };
    let Some(band) = draws
        .iter()
        .find(|q| kind_of(q).is_some())
        .map(|q| q.0.band)
    else {
        return Vec::new();
    };
    let (of_band, rest): (Vec<_>, Vec<_>) = draws.drain(..).partition(|q| q.0.band == band);
    *draws = rest;
    let (merged, mut out): (Vec<_>, Vec<_>) = of_band
        .into_iter()
        .map(|q| (q, kind_of(&q).copied()))
        .partition(|(_, kind)| kind.is_some());
    let merged: Vec<_> = merged
        .into_iter()
        .filter_map(|(q, kind)| kind.map(|kind| (q, kind)))
        .collect();
    let runs = crate::scene::grass_order::runs(
        merged
            .iter()
            .map(|(_, (seen, _))| seen.iter().map(|p| p.distance)),
    );
    out.extend(runs.into_iter().filter_map(|(k, run)| {
        let ((draw, ..), (seen, list)) = merged.get(k)?;
        let far = seen.get(run.start)?.distance;
        let run = list.get(run)?;
        Some(((*draw, (far, 0.0), WHOLE_SCREEN, Some(run)), None))
    }));
    // By slab, as the runs are: two far kinds must not swap by a hair.
    out.sort_by_key(|(q, _)| std::cmp::Reverse(crate::scene::grass_order::place(q.1.0)));
    out.into_iter()
        .map(|(q, _)| (q.0, (q.3, (q.1, q.2))))
        .collect()
}

/// Puts `band`, one band's draws in their order, into the queue.
pub(super) fn put_band<'a>(ordered: &mut Vec<Ordered<'a>>, band: Vec<Ordered<'a>>) {
    let Some(at) = band.first().map(|(draw, _)| draw.band) else {
        return;
    };
    let key = |band: DrawBand| (band.phase(), band);
    let from = ordered.partition_point(|(draw, _)| key(draw.band) < key(at));
    drop(ordered.splice(from..from, band));
}

/// The fewest queued draws worth waking the workers for the
/// painter schedules: Assumed: under this, the schedules cost about what a wake
/// does.
pub(super) const WORKERS_MIN_PAINTED: usize = 256;

/// A draw's instances, when it is an instanced draw.
pub(super) type Instances<'a> = Option<&'a [crate::mesh::DrawInstance]>;

/// A draw as `queue_order` takes it: the draw, its [`PainterKey`], its
/// footprint and its instances.
pub(super) type Queued<'a> = (MeshDraw<'a>, PainterKey, Footprint, Instances<'a>);

/// A draw in the queue's order, with its instances.
pub(super) type Ordered<'a> = (MeshDraw<'a>, (Instances<'a>, Painter));

/// A queued draw's [`PainterKey`] and footprint, which place a translated
/// part among its band's draws (`scene::dx9s::InBand`).
pub(super) type Painter = (PainterKey, Footprint);
