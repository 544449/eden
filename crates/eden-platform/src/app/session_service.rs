//! Android: starts and stops Eden's short foreground service
//! (`android/java/dev/eden/SessionService.java`), and asks once for the
//! notification permission. Elsewhere every call does nothing.
//!
//! Eden-original; no reference-project provenance.
//!
//! The service is named by its class name in an explicit `Intent`, so Rust's
//! thread needs no app class loader. The service holds nothing: while it
//! runs the process stays out of Android's "cached" state, so the session's
//! own threads and sockets keep going.

#[cfg(target_os = "android")]
mod jni_calls {
    use jni::objects::{JObject, JValue};
    use jni::{Env, jni_sig, jni_str};

    use crate::AndroidApp;
    use crate::jni_env::{JavaError, with_activity, with_context};

    /// The service's class, in the app's package.
    const SERVICE: &str = "dev.eden.SessionService";
    /// The notification permission (runtime from API 33).
    const POST_NOTIFICATIONS: &str = "android.permission.POST_NOTIFICATIONS";
    /// The API level that made [`POST_NOTIFICATIONS`] a runtime permission.
    const NOTIFICATIONS_ASKED_FROM: i32 = 33;
    /// `PackageManager.PERMISSION_GRANTED`.
    const GRANTED: i32 = 0;
    /// The request code of the permission ask (Eden reads no answer).
    const ASK_CODE: i32 = 1;

    /// An explicit `Intent` for the service.
    fn intent<'local>(
        env: &mut Env<'local>,
        context: &JObject<'_>,
    ) -> jni::errors::Result<JObject<'local>> {
        let intent = env.new_object(jni_str!("android/content/Intent"), jni_sig!("()V"), &[])?;
        let name = env.new_string(SERVICE)?;
        env.call_method(
            &intent,
            jni_str!("setClassName"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(context), JValue::Object(name.as_ref())],
        )?;
        Ok(intent)
    }

    pub(super) fn start() -> Result<(), JavaError> {
        with_context(|env, context| {
            let intent = intent(env, context)?;
            env.call_method(
                context,
                jni_str!("startForegroundService"),
                jni_sig!("(Landroid/content/Intent;)Landroid/content/ComponentName;"),
                &[JValue::Object(&intent)],
            )
            .map(drop)
        })
    }

    pub(super) fn stop() -> Result<(), JavaError> {
        with_context(|env, context| {
            let intent = intent(env, context)?;
            env.call_method(
                context,
                jni_str!("stopService"),
                jni_sig!("(Landroid/content/Intent;)Z"),
                &[JValue::Object(&intent)],
            )
            .map(drop)
        })
    }

    /// `requestPermissions` on `app`'s activity, unless the permission is held
    /// or the system asks for none. On the Java main thread: the activity
    /// keeps the state of a running request without a lock.
    pub(super) fn ask_notifications(app: &AndroidApp) -> Result<(), JavaError> {
        with_activity(app, |env, activity| {
            let level = env
                .get_static_field(
                    jni_str!("android/os/Build$VERSION"),
                    jni_str!("SDK_INT"),
                    jni_sig!("I"),
                )?
                .i()?;
            if level < NOTIFICATIONS_ASKED_FROM {
                return Ok(());
            }
            let permission = env.new_string(POST_NOTIFICATIONS)?;
            let granted = env
                .call_method(
                    activity,
                    jni_str!("checkSelfPermission"),
                    jni_sig!("(Ljava/lang/String;)I"),
                    &[JValue::Object(permission.as_ref())],
                )?
                .i()?;
            if granted == GRANTED {
                return Ok(());
            }
            let asked = env.new_object_array(1, jni_str!("java/lang/String"), &JObject::null())?;
            asked.set_element(env, 0, &permission)?;
            env.call_method(
                activity,
                jni_str!("requestPermissions"),
                jni_sig!("([Ljava/lang/String;I)V"),
                &[JValue::Object(asked.as_ref()), JValue::Int(ASK_CODE)],
            )
            .map(drop)
        })
    }
}

/// Starts the service; `true` when the system took the start.
pub(crate) fn start() -> bool {
    #[cfg(target_os = "android")]
    {
        match jni_calls::start() {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "session service: the start was refused");
                false
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// Stops the service.
pub(crate) fn stop() {
    #[cfg(target_os = "android")]
    {
        if let Err(error) = jni_calls::stop() {
            tracing::warn!(%error, "session service: the stop failed");
        }
    }
}

/// Asks once for the notification permission (Android 13+; a refusal only
/// hides the service's notification from the shade).
pub(crate) fn ask_notifications() {
    #[cfg(target_os = "android")]
    {
        let Some(app) = crate::android_app() else {
            return;
        };
        app.run_on_java_main_thread(Box::new(move || {
            if let Err(error) = jni_calls::ask_notifications(app) {
                tracing::warn!(%error, "session service: notification permission not asked");
            }
        }));
    }
}
