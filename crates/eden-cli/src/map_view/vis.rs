//! The client's terrain horizon cull for the map's props and foliage:
//! each prop part is binned into its
//! partition cells at upload (level 3), each mip-`m` foliage prop into its
//! zone chunk (level `m - 1`), and every frame the map's visibility pass sweeps the
//! terrain from the camera eye and hands the scene every level's planes
//! (`eden_client::map_content::vis`, `eden_render::scene::vis`).

use eden_client::map_content::geometry::MapProps;
use eden_client::map_content::vis::{LEVELS, LevelPlanes, MapVis, PROP_LEVEL};

use crate::map_load::clock::MapClock;
use crate::map_load::content::MapContent;

/// How the uploaded prop parts were binned.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BinTally {
    /// Parts given cells.
    pub(crate) binned: usize,
    /// Of them, parts whose clamped square is empty: never drawn.
    pub(crate) outside: usize,
    /// Parts on the "always" list, or with no instance record: never culled.
    pub(crate) always: usize,
}

/// Bins prop part `id` (a baked part, a posed template or an instance copy
/// of map prop `instance`) for the cull.
pub(crate) fn bin_part(
    (vis, props): (&MapVis, &MapProps),
    scene: &mut eden_render::Scene,
    id: eden_render::PartId,
    instance: Option<usize>,
    tally: &mut BinTally,
) {
    let bin = instance.and_then(|instance| props.prop_bin(instance));
    let Some(bin) = bin.filter(|bin| !bin.always) else {
        tally.always = tally.always.saturating_add(1);
        return;
    };
    // An empty square is in no cell: an empty rect, never drawn.
    let level = u8::try_from(PROP_LEVEL).unwrap_or(u8::MAX);
    let cells = vis.prop_cells(bin.position, bin.radius).map_or(
        eden_render::VisCells {
            level,
            min: [0, 0],
            max: [0, 0],
        },
        |c| eden_render::VisCells {
            level,
            min: c.min,
            max: c.max,
        },
    );
    if cells.min == cells.max {
        tally.outside = tally.outside.saturating_add(1);
    }
    tally.binned = tally.binned.saturating_add(1);
    let _live = scene.set_vis_cells(id, Some(cells));
}

/// The visibility pass `(eye, -sea level)` for this frame, handing the scene new planes when
/// they moved. `sea` is the still sea's world z. With the eye under its own terrain cell (a
/// camera the client never has), every prop draws.
pub(crate) fn cull(
    content: &MapContent,
    clock: &mut MapClock,
    scene: &mut eden_render::Scene,
    (eye, sea, footprint): ([f32; 3], f32, &[[f32; 2]]),
) {
    let vis = match clock.vis.as_mut() {
        Some((file_id, vis)) if *file_id == content.file_id => vis,
        _ => {
            let (_, vis) = clock.vis.insert((content.file_id, content.vis.clone()));
            vis
        }
    };
    let update = vis.update(eye, sea);
    if vis.eye_buried(eye) {
        scene.set_vis_planes(None);
        scene.set_any_reflected(true);
        clock.vis_buried = true;
        return;
    }
    if update.dirty || clock.vis_buried {
        clock.vis_buried = false;
        scene.set_vis_planes(planes(vis));
    }
    // Whether anything reflected is in view (after the frustum AND) gates the
    // water reflection.
    scene.set_any_reflected(vis.any_reflected_in(footprint));
}

/// The view's ground footprint for [`MapVis::any_reflected_in`]: the eye
/// and the far plane's four corners (at [`eden_render::camera::CLIENT_Z_FAR`],
/// the client's projection), as world `(x, y)`.
pub(crate) fn footprint(
    orbit: &eden_render::controls::Orbit,
    (aspect, fov_y): (f32, f32),
) -> [[f32; 2]; 5] {
    let (eye, focus, up) = (orbit.eye(), orbit.focus(), orbit.basis().up());
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1].mul_add(b[2], -(a[2] * b[1])),
            a[2].mul_add(b[0], -(a[0] * b[2])),
            a[0].mul_add(b[1], -(a[1] * b[0])),
        ]
    };
    let unit = |v: [f32; 3]| {
        let length = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2])).sqrt();
        if length > 0.0 {
            v.map(|c| c / length)
        } else {
            v
        }
    };
    let forward = unit(sub(focus, eye));
    let right = unit(cross(forward, up));
    let upward = cross(right, forward);
    let far = eden_render::camera::CLIENT_Z_FAR;
    let half_h = (fov_y * 0.5).tan() * far;
    let half_w = half_h * aspect;
    let axis = |k: usize| {
        let (Some(&u), Some(&r), Some(&f), Some(&e)) =
            (upward.get(k), right.get(k), forward.get(k), eye.get(k))
        else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        (u, r, f, e)
    };
    let corner = |sx: f32, sy: f32| {
        [0, 1].map(|k| {
            let (u, r, f, e) = axis(k);
            (sy * half_h).mul_add(u, (sx * half_w).mul_add(r, far.mul_add(f, e)))
        })
    };
    [
        [eye[0], eye[1]],
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ]
}

/// eden-client's planes as the scene's.
fn planes(vis: &MapVis) -> Option<eden_render::VisPlanes> {
    let mut planes = eden_render::VisPlanes::default();
    for level in 0..LEVELS {
        let LevelPlanes {
            origin,
            side,
            words,
            normal,
            reflected,
            ..
        } = vis.level_planes(level)?;
        let level = u8::try_from(level).ok()?;
        planes
            .set_level(level, (origin, side, words), normal, reflected)
            .then_some(())?;
    }
    Some(planes)
}

/// [`bin_foliage`] for `foliage`'s part `index` (its mip, and its origin =
/// its transform's translation), counting the binned parts in `binned`.
pub(crate) fn foliage_binner<'a>(
    vis: &'a MapVis,
    foliage: &'a eden_client::map_content::foliage::draw::MapFoliage,
    binned: &'a mut usize,
) -> impl FnMut(&mut eden_render::Scene, eden_render::PartId, usize) + 'a {
    move |scene, id, index| {
        let (Some([x, y, _]), Some(mip)) = (foliage.part_transform(index), foliage.part_mip(index))
        else {
            return;
        };
        let origin = [x[3], y[3]];
        if bin_foliage(vis, scene, id, (origin, mip)) {
            *binned = binned.saturating_add(1);
        }
    }
}

/// Bins foliage part `id`, a mip-`mip` prop placed at world `origin`, into
/// its zone chunk: the level-`mip - 1` cell (the chunk cull). The mip-0 grass (clusters, the cluster cull) and a mip
/// past the levels stay unculled. Returns whether it was binned.
pub(crate) fn bin_foliage(
    vis: &MapVis,
    scene: &mut eden_render::Scene,
    id: eden_render::PartId,
    (origin, mip): ([f32; 2], u32),
) -> bool {
    let Some(level) = mip
        .checked_sub(1)
        .and_then(|level| usize::try_from(level).ok())
        .filter(|&level| level < LEVELS)
    else {
        return false;
    };
    let (Some(cell), Ok(level)) = (vis.cell(origin, level), u8::try_from(level)) else {
        return false;
    };
    let cells = eden_render::VisCells {
        level,
        min: cell,
        max: cell.map(|c| c.saturating_add(1)),
    };
    scene.set_vis_cells(id, Some(cells))
}
