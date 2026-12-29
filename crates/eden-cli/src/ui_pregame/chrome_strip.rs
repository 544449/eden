use eden_ui::game::test_support::stepped_resources;
use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

/// Every point of the borderless window's top strip over the login screen is
/// the window's (`window_chrome::game_takes` false), the logo's click rect
/// included. Fails when `LogoHit::yields_drag_strip` is dropped: the logo (x
/// 384..896 from y 18 at 1280 × 800) takes it.
#[test]
fn the_login_screens_top_strip_is_the_windows() {
    let mut res = stepped_resources();
    // 3440 × 1392 at Normal and Level4, and 1280 × 800 at Normal (at Level4
    // there the login dialog itself, a window, reaches the strip and keeps its
    // press).
    for (level, size) in [
        (UiScaleLevel::Normal, [1280, 800]),
        (UiScaleLevel::Normal, [3440, 1392]),
        (UiScaleLevel::Level4, [3440, 1392]),
    ] {
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &res.heights(0),
            size,
        ));
        let _login = super::PregameContent::new(
            &mut tree,
            &mut res,
            None,
            eden_ui::game::screens::Screen::Login,
        );
        for x in (0..i32::try_from(size[0]).unwrap_or(0)).step_by(16) {
            for (y, row) in [(7.0, 7), (18.0, 18), (27.0, 27)] {
                #[allow(clippy::cast_precision_loss, reason = "a pixel column")]
                let p = [x as f32, y];
                assert!(
                    !crate::window_chrome::game_takes(&tree, p),
                    "{level:?} {p:?}: {:?}",
                    eden_ui::game::inspect::probe(&tree, [x, row])
                        .0
                        .last()
                        .map(|r| (r.kind, r.name, r.rect))
                );
            }
        }
    }
}
