//! The formation's sizes: the window's height, the rows and every rect in it.

use super::view::PartyView;
use super::{MANAGE_MIN, Section, WINDOW_STYLE, bar, commander, hard_mode, invite, ready};
use crate::game::skills_window::parts::{
    BOX_BORDER, HEADER_H, WIDE_GAP_HEIGHT, WIDE_GAP_REACH, header_h,
};
use crate::game::widgets::scroll_bar;
use crate::game::widgets::window_frame::client_border;
use crate::game::{Rect, Tree, Unit};

/// A party button's native size at the default scale ([`button_size`]):
/// the check skin (`ButtonSkin::Check`) and a 100 width floor, so
/// `(max(label, 100) + 14) × (line + 11)`: the floor is the text's, the check skin's border
/// goes round it. Assumed: every label is under 100 wide.
pub const BUTTON_SIZE: [Unit; 2] = [
    100.0 + crate::game::widgets::button::CHECK_BORDER_SUM[0],
    23.0,
];

/// [`BUTTON_SIZE`] at `scale`: the floor across, a line plus the check
/// skin's border down.
pub fn button_size(scale: &crate::game::UiScale) -> [Unit; 2] {
    [
        BUTTON_SIZE[0],
        crate::game::widgets::button::check_native_height(scale),
    ]
}

/// The frame's default text height at `scale`: half of it is trimmed above the hard mode row
/// and round the join panel.
pub fn line_height(scale: &crate::game::UiScale) -> Unit {
    crate::game::screens::char_select::text_height(u32::MAX, scale)
}

/// [`line_height`] at the default scale, for [`layout`]: the default
/// style's face cell (`char_select::text_height`, 12 at `Normal`).
pub const DEFAULT_LINE: Unit = 12.0;
/// The join panel's gap: the rule from one window edge to the other
/// (`WideGap`).
pub const GAP_HEIGHT: Unit = WIDE_GAP_HEIGHT;

/// The invite button's side. The invite row is the taller of it and the edit.
pub const INVITE_BUTTON: Unit = 22.0;
/// The hero picker's height: Eden's drop-list height
/// ([`DROP_LIST_H`](crate::game::screens::char_select::DROP_LIST_H)). The client's
/// picker is about a bar high; at 22 Eden's drop-list art leaves its text 2 units.
pub const PICKER_HEIGHT: Unit = crate::game::screens::char_select::DROP_LIST_H;
/// The picker's left inset.
pub const PICKER_INSET: Unit = 20.0;
/// The left trim of a hero row without the commander button; the button
/// ([`commander::SIDE`]) takes the same room on the local player's rows.
pub const HERO_INSET: Unit = 20.0;
/// The gap before a hero's bar.
pub const HERO_GAP: Unit = 2.0;
/// The gap above the invite row.
pub const INVITE_GAP: Unit = 2.0;

/// The shape a layout is computed for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent shown flags, not a mode
pub struct Shape {
    /// Kick shown.
    pub kick: bool,
    /// Leave shown.
    pub leave: bool,
    /// The mission button shown.
    pub mission: bool,
    /// The hard mode row shown.
    pub hard_mode: bool,
    /// Each row.
    pub rows: Vec<RowShape>,
    /// The henchman bars after the rows.
    pub henchmen: usize,
    /// The team agents' bars by [`Section`], after the henchmen.
    pub sections: [usize; 2],
    /// A section collapsed by its header (its list hidden).
    pub closed: [bool; 2],
    /// Each pets-section row has its pet button ([`PartyView::pet_numbers`]).
    pub pet_buttons: Vec<bool>,
    /// The sent invitations after the sections (roster list 5).
    pub sent: usize,
    /// The minion frame under the lists while shown ([`minions_shown`]): its
    /// minions and spirits.
    pub minions: Option<[usize; 2]>,
    /// A minion list collapsed by its header.
    pub minions_closed: [bool; 2],
    /// The received invitations: the join panel, shown while any.
    pub received: usize,
    /// The join panel's Accept / Decline shown (to the leader).
    pub answer: bool,
    /// Not [`PartyView::can_form`]: no Search.
    pub no_formation: bool,
    /// Not [`PartyView::shows_invite`]: no invite row, and the roster has
    /// its room.
    pub no_invite: bool,
}

/// What a row holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowShape {
    /// Its heroes.
    pub heroes: usize,
    /// The hero picker.
    pub picker: bool,
    /// The ready button ([`PartyView::has_ready_button`]).
    pub ready: bool,
    /// The local player's row: its heroes get the commander button
    /// (the player's own heroes).
    pub own: bool,
}

impl Shape {
    pub(super) fn of(view: &PartyView) -> Self {
        Self {
            kick: view.shows_kick(),
            leave: view.shows_leave(),
            mission: view.shows_mission(),
            hard_mode: view.formation() && view.hard_mode.is_some(),
            rows: view
                .players
                .iter()
                .map(|p| RowShape {
                    heroes: p.heroes.len(),
                    picker: p.me && view.can_add_heroes,
                    ready: view.has_ready_button(p),
                    own: p.me,
                })
                .collect(),
            henchmen: view.henchmen.len(),
            sections: view.sections.each_ref().map(Vec::len),
            closed: [false; 2],
            pet_buttons: (0..view.sections[0].len())
                .map(|i| view.pet_numbers.get(i).copied().flatten().is_some())
                .collect(),
            sent: view.invites.sent.len(),
            minions: None,
            minions_closed: [false; 2],
            received: view.invites.received.len(),
            answer: !view.invites.received.is_empty() && view.is_leader(),
            no_formation: !view.formation(),
            no_invite: !view.shows_invite(),
        }
    }
}

/// One row's rects, relative to the row's own top-left.
#[derive(Clone, Debug, PartialEq)]
pub struct RowLayout {
    /// The ready button, if the row has one.
    pub ready: Option<Rect>,
    /// The player's bar.
    pub bar: Rect,
    /// The heroes' bars.
    pub heroes: Vec<Rect>,
    /// The heroes' commander buttons (the local player's row only).
    pub commanders: Vec<Rect>,
    /// The hero picker.
    pub picker: Option<Rect>,
    /// The row's height.
    pub height: Unit,
}

/// Every rect, top-down; the window's children relative to the window, the
/// rows relative to the view's content.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Kick, Leave, Search.
    pub buttons: [Option<Rect>; 3],
    /// The mission button (between Leave and Search).
    pub mission: Option<Rect>,
    /// The hard mode row at the top: [`hard_mode::row_rects`] splits it.
    pub hard_mode: Option<Rect>,
    /// The join panel's gap, above the panel, with its rule's reach.
    pub gap: Option<Rect>,
    /// The join panel: its border round the received invitations.
    pub join: Option<Rect>,
    /// The invite button and edit.
    pub invite: [Rect; 2],
    /// The roster view.
    pub view: Rect,
    /// The rows, stacked from the content's top.
    pub rows: Vec<(Unit, RowLayout)>,
    /// The henchman bars, stacked under the rows (content-relative).
    pub henchmen: Vec<Rect>,
    /// The pet and ally sections under the henchmen (content-relative).
    pub sections: [SectionLayout; 2],
    /// The sent invitations, under the sections (content-relative).
    pub sent: Vec<Rect>,
    /// The minion frame's lists under them, while shown (content-relative):
    /// each list's header and its bars.
    pub minions: Option<[SectionLayout; 2]>,
    /// The join panel's received invitations, at the client's bottom.
    pub received: Vec<Rect>,
    /// The join panel's Accept and Decline, under them.
    pub answer: [Option<Rect>; 2],
}

/// One roster section's rects (`allies`): its header while it has a row,
/// then its bars while open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionLayout {
    /// The group header (`HEADER_H` tall, the row width).
    pub header: Option<Rect>,
    /// The bars under it (none while collapsed).
    pub bars: Vec<Rect>,
    /// Each bar's pet button: at the row's left at its native size, the bar
    /// filling the rest.
    pub buttons: Vec<Option<Rect>>,
}

/// The roster shows minions only on the mobile interface: the minion frame is
/// made only in an explorable area for its own party (the party window's roster
/// always is).
#[must_use]
pub const fn minions_shown(mobile: bool, explorable: bool) -> bool {
    mobile && explorable
}

/// The gap above the minion frame.
pub const MINIONS_GAP: Unit = 2.0;

/// The minion frame's height with its gap, when shown: its lists as the
/// minion list window stacks them.
fn minions_height(shape: &Shape, header: Unit) -> Unit {
    shape.minions.map_or(0.0, |rows| {
        MINIONS_GAP
            + crate::game::party_minions::layout(rows, shape.minions_closed, 0.0, header).height
    })
}

/// [`SectionLayout`]'s height for `bars` rows, `closed` or not.
fn section_height(bars: usize, closed: bool, header: Unit) -> Unit {
    if bars == 0 {
        0.0
    } else if closed {
        header
    } else {
        header + count(bars) * bar::BAR_HEIGHT
    }
}

/// One row at width `w`: the ready button, if any, takes the left column;
/// the rest stacks top-down. A hero's row is the bar's height: the commander
/// button (centred down) or [`HERO_INSET`], then [`HERO_GAP`], then the bar.
pub fn row_layout(w: Unit, shape: RowShape) -> RowLayout {
    let RowShape {
        heroes,
        picker,
        ready,
        own,
    } = shape;
    let size = if ready { ready::READY_SIZE } else { 0.0 };
    let ready = ready.then(|| Rect::new(0.0, 0.0, size, size));
    let x = size;
    let inner = (w - x).max(0.0);
    let bar = Rect::new(x, 0.0, inner, bar::BAR_HEIGHT);
    let mut y = bar::BAR_HEIGHT;
    let hero_x = x + HERO_INSET + HERO_GAP;
    let hero_w = (x + inner - hero_x).max(0.0);
    let mut commanders = Vec::new();
    let heroes = (0..heroes)
        .map(|_| {
            if own {
                let button = commander::SIDE;
                let top = y + (bar::BAR_HEIGHT - button) * 0.5;
                commanders.push(Rect::new(x, top, button, button));
            }
            let r = Rect::new(hero_x, y, hero_w, bar::BAR_HEIGHT);
            y += bar::BAR_HEIGHT;
            r
        })
        .collect();
    let picker = picker.then(|| {
        let r = Rect::new(
            x + PICKER_INSET,
            y,
            (inner - PICKER_INSET).max(0.0),
            PICKER_HEIGHT,
        );
        y += PICKER_HEIGHT;
        r
    });
    RowLayout {
        ready,
        bar,
        heroes,
        commanders,
        picker,
        height: y.max(size),
    }
}

/// The formation's layout in the window's client rect `client` at the
/// default scale ([`RowHeights::DEFAULT`]).
pub fn layout(client: Rect, shape: &Shape) -> Layout {
    layout_with(client, shape, RowHeights::DEFAULT)
}

/// The stacked rows' sizes [`layout_with`] takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowHeights {
    /// A party button ([`button_size`]), the mission button among them.
    pub button: [Unit; 2],
    /// The formation's default text height ([`line_height`]).
    pub line: Unit,
    /// The invite edit's native height ([`crate::game::widgets::edit_box::native_height`]).
    pub edit: Unit,
    /// A list's group header ([`HEADER_H`], or the mobile interface's
    /// taller one: [`RowHeights::on`]).
    pub header: Unit,
}

impl RowHeights {
    /// At the default scale: [`BUTTON_SIZE`], a line of [`DEFAULT_LINE`]
    /// with each skin's border.
    pub const DEFAULT: Self = Self {
        button: BUTTON_SIZE,
        line: DEFAULT_LINE,
        edit: DEFAULT_LINE
            + crate::game::widgets::edit_box::BORDER[1]
            + crate::game::widgets::edit_box::BORDER[3],
        header: HEADER_H,
    };

    /// [`Self::at`] the tree's scale, the group headers as tall as the
    /// tree's ([`header_h`]: taller on the mobile interface).
    pub fn on(tree: &Tree) -> Self {
        Self {
            header: header_h(tree),
            ..Self::at(tree.scale())
        }
    }

    /// At the tree's `scale`.
    pub fn at(scale: &crate::game::UiScale) -> Self {
        Self {
            button: button_size(scale),
            line: line_height(scale),
            edit: crate::game::widgets::edit_box::native_height(scale),
            header: HEADER_H,
        }
    }

    /// The invite row: the taller of the button and the edit.
    pub fn invite(&self) -> Unit {
        INVITE_BUTTON.max(self.edit)
    }
}

/// The join panel's height: Decline and Accept (party buttons, the check skin)
/// while shown and the received invitations, inside the border
/// ([`BOX_BORDER`]).
fn join_panel_height(shape: &Shape, button: Unit) -> Unit {
    let answer = if shape.answer { 2.0 * button } else { 0.0 };
    let [_, top, _, bottom] = BOX_BORDER;
    top + count(shape.received) * invite::ENTRY_HEIGHT + answer + bottom
}

/// The roster's content height (its lists stacked with no gap, a list's header
/// first): the player rows, the henchmen, the pets, the allies, the sent
/// invitations.
pub(super) fn roster_height(shape: &Shape, header: Unit) -> Unit {
    shape
        .rows
        .iter()
        .map(|&row| row_layout(0.0, row).height)
        .sum::<Unit>()
        + count(shape.henchmen) * bar::BAR_HEIGHT
        + Section::ALL
            .iter()
            .map(|s| section_height(*s.of(&shape.sections), *s.of(&shape.closed), header))
            .sum::<Unit>()
        + count(shape.sent) * invite::ENTRY_HEIGHT
        + minions_height(shape, header)
}

/// The formation's native heights (desktop): `[formation, manage]`, the
/// formation's native height and its manage frame's. In order: the mission, a
/// half line and its height; the manage frame (the roster view, 2, the invite
/// row); Search, Kick, Leave; the hard mode row with its half line; the join
/// panel with its gap and two half lines. The view is unbounded in a zero query
/// height, so the roster counts in full.
pub fn native_heights(shape: &Shape, rows: RowHeights) -> [Unit; 2] {
    let half = rows.line * 0.5;
    let bh = rows.button[1];
    // The manage frame's height counts the invite row twice, as the client's does;
    // the row is at the bottom and the roster view fills, so the second height is
    // room under the last member.
    let invite = if shape.no_invite {
        0.0
    } else {
        INVITE_GAP + rows.invite() * 2.0
    };
    let manage = roster_height(shape, rows.header) + invite;
    // Search is built here with the formation (none where parties cannot form).
    let mut h = manage + if shape.no_formation { 0.0 } else { bh };
    if shape.mission {
        h += half + bh;
    }
    for shown in [shape.kick, shape.leave] {
        if shown {
            h += bh;
        }
    }
    if shape.hard_mode {
        h += half + hard_mode::BUTTON_SIDE.max(rows.line);
    }
    if shape.received > 0 {
        h += rows.line + GAP_HEIGHT + join_panel_height(shape, bh);
    }
    [h, manage]
}

/// The window's height for `shape`, `border` the client border's top and
/// bottom: `max(minimum height, native)`, the minimum the formation's native
/// height less the manage frame's plus [`MANAGE_MIN`] (no border in it, as the
/// client computes it).
pub fn window_height(shape: &Shape, rows: RowHeights, border: Unit) -> Unit {
    let [formation, manage] = native_heights(shape, rows);
    (formation - manage + MANAGE_MIN).max(formation + border)
}

/// The rows' width in the roster `view`. The view's bar exists only while
/// the content overflows it by more than `HIDE_SLACK`
/// (`ScrollView::content_rect`): the rows take the whole width otherwise. Their
/// heights do not depend on the width.
fn row_width(view: Rect, shape: &Shape, header: Unit) -> Unit {
    roster_row_width(view, roster_height(shape, header))
}

/// [`row_width`] for a roster `content` tall: the roster view's rule, which
/// the observer's roster (`party::observe`) shares.
pub(in crate::game) fn roster_row_width(view: Rect, content: Unit) -> Unit {
    if content > view.h + scroll_bar::HIDE_SLACK {
        (view.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0)
    } else {
        view.w
    }
}

/// The invite row at `y` across `manage`: the button at the left and bottom,
/// then the edit across the rest of the width, along the bottom at its native
/// height.
pub(in crate::game) fn invite_rects(manage: Rect, y: Unit, rows: RowHeights) -> [Rect; 2] {
    let bottom = y + rows.invite();
    let button = Rect::new(
        manage.x,
        bottom - INVITE_BUTTON,
        INVITE_BUTTON,
        INVITE_BUTTON,
    );
    let edit = Rect::new(
        manage.x + INVITE_BUTTON,
        bottom - rows.edit,
        (manage.w - INVITE_BUTTON).max(0.0),
        rows.edit,
    );
    [button, edit]
}

/// [`layout`] with the rows `rows` at the tree's scale.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the window's rects, top to bottom"
)]
pub fn layout_with(client: Rect, shape: &Shape, rows: RowHeights) -> Layout {
    let [bw, bh] = rows.button;
    let half_line = rows.line * 0.5;
    let mut top = client.y;
    let mut bottom = client.y + client.h;
    // The hard mode row first: half a line down, then at the top at its native
    // height, the buttons' or the label's.
    let hard_mode = shape.hard_mode.then(|| {
        top += half_line;
        let h = hard_mode::BUTTON_SIDE.max(rows.line);
        let r = Rect::new(client.x, top, client.w, h);
        top += h;
        r
    });
    // The join panel, while shown: half a line up, the panel at the bottom,
    // another half line, then the gap across.
    let mut received = Vec::new();
    let mut answer = [None, None];
    let mut gap = None;
    let mut join = None;
    if shape.received > 0 {
        bottom -= half_line;
        let height = join_panel_height(shape, bh);
        bottom -= height;
        join = Some(Rect::new(client.x, bottom, client.w, height));
        let [left, top, right, _] = BOX_BORDER;
        let mut y = bottom + top;
        let (x, w) = (client.x + left, (client.w - left - right).max(0.0));
        for _ in 0..shape.received {
            received.push(Rect::new(x, y, w, invite::ENTRY_HEIGHT));
            y += invite::ENTRY_HEIGHT;
        }
        // Accept over Decline (Decline placed first, from the bottom), 100
        // wide, centred.
        let answer_w = invite::BUTTON_WIDTH.min(w);
        let answer_x = x + (w - answer_w) * 0.5;
        if shape.answer {
            for slot in &mut answer {
                *slot = Some(Rect::new(answer_x, y, answer_w, bh));
                y += bh;
            }
        }
        bottom -= half_line + GAP_HEIGHT;
        let [left, right] = WIDE_GAP_REACH;
        gap = Some(Rect::new(
            client.x - left,
            bottom,
            client.w + left + right,
            GAP_HEIGHT,
        ));
    }
    // In a list narrower than a button (the mobile interface's at the largest
    // size) the buttons have the list's width; the client's reach out of it.
    let bw = bw.min(client.w);
    let centre_x = client.x + (client.w - bw) * 0.5;
    // Bottom-up: Search, the mission button, Leave, Kick.
    let mut stack = |shown: bool, h: Unit| {
        shown.then(|| {
            bottom -= h;
            Rect::new(centre_x, bottom, bw, h)
        })
    };
    let search = stack(!shape.no_formation, bh);
    let mission = stack(shape.mission, bh);
    let leave = stack(shape.leave, bh);
    let kick = stack(shape.kick, bh);
    let manage = Rect::new(client.x, top, client.w, (bottom - top).max(0.0));
    let (invite_y, invite_gap) = if shape.no_invite {
        (manage.y + manage.h, 0.0)
    } else {
        (manage.y + (manage.h - rows.invite()).max(0.0), INVITE_GAP)
    };
    let [invite_button, invite_edit] = if shape.no_invite {
        [Rect::default(); 2]
    } else {
        invite_rects(manage, invite_y, rows)
    };
    let view = Rect::new(
        manage.x,
        manage.y,
        manage.w,
        (invite_y - invite_gap - manage.y).max(0.0),
    );
    let group_h = rows.header;
    let row_w = row_width(view, shape, group_h);
    let mut y = 0.0;
    let rows = shape
        .rows
        .iter()
        .map(|&row| {
            let row = row_layout(row_w, row);
            let top = y;
            y += row.height;
            (top, row)
        })
        .collect();
    // Assumed: a henchman bar spans the row width.
    let henchmen = (0..shape.henchmen)
        .map(|_| {
            let r = Rect::new(0.0, y, row_w, bar::BAR_HEIGHT);
            y += bar::BAR_HEIGHT;
            r
        })
        .collect();
    // Lists 3 and 4: the header, then the list while shown.
    let sections = Section::ALL.map(|s| {
        let n = *s.of(&shape.sections);
        if n == 0 {
            return SectionLayout::default();
        }
        let header = Rect::new(0.0, y, row_w, group_h);
        y += group_h;
        let (bars, buttons) = if *s.of(&shape.closed) {
            (Vec::new(), Vec::new())
        } else {
            (0..n)
                .map(|i| {
                    let button = s == Section::Pets && shape.pet_buttons.get(i) == Some(&true);
                    let side = if button {
                        commander::SIDE.min(row_w)
                    } else {
                        0.0
                    };
                    let r = Rect::new(side, y, row_w - side, bar::BAR_HEIGHT);
                    let b = button.then(|| Rect::new(0.0, y, side, side));
                    y += bar::BAR_HEIGHT;
                    (r, b)
                })
                .unzip()
        };
        SectionLayout {
            header: Some(header),
            bars,
            buttons,
        }
    });
    let sent = (0..shape.sent)
        .map(|_| {
            let r = Rect::new(0.0, y, row_w, invite::ENTRY_HEIGHT);
            y += invite::ENTRY_HEIGHT;
            r
        })
        .collect();
    // The minion lists at the bottom, 2 under the lists above.
    let minions = shape.minions.map(|rows| {
        let top = y + MINIONS_GAP;
        let l = crate::game::party_minions::layout(rows, shape.minions_closed, row_w, group_h);
        let shift = |r: Rect| Rect::new(r.x, r.y + top, r.w, r.h);
        l.sections.map(|(header, bars)| SectionLayout {
            header: header.map(shift),
            bars: bars.into_iter().map(shift).collect(),
            buttons: Vec::new(),
        })
    });
    Layout {
        buttons: [kick, leave, search],
        mission,
        hard_mode,
        gap,
        invite: [invite_button, invite_edit],
        view,
        rows,
        henchmen,
        sections,
        sent,
        minions,
        join,
        received,
        answer,
    }
}

/// The window's client border, top plus bottom ([`client_border`] of
/// [`WINDOW_STYLE`]): what the rect's native size adds to the formation's.
pub(super) fn border_height() -> Unit {
    let [_, top, _, bottom] = client_border(WINDOW_STYLE);
    top + bottom
}

/// `n` as a frame-unit count.
fn count(n: usize) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}
