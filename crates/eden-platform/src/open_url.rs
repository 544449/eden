//! Opens a web address in the user's browser, through the system's own URL
//! handler:
//!
//! | System | How |
//! |---|---|
//! | Windows | `ShellExecute`, verb `open`: no shell, no command line (`explorer <url>` opens a folder for an address with a `?`) |
//! | Android | an `ACTION_VIEW` intent |
//! | macOS | `open <url>` |
//! | others | `xdg-open <url>` |
//!
//! **What may be opened is the caller's to decide**: the system's handler
//! also takes file paths and other schemes, so a caller checks the address
//! against its allow-list first.
//!
//! Eden-original; no reference-project provenance.

/// Hands `url` to the system's URL handler. `Ok` says it was handed over, not
/// that a page loaded. Called from the window's thread (Windows needs a
/// thread with COM set up, which the event loop's is).
///
/// # Errors
///
/// The system's refusal, or that its handler could not be started.
pub fn open_url(url: &str) -> std::io::Result<()> {
    imp::open(url)
}

#[cfg(windows)]
mod imp {
    use winsafe::{HWND, co, prelude::*};

    /// The shell's verb that opens an address.
    const VERB_OPEN: &str = "open";

    pub(super) fn open(url: &str) -> std::io::Result<()> {
        HWND::NULL
            .ShellExecute(VERB_OPEN, url, None, None, co::SW::SHOWNORMAL)
            .map_err(|error| std::io::Error::from_raw_os_error(error.raw().cast_signed()))
    }
}

#[cfg(target_os = "android")]
mod imp {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    use crate::jni_env::{JavaError, with_activity};

    /// `Intent.ACTION_VIEW`: show the data to the user.
    const ACTION_VIEW: &str = "android.intent.action.VIEW";

    pub(super) fn open(url: &str) -> std::io::Result<()> {
        let app = crate::android_app()
            .ok_or_else(|| std::io::Error::other(JavaError::Absent.to_string()))?;
        with_activity(app, |env, activity| {
            let text = env.new_string(url)?;
            let uri = env
                .call_static_method(
                    jni_str!("android/net/Uri"),
                    jni_str!("parse"),
                    jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                    &[JValue::Object(text.as_ref())],
                )?
                .l()?;
            let action = env.new_string(ACTION_VIEW)?;
            let intent = env.new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
                &[JValue::Object(action.as_ref()), JValue::Object(&uri)],
            )?;
            env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!("(Landroid/content/Intent;)V"),
                &[JValue::Object(&intent)],
            )
            .map(drop)
        })
        .map_err(|error| std::io::Error::other(error.to_string()))
    }
}

#[cfg(not(any(windows, target_os = "android")))]
mod imp {
    /// The system's URL handler.
    const HANDLER: &str = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    pub(super) fn open(url: &str) -> std::io::Result<()> {
        // No shell: the address is one argument.
        let mut child = std::process::Command::new(HANDLER).arg(url).spawn()?;
        // Reaped off the caller's thread.
        std::thread::Builder::new()
            .name("open-url".to_owned())
            .spawn(move || child.wait())
            .map(drop)
    }
}
