//! Where every frame goes: the forms' rows for the window's size, and the
//! measured text heights.

use super::parts::{Composite, MENU_ARROW, form_rect};
use super::{
    ALLY_TITLE_STYLE, CategoryFrames, GuildWindow, HEADER_STYLE, InviteBox, InviteList, MIN_SIZE,
    Nav,
};
use crate::game::skills_window::parts::{BOX_BORDER, header_h};
use crate::game::text::LabelText;
use crate::game::widgets::button::{CHECK_BORDER_SUM, check_native_height};
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::label::Label;
use crate::game::widgets::tab::Tab;
use crate::game::widgets::window_frame::client_border;
use crate::game::{FrameId, Rect, Resources, Tree, Unit, dlg_msg};
use eden_client::ui_forms::UiForms;
/// The tab strip (as the chat's, the Hero and Options windows'): the first tab
/// 8 in, each 26 tall…
const TAB_STRIP_X: Unit = 8.0;
/// See [`TAB_STRIP_X`].
const TAB_HEIGHT: Unit = 26.0;
/// …and the page area reaching 2 up into the strip.
const PAGE_OVERLAP: Unit = 2.0;
/// A tab's width before its label lands. First frames only (the client sizes a
/// tab to its label).
const TAB_FALLBACK_W: Unit = 90.0;
/// The space each history row adds under its text (Assumed: about half a line).
const HISTORY_ROW_GAP: Unit = 8.0;
/// The space between a history row's date and its event (assumed).
const HISTORY_DATE_GAP: Unit = 4.0;
/// A category's header spans the width; its rows are indented by this, with
/// half a line under the header.
const CATEGORY_INDENT: Unit = 16.0;
/// The space above and below a member row's content.
const ROW_BORDER: Unit = 1.0;
/// A member row: the menu button at the left, this gap after it;
const MENU_GAP: Unit = 2.0;
/// the status at the right, at least this wide;
const STATUS_MIN_W: Unit = 100.0;
/// this gap before the status, and the name in the rest.
const STATUS_GAP: Unit = 8.0;
/// Forms file 96337 `[GuildInviteEdit]` `DefSize = 200, 24`: the invite box's
/// height.
const INVITE_BOX_H: Unit = 24.0;
/// The width the invite button adds to a check-skin button's own.
pub(super) const INVITE_BUTTON_EXTRA_W: Unit = 16.0;
/// `[GuildInvitation]` `DefSize = 200, 38`: an invitation's height.
const INVITATION_H: Unit = 38.0;
/// `[GuildAllianceMember]` `DefSize = 200, 52`: an ally's height.
const ALLY_H: Unit = 52.0;
/// An alliance button's width (`[GuildAlliance-IncomingInvites]`
/// `BtnKick = 300, 432, 150, 0, rb`).
const ALLY_BUTTON_MIN_W: Unit = 150.0;
/// The alliance buttons' codes in their order from the right.
const ALLY_BUTTON_ORDER: [u32; 5] = [7, 5, 4, 3, 6];

/// The invite button's native size: the check skin's round one line of text,
/// its label's box at least square, and [`INVITE_BUTTON_EXTRA_W`].
pub(super) fn invite_button_size(scale: &crate::game::UiScale) -> [Unit; 2] {
    let h = check_native_height(scale);
    let [border_w, border_h] = CHECK_BORDER_SUM;
    [h - border_h + border_w + INVITE_BUTTON_EXTRA_W, h]
}

/// What every page of [`GuildWindow::layout`] reads: the forms, the root
/// size, the scale and the line heights.
#[derive(Clone, Copy)]
struct Metrics<'f> {
    forms: &'f UiForms,
    scale: crate::game::UiScale,
    root: [Unit; 2],
    line: Unit,
    header_line: Unit,
    button_h: Unit,
}

impl Metrics<'_> {
    /// Places `id` at `form`'s `ctl` in a client of size `at`, if the forms
    /// have it.
    fn place(
        &self,
        tree: &mut Tree,
        id: FrameId,
        form: &'static str,
        ctl: &'static str,
        at: [Unit; 2],
        native: [Unit; 2],
    ) {
        if let Some(r) = form_rect(self.forms, form, ctl, at, native, self.root) {
            set_rect(tree, id, r);
        }
    }
}

/// Sets `id`'s rect when it changed: the window is laid out every frame, and
/// a set rect costs a layout pass of the whole tree.
pub(super) fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

/// The room inside a bordered box at `boxed`.
fn inside_border(boxed: Rect) -> Rect {
    let [left, top, right, bottom] = BOX_BORDER;
    Rect::new(
        boxed.x + left,
        boxed.y + top,
        (boxed.w - left - right).max(0.0),
        (boxed.h - top - bottom).max(0.0),
    )
}

/// The first text of the frame `id` over the whole of it.
fn fill(tree: &mut Tree, id: FrameId, [w, h]: [Unit; 2]) {
    if let Some(c) = tree.control_mut::<Composite>(id)
        && let Some(item) = c.items.first_mut()
    {
        item.rect = Rect::new(0.0, 0.0, w, h);
    }
}

/// The height of `id`'s first text wrapped at `width`, once it has landed.
fn first_height(
    tree: &mut Tree,
    id: FrameId,
    width: Unit,
    scale: &crate::game::UiScale,
    res: &mut Resources,
) -> Option<Unit> {
    let c = tree.control_mut::<Composite>(id)?;
    c.items.first()?.measure(width, scale, res)
}

impl GuildWindow {
    /// Places every frame for the window's size. `forms` is the archive's
    /// forms file (else Eden's own layout); `res` measures texts that wrap
    /// (else one line each).
    pub fn layout(
        &self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        mut res: Option<&mut Resources>,
    ) {
        let forms = super::parts::PLAIN.or(forms, "GuildNav");
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let root = [scale.screen[0], scale.screen[1]];
        let line = crate::game::screens::char_select::text_height(u32::MAX, &scale);
        let header_line = crate::game::screens::char_select::text_height(HEADER_STYLE, &scale);
        let button_h = crate::game::widgets::button::native_height(&scale);
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        set_rect(tree, self.body, Rect::new(left, top, w, h));
        let size = [w, h];
        let metrics = Metrics {
            forms,
            scale,
            root,
            line,
            header_line,
            button_h,
        };
        if let Some([title, text]) = self.unguilded {
            self.layout_unguilded(tree, &metrics, res.as_deref_mut(), [title, text], size);
        }
        let Some(nav) = &self.nav else {
            return;
        };
        let page = Self::layout_nav(tree, &metrics, res.as_deref_mut(), nav, size);
        if res.is_some() && self.hold_tab_row(tree, nav, frame) {
            self.layout(tree, Some(forms), res);
            return;
        }
        let psize = [page.w, page.h];
        self.layout_roster(tree, &metrics, res.as_deref_mut(), nav, page);
        Self::layout_motd(tree, &metrics, nav, page);
        Self::layout_history(tree, &metrics, res.as_deref_mut(), nav);
        // The invitations page (`[GuildInviteIncoming-Guilded]`).
        for l in &self.incoming {
            metrics.place(
                tree,
                l.frame,
                "GuildInviteIncoming-Guilded",
                "InviteGuest",
                psize,
                psize,
            );
            Self::layout_list(tree, forms, l, root, line, button_h);
        }
        self.layout_alliance_page(tree, &metrics, res, nav, page);
        self.layout_overlay(tree);
    }

    /// OURS (as the Hero window's): the window's least width holds the tab
    /// row once its labels are measured (the form's `SizeMin` cuts it in
    /// longer languages); `true` when a narrower window grew to it.
    fn hold_tab_row(&self, tree: &mut Tree, nav: &Nav, frame: Rect) -> bool {
        if !nav.tabs.iter().all(|&t| tree.visible(t)) {
            return false;
        }
        let strip = nav
            .tabs
            .last()
            .and_then(|&t| tree.rect(t))
            .map_or(0.0, |r| r.x + r.w);
        let pages_w = tree.rect(nav.pages).map_or(0.0, |r| r.w);
        let least = (frame.w - pages_w + strip).max(MIN_SIZE[0]);
        if (self.least_w.get() - least).abs() < 0.01 {
            return false;
        }
        self.least_w.set(least);
        tree.set_min_size(self.window, [least, MIN_SIZE[1]]);
        if frame.w >= least {
            return false;
        }
        set_rect(
            tree,
            self.window,
            Rect::new(frame.x, frame.y, least, frame.h),
        );
        true
    }

    /// The unguilded invitations page (`[GuildInviteIncoming-Unguilded]`).
    fn layout_unguilded(
        &self,
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        res: Option<&mut Resources>,
        [title, text]: [FrameId; 2],
        size: [Unit; 2],
    ) {
        let Metrics {
            forms,
            scale,
            root,
            line,
            header_line,
            button_h,
            ..
        } = *metrics;
        let [w, _] = size;
        metrics.place(
            tree,
            title,
            "GuildInviteIncoming-Unguilded",
            "TxtCreateTitle",
            size,
            [w, header_line],
        );
        // The create text: its native height, the text wrapped at the width.
        let text_h = res
            .and_then(|r| first_height(tree, text, w, &scale, r))
            .unwrap_or(line);
        metrics.place(
            tree,
            text,
            "GuildInviteIncoming-Unguilded",
            "TxtCreate",
            size,
            [w, text_h],
        );
        fill(tree, text, [w, text_h]);
        let lists = ["InviteMember", "InviteGuest"];
        for (l, ctl) in self.incoming.iter().zip(lists) {
            metrics.place(
                tree,
                l.frame,
                "GuildInviteIncoming-Unguilded",
                ctl,
                size,
                [w, 0.0],
            );
            Self::layout_list(tree, forms, l, root, line, button_h);
        }
    }

    /// The nav's title, status, travel button, tab strip and pages; the
    /// pages' client rect.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client area's w, h and the pens x, y"
    )]
    fn layout_nav(
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        mut res: Option<&mut Resources>,
        nav: &Nav,
        size: [Unit; 2],
    ) -> Rect {
        let Metrics {
            scale,
            line,
            header_line,
            button_h,
            ..
        } = *metrics;
        let [w, h] = size;
        // `[GuildNav]`: the title, the status (its native height up to the
        // pages' top, measured when its string has landed), the travel
        // button (native, at least 120), the pages.
        // The title's native height is its header style's line
        // (at Level4 the default line is shorter than the header face), or
        // its ink where a scaled CJK glyph is taller.
        let title_key = tree
            .control_mut::<Label>(nav.title)
            .and_then(|l| l.text_key());
        let title_h = res
            .as_deref_mut()
            .zip(title_key)
            .and_then(|(r, key)| {
                let m = crate::game::measure::Measure::wrapped(HEADER_STYLE, w).ink();
                crate::game::measure::label_size(
                    r,
                    &scale,
                    &LabelText::Client(crate::game::strings::TextSlot::new(key)),
                    &[],
                    m,
                )
            })
            .map_or(header_line, |[_, h]| h.max(header_line));
        metrics.place(tree, nav.title, "GuildNav", "TxtGuild", size, [w, title_h]);
        let status_h = res
            .as_deref_mut()
            .and_then(|r| first_height(tree, nav.status, w, &scale, r))
            .unwrap_or(line);
        metrics.place(
            tree,
            nav.status,
            "GuildNav",
            "TxtStatus",
            size,
            [w, status_h],
        );
        fill(tree, nav.status, [w, status_h]);
        metrics.place(
            tree,
            nav.travel,
            "GuildNav",
            "BtnTravel",
            size,
            [0.0, button_h],
        );
        metrics.place(tree, nav.pages, "GuildNav", "Pages", size, [w, h]);
        let pages = tree.rect(nav.pages).unwrap_or_default();
        let mut x = TAB_STRIP_X;
        let mut all_measured = true;
        for &t in &nav.tabs {
            let measured = res.as_deref_mut().and_then(|r| {
                tree.control_mut::<Tab>(t)
                    .and_then(|tab| tab.native_width(r, &scale, t))
            });
            all_measured &= measured.is_some();
            let tw = measured
                .unwrap_or(TAB_FALLBACK_W)
                .max(2.0 * crate::game::widgets::tab::TAB_SIDE);
            set_rect(tree, t, Rect::new(x, 0.0, tw, TAB_HEIGHT.min(pages.h)));
            x += tw;
        }
        // OURS: the client's labels are measured before its first
        // draw; Eden's land a frame or more later, so the strip stays hidden
        // until every label is measured rather than shifting from the
        // fallback widths.
        if res.is_some() {
            for &t in &nav.tabs {
                tree.set_visible(t, all_measured);
            }
        }
        let page_top = (TAB_HEIGHT - PAGE_OVERLAP).max(0.0);
        let page = Rect::new(0.0, page_top, pages.w, (pages.h - page_top).max(0.0));
        for &b in &nav.bodies {
            set_rect(tree, b, page);
        }
        // Every page's frames are laid out in the
        // item's client rect.
        let client = crate::game::widgets::page_item::page_item_client(page.w, page.h);
        for &c in &nav.clients {
            set_rect(tree, c, client);
        }
        Rect::new(0.0, 0.0, client.w, client.h)
    }

    /// The roster page (`[GuildRoster] Members`): the box, the view inside
    /// its border, the categories stacked.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client area's w, h and the pens x, y"
    )]
    fn layout_roster(
        &self,
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        mut res: Option<&mut Resources>,
        nav: &Nav,
        page: Rect,
    ) {
        let line = metrics.line;
        let psize = [page.w, page.h];
        metrics.place(tree, nav.roster_box, "GuildRoster", "Members", psize, psize);
        let [cape, _] = nav.capes;
        let whole = Rect::new(0.0, 0.0, page.w, page.h);
        let at = form_rect(
            metrics.forms,
            "GuildRoster",
            "Tabard",
            psize,
            psize,
            metrics.root,
        );
        set_rect(tree, cape, at.unwrap_or(whole));
        let boxed = tree.rect(nav.roster_box).unwrap_or_default();
        set_rect(tree, nav.roster, inside_border(boxed));
        Self::lay_rows(tree, nav.roster, |tree, width| {
            let mut y = 0.0;
            for c in &nav.categories {
                let view = self.view.categories.iter().find(|v| v.rank == c.rank);
                let invite = view
                    .and_then(|v| v.invite)
                    .and_then(|w| nav.invite_boxes.iter().find(|b| b.kind == w.kind));
                let open = view.is_some_and(|v| !v.collapsed);
                y = Self::layout_category_head(
                    tree,
                    metrics,
                    res.as_deref_mut(),
                    c,
                    (invite, open),
                    [y, width],
                );
                let x0 = CATEGORY_INDENT;
                let cw = (width - x0).max(0.0);
                // The rows: the menu button, the status (at least 100) at the right,
                // the name between; 1 above and below. All three are centred down the
                // row.
                let [arrow_w, arrow_h] = MENU_ARROW;
                let row_h = line.max(arrow_h) + 2.0 * ROW_BORDER;
                let text_y = (row_h - line) * 0.5;
                for &(row, arrow, _) in &c.rows {
                    set_rect(tree, row, Rect::new(x0, y, cw, row_h));
                    set_rect(
                        tree,
                        arrow,
                        Rect::new(0.0, (row_h - arrow_h) * 0.5, arrow_w, arrow_h),
                    );
                    if let Some(comp) = tree.control_mut::<Composite>(row) {
                        let name_x = arrow_w + MENU_GAP;
                        let status_w = STATUS_MIN_W.min((cw - name_x - STATUS_GAP).max(0.0));
                        let status_x = (cw - status_w).max(name_x);
                        let mut it = comp.items.iter_mut();
                        if let Some(name) = it.next() {
                            name.rect = Rect::new(
                                name_x,
                                text_y,
                                (status_x - STATUS_GAP - name_x).max(0.0),
                                line,
                            );
                        }
                        if let Some(status) = it.next() {
                            status.rect = Rect::new(status_x, text_y, status_w, line);
                        }
                    }
                    y += row_h;
                }
            }
            y
        });
    }

    /// The rows of the scrolling list `view`: `lay` places them at a width and
    /// answers their height. They have the view's whole width while no bar
    /// shows, else the room beside it: laid as the bar stood, and again when
    /// their height shows or hides it.
    fn lay_rows(tree: &mut Tree, view: FrameId, mut lay: impl FnMut(&mut Tree, Unit) -> Unit) {
        let rect = tree.rect(view).unwrap_or_default();
        let room = |tree: &mut Tree, height: Option<Unit>| {
            let v = tree.control_mut::<crate::game::widgets::scroll_view::ScrollView>(view)?;
            if let Some(h) = height {
                v.set_content_height(h);
            }
            Some(v.content_rect(rect).w)
        };
        let Some(mut width) = room(tree, None) else {
            return;
        };
        for _ in 0..2 {
            let height = lay(tree, width);
            match room(tree, Some(height)) {
                Some(w) if (w - width).abs() > 0.01 => width = w,
                _ => return,
            }
        }
    }

    /// A category's header, then its invite box and its help line (the
    /// roster's box first, the alliance's help first) from `y` down over
    /// `width`; answers where its rows start.
    fn layout_category_head(
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        res: Option<&mut Resources>,
        c: &CategoryFrames,
        (invite, open): (Option<&InviteBox>, bool),
        [mut y, width]: [Unit; 2],
    ) -> Unit {
        let Metrics {
            forms,
            scale,
            root,
            line,
            ..
        } = *metrics;
        // The header, then half a line.
        set_rect(tree, c.header, Rect::new(0.0, y, width, header_h(tree)));
        y += header_h(tree) + line * 0.5;
        let x0 = CATEGORY_INDENT;
        let cw = (width - x0).max(0.0);
        // A collapsed category's kept box is hidden, not left at its old
        // place over the next category.
        if let Some(b) = invite {
            tree.set_visible(b.frame, open);
        }
        let invite = invite.filter(|_| open);
        let help_h = c.help.map(|help| {
            res.and_then(|r| first_height(tree, help, cw, &scale, r))
                .unwrap_or(line)
        });
        // The help first, then the invite box: half a line between the two, a
        // whole one before the rows.
        if let (Some(help), Some(hh)) = (c.help, help_h) {
            set_rect(tree, help, Rect::new(x0, y, cw, hh));
            fill(tree, help, [cw, hh]);
            y += hh + if invite.is_some() { line * 0.5 } else { line };
        }
        if let Some(b) = invite {
            set_rect(tree, b.frame, Rect::new(x0, y, cw, INVITE_BOX_H));
            Self::layout_invite_box(tree, forms, b, [cw, INVITE_BOX_H], root);
            y += INVITE_BOX_H + line;
        }
        y
    }

    /// The status page's MOTD box (`[GuildMotd]` in its border).
    fn layout_motd(tree: &mut Tree, metrics: &Metrics<'_>, nav: &Nav, page: Rect) {
        let Metrics {
            forms,
            root,
            line,
            header_line,
            button_h,
            ..
        } = *metrics;
        let psize = [page.w, page.h];
        let [bl, bt, ..] = BOX_BORDER;
        // The status page (`[GuildStatus]`): the MOTD box (`[GuildMotd]` in
        // its border) and the history box (`[GuildHistory]`).
        metrics.place(
            tree,
            nav.motd_box,
            "GuildStatus",
            "MOTD",
            psize,
            [page.w, 0.0],
        );
        metrics.place(
            tree,
            nav.history_box,
            "GuildStatus",
            "History",
            psize,
            [page.w, 0.0],
        );
        let motd = inside_border(tree.rect(nav.motd_box).unwrap_or_default());
        let msize = [motd.w, motd.h];
        let [motd_title, author, edit, edit_btn, cancel, submit] = nav.motd;
        let controls = [
            (motd_title, "TxtTitle", [msize[0], header_line]),
            (author, "TxtAuthor", [msize[0], line]),
            (edit, "EditMessage", [msize[0], 0.0]),
            (edit_btn, "BtnEdit", [0.0, button_h]),
            (cancel, "BtnCancel", [0.0, button_h]),
            (submit, "BtnSubmit", [0.0, button_h]),
        ];
        for (id, ctl, native) in controls {
            if let Some(r) = form_rect(forms, "GuildMotd", ctl, msize, native, root) {
                set_rect(tree, id, r.translate([bl, bt]));
            }
        }
        fill(tree, author, [msize[0], line]);
    }

    /// The status page's history box (`[GuildHistory]`) and its rows.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client area's w, h and the pens x, y"
    )]
    fn layout_history(
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        mut res: Option<&mut Resources>,
        nav: &Nav,
    ) {
        let Metrics {
            forms,
            scale,
            root,
            line,
            header_line,
            ..
        } = *metrics;
        let [bl, bt, ..] = BOX_BORDER;
        let history = inside_border(tree.rect(nav.history_box).unwrap_or_default());
        let hsize = [history.w, history.h];
        // A box the screen cut too short for its title (the window at the
        // screen's height under its form's design) shows nothing rather than
        // spill its title and list past the window.
        let fits = hsize[1] >= header_line;
        for (id, ctl, native) in [
            (nav.history_title, "TxtTitle", [hsize[0], header_line]),
            (nav.history, "ListEvents", [hsize[0], 0.0]),
        ] {
            tree.set_visible(id, fits);
            if let Some(r) = form_rect(forms, "GuildHistory", ctl, hsize, native, root) {
                set_rect(tree, id, r.translate([bl, bt]));
            }
        }
        Self::lay_rows(tree, nav.history, |tree, list_w| {
            let mut hy = 0.0;
            for &f in &nav.history_rows {
                // A dated row's date width, then the event after it.
                let date_w = match (res.as_deref_mut(), tree.control_mut::<Composite>(f)) {
                    (Some(r), Some(c)) if c.items.len() > 1 => c
                        .items
                        .first()
                        .and_then(|i| i.measure_width(&scale, r))
                        .map_or(0.0, |w| w + HISTORY_DATE_GAP),
                    _ => 0.0,
                };
                let event_w = (list_w - date_w).max(0.0);
                let rh = res
                    .as_deref_mut()
                    .and_then(|r| {
                        tree.control_mut::<Composite>(f).and_then(|c| {
                            c.items.last().and_then(|i| i.measure(event_w, &scale, r))
                        })
                    })
                    .unwrap_or(line)
                    + HISTORY_ROW_GAP;
                set_rect(tree, f, Rect::new(0.0, hy, list_w, rh));
                if let Some(c) = tree.control_mut::<Composite>(f) {
                    let n = c.items.len();
                    for (k, item) in c.items.iter_mut().enumerate() {
                        item.rect = if k.saturating_add(1) == n {
                            Rect::new(date_w, 0.0, event_w, rh)
                        } else {
                            Rect::new(0.0, 0.0, date_w, rh)
                        };
                    }
                }
                hy += rh;
            }
            hy
        });
    }

    /// The alliance page.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client area's w, h and the pens x, y"
    )]
    fn layout_alliance_page(
        &self,
        tree: &mut Tree,
        metrics: &Metrics<'_>,
        mut res: Option<&mut Resources>,
        nav: &Nav,
        page: Rect,
    ) {
        let Metrics {
            forms,
            root,
            line,
            button_h,
            ..
        } = *metrics;
        let psize = [page.w, page.h];
        let [_, cape] = nav.capes;
        set_rect(tree, cape, Rect::new(0.0, 0.0, page.w, page.h));
        // The alliance page: the invitations at the form's bottom row, the
        // buttons right to left above them (at least 150), the list filling the
        // rest.
        let mut bottom_y = page.h;
        if let Some(l) = &nav.ally_invites {
            metrics.place(
                tree,
                l.frame,
                "GuildAlliance-IncomingInvites",
                "InviteList",
                psize,
                [page.w, 0.0],
            );
            Self::layout_list(tree, forms, l, root, line, button_h);
            bottom_y = tree.rect(l.frame).map_or(bottom_y, |r| r.y);
        }
        let mut bx = page.w;
        let mut row_h: Unit = 0.0;
        for code in ALLY_BUTTON_ORDER {
            let Some(&(_, b)) = nav.ally_buttons.iter().find(|(c, _)| *c == code) else {
                continue;
            };
            if !tree.visible(b) {
                continue;
            }
            // At least 150 each; the client lets a row wider than the page
            // run off its left edge.
            let bw = ALLY_BUTTON_MIN_W;
            bx -= bw;
            set_rect(tree, b, Rect::new(bx, bottom_y - button_h, bw, button_h));
            row_h = row_h.max(button_h);
        }
        let list = Rect::new(0.0, 0.0, page.w, (bottom_y - row_h).max(0.0));
        set_rect(tree, nav.ally_box, list);
        set_rect(tree, nav.allies, inside_border(list));
        Self::lay_rows(tree, nav.allies, |tree, aw| {
            let mut ay = 0.0;
            let row_w = (aw - CATEGORY_INDENT).max(0.0);
            let title_h =
                crate::game::screens::char_select::text_height(ALLY_TITLE_STYLE, &metrics.scale)
                    .max(line);
            let mut rows = nav.ally_rows.iter().zip(&nav.ally_capes);
            for (c, v) in nav.ally_heads.iter().zip(&self.view.alliance.categories) {
                let invite = nav.ally_invite.as_ref().filter(|_| v.invite.is_some());
                ay = Self::layout_category_head(
                    tree,
                    metrics,
                    res.as_deref_mut(),
                    c,
                    (invite, !v.collapsed),
                    [ay, aw],
                );
                let listed = if v.collapsed { 0 } else { v.rows.len() };
                for (&(f, _), &cape) in rows.by_ref().take(listed) {
                    let at = form_rect(
                        forms,
                        "GuildAllianceMember",
                        "Tabard",
                        [row_w, ALLY_H],
                        [ALLY_H * 0.5, ALLY_H],
                        root,
                    );
                    set_rect(tree, cape, at.unwrap_or_default());
                    set_rect(tree, f, Rect::new(CATEGORY_INDENT, ay, row_w, ALLY_H));
                    if let Some(c) = tree.control_mut::<Composite>(f) {
                        let ctls = [
                            ("TxtTitle", title_h),
                            ("TxtFaction", line),
                            ("TxtJoinDate", line),
                        ];
                        for (item, (ctl, h)) in c.items.iter_mut().zip(ctls) {
                            if let Some(r) = form_rect(
                                forms,
                                "GuildAllianceMember",
                                ctl,
                                [row_w, ALLY_H],
                                [0.0, h],
                                root,
                            ) {
                                item.rect = r;
                            }
                        }
                    }
                    ay += ALLY_H;
                }
            }
            ay
        });
    }

    /// An invite box's children (`[GuildInviteEdit]`).
    fn layout_invite_box(
        tree: &mut Tree,
        forms: &UiForms,
        b: &InviteBox,
        size: [Unit; 2],
        root: [Unit; 2],
    ) {
        // The invite button waits for a name.
        let typed = tree
            .control_mut::<EditBox>(b.edit)
            .is_some_and(|e| !e.typed_units().is_empty());
        tree.set_enabled(b.plus, typed);
        let edit_h = crate::game::widgets::edit_box::native_height(tree.scale());
        let plus = invite_button_size(tree.scale());
        for (id, ctl, native) in [
            (b.plus, "BtnInvite", plus),
            (b.edit, "EditInvite", [0.0, edit_h]),
            (b.gold, "Gold", [0.0, 0.0]),
        ] {
            if let Some(r) = form_rect(forms, "GuildInviteEdit", ctl, size, native, root) {
                set_rect(tree, id, r);
            }
        }
    }

    /// One invitation list's children: the form by its shown buttons,
    /// the rows `[GuildInvitation]` tall.
    fn layout_list(
        tree: &mut Tree,
        forms: &UiForms,
        l: &InviteList,
        root: [Unit; 2],
        line: Unit,
        button_h: Unit,
    ) {
        let Some(frame) = tree.rect(l.frame) else {
            return;
        };
        let size = [frame.w, frame.h];
        let form = match (l.view.accept.is_some(), l.view.decline) {
            (_, true) => "GuildInvitationList-AcceptDecline",
            (true, false) => "GuildInvitationList-Accept",
            (false, false) => "GuildInvitationList",
        };
        for (id, ctl, native) in [
            (l.header, "TxtHeader", [frame.w, line]),
            (l.boxed, "ListInvites", [frame.w, 0.0]),
            (l.accept, "BtnAccept", [0.0, button_h]),
            (l.decline, "BtnDecline", [0.0, button_h]),
        ] {
            if let Some(r) = form_rect(forms, form, ctl, size, native, root) {
                set_rect(tree, id, r);
            }
        }
        let header = crate::game::screens::char_select::text_height(HEADER_STYLE, tree.scale());
        fill(tree, l.header, [frame.w, header]);
        let boxed = tree.rect(l.boxed).unwrap_or_default();
        set_rect(tree, l.list, inside_border(boxed));
        Self::lay_rows(tree, l.list, |tree, rw| {
            let mut y = 0.0;
            for &(f, _) in &l.rows {
                set_rect(tree, f, Rect::new(0.0, y, rw, INVITATION_H));
                if let Some(c) = tree.control_mut::<Composite>(f) {
                    for (item, ctl) in c
                        .items
                        .iter_mut()
                        .zip(["TxtGuild", "TxtInviter", "TxtTime"])
                    {
                        if let Some(r) = form_rect(
                            forms,
                            "GuildInvitation",
                            ctl,
                            [rw, INVITATION_H],
                            [0.0, line],
                            root,
                        ) {
                            item.rect = r;
                        }
                    }
                }
                y += INVITATION_H;
            }
            y
        });
    }

    /// The confirm or error box: the message box's size and place
    /// ([`dlg_msg`]), centred on the screen.
    pub(super) fn layout_overlay(&self, tree: &mut Tree) {
        let Some((o, _)) = &self.overlay else {
            return;
        };
        let scale = *tree.scale();
        let line = crate::game::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = crate::game::widgets::button::native_height(&scale);
        let slots: Vec<u32> = o.buttons.iter().map(|(s, _)| *s).collect();
        let [w, h] = dlg_msg::size([dlg_msg::WRAP_W, line], slots.len(), button_h);
        let [bl, bt, br, bb] = client_border(0);
        let (ow, oh) = (w + bl + br, h + bt + bb);
        let screen = scale.screen;
        set_rect(
            tree,
            o.frame,
            Rect::new((screen[0] - ow) * 0.5, (screen[1] - oh) * 0.5, ow, oh),
        );
        let (body, buttons) = dlg_msg::place([w, h], &slots, button_h);
        set_rect(tree, o.body, body.translate([bl, bt]));
        for (slot, r) in buttons {
            if let Some(&(_, id)) = o.buttons.iter().find(|(s, _)| *s == slot) {
                set_rect(tree, id, r.translate([bl, bt]));
            }
        }
    }
}
