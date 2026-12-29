//! Android: the on-screen keyboard types into Eden's own input view
//! (`android/java/dev/eden/EdenInput.java`). That view turns every edit
//! the keyboard makes, including a delete through its input connection, into
//! key events, so the focused edit box applies it at its own caret.
//! NativeActivity's view gave the keyboard no connection (a TYPE_NULL editor),
//! so a keyboard that deletes through one deleted nothing. Android only.
//!
//! Eden-original; no reference-project provenance.

use jni::objects::JValue;
use jni::{jni_sig, jni_str};

use crate::AndroidApp;
use crate::jni_env::{JavaError, with_activity};

/// The input view's class, in the app's dex.
const VIEW: &str = "dev.eden.EdenInput";

/// `EdenInput.show(activity, on)` on the Java main thread. The class is
/// loaded through the activity's class loader, since a native thread's lookup
/// sees only the system's classes.
fn call_show(app: &AndroidApp, on: bool) -> Result<(), JavaError> {
    with_activity(app, |env, activity| {
        let loader = env
            .call_method(
                activity,
                jni_str!("getClassLoader"),
                jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let name = env.new_string(VIEW)?;
        let class = env
            .call_method(
                &loader,
                jni_str!("loadClass"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[JValue::Object(name.as_ref())],
            )?
            .l()?;
        let class = env.cast_local::<jni::objects::JClass<'_>>(class)?;
        env.call_static_method(
            &class,
            jni_str!("show"),
            jni_sig!("(Landroid/app/Activity;Z)V"),
            &[JValue::Object(activity), JValue::Bool(on)],
        )
        .map(drop)
    })
}

/// Shows (`on`) or hides the keyboard for Eden's focused edit box. A failure
/// is reported and otherwise ignored.
pub(crate) fn show(on: bool) {
    let Some(app) = crate::android_app() else {
        return;
    };
    app.run_on_java_main_thread(Box::new(move || {
        if let Err(error) = call_show(app, on) {
            tracing::warn!(%error, on, "keyboard: not shown or hidden");
        }
    }));
}
