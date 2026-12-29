//! Every integration test of `eden-store` as one program: one link instead of 3.
//! One file alone: `cargo test -p eden-store --test all -- <file name>::`.

mod container_then_legacy;
mod legacy_archive_source;
mod provisioning;
