//! Every integration test of `eden-render` as one program: one link instead of one per file.
//! One file alone: `cargo test -p eden-render --test all -- <file name>::`.

mod agent_markers_picture;
mod agent_shadow_picture;
mod anisotropy_picture;
mod ao_grain_picture;
mod common;
mod fog_picture;
mod mesh_alpha_test_picture;
mod mesh_bindless_picture;
mod mesh_bindless_texture_array;
mod mesh_blend_queue_picture;
mod mesh_geometry_one_page;
mod mesh_height_haze_picture;
mod mesh_later_pass_picture;
mod offscreen_map_picture;
mod pipeline_cache_device_release;
mod pipeline_cache_file;
mod point_lights_picture;
mod see_through_msaa_picture;
mod select_ring_picture;
mod shadow_caster_list;
mod shadow_identity_blend_picture;
mod shadow_picture;
mod shadow_retail_shots;
mod shared;
mod shore_shadow_picture;
mod sky_translucent_order_picture;
mod soft_shadow_picture;
mod soft_weather_particles_picture;
mod terrain_corpus_sweep;
mod terrain_n_dot_l_lighting;
mod textured_map_picture;
mod travel_after_weather;
mod ui_seam_carries_no_text;
