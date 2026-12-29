//! Every integration test of `eden-container` as one program: one link instead of 10.
//! One file alone: `cargo test -p eden-container --test all -- <file name>::`.

mod check;
mod common;
mod crash_points;
mod large_offset;
mod legacy_ingest;
mod read_only;
mod real_game_dat;
mod real_map_extraction;
mod round_trip;
mod sweep;
