use super::layout::{INVITE_BUTTON_EXTRA_W, invite_button_size};
use super::*;
use crate::game::Notify;
use crate::game::vendor::craft::SHORT;
use crate::game::widgets::button::ButtonSkin;
use crate::game::widgets::edit_box::EditBox;
use eden_client::guild_window::{MENU_WHISPER, ally_button};

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 800])
}

/// Every page's frames sit in its page item's
/// client border (8 left, 12 top), so a page's first frame starts clear of the
/// tab strip and the left edge; the active tab is over the panel, the others
/// under it.
#[test]
fn page_frames_sit_inside_the_page_items_client_border() {
    let mut tree = tree();
    let view = GuildView {
        guilded: true,
        ..GuildView::default()
    };
    let window = GuildWindow::open(&mut tree, &view, 0);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    for (&item, &client) in nav.bodies.iter().zip(&nav.clients) {
        let i = tree.abs_rect(item).unwrap_or_default();
        let c = tree.abs_rect(client).unwrap_or_default();
        assert_eq!((c.x - i.x, c.y - i.y), (8.0, 12.0), "{i:?} {c:?}");
        assert_eq!((i.w - c.w, i.h - c.h), (16.0, 20.0));
    }
    let roster = tree.abs_rect(nav.roster_box).unwrap_or_default();
    let client = tree.abs_rect(nav.clients[0]).unwrap_or_default();
    assert!(roster.x >= client.x && roster.y >= client.y, "{roster:?}");
    assert_eq!(tree.layer(nav.tabs[0]), 1);
    assert_eq!(tree.layer(nav.tabs[1]), -1);
}

/// A guild of `members` members, one rank.
fn roster(members: u32) -> GuildView {
    GuildView {
        guilded: true,
        categories: vec![CategoryView {
            rank: 2,
            header: None,
            collapsed: false,
            help: None,
            invite: None,
            rows: (0..members)
                .map(|key| MemberRowView {
                    key,
                    name: StringKey::Id(1),
                    status: Some(StringKey::Id(2)),
                    online: true,
                    invited: false,
                })
                .collect(),
        }],
        ..GuildView::default()
    }
}

/// A member's columns: the status 100 wide at the rows' right end, the
/// name 8 short of it. The rows reach the list's edge while they fit, and
/// stop before the scroll bar once they do not.
/// Catches the 8 left of the edge instead, and room kept for a bar that is not
/// there.
#[test]
fn the_status_ends_at_the_edge_and_the_name_8_before_it() {
    for (members, room) in [(2, 0.0), (90, 20.0)] {
        let mut tree = tree();
        let window = GuildWindow::open(&mut tree, &roster(members), 0);
        window.layout(&mut tree, None, None);
        let nav = window.nav.as_ref().expect("guilded");
        let list = tree.rect(nav.roster).expect("placed");
        let row = nav.categories[0].rows[0].0;
        let at = tree.rect(row).expect("placed");
        assert_eq!(at.x + at.w, list.w - room, "{members} members");
        let items = &tree.control_mut::<Composite>(row).expect("a row").items;
        let (name, status) = (items[0].rect, items[1].rect);
        assert_eq!((status.x + status.w, status.w), (at.w, 100.0));
        assert_eq!(status.x - (name.x + name.w), 8.0);
    }
}

/// A second layout of an unchanged window sets no rect, with the scroll
/// bar and without.
/// Catches a layout pass of the whole tree in every frame the window is open.
#[test]
fn a_still_window_is_not_laid_out_again() {
    for members in [2, 90] {
        let mut tree = tree();
        let window = GuildWindow::open(&mut tree, &roster(members), 0);
        window.layout(&mut tree, None, None);
        tree.settle_layout();
        let passes = tree.layout_passes();
        window.layout(&mut tree, None, None);
        tree.settle_layout();
        assert_eq!(tree.layout_passes(), passes, "{members} members");
    }
}

/// The alliance page's categories: a folded one keeps its heading and
/// hides its rows, help and invite box; the next one moves up; the
/// heading's click asks for the fold, the chosen guild stays chosen, its name
/// in cream.
/// Catches rows of a folded category left on the page and a help line laid over
/// the invite box.
#[test]
fn an_alliance_category_folds() {
    let category = |rank: u8, collapsed: bool| CategoryView {
        rank,
        header: None,
        collapsed,
        help: (rank == 1).then_some(1),
        invite: (rank == 1).then_some(InviteBoxView {
            kind: 0,
            gold: 1000,
            max_chars: 32,
        }),
        rows: vec![AllyView {
            key: u32::from(rank),
            title: StringKey::Id(1),
            faction: StringKey::Id(2),
            joined: None,
            cape: (rank == 3).then_some(7),
            buttons: Vec::new(),
        }],
    };
    let view = |leader: bool, invitees: bool| GuildView {
        guilded: true,
        alliance: AllianceView {
            categories: vec![category(3, leader), category(1, invitees)],
            ..AllianceView::default()
        },
        ..GuildView::default()
    };
    let mut tree = tree();
    let mut window = GuildWindow::open(&mut tree, &view(false, false), PAGE_ALLIANCE);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    let (second, header) = (nav.ally_heads[1].header, nav.ally_heads[0].header);
    let help = nav.ally_heads[1].help.expect("a help line");
    let invite = nav.ally_invite.as_ref().expect("an invite box").frame;
    let y = |tree: &Tree, f: FrameId| tree.rect(f).expect("placed").y;
    assert_eq!(nav.ally_rows.len(), 2);
    let names: Vec<_> = nav
        .ally_rows
        .clone()
        .into_iter()
        .map(|(f, _)| {
            tree.control_mut::<Composite>(f)
                .and_then(|c| c.items[0].colour)
        })
        .collect();
    let [chosen, other] = [super::CREAM, [0xf0, 0xf0, 0xf0, 0xff]].map(Some);
    assert_eq!(names, [chosen, other], "the chosen guild's name is cream");
    let capes: Vec<Option<u32>> = nav
        .ally_capes
        .clone()
        .into_iter()
        .map(|f| tree.control_mut::<CapePicture>(f).and_then(|c| c.key))
        .collect();
    assert_eq!(capes, [Some(7), None], "a guild without a cape draws none");
    let open_y = y(&tree, second);
    let help_rect = tree.rect(help).expect("placed");
    assert!(help_rect.y + help_rect.h <= y(&tree, invite), "help first");
    assert!(y(&tree, invite) < y(&tree, nav.ally_rows[1].0));
    assert_eq!(
        window.notify(&mut tree, Notify::Activated(header)),
        GuildNotify::ToggleAllies(3)
    );

    window.update(&mut tree, &view(true, true));
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    assert!(nav.ally_rows.is_empty() && nav.ally_heads[1].help.is_none());
    let kept = nav.ally_invite.as_ref().expect("kept").frame;
    assert_eq!((kept, tree.visible(kept)), (invite, false));
    assert!(y(&tree, nav.ally_heads[1].header) < open_y);
    assert_eq!(nav.ally_chosen, Some(3));
}

/// A roster category with a help line and an invite box: the help is
/// above the box, the box above the rows; the `+` is wider than tall, off
/// while no name is typed and on with one.
/// Catches the help under the box, a square `+`, and a `+` that looks ready
/// with nothing to send.
#[test]
fn a_roster_invite_box_follows_its_help() {
    let mut tree = tree();
    let mut view = roster(1);
    view.categories[0].help = Some(1);
    view.categories[0].invite = Some(InviteBoxView {
        kind: 1,
        gold: 100,
        max_chars: 20,
    });
    let window = GuildWindow::open(&mut tree, &view, 0);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    let at = |tree: &Tree, f: FrameId| tree.rect(f).expect("placed");
    let help = at(&tree, nav.categories[0].help.expect("a help line"));
    let b = &nav.invite_boxes[0];
    let invite = at(&tree, b.frame);
    assert!(help.y + help.h <= invite.y, "{help:?} {invite:?}");
    let row = at(&tree, nav.categories[0].rows[0].0);
    assert!(invite.y + invite.h <= row.y, "{invite:?} {row:?}");

    let [w, h] = invite_button_size(tree.scale());
    // The two borders differ by 3 across and down.
    assert_eq!(w - h, 3.0 + INVITE_BUTTON_EXTRA_W);
    let plus = tree.control_mut::<Button>(b.plus).expect("a button");
    assert_eq!(plus.skin(), ButtonSkin::Check);
    assert!(!tree.is_enabled(b.plus), "nothing typed");
    let name: Vec<u16> = "a".encode_utf16().collect();
    tree.control_mut::<EditBox>(b.edit)
        .expect("an edit")
        .set_text(&name);
    window.layout(&mut tree, None, None);
    assert!(tree.is_enabled(b.plus), "a name typed");
}

/// An invite box's cost is red while the character carries less, on both
/// pages, and turns back when the gold is there, the box itself kept.
/// Catches a cost that never warns, one judged once, and one page left out.
#[test]
fn an_invite_cost_is_red_while_the_gold_is_short() {
    let cost = |kind| {
        Some(InviteBoxView {
            kind,
            gold: 100,
            max_chars: 20,
        })
    };
    let mut tree = tree();
    let mut view = roster(1);
    view.categories[0].invite = cost(1);
    view.alliance.categories = vec![CategoryView {
        rank: 1,
        header: None,
        collapsed: false,
        help: None,
        invite: cost(0),
        rows: Vec::new(),
    }];
    let mut window = GuildWindow::open(&mut tree, &view, 0);
    let boxes = |w: &GuildWindow| {
        let nav = w.nav.as_ref().expect("guilded");
        let ally = nav.ally_invite.as_ref().expect("the alliance's box");
        [nav.invite_boxes[0].gold, ally.gold]
    };
    let kept = boxes(&window);
    for (gold, colour) in [(99, SHORT), (100, CREAM), (0, SHORT)] {
        view.gold = gold;
        window.update(&mut tree, &view);
        assert_eq!(boxes(&window), kept, "no rebuild");
        for f in kept {
            let c = tree.control_mut::<GoldDisplay>(f).expect("a cost");
            assert_eq!(c.colour(), colour, "{gold} gold");
        }
    }
}

/// Enter in an invite field does what the `+` does: with a name typed it
/// asks for the invite, with none nothing. The key ends in the field and
/// the field keeps the focus, so it is not the chat's.
/// Catches an Enter that is swallowed, and one that goes on.
#[test]
fn enter_in_an_invite_field_clicks_the_plus() {
    use crate::game::{KeyEvent, Modifiers, UiKey};
    let mut tree = tree();
    let mut view = roster(1);
    view.categories[0].invite = Some(InviteBoxView {
        kind: 1,
        gold: 100,
        max_chars: 20,
    });
    let mut window = GuildWindow::open(&mut tree, &view, 0);
    let edit = window.nav.as_ref().expect("guilded").invite_boxes[0].edit;
    tree.set_key_focus(Some(edit));
    let mut enter = |tree: &mut Tree| {
        let ev = |pressed| KeyEvent {
            key: UiKey::Enter,
            pressed,
            repeat: false,
            mods: Modifiers::default(),
        };
        let out = tree.key(ev(true));
        assert!(out.consumed);
        assert_eq!(tree.key_focus(), Some(edit));
        assert!(tree.key(ev(false)).consumed);
        out.notifies
            .into_iter()
            .map(|n| window.notify(tree, n))
            .collect::<Vec<_>>()
    };
    assert_eq!(enter(&mut tree), [GuildNotify::Consumed], "nothing typed");
    for c in "ab cd".chars() {
        tree.text(c);
    }
    let name: Vec<u16> = "Ab Cd".encode_utf16().collect();
    let invite = GuildNotify::Invite {
        kind: 1,
        name: Typed(name),
    };
    assert_eq!(enter(&mut tree), [invite]);
}

/// A member's name and status are centred down the row, on the menu
/// button's middle, at a scale where a line is not as tall as the button.
/// Catches both hung from the row's top.
#[test]
fn a_members_texts_are_centred_on_the_menu_button() {
    let mut tree = tree();
    let window = GuildWindow::open(&mut tree, &roster(1), 0);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    let (row, arrow, _) = nav.categories[0].rows[0];
    let arrow = tree.rect(arrow).expect("placed");
    let middle = arrow.y + arrow.h * 0.5;
    let items = &tree.control_mut::<Composite>(row).expect("a row").items;
    for item in items {
        let r = item.rect;
        assert!(
            r.h < arrow.h,
            "the test needs a line under the button's height"
        );
        assert_eq!(r.y + r.h * 0.5, middle, "{r:?}");
    }
}

/// A category's kept invite box hides while the category is collapsed
/// and shows again when it opens. Fails if the box is only left
/// unplaced: it stays drawn at its old rect over the next category.
#[test]
fn a_collapsed_categorys_invite_box_is_hidden() {
    let mut tree = tree();
    let category = |collapsed| CategoryView {
        rank: 2,
        header: None,
        collapsed,
        help: None,
        invite: Some(InviteBoxView {
            kind: 1,
            gold: 100,
            max_chars: 20,
        }),
        rows: Vec::new(),
    };
    let mut view = GuildView {
        guilded: true,
        categories: vec![category(false)],
        ..GuildView::default()
    };
    let mut window = GuildWindow::open(&mut tree, &view, 0);
    window.layout(&mut tree, None, None);
    let invite = window
        .nav
        .as_ref()
        .and_then(|n| n.invite_boxes.first())
        .map(|b| b.frame)
        .expect("an invite box");
    assert!(tree.visible(invite));
    for collapsed in [true, false] {
        view.categories = vec![category(collapsed)];
        window.update(&mut tree, &view);
        window.layout(&mut tree, None, None);
        assert_eq!(tree.visible(invite), !collapsed, "collapsed {collapsed}");
    }
}

/// The MOTD edit's Enter clicks Submit and its Escape clicks Cancel, which act
/// only while editing (they are enabled only then; a disabled button's click
/// does nothing). Catches an Enter that sends nothing, one that sends while not
/// editing, and an Escape that keeps the edit open.
#[test]
fn the_motd_edit_submits_on_enter_and_cancels_on_escape_while_editing() {
    let mut tree = tree();
    let view = GuildView {
        guilded: true,
        motd: MotdView {
            text: "hi".encode_utf16().collect(),
            author: None,
            can_edit: true,
        },
        ..GuildView::default()
    };
    let mut window = GuildWindow::open(&mut tree, &view, 0);
    let edit = window.nav.as_ref().map(|n| n.motd[2]).expect("guilded");
    assert_eq!(
        window.notify(&mut tree, Notify::Activated(edit)),
        GuildNotify::Consumed,
        "not editing: Submit is disabled"
    );
    window.edit_motd(&mut tree);
    assert_eq!(
        window.notify(&mut tree, Notify::EditEscape(edit)),
        GuildNotify::Consumed
    );
    assert!(!window.motd_editing, "Escape cancelled the edit");
    window.edit_motd(&mut tree);
    assert_eq!(
        window.notify(&mut tree, Notify::Activated(edit)),
        GuildNotify::MotdSubmit(Typed("hi".encode_utf16().collect()))
    );
    assert!(!window.motd_editing);
}

/// The travel press disables the button and the next update re-texts the
/// status; the status keeps the rect its layout gave it (the frame's width, its
/// measured height), so it does not wrap one letter per line, and the MOTD's
/// author line keeps its own.
///
/// Fails when `Composite::retext` gives the new item a zero rect.
#[test]
fn the_status_keeps_its_place_when_the_travel_button_is_pressed() {
    let mut tree = tree();
    let travel = |enabled| TravelView {
        text: 0x1ff,
        enabled,
    };
    let mut view = GuildView {
        guilded: true,
        status: Some(StringKey::Id(1)),
        travel: Some(travel(true)),
        motd: MotdView {
            text: "hi".encode_utf16().collect(),
            author: Some(StringKey::Id(2)),
            can_edit: false,
        },
        ..GuildView::default()
    };
    let mut window = GuildWindow::open(&mut tree, &view, 0);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    let (status, travel_id, author) = (nav.status, nav.travel, nav.motd[1]);
    let item_rect = |tree: &mut Tree, id| {
        tree.control_mut::<Composite>(id)
            .and_then(|c| c.items.first().map(|i| i.rect))
            .unwrap_or_default()
    };
    let before = (item_rect(&mut tree, status), tree.rect(status));
    let author_before = item_rect(&mut tree, author);
    assert!(before.0.w > 100.0, "{before:?}");
    assert!(author_before.w > 0.0, "{author_before:?}");
    assert_eq!(
        window.notify(&mut tree, Notify::Activated(travel_id)),
        GuildNotify::Travel
    );
    view.travel = Some(travel(false));
    view.status = Some(StringKey::Id(3));
    view.motd.author = Some(StringKey::Id(4));
    window.update(&mut tree, &view);
    assert_eq!((item_rect(&mut tree, status), tree.rect(status)), before);
    assert_eq!(item_rect(&mut tree, author), author_before);
}

/// Two quick clicks on an ally's row ask once for the button's own
/// request, and only while that button is enabled; one click only chooses
/// the row. Catches a travel on the first click, one per press, a guild whose
/// hall is closed, and a row that asks for something else than its button.
#[test]
fn an_allys_double_click_is_its_travel_buttons_click() {
    use crate::game::GameInput;
    let ally = |key: u32, buttons: Vec<(u32, bool)>| AllyView {
        key,
        title: StringKey::Id(1),
        faction: StringKey::Id(2),
        joined: None,
        cape: None,
        buttons,
    };
    let view = GuildView {
        guilded: true,
        alliance: AllianceView {
            categories: vec![CategoryView {
                rank: 2,
                header: None,
                collapsed: false,
                help: None,
                invite: None,
                rows: vec![
                    ally(1, vec![(ally_button::VISIT_HALL, true)]),
                    ally(2, vec![(ally_button::VISIT_HALL, false)]),
                    ally(3, vec![(ally_button::LEAVE_HALL, true)]),
                    ally(4, vec![]),
                ],
            }],
            ..AllianceView::default()
        },
        ..GuildView::default()
    };
    let mut tree = tree();
    let mut window = GuildWindow::open(&mut tree, &view, PAGE_ALLIANCE);
    window.update(&mut tree, &view);
    window.layout(&mut tree, None, None);
    let nav = window.nav.as_ref().expect("guilded");
    let rows: Vec<FrameId> = nav.ally_rows.iter().map(|r| r.0).collect();
    let button = |window: &GuildWindow, code| {
        let nav = window.nav.as_ref().expect("guilded");
        let found = nav.ally_buttons.iter().find(|(c, _)| *c == code);
        found.expect("a button").1
    };
    let click = |tree: &mut Tree, window: &mut GuildWindow, id: FrameId| {
        let r = tree.abs_rect(id).expect("placed");
        let unit = tree.scale().px_per_unit;
        let px = [r.x + 8.0, r.y + r.h / 2.0].map(|v| v * unit);
        let mut out = tree.input(GameInput::PointerMoved(px));
        for pressed in [true, false] {
            out.extend(tree.input(GameInput::PointerButton {
                pos: px,
                primary: true,
                pressed,
            }));
        }
        let taken: Vec<GuildNotify> = out.into_iter().map(|n| window.notify(tree, n)).collect();
        taken
            .into_iter()
            .filter(|n| *n != GuildNotify::Consumed)
            .collect::<Vec<_>>()
    };
    let later = |tree: &mut Tree| {
        for _ in 0..20 {
            tree.advance(0.1);
        }
    };
    for (row, key, code) in [
        (0, 1, Some(ally_button::VISIT_HALL)),
        (1, 2, None),
        (2, 3, Some(ally_button::LEAVE_HALL)),
        (3, 4, None),
    ] {
        later(&mut tree);
        assert_eq!(click(&mut tree, &mut window, rows[row]), [], "{key}: one");
        let chosen = window.nav.as_ref().and_then(|n| n.ally_chosen);
        assert_eq!(chosen, Some(key));
        let wanted: Vec<GuildNotify> = code
            .map(|code| GuildNotify::Ally {
                code,
                row: Some(key),
            })
            .into_iter()
            .collect();
        assert_eq!(
            click(&mut tree, &mut window, rows[row]),
            wanted,
            "{key}: two"
        );
        later(&mut tree);
        if let Some(code) = code {
            let b = button(&window, code);
            assert_eq!(click(&mut tree, &mut window, b), wanted, "{key}: button");
        }
    }
}

/// An invitation's double click accepts it while the list has its accept
/// button; a member's whispers while online. Catches a double click that
/// accepts without the button, or whispers to somebody offline.
#[test]
fn a_double_click_accepts_an_invitation_and_whispers_to_a_member() {
    let member = |key, online| MemberRowView {
        key,
        name: StringKey::Id(1),
        status: None,
        online,
        invited: false,
    };
    for accept in [Some(1), None] {
        let view = GuildView {
            guilded: true,
            categories: vec![CategoryView {
                rank: 3,
                header: None,
                collapsed: false,
                help: None,
                invite: None,
                rows: vec![member(1, true), member(2, false)],
            }],
            incoming: vec![InviteListView {
                kind: 1,
                header: 1,
                accept,
                decline: false,
                rows: vec![InvitationView {
                    key: 7,
                    guild: StringKey::Id(1),
                    inviter: StringKey::Id(2),
                    time: None,
                }],
            }],
            ..GuildView::default()
        };
        let mut tree = tree();
        let mut window = GuildWindow::open(
            &mut tree,
            &GuildView {
                guilded: true,
                ..GuildView::default()
            },
            0,
        );
        window.update(&mut tree, &view);
        let nav = window.nav.as_ref().expect("guilded");
        let rows: Vec<FrameId> = nav.categories[0].rows.iter().map(|r| r.0).collect();
        let invitation = window.incoming[0].rows[0].0;
        let mut twice = |id| {
            window.notify(&mut tree, Notify::Activated(id));
            window.notify(&mut tree, Notify::DoubleClicked(id))
        };
        let whisper = GuildNotify::MenuPick {
            row: 1,
            value: MENU_WHISPER,
        };
        assert_eq!(twice(rows[0]), whisper);
        assert_eq!(twice(rows[1]), GuildNotify::Consumed);
        let wanted = match accept {
            Some(_) => GuildNotify::Accept { kind: 1, row: 7 },
            None => GuildNotify::Consumed,
        };
        assert_eq!(twice(invitation), wanted);
        let row = tree.control_mut::<Composite>(invitation).expect("a row");
        assert_eq!(row.items[0].colour, Some(CREAM), "the chosen guild's name");
    }
}
