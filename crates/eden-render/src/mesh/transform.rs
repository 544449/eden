//! [`Transform`]: a part's model→world 3×4, as the client stores one.

/// A part's model→world transform, as the client itself stores one: **three rows of a
/// 3×4**.
///
/// `world[i] = rows[i][0]·local.x + rows[i][1]·local.y + rows[i][2]·local.z +
/// rows[i][3]`. The fourth row is implicitly `(0, 0, 0, 1)` and is never
/// stored, because no transform on this path is projective — the client's own
/// arrangement.
///
/// # This exists because the alternative is baking, and baking costs megabytes
///
/// Until this type, [`MeshDraw`](super::MeshDraw) carried no transform and `mesh.vert` said so
/// (*"the model transform is identity"*), so the only place an instance's
/// rotation, scale and position could be applied was **its own copy of the
/// vertex block**. Measured on map `291861`: 3,776 instances of 336 models
/// bake to **129.2 MB** (`eden-client`'s `the_retail_prop_bake_fits_the_default_budget`,
/// re-run at `baked_bytes = 129,207,650`). With a transform per draw the same map is
/// **337 uploads** — one per distinct model — and the instances differ by 48
/// bytes each.
///
/// # There is no `Default`, and that is deliberate
///
/// [`Transform::IDENTITY`] exists and has to be **written**. A defaulted
/// identity is a worse failure than the defaulted light rig
/// [`Scene::new`](crate::Scene::new) was hardened against: a wrong rig draws
/// the wrong *lighting*, which is visible, whereas a missing transform draws
/// **every instance of a model stacked at the origin** — which reads as *"the
/// props did not load"*, i.e. a decode failure that is not one. So this type
/// implements neither `Default` nor `From<()>`, [`MeshDraw::transform`](super::MeshDraw::transform) is a
/// required field of a struct built by literal, and
/// [`Scene::load`](crate::Scene::load) takes it by position. Every one of
/// those is a compile error at a call site that forgets.
///
/// # Non-uniform scale is permitted here and is NOT permitted by the shader
///
/// Nothing in this type refuses a shear or a non-uniform scale, and the vertex
/// stage transforms normals with the plain upper 3×3 — no inverse transpose.
/// That is sound exactly while the transform is a rotation times a **uniform**
/// scale, which is what the client requires of its own and what `eden-client`'s
/// prop bake produces (`prop.scale` is one `f32`). **If a non-uniform scale
/// ever reaches this type the justification lapses and a normal matrix has to
/// appear with it** — stated here rather than in the shader because this is
/// where such a transform would enter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    rows: [[f32; 4]; 3],
}

impl Transform {
    /// The transform that moves nothing: a part drawn in its own model space.
    ///
    /// **Correct for a subject that is authored in world space already** — the
    /// pregame character, the chapter backdrop, and every terrain patch, whose
    /// vertices leave `eden-assets` in game world coordinates. Writing it is a
    /// statement that the part needs no placing; see the type docs for why it
    /// is not a default.
    pub const IDENTITY: Self = Self {
        rows: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    };

    /// A transform from the three rows of its 3×4, in the order the type docs
    /// give.
    #[must_use]
    pub const fn from_rows(rows: [[f32; 4]; 3]) -> Self {
        Self { rows }
    }

    /// A transform from a 3×3 basis applied as **columns**, a uniform scale
    /// and a translation: `world = position + scale · (basis ᵀ · local)`.
    ///
    /// The column reading is not a preference: it is the one
    /// `eden-client`'s `bake_instance` already applies to a `PropInstance`'s
    /// stored basis, so a caller replacing a bake with a transform gets the
    /// same picture rather than a mirrored one. That reading is itself
    /// recorded as an inference there, with a data-side discriminator; this
    /// constructor exists so there is **one** place to change if it is ever
    /// settled the other way, instead of one per caller.
    #[must_use]
    pub fn from_basis_scale_translation(
        basis: [[f32; 3]; 3],
        scale: f32,
        translation: [f32; 3],
    ) -> Self {
        let [c0, c1, c2] = basis;
        let [tx, ty, tz] = translation;
        Self {
            rows: [
                [scale * c0[0], scale * c1[0], scale * c2[0], tx],
                [scale * c0[1], scale * c1[1], scale * c2[1], ty],
                [scale * c0[2], scale * c1[2], scale * c2[2], tz],
            ],
        }
    }

    /// The three rows, as [`Transform::from_rows`] took them.
    #[must_use]
    pub const fn rows(&self) -> [[f32; 4]; 3] {
        self.rows
    }

    /// Applies the whole transform to a point in model space.
    ///
    /// The renderer does not call this — the vertex stage does the same
    /// arithmetic on the GPU. It exists so a test can assert what the GPU will
    /// do to a known vertex without a device, and so a caller deriving a
    /// world-space bounding box does it with this crate's arithmetic rather
    /// than its own.
    #[must_use]
    pub fn apply(&self, point: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = point;
        let mut out = [0.0_f32; 3];
        for (slot, row) in out.iter_mut().zip(self.rows.iter()) {
            *slot = row[0].mul_add(x, row[1].mul_add(y, row[2].mul_add(z, row[3])));
        }
        out
    }

    /// Applies the upper 3×3 alone: the rotation-and-scale part, with no
    /// translation. What a **direction** — a normal — goes through.
    #[must_use]
    pub fn apply_direction(&self, direction: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = direction;
        let mut out = [0.0_f32; 3];
        for (slot, row) in out.iter_mut().zip(self.rows.iter()) {
            *slot = row[0].mul_add(x, row[1].mul_add(y, row[2] * z));
        }
        out
    }

    /// The 4×4 the shader receives, **column-major**, with the implicit
    /// `(0, 0, 0, 1)` bottom row written out.
    ///
    /// Column-major because that is what GLSL's `mat4` reads and what
    /// [`Camera::to_col_major_array`] already produces for the projection, so
    /// the two matrices in the vertex stage share one convention.
    pub(super) fn to_col_major_array(self) -> [f32; 16] {
        let [r0, r1, r2] = self.rows;
        // Written out rather than computed: element (row, column) belongs at
        // `column * 4 + row`, and an index expression there is one transposition
        // away from a matrix that still renders — as a rotated model rather than
        // as an error. The literal is checkable by eye against the row layout in
        // the type docs.
        [
            r0[0], r1[0], r2[0], 0.0, // column 0
            r0[1], r1[1], r2[1], 0.0, // column 1
            r0[2], r1[2], r2[2], 0.0, // column 2
            r0[3], r1[3], r2[3], 1.0, // column 3 — the translation
        ]
    }

    /// [`Transform::to_col_major_array`] as four columns, for the shadow
    /// caster's `[[f32; 4]; 4]`.
    pub(crate) fn to_col_major_4x4(self) -> [[f32; 4]; 4] {
        let [r0, r1, r2] = self.rows;
        [
            [r0[0], r1[0], r2[0], 0.0],
            [r0[1], r1[1], r2[1], 0.0],
            [r0[2], r1[2], r2[2], 0.0],
            [r0[3], r1[3], r2[3], 1.0],
        ]
    }
}
