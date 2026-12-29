//! The map position every query takes and answers.

/// A position on the map, `{x, y, plane}`.
///
/// **The simulation is 2D**: height is not
/// part of an agent's state, and the view lifts the point onto the ground when
/// it draws. `plane` is the path layer (0 = the terrain), which the altitude
/// query uses to pick a prop surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    /// Game-plane x, world units.
    pub x: f32,
    /// Game-plane y, world units.
    pub y: f32,
    /// Path layer; 0 is the terrain.
    pub plane: u32,
}

impl MapPoint {
    /// A point on layer `plane`.
    #[must_use]
    pub const fn new(x: f32, y: f32, plane: u32) -> Self {
        Self { x, y, plane }
    }

    /// Both coordinates finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// `(+inf, +inf)`: the client's "no point".
    #[must_use]
    pub fn is_unset(self) -> bool {
        self.x == f32::INFINITY && self.y == f32::INFINITY
    }
}
