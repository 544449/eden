//! The offline creation demo's fake server, through the tree: a created card
//! is the selected one, the Create buttons stay enabled with no session
//! flow, and the demo account's deletes know the created card. Headless (no
//! device, no archive).

use eden_ui::game::screens::char_create::code;
use eden_ui::game::screens::char_create::context::CreateState;
use eden_ui::game::{Notify, Resources, Tree};

use super::tests::{res, tree};
use super::{CREATE_OUTCOME_ENV, Content, PregameContent, PregameEvent, Screen};

/// The offline demo at character select, with no session flow.
fn offline(tree: &mut Tree, res: &mut Resources) -> PregameContent {
    PregameContent::new(tree, res, None, Screen::CharSelect)
}

/// Create → the type picker's Next → the Name page, a valid name typed,
/// Create: the fake server's answer applied. Returns the new card's appearance
/// word.
fn create(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources) -> u32 {
    assert!(
        std::env::var_os(CREATE_OUTCOME_ENV).is_none(),
        "{CREATE_OUTCOME_ENV} is set: the fake server would reject"
    );
    let button = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("CharCreate"))
        .expect("CharCreate");
    content.on_notify(tree, res, Notify::Activated(button));
    content.after_input(tree, res);
    let next = content
        .ui
        .create_type()
        .map(|p| p.next)
        .expect("the picker");
    content.on_notify(tree, res, Notify::Activated(next));
    content.after_input(tree, res);
    let cc = content.ui.char_create_mut().expect("the creation screen");
    let _ = cc.set_state(tree, None, CreateState::Name);
    let edit = cc.name_frames().edit.expect("the name edit");
    let button = cc.ids().child(code::STATE_CREATE).expect("Create");
    let appearance = cc.context().appearance_word();
    tree.set_key_focus(Some(edit));
    for ch in "Ab Cd".chars() {
        for n in tree.text(ch).notifies {
            content.on_notify(tree, res, n);
        }
    }
    assert!(tree.is_enabled(button), "a valid name enables Create");
    content.on_notify(tree, res, Notify::Activated(button));
    content.after_input(tree, res);
    appearance
}

/// The roster's appearance words, in roster order.
fn words(content: &PregameContent) -> Vec<u32> {
    content
        .model
        .roster
        .characters()
        .iter()
        .map(|c| c.appearance_word)
        .collect()
}

/// With no session flow both Create buttons are enabled (the demo's capacity
/// has room) and the fake server still creates; character select comes back
/// with the created card selected, on the screen and in the shell. The fixture
/// is the demo's 14-card roster, so the new card is slot 14: a reset to card 0
/// cannot pass.
#[test]
fn the_offline_demo_creates_and_selects_the_new_card() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = offline(&mut tree, &mut res);
    let screen = content.ui.char_select().expect("char select");
    for name in ["CharCreate", "CharCreateNoChar"] {
        let id = screen.ids().child(name).expect("the button exists");
        assert!(tree.is_enabled(id), "{name} is disabled offline");
    }
    let new_index = content.model.roster.characters().len();
    assert!(new_index >= 2, "a roster where the new card is not card 0");
    let appearance = create(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    let after = words(&content);
    assert_eq!(after.len(), new_index + 1);
    assert_eq!(after[new_index], appearance, "the created card, appended");
    assert_ne!(after[0], appearance, "card 0 is another look");

    assert_eq!(content.selected, Some(new_index));
    let screen = content.ui.char_select().expect("char select");
    assert_eq!(screen.selected(), Some(new_index), "the ring's selection");
    assert_eq!(content.wanted_character(), Some(new_index), "it stands");
}

/// Deleting the created card removes it; deleting another card keeps it.
#[test]
fn a_delete_removes_that_card_and_no_other() {
    for delete_the_created in [true, false] {
        let mut res = res();
        let mut tree = tree(&res);
        let mut content = offline(&mut tree, &mut res);
        let before = words(&content);
        let appearance = create(&mut content, &mut tree, &mut res);
        let created = before.len();
        assert_eq!(words(&content)[created], appearance, "the created card");

        let (slot, want) = if delete_the_created {
            (created, before)
        } else {
            let mut want = before[1..].to_vec();
            want.push(appearance);
            (0, want)
        };
        content.decide(PregameEvent::DeleteConfirmed { slot });
        content.after_input(&mut tree, &mut res);
        assert_eq!(words(&content), want, "slot {slot} deleted");
    }
}
