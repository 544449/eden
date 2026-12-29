//! Every integration test of `eden-assets` as one program, linked once.
//! One file alone: `cargo test -p eden-assets --test all -- <file name>::`.

mod animation_bloat_retail;
mod common;
mod map_bloat_portal_roundtrip;
mod model_checkpoints;
mod real_amat_files;
mod real_armour_dye;
mod real_attx_bloat;
mod real_container_round_trip;
mod real_dx9s_program_census;
mod real_environment_chunk;
mod real_font_ranges;
mod real_map_bloat;
mod real_material_selector;
mod real_material_stages;
mod real_model_cloth;
mod real_model_geometry;
mod real_model_lights;
mod real_model_pose;
mod real_model_sequences;
mod real_model_skeleton;
mod real_model_textures;
mod real_pregame_scene_files;
mod real_prop_animation;
mod real_prop_lightmaps;
mod real_sound_scripts;
mod real_terrain_textures;
mod real_texture_bloat;
mod real_texture_subcodes;
mod real_version_census;
mod real_vis_tracks;
mod real_zone_defs;
mod stream2_order_retail;
