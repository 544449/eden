//! 3D figures inside windows, and the login screen's backdrop.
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

pub mod create_dolls;
pub mod create_look;
pub mod doll_draw;
pub mod pregame_scene;
pub mod ui_viewport_scene;
