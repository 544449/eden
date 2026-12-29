//! The state of a running game session, and the web services beside it.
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

pub mod material_prices;
pub mod session_world;
pub mod trader_quotes;
pub mod web_cmds;
pub mod web_feeds;
pub mod world_feed;
