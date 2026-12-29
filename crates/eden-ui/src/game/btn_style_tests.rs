//! Every dialog whose client buttons carry the default (`0x4000`) or cancel
//! (`0x2000`) style registers them on create (`Tree::add`, as at button
//! creation), with no hand registration: Enter and Escape reach them through
//! [`Tree::registered_key_target`].

use super::{Tree, UiKey};

fn targets(tree: &Tree) -> (Option<super::FrameId>, Option<super::FrameId>) {
    (
        tree.registered_key_target(UiKey::Enter),
        tree.registered_key_target(UiKey::Escape),
    )
}

/// Fails when `with_style` is dropped from any of the dialogs.
#[test]
fn dialogs_register_their_styled_buttons() {
    let mut tree = super::test_support::tree([1280, 800]);
    let mut res = super::test_support::resources();

    // The friend rename: OK `0x444000`, Cancel `0x442000`.
    let rename = super::friends_window::rename::RenameDialog::open(&mut tree, &[]);
    tree.set_enabled(rename.ok, true);
    assert_eq!(
        targets(&tree),
        (Some(rename.ok), Some(rename.cancel)),
        "rename"
    );
    rename.close(&mut tree);

    // The name error box: OK `0x446300`, both.
    let ack = super::screens::char_create::name::ErrorDialog::open(&mut tree, 1);
    assert_eq!(targets(&tree), (Some(ack.ok), Some(ack.ok)), "name error");
    ack.close(&mut tree);

    // The logout dialog: Log Out `0x644000`, Return to Game `0x642000`.
    let logout = super::screens::logout::LogoutDialog::open(&mut tree, &mut res, true);
    let (enter, escape) = targets(&tree);
    assert_eq!(escape, Some(logout.return_to_game), "logout cancel");
    assert!(enter.is_some() && enter != escape, "logout default");
    logout.close(&mut tree);

    // The second factor: OK `0x44100`, Cancel `0x42100`.
    let root = tree.root();
    let factor = super::screens::second_factor::SecondFactorDialog::open(&mut tree, root, 0);
    let (enter, escape) = targets(&tree);
    assert!(
        enter.is_some() && escape.is_some() && enter != escape,
        "second factor"
    );
    factor.close(&mut tree);
    assert_eq!(targets(&tree), (None, None), "a closed dialog leaves none");

    // The gold prompt, Cancel `0x42000` (OK `0x44000` starts disabled, so Enter
    // has no target yet).
    let forms = eden_client::ui_forms::UiForms::parse(
        b"[GmGoldSplit]\nDefSize=300,150\n[GmGoldEdit]\nDefSize=200,24\n",
    )
    .expect("forms");
    let gold = super::inventory::gold::GoldSplit::open(&mut tree, &forms, 1, 2, 100).expect("gold");
    let (enter, escape) = targets(&tree);
    assert!(
        enter.is_none() && escape.is_some(),
        "gold: {enter:?} {escape:?}"
    );
    gold.close(&mut tree);
}
