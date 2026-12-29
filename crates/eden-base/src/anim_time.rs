//! `EDEN_ANIM_T`: the time a shot's animations are held at.

/// `EDEN_ANIM_T`: the headless shot's prop clock, in seconds.
pub const ANIM_T_ENV: &str = "EDEN_ANIM_T";

/// `EDEN_ANIM_T`, or `0.0` when unset.
///
/// # Errors
///
/// A value that is not a finite, non-negative number, as a sentence.
pub fn shot_time() -> Result<f32, String> {
    let Some(raw) = std::env::var_os(ANIM_T_ENV) else {
        return Ok(0.0);
    };
    parse_time(&raw.to_string_lossy())
}

pub fn parse_time(text: &str) -> Result<f32, String> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|t| t.is_finite() && *t >= 0.0)
        .ok_or_else(|| format!("{ANIM_T_ENV}={text:?} is not a non-negative number of seconds"))
}
