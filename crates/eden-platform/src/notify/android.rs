//! Android: a system notification per toast, posted through JNI on the
//! app's `NotificationManager` (`crate::jni_env`). A tap brings the game back.
//! On a secure lock screen a private one (a whisper) shows only "Game alerts"
//! (private visibility with a public version): not the sender, not the text.
//! The others show there as they are.
//!
//! The ids and the error mapping are shared and tested on every platform; the
//! JNI poster exists only on Android.
//!
//! Eden-original; no reference-project provenance (the Android calls are the
//! documented API).

use super::{Capability, NotifyBackend, NotifyError};

/// The first toast's notification id: the session service's ongoing
/// notification holds 1.
pub(super) const FIRST_ID: i32 = 2;

/// Posts one notification.
pub(super) trait Post: std::fmt::Debug + Send {
    /// Posts `title` over `body` under `id`, private on the lock screen when
    /// `private` is set.
    ///
    /// # Errors
    ///
    /// Why the system refused it.
    fn post(&mut self, id: i32, title: &str, body: &str, private: bool) -> Result<(), String>;
}

/// The system notifications backend: each toast is its own notification,
/// under the next id from [`FIRST_ID`] (wrapping back to it).
#[derive(Debug)]
pub(super) struct SystemNotices<P> {
    poster: P,
    next: i32,
}

impl<P: Post> SystemNotices<P> {
    pub(super) const fn new(poster: P) -> Self {
        Self {
            poster,
            next: FIRST_ID,
        }
    }

    fn post(&mut self, title: &str, body: &str, private: bool) -> Result<(), NotifyError> {
        let id = self.next;
        self.next = self.next.checked_add(1).unwrap_or(FIRST_ID);
        self.poster
            .post(id, title, body, private)
            .map_err(NotifyError::Failed)
    }
}

impl<P: Post> NotifyBackend for SystemNotices<P> {
    fn capability(&self) -> Capability {
        Capability::Supported
    }

    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.post(title, body, false)
    }

    fn show_private(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.post(title, body, true)
    }
}

/// The JNI poster.
#[cfg(target_os = "android")]
#[derive(Debug, Default)]
pub(super) struct Jni {
    /// The channel was created (once per process is enough; a second create
    /// is harmless).
    channel: bool,
}

#[cfg(target_os = "android")]
impl Post for Jni {
    fn post(&mut self, id: i32, title: &str, body: &str, private: bool) -> Result<(), String> {
        let make_channel = !self.channel;
        jni_calls::post(make_channel, id, (title, body), private)
            .map_err(|error| error.to_string())?;
        self.channel = true;
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod jni_calls {
    use jni::objects::{JObject, JValue};
    use jni::{Env, jni_sig, jni_str};

    use crate::jni_env::{JavaError, with_context};

    /// The toasts' channel.
    const CHANNEL: &str = "eden-alerts";
    /// Its name in the system's settings when the package's strings
    /// ([`CHANNEL_NAME_KEY`]) have none.
    const CHANNEL_NAME: &str = "Game alerts";
    /// Its name's key in the package's strings (`android/res`), which follow
    /// the phone's language.
    const CHANNEL_NAME_KEY: &str = "game_alerts";
    /// `NotificationManager.IMPORTANCE_DEFAULT`: a sound and the status bar,
    /// no heads-up.
    const IMPORTANCE_DEFAULT: i32 = 3;
    /// `PendingIntent.FLAG_IMMUTABLE | FLAG_UPDATE_CURRENT` (immutable is
    /// required from API 31).
    const PENDING_FLAGS: i32 = 0x0400_0000 | 0x0800_0000;
    /// `Notification.VISIBILITY_PRIVATE`: a secure lock screen shows the
    /// public version instead.
    const VISIBILITY_PRIVATE: i32 = 0;

    /// The app's `NotificationManager`.
    fn manager<'local>(
        env: &mut Env<'local>,
        context: &JObject<'_>,
    ) -> jni::errors::Result<JObject<'local>> {
        let name = env.new_string("notification")?;
        env.call_method(
            context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(name.as_ref())],
        )?
        .l()
    }

    /// The channel's name in the phone's language.
    fn channel_name<'local>(
        env: &mut Env<'local>,
        context: &JObject<'_>,
    ) -> jni::errors::Result<JObject<'local>> {
        let resources = env
            .call_method(
                context,
                jni_str!("getResources"),
                jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )?
            .l()?;
        let package = env
            .call_method(
                context,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let key = env.new_string(CHANNEL_NAME_KEY)?;
        let kind = env.new_string("string")?;
        let id = env
            .call_method(
                &resources,
                jni_str!("getIdentifier"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"),
                &[
                    JValue::Object(key.as_ref()),
                    JValue::Object(kind.as_ref()),
                    JValue::Object(&package),
                ],
            )?
            .i()?;
        if id == 0 {
            return Ok(env.new_string(CHANNEL_NAME)?.into());
        }
        env.call_method(
            &resources,
            jni_str!("getString"),
            jni_sig!("(I)Ljava/lang/String;"),
            &[JValue::Int(id)],
        )?
        .l()
    }

    /// A tap's intent: the app's launch intent, which brings its task back.
    /// `None` when the package has none.
    fn tap<'local>(
        env: &mut Env<'local>,
        context: &JObject<'_>,
    ) -> jni::errors::Result<Option<JObject<'local>>> {
        let packages = env
            .call_method(
                context,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )?
            .l()?;
        let package = env
            .call_method(
                context,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let launch = env
            .call_method(
                &packages,
                jni_str!("getLaunchIntentForPackage"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&package)],
            )?
            .l()?;
        if launch.is_null() {
            return Ok(None);
        }
        let pending = env
            .call_static_method(
                jni_str!("android/app/PendingIntent"),
                jni_str!("getActivity"),
                jni_sig!(
                    "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"
                ),
                &[
                    JValue::Object(context),
                    JValue::Int(0),
                    JValue::Object(&launch),
                    JValue::Int(PENDING_FLAGS),
                ],
            )?
            .l()?;
        Ok(Some(pending))
    }

    /// The lock screen's stand-in: the alerts icon and [`channel_name`], no
    /// sender and no text.
    fn public_version<'local>(
        env: &mut Env<'local>,
        context: &JObject<'_>,
        channel_id: &jni::objects::JString<'_>,
        icon: i32,
    ) -> jni::errors::Result<JObject<'local>> {
        let builder = env.new_object(
            jni_str!("android/app/Notification$Builder"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
            &[JValue::Object(context), JValue::Object(channel_id.as_ref())],
        )?;
        env.call_method(
            &builder,
            jni_str!("setSmallIcon"),
            jni_sig!("(I)Landroid/app/Notification$Builder;"),
            &[JValue::Int(icon)],
        )?;
        let title = channel_name(env, context)?;
        env.call_method(
            &builder,
            jni_str!("setContentTitle"),
            jni_sig!("(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;"),
            &[JValue::Object(&title)],
        )?;
        env.call_method(
            &builder,
            jni_str!("build"),
            jni_sig!("()Landroid/app/Notification;"),
            &[],
        )?
        .l()
    }

    pub(super) fn post(
        make_channel: bool,
        id: i32,
        (title, body): (&str, &str),
        private: bool,
    ) -> Result<(), JavaError> {
        with_context(|env, context| {
            let manager = manager(env, context)?;
            let channel_id = env.new_string(CHANNEL)?;
            if make_channel {
                let name = channel_name(env, context)?;
                let channel = env.new_object(
                    jni_str!("android/app/NotificationChannel"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/CharSequence;I)V"),
                    &[
                        JValue::Object(channel_id.as_ref()),
                        JValue::Object(&name),
                        JValue::Int(IMPORTANCE_DEFAULT),
                    ],
                )?;
                env.call_method(
                    &manager,
                    jni_str!("createNotificationChannel"),
                    jni_sig!("(Landroid/app/NotificationChannel;)V"),
                    &[JValue::Object(&channel)],
                )?;
            }
            let icon = env
                .get_static_field(
                    jni_str!("android/R$drawable"),
                    jni_str!("stat_notify_chat"),
                    jni_sig!("I"),
                )?
                .i()?;
            let builder = env.new_object(
                jni_str!("android/app/Notification$Builder"),
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
                &[JValue::Object(context), JValue::Object(channel_id.as_ref())],
            )?;
            let title = env.new_string(title)?;
            let body = env.new_string(body)?;
            env.call_method(
                &builder,
                jni_str!("setSmallIcon"),
                jni_sig!("(I)Landroid/app/Notification$Builder;"),
                &[JValue::Int(icon)],
            )?;
            env.call_method(
                &builder,
                jni_str!("setContentTitle"),
                jni_sig!("(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;"),
                &[JValue::Object(title.as_ref())],
            )?;
            env.call_method(
                &builder,
                jni_str!("setContentText"),
                jni_sig!("(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;"),
                &[JValue::Object(body.as_ref())],
            )?;
            env.call_method(
                &builder,
                jni_str!("setAutoCancel"),
                jni_sig!("(Z)Landroid/app/Notification$Builder;"),
                &[JValue::Bool(true)],
            )?;
            // A private one, on a secure lock screen: that an alert came, not
            // who sent it or what it says (the public version, the channel's
            // name alone). Unlocked, the notification is unchanged.
            if private {
                env.call_method(
                    &builder,
                    jni_str!("setVisibility"),
                    jni_sig!("(I)Landroid/app/Notification$Builder;"),
                    &[JValue::Int(VISIBILITY_PRIVATE)],
                )?;
                let public = public_version(env, context, &channel_id, icon)?;
                env.call_method(
                    &builder,
                    jni_str!("setPublicVersion"),
                    jni_sig!("(Landroid/app/Notification;)Landroid/app/Notification$Builder;"),
                    &[JValue::Object(&public)],
                )?;
            }
            if let Some(pending) = tap(env, context)? {
                env.call_method(
                    &builder,
                    jni_str!("setContentIntent"),
                    jni_sig!("(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;"),
                    &[JValue::Object(&pending)],
                )?;
            }
            let notification = env
                .call_method(
                    &builder,
                    jni_str!("build"),
                    jni_sig!("()Landroid/app/Notification;"),
                    &[],
                )?
                .l()?;
            env.call_method(
                &manager,
                jni_str!("notify"),
                jni_sig!("(ILandroid/app/Notification;)V"),
                &[JValue::Int(id), JValue::Object(&notification)],
            )
            .map(drop)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{FIRST_ID, Post, SystemNotices};
    use crate::notify::{Capability, NotifyError};

    #[derive(Debug, Default)]
    struct Recorder {
        posted: Vec<(i32, String, String)>,
        private: Vec<bool>,
        refuse: bool,
    }

    impl Post for Recorder {
        fn post(&mut self, id: i32, title: &str, body: &str, private: bool) -> Result<(), String> {
            if self.refuse {
                return Err("refused".to_owned());
            }
            self.posted.push((id, title.to_owned(), body.to_owned()));
            self.private.push(private);
            Ok(())
        }
    }

    /// A private toast reaches the poster marked private, a plain one not.
    /// Catches the mark lost between the backend and the poster.
    #[test]
    fn the_private_mark_reaches_the_poster() {
        let mut backend = SystemNotices::new(Recorder::default());
        crate::notify::NotifyBackend::show_private(&mut backend, "a", "b").expect("posted");
        crate::notify::NotifyBackend::show(&mut backend, "c", "d").expect("posted");
        assert_eq!(backend.poster.private, [true, false]);
    }

    /// Each toast is its own notification, from id 2 up (1 is the session
    /// service's), wrapping back to 2. Catches a toast replacing the session service's notification
    /// or the previous toast.
    #[test]
    fn each_toast_is_its_own_notification_after_the_service_id() {
        let mut backend = SystemNotices::new(Recorder::default());
        assert_eq!(
            crate::notify::NotifyBackend::capability(&backend),
            Capability::Supported
        );
        crate::notify::NotifyBackend::show(&mut backend, "a", "b").expect("posted");
        crate::notify::NotifyBackend::show(&mut backend, "c", "d").expect("posted");
        let ids: Vec<i32> = backend.poster.posted.iter().map(|p| p.0).collect();
        assert_eq!(ids, [FIRST_ID, FIRST_ID + 1]);
        assert_eq!(FIRST_ID, 2);
        backend.next = i32::MAX;
        crate::notify::NotifyBackend::show(&mut backend, "e", "f").expect("posted");
        crate::notify::NotifyBackend::show(&mut backend, "g", "h").expect("posted");
        let last: Vec<i32> = backend.poster.posted.iter().skip(2).map(|p| p.0).collect();
        assert_eq!(
            last,
            [i32::MAX, FIRST_ID],
            "wraps back past the service's id"
        );
    }

    /// A refusal is the backend's failure, with the system's reason.
    #[test]
    fn a_refused_post_is_a_failure() {
        let mut backend = SystemNotices::new(Recorder {
            refuse: true,
            ..Recorder::default()
        });
        let result = crate::notify::NotifyBackend::show(&mut backend, "a", "b");
        assert!(matches!(result, Err(NotifyError::Failed(why)) if why == "refused"));
    }
}
