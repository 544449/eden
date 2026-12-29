//! A map's ground height under a point.

/// A map's heightfield, in the terms `position` needs to invert.
///
/// Borrowed rather than owned: a retail grid runs to a million vertices and
/// this is read once per map load.
pub struct Ground<'a> {
    /// World position of grid vertex `(0, 0)`.
    pub origin: [f32; 3],
    /// World displacement per grid column.
    pub column_step: [f32; 3],
    /// World displacement per grid row. **Negative `y` on every retail map**
    /// — rows grow south — which is the sign this module must not lose.
    pub row_step: [f32; 3],
    /// World displacement per unit of stored height.
    pub height_step: [f32; 3],
    /// The bordered grid's heights, row-major.
    pub heights: &'a [f32],
    /// Vertex columns.
    pub columns: u32,
    /// Vertex rows.
    pub rows: u32,
}

impl<'a> Ground<'a> {
    /// The heightfield of a decoded map.
    pub fn of(terrain: &'a eden_client::map_content::geometry::MapTerrain) -> Self {
        Self {
            origin: terrain.origin(),
            column_step: terrain.column_step(),
            row_step: terrain.row_step(),
            height_step: terrain.height_step(),
            heights: terrain.heights(),
            columns: terrain.columns(),
            rows: terrain.rows(),
        }
    }

    /// The world position of a spawn's `(x, y)`, standing on the ground.
    ///
    /// The grid is a lattice `origin + c·column_step + r·row_step`, so finding
    /// the cell a world `(x, y)` falls in is a 2×2 solve rather than a
    /// division — **and it must be, because `row_step` is `−y`**. Dividing
    /// `y − origin.y` by a positive cell size mirrors every map north-to-south,
    /// a failure that does not look like one in a picture.
    ///
    /// Returns `None` for a spawn outside the grid, a degenerate placement, or
    /// a heightfield that does not cover the cell — a camera is not placed on a
    /// height that was guessed.
    pub fn position(&self, spawn: (f32, f32)) -> Option<[f32; 3]> {
        let (x, y) = spawn;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let [csx, csy, _] = self.column_step;
        let [rsx, rsy, _] = self.row_step;
        // The lattice's determinant. Zero for a placement whose two steps are
        // parallel, which `GridPlacement::new` already refuses -- checked again
        // here because this type is built from a terrain, not from a placement.
        let det = csx.mul_add(rsy, -(rsx * csy));
        if !det.is_finite() || det == 0.0 {
            return None;
        }
        let dx = x - self.origin.first().copied().unwrap_or(0.0);
        let dy = y - self.origin.get(1).copied().unwrap_or(0.0);
        let column = dx.mul_add(rsy, -(rsx * dy)) / det;
        let row = csx.mul_add(dy, -(dx * csy)) / det;

        let height = self.height_at(column, row)?;
        let mut out = [0.0_f32; 3];
        // **The `x` and `y` are the caller's own, put back afterwards.**
        // Analytically the lattice sum below reproduces them exactly; in `f32`
        // it does not -- a divide and a multiply round, and map 127484's
        // recorded spawn came back as 3505.0005 rather than 3505.0. That is
        // half a millimetre and invisible on screen, but it makes the camera's
        // position *derived* when the whole claim of this viewer is that it is
        // **recorded**. Only the height is derived, and only the height should
        // be.
        for axis in 0..3 {
            let origin = self.origin.get(axis).copied().unwrap_or(0.0);
            let cs = self.column_step.get(axis).copied().unwrap_or(0.0);
            let rs = self.row_step.get(axis).copied().unwrap_or(0.0);
            let hs = self.height_step.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(axis) {
                *slot = height.mul_add(hs, row.mul_add(rs, column.mul_add(cs, origin)));
            }
        }
        if let Some(slot) = out.first_mut() {
            *slot = x;
        }
        if let Some(slot) = out.get_mut(1) {
            *slot = y;
        }
        out.iter().all(|value| value.is_finite()).then_some(out)
    }

    /// The stored height at a fractional grid position, bilinearly.
    ///
    /// `None` outside the lattice, for a grid with no vertices, or where any
    /// of the four corners is not finite — a map whose heights did not decode
    /// gets no camera rather than a camera at `NaN`.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the index is bounded to 0..=columns-1 and 0..=rows-1 before the cast, and a grid dimension is at most GridDim::MAX + 1 = 32,769 -- every integer below 2^24 is exact in f32, so both directions are exact"
    )]
    fn height_at(&self, column: f32, row: f32) -> Option<f32> {
        let last_column = f32::from(u16::try_from(self.columns.checked_sub(1)?).ok()?);
        let last_row = f32::from(u16::try_from(self.rows.checked_sub(1)?).ok()?);
        if !(0.0..=last_column).contains(&column) || !(0.0..=last_row).contains(&row) {
            return None;
        }
        // `floor` then clamp: a spawn exactly on the last vertex has to read
        // the cell *behind* it, at a fraction of zero, rather than index one
        // past the end.
        let c0 = (column.floor() as u32).min(self.columns.saturating_sub(1));
        let r0 = (row.floor() as u32).min(self.rows.saturating_sub(1));
        let c1 = c0.saturating_add(1).min(self.columns.saturating_sub(1));
        let r1 = r0.saturating_add(1).min(self.rows.saturating_sub(1));
        let fx = column - c0 as f32;
        let fy = row - r0 as f32;

        let corner = |c: u32, r: u32| -> Option<f32> {
            let index = (r as usize)
                .checked_mul(self.columns as usize)?
                .checked_add(c as usize)?;
            self.heights.get(index).copied().filter(|h| h.is_finite())
        };
        let h00 = corner(c0, r0)?;
        let h10 = corner(c1, r0)?;
        let h01 = corner(c0, r1)?;
        let h11 = corner(c1, r1)?;

        let north = h00 + fx * (h10 - h00);
        let south = h01 + fx * (h11 - h01);
        Some(north + fy * (south - north))
    }
}
