use super::*;
use eden_client::options::PrefId;
use eden_feeds::ui_content::Content;
use eden_ui::game::test_support::{resources, tree};

/// The option is read at the map load only: off, the world has its Start
/// menu and the tree no mobile places; on, the weapon bar's place is the
/// mobile one, the Start menu is not made, and a later change of the option
/// waits for the next world.
///
/// Fails when `latch_mobile` does not test the flag (off), or the Start menu
/// has no mobile button (on).
#[test]
fn the_option_counts_from_the_next_map_load() {
    for on in [false, true] {
        let (mut res, mut t) = (resources(), tree([1280, 800]));
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(on));
        ui.latch_mobile(&mut t);
        ui.after_input(&mut t, &mut res);
        assert_eq!(t.is_mobile(), on);
        let root = t.root();
        let menu = t.find_child_by_name(root, "StartMenuBar");
        assert_eq!(menu.is_none(), on);
        let bar = eden_ui::game::weapon_bar::WeaponBarWindow::open(&mut t);
        let at = t.abs_rect(bar.frame).expect("placed");
        assert_eq!(at.x < 100.0, on, "the mobile one is at the left: {at:?}");
        ui.options
            .set_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(!on));
        ui.after_input(&mut t, &mut res);
        assert_eq!(t.is_mobile(), on, "the next map load's");
    }
}

/// The chat keeps clear of the corner's buttons, and a closed one takes the
/// lower 45% of its place.
/// Fails for a chat cut from the bottom, or one whose button lies under the
/// corner's.
#[test]
fn the_chat_stands_beside_the_corner_buttons() {
    let at = Rect::new(20.0, 15.0, 600.0, 700.0);
    let buttons = Rect::new(15.0, 669.0, 46.0, 46.0);
    let near = |got: Rect, want: [f32; 4]| {
        for (g, w) in [got.x, got.y, got.w, got.h].into_iter().zip(want) {
            assert!((g - w).abs() < 0.01, "{got:?}, not {want:?}");
        }
    };
    near(chat_rect(at, buttons, false), [66.0, 15.0, 554.0, 700.0]);
    near(chat_rect(at, buttons, true), [66.0, 400.0, 554.0, 315.0]);
}

/// Each button's act, and none on the wrong half of a press: a click lost
/// over another place does nothing, a held name button always lets go.
#[test]
fn a_thumb_button_acts_on_its_half_of_the_press() {
    use ThumbButton as B;
    let halves = [
        ThumbPress::Down,
        ThumbPress::Up { inside: true },
        ThumbPress::Up { inside: false },
    ];
    for (button, want) in [
        (
            B::Labels,
            [
                Some(Act::Names(true)),
                Some(Act::Names(false)),
                Some(Act::Names(false)),
            ],
        ),
        (B::Menu, [Some(Act::Menu), None, None]),
        (B::Autorun, [None, Some(Act::Autorun), None]),
        (B::Action, [None, Some(Act::Key(0x80)), None]),
        (B::SelectNearest, [None, Some(Act::Key(0x93)), None]),
        (B::SelectPrevious, [None, Some(Act::Pad(0x132)), None]),
        (B::SelectNext, [None, Some(Act::Pad(0x131)), None]),
    ] {
        assert_eq!(halves.map(|p| act(button, p)), want, "{button:?}");
    }
}

/// The corner's buttons pressed where they stand: names while held, autorun
/// once a click, and the menu opens on one press and closes on the next. A
/// press and its release reach the world in one batch, as in one frame. The
/// menu button stays over an open page.
///
/// Fails when the menu button has no layer (the page is over it).
#[test]
fn the_corner_buttons_work_where_they_stand() {
    use eden_client::agent_text::filter::game_flag::{ALLY_NAMES, FOE_NAMES};
    use eden_ui::game::GameInput;
    let (mut res, mut t) = (resources(), tree([1280, 800]));
    let mut ui = WorldUi::default();
    ui.options.set_pref(PrefId::Flag(flag::MOBILE_HUD), 1);
    ui.latch_mobile(&mut t);
    ui.after_input(&mut t, &mut res);
    let [run, labels, menu] = ui.mobile.buttons.expect("made");
    let at = |t: &Tree, id| {
        let r = t.abs_rect(id).expect("placed");
        let k = t.scale().px_per_unit;
        [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k]
    };
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    let names = |ui: &WorldUi| ui.filter.game_flags() & (ALLY_NAMES | FOE_NAMES);
    let before = names(&ui);

    let on_labels = at(&t, labels);
    let mut sent = t.input(GameInput::PointerMoved(on_labels));
    sent.extend(t.input(button(on_labels, true)));
    for n in sent {
        ui.on_notify_input(&mut t, &mut res, n);
    }
    assert_eq!(names(&ui), ALLY_NAMES | FOE_NAMES);
    for n in t.input(button(on_labels, false)) {
        ui.on_notify_input(&mut t, &mut res, n);
    }
    assert_eq!(names(&ui), before);

    let mut click = |ui: &mut WorldUi, t: &mut Tree, id| {
        let pos = at(t, id);
        let mut sent = t.input(GameInput::PointerMoved(pos));
        sent.extend(t.input(button(pos, true)));
        sent.extend(t.input(button(pos, false)));
        for n in sent {
            ui.on_notify_input(t, &mut res, n);
        }
        ui.after_input(t, &mut res);
    };
    click(&mut ui, &mut t, run);
    assert!(ui.take_autorun_press());
    assert!(!ui.take_autorun_press(), "once");
    for open in [true, false] {
        click(&mut ui, &mut t, menu);
        assert_eq!(t.popup_of(menu).is_some(), open);
    }
    // The menu button over an open page (layer 8 over the page's 7).
    assert!(ui.key_action(&mut t, 0xb9, false, false));
    ui.after_input(&mut t, &mut res);
    let root = t.root();
    assert_eq!(t.children(root).last(), Some(&menu), "over the page");
}

/// The mobile pages' HUD pieces go with the page: nothing of it, laid out
/// for the mobile places, is left on the next one.
///
/// Fails when `close_mobile_shot` does not close the HUD shot.
#[test]
fn a_closed_mobile_page_leaves_no_hud_piece() {
    let mut t = tree([1280, 800]);
    let mut ui = WorldUi::default();
    let named = |t: &Tree| {
        let root = t.root();
        ["Target", "Compass"].map(|n| t.find_child_by_name(root, n).is_some())
    };
    for page in SHOT_PAGES {
        ui.open_mobile_shot(&mut t, page);
        assert_eq!(named(&t), [true, true], "{page}");
        ui.close_mobile_shot(&mut t);
        assert_eq!(named(&t), [false, false], "{page}");
        assert!(!t.is_mobile());
    }
}

/// A finger on the open left walks in its direction, one long, with the
/// stick's picture where it came down; the next finger on a button is the
/// button's; both are gone with the fingers.
///
/// Fails when the interface's frames are not asked (the button's press).
#[test]
fn the_stick_walks_and_stands_under_the_finger() {
    use egui::{Event, Pos2, TouchDeviceId, TouchId, TouchPhase};
    let (mut res, mut t) = (resources(), tree([1280, 800]));
    let mut ui = WorldUi::default();
    ui.options.set_pref(PrefId::Flag(flag::MOBILE_HUD), 1);
    ui.latch_mobile(&mut t);
    ui.after_input(&mut t, &mut res);
    let k = t.scale().px_per_unit;
    let touch = |id, phase, pos| Event::Touch {
        device_id: TouchDeviceId(0),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    };
    let thumb = Pos2::new(200.0, 400.0);
    let feed = |ui: &mut WorldUi, t: &mut Tree, event, now| {
        let mut events = vec![event];
        let input = ui.mobile_fingers(t, &mut events, now, false);
        (input, events)
    };
    let down = touch(1, TouchPhase::Start, thumb);
    let (_, left) = feed(&mut ui, &mut t, down, 0.0);
    assert!(left.is_empty(), "{left:?}");
    let stick = ui.mobile.stick.expect("shown");
    let at = t.abs_rect(stick).expect("placed");
    let middle = [(at.x + at.w * 0.5) * k, (at.y + at.h * 0.5) * k];
    assert!((middle[0] - thumb.x).abs() < 0.01 && (middle[1] - thumb.y).abs() < 0.01);
    let half = touch(1, TouchPhase::Move, Pos2::new(thumb.x + 30.0, thumb.y));
    let (input, _) = feed(&mut ui, &mut t, half, 10.0);
    assert!((input.walk[0] - 1.0).abs() < 1e-5 && input.walk[1].abs() < 1e-5);

    let [run, ..] = ui.mobile.buttons.expect("made");
    let r = t.abs_rect(run).expect("placed");
    let on = Pos2::new((r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k);
    let (input, left) = feed(&mut ui, &mut t, touch(2, TouchPhase::Start, on), 20.0);
    assert_eq!(left.len(), 2, "the pointer's move and press: {left:?}");
    assert!(input.walk[0] > 0.9, "still walking");
    let up = touch(1, TouchPhase::End, thumb);
    let (input, _) = feed(&mut ui, &mut t, up, 30.0);
    assert_eq!(input.walk, [0.0; 2]);
    assert!(ui.mobile.stick.is_none() && t.rect(stick).is_none());

    // The button stands in the stick's area: with the stick free it is
    // still the button's.
    feed(&mut ui, &mut t, touch(2, TouchPhase::End, on), 40.0);
    let (_, left) = feed(&mut ui, &mut t, touch(3, TouchPhase::Start, on), 1000.0);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(ui.mobile.stick.is_none());
}

/// One page of the menu at a time: a key or a Start menu item of any page
/// closes the open one and opens nothing; a click beside the page closes
/// nothing (the client's menu has no backdrop); the desktop's remembered windows stay as they were. With the option off
/// the same keys open a window each, as before.
///
/// Fails when `key_action` skips `menu_closes` (a second window), or
/// `Tree::opened` does not test the interface (the rows).
#[test]
fn any_page_key_closes_the_open_page() {
    use eden_ui::game::GameInput;
    use eden_ui::game::mobile_hud::menu::open_pages;
    const FRIENDS: u16 = 0xb9;
    const GUILD: u16 = 0xba;
    for on in [false, true] {
        let (mut res, mut t) = (resources(), tree([1280, 800]));
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(on));
        ui.latch_mobile(&mut t);
        ui.after_input(&mut t, &mut res);
        let rows = t.placements().clone();
        let mut key = |ui: &mut WorldUi, t: &mut Tree, action| {
            assert!(ui.key_action(t, action, false, false));
            ui.after_input(t, &mut res);
            open_pages(t).iter().map(|p| p.1.action).collect::<Vec<_>>()
        };
        assert_eq!(key(&mut ui, &mut t, FRIENDS), [FRIENDS]);
        if !on {
            assert_eq!(key(&mut ui, &mut t, GUILD), [FRIENDS, GUILD]);
            assert_ne!(*t.placements(), rows, "both remembered");
            continue;
        }
        let first = open_pages(&t);
        assert_eq!(key(&mut ui, &mut t, GUILD), [0_u16; 0]);
        assert_eq!(key(&mut ui, &mut t, GUILD), [GUILD]);
        assert_ne!(open_pages(&t), first);
        let guild = open_pages(&t);

        // Beside the page, above the centred menu: nothing closes.
        let at = [640.0, 4.0];
        let mut sent = t.input(GameInput::PointerMoved(at));
        for pressed in [true, false] {
            sent.extend(t.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            }));
        }
        for n in sent {
            ui.on_notify_input(&mut t, &mut res, n);
        }
        ui.after_input(&mut t, &mut res);
        assert_eq!(open_pages(&t), guild, "still open");
        assert!(ui.key_action(&mut t, GUILD, false, false));
        ui.after_input(&mut t, &mut res);
        assert_eq!(open_pages(&t).len(), 0);
        assert_eq!(*t.placements(), rows, "no row written");

        // The Help window's Start menu item, over the open quest log.
        let help = eden_client::start_menu::Item::new(6).expect("an item");
        assert!(ui.key_action(&mut t, 0x8e, false, false));
        ui.after_input(&mut t, &mut res);
        ui.run_start_menu_item(&mut t, &mut res, help);
        ui.after_input(&mut t, &mut res);
        assert_eq!(open_pages(&t).len(), 0);
        ui.run_start_menu_item(&mut t, &mut res, help);
        ui.after_input(&mut t, &mut res);
        assert_eq!(open_pages(&t).len(), 1);
    }
}

/// A tap on the experience bar shows the page with the points and never
/// takes it away, and selects nobody. With the option off the bar's press
/// selects the player and opens nothing, as before.
///
/// Fails when the bar has no click (no page), or the click goes through the
/// page's key (the second tap closes it).
#[test]
fn a_tap_on_the_experience_bar_opens_the_points_page() {
    use eden_link::game::ItemMessage;
    use eden_ui::game::GameInput;
    use eden_ui::game::mobile_hud::menu::open_pages;
    const PLAYER: u32 = 7;
    for on in [false, true] {
        let (mut res, mut t) = (resources(), tree([1280, 800]));
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(on));
        ui.latch_mobile(&mut t);
        ui.hud.xp_bar_mut().pump(&ItemMessage::PlayerStatInit {
            values: [1; eden_client::player_stats::STATS],
        });
        ui.hud.xp_bar_mut().frame(&mut t, Some(PLAYER));
        ui.after_input(&mut t, &mut res);
        let root = t.root();
        let bar = t.find_child_by_name(root, "LevelProgress").expect("made");
        let r = t.abs_rect(bar).expect("placed");
        let k = t.scale().px_per_unit;
        let at = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
        let mut sent = t.input(GameInput::PointerMoved(at));
        for pressed in [true, false] {
            sent.extend(t.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            }));
        }
        let select = Notify::SelectAgent { agent: PLAYER };
        assert_eq!(sent.contains(&select), !on, "{sent:?}");
        for n in sent {
            ui.on_notify_input(&mut t, &mut res, n);
        }
        ui.after_input(&mut t, &mut res);
        let pages = |t: &Tree| {
            let action = |p: &(_, eden_ui::game::mobile_hud::menu::Page)| p.1.action;
            open_pages(t).iter().map(action).collect::<Vec<_>>()
        };
        if !on {
            assert!(pages(&t).is_empty() && !ui.skills.is_open());
            continue;
        }
        let points = [eden_client::skills_window::TOGGLE_ACTION];
        assert_eq!(pages(&t), points);
        ui.on_notify_input(&mut t, &mut res, Notify::Activated(bar));
        ui.after_input(&mut t, &mut res);
        assert_eq!(pages(&t), points, "shown, not toggled");
    }
}

/// The interface size is the mobile interface's own from the map load on:
/// Larger until the player picks one, and the desktop's counts for nothing.
/// With the option off it is the other way round, and an unpicked size asks
/// for nothing.
///
/// Fails when `latch_mobile` does not ask for the size (no request).
#[test]
fn the_mobile_interface_asks_for_its_own_size() {
    use eden_client::options::{enum_pref, value};
    use eden_ui::game::UiScaleLevel::{Larger, Normal, Small};
    let desktop = PrefId::Enum(enum_pref::INTERFACE_SIZE);
    let mobile = PrefId::Value(value::MOBILE_UI_SCALE);
    for on in [false, true] {
        let mut t = tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(on));
        ui.latch_mobile(&mut t);
        assert_eq!(ui.ui_scale_request(), on.then_some(Larger));
        assert_eq!(ui.ui_scale_request(), None, "once");
        let (own, other) = if on {
            (mobile, desktop)
        } else {
            (desktop, mobile)
        };
        ui.options.set_pref(other, 1);
        assert_eq!(ui.ui_scale_request(), None);
        ui.options
            .set_pref(own, eden_client::options::INTERFACE_SMALL);
        assert_eq!(ui.ui_scale_request(), Some(Small));
        ui.options.set_pref(own, 0);
        assert_eq!(ui.ui_scale_request(), Some(Normal));
    }
}
