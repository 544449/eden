//! Shared scaffolding for the container integration tests.

use std::path::{Path, PathBuf};

/// A directory removed when it goes out of scope, including on panic.
///
/// Not `tempfile`: a dependency must earn its place, and this is `create_dir_all` plus
/// `remove_dir_all` behind a `Drop`. It is deliberately **not** in
/// `std::env::temp_dir()` alone — the name carries the pid and a counter so
/// two concurrent `cargo test` runs cannot collide.
#[derive(Debug)]
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a fresh directory named after `label`, the pid and a counter.
    ///
    /// # Panics
    ///
    /// If the directory cannot be created, which makes every test using it
    /// meaningless anyway.
    // `expect` outside a `#[test]` body: clippy's `allow-expect-in-tests`
    // keys off the enclosing item, and a helper in a `tests/` module is not
    // one. A temp directory that cannot be created makes every test using it
    // meaningless, so panicking here is the right failure.
    #[allow(clippy::expect_used)]
    pub(crate) fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!("eden-container-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    /// The directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// A path inside it.
    #[allow(dead_code, reason = "used by some integration tests, not all")]
    pub(crate) fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leaked temp directory is untidy, and failing a
        // passing test because cleanup lost a race would be worse.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Deterministic pseudorandom bytes, from a fixed LCG.
///
/// Payloads in tests must be genuinely incompressible where that is the
/// point — a `(0..=255).cycle()` counter looks incompressible and is not,
/// because LZ4 finds its 256-byte period immediately.
#[allow(dead_code, reason = "used by some integration tests, not all")]
pub(crate) fn pseudorandom(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed ^ 0x2545_F491_4F6C_DD1D;
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u8::try_from(state >> 56).unwrap_or(0)
        })
        .collect()
}

/// Set to `1` to turn a skipped retail run into a failure.
///
/// Without it, a machine without the archive takes the skip branch, prints,
/// and returns, so **the run reads as a pass having examined nothing**.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
///
/// The wording is deliberate: a bare `skipping:` reads as a pass in a
/// scrolling log and `SKIPPED -- NOT A PASS` does not.
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
pub(crate) fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}
