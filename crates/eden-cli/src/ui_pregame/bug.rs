//! Eden's bug report over the login screen (where the client runs its network
//! diagnostics). The window is the world's (`eden_ui::game::bug_report`), the
//! archive `crate::bug_report`'s.
//!
//! The click asks the window's host for the frame it presents
//! (`Content::take_screenshot_request`); once that is in, the account and
//! password fields are blacked out of it and the window opens, so the picture
//! never holds either, nor the window itself.

use std::fmt::Write as _;
use std::path::PathBuf;

use eden_platform::Clipboard as _;
use eden_render::Screenshot;
use eden_ui::game::bug_report::{BugAction, BugPlace, BugReportWindow};
use eden_ui::game::screens::login::LoginScreen;
use eden_ui::game::{Notify, Rect, Resources, Tree};

use crate::bug_report::Captured;

/// Bytes a pixel.
const RGBA: usize = 4;
/// A blacked-out pixel.
const BLACK: [u8; RGBA] = [0, 0, 0, u8::MAX];
/// The shot page's invented frame: its size and its grey.
const SHOT_FRAME: [u32; 2] = [640, 400];
const SHOT_GREY: u8 = 96;

/// The report over the login screen.
#[derive(Debug, Default)]
pub(super) struct BugHost {
    /// The link was clicked: the next presented frame is wanted.
    asked: bool,
    window: Option<BugReportWindow>,
    /// The window's clicks since the last frame.
    actions: Vec<BugAction>,
    /// What Save writes.
    captured: Option<Captured>,
    /// The saved archive.
    saved: Option<PathBuf>,
}

impl BugHost {
    /// The link's click; nothing while a report is open.
    pub(super) const fn ask(&mut self) {
        self.asked = self.window.is_none();
    }

    /// Whether a frame's picture is wanted, once.
    pub(super) fn take_asked(&mut self) -> bool {
        std::mem::take(&mut self.asked)
    }

    /// The window over `shot`, the presented frame of `login`.
    pub(super) fn open(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        login: &LoginScreen,
        mut shot: Result<Screenshot, String>,
    ) {
        if self.window.is_some() {
            return;
        }
        let per_unit = tree.scale().px_per_unit;
        if let Ok(shot) = shot.as_mut() {
            for field in [login.account, login.password] {
                if let Some(rect) = tree.abs_rect(field) {
                    black_out(shot, rect, per_unit);
                }
            }
        }
        let frame = shot.as_ref().ok().map(|s| (s.rgba.as_slice(), s.extent));
        self.window = Some(BugReportWindow::open(tree, res, BugPlace::Login, frame));
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let stamp = crate::triage::stamp(unix_ms);
        self.captured = Some(Captured {
            text: report_text(&stamp, shot.as_ref().ok().map(|s| s.extent), per_unit),
            stamp,
            ui: shot,
            scene: Err("the login screen has no map".to_owned()),
            mark: None,
            login: true,
        });
    }

    /// The shot page: the window over an invented grey frame.
    pub(super) fn open_shot(&mut self, tree: &mut Tree, res: &mut Resources) {
        let [w, h] = SHOT_FRAME;
        let pixels = usize::try_from(w.saturating_mul(h)).unwrap_or(0);
        let rgba = [SHOT_GREY, SHOT_GREY, SHOT_GREY, u8::MAX].repeat(pixels);
        let frame = Some((rgba.as_slice(), SHOT_FRAME));
        self.window = Some(BugReportWindow::open(tree, res, BugPlace::Login, frame));
    }

    /// The window's clicks and close box; `true` when `n` was one.
    pub(super) fn notify(&mut self, n: Notify) -> bool {
        let Some(w) = self.window.as_ref().filter(|w| w.owns(n)) else {
            return false;
        };
        self.actions.extend(w.notify(n));
        true
    }

    /// After a frame's input: what the clicks asked for.
    pub(super) fn frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        for action in std::mem::take(&mut self.actions) {
            match action {
                BugAction::Save => self.save(tree),
                BugAction::OpenFolder => {
                    if let Some(path) = self.saved.as_deref() {
                        crate::bug_report::open_folder(path);
                    }
                }
                BugAction::CopyPath => {
                    if let Some(path) = self.saved.as_ref() {
                        eden_platform::SystemClipboard::new().write(path.display().to_string());
                    }
                }
                BugAction::Closed => self.close(tree, res),
                // No map: the window offers no Mark the spot.
                BugAction::Mark | BugAction::MarkDone => {}
            }
        }
    }

    /// Save: the archive in the captures folder, and the window told.
    fn save(&mut self, tree: &mut Tree) {
        let (Some(w), Some(captured)) = (self.window.as_mut(), self.captured.as_ref()) else {
            return;
        };
        let (note, opt) = (w.note(tree), w.opt_ins(tree));
        match crate::bug_report::save_ticked(&note, opt, captured) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned());
                w.set_saved(tree, &name);
                self.saved = Some(path);
            }
            Err(error) => w.set_failed(tree, &error),
        }
    }

    /// Closes the window and forgets the report.
    pub(super) fn close(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.take() {
            w.close(tree, res);
        }
        *self = Self::default();
    }
}

/// The report's text after the machine's section
/// (`crate::bug_report::machine`): the window (`extent` pixels, when a frame
/// was read).
fn report_text(stamp: &str, extent: Option<[u32; 2]>, per_unit: f32) -> String {
    let mut out = String::from("=== eden login screen -- bug report ===\n");
    let _ = writeln!(out, "stamp    {stamp} (UTC)");
    if let Some([w, h]) = extent {
        let _ = writeln!(
            out,
            "window   {w}x{h} physical pixels, {per_unit} pixels per unit"
        );
    }
    out.push_str("shot     the account and password fields are blacked out\n");
    out
}

/// `rect` (units, `per_unit` pixels each) of `shot` painted black, its edge
/// pixels included.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a window's pixels, clamped to it"
)]
fn black_out(shot: &mut Screenshot, rect: Rect, per_unit: f32) {
    let [width, height] = shot.extent;
    let from = |v: f32| (v * per_unit).floor().max(0.0) as u32;
    let to = |v: f32, side: u32| ((v * per_unit).ceil().max(0.0) as u32).min(side);
    let (left, right) = (from(rect.x), to(rect.x + rect.w, width));
    let at = |x: u32, y: u32| {
        let pixel = u64::from(y)
            .saturating_mul(u64::from(width))
            .saturating_add(u64::from(x));
        usize::try_from(pixel)
            .unwrap_or(usize::MAX)
            .saturating_mul(RGBA)
    };
    for y in from(rect.y)..to(rect.y + rect.h, height) {
        if let Some(row) = shot.rgba.get_mut(at(left, y)..at(right.max(left), y)) {
            for pixel in row.as_chunks_mut::<RGBA>().0 {
                pixel.copy_from_slice(&BLACK);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]

    use super::super::tests::{res, tree};
    use super::super::{Content, PregameContent, PregameEvent, Screen};
    use super::{BLACK, RGBA, Screenshot, report_text};
    use eden_ui::game::Notify;

    const WHITE: u8 = u8::MAX;
    const EXTENT: [u32; 2] = [1280, 800];

    fn white() -> Screenshot {
        Screenshot {
            extent: EXTENT,
            rgba: vec![WHITE; 1280 * 800 * RGBA],
        }
    }

    /// Network Diagnostics asks for one frame, and the report opens over it
    /// with every pixel of the account and password fields black and the rest
    /// as it was; a click of its close box ends it. Catches the typed account
    /// left in the picture, a whole frame blacked out, and a window that cannot
    /// be opened twice.
    #[test]
    fn the_link_opens_the_report_without_the_account_or_password() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
        let login = *content.ui.login().unwrap();
        let [_, _, diag, _] = login.links;
        assert!(!content.take_screenshot_request());
        content.on_notify(&mut tree, &mut res, Notify::Activated(diag));
        assert!(content.take_screenshot_request());
        assert!(!content.take_screenshot_request(), "once");
        content.screenshot(&mut tree, &mut res, Ok(white()));
        let shot = content.bug.captured.as_ref().unwrap().ui.as_ref().unwrap();
        let k = tree.scale().px_per_unit;
        let pixel = |x: f32, y: f32| {
            let at = (y as usize * 1280 + x as usize) * RGBA;
            shot.rgba[at..at + RGBA].to_vec()
        };
        for field in [login.account, login.password] {
            let r = tree.abs_rect(field).unwrap();
            for (x, y) in [
                (r.x, r.y),
                (r.x + r.w * 0.5, r.y + r.h * 0.5),
                (r.x + r.w - 0.5, r.y + r.h - 0.5),
            ] {
                assert_eq!(pixel(x * k, y * k), BLACK, "{x} {y}");
            }
        }
        assert_eq!(pixel(1.0, 1.0), [WHITE; RGBA], "the rest stays");
        content.decide(PregameEvent::BugReport);
        assert!(!content.take_screenshot_request(), "one is open");
        content.bug.actions.push(super::BugAction::Closed);
        content.bug.frame(&mut tree, &mut res);
        assert!(content.bug.window.is_none() && content.bug.captured.is_none());
        content.decide(PregameEvent::BugReport);
        assert!(content.take_screenshot_request(), "again");
    }

    /// A frame that could not be read still opens the report; another screen
    /// closes it. Catches a link that does nothing there, and a report left
    /// over the character select.
    #[test]
    fn a_report_opens_without_a_picture_and_ends_with_its_screen() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
        content.screenshot(&mut tree, &mut res, Err("no frame".to_owned()));
        assert!(content.bug.window.is_some());
        content.switch(&mut tree, &mut res, Screen::CharSelect);
        assert!(content.bug.window.is_none());
        content.screenshot(&mut tree, &mut res, Ok(white()));
        assert!(content.bug.window.is_none(), "not over another screen");
    }

    /// The report names the window and says the fields are out.
    #[test]
    fn the_report_names_the_window_and_the_blacked_out_fields() {
        let text = report_text("20261216_000000_000", Some(EXTENT), 1.0);
        assert!(text.contains("1280x800"), "{text}");
        assert!(text.contains("blacked out"), "{text}");
    }
}
