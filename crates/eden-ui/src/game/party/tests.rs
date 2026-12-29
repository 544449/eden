#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test assertions"
)]

use super::layout::border_height;
use crate::game::skills_window::parts::{BOX_BORDER, GroupHeader, HEADER_H, WIDE_GAP_REACH};
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::scroll_bar;
use eden_client::ui_strings::StringKey;

use super::bar::{self, BarFill, fill_quads, fill_source, health_skin, status};
use super::*;

fn bar(name: u32) -> BarView {
    BarView {
        fill: BarFill::Placeholder,
        tag: None,
        name: StringKey::Id(name),
        agent: None,
        absent: false,
    }
}

fn row(player: u32, me: bool, heroes: usize) -> PlayerRow {
    PlayerRow {
        player,
        me,
        ready: false,
        bar: bar(player),
        heroes: (0..heroes).map(|_| bar(7)).collect(),
    }
}

fn party(players: Vec<PlayerRow>) -> PartyView {
    PartyView {
        max: 8,
        players,
        henchmen: Vec::new(),
        sections: [Vec::new(), Vec::new()],
        pet_numbers: Vec::new(),
        minions: [Vec::new(), Vec::new()],
        leader: None,
        locked: false,
        registered: false,
        signals: true,
        ready_status: true,
        can_ready: true,
        can_add_heroes: true,
        hero_picks: Vec::new(),
        mission: None,
        hard_mode: None,
        can_invite: true,
        invites: Invites::default(),
        can_form: true,
        explorable: false,
    }
}

/// The row shape of a local row with the ready button.
const fn mine(heroes: usize, picker: bool) -> RowShape {
    RowShape {
        heroes,
        picker,
        ready: true,
        own: true,
    }
}

/// Two states: alone "(1/8)" with Kick and Search, then two players "(2/8)"
/// with Leave too.
#[test]
fn the_title_counts_players_and_heroes_and_leave_needs_company() {
    let alone = party(vec![row(9, true, 0)]);
    assert_eq!(
        title(&alone),
        StringKey::numbered(TITLE, &[1, 8]).expect("2")
    );
    assert!(alone.shows_kick() && !alone.shows_leave());
    let two = party(vec![row(9, true, 0), row(4, false, 0)]);
    assert!(two.shows_leave());
    let heroes = party(vec![row(9, true, 6)]);
    assert_eq!(heroes.count(), 7, "six heroes and the player (7/8)");
    let locked = PartyView {
        locked: true,
        ..two
    };
    assert!(!locked.shows_kick() && !locked.shows_leave());
    // Registered for a battle, the leader keeps the button to withdraw.
    let locked = PartyView {
        mission: Some(text::GUILD_BATTLE),
        ..locked
    };
    let registered = PartyView {
        registered: true,
        ..locked.clone()
    };
    assert!(registered.shows_mission() && !locked.shows_mission());
    let member = PartyView {
        leader: Some(false),
        ..registered
    };
    assert!(!member.shows_mission());
}

/// The ready button left, the bars and the picker top-down beside it, the
/// picker 20 further in.
#[test]
fn a_row_puts_the_ready_button_left_and_stacks_bars() {
    let r = row_layout(200.0, mine(2, true));
    assert_eq!(r.ready, Some(Rect::new(0.0, 0.0, 23.0, 23.0)));
    assert_eq!(r.bar, Rect::new(23.0, 0.0, 177.0, bar::BAR_HEIGHT));
    assert_eq!(r.heroes[1].y, 2.0 * bar::BAR_HEIGHT);
    // The hero frame: the commander button (or 20), 2, then the bar.
    assert_eq!(r.heroes[0].x, 23.0 + HERO_INSET + HERO_GAP);
    assert_eq!(r.heroes[0].x + r.heroes[0].w, 200.0);
    assert_eq!(r.commanders.len(), 2);
    assert_eq!(
        r.commanders[0],
        Rect::new(
            23.0,
            bar::BAR_HEIGHT + 1.0,
            commander::SIDE,
            commander::SIDE
        )
    );
    let theirs = row_layout(
        200.0,
        RowShape {
            heroes: 1,
            ..RowShape::default()
        },
    );
    assert_eq!(theirs.commanders, Vec::<Rect>::new());
    assert_eq!(theirs.heroes[0].x, HERO_INSET + HERO_GAP);
    let picker = r.picker.expect("picker");
    assert_eq!(picker.x, 23.0 + PICKER_INSET);
    assert_eq!(r.height, 3.0 * bar::BAR_HEIGHT + PICKER_HEIGHT);
    assert_eq!(
        row_layout(200.0, mine(0, false)).height,
        23.0,
        "the button's 23"
    );
    // Another member's row: no button, the bar from the row's left, a bar's
    // height.
    let other = row_layout(200.0, RowShape::default());
    assert_eq!(other.ready, None);
    assert_eq!(other.bar, Rect::new(0.0, 0.0, 200.0, bar::BAR_HEIGHT));
    assert_eq!(other.height, bar::BAR_HEIGHT);
}

/// The signal: the button for the controlled player only, with the ready status
/// and the signals; the others' tick while they signal; none of either outside
/// the signals.
#[test]
fn only_the_local_row_has_a_ready_button_and_others_show_a_tick() {
    let me = row(9, true, 0);
    let mut other = row(4, false, 0);
    let view = party(vec![me.clone(), other.clone()]);
    assert!(view.has_ready_button(&me) && !view.has_ready_button(&other));
    assert!(!view.shows_tick(&other), "not signalling");
    other.ready = true;
    assert!(view.shows_tick(&other));
    let mut ready_me = me.clone();
    ready_me.ready = true;
    assert!(!view.shows_tick(&ready_me), "the local row has the button");
    let elsewhere = PartyView {
        signals: false,
        ..view.clone()
    };
    assert!(!elsewhere.has_ready_button(&me) && !elsewhere.shows_tick(&other));
    let flagged = PartyView {
        ready_status: false,
        ..view
    };
    assert!(!flagged.has_ready_button(&me) && flagged.shows_tick(&other));
    // The tick sits 3 in, centred on the bar's height.
    let t = bar::MemberBar::tick_rect(Rect::new(10.0, 0.0, 100.0, bar::BAR_HEIGHT));
    assert_eq!([t.x, t.w], [13.0, ready::TICK_SIZE]);
    assert_eq!(t.y * 2.0 + t.h, bar::BAR_HEIGHT);
}

/// Search at the bottom, Leave, then Kick above it, centred; the invite row
/// above them; the view fills the rest.
#[test]
fn the_formation_stacks_buttons_up_from_the_bottom() {
    let shape = Shape {
        kick: true,
        leave: false,
        mission: false,
        hard_mode: false,
        rows: vec![mine(0, true)],
        henchmen: 0,
        ..Shape::default()
    };
    let client = Rect::new(10.0, 20.0, 300.0, 200.0);
    let l = layout(client, &shape);
    let [kick, leave, search] = l.buttons;
    let search = search.expect("search");
    let kick = kick.expect("kick");
    assert!(leave.is_none());
    assert_eq!(search.y + search.h, client.y + client.h);
    assert_eq!(kick.y + kick.h, search.y);
    assert_eq!(search.x, client.x + (client.w - BUTTON_SIZE[0]) * 0.5);
    let [button, edit] = l.invite;
    assert_eq!(button.y + button.h, kick.y);
    assert_eq!(edit.x, button.x + button.w);
    // The invite row: the 22² button and the shorter edit share the bottom.
    assert_eq!([button.w, button.h], [INVITE_BUTTON, INVITE_BUTTON]);
    assert_eq!(edit.h, RowHeights::DEFAULT.edit);
    assert!(edit.h < button.h);
    assert_eq!(edit.y + edit.h, button.y + button.h);
    assert_eq!(l.view.y + l.view.h + INVITE_GAP, button.y);
    assert_eq!(l.rows.len(), 1);
}

/// A list narrower than a button keeps its buttons inside it.
///
/// Fails when the button keeps its native width.
#[test]
fn a_narrow_list_narrows_its_buttons() {
    let shape = Shape {
        kick: true,
        leave: true,
        mission: true,
        rows: vec![mine(0, true)],
        received: 1,
        answer: true,
        ..Shape::default()
    };
    let client = Rect::new(10.0, 20.0, 90.0, 400.0);
    let l = layout(client, &shape);
    let all = l.buttons.into_iter().chain([l.mission]).chain(l.answer);
    let all: Vec<Rect> = all.flatten().collect();
    assert_eq!(all.len(), 6);
    for r in all {
        assert!(r.x >= client.x && r.right() <= client.right(), "{r:?}");
        assert!(r.w > 60.0, "{r:?}");
    }
}

/// The native height sums the stack; the window keeps 100 for the manage frame
/// and grows with the roster beyond it.
#[test]
fn the_window_height_is_native_with_room_for_the_roster() {
    let rows = RowHeights::DEFAULT;
    let alone = Shape {
        kick: true,
        hard_mode: true,
        rows: vec![mine(0, false)],
        ..Shape::default()
    };
    let [formation, manage] = native_heights(&alone, rows);
    let invite = INVITE_BUTTON;
    // The invite row counts twice. Fails when it counts once.
    assert_eq!(manage, ready::READY_SIZE + INVITE_GAP + 2.0 * invite);
    let half = DEFAULT_LINE * 0.5;
    assert_eq!(
        formation,
        manage + 2.0 * BUTTON_SIZE[1] + half + hard_mode::BUTTON_SIDE
    );
    // Alone the minimum (100 for the manage frame) wins without a border;
    // with the second invite height a 40 border's native wins.
    assert_eq!(
        window_height(&alone, rows, 0.0),
        formation - manage + MANAGE_MIN
    );
    let border = 40.0;
    assert_eq!(window_height(&alone, rows, border), formation + border);
    // Eight heroes: the native height wins and grows with each bar.
    let full = Shape {
        rows: vec![mine(7, true)],
        ..alone
    };
    let [big, _] = native_heights(&full, rows);
    assert_eq!(window_height(&full, rows, border), big + border);
    assert!(big > formation + 7.0 * bar::BAR_HEIGHT);
}

/// An invitation entry: the selection 2 short of the bottom, the name 5 in, the
/// count 24 from the right; without a count the name runs to 2 from it.
#[test]
fn an_invitation_entry_follows_its_form() {
    let r = Rect::new(10.0, 0.0, 250.0, invite::ENTRY_HEIGHT);
    let [selection, name, count] = invite::entry_rects(r, true);
    assert_eq!(selection, Rect::new(10.0, 0.0, 250.0, 20.0));
    assert_eq!([name.x, name.w], [15.0, 223.0]);
    assert_eq!([count.x, count.w], [10.0 + 250.0 - 24.0, 20.0]);
    let [_, name, _] = invite::entry_rects(r, false);
    assert_eq!(name.x + name.w, 10.0 + 250.0 - 2.0);
}

/// The hard mode row half a line under the client's top, the roster under it;
/// the join panel half a line above the bottom, its gap and Search above it;
/// the rows span the view while no bar shows, and leave the bar's room once
/// they overflow. Fails with the join panel's buttons at the standard skin's
/// height, or its rows as wide as the window's client.
#[test]
fn hard_mode_on_top_join_panel_at_the_bottom_and_rows_fill_the_view() {
    let shape = Shape {
        kick: true,
        hard_mode: true,
        rows: vec![mine(0, false)],
        received: 1,
        answer: true,
        ..Shape::default()
    };
    let client = Rect::new(10.0, 20.0, 300.0, 400.0);
    let l = layout(client, &shape);
    let half = DEFAULT_LINE * 0.5;
    let row = l.hard_mode.expect("the hard mode row");
    assert_eq!([row.x, row.y], [client.x, client.y + half]);
    let [normal, hard, label] = hard_mode::row_rects(row);
    assert_eq!(hard.x, normal.x + hard_mode::BUTTON_SIDE);
    assert_eq!(label.x, hard.x + hard_mode::BUTTON_SIDE);
    assert_eq!(l.view.y, row.y + row.h, "the roster starts under it");
    let decline = l.answer[1].expect("decline");
    let join = l.join.expect("the join panel");
    assert_eq!(join.y + join.h + half, client.y + client.h);
    assert_eq!([join.x, join.w], [client.x, client.w]);
    let [left, top, right, bottom] = BOX_BORDER;
    assert_eq!(decline.y + decline.h + bottom, join.y + join.h);
    assert_eq!(l.received[0].y, join.y + top);
    assert_eq!(l.received[0].x, client.x + left);
    assert_eq!(l.received[0].w, client.w - left - right);
    for r in l.answer.iter().flatten() {
        assert_eq!(r.h, BUTTON_SIZE[1], "as low as Kick and Search");
    }
    assert_eq!(
        l.received[0].y + l.received[0].h,
        l.answer[0].expect("accept").y
    );
    let gap = l.gap.expect("the gap");
    assert_eq!(gap.y + gap.h + half, join.y);
    let [left, right] = WIDE_GAP_REACH;
    assert_eq!(gap.x, client.x - left);
    assert_eq!(gap.w, client.w + left + right);
    let search = l.buttons[2].expect("search");
    assert_eq!(search.y + search.h, gap.y);
    assert_eq!(l.rows[0].1.bar.x + l.rows[0].1.bar.w, l.view.w, "no bar");
    let crowded = Shape {
        henchmen: 40,
        ..shape
    };
    let l = layout(client, &crowded);
    assert_eq!(
        l.rows[0].1.bar.x + l.rows[0].1.bar.w,
        l.view.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP
    );
}

/// The hard mode button: the party's mode lit, the other up for the leader,
/// disabled otherwise; a click asks for the button's mode.
#[test]
fn hard_mode_buttons_light_the_mode_and_ask_for_theirs() {
    assert_eq!(hard_mode::button_cell(false, true, true), 1);
    assert_eq!(hard_mode::button_cell(true, false, true), 3);
    assert_eq!(hard_mode::button_cell(true, false, false), 5);
    assert_eq!(hard_mode::button_cell(true, true, false), 4);
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let view = PartyView {
        hard_mode: Some(false),
        ..party(vec![row(9, true, 0)])
    };
    let mut w = PartyWindow::open(&mut tree, &view);
    let [normal, hard, _] = w.hard_mode;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(hard)),
        PartyNotify::Action(PartyAction::HardMode(true))
    );
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(normal)),
        PartyNotify::Action(PartyAction::HardMode(false))
    );
}

/// Opened alone, the window's minimum is `{200, formation − manage + 100}`,
/// below the form's 240, and its height the window size update's. Fails without
/// the open's `update_window_size` (the form's 240 holds until the roster count
/// changes).
#[test]
fn the_window_opens_at_its_get_min_window_size() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let view = PartyView {
        hard_mode: Some(false),
        ..party(vec![row(9, true, 0)])
    };
    let w = PartyWindow::open(&mut tree, &view);
    let rows = RowHeights::at(tree.scale());
    let shape = Shape::of(&view);
    let [formation, manage] = native_heights(&shape, rows);
    let min = formation - manage + MANAGE_MIN;
    assert!(min < FORM_MIN[1], "{min}");
    let r = tree.rect(w.window).expect("window");
    assert_eq!(r.h, window_height(&shape, rows, border_height()));
    assert!(r.h < FORM_MIN[1], "{}", r.h);
}

/// The corner grip drags the window down to its minimum size, and the content
/// lays out again for the new size (the buttons and the manage frame inside the
/// client). **Fails if** the drag leaves the rect, or the content keeps the old
/// size's places.
#[test]
fn the_grip_shrinks_the_window_to_its_minimum_and_the_content_follows() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let view = party(vec![row(9, true, 3), row(4, false, 0), row(5, false, 0)]);
    let mut w = PartyWindow::open(&mut tree, &view);
    w.layout(&mut tree);
    // Taller than its minimum, so the drag has room.
    let before = tree.rect(w.window).expect("window");
    let grown = Rect::new(before.x, before.y, before.w, before.h + 120.0);
    tree.set_window_rect(w.window, grown);
    w.relayout_if_resized(&mut tree);
    let grip = tree.grip_rects(w.window)[0];
    let at = tree.scale().to_device(Rect::new(
        grip.x + grip.w / 2.0,
        grip.y + grip.h / 2.0,
        0.0,
        0.0,
    ));
    let at = [at.x, at.y];
    let to = [at[0], at[1] - 2_000.0];
    crate::game::test_support::drag(&mut tree, at, to);
    let r = tree.rect(w.window).expect("window");
    let [_, min_h] = tree.resize_min(w.window);
    assert_eq!(r.h, min_h, "the grip stops at the minimum");
    w.relayout_if_resized(&mut tree);
    let bottom = r.h - client_border(WINDOW_STYLE)[3];
    for &id in &tree.children(w.window).to_vec() {
        let Some(c) = tree.rect(id) else { continue };
        if tree.visible(id) && c.h > 0.0 {
            assert!(c.y + c.h <= bottom + 0.01, "{id:?} {c:?} past {bottom}");
        }
    }
}

/// The profession tag text's three shapes and the abbreviation table.
#[test]
fn the_profession_tag_picks_its_template() {
    assert_eq!(
        profession_tag(1, 7, 20),
        StringKey::nested_numbered(tag::PAIR, &[0x802, 0x808], 20)
    );
    assert_eq!(
        profession_tag(3, 0, 5),
        StringKey::nested_numbered(tag::ONE, &[0x804], 5)
    );
    assert_eq!(
        profession_tag(0, 0, 3),
        StringKey::numbered(tag::LEVEL, &[3])
    );
    assert!(profession_tag(10, 9, 1).is_some());
    assert_eq!(profession_tag(11, 1, 1), None);
    assert_eq!(demo_view().count(), 3);
}

/// The health skins and the fill fade's sources. Deep Wound: the fill × 0.8 and
/// the bar's reach 0.8 (the cap overlay).
#[test]
fn health_skins_follow_the_status_word_and_deep_wound_caps_the_bar() {
    let stat = |status| BarFill::Stat {
        fraction: 0.5,
        status,
        combo: 0,
    };
    assert_eq!(health_skin(stat(0)), (5, 0.5));
    assert_eq!(health_skin(stat(status::BLEEDING)), (0, 0.5));
    assert_eq!(health_skin(stat(status::DEGEN_HEX)), (1, 0.5));
    assert_eq!(
        health_skin(stat(status::POISONED | status::BLEEDING)).0,
        7,
        "poison first"
    );
    assert_eq!(health_skin(stat(status::DEAD)).1, 0.0);
    assert_eq!(health_skin(BarFill::Placeholder), (5, 1.0));
    assert_eq!(fill_source(5), Some(5));
    assert_eq!(fill_source(7), Some(8));
    assert_eq!(fill_source(8), Some(9));
    assert_eq!(fill_source(9), None);
    assert_eq!(health_skin(stat(status::DEEP_WOUND)), (5, 0.4));
    assert_eq!(bar::health_cap(stat(status::DEEP_WOUND)), 0.8);
    assert_eq!(bar::health_cap(stat(0)), 1.0);
    assert_eq!(bar::health_cap(BarFill::Placeholder), 1.0);
}

/// The dot frame: the status word's dots, docked right 4 in, the labels 4
/// left of them; none without a record.
#[test]
fn status_dots_dock_right() {
    use eden_client::target_bar::status as ts;
    let fill = BarFill::Stat {
        fraction: 1.0,
        status: ts::ENCHANTED | ts::HEXED,
        combo: 0,
    };
    let dots = bar::health_dots(fill).expect("a record");
    assert_eq!(dots.status, [true, false, true, false]);
    let r = crate::game::Rect::new(0.0, 0.0, 200.0, 22.0);
    let (rect, label_right) = bar::dots_rect(r, &dots);
    assert_eq!(rect, crate::game::Rect::new(164.0, 3.0, 32.0, 16.0));
    assert_eq!(label_right, 160.0);
    assert!(bar::health_dots(BarFill::Placeholder).is_none());
}

/// **A PARTY ROW SHOWS THE DAGGER COMBO DOT** (for any character): combo state
/// 2 → 164481 cell 1, placed rightmost; state 0 shows none; the row widens by
/// one 16-unit dot.
///
/// Fails when the combo is dropped from the bar's dots (`dots(status, 0)`).
#[test]
fn a_party_row_shows_the_dagger_combo_dot() {
    use eden_client::target_bar::status as ts;
    let fill = |combo| BarFill::Stat {
        fraction: 1.0,
        status: ts::ENCHANTED,
        combo,
    };
    let dots = bar::health_dots(fill(2)).expect("a record");
    assert_eq!(dots.combo, Some(1));
    assert_eq!(
        crate::game::target::DotFrame::cells(&dots).first(),
        Some(&(crate::game::target::COMBO_ART, 1)),
        "the combo dot is placed first, at the right edge"
    );
    let r = crate::game::Rect::new(0.0, 0.0, 200.0, 22.0);
    let (rect, _) = bar::dots_rect(r, &dots);
    assert_eq!(rect.w, 32.0, "two dots");
    assert_eq!(bar::health_dots(fill(0)).expect("a record").combo, None);
}

/// The fill: solid, the 18-unit head, empty; clamped at the ends.
#[test]
fn the_fill_has_a_head_at_the_fraction() {
    let r = Rect::new(0.0, 0.0, 100.0, 18.0);
    let q = fill_quads(r, 0.5);
    assert_eq!(q.len(), 3);
    // x = round(101 · 0.5) = 51 (50.5 rounds away from zero).
    assert_eq!(q[1].0, Rect::new(45.0, 0.0, 18.0, 18.0));
    assert_eq!((q[1].1, q[1].2), (0.0, 16.0));
    assert_eq!(q[0].0.w, 45.0);
    assert_eq!(q[2].0.x, 63.0);
    let empty = fill_quads(r, 0.0);
    assert_eq!(empty[0].0.x, 0.0, "the head clamps at the left");
    assert!(empty[0].1 > 0.0, "texels left of the edge are cut");
    let full = fill_quads(r, 1.0);
    assert_eq!(full.last().map(|(q, _, _)| q.x + q.w), Some(100.0));
}

/// Opening, re-projecting and clicking: the ready menu belongs to the local
/// row, its pick is a `Ready` action; the rows rebuild when membership
/// changes and the bars keep their slots otherwise.
#[test]
fn the_window_projects_the_party_and_routes_its_clicks() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let view = party(vec![row(9, true, 0)]);
    let mut w = PartyWindow::open(&mut tree, &view);
    w.layout(&mut tree);
    assert_eq!(w.rows.len(), 1);
    assert!(tree.rect(w.rows[0].bar).is_some_and(|r| r.w > 0.0));
    // A second player: the rows rebuild.
    let two = party(vec![row(9, true, 0), row(4, false, 0)]);
    w.update(&mut tree, &two);
    w.layout(&mut tree);
    assert_eq!(w.rows.len(), 2);
    let [kick, leave, search] = w.buttons;
    assert!(tree.visible(leave));
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(search)),
        PartyNotify::Action(PartyAction::Search)
    );
    // Nothing selected, Kick does nothing.
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(kick)),
        PartyNotify::Consumed
    );
    // The local ready button opens the menu; the other row has none, its
    // bar a tick once it signals.
    let mine = w.rows[0].ready.expect("the local button");
    assert_eq!(w.rows[1].ready, None);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(mine)),
        PartyNotify::Consumed
    );
    let menu = tree.popup_of(mine).expect("the menu");
    let other = w.rows[1].bar;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(other)),
        PartyNotify::Pass(Notify::Activated(other))
    );
    let mut signalled = two.clone();
    signalled.players[1].ready = true;
    w.update(&mut tree, &signalled);
    let tick = |tree: &mut Tree, id| tree.control_mut::<MemberBar>(id).map(|b| b.tick());
    assert_eq!(tick(&mut tree, w.rows[1].bar), Some(true));
    assert_eq!(tick(&mut tree, w.rows[0].bar), Some(false));
    // A dismissed menu (no row picked) is consumed and closed.
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(menu)),
        PartyNotify::Consumed
    );
    assert!(tree.popup_of(mine).is_none());
    w.close(&mut tree);
}

/// A pet joins list 3 whatever its class; without pet data a minion or a spirit
/// gets no row; anything else joins list 4. Fails when the class test is
/// dropped (a minion to Allies).
#[test]
fn a_team_agent_joins_pets_allies_or_nothing() {
    use allies::{MINION, SPIRIT, Section, section};
    assert_eq!(section(true, MINION), Some(Section::Pets));
    assert_eq!(section(false, 0), Some(Section::Allies));
    assert_eq!(section(false, 0x30), Some(Section::Allies));
    assert_eq!(section(false, MINION), None);
    assert_eq!(section(false, SPIRIT | 0x30), None);
    assert_eq!(Section::Pets.header(), 0xca96);
    assert_eq!(Section::Allies.header(), 0xdcef);
}

/// Lists 3 and 4 after the henchmen and before the sent invitations, each
/// header first; an empty list takes no room, a collapsed one keeps only its
/// header. Fails with the sections after the sent invitations, or a collapsed
/// list's bars kept.
#[test]
fn the_pets_and_allies_stack_under_their_headers_after_the_henchmen() {
    let shape = Shape {
        rows: vec![mine(0, false)],
        henchmen: 2,
        sections: [1, 2],
        sent: 1,
        ..Shape::default()
    };
    let client = Rect::new(0.0, 0.0, 300.0, 600.0);
    let l = layout(client, &shape);
    let hench_end = l.henchmen.last().map(|r| r.y + r.h).expect("henchmen");
    let [pets, allies] = &l.sections;
    let pets_header = pets.header.expect("pets header");
    assert_eq!(pets_header.y, hench_end);
    assert_eq!(pets_header.h, HEADER_H);
    assert_eq!(pets.bars[0].y, pets_header.y + HEADER_H);
    let allies_header = allies.header.expect("allies header");
    assert_eq!(allies_header.y, pets.bars[0].y + bar::BAR_HEIGHT);
    assert_eq!(allies.bars.len(), 2);
    let allies_end = allies.bars[1].y + allies.bars[1].h;
    assert_eq!(l.sent[0].y, allies_end);
    // No pets: no header, the allies move up.
    let no_pets = Shape {
        sections: [0, 2],
        ..shape.clone()
    };
    let l = layout(client, &no_pets);
    assert_eq!(l.sections[0], SectionLayout::default());
    assert_eq!(l.sections[1].header.map(|r| r.y), Some(hench_end));
    // The allies collapsed: the header alone.
    let closed = Shape {
        closed: [false, true],
        ..shape
    };
    let l = layout(client, &closed);
    assert!(l.sections[1].bars.is_empty(), "the allies list is closed");
    let header = l.sections[1].header.expect("the header stays");
    assert_eq!(l.sent[0].y, header.y + HEADER_H);
    assert_eq!(
        roster_height(&closed, HEADER_H) + 2.0 * bar::BAR_HEIGHT,
        roster_height(
            &Shape {
                closed: [false; 2],
                ..closed.clone()
            },
            HEADER_H,
        )
    );
}

/// A section's header shows once its list has a row; a press on it hides the list
/// (the header shows closed), another shows it; the rows stay out of the title's
/// count. Fails with the header always shown, the press not handled (passed on) or
/// the window not sized by the press.
#[test]
fn a_section_header_shows_with_its_rows_and_collapses_them() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let alone = party(vec![row(9, true, 0)]);
    let mut w = PartyWindow::open(&mut tree, &alone);
    w.layout(&mut tree);
    let [pets, allies] = [w.sections[0].header, w.sections[1].header];
    assert!(!tree.visible(pets) && !tree.visible(allies), "no rows yet");
    let with = PartyView {
        sections: [Vec::new(), vec![bar(3), bar(4)]],
        ..alone.clone()
    };
    assert_eq!(with.count(), alone.count());
    w.update(&mut tree, &with);
    w.layout(&mut tree);
    assert!(!tree.visible(pets));
    assert!(tree.visible(allies));
    let rows = w.sections[1].bars.clone();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|&id| tree.visible(id)));
    let height = |tree: &Tree, w: &PartyWindow| tree.rect(w.window).expect("window").h;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(allies)),
        PartyNotify::Consumed
    );
    let shut = height(&tree, &w);
    assert!(rows.iter().all(|&id| !tree.visible(id)));
    assert_eq!(
        tree.control_mut::<GroupHeader>(allies).map(|h| h.open),
        Some(false)
    );
    // An update keeps the collapse.
    w.update(&mut tree, &with);
    assert!(w.sections[1].bars.iter().all(|&id| !tree.visible(id)));
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(allies)),
        PartyNotify::Consumed
    );
    assert!(w.sections[1].bars.iter().all(|&id| tree.visible(id)));
    // The window is as much taller as the open list needs.
    let open = height(&tree, &w);
    assert!(open > shut, "{open} open, {shut} shut");
    let (content, view) = roster_fit(&tree, &w);
    assert!(view >= content, "{view} for {content}");
    w.notify(&mut tree, Notify::Activated(allies));
    assert_eq!(height(&tree, &w), shut);
    // The last row gone: the header hides.
    w.update(&mut tree, &alone);
    assert!(!tree.visible(allies));
    w.close(&mut tree);
}

/// With "Tick is a toggle" a click on the local ready button
/// flips the tick (`PartyMgr::Tick(!GetIsPlayerTicked())`) and opens no
/// menu; off, it opens the menu and sends nothing.
#[test]
fn tick_is_a_toggle_flips_the_tick_instead_of_the_menu() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let view = party(vec![row(9, true, 0)]);
    let mut w = PartyWindow::open(&mut tree, &view);
    w.layout(&mut tree);
    let mine = w.rows[0].ready.expect("the local button");
    w.set_tick_toggle(true);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(mine)),
        PartyNotify::Action(PartyAction::Ready(true))
    );
    assert!(tree.popup_of(mine).is_none(), "no menu");
    let mut ticked = view.clone();
    ticked.players[0].ready = true;
    w.update(&mut tree, &ticked);
    let mine = w.rows[0].ready.expect("the local button");
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(mine)),
        PartyNotify::Action(PartyAction::Ready(false))
    );
    w.set_tick_toggle(false);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(mine)),
        PartyNotify::Consumed
    );
    assert!(tree.popup_of(mine).is_some(), "the menu");
    w.close(&mut tree);
}

/// The local row's commander buttons carry their heroes' numbers 1, 2, a press
/// asks for the hero's commander panel, and a button is checked while that
/// panel is open. Fails when the number counts from 0 (no `+ 1`).
#[test]
fn the_hero_buttons_number_their_heroes_and_open_their_panels() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let mut me = row(9, true, 2);
    me.heroes[0].agent = Some(31);
    me.heroes[1].agent = Some(32);
    let view = party(vec![me]);
    let mut w = PartyWindow::open(&mut tree, &view);
    w.update(&mut tree, &view);
    w.layout(&mut tree);
    let buttons = w.rows[0].commanders.clone();
    assert_eq!(buttons.len(), 2);
    let number = |tree: &mut Tree, id| {
        tree.control_mut::<commander::CommanderButton>(id)
            .and_then(|b| b.number())
    };
    assert_eq!(number(&mut tree, buttons[0]), Some(1));
    assert_eq!(number(&mut tree, buttons[1]), Some(2));
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(buttons[1])),
        PartyNotify::Action(PartyAction::HeroCommander(32))
    );
    w.set_commanders_open(&mut tree, &|agent| agent == 31);
    let checked = |tree: &mut Tree, id| {
        tree.control_mut::<commander::CommanderButton>(id)
            .is_some_and(|b| b.checked)
    };
    assert!(checked(&mut tree, buttons[0]));
    assert!(!checked(&mut tree, buttons[1]));
    w.close(&mut tree);
}

/// The team agent frame's pet button: a pets row with a number shows it at the
/// row's left, the bar filling the rest; it carries the number, a press asks
/// for the pet's panel, it is checked while that panel is open; a row with no
/// number has none. Fails with the button on the allies' rows, or the bar left
/// at full width.
#[test]
fn the_pet_buttons_number_their_pets_and_open_their_panels() {
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let alone = party(vec![row(9, true, 0)]);
    let pet = |agent| BarView {
        agent: Some(agent),
        ..bar(2)
    };
    let view = PartyView {
        sections: [vec![pet(40), pet(41)], vec![pet(50)]],
        pet_numbers: vec![Some(3), None],
        ..alone
    };
    let mut w = PartyWindow::open(&mut tree, &view);
    w.update(&mut tree, &view);
    w.layout(&mut tree);
    let buttons = w.sections[0].buttons.clone();
    assert_eq!(buttons.len(), 2);
    assert!(buttons[1].is_none(), "no number, no button");
    assert!(w.sections[1].buttons.iter().all(Option::is_none));
    let button = buttons[0].unwrap();
    let number = tree
        .control_mut::<commander::CommanderButton>(button)
        .and_then(|b| b.number());
    assert_eq!(number, Some(3));
    let (b, r) = (
        tree.rect(button).unwrap(),
        tree.rect(w.sections[0].bars[0]).unwrap(),
    );
    let plain = tree.rect(w.sections[0].bars[1]).unwrap();
    assert_eq!(b.x, 0.0);
    assert_eq!(r.x, b.w);
    assert_eq!(r.w + b.w, plain.w);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(button)),
        PartyNotify::Action(PartyAction::PetCommander(40))
    );
    w.set_pets_open(&mut tree, &|agent| agent == 40);
    assert!(
        tree.control_mut::<commander::CommanderButton>(button)
            .is_some_and(|b| b.checked)
    );
    w.close(&mut tree);
}

/// In an outpost a press (or the target) on a roster bar
/// selects that member; Kick follows who may be kicked (a hero by its owner
/// only, another player or a henchman by the leader, never oneself) and sends
/// that member's kick; outside an outpost a press selects no member. Fails when
/// `select_member` does not store the selection (or the Kick button's enable is
/// left at the invitation rule).
#[test]
fn a_selected_member_is_kicked_by_the_kick_button() {
    use super::MemberSelection;
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let with = |agent: u32, b: BarView| BarView {
        agent: Some(agent),
        ..b
    };
    let mut me = row(9, true, 1);
    me.bar.agent = Some(90);
    me.heroes[0].agent = Some(91);
    let mut other = row(4, false, 1);
    other.bar.agent = Some(40);
    other.heroes[0].agent = Some(41);
    let mut view = party(vec![me, other]);
    view.henchmen = vec![with(70, bar(7))];
    let mut w = PartyWindow::open(&mut tree, &view);
    let [kick, ..] = w.buttons;
    let press = |w: &mut PartyWindow, tree: &mut Tree, agent| {
        w.select_member(tree, agent);
        (
            w.member_selected(),
            tree.is_enabled(kick),
            w.notify(tree, Notify::Activated(kick)),
        )
    };
    let kicked = |m| PartyNotify::Action(PartyAction::Kick(m));
    // The leader (first row is me): the own hero, the other player, the
    // henchman; never oneself; the other player's hero is theirs to kick.
    let hero = MemberSelection::Hero {
        agent: 91,
        owner: 9,
    };
    assert_eq!(
        press(&mut w, &mut tree, 91),
        (Some(hero), true, kicked(hero))
    );
    let player = MemberSelection::Player(4);
    assert_eq!(
        press(&mut w, &mut tree, 40),
        (Some(player), true, kicked(player))
    );
    let hench = MemberSelection::Henchman(70);
    assert_eq!(
        press(&mut w, &mut tree, 70),
        (Some(hench), true, kicked(hench))
    );
    let theirs = MemberSelection::Hero {
        agent: 41,
        owner: 4,
    };
    assert_eq!(
        press(&mut w, &mut tree, 41),
        (Some(theirs), false, PartyNotify::Consumed)
    );
    assert_eq!(
        press(&mut w, &mut tree, 90),
        (
            Some(MemberSelection::Player(9)),
            false,
            PartyNotify::Consumed
        )
    );
    // The target on a member selects it too; a stranger leaves the selection.
    w.set_selected(&mut tree, Some(70));
    assert_eq!(w.member_selected(), Some(hench));
    w.set_selected(&mut tree, Some(1234));
    assert_eq!(w.member_selected(), Some(hench));
    // The stranger joins, still the target: the new row is the selection. A later
    // update leaves another selection alone.
    let mut joined = view.clone();
    joined.players[1].heroes[0].agent = Some(1234);
    w.update(&mut tree, &joined);
    let new = MemberSelection::Hero {
        agent: 1234,
        owner: 4,
    };
    assert_eq!(w.member_selected(), Some(new));
    w.select_member(&mut tree, 70);
    w.update(&mut tree, &joined);
    assert_eq!(w.member_selected(), Some(hench));
    // Not the leader: only one's own hero.
    let mut led = view.clone();
    led.leader = Some(false);
    w.update(&mut tree, &led);
    assert!(!press(&mut w, &mut tree, 70).1);
    assert_eq!(
        press(&mut w, &mut tree, 91),
        (Some(hero), true, kicked(hero))
    );
    // A member gone from the roster is no longer selected.
    led.henchmen.clear();
    w.select_member(&mut tree, 70);
    w.update(&mut tree, &led);
    assert_eq!(w.member_selected(), None);
    // Outside an outpost a press selects no member.
    let mut out = led.clone();
    out.signals = false;
    w.update(&mut tree, &out);
    w.select_member(&mut tree, 40);
    assert_eq!(w.member_selected(), None);
}

/// "+" reads the typed name and leaves it in the edit; a refused invite keeps
/// the text to correct. Fails when the read clears the edit.
#[test]
fn the_invite_press_keeps_the_typed_name() {
    use crate::game::widgets::edit_box::EditBox;
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let mut w = PartyWindow::open(&mut tree, &party(vec![row(9, true, 0)]));
    let name: Vec<u16> = "Nobody Here".encode_utf16().collect();
    let edit = w.invite_edit;
    assert!(
        tree.control_mut::<EditBox>(edit)
            .is_some_and(|e| e.set_text(&name))
    );
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(w.invite_button)),
        PartyNotify::Action(PartyAction::Invite)
    );
    assert_eq!(w.take_invite(&mut tree), name);
    assert_eq!(w.take_invite(&mut tree), name, "still there");
}

/// Where parties cannot form (a `PvP` outpost) the window is "Party Members"
/// (`0x4b7`) with no invite row, Kick, Leave, Search or hard mode; the members
/// stay. Fails when the title ignores `can_form`.
#[test]
fn no_formation_where_parties_cannot_form() {
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let view = PartyView {
        can_form: false,
        hard_mode: Some(false),
        ..party(vec![row(9, true, 0), row(4, false, 0)])
    };
    assert_eq!(super::title(&view), StringKey::Id(0x4b7));
    let w = PartyWindow::open(&mut tree, &view);
    w.layout(&mut tree);
    let [kick, leave, search] = w.buttons;
    for id in [kick, leave, search, w.invite_button, w.invite_edit] {
        assert!(!tree.visible(id), "{id:?}");
    }
    assert!(w.hard_mode.iter().all(|&id| !tree.visible(id)));
    assert_eq!(w.rows.len(), 2);
    let shape = Shape::of(&view);
    let [_, manage] = native_heights(&shape, RowHeights::DEFAULT);
    assert_eq!(manage, roster_height(&shape, HEADER_H), "no invite row");
}

/// In an explorable (instance type 1) the window has the roster alone, titled
/// `0x4b7`. The same window updated outpost → explorable hides every formation
/// control and takes the roster-only height; back in an outpost they show and
/// the height grows again, with the member count unchanged both times (so a
/// count change is not the only re-size).
#[test]
fn zoning_between_an_outpost_and_an_explorable_rebuilds_the_formation() {
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let outpost = PartyView {
        hard_mode: Some(false),
        ..party(vec![row(9, true, 0)])
    };
    let explorable = PartyView {
        explorable: true,
        signals: false,
        ..outpost.clone()
    };
    assert_eq!(super::title(&explorable), StringKey::Id(0x4b7));
    let mut w = PartyWindow::open(&mut tree, &outpost);
    w.layout(&mut tree);
    let [kick, _, search] = w.buttons;
    let window = w.window;
    let height = |tree: &Tree| tree.rect(window).map_or_default(|r| r.h);
    let tall = height(&tree);
    assert!(tree.visible(search) && tree.visible(w.invite_edit));
    w.update(&mut tree, &explorable);
    w.layout(&mut tree);
    for id in [kick, search, w.invite_button, w.invite_edit, w.mission] {
        assert!(!tree.visible(id), "{id:?} in an explorable");
    }
    assert!(w.hard_mode.iter().all(|&id| !tree.visible(id)));
    assert_eq!(w.rows.len(), 1, "the member stays");
    let short = height(&tree);
    assert!(short < tall, "the roster-only height: {short} < {tall}");
    w.update(&mut tree, &outpost);
    w.layout(&mut tree);
    assert!(tree.visible(search) && tree.visible(w.invite_edit) && tree.visible(kick));
    assert_eq!(height(&tree), tall, "the formation's height again");
}

/// The client restores preference window `0x4c` with no height, so the height
/// is always the content's. A saved row adopted later (the account's layout, a
/// re-scale) moves the window but keeps that height, not the row's own (a short
/// row would hide the roster under the invite row and the buttons).
#[test]
fn a_saved_row_moves_the_window_but_keeps_its_content_height() {
    use crate::game::layout::{self, LayoutFile};
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let view = party(vec![row(9, true, 0), row(4, false, 0)]);
    let w = PartyWindow::open(&mut tree, &view);
    tree.set_window_key(w.window, super::WINDOW_KEY);
    let before = tree.rect(w.window).expect("placed");
    let mut file = LayoutFile::default();
    let saved = Rect::new(40.0, 60.0, before.w, 50.0);
    file.rows.insert(
        super::WINDOW_KEY,
        layout::to_placement(saved, [1280.0, 720.0], false),
    );
    tree.apply_placements(&file);
    let after = tree.rect(w.window).expect("placed");
    assert_eq!((after.x, after.y), (saved.x, saved.y), "the row's place");
    assert_eq!(after.h, before.h, "the content's height, not the row's 50");
}

/// The mobile interface's place caps the list's height (the buttons stand
/// under it), but never below the window's least height, where the fixed
/// rows would lie over each other; off, the height is the content's.
///
/// Fails without the cap (the first height) or without its floor (the second).
#[test]
fn the_mobile_interface_caps_the_list_at_its_place() {
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let view = party((1..=8).map(|n| row(n, false, 0)).collect());
    let mut w = PartyWindow::open(&mut tree, &view);
    tree.set_window_key(w.window, super::WINDOW_KEY);
    w.layout(&mut tree);
    let own = tree.rect(w.window).expect("placed").h;
    let mut height = |h: f32| {
        let at = Rect::new(900.0, 10.0, 220.0, h);
        tree.set_mobile_places(&[(super::WINDOW_KEY, at)]);
        w.relayout_if_resized(&mut tree);
        tree.rect(w.window).expect("placed").h
    };
    assert_eq!(height(own - 20.0), own - 20.0, "capped");
    let least = height(10.0);
    assert!(least > 100.0 && least < own - 20.0, "{least} of {own}");
    assert_eq!(height(own + 50.0), own, "the content's");
}

/// A team-mode bar (an observed party's) fills a status record's health in the
/// team colour, whatever the status's skin or cap; no agent → 7; dead → 0; the
/// placeholder and a bar outside team mode keep the plain fill. Fails with the
/// plain bar for every row.
#[test]
fn a_team_mode_bar_fills_in_its_team_colour() {
    let stat = |fraction, status| BarFill::Stat {
        fraction,
        status,
        combo: 0,
    };
    let poisoned = stat(0.6, status::POISONED | status::DEEP_WOUND);
    assert_eq!(bar::team_fill(poisoned, Some(2), Some(9)), Some((0.6, 2)));
    assert_eq!(bar::team_fill(poisoned, Some(2), None), Some((0.6, 7)));
    assert_eq!(
        bar::team_fill(stat(0.6, status::DEAD), Some(1), Some(9)),
        Some((0.0, 1))
    );
    assert_eq!(bar::team_fill(BarFill::Placeholder, Some(1), Some(9)), None);
    assert_eq!(bar::team_fill(poisoned, None, Some(9)), None);
    let bar = bar::MemberBar::new(poisoned, None, StringKey::Id(1)).team_coloured(3);
    assert_eq!(bar.team_colour(), Some(3));
}

/// The allies section's bars by agent (not the pets'),
/// for the Skill Monitor's `show_non_party_members`.
#[test]
fn the_ally_bars_are_the_allies_sections_alone() {
    let mut view = super::demo_allies_view();
    view.sections[0][0].agent = Some(70);
    view.sections[1][0].agent = Some(71);
    view.sections[1][1].agent = Some(72);
    let mut tree = crate::game::test_support::stepped_tree([1280, 720]);
    let w = PartyWindow::open(&mut tree, &view);
    let agents: Vec<u32> = w
        .ally_bar_rects(&mut tree)
        .iter()
        .map(|&(a, _)| a)
        .collect();
    assert_eq!(agents, vec![71, 72], "allies only, in order");
}

/// GWToolbox's "Restore the legacy Enter Mission
/// button when party leadership changes" works around the client building
/// the button only with the party window; Eden's follows the leadership on
/// each update, so a player who becomes leader has it at once (the switch
/// has no meaning here). Fails when the button is kept from the window's first
/// build.
#[test]
fn a_new_leader_gets_the_enter_mission_button_at_once() {
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let member = PartyView {
        leader: Some(false),
        mission: Some(super::text::ENTER_MISSION),
        ..party(vec![row(4, false, 0), row(9, true, 0)])
    };
    let mut w = PartyWindow::open(&mut tree, &member);
    w.layout(&mut tree);
    assert!(!tree.visible(w.mission), "a member has no button");
    let leader = PartyView {
        leader: Some(true),
        ..member.clone()
    };
    w.update(&mut tree, &leader);
    w.layout(&mut tree);
    assert!(tree.visible(w.mission), "the new leader has it");
    let size = |id| tree.rect(id).map(|r| [r.w, r.h]);
    assert_eq!(size(w.mission), Some(BUTTON_SIZE), "as low as the others");
    assert_eq!(size(w.mission), size(w.buttons[2]));
    let mut skin = |id| tree.control_mut::<Button>(id).map(|b| b.skin());
    assert_eq!(skin(w.mission), Some(ButtonSkin::Check));
    assert_eq!(skin(w.mission), skin(w.buttons[2]), "and with their look");
}

/// The mission button's order: locked → Cancel, then the mission selector's
/// "Select Mission" (on a battle selector type too), then the rest; a guild
/// hall's is "Guild Battle", the hero battle selector has none.
///
/// Fails when the battle selector is tested before the selector flag.
#[test]
fn the_mission_selector_is_select_mission() {
    let select = mission::FLAG_SELECT;
    assert_eq!(mission_label(0, select, false), Some(text::SELECT_MISSION));
    assert_eq!(mission_label(4, select, false), Some(text::SELECT_MISSION));
    assert_eq!(mission_label(0, select, true), Some(text::CANCEL));
    assert_eq!(mission_label(4, 0, false), Some(text::GUILD_BATTLE));
    assert_eq!(mission_label(4, 0, true), Some(text::CANCEL));
    assert_eq!(mission_label(4, mission::FLAG_NO_READY, false), None);
    assert_eq!(mission_label(0xf, 0, false), None);
    assert_eq!(mission_label(0, 0, false), Some(text::ENTER_MISSION));
}

/// The window at the Normal size, opened for `view`.
fn opened(view: &PartyView) -> (Tree, PartyWindow) {
    let mut tree = crate::game::test_support::tree([1280, 720]);
    let mut w = PartyWindow::open(&mut tree, view);
    w.relayout_if_resized(&mut tree);
    (tree, w)
}

/// The roster's content against its view: `(content, view height)`.
fn roster_fit(tree: &Tree, w: &PartyWindow) -> (Unit, Unit) {
    let view = tree.rect(w.view).expect("the roster view");
    (roster_height(&w.shape, RowHeights::on(tree).header), view.h)
}

/// A window opened before its hero picker arrives must not keep the smaller
/// height (the one-member roster would scroll). The picker (or a hero, or a
/// fixed control) coming re-sizes the window to its native height, as the
/// client's window is sized with them in place. Fails without the re-size: the
/// picker's height is cut (content > view).
#[test]
fn a_hero_picker_that_arrives_after_opening_re_sizes_the_window() {
    let before = PartyView {
        can_add_heroes: false,
        ..party(vec![row(9, true, 0)])
    };
    let (mut tree, mut w) = opened(&before);
    let after = party(vec![row(9, true, 0)]);
    w.update(&mut tree, &after);
    w.relayout_if_resized(&mut tree);
    let shape = Shape::of(&after);
    let rows = RowHeights::on(&tree);
    let r = tree.rect(w.window).expect("window");
    assert_eq!(r.h, window_height(&shape, rows, border_height()));
    let (content, view) = roster_fit(&tree, &w);
    assert!(content <= view, "the roster scrolls: {content} > {view}");
    // The second invite height is room under the picker.
    assert!(view - content >= rows.invite(), "{view} - {content}");
}

/// Every control the window shows, by its place in the window, the roster's
/// own (the rows, the hero picker, the sent invitations) cut by its view.
fn shown_controls(tree: &Tree, w: &PartyWindow) -> Vec<(&'static str, Rect)> {
    let view = tree.rect(w.view).expect("the roster view");
    let mut out = Vec::new();
    let named = [
        ("kick", w.buttons[0]),
        ("leave", w.buttons[1]),
        ("search", w.buttons[2]),
        ("invite button", w.invite_button),
        ("invite edit", w.invite_edit),
        ("gap", w.gap),
        ("accept", w.answer[0]),
        ("decline", w.answer[1]),
    ];
    let received = w.received.iter().map(|&id| ("received", id));
    for (name, id) in named.into_iter().chain(received) {
        if tree.visible(id) {
            out.push((name, tree.rect(id).expect("placed")));
        }
    }
    let row = &w.rows[0];
    let inner = [
        ("ready", row.ready),
        ("bar", Some(row.bar)),
        ("picker", row.picker),
    ];
    let sent = w.sent.iter().map(|&id| ("sent", Some(id)));
    for (name, id) in inner.into_iter().chain(sent) {
        let Some(id) = id else { continue };
        let r = tree.rect(id).expect("placed");
        assert!(r.y + r.h <= view.h, "{name} is cut: {r:?} in {view:?}");
        out.push((name, Rect::new(view.x + r.x, view.y + r.y, r.w, r.h)));
    }
    out
}

/// One player with an invitation shows every control, none over another and all
/// inside the window, whether the invitation was there when the window opened
/// or arrives later, a second or a sent one too; when they go the window has
/// its first height again.
///
/// Fails when the invitations are left out of what re-sizes the window, also
/// the received ones alone or the sent ones alone.
#[test]
fn an_invitation_makes_the_window_taller_and_hides_nothing() {
    let invite = |party| InviteView {
        party,
        name: Some(StringKey::Id(3)),
        tag: None,
        count: 7,
    };
    let with = |sent: &[u32], received: &[u32]| PartyView {
        invites: Invites {
            sent: sent.iter().copied().map(invite).collect(),
            received: received.iter().copied().map(invite).collect(),
        },
        ..party(vec![row(9, true, 0)])
    };
    let none = with(&[], &[]);
    let check = |tree: &Tree, w: &PartyWindow, what: &str| {
        let window = tree.rect(w.window).expect("window");
        let all = shown_controls(tree, w);
        for name in ["ready", "picker", "invite edit", "kick"] {
            assert!(all.iter().any(|&(n, _)| n == name), "{what}: no {name}");
        }
        for (i, (name, r)) in all.iter().enumerate() {
            assert!(r.h > 0.0 && r.w > 0.0, "{what}: {name} has no size");
            assert!(
                r.y >= 0.0 && r.y + r.h <= window.h && r.x + r.w <= window.w,
                "{what}: {name} {r:?} leaves the window {window:?}"
            );
            for (other, o) in &all[i + 1..] {
                let apart =
                    r.x + r.w <= o.x || o.x + o.w <= r.x || r.y + r.h <= o.y || o.y + o.h <= r.y;
                assert!(apart, "{what}: {name} {r:?} over {other} {o:?}");
            }
        }
        (window.h, all.len())
    };
    let (mut tree, mut w) = opened(&none);
    let first = check(&tree, &w, "no invitation");
    let mut height = first.0;
    for (what, sent, received) in [
        ("one arrives", &[][..], &[13][..]),
        ("a second", &[], &[13, 14]),
        ("one sent", &[16], &[13, 14]),
    ] {
        let view = with(sent, received);
        w.update(&mut tree, &view);
        w.layout(&mut tree);
        let (now, shown) = check(&tree, &w, what);
        assert!(now > height, "{what}: {now} after {height}");
        height = now;
        let (tree, w) = opened(&view);
        assert_eq!(check(&tree, &w, "opened with it"), (now, shown), "{what}");
    }
    for (what, sent, received) in [
        ("the sent one goes", &[][..], &[13, 14][..]),
        ("one goes", &[], &[14]),
        ("the last goes", &[], &[]),
    ] {
        w.update(&mut tree, &with(sent, received));
        w.layout(&mut tree);
        let (now, _) = check(&tree, &w, what);
        assert!(now < height, "{what}: {now} after {height}");
        height = now;
    }
    assert_eq!(check(&tree, &w, "none left"), first);
}

/// A full party offers neither "Add a Hero" nor the invite row: the row's place
/// goes to the roster and the window is as much shorter; they come back with
/// the room. The leader's lock takes the invite row alone.
///
/// Fails when the row's own flag is ignored by the height, by the places, by
/// what is shown or by what re-sizes the window.
#[test]
fn a_party_without_room_offers_no_hero_and_no_invitation() {
    let room = PartyView {
        henchmen: vec![bar(3), bar(4), bar(5)],
        ..party(vec![row(9, true, 0), row(4, false, 0)])
    };
    let no_invite = PartyView {
        can_invite: false,
        ..room.clone()
    };
    let full = PartyView {
        can_add_heroes: false,
        ..no_invite.clone()
    };
    let names = |tree: &Tree, w: &PartyWindow| -> Vec<&str> {
        shown_controls(tree, w).iter().map(|c| c.0).collect()
    };
    let (mut tree, mut w) = opened(&room);
    let height = |tree: &Tree, w: &PartyWindow| tree.rect(w.window).expect("window").h;
    let before = (height(&tree, &w), names(&tree, &w));
    for name in ["picker", "invite button", "invite edit"] {
        assert!(before.1.contains(&name), "{name}");
    }
    // The row alone: the height counts it twice, as the client does.
    w.update(&mut tree, &no_invite);
    w.layout(&mut tree);
    let row = INVITE_GAP + 2.0 * RowHeights::on(&tree).invite();
    assert_eq!(height(&tree, &w), before.0 - row, "without the row");
    w.update(&mut tree, &full);
    w.layout(&mut tree);
    let kept = ["kick", "leave", "search", "ready", "bar"];
    assert_eq!(names(&tree, &w), kept);
    let kick = tree.rect(w.buttons[0]).expect("kick");
    let view = tree.rect(w.view).expect("view");
    assert_eq!(view.y + view.h, kick.y, "the roster has the row's place");
    let now = height(&tree, &w);
    assert!(now < before.0 - row, "{now} after {}", before.0);
    let (tree_full, w_full) = opened(&full);
    assert_eq!(height(&tree_full, &w_full), now, "opened full");
    w.update(&mut tree, &room);
    w.layout(&mut tree);
    assert_eq!((height(&tree, &w), names(&tree, &w)), before);
    let locked = PartyView {
        locked: true,
        ..room
    };
    assert!(!locked.shows_invite());
}

/// Another player's name starts past the tick's room whether they signal or
/// not, the own row's and a henchman's at the bar's left; outside an outpost
/// no bar has the room.
///
/// Fails with the room only while the tick shows, or the name's inset from the
/// bar's border alone.
#[test]
fn other_players_names_leave_room_for_the_tick() {
    let mut signalling = row(5, false, 0);
    signalling.ready = true;
    let outpost = PartyView {
        henchmen: vec![bar(3)],
        ..party(vec![row(9, true, 0), row(4, false, 0), signalling])
    };
    let elsewhere = PartyView {
        signals: false,
        ..outpost.clone()
    };
    let r = Rect::new(10.0, 0.0, 200.0, bar::BAR_HEIGHT);
    let lefts = |view: &PartyView| -> Vec<Unit> {
        let (mut tree, w) = opened(view);
        let bars: Vec<_> = w.rows.iter().map(|r| r.bar).chain(w.henchmen).collect();
        bars.into_iter()
            .map(|id| {
                let b = tree.control_mut::<bar::MemberBar>(id).expect("a bar");
                b.labels_left(r) - r.x
            })
            .collect()
    };
    let plain = lefts(&elsewhere)[0];
    assert_eq!(plain, 3.0 + 2.0, "both trims without a tick");
    assert_eq!(lefts(&elsewhere), [plain; 4]);
    let past = 3.0 + ready::TICK_SIZE + 2.0;
    assert!(past > plain);
    assert_eq!(lefts(&outpost), [plain, past, past, plain]);
}

/// The first received invitation is the selected one: its labels are cream,
/// the others' light grey.
#[test]
fn the_selected_invitation_is_cream() {
    let invite = |party| InviteView {
        party,
        name: Some(StringKey::Id(3)),
        tag: None,
        count: 7,
    };
    let (mut tree, w) = opened(&PartyView {
        invites: Invites {
            sent: Vec::new(),
            received: vec![invite(13), invite(14)],
        },
        ..party(vec![row(9, true, 0)])
    });
    let colours: Vec<_> = w
        .received
        .iter()
        .map(|&id| {
            tree.control_mut::<invite::InviteEntry>(id)
                .expect("an entry")
                .colour()
        })
        .collect();
    assert_eq!(colours, [invite::CHOSEN, invite::PLAIN]);
}

/// At the default size neither one member with the hero picker nor eight
/// players scroll (the client's window shows no bar for them).
#[test]
fn one_and_eight_member_parties_do_not_scroll_at_the_default_size() {
    let one = party(vec![row(9, true, 0)]);
    let eight = party((0..8).map(|i| row(10 + i, i == 0, 0)).collect());
    let heroes = party(vec![row(9, true, 7)]);
    for view in [one, eight, heroes] {
        let (tree, w) = opened(&view);
        let (content, height) = roster_fit(&tree, &w);
        assert!(
            content <= height,
            "{} rows scroll: {content} > {height}",
            view.players.len()
        );
    }
}

/// The roster's minion frame: only on the mobile interface in an explorable
/// area; its two lists 2 under the roster's lists, minions over spirits, each
/// header first; a header's press hides its list. Fails without the mobile gate
/// (the desktop window has the lists) or without the gap (the first header sits
/// on the last bar).
#[test]
fn the_mobile_roster_shows_its_minions_in_an_explorable() {
    use super::super::party_minions::Section as M;
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let view = PartyView {
        explorable: true,
        signals: false,
        can_add_heroes: false,
        minions: [vec![bar(20), bar(21)], vec![bar(22)]],
        ..party(vec![row(9, true, 0)])
    };
    let mut w = PartyWindow::open(&mut tree, &view);
    w.layout(&mut tree);
    assert!(w.minions.is_none(), "the desktop roster has none");
    tree.set_mobile_places(&[]);
    w.update(&mut tree, &view);
    w.layout(&mut tree);
    let frames = w.minions.as_ref().expect("child 10");
    let head = |s: M| s.of(frames).header;
    let [minions, spirits] = [head(M::Minions), head(M::Spirits)];
    assert!(tree.visible(minions) && tree.visible(spirits));
    let me = tree.rect(w.rows[0].bar).expect("the row");
    let first = tree.rect(minions).expect("placed");
    assert_eq!(first.y, me.y + me.h + MINIONS_GAP);
    let second = tree.rect(spirits).expect("placed");
    assert_eq!(second.y, first.y + first.h + 2.0 * bar::BAR_HEIGHT);
    let bars = M::Minions.of(frames).bars.clone();
    assert_eq!(bars.len(), 2);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(minions)),
        PartyNotify::Consumed
    );
    assert!(bars.iter().all(|&b| !tree.visible(b)));
    let outpost = PartyView {
        explorable: false,
        ..view
    };
    w.update(&mut tree, &outpost);
    assert!(w.minions.is_none(), "an outpost's roster has none");
}

/// A player who is not connected has the empty grey bar without dots and
/// the grey name, dead or selected or not; then dead, absent, selected. In an
/// outpost the bar still takes a press (the leader kicks the player there).
///
/// Fails on a wrong order in `label_colour`, `show` without `absent`, or a
/// wrong skin.
#[test]
fn a_bar_greys_in_the_order_of_the_states() {
    let stat = |status| BarFill::Stat {
        fraction: 0.5,
        status,
        combo: 0,
    };
    let colour = |fill, absent, selected: bool| {
        let row = BarView {
            fill,
            agent: Some(9),
            absent,
            ..bar(1)
        };
        let mut b = bar::MemberBar::of(&row);
        b.set_selected(selected.then_some(9));
        b.label_colour()
    };
    let gone = BarFill::NotConnected;
    assert_eq!(colour(gone, true, true), bar::LABEL_NOT_CONNECTED);
    assert_eq!(colour(stat(status::DEAD), true, true), bar::LABEL_DEAD);
    assert_eq!(colour(stat(0), true, true), bar::LABEL_ABSENT);
    assert_eq!(colour(stat(0), false, true), bar::LABEL_SELECTED);
    assert_eq!(colour(stat(0), false, false), [0xff; 4]);
    assert_eq!(health_skin(gone), (2, 0.0));
    assert_eq!(fill_source(2).map(|s| bar::FILL_ART[s]), Some(205_428));
    assert_eq!(bar::health_dots(gone), None);
    let row = |fill| BarView {
        fill,
        agent: Some(9),
        ..bar(1)
    };
    assert!(row(gone).takes_press(true), "an outpost");
    assert!(!row(gone).takes_press(false), "elsewhere");
    assert!(row(stat(0)).takes_press(false));
    // Back in the world: nothing of it stays.
    let mut b = bar::MemberBar::of(&row(gone));
    b.show(&row(stat(0)));
    assert_eq!(b.label_colour(), [0xff; 4]);
}
