//! Where retail props stand: on the terrain, upright, with the tilt the file stores.

use eden_store::AssetSource;

use super::{archive_source, chosen_maps, deduplicated_records, open};
use crate::map_content::geometry::{PropPolicy, load_map, load_props};

/// **Do props stand on the ground?** The one check that tests terrain and
/// props *together*, and the only thing that can catch them disagreeing
/// about the world.
///
/// # Why this is the test worth having
///
/// Terrain and props are decoded by different chunks through different
/// code with different placement rules: the terrain grid is placed from
/// the **Map Parameters rect** and marches over `x, +96` and `y, -96`,
/// while a prop carries its own **absolute world position**. Nothing
/// upstream forces those two to agree. If the terrain's origin, its row
/// direction, or its height axis were wrong, the terrain would still be a
/// plausible landscape and the props would still be a plausible set of
/// positions -- and they would be in two different places.
///
/// # The instrument
///
/// Sample the terrain's height under each prop's `(x, y)` and take
/// `prop.z - ground`. The claim is not that this is zero -- banners, roofs,
/// bridges and hanging signs are authored off the ground on purpose -- but
/// that it is **small for most props relative to the map's own relief**.
/// A wrong row direction mirrors the sampled ground north-to-south, so the
/// deltas become the size of the relief itself.
///
/// Fails on terrain and props in different frames: a wrong grid origin, a `+y`
/// row step, a negated height, or a prop position read at the wrong offset.
/// The threshold is a fraction of **the map's own relief** applied to the
/// **median**, and a map with no relief is excluded. The control is the same
/// props sampled against a deliberately mirrored ground, which must separate.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_props_stand_on_the_retail_terrain() {
    let Some(source) = archive_source() else {
        return;
    };

    let mut checked_maps = 0_usize;
    // The pooled figures: the worst map and the weakest separation.
    let mut worst_ratio = 0.0_f32;
    let mut worst_map = 0_u32;
    let mut weakest_separation = f32::INFINITY;
    for file_id in chosen_maps() {
        let map = load_map(&source, file_id);
        let props = load_props(&source, file_id, PropPolicy::default());
        let (Some(terrain), Some(outcome)) = (map.terrain(), props.outcome()) else {
            continue;
        };
        if outcome.instances_drawn == 0 {
            continue;
        }
        let (low, high) = terrain.height_range();
        let relief = high - low;
        // `!relief.is_finite ||` first: a NaN relief compares false
        // against everything, so a bare `<=` would let it through into a
        // division below.
        if !relief.is_finite() || relief <= 100.0 {
            continue;
        }

        // Re-read the instances: `MapProps` hands over baked geometry, and
        // what this needs is the authored positions.
        let Some(instances) = authored_positions(&source, file_id) else {
            continue;
        };

        // The terrain altitude query, out of `eden-compat`: it solves for the
        // extreme, in the `min` direction, of the whole radius-1 disk lying
        // on the triangle's plane, not an interpolation.
        //
        // This check's power is the ratio.
        let rect = terrain_rect(terrain);
        let Some(grid) = eden_compat::intersect::HeightGrid::new(
            terrain.heights(),
            terrain.columns(),
            terrain.rows(),
            rect,
            // `false` asks for the **raw terrain surface**, which is the right
            // ground for a prop: the sea clamp replaces every altitude above
            // `0.0` with the water plane, and that would move the ground out
            // from under every prop standing below the datum.
            false,
        ) else {
            continue;
        };
        // Radius 1.0 is the smallest query radius, so this is the query a
        // point-sized subject makes.
        let ground_at = |x: f32, y: f32| {
            eden_compat::intersect::query_altitude(&grid, [x, y], 1.0, false)
                .map(|sample| sample.altitude)
                .filter(|altitude| altitude.is_finite())
        };

        let mut deltas: Vec<f32> = Vec::new();
        let mut mirrored: Vec<f32> = Vec::new();
        let mut off_grid = 0_usize;
        for position in &instances {
            match ground_at(position[0], position[1]) {
                Some(ground) => deltas.push((position[2] - ground).abs()),
                None => off_grid += 1,
            }
            // The control: the same prop against a ground running
            // north-to-south. Reflecting the sample POINT about the rect rather
            // than flipping a formula keeps the real query on the real grid.
            if let Some(ground) = ground_at(position[0], rect[1] + rect[3] - position[1]) {
                mirrored.push((position[2] - ground).abs());
            }
        }
        if deltas.len() < 20 || mirrored.len() < 20 {
            continue;
        }
        deltas.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        mirrored.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = deltas[deltas.len() / 2];
        let p90 = deltas[deltas.len() * 9 / 10];
        let mirrored_median = mirrored[mirrored.len() / 2];
        println!(
            "map {file_id}: {} props sampled ({off_grid} off-grid), relief \
             {relief:.0}; |z - ground| median {median:.1}, p90 {p90:.1}; \
             MIRRORED-ground control median {mirrored_median:.1}",
            deltas.len()
        );

        assert_eq!(
            off_grid, 0,
            "map {file_id}: {off_grid} props fall outside the terrain grid, \
             so terrain and props do not even share a rectangle"
        );
        // The control first: if flipping the row direction does not move
        // the reading, this check tests nothing and the
        // assertion below would pass on a broken placement.
        assert!(
            mirrored_median > median * 2.0,
            "map {file_id}: mirroring the ground moves the median from \
             {median} to {mirrored_median}, which is not a separation -- \
             this map is too flat under its props for the check to have \
             power"
        );
        assert!(
            median < relief * 0.05,
            "map {file_id}: the median prop sits {median} units off a ground \
             whose whole relief is {relief}. Terrain and props are not in \
             the same frame"
        );
        let ratio = median / relief;
        if ratio > worst_ratio {
            worst_ratio = ratio;
            worst_map = file_id;
        }
        weakest_separation =
            weakest_separation.min(mirrored_median / median.max(f32::MIN_POSITIVE));
        checked_maps += 1;
    }

    // **The summary is the WORST map, not the best**, with the weakest control
    // separation.
    println!(
        "SUMMARY over {checked_maps} maps -- worst: map {worst_map} at \
         {:.1}% of its own relief; weakest mirrored-control separation \
         {weakest_separation:.1}x. The four lines above are the \
         figures; this line is the bound.",
        worst_ratio * 100.0
    );

    assert!(
        checked_maps >= 2,
        "only {checked_maps} maps had both terrain and props with enough \
         relief; below two this is a single specimen rather than a check"
    );
}

/// The map's world rect, `[min_x, min_y, max_x, max_y]`.
///
/// The grid origin is the rect's **top-left**,
/// `(min_x, max_y)`, and rows grow toward `-y` -- so the other two corners
/// are the origin plus the cell span, and `min_y` is *below* the origin.
/// The grid is the bordered one, so its span is `columns - 1` cells.
fn terrain_rect(terrain: &crate::map_content::geometry::MapTerrain) -> [f32; 4] {
    let origin = terrain.origin();
    let cell = terrain.column_step()[0];
    let width = cell * f32::from(u16::try_from(terrain.columns() - 1).unwrap_or(u16::MAX));
    let height = cell * f32::from(u16::try_from(terrain.rows() - 1).unwrap_or(u16::MAX));
    [origin[0], origin[1] - height, origin[0] + width, origin[1]]
}

/// The authored world positions of one map's prop instances.
fn authored_positions(source: &dyn AssetSource, file_id: u32) -> Option<Vec<[f32; 3]>> {
    use eden_assets::map::{ChunkTag, MapChunks, PropsChunk};

    let bytes = crate::geometry::fetch(source, file_id).ok()?;
    let container = MapChunks::parse(&bytes).ok()?;
    let chunk = container
        .by_tag(ChunkTag::Props)
        .filter(|c| !c.id.is_path_table())
        .last()?;
    let props = PropsChunk::parse(chunk.bytes).ok()?;
    Some(props.props.iter().map(|p| p.position).collect())
}

/// **Every retail prop stands up** — asserted on the corpus
/// *distribution*, which is a fact about the archive rather than about the
/// code that reads it.
///
/// # Why not an identity
///
/// `R * (0,0,-1) == b` holds whatever the file carries, because `R`'s third column is built from `b`.
///
/// # What this asserts instead
///
/// **Props in a shipped game overwhelmingly stand upright**, because they
/// are trees, walls, crates and doors on ground that is mostly not a
/// cliff. So the baked up axis, pooled over all props, must **pile up
/// near world up**: **at least half within 1 degree, and a mean under 30**.
/// Every wrong column assignment puts the mean near 90.
///
/// Fails on any permutation or sign error in [`super::super::prop_rotation`],
/// and on a basis read from the wrong file offset.
///
/// The **control runs in the test**: the same statistic is computed for `b`,
/// and the test asserts `b` FAILS it. A check that passes on both candidates is
/// testing nothing.
///
/// The determinant is asserted alongside — not because it separates the
/// candidates, which it does not, but because it is the one thing that
/// would catch a *reflection* introduced later, and a mirrored prop is the
/// defect class a picture cannot show.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn every_retail_prop_stands_up() {
    use eden_assets::map::{ChunkTag, MapChunks, PropsChunk};

    let Some(mut archive) = open() else {
        return;
    };

    let mut checked = 0_u64;
    let mut reflected = 0_u64;
    let mut worst_det = 0.0_f32;
    // The statistic, for the baked up axis and for the control candidate. Index
    // 0 is what `prop_rotation` actually produces; index 1 is `b`, the vector
    // the columns `(a, c, -b)` send model up to.
    let mut sum_deg = [0.0_f64; 2];
    let mut vertical = [0_u64; 2];

    for record in deduplicated_records(&archive) {
        let Ok(bytes) = archive.read_plain(record) else {
            continue;
        };
        if bytes.get(..4) != Some(&b"ffna"[..]) || bytes.get(4) != Some(&3) {
            continue;
        }
        let Ok(container) = MapChunks::parse(&bytes) else {
            continue;
        };
        let Some(chunk) = container
            .by_tag(ChunkTag::Props)
            .filter(|c| !c.id.is_path_table())
            .last()
        else {
            continue;
        };
        let Ok(props) = PropsChunk::parse(chunk.bytes) else {
            continue;
        };

        for prop in &props.props {
            let r = super::super::prop_rotation(prop);
            // Model up is (0, 0, -1): model space IS world space
            // (Eden's world frame), and world up is -Z. `R * (0,0,-1)` is minus
            // the third column.
            let baked_up = [-r[2][0], -r[2][1], -r[2][2]];
            // The control: `b` is where the columns `(a, c, -b)` send it.
            for (slot, v) in [baked_up, prop.basis[1]].into_iter().enumerate() {
                // The angle to world up (0,0,-1), which is `acos(-v.z)`
                // for a unit vector.
                let degrees = (-v[2]).clamp(-1.0, 1.0).acos().to_degrees();
                // A NaN must not silently vanish from the mean, so it is
                // scored as the worst possible angle rather than skipped.
                let degrees = if degrees.is_finite() { degrees } else { 180.0 };
                sum_deg[slot] += f64::from(degrees);
                if degrees < 1.0 {
                    vertical[slot] = vertical[slot].saturating_add(1);
                }
            }

            // det of the column matrix, which must be +1 for a rotation.
            let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
                - r[1][0] * (r[0][1] * r[2][2] - r[0][2] * r[2][1])
                + r[2][0] * (r[0][1] * r[1][2] - r[0][2] * r[1][1]);
            let det_drift = (det - 1.0).abs();
            if det_drift.is_finite() && det_drift > worst_det {
                worst_det = det_drift;
            }
            if !det_drift.is_finite() || det_drift > 1e-3 {
                reflected = reflected.saturating_add(1);
            }
            checked = checked.saturating_add(1);
        }
    }

    assert!(
        checked > 100_000,
        "the sweep must reach the corpus; {checked} props is not it"
    );
    let total = checked as f64;
    let mean_baked = sum_deg[0] / total;
    let mean_other = sum_deg[1] / total;
    println!(
        "props checked {checked}; baked up: mean {mean_baked:.4} deg, \
         {} vertical; control (b): mean {mean_other:.4} deg, {} vertical; \
         non-rotations {reflected} (worst |det-1| {worst_det:.3e})",
        vertical[0], vertical[1]
    );

    // The corpus must stand its props up.
    assert!(
        vertical[0] * 2 >= checked,
        "only {} of {checked} props bake to an up axis within 1 degree of \
         world up. Retail content stands its props upright, so this is a \
         wrong column assignment in prop_rotation, not a wrong archive",
        vertical[0]
    );
    assert!(
        mean_baked < 30.0,
        "the baked up axis averages {mean_baked:.4} degrees from world up \
         over {checked} props; upright content cannot do that"
    );

    // **The control, asserted rather than argued.** If `b` also passed, the
    // statistic would not be discriminating and the check would be worth
    // nothing.
    assert!(
        mean_other > 60.0 && vertical[1] * 100 < checked,
        "the control passed: `b` averages {mean_other:.4} degrees from \
         world up with {} of {checked} vertical. If `b` looks like an up \
         axis too then this test cannot tell the two apart",
        vertical[1]
    );

    assert_eq!(
        reflected, 0,
        "{reflected} of {checked} prop bases are not proper rotations"
    );
}
