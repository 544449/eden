//! GWToolbox's window title and taskbar flash on the shell's one
//! window (`eden_client::qol::attention`): the world UI says what it saw
//! (`eden_base::world_types::QolWindowInput`), this applies it through
//! `eden_platform::WindowTarget`'s two calls.
//!
//! - The title follows the character's name while the switch is on, set
//!   only when it changes; with the switch off it is the window's own
//!   (GWToolbox leaves its last title). Nothing changes while the screens are
//!   up, as GWToolbox keeps the last name at character select.
//! - A flash is asked for once per frame with a cause; the platform does
//!   nothing while the window is active.
//! - A focus (`WindowTarget::focus`) once per frame
//!   with a focus cause (zoning into an explorable area, a trade), after
//!   the flash as GWToolbox calls them; the launch's is the platform's
//!   ([`focus_on_launch`]).
//!
//! The shell's causes: zoning (a map shown: the first world, every
//! redirect; GWToolbox's `OnMapTravel` on `GameSrvTransfer`) and the
//! cinematic (GWToolbox's `OnCinematic` on `StoC 256`, the client's
//! activate-chain message; Eden's `CinematicMessage::ActivateChain`).
//!
//! Source: GWToolbox++ `GameSettings.cpp` 78–91, 2352–2372 (`origin/dev`
//! `090f4ef59`, MIT).

use eden_client::qol::attention::window_title;
use eden_link::game::CinematicMessage;

use eden_base::world_types::QolWindowInput;

/// The two window calls (a seam for the tests).
pub trait WindowCalls {
    /// `Window::set_title`.
    fn set_title(&self, title: &str);
    /// `WindowTarget::request_attention`.
    fn request_attention(&self);
    /// `WindowTarget::focus` (GWToolbox's `FocusWindow`).
    /// A seam that does not bring windows forward needs none.
    fn focus(&self) {}
    /// `WindowTarget::resize` (GWToolbox's `/resize`).
    fn resize(&self, _width: i32, _height: i32) {}
}

impl WindowCalls for eden_platform::WindowTarget {
    fn set_title(&self, title: &str) {
        Self::set_title(self, title);
    }

    fn request_attention(&self) {
        Self::request_attention(self);
    }

    fn focus(&self) {
        Self::focus(self);
    }

    fn resize(&self, width: i32, height: i32) {
        Self::resize(self, width, height);
    }
}

/// GWToolbox's `focus_window_on_launch` as the prefs
/// file holds it (on without a file, and in a test build), read when a
/// window opens (`eden_platform::WindowConfig::focus_on_launch`).
pub fn focus_on_launch() -> bool {
    use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
    let prefs = eden_base::prefs::store()
        .and_then(|p| eden_base::prefs::read_text(&p))
        .map_or_else(OptionsPrefs::new, |text| OptionsPrefs::decode(&text).0);
    prefs.get(PrefId::Eden(EdenPref::FocusLaunch)) != 0
}

/// What the window last showed.
#[derive(Debug, Default)]
pub struct QolWindow {
    /// The title last set (none yet: the window's own).
    shown: Option<String>,
}

impl QolWindow {
    /// One frame: the world's input (`None` while the screens are up) onto
    /// `window`; `default` is the window's own title. `tags`
    /// are the desktop notifications' title tags
    /// (`crate::toast_window::ToastWindow::title_tags`), around the title.
    pub fn follow(
        &mut self,
        window: Option<&impl WindowCalls>,
        default: &str,
        input: Option<QolWindowInput>,
        tags: &eden_client::qol::toast::TitleTags,
    ) {
        let (Some(window), Some(input)) = (window, input) else {
            return;
        };
        let title = tags.title(&window_title(
            input.title_on,
            input.name.as_deref(),
            default,
        ));
        if self.shown.as_deref() != Some(title.as_str()) {
            window.set_title(&title);
            self.shown = Some(title);
        }
        if input.flash {
            window.request_attention();
        }
        // GWToolbox's `FocusWindow` after its `FlashWindow`.
        if input.focus {
            window.focus();
        }
        // `/resize` (`CmdResize`'s `MoveWindow`).
        if let Some((width, height)) = input.resize {
            window.resize(width, height);
        }
    }
}

/// GWToolbox's cinematic flash cause: a `256` among `messages`.
pub fn cinematic_cause(messages: &[CinematicMessage]) -> bool {
    messages
        .iter()
        .any(|m| matches!(m, CinematicMessage::ActivateChain { .. }))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use eden_link::game::CinematicMessage;

    use super::{QolWindow, WindowCalls, cinematic_cause};
    use eden_base::world_types::QolWindowInput;

    #[derive(Default)]
    struct Fake {
        titles: RefCell<Vec<String>>,
        flashes: Cell<u32>,
        focuses: Cell<u32>,
        resizes: RefCell<Vec<(i32, i32)>>,
    }

    impl WindowCalls for Fake {
        fn set_title(&self, title: &str) {
            self.titles.borrow_mut().push(title.to_owned());
        }

        fn request_attention(&self) {
            self.flashes.set(self.flashes.get().saturating_add(1));
        }

        fn focus(&self) {
            self.focuses.set(self.focuses.get().saturating_add(1));
        }

        fn resize(&self, width: i32, height: i32) {
            self.resizes.borrow_mut().push((width, height));
        }
    }

    /// `/resize` reaches the window once, on the frame that carries
    /// it, and never while the screens are up. Catches the call dropped or
    /// repeated.
    #[test]
    fn a_resize_is_applied_once_on_its_frame() {
        let fake = Fake::default();
        let mut w = QolWindow::default();
        let tags = eden_client::qol::toast::TitleTags::default();
        let sized = QolWindowInput {
            resize: Some((1024, 768)),
            ..input(false, None, false)
        };
        w.follow(Some(&fake), "Eden", Some(sized.clone()), &tags);
        w.follow(Some(&fake), "Eden", Some(input(false, None, false)), &tags);
        w.follow(None::<&Fake>, "Eden", Some(sized), &tags);
        assert_eq!(*fake.resizes.borrow(), [(1024, 768)]);
    }

    fn input(title_on: bool, name: Option<&str>, flash: bool) -> QolWindowInput {
        QolWindowInput {
            title_on,
            name: name.map(|n| n.encode_utf16().collect()),
            flash,
            focus: false,
            resize: None,
        }
    }

    /// A focus is asked for exactly on the frames whose
    /// input carries one, and never while the screens are up. Catches the focus
    /// call dropped or made every frame.
    #[test]
    fn the_window_comes_forward_only_with_a_focus_cause() {
        let fake = Fake::default();
        let mut w = QolWindow::default();
        let tags = eden_client::qol::toast::TitleTags::default();
        w.follow(Some(&fake), "Eden", Some(input(false, None, false)), &tags);
        assert_eq!(fake.focuses.get(), 0);
        let focus = QolWindowInput {
            focus: true,
            ..input(false, None, false)
        };
        w.follow(Some(&fake), "Eden", Some(focus.clone()), &tags);
        assert_eq!(fake.focuses.get(), 1);
        w.follow(Some(&fake), "Eden", None, &tags);
        w.follow(None::<&Fake>, "Eden", Some(focus), &tags);
        assert_eq!(fake.focuses.get(), 1);
        assert_eq!(fake.flashes.get(), 0, "a focus is not a flash");
    }

    /// The title is set once per change, follows the switch, and nothing
    /// happens while the screens are up; a flash is asked for per frame
    /// with a cause.
    #[test]
    fn the_title_follows_the_name_and_the_flash_its_causes() {
        let fake = Fake::default();
        let mut w = QolWindow::default();
        // No desktop-notification title tags here.
        let tags = eden_client::qol::toast::TitleTags::default();
        w.follow(
            Some(&fake),
            "Eden",
            Some(input(true, Some("Ann Example"), false)),
            &tags,
        );
        w.follow(
            Some(&fake),
            "Eden",
            Some(input(true, Some("Ann Example"), true)),
            &tags,
        );
        w.follow(Some(&fake), "Eden", None, &tags);
        w.follow(
            Some(&fake),
            "Eden",
            Some(input(false, Some("Ann Example"), false)),
            &tags,
        );
        assert_eq!(*fake.titles.borrow(), ["Ann Example", "Eden"]);
        assert_eq!(fake.flashes.get(), 1);
        let bo = Some(input(true, Some("Bo"), true));
        w.follow(None::<&Fake>, "Eden", bo, &tags);
        assert_eq!(fake.flashes.get(), 1);
    }

    #[test]
    fn only_a_256_is_the_cinematic_cause() {
        assert!(cinematic_cause(&[
            CinematicMessage::Play,
            CinematicMessage::ActivateChain { chain: 1 },
        ]));
        assert!(!cinematic_cause(&[
            CinematicMessage::Play,
            CinematicMessage::Terminate
        ]));
    }
}
