use super::*;

/// A screen switch destroys an open reconnect prompt with every other root
/// child, so a later offer opens a new one. Fails if the switch keeps the
/// dead handle: the offer is taken as shown and nothing appears.
#[test]
fn a_reconnect_offer_after_a_switch_opens_a_prompt() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    assert!(ui.show_reconnect(&mut tree, false));
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    assert!(ui.show_reconnect(&mut tree, false));
    let window = ui.reconnect.as_ref().map(|d| d.window);
    assert!(window.is_some_and(|w| tree.rect(w).is_some()), "{window:?}");
}

/// The two-factor dialog's link and the e-mail dialog's "change the address"
/// both raise the account site, and the dialog stays open. Fails if either
/// click raises nothing.
#[test]
fn the_two_account_links_raise_the_account_site() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let site = [PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE)];
    ui.show_second_factor(&mut tree, &mut res, 4);
    let url = ui.second_factor().expect("open").url;
    let click = [Notify::Activated(url)];
    assert_eq!(ui.events(&mut tree, &mut res, &click, &model, None), site);
    assert!(ui.second_factor().is_some(), "still open");
    ui.close_second_factor(&mut tree);
    ui.show_validation(&mut tree);
    let change = ui.validation().expect("open").texts[0];
    let click = [Notify::Activated(change)];
    assert_eq!(ui.events(&mut tree, &mut res, &click, &model, None), site);
    assert!(ui.validation().is_some(), "still open");
}

/// The model's card-frame mesh reaches the ring at every
/// character-select build (read from the exe at run time).
#[test]
fn a_char_select_build_hands_the_models_card_frame_to_the_ring() {
    let (mut tree, mut res, mut ui, mut model) = setup(Screen::Login);
    let Ok(mesh) =
        CardFrameMesh::from_parts(vec![[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]; 3], vec![0, 1, 2])
    else {
        panic!("a whole triangle");
    };
    model.card_frame = mesh.clone();
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    let ring = ui.char_select().map(|c| c.ring);
    let held = ring.and_then(|r| {
        tree.control_mut::<CardRing>(r)
            .map(|c| c.frame_mesh().clone())
    });
    assert_eq!(held, Some(mesh));
}

use crate::game::inspect::snapshot;
use crate::game::ui_art::FaceHeights;
use crate::game::{KeyEvent, Modifiers, ScaleInputs, UiKey, UiScale, UiScaleLevel};

fn heights() -> FaceHeights {
    crate::game::test_support::stepped_heights()
}

fn setup(start: Screen) -> (Tree, Resources, PregameUi, PregameModel) {
    let model = PregameModel::demo();
    let (tree, res, ui) = crate::game::test_support::pregame_ui([1280, 800], start, &model);
    (tree, res, ui, model)
}

/// The frames under the root, and whether any is an edit control.
fn kinds(tree: &Tree) -> Vec<&'static str> {
    snapshot(tree).rows.iter().map(|r| r.kind).collect()
}

#[test]
fn each_screen_is_the_roots_only_child_with_the_backdrop_behind_it() {
    for start in [Screen::Login, Screen::CharSelect, Screen::Play] {
        let (tree, _, ui, _) = setup(start);
        assert_eq!(ui.screen(), start);
        assert_eq!(tree.children(tree.root()), &[ui.frame()]);
        assert_eq!(tree.rect(ui.frame()), tree.rect(tree.root()));
        let rows = snapshot(&tree).rows;
        let backdrop = rows.iter().position(|r| r.kind == "viewport");
        let screen = rows.iter().position(|r| r.kind == "screen");
        assert!(
            backdrop.is_some() && screen < backdrop,
            "{start:?}: the backdrop paints before every other frame of the screen"
        );
        assert_eq!(
            rows.iter()
                .skip(backdrop.unwrap_or(0) + 1)
                .filter(|r| r.kind == "viewport")
                .count(),
            0,
            "{start:?}: one backdrop"
        );
        if start != Screen::CharSelect {
            let id = backdrop.and_then(|i| rows.get(i)).map(|r| r.id);
            assert_eq!(
                id.map(|b| tree.is_ui(b)),
                Some(false),
                "{start:?}: the scene outlives Hide UI"
            );
        }
    }
}

/// A failed sign-in's box: up over the login screen with its text and
/// one OK; OK closes it and raises no event; a second failure replaces
/// it; a switch takes it away; off the login screen none opens.
///
/// Fails when `show_login_error` returns at once.
#[test]
fn the_login_error_box_opens_closes_on_ok_and_goes_with_the_screen() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let text = login::login_error_text(0x0b);
    assert_eq!(ui.login_error(&tree), None);
    ui.show_login_error(&mut tree, &mut res, text);
    assert_eq!(ui.login_error(&tree), Some(text));
    let named = |tree: &Tree| {
        snapshot(tree)
            .rows
            .iter()
            .filter(|r| r.name == Some(LOGIN_ERROR_NAME))
            .count()
    };
    assert_eq!(named(&tree), 1);
    let other = login::login_error_text(0x15);
    ui.show_login_error(&mut tree, &mut res, other);
    assert_eq!((ui.login_error(&tree), named(&tree)), (Some(other), 1));
    let ok = ui.login_error_ok(&tree).expect("OK");
    let ev = ui.events(&mut tree, &mut res, &[Notify::Activated(ok)], &model, None);
    assert_eq!(ev, []);
    assert_eq!((ui.login_error(&tree), named(&tree)), (None, 0));

    ui.show_login_error(&mut tree, &mut res, text);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    assert_eq!((ui.login_error(&tree), named(&tree)), (None, 0));
    // Character select takes it too (a refused Play), and its OK closes it.
    ui.show_login_error(&mut tree, &mut res, text);
    assert_eq!((ui.login_error(&tree), named(&tree)), (Some(text), 1));
    let ok = ui.login_error_ok(&tree).expect("OK");
    let ev = ui.events(&mut tree, &mut res, &[Notify::Activated(ok)], &model, None);
    assert_eq!(ev, []);
    assert_eq!((ui.login_error(&tree), named(&tree)), (None, 0));
    ui.switch(&mut tree, &mut res, None, Screen::Play, &model);
    ui.show_login_error(&mut tree, &mut res, text);
    assert_eq!((ui.login_error(&tree), named(&tree)), (None, 0));
}

/// The error box takes the keyboard from the login fields: a modal
/// clears the key focus when it is made, and Eden's OK takes none (buttons are
/// not `focusable`), so a typed character reaches no field under it; Enter
/// presses OK (the box's default button) and closes it; closing it gives the
/// focus back.
///
/// Fails when the box is not modal (the password field keeps the focus and
/// takes the character).
#[test]
fn the_login_error_box_takes_the_keys_and_enter_presses_ok() {
    use crate::game::widgets::edit_box::CredentialEdit;
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let password = ui.login().map(|l| l.password).expect("login");
    tree.set_key_focus(Some(password));
    ui.show_login_error(&mut tree, &mut res, login::login_error_text(0x0b));
    assert_ne!(tree.key_focus(), Some(password), "the field lets go");
    let _ = tree.text('x');
    let typed = tree
        .control_mut::<CredentialEdit>(password)
        .is_some_and(|p| !p.is_empty());
    assert!(!typed, "nothing reaches the field under the box");
    let ok = ui.login_error_ok(&tree).expect("OK");
    let r = tree.key(KeyEvent {
        key: UiKey::Enter,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    });
    assert_eq!(r.notifies, vec![Notify::Activated(ok)], "Enter presses OK");
    ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    assert_eq!(ui.login_error(&tree), None);
    assert_eq!(
        tree.key_focus(),
        Some(password),
        "closing the box gives it back"
    );
}

/// The message box is sized to its message: a long message, once landed, makes
/// the box taller than the floor and its text frame as tall as the wrapped
/// text, both at the open and when it lands later.
///
/// Fails with a one-line `MsgBox` that is not measured, and over character
/// select while only the login screen measures the box again.
#[test]
fn the_login_error_box_grows_to_its_message() {
    for screen in [Screen::Login, Screen::CharSelect] {
        error_box_grows(screen);
    }
}

fn error_box_grows(screen: Screen) {
    use eden_client::ui_strings::{Landed, UiText};
    let (mut tree, _, mut ui, model) = setup(screen);
    // Glyph faces, so text measures.
    let mut res = login::tests::measuring_res();
    let text = login::login_error_text(0x0b);
    ui.show_login_error(&mut tree, &mut res, text);
    let long: &'static str = concat!(
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
        "word word word word word word word word word word ",
    );
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: text,
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain(long),
        ))),
    });
    // The landing marks the placement stale; `events` re-places.
    if let Some(s) = tree.control_mut::<ScreenFrame>(ui.frame()) {
        s.stale = true;
    }
    ui.events(&mut tree, &mut res, &[], &model, None);
    let window = ui.login_error.as_ref().map(|(o, _)| o.window).expect("up");
    let boxed = tree.rect(window).expect("the box");
    // The floor is 130 plus the client border's 10 + 16.
    assert!(boxed.h > 130.0 + 26.0, "{boxed:?}: grown past the floor");
    let message = tree.children(window).get(1).copied().expect("child 1");
    let m = tree.abs_rect(message).expect("the message");
    let b = tree.abs_rect(window).expect("the box");
    assert!(m.bottom() <= b.bottom(), "{m:?} inside {b:?}");
    assert!(m.h > 40.0, "{m:?}: several lines");
}

/// Every open box is centred again when the window changes its size, and a
/// hidden one stays hidden. Fails for a box `place` leaves out: it keeps the
/// place it had on the old screen.
#[test]
fn place_centres_every_open_box_on_the_new_screen() {
    let resized = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1920, 1080],
    );
    // The boxes left off the new screen's centre.
    let off = |tree: &mut Tree, res: &mut Resources, ui: &PregameUi, boxes: &[FrameId]| {
        let shown: Vec<bool> = boxes.iter().map(|&b| tree.visible(b)).collect();
        tree.set_scale(resized);
        ui.place(tree, res, None);
        let screen = tree.rect(tree.root()).expect("the screen");
        let after: Vec<bool> = boxes.iter().map(|&b| tree.visible(b)).collect();
        assert_eq!(after, shown);
        let centred = |b: FrameId| {
            let r = tree.abs_rect(b).expect("still open");
            (r.x + r.w * 0.5 - screen.w * 0.5).abs() <= 1.0
        };
        (0..boxes.len())
            .filter(|&i| !centred(boxes[i]))
            .collect::<Vec<_>>()
    };

    let (mut tree, mut res, mut ui, _) = setup(Screen::Login);
    ui.open_connecting(&mut tree, &mut res);
    ui.show_eula(&mut tree, &mut res, Some("Synthetic terms."));
    ui.show_validation(&mut tree);
    let boxes = [
        ui.connecting().expect("open").window,
        ui.eula().expect("open").window,
        ui.validation().expect("open").window,
    ];
    let on_login = off(&mut tree, &mut res, &ui, &boxes);

    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    ui.show_rename(&mut tree, &model, 0);
    assert!(ui.show_reconnect(&mut tree, true));
    ui.show_edit_account(&mut tree, &mut res, None, &model.roster);
    ui.open_key_wait(&mut tree, &mut res);
    ui.open_site_link_box(&mut tree, &mut res);
    ui.overlap = Some(reconnect::ReconnectDialog::open_question(
        &mut tree,
        login::net_error_text(edit_account::keys::OVERLAP),
        (edit_account::keys::OVERLAP_CODE, "DlgOverlap"),
    ));
    let boxes = [
        ui.rename().expect("open").window,
        ui.reconnect.as_ref().expect("open").window,
        ui.key_wait_box().expect("open").window,
        ui.site_link_box().expect("open").window,
        ui.overlap_box().expect("open").window,
    ];
    let on_select = off(&mut tree, &mut res, &ui, &boxes);
    assert_eq!((on_login, on_select), (vec![], vec![]));
}

/// The licence text stays where the player scrolled it when a string lands
/// or the window changes. Fails if the licence box starts again at the top.
#[test]
fn place_keeps_the_licence_texts_scroll_position() {
    use crate::game::widgets::scroll_view::ScrollView;
    let (mut tree, _, mut ui, _) = setup(Screen::Login);
    let mut res = login::tests::measuring_res();
    let terms = "word ".repeat(4000);
    ui.show_eula(&mut tree, &mut res, Some(&terms));
    let window = ui.eula().expect("open").window;
    let view = tree.child(window, 1).expect("TxtEula");
    let pos = |tree: &mut Tree| tree.control_mut::<ScrollView>(view).map(|v| v.pos());
    if let Some(v) = tree.control_mut::<ScrollView>(view) {
        v.set_pos(120);
    }
    assert_eq!(pos(&mut tree), Some(120), "long enough to scroll");
    ui.place(&mut tree, &mut res, None);
    assert_eq!(pos(&mut tree), Some(120));
}

#[test]
fn a_switch_destroys_the_old_screen_and_builds_the_new() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let old_frame = ui.frame();
    let login_button = ui.login().map(|l| l.login);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    assert_eq!(ui.screen(), Screen::CharSelect);
    assert!(ui.login().is_none() && ui.char_select().is_some());
    assert_eq!(tree.rect(old_frame), None);
    assert_eq!(login_button.and_then(|b| tree.rect(b)), None);
    assert_eq!(tree.children(tree.root()), &[ui.frame()]);
    ui.switch(&mut tree, &mut res, None, Screen::Play, &model);
    assert_eq!(kinds(&tree), vec!["root", "screen", "viewport"]);
    assert!(!tree.keyboard_captured());
}

#[test]
fn notifies_become_pregame_events() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let Some(login) = ui.login().map(|l| l.login) else {
        panic!("login is up");
    };
    let ev = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(login)],
        &model,
        None,
    );
    assert_eq!(ev, vec![PregameEvent::LoginClicked]);
    let enter = KeyEvent {
        key: UiKey::Enter,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    };
    // The empty form: Log In is disabled (the validity test), Enter takes nothing.
    let r = tree.key(enter);
    assert_eq!(
        ui.events(&mut tree, &mut res, &r.notifies, &model, None),
        []
    );
    tree.key(KeyEvent {
        pressed: false,
        ..enter
    });
    // Both fields typed, each input followed by `events`: Enter reaches
    // Log In through its default-button registration.
    let Some(password) = ui.login().map(|l| l.password) else {
        panic!("login is up");
    };
    for focus in [None, Some(password)] {
        if focus.is_some() {
            tree.set_key_focus(focus);
        }
        let r = tree.text('a');
        ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    }
    let r = tree.key(enter);
    let ev = ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    assert_eq!(ev, vec![PregameEvent::LoginClicked]);

    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    let Some(play) = ui.char_select().map(|c| c.play) else {
        panic!("char select is up");
    };
    let logout = ui.char_select().and_then(|c| c.ids().child("Logout"));
    let mut ns = vec![Notify::Activated(play)];
    ns.extend(logout.map(Notify::Activated));
    let ev = ui.events(&mut tree, &mut res, &ns, &model, None);
    assert_eq!(
        ev,
        vec![
            PregameEvent::PlayClicked { slot: 0 },
            PregameEvent::LogoutClicked
        ]
    );
    ui.switch(&mut tree, &mut res, None, Screen::Play, &model);
    assert_eq!(ui.events(&mut tree, &mut res, &ns, &model, None), []);
}

#[test]
fn place_after_a_scale_change_matches_a_fresh_build_at_that_scale() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    let larger = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Larger),
        &heights(),
        [1024, 768],
    );
    tree.set_scale(larger);
    ui.place(&mut tree, &mut res, None);
    let play = |t: &Tree, ui: &PregameUi| ui.char_select().and_then(|c| t.abs_rect(c.play));
    let placed = play(&tree, &ui);
    let mut fresh = Tree::new(larger);
    ui.switch(&mut fresh, &mut res, None, Screen::CharSelect, &model);
    assert!(placed.is_some());
    assert_eq!(placed, play(&fresh, &ui));
}

#[test]
fn the_rings_own_queue_is_drained_with_each_batch() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    let Some(ring) = ui.char_select().map(|c| c.ring) else {
        panic!("char select is up");
    };
    // The card after the selected one in the ring's (`Sort`) order.
    let mut next = None;
    if let Some(r) = tree.control_mut::<crate::game::card_ring::CardRing>(ring) {
        next = r.step(1);
    }
    let slot = next.expect("a card to step to");
    assert_ne!(slot, 0, "the selection moved");
    let ev = ui.events(&mut tree, &mut res, &[], &model, None);
    assert_eq!(ev, vec![PregameEvent::SelectionChanged { slot }]);
    assert_eq!(ui.events(&mut tree, &mut res, &[], &model, None), []);
}

#[test]
fn place_puts_a_moved_child_back_by_the_form() {
    let (mut tree, mut res, ui, _) = setup(Screen::CharSelect);
    let Some(play) = ui.char_select().map(|c| c.play) else {
        panic!("char select is up");
    };
    let formed = tree.rect(play);
    let size = tree.content_size(ui.frame());
    tree.set_position(
        play,
        crate::game::layout::FramePosition::from_rect(
            Rect::new(1.0, 2.0, 30.0, 40.0),
            size,
            frame_flags::LEFT | frame_flags::TOP,
        ),
    );
    assert_ne!(tree.rect(play), formed);
    ui.place(&mut tree, &mut res, None);
    assert_eq!(tree.rect(play), formed);
}

#[test]
fn place_re_runs_the_login_forms() {
    let Ok(forms) =
        UiForms::parse(b"[ActDlgLogin]\nDefSize=320,262\nBtnLogin=10,200,120,32,lzb\n".as_slice())
    else {
        panic!("the test form parses");
    };
    let (mut tree, mut res, mut ui, model) = setup(Screen::Play);
    ui.switch(&mut tree, &mut res, Some(&forms), Screen::Login, &model);
    let Some(button) = ui.login().map(|l| l.login) else {
        panic!("login is up");
    };
    let formed = tree.rect(button);
    tree.set_position(
        button,
        crate::game::layout::FramePosition::from_rect(
            Rect::new(1.0, 2.0, 30.0, 40.0),
            [320.0, 262.0],
            frame_flags::LEFT | frame_flags::TOP,
        ),
    );
    assert_ne!(tree.rect(button), formed);
    ui.place(&mut tree, &mut res, Some(&forms));
    assert_eq!(tree.rect(button), formed);
}

#[test]
fn the_shells_guard_reaches_the_delete_dialog() {
    fn accept(_: &eden_client::CharacterName, _: &[u16]) -> bool {
        true
    }
    let cases: [(NameGuard, bool); 2] = [(accept, true), (char_select::guard_unavailable, false)];
    for (guard, enabled) in cases {
        let (mut tree, mut res, _, model) = setup(Screen::Login);
        let mut ui = PregameUi::new(&mut tree, &mut res, None, Screen::CharSelect, &model, guard);
        let delete = ui.char_select_mut().and_then(|cs| {
            cs.open_delete(&mut tree, 0);
            cs.delete_dialog().map(|d| d.delete)
        });
        let r = tree.text('x');
        let _ = ui.events(&mut tree, &mut res, &r.notifies, &model, None);
        assert_eq!(delete.map(|d| tree.is_enabled(d)), Some(enabled));
    }
}

/// A face for every requested face id, so typed text bakes bands.
fn with_faces(res: &mut Resources) {
    let bullets = ['\u{2022}', '\u{25cf}'];
    crate::game::test_support::insert_ascii_faces_and(res, 0, 12, &bullets);
}

/// Nothing typed on the login screen outlives the
/// switch.
#[test]
fn typed_login_fields_are_zeroed_dropped_and_their_bands_freed_on_the_switch() {
    use crate::game::widgets::edit_box::{EditDrop, take_edit_drops};
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    with_faces(&mut res);
    let Some(fields) = ui.login().map(|l| [l.account, l.password]) else {
        panic!("login is up");
    };
    let _ = tree.frame(&mut res);
    for field in fields {
        tree.set_key_focus(Some(field));
        assert_eq!(tree.key_focus(), Some(field), "the field takes the focus");
        for ch in "SENTINEL".chars() {
            assert!(tree.text(ch).consumed);
        }
    }
    let typed = tree.frame(&mut res);
    let bands: Vec<_> = typed.uploads.iter().map(|u| u.tex).collect();
    assert!(!bands.is_empty(), "the typed text baked bands");
    let _ = take_edit_drops();

    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);

    let mut drops = take_edit_drops();
    drops.sort_by_key(|d| d.credential);
    assert_eq!(
        drops,
        vec![
            EditDrop {
                credential: false,
                zeroed: true
            },
            EditDrop {
                credential: true,
                zeroed: true
            },
        ],
        "the account EditBox and the CredentialEdit, both zeroed"
    );
    let kinds = kinds(&tree);
    assert!(
        !kinds.iter().any(|k| k.contains("edit")),
        "no edit reachable: {kinds:?}"
    );
    let next = tree.frame(&mut res);
    for b in bands {
        assert!(next.frees.contains(&b), "band {b:?} freed at end_frame");
    }
}

#[test]
fn faces_live_reaches_the_ring_now_and_after_a_switch() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let live = |t: &mut Tree, ui: &PregameUi| {
        let ring = ui.char_select().map(|c| c.ring)?;
        t.control_mut::<CardRing>(ring).map(|r| r.faces_live())
    };
    ui.set_faces_live(&mut tree, true);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    assert_eq!(live(&mut tree, &ui), Some(true), "kept across the switch");
    ui.set_faces_live(&mut tree, false);
    assert_eq!(live(&mut tree, &ui), Some(false), "forwarded at once");
    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    assert_eq!(live(&mut tree, &ui), Some(false), "off by default");
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    assert_eq!(live(&mut tree, &ui), Some(false));
}

/// The caption-button state reaches a character
/// select built after it, and one up now. Fails when the build is not given the
/// flag.
#[test]
fn caption_buttons_reach_the_char_select_now_and_after_a_switch() {
    let (mut tree, mut res, mut ui, model) = setup(Screen::Login);
    let rect = |t: &Tree, ui: &PregameUi, name| t.rect(ui.char_select()?.ids().child(name)?);
    let status_x = |t: &Tree, ui: &PregameUi| rect(t, ui, "StatusOverride").map(|r| r.x);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    let form_x = status_x(&tree, &ui).expect("built");
    let gap = form_x - rect(&tree, &ui, "CurrTerritory").expect("built").right();
    ui.switch(&mut tree, &mut res, None, Screen::Login, &model);
    ui.set_caption_buttons(&mut tree, true);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    let shifted = form_x - gap - super::super::widgets::caption_buttons::span();
    assert_eq!(
        status_x(&tree, &ui),
        Some(shifted),
        "kept across the switch"
    );
    ui.set_caption_buttons(&mut tree, false);
    assert_eq!(status_x(&tree, &ui), Some(form_x), "forwarded at once");
}

#[test]
fn events_carry_no_text() {
    fn copy<T: Copy + 'static>() {}
    copy::<PregameEvent>();
    copy::<Screen>();
}

/// Lands `text` for client string `id` under the store's epoch and
/// broadcasts it, as the shell's `land_strings` does.
fn land(tree: &mut Tree, res: &mut Resources, id: u32, text: &'static str) {
    let key = eden_client::ui_strings::StringKey::Id(id);
    let text = crate::game::ui_art::RichText::plain(text);
    crate::game::test_support::land(res.strings(), key, text);
    tree.broadcast(&TextLanded { key }, |_, _| {});
}

/// After a language switch the Sort list takes the new label's width. Each
/// landed string and the switch itself re-place the screen at the next
/// `events`, re-measured: the list starts right of the label's measured width
/// plus `h / 2`.
#[test]
#[allow(clippy::float_cmp)] // the same measurement on both sides
fn a_language_switch_re_measures_the_text_sized_frames() {
    use crate::game::measure::{Measure, string_size};
    let (mut tree, mut res, mut ui, model) = setup(Screen::CharSelect);
    with_faces(&mut res);
    let Some((label, sort)) = ui
        .char_select()
        .and_then(|c| Some((c.ids().sort_label, c.ids().child("Sort")?)))
    else {
        panic!("char select is up");
    };
    let gap = char_select::text_height(u32::MAX, tree.scale()) * 0.5;
    let check = |tree: &Tree, res: &mut Resources, what: &str| {
        let scale = *tree.scale();
        let m = Measure::line(char_select::SORT_LABEL_STYLE);
        let w = string_size(res, &scale, char_select::SORT_LABEL, m)
            .map_or(char_select::SORT_LABEL_W, |s| s[0]);
        let (l, s) = (
            tree.rect(label).unwrap_or_default(),
            tree.rect(sort).unwrap_or_default(),
        );
        assert_eq!(l.w, w, "{what}: the label is its measured width");
        assert!(
            (s.x - (l.x + w + gap)).abs() < 1e-3,
            "{what}: {s:?} after {l:?}"
        );
        w
    };
    let stand_in = check(&tree, &mut res, "pending");
    assert_eq!(stand_in, char_select::SORT_LABEL_W);

    land(&mut tree, &mut res, char_select::SORT_LABEL, "Sort by:");
    assert!(ui.placement_stale(&mut tree), "a landed string");
    let _ = ui.events(&mut tree, &mut res, &[], &model, None);
    assert!(!ui.placement_stale(&mut tree));
    let english = check(&tree, &mut res, "english");
    assert_ne!(english, stand_in, "measured, not the stand-in");

    // The switch: pending again (the stand-in), then the new language.
    res.strings().invalidate_all(1);
    tree.broadcast(&LanguageChanged, |_, _| {});
    let _ = ui.events(&mut tree, &mut res, &[], &model, None);
    assert_eq!(check(&tree, &mut res, "switched"), stand_in);
    land(
        &mut tree,
        &mut res,
        char_select::SORT_LABEL,
        "Sortieren nach:",
    );
    let _ = ui.events(&mut tree, &mut res, &[], &model, None);
    let german = check(&tree, &mut res, "german");
    assert!(german > english, "{english} -> {german}");

    // A rebuild with the string already stored lands nothing: the
    // switch measures on its own (Logout → Login → CharSelect).
    ui.switch(&mut tree, &mut res, None, Screen::Login, &model);
    ui.switch(&mut tree, &mut res, None, Screen::CharSelect, &model);
    let rebuilt = ui
        .char_select()
        .and_then(|c| tree.rect(c.ids().sort_label))
        .map(|r| r.w);
    assert_eq!(rebuilt, Some(german), "measured at the build");
}
