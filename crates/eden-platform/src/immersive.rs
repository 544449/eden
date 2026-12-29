//! Android: the system's bars stay hidden while Eden shows. The window reaches
//! under the navigation bar, which takes every tap on it, and character
//! select's button row lies wholly there. An edge swipe still shows the bars
//! for a moment. Android only.
//!
//! Eden-original; no reference-project provenance.

mod jni_calls {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};

    use crate::AndroidApp;
    use crate::jni_env::{JavaError, with_activity};

    /// `View.SYSTEM_UI_FLAG_HIDE_NAVIGATION`.
    const HIDE_NAVIGATION: i32 = 0x2;
    /// `View.SYSTEM_UI_FLAG_FULLSCREEN`: no status bar.
    const FULLSCREEN: i32 = 0x4;
    /// `View.SYSTEM_UI_FLAG_LAYOUT_STABLE`.
    const LAYOUT_STABLE: i32 = 0x100;
    /// `View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION`: the layout is the same
    /// with and without the navigation bar.
    const LAYOUT_HIDE_NAVIGATION: i32 = 0x200;
    /// `View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN`.
    const LAYOUT_FULLSCREEN: i32 = 0x400;
    /// `View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY`: a swipe shows the bars over the
    /// window, and they hide again by themselves.
    const IMMERSIVE_STICKY: i32 = 0x1000;

    /// `getWindow().getDecorView().setSystemUiVisibility(...)` on `app`'s
    /// activity. Deprecated since API 30 but honoured, and all there is at
    /// API 28. Only on the Java main thread (a view's own thread).
    pub(super) fn hide(app: &AndroidApp) -> Result<(), JavaError> {
        with_activity(app, |env, activity| {
            let window = env
                .call_method(
                    activity,
                    jni_str!("getWindow"),
                    jni_sig!("()Landroid/view/Window;"),
                    &[],
                )?
                .l()?;
            // The window reaches into a display cutout on the short edges
            // (landscape: no black bar beside the notch). API 28+; an older
            // system has no such field, and the bars are hidden all the same.
            if set_cutout_mode(env, &window).is_err() {
                env.exception_clear();
            }
            let view = env
                .call_method(
                    &window,
                    jni_str!("getDecorView"),
                    jni_sig!("()Landroid/view/View;"),
                    &[],
                )?
                .l()?;
            let flags = HIDE_NAVIGATION
                | FULLSCREEN
                | LAYOUT_STABLE
                | LAYOUT_HIDE_NAVIGATION
                | LAYOUT_FULLSCREEN
                | IMMERSIVE_STICKY;
            env.call_method(
                &view,
                jni_str!("setSystemUiVisibility"),
                jni_sig!("(I)V"),
                &[JValue::Int(flags)],
            )
            .map(drop)
        })
    }

    /// `WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES`.
    const CUTOUT_SHORT_EDGES: i32 = 1;

    /// `window`'s attributes with `layoutInDisplayCutoutMode` = short edges,
    /// set back on it.
    fn set_cutout_mode(env: &mut jni::Env<'_>, window: &JObject<'_>) -> jni::errors::Result<()> {
        let params = env
            .call_method(
                window,
                jni_str!("getAttributes"),
                jni_sig!("()Landroid/view/WindowManager$LayoutParams;"),
                &[],
            )?
            .l()?;
        env.set_field(
            &params,
            jni_str!("layoutInDisplayCutoutMode"),
            jni_sig!("I"),
            JValue::Int(CUTOUT_SHORT_EDGES),
        )?;
        env.call_method(
            window,
            jni_str!("setAttributes"),
            jni_sig!("(Landroid/view/WindowManager$LayoutParams;)V"),
            &[JValue::Object(&params)],
        )
        .map(drop)
    }
}

/// Hides the navigation and status bars. Called at start and each time the
/// window gets the focus, as the system may have shown them while it was away.
/// A failure is reported and otherwise ignored (the bars stay).
pub(crate) fn hide_system_bars(app: &crate::AndroidApp) {
    // Its own handle: the activity's reference lives as long as one does.
    let held = app.clone();
    app.run_on_java_main_thread(Box::new(move || match jni_calls::hide(&held) {
        Ok(()) => tracing::debug!("system bars hidden"),
        Err(error) => tracing::warn!(%error, "system bars not hidden"),
    }));
}
