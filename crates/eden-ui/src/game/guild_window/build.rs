//! The window's frames: the nav and its pages, the roster, the invitation
//! lists and the alliance page, built and re-texted from a [`GuildView`].

use super::parts::{CapePicture, Composite, Item, MenuArrow};
use super::{
    ALLY_TITLE_STYLE, AllianceView, CREAM, CategoryFrames, CategoryView, GREY, GuildWindow,
    HEADER_STYLE, InviteBox, InviteBoxView, InviteList, InviteListView, MemberRowView, Nav,
    PAGE_ALLIANCE, PAGES, TITLE, child,
};
use crate::game::inventory::gold::GoldDisplay;
use crate::game::skills_window::parts::{BorderBox, GroupHeader};
use crate::game::text::{LabelText, LayoutFlags, effect};
use crate::game::ui_art::RichText;
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::edit_box::{EditBox, EditStyle};
use crate::game::widgets::label::Label;
use crate::game::widgets::page_item::page_tab_layer;
use crate::game::widgets::tab::Tab;
use crate::game::{Control, FrameId, Rect, TextSource, Tree};
use eden_client::ui_strings::StringKey;
/// An invite box's edit style: letters and single spaces, each word's first
/// letter a capital.
const INVITE_EDIT_STYLE: u32 = 0x92_e000;
/// An invited member's and an ally's name: the text's own colour.
const WHITE: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// See [`ALLY_TITLE_STYLE`].
const ALLY_TEXT_STYLE: u32 = 2;
/// Each code's label: `0x1fb` kick (3), `0x235` leave (4), `0x200` the hall
/// (5), `0x1fd` rescind (6), `0x1fc` travel (7).
const ALLY_BUTTON_TEXT: [(u32, u32); 5] =
    [(3, 0x1fb), (4, 0x235), (5, 0x200), (6, 0x1fd), (7, 0x1fc)];
/// The MOTD frame's texts: title, edit, cancel, submit.
const MOTD_TITLE: u32 = 0x244;
const MOTD_EDIT: u32 = 0x12;
const MOTD_CANCEL: u32 = 0x18;
const MOTD_SUBMIT: u32 = 0x17;
/// The MOTD's length.
const MOTD_MAX: u32 = 0x100;
/// The history's title.
const HISTORY_TITLE: u32 = 0x241;
/// The invitation list's buttons: decline.
const DECLINE_TEXT: u32 = 0x211;

/// A text label: one line, `style`, `colour`.
pub(super) fn label(
    key: StringKey,
    style: u32,
    colour: Option<[u8; 4]>,
    flags: u32,
) -> Box<dyn Control> {
    let mut l = Label::new(
        LabelText::Client(crate::game::strings::TextSlot::new(key)),
        TextSource::Runtime,
        style,
        0,
        LayoutFlags(flags),
    );
    if let Some(c) = colour {
        l = l.with_colour(c);
    }
    Box::new(l)
}

/// A roster row's texts: the name (cream, grey offline, the plain text colour
/// for an invited member; shadowed) and the status.
fn row_items(r: &MemberRowView) -> Vec<Item> {
    let colour = if r.invited {
        WHITE
    } else if r.online {
        CREAM
    } else {
        GREY
    };
    let mut items = vec![Item::new(r.name).colour(colour).effects(effect::SHADOW)];
    if let Some(s) = r.status {
        items.push(
            Item::new(s)
                .colour(if r.online { CREAM } else { GREY })
                .effects(effect::SHADOW),
        );
    }
    items
}

/// One category's frame-deciding facts: rank, collapse, help, invite box,
/// row keys (with whether each has a status).
type CategoryShape = (
    u8,
    bool,
    Option<u32>,
    Option<InviteBoxView>,
    Vec<(u32, bool)>,
);

/// What decides the roster's frames.
pub(super) fn shape(categories: &[CategoryView]) -> Vec<CategoryShape> {
    categories
        .iter()
        .map(|c| {
            (
                c.rank,
                c.collapsed,
                c.help,
                c.invite,
                c.rows.iter().map(|r| (r.key, r.status.is_some())).collect(),
            )
        })
        .collect()
}

/// The MOTD edit is multi-line: the text wraps from the top, the scroll bar is
/// hidden, `\n` is refused (Eden's box stores no newline), IME is on.
const MOTD_EDIT_MULTI_LINE: bool = true;

/// The MOTD into the edit: the text, then read-only unless `editing`.
pub(super) fn show_motd(tree: &mut Tree, edit: FrameId, units: &[u16], editing: bool) {
    if let Some(e) = tree.control_mut::<EditBox>(edit) {
        set_read_only_text(e, units);
        e.set_read_only(!editing);
    }
}

/// Writes the text, then makes the edit read-only: the MOTD goes in whatever
/// the mode, and Eden's box refuses writes while read-only, so it opens for
/// the write.
fn set_read_only_text(e: &mut EditBox, units: &[u16]) {
    e.set_read_only(false);
    if units.is_empty() {
        e.clear();
    } else {
        let _ = e.set_text(units);
    }
    e.set_read_only(true);
}

/// A standard button labelled `id`.
pub(super) fn button(id: u32) -> Box<dyn Control> {
    Box::new(Button::new(
        LabelText::client(id),
        TextSource::Authored(id),
        ButtonSkin::Standard,
    ))
}

/// A frame of `control` under `parent` that takes no pointer.
pub(super) fn inert(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    let f = child(tree, parent, control);
    tree.set_mouse_enabled(f, false);
    f
}

/// A frame of texts alone.
pub(super) fn composite(items: Vec<Item>) -> Box<dyn Control> {
    Box::new(Composite {
        items,
        ..Composite::default()
    })
}

/// A row that is chosen by a press and reports a double click.
fn row_box(items: Vec<Item>) -> Box<dyn Control> {
    Box::new(Composite {
        items,
        selected: false,
        clickable: true,
        doubles: true,
    })
}

/// A category's header text: its own, else the generic one.
fn header_key(header: Option<StringKey>) -> StringKey {
    header.unwrap_or_else(|| StringKey::Id(eden_client::guild_window::generic_text()))
}

impl CategoryFrames {
    /// Takes its frames out of the tree.
    fn remove(self, tree: &mut Tree) {
        tree.remove(self.header);
        if let Some(h) = self.help {
            tree.remove(h);
        }
        for (row, _, _) in self.rows {
            tree.remove(row);
        }
    }
}

impl GuildWindow {
    /// The nav, its tabs and the pages' fixed frames.
    #[allow(clippy::too_many_lines, reason = "the nav's frames, page by page")]
    pub(super) fn build_nav(tree: &mut Tree, body: FrameId, page: usize) -> Nav {
        // The title draws the name centred in the larger header face (Assumed:
        // style 8 and cream).
        let title = inert(
            tree,
            body,
            label(
                StringKey::Id(TITLE),
                HEADER_STYLE,
                Some(CREAM),
                LayoutFlags::H_CENTRE,
            ),
        );
        let status = inert(
            tree,
            body,
            composite(vec![Item::new(StringKey::Id(TITLE)).flags(0)]),
        );
        tree.set_identity(title, Some(0), Some("TxtGuild"));
        tree.set_identity(status, Some(1), Some("TxtStatus"));
        let travel = child(tree, body, button(0x1ff));
        tree.set_identity(travel, Some(2), Some("BtnTravel"));
        tree.set_layer(travel, 1);
        let pages = child(tree, body, Box::new(Composite::default()));
        tree.set_identity(pages, Some(3), Some("Pages"));
        let active = page.min(PAGES.len().saturating_sub(1));
        let tabs = PAGES.map(|id| {
            child(
                tree,
                pages,
                Box::new(Tab::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    false,
                )),
            )
        });
        if let Some(t) = tabs.get(active).and_then(|&t| tree.control_mut::<Tab>(t)) {
            t.set_checked(true);
        }
        // Hidden until a layout has measured every label (`layout`), so
        // no frame draws the strip at the fallback widths.
        for &t in &tabs {
            tree.set_visible(t, false);
        }
        // The tabs under the page panel, the active one over it.
        for (i, &t) in tabs.iter().enumerate() {
            tree.set_layer(t, page_tab_layer(i == active));
        }
        // Each page has its outset panel art under its own boxes.
        let bodies = PAGES.map(|_| {
            child(
                tree,
                pages,
                Box::new(crate::game::widgets::page_item::PageItem),
            )
        });
        for (i, &b) in bodies.iter().enumerate() {
            tree.set_visible(b, i == active);
        }
        // The page's frames inside the panel's client border.
        let clients = bodies.map(|b| {
            child(
                tree,
                b,
                Box::new(crate::game::widgets::page_item::PageClient),
            )
        });
        let [roster_page, status_page, _, alliance_page] = clients;
        // The capes lie under everything else on their pages.
        let capes = [roster_page, alliance_page].map(|page| {
            let f = inert(tree, page, Box::new(CapePicture::default()));
            tree.set_layer(f, -1);
            f
        });
        // The roster: a bordered view.
        let roster_box = inert(tree, roster_page, Box::new(BorderBox));
        let roster = child(
            tree,
            roster_page,
            Box::new(crate::game::widgets::scroll_view::ScrollView::new(0.0)),
        );
        // The status page: the MOTD box and the history box.
        let motd_box = child(tree, status_page, Box::new(BorderBox));
        let motd_title = inert(
            tree,
            motd_box,
            label(StringKey::Id(MOTD_TITLE), HEADER_STYLE, None, 0),
        );
        let author = inert(
            tree,
            motd_box,
            composite(vec![Item::new(StringKey::Id(MOTD_TITLE))]),
        );
        let mut edit = EditBox::new();
        edit.set_max_char_count(MOTD_MAX);
        edit.set_multi_line(MOTD_EDIT_MULTI_LINE);
        edit.set_read_only(true);
        let edit = child(tree, motd_box, Box::new(edit));
        let edit_btn = child(tree, motd_box, button(MOTD_EDIT));
        let cancel = child(tree, motd_box, button(MOTD_CANCEL));
        let submit = child(tree, motd_box, button(MOTD_SUBMIT));
        // Edit, Cancel and OK are all shown for rank > 3; OK and Cancel enabled
        // only while editing, Edit only while not (hidden until the view's
        // `can_edit`).
        for b in [edit_btn, cancel, submit] {
            tree.set_visible(b, false);
        }
        tree.set_enabled(cancel, false);
        tree.set_enabled(submit, false);
        let history_box = child(tree, status_page, Box::new(BorderBox));
        let history_title = inert(
            tree,
            history_box,
            label(StringKey::Id(HISTORY_TITLE), HEADER_STYLE, None, 0),
        );
        let history = child(
            tree,
            history_box,
            Box::new(crate::game::widgets::scroll_view::ScrollView::new(0.0)),
        );
        // The alliance page: the bordered ally list and its buttons.
        let ally_box = inert(tree, alliance_page, Box::new(BorderBox));
        let allies = child(
            tree,
            alliance_page,
            Box::new(crate::game::widgets::scroll_view::ScrollView::new(0.0)),
        );
        let ally_buttons = ALLY_BUTTON_TEXT
            .iter()
            .map(|&(code, text)| {
                let b = child(tree, alliance_page, button(text));
                tree.set_identity(b, Some(code), None);
                tree.set_visible(b, false);
                (code, b)
            })
            .collect();
        Nav {
            title,
            status,
            travel,
            pages,
            tabs,
            bodies,
            clients,
            active,
            capes,
            roster_box,
            roster,
            categories: Vec::new(),
            invite_boxes: Vec::new(),
            motd_box,
            motd: [motd_title, author, edit, edit_btn, cancel, submit],
            history_box,
            history_title,
            history,
            history_rows: Vec::new(),
            ally_box,
            allies,
            ally_heads: Vec::new(),
            ally_invite: None,
            ally_rows: Vec::new(),
            ally_capes: Vec::new(),
            ally_chosen: None,
            ally_buttons,
            ally_invites: None,
        }
    }

    /// Rebuilds the roster's categories (the invite boxes are kept while
    /// their category still has one, so a name being typed survives).
    pub(super) fn build_roster(tree: &mut Tree, nav: &mut Nav, categories: &[CategoryView]) {
        for c in nav.categories.drain(..) {
            c.remove(tree);
        }
        let wanted: Vec<InviteBoxView> = categories.iter().filter_map(|c| c.invite).collect();
        nav.invite_boxes.retain(|b| {
            let keep = wanted.iter().any(|w| w.kind == b.kind);
            if !keep {
                tree.remove(b.frame);
            }
            keep
        });
        for w in wanted {
            if nav.invite_boxes.iter().all(|b| b.kind != w.kind) {
                nav.invite_boxes.push(Self::invite_box(tree, nav.roster, w));
            }
        }
        for c in categories {
            let head = Self::category_head(tree, nav.roster, c);
            let rows = if c.collapsed {
                Vec::new()
            } else {
                c.rows
                    .iter()
                    .map(|r| {
                        let row = child(
                            tree,
                            nav.roster,
                            Box::new(Composite {
                                items: row_items(r),
                                doubles: true,
                                ..Composite::default()
                            }),
                        );
                        let arrow = child(tree, row, Box::new(MenuArrow));
                        (row, arrow, r.key)
                    })
                    .collect()
            };
            nav.categories.push(CategoryFrames { rows, ..head });
        }
    }

    /// A category's header and help line, its rows left empty.
    pub(super) fn category_head<R>(
        tree: &mut Tree,
        parent: FrameId,
        c: &CategoryView<R>,
    ) -> CategoryFrames {
        let header = child(
            tree,
            parent,
            Box::new(GroupHeader {
                name: LabelText::Client(crate::game::strings::TextSlot::new(header_key(c.header))),
                open: !c.collapsed,
                fixed: false,
            }),
        );
        let help = (!c.collapsed).then_some(c.help).flatten().map(|id| {
            inert(
                tree,
                parent,
                composite(vec![
                    Item::new(StringKey::Id(id))
                        .flags(0)
                        .effects(effect::SHADOW),
                ]),
            )
        });
        CategoryFrames {
            rank: c.rank,
            header,
            help,
            rows: Vec::new(),
        }
    }

    /// The rows' texts and colours from `categories` (same shape).
    pub(super) fn retext_roster(tree: &mut Tree, nav: &Nav, categories: &[CategoryView]) {
        for (c, v) in nav.categories.iter().zip(categories) {
            if let Some(h) = tree.control_mut::<GroupHeader>(c.header) {
                h.name.set_client(header_key(v.header));
            }
            for (&(row, _, _), r) in c.rows.iter().zip(&v.rows) {
                let Some(comp) = tree.control_mut::<Composite>(row) else {
                    continue;
                };
                let rects: Vec<Rect> = comp.items.iter().map(|i| i.rect).collect();
                comp.retext(row_items(r));
                for (item, rect) in comp.items.iter_mut().zip(rects) {
                    item.rect = rect;
                }
            }
        }
    }

    /// An invite box: `+`, the edit, the cost.
    pub(super) fn invite_box(tree: &mut Tree, parent: FrameId, w: InviteBoxView) -> InviteBox {
        let frame = child(tree, parent, Box::new(Composite::default()));
        let plus = child(
            tree,
            frame,
            Box::new(Button::new(
                LabelText::Authored(RichText::plain("+")),
                TextSource::Authored(8),
                ButtonSkin::Check,
            )),
        );
        let mut e = EditBox::new();
        e.set_max_char_count(w.max_chars);
        e.set_style(EditStyle::from_bits(INVITE_EDIT_STYLE));
        // Its Enter clicks the `+`.
        e.set_submit_on_enter(true);
        let edit = child(tree, frame, Box::new(e));
        let gold = inert(
            tree,
            frame,
            Box::new(GoldDisplay::bare(w.gold, None).from_left()),
        );
        InviteBox {
            kind: w.kind,
            frame,
            plus,
            edit,
            gold,
        }
    }

    /// Rebuilds the invitation lists of `views` under `parent`.
    pub(super) fn build_lists(
        tree: &mut Tree,
        parent: FrameId,
        lists: &mut Vec<InviteList>,
        views: &[InviteListView],
    ) {
        let chosen: Vec<(u8, Option<u32>)> =
            lists.iter().map(|l| (l.view.kind, l.chosen)).collect();
        for l in lists.drain(..) {
            tree.remove(l.frame);
        }
        for v in views {
            let mut l = Self::invite_list(tree, parent, v);
            l.chosen = chosen
                .iter()
                .find(|(k, _)| *k == v.kind)
                .and_then(|(_, c)| *c)
                .filter(|c| v.rows.iter().any(|r| r.key == *c));
            Self::mark_list(tree, &l);
            lists.push(l);
        }
    }

    /// One invitation list's frames.
    pub(super) fn invite_list(tree: &mut Tree, parent: FrameId, v: &InviteListView) -> InviteList {
        let frame = child(tree, parent, Box::new(Composite::default()));
        let title = Item::new(StringKey::Id(v.header))
            .style(HEADER_STYLE)
            .flags(0);
        let header = inert(tree, frame, composite(vec![title]));
        let boxed = inert(tree, frame, Box::new(BorderBox));
        let list = child(
            tree,
            frame,
            Box::new(crate::game::widgets::scroll_view::ScrollView::new(0.0)),
        );
        let accept = child(tree, frame, button(v.accept.unwrap_or(0x210)));
        let decline = child(tree, frame, button(DECLINE_TEXT));
        tree.set_visible(accept, v.accept.is_some());
        tree.set_visible(decline, v.decline);
        let rows =
            v.rows
                .iter()
                .map(|r| {
                    let mut items = vec![
                        Item::new(r.guild).effects(effect::SHADOW),
                        Item::new(r.inviter).style(2),
                    ];
                    if let Some(t) = r.time {
                        items.push(Item::new(t).style(2).flags(
                            LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                        ));
                    }
                    let f = child(tree, list, row_box(items));
                    (f, r.key)
                })
                .collect();
        InviteList {
            view: v.clone(),
            frame,
            header,
            boxed,
            list,
            accept,
            decline,
            rows,
            chosen: None,
        }
    }

    /// Marks the chosen invitation and enables the buttons (live with a choice).
    pub(super) fn mark_list(tree: &mut Tree, l: &InviteList) {
        for &(f, key) in &l.rows {
            if let Some(c) = tree.control_mut::<Composite>(f) {
                c.selected = l.chosen == Some(key);
                if let Some(guild) = c.items.first_mut() {
                    guild.colour = c.selected.then_some(CREAM);
                }
            }
        }
        tree.set_enabled(l.accept, l.chosen.is_some());
        tree.set_enabled(l.decline, l.chosen.is_some());
    }

    /// Rebuilds the alliance page's rows, buttons and invitations.
    pub(super) fn build_alliance(tree: &mut Tree, nav: &mut Nav, view: &AllianceView) {
        nav.ally_capes.clear();
        for (f, _) in nav.ally_rows.drain(..) {
            tree.remove(f);
        }
        for c in nav.ally_heads.drain(..) {
            c.remove(tree);
        }
        // As the roster's, the invite box is kept while it is still wanted, so
        // a name being typed survives.
        let invite = view.categories.iter().find_map(|c| c.invite);
        match (invite, &nav.ally_invite) {
            (None, Some(b)) => {
                tree.remove(b.frame);
                nav.ally_invite = None;
            }
            (Some(w), None) => nav.ally_invite = Some(Self::invite_box(tree, nav.allies, w)),
            _ => {}
        }
        for c in &view.categories {
            let head = Self::category_head(tree, nav.allies, c);
            nav.ally_heads.push(head);
            for r in c.rows.iter().filter(|_| !c.collapsed) {
                let items = [Some(r.title), Some(r.faction), r.joined]
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, key)| {
                        let item = Item::new(key).effects(effect::SHADOW);
                        if i == 0 {
                            item.style(ALLY_TITLE_STYLE)
                        } else {
                            item.style(ALLY_TEXT_STYLE)
                        }
                    })
                    .collect();
                let f = child(tree, nav.allies, row_box(items));
                nav.ally_rows.push((f, r.key));
                let cape = inert(tree, f, Box::new(CapePicture { key: r.cape }));
                nav.ally_capes.push(cape);
            }
        }
        nav.ally_chosen = nav
            .ally_chosen
            .filter(|c| view.allies().any(|r| r.key == *c))
            .or_else(|| view.allies().next().map(|r| r.key));
        Self::mark_allies(tree, nav, view);
        if let Some(l) = nav.ally_invites.take() {
            tree.remove(l.frame);
        }
        if let (Some(v), Some(&page)) = (&view.invites, nav.clients.get(PAGE_ALLIANCE)) {
            let l = Self::invite_list(tree, page, v);
            Self::mark_list(tree, &l);
            nav.ally_invites = Some(l);
        }
    }

    /// Marks the chosen ally and shows the buttons it has.
    pub(super) fn mark_allies(tree: &mut Tree, nav: &Nav, view: &AllianceView) {
        let chosen = view.allies().find(|r| nav.ally_chosen == Some(r.key));
        let shown = chosen.map_or(&view.buttons, |r| &r.buttons);
        for &(code, b) in &nav.ally_buttons {
            let state = shown.iter().find(|(c, _)| *c == code);
            tree.set_visible(b, state.is_some());
            tree.set_enabled(b, state.is_some_and(|(_, enabled)| *enabled));
        }
        for &(f, key) in &nav.ally_rows {
            if let Some(c) = tree.control_mut::<Composite>(f) {
                c.selected = nav.ally_chosen == Some(key);
                // The chosen guild's name is cream, the others' the text's own
                // colour.
                let colour = if c.selected { CREAM } else { WHITE };
                if let Some(title) = c.items.first_mut() {
                    title.colour = Some(colour);
                }
            }
        }
    }
}
