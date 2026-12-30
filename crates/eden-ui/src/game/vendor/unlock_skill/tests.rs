use super::*;

impl UnlockSkillView {
    /// A skill page with a blank title and balance, no groups, card, cost or
    /// tabs.
    pub(in crate::game) fn empty() -> Self {
        let key = StringKey::Id(text::BLANK);
        Self {
            title: key,
            balance: key,
            profession: None,
            list_title: key,
            groups: Vec::new(),
            card: None,
            cost: None,
            buy_enabled: false,
            tabs: Vec::new(),
            active_tab: 0,
            item: None,
            hero: None,
            sort_method: eden_client::skills_window::grouping::sort::ATTRIBUTE,
            view_mode: ViewMode::List,
        }
    }
}

/// The page: help, half a line, the balance, 4, the buttons
/// 4 apart, 12; Exit then Buy at the bottom right, the cost over them
/// and 5 more; the list between.
#[test]
fn the_page_stacks_both_ways() {
    let r = page_layout(
        Rect::new(0.0, 0.0, 450.0, 400.0),
        30.0,
        14.0,
        10,
        32.0,
        24.0,
    );
    assert_eq!(r.help, Rect::new(0.0, 0.0, 450.0, 30.0));
    assert_eq!(r.balance, Rect::new(0.0, 37.0, 450.0, 14.0));
    assert_eq!(r.professions[0], Rect::new(0.0, 55.0, 32.0, 32.0));
    assert_eq!(r.professions[1].x, 36.0);
    assert_eq!(r.exit, Rect::new(350.0, 376.0, BUTTON_W, 24.0));
    assert_eq!(r.buy, Rect::new(250.0, 376.0, BUTTON_W, 24.0));
    assert_eq!(r.cost, Rect::new(0.0, 362.0, 450.0, 14.0));
    assert_eq!(r.list, Rect::new(0.0, 99.0, 450.0, 357.0 - 99.0));
}

/// The list shows a header per group and its rows; an unlocked row carries
/// "(Unlocked)" in place of its stats; a header press asks to toggle its group,
/// and a closed group lists no rows. Fails when rows are built without the
/// status.
#[test]
fn groups_list_their_rows_and_unlocked_rows_say_so() {
    use super::super::super::skills_window::SkillView;
    use eden_client::skillbar::SkillId;
    let mut t = crate::game::test_support::tree([1280, 800]);
    let row = |id: u32, status: Option<StringKey>| RowView {
        skill: SkillView {
            skill: SkillId(id),
            row: eden_client::skillbar::data::SkillRow::default(),
            energy: 0,
            icon: None,
            locked: false,
        },
        selected: false,
        status,
    };
    let unlocked = Some(StringKey::Id(0x388));
    let mut view = UnlockSkillView {
        groups: vec![
            GroupRows {
                key: 8,
                heading: StringKey::Id(0x1008),
                open: true,
                rows: vec![row(1, unlocked), row(3, None)],
            },
            GroupRows {
                key: 9,
                heading: StringKey::Id(0x1009),
                open: true,
                rows: vec![row(2, None)],
            },
        ],
        ..UnlockSkillView::empty()
    };
    let mut w = UnlockSkillWindow::open(&mut t, None, &view);
    let shape: Vec<ListItem> = w.rows.iter().map(|&(_, i)| i).collect();
    assert_eq!(
        shape,
        [
            ListItem::Group(8),
            ListItem::Row(1),
            ListItem::Row(3),
            ListItem::Group(9),
            ListItem::Row(2),
        ]
    );
    let status = |t: &mut Tree, w: &UnlockSkillWindow, k: usize| {
        t.control_mut::<SkillEntry>(w.rows[k].0)
            .and_then(|e| e.status())
    };
    assert_eq!(status(&mut t, &w, 1), unlocked);
    assert_eq!(status(&mut t, &w, 2), None);
    let header = w.rows[0].0;
    assert_eq!(
        w.notify(&mut t, Notify::Activated(header)),
        UnlockSkillNotify::ToggleGroup(8)
    );
    // The card shows the view's selection.
    let card = CardView {
        skill: view.groups[0].rows[0].skill,
        tag: unlocked,
        description: StringKey::Id(3),
    };
    view.card = Some(card);
    w.update(&mut t, &view);
    assert_eq!(
        t.control_mut::<SkillCard>(w.card).and_then(|c| c.view()),
        Some(card)
    );
    view.groups[0].open = false;
    w.update(&mut t, &view);
    let shape: Vec<ListItem> = w.rows.iter().map(|&(_, i)| i).collect();
    assert_eq!(
        shape,
        [ListItem::Group(8), ListItem::Group(9), ListItem::Row(2)]
    );
}

/// An empty group's header follows its open flag and heading, and a tab list
/// of the same length with another caption rebuilds the tab. Fails if both
/// are refreshed only on a change of shape or count.
#[test]
fn headers_and_tabs_follow_a_change_of_the_same_shape() {
    let mut t = crate::game::test_support::tree([1280, 800]);
    let mut view = UnlockSkillView {
        groups: vec![GroupRows {
            key: 8,
            heading: StringKey::Id(0x1008),
            open: true,
            rows: Vec::new(),
        }],
        ..UnlockSkillView::empty()
    };
    let mut w = UnlockSkillWindow::open(&mut t, None, &view);
    let header = w.rows[0].0;
    let tab = w.tabs[0];
    view.groups[0].open = false;
    view.groups[0].heading = StringKey::Id(0x1009);
    view.tabs = vec![0x42f];
    w.update(&mut t, &view);
    assert_eq!(w.rows[0].0, header, "the same shape keeps the header");
    let (open, heading) = t
        .control_mut::<GroupHeader>(header)
        .map(|h| {
            let key = match &h.name {
                LabelText::Client(slot) => Some(slot.key()),
                LabelText::Authored(_) | LabelText::Piece(_) => None,
            };
            (h.open, key)
        })
        .expect("the header");
    assert!(!open);
    assert_eq!(heading, Some(StringKey::Id(0x1009)));
    assert_eq!(w.tab_captions, [0x42f]);
    assert!(t.rect(tab).is_none(), "the old tab goes");
}

/// The Priest's three services draw three tabs,
/// Unlock Hero, Unlock Item, Unlock Skill (`0x8d6e`, `0x42f`, `0x435`),
/// side by side inside the tab row at s0 (Normal) and Level4, the skill
/// page's checked; a press on another asks for its page
/// (`Tab`) and un-checks until the host's view shows it. Fails with a single
/// tab.
#[test]
fn the_priest_draws_every_service_tab() {
    use super::super::super::{ScaleInputs, UiScale, UiScaleLevel};
    use eden_client::vendor::unlock_skill::{SERVICE, UNLOCK_HERO, UNLOCK_ITEM, tab_caption};
    let captions: Vec<u32> = [UNLOCK_HERO, UNLOCK_ITEM, SERVICE]
        .iter()
        .filter_map(|&s| tab_caption(s))
        .collect();
    assert_eq!(captions, [0x8d6e, 0x42f, 0x435]);
    for level in [UiScaleLevel::Normal, UiScaleLevel::Level4] {
        let mut t = Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::stepped_heights(),
            [1280, 800],
        ));
        let mut w = UnlockSkillWindow::open(
            &mut t,
            None,
            &UnlockSkillView {
                tabs: captions.clone(),
                active_tab: 2,
                ..UnlockSkillView::empty()
            },
        );
        assert_eq!(w.tabs.len(), 3, "{level:?}");
        let frame = t.rect(w.window).expect("window");
        let body = w.body(&t).expect("body");
        // The strip starts `TAB_STRIP_X` in.
        let mut right = body.x + super::super::TAB_STRIP_X;
        for (i, &id) in w.tabs.clone().iter().enumerate() {
            let r = t.rect(id).expect("tab");
            assert!(r.w > 0.0 && r.h > 0.0, "{level:?} tab {i}: {r:?}");
            assert!(
                (r.x - right).abs() < 1e-3,
                "{level:?} tab {i} follows: {r:?}"
            );
            assert!(
                r.x + r.w <= body.x + body.w + 1e-3,
                "{level:?} tab {i}: {r:?}"
            );
            assert!(
                r.y >= 0.0 && r.y + r.h <= frame.h,
                "{level:?} tab {i}: {r:?}"
            );
            right = r.x + r.w;
            let checked = t.control_mut::<Tab>(id).is_some_and(|c| c.checked());
            assert_eq!(checked, i == 2, "{level:?} tab {i}");
        }
        let hero = w.tabs[0];
        if let Some(c) = t.control_mut::<Tab>(hero) {
            c.set_checked(true);
        }
        assert_eq!(
            w.notify(&mut t, Notify::CheckedOn(hero)),
            UnlockSkillNotify::Tab(0)
        );
        assert!(!t.control_mut::<Tab>(hero).is_some_and(|c| c.checked()));
    }
}

/// The trainer's page: Goodbye right of Buy at the bottom, the cost on them,
/// the list from the top to just over it. **Fails if** room is kept for the
/// Priest's help, balance or buttons.
#[test]
fn the_trainer_s_page_is_list_cost_and_buttons() {
    let r = trainer_layout(Rect::new(0.0, 0.0, 350.0, 510.0), 12.0, 24.0);
    assert_eq!(r.exit, Rect::new(250.0, 478.0, BUTTON_W, 32.0));
    assert_eq!(r.buy, Rect::new(150.0, 478.0, BUTTON_W, 32.0));
    assert_eq!(r.cost, Rect::new(0.0, 464.0, 350.0, 14.0));
    assert_eq!(r.list, Rect::new(0.0, 0.0, 350.0, 462.0));
}

/// The trainer's window hides the Priest's parts and shows its own cost line,
/// which follows the price; one tab draws no strip; a known row says so and an
/// unlocked one keeps its stats; Buy and Goodbye report. **Fails if** the
/// Priest's help shows, the cost line keeps the old price, or an unlocked
/// skill loses its costs.
#[test]
fn the_trainer_s_window_shows_the_cost_and_no_priest_parts() {
    use super::super::super::skills_window::SkillView;
    use eden_client::skillbar::SkillId;
    let mut t = crate::game::test_support::tree([1280, 800]);
    let row = |id: u32, status: u32| RowView {
        skill: SkillView {
            skill: SkillId(id),
            row: eden_client::skillbar::data::SkillRow::default(),
            energy: 0,
            icon: None,
            locked: false,
        },
        selected: id == 1,
        status: Some(StringKey::Id(status)),
    };
    let mut view = UnlockSkillView {
        groups: vec![GroupRows {
            key: 8,
            heading: StringKey::Id(0x1008),
            open: true,
            rows: vec![row(1, 0x387), row(2, 0x388)],
        }],
        tabs: vec![trainer_text::CAPTION],
        ..UnlockSkillView::empty()
    };
    let mut w = UnlockSkillWindow::open_trainer(&mut t, None, &view, Training::new(50, 1, 50));
    let line = w.training.expect("the cost line");
    assert!(t.visible(line));
    let hidden: Vec<FrameId> = [w.help, w.balance, w.cost]
        .into_iter()
        .chain(w.professions.iter().map(|&(_, id)| id))
        .collect();
    assert!(hidden.iter().all(|&id| !t.visible(id)));
    assert!(t.visible(w.list) && t.visible(w.buy));
    let status = |t: &mut Tree, id| t.control_mut::<SkillEntry>(id).and_then(|e| e.status());
    let (known, unlocked) = (w.rows[1].0, w.rows[2].0);
    assert_eq!(status(&mut t, known), Some(StringKey::Id(0x387)));
    assert_eq!(status(&mut t, unlocked), None);
    let (buy, exit) = (w.buy, w.exit);
    assert_eq!(
        w.notify(&mut t, Notify::Activated(buy)),
        UnlockSkillNotify::Consumed,
        "greyed"
    );
    view.buy_enabled = true;
    let dearer = Training::new(1_000, 0, 50);
    w.update_trainer(&mut t, &view, dearer);
    assert_eq!(
        t.control_mut::<CostLine>(line).map(|l| l.cost()),
        Some(dearer)
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(buy)),
        UnlockSkillNotify::Buy
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(exit)),
        UnlockSkillNotify::Exit
    );
}

/// The hovered entry names its skill, for the tip; a header names none.
/// **Fails if** the hover is not matched to the row.
#[test]
fn the_hovered_row_names_its_skill() {
    use super::super::super::GameInput;
    use super::super::super::skills_window::SkillView;
    use eden_client::skillbar::SkillId;
    let mut t = crate::game::test_support::tree([1280, 800]);
    let view = UnlockSkillView {
        groups: vec![GroupRows {
            key: 8,
            heading: StringKey::Id(0x1008),
            open: true,
            rows: vec![RowView {
                skill: SkillView {
                    skill: SkillId(7),
                    row: eden_client::skillbar::data::SkillRow::default(),
                    energy: 0,
                    icon: None,
                    locked: false,
                },
                selected: false,
                status: None,
            }],
        }],
        ..UnlockSkillView::empty()
    };
    let w = UnlockSkillWindow::open_trainer(&mut t, None, &view, Training::new(50, 1, 50));
    let over = |t: &mut Tree, k: usize| {
        let r = t.abs_rect(w.rows[k].0).expect("rect");
        t.input(GameInput::PointerMoved([r.x + r.w * 0.5, r.y + r.h * 0.5]));
        w.hovered_skill(t).map(|(s, _)| s)
    };
    assert_eq!(over(&mut t, 1), Some(SkillId(7)));
    assert_eq!(over(&mut t, 0), None);
}

/// The skill list carries the Skills window's sort and
/// view buttons at its top right (view rightmost, sort left of it, the
/// title left of both); a press on sort opens its menu under the button,
/// a pick there reports the method and closes it; the small-icon mode
/// lays the entries in a 44² grid. Fails without the buttons.
#[test]
#[allow(
    clippy::many_single_char_names,
    reason = "fixture tree, scale and rects"
)]
fn the_list_sorts_and_switches_views_as_the_skills_window() {
    use super::super::super::GameInput;
    use super::super::super::skills_window::SkillView;
    use eden_client::skillbar::SkillId;
    let mut t = crate::game::test_support::tree([1280, 800]);
    let row = |id: u32| RowView {
        skill: SkillView {
            skill: SkillId(id),
            row: eden_client::skillbar::data::SkillRow::default(),
            energy: 0,
            icon: None,
            locked: false,
        },
        selected: false,
        status: None,
    };
    let mut view = UnlockSkillView {
        groups: vec![GroupRows {
            key: 8,
            heading: StringKey::Id(0x1008),
            open: true,
            rows: vec![row(1), row(2), row(3)],
        }],
        ..UnlockSkillView::empty()
    };
    let mut w = UnlockSkillWindow::open(&mut t, None, &view);
    let (sort, view_button) = w.menu_buttons();
    let abs = |t: &Tree, id| t.abs_rect(id).expect("rect");
    let (s, v, title) = (abs(&t, sort), abs(&t, view_button), abs(&t, w.title));
    assert!(
        (s.x + s.w - v.x).abs() < 1e-3,
        "sort left of view: {s:?} {v:?}"
    );
    assert!(title.x + title.w <= s.x + 1e-3, "the title left of both");
    assert!(
        abs(&t, w.list_box).y >= v.y + v.h,
        "the view under the buttons"
    );
    let click = |t: &mut Tree, at: [f32; 2]| {
        let mut out = t.input(GameInput::PointerMoved(at));
        for pressed in [true, false] {
            out.extend(t.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            }));
        }
        out
    };
    for n in click(&mut t, [s.x + s.w * 0.5, s.y + s.h * 0.5]) {
        let _ = w.notify(&mut t, n);
    }
    let popup = t.popup_of(sort).expect("the sort menu opens");
    let p = abs(&t, popup);
    let picked: Vec<UnlockSkillNotify> = click(&mut t, [p.x + p.w * 0.5, p.y + p.h * 0.5])
        .into_iter()
        .map(|n| w.notify(&mut t, n))
        .collect();
    assert!(
        picked
            .iter()
            .any(|n| matches!(n, UnlockSkillNotify::SortPicked(_))),
        "{picked:?}"
    );
    assert!(t.popup_of(sort).is_none(), "a pick closes the menu");
    view.view_mode = ViewMode::SmallIcons;
    w.update(&mut t, &view);
    let entry = w
        .rows
        .iter()
        .find(|(_, i)| matches!(i, ListItem::Row(_)))
        .and_then(|&(id, _)| t.rect(id))
        .expect("an entry");
    assert_eq!((entry.w, entry.h), (44.0, 44.0));
    w.close(&mut t);
}
