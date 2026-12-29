//! Tests of the creation screens: the child table per state, the
//! navigation, the camera modes, the clicks, the forms and the type picker.

use super::*;
use crate::game::card_select::CardSelectParams;
use crate::game::screens::create_type::{self, CreateTypeScreen};
use crate::game::screens::{CreationModel, PregameUi, Screen, char_select};
use crate::game::{KeyEvent, Modifiers, UiKey};

/// The child table is in ascending name order and each code is its place in
/// that order (the `code` constants agree).
#[test]
fn the_children_are_in_name_order_and_numbered_by_it() {
    assert!(CHILDREN.windows(2).all(|w| w[0].name < w[1].name));
    for (i, d) in CHILDREN.iter().enumerate() {
        assert_eq!(usize::try_from(d.code), Ok(i), "{}", d.name);
    }
    let named = |c: u32| CHILDREN.iter().find(|d| d.code == c).map(|d| d.name);
    assert_eq!(named(code::PROFESSION), Some("Profession"));
    assert_eq!(named(code::STATE_TITLE), Some("StateTitle"));
}

fn setup() -> (Tree, Resources, PregameModel) {
    (
        crate::game::test_support::stepped_tree([1024, 768]),
        crate::game::test_support::stepped_resources(),
        PregameModel::demo(),
    )
}

fn ui_at(screen: Screen) -> (Tree, Resources, PregameUi, PregameModel) {
    let model = PregameModel::demo();
    let (tree, res, ui) = crate::game::test_support::pregame_ui([1024, 768], screen, &model);
    (tree, res, ui, model)
}

fn click_notify(ui: &PregameUi, code: u32) -> Notify {
    let id = ui
        .char_create()
        .and_then(|c| c.ids().child(code))
        .expect("the child");
    Notify::Activated(id)
}

/// The names shown in each state, written out by hand from the client's masks.
#[test]
fn every_state_shows_exactly_its_children() {
    let want: [&[&str]; 6] = [
        &["Chapter", "State", "StateCancel", "StateNext", "StateTitle"],
        &[
            "Profession",
            "State",
            "StateNext",
            "StatePrev",
            "StateTitle",
        ],
        &["Sex", "State", "StateNext", "StatePrev", "StateTitle"],
        &[
            "Appearance",
            "Doll",
            "State",
            "StateNext",
            "StatePrev",
            "StateTitle",
        ],
        &[
            "BodyScale",
            "Doll",
            "ItemColor",
            "State",
            "StateNext",
            "StatePrev",
            "StateTitle",
        ],
        &[
            "CameraHelp",
            "Doll",
            "Modes",
            "Name",
            "State",
            "StateCreate",
            "StatePrev",
            "StateTitle",
        ],
    ];
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    for (i, names) in want.iter().enumerate() {
        let state = CreateState::from_index(i).expect("a state");
        let cc = ui.char_create_mut().expect("up");
        cc.set_state(&mut tree, None, state);
        let shown: Vec<&str> = CHILDREN
            .iter()
            .zip(cc.ids().children)
            .filter(|&(_, id)| tree.visible(id))
            .map(|(d, _)| d.name)
            .collect();
        assert_eq!(&shown, names, "state {i}");
        assert_eq!(cc.state(), Some(state));
    }
    let _ = (&mut res, model);
}

#[test]
fn the_nav_steps_through_all_six_states_both_ways() {
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    let state = |ui: &PregameUi| ui.char_create().and_then(CharCreateScreen::state);
    assert_eq!(state(&ui), Some(CreateState::Campaign));
    for i in 1..6 {
        let n = click_notify(&ui, code::STATE_NEXT);
        let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
        assert_eq!(state(&ui), CreateState::from_index(i));
    }
    // Next is hidden on Name; a stale click moves nothing.
    let n = click_notify(&ui, code::STATE_NEXT);
    let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
    assert_eq!(state(&ui), Some(CreateState::Name));
    for i in (0..5).rev() {
        let n = click_notify(&ui, code::STATE_PREV);
        let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
        assert_eq!(state(&ui), CreateState::from_index(i));
    }
    let n = click_notify(&ui, code::STATE_CANCEL);
    let ev = ui.events(&mut tree, &mut res, &[n], &model, None);
    assert_eq!(ev, vec![PregameEvent::CreateCancelled]);
    assert_eq!(state(&ui), Some(CreateState::Campaign), "the shell decides");
}

/// The client's table: 0, 0, 0, 2, 1, 3, then 3 on revisiting 0..2.
#[test]
fn the_camera_mode_follows_the_states_as_events() {
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    assert_eq!(ui.char_create().map(CharCreateScreen::camera_mode), Some(0));
    let mut sent = Vec::new();
    let mut walk = |code, times| {
        for _ in 0..times {
            let n = click_notify(&ui, code);
            for ev in ui.events(&mut tree, &mut res, &[n], &model, None) {
                if let PregameEvent::PreviewCamera { mode } = ev {
                    sent.push(mode);
                }
            }
        }
    };
    walk(code::STATE_NEXT, 5);
    walk(code::STATE_PREV, 5);
    // 0 → 0 → 0 raise no event; then 2, 1, 3; back: 1 (Body), 2, 3 (Sex, seen).
    assert_eq!(sent, vec![2, 1, 3, 1, 2, 3]);
}

#[test]
fn every_nav_click_plays_one_click() {
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    let _ = tree.frame(&mut res);
    for code in [code::STATE_NEXT, code::STATE_PREV, code::STATE_CANCEL] {
        let n = click_notify(&ui, code);
        let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
        let sounds = tree.frame(&mut res).sounds;
        assert_eq!(sounds, vec![CLICK_SOUND], "code {code}");
    }
}

#[test]
fn enter_is_next_and_escape_is_back() {
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    let key = |key| KeyEvent {
        key,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    };
    let r = tree.key(key(UiKey::Enter));
    tree.key(KeyEvent {
        pressed: false,
        ..key(UiKey::Enter)
    });
    let _ = ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    assert_eq!(
        ui.char_create().and_then(CharCreateScreen::state),
        Some(CreateState::Profession)
    );
    let r = tree.key(key(UiKey::Escape));
    let _ = ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    assert_eq!(
        ui.char_create().and_then(CharCreateScreen::state),
        Some(CreateState::Campaign)
    );
    // On the first state Escape is `StateCancel`: creation is left.
    let r = tree.key(key(UiKey::Escape));
    let ev = ui.events(&mut tree, &mut res, &r.notifies, &model, None);
    assert_eq!(ev, vec![PregameEvent::CreateCancelled]);
}

/// The plain forms cover every state: the step bar and its two buttons at
/// the bottom, the doll above them.
#[test]
fn the_plain_forms_place_the_nav() {
    let (mut tree, _, mut ui, _) = ui_at(Screen::CharCreate);
    for name in STATE_FORMS {
        assert!(PLAIN.forms().form(name).is_some(), "{name}");
    }
    let cc = ui.char_create_mut().expect("up");
    let ids = *cc.ids();
    let rect = |tree: &Tree, code| {
        ids.child(code)
            .and_then(|id| tree.rect(id))
            .expect("placed")
    };
    let screen = tree.content_size(cc.frame);
    let bar = rect(&tree, code::STATE);
    assert_eq!((bar.x, bar.w, bar.bottom()), (0.0, screen[0], screen[1]));
    let next = rect(&tree, code::STATE_NEXT);
    let cancel = rect(&tree, code::STATE_CANCEL);
    assert!(cancel.right() <= next.x && next.right() <= screen[0]);
    assert!(next.y >= bar.y && next.bottom() <= bar.bottom());
    cc.set_state(&mut tree, None, CreateState::Name);
    let doll = rect(&tree, code::DOLL);
    assert!(rect(&tree, code::NAME).right() <= doll.x);
    assert!(doll.bottom() <= rect(&tree, code::STATE).y);
    assert_eq!(rect(&tree, code::STATE_CREATE), next, "in Next's place");
}

fn type_setup(creation: CreationModel) -> (Tree, Resources, PregameUi, PregameModel) {
    let (mut tree, mut res, mut model) = setup();
    model.creation = creation;
    let ui = PregameUi::new(
        &mut tree,
        &mut res,
        None,
        Screen::CreateType,
        &model,
        char_select::guard_unavailable,
    );
    (tree, res, ui, model)
}

fn picker(ui: &PregameUi) -> &CreateTypeScreen {
    ui.create_type().expect("the picker is up")
}

#[test]
fn the_type_picker_selects_by_the_masks_and_greys_an_empty_one() {
    for (pvm, pvp, want, enabled) in [
        (0x0e, 0x0e, Some(0), [true, true]),
        (0x00, 0x0e, Some(1), [false, true]),
        (0x02, 0x00, Some(0), [true, false]),
        (0x00, 0x00, None, [false, false]),
    ] {
        let (mut tree, _, ui, _) = type_setup(CreationModel {
            chapter_mask_pvm: pvm,
            chapter_mask_pvp: pvp,
            ..CreationModel::DEMO
        });
        let cards = picker(&ui).cards;
        let deck = tree.control_mut::<cards::ArtCards>(cards).expect("cards");
        assert_eq!(deck.selected(), want, "{pvm:#x} {pvp:#x}");
        let got: Vec<bool> = deck.cards().iter().map(|c| c.enabled).collect();
        assert_eq!(got, enabled);
        assert_eq!(deck.select_ref().params(), &CardSelectParams::TYPE_PICKER);
        assert_eq!(
            deck.cards()
                .iter()
                .map(|c| (c.art, c.text))
                .collect::<Vec<_>>(),
            vec![
                (
                    Some(create_type::ART_ROLEPLAY),
                    Some(create_type::ROLEPLAY_TEXT)
                ),
                (Some(create_type::ART_PVP), Some(create_type::PVP_TEXT)),
            ]
        );
    }
}

#[test]
fn next_chooses_the_selected_type_and_back_leaves_with_a_click() {
    let (mut tree, mut res, mut ui, model) = type_setup(CreationModel::DEMO);
    let _ = tree.frame(&mut res);
    let (next, back, cards) = {
        let p = picker(&ui);
        (p.next, p.back, p.cards)
    };
    let ev = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(next)],
        &model,
        None,
    );
    assert_eq!(ev, vec![PregameEvent::CreateTypeChosen { pvp: false }]);
    assert_eq!(tree.frame(&mut res).sounds, vec![CLICK_SOUND]);
    if let Some(deck) = tree.control_mut::<cards::ArtCards>(cards) {
        deck.select(1, false);
    }
    // A card's activation chooses it without a click.
    let ev = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(cards)],
        &model,
        None,
    );
    assert_eq!(ev, vec![PregameEvent::CreateTypeChosen { pvp: true }]);
    assert_eq!(tree.frame(&mut res).sounds, []);
    let ev = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(back)],
        &model,
        None,
    );
    assert_eq!(ev, vec![PregameEvent::CreateTypeBack]);
    assert_eq!(tree.frame(&mut res).sounds, vec![CLICK_SOUND]);
}

#[test]
fn the_pvp_choice_reaches_the_context() {
    for pvp in [false, true] {
        let (mut tree, mut res, mut model) = setup();
        model.creation.pvp = pvp;
        let ui = PregameUi::new(
            &mut tree,
            &mut res,
            None,
            Screen::CharCreate,
            &model,
            char_select::guard_unavailable,
        );
        assert_eq!(ui.char_create().map(|c| c.context().is_pvp()), Some(pvp));
    }
}

#[test]
fn both_creation_screens_have_the_backdrop_first_and_the_title_on_top() {
    for screen in [Screen::CreateType, Screen::CharCreate] {
        let (tree, _, ui, _) = ui_at(screen);
        let rows = crate::game::inspect::snapshot(&tree).rows;
        let backdrop = rows.iter().position(|r| r.kind == "viewport");
        let title = rows.iter().position(|r| r.kind == "title");
        assert!(backdrop.is_some() && title > backdrop, "{screen:?}");
        assert_eq!(
            rows.iter().filter(|r| r.kind == "viewport").count(),
            1,
            "{screen:?}: one backdrop"
        );
        assert!(ui.char_select().is_none());
    }
}

/// A valid typed name enables Create; Create asks with the look and the
/// flags and no name, disables the screen; a rejection re-enables it with the
/// dialog, whose OK closes it; the typed name reaches the new card only.
#[test]
fn a_valid_name_enables_create_and_create_asks_without_a_name() {
    let (mut tree, mut res, mut ui, model) = ui_at(Screen::CharCreate);
    let cc = ui.char_create_mut().expect("up");
    cc.set_state(&mut tree, None, CreateState::Name);
    let create = cc.ids().child(code::STATE_CREATE).expect("Create");
    let edit = cc.name_frames().edit.expect("the edit");
    assert_eq!(tree.key_focus(), Some(edit), "the edit takes the keys");
    assert!(!tree.is_enabled(create));
    let type_text = |tree: &mut Tree, ui: &mut PregameUi, res: &mut Resources, s: &str| {
        for ch in s.chars() {
            let n = tree.text(ch).notifies;
            let _ = ui.events(tree, res, &n, &model, None);
        }
    };
    type_text(&mut tree, &mut ui, &mut res, "ab");
    assert!(
        !tree.is_enabled(create),
        "invalid: lower-case start, too short"
    );
    if let Some(e) = tree.control_mut::<crate::game::widgets::edit_box::EditBox>(edit) {
        e.clear();
    }
    let n = vec![Notify::EditChanged(edit)];
    let _ = ui.events(&mut tree, &mut res, &n, &model, None);
    type_text(&mut tree, &mut ui, &mut res, "Ab Cd");
    assert!(tree.is_enabled(create), "valid");
    let events = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(create)],
        &model,
        None,
    );
    let cc = ui.char_create().expect("up");
    let want = PregameEvent::CreateRequested {
        appearance: cc.context().appearance_word(),
        flags: 0,
    };
    assert!(events.contains(&want), "{events:?}");
    assert!(cc.pending() && !tree.is_enabled(cc.frame));
    let cc = ui.char_create_mut().expect("up");
    cc.create_rejected(&mut tree, 29);
    assert!(!cc.pending() && tree.is_enabled(cc.frame));
    let ok = cc.error_dialog().map(|d| d.ok).expect("the dialog");
    let _ = ui.events(&mut tree, &mut res, &[Notify::Activated(ok)], &model, None);
    let cc = ui.char_create_mut().expect("up");
    assert!(cc.error_dialog().is_none(), "OK closes it");
    assert!(
        cc.created_name(&mut tree).is_some(),
        "the valid name, redacted"
    );
}
