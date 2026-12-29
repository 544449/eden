#![allow(
    clippy::float_cmp,
    reason = "these compare exact literals and exactly-representable sums, not accumulated values"
)]

use super::{Capture, Leg, Request, SPAWN_ARM, opening_orbit, request};
use eden_base::ground::Ground;

/// Two legs, as `eden-link`'s acceptance test publishes them. **Different in
/// both fields**, which is what makes a viewer that only ever shows the first
/// fail these tests.
fn legs() -> Vec<Leg> {
    vec![
        Leg {
            file_id: 214_476,
            spawn: (-8329.79, 14_504.88),
            agent_spawns: 80,
        },
        Leg {
            file_id: 127_484,
            spawn: (3505.00, 7245.00),
            agent_spawns: 51,
        },
    ]
}

/// Those two legs, as a capture the panel could be handed.
fn two_legs() -> Capture {
    Capture {
        legs: legs(),
        shown: None,
        pending: None,
        records: 5117,
        injected: 2600,
        dropped: (2517, 101),
    }
}

/// The archive to read, named by the environment. **No path literal**:
/// the install is at a different absolute path
/// on every machine, and a search run at the wrong prefix returns nothing,
/// which is exactly what a passing skip looks like.
const GAME_DAT_ENV: &str = "EDEN_GAME_DAT";

/// Turns the skip below into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Fails on a spawn-to-grid mapping that is right on a hand-built lattice and
/// wrong on a real map — a mirrored row axis, an origin read at the wrong
/// corner of the map rect, or a bordered grid whose vertex `(0, 0)` is not
/// where this module believes it is. **No synthetic fixture in this file can
/// catch any of those**, because each was built from the same reading it would
/// be testing; this one puts two retail spawns against their maps. A correct
/// solve would also fail if a retail spawn legitimately sat outside its map's
/// bordered heightfield; the claim tested is that the camera stands on the
/// map's own ground.
#[test]
fn the_captures_two_spawns_land_inside_their_own_maps() {
    let Some(path) = std::env::var_os(GAME_DAT_ENV) else {
        assert!(
            std::env::var_os(REQUIRE_ENV).is_none(),
            "{REQUIRE_ENV} is set and {GAME_DAT_ENV} is not: refusing to report a \
             skip as a pass"
        );
        println!("skipping: {GAME_DAT_ENV} is not set");
        return;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    let entered = runtime.enter();
    let loader = match eden_client::map_content::geometry::MapLoader::open_legacy_archive(
        std::path::Path::new(&path),
    ) {
        Ok(loader) => loader,
        Err(error) => {
            assert!(
                std::env::var_os(REQUIRE_ENV).is_none(),
                "{REQUIRE_ENV} is set and the archive would not open: {error}"
            );
            println!("skipping: the archive named by {GAME_DAT_ENV} would not open");
            return;
        }
    };

    for leg in &legs() {
        let map = loader.map(leg.file_id);
        let terrain = map
            .terrain()
            .unwrap_or_else(|| panic!("map {} decodes a heightfield", leg.file_id));
        let (low, high) = terrain.height_range();
        let at = Ground::of(terrain).position(leg.spawn);

        let Some([x, y, z]) = at else {
            panic!(
                "map {}: the capture's spawn {:?} is outside a grid of {}x{} \
                 vertices whose origin is {:?}",
                leg.file_id,
                leg.spawn,
                terrain.columns(),
                terrain.rows(),
                terrain.origin()
            );
        };
        // The `xy` is the spawn itself, and the `z` is a height the map
        // actually stores -- an interpolation reading past its row would
        // land outside the range with no other symptom.
        assert_eq!((x, y), leg.spawn, "map {}", leg.file_id);
        assert!(
            z >= low.min(high) && z <= low.max(high),
            "map {}: the spawn stands at z={z}, outside the map's stored heights \
             {low}..{high}",
            leg.file_id
        );
        println!(
            "map {}: spawn {:?} stands at z={z}, in {low}..{high}",
            leg.file_id, leg.spawn
        );
    }
    drop(entered);
}

/// Fails on a strip whose rows all carry index 0 — a viewer that draws two legs
/// and can only ever select the first, which looks entirely correct until
/// somebody clicks the second. Also a label that names the leg but not its map,
/// which is what makes the second click checkable by eye. The map file ids are
/// asserted by content and the indices by position, so a rewording passes and a
/// wrong index does not.
#[test]
fn each_row_carries_its_own_index_and_its_own_map() {
    let rows = two_legs().rows();

    assert_eq!(rows.len(), 2);
    let (first_index, first) = rows.first().expect("a first row").clone();
    let (second_index, second) = rows.get(1).expect("a second row").clone();

    assert_eq!((first_index, second_index), (0, 1));
    assert!(first.contains("214476"), "the first row is {first:?}");
    assert!(second.contains("127484"), "the second row is {second:?}");
    assert!(second.contains("3505"), "the second row is {second:?}");
}

/// Fails on a caption that reports only what was injected — which reads as
/// *"the whole capture drove this"* when half of it was dropped for having no
/// field list. The number that qualifies the picture is the one most easily
/// left out. It asserts the four numbers appear, not their wording, so a
/// rephrasing passes and a dropped number does not.
#[test]
fn the_caption_says_what_the_capture_did_not_drive() {
    let caption = two_legs().caption();

    for number in ["5117", "2600", "2517", "101"] {
        assert!(
            caption.contains(number),
            "the caption is {caption:?} and does not carry {number}"
        );
    }
}

/// Fails on a viewer that can only ever show instance 0 — the shape the
/// two-instance acceptance test exists to defeat (a `select` that ignored its
/// index, or a `take_pending` that always returned the first leg); on a click
/// acted on every frame, which reloads the map continuously and reads as a
/// hang rather than as a repeat; and on an index from a panel that disagrees
/// with the capture reaching a slice index — a panic inside a frame.
#[test]
fn a_click_asks_once_for_its_legs_map_and_spawn() {
    let mut legs = two_legs();

    legs.select(7);
    assert_eq!(legs.take_pending(), None, "no such leg");
    assert_eq!(legs.shown(), None, "no such leg");

    legs.select(1);
    assert_eq!(
        legs.take_pending(),
        Some((
            1,
            Leg {
                file_id: 127_484,
                spawn: (3505.00, 7245.00),
                agent_spawns: 51,
            }
        ))
    );
    assert_eq!(legs.shown(), Some(1));
    assert_eq!(legs.take_pending(), None, "acted on once");
}

/// Fails on `EDEN_GAME_PKT_REQUIRED` set with no capture named silently opening
/// the map browser instead — a run that replayed nothing and exited 0.
#[test]
fn a_demanded_capture_that_is_not_named_refuses_the_run() {
    let path = || Some(std::ffi::OsString::from("/somewhere/capture.pkt.txt"));
    let set = || Some(std::ffi::OsStr::new("1"));

    assert_eq!(request(None, None), Request::NotAsked);
    assert_eq!(request(None, set()), Request::Refused);
    assert_eq!(
        request(path(), None),
        Request::Replay(std::path::PathBuf::from("/somewhere/capture.pkt.txt"))
    );
    // An empty value is not a path. It is what an unset variable looks
    // like to a shell that exported it anyway.
    assert_eq!(
        request(Some(std::ffi::OsString::new()), set()),
        Request::Refused
    );
}

/// One 96-unit cell, as `map_content::geometry::COLUMN_STEP` measures it.
const CELL: f32 = 96.0;

/// A **4:1** grid, five columns by two rows, with a distinct height at
/// every vertex.
///
/// Not square, on purpose: more than half of the retail map containers are not
/// square, and a hand-written fixture is square unless somebody makes it not
/// be, so a transposed index is invisible to the convenient shape. Heights are
/// `10 · row + column`, so a transposition, an off-by-one row and a mirrored
/// row all land on a different number.
fn grid() -> ([f32; 3], Vec<f32>, u32, u32) {
    let origin = [1000.0, 2000.0, 30.0];
    let mut heights = Vec::new();
    for row in 0_i16..2 {
        for column in 0_i16..5 {
            heights.push(f32::from(row).mul_add(10.0, f32::from(column)));
        }
    }
    (origin, heights, 5, 2)
}

fn ground(origin: [f32; 3], heights: &[f32], columns: u32, rows: u32) -> Ground<'_> {
    Ground {
        origin,
        column_step: [CELL, 0.0, 0.0],
        // `-y`: rows grow south. The sign under test.
        row_step: [0.0, -CELL, 0.0],
        height_step: [0.0, 0.0, 1.0],
        heights,
        columns,
        rows,
    }
}

/// Fails on a grid index computed as `row * rows + column`, or a height read
/// from the wrong vertex — both compile and both put the camera on plausible
/// ground.
#[test]
fn a_spawn_on_a_grid_vertex_stands_on_that_vertexs_height() {
    let (origin, heights, columns, rows) = grid();
    let ground = ground(origin, &heights, columns, rows);

    // Column 3, row 1: x = 1000 + 3·96, y = 2000 − 1·96, height 13.
    let at = ground.position((1000.0 + 3.0 * CELL, 2000.0 - CELL));

    assert_eq!(at, Some([1000.0 + 3.0 * CELL, 2000.0 - CELL, 30.0 + 13.0]));
}

/// Fails on a `row_step` sign lost to a division — the north-to-south mirror, a
/// defect a picture does not show.
#[test]
fn a_spawn_south_of_the_origin_reads_the_southern_row() {
    let (origin, heights, columns, rows) = grid();
    let ground = ground(origin, &heights, columns, rows);
    let x = 1000.0 + 2.0 * CELL;

    let height = |at| ground.position(at).map(|[_, _, z]| z);
    let north = height((x, 2000.0));
    let south = height((x, 2000.0 - CELL));

    // Row 0 is the origin's own row and holds 2; row 1, one cell SOUTH,
    // holds 12. A mirrored read returns them the other way round.
    assert_eq!((north, south), (Some(30.0 + 2.0), Some(30.0 + 12.0)));
}

/// Fails on a spawn snapped to the nearest vertex, which would put the camera
/// somewhere the capture did not say.
#[test]
fn a_spawn_between_vertices_keeps_its_own_position_and_interpolates_the_ground() {
    let (origin, heights, columns, rows) = grid();
    let ground = ground(origin, &heights, columns, rows);
    let x = 1000.0 + 0.5 * CELL;
    let y = 2000.0 - 0.5 * CELL;

    let at = ground.position((x, y));

    // The centre of cell (0,0): heights 0, 1, 10, 11 average to 5.5.
    assert_eq!(at, Some([x, y, 30.0 + 5.5]));
}

/// Fails on a camera placed on a height read past the end of the grid, or out
/// of a negative index that wrapped, and on a `NaN` spawn — the shape a
/// mis-read `405` payload takes — reaching `Orbit::new` as a focus.
#[test]
fn a_spawn_off_the_grid_or_not_a_number_has_no_ground() {
    let (origin, heights, columns, rows) = grid();
    let ground = ground(origin, &heights, columns, rows);

    for at in [
        // West of column 0, east of column 4, north of row 0, south of row 1.
        (1000.0 - CELL, 2000.0),
        (1000.0 + 5.0 * CELL, 2000.0),
        (1000.0, 2000.0 + CELL),
        (1000.0, 2000.0 - 2.0 * CELL),
        (f32::NAN, 2000.0),
        (1000.0, f32::INFINITY),
    ] {
        assert_eq!(ground.position(at), None, "{at:?}");
    }
}

/// Fails on a camera far from the map, and the two sign traps in the repair,
/// all three of which draw a plausible picture.
///
/// A no-spawn arm that frames the whole box puts the eye of order `1e5`
/// out on a retail map and scales every other control to it. Of the two
/// ways to place the focus in `z`, the box's **midpoint** is the natural
/// reading and opens the eye inside the terrain on any map whose centre
/// stands above its mean, and **`max.z`** opens it under the map entirely
/// — the game's world up is `−Z`, so the larger `z` is the *lower* ground.
///
/// The box is map `214476`'s real scene bounds.
#[test]
fn a_map_with_no_spawn_opens_a_standing_arm_above_its_highest_point() {
    // Asymmetric in every axis, deliberately: a midpoint/`min` confusion
    // in `z` cancels exactly on a box centred at zero.
    let bounds = (
        [-18_432.0, -21_504.0, -4488.762],
        [21_504.0, 22_320.855, 5002.0],
    );
    let orbit = opening_orbit(bounds, None).expect("a no-spawn orbit");

    let [fx, fy, fz] = orbit.focus();
    assert!((fx - 1536.0).abs() < 1e-2, "focus x is {fx}");
    assert!((fy - 408.4275).abs() < 1e-2, "focus y is {fy}");
    // The TOP of the box, copied verbatim -- not its midpoint, which is
    // +256.6 and some 4,700 units lower.
    assert_eq!(fz, -4488.762);

    // A standing arm, not a framing of a 39,936 x 43,825 unit map.
    assert_eq!(orbit.distance(), SPAWN_ARM);

    // And the eye clears the highest point in the scene: up is -Z, so
    // "above" is a SMALLER z than the focus's.
    let [_, _, eye_z] = orbit.eye();
    assert!(
        eye_z < fz,
        "the eye is at z={eye_z}, at or below the map's highest point z={fz}"
    );
}

/// Fails on the spawn arriving and being ignored — a viewer that frames the
/// whole map and looks, at a glance, like it did something with the capture —
/// and on the camera placed **under** the ground, which is what a lost sign on
/// the game's `−Z` up produces, and which draws a plausible picture of the
/// underside of a heightfield.
#[test]
fn a_map_with_a_spawn_opens_at_the_spawn_above_its_ground() {
    let bounds = ([-10_000.0, -10_000.0, -500.0], [10_000.0, 10_000.0, 500.0]);
    let spawn = [-8329.79, 14_504.88, 42.0];

    let at_spawn = opening_orbit(bounds, Some(spawn)).expect("a spawn orbit");
    let framed = opening_orbit(bounds, None).expect("a framing orbit");

    assert_eq!(at_spawn.focus(), spawn);
    assert_eq!(at_spawn.distance(), SPAWN_ARM);
    assert_ne!(framed.focus(), spawn);

    let [_, _, eye_z] = at_spawn.eye();
    let [_, _, spawn_z] = spawn;
    assert!(
        eye_z < spawn_z,
        "the eye is at z={eye_z}, which is below a spawn at z={spawn_z}"
    );
}
