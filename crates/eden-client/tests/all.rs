//! Every integration test of `eden-client` as one program: one link instead of one per file.
//! One file alone: `cargo test -p eden-client --test all -- <file name>::`.

mod real_game_dat_reconnect;
mod real_ui_strings;
