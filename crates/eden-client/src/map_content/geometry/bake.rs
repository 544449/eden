//! One instance's copy of a model's geoset: baked into world space, or kept
//! unbaked as a posed model's template.

use super::{
    GeometryPart, MapProps, PartGlow, PartOrigin, PropInstance, PropPart, RestBound, alpha_test_of,
    prop_draw_state_of,
};

/// The model-to-world rotation an instance's stored basis describes, as its
/// three **columns**.
///
/// `world = position + scale * (col0 * v.x + col1 * v.y + col2 * v.z)`.
///
/// # The axes
///
/// **File `A` — the vector at `+0x0E` — is the instance's UP. File `B` at
/// `+0x1A` is its FORWARD, horizontal for a yaw-only prop** (the floats at
/// `+0x1A`/`+0x1E` are the yaw's sine and cosine pair).
/// The rest basis is `A = (0,0,-1)` and `B = (0,1,0)`, the model's `+y`, so
/// the unrotated prop is the identity:
///
/// ```text
/// columns (c, B, -A), c = A x B -> [(1,0,0), (0,1,0), (0,0,1)] = I, det +1
/// ```
///
/// The columns equal `(c, B, -A)` for a yaw-only prop and differ for a tilted
/// one, which `(c, B, -A)` would lean the wrong way. So the matrix comes from
/// [`eden_compat::pick::geoset::prop_world`], which the pick path already uses,
/// with position, forward = file `B` and up = file `A`.
///
/// # The checks
///
/// `every_retail_prop_stands_up` asserts that the baked up axis concentrates
/// near world up across all retail props, and that `B` through the same
/// statistic does not. `which_column_the_horizontal_basis_vector_belongs_in`
/// compares the two quarter turns against the file's footprint polygons; a
/// principal axis is undirected, so it cannot tell a half turn.
/// `the_prop_basis_convention_fits_the_stored_footprint` is a report.
pub(crate) fn prop_rotation(prop: &PropInstance) -> [[f32; 3]; 3] {
    let [up, forward] = prop.basis;
    let rows = eden_compat::pick::geoset::prop_world([0.0; 3], forward, up, 1.0);
    let column = |j: usize| rows.map(|row| row.get(j).copied().unwrap_or(0.0));
    [column(0), column(1), column(2)]
}

/// One model geoset as a part no instance has placed: the model's bytes, box
/// and material. A posed model's template is exactly this.
fn unplaced(source: &GeometryPart) -> PropPart {
    PropPart {
        desc: source.desc,
        vertices: source.vertices.clone(),
        indices: source.indices.clone(),
        min: source.min,
        max: source.max,
        // Carried, not recomputed: the texture a geoset samples is a property
        // of the MODEL's material, and placing a copy of that model somewhere
        // else does not change it.
        base_texture: source.base_texture,
        // The same rule one field down: `texOps[0]` is the model's, so the
        // bake carries the test rather than deriving one per placement.
        alpha_test: alpha_test_of(source.blend),
        op_unread: source.blend.op.is_none(),
        state: prop_draw_state_of(source.blend),
        stages: source.stages.clone(),
        // A template draws every instance of its model: no one instance's
        // lightmap is its to take (the model's own bake stays).
        lightmap: None,
        // Its instances' origins are the props clock's.
        lods: source.lods.map(|windows| (windows, None)),
        glow: PartGlow::of(source),
        bound: None,
    }
}

/// Copies one decoded geoset and rewrites its vertex block into world space
/// under `prop`.
///
/// Positions go through the full transform; **normals through the rotation
/// only** — the scale is uniform, so it changes a normal's length and not its
/// direction, and re-normalising would be arithmetic with no observable
/// consequence.
///
/// The bounding box is computed from the vertices this function **wrote**,
/// never from the source box rotated: rotating a box and taking the extent of
/// the result inflates it, and an inflated box is a wrong camera.
pub(super) fn bake_instance(source: &GeometryPart, prop: &PropInstance) -> PropPart {
    let mut part = PropPart {
        lods: source.lods.map(|windows| (windows, Some(prop.position))),
        glow: PartGlow::of(source)
            .map(|glow| glow.placed(&crate::props::animation::instance_root(prop))),
        ..unplaced(source)
    };
    if part.state.back_to_front() {
        part.bound = RestBound::of_block(source.desc, &source.vertices)
            .posed(&[crate::props::animation::instance_root(prop).rows]);
    }
    let rotation = prop_rotation(prop);
    let apply = |v: [f32; 3]| -> [f32; 3] {
        [
            rotation[0][0] * v[0] + rotation[1][0] * v[1] + rotation[2][0] * v[2],
            rotation[0][1] * v[0] + rotation[1][1] * v[1] + rotation[2][1] * v[2],
            rotation[0][2] * v[0] + rotation[1][2] * v[1] + rotation[2][2] * v[2],
        ]
    };

    let stride = usize::from(part.desc.stride.get());
    let position_at = usize::from(part.desc.position_offset);
    let normal_at = part.desc.normal_offset.map(|o| usize::from(o.get()));
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    let mut base = 0_usize;
    while let Some(vertex) = part.vertices.get_mut(base..base.saturating_add(stride)) {
        if let Some(slot) = vertex.get_mut(position_at..position_at.saturating_add(12)) {
            let local = read_vec3(slot);
            let rotated = apply(local);
            let world = [
                prop.position[0] + prop.scale * rotated[0],
                prop.position[1] + prop.scale * rotated[1],
                prop.position[2] + prop.scale * rotated[2],
            ];
            write_vec3(slot, world);
            for axis in 0..3 {
                if let (Some(lo), Some(hi), Some(v)) =
                    (min.get_mut(axis), max.get_mut(axis), world.get(axis))
                {
                    *lo = lo.min(*v);
                    *hi = hi.max(*v);
                }
            }
        }
        if let Some(at) = normal_at
            && let Some(slot) = vertex.get_mut(at..at.saturating_add(12))
        {
            let local = read_vec3(slot);
            write_vec3(slot, apply(local));
        }
        base = base.saturating_add(stride);
    }

    if min[0].is_finite() {
        part.min = min;
        part.max = max;
    }
    part
}

pub(in crate::map_content) fn read_vec3(bytes: &[u8]) -> [f32; 3] {
    let mut out = [0.0_f32; 3];
    for (axis, slot) in out.iter_mut().enumerate() {
        let at = axis.saturating_mul(4);
        if let Some(word) = bytes.get(at..at.saturating_add(4))
            && let Ok(word) = <[u8; 4]>::try_from(word)
        {
            *slot = f32::from_le_bytes(word);
        }
    }
    out
}

fn write_vec3(bytes: &mut [u8], value: [f32; 3]) {
    for (axis, v) in value.iter().enumerate() {
        let at = axis.saturating_mul(4);
        if let Some(slot) = bytes.get_mut(at..at.saturating_add(4)) {
            slot.copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// Appends one baked part and grows the props' bounds to hold it.
/// `placed` is `(model id, instance index, source geoset)`: [`PartOrigin::of`].
pub(super) fn add_instance(
    out: &mut MapProps,
    instance: PropPart,
    placed: (u32, usize, &GeometryPart),
) {
    for axis in 0..3 {
        if let (Some(lo), Some(hi)) = (out.min.get_mut(axis), out.max.get_mut(axis)) {
            *lo = lo.min(instance.min.get(axis).copied().unwrap_or(f32::INFINITY));
            *hi = hi.max(instance.max.get(axis).copied().unwrap_or(f32::NEG_INFINITY));
        }
    }
    out.parts.push(instance);
    out.origins
        .push(PartOrigin::of(placed.0, placed.1, placed.2));
}

/// Appends one animated model's geoset **unbaked**, in model space, as the
/// template its instances draw with a palette. Its box is model space, so it
/// does not grow the props' world bounds.
pub(super) fn add_template(
    out: &mut MapProps,
    source: &GeometryPart,
    placed: (u32, usize, &GeometryPart),
) {
    out.parts.push(unplaced(source));
    out.origins
        .push(PartOrigin::of(placed.0, placed.1, placed.2));
}
