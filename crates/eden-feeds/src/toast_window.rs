//! GWToolbox's desktop notifications on the shell's
//! one window. The world says which triggers came up
//! (`eden_base::world_types::ToastInput`); this reads the window's state
//! (focused, in the background, minimised), asks `eden_client::qol::toast`
//! what each trigger does, shows the toasts through
//! `eden_platform::notify::Notifier` (built for the window on the first
//! toast) and flashes the taskbar once per frame that asked.
//!
//! A toast with the same title and body as the last one under that title is
//! not shown again (`ToastLog`); a map change forgets "Party Ready"
//! (`OnMapChange` → `DismissToast`, [`ToastWindow::zoned`]). A failed or
//! unsupported notification is reported once, without its text.
//!
//! The resurrection is this window's to see: the controlled agent's dead
//! bit from frame to frame (`LifeWatch`), watched even without a window.
//!
//! **The window title has one owner, `crate::qol_window::QolWindow`.** This
//! keeps the title tags (`TitleTags`: pushed by a trigger's outcome, cleared
//! while the window is focused, GWToolbox's `WM_ACTIVATE`) and hands them to
//! it ([`ToastWindow::title_tags`]); it decorates the title it would set
//! (the character's name or the window's own) with them, so
//! `"(PM) Ann Example"`, as GWToolbox prefixes whatever title the window
//! has. The shell runs this first each frame.
//!
//! Source: GWToolbox++ `ToastNotifications.cpp` (`origin/dev`
//! `090f4ef59`), through `qol::toast`.

use eden_client::eden_text::{self, EdenText};
use eden_client::qol::toast::{LifeWatch, TitleTags, ToastLog, ToastText, Trigger, WindowState};
use eden_client::ui_strings::Language;
use eden_platform::notify::{Notifier, NotifyError, Unsupported};

use eden_base::world_types::ToastInput;

/// The window calls a toast needs (a seam for the tests).
pub trait ToastCalls {
    /// `(focused, minimised)`.
    fn focus_state(&self) -> (bool, bool);
    /// The taskbar flash.
    fn request_attention(&self);
    /// This OS's notifier for the window.
    fn notifier(&self) -> Notifier;
}

impl ToastCalls for eden_platform::WindowTarget {
    fn focus_state(&self) -> (bool, bool) {
        Self::focus_state(self)
    }

    fn request_attention(&self) {
        Self::request_attention(self);
    }

    fn notifier(&self) -> Notifier {
        Notifier::for_window(self)
    }
}

/// The notifier and the toasts shown.
#[derive(Debug, Default)]
pub struct ToastWindow {
    notifier: Option<Notifier>,
    log: ToastLog,
    /// A failure was reported (once per run).
    reported: bool,
    /// The window-title tags (the title is `QolWindow`'s).
    tags: TitleTags,
    /// The controlled agent's dead bit.
    life: LifeWatch,
    /// A map was shown since the last frame.
    zoned: bool,
}

/// GWToolbox's window state from `(focused, minimised)`: `IsIconic` first.
const fn state((focused, minimised): (bool, bool)) -> WindowState {
    if minimised {
        WindowState::Minimised
    } else if focused {
        WindowState::Focused
    } else {
        WindowState::Background
    }
}

/// A toast line in `language`.
fn render(text: &ToastText, language: Language) -> String {
    match text {
        ToastText::Eden(t) => eden_text::resolve(*t, None, language),
        ToastText::Runtime(s) => s.clone(),
    }
}

/// The Options' test notification's outcome line: sent, or why it was not
/// (the backend's reason), or a failure with the OS's words after
/// [`EdenText::ToastTestFailed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestLine {
    /// One of Eden's texts.
    Text(EdenText),
    /// The failure line's text and the OS's words.
    Failed(String),
}

impl TestLine {
    /// The line for `outcome`.
    pub fn of(outcome: &Result<(), NotifyError>) -> Self {
        match outcome {
            Ok(()) => Self::Text(EdenText::ToastTestSent),
            Err(NotifyError::Unsupported(why)) => Self::Text(match why {
                Unsupported::NoBackend => EdenText::ToastTestNoBackend,
                Unsupported::NoWindow => EdenText::ToastTestNoWindow,
                Unsupported::NoNotifySend => EdenText::ToastTestNoNotifySend,
            }),
            Err(NotifyError::Failed(error)) => Self::Failed(error.clone()),
        }
    }

    /// The line in `language`.
    pub fn render(&self, language: Language) -> String {
        match self {
            Self::Text(t) => eden_text::resolve(*t, None, language),
            Self::Failed(error) => format!(
                "{} {error}",
                eden_text::resolve(EdenText::ToastTestFailed, None, language)
            ),
        }
    }
}

impl ToastWindow {
    /// The Options' "Send test notification" (**OURS**): one toast through
    /// the live backend, whatever the rules, the log and the window state
    /// say; without a window, [`Unsupported::NoWindow`].
    ///
    /// # Errors
    ///
    /// The backend's [`NotifyError`].
    pub fn test(
        &mut self,
        window: Option<&impl ToastCalls>,
        language: Language,
    ) -> Result<(), NotifyError> {
        let Some(window) = window else {
            return Err(NotifyError::Unsupported(Unsupported::NoWindow));
        };
        let notifier = self.notifier.get_or_insert_with(|| window.notifier());
        let title = render(&ToastText::Eden(EdenText::ToastTestTitle), language);
        let body = render(&ToastText::Eden(EdenText::ToastTestBody), language);
        notifier.show(&title, &body, false)
    }

    /// A map was shown (the shell's zoning, GWToolbox's `OnMapChange`).
    pub fn zoned(&mut self) {
        self.zoned = true;
    }

    /// The title tags for `QolWindow` to show.
    pub fn title_tags(&self) -> &TitleTags {
        &self.tags
    }

    /// One frame's triggers onto `window`; Eden's texts in `language`.
    pub fn follow(
        &mut self,
        window: Option<&impl ToastCalls>,
        language: Language,
        input: &ToastInput,
    ) {
        let rez = self.life.observe(input.me);
        if std::mem::take(&mut self.zoned) {
            let title = render(&ToastText::Eden(EdenText::ToastPartyReady), language);
            self.log.forget(&title);
        }
        let Some(window) = window else {
            return;
        };
        let state = state(window.focus_state());
        if state == WindowState::Focused {
            self.tags.clear();
        }
        let events = input
            .events
            .iter()
            .map(|(t, chat)| (*t, chat.as_ref()))
            .chain(rez.then_some((Trigger::Resurrected, None)));
        let mut flash = false;
        for (trigger, chat) in events {
            let out = input.prefs.outcome(trigger, state, input.instance, chat);
            flash |= out.flash;
            if let Some(tag) = out.tag {
                self.tags.push(tag);
            }
            let Some(toast) = out.toast else {
                continue;
            };
            let (title, body) = (
                render(&toast.title, language),
                render(&toast.body, language),
            );
            if !self.log.admit(&title, &body) {
                continue;
            }
            let notifier = self.notifier.get_or_insert_with(|| window.notifier());
            if let Err(error) = notifier.show(&title, &body, toast.private)
                && !std::mem::replace(&mut self.reported, true)
            {
                eden_base::report(&format_args!("desktop notification: {error}"));
            }
        }
        if flash {
            window.request_attention();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::{Arc, Mutex};

    use eden_client::eden_text::EdenText;
    use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
    use eden_client::qol::toast::{ChatBody, ChatText, Instance, ToastPrefs, Trigger};
    use eden_client::ui_strings::Language;
    use eden_platform::notify::{Capability, Notifier, NotifyBackend, NotifyError};

    use super::{ToastCalls, ToastWindow};
    use eden_base::world_types::ToastInput;

    type Shown = Arc<Mutex<Vec<(String, String)>>>;

    #[derive(Debug)]
    struct Recording(Shown);

    impl NotifyBackend for Recording {
        fn capability(&self) -> Capability {
            Capability::Supported
        }

        fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
            self.0
                .lock()
                .map_err(|_| NotifyError::Failed("poisoned".to_owned()))?
                .push((title.to_owned(), body.to_owned()));
            Ok(())
        }
    }

    struct Fake {
        state: (bool, bool),
        flashes: Cell<u32>,
        shown: Shown,
    }

    impl ToastCalls for Fake {
        fn focus_state(&self) -> (bool, bool) {
            self.state
        }

        fn request_attention(&self) {
            self.flashes.set(self.flashes.get().saturating_add(1));
        }

        fn notifier(&self) -> Notifier {
            Notifier::new(Box::new(Recording(Arc::clone(&self.shown))))
        }
    }

    fn input(on: &[EdenPref], events: Vec<(Trigger, Option<ChatBody>)>) -> ToastInput {
        let mut p = OptionsPrefs::new();
        for &pref in on {
            p.set(PrefId::Eden(pref), 1);
        }
        ToastInput {
            prefs: ToastPrefs::from_prefs(&p),
            instance: Instance::Outpost,
            events,
            me: None,
            test: false,
        }
    }

    /// The test notification goes out with every switch off and the window
    /// focused, twice (no log), and says why without a window.
    /// Catches the test held by the rules or the repeat log, or a missing
    /// window not reported.
    #[test]
    fn the_test_notification_ignores_the_rules() {
        let shown = Shown::default();
        let focused = fake((true, false), &shown);
        let mut w = ToastWindow::default();
        let en = Language::ENGLISH;
        assert!(w.test(Some(&focused), en).is_ok());
        assert!(w.test(Some(&focused), en).is_ok());
        let title = eden_client::eden_text::resolve(EdenText::ToastTestTitle, None, en);
        let got = shown.lock().map_or_default(|s| s.clone());
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|(t, _)| *t == title));
        let none = ToastWindow::default().test(None::<&Fake>, en);
        assert_eq!(
            super::TestLine::of(&none),
            super::TestLine::Text(EdenText::ToastTestNoWindow)
        );
        let failed = super::TestLine::of(&Err(NotifyError::Failed("denied".to_owned())));
        assert!(failed.render(en).ends_with(" denied"));
    }

    fn whisper() -> (Trigger, Option<ChatBody>) {
        let text = ChatText {
            sender: "Ann".to_owned(),
            guild: None,
            message: "hi".to_owned(),
        };
        (Trigger::Whisper, Some(ChatBody::Parts(text)))
    }

    fn fake(state: (bool, bool), shown: &Shown) -> Fake {
        Fake {
            state,
            flashes: Cell::new(0),
            shown: Arc::clone(shown),
        }
    }

    /// The resurrection: the controlled agent's dead bit cleared between
    /// two frames raises it once, watched while there is no window too.
    /// Catches a rez missed, raised on a death, or raised twice.
    #[test]
    fn a_cleared_dead_bit_is_the_resurrection() {
        let shown = Shown::default();
        let minimised = fake((false, true), &shown);
        let mut w = ToastWindow::default();
        let on = [EdenPref::ToastResurrected, EdenPref::FlashResurrected];
        let frame = |me| ToastInput {
            me,
            ..input(&on, Vec::new())
        };
        w.follow(None::<&Fake>, Language::ENGLISH, &frame(Some((9, true))));
        w.follow(
            Some(&minimised),
            Language::ENGLISH,
            &frame(Some((9, false))),
        );
        w.follow(
            Some(&minimised),
            Language::ENGLISH,
            &frame(Some((9, false))),
        );
        w.follow(Some(&minimised), Language::ENGLISH, &frame(Some((9, true))));
        let rez =
            eden_client::eden_text::resolve(EdenText::ToastResurrected, None, Language::ENGLISH);
        let titles: Vec<String> = shown
            .lock()
            .map_or_default(|s| s.iter().map(|(t, _)| t.clone()).collect());
        assert_eq!(titles, [rez]);
        assert_eq!(minimised.flashes.get(), 1);
    }

    /// The title tags: pushed by a trigger while unfocused with the switch
    /// on, shown by the title's owner (`QolWindow`) around the title it
    /// sets, cleared when the window is focused. A map change forgets
    /// "Party Ready", so the same ready toast shows in the next map. Catches a
    /// tag lost, shown without the owner's title, kept after focus, or the
    /// ready toast held across a map change.
    #[test]
    fn title_tags_reach_the_qol_title_and_zoning_forgets_ready() {
        use crate::qol_window::{QolWindow, WindowCalls};
        use eden_base::world_types::QolWindowInput;
        #[derive(Default)]
        struct Titles(RefCell<Vec<String>>);
        impl WindowCalls for Titles {
            fn set_title(&self, title: &str) {
                self.0.borrow_mut().push(title.to_owned());
            }
            fn request_attention(&self) {}
        }
        let shown = Shown::default();
        let background = fake((false, false), &shown);
        let focused = fake((true, false), &shown);
        let titles = Titles::default();
        let mut qol = QolWindow::default();
        let mut w = ToastWindow::default();
        let name = || QolWindowInput {
            title_on: true,
            name: Some("Ann Example".encode_utf16().collect()),
            flash: false,
            focus: false,
            resize: None,
        };
        let on = [EdenPref::ToastChangeTitle, EdenPref::ToastEveryoneReady];
        let ready = || input(&on, vec![(Trigger::EveryoneReady, None)]);
        w.follow(Some(&background), Language::ENGLISH, &ready());
        qol.follow(Some(&titles), "Eden", Some(name()), w.title_tags());
        w.follow(Some(&background), Language::ENGLISH, &ready());
        qol.follow(Some(&titles), "Eden", Some(name()), w.title_tags());
        w.zoned();
        w.follow(Some(&background), Language::ENGLISH, &ready());
        w.follow(Some(&focused), Language::ENGLISH, &input(&on, Vec::new()));
        qol.follow(Some(&titles), "Eden", Some(name()), w.title_tags());
        assert_eq!(
            *titles.0.borrow(),
            ["(Ready) Ann Example", "(2) Ann Example", "Ann Example"]
        );
        assert_eq!(shown.lock().map_or_default(|s| s.len()), 2);
    }

    /// The window state decides (GWToolbox's defaults: not while focused); a
    /// toast goes out once through the notifier with its translated text,
    /// a repeat is held, and one flash per frame. Catches a toast while
    /// focused, Eden's text untranslated, a repeat shown, or a flash per
    /// trigger.
    #[test]
    fn toasts_follow_the_window_state_and_are_not_repeated() {
        let shown = Shown::default();
        let fake = |state| Fake {
            state,
            flashes: Cell::new(0),
            shown: Arc::clone(&shown),
        };
        let mut w = ToastWindow::default();
        let focused = fake((true, false));
        w.follow(
            Some(&focused),
            Language::ENGLISH,
            &input(&[], vec![whisper()]),
        );
        assert_eq!(focused.flashes.get(), 0);
        assert!(shown.lock().is_ok_and(|s| s.is_empty()));
        let background = fake((false, false));
        let events = vec![whisper(), whisper()];
        w.follow(Some(&background), Language::ENGLISH, &input(&[], events));
        assert_eq!(background.flashes.get(), 1, "one flash per frame");
        let minimised = fake((false, true));
        let german = Language(3);
        w.follow(
            Some(&minimised),
            german,
            &input(&[EdenPref::ToastInvite], vec![(Trigger::Invite, None)]),
        );
        let shown = shown.lock().map_or_default(|s| s.clone());
        let invite = (
            eden_client::eden_text::resolve(
                eden_client::eden_text::EdenText::ToastPartyInvite,
                None,
                german,
            ),
            eden_client::eden_text::resolve(
                eden_client::eden_text::EdenText::ToastInviteBody,
                None,
                german,
            ),
        );
        assert_eq!(shown, [("Ann".to_owned(), "hi".to_owned()), invite]);
    }
}
