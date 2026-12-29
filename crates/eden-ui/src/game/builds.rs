//! GWToolbox's Builds and Hero Builds windows
//! (`Windows/BuildsWindow.cpp` `Draw` 784–851, `Windows/HeroBuildsWindow.cpp`
//! `Draw` 291–, `Utils/TeamBuild.cpp` `DrawPlayerBuildsContent` 599–):
//! one row per team build — its name as a button that opens or closes its
//! builds, and the row's Send (Builds) or Load (Hero Builds) — and, under
//! an open team, one row per build: its number and name, then its Load and
//! Send buttons. The rules and the texts are the host's
//! (`eden_client::qol::builds`).
//!
//! Eden's own: the client's captioned window at GWToolbox's first-use size (300 × 250),
//! not resizable, its buttons as wide as their labels in the client's font (the window
//! grows by as much); a team's builds open under its row (GWToolbox opens a separate
//! edit window); no scroll bar (rows past the bottom are not drawn); no skill-bar icons,
//! tooltips, edit fields or dropdown menu; Load and Send are text buttons (GWToolbox's
//! icons). Rows and button widths are the shared form metrics' ([`super::form`]).
//!
//! Source: layout from GWToolbox++ `BuildsWindow.cpp`,
//! `HeroBuildsWindow.cpp`, `TeamBuild.cpp` (`origin/dev` `090f4ef59`).

use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

use super::alcohol::plain;
use super::form::Form;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The Builds window's frame name.
pub const FRAME_NAME: &str = "EdenBuilds";
/// The Hero Builds window's.
pub const HERO_FRAME_NAME: &str = "EdenHeroBuilds";
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// `SetNextWindowSize(ImVec2(300, 250))`, px.
pub const SIZE_PX: [f32; 2] = [300.0, 250.0];
/// The least width, px: a row's name and its button.
const MIN_W_PX: f32 = 200.0;
/// The least a build row's label keeps, px.
const LABEL_MIN_PX: f32 = 60.0;
/// The row buttons' width floor (`60.0f * FontScale()`), px; wider labels
/// widen them ([`BuildsWindow::measure`]).
pub const BUTTON_PX: f32 = 60.0;
/// `ItemInnerSpacing.x`, px (`ImGui`'s default 4).
const SPACING_PX: f32 = 4.0;
/// A build row's indent (`ImGui::Indent()`, 21 px by default).
const INDENT_PX: f32 = 21.0;
/// `ImGuiCol_Text`.
const TEXT: [u8; 4] = [0xff; 4];

/// Which window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `BuildsWindow`: a team row's button is Send.
    Builds,
    /// `HeroBuildsWindow`: a team row's button is Load.
    HeroBuilds,
}

/// One row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A team build: its name; its builds shown under it.
    Team {
        /// The name (the player's text).
        name: String,
        /// The row's own button may be pressed.
        action: bool,
    },
    /// A build of the team above: `"#n name"` and its buttons.
    Build {
        /// The label (the player's text).
        label: String,
        /// Load may be pressed.
        load: bool,
        /// Send may be pressed.
        send: bool,
    },
    /// Hero Builds' "Add Teambuild" (`HeroBuildsWindow.cpp`
    /// 518), the full width.
    Add,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildsView {
    /// Its rows, top first.
    pub rows: Vec<Row>,
}

/// What a press asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildsAction {
    /// A team row's name: open or close its builds (the row index).
    Toggle(usize),
    /// A team row's own button: Send (Builds) or Load (Hero Builds).
    Team(usize),
    /// A build row's Load.
    Load(usize),
    /// A build row's Send.
    Send(usize),
    /// "Add Teambuild".
    AddTeam,
    /// The close box.
    Close,
}

/// A build row's label.
#[derive(Debug, Default)]
struct LabelFrame {
    text: String,
    generation: u32,
}

impl Control for LabelFrame {
    fn kind(&self) -> &'static str {
        "eden_build_label"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let rich = plain(&self.text);
        let req = TextRequest {
            text: &rich,
            rect: view.rect,
            style: text::DEFAULT_STYLE,
            extra_effects: 0,
            colour: Some(TEXT),
            flags: LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: self.generation,
        };
        let clip = text::client_clip(view).intersect(view.scale.to_device(view.rect));
        out.with_clip(clip, |l| {
            let _ = text::text(l, res, &req, view.scale);
        });
    }
}

/// A drawn button and what a press on it asks.
type Pressable = (FrameId, BuildsAction);

/// The open window.
#[derive(Debug)]
pub struct BuildsWindow {
    /// The window.
    pub window: FrameId,
    kind: Kind,
    view: BuildsView,
    /// The rows' frames (rebuilt on a change).
    frames: Vec<FrameId>,
    pressable: Vec<Pressable>,
    /// The row buttons' width, units (0 until [`Self::measure`]:
    /// [`BUTTON_PX`]).
    button_w: Unit,
    /// The window size the rows were laid for.
    laid: [Unit; 2],
    /// The row count the height was fitted to.
    fitted: usize,
}

impl BuildsWindow {
    /// Opens it centred (`SetNextWindowCenter`) at [`SIZE_PX`].
    #[must_use]
    pub fn open(tree: &mut Tree, kind: Kind, view: &BuildsView) -> Self {
        let scale = *tree.scale();
        let unit = scale.px_per_unit.max(f32::EPSILON);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let (w, h) = (SIZE_PX[0] / unit, SIZE_PX[1] / unit);
        let size = [
            (left + w + right).min(scale.screen[0]),
            (top + h + bottom).min(scale.screen[1]),
        ];
        let rect = Rect::new(
            ((scale.screen[0] - size[0]) * 0.5).floor().max(0.0),
            ((scale.screen[1] - size[1]) * 0.5).floor().max(0.0),
            size[0],
            size[1],
        );
        let (title, name) = match kind {
            Kind::Builds => (EdenText::BuildsTitle, FRAME_NAME),
            Kind::HeroBuilds => (EdenText::HeroBuildsTitle, HERO_FRAME_NAME),
        };
        // Sized by its grips as GWToolbox's `ImGui` window
        // is; the rows are laid again for a new size.
        // At least one row high (the rows set the
        // height, `rebuild`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(title),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [
                left + MIN_W_PX / unit + right,
                top + Form::at(&scale).row_h + bottom,
            ],
            name,
        );
        let key = match kind {
            Kind::Builds => super::toolbox::key::BUILDS,
            Kind::HeroBuilds => super::toolbox::key::HERO_BUILDS,
        };
        super::toolbox::place(tree, window, key);
        let mut out = Self {
            window,
            kind,
            view: BuildsView::default(),
            frames: Vec::new(),
            pressable: Vec::new(),
            button_w: 0.0,
            laid: [0.0; 2],
            fitted: 0,
        };
        out.rebuild(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` (the rows are rebuilt when it, or the window's
    /// size, changes).
    pub fn update(&mut self, tree: &mut Tree, view: &BuildsView) {
        let size = tree.rect(self.window).map_or([0.0; 2], |r| [r.w, r.h]);
        let resized = size
            .iter()
            .zip(&self.laid)
            .any(|(a, b)| (a - b).abs() > f32::EPSILON);
        if self.view != *view || resized {
            self.rebuild(tree, view);
        }
    }

    /// The rows again at the window's size when it changed
    /// (what [`Self::update`] does each frame; a shot page has no frame).
    pub fn relayout(&mut self, tree: &mut Tree) {
        let view = self.view.clone();
        self.update(tree, &view);
    }

    #[allow(clippy::too_many_lines, reason = "one rebuild of the window's rows")]
    fn rebuild(&mut self, tree: &mut Tree, view: &BuildsView) {
        for f in self.frames.drain(..) {
            tree.remove(f);
        }
        self.pressable.clear();
        self.view = view.clone();
        let scale = *tree.scale();
        let unit = scale.px_per_unit.max(f32::EPSILON);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        // The least width holds a build row's label and its two
        // buttons as wide as their labels (German at Level4 too).
        let (spacing, indent) = (SPACING_PX / unit, INDENT_PX / unit);
        // The rows are the shared form's (`form`).
        let form = Form::at(&scale);
        let button_w = self.button_w.max(BUTTON_PX / unit);
        let least = left + indent + LABEL_MIN_PX / unit + 2.0 * (spacing + button_w) + right;
        //The
        // height is the rows' (GWToolbox opens at 300 x 250 and leaves the rest
        // empty), fitted again when the row count changes (a team opened or
        // closed); a grip may still make it taller.
        let n = view.rows.len().max(1);
        #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
        let fit_h = top + form.pitch() * n.saturating_sub(1) as Unit + form.row_h + bottom;
        tree.set_min_size(self.window, [least.max(MIN_W_PX / unit), fit_h]);
        if let Some(r) = tree.rect(self.window)
            && (r.w < least || r.h < fit_h || self.fitted != n)
        {
            self.fitted = n;
            let w = r.w.max(least);
            tree.set_window_rect(self.window, Rect::new(r.x, r.y, w, fit_h));
        }
        let Some(win) = tree.rect(self.window) else {
            return;
        };
        self.laid = [win.w, win.h];
        let (cw, ch) = (win.w - left - right, win.h - top - bottom);
        let row_h = form.row_h;
        let team_button = match self.kind {
            Kind::Builds => EdenText::BuildsSend,
            Kind::HeroBuilds => EdenText::BuildsLoad,
        };
        let window = self.window;
        let button = |tree: &mut Tree, rect: Rect, label: LabelText, on: bool| {
            let id = tree.add(
                window,
                FrameSpec::new(
                    rect,
                    Box::new(Button::new(
                        label,
                        TextSource::Runtime,
                        ButtonSkin::Standard,
                    )),
                ),
            );
            tree.set_enabled(id, on);
            id
        };
        for (i, row) in view.rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
            let y = top + form.pitch() * i as Unit;
            // A hair of slack, so the fitted last row is not lost to
            // rounding.
            if y + row_h > top + ch + 0.01 {
                break;
            }
            let x0 = left;
            let x_last = left + cw - button_w;
            match row {
                Row::Team { name, action } => {
                    let name_w = (cw - spacing - button_w).max(0.0);
                    let name_id = button(
                        tree,
                        Rect::new(x0, y, name_w, row_h),
                        LabelText::Authored(plain(name)),
                        true,
                    );
                    let own = button(
                        tree,
                        Rect::new(x_last, y, button_w, row_h),
                        LabelText::eden(team_button),
                        *action,
                    );
                    self.frames.extend([name_id, own]);
                    self.pressable.push((name_id, BuildsAction::Toggle(i)));
                    self.pressable.push((own, BuildsAction::Team(i)));
                }
                Row::Build { label, load, send } => {
                    let x_load = x_last - spacing - button_w;
                    let label_w = (x_load - spacing - (x0 + indent)).max(0.0);
                    let label_id = tree.add(
                        window,
                        FrameSpec::new(
                            Rect::new(x0 + indent, y, label_w, row_h),
                            Box::new(LabelFrame {
                                text: label.clone(),
                                generation: 0,
                            }),
                        ),
                    );
                    let load_id = button(
                        tree,
                        Rect::new(x_load, y, button_w, row_h),
                        LabelText::eden(EdenText::BuildsLoad),
                        *load,
                    );
                    let send_id = button(
                        tree,
                        Rect::new(x_last, y, button_w, row_h),
                        LabelText::eden(EdenText::BuildsSend),
                        *send,
                    );
                    self.frames.extend([label_id, load_id, send_id]);
                    self.pressable.push((load_id, BuildsAction::Load(i)));
                    self.pressable.push((send_id, BuildsAction::Send(i)));
                }
                Row::Add => {
                    let label = LabelText::eden(EdenText::HeroBuildsAddTeam);
                    let id = button(tree, Rect::new(x0, y, cw, row_h), label, true);
                    self.frames.push(id);
                    self.pressable.push((id, BuildsAction::AddTeam));
                }
            }
        }
    }

    /// Each frame with the resources: the row buttons as wide as their
    /// longest label (Load, Send) and the button border (`Form::button_w`;
    /// the client's font is wider than GWToolbox's); the window grows to keep
    /// its first-use label room. A change rebuilds the rows.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut widest: Unit = 0.0;
        for t in [EdenText::BuildsLoad, EdenText::BuildsSend] {
            let key = StringKey::Eden { text: t, num: None };
            let super::strings::StringState::Ready(s) = res.strings().get(key) else {
                return;
            };
            let rich = s.rich().clone();
            let req = TextRequest {
                text: &rich,
                rect: Rect::default(),
                style: u32::MAX,
                extra_effects: 0,
                colour: None,
                flags: super::widgets::button::TAB_LABEL_FLAGS,
                hovered_anchor: None,
                slots: &[],
                frame: self.window,
                generation: 0,
            };
            widest = widest.max(text::measure(res, &req, &scale)[0]);
        }
        let unit = scale.px_per_unit.max(f32::EPSILON);
        let want = Form::button_w(widest, BUTTON_PX / unit).ceil();
        if (want - self.button_w).abs() < 0.5 {
            return;
        }
        self.button_w = want;
        let grow = 2.0 * (want - BUTTON_PX / unit).max(0.0);
        if let Some(r) = tree.rect(self.window) {
            let [left, _, right, _] = client_border(WINDOW_STYLE);
            // Only grow to fit the buttons; a width the user
            // (or the saved row) gave it stays.
            let need = (left + SIZE_PX[0] / unit + right + grow).min(scale.screen[0]);
            if r.w < need {
                tree.set_window_rect(self.window, Rect::new(r.x, r.y, need, r.h));
            }
        }
        let view = self.view.clone();
        self.rebuild(tree, &view);
    }

    /// What it shows (tests).
    #[must_use]
    pub const fn view(&self) -> &BuildsView {
        &self.view
    }

    /// The pressable frames and what each asks, top first (tests, shots).
    #[must_use]
    pub fn pressable(&self) -> &[(FrameId, BuildsAction)] {
        &self.pressable
    }

    /// The action `n` asks for, if it is this window's.
    #[must_use]
    pub fn action(&self, n: Notify) -> Option<BuildsAction> {
        match n {
            Notify::Activated(id) => self
                .pressable
                .iter()
                .find(|&&(f, _)| f == id)
                .map(|&(_, a)| a),
            Notify::CloseClicked(id) if id == self.window => Some(BuildsAction::Close),
            _ => None,
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    /// A team row asks Toggle / Team, a build row Load / Send, by row; a
    /// disabled Load is drawn disabled; the close box closes; a changed
    /// view rebuilds the rows. Fails when the build row's Load is mapped to
    /// Send.
    #[test]
    fn its_rows_ask_for_their_actions() {
        let mut tree = tree();
        let view = BuildsView {
            rows: vec![
                Row::Team {
                    name: "Team".into(),
                    action: true,
                },
                Row::Build {
                    label: "#1 Tank".into(),
                    load: false,
                    send: true,
                },
            ],
        };
        let mut w = BuildsWindow::open(&mut tree, Kind::Builds, &view);
        let p = w.pressable().to_vec();
        assert_eq!(
            p.iter().map(|&(_, a)| a).collect::<Vec<_>>(),
            [
                BuildsAction::Toggle(0),
                BuildsAction::Team(0),
                BuildsAction::Load(1),
                BuildsAction::Send(1)
            ]
        );
        for &(f, a) in &p {
            assert_eq!(w.action(Notify::Activated(f)), Some(a));
        }
        assert!(!tree.is_enabled(p[2].0), "a build of another profession");
        assert_eq!(
            w.action(Notify::CloseClicked(w.window)),
            Some(BuildsAction::Close)
        );
        assert_eq!(w.action(Notify::Activated(w.window)), None);
        let closed = BuildsView {
            rows: view.rows[..1].to_vec(),
        };
        w.update(&mut tree, &closed);
        assert_eq!(w.pressable().len(), 2);
        assert_eq!(w.view(), &closed);
        w.close(&mut tree);
    }
}

/// The Builds window is sized by its grips; its rows are laid
/// again for the new size.
#[cfg(test)]
mod resize_tests {
    #![allow(clippy::unwrap_used)]

    use super::{BuildsView, BuildsWindow, Kind, Row, WINDOW_STYLE};
    use crate::game::Tree;
    use crate::game::widgets::window_frame::client_border;

    /// Catches the window taller than its rows (an empty band at its bottom) or
    /// not following a new row.
    #[test]
    fn builds_window_height_fits_its_rows() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let team = |name: &str| Row::Team {
            name: name.into(),
            action: true,
        };
        let two = BuildsView {
            rows: vec![team("A"), team("B")],
        };
        let mut w = BuildsWindow::open(&mut t, Kind::Builds, &two);
        let bottom_of_last = |t: &Tree, w: &BuildsWindow| {
            w.pressable()
                .iter()
                .map(|&(id, _)| t.rect(id).unwrap().bottom())
                .fold(0.0, f32::max)
        };
        let [_, _, _, border] = client_border(WINDOW_STYLE);
        let win = t.rect(w.window).unwrap();
        assert!(
            (win.h - bottom_of_last(&t, &w) - border).abs() < 0.02,
            "no band under the rows: {win:?}"
        );
        // A third row: the window grows to it.
        let three = BuildsView {
            rows: vec![team("A"), team("B"), team("C")],
        };
        w.update(&mut t, &three);
        w.relayout(&mut t);
        let grown = t.rect(w.window).unwrap();
        assert_eq!(w.pressable().len(), 6, "every row laid");
        assert!((grown.h - bottom_of_last(&t, &w) - border).abs() < 0.02);
    }

    /// After a corner drag a row's name widens with the window. Fails when a
    /// size change does not rebuild the rows.
    #[test]
    fn its_grip_sizes_it_and_the_rows_follow() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = BuildsView {
            rows: vec![Row::Team {
                name: "Team".into(),
                action: true,
            }],
        };
        let mut w = BuildsWindow::open(&mut t, Kind::Builds, &view);
        let name = w.pressable().first().unwrap().0;
        let before = t.rect(name).unwrap();
        let win = t.rect(w.window).unwrap();
        let corner = [win.x + win.w - 2.0, win.y + win.h - 2.0];
        let to = [corner[0] + 80.0, corner[1] + 40.0];
        crate::game::test_support::drag(&mut t, corner, to);
        w.update(&mut t, &view);
        let name = w.pressable().first().unwrap().0;
        let after = t.rect(name).unwrap();
        assert!(
            (after.w - before.w - 80.0).abs() < 1e-3,
            "{before:?} {after:?}"
        );
    }
}
