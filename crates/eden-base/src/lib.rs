//! The bottom of the Eden program: the log, the profile and saved files, the game program's tables, small shared data.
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

pub mod account_store;
pub mod card_memory;
pub mod device_tier;
pub mod exit_log;
pub mod flow_mode;
pub mod frame_timing;
pub mod frame_watch;
pub mod game_exe;
pub mod game_tables;
pub mod ground;
pub mod http_cache;
pub mod inbox;
pub mod item_census;
pub mod keybinds_file;
pub mod load_clock;
pub mod log_file;
pub mod motd_cache;
pub mod packet_tap;
pub mod perf_tap;
pub mod pipeline_cache_file;
pub mod prefs;
pub mod profile;
pub mod redact;
pub mod report;
pub mod run_env;
pub mod saved_file;
pub mod sky_textures;
pub mod start_clock;
pub mod version;

pub use report::{START, Stamp, report, report_causes};
pub mod anim_time;
pub mod armory_view;
pub mod world_types;
