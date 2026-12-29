//! The guild window (`G`): a projection of
//! the guild context (`eden_link::guild`) as a [`GuildView`] the host builds,
//! its user actions out as [`GuildNotify`].
//!
//! [`GuildWindow`]: resizable, placed by `[GmView-Dialog] Guild`
//! ([`DEFAULT_RECT`], lock `tr`, [`MIN_SIZE`]).
//!
//! - In a guild: the guild's name, the status, the travel button and four pages
//!   ([`PAGES`]), form `[GuildNav]`; else the invitations page alone.
//! - The roster page (form `[GuildRoster]`): a bordered view of rank categories
//!   of member rows.
//! - The status page (form `[GuildStatus]`): the MOTD (`[GuildMotd]`) and the
//!   history (`[GuildHistory]`).
//! - The invitations page (`[GuildInviteIncoming-Guilded]` / `-Unguilded`):
//!   lists (`[GuildInvitationList*]`) of invitations (`[GuildInvitation]`).
//! - The alliance page: the allies (`[GuildAllianceMember]`), the buttons, the
//!   alliance invitations.
//! - The invite box (`[GuildInviteEdit]`): `+`, the edit, the cost.
//! - The confirm and the error box: message boxes (the confirm's slots 6 `0x19`
//!   / 4 `0x1a`; the error's slot 5 `0x17`).
//!
//! Frames are placed by form rows ([`parts::form_rect`], over the forms file or
//! Eden's own layout) or by margins cited at each constant.
//!
//! Eden's divergences, recorded: the row menu button's art is `Pending`
//! ([`parts::MenuArrow`]); the member tip and the history's short date are
//! `Pending`; the status line and the help texts are measured once their strings
//! land, until then one line; the alliance buttons sit above the alliance
//! invitations (the client stacks them from the page's bottom while the form
//! places the invitations there); the confirm and the error box are centred on
//! the screen.

use eden_client::ui_strings::StringKey;

mod build;
mod events;
mod layout;
pub mod parts;
mod view;

use build::{composite, inert, label, shape, show_motd};
pub use view::{
    AllianceView, AllyView, CategoryView, GuildNotify, GuildView, InvitationView, InviteBoxView,
    InviteListView, MemberRowView, MotdView, TravelView, Typed,
};

use parts::{CapePicture, Composite, Item};

use super::inventory::gold::GoldDisplay;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::Button;
use super::widgets::label::Label;
use super::widgets::window_frame::{Window, client_border, style};
use super::{Control, FrameId, FrameSpec, Nonclient, Rect, TextSource, Tree, Unit};

/// The bound action that toggles it (`G`).
pub const TOGGLE_ACTION: u16 = 0xba;
/// The window's title.
pub const TITLE: u32 = 0x540;
/// The window's child code.
pub const CHILD_CODE: u32 = 0x21;
/// The form key.
pub const FRAME_NAME: &str = "Guild";
/// Caption, close box, resizable; no pin here: the host adds it when the pin
/// option is on (`super::widgets::window_frame::show_pin`).
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// Forms file 96337 `[GmView-Dialog]` `Guild = 300, 60, 380, 500, tr, 380,
/// 450`, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(300.0, 60.0, 380.0, 500.0);
/// The same row's minimum.
pub const MIN_SIZE: [Unit; 2] = [380.0, 450.0];
/// Lock `tr` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP;
/// The key its place is saved under.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x3f);

/// The pages' tab labels, in page order: roster, status, invitations,
/// alliance.
pub const PAGES: [u32; 4] = [0x217, 0x218, 0x216, 0x215];
/// The roster page.
pub const PAGE_ROSTER: usize = 0;
/// The status page.
pub const PAGE_STATUS: usize = 1;
/// The invitations page.
pub const PAGE_INVITES: usize = 2;
/// The alliance page.
pub const PAGE_ALLIANCE: usize = 3;

/// Text style 8 (the MOTD's, the history's and the unguilded page's titles).
const HEADER_STYLE: u32 = 8;
/// Cream (`0xffffeab8`): the name of a joined member, an online status, the
/// unguilded title.
pub const CREAM: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// Grey (`0xffa0a0a0`): an offline member's name and status.
pub const GREY: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];

/// An ally's title style, and its other lines'.
const ALLY_TITLE_STYLE: u32 = 7;
/// The unguilded page's texts.
const CREATE_TITLE: u32 = 0x20e;
const CREATE_TEXT: u32 = 0x20f;

/// An invite box's frames.
#[derive(Debug)]
struct InviteBox {
    kind: u8,
    frame: FrameId,
    plus: FrameId,
    edit: FrameId,
    gold: FrameId,
}

/// One invitation list's frames.
#[derive(Debug)]
struct InviteList {
    view: InviteListView,
    frame: FrameId,
    header: FrameId,
    boxed: FrameId,
    list: FrameId,
    accept: FrameId,
    decline: FrameId,
    rows: Vec<(FrameId, u32)>,
    chosen: Option<u32>,
}

/// One category's frames (an alliance category's rows are the nav's
/// `ally_rows`).
#[derive(Debug)]
struct CategoryFrames {
    rank: u8,
    header: FrameId,
    help: Option<FrameId>,
    rows: Vec<(FrameId, FrameId, u32)>,
}

/// The nav and its pages.
#[derive(Debug)]
struct Nav {
    title: FrameId,
    status: FrameId,
    travel: FrameId,
    pages: FrameId,
    tabs: [FrameId; 4],
    bodies: [FrameId; 4],
    /// Each page item's client area, the parent of the page's frames
    /// ([`super::widgets::page_item::page_item_client`]).
    clients: [FrameId; 4],
    active: usize,
    /// The capes behind the roster and the alliance page.
    capes: [FrameId; 2],
    roster_box: FrameId,
    roster: FrameId,
    categories: Vec<CategoryFrames>,
    invite_boxes: Vec<InviteBox>,
    motd_box: FrameId,
    motd: [FrameId; 6],
    history_box: FrameId,
    history_title: FrameId,
    history: FrameId,
    history_rows: Vec<FrameId>,
    ally_box: FrameId,
    allies: FrameId,
    ally_heads: Vec<CategoryFrames>,
    ally_invite: Option<InviteBox>,
    ally_rows: Vec<(FrameId, u32)>,
    /// The rows' capes, by row.
    ally_capes: Vec<FrameId>,
    ally_chosen: Option<u32>,
    ally_buttons: Vec<(u32, FrameId)>,
    ally_invites: Option<InviteList>,
}

impl Nav {
    /// The roster's invite boxes, then the alliance page's.
    fn all_invite_boxes(&self) -> impl Iterator<Item = &InviteBox> {
        self.invite_boxes.iter().chain(&self.ally_invite)
    }

    /// The roster's rows: the row, its menu button, the member's key.
    fn member_rows(&self) -> impl Iterator<Item = &(FrameId, FrameId, u32)> {
        self.categories.iter().flat_map(|c| &c.rows)
    }
}

/// The confirm or the error box.
#[derive(Debug)]
struct Overlay {
    frame: FrameId,
    body: FrameId,
    buttons: Vec<(u32, FrameId)>,
}

/// The open window.
#[derive(Debug)]
pub struct GuildWindow {
    /// The window.
    pub window: FrameId,
    /// The window's body.
    body: FrameId,
    nav: Option<Nav>,
    /// The invitations page's frames (in the nav's page 2, or the body).
    unguilded: Option<[FrameId; 2]>,
    incoming: Vec<InviteList>,
    overlay: Option<(Overlay, bool)>,
    motd_editing: bool,
    view: GuildView,
    /// The least width set from the tab row (0: none yet).
    least_w: std::cell::Cell<Unit>,
}

/// A frame of `control` under `parent`, at the origin until laid out.
fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// The page item's art: file 134720, a 32 × 32 nine-slice (op 7): the raised
/// panel the client draws under a page (an "outset").
pub const PAGE_ART: u32 = super::widgets::page_item::PAGE_ITEM_ART;

impl GuildWindow {
    /// Opens it showing `view` on page `page`.
    #[allow(clippy::too_many_lines, reason = "one window build, page by page")]
    pub fn open(tree: &mut Tree, view: &GuildView, page: usize) -> Self {
        let screen = tree.scale().screen;
        let h = DEFAULT_RECT.h.min(screen[1]);
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, h],
        );
        rect.x = rect.x.max(0.0);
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
                super::window_styles::WindowKind::Dialog(0x21),
                MIN_SIZE,
            ),
            Some(CHILD_CODE),
            FRAME_NAME,
        );
        tree.anchor_window(window, PREF_WINDOW, ANCHOR);
        let body = child(tree, window, Box::new(Composite::default()));
        tree.set_identity(body, Some(0), None);
        let mut out = Self {
            window,
            body,
            nav: None,
            unguilded: None,
            incoming: Vec::new(),
            overlay: None,
            motd_editing: false,
            view: GuildView::default(),
            least_w: std::cell::Cell::new(0.0),
        };
        if view.guilded {
            out.nav = Some(Self::build_nav(tree, body, page));
        } else {
            let title = inert(
                tree,
                body,
                label(StringKey::Id(CREATE_TITLE), HEADER_STYLE, Some(CREAM), 0),
            );
            let text = inert(
                tree,
                body,
                composite(vec![Item::new(StringKey::Id(CREATE_TEXT)).flags(0)]),
            );
            out.unguilded = Some([title, text]);
        }
        out.update(tree, view);
        out.layout(tree, None, None);
        tree.raise_top_level(window);
        out
    }

    /// The page shown.
    #[must_use]
    pub fn page(&self) -> usize {
        self.nav.as_ref().map_or(PAGE_INVITES, |n| n.active)
    }

    /// Whether it shows the in-a-guild layout.
    #[must_use]
    pub const fn guilded(&self) -> bool {
        self.nav.is_some()
    }

    /// Re-projects `view` (the host rebuilds the window when `guilded`
    /// flips).
    #[allow(clippy::too_many_lines, reason = "one projection, page by page")]
    pub fn update(&mut self, tree: &mut Tree, view: &GuildView) {
        if *view == self.view {
            return;
        }
        let old = std::mem::replace(&mut self.view, view.clone());
        let mut relayout = false;
        if let Some(nav) = self.nav.as_mut() {
            if let Some(key) = view.title
                && let Some(l) = tree.control_mut::<Label>(nav.title)
            {
                l.set_key(key);
            }
            tree.set_visible(nav.title, view.title.is_some());
            if let Some(key) = view.status
                && let Some(c) = tree.control_mut::<Composite>(nav.status)
            {
                c.retext(vec![Item::new(key).flags(0)]);
            }
            tree.set_visible(nav.status, view.status.is_some());
            tree.set_visible(nav.travel, view.travel.is_some());
            if let Some(t) = view.travel {
                if let Some(b) = tree.control_mut::<Button>(nav.travel) {
                    b.set_label_id(t.text);
                }
                tree.set_enabled(nav.travel, t.enabled);
            }
            for (f, key) in nav.capes.into_iter().zip([view.cape, view.alliance.cape]) {
                if let Some(c) = tree.control_mut::<CapePicture>(f) {
                    c.key = key;
                }
            }
            if old.categories != view.categories {
                if shape(&old.categories) == shape(&view.categories) {
                    // Only texts changed (a status ticking): rows keep their
                    // frames, so an open menu stays on its row.
                    Self::retext_roster(tree, nav, &view.categories);
                } else {
                    Self::build_roster(tree, nav, &view.categories);
                    relayout = true;
                }
            }
            // The MOTD (an edit in progress keeps its text).
            if old.motd != view.motd && !self.motd_editing {
                let [_, author, edit, edit_btn, _, _] = nav.motd;
                show_motd(tree, edit, &view.motd.text, false);
                if let Some(c) = tree.control_mut::<Composite>(author) {
                    // The author line is right-aligned. Re-texted, so it keeps
                    // its laid-out rect.
                    c.retext(
                        view.motd
                            .author
                            .map(|k| Item::new(k).flags(LayoutFlags::RIGHT))
                            .into_iter()
                            .collect(),
                    );
                }
                let [_, _, _, _, cancel, submit] = nav.motd;
                for b in [edit_btn, cancel, submit] {
                    tree.set_visible(b, view.motd.can_edit);
                }
            }
            if old.history != view.history || old.history_dates != view.history_dates {
                for f in nav.history_rows.drain(..) {
                    tree.remove(f);
                }
                for (i, &key) in view.history.iter().enumerate() {
                    // The date and the event as two items, the date first (one
                    // line).
                    let date = view.history_dates.get(i).copied().flatten();
                    let items = date
                        .map(|d| Item::new(d).flags(LayoutFlags::NO_WRAP))
                        .into_iter()
                        .chain(std::iter::once(Item::new(key).flags(0)))
                        .collect();
                    nav.history_rows
                        .push(inert(tree, nav.history, composite(items)));
                }
                relayout = true;
            }
            if old.alliance != view.alliance {
                Self::build_alliance(tree, nav, &view.alliance);
                relayout = true;
            }
            for b in nav.all_invite_boxes() {
                if let Some(cost) = tree.control_mut::<GoldDisplay>(b.gold) {
                    cost.set_purse(view.gold);
                }
            }
        }
        if old.incoming != view.incoming {
            let parent = self
                .nav
                .as_ref()
                .and_then(|n| n.clients.get(PAGE_INVITES).copied())
                .unwrap_or(self.body);
            Self::build_lists(tree, parent, &mut self.incoming, &view.incoming);
            relayout = true;
        }
        if relayout {
            self.layout(tree, None, None);
        }
    }

    /// The toggle's key name after the caption (" `G`").
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<super::widgets::window_frame::Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Closes it (and its box).
    pub fn close(mut self, tree: &mut Tree) {
        self.close_box(tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
