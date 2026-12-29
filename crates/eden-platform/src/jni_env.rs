//! Android: the one way from Eden's threads into the JVM.
//!
//! **Two Java objects, not one.** `ndk-context` holds the `Application`
//! (android-activity 0.6.1 stores that, not the activity): a `Context`, enough
//! for services, notifications, the volume and folders ([`with_context`]). It
//! has no window, no `finish` and no `requestPermissions`, and it may not
//! start an activity by a plain `startActivity`: those take the `Activity`
//! ([`with_activity`]).
//!
//! A thread stays attached once it has called. A Java exception is cleared
//! and becomes the call's error.
//!
//! Eden-original; no reference-project provenance.

use jni::objects::JObject;
use jni::{Env, JavaVM};

use crate::AndroidApp;

/// Why a call into Java gave nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum JavaError {
    /// No JVM, context or activity: nothing was called.
    #[error("no activity")]
    Absent,
    /// The Java exception, or the JNI failure.
    #[error(transparent)]
    Java(#[from] jni::errors::Error),
}

/// Runs `call` on this thread attached to the JVM.
pub(crate) fn with_env<T>(
    call: impl FnOnce(&mut Env<'_>) -> jni::errors::Result<T>,
) -> Result<T, JavaError> {
    let vm = ndk_context::android_context().vm();
    if vm.is_null() {
        return Err(JavaError::Absent);
    }
    // SAFETY: `ndk-context` holds the process's `JavaVM*`, set by the
    // activity glue before any Eden code runs; it lives as long as the process.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    Ok(vm.attach_current_thread(|env| call(env))?)
}

/// Runs `call` with the app's `Context`, the `Application`.
pub(crate) fn with_context<T>(
    call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, JavaError> {
    let context = ndk_context::android_context().context();
    if context.is_null() {
        return Err(JavaError::Absent);
    }
    with_env(|env| {
        // SAFETY: `ndk-context` holds a global reference to the `Application`
        // for the process's life; it is only borrowed here, never deleted.
        let context = unsafe { JObject::from_raw(env, context.cast()) };
        call(env, &context)
    })
}

/// Runs `call` with `app`'s `Activity`, on the calling thread: what touches
/// the activity's views goes through `AndroidApp::run_on_java_main_thread`.
pub(crate) fn with_activity<T>(
    app: &AndroidApp,
    call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, JavaError> {
    let activity = app.activity_as_ptr();
    if activity.is_null() {
        return Err(JavaError::Absent);
    }
    with_env(|env| {
        // SAFETY: a global reference that `app` keeps while it lives, and
        // `app` outlives this call; it is only borrowed here, never deleted.
        let activity = unsafe { JObject::from_raw(env, activity.cast()) };
        call(env, &activity)
    })
}
