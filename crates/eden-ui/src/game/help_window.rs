//! The Help window: a wiki search row and lists of links, as a [`HelpView`]
//! the host builds, its user actions out as [`HelpNotify`]. It holds no help
//! text of its own; every row opens the browser.
//!
//! As the client lays it out:
//! - the window: the floating dialog `HelpGuide`, the toggle's key after its
//!   title, centre-relative until moved;
//! - the search row at the bottom: the "Search Wiki" button on the right, at
//!   least [`SEARCH_MIN_W`] wide, the edit box over the rest, centred on it;
//!   Enter in the box is the button;
//! - a line directly above the search row, full width;
//! - the topics, a scroll view over the rest: "Online Help" and its links,
//!   [`TOPIC_GAP`], "Community Wiki" and the groups;
//! - a group: an expander header ([`GroupHeader`]), its links indented
//!   [`INDENT`]; with no link it is hidden, header included.
//!
//! Assumed: a link row is its text's height and [`ROW_PAD`], and only its text
//! is hot.

use eden_client::ui_strings::StringKey;

use super::measure::{Measure, label_size};
use super::screens::char_select::text_height;
use super::skills_window::parts::{
    GAP_LINE, GAP_MARGINS, Gap, GroupHeader, LABEL, STYLE_HEADER, header_h,
};
use super::strings::{TextSlot, plain_text, shown};
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::text_button::TextButton;
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Control, CursorKind, FrameId, FrameSpec, Nonclient, Notify, Rect, Resources, SystemCursor,
    TextSource, Tree, Unit,
};

/// The title, "Help".
pub const TITLE: u32 = 0x10de9;
/// The bound action that toggles it.
pub const TOGGLE_ACTION: u16 = 0xe4;
/// The game view's child for this floating dialog.
pub const CHILD_CODE: u32 = 0x23;
/// The form key.
pub const FRAME_NAME: &str = "HelpGuide";
/// Style `0x159`: caption, close box, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// Its default place, no lock, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(337.0, 134.0, 350.0, 500.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [200.0, 150.0];
/// Its preference-window id.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x41);
/// "Search Wiki".
const SEARCH_TEXT: u32 = 0x111fa;
/// The search button's least width.
const SEARCH_MIN_W: Unit = 100.0;
/// Between the edit box and the button.
const SEARCH_GAP: Unit = 3.0;
/// "Online Help", over the fixed links.
const ONLINE_HELP_TEXT: u32 = 0x10de8;
/// "Community Wiki (Beta, English Only)", over the groups.
const COMMUNITY_WIKI_TEXT: u32 = 0x11213;
/// Between the fixed links and "Community Wiki".
const TOPIC_GAP: Unit = 12.0;
/// A link's indent from the topics' left.
const INDENT: Unit = 18.0;
/// A link row's height over its text's (assumed, module docs).
const ROW_PAD: Unit = 7.0;
/// Room for the view's scroll bar.
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;

/// One group of links, in the window's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpGroup {
    /// The group's id, given back by its notifies.
    pub id: u8,
    /// Its header's text.
    pub header: StringKey,
    /// Its links are shown.
    pub open: bool,
    /// Its links are sorted by name, else in their order.
    pub sorted: bool,
    /// The links' texts.
    pub links: Vec<StringKey>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HelpView {
    /// "Online Help"'s links.
    pub fixed: Vec<StringKey>,
    /// The groups under "Community Wiki".
    pub groups: Vec<HelpGroup>,
}

/// A link: its group (`None`: "Online Help") and its place in the view's
/// list.
pub type LinkAt = (Option<u8>, usize);

/// What a notify asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpNotify {
    /// The close box.
    Closed,
    /// The button, or Enter in the box: [`HelpWindow::search_text`].
    Search,
    /// A group's header.
    Toggle(u8),
    /// A link.
    Link(LinkAt),
}

/// One group's frames, the links in the view's order.
#[derive(Debug)]
struct GroupFrames {
    header: FrameId,
    links: Vec<FrameId>,
}

/// The open window.
#[derive(Debug)]
pub struct HelpWindow {
    /// The window.
    pub window: FrameId,
    edit: FrameId,
    button: FrameId,
    line: FrameId,
    topics: FrameId,
    /// "Online Help" and "Community Wiki".
    headings: [FrameId; 2],
    fixed: Vec<FrameId>,
    groups: Vec<GroupFrames>,
    view: HelpView,
}

/// A frame of `control` under `parent`, at the origin until laid out.
fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// `key` as a label.
fn label(key: StringKey) -> LabelText {
    LabelText::Client(TextSlot::new(key))
}

/// What `key`'s text comes from, for the probes.
fn source(key: StringKey) -> TextSource {
    key.table_id()
        .map_or(TextSource::Runtime, TextSource::Authored)
}

/// A link's frame under `parent`.
fn link(tree: &mut Tree, parent: FrameId, key: StringKey) -> FrameId {
    let id = child(
        tree,
        parent,
        Box::new(TextButton::new(label(key), source(key))),
    );
    tree.set_cursor(id, Some(CursorKind::System(SystemCursor::Hand)));
    id
}

/// `keys`' places in the order shown: by landed name for `sorted` (a name
/// not landed yet sorts as empty), else as given.
fn order(keys: &[StringKey], sorted: bool, res: &mut Resources) -> Vec<usize> {
    let mut named: Vec<(String, usize)> = keys
        .iter()
        .enumerate()
        .map(|(i, &key)| {
            let name = sorted
                .then(|| shown(&TextSlot::new(key), res.strings()))
                .flatten()
                .map(|(now, _)| match now {
                    super::strings::Shown::Text(text) => plain_text(&text),
                    super::strings::Shown::Digits(_) => String::new(),
                });
            (name.unwrap_or_default(), i)
        })
        .collect();
    named.sort();
    named.into_iter().map(|(_, i)| i).collect()
}

/// Places `links` from `y` down, each wrapped in `width`; the next `y`.
fn place_links(
    tree: &mut Tree,
    res: &mut Resources,
    links: impl Iterator<Item = (FrameId, StringKey)>,
    width: Unit,
    mut y: Unit,
) -> Unit {
    let scale = *tree.scale();
    let wrap = (width - INDENT).max(0.0);
    for (frame, key) in links {
        let measure = Measure::wrapped(u32::MAX, wrap);
        let [w, h] = label_size(res, &scale, &label(key), &[], measure)
            .unwrap_or([wrap, text_height(u32::MAX, &scale)]);
        let row = h + ROW_PAD;
        tree.set_visible(frame, true);
        // Rounded up, so the text does not wrap again in its own width.
        tree.set_rect(frame, Rect::new(INDENT, y, w.ceil().min(wrap), row));
        y += row;
    }
    y
}

impl HelpWindow {
    /// Opens it, empty until [`Self::update`].
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, DEFAULT_RECT.h.min(screen[1])],
        );
        rect.x = rect.x.max(0.0);
        rect.y = rect.y.max(0.0);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
            super::window_styles::WindowKind::Dialog(CHILD_CODE),
            MIN_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CHILD_CODE), Some(FRAME_NAME));
        tree.anchor_window(window, PREF_WINDOW, 0);
        let search = Button::new(
            LabelText::client(SEARCH_TEXT),
            TextSource::Authored(SEARCH_TEXT),
            ButtonSkin::Standard,
        );
        let button = child(tree, window, Box::new(search));
        tree.set_identity(button, Some(0), None);
        let mut field = EditBox::new();
        field.set_submit_on_enter(true);
        let edit = child(tree, window, Box::new(field));
        tree.set_identity(edit, Some(1), None);
        let line = child(tree, window, Box::new(Gap));
        tree.set_identity(line, Some(2), None);
        tree.set_mouse_enabled(line, false);
        let topics = child(tree, window, Box::new(ScrollView::new(0.0)));
        tree.set_identity(topics, Some(3), None);
        let headings = [ONLINE_HELP_TEXT, COMMUNITY_WIKI_TEXT].map(|id| {
            let heading = Label::new(
                LabelText::client(id),
                TextSource::Authored(id),
                STYLE_HEADER,
                effect::SHADOW,
                LayoutFlags(0),
            )
            .with_colour(LABEL);
            let heading = child(tree, topics, Box::new(heading));
            tree.set_mouse_enabled(heading, false);
            heading
        });
        tree.raise_top_level(window);
        Self {
            window,
            edit,
            button,
            line,
            topics,
            headings,
            fixed: Vec::new(),
            groups: Vec::new(),
            view: HelpView::default(),
        }
    }

    /// The toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Shows `view` at the window's current size; each frame.
    pub fn update(&mut self, tree: &mut Tree, res: &mut Resources, view: HelpView) {
        if view.fixed != self.view.fixed {
            for id in self.fixed.drain(..) {
                tree.remove(id);
            }
            let topics = self.topics;
            self.fixed = view.fixed.iter().map(|&k| link(tree, topics, k)).collect();
        }
        // A group keeps its frames while its texts stay.
        for (i, group) in view.groups.iter().enumerate() {
            let same = self.view.groups.get(i).is_some_and(|old| {
                (old.id, old.header, &old.links) == (group.id, group.header, &group.links)
            });
            if same {
                continue;
            }
            let frames = GroupFrames {
                header: child(
                    tree,
                    self.topics,
                    Box::new(GroupHeader {
                        name: label(group.header),
                        open: group.open,
                        fixed: false,
                    }),
                ),
                links: group
                    .links
                    .iter()
                    .map(|&k| link(tree, self.topics, k))
                    .collect(),
            };
            match self.groups.get_mut(i) {
                Some(old) => remove_group(tree, std::mem::replace(old, frames)),
                None => self.groups.push(frames),
            }
        }
        for old in self.groups.drain(view.groups.len()..) {
            remove_group(tree, old);
        }
        self.view = view;
        self.layout(tree, res);
    }

    /// Places every frame for the window's current size.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let native = tree
            .control_mut::<Button>(self.button)
            .and_then(|b| label_size(res, &scale, b.label(), &[], Measure::line(u32::MAX)))
            .map_or(0.0, |label| button::native_size(label, 0, 0.0)[0]);
        let button_w = native.max(SEARCH_MIN_W).min(w);
        let button_h = button::native_height(&scale);
        let edit_h = edit_box::native_height(&scale);
        let row_h = button_h.max(edit_h);
        let middle = top + h - row_h * 0.5;
        tree.set_rect(
            self.button,
            Rect::new(
                left + w - button_w,
                middle - button_h * 0.5,
                button_w,
                button_h,
            ),
        );
        tree.set_rect(
            self.edit,
            Rect::new(
                left,
                middle - edit_h * 0.5,
                (w - button_w - SEARCH_GAP).max(0.0),
                edit_h,
            ),
        );
        let line_h = GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1];
        let topics_h = (h - row_h - line_h).max(0.0);
        tree.set_rect(self.line, Rect::new(left, top + topics_h, w, line_h));
        tree.set_rect(self.topics, Rect::new(left, top, w, topics_h));

        let width = (w - SCROLL_ROOM).max(0.0);
        let mut y = self.place_heading(tree, res, 0, width, 0.0);
        let fixed = self.fixed.iter().copied().zip(self.view.fixed.clone());
        y = place_links(tree, res, fixed, width, y) + TOPIC_GAP;
        y = self.place_heading(tree, res, 1, width, y);
        for (frames, group) in self.groups.iter().zip(&self.view.groups) {
            let shown = !group.links.is_empty();
            tree.set_visible(frames.header, shown);
            if let Some(header) = tree.control_mut::<GroupHeader>(frames.header) {
                header.open = group.open;
            }
            if shown {
                tree.set_rect(frames.header, Rect::new(0.0, y, width, header_h(tree)));
                y += header_h(tree);
            }
            if group.open {
                let links: Vec<_> = order(&group.links, group.sorted, res)
                    .into_iter()
                    .filter_map(|i| Some((*frames.links.get(i)?, *group.links.get(i)?)))
                    .collect();
                y = place_links(tree, res, links.into_iter(), width, y);
            } else {
                for &id in &frames.links {
                    tree.set_visible(id, false);
                }
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.topics) {
            v.set_content_height(y);
        }
    }

    /// Places heading `i` at `y`, wrapped in `width`; the next `y`.
    fn place_heading(
        &self,
        tree: &mut Tree,
        res: &mut Resources,
        i: usize,
        width: Unit,
        y: Unit,
    ) -> Unit {
        let (Some(&frame), Some(&id)) = (
            self.headings.get(i),
            [ONLINE_HELP_TEXT, COMMUNITY_WIKI_TEXT].get(i),
        ) else {
            return y;
        };
        let scale = *tree.scale();
        let measure = Measure::wrapped(STYLE_HEADER, width);
        let h = label_size(res, &scale, &LabelText::client(id), &[], measure)
            .map_or_else(|| text_height(STYLE_HEADER, &scale), |size| size[1]);
        tree.set_rect(frame, Rect::new(0.0, y, width, h));
        y + h
    }

    /// The text typed in the search box. The player's: never logged.
    pub fn search_text(&self, tree: &mut Tree) -> String {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
    }

    /// The link of frame `id`.
    fn link_at(&self, id: FrameId) -> Option<LinkAt> {
        let at = |links: &[FrameId]| links.iter().position(|&f| f == id);
        if let Some(i) = at(&self.fixed) {
            return Some((None, i));
        }
        self.groups
            .iter()
            .zip(&self.view.groups)
            .find_map(|(frames, group)| Some((Some(group.id), at(&frames.links)?)))
    }

    /// The link under the pointer and its place on the screen.
    #[must_use]
    pub fn hovered_link(&self, tree: &Tree) -> Option<(LinkAt, Rect)> {
        let id = tree.hovered()?;
        Some((self.link_at(id)?, tree.abs_rect(id)?))
    }

    /// Where the link at `at` is on the screen.
    #[must_use]
    pub fn link_rect(&self, tree: &Tree, (group, i): LinkAt) -> Option<Rect> {
        let links = match group {
            None => &self.fixed,
            Some(id) => {
                let at = self.view.groups.iter().position(|g| g.id == id)?;
                &self.groups.get(at)?.links
            }
        };
        tree.abs_rect(*links.get(i)?)
    }

    /// What `n` asks; `None` when it is not this window's.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<HelpNotify> {
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(HelpNotify::Closed),
            Notify::Activated(id) if id == self.button || id == self.edit => {
                Some(HelpNotify::Search)
            }
            Notify::Activated(id) => {
                let mut groups = self.groups.iter().zip(&self.view.groups);
                groups
                    .find(|(frames, _)| frames.header == id)
                    .map(|(_, group)| HelpNotify::Toggle(group.id))
                    .or_else(|| self.link_at(id).map(HelpNotify::Link))
            }
            _ => None,
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// Takes a group's frames out.
fn remove_group(tree: &mut Tree, group: GroupFrames) {
    tree.remove(group.header);
    for id in group.links {
        tree.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::skills_window::parts::HEADER_H;
    use crate::game::test_support::{resources, tree};

    fn view(quests: usize, open: bool) -> HelpView {
        let group = |id, links: usize, open| HelpGroup {
            id,
            header: StringKey::Id(900 + u32::from(id)),
            open,
            sorted: false,
            links: (0..links)
                .map(|i| StringKey::Id(u32::try_from(i).expect("small")))
                .collect(),
        };
        HelpView {
            fixed: vec![StringKey::Id(1), StringKey::Id(2)],
            groups: vec![group(0, quests, open), group(4, 2, true)],
        }
    }

    /// A shut group keeps its header and hides its links, the next group
    /// moving up; a group with no link hides its header too and takes no
    /// room. **Fails if** an empty group leaves its header, or a shut one
    /// its gap.
    #[test]
    fn a_shut_group_keeps_its_header_and_an_empty_one_goes() {
        let mut tree = tree([1280, 720]);
        let mut res = resources();
        let mut w = HelpWindow::open(&mut tree);
        w.update(&mut tree, &mut res, view(3, true));
        let top = |tree: &Tree, w: &HelpWindow, i: usize| {
            tree.rect(w.groups[i].header).expect("a header").y
        };
        let first = top(&tree, &w, 0);
        let open = top(&tree, &w, 1);
        assert_eq!(
            w.notify(Notify::Activated(w.groups[0].header)),
            Some(HelpNotify::Toggle(0))
        );
        w.update(&mut tree, &mut res, view(3, false));
        assert!(tree.visible(w.groups[0].header));
        assert!(w.groups[0].links.iter().all(|&l| !tree.visible(l)));
        assert_eq!(top(&tree, &w, 1), first + HEADER_H);
        assert!(open > first + HEADER_H, "the links took room");
        w.update(&mut tree, &mut res, view(0, true));
        assert!(!tree.visible(w.groups[0].header));
        assert_eq!(top(&tree, &w, 1), first);
    }

    /// Enter in the box and the button ask the same search; a link gives its
    /// place in the view; the row stays at the bottom after a resize, the
    /// edit box beside the button. **Fails if** Enter asks nothing, or the
    /// row keeps its first place.
    #[test]
    fn the_search_row_and_the_links_notify() {
        let mut tree = tree([1280, 720]);
        let mut res = resources();
        let mut w = HelpWindow::open(&mut tree);
        w.update(&mut tree, &mut res, view(1, true));
        for id in [w.edit, w.button] {
            assert_eq!(w.notify(Notify::Activated(id)), Some(HelpNotify::Search));
        }
        assert_eq!(
            w.notify(Notify::Activated(w.fixed[1])),
            Some(HelpNotify::Link((None, 1)))
        );
        assert_eq!(
            w.notify(Notify::Activated(w.groups[1].links[0])),
            Some(HelpNotify::Link((Some(4), 0)))
        );
        assert_eq!(
            w.notify(Notify::CloseClicked(w.window)),
            Some(HelpNotify::Closed)
        );
        let search = w.button;
        let bottom = |tree: &Tree| {
            let b = tree.rect(search).expect("the button");
            b.y + b.h
        };
        let was = bottom(&tree);
        let frame = tree.rect(w.window).expect("the window");
        tree.set_rect(
            w.window,
            Rect::new(frame.x, frame.y, 250.0, frame.h - 100.0),
        );
        w.update(&mut tree, &mut res, view(1, true));
        assert_eq!(bottom(&tree), was - 100.0);
        let (edit, button) = (tree.rect(w.edit), tree.rect(w.button));
        let (edit, button) = (edit.expect("the box"), button.expect("the button"));
        assert_eq!(edit.x + edit.w + SEARCH_GAP, button.x);
    }
}
