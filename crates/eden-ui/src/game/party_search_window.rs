//! GWToolbox's Party Search window
//! (`Windows/PartySearchWindow.cpp` `Draw` 599–753, `origin/dev`
//! `090f4ef59`): the six type check boxes, the column heads ("Party
//! Leader", "Size", "District", "Description") and one row per shown
//! listing: the leader button, the size and district (white, or yellow
//! [`YELLOW`] at the cap / out of the player's district) and the
//! description. A check box click is a filter change, a leader click the
//! whisper to that leader ([`PartySearchAction`]); the host decides
//! (`eden_client::qol::party_search`).
//!
//! The rows scroll (GWToolbox's `BeginChild` table): Eden puts
//! them in the client's view control ([`ScrollView`]:
//! the bar 16 wide on the right, 4 from the content, hidden while the rows
//! fit, a wheel detent or arrow 32 units), [`ROWS`] rows tall; the
//! description column stops short of the bar.
//!
//! **OURS**: the view's height ([`ROWS`] rows; GWToolbox's window is
//! resizable); the wheel over a leader button scrolls the view too
//! ([`Tree::set_wheel_catch`], as GWToolbox's child). The window's place is
//! Eden's (GWToolbox's first-use size 700 × 400, centred). "Powered by
//! `<site>`" along the bottom is the listings' website
//! ([`PartySearchAction::Site`]). Not built: the Alerts button and window.
//! The rows, the check boxes' row and the heads'
//! line are the shared form's ([`super::form`]); on a screen narrower than
//! the window (the larger interface sizes) every column narrows by one
//! factor so the window fits (**OURS**: GWToolbox's window is cut).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::form::{Form, ROW_GAP};
use super::layout::{FramePosition, frame_flags};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// GWToolbox's first-use width (`SetNextWindowSize(ImVec2(700, 400))`).
pub const WIDTH: Unit = 700.0;
/// The rows the view shows at once (**OURS**); more scroll.
pub const ROWS: usize = 12;
/// `btn_width`: a check box's column.
pub const CHECK_W: Unit = 100.0;
/// `playernamewidth`: the leader button.
pub const LEADER_W: Unit = 200.0;
/// `ItemInnerSpacing.x` (`ImGui`'s default 4).
const INNER: Unit = 4.0;
/// `partycountleft`.
pub const SIZE_LEFT: Unit = LEADER_W + INNER * 2.0;
/// `partycountwidth`.
pub const SIZE_W: Unit = 100.0;
/// `districtleft`.
pub const DISTRICT_LEFT: Unit = SIZE_LEFT + SIZE_W + INNER;
/// `districtwidth`.
pub const DISTRICT_W: Unit = 100.0;
/// `message_left`.
pub const MESSAGE_LEFT: Unit = DISTRICT_LEFT + DISTRICT_W + INNER;
/// The description column: to the view's bar.
pub const MESSAGE_W: Unit = WIDTH - MESSAGE_LEFT - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
/// The gap between rows (the shared form's).
const GAP: Unit = ROW_GAP;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// `ImVec4(0xff, 0xff, 0x00, 0xff)`, clamped: yellow.
pub const YELLOW: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
/// `ImVec4(0xff, 0xff, 0xff, 0xff)`, clamped: white.
pub const WHITE: [u8; 4] = [0xff; 4];
/// A captioned, closable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [290.0, 140.0];
/// The window's identity.
pub const IDENTITY: &str = "QolPartySearch";

/// What a notify on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartySearchAction {
    /// Type `index`'s check box is now `shown`.
    Filter {
        /// `party_types`' index.
        index: usize,
        /// Checked.
        shown: bool,
    },
    /// The leader button of row `row` (`kOpenWhisper`).
    Whisper {
        /// The row.
        row: usize,
    },
    /// The website footer.
    Site,
}

/// One row's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowView {
    /// The leader button's label.
    pub leader: StringKey,
    /// "n/max".
    pub size: StringKey,
    /// Below the cap (white), else yellow.
    pub size_open: bool,
    /// "AE - 1".
    pub district: StringKey,
    /// The player's own district (white), else yellow.
    pub district_here: bool,
    /// "\[Hard Mode\] \[Type\] message".
    pub description: StringKey,
}

/// A row's frames.
#[derive(Clone, Copy, Debug)]
struct RowFrames {
    leader: FrameId,
    size: FrameId,
    district: FrameId,
    description: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct PartySearchWindow {
    /// The window frame.
    pub window: FrameId,
    /// The six check boxes.
    checks: [FrameId; 6],
    /// The website footer.
    pub footer: FrameId,
    /// The rows' view ([`ScrollView`]); the rows are its children.
    list: FrameId,
    /// A row's height (a button's).
    row_h: Unit,
    /// The columns' factor: 1, less on a screen narrower than [`WIDTH`].
    fit: Unit,
    rows: Vec<RowFrames>,
    /// How many rows show.
    shown: usize,
}

/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;

/// One line, vertically centred.
const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);

/// The fewest rows a resize leaves the list.
const MIN_ROWS: usize = 3;

/// `id` (anchored at the left) also keeps its right edge's
/// distance from its parent's, so it takes a resize's width.
fn widen(tree: &mut Tree, id: FrameId) {
    let (Some(r), Some(parent)) = (tree.rect(id), tree.parent(id)) else {
        return;
    };
    let size = tree.content_size(parent);
    let [l, t, _, _] = tree.content_inset(parent);
    let local = Rect::new(r.x - l, r.y - t, r.w, r.h);
    tree.set_position(
        id,
        FramePosition::from_rect(local, size, ANCHOR | frame_flags::RIGHT),
    );
}

fn label(tree: &mut Tree, parent: FrameId, r: Rect, text: LabelText) -> FrameId {
    let l = Label::new(text, TextSource::Runtime, u32::MAX, 0, ONE_LINE);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), ANCHOR)
}

impl PartySearchWindow {
    /// Opens it: `title`, the six type names (`party_types`), the four
    /// column heads, which types are shown, and the `footer`'s label.
    #[allow(clippy::too_many_lines, reason = "one window's frames, top to bottom")]
    pub fn open(
        tree: &mut Tree,
        title: &str,
        types: [&str; 6],
        heads: [&str; 4],
        shown: [bool; 6],
        footer: &str,
    ) -> Self {
        let form = Form::at(tree.scale());
        let (bh, ch, head_h) = (form.row_h, form.check_h(1), form.line_h);
        let rows_top = TOP_PAD + ch + GAP + head_h + GAP;
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let fit = ((tree.scale().screen[0] - left - right) / WIDTH).clamp(0.1, 1.0);
        let width = WIDTH * fit;
        let foot = super::toolbox::footer_room(tree);
        let content = [width, rows_top + rows_height(ROWS, bh) + foot];
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("party_search_window");
        // **OURS**: sized by its grips as
        // GWToolbox's `ImGui` window is: the check boxes keep to the
        // right, the description column and the list take the rest.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [
                CHECK_W * fit * 6.0 + left + right,
                rows_top + rows_height(MIN_ROWS, bh) + foot + top_border + bottom,
            ],
            IDENTITY,
        );
        // `SetCursorPosX(avail - btn_width * 6)`, then one per column.
        let start = (WIDTH - CHECK_W * 6.0) * fit;
        let mut checks = [window; 6];
        for (i, ((slot, name), on)) in checks.iter_mut().zip(types).zip(shown).enumerate() {
            let x = start + CHECK_W * fit * column(i);
            let b = CheckBox::new(
                LabelText::Authored(RichText::from_text(name)),
                TextSource::Runtime,
                on,
            );
            *slot = tree.add_anchored(
                window,
                FrameSpec::new(Rect::new(x, TOP_PAD, CHECK_W * fit, ch), Box::new(b)),
                frame_flags::RIGHT | frame_flags::TOP,
            );
        }
        let head_y = TOP_PAD + ch + GAP;
        let columns = [
            (0.0, LEADER_W),
            (SIZE_LEFT, SIZE_W),
            (DISTRICT_LEFT, DISTRICT_W),
            (MESSAGE_LEFT, WIDTH - MESSAGE_LEFT),
        ];
        for (i, ((x, w), head)) in columns.into_iter().zip(heads).enumerate() {
            let text = LabelText::Authored(RichText::from_text(head));
            let id = label(
                tree,
                window,
                Rect::new(x * fit, head_y, w * fit, head_h),
                text,
            );
            if i == 3 {
                widen(tree, id);
            }
        }
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, rows_top, width, rows_height(ROWS, bh)),
                Box::new(ScrollView::new(0.0)),
            ),
            ANCHOR | frame_flags::RIGHT | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(list, true);
        let footer = super::toolbox::footer(tree, window, footer);
        let mut out = Self {
            window,
            checks,
            footer,
            list,
            row_h: bh,
            fit,
            rows: Vec::new(),
            shown: 0,
        };
        for _ in 0..ROWS {
            out.add_row(tree);
        }
        super::toolbox::place(tree, window, super::toolbox::key::PARTY_SEARCH);
        out
    }

    /// One more row's frames in the view, hidden.
    fn add_row(&mut self, tree: &mut Tree) {
        let empty = || LabelText::Client(TextSlot::new(StringKey::Id(0)));
        let (list, bh, f) = (self.list, self.row_h, self.fit);
        let y = row_y(self.rows.len(), bh);
        let at = |x: Unit, w: Unit| Rect::new(x * f, y, w * f, bh);
        let leader = Button::new(empty(), TextSource::Runtime, ButtonSkin::Standard);
        // The description stops short of the bar, which keeps its width.
        let bar = scroll_bar::BAR_WIDTH + scroll_bar::CONTENT_GAP;
        let message = Rect::new(MESSAGE_LEFT * f, y, (MESSAGE_W + bar) * f - bar, bh);
        let frames = RowFrames {
            leader: tree.add_anchored(
                list,
                FrameSpec::new(at(0.0, LEADER_W), Box::new(leader)),
                ANCHOR,
            ),
            size: label(tree, list, at(SIZE_LEFT, SIZE_W), empty()),
            district: label(tree, list, at(DISTRICT_LEFT, DISTRICT_W), empty()),
            description: label(tree, list, message, empty()),
        };
        // The description takes the list's width.
        widen(tree, frames.description);
        for id in frames.all() {
            tree.set_visible(id, false);
        }
        self.rows.push(frames);
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Shows `rows`, every one: past [`ROWS`] the view scrolls; the rest
    /// hide.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: &[RowView]) {
        while self.rows.len() < rows.len() {
            self.add_row(tree);
        }
        self.shown = rows.len();
        let content = rows_height(self.shown, self.row_h);
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(content);
            if let Some(r) = rect {
                v.fit(r);
            }
        }
        for (i, frames) in self.rows.iter().enumerate() {
            let row = rows.get(i);
            for id in frames.all() {
                tree.set_visible(id, row.is_some());
            }
            let Some(row) = row else {
                continue;
            };
            if let Some(b) = tree.control_mut::<Button>(frames.leader) {
                b.set_label_key(row.leader);
            }
            let colour = |white: bool| if white { WHITE } else { YELLOW };
            for (id, key, colour) in [
                (frames.size, row.size, Some(colour(row.size_open))),
                (
                    frames.district,
                    row.district,
                    Some(colour(row.district_here)),
                ),
                (frames.description, row.description, None),
            ] {
                if let Some(l) = tree.control_mut::<Label>(id) {
                    l.set_key(key);
                    l.set_colour(colour);
                }
            }
        }
    }

    /// How many rows show.
    #[must_use]
    pub const fn shown(&self) -> usize {
        self.shown
    }

    /// Row `i`'s leader button.
    #[must_use]
    pub fn leader_button(&self, i: usize) -> Option<FrameId> {
        self.rows.get(i).map(|r| r.leader)
    }

    /// Type `i`'s check box.
    #[must_use]
    pub fn check(&self, i: usize) -> Option<FrameId> {
        self.checks.get(i).copied()
    }

    /// A tree notify: a check box toggled, or a shown row's leader clicked.
    /// `None` when the notify is not the window's.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<PartySearchAction> {
        match notify {
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let index = self.checks.iter().position(|&c| c == id)?;
                Some(PartySearchAction::Filter {
                    index,
                    shown: matches!(notify, Notify::CheckedOn(_)),
                })
            }
            Notify::Activated(id) if id == self.footer => Some(PartySearchAction::Site),
            Notify::Activated(id) => self
                .rows
                .iter()
                .take(self.shown)
                .position(|r| r.leader == id)
                .map(|row| PartySearchAction::Whisper { row }),
            _ => None,
        }
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

impl RowFrames {
    const fn all(self) -> [FrameId; 4] {
        [self.leader, self.size, self.district, self.description]
    }
}

/// Check box `i`'s column (`SameLine(start_x += btn_width)`).
#[allow(clippy::cast_precision_loss, reason = "six columns")]
const fn column(i: usize) -> Unit {
    i as Unit
}

///The list's rows step by their
/// leader buttons' drawn bodies (`super::form::BUTTON_STACK_GAP`).
const ROW_STEP_GAP: Unit = super::form::BUTTON_STACK_GAP;

/// `n` rows with their gaps.
#[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
fn rows_height(n: usize, bh: Unit) -> Unit {
    if n == 0 {
        0.0
    } else {
        n as Unit * (bh + ROW_STEP_GAP) - ROW_STEP_GAP
    }
}

/// Row `i`'s top.
#[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
fn row_y(i: usize, bh: Unit) -> Unit {
    i as Unit * (bh + ROW_STEP_GAP)
}

#[cfg(test)]
mod tests {
    use super::{PartySearchAction, PartySearchWindow, ROWS, RowView};
    use crate::game::{Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};
    use eden_client::ui_strings::StringKey;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    fn open(t: &mut Tree) -> PartySearchWindow {
        PartySearchWindow::open(
            t,
            "Party Search",
            ["H", "M", "Q", "T", "G", "L"],
            ["Party Leader", "Size", "District", "Description"],
            eden_client::qol::party_search::DEFAULT_SHOWN,
            "Powered by site",
        )
    }

    fn row(i: u32) -> RowView {
        RowView {
            leader: StringKey::Id(i),
            size: StringKey::Id(i),
            size_open: true,
            district: StringKey::Id(i),
            district_here: false,
            description: StringKey::Id(i),
        }
    }

    /// A check box click is that type's filter; a shown row's leader click
    /// is its whisper; a hidden row's button is not the window's.
    ///
    /// Fails when `on_notify` ignores the leader buttons.
    #[test]
    fn a_check_is_a_filter_and_a_leader_a_whisper() {
        let mut t = tree();
        let mut w = open(&mut t);
        w.set_rows(&mut t, &[row(1), row(2)]);
        assert_eq!(w.shown(), 2);
        let trade = w.check(3).unwrap();
        assert_eq!(
            w.on_notify(Notify::CheckedOn(trade)),
            Some(PartySearchAction::Filter {
                index: 3,
                shown: true
            })
        );
        let second = w.leader_button(1).unwrap();
        assert_eq!(
            w.on_notify(Notify::Activated(second)),
            Some(PartySearchAction::Whisper { row: 1 })
        );
        let hidden = w.leader_button(ROWS - 1).unwrap();
        assert_eq!(w.on_notify(Notify::Activated(hidden)), None);
        assert!(!t.visible(hidden));
        assert_eq!(
            w.on_notify(Notify::Activated(w.footer)),
            Some(PartySearchAction::Site)
        );
    }

    /// Past [`ROWS`] every row is built in the view, which
    /// shows its bar and scrolls (the wheel over a leader button too); the
    /// rows stop short of the bar; back under [`ROWS`] the bar goes and the
    /// view is at the top again.
    ///
    /// Fails with `set_rows` capped at [`ROWS`], the content height not set or
    /// the wheel catch dropped.
    #[test]
    fn rows_past_twelve_scroll_in_the_view() {
        use crate::game::widgets::scroll_bar;
        use crate::game::widgets::scroll_view::ScrollView;
        use crate::game::{GameInput, Rect};
        let mut t = tree();
        let mut w = open(&mut t);
        let many: Vec<RowView> = (0..20).map(row).collect();
        w.set_rows(&mut t, &many);
        assert_eq!(w.shown(), 20);
        let last = w.leader_button(19).unwrap();
        assert!(t.visible(last));
        assert_eq!(
            w.on_notify(Notify::Activated(last)),
            Some(PartySearchAction::Whisper { row: 19 })
        );
        let view = t.rect(w.list).unwrap();
        let shows = |t: &mut Tree, list| {
            t.control_mut::<ScrollView>(list)
                .is_some_and(|v| v.shows_bar(view.h))
        };
        assert!(shows(&mut t, w.list), "twenty rows overflow the view");
        let bar_x = view.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
        for r in &w.rows {
            let rr = t.rect(r.description).unwrap();
            assert!(rr.right() <= bar_x + 1e-3, "{rr:?}");
        }
        let first = t.abs_rect(w.leader_button(0).unwrap()).unwrap();
        let d = t.scale().to_device(Rect {
            x: first.x + 20.0,
            y: first.y + first.h / 2.0,
            w: 0.0,
            h: 0.0,
        });
        t.input(GameInput::Wheel {
            pos: [d.x, d.y],
            delta: -120.0,
        });
        for _ in 0..60 {
            t.advance(0.016);
        }
        let pos = |t: &mut Tree, list| t.control_mut::<ScrollView>(list).unwrap().pos();
        assert!(pos(&mut t, w.list) > 0, "the wheel over a leader scrolls");
        w.set_rows(&mut t, &many[..3]);
        assert_eq!(w.shown(), 3);
        assert!(!shows(&mut t, w.list), "three rows fit");
        assert_eq!(pos(&mut t, w.list), 0, "back at the top");
    }

    /// The grip sizes it; the list takes the new size, a row's
    /// description the new width, and the check boxes keep to the right.
    /// Fails with `resizable: [false, false]` or no `widen` on the description.
    #[test]
    #[allow(clippy::float_cmp, reason = "the footer spans the list exactly")]
    fn its_grip_sizes_it_and_the_list_follows() {
        let mut t = tree();
        let mut w = open(&mut t);
        w.set_rows(&mut t, &[row(1)]);
        let list = t.rect(w.list).unwrap();
        let desc = t.rect(w.rows[0].description).unwrap();
        let check = t.rect(w.check(5).unwrap()).unwrap();
        let foot = t.rect(w.footer).unwrap();
        assert!(
            foot.y >= list.bottom() && foot.x == list.x && foot.w == list.w,
            "{foot:?} under {list:?}"
        );
        let [before, after] = crate::game::toolbox::drag_grip(&mut t, w.window, [100.0, 60.0]);
        let foot_after = t.rect(w.footer).unwrap();
        assert!(
            (foot_after.w - foot.w - 100.0).abs() < 1e-3,
            "{foot_after:?}"
        );
        assert!(
            (foot_after.y - foot.y - 60.0).abs() < 1e-3,
            "{foot_after:?}"
        );
        assert!((after.w - before.w - 100.0).abs() < 1e-3, "{after:?}");
        let grown = t.rect(w.list).unwrap();
        assert!((grown.w - list.w - 100.0).abs() < 1e-3, "{grown:?}");
        assert!((grown.h - list.h - 60.0).abs() < 1e-3, "{grown:?}");
        let d = t.rect(w.rows[0].description).unwrap();
        assert!((d.w - desc.w - 100.0).abs() < 1e-3, "{d:?}");
        let c = t.rect(w.check(5).unwrap()).unwrap();
        assert!((c.x - check.x - 100.0).abs() < 1e-3, "{c:?}");
    }

    /// At every interface size the window is on the
    /// screen (the columns narrow on a narrow one), the first check box
    /// inside it, the leader buttons form rows. Fails with `fit` held at 1 (the
    /// Level4 window passes the screen's right).
    #[test]
    fn it_fits_the_screen_at_every_size() {
        for level in UiScaleLevel::ALL {
            let heights = crate::game::test_support::stepped_heights();
            let mut t = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &heights,
                [1280, 800],
            ));
            let mut w = open(&mut t);
            w.set_rows(&mut t, &[row(1)]);
            let r = t.rect(w.window).unwrap();
            assert!(
                r.x >= 0.0 && r.right() <= t.scale().screen[0] + 1e-3,
                "{level:?} {r:?}"
            );
            let first = t.abs_rect(w.check(0).unwrap()).unwrap();
            assert!(first.x >= r.x, "{level:?} {first:?}");
            let form = crate::game::form::Form::at(t.scale());
            let leader = t.rect(w.leader_button(0).unwrap()).unwrap();
            assert!((leader.h - form.row_h).abs() < 1e-3, "{level:?}");
            assert_eq!(
                crate::game::form::row_mismatches(&t, w.window),
                Vec::<String>::new()
            );
        }
    }

    ///The list's rows step by the
    /// leader buttons' drawn bodies, the form gap apart. Fails with the shared
    /// form gap between the rects.
    #[test]
    fn list_rows_are_a_gap_apart_as_drawn() {
        let mut t = tree();
        let mut w = open(&mut t);
        w.set_rows(&mut t, &[row(1), row(2)]);
        let body = |t: &Tree, i| {
            let id = w.leader_button(i).unwrap();
            crate::game::toolbox::button_body(t.abs_rect(id).unwrap())
        };
        let (a, b) = (body(&t, 0), body(&t, 1));
        assert!((b.y - a.bottom() - super::GAP).abs() < 1e-3, "{a:?} {b:?}");
    }
}
