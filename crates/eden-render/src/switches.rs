//! Run-time values for the renderer's environment switches (`EDEN_SHADOWS`,
//! `EDEN_OIT`, `EDEN_AO`, ...): the Options window's Eden graphics rows set
//! them while Eden runs, and every reader asks [`var`] instead of
//! `std::env::var`, so a change reaches the next read without touching the
//! process environment (writing it is unsound once threads run).
//!
//! When a change shows depends on when its reader reads: a per-frame reader
//! (particles, ambient occlusion, water reflections, OIT) at the next frame, a
//! map-load reader (heat haze, sky, cloud sheet, shore, terrain gloss,
//! the prop program) at the next map load. The shadow mode and the
//! stage clamp are pushed into the live renderer by the host
//! ([`generation`] says a value moved).
//!
//! Eden-original.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

/// The values set this run, by variable name.
static VALUES: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
/// The process's `EDEN_*` environment, read once at the first read: it
/// cannot change after start (writing it is unsound once threads run), and
/// many readers run every frame.
static ENV: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, _)| name.starts_with(ENV_PREFIX))
        .collect()
});
/// The names [`ENV`] holds; any other name reads the environment.
const ENV_PREFIX: &str = "EDEN_";
/// Bumped by every [`set`].
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Sets `name`'s value for the rest of the run (it outranks the
/// environment from here on).
pub fn set(name: &'static str, value: &str) {
    let mut values = VALUES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match values.iter_mut().find(|(n, _)| *n == name) {
        Some((_, old)) if old == value => return,
        Some((_, old)) => value.clone_into(old),
        None => values.push((name, value.to_owned())),
    }
    drop(values);
    GENERATION.fetch_add(1, Ordering::Release);
}

/// `name`'s value: the one [`set`] last gave it, else the environment's.
#[must_use]
pub fn var(name: &str) -> Option<String> {
    read(name, |value| value.map(str::to_owned))
}

/// An "on unless `0`" switch: on when unset, off when its value trims to
/// `0` (no allocation).
#[must_use]
pub fn on(name: &str) -> bool {
    read(name, |value| value.is_none_or(|v| v.trim() != "0"))
}

/// `name`'s value, borrowed, handed to `f`.
fn read<R>(name: &str, f: impl FnOnce(Option<&str>) -> R) -> R {
    let values = VALUES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, v)) = values.iter().find(|(n, _)| *n == name) {
        return f(Some(v));
    }
    drop(values);
    if name.starts_with(ENV_PREFIX) {
        f(ENV.get(name).map(String::as_str))
    } else {
        f(std::env::var(name).ok().as_deref())
    }
}

/// How many times a value changed; a host compares it to the one it last
/// applied.
#[must_use]
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::{generation, on, set, var};

    /// A value [`set`] this run outranks the environment
    /// snapshot and [`generation`] bumps only on a change; [`on`] is on when
    /// unset and off for a value trimming to `0` (padded or not). Catches the
    /// snapshot read before the set values, or the trim dropped.
    #[test]
    fn a_set_value_outranks_the_environment_and_on_trims() {
        const NAME: &str = "EDEN_SWITCH_TEST_VALUE";
        assert_eq!(var(NAME), None);
        assert!(on(NAME), "unset: on");
        let before = generation();
        set(NAME, " 0 ");
        assert!(generation() > before, "a change bumps");
        assert_eq!(var(NAME).as_deref(), Some(" 0 "));
        assert!(!on(NAME), "a padded 0: off");
        let after = generation();
        set(NAME, " 0 ");
        assert_eq!(generation(), after, "the same value: no bump");
        set(NAME, "1");
        assert!(on(NAME));
        assert!(on("EDEN_SWITCH_TEST_UNSET"));
        assert!(
            on("SWITCH_TEST_NOT_AN_EDEN_NAME"),
            "a non-EDEN_ name reads the environment"
        );
    }
}
