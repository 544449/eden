//! Game data to the renderer: materials, textures, particles, the camera's maths.
//!
//! Split off `eden-cli`, the only program that uses it: its items are public for that crate's
//! sake, so they need no documentation of their own.
#![allow(
    missing_docs,
    missing_debug_implementations,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::return_self_not_must_use,
    clippy::implicit_hasher,
    clippy::new_without_default,
    reason = "internal to the Eden program"
)]

pub mod day_inputs;
pub mod dx9s_map;
pub mod epaint_adapter;
#[cfg(any(test, feature = "test-support"))]
pub mod gpu_test;
pub mod map_controls;
pub mod map_frame;
pub mod map_surface;
pub mod part_draw;
pub mod particle_draw;
pub mod ray;
pub mod scene_texture;
pub mod stage_map;
pub mod surface_retry;
pub mod uv_scroll;
pub mod weather_doc;
