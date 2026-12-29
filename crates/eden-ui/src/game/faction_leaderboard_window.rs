//!GWToolbox's Faction Leaderboard window
//!(`Windows/FactionLeaderboardWindow.cpp` `Draw`, d67747b9b): a header (Rank,
//!Allegiance, Faction, Outpost, Guild), one line per capture table entry with a
//!"Wiki" button, or "Enter a Canthan outpost to see data". The rows are the
//!host's (`eden_client::qol::faction_leaderboard`).
//!
//! **OURS**: GWToolbox's window is `ImGui` (no client form), so it is the
//! client's captioned window with labels at GWToolbox's column offsets (50 / 80
//! / 80 / 200 px, `Draw` 19-31); the outpost is the client's map name string.
//!
//! Source: layout and labels from GWToolbox++ `FactionLeaderboardWindow`.

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::form::Form;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenFactionLeaderboard";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The client width (**OURS**: GWToolbox's 300 × 250 first size is too
/// narrow for its own columns; wide enough for a
/// 32-letter guild name and its tag on one line: 830, as the Small size's
/// text is wider in units and wrapped it at 760).
/// The height follows the rows (`client_height`). In a wider window the
/// guild column takes the rest and Wiki stays at the right edge
/// ([`LeaderboardWindow::lay`]); in a narrower one the rows scroll sideways.
pub const SIZE: [Unit; 2] = [830.0, 0.0];
/// The narrowest the rows' view gets on a small
/// screen (**OURS**).
const MIN_VISIBLE: Unit = 200.0;
/// The rows the empty window leaves room for (its line in the middle).
const EMPTY_ROWS: usize = 3;
/// The columns' left edges (`Draw`: 0, then + 50, 80, 80, 200) and the
/// Wiki button's width (`tiny_text_width`).
const COLUMNS: [Unit; 5] = [0.0, 50.0, 130.0, 210.0, 410.0];
/// A little wider than GWToolbox's (its `tiny_text_width` 50 is a hair
/// over the label).
const WIKI_W: Unit = 64.0;
/// The margin around the rows (**OURS**); the rows themselves are the
/// shared form metrics' (`super::form`).
const GAP: Unit = 6.0;
/// The header (`Draw` 23-31).
pub const HEADER: [EdenText; 5] = [
    EdenText::FactionRank,
    EdenText::FactionAllegiance,
    EdenText::FactionFaction,
    EdenText::FactionOutpost,
    EdenText::FactionGuild,
];

/// One row as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderboardRow {
    /// The rank (as drawn).
    pub rank: String,
    /// The allegiance's name string id.
    pub allegiance: u32,
    /// The faction points (as drawn).
    pub faction: String,
    /// The outpost's name string id, else its text.
    pub outpost: Result<u32, String>,
    /// `name [tag]`.
    pub guild: String,
}

/// What a press asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaderboardAction {
    /// The close box.
    Closed,
    /// Row `.0`'s "Wiki".
    Wiki(usize),
}

///From one row's top to the
/// next's, past the Wiki buttons' clear bottom band
/// (`toolbox::BUTTON_CLEAR`): their drawn bodies 8 apart, not 15 (**OURS**).
fn row_pitch(f: Form) -> Unit {
    f.pitch() - super::toolbox::BUTTON_CLEAR[1]
}

/// The client height for `rows` lines (the header, then each row).
#[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
fn client_height(f: Form, rows: usize) -> Unit {
    let lines = rows.max(EMPTY_ROWS) as Unit;
    2.0 * GAP + row_pitch(f) + lines * row_pitch(f)
}

/// The rows' view width on `screen` (at most
/// [`SIZE`]'s) and the client height for `content_h` of rows, the sideways
/// bar's height added when the view is narrower than the rows.
fn view_size(screen: [Unit; 2], content_h: Unit) -> (Unit, Unit) {
    let [left, _, right, _] = client_border(WINDOW_STYLE);
    let view = SIZE[0].min((screen[0] - left - right).max(MIN_VISIBLE));
    let mut probe = ScrollView::horizontal(SIZE[0]);
    let at = Rect::new(0.0, 0.0, view, content_h);
    probe.fit(at);
    let bar_h = content_h - probe.content_rect(at).h;
    (view, content_h + bar_h)
}

fn plain(text: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(text))
}

fn key(key: StringKey) -> LabelText {
    LabelText::Client(TextSlot::new(key))
}

/// The open window.
#[derive(Debug)]
pub struct LeaderboardWindow {
    /// The window.
    pub window: FrameId,
    /// The rows' frames (labels, then the Wiki button last of each row); the
    /// empty line alone with no rows.
    rows: Vec<Vec<FrameId>>,
    /// The rows shown.
    shown: Option<Vec<LeaderboardRow>>,
    /// The client area's sideways view (the rows
    /// scroll when the screen is narrower than [`SIZE`]), the rows' parent.
    body: FrameId,
    /// The rows' left and top in [`Self::body`].
    origin: (Unit, Unit),
    /// The shared form metrics at the scale.
    form: Form,
    /// The size the rows and the screen ask for, as last seen.
    auto: Option<[Unit; 2]>,
    /// The size it was last left at, to tell the player's from its own.
    left_at: [Unit; 2],
    /// The width and the height the player gave it (the grip, a saved
    /// size), each `None` while it follows [`Self::auto`].
    chosen: [Option<Unit>; 2],
    /// The screen [`Self::auto`] was taken for.
    screen: [Unit; 2],
    /// The rows' width and the columns [`Self::lay`] last placed.
    laid: Option<(Unit, [Unit; 5])>,
    /// The header's labels.
    heads: Vec<FrameId>,
    /// The columns' left edges: [`COLUMNS`], then moved so each head fits
    /// ([`Self::measure`]).
    columns: [Unit; 5],
}

impl LeaderboardWindow {
    /// Opens it over `rows`.
    pub fn open(tree: &mut Tree, rows: &[LeaderboardRow]) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        // Centred on the screen, as far as it fits.
        let form = Form::at(tree.scale());
        let (view, client_h) = view_size(tree.scale().screen, client_height(form, rows.len()));
        let (w, h) = (left + view + right, top + client_h + bottom);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                key(StringKey::Eden {
                    text: EdenText::FactionTitle,
                    num: None,
                }),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [0.0, 0.0],
            FRAME_NAME,
        );
        tree.set_toolbox_look(window);
        let mut side = ScrollView::horizontal(SIZE[0]);
        let body_rect = Rect::new(left, top, view, client_h);
        side.fit(body_rect);
        let body = tree.add(window, FrameSpec::new(body_rect, Box::new(side)));
        let origin = (GAP, GAP);
        let heads = HEADER
            .iter()
            .map(|&text| {
                let text = key(StringKey::Eden { text, num: None });
                Self::label(tree, body, Rect::default(), text)
            })
            .collect();
        tree.raise_top_level(window);
        let mut w = Self {
            window,
            rows: Vec::new(),
            shown: None,
            body,
            origin,
            form,
            auto: None,
            left_at: [w, h],
            chosen: [None; 2],
            screen: tree.scale().screen,
            laid: None,
            heads,
            columns: COLUMNS,
        };
        w.update(tree, rows);
        super::toolbox::place(tree, window, super::toolbox::key::FACTION_LEADERBOARD);
        w
    }

    /// Each frame with the resources, before [`Self::update`]: the columns
    /// moved so each head fits with its gap, the room taken from the
    /// others ([`super::measure::fit_heads`]; GWToolbox's English heads fit
    /// its offsets, the translations not), at the opening width.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut super::Resources) {
        let scale = *tree.scale();
        let row_w = SIZE[0] - 2.0 * GAP - WIKI_W;
        // Each column to the next one's left, the last to the rows' end.
        let nexts = COLUMNS.iter().skip(1).copied().chain([row_w]);
        let mut widths = [0.0; 5];
        for ((w, x), next) in widths.iter_mut().zip(COLUMNS).zip(nexts) {
            *w = next - x;
        }
        let mut need = [0.0; 5];
        for (n, &text) in need.iter_mut().zip(HEADER.iter()) {
            let label = key(StringKey::Eden { text, num: None });
            let m = super::measure::Measure::line(u32::MAX);
            let Some([w, _]) = super::measure::label_size(res, &scale, &label, &[], m) else {
                return;
            };
            *n = (w + GAP).ceil();
        }
        super::measure::fit_heads(&mut widths, &need);
        let mut columns = [0.0; 5];
        let mut x = 0.0;
        for (c, w) in columns.iter_mut().zip(widths) {
            *c = x;
            x += w;
        }
        self.columns = columns;
        self.lay(tree);
    }

    /// Sized to its rows
    /// and cut to the screen (the rows scroll sideways under a bar,
    /// GWToolbox's `ImGui` window scrolls) when the rows or the screen
    /// change. A width or a height the player gave it by the grip is kept:
    /// only the height grows, when more rows need it. The body takes the
    /// client the window has and the rows its width. The host's `update`
    /// calls it each frame; nothing moves while it fits.
    pub fn keep_on_screen(&mut self, tree: &mut Tree) {
        let Some(mut r) = tree.rect(self.window) else {
            return;
        };
        // Its caption alone: the size waits for the restore.
        if tree.is_collapsed(self.window) {
            return;
        }
        let screen = tree.scale().screen;
        let rows = self.shown.as_ref().map_or(0, Vec::len);
        let (view, client_h) = view_size(screen, client_height(self.form, rows));
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let auto = [left + view + right, top + client_h + bottom];
        #[allow(clippy::float_cmp, reason = "any other screen")]
        if self.screen == screen {
            let axes = self.chosen.iter_mut().zip([r.w, r.h]).zip(self.left_at);
            for ((chosen, now), was) in axes {
                if (now - was).abs() > 0.01 {
                    *chosen = Some(now);
                }
            }
        } else {
            // The tree cut it to the new screen: not the player's size.
            self.screen = screen;
            self.auto = None;
        }
        // A saved height may be from fewer rows.
        let short = r.h + 0.01 < auto[1].min(tree.keep_area(self.window).h);
        if self.auto != Some(auto) || short {
            self.auto = Some(auto);
            // The rows scroll sideways only: the least height holds them.
            tree.set_min_size(self.window, [0.0, auto[1]]);
            let [w, h] = self.chosen;
            let size = [w.unwrap_or(auto[0]), h.map_or(auto[1], |h| h.max(auto[1]))];
            tree.set_rect(self.window, Rect::new(r.x, r.y, size[0], size[1]));
            r = tree.rect(self.window).unwrap_or(r);
        }
        self.left_at = [r.w, r.h];
        let body = Rect::new(
            left,
            top,
            (r.w - left - right).max(0.0),
            (r.h - top - bottom).max(0.0),
        );
        if tree.rect(self.body) != Some(body) {
            if let Some(v) = tree.control_mut::<ScrollView>(self.body) {
                v.fit(body);
            }
            tree.set_rect(self.body, body);
        }
        self.lay(tree);
    }

    /// Places the header and the rows by the body's width, the one place
    /// they are moved: the first four columns keep theirs, Wiki stands at
    /// the right edge and the guild column takes the rest between
    /// (GWToolbox's `Draw`). It acts when the width, the columns or the rows
    /// changed.
    fn lay(&mut self, tree: &mut Tree) {
        // Narrower than the rows, they scroll.
        let body = tree.rect(self.body).map_or(0.0, |b| b.w);
        let width = body.max(SIZE[0]) - 2.0 * GAP;
        #[allow(clippy::float_cmp, reason = "a re-layout on any change")]
        if self.laid == Some((width, self.columns)) {
            return;
        }
        self.laid = Some((width, self.columns));
        let ((x0, y0), f) = (self.origin, self.form);
        // Each column's left and the next one's, the last to Wiki's left.
        let nexts = self.columns.iter().skip(1).copied();
        let cells = self
            .columns
            .iter()
            .copied()
            .zip(nexts.chain([width - WIKI_W]));
        for (&id, (x, next)) in self.heads.iter().zip(cells.clone()) {
            tree.set_rect(id, f.row(x0 + x, y0, next - x));
        }
        let mut y = y0 + row_pitch(f);
        for row in &self.rows {
            let [texts @ .., wiki] = row.as_slice() else {
                continue;
            };
            if texts.is_empty() {
                // The empty line alone.
                let y = y0 + client_height(f, 0) * 0.5;
                tree.set_rect(*wiki, f.row(x0, y, width));
                continue;
            }
            for (&id, (x, next)) in texts.iter().zip(cells.clone()) {
                tree.set_rect(id, f.row(x0 + x, y, next - x - GAP));
            }
            tree.set_rect(*wiki, f.row(x0 + width - WIKI_W, y, WIKI_W));
            y += row_pitch(f);
        }
    }

    fn label(tree: &mut Tree, window: FrameId, r: Rect, text: LabelText) -> FrameId {
        let id = tree.add(
            window,
            FrameSpec::new(
                r,
                Box::new(Label::new(
                    text,
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::V_CENTRE),
                )),
            ),
        );
        tree.set_mouse_enabled(id, false);
        id
    }

    /// Shows `rows` (rebuilt only when they changed).
    pub fn update(&mut self, tree: &mut Tree, rows: &[LeaderboardRow]) {
        self.keep_on_screen(tree);
        if self.shown.as_deref() == Some(rows) {
            return;
        }
        for id in self.rows.drain(..).flatten() {
            tree.remove(id);
        }
        // Built without a place: `lay` gives each frame its own.
        let at = Rect::default();
        if rows.is_empty() {
            let text = key(StringKey::Eden {
                text: EdenText::FactionEmpty,
                num: None,
            });
            self.rows.push(vec![Self::label(tree, self.body, at, text)]);
        }
        for row in rows {
            let texts = [
                plain(&row.rank),
                key(StringKey::Id(row.allegiance)),
                plain(&row.faction),
                match &row.outpost {
                    Ok(id) => key(StringKey::Id(*id)),
                    Err(text) => plain(text),
                },
                plain(&row.guild),
            ];
            let mut frames: Vec<FrameId> = texts
                .into_iter()
                .map(|text| Self::label(tree, self.body, at, text))
                .collect();
            frames.push(tree.add(
                self.body,
                FrameSpec::new(
                    at,
                    Box::new(Button::new(
                        key(StringKey::Eden {
                            text: EdenText::FactionWiki,
                            num: None,
                        }),
                        TextSource::Runtime,
                        ButtonSkin::Standard,
                    )),
                ),
            ));
            self.rows.push(frames);
        }
        self.shown = Some(rows.to_vec());
        self.laid = None;
        // The height follows the rows.
        self.keep_on_screen(tree);
    }

    /// A notify of this window's, as an action.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<LeaderboardAction> {
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(LeaderboardAction::Closed),
            Notify::Activated(id) => self
                .rows
                .iter()
                .position(|r| r.len() > 1 && r.last() == Some(&id))
                .map(LeaderboardAction::Wiki),
            _ => None,
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{LeaderboardAction, LeaderboardRow, LeaderboardWindow};
    use crate::game::Notify;

    fn row(rank: &str) -> LeaderboardRow {
        LeaderboardRow {
            rank: rank.to_owned(),
            allegiance: 27_710,
            faction: "12000".to_owned(),
            outpost: Err("Map 77".to_owned()),
            guild: "Guild [TAG]".to_owned(),
        }
    }

    /// No rows shows the empty line alone; a row's Wiki button answers
    /// with its index; new rows replace the old frames. Fails if `notify` takes
    /// the empty line as a row.
    #[test]
    fn faction_leaderboard_window_lists_rows_and_answers_wiki() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let mut w = LeaderboardWindow::open(&mut tree, &[]);
        assert_eq!(w.rows.len(), 1);
        let empty = w.rows[0][0];
        assert_eq!(w.notify(Notify::Activated(empty)), None);

        w.update(&mut tree, &[row("1"), row("2")]);
        assert_eq!(w.rows.len(), 2);
        let wiki = *w.rows[1].last().expect("the button");
        assert_eq!(
            w.notify(Notify::Activated(wiki)),
            Some(LeaderboardAction::Wiki(1))
        );
        assert_eq!(
            w.notify(Notify::CloseClicked(w.window)),
            Some(LeaderboardAction::Closed)
        );
        w.close(&mut tree);
    }

    /// The rows are the shared form rows: a Wiki button
    /// is a button's native height and the rows are [`row_pitch`] apart (a
    /// form pitch less the buttons' clear bottom band).
    /// Fails with 24-unit rows.
    #[test]
    fn faction_leaderboard_rows_use_the_shared_metrics() {
        let mut tree = crate::game::test_support::tree([1024, 768]);

        let w = LeaderboardWindow::open(&mut tree, &[row("1"), row("2")]);
        let f = crate::game::form::Form::at(tree.scale());
        let a = tree.rect(*w.rows[0].last().expect("wiki")).expect("rect");
        let b = tree.rect(*w.rows[1].last().expect("wiki")).expect("rect");
        assert!((a.h - f.row_h).abs() < 1e-3 && (b.y - a.y - super::row_pitch(f)).abs() < 1e-3);
        assert_eq!(
            crate::game::form::row_mismatches(&tree, w.window),
            Vec::<String>::new()
        );
        w.close(&mut tree);
    }

    /// The window at `size`, as the grip leaves it.
    fn drag(tree: &mut crate::game::Tree, w: &LeaderboardWindow, size: [f32; 2]) {
        let r = tree.rect(w.window).expect("the window");
        tree.set_rect(w.window, crate::game::Rect::new(0.0, 0.0, size[0], size[1]));
        assert!(tree.rect(w.window).is_some_and(|n| n != r), "dragged");
    }

    /// Dragged wider: Wiki keeps its distance to the right edge, the guild
    /// column takes the rest and the others stay. Dragged narrower the rows
    /// keep their opening width and scroll; back at the opening size every
    /// frame is where it opened. Fails if `lay` keeps the opening width.
    #[test]
    fn the_guild_column_and_wiki_follow_a_dragged_width() {
        let mut tree = crate::game::test_support::tree([1600, 1200]);
        let rows = [row("1"), row("2")];
        let mut w = LeaderboardWindow::open(&mut tree, &rows);
        let all = |t: &crate::game::Tree, w: &LeaderboardWindow| -> Vec<crate::game::Rect> {
            let frames = w.heads.iter().chain(w.rows.iter().flatten());
            frames.map(|&id| t.rect(id).expect("placed")).collect()
        };
        let opened = all(&tree, &w);
        let r = tree.rect(w.window).expect("the window");
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;

        drag(&mut tree, &w, [r.w + 300.0, r.h]);
        w.update(&mut tree, &rows);
        let wide = all(&tree, &w);
        // The heads, then each row: four columns, the guild, Wiki.
        for (i, (a, b)) in opened.iter().zip(&wide).enumerate() {
            let (dx, dw) = match i {
                4 | 9 | 15 => (0.0, 300.0),
                10 | 16 => (300.0, 0.0),
                _ => (0.0, 0.0),
            };
            assert!(
                near(b.x, a.x + dx) && near(b.w, a.w + dw),
                "{i}: {a:?} {b:?}"
            );
        }

        drag(&mut tree, &w, [r.w - 300.0, r.h]);
        w.update(&mut tree, &rows);
        assert_eq!(all(&tree, &w), opened, "narrower: the rows scroll");
        assert!(near(
            tree.rect(w.window).expect("the window").w,
            r.w - 300.0
        ));

        drag(&mut tree, &w, [r.w, r.h]);
        w.update(&mut tree, &rows);
        assert_eq!(all(&tree, &w), opened);
    }

    /// The size the player gave it stays when the rows change (the height
    /// grows when they need more), when it is collapsed and restored, and
    /// comes back after a smaller screen; a window never dragged follows its
    /// rows. Fails if `keep_on_screen` ignores `chosen`.
    #[test]
    fn a_dragged_size_outlives_a_change_of_rows_or_screen() {
        use crate::game::{ScaleInputs, UiScale, UiScaleLevel};
        let mut tree = crate::game::test_support::tree([1600, 1200]);
        let rows: Vec<_> = (0..12).map(|i| row(&i.to_string())).collect();
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let size = |t: &crate::game::Tree, w: &LeaderboardWindow| {
            let r = t.rect(w.window).expect("the window");
            [r.w, r.h]
        };
        let mut w = LeaderboardWindow::open(&mut tree, &[]);
        let empty = size(&tree, &w);
        w.update(&mut tree, &rows);
        let full = size(&tree, &w);
        assert!(near(full[0], empty[0]) && full[1] > empty[1]);
        w.update(&mut tree, &[]);
        assert_eq!(size(&tree, &w), empty, "never dragged: it follows");

        // Wider only: the width stays, the height follows the rows.
        drag(&mut tree, &w, [empty[0] + 200.0, empty[1]]);
        w.update(&mut tree, &[]);
        w.update(&mut tree, &rows);
        let [ww, wh] = size(&tree, &w);
        assert!(near(ww, empty[0] + 200.0) && near(wh, full[1]), "{ww} {wh}");

        // Collapsed while the rows change: the caption alone, then whole.
        tree.set_collapsible(w.window, true);
        assert!(tree.set_collapsed(w.window, true));
        w.update(&mut tree, &[]);
        assert!(size(&tree, &w)[1] < empty[1], "still collapsed");
        assert!(tree.set_collapsed(w.window, false));
        w.update(&mut tree, &[]);
        let [ww, wh] = size(&tree, &w);
        assert!(
            near(ww, empty[0] + 200.0) && near(wh, empty[1]),
            "{ww} {wh}"
        );

        // Taller than its rows: kept too.
        drag(&mut tree, &w, [empty[0] + 200.0, full[1] + 50.0]);
        w.update(&mut tree, &[]);
        w.update(&mut tree, &rows);
        let dragged = size(&tree, &w);
        assert!(near(dragged[0], empty[0] + 200.0) && near(dragged[1], full[1] + 50.0));

        // A smaller screen cuts it; back on the first one it is whole.
        let screen = |t: &mut crate::game::Tree, px| {
            t.set_scale(UiScale::new(
                ScaleInputs::desktop(UiScaleLevel::Normal),
                &crate::game::test_support::heights(),
                px,
            ));
        };
        screen(&mut tree, [900, 1200]);
        w.update(&mut tree, &rows);
        assert!(size(&tree, &w)[0] < dragged[0]);
        screen(&mut tree, [1600, 1200]);
        w.update(&mut tree, &rows);
        let back = size(&tree, &w);
        assert!(
            near(back[0], dragged[0]) && near(back[1], dragged[1]),
            "{back:?}"
        );
    }

    /// Opened at one
    /// interface size, then a larger one: the next update cuts it to the
    /// screen (its rows scroll sideways) and keeps it on screen. Fails without
    /// `keep_on_screen` in `update`.
    #[test]
    fn it_comes_back_on_screen_after_a_size_change() {
        use crate::game::{ScaleInputs, UiScale, UiScaleLevel};
        for level in UiScaleLevel::ALL {
            let mut tree = crate::game::test_support::tree([1280, 800]);
            let mut w = LeaderboardWindow::open(&mut tree, &[]);
            tree.set_scale(UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::heights(),
                [1100, 640],
            ));
            w.update(&mut tree, &[]);
            let r = tree.rect(w.window).expect("the window");
            let [sw, sh] = tree.scale().screen;
            assert!(r.x >= 0.0 && r.y >= 0.0, "{level:?}: {r:?}");
            assert!(r.right() <= sw + 1e-3, "{level:?}: {r:?} on {sw}");
            assert!(r.bottom() <= sh + 1e-3, "{level:?}");
            // Narrower than the rows, they scroll.
            let body = tree.rect(w.body).expect("the rows' view");
            assert!(body.right() <= r.w + 1e-3, "{level:?}: {body:?} in {r:?}");
        }
    }
}
