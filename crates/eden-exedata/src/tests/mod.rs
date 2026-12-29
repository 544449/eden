//! Unit and retail tests for `eden-exedata`.
//!
//! In `src/` rather than `tests/` because they reach internal types (the table search); an
//! integration test could only see the public `ConstTable`s.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test arithmetic over fixed geometry, and a failed setup read is a               test failure rather than a production path"
)]

mod body_colours;
mod client_key;
mod fileid;
mod malformed;
pub(crate) mod retail;
mod unit;
