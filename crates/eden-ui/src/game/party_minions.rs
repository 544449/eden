//! The minion list (`PartyMinions`): the local party's minions and spirits,
//! each a party bar under its group header.
//!
//! | Here | Client |
//! |---|---|
//! | [`MinionWindow::open`] | the floating dialog (frame code [`CHILD_CODE`], form `PartyMinions`): title [`TITLE`], the title's hotkey action [`TOGGLE_ACTION`]; default `212,134 200×0`, top-right locked |
//! | the toggle | action `0xfd` (the gamepad's D-up hold in the set-1 layer) opens and closes it |
//! | the content | a scroll view over the minion roster of the player's party |
//! | [`Section`] | list 1 (`0x157f4`) and list 2 (`0x16f7b`), each under a group header, opened, hidden until its list has a row |
//! | [`section`] | a team agent whose class flags carry neither the minion nor the spirit bit gets no row; the spirit bit picks list 2, else list 1; the header is shown |
//! | a removal | the row goes from its list; an emptied list hides its header |
//! | a header's press | shows or hides its list, then the roster re-sizes |
//! | [`layout`] | the roster's size: top-down, each list's header first, a hidden frame taking no room |
//! | [`window_height`] | on each member-count change: the least width 200, the height the roster's |
//!
//! Eden's divergences: a row is the party window's member bar (the client's
//! team-agent item is not reproduced; as the party window's pets and allies);
//! the client places each frame 5 units above its stacked place, which Eden does
//! not; the window's height is the roster's plus the frame, at least
//! [`EMPTY_HEIGHT`].

use eden_client::ui_strings::StringKey;

use super::party::BarView;
use super::party::bar::{self, MemberBar};
use super::skills_window::parts::{GroupHeader, header_h};
use super::text::LabelText;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::{FrameId, FrameSpec, Nonclient, Notify, Rect, TextSource, Tree, Unit};

/// The title, and list 1's header: "Minions".
pub const TITLE: u32 = 0x157f4;
/// The bound action that toggles it (the title's hotkey).
pub const TOGGLE_ACTION: u16 = 0xfd;
/// The dialog's frame code.
pub const CHILD_CODE: u32 = 0x30;
/// The form key.
pub const FRAME_NAME: &str = "PartyMinions";
/// Caption, close box, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// Its default place, top-right locked, at 1024 × 768 (height 0: the
/// roster's).
pub const DEFAULT_RECT: Rect = Rect::new(212.0, 134.0, 200.0, 0.0);
/// The least width.
pub const MIN_WIDTH: Unit = 200.0;
/// The height with no row.
pub const EMPTY_HEIGHT: Unit = 50.0;
/// The default's locked edges.
const ANCHOR: u32 = super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP;
/// Its preference-window id.
pub const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x61);

/// The minion class bit (`0x100`).
pub const MINION: u32 = 0x100;
/// The spirit class bit (`0x4000`).
pub const SPIRIT: u32 = 0x4000;

/// A list of the roster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// List 1: the minions.
    Minions,
    /// List 2: the spirits.
    Spirits,
}

impl Section {
    /// Both lists in the roster's order.
    pub const ALL: [Self; 2] = [Self::Minions, Self::Spirits];

    /// The header's client string.
    #[must_use]
    pub const fn header(self) -> u32 {
        match self {
            Self::Minions => TITLE,
            Self::Spirits => 0x16f7b,
        }
    }

    /// This list's entry of a per-list pair.
    #[must_use]
    pub const fn of<T>(self, pair: &[T; 2]) -> &T {
        let [minions, spirits] = pair;
        match self {
            Self::Minions => minions,
            Self::Spirits => spirits,
        }
    }

    /// [`Self::of`], mutably.
    pub const fn of_mut<T>(self, pair: &mut [T; 2]) -> &mut T {
        let [minions, spirits] = pair;
        match self {
            Self::Minions => minions,
            Self::Spirits => spirits,
        }
    }
}

/// The list for a team agent of class flags `class_flags`; `None`: no row.
#[must_use]
pub const fn section(class_flags: u32) -> Option<Section> {
    if class_flags & SPIRIT != 0 {
        Some(Section::Spirits)
    } else if class_flags & MINION != 0 {
        Some(Section::Minions)
    } else {
        None
    }
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinionView {
    /// Each list's rows, in [`Section::ALL`]'s order.
    pub sections: [Vec<BarView>; 2],
    /// The manual target (its bar draws selected).
    pub selected: Option<u32>,
}

/// The roster's frames, content-relative, for `rows` rows per list with
/// `closed` lists hidden, `width` wide, headers `header` tall: each shown
/// list's header and bars; and the content's height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Per list: the header (`None` while the list is empty) and the bars
    /// (none while closed).
    pub sections: [(Option<Rect>, Vec<Rect>); 2],
    /// The content's height.
    pub height: Unit,
}

/// The roster's rects (module docs).
#[must_use]
pub fn layout(rows: [usize; 2], closed: [bool; 2], width: Unit, header: Unit) -> Layout {
    let mut y = 0.0;
    let sections = Section::ALL.map(|s| {
        let n = *s.of(&rows);
        if n == 0 {
            return (None, Vec::new());
        }
        let head = Rect::new(0.0, y, width, header);
        y += header;
        let bars = if *s.of(&closed) {
            Vec::new()
        } else {
            (0..n)
                .map(|_| {
                    let r = Rect::new(0.0, y, width, bar::BAR_HEIGHT);
                    y += bar::BAR_HEIGHT;
                    r
                })
                .collect()
        };
        (Some(head), bars)
    });
    Layout {
        sections,
        height: y,
    }
}

/// The window's height for a roster `content` tall: the frame's borders and
/// the content, at least [`EMPTY_HEIGHT`].
#[must_use]
pub fn window_height(content: Unit) -> Unit {
    let [_, top, _, bottom] = client_border(WINDOW_STYLE);
    (top + bottom + content).max(EMPTY_HEIGHT)
}

/// What a notify asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinionNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken here (a header).
    Consumed,
    /// The close box.
    Closed,
}

/// One list's frames.
#[derive(Debug)]
struct SectionFrames {
    header: FrameId,
    bars: Vec<FrameId>,
}

/// The open window.
#[derive(Debug)]
pub struct MinionWindow {
    /// The window.
    pub window: FrameId,
    view: FrameId,
    sections: [SectionFrames; 2],
    closed: [bool; 2],
    /// Each list's agents as built.
    built: [Vec<Option<u32>>; 2],
}

impl MinionWindow {
    /// Opens it showing `view`.
    pub fn open(tree: &mut Tree, view: &MinionView) -> Self {
        let screen = tree.scale().screen;
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, DEFAULT_RECT.h],
        );
        rect.x = rect.x.max(0.0);
        rect.y = rect.y.max(0.0);
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                super::window_styles::WindowKind::Dialog(CHILD_CODE),
                [MIN_WIDTH, EMPTY_HEIGHT],
            ),
            Some(CHILD_CODE),
            FRAME_NAME,
        );
        tree.anchor_window(window, PREF_WINDOW, ANCHOR);
        let view_id = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        tree.set_identity(view_id, Some(0), None);
        let sections = Section::ALL.map(|s| {
            let header = tree.add(
                view_id,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(GroupHeader {
                        name: LabelText::client(s.header()),
                        open: true,
                        fixed: false,
                    }),
                ),
            );
            tree.set_visible(header, false);
            SectionFrames {
                header,
                bars: Vec::new(),
            }
        });
        tree.raise_top_level(window);
        let mut out = Self {
            window,
            view: view_id,
            sections,
            closed: [false; 2],
            built: [Vec::new(), Vec::new()],
        };
        out.update(tree, view);
        out
    }

    /// Shows `view`: a list whose agents changed is rebuilt and the window
    /// re-sized; otherwise each bar takes its values.
    pub fn update(&mut self, tree: &mut Tree, view: &MinionView) {
        let agents = view
            .sections
            .each_ref()
            .map(|rows| rows.iter().map(|b| b.agent).collect::<Vec<_>>());
        if agents != self.built {
            for s in Section::ALL {
                for id in std::mem::take(&mut s.of_mut(&mut self.sections).bars) {
                    tree.remove(id);
                }
                let shown = !*s.of(&self.closed);
                let bars: Vec<FrameId> = s
                    .of(&view.sections)
                    .iter()
                    .map(|b| {
                        let bar = MemberBar::of(b);
                        let id =
                            tree.add(self.view, FrameSpec::new(Rect::default(), Box::new(bar)));
                        tree.set_mouse_enabled(id, b.agent.is_some());
                        tree.set_visible(id, shown);
                        id
                    })
                    .collect();
                let frames = s.of_mut(&mut self.sections);
                tree.set_visible(frames.header, !bars.is_empty());
                frames.bars = bars;
            }
            self.built = agents;
            self.resize(tree);
        }
        for s in Section::ALL {
            for (&id, b) in s.of(&self.sections).bars.iter().zip(s.of(&view.sections)) {
                if let Some(bar) = tree.control_mut::<MemberBar>(id) {
                    bar.show(b);
                    bar.set_selected(view.selected);
                }
            }
        }
    }

    /// Each list's row count.
    fn rows(&self) -> [usize; 2] {
        self.sections.each_ref().map(|s| s.bars.len())
    }

    /// The least size and the height follow the roster; then the frames are
    /// placed.
    fn resize(&self, tree: &mut Tree) {
        let content = layout(self.rows(), self.closed, MIN_WIDTH, header_h(tree)).height;
        let h = window_height(content);
        tree.set_min_size(self.window, [MIN_WIDTH, h]);
        if let Some(r) = tree.rect(self.window) {
            tree.set_rect(self.window, Rect::new(r.x, r.y, r.w.max(MIN_WIDTH), h));
        }
        self.layout(tree);
    }

    /// Places every frame for the window's current size.
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let client = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        tree.set_rect(self.view, client);
        let l = layout(self.rows(), self.closed, client.w, header_h(tree));
        for (frames, (head, bars)) in self.sections.iter().zip(&l.sections) {
            if let Some(r) = head {
                tree.set_rect(frames.header, *r);
            }
            for (&id, &r) in frames.bars.iter().zip(bars) {
                tree.set_rect(id, r);
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(l.height);
        }
    }

    /// The window's size changed (a grip drag): the frames follow.
    pub fn relayout(&self, tree: &mut Tree) {
        self.layout(tree);
    }

    /// A notify: a header's press opens or closes its list; the close box
    /// asks the host to close.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> MinionNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => MinionNotify::Closed,
            Notify::Activated(id) => {
                let Some(s) = Section::ALL
                    .into_iter()
                    .find(|s| s.of(&self.sections).header == id)
                else {
                    return MinionNotify::Pass(n);
                };
                let closed = s.of_mut(&mut self.closed);
                *closed = !*closed;
                let open = !*closed;
                let frames = s.of(&self.sections);
                if let Some(h) = tree.control_mut::<GroupHeader>(frames.header) {
                    h.open = open;
                }
                for &id in &frames.bars {
                    tree.set_visible(id, open);
                }
                self.layout(tree);
                MinionNotify::Consumed
            }
            _ => MinionNotify::Pass(n),
        }
    }

    /// The header of `section` (a probe).
    #[must_use]
    pub fn header(&self, section: Section) -> FrameId {
        section.of(&self.sections).header
    }

    /// The bars of `section` (a probe).
    #[must_use]
    pub fn bars(&self, section: Section) -> &[FrameId] {
        &section.of(&self.sections).bars
    }

    /// Sets the title's hotkey name.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// A shot page's view (**invented**): two minions and a spirit, profession
/// names standing in for their names.
#[must_use]
pub fn demo_view() -> MinionView {
    let row = |p: u8, fraction: f32| BarView {
        fill: bar::BarFill::Stat {
            fraction,
            status: 0,
            combo: 0,
        },
        tag: super::party::profession_tag(0, 0, 20),
        name: StringKey::Id(eden_client::profession_string_id(p).unwrap_or(0)),
        agent: None,
        absent: false,
    };
    MinionView {
        sections: [vec![row(4, 0.8), row(4, 0.35)], vec![row(2, 1.0)]],
        selected: None,
    }
}

#[cfg(test)]
mod tests;
