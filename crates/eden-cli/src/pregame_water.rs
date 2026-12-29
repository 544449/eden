//! The character-select backdrop's water. Chapters 2 and 3 create
//! the map's water (`eden_client::scene::water` has the client's reading);
//! this builds its disc and hands it, with the chapter's colours, textures and
//! scalars, to the backdrop's viewport scene
//! (`eden_render::ui_viewport::scene_water`), and runs its clock.
//!
//! Kept out of `ui_pregame` and `pregame_scene`: two
//! calls there, [`load`] with the backdrop and [`advance`] each frame.

use eden_client::scene::water::PregameWater;
use eden_render::ui_viewport::UiViewports;
use eden_render::ui_viewport::scene_water::{SceneWaterDesc, SceneWaterParams};
use eden_render::water::WaterShading;
use eden_render::water::disc::{PlanePlacement, WaterBob, build_water_disc};

use crate::report;

/// Gives viewport scene `id` chapter `chapter_pref`'s water `pregame`, or none
/// (the chapters without water). A water that will not build is reported and
/// left out: the backdrop draws as before.
#[allow(clippy::similar_names, reason = "the scene water and its description")]
pub(crate) fn load(
    viewports: &mut UiViewports,
    id: u32,
    pregame: Option<&PregameWater>,
    chapter_pref: u32,
) {
    let Some(pregame) = pregame else {
        if let Err(error) = viewports.set_scene_water(id, None) {
            report(&format_args!("pregame water: {error}"));
        }
        return;
    };
    let water = &pregame.water;
    // The still plane: the client's `2·sum·amplitude − base_height`, its
    // amplitude 0 here (`eden_client::scene::water`).
    let plane_z = WaterBob::new().sea_level(water.base_height, water.bob_amplitude);
    let disc = match PlanePlacement::game_water(plane_z)
        .map_err(|e| e.to_string())
        .and_then(|placement| {
            build_water_disc(pregame.radius, &placement).map_err(|e| e.to_string())
        }) {
        Ok(disc) => disc,
        Err(error) => {
            report(&format_args!(
                "pregame water: the disc will not build ({error}); no water"
            ));
            return;
        }
    };
    let desc = SceneWaterDesc {
        disc: &disc,
        shading: WaterShading::new(water.pattern, water.absorption),
        pattern: texture(water.pattern_texture.as_ref()),
        perturb: texture(water.perturb_texture.as_ref()),
        params: SceneWaterParams {
            plane_z,
            flow: water.flow,
            pattern_scroll_speed: water.pattern_scroll_speed,
            pattern_uv_scale: water.pattern_uv_scale,
            fresnel_const: water.fresnel_const,
            perturb_uv_scale: water.perturb_uv_scale,
            perturb_scroll_speed: water.perturb_scroll_speed,
            bump_env_scale: water.bump_env_scale,
            technique: f32::from(water.technique as u8),
        },
    };
    match viewports.set_scene_water(id, Some(&desc)) {
        Ok(()) => report(&format_args!(
            "pregame water: chapter pref {chapter_pref}, technique {:?}, plane z {plane_z}, \
             radius {}, pattern texture {}, perturb texture {}",
            water.technique,
            pregame.radius,
            desc.pattern
                .map_or("none".to_owned(), |(w, h, _)| format!("{w}x{h}")),
            desc.perturb
                .map_or("none".to_owned(), |(w, h, _)| format!("{w}x{h}")),
        )),
        Err(error) => report(&format_args!("pregame water: {error}; no water")),
    }
}

/// A decoded texture as the renderer takes it.
fn texture(t: Option<&eden_client::map_content::water::WaterTexture>) -> Option<(u32, u32, &[u8])> {
    t.map(|t| (t.width, t.height, t.rgba.as_slice()))
}

/// Scene `id`'s water clock: `seconds` since the backdrop loaded (a shot's
/// held `EDEN_ANIM_T`).
pub(crate) fn advance(viewports: &mut UiViewports, id: u32, seconds: f32) {
    viewports.set_scene_water_time(id, seconds);
}
