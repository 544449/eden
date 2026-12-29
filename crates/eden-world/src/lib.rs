//! The game world: agents, maps, weather, day and night.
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

pub mod agent_view;
pub mod day_clock;
pub mod day_lights;
pub mod day_shadows;
pub mod death_tint;
pub mod map_load;
pub mod map_weather;
pub mod mod_swap;
pub mod prop_clock;
pub mod prop_hover;
pub mod prop_lamps;
pub mod sky_select;
pub use eden_base::exit_log;
