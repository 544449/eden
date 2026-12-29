//!GWToolbox's
//! Audio Settings (`Modules/AudioSettings.cpp` d67747b9b `DrawSettings`
//! 320-363) as a window of the client's controls: the "Blocked In-Game
//! Sounds" heading and a row per blocked file, then the "In-Game Sound Log"
//! heading, "Clear Logged Sounds" and a row per logged file. A row is the
//! file id, a "Block" check box (ticked: blocked; GWToolbox: a Block /
//! Unblock button), then one Play / Stop button.
//!
//! **OURS**, recorded: GWToolbox's headings are `ImGui` collapsing headers;
//! here they are the Options pages' heading labels, always open. Play / Stop
//! is Eden's (GWToolbox has none): one button per row showing Font
//! Awesome's play (U+F04B), or stop (U+F04D) on the row playing
//! (`main_window::icons::Glyph`, Eden's bundled `fa-solid-900.ttf`, as
//! GWToolbox's icon buttons); Play hears the file even while blocked.
//!
//! Source: layout and labels from GWToolbox++ `AudioSettings.cpp`.

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::main_window::icons::{GLYPHS_KEY, Glyph, stage_glyphs};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenAudioSettings";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// A form row and the step between rows.
const LINE_H: Unit = 32.0;
const PITCH: Unit = LINE_H + super::form::BUTTON_STACK_GAP;
const GAP: Unit = super::form::ROW_GAP;
/// The id column, the check box's and a button's widths (**OURS**).
const ID_W: Unit = 120.0;
const CHECK_W: Unit = 110.0;
/// The Play / Stop button's width (**OURS**: an icon button, a little wider
/// than tall).
const TOGGLE_W: Unit = 52.0;
/// The glyph's side, a share of the button body's height (**OURS**).
const GLYPH_SHARE: Unit = 0.62;
/// "Clear Logged Sounds"' width (**OURS**).
const CLEAR_W: Unit = 220.0;
/// The client width: a row and the scroll bar (**OURS**).
pub const WIDTH: Unit =
    GAP * 4.0 + ID_W + CHECK_W + TOGGLE_W + super::widgets::scroll_bar::BAR_WIDTH;
/// The most client height shown before the body scrolls (**OURS**).
pub const HEIGHT: Unit = 520.0;
/// The least of the body shown on a small screen.
const MIN_VISIBLE: Unit = 160.0;

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioView {
    /// The blocked files.
    pub blocked: Vec<u32>,
    /// The logged files, each with whether it is blocked.
    pub logged: Vec<(u32, bool)>,
    /// The file a Play started, while it plays.
    pub playing: Option<u32>,
}

impl AudioView {
    /// The rows a rebuild depends on.
    fn shape(&self) -> (Vec<u32>, Vec<u32>) {
        (
            self.blocked.clone(),
            self.logged.iter().map(|&(id, _)| id).collect(),
        )
    }

    /// Every row, blocked first: its file and check.
    fn rows(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        self.blocked
            .iter()
            .map(|&id| (id, true))
            .chain(self.logged.iter().copied())
    }
}

/// What a click asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioAction {
    /// The close box.
    Closed,
    /// A file's "Block" ticked (`true`) or unticked.
    Block(u32, bool),
    /// A file's Play.
    Play(u32),
    /// Stop.
    Stop,
    /// "Clear Logged Sounds".
    Clear,
}

/// One row's frames: the check box, Play / Stop.
#[derive(Clone, Copy, Debug)]
struct Row {
    id: u32,
    check: FrameId,
    toggle: FrameId,
}

/// The client's button with Font Awesome's play, or stop while its file plays,
/// centred on its body; its tip names it.
#[derive(Debug)]
struct PlayToggle {
    button: Button,
    playing: bool,
}

impl PlayToggle {
    fn new(playing: bool) -> Self {
        let mut t = Self {
            button: Button::new(
                LabelText::Authored(RichText::from_text("")),
                TextSource::Runtime,
                ButtonSkin::Standard,
            ),
            playing: !playing,
        };
        t.set_playing(playing);
        t
    }

    fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        let text = if playing {
            EdenText::AudioStop
        } else {
            EdenText::AudioPlay
        };
        self.button
            .set_tip(Some(StringKey::Eden { text, num: None }));
    }
}

/// The glyph's square in button body `body`: [`GLYPH_SHARE`] of its height,
/// centred, on whole device pixels at `px_per_unit`.
fn glyph_rect(body: Rect, px_per_unit: f32) -> Rect {
    let k = px_per_unit.max(f32::EPSILON);
    let side = (body.h * GLYPH_SHARE * k).round().max(1.0);
    let x = (body.x * k + (body.w * k - side) * 0.5).round();
    let y = (body.y * k + (body.h * k - side) * 0.5).round();
    Rect::new(x / k, y / k, side / k, side / k)
}

impl Control for PlayToggle {
    fn kind(&self) -> &'static str {
        "audio_play_toggle"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
        stage_glyphs(res);
        let glyph = if self.playing {
            Glyph::Stop
        } else {
            Glyph::Play
        };
        let at = glyph_rect(
            super::toolbox::button_body(view.rect),
            view.scale.px_per_unit,
        );
        super::skin::image(
            out,
            res,
            GLYPHS_KEY,
            Some(glyph.cell()),
            at,
            view.scale,
            [0xf0, 0xf0, 0xf0, 0xff],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}

/// The open window.
#[derive(Debug)]
pub struct AudioWindow {
    /// The window.
    pub window: FrameId,
    body: FrameId,
    all: Vec<FrameId>,
    rows: Vec<Row>,
    clear: Option<FrameId>,
    view: AudioView,
}

/// The body's height for `view`: two headings, Clear, the rows; the last
/// row at its full
/// [`LINE_H`] (rows step [`PITCH`], less than a row: the form's controls
/// overlap their borders).
#[allow(clippy::cast_precision_loss, reason = "a few thousand rows at most")]
fn body_height(view: &AudioView) -> Unit {
    let rows = 3usize
        .saturating_add(view.blocked.len())
        .saturating_add(view.logged.len());
    GAP.mul_add(2.0, rows.saturating_sub(1) as Unit * PITCH + LINE_H)
}

impl AudioWindow {
    /// Opens it over `view`, at its saved place (else centred), cut to the
    /// screen (its body scrolls).
    pub fn open(tree: &mut Tree, view: &AudioView) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        // Its default size whatever the rows (GWToolbox's first-use size):
        // only "Auto Size" fits it to them.
        let visible = [
            WIDTH.min((screen.w - left - right).max(MIN_VISIBLE)),
            HEIGHT.min((screen.h - top - bottom).max(MIN_VISIBLE)),
        ];
        let (w, h) = (left + visible[0] + right, top + visible[1] + bottom);
        let rect = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        // A GWToolbox-style window: it resizes both ways; the rows keep their
        // width, so the least width is the one it opens at.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::AudioTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [w, top + MIN_VISIBLE.min(visible[1]) + bottom],
            FRAME_NAME,
        );
        // Anchored to every edge: the body follows a resize and scrolls.
        let outer = Rect::new(0.0, 0.0, visible[0], visible[1]);
        let mut scroll = ScrollView::new(body_height(view));
        scroll.fit(outer);
        let body = tree.add_anchored(
            window,
            FrameSpec::new(outer, Box::new(scroll)),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(body, true);
        super::toolbox::place(tree, window, super::toolbox::key::AUDIO);
        tree.raise_top_level(window);
        let mut a = Self {
            window,
            body,
            all: Vec::new(),
            rows: Vec::new(),
            clear: None,
            view: view.clone(),
        };
        a.build(tree);
        a
    }

    /// Adds `c` at `r` in the body.
    fn put(&mut self, tree: &mut Tree, r: Rect, c: Box<dyn Control>) -> FrameId {
        let id = tree.add(self.body, FrameSpec::new(r, c));
        self.all.push(id);
        id
    }

    /// A heading label (the Options pages' style).
    fn heading(&mut self, tree: &mut Tree, y: Unit, text: EdenText) {
        let w = WIDTH - 2.0 * GAP - super::widgets::scroll_bar::BAR_WIDTH;
        let id = self.put(
            tree,
            Rect::new(GAP, y, w, LINE_H),
            Box::new(Label::new(
                LabelText::eden(text),
                TextSource::Runtime,
                super::options::HEADER_STYLE,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            )),
        );
        tree.set_mouse_enabled(id, false);
    }

    /// One file's row at `y`.
    fn row(&mut self, tree: &mut Tree, y: Unit, (id, blocked): (u32, bool)) {
        let label = self.put(
            tree,
            Rect::new(GAP, y, ID_W, LINE_H),
            Box::new(Label::new(
                LabelText::Authored(RichText::from_text(&id.to_string())),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            )),
        );
        tree.set_mouse_enabled(label, false);
        let mut x = GAP * 2.0 + ID_W;
        let check = self.put(
            tree,
            Rect::new(x, y, CHECK_W, LINE_H),
            Box::new(CheckBox::new(
                LabelText::eden(EdenText::AudioBlock),
                TextSource::Runtime,
                blocked,
            )),
        );
        x += CHECK_W + GAP;
        let toggle = self.put(
            tree,
            Rect::new(x, y, TOGGLE_W, LINE_H),
            Box::new(PlayToggle::new(self.view.playing == Some(id))),
        );
        self.rows.push(Row { id, check, toggle });
    }

    fn build(&mut self, tree: &mut Tree) {
        let view = self.view.clone();
        let mut y = GAP;
        self.heading(tree, y, EdenText::AudioBlocked);
        y += PITCH;
        for &id in &view.blocked {
            self.row(tree, y, (id, true));
            y += PITCH;
        }
        self.heading(tree, y, EdenText::AudioLog);
        y += PITCH;
        let clear = self.put(
            tree,
            Rect::new(GAP, y, CLEAR_W, LINE_H),
            Box::new(Button::new(
                LabelText::eden(EdenText::AudioClear),
                TextSource::Runtime,
                ButtonSkin::Standard,
            )),
        );
        self.clear = Some(clear);
        y += PITCH;
        for &row in &view.logged {
            self.row(tree, y, row);
            y += PITCH;
        }
    }

    /// Shows `view`: other rows rebuild the body; otherwise each check and
    /// Play / Stop takes its state.
    pub fn update(&mut self, tree: &mut Tree, view: &AudioView) {
        if *view == self.view {
            return;
        }
        let rebuild = view.shape() != self.view.shape();
        self.view = view.clone();
        if rebuild {
            for id in std::mem::take(&mut self.all) {
                tree.remove(id);
            }
            self.rows.clear();
            self.clear = None;
            if let Some(s) = tree.control_mut::<ScrollView>(self.body) {
                s.set_content_height(body_height(view));
            }
            self.build(tree);
            return;
        }
        for (row, (_, blocked)) in self.rows.clone().iter().zip(view.rows()) {
            if let Some(c) = tree.control_mut::<CheckBox>(row.check)
                && c.checked() != blocked
            {
                c.set_checked(blocked);
            }
            if let Some(t) = tree.control_mut::<PlayToggle>(row.toggle) {
                t.set_playing(view.playing == Some(row.id));
            }
        }
    }

    /// Whether `n` is one of its parts'.
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        let (Notify::Activated(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)
        | Notify::CloseClicked(id)) = n
        else {
            return false;
        };
        id == self.window || self.all.contains(&id)
    }

    /// A notify on its parts.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<AudioAction> {
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(AudioAction::Closed),
            Notify::Activated(id) if Some(id) == self.clear => Some(AudioAction::Clear),
            Notify::Activated(id) => self.rows.iter().find(|r| r.toggle == id).map(|r| {
                if self.view.playing == Some(r.id) {
                    AudioAction::Stop
                } else {
                    AudioAction::Play(r.id)
                }
            }),
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let on = matches!(n, Notify::CheckedOn(_));
                self.rows
                    .iter()
                    .find(|r| r.check == id)
                    .map(|r| AudioAction::Block(r.id, on))
            }
            _ => None,
        }
    }

    /// The Play / Stop of `file`'s first row (the blocked list's, when it is
    /// blocked).
    #[must_use]
    pub fn play_of(&self, file: u32) -> Option<FrameId> {
        self.rows.iter().find(|r| r.id == file).map(|r| r.toggle)
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "test fixtures")]

    use super::{AudioAction, AudioView, AudioWindow};
    use crate::game::{Notify, Tree};

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// A blocked row's box is ticked, a logged unblocked one's not; each
    /// part reports its action; the one Play / Stop button stops on the
    /// playing row and plays on the others; a new
    /// logged file rebuilds. Fails when the log rows' boxes are all ticked.
    #[test]
    fn each_row_blocks_plays_and_stops() {
        let mut t = tree();
        let v = AudioView {
            blocked: vec![42],
            logged: vec![(42, true), (7, false)],
            playing: Some(7),
        };
        let w = AudioWindow::open(&mut t, &v);
        assert_eq!(w.rows.len(), 3);
        let checked = |t: &mut Tree, i: usize| {
            t.control_mut::<crate::game::widgets::check_box::CheckBox>(w.rows[i].check)
                .is_some_and(|c| c.checked())
        };
        assert!(checked(&mut t, 0) && checked(&mut t, 1) && !checked(&mut t, 2));
        assert_eq!(
            w.notify(Notify::CheckedOn(w.rows[2].check)),
            Some(AudioAction::Block(7, true))
        );
        assert_eq!(
            w.notify(Notify::CheckedOff(w.rows[0].check)),
            Some(AudioAction::Block(42, false))
        );
        assert_eq!(
            w.notify(Notify::Activated(w.rows[1].toggle)),
            Some(AudioAction::Play(42))
        );
        assert_eq!(
            w.notify(Notify::Activated(w.rows[2].toggle)),
            Some(AudioAction::Stop)
        );
        assert_eq!(
            w.notify(Notify::Activated(w.clear.expect("clear"))),
            Some(AudioAction::Clear)
        );
        let toggles: Vec<_> = w.rows.iter().map(|r| r.toggle).collect();
        let playing = |t: &mut Tree, i: usize| {
            t.control_mut::<super::PlayToggle>(toggles[i])
                .is_some_and(|c| c.playing)
        };
        assert!(playing(&mut t, 2) && !playing(&mut t, 1));
        // Every row inside the scroll range.
        let content = super::body_height(&v);
        let reach = t
            .children(w.body)
            .iter()
            .filter_map(|&c| t.rect(c))
            .map(|r| r.bottom())
            .fold(0.0, f32::max);
        assert!(reach <= content + 0.01, "{reach} past {content}");
        let mut w = w;
        w.update(
            &mut t,
            &AudioView {
                playing: None,
                ..v.clone()
            },
        );
        assert!(!playing(&mut t, 2), "stopped: plays again");
        assert_eq!(
            w.notify(Notify::Activated(w.rows[2].toggle)),
            Some(AudioAction::Play(7))
        );
        let more = AudioView {
            logged: vec![(42, true), (7, false), (9, false)],
            ..v.clone()
        };
        w.update(&mut t, &more);
        assert_eq!(w.rows.len(), 4);
        assert_eq!(
            w.notify(Notify::CloseClicked(w.window)),
            Some(AudioAction::Closed)
        );
        w.close(&mut t);
    }

    /// A press at `from`, a move to `to`, a release, as the pointer does.
    fn drag(t: &mut Tree, from: [f32; 2], to: [f32; 2]) {
        crate::game::test_support::drag(t, from, to);
    }

    /// The window resizes both ways (a GWToolbox window, not a fixed prompt)
    /// and its body follows the new size. Fails with the kind `Prompt`, or with
    /// the body not anchored.
    ///
    /// Through the pointer, in the client's resize mode: its grip, then its
    /// left edge (a GWToolbox window resizes from its edges, `ImGui`'s
    /// `ConfigWindowsResizeFromEdges`) drag it to a new size over a scrolling
    /// body. GWToolbox's "Auto Size" takes the grips and their art; off, both
    /// come back. Fails when the edge bands of every kind follow the layout's
    /// mode (the edge), or the art is kept.
    #[test]
    fn its_grip_and_edge_drag_it() {
        use crate::game::toolbox::{apply_layout, key, slot_of};
        use eden_client::options::{PrefId, toolbox_window as f};
        let mut t = tree();
        let v = AudioView {
            logged: (0..40).map(|i| (i, false)).collect(),
            ..AudioView::default()
        };
        let w = AudioWindow::open(&mut t, &v);
        assert_eq!(t.resize_mode(), crate::game::layout::ResizeMode::Client);
        assert_eq!(t.resizable(w.window), [true, true]);
        let r0 = t.rect(w.window).expect("open");
        let body = t.abs_rect(w.body).expect("body");
        let grip = [r0.right() - 4.0, r0.bottom() - 4.0];
        drag(&mut t, grip, [grip[0] + 60.0, grip[1] - 80.0]);
        let r1 = t.rect(w.window).expect("open");
        assert!((r1.w - r0.w - 60.0).abs() < 0.01, "grip: {r0:?} -> {r1:?}");
        assert!((r0.h - r1.h - 80.0).abs() < 0.01, "grip: {r0:?} -> {r1:?}");
        let after = t.abs_rect(w.body).expect("body");
        assert!(
            (after.w - body.w - 60.0).abs() < 0.01,
            "{body:?} -> {after:?}"
        );
        assert!(
            (body.h - after.h - 80.0).abs() < 0.01,
            "{body:?} -> {after:?}"
        );
        let edge = [r1.x + 2.0, r1.y + r1.h * 0.5];
        drag(&mut t, edge, [edge[0] - 40.0, edge[1]]);
        let r2 = t.rect(w.window).expect("open");
        assert!((r2.w - r1.w - 40.0).abs() < 0.01, "edge: {r1:?} -> {r2:?}");
        assert!((r1.x - r2.x - 40.0).abs() < 0.01, "edge: {r1:?} -> {r2:?}");
        let grip_art = |t: &Tree| t.window_chrome(w.window).expect("chrome").style() & 0x18;
        assert_eq!(grip_art(&t), 0x18);
        let audio = slot_of(key::AUDIO);
        let auto_size = |on: u32| {
            move |p: PrefId| match p {
                PrefId::ToolboxWindow(s, f::AUTO_SIZE) if Some(s) == audio => on,
                PrefId::ToolboxWindow(_, at) => f::default(at).unwrap_or(0),
                _ => 0,
            }
        };
        apply_layout(&mut t, auto_size(1));
        assert_eq!((t.resizable(w.window), grip_art(&t)), ([false; 2], 0));
        let r3 = t.rect(w.window).expect("open");
        let grip = [r3.right() - 4.0, r3.bottom() - 4.0];
        drag(&mut t, grip, [grip[0] + 30.0, grip[1] + 30.0]);
        assert_eq!(t.rect(w.window), Some(r3), "Auto Size: no grip");
        apply_layout(&mut t, auto_size(0));
        assert_eq!((t.resizable(w.window), grip_art(&t)), ([true; 2], 0x18));
    }

    /// Off (every window's default), it opens at its default height
    /// whatever the rows; "Auto Size" on fits it to its rows each frame:
    /// more logged sounds grow it, fewer shrink it, never past the screen.
    /// Fails when `auto_size` keeps the builder's size (it does not grow), or
    /// the open sizes to the rows (off fits too).
    #[test]
    fn auto_size_follows_the_rows() {
        use crate::game::toolbox::{Layout, WINDOWS, apply_layout, key, slot_of};
        use eden_client::options::{OptionsPrefs, PrefId, toolbox_window as f};
        let defaults = OptionsPrefs::new();
        for slot in (0u8..).take(WINDOWS.len()) {
            assert!(!Layout::read(slot, |p| defaults.get(p)).auto_size, "{slot}");
        }
        let mut t = tree();
        let few = AudioView {
            logged: vec![(1, false), (2, false)],
            ..AudioView::default()
        };
        let mut w = AudioWindow::open(&mut t, &few);
        let off = t.rect(w.window).expect("open");
        let audio = slot_of(key::AUDIO);
        let on = |p: PrefId| match p {
            PrefId::ToolboxWindow(s, f::AUTO_SIZE) if Some(s) == audio => 1,
            PrefId::ToolboxWindow(_, at) => f::default(at).unwrap_or(0),
            _ => 0,
        };
        apply_layout(&mut t, on);
        let small = t.rect(w.window).expect("open");
        assert!(small.h < off.h, "fits few rows: {off:?} -> {small:?}");
        let [_, top, _, bottom] = super::client_border(super::WINDOW_STYLE);
        // Not below its least size (a few rows of body).
        let least = super::body_height(&few).max(super::MIN_VISIBLE);
        assert!((small.h - top - bottom - least).abs() < 0.01, "{small:?}");
        let more = AudioView {
            logged: (0..12).map(|i| (i, false)).collect(),
            ..AudioView::default()
        };
        w.update(&mut t, &more);
        apply_layout(&mut t, on);
        let grown = t.rect(w.window).expect("open");
        assert!(
            (grown.h - top - bottom - super::body_height(&more)).abs() < 0.01,
            "grows with the rows: {small:?} -> {grown:?}"
        );
        let many = AudioView {
            logged: (0..400).map(|i| (i, false)).collect(),
            ..AudioView::default()
        };
        w.update(&mut t, &many);
        apply_layout(&mut t, on);
        let tall = t.rect(w.window).expect("open");
        assert!(tall.h <= t.scale().screen[1] + 0.01, "{tall:?}");
        w.update(&mut t, &few);
        apply_layout(&mut t, on);
        assert_eq!(t.rect(w.window).map(|r| r.h), Some(small.h), "shrinks");
    }
}
