//! The overlay's mesh, outline and bins, and the retail build of every map.
#![allow(
    clippy::float_cmp,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::assert_is_empty,
    reason = "exact fixture coordinates; survey counts"
)]

use eden_assets::map::path::Trapezoid;

use super::{BIN_SIZE, HeightSource, PathingOverlay, TrapRange, assemble, plane_mesh};

const NONE: u32 = Trapezoid::NO_NEIGHBOUR;

/// A trapezoid with `[above0, above1, below0, below1]` links.
fn trap(top: [f32; 3], bottom: [f32; 3], neighbours: [u32; 4]) -> Trapezoid {
    Trapezoid {
        neighbours,
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: top[0],
        x_top_right: top[1],
        y_top: top[2],
        x_bottom_left: bottom[0],
        x_bottom_right: bottom[1],
        y_bottom: bottom[2],
    }
}

fn flat(trapezoids: &[Trapezoid]) -> (super::PlaneMesh, usize) {
    plane_mesh(0, None, trapezoids, HeightSource::Flat(7.0), &|_, _| 7.0)
}

/// Catches a zero-height trapezoid meshed (GWToolbox's every-trapezoid loop),
/// one triangle or three per trapezoid, a split other than GWToolbox's `TL, TR,
/// BL / BL, TR, BR`.
#[test]
fn two_triangles_per_trapezoid_and_zero_height_skipped() {
    let trapezoids = [
        trap([0.0, 100.0, 100.0], [0.0, 100.0, 0.0], [NONE; 4]),
        trap([0.0, 100.0, 50.0], [10.0, 90.0, 50.0], [NONE; 4]),
        trap([200.0, 300.0, 100.0], [180.0, 320.0, 0.0], [NONE; 4]),
    ];
    let (mesh, skipped) = flat(&trapezoids);
    assert_eq!(skipped, 1);
    assert_eq!(mesh.trapezoids(), 2);
    assert_eq!(mesh.indices.len() / 3, 2 * mesh.trapezoids());
    assert_eq!(mesh.vertices.len(), 8);
    assert_eq!(&mesh.indices[..6], &[0, 1, 2, 2, 1, 3]);
    assert_eq!(&mesh.indices[6..], &[4, 5, 6, 6, 5, 7]);
    assert_eq!(
        mesh.vertices[5],
        [300.0, 100.0, 7.0],
        "the second's top-right"
    );
    assert_eq!(
        mesh.vertices[6],
        [180.0, 0.0, 7.0],
        "the second's bottom-left"
    );
    assert!((mesh.mean_height - 7.0).abs() < 1e-6);
    let overlay = assemble(1, vec![mesh]);
    assert_eq!(overlay.stats.triangles, 4);
    assert_eq!(overlay.stats.trapezoids, 2);
}

/// Catches every seam drawn (GWToolbox's wireframe), the shared edge kept, a
/// partly covered edge dropped whole or kept whole.
#[test]
fn the_outline_is_the_border_not_the_seams() {
    let lone = [trap([0.0, 100.0, 100.0], [0.0, 100.0, 0.0], [NONE; 4])];
    let (mesh, _) = flat(&lone);
    assert_eq!(mesh.outline.len(), 4, "a lone trapezoid: four edges");

    // 0 below 1, sharing y = 100 over 0..100, linked both ways.
    let pair = [
        trap(
            [0.0, 100.0, 100.0],
            [0.0, 100.0, 0.0],
            [1, NONE, NONE, NONE],
        ),
        trap(
            [0.0, 100.0, 200.0],
            [0.0, 100.0, 100.0],
            [NONE, NONE, 0, NONE],
        ),
    ];
    let (mesh, _) = flat(&pair);
    assert_eq!(mesh.outline.len(), 6, "two neighbours: three each");
    assert!(
        mesh.outline
            .iter()
            .all(|[a, b]| !(a[1] == 100.0 && b[1] == 100.0)),
        "the shared edge is not outline: {:?}",
        mesh.outline
    );
    assert_eq!(mesh.outline_start, vec![0, 3, 6]);

    // A wide top under a narrow neighbour: the two uncovered ends remain.
    let partial = [
        trap(
            [0.0, 300.0, 100.0],
            [0.0, 300.0, 0.0],
            [1, NONE, NONE, NONE],
        ),
        trap(
            [100.0, 200.0, 200.0],
            [100.0, 200.0, 100.0],
            [NONE, NONE, 0, NONE],
        ),
    ];
    let (mesh, _) = flat(&partial);
    let top: Vec<[f32; 2]> = mesh
        .outline_of(TrapRange {
            plane: 0,
            first: 0,
            count: 1,
        })
        .iter()
        .filter(|[a, b]| a[1] == 100.0 && b[1] == 100.0)
        .map(|[a, b]| [a[0], b[0]])
        .collect();
    assert_eq!(top, vec![[0.0, 100.0], [200.0, 300.0]]);
}

/// Catches a trapezoid over several bins listed once per bin in the answer, a
/// far area answering trapezoids, the bins not covering the bounds.
#[test]
fn the_bins_answer_each_trapezoid_once() {
    let wide = 3.0 * BIN_SIZE;
    let trapezoids = [
        trap([0.0, wide, 100.0], [0.0, wide, 0.0], [NONE; 4]),
        trap(
            [wide - 10.0, wide, 400.0],
            [wide - 10.0, wide, 300.0],
            [NONE; 4],
        ),
    ];
    let (mesh, _) = flat(&trapezoids);
    let overlay = assemble(1, vec![mesh]);
    assert_eq!((overlay.columns, overlay.rows), (4, 1));
    let all = overlay.ranges_in([-1.0e6, -1.0e6, 1.0e6, 1.0e6]);
    assert_eq!(
        all,
        vec![TrapRange {
            plane: 0,
            first: 0,
            count: 2
        }]
    );
    let left = overlay.ranges_in([0.0, 0.0, 10.0, 10.0]);
    assert_eq!(
        left,
        vec![TrapRange {
            plane: 0,
            first: 0,
            count: 1
        }]
    );
    assert_eq!(overlay.planes[0].indices_of(left[0]), &[0, 1, 2, 2, 1, 3]);
    assert!(overlay.ranges_in([f32::NAN, 0.0, 1.0, 1.0]).is_empty());
    let empty = assemble(1, Vec::new());
    assert!(empty.ranges_in([0.0, 0.0, 1.0, 1.0]).is_empty());
}

/// A ground cell's texel is the ramp's grey at the terrain's height at the
/// cell's centre; dark low, light high (the game's up is `-z`); a contour texel
/// is darker. Catches the ramp reversed, the cell sampled at its corner, rows
/// flipped.
#[test]
fn a_cells_ramp_texel_is_the_ramp_of_its_height() {
    use super::ramp::{
        CONTOUR_DARKEN, GroundHeights, HeightRange, RAMP_CELL, RAMP_DARK, RAMP_LIGHT,
    };
    // z = x: east is lower (larger z).
    let g = GroundHeights::sample([0.0, 0.0, 4.0 * RAMP_CELL, 2.0 * RAMP_CELL], &|x, _| x);
    assert_eq!((g.columns, g.rows), (4, 2));
    let range = HeightRange::of(g.heights.iter().copied());
    assert_eq!(range.low_z, 3.5 * RAMP_CELL);
    assert_eq!(range.high_z, 0.5 * RAMP_CELL);
    let (size, rgba) = g.image(range, None);
    assert_eq!(size, [4, 2]);
    for row in 0..2 {
        for column in 0..4 {
            let at = (row * 4 + column) * 4;
            let z = (column as f32 + 0.5) * RAMP_CELL;
            assert_eq!(rgba[at], range.grey(z), "cell {column},{row}");
            assert_eq!(rgba[at + 3], 0xff);
        }
    }
    assert_eq!(
        rgba[0], RAMP_LIGHT,
        "the highest cell (smallest z) is light"
    );
    assert_eq!(rgba[12], RAMP_DARK, "the lowest is dark");
    assert_eq!(g.uv([2.0 * RAMP_CELL, RAMP_CELL]), [0.5, 0.5]);
    // Steep: every step of 96 crosses a 200-unit contour now and then.
    let steep = GroundHeights::sample([0.0, 0.0, 8.0 * RAMP_CELL, RAMP_CELL], &|x, _| x);
    let range = HeightRange::of(steep.heights.iter().copied());
    let (_, plain) = steep.image(range, None);
    let (_, lined) = steep.image(range, Some(super::ramp::CONTOUR_STEP));
    let (_, sparse) = steep.image(range, Some(10_000.0));
    assert_eq!(sparse, plain, "no 10000-unit line on a 768-unit slope");
    let darker = (0..8).filter(|c| lined[c * 4] != plain[c * 4]).count();
    assert!((0..8).all(|c| lined[c * 4] == plain[c * 4]
        || lined[c * 4] == plain[c * 4].saturating_sub(CONTOUR_DARKEN)));
    assert!(darker > 0 && darker < 8, "{darker} contour texels");
}

/// The last column has no right neighbour: its contour test does not read the
/// next row's first cell. Heights `z = x` over 2 x 2 cells and a contour every
/// cell: cell `(1, 0)` is not darkened against cell `(0, 1)`.
#[test]
fn the_last_column_has_no_right_neighbour() {
    use super::ramp::{GroundHeights, HeightRange, RAMP_CELL};
    let g = GroundHeights::sample([0.0, 0.0, 2.0 * RAMP_CELL, 2.0 * RAMP_CELL], &|x, _| x);
    let range = HeightRange::of(g.heights.iter().copied());
    let (_, plain) = g.image(range, None);
    let (_, lined) = g.image(range, Some(RAMP_CELL));
    assert_ne!(lined[0], plain[0], "cell (0, 0) meets a line on its right");
    assert_eq!(lined[4], plain[4], "cell (1, 0): nothing to its right");
}

/// An upper plane's corner sits on its bound geoset (`height_on` under it),
/// flat at the prop's height without one, on the terrain with no binding.
/// Catches the terrain used for a bound plane, the corner's height taken at the
/// prop's position.
#[test]
fn an_upper_vertex_sits_on_its_geoset() {
    use super::lifted_mesh;
    use crate::props::physics::height_on;
    // A slope z = -y / 10 over [0, 1000]^2.
    let floor = vec![
        [[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, -100.0]],
        [
            [1000.0, 0.0, 0.0],
            [1000.0, 1000.0, -100.0],
            [0.0, 1000.0, -100.0],
        ],
    ];
    let deck = [trap(
        [100.0, 900.0, 800.0],
        [100.0, 900.0, 200.0],
        [NONE; 4],
    )];
    let terrain = |_: f32, _: f32| 50.0;
    let (mesh, _) = lifted_mesh(3, None, &deck, Some((floor.clone(), 7.0)), &terrain);
    assert_eq!(mesh.height, HeightSource::Geoset);
    for v in &mesh.vertices {
        let want = height_on(&floor, v[0], v[1]).expect("on the slope");
        assert!((v[2] - want).abs() < 1e-3, "{v:?} vs {want}");
    }
    assert!((mesh.vertices[0][2] + 80.0).abs() < 1e-3, "y 800 is 80 up");
    let (flat, _) = lifted_mesh(3, None, &deck, Some((Vec::new(), 7.0)), &terrain);
    assert_eq!(flat.height, HeightSource::Flat(7.0));
    assert!(flat.vertices.iter().all(|v| v[2] == 7.0));
    let (ground, _) = lifted_mesh(0, None, &deck, None, &terrain);
    assert!(ground.vertices.iter().all(|v| v[2] == 50.0));
}

/// The ground draws first, then the upper planes from the lowest (the largest
/// mean `z`); the gradient off is GWToolbox's flat grey on every vertex; on, an
/// upper vertex is its height's grey; a dimmed closed plane is faint. Catches
/// ascending `z` (highest first), the ground moved among them, the flat colour
/// changed.
#[test]
fn planes_draw_by_ascending_height() {
    use super::draw::{BLOCKED_ALPHA, ConvexClip, DrawStyle, FILL_COLOUR, draw, draw_order, rgba};
    let square = [trap([0.0, 100.0, 100.0], [0.0, 100.0, 0.0], [NONE; 4])];
    let at = |plane: u32, z: f32| {
        plane_mesh(plane, None, &square, HeightSource::Flat(z), &move |_, _| z).0
    };
    // Plane 1 high (z -300), plane 2 low (z -50), the ground at 0.
    let overlay = assemble(1, vec![at(0, 0.0), at(1, -300.0), at(2, -50.0)]);
    assert_eq!(draw_order(&overlay), vec![0, 2, 1]);
    let all = [-1.0e4, -1.0e4, 1.0e4, 1.0e4];
    let clip = ConvexClip::rect(all);
    let flat = draw(
        &overlay,
        all,
        &|p| p,
        &clip,
        [0.0, 0.0],
        DrawStyle::default(),
    );
    assert_eq!(flat.fill.len(), 18);
    assert_eq!(flat.ground_len, 6);
    assert!(flat.fill_rgba.iter().all(|&c| c == rgba(FILL_COLOUR)));
    let closed = std::collections::BTreeSet::from([1]);
    let style = DrawStyle {
        gradient: true,
        blocked: Some(&closed),
        ..DrawStyle::default()
    };
    let shaded = draw(&overlay, all, &|p| p, &clip, [0.0, 0.0], style);
    let grey = |z: f32| overlay.range.grey(z);
    let low = grey(-50.0);
    assert_eq!(shaded.fill_rgba[6], [low, low, low, 0xff]);
    assert_eq!(shaded.fill_rgba[12][0], grey(-300.0));
    assert_eq!(shaded.fill_rgba[12][3], BLOCKED_ALPHA);
    assert!(grey(-300.0) > grey(-50.0), "higher is lighter");
}

/// Every retail map's overlay builds; prints the largest's counts and build
/// time. `EDEN_REQUIRE_GAME_DAT=1` makes a skip a failure.
#[test]
#[ignore = "requires the real Gw.dat; walks every map"]
fn every_retail_map_builds_its_pathing_overlay() {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use eden_container::legacy::LegacyArchive;

    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let path = std::path::Path::new(&dat);
    let mut archive = LegacyArchive::open_path(path).expect("the archive opens");
    let mut seen = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let maps: Vec<u32> = ids
        .into_iter()
        .filter(|&id| {
            archive
                .read_plain(id)
                .is_ok_and(|b| b.get(..4) == Some(&b"ffna"[..]) && b.get(4) == Some(&3))
        })
        .collect();
    let source = eden_store::LegacyArchiveSource::open(path).expect("the source opens");

    let next = AtomicUsize::new(0);
    let built: Mutex<Vec<(u32, Result<super::OverlayStats, &'static str>)>> =
        Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(&map) = maps.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let got = PathingOverlay::load(&source, map).map(|o| o.stats);
                    built.lock().expect("not poisoned").push((map, got));
                }
            });
        }
    });
    let built = built.into_inner().expect("not poisoned");
    let failed: Vec<_> = built.iter().filter(|(_, r)| r.is_err()).collect();
    let largest = built
        .iter()
        .filter_map(|(map, r)| Some((*map, r.as_ref().ok()?)))
        .max_by_key(|(_, s)| s.trapezoids)
        .expect("some map built");
    let total: usize = built
        .iter()
        .filter_map(|(_, r)| r.as_ref().ok())
        .map(|s| s.trapezoids)
        .sum();
    // The largest again, alone, for an uncontended build time.
    let alone = PathingOverlay::load(&source, largest.0).expect("builds again");
    println!(
        "maps {}, built {}, failed {} {failed:?}; trapezoids {total}",
        maps.len(),
        built.len() - failed.len(),
        failed.len()
    );
    println!("largest map {}: {}", largest.0, alone.stats.line());
    assert!(maps.len() >= 300, "{} map containers", maps.len());
    assert!(failed.is_empty(), "maps that did not build: {failed:?}");
}
