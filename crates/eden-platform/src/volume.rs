//! Android: hands a volume key back to the system. The event loop takes the
//! side keys (a volume key at start shows the launcher), so every other press
//! is passed on here as the system would have taken it: one step of the media
//! volume, with the system's volume panel. Android only.
//!
//! Eden-original; no reference-project provenance.

mod jni_calls {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    use crate::jni_env::{JavaError, with_context};

    /// `Context.AUDIO_SERVICE`.
    const AUDIO_SERVICE: &str = "audio";
    /// `AudioManager.STREAM_MUSIC`: the stream a game's sound plays on.
    const STREAM_MUSIC: i32 = 3;
    /// `AudioManager.ADJUST_RAISE`.
    const ADJUST_RAISE: i32 = 1;
    /// `AudioManager.ADJUST_LOWER`.
    const ADJUST_LOWER: i32 = -1;
    /// `AudioManager.FLAG_SHOW_UI`: the system's volume panel shows.
    const FLAG_SHOW_UI: i32 = 1;

    /// `AudioManager.adjustStreamVolume` on the app's audio service.
    pub(super) fn adjust(raise: bool) -> Result<(), JavaError> {
        with_context(|env, context| {
            let name = env.new_string(AUDIO_SERVICE)?;
            let manager = env
                .call_method(
                    context,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(name.as_ref())],
                )?
                .l()?;
            let direction = if raise { ADJUST_RAISE } else { ADJUST_LOWER };
            env.call_method(
                &manager,
                jni_str!("adjustStreamVolume"),
                jni_sig!("(III)V"),
                &[
                    JValue::Int(STREAM_MUSIC),
                    JValue::Int(direction),
                    JValue::Int(FLAG_SHOW_UI),
                ],
            )
            .map(drop)
        })
    }
}

/// One step of the system's media volume up (`raise`) or down. A failure is
/// reported and otherwise ignored (the key just does nothing).
pub(crate) fn adjust(raise: bool) {
    if let Err(error) = jni_calls::adjust(raise) {
        tracing::warn!(%error, "volume key not passed to the system");
    }
}
