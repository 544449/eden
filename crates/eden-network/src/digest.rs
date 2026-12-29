//! SHA-256, from the TLS provider this crate already carries (`graviola`),
//! for the one caller that needs a one-way digest: the prefs
//! file's character key, so the file names a
//! character without holding its `Guid`. The crate-boundary check keeps
//! `graviola` in this crate; callers take this function instead of the crate.
//!
//! Eden-original glue over `graviola::hashing::sha2::Sha256Context`, or
//! `ring`'s SHA-256 on a CPU graviola cannot run on (`http::provider`).

use crate::http::provider::{Backend, backend};

/// The SHA-256 of `bytes`.
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    sha256_with(backend(), bytes)
}

/// The SHA-256 of `bytes` by `backend`'s implementation.
#[must_use]
pub fn sha256_with(backend: Backend, bytes: &[u8]) -> [u8; 32] {
    match backend {
        Backend::Graviola => {
            let mut context = graviola::hashing::sha2::Sha256Context::new();
            context.update(bytes);
            context.finish()
        }
        Backend::Ring => {
            let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
            let mut out = [0; 32];
            out.copy_from_slice(digest.as_ref());
            out
        }
    }
}
