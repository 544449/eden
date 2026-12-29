//! The ray tracer's ray mode (`Init(p, d, clip)`): the
//! cells a ray visits within the clip rectangle.

use super::RayTracer;

/// A 4 × 4 grid of 100-unit cells over (0, 0)–(400, 400); row 0 is the top.
const RECT: [f32; 4] = [0.0, 0.0, 400.0, 400.0];
const DIMS: [u32; 2] = [4, 4];
/// The whole plane: no clipping beyond the grid.
const EVERYWHERE: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];

/// Every cell the ray from `p` along `d` visits inside `clip`.
fn visited(p: [f32; 2], d: [f32; 2], clip: [f32; 4]) -> Vec<[u32; 2]> {
    let mut tracer = RayTracer::new(RECT, DIMS);
    let mut cells = Vec::new();
    if tracer.init_ray(p, d, clip) {
        cells.push(tracer.cell());
        while tracer.advance() {
            cells.push(tracer.cell());
        }
    }
    cells
}

/// Unclipped, a ray east along the top row visits it to the grid's edge,
/// and the direction's length does not change the cells.
#[test]
fn a_ray_crosses_the_grid_to_its_edge() {
    let row = vec![[0, 0], [1, 0], [2, 0], [3, 0]];
    assert_eq!(visited([50.0, 350.0], [1.0, 0.0], EVERYWHERE), row);
    assert_eq!(visited([50.0, 350.0], [2.0, 0.0], EVERYWHERE), row);
    // Down: rows count from the top.
    assert_eq!(
        visited([50.0, 350.0], [0.0, -1.0], EVERYWHERE),
        vec![[0, 0], [0, 1], [0, 2], [0, 3]]
    );
}

/// The clip's high ends are ceilings: `x1 = 250` keeps column 2 (2.5 → 3);
/// its low ends floors: `x0 = 150` starts at column 1, so a ray starting in
/// column 0 is refused at once.
///
/// Fails when the range is ignored and the grid's `dims` are checked (column 3
/// visited), or the ceiling is a floor (column 2 lost).
#[test]
fn the_clip_rectangle_limits_the_cells() {
    assert_eq!(
        visited([50.0, 350.0], [1.0, 0.0], [0.0, 0.0, 250.0, 400.0]),
        vec![[0, 0], [1, 0], [2, 0]]
    );
    assert_eq!(
        visited([50.0, 350.0], [1.0, 0.0], [150.0, 0.0, 400.0, 400.0]),
        <[[u32; 2]; 0]>::default()
    );
    // Rows: `y0 = 150` is row ceil(2.5) = 3 exclusive.
    assert_eq!(
        visited([50.0, 350.0], [0.0, -1.0], [0.0, 150.0, 400.0, 400.0]),
        vec![[0, 0], [0, 1], [0, 2]]
    );
}

/// A NaN clip side keeps the grid's (ordered compares).
#[test]
fn a_nan_clip_side_keeps_the_grid() {
    let nan = f32::NAN;
    assert_eq!(
        visited([50.0, 350.0], [1.0, 0.0], [nan, nan, nan, nan]).len(),
        4
    );
}

/// Starting outside the grid, the ray enters it at its edge.
#[test]
fn a_ray_from_outside_enters_the_grid() {
    assert_eq!(
        visited([-50.0, 350.0], [1.0, 0.0], EVERYWHERE),
        vec![[0, 0], [1, 0], [2, 0], [3, 0]]
    );
    assert_eq!(
        visited([-50.0, 350.0], [-1.0, 0.0], EVERYWHERE),
        <[[u32; 2]; 0]>::default()
    );
}
