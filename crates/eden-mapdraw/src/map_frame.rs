//! The map viewer's joins, as pure functions: what one decoded map hands each
//! pass, and what a frame hands the shared matrix.
//!
//! # Why this is its own module
//!
//! These are the joins between tested leaf functions — `MapSky::new`'s colour
//! order, `TerrainEnv::new`'s layout, `build_water_disc`'s rings — computed
//! outside `MapView`'s methods so a test can reach them without a window.
//! Inline, six of them (the fog colour handed to the terrain, the far plane,
//! the water radius, the prop atlas lookup) could break with **every suite
//! green**, retail and GPU tests included.
//!
//! So the joins are tested where they are. The
//! reporting stays at the call sites in `map_load`; nothing here prints, so
//! nothing here needs a window, an archive or a device.

use std::collections::BTreeMap;

use eden_client::map_content::sky::MapSky;
use eden_render::controls::Orbit;
use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::sky::SkyFrame;
use eden_render::water::disc::{EnvironmentMeshError, PlanePlacement, WaterDisc};

/// A column-major `projection * view`, as the terrain, sky and water passes
/// take it.
pub type ViewProj = [[f32; 4]; 4];

/// The map's terrain light, fog and **mod2x latch**, as the one value the
/// terrain shaders read.
///
/// **The fog and the sky take ONE colour**: `sky.haze_color`, the same field
/// [`frame_views`] hands the sky shell and [`clear_colour`] clears to. A map
/// with no sky draws unfogged, which is `TerrainEnv::unfogged`'s own
/// `[0, 1]`. See `map_load::content::terrain_environment`, which
/// reports what this chose.
///
/// # `mod2x` is `MapTerrain::mod2x`, and it is a THIRD argument rather than a
/// field of the light
///
/// The latch is `MapParameters::flags & 0x20` — a property of the map's
/// **parameters** chunk, not of its light record, which is why it arrives here
/// separately and not through `terrain_light`. `MapTerrain::mod2x` carries the
/// client's rule.
///
/// **It belongs in this module for the reason the module exists.** The latch
/// doubles the whole ground, and the only thing between the decoded flag and the
/// shader is this call: a join.
pub fn fog_environment(light: TerrainLight, sky: Option<&MapSky>, mod2x: bool) -> TerrainEnv {
    sky.map_or_else(
        || TerrainEnv::unfogged(light),
        |sky| TerrainEnv::new(light, sky.fog_params, sky.haze_color),
    )
    .with_mod2x(mod2x)
}

/// The fog operands that draw no fog (`TerrainEnv::fog_params`: `f == 1`
/// everywhere), `/cam fog off`'s.
pub const FOG_DISABLED: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// The haze the **props and the water** take, read off the terrain's own
/// [`TerrainEnv`].
///
/// # Why it is derived from `TerrainEnv` and not from `MapSky` again
///
/// Because a third and fourth reader of one colour is how it drifts. The game's sky,
/// ground, props and sea all fog to one haze colour and the horizon is
/// continuous by construction; a second source for it is the
/// highest-risk detail in the port after the `u` mirroring.
///
/// [`fog_environment`] has already chosen the pair — including the *"a map with
/// no sky draws unfogged"* rule — so taking it from that one value means the four
/// passes cannot disagree even if the choice changes. Reading `MapSky` here
/// instead would compile, look identical on every map with a sky, and diverge on
/// the interiors.
///
/// **What it looks like when it is wrong:** a halo around distant props, and a
/// line where the sea meets the fogged shore.
pub fn scene_haze(env: &TerrainEnv) -> ([f32; 4], [f32; 4]) {
    (env.fog_params, env.fog_colour)
}

/// The frame's shared matrix, and the sky's frame built on it when the map has
/// a sky. `None` when the orbit does not describe a camera. `fov_y` is the
/// viewport's vertical field of view, the same one `Scene` is given.
///
/// # The planes are the client's, and nothing here may read the fog
///
/// The client's far plane is a fixed 48,000 and it has no near plane at all --
/// see `eden_render::camera::CLIENT_Z_NEAR`, which says plainly which half of
/// the pair is Eden's invention. `Scene` reads the same pair for the prop pass,
/// and both passes share one depth attachment. **A far plane coupled to the fog
/// end is a known trap**: the client shrinks the prop keep-radius instead. The
/// sky is an argument here only because its frame is built on this matrix.
///
/// # The camera is at the ORIGIN, not at the eye
///
/// The terrain pass takes a `CameraRelative`, which subtracts `camera_pos` from
/// every vertex before this matrix is applied; handing it the full
/// world-to-clip matrix as well would translate by the eye TWICE. So the matrix
/// is built with the camera at the origin looking along `focus - eye` -- the
/// rotation half of the same view and nothing else.
///
/// This is the form the old explorer's `textured::view_projection` built under
/// `relative`, and it is the same camera: `Scene` still gets `eye` and `target`
/// in world space and folds the translation in itself, so the one-camera rule holds as one
/// camera in two encodings rather than two cameras.
///
/// # The sky takes the SAME matrix as the terrain
///
/// That is what makes the horizon meet the ground. `sky.vert` needs no
/// `camera_pos` beside it because it subtracts the eye's z itself and never
/// sees an x or a y: as in the client, panning moves the shell not at all and
/// only climbing does.
pub fn frame_views(
    orbit: &Orbit,
    aspect: f32,
    fov_y: f32,
    sky: Option<&MapSky>,
) -> Option<(ViewProj, Option<SkyFrame>)> {
    let eye = orbit.eye();
    let view_proj = origin_view_proj(toward(orbit), orbit.basis().up(), aspect, fov_y)?;
    let sky_frame = sky.map(|sky| SkyFrame {
        view_proj,
        camera_z: sky_eye_z(eye.get(2).copied().unwrap_or(0.0), sky.radius),
        haze_color: sky.haze_color,
        haze_scale: sky.haze_scale,
        // The caller sets this frame's phases (`MapClock::sky_scroll`) and
        // the zone-blended floats (`MapSky::sky_at`).
        cloud_scroll: 0.0,
        cloud_scroll_2: 0.0,
        cloud_shell_scale: sky.cloud_shell_scale,
        sky_weight: 1.0,
    });
    Some((view_proj, sky_frame))
}

/// The eye height the sky is drawn from: the camera's, kept **inside the
/// shell**.
///
/// # This is a viewer concession
///
/// `sky.vert` draws as the client does — the eye's XY is dropped and its
/// z is kept — and that is correct for every camera the *client* has, because
/// the game's camera sits a few thousand units over ground on a map whose sky shell
/// is 33,941 in radius. **The map browser's camera is not one of those.** It
/// frames a whole map: measured on Riverside (`10682`, 768x384 cells, bounds
/// 73,728 units across) the opening eye is at `z ≈ −38,400`, and up is `−Z`,
/// so it is **above the shell's lid at `−R`**. The shell is `CULL_NONE`, so
/// the lid then fills the entire downward view and the map disappears behind a
/// full-screen sky — measured, and the reason this function exists.
///
/// Clamping keeps the eye a fraction of the radius under the lid. It changes
/// nothing for any camera the client would have: those are three orders of
/// magnitude short of the clamp, so the branch is untaken and the eye's own z
/// is passed through. The client's camera never leaves its own shell.
pub fn sky_eye_z(eye_z: f32, radius: f32) -> f32 {
    // `max`, not `min`: up is `−Z`, so "no higher than" is a lower bound on a
    // negative number. The lid is at `−radius`.
    eye_z.max(-SKY_EYE_CEILING * radius)
}

/// How far under the shell's lid [`sky_eye_z`] holds the eye, as a fraction of
/// the radius. Off the lid plane rather than on it: a vertex the eye is
/// exactly coplanar with projects to the horizon and shows as a hard line.
const SKY_EYE_CEILING: f32 = 0.95;

/// The overhead cloud sheet is drawn unless `EDEN_CLOUD_SHEET=0` (read at
/// each map's sky load, `eden_render::switches`).
pub fn cloud_sheet_enabled() -> bool {
    eden_render::switches::on("EDEN_CLOUD_SHEET")
}

/// The sheet's texture-transform world unit, the disc's diameter.
const SHEET_UV_WORLD: f32 = 56_144.0;

/// The cloud sheets' frames for an eye at `eye` (raw, game world, up `-Z`)
/// looking at `at`: the drawn clouds in order (`MapSky::clouds_at`), each
/// with the alpha byte `trunc(fade^2 * opacity * weight * 255)`
/// (`eden_client::map_content::sky::alpha_byte`). A zero alpha stops the
/// loop: that cloud and the ones after it draw nothing this frame. A cloud
/// with no loaded sheet is skipped. The sheet's texture transform is scale
/// `s`, offset `(scroll + eye.xy / 56144) * s`; a cloud with a terrain cut
/// takes it at `(eye - min) / extent`, v flipped in `cloud_sheet.vert`.
pub fn sheet_frames(
    view_proj: ViewProj,
    (eye, scroll, at): ([f32; 3], [f32; 2], [f32; 2]),
    sky: Option<&MapSky>,
) -> eden_render::sky::SheetFrames {
    use eden_client::map_content::sky::{alpha_byte, fade};
    let mut out: eden_render::sky::SheetFrames = [None; 2];
    let Some(sky) = sky else {
        return out;
    };
    let [x, y, z] = eye;
    for (slot_out, pick) in out.iter_mut().zip(sky.clouds_at(at)) {
        let Some(pick) = pick else {
            break;
        };
        let Some((slot, sheet)) = sky.sheet(pick.record) else {
            continue;
        };
        let alpha = alpha_byte(fade(z, sheet.altitude), sheet.max_opacity, pick.weight);
        if alpha == 0 {
            break;
        }
        let wrap = |s: f32, v: f32| ((s + v / SHEET_UV_WORLD) * sheet.uv_scale).rem_euclid(1.0);
        *slot_out = Some(eden_render::sky::SheetFrame {
            slot,
            view_proj,
            uv_scale: sheet.uv_scale,
            uv_offset: [wrap(scroll[0], x), wrap(scroll[1], y)],
            alpha: f32::from(alpha) / 255.0,
            z_from_eye: -sheet.altitude - z,
            cut: sheet.cut.as_ref().and_then(|_| {
                let [x0, y0, ex, ey] = sheet.cut_rect;
                let cut = [1.0 / ex, 1.0 / ey, (x - x0) / ex, (y - y0) / ey];
                (ex > 0.0 && ey > 0.0).then_some(cut)
            }),
        });
    }
    out
}

/// The sky frame of the water's mirrored camera (the mirror the
/// reflection pass builds): eye and look direction reflected in the
/// sea plane, the up kept, so the target is screen-Y flipped (`water.frag`
/// reads `1 - v`). `None` with the eye at or under the water (game up is `-Z`:
/// above means a smaller z), or with no sky.
pub fn mirrored_sky_view(
    orbit: &Orbit,
    aspect: f32,
    fov_y: f32,
    sky: Option<&MapSky>,
    plane_z: f32,
) -> Option<SkyFrame> {
    let sky = sky?;
    let eye_z = orbit.eye().get(2).copied()?;
    if eye_z >= plane_z {
        return None;
    }
    let [x, y, z] = toward(orbit);
    let view_proj = origin_view_proj([x, y, -z], orbit.basis().up(), aspect, fov_y)?;
    Some(SkyFrame {
        view_proj,
        camera_z: sky_eye_z(2.0f32.mul_add(plane_z, -eye_z), sky.radius),
        haze_color: sky.haze_color,
        haze_scale: sky.haze_scale,
        cloud_scroll: 0.0,
        cloud_scroll_2: 0.0,
        cloud_shell_scale: sky.cloud_shell_scale,
        sky_weight: 1.0,
    })
}

/// The eye-to-focus vector.
fn toward(orbit: &Orbit) -> [f32; 3] {
    let (eye, focus) = (orbit.eye(), orbit.focus());
    let mut toward = [0.0_f32; 3];
    for axis in 0..3 {
        if let (Some(slot), Some(f), Some(e)) =
            (toward.get_mut(axis), focus.get(axis), eye.get(axis))
        {
            *slot = f - e;
        }
    }
    toward
}

/// `projection * view` with the camera at the origin looking along `toward`,
/// column-major, on the client's near/far pair.
fn origin_view_proj(toward: [f32; 3], up: [f32; 3], aspect: f32, fov_y: f32) -> Option<ViewProj> {
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let camera =
        eden_render::camera::camera([0.0; 3], toward, up, fov_y, aspect, near, far).ok()?;
    let flat = camera.to_col_major_array();
    let mut view_proj = [[0.0_f32; 4]; 4];
    for column in 0..4 {
        for row in 0..4 {
            if let (Some(dst), Some(src)) = (
                view_proj.get_mut(column).and_then(|c| c.get_mut(row)),
                flat.get(column.saturating_mul(4).saturating_add(row)),
            ) {
                *dst = *src;
            }
        }
    }
    Some(view_proj)
}

/// The frame's clear colour: **the map's own haze colour where there is one.**
///
/// The client guarantees continuity at the horizon by construction -- the shell's
/// bottom rim IS the map's haze record's `color` and distant terrain fogs to it
/// -- so anything the shell does not cover reads as distance
/// rather than as a hole.
pub fn clear_colour(sky: Option<&MapSky>) -> [f32; 4] {
    match sky {
        Some(sky) => [sky.haze_color[0], sky.haze_color[1], sky.haze_color[2], 1.0],
        None => eden_render::light::CLEAR_COLOUR,
    }
}

/// The atlas a prop or foliage part draws with: the one uploaded for the
/// texture its own model names, or `None`.
///
/// **A lookup, never a `texture.is_some()` test.** An id whose ATEX would not
/// decode carries no entry, and the part must then fall back to its flat
/// colour; binding an empty atlas for it would draw it OPAQUE BLACK. Generic
/// over the handle for the reason `pregame_scene::part_texture` is: the test needs
/// no device to mint one.
pub fn part_atlas<T: Copy>(texture: Option<u32>, uploaded: &BTreeMap<u32, T>) -> Option<T> {
    texture.and_then(|file_id| uploaded.get(&file_id).copied())
}

/// The alpha test a prop or foliage part draws with, lowered into the
/// renderer's own type.
///
/// **The seam in one function.** `eden-client` resolves a material's
/// `texOps[0]` into `(keep alpha >= reference, reference in 0..=1)` -- a
/// `bool` and an `f32`, no asset type -- and `eden-render` wants an
/// `AlphaTest`. Neither crate may name the other's, so the conversion lives
/// here, at the composition root, exactly as `part_atlas` does for the
/// texture.
///
/// **It is a rename and not a decision.** Nothing is derived, clamped,
/// defaulted or chosen: a `None` in is a `None` out. Which reference a
/// material asks for is settled in `eden_assets::material::alpha_test` by
/// the client's rule, and the composition root must not adjust it.
pub fn cut_out(
    test: eden_client::map_content::geometry::PartAlphaTest,
) -> Option<eden_render::AlphaTest> {
    test.map(|(greater_equal, reference)| eden_render::AlphaTest {
        greater_equal,
        reference,
    })
}

/// The water disc, built at the client's radius on `placement`.
///
/// **`WATER_DISC_RADIUS`, not `WATER_PLACEHOLDER_RADIUS`.** `WATER_PLACEHOLDER_RADIUS` is a
/// placeholder the client never draws with; building at it shrinks every ocean
/// by 17 % while passing every structural check. Both constants are pinned in
/// `eden_render::water::disc`; this is the call site they were not pinned at.
///
/// # Errors
///
/// As `eden_render::water::disc::build_water_disc`.
pub fn water_disc(placement: &PlanePlacement) -> Result<WaterDisc, EnvironmentMeshError> {
    eden_render::water::disc::build_water_disc(
        eden_render::water::disc::WATER_DISC_RADIUS,
        placement,
    )
}

/// An error and every `source` under it, on one line, outermost first.
///
/// **`RenderError::Vulkan`'s `Display` prints only its context**, and vulkano's
/// real message sits behind `#[source]`. At the map frame's catch site that
/// made `create the terrain descriptor set failed` the whole diagnosis, and it
/// cannot tell a binding with nothing written to it from a descriptor-type
/// mismatch from an image view the layout refuses -- three different fixes.
pub fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(step) = cause {
        text.push_str(" -- caused by: ");
        text.push_str(&step.to_string());
        cause = step.source();
    }
    text
}

/// Cells per lightmap chunk side (`terrain::lightmap::CHUNK_CELLS`).
const PLATE_CHUNK_CELLS: u32 = 32;

/// One chunk's `33 x 33` bordered intensity corners, row-major, out of the
/// map's bordered `columns x rows` grid. Past the grid (a map whose `dim` is
/// not a multiple of 32) reads 255, as `intensity_bordered` returning `None`
/// does in `tests/shadow_retail_shots.rs`: 0 would be fully shadowed.
pub fn chunk_corners(intensity: &[u8], columns: u32, rows: u32, chunk: [u32; 2]) -> Vec<u8> {
    let side = PLATE_CHUNK_CELLS.saturating_add(1);
    let mut corners = Vec::with_capacity((side as usize).saturating_mul(side as usize));
    for cy in 0..side {
        for cx in 0..side {
            let x = chunk[0]
                .saturating_mul(PLATE_CHUNK_CELLS)
                .saturating_add(cx);
            let y = chunk[1]
                .saturating_mul(PLATE_CHUNK_CELLS)
                .saturating_add(cy);
            let value = (x < columns && y < rows)
                .then(|| {
                    let at = (y as usize)
                        .checked_mul(columns as usize)?
                        .checked_add(x as usize)?;
                    intensity.get(at).copied()
                })
                .flatten()
                .unwrap_or(u8::MAX);
            corners.push(value);
        }
    }
    corners
}

/// The map's baked terrain plate (tag 9 intensity + tag 7 shadow bits) and
/// the environment that places it: what `EDEN_SHADOWS=baked` shows, and the
/// terrain's only relief in the client. `env` is
/// returned unchanged when the plate will not bake.
///
/// # Errors
///
/// As `terrain::lightmap::bake_map`.
pub fn terrain_plate(
    terrain: &eden_client::map_content::geometry::MapTerrain,
    env: TerrainEnv,
) -> Result<(eden_render::terrain::lightmap::LightmapArray, TerrainEnv), eden_render::RenderError> {
    use eden_render::terrain::lightmap::{ChunkBake, bake_map};
    let [chunks_x, chunks_y] = terrain.chunks();
    let mut corners = Vec::new();
    for by in 0..chunks_y {
        for bx in 0..chunks_x {
            corners.push(chunk_corners(
                terrain.intensity(),
                terrain.columns(),
                terrain.rows(),
                [bx, by],
            ));
        }
    }
    let bakes: Vec<ChunkBake<'_>> = corners
        .iter()
        .zip(terrain.shadow().as_chunks::<128>().0.iter())
        .map(|(corners, shadow)| ChunkBake { corners, shadow })
        .collect();
    let mut plate = bake_map(chunks_x, chunks_y, &bakes)?;
    // The client's per-texel feather from tag 7's fine mask.
    let masks: Vec<Option<Vec<u8>>> = terrain
        .shadow_masks()
        .iter()
        .map(|data| eden_render::terrain::lightmap::decode_shadow_mask(data))
        .collect();
    let views: Vec<Option<&[u8]>> = masks.iter().map(Option::as_deref).collect();
    eden_render::terrain::lightmap::feather_map(&mut plate, &views)?;
    let cells = 32.0_f32; // PLATE_CHUNK_CELLS
    let origin = terrain.origin();
    let env = env.with_lightmap(
        [origin[0], origin[1]],
        [
            1.0 / (cells * terrain.column_step()[0]),
            1.0 / (cells * terrain.row_step()[1]),
        ],
        // At most 1024 chunks a side (`GridDim::MAX >> 5`): exact in f32.
        [
            f32::from(u16::try_from(chunks_x).unwrap_or(u16::MAX)),
            f32::from(u16::try_from(chunks_y).unwrap_or(u16::MAX)),
        ],
    );
    Ok((plate, env))
}

#[cfg(test)]
mod tests;
