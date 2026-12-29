//! What the game windows show: inventory, party, skills, chat, options.
//!
//! Used only by `eden-cli`: its items are public for that crate's sake, so they need no
//! documentation of their own.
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

pub mod armory_host;
pub mod chat_feed;
pub mod effect_feed;
pub mod inventory_feed;
pub mod loading;
pub mod options;
pub mod party_feed;
pub mod qol_window;
pub mod share_host;
pub mod skill_feed;
pub mod skills_feed;
pub mod toast_window;
pub mod ui_content;
pub mod window_chrome;
pub mod wire_release;
pub mod world_request;
pub use eden_base::version;
