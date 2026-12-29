//! The Android APK's shared library. `NativeActivity` loads
//! `libeden_android.so` and android-activity calls its `android_main`, which
//! runs the program (`eden_cli::android_main`). Empty on every other target.

#![cfg(target_os = "android")]

/// The exported entry android-activity calls.
#[unsafe(no_mangle)]
#[allow(
    clippy::no_mangle_with_rust_abi,
    reason = "android-activity calls `android_main` with the Rust ABI"
)]
fn android_main(app: eden_platform::AndroidApp) {
    eden_cli::android_main(app);
}
