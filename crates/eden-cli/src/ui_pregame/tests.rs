use std::ffi::OsStr;

use eden_ui::game::inspect::snapshot;
use eden_ui::game::{
    FaceHeights, FrameId, GameInput, Notify, Rect, Resources, ScaleInputs, Tree, UiScale,
    UiScaleLevel,
};

use eden_client::PregameCharacters;
use eden_render::Subject;
use eden_ui::game::card_ring::parametric_frame;
use eden_ui::game::screens::BACKDROP;
use eden_ui::game::screens::char_create::context::CreateState;
use eden_ui::game::screens::char_select::InfoBlock;

use super::backdrop::CreateLook;
use super::camera::{CameraMode, OrbitCamera, PregameMouse, wrap};
use super::shot::{SHOT_LOGIN_ERROR, SHOT_PAGES, SHOT_STEMS};
use super::{
    CardFrameMesh, CardRing, CharacterCard, CharacterName, Content, DEMO_CHAPTER_PREF,
    PregameContent, PregameEvent, PregameModel, Screen, SortOrder, UiViewports, ViewportFrameInput,
    card_frame_mesh_from, requested,
};
use crate::ui_demo::{PhoneBack, game_exe};
use crate::ui_viewport_scene::Loading;

/// `1` and `login` open at login, `charselect` at character
/// select, anything else is not this mode.
#[test]
fn the_variable_names_the_start_screen() {
    assert_eq!(requested(OsStr::new("1")), Some(Screen::Login));
    assert_eq!(requested(OsStr::new("login")), Some(Screen::Login));
    assert_eq!(
        requested(OsStr::new("charselect")),
        Some(Screen::CharSelect)
    );
    assert_eq!(requested(OsStr::new("create")), Some(Screen::CreateType));
    // `world` selected the two-process world viewer; one window has none.
    for other in ["", "0", "play", "LOGIN", "world"] {
        assert_eq!(requested(OsStr::new(other)), None, "{other:?}");
    }
}

#[test]
fn the_shot_pages_are_the_screens_in_flow_order() {
    let screens: Vec<_> = SHOT_PAGES.iter().map(|p| p.screen).collect();
    let mut want = vec![Screen::Login];
    want.extend([Screen::CharSelect; 5]);
    want.push(Screen::CreateType);
    want.extend([Screen::CharCreate; 6]);
    want.extend([Screen::Play; 3]);
    want.push(Screen::Login);
    want.push(Screen::CharSelect);
    want.extend([Screen::Login; 2]);
    // The login with its message of the day.
    want.push(Screen::Login);
    // The account-create dialog's four
    // pages over the login screen, last.
    want.extend([Screen::Login; 4]);
    // The download track's loading page.
    want.push(Screen::Play);
    // The bug report over the login screen.
    want.push(Screen::Login);
    // Edit Account's three pages over character select (type, content, key).
    want.extend([Screen::CharSelect; 3]);
    // The login and loading screens under the mobile pref.
    want.extend([Screen::Login, Screen::Play]);
    assert_eq!(screens, want);
    let motd: Vec<_> = SHOT_PAGES.iter().map(|p| p.motd).collect();
    assert_eq!(motd.iter().filter(|&&m| m).count(), 1);
    assert!(motd[20]);
    let loading: Vec<_> = SHOT_PAGES.iter().filter_map(|p| p.loading).collect();
    assert_eq!(
        loading,
        [0, 37, 100, 75, 37],
        "the bar at 0, 37, 100 and 75 %, then the mobile loading page's 37"
    );
    assert!(SHOT_PAGES[31].mobile && SHOT_PAGES[30].mobile);
    let [done, waiting, bytes, rate] = super::shot::SHOT_DOWNLOAD.1;
    assert_eq!(
        eden_ui::game::screens::loading::LoadingProgress::download(done, waiting, bytes, rate)
            .percent,
        super::shot::SHOT_DOWNLOAD.0,
        "the download page's label is its reading's percent"
    );
    assert!(SHOT_PAGES[25].loading_download);
    assert!(SHOT_PAGES[13..16].iter().all(|p| p.loading.is_some()));
    let errors: Vec<_> = SHOT_PAGES.iter().filter_map(|p| p.login_error).collect();
    assert_eq!(errors, [SHOT_LOGIN_ERROR]);
    assert!(SHOT_PAGES[16].login_error.is_some());
    let captions: Vec<_> = SHOT_PAGES.iter().map(|p| p.caption).collect();
    assert_eq!(captions.iter().filter(|&&c| c).count(), 1);
    assert!(captions[17]);
    let methods: Vec<_> = SHOT_PAGES.iter().filter_map(|p| p.second_factor).collect();
    assert_eq!(methods, [4, 5], "e-mail, then the authenticator");
    let deletes: Vec<_> = SHOT_PAGES.iter().map(|p| p.delete_open).collect();
    assert_eq!(deletes.iter().filter(|&&d| d).count(), 1);
    assert!(deletes[2]);
    let sorts: Vec<_> = SHOT_PAGES.iter().map(|p| p.sort).collect();
    assert_eq!(
        sorts[..6],
        [
            SortOrder::None,
            SortOrder::None,
            SortOrder::None,
            SortOrder::Alphabetize,
            SortOrder::PvpFirst,
            SortOrder::None
        ]
    );
    assert!(sorts[6..].iter().all(|&s| s == SortOrder::None));
    let presses: Vec<_> = SHOT_PAGES.iter().map(|p| p.empty_pressed).collect();
    assert_eq!(presses.iter().filter(|&&p| p).count(), 1);
    assert!(presses[5]);
    let states: Vec<_> = SHOT_PAGES.iter().filter_map(|p| p.create_state).collect();
    assert_eq!(states, CreateState::ALL, "every creation state, in order");
    for (stem, page) in SHOT_STEMS.iter().zip(SHOT_PAGES) {
        assert_eq!(*stem, page.stem);
    }
}

/// The sort pages pick the droplist's item: the ring re-orders, card 0
/// stays selected and on screen; the next page is back at `None`.
#[test]
fn a_sort_page_re_orders_the_ring() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let mut orders = Vec::new();
    for (page, sort) in [
        (1, SortOrder::None),
        (3, SortOrder::Alphabetize),
        (4, SortOrder::PvpFirst),
        (1, SortOrder::None),
    ] {
        shot.shot_page(&mut tree, &mut res, page);
        shot.after_input(&mut tree, &mut res);
        let screen = shot.ui.char_select().expect("char select is up");
        assert_eq!(screen.sort(), sort, "page {page}");
        let ring = tree.control_mut::<CardRing>(screen.ring).expect("the ring");
        assert_eq!(ring.selected(), Some(0), "page {page}");
        let frame = Rect::new(0.0, 0.0, 1280.0, 288.0);
        let on_screen = ring.places(frame).iter().any(|p| {
            p.index == 0 && p.rect.x >= 0.0 && p.rect.right() <= frame.w && p.rect.w > 1.0
        });
        assert!(on_screen, "page {page}: card 0 off screen");
        orders.push(ring.order().to_vec());
    }
    assert_ne!(orders[0], orders[1], "Alphabetize re-orders the fixture");
    assert_ne!(orders[1], orders[2], "PvP first differs from name order");
    assert_eq!(orders[0], orders[3], "a fresh page is back at None");
}

/// `EDEN_PREGAME_CHAPTER` maps chapter 1..=4 to pref 0..=3 and refuses
/// anything else (the stored pref then stands).
#[test]
fn the_chapter_switch_picks_chapters_one_to_four_and_nothing_else() {
    assert_eq!(super::chapter_override(Some("1")), Some(0));
    assert_eq!(super::chapter_override(Some(" 4 ")), Some(3));
    for bad in [Some("0"), Some("5"), Some("x"), Some(""), None] {
        assert_eq!(super::chapter_override(bad), None, "{bad:?}");
    }
}

/// The screens' Options "Play" of the favor sound hears its file; "Check
/// Now" plays nothing, nor does Play with no file. Fails when the screens drop
/// the presses (`take_previews`' default).
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn the_screens_play_the_favor_sound() {
    use super::favor_previews;
    use eden_ui::game::options::pages::Action;
    let both = vec![Action::FavorCheckNow, Action::FavorSoundPlay];
    assert_eq!(favor_previews(both.clone(), 111_073), vec![111_073]);
    assert!(favor_previews(both, 0).is_empty());
    assert!(favor_previews(vec![Action::FavorCheckNow], 111_073).is_empty());
}

/// `EDEN_PREGAME_DIRECTOR` is off unless it is exactly `1`.
#[test]
fn the_director_switch_is_off_unless_one() {
    use super::director_on;
    assert!(director_on(Some("1")));
    assert!(director_on(Some(" 1 ")));
    for off in [None, Some(""), Some("0"), Some("true"), Some("2")] {
        assert!(!director_on(off), "{off:?}");
    }
}

pub(super) fn res() -> Resources {
    Resources::synthetic(FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    })
}

pub(super) fn tree(res: &Resources) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

fn names(tree: &Tree) -> Vec<&'static str> {
    snapshot(tree)
        .rows
        .iter()
        .filter_map(|row| row.name)
        .collect()
}

/// The shell's rules, event by event.
#[test]
fn events_decide_the_next_screen() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    content.decide(PregameEvent::LoginClicked);
    assert_eq!(content.next, Some(Screen::CharSelect));
    content.decide(PregameEvent::PlayClicked { slot: 1 });
    assert_eq!(content.next, Some(Screen::Play));
    content.decide(PregameEvent::LogoutClicked);
    assert_eq!(content.next, Some(Screen::Login));
    content.next = None;
    content.decide(PregameEvent::SelectionChanged { slot: 2 });
    assert_eq!((content.next, content.selected), (None, Some(2)));
    content.decide(PregameEvent::SelectionCleared);
    assert_eq!((content.next, content.selected), (None, None));
    content.decide(PregameEvent::DeleteConfirmed { slot: 2 });
    assert_eq!(content.deleting, Some(2), "applied after the input");
    content.decide(PregameEvent::EditAccountClicked);
    content.decide(PregameEvent::RenameClicked);
    assert_eq!(content.next, None, "no switch on the no-op events");
    // Character creation.
    content.decide(PregameEvent::CreateClicked);
    assert_eq!(content.next, Some(Screen::CreateType));
    content.decide(PregameEvent::CreateTypeChosen { pvp: true });
    assert_eq!(content.next, Some(Screen::CharCreate));
    assert!(content.model.creation.pvp, "the build reads the choice");
    content.decide(PregameEvent::CreateTypeBack);
    assert_eq!(content.next, Some(Screen::CharSelect));
    content.next = None;
    content.decide(PregameEvent::CreateCancelled);
    assert_eq!(content.next, Some(Screen::CharSelect));
    content.next = None;
    content.decide(PregameEvent::PreviewCamera { mode: 2 });
    assert_eq!((content.next, content.create_camera), (None, 2));
}

/// Create → the type picker → Next → the creation screen → Next ×3
/// (camera 2 on Appearance) → Back ×3 → Cancel → character select,
/// through the tree's own notifies. Nobody stands in the backdrop while
/// creating.
#[test]
fn the_creation_flow_runs_through_the_tree() {
    use eden_ui::game::screens::char_create::code;
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    let create = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("CharCreate"))
        .expect("CharCreate");
    content.on_notify(&mut tree, &mut res, Notify::Activated(create));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CreateType);
    assert_eq!(content.wanted_character(), None);
    assert_eq!(content.camera_mode(), CameraMode::Login);
    let next = content.ui.create_type().map(|p| p.next).expect("Next");
    content.on_notify(&mut tree, &mut res, Notify::Activated(next));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharCreate);
    assert!(!content.model.creation.pvp, "card 0: roleplaying");
    let child = |content: &PregameContent, code| {
        content
            .ui
            .char_create()
            .and_then(|c| c.ids().child(code))
            .expect("the child")
    };
    for _ in 0..3 {
        let n = child(&content, code::STATE_NEXT);
        content.on_notify(&mut tree, &mut res, Notify::Activated(n));
        content.after_input(&mut tree, &mut res);
    }
    assert_eq!(content.camera_mode(), CameraMode::CloseUp, "Appearance");
    assert_eq!(content.wanted_character(), None, "no preview on this step");
    for _ in 0..3 {
        let n = child(&content, code::STATE_PREV);
        content.on_notify(&mut tree, &mut res, Notify::Activated(n));
        content.after_input(&mut tree, &mut res);
    }
    assert_eq!(
        content.camera_mode(),
        CameraMode::CharSelect,
        "seen: mode 3"
    );
    let n = child(&content, code::STATE_CANCEL);
    content.on_notify(&mut tree, &mut res, Notify::Activated(n));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(content.camera_mode(), CameraMode::CharSelect);
}

/// Each creation shot page shows its state, the camera in its mode.
#[test]
fn the_creation_pages_step_to_their_states() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    for (i, page) in SHOT_PAGES.iter().enumerate() {
        let Some(state) = page.create_state else {
            continue;
        };
        shot.shot_page(&mut tree, &mut res, i);
        shot.after_input(&mut tree, &mut res);
        let screen = shot.ui.char_create().expect("up");
        assert_eq!(screen.state(), Some(state), "{}", page.stem);
        let want = match state {
            CreateState::Appearance => CameraMode::CloseUp,
            CreateState::Body => CameraMode::Body,
            CreateState::Name => CameraMode::CharSelect,
            _ => CameraMode::Login,
        };
        assert_eq!(shot.camera_mode(), want, "{}", page.stem);
    }
}

/// A confirmed delete, offline: the offline server answers, the list
/// shrinks by one, the capacity stays, so an empty card takes the
/// freed place, and the current character stays selected. Deleting the
/// current character leaves nobody selected, so nobody stands. The
/// roster survives a screen switch.
#[test]
fn a_confirmed_delete_shrinks_the_roster() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    let full = content.model.roster.characters().len();
    let empties = |content: &PregameContent, tree: &mut Tree| {
        let ring = content.ui.char_select().expect("character select").ring;
        let ring = tree.control_mut::<CardRing>(ring).expect("the ring");
        (0..ring.card_count())
            .filter(|&i| ring.is_empty_slot(i))
            .count()
    };
    assert_eq!(empties(&content, &mut tree), 2);

    content.decide(PregameEvent::DeleteConfirmed { slot: 3 });
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.model.roster.characters().len(), full - 1);
    assert_eq!(empties(&content, &mut tree), 3);
    // Delta (slot 3) stood second under the demo's `SlotOrder`: the
    // saved order keeps the rest in place and an empty card takes it.
    assert_eq!(
        content.model.slot_order,
        [4, 7, 11, 9, 14, 12, 6, 13, 8, 3, 10, 1, 5]
    );
    let ring = content.ui.char_select().expect("character select").ring;
    let ring = tree.control_mut::<CardRing>(ring).expect("the ring");
    assert!(ring.is_empty_slot(ring.order()[1]), "{:?}", ring.order());
    assert_eq!(content.selected, Some(0), "the current character");
    assert_eq!(content.wanted_character(), Some(0));

    content.decide(PregameEvent::DeleteConfirmed { slot: 0 });
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.model.roster.characters().len(), full - 2);
    assert_eq!(content.selected, None, "the current character went");
    assert_eq!(content.wanted_character(), None, "nobody stands");

    // Past the list: nothing is sent and nothing changes.
    content.decide(PregameEvent::DeleteConfirmed { slot: full });
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.model.roster.characters().len(), full - 2);

    content.decide(PregameEvent::LogoutClicked);
    content.after_input(&mut tree, &mut res);
    content.decide(PregameEvent::LoginClicked);
    content.after_input(&mut tree, &mut res);
    assert_eq!(empties(&content, &mut tree), 4, "kept across a switch");
}

/// The whole flow through the tree's input: `CharDelete` on the second
/// card, its name typed (the shell's own guard), Delete;
/// the card is gone and the dialog with it.
#[test]
fn the_delete_dialog_deletes_through_the_tree() {
    fn click(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources, id: FrameId) {
        let r = tree.abs_rect(id).expect("placed");
        let d = tree.scale().to_device(r);
        let pos = [d.x + d.w * 0.5, d.y + d.h * 0.5];
        let mut notifies = tree.input(GameInput::PointerMoved(pos));
        for pressed in [true, false] {
            notifies.extend(tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        for n in notifies {
            content.on_notify(tree, res, n);
        }
        content.after_input(tree, res);
    }
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    let full = content.model.roster.characters().len();
    let screen = content.ui.char_select_mut().expect("character select");
    // Clicked before any frame time: the create
    // fade-in at rest.
    screen.finish_fade(&mut tree);
    screen.select(&mut tree, Some(1));
    let delete = screen.ids().child("CharDelete").expect("CharDelete");
    content.follow_screen();

    click(&mut content, &mut tree, &mut res, delete);
    let dialog = content
        .ui
        .char_select()
        .and_then(|s| s.delete_dialog().copied());
    let dialog = dialog.expect("the dialog is open");
    // The fixture's second card, typed as a player would: a literal.
    for ch in "Synthetic Bravo".chars() {
        for n in tree.text(ch).notifies {
            content.on_notify(&mut tree, &mut res, n);
        }
    }
    click(&mut content, &mut tree, &mut res, dialog.delete);

    assert_eq!(content.model.roster.characters().len(), full - 1);
    let screen = content.ui.char_select().expect("character select");
    assert!(screen.delete_dialog().is_none());
    assert_eq!(content.selected, Some(0));
}

/// Log In → character select → Play → (Esc) character select → Logout →
/// login, through the tree's own notifies; the login frames go with the
/// switch, and every screen keeps the backdrop first in paint order.
#[test]
fn the_flow_runs_through_the_tree() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let login = content.ui.login().map(|l| l.login);
    let Some(login) = login else {
        panic!("login is up");
    };
    content.on_notify(&mut tree, &mut res, Notify::Activated(login));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert!(
        !names(&tree).contains(&"EditPassword"),
        "the fields are gone"
    );
    let backdrop_first = |tree: &mut Tree, res: &mut Resources| {
        tree.frame(res)
            .viewports
            .first()
            .map(|slot| (slot.id, slot.at))
    };
    assert_eq!(backdrop_first(&mut tree, &mut res), Some((BACKDROP, 0)));

    let play = content.ui.char_select().map(|c| c.play);
    let Some(play) = play else {
        panic!("char select is up");
    };
    content.on_notify(&mut tree, &mut res, Notify::Activated(play));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Play);
    assert_eq!(content.wanted_character(), Some(0));
    assert!(content.escape(), "Esc on Play is taken");
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);

    let logout = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("Logout"));
    let Some(logout) = logout else {
        panic!("Logout exists");
    };
    content.on_notify(&mut tree, &mut res, Notify::Activated(logout));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Login);
    assert_eq!(content.wanted_character(), None, "no character on login");
    assert!(
        content.escape(),
        "Esc on login does nothing and does not quit"
    );
    assert_eq!(content.next, None);
    assert_eq!(backdrop_first(&mut tree, &mut res), Some((BACKDROP, 0)));
}

/// The phone's Back asks, then closes Eden on the bare login screen, though an
/// edit holds the keyboard. With the error box, the one-time-code dialog, the Options or
/// the bug report (its note focused) up it does not, and the Escape it goes on
/// as closes that alone. A sign-in under way and character select do not end
/// Eden.
#[test]
fn the_phone_s_back_closes_eden_on_the_bare_login_screen_only() {
    use eden_ui::game::{KeyEvent, Modifiers, UiKey};
    fn escape(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources) {
        for pressed in [true, false] {
            let out = tree.key(KeyEvent {
                key: UiKey::Escape,
                pressed,
                mods: Modifiers::default(),
                repeat: false,
            });
            for n in out.notifies {
                content.on_notify(tree, res, n);
            }
        }
        content.after_input(tree, res);
    }
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    assert!(tree.keyboard_captured(), "an edit has the focus");
    let asks = |content: &mut PregameContent, tree: &mut Tree, res: &mut Resources| {
        let did = content.back(tree, res);
        content.back_undone(tree);
        did == PhoneBack::Asked
    };
    assert!(
        asks(&mut content, &mut tree, &mut res),
        "the bare login screen"
    );

    let text = eden_ui::game::screens::login::login_error_text(SHOT_LOGIN_ERROR);
    content.ui.show_login_error(&mut tree, &mut res, text);
    assert!(!asks(&mut content, &mut tree, &mut res), "the error box");
    escape(&mut content, &mut tree, &mut res);
    assert!(content.ui.login_error(&tree).is_none(), "closed");
    assert!(asks(&mut content, &mut tree, &mut res));

    content.ui.show_second_factor(&mut tree, &mut res, 4);
    assert!(
        !asks(&mut content, &mut tree, &mut res),
        "the one-time code"
    );
    content.ui.close_second_factor(&mut tree);

    let options = content.ui.login().expect("login").options;
    content.on_notify(&mut tree, &mut res, Notify::Activated(options));
    content.after_input(&mut tree, &mut res);
    assert!(content.options.is_open());
    assert!(!asks(&mut content, &mut tree, &mut res), "the Options");
    escape(&mut content, &mut tree, &mut res);
    assert!(!content.options.is_open(), "closed");
    assert!(asks(&mut content, &mut tree, &mut res));

    content.screenshot(&mut tree, &mut res, Err("no frame".to_owned()));
    assert!(!asks(&mut content, &mut tree, &mut res), "the bug report");
    escape(&mut content, &mut tree, &mut res);
    assert!(asks(&mut content, &mut tree, &mut res), "the report closed");

    content.ui.open_connecting(&mut tree, &mut res);
    assert!(
        !asks(&mut content, &mut tree, &mut res),
        "a sign-in runs, its box not up yet"
    );
    content.ui.close_connecting(&mut tree);
    content.switch(&mut tree, &mut res, Screen::CharSelect);
    assert!(
        !asks(&mut content, &mut tree, &mut res),
        "character select logs out"
    );
}

/// On the bare login screen the first Back shows its text at the bottom and
/// does nothing else; the second within two seconds ends Eden. A tap or a key
/// between, or the time, makes the next one a first again, and so does a Back
/// that closed a box.
#[test]
fn the_phone_s_first_back_on_the_login_screen_asks() {
    use eden_ui::game::drop_toast::FRAME_NAME;
    use std::time::{Duration, Instant};
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let root = tree.root();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);

    let did = content.back_exit(&mut tree, &mut res, at(0));
    assert_eq!(did, PhoneBack::Asked);
    assert!(tree.find_child_by_name(root, FRAME_NAME).is_some(), "asked");
    assert!(tree.keyboard_captured(), "nothing else changed");
    let did = content.back_exit(&mut tree, &mut res, at(2_000));
    assert_eq!(did, PhoneBack::Asked, "too late");
    let did = content.back_exit(&mut tree, &mut res, at(3_000));
    assert_eq!(did, PhoneBack::Exit, "in time");

    content.back(&mut tree, &mut res);
    content.back_undone(&mut tree);
    assert!(tree.find_child_by_name(root, FRAME_NAME).is_none(), "gone");
    assert_eq!(content.back(&mut tree, &mut res), PhoneBack::Asked);

    let text = eden_ui::game::screens::login::login_error_text(SHOT_LOGIN_ERROR);
    content.ui.show_login_error(&mut tree, &mut res, text);
    assert_eq!(
        content.back(&mut tree, &mut res),
        PhoneBack::Escape,
        "it closes the box"
    );
    assert!(!content.back_twice.take_back(), "and is no first press");
}

/// Real faces: the text of the phone's first Back stands on one line of a
/// phone's window in every language, at every interface size.
#[test]
fn the_text_of_the_first_back_fits_the_login_screen_in_every_language() {
    use eden_ui::game::text::{DEFAULT_STYLE, LayoutFlags, TextRequest, measure};
    let Some(mut res) = crate::ui_demo::real_data::resources() else {
        return;
    };
    let mut widest = (0.0, 0, 0.0);
    for level in UiScaleLevel::ALL {
        for slot in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 17] {
            let mut inputs = ScaleInputs::desktop(level);
            inputs.language = u32::from(slot);
            let scale = UiScale::new(inputs, &res.heights(inputs.language), [1280, 720]);
            let line = crate::launcher::back::again_text(eden_client::ui_strings::Language(slot));
            let request = TextRequest {
                text: &eden_client::ui_art::RichText::from_text(&line),
                rect: Rect::new(0.0, 0.0, 10_000.0, 24.0),
                style: DEFAULT_STYLE,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: eden_ui::game::FrameId(0),
                generation: 0,
            };
            let [width, _] = measure(&mut res, &request, &scale);
            assert!(width > 0.0, "slot {slot} draws nothing");
            assert!(width < scale.screen[0], "slot {slot} at {level:?}: {width}");
            if width / scale.screen[0] > widest.0 {
                widest = (width / scale.screen[0], slot, width);
            }
        }
    }
    println!("widest: {widest:?} (share of the window, language, units)");
}

/// What the phone's keyboard is told on the login screen: the focused box's
/// emptiness, no tap from code, and a box or window before the screen.
#[test]
fn the_phone_keyboard_knows_the_login_screen_s_box_and_what_stands_before_it() {
    use eden_ui::game::TextFocus;
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let bare = Some(TextFocus {
        empty: true,
        covered: false,
    });
    assert_eq!(tree.text_focus(), bare);
    let login = *content.ui.login().expect("login");
    let account: Vec<u16> = "someone@example.invalid".encode_utf16().collect();
    login.restore(&mut tree, true, false, &account);
    assert_eq!(tree.text_focus(), bare, "the empty password");
    login.show_stored_password(&mut tree, true);
    let filled = tree.text_focus().expect("the password");
    assert!(!filled.empty, "the saved password's mask");
    assert!(!tree.take_text_tap(), "nobody tapped");

    content.on_notify(&mut tree, &mut res, Notify::Activated(login.options));
    content.after_input(&mut tree, &mut res);
    assert!(content.options.is_open());
    assert!(tree.text_focus().is_none_or(|f| f.covered), "the Options");
}

/// The shot's delete page opens the dialog on card 0; the card faces are
/// set on every character-select build.
#[test]
fn the_delete_page_opens_the_dialog() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    content.shot_page(&mut tree, &mut res, 2);
    content.after_input(&mut tree, &mut res);
    let dialog = content
        .ui
        .char_select()
        .and_then(|c| c.delete_dialog().map(|d| d.slot));
    assert_eq!(dialog, Some(0));
    // Re-laid once the strings landed: still open on card 0.
    assert!(content.shot_strings_landed(&mut tree, &mut res));
    let dialog = content
        .ui
        .char_select()
        .and_then(|c| c.delete_dialog().map(|d| d.slot));
    assert_eq!(dialog, Some(0));
    content.shot_page(&mut tree, &mut res, 1);
    content.after_input(&mut tree, &mut res);
    assert_eq!(
        content.ui.char_select().and_then(|c| c.delete_dialog()),
        None
    );
    // No archive, no backdrop: the faces stay placeholders and ask for
    // no render target.
    assert!(!content.faces_live);
    assert_eq!(tree.frame(&mut res).scene_textures, []);
}

/// The card heights of the character-select ring, drawn in a 800×400
/// frame; empty when the screen is not up.
fn card_heights(content: &PregameContent, tree: &mut Tree) -> Vec<f32> {
    let Some(ring) = content.ui.char_select().map(|c| c.ring) else {
        return Vec::new();
    };
    let frame = Rect::new(0.0, 0.0, 800.0, 400.0);
    tree.control_mut::<CardRing>(ring)
        .map_or_default(|r| r.places(frame).iter().map(|c| c.rect.h).collect())
}

/// Only a shot waits for the card faces: the window's content never sets
/// `shooting`, the first shot page does and it stays set.
#[test]
fn only_a_shot_waits_for_the_card_faces() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    content.after_input(&mut tree, &mut res);
    assert!(!content.shooting, "the window never waits");
    content.shot_page(&mut tree, &mut res, 1);
    content.after_input(&mut tree, &mut res);
    assert!(content.shooting);
    content.shot_page(&mut tree, &mut res, 0);
    assert!(content.shooting, "every page of a shot waits");
}

/// The empty page presses the first empty card through the tree's
/// input, as the player does. The card grows (to rest), the selection
/// clears, nobody stands, and the card is on screen. A re-sort
/// re-selects a character and the backdrop follows; the next page is
/// back on card 0.
#[test]
fn the_empty_page_presses_an_empty_card_and_nobody_stands() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let cards = shot.model.roster.characters().len();
    shot.shot_page(&mut tree, &mut res, 5);
    let ((), said) = events(|| shot.after_input(&mut tree, &mut res));
    assert!(
        said.iter().all(|(_, kind)| !kind.contains("CreateClicked")),
        "a double click: {said:?}"
    );
    let (ring, picked) = shot
        .ui
        .char_select()
        .map(|c| (c.ring, c.selected()))
        .expect("char select is up");
    assert_eq!(picked, None, "the screen's selection");
    assert_eq!((shot.selected, shot.wanted_character()), (None, None));
    assert_eq!(
        info_opacity(&shot, &mut tree),
        Some(0.0),
        "the info faded out"
    );
    // One click: no double click, so no `CreateClicked` and no switch.
    assert_eq!(shot.presses, 1);
    assert_eq!((shot.next, shot.ui.screen()), (None, Screen::CharSelect));
    let frame = tree.abs_rect(ring).expect("the ring's frame");
    let ring = tree.control_mut::<CardRing>(ring).expect("the ring");
    assert_eq!(ring.selected(), None, "an empty card leaves no selection");
    assert_eq!(ring.grown(), Some(cards), "the pressed card grows");
    let on_screen = ring.places(frame).iter().any(|p| {
        p.index == cards && p.rect.x >= frame.x && p.rect.right() <= frame.right() && p.rect.w > 1.0
    });
    assert!(on_screen, "the empty card off screen");

    let screen = shot.ui.char_select_mut().expect("char select is up");
    screen.set_sort(&mut tree, SortOrder::Alphabetize);
    shot.after_input(&mut tree, &mut res);
    assert!(shot.wanted_character().is_some(), "a re-sort re-selects");

    shot.shot_page(&mut tree, &mut res, 1);
    shot.after_input(&mut tree, &mut res);
    assert_eq!(shot.wanted_character(), Some(0), "the next page");
}

/// Info block `Info`'s opacity on the character-select screen.
fn info_opacity(content: &PregameContent, tree: &mut Tree) -> Option<f32> {
    let id = content.ui.char_select()?.ids().child("Info")?;
    tree.control_mut::<InfoBlock>(id).map(|info| info.opacity())
}

/// A still is the screen at rest: every character page's info block has
/// finished its fade-in (`INFO_FADE`), the empty page's its fade-out.
#[test]
fn every_character_page_shows_its_info_at_rest() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    for (i, page) in SHOT_PAGES.iter().enumerate() {
        shot.shot_page(&mut tree, &mut res, i);
        shot.after_input(&mut tree, &mut res);
        // Edit Account hides character select's children, the info block
        // with them.
        if page.edit_account {
            let info = shot
                .ui
                .char_select()
                .and_then(|screen| screen.ids().child("Info"))
                .expect("the info block");
            assert!(!tree.visible(info), "{}", page.stem);
            continue;
        }
        let expected = match page.screen {
            Screen::CharSelect if page.empty_pressed => Some(0.0),
            Screen::CharSelect => Some(1.0),
            _ => None,
        };
        assert_eq!(info_opacity(&shot, &mut tree), expected, "{}", page.stem);
    }
}

/// The no-press guarantee: only the empty page clicks, once, and
/// never on the login screen; the shot's login page leaves the key focus
/// on the credential edits exactly as the window's own build does.
#[test]
fn only_the_empty_page_presses_and_never_on_login() {
    let on_credentials = |content: &PregameContent, tree: &Tree| {
        let login = content.ui.login().expect("login is up");
        tree.key_focus()
            .map(|f| f == login.account || f == login.password)
    };
    let mut res = res();
    let mut window_tree = tree(&res);
    let window = PregameContent::new(&mut window_tree, &mut res, None, Screen::Login);
    let window_focus = on_credentials(&window, &window_tree);

    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let mut expected = 0;
    for (i, page) in SHOT_PAGES.iter().enumerate() {
        shot.shot_page(&mut tree, &mut res, i);
        shot.after_input(&mut tree, &mut res);
        if page.empty_pressed {
            assert_eq!(page.screen, Screen::CharSelect, "{}", page.stem);
            expected += 1;
        }
        assert_eq!(shot.presses, expected, "{}", page.stem);
        if page.login_error.is_some()
            || page.second_factor.is_some()
            || page.account_create
            || page.bug_report
        {
            // The error box, the second-factor dialog (modal), the
            // account-create dialog (the login dialog hidden under it)
            // or the bug report holds the input: not the fields.
            assert_ne!(on_credentials(&shot, &tree), Some(true), "{}", page.stem);
        } else if page.screen == Screen::Login {
            assert_eq!(on_credentials(&shot, &tree), window_focus, "{}", page.stem);
        }
    }
    assert_eq!(expected, 1, "one pressing page");
}

/// A shot page is a still picture: its cards are upright at once. The
/// window's build starts them flat (the flip-in intro runs on time).
#[test]
fn a_shot_page_finishes_the_ring_intro() {
    let mut res = res();
    let mut live_tree = tree(&res);
    let live = PregameContent::new(&mut live_tree, &mut res, None, Screen::CharSelect);
    let flat = card_heights(&live, &mut live_tree);
    assert!(
        !flat.is_empty() && flat.iter().all(|&h| h == 0.0),
        "{flat:?}"
    );
    let mut tree = tree(&res);
    let mut shot = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    shot.shot_page(&mut tree, &mut res, 1);
    shot.after_input(&mut tree, &mut res);
    let upright = card_heights(&shot, &mut tree);
    assert!(
        !upright.is_empty() && upright.iter().all(|&h| h > 0.0),
        "{upright:?}"
    );
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

/// The client's orbit formulas at rest: login is 50 units beyond the anchor and
/// 75 above it (−Z up), the eye 100 further along the same heading;
/// character select looks level-ish from +Y at 35 above.
#[test]
fn the_camera_at_rest_is_the_clients_mode() {
    let a = [10.0, 20.0, -5.0];
    let mut camera = OrbitCamera::new(a);
    let login = camera.pose();
    assert!(close(login.target, [10.0, -30.0, -80.0]), "{login:?}");
    assert!(close(login.eye, [10.0, 70.0, -80.0]), "{login:?}");
    camera.snap(CameraMode::CharSelect);
    let select = camera.pose();
    assert!(close(select.target, [10.0, 20.0, -40.0]), "{select:?}");
    let (sp, cp) = 0.019_f32.sin_cos();
    assert!(
        close(select.eye, [10.0, 20.0 + 100.0 * cp, -40.0 - 100.0 * sp]),
        "{select:?}"
    );
    assert!((camera.fov.cur - 1.309).abs() < 1e-6);
}

/// **The scene projects with the converted field of view**: the client's 1.309
/// (login, character select) draws at the game camera's 0.8629 rad vertical
/// (`map_controls::FOV_Y`), and mode 2's 0.873 at its own conversion. Fails
/// when `fov_y` hands the spring's raw value to the scene (75° vertical, the
/// backdrop 1.5x too wide).
#[test]
fn the_scene_projects_with_the_converted_field_of_view() {
    let mut camera = OrbitCamera::new([0.0; 3]);
    assert!(
        (camera.fov.cur - super::camera::PREGAME_FOV_Y).abs() < 1e-6,
        "the client's value"
    );
    assert!(
        (camera.fov_y() - crate::map_controls::FOV_Y).abs() < 1e-5,
        "login: {} vs the game camera's {}",
        camera.fov_y(),
        crate::map_controls::FOV_Y
    );
    camera.snap(CameraMode::CloseUp);
    let close_up = 2.0 * (0.6 * (super::camera::CLOSE_UP_FOV_Y / 2.0).tan()).atan();
    assert!(
        (camera.fov_y() - close_up).abs() < 1e-6,
        "{}",
        camera.fov_y()
    );
}

/// **Chapter 1's director camera projects as a fixed camera**
/// (projection kind 1): its 75° draws at 41.98° vertical in a 16:10
/// backdrop, its horizontal angle (31.54° each side) is the same at every
/// aspect, and at 4:3 it equals type 2. The slot list puts a square card
/// slot before the backdrop. Fails when the angle is handed over raw (75°), is
/// projected as type 2 (`fov_y_of_diagonal`, 49.4° at 16:10), or takes the
/// first slot's aspect (the card's 1:1).
#[test]
fn the_director_camera_projects_as_a_fixed_camera() {
    use eden_ui::game::{DeviceRect, GameViewport, ViewportId};
    let slot = |id, w, h| {
        let rect = DeviceRect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        GameViewport {
            id,
            at: 0,
            rect,
            clip: rect,
        }
    };
    let card = slot(ViewportId(7), 128.0, 128.0);
    let fov = 75.0_f32.to_radians();
    let wide = super::camera::fixed_camera_fov_y(fov, &[card, slot(BACKDROP, 1280.0, 800.0)]);
    assert!(
        (wide.to_degrees() - 41.980).abs() < 0.005,
        "{}",
        wide.to_degrees()
    );
    for (w, h) in [
        (1280.0, 800.0),
        (1920.0, 1080.0),
        (960.0, 1040.0),
        (1024.0, 768.0),
    ] {
        let fov_y = super::camera::fixed_camera_fov_y(fov, &[card, slot(BACKDROP, w, h)]);
        let half_x = ((fov_y / 2.0).tan() * w / h).atan().to_degrees();
        assert!((half_x - 31.544).abs() < 0.005, "{w}x{h}: {half_x}");
    }
    let four_three = super::camera::fixed_camera_fov_y(fov, &[slot(BACKDROP, 1024.0, 768.0)]);
    assert!((four_three - crate::options::fov_y_of_diagonal(fov)).abs() < 1e-5);
    assert!(
        (super::camera::fixed_camera_fov_y(fov, &[card]) - four_three).abs() < 1e-6,
        "no backdrop"
    );
}

/// A switch glides (the 1 s spring) instead of snapping, settles, and the
/// login yaw orbits at 0.01 rad/s.
#[test]
fn a_switch_glides_and_login_orbits() {
    let mut camera = OrbitCamera::new([0.0; 3]);
    camera.step(CameraMode::CharSelect, 0.1);
    assert!(camera.oz.cur < 75.0 && camera.oz.cur > 35.0, "{camera:?}");
    for _ in 0..600 {
        camera.step(CameraMode::CharSelect, 1.0 / 60.0);
    }
    assert!((camera.oz.cur - 35.0).abs() < 0.01, "{camera:?}");
    assert!(camera.yaw.cur.abs() < 1e-3);
    let mut orbit = OrbitCamera::new([0.0; 3]);
    for _ in 0..100 {
        orbit.step(CameraMode::Login, 0.1);
    }
    assert!((orbit.yaw.cur - 0.1).abs() < 1e-4, "{orbit:?}");
    assert!((wrap(4.0) - (4.0 - std::f32::consts::TAU)).abs() < 1e-6);
}

/// The input follows the client's table `{0, 2, 7, 7}` in every mode, character
/// select included: the login takes none, the Body page only turns, the
/// close-up and select turn, tilt (clamped) and zoom (85..=250). A drag moves
/// the camera at once and holds; the camera set keeps what it does not write
/// (close-up → select keeps all three, → Body keeps the yaw) and resets the
/// rest.
///
/// Fails on a creation-only gate (select takes no input), on a drag that
/// springs instead of holding, on the tilt's sign, or on a switch that drops a
/// kept channel.
#[test]
fn the_pregame_input_follows_the_clients_flag_table() {
    use eden_ui::game::ViewportEvent;
    // The client's turn button (right).
    const MOUSE: PregameMouse = PregameMouse { left_turns: false };
    let drag = |dx: f32, dy: f32| ViewportEvent::Drag {
        id: BACKDROP,
        delta: [dx, dy],
        buttons: eden_ui::game::DRAG_RIGHT,
    };
    let wheel = |n: f32| ViewportEvent::Wheel {
        id: BACKDROP,
        delta: n,
    };
    let settle = |c: &mut OrbitCamera, mode: CameraMode| {
        for _ in 0..600 {
            c.step(mode, 1.0 / 60.0);
        }
    };
    let k = 0.001_396_263_4_f32;

    // Login: nothing moves.
    let mut camera = OrbitCamera::new([0.0; 3]);
    camera.user_input(CameraMode::Login, &[drag(100.0, 100.0), wheel(3.0)], MOUSE);
    assert_eq!(camera.user, [0.0; 3]);

    // Select: turn, tilt and zoom, at once and held.
    let mut camera = OrbitCamera::new([0.0; 3]);
    camera.user_input(CameraMode::CharSelect, &[], MOUSE);
    settle(&mut camera, CameraMode::CharSelect);
    let (yaw, pitch, dist) = (camera.yaw.cur, camera.pitch.cur, camera.dist.cur);
    camera.user_input(
        CameraMode::CharSelect,
        &[drag(100.0, 50.0), wheel(-2.0)],
        MOUSE,
    );
    assert!(
        (camera.yaw.cur - (yaw + 100.0 * k)).abs() < 1e-5,
        "{camera:?}"
    );
    assert!(
        (camera.pitch.cur - (pitch + 50.0 * k)).abs() < 1e-5,
        "y down tilts up"
    );
    assert!((camera.dist.cur - (dist + 27.5)).abs() < 1e-4);
    let held = (camera.yaw.cur, camera.pitch.cur, camera.dist.cur);
    settle(&mut camera, CameraMode::CharSelect);
    assert!((camera.yaw.cur - held.0).abs() < 1e-4, "the drag holds");
    assert!((camera.pitch.cur - held.1).abs() < 1e-4);
    assert!((camera.dist.cur - held.2).abs() < 1e-3);
    // The clamps.
    camera.user_input(
        CameraMode::CharSelect,
        &[drag(0.0, 1e5), wheel(100.0)],
        MOUSE,
    );
    assert_eq!(camera.pitch.cur, 0.942_477_9);
    assert_eq!(camera.dist.cur, 85.0);
    camera.user_input(
        CameraMode::CharSelect,
        &[drag(0.0, -1e5), wheel(-100.0)],
        MOUSE,
    );
    assert_eq!(camera.pitch.cur, -0.245_044_23);
    assert_eq!(camera.dist.cur, 250.0);

    // Body: turns only.
    let mut camera = OrbitCamera::new([0.0; 3]);
    camera.user_input(CameraMode::Body, &[], MOUSE);
    settle(&mut camera, CameraMode::Body);
    let pitch = camera.pitch.cur;
    camera.user_input(CameraMode::Body, &[drag(10.0, 80.0), wheel(2.0)], MOUSE);
    assert!(camera.user[0] > 0.0 && camera.user[1] == 0.0 && camera.user[2] == 0.0);
    assert!((camera.pitch.cur - pitch).abs() < 1e-6);

    // Close-up → select keeps all three; → Body keeps the yaw only.
    let mut camera = OrbitCamera::new([0.0; 3]);
    camera.user_input(CameraMode::CloseUp, &[], MOUSE);
    settle(&mut camera, CameraMode::CloseUp);
    camera.user_input(
        CameraMode::CloseUp,
        &[drag(200.0, 30.0), wheel(-4.0)],
        MOUSE,
    );
    let (yaw, pitch, dist) = (camera.yaw.cur, camera.pitch.cur, camera.dist.cur);
    camera.user_input(CameraMode::CharSelect, &[], MOUSE);
    settle(&mut camera, CameraMode::CharSelect);
    assert!((camera.yaw.cur - yaw).abs() < 1e-3, "{camera:?}");
    assert!((camera.pitch.cur - pitch).abs() < 1e-3);
    assert!((camera.dist.cur - dist).abs() < 1e-2);
    camera.user_input(CameraMode::Body, &[], MOUSE);
    settle(&mut camera, CameraMode::Body);
    assert!((camera.yaw.cur - yaw).abs() < 1e-3, "Body keeps the yaw");
    assert!(
        (camera.dist.cur - 120.0).abs() < 1e-2,
        "and sets the distance"
    );
    // Select from the login resets everything.
    camera.user_input(CameraMode::Login, &[], MOUSE);
    camera.user_input(CameraMode::CharSelect, &[], MOUSE);
    assert_eq!(camera.user, [0.0; 3]);
}

#[test]
fn the_pregame_buttons_follow_the_clients_mask() {
    use eden_ui::game::{DRAG_LEFT, DRAG_MIDDLE, DRAG_RIGHT, ViewportEvent};
    let off = PregameMouse { left_turns: false };
    let on = PregameMouse { left_turns: true };
    let drag = |buttons: u8, dx: f32, dy: f32| ViewportEvent::Drag {
        id: BACKDROP,
        delta: [dx, dy],
        buttons,
    };
    let select = || {
        let mut c = OrbitCamera::new([0.0; 3]);
        c.user_input(CameraMode::CharSelect, &[], off);
        for _ in 0..600 {
            c.step(CameraMode::CharSelect, 1.0 / 60.0);
        }
        c
    };
    let k = 0.001_396_263_4_f32;

    // Right: turns and tilts; the distance stays.
    let mut c = select();
    let (yaw, pitch, dist) = (c.yaw.cur, c.pitch.cur, c.dist.cur);
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_RIGHT, 100.0, 50.0)],
        off,
    );
    assert!((c.yaw.cur - (yaw + 100.0 * k)).abs() < 1e-5);
    assert!((c.pitch.cur - (pitch + 50.0 * k)).abs() < 1e-5);
    assert_eq!(c.dist.cur, dist);

    // Left: nothing without the pref; turns and tilts with it.
    let mut c = select();
    let before = (c.yaw.cur, c.pitch.cur, c.dist.cur);
    c.user_input(CameraMode::CharSelect, &[drag(DRAG_LEFT, 100.0, 50.0)], off);
    assert_eq!(
        (c.yaw.cur, c.pitch.cur, c.dist.cur),
        before,
        "pref 0x71 off"
    );
    c.user_input(CameraMode::CharSelect, &[drag(DRAG_LEFT, 100.0, 50.0)], on);
    assert!(
        (c.yaw.cur - (before.0 + 100.0 * k)).abs() < 1e-5,
        "pref 0x71 on"
    );

    // Middle: a notch's 13.75 per 10 px, so 40 px down zooms out 55 (a drag up
    // zooms in); the turn buttons win over it; the limits hold.
    let mut c = select();
    let (yaw, dist) = (c.yaw.cur, c.dist.cur);
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_MIDDLE, 30.0, 40.0)],
        off,
    );
    assert!((c.dist.cur - (dist + 55.0)).abs() < 1e-3, "{c:?}");
    assert_eq!(c.yaw.cur, yaw, "the middle drag does not turn");
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_MIDDLE, 0.0, -20.0)],
        off,
    );
    assert!((c.dist.cur - (dist + 27.5)).abs() < 1e-3, "up zooms in");
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_MIDDLE | DRAG_RIGHT, 0.0, 400.0)],
        off,
    );
    assert!((c.dist.cur - (dist + 27.5)).abs() < 1e-3, "right wins");
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_MIDDLE, 0.0, 8000.0)],
        off,
    );
    assert_eq!(c.dist.cur, 250.0);
    c.user_input(
        CameraMode::CharSelect,
        &[drag(DRAG_MIDDLE, 0.0, -8000.0)],
        off,
    );
    assert_eq!(c.dist.cur, 85.0);
    // Body has no zoom bit: the middle drag does nothing there.
    let mut c = OrbitCamera::new([0.0; 3]);
    c.user_input(CameraMode::Body, &[], off);
    let dist = c.dist.cur;
    c.user_input(CameraMode::Body, &[drag(DRAG_MIDDLE, 0.0, -80.0)], off);
    assert_eq!(c.dist.cur, dist);

    // Body from the login keeps the yaw the orbit left.
    let mut c = OrbitCamera::new([0.0; 3]);
    c.user_input(CameraMode::Login, &[], off);
    for _ in 0..90 {
        c.step(CameraMode::Login, 1.0 / 60.0);
    }
    let orbit = c.yaw.cur;
    assert!(orbit.abs() > 1e-3, "the login orbits");
    c.user_input(CameraMode::Body, &[], off);
    for _ in 0..600 {
        c.step(CameraMode::Body, 1.0 / 60.0);
    }
    assert!((c.yaw.cur - orbit).abs() < 1e-3, "{} vs {orbit}", c.yaw.cur);
}

/// Registers, once per test run, a dispatcher that takes no event and
/// answers every callsite `Interest::sometimes`, so each event asks its
/// own thread's default ([`events`]'s collector, or none).
///
/// tracing-core 0.1.36 caches a callsite's interest process-wide; with at
/// most one dispatcher registered (`Dispatchers::has_just_one`), the
/// thread that first reaches a callsite computes it from ITS default. A
/// parallel test reaching the same WARN with no subscriber then caches
/// `never`, and [`events`] sees nothing.
fn keep_interest_per_thread() {
    use std::sync::OnceLock;
    use tracing::subscriber::Interest;
    use tracing::{Dispatch, Event, Metadata, span};

    struct Keeper;
    impl tracing::Subscriber for Keeper {
        fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
            Interest::sometimes()
        }
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, _: &Event<'_>) {}
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }
    static KEEPER: OnceLock<Dispatch> = OnceLock::new();
    KEEPER.get_or_init(|| Dispatch::new(Keeper));
}

/// Every event `f` emits on this thread, as `(level, kind field)`.
fn events<T>(f: impl FnOnce() -> T) -> (T, Vec<(tracing::Level, String)>) {
    use std::sync::{Arc, Mutex};
    use tracing::field::{Field, Visit};
    use tracing::{Event, Metadata, span};

    #[derive(Default)]
    struct Kind(String);
    impl Visit for Kind {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if field.name() == "kind" {
                self.0 = format!("{value:?}");
            }
        }
        fn record_str(&mut self, field: &Field, value: &str) {
            if field.name() == "kind" {
                value.clone_into(&mut self.0);
            }
        }
    }
    #[derive(Default)]
    struct Collector(Arc<Mutex<Vec<(tracing::Level, String)>>>);
    impl tracing::Subscriber for Collector {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, event: &Event<'_>) {
            let mut kind = Kind::default();
            event.record(&mut kind);
            let level = *event.metadata().level();
            self.0
                .lock()
                .expect("no panic in a test")
                .push((level, kind.0));
        }
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    keep_interest_per_thread();
    let collector = Collector::default();
    let seen = Arc::clone(&collector.0);
    let value = tracing::subscriber::with_default(collector, f);
    let seen = seen.lock().expect("no panic in a test").clone();
    (value, seen)
}

/// On character select a right drag on the scene turns
/// the camera and the wheel zooms it, through the tree's input path (the
/// scene frame is the camera's input). Fails when the backdrop takes no
/// pointer.
#[test]
fn a_right_drag_and_the_wheel_on_character_select_reach_its_camera() {
    use eden_ui::game::{GameInput, MouseButton};
    let mut res = res();
    let mut tree = tree(&res);
    let content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    let _ = tree.frame(&mut res);
    // Above the ring, below the top bar: the scene, no UI frame.
    let at = |dx: f32| [640.0 + dx, 300.0];
    let button = |tree: &mut Tree, pos, button, pressed| {
        let _ = tree.input(GameInput::Button {
            pos,
            button,
            pressed,
        });
    };
    let _ = tree.input(GameInput::PointerMoved(at(0.0)));
    button(&mut tree, at(0.0), MouseButton::Secondary, true);
    let _ = tree.input(GameInput::PointerMoved(at(100.0)));
    button(&mut tree, at(100.0), MouseButton::Secondary, false);
    let _ = tree.input(GameInput::Wheel {
        pos: at(100.0),
        delta: 1.0,
    });
    let events = tree.take_viewport_events();
    let mouse = PregameMouse { left_turns: false };
    let mut c = OrbitCamera::new([0.0; 3]);
    c.user_input(CameraMode::CharSelect, &[], mouse);
    for _ in 0..600 {
        c.step(CameraMode::CharSelect, 1.0 / 60.0);
    }
    let (yaw, dist) = (c.yaw.cur, c.dist.cur);
    c.user_input(CameraMode::CharSelect, &events, mouse);
    assert!(
        (c.yaw.cur - yaw).abs() > 0.1,
        "the right drag turns: {events:?}"
    );
    assert!(c.dist.cur < dist, "the wheel zooms in: {events:?}");
    // The middle drag up zooms in too.
    let up = [740.0, 260.0];
    button(&mut tree, at(100.0), MouseButton::Middle, true);
    let _ = tree.input(GameInput::PointerMoved(up));
    button(&mut tree, up, MouseButton::Middle, false);
    let dist = c.dist.cur;
    c.user_input(CameraMode::CharSelect, &tree.take_viewport_events(), mouse);
    assert!(c.dist.cur < dist, "the middle drag zooms in");
}

/// A PE32 whose one `.text` section (VA `0x0040_1000`) holds `text`, laid
/// out by hand: no byte of it comes from the game executable.
#[allow(clippy::arithmetic_side_effects, reason = "fixed header offsets")]
fn pe(text: &[u8]) -> Vec<u8> {
    let size = u32::try_from(text.len()).expect("a small section");
    let raw = size.div_ceil(0x200) * 0x200;
    let mut out = vec![0u8; 0x200 + usize::try_from(raw).expect("small")];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3C, &0x80u32.to_le_bytes());
    put(0x80, b"PE\0\0");
    put(0x84, &0x014Cu16.to_le_bytes()); // i386
    put(0x86, &1u16.to_le_bytes()); // one section
    put(0x94, &0xE0u16.to_le_bytes()); // optional header size
    put(0x96, &0x0102u16.to_le_bytes()); // executable, 32-bit
    put(0x98, &0x010Bu16.to_le_bytes()); // PE32
    put(0xB4, &0x0040_0000u32.to_le_bytes()); // image base
    put(0xB8, &0x1000u32.to_le_bytes()); // section alignment
    put(0xBC, &0x200u32.to_le_bytes()); // file alignment
    let image = 0x1000 + size.next_multiple_of(0x1000);
    put(0xD0, &image.to_le_bytes()); // image size
    put(0xD4, &0x200u32.to_le_bytes()); // header size
    put(0xF4, &16u32.to_le_bytes()); // data directories
    put(0x178, b".text\0\0\0");
    put(0x180, &size.to_le_bytes());
    put(0x184, &0x1000u32.to_le_bytes());
    put(0x188, &raw.to_le_bytes());
    put(0x18C, &0x200u32.to_le_bytes());
    put(0x19C, &0x6000_0020u32.to_le_bytes()); // code, execute, read
    put(0x200, text);
    out
}

/// The geoset creation's push run for the frame, with made-up addresses.
fn push_run(indices: u32, vertices: u32) -> Vec<u8> {
    let mut out = vec![0x68];
    out.extend(indices.to_le_bytes());
    out.extend([0x68, 0xF6, 0x03, 0, 0, 0x68]);
    out.extend(vertices.to_le_bytes());
    out.extend([0x68, 0x07, 0x01, 0, 0, 0x68, 0xB8, 0, 0, 0]);
    out
}

/// An exe that will not give a mesh is an empty mesh after one WARN
/// naming the error's kind, for each kind; never a panic. The kinds come
/// out distinct, which also shows the hand-built PE parses.
#[test]
fn an_unusable_exe_is_an_empty_card_frame_and_one_warning() {
    const VERTICES: u32 = 0x0040_2000;
    let dir = std::env::temp_dir().join(format!("eden-card-frame-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut shape = push_run(0x0040_3000, VERTICES);
    // A stub that stores 1.0 at `VERTICES` and returns: one
    // float written where 1472 are needed.
    shape.extend([0x55, 0x8B, 0xEC, 0xD9, 0xE8, 0xD9, 0x1D]);
    shape.extend(VERTICES.to_le_bytes());
    shape.extend([0x5D, 0xC3]);
    let cases: [(&str, Option<Vec<u8>>, &str); 5] = [
        ("missing", None, "exe"),
        (
            "garbage",
            Some(b"not a portable executable".to_vec()),
            "exe",
        ),
        ("no-anchor", Some(pe(&[0x90; 64])), "anchor"),
        (
            "no-initializer",
            Some(pe(&push_run(0x0040_3000, VERTICES))),
            "initializer",
        ),
        ("one-float", Some(pe(&shape)), "shape"),
    ];
    for (name, bytes, kind) in cases {
        let exe = dir.join(name).join("Gw.exe");
        std::fs::create_dir_all(exe.parent().expect("has a dir")).expect("case dir");
        if let Some(bytes) = bytes {
            std::fs::write(&exe, bytes).expect("write the case");
        }
        let (mesh, said) = events(|| card_frame_mesh_from(Some(exe.as_path())));
        assert!(mesh.is_empty(), "{name}");
        assert_eq!(said, [(tracing::Level::WARN, kind.to_owned())], "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The frame the character-select ring holds when the model carries
/// `mesh`.
fn ring_frame(mesh: CardFrameMesh) -> CardFrameMesh {
    let mut res = res();
    let mut tree = tree(&res);
    let mut model = PregameModel::demo();
    model.card_frame = mesh;
    let content = PregameContent::with_model(&mut tree, &mut res, None, Screen::CharSelect, model);
    let ring = content
        .ui
        .char_select()
        .map(|c| c.ring)
        .expect("char select is up");
    tree.control_mut::<CardRing>(ring)
        .map(|r| r.frame_mesh().clone())
        .expect("the ring is a CardRing")
}

/// No archive, or an exe that will not open: an empty mesh, and the ring
/// draws its parametric frame. With no archive nothing is read and nothing
/// said.
#[test]
fn an_empty_card_frame_leaves_the_ring_its_parametric_frame() {
    let missing = std::env::temp_dir()
        .join(format!("eden-no-exe-{}", std::process::id()))
        .join("Gw.exe");
    let (none, said) = events(|| card_frame_mesh_from(None));
    assert_eq!(said, []);
    for mesh in [none, card_frame_mesh_from(Some(missing.as_path()))] {
        assert!(mesh.is_empty());
        assert_eq!(ring_frame(mesh), parametric_frame());
    }
}

/// Makes a skip a failure; the same variable as the crate's other
/// retail-gated tests.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(!required, "{REQUIRE_ENV}=1 but {reason}");
    println!("SKIPPED -- NOT A PASS: {reason}");
}

/// The shipped path on the retail exe: the frame the geoset creation builds,
/// 184 vertices and 1014 indices, no WARN, and the ring holds it rather
/// than its parametric frame. Counts only; no mesh bytes.
#[test]
#[ignore = "requires the real Gw.exe beside EDEN_GAME_DAT; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_exe_gives_the_ring_its_frame_mesh() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        announce_skip("set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    };
    let exe = game_exe(std::path::Path::new(&dat));
    if !exe.is_file() {
        announce_skip(&format!("no {}", exe.display()));
        return;
    }
    let (mesh, said) = events(|| card_frame_mesh_from(Some(&exe)));
    assert_eq!(said, []);
    assert!(!mesh.is_empty());
    assert_eq!((mesh.vertices().len(), mesh.indices().len()), (184, 1014));
    let held = ring_frame(mesh.clone());
    assert!(held == mesh && held != parametric_frame());
}

/// The pregame opens Eden's container and the retail archive only,
/// through the chain with no network arm (the needles are split so this
/// test does not find itself).
#[test]
fn nothing_here_opens_the_network_chain() {
    // The negative control: the needles do fire (split like them).
    assert!(names_network_chain(concat!("x.open_or", "_network(None)")));
    assert!(names_network_chain(concat!(
        "PregameLoader::",
        "open(root)"
    )));
    let backdrop = include_str!("backdrop.rs");
    for (name, source) in [
        ("ui_pregame.rs", include_str!("../ui_pregame.rs")),
        (
            "game_tables.rs",
            include_str!("../../../eden-base/src/game_tables.rs"),
        ),
        ("backdrop.rs", backdrop),
        ("camera.rs", include_str!("camera.rs")),
        ("flow.rs", include_str!("flow.rs")),
        ("shot.rs", include_str!("shot.rs")),
    ] {
        assert!(
            !names_network_chain(source),
            "{name} names the network chain"
        );
    }
    assert!(backdrop.contains(concat!("open_container", "_then_legacy")));
}

/// Whether `source` names a constructor whose chain has a network arm.
fn names_network_chain(source: &str) -> bool {
    [
        concat!("open_or", "_network"),
        concat!("PregameLoader::", "open("),
    ]
    .iter()
    .any(|needle| source.contains(needle))
}

/// No container and no archive: no backdrop (the placeholder faces),
/// never a network source. An archive alone serves it.
#[test]
fn no_container_and_no_archive_is_no_backdrop() {
    let root = std::env::temp_dir().join(format!("eden-no-container-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("a scratch dir");
    assert!(super::backdrop::backdrop_loader(Some(&root), None).is_none());
    if let Some(dat) = std::env::var_os("EDEN_GAME_DAT") {
        let loader =
            super::backdrop::backdrop_loader(Some(&root), Some(std::path::Path::new(&dat)))
                .expect("the archive alone");
        assert_eq!(loader.source_name(), "gw-dat");
    } else {
        announce_skip("set EDEN_GAME_DAT for the archive-alone half");
    }
    std::fs::remove_dir_all(&root).expect("the scratch dir goes");
}

/// With `EDEN_GAME_DAT` unset the default
/// container alone serves the backdrop, and it is not a network chain.
#[test]
#[ignore = "requires a local -image container at the default root; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_container_alone_serves_the_backdrop() {
    let Some(loader) = super::backdrop::backdrop_loader(None, None) else {
        announce_skip("no usable container at the default root");
        return;
    };
    assert!(!loader.is_network_only(), "{}", loader.source_name());
    let subjects = loader.subjects(DEMO_CHAPTER_PREF, None);
    assert!(!subjects.scene.is_empty(), "the chapter's scene decodes");
}

/// `card`'s geometry fields, nameless (the fixture's cards are not `Clone`).
fn nameless(card: &CharacterCard) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new(String::new()),
        error: card.error,
        last_outpost: card.last_outpost,
        campaign: card.campaign,
        level: card.level,
        is_pvp: card.is_pvp,
        helm_shown: card.helm_shown,
        has_guild: card.has_guild,
        primary_profession: card.primary_profession,
        secondary_profession: card.secondary_profession,
        appearance_word: card.appearance_word,
        worn: card.worn.clone(),
        dye: card.dye.clone(),
        beta_modes: card.beta_modes,
    }
}

/// Real archive and device: the roster is swapped between two
/// frames with the selection kept on card 0. The character standing is
/// the new roster's card 0, not what the ring's preload decoded at index
/// 0 for the old roster, in a shot (which waits for the new cards) and in
/// the window (which does not).
#[test]
fn a_new_roster_stands_its_own_character() {
    use eden_ui::game::viewport::{CARD_TEXELS, card_scene};
    use eden_ui::game::{GameSceneTexture, TextureRef};

    let old = eden_ui::demo::demo_characters();
    let last = old.characters().len() - 1;
    let requests: Vec<GameSceneTexture> = (0..=last)
        .map(|i| GameSceneTexture {
            id: card_scene(i).expect("a card id"),
            tex: TextureRef(100 + u64::try_from(i).expect("small")),
            size: CARD_TEXELS,
        })
        .collect();
    let frame = ViewportFrameInput {
        events: &[],
        scene_textures: &requests,
        viewports: &[],
        dt: 0.0,
    };
    for shooting in [true, false] {
        let Some(mut ui) = retail_device() else {
            return;
        };
        let viewports = ui.viewports().expect("a depth-capable pass");
        let mut res = res();
        let mut tree = tree(&res);
        let mut content = loaded(
            viewports,
            &mut res,
            &mut tree,
            Screen::CharSelect,
            PregameModel::demo(),
        );
        let mut stand =
            |content: &mut PregameContent, card: usize| standing(content, viewports, &frame, card);
        // The old roster, preloaded (a shot waits): its last card, then 0.
        content.shooting = true;
        let old_last = stand(&mut content, last);
        let old_first = stand(&mut content, 0);
        assert!(
            old_last.is_some() && old_last != old_first,
            "tells them apart"
        );
        assert!(
            matches!(content.thumbnails.preloaded(0), Loading::Ready(_)),
            "preloaded"
        );

        let mut new = PregameCharacters::from_login(2, 8, vec![1, 2, 3, 4, 5]);
        for card in old.characters().iter().rev() {
            new.push(nameless(card));
        }
        content.model.roster = std::sync::Arc::new(new);
        content.shooting = shooting;
        assert_eq!(
            stand(&mut content, 0),
            old_last,
            "shooting {shooting}: the new card 0 stands"
        );
    }
}

/// One loaded backdrop (archive, device). Its frame clock holds the
/// environment's scrolling parts (`load_environment`'s scroll), so
/// `Backdrop::aim` steps the aurora's and the flames' channels every frame as
/// the model animate does: **fails when** `Backdrop::load` drops the scroll
/// instead of handing it to `PropClock::set_uv`. A card the loader refuses
/// (an appearance word naming no race) stands nobody, not the character
/// selected before it. The creation preview takes the character zone, as
/// select's character does (the scene's prepare zone-lights every char slot,
/// the creation doll included): **fails when** `stand_create` loads the parts
/// without `light_by_character_zone`.
#[test]
fn a_loaded_backdrop_scrolls_stands_no_refused_card_and_zones_the_preview() {
    let Some(mut ui) = retail_device() else {
        return;
    };
    let viewports = ui.viewports().expect("a depth-capable pass");
    let demo = eden_ui::demo::demo_characters();
    let mut roster = PregameCharacters::from_login(2, 8, vec![1, 2, 3, 4, 5]);
    for card in demo.characters() {
        roster.push(nameless(card));
    }
    let refused = demo.characters().len();
    roster.push(CharacterCard {
        appearance_word: u32::MAX,
        ..nameless(&demo.characters()[0])
    });
    let mut model = PregameModel::demo();
    model.roster = std::sync::Arc::new(roster);
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = loaded(viewports, &mut res, &mut tree, Screen::CharSelect, model);
    let backdrop = content.backdrop.as_ref().expect("the backdrop loads");
    assert!(
        backdrop.effects.scrolling() > 0,
        "the backdrop's clock holds no scrolling part"
    );
    let card = content.model.roster.characters().get(refused);
    assert!(backdrop.loader.character(card).is_err(), "refused");
    // No card targets asked for: every character comes from the loader.
    assert!(standing(&mut content, viewports, &NO_TARGETS, 0).is_some());
    assert_eq!(
        standing(&mut content, viewports, &NO_TARGETS, refused),
        None
    );

    // Nobody stands now: every character part from here is the preview's.
    let appearance = content.model.roster.characters()[0].appearance_word;
    let card = super::backdrop::create_slot_card(CreateLook {
        appearance,
        chapter: 1,
        dye: 0,
    });
    let backdrop = content.backdrop.as_mut().expect("the backdrop loads");
    backdrop.stand_create(viewports, &card).expect("stands");
    let scene = viewports.scene(BACKDROP.0).expect("the backdrop scene");
    let (all, zoned) = scene.character_zone_parts(Subject::Character);
    assert!(all > 0, "the preview stands");
    assert_eq!(zoned, all, "every preview part is zone-lit");
}

/// The empty card on the real backdrop (archive, device): the empty page's press
/// clears the selection and the backdrop stands nobody; the character
/// page before it stands card 0.
#[test]
fn the_empty_page_stands_nobody_in_the_backdrop() {
    let Some(mut ui) = retail_device() else {
        return;
    };
    let viewports = ui.viewports().expect("a depth-capable pass");
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = loaded(
        viewports,
        &mut res,
        &mut tree,
        Screen::Login,
        PregameModel::demo(),
    );
    let mut page = |shot: &mut PregameContent, page: usize| {
        shot.shot_page(&mut tree, &mut res, page);
        shot.after_input(&mut tree, &mut res);
        shot.feed_viewports(viewports, &NO_TARGETS)
            .expect("a frame");
        viewports
            .scene(BACKDROP.0)
            .and_then(|scene| scene.subject_bounds(Subject::Character))
    };
    assert!(page(&mut shot, 1).is_some(), "card 0 stands");
    assert_eq!(page(&mut shot, 5), None, "nobody stands");
}

/// Creation's dolls, on the real backdrop (archive, device): the Sex page
/// starts the doll worker (its prefetch); its two cards, waited for as a
/// still does, show their built dolls, and each holds its image without its
/// scene (a rendered doll frees its pages). Character select after it holds
/// no doll and no worker.
#[test]
fn leaving_creation_drops_the_dolls_and_their_worker() {
    use eden_ui::game::screens::char_create::{SEX_CARD_TEXELS, create_scene};
    use eden_ui::game::{GameSceneTexture, TextureRef};
    let Some(mut ui) = retail_device() else {
        return;
    };
    let viewports = ui.viewports().expect("a depth-capable pass");
    let mut res = res();
    let mut tree = tree(&res);
    let mut shot = loaded(
        viewports,
        &mut res,
        &mut tree,
        Screen::Login,
        PregameModel::demo(),
    );
    let cards: Vec<GameSceneTexture> = (0..2)
        .map(|i| GameSceneTexture {
            id: create_scene(i).expect("a scene"),
            tex: TextureRef(0x7000 + u64::try_from(i).expect("small")),
            size: SEX_CARD_TEXELS,
        })
        .collect();
    let frame = ViewportFrameInput {
        events: &[],
        scene_textures: &cards,
        viewports: &[],
        dt: 0.0,
    };
    let sex = SHOT_PAGES
        .iter()
        .position(|p| p.create_state == Some(CreateState::Sex))
        .expect("the Sex page");
    for (page, holds) in [(sex, true), (1, false)] {
        shot.shot_page(&mut tree, &mut res, page);
        shot.after_input(&mut tree, &mut res);
        shot.feed_viewports(viewports, &frame).expect("a frame");
        assert_eq!(
            !shot.create_dolls.holds_nothing(),
            holds,
            "{}",
            SHOT_PAGES[page].stem
        );
        if holds {
            assert!(
                shot.create_dolls.shows_finished(&[0, 1]),
                "both cards built"
            );
            for card in &cards {
                assert!(
                    viewports.target_texture(card.id.0).is_some(),
                    "{:?} shown on the Sex page",
                    card.id
                );
                // `target_scene` marks a target dirty: harmless here, where
                // nothing renders and leaving removes the targets.
                assert!(
                    viewports.target_scene(card.id.0).is_none(),
                    "{:?} holds no scene",
                    card.id
                );
            }
        }
    }
    for card in &cards {
        assert!(
            viewports.target_texture(card.id.0).is_none(),
            "{:?} target removed on leaving",
            card.id
        );
    }
}

/// The window reaches the pregame through its scene: a texture pack dropped
/// on the login screen installs that way. **Fails if** the content offers no
/// `Content::as_any_mut`: the drop is then ignored without a word.
#[test]
fn a_dropped_pack_reaches_the_pregame() {
    use crate::ui_demo::{DEMO_SIZE, DemoError, GameScene};
    let mut scene = match GameScene::open(DEMO_SIZE, UiScaleLevel::Normal, PregameContent::build) {
        Err(DemoError::NoArchive) => {
            println!("SKIPPED -- NOT A PASS: no Gw.dat is set or installed");
            return;
        }
        opened => opened.expect("the scene opens"),
    };
    let reached = scene.with_content_strings(|_: &mut PregameContent, _, _, _| ());
    assert!(reached.is_some(), "the drop finds no pregame");
}

/// Real archive, two devices: the screens whose renderer was lost draw the
/// same picture on the next one: character select (the backdrop, the
/// character standing in it, the ring's cards) and creation's Sex page (its
/// dolls). **Fails if** the content still counts any of them as built, a
/// worker still builds on the lost device, or the camera does not start at
/// rest. With no backdrop (its files will not load) they draw too: **fails
/// if** creation's dolls wait for one.
/// The backdrop's clocks are held at one time on both devices, so a slow
/// machine draws the same picture.
#[test]
#[ignore = "reads EDEN_GAME_DAT; a device"]
fn a_new_renderer_draws_the_same_screens() {
    use crate::epaint_adapter::UiFrame;
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    /// Long enough for the fires to burn.
    const HELD_SECONDS: f32 = 2.0;
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        announce_skip("set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let device = || {
        crate::gpu_test::or_skip("the screens after a lost device", || {
            eden_render::OffscreenUi::headless_with_viewports(DEMO_SIZE)
        })
    };
    let draw = |scene: &mut GameScene, ui: &mut eden_render::OffscreenUi| {
        let mut picture = Vec::new();
        // Twice: the ring takes its cards' targets once the backdrop stands.
        for _ in 0..2 {
            let (gw, textures, _) = crate::ui_shot::settle(scene);
            scene
                .feed_viewports(ui.viewports(), &gw)
                .expect("no GPU condition");
            let frame = UiFrame::game_then_egui(&gw, &[], 1.0);
            let meshes = frame.meshes();
            let segments = frame.segments(&meshes);
            picture = ui
                .render_segments(scene.clear(), &textures.uploads(), &segments)
                .expect("drawn");
        }
        picture
    };
    // The backdrop on `ui`, its clocks held.
    let load = |scene: &mut GameScene, ui: &mut eden_render::OffscreenUi| {
        scene.load_viewports(ui.viewports());
        scene
            .with_content_strings(|content: &mut PregameContent, _, _, _| {
                let backdrop = content.backdrop.as_mut().expect("the backdrop loads");
                backdrop.hold(ui.viewports().expect("viewports"), HELD_SECONDS);
            })
            .expect("the pregame");
    };
    // The texels that changed by more than a rounding.
    let changed = |a: &[u8], b: &[u8]| {
        let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
        let far = |(a, b): &(&[u8; 4], &[u8; 4])| (0..3).any(|c| a[c].abs_diff(b[c]) > 32);
        a.iter().zip(b).filter(far).count()
    };
    for stem in ["pregame_charselect", "pregame_create_sex"] {
        let (Some(mut lost), Some(mut next), Some(mut bare)) = (device(), device(), device())
        else {
            return;
        };
        let mut scene = GameScene::open(DEMO_SIZE, UiScaleLevel::Normal, PregameContent::build)
            .expect("the scene opens");
        let page = SHOT_STEMS.iter().position(|s| *s == stem).expect("a page");
        load(&mut scene, &mut lost);
        crate::ui_shot::script(&mut scene, page);
        let before = draw(&mut scene, &mut lost);
        drop(lost);
        scene.new_renderer();
        load(&mut scene, &mut next);
        let after = draw(&mut scene, &mut next);
        assert_eq!(before.len(), after.len());
        let (moved, all) = (changed(&before, &after), before.as_chunks::<4>().0.len());
        println!("{stem}: {moved} of {all} texels changed");
        assert!(moved * 100 < all, "{stem}: {moved} of {all} texels changed");
        // Lost again, and no backdrop loads: the ring asks for no target.
        scene.new_renderer();
        let (gw, _, _) = crate::ui_shot::settle(&mut scene);
        if stem == "pregame_charselect" {
            assert!(gw.scene_textures.is_empty(), "the placeholder faces");
        }
        // The textures of that frame reached no renderer: sent again.
        scene.new_renderer();
        draw(&mut scene, &mut bare);
    }
}

/// `card` selected, frames fed until the preload has it (nobody else stands
/// meanwhile): the bounds of the character standing
/// in the backdrop, `None` for nobody.
fn standing(
    content: &mut PregameContent,
    viewports: &mut UiViewports,
    frame: &ViewportFrameInput<'_>,
    card: usize,
) -> Option<([f32; 3], [f32; 3])> {
    content.selected = Some(card);
    let began = std::time::Instant::now();
    let mut before = None;
    loop {
        content.feed_viewports(viewports, frame).expect("a frame");
        let stands = viewports
            .scene(BACKDROP.0)
            .and_then(|scene| scene.subject_bounds(Subject::Character));
        if !matches!(content.thumbnails.preloaded(card), Loading::Coming) {
            assert!(before.is_none() || before == stands, "another stood");
            return stands;
        }
        before = before.or(stands);
        assert!(began.elapsed().as_secs() < 30, "the card never came");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// A frame that asks for no card target.
const NO_TARGETS: ViewportFrameInput<'static> = ViewportFrameInput {
    events: &[],
    scene_textures: &[],
    viewports: &[],
    dt: 0.0,
};

/// [`device`] for a test over the retail backdrop; `None` (announced) also
/// without `EDEN_GAME_DAT`.
fn retail_device() -> Option<eden_render::OffscreenUi> {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        announce_skip("set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    }
    device()
}

/// The pregame on `screen` over `model`, its backdrop loaded into
/// `viewports`.
fn loaded(
    viewports: &mut UiViewports,
    res: &mut Resources,
    tree: &mut Tree,
    screen: Screen,
    model: PregameModel,
) -> PregameContent {
    let mut content = PregameContent::with_model(tree, res, None, screen, model);
    content.load_viewports(Some(viewports));
    assert!(content.backdrop.is_some(), "the backdrop loads");
    content
}

/// A headless device with a viewport pass; `None` (announced, a failure
/// under `EDEN_REQUIRE_VULKAN=1`) without one.
fn device() -> Option<eden_render::OffscreenUi> {
    crate::gpu_test::or_skip("the pregame viewports", || {
        eden_render::OffscreenUi::headless_with_viewports([16, 16])
    })
}

/// A click on the logo shows the next row and saves it; the saved row is what
/// the screen shows; a value the pref cannot hold is row 0.
///
/// Fails when the clicked row is not saved.
#[test]
fn the_logo_click_is_saved_and_the_saved_row_shown() {
    use eden_client::options::{EdenPref, PrefId};
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::Login);
    let login = content.ui.login().copied().expect("the login screen");
    let pref = PrefId::Eden(EdenPref::LoginLogo);
    assert_eq!(
        (content.options.pref(pref), login.logo_row(&mut tree)),
        (0, 0),
        "fresh: row 0"
    );
    content.on_notify(&mut tree, &mut res, Notify::Activated(login.logo));
    assert_eq!(
        (content.options.pref(pref), login.logo_row(&mut tree)),
        (1, 1)
    );
    content.options.set_pref(pref, 6);
    content.sync_logo(&mut tree);
    assert_eq!(login.logo_row(&mut tree), 6, "the saved row");
    content.options.set_pref(pref, 99);
    content.sync_logo(&mut tree);
    assert_eq!(
        (content.options.pref(pref), login.logo_row(&mut tree)),
        (0, 0),
        "out of range: 0"
    );
    for _ in 0..8 {
        content.on_notify(&mut tree, &mut res, Notify::Activated(login.logo));
    }
    assert_eq!(content.options.pref(pref), 0, "eight clicks wrap");
}
