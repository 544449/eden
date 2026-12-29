//! The target window's projections.

use super::*;

#[test]
fn the_dots_go_right_to_left_combo_first() {
    let dots = eden_client::target_bar::dots(0x8882, 2);
    assert_eq!(
        DotFrame::cells(&dots),
        [
            (COMBO_ART, 1),
            (DOT_ART, 0),
            (DOT_ART, 1),
            (DOT_ART, 2),
            (DOT_ART, 3)
        ]
    );
}

/// The target display does not fade on a target switch, it updates at once (in
/// Eden only): A -> B shows B's bar at full opacity the same update (the
/// client's content update pulses 0.65 -> 1.0 over 0.25 s: an OURS divergence),
/// and B's name slot is fresh: it never draws A's name while B's resolves. The
/// same agent's update keeps its held text (no blink). Catches the old update,
/// which kept A's name held under B.
#[test]
fn a_target_switch_is_instant_and_never_shows_the_old_name() {
    use std::sync::Arc;

    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::{Landed, UiText};

    use crate::game::party::bar::BarFill;
    use crate::game::strings::{Strings, shown};

    let mut tree = crate::game::test_support::tree([1280, 800]);
    let view = |agent: u32, name: u32| TargetView {
        agent,
        backdrop: None,
        fill: BarFill::Placeholder,
        tag: None,
        name: StringKey::Id(name),
        dots: None,
        dead: false,
    };
    let ready = |key| Landed {
        key,
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("x")))),
    };
    let w = TargetWindow::open(&mut tree, &view(1, 101));
    let mut strings = Strings::default();
    let name = |tree: &mut Tree| {
        tree.control_mut::<TargetBar>(w.bar).map(|b| {
            (
                b.bar.name_slot().key(),
                b.bar.name_slot().held().is_some(),
                b.opacity,
            )
        })
    };
    // A's name lands and is drawn (held).
    if let Some(b) = tree.control_mut::<TargetBar>(w.bar) {
        assert!(shown(b.bar.name_slot(), &mut strings).is_none(), "pending");
        strings.land(ready(StringKey::Id(101)));
        assert!(shown(b.bar.name_slot(), &mut strings).is_some());
    }
    assert_eq!(name(&mut tree), Some((StringKey::Id(101), true, 1.0)));
    // The same agent, a new key: the held text stays until it lands.
    w.update(&mut tree, &view(1, 102));
    assert_eq!(name(&mut tree), Some((StringKey::Id(102), true, 1.0)));
    // A -> B: full opacity, nothing of A's held.
    w.update(&mut tree, &view(2, 202));
    assert_eq!(name(&mut tree), Some((StringKey::Id(202), false, 1.0)));
    if let Some(b) = tree.control_mut::<TargetBar>(w.bar) {
        assert!(
            shown(b.bar.name_slot(), &mut strings).is_none(),
            "B pending: nothing"
        );
    }
}

/// The client docks a character's name left and any other target's (an item,
/// a gadget) centred. **Fails if** a flag's name stays at the left.
#[test]
fn an_items_name_is_centred_and_a_characters_is_not() {
    use std::sync::Arc;

    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::{Landed, UiText};

    use crate::game::party::bar::BarFill;
    use crate::game::{DrawList, FrameView};

    let mut tree = crate::game::test_support::tree([1280, 800]);
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let view = |dots| TargetView {
        agent: 1,
        backdrop: None,
        fill: BarFill::Placeholder,
        tag: None,
        name: StringKey::Id(101),
        dots,
        dead: false,
    };
    let scale = *tree.scale();
    let w = TargetWindow::open(&mut tree, &view(None));
    let r = tree.abs_rect(w.bar).expect("placed");
    let screen = scale.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0));
    let mut ink = |tree: &mut Tree, dots| {
        w.update(tree, &view(dots));
        let bar = tree.control_mut::<TargetBar>(w.bar).expect("the bar");
        let frame = FrameView::new(w.bar, r, &scale);
        let mut out = DrawList::recording(screen);
        bar.draw(&frame, &mut out, &mut res);
        res.strings().land(Landed {
            key: StringKey::Id(101),
            epoch: 0,
            result: Ok(Arc::new(UiText::from_rich(RichText::plain("Flag")))),
        });
        let mut out = DrawList::recording(screen);
        bar.draw(&frame, &mut out, &mut res);
        out.take_text_inks()
            .last()
            .map(|i| i.visible)
            .expect("a name")
    };
    let item = ink(&mut tree, None);
    let character = ink(&mut tree, Some(Dots::default()));
    let device = scale.to_device(r);
    let off = (item.x + item.w * 0.5) - (device.x + device.w * 0.5);
    assert!(off.abs() <= 3.0, "{off} px off the middle");
    assert!(character.x - device.x < 12.0, "a character's at the left");
}

/// The window opens at its saved width and observer mode's row then makes it
/// narrower: the next update puts the bar, the dots and the close button in it.
/// Fails without `layout` in `TargetWindow::update` (the bar sticks out).
#[test]
fn a_resized_window_keeps_its_parts_inside() {
    use crate::game::layout::{FramePosition, frame_flags};

    let mut tree = crate::game::test_support::tree([1280, 800]);
    let view = TargetView {
        agent: 1,
        backdrop: None,
        fill: BarFill::Placeholder,
        tag: None,
        name: StringKey::Id(101),
        dots: None,
        dead: false,
    };
    let w = TargetWindow::open(&mut tree, &view);
    for width in [600.0, 256.0, 400.0] {
        let at = Rect::new(100.0, 10.0, width, 44.0);
        tree.set_position(
            w.window,
            FramePosition::from_rect(at, [1280.0, 800.0], frame_flags::TOP),
        );
        assert_eq!(tree.rect(w.window).map(|r| r.w), Some(width));
        w.update(&mut tree, &view);
        let rect = |id| tree.rect(id).expect("placed");
        let (bar, close) = (rect(w.bar), rect(w.close));
        assert_eq!(bar.x, INSETS[0]);
        assert_eq!(bar.x + bar.w, close.x, "{width}");
        assert_eq!(close.x + close.w, width - INSETS[0], "{width}");
        assert!(rect(w.dots).x + rect(w.dots).w <= close.x, "{width}");
    }
}
