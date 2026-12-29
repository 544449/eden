//! The world cursor through the map
//! view's own frame (`MapView::frame` → `set_world_cursor`), on the real
//! archive: the game layer's arrow over the world, hidden during a mouse look.
//! The viewer runs without a renderer:
//! its frame returns the platform output before any draw.

use eden_platform::SurfaceHandler as _;

use crate::ui_demo::overlay::GameOverlay;
use crate::world_ui::WorldUi;

/// The window, device pixels at one pixel per point.
const SCREEN: [u32; 2] = [1280, 800];
/// A point on the world: no game frame, no egui window.
const WORLD: egui::Pos2 = egui::pos2(900.0, 300.0);

/// The world's viewer over the real archive, its game layer up; `None`
/// (reported) without the archive.
fn real_view() -> Option<crate::MapView> {
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    }
    let overlay = GameOverlay::open_with(None, SCREEN, WorldUi::build).expect("the layer opens");
    Some(real_view_with(egui::Context::default(), overlay))
}

/// The world's viewer over the real archive on `ctx`, `overlay` its game
/// layer (the archive is there).
pub(super) fn real_view_with(ctx: egui::Context, overlay: GameOverlay) -> crate::MapView {
    let (loader, surfaces, foliage_chain) =
        crate::ui_flow::world_loaders().expect("the archive opens");
    let loaders = std::sync::Arc::new(crate::map_view::MapLoaders {
        loader,
        surfaces,
        foliage_chain,
    });
    let mut view = crate::MapView::new(loaders, None, None, ctx);
    view.surface_resized(eden_platform::SurfaceSize {
        width: SCREEN[0],
        height: SCREEN[1],
    });
    view.set_overlay(overlay);
    view
}

/// One viewer frame of `events`; its platform output.
fn frame(view: &mut crate::MapView, events: Vec<egui::Event>) -> egui::PlatformOutput {
    let size = egui::vec2(
        f32::from(u16::try_from(SCREEN[0]).unwrap_or(u16::MAX)),
        f32::from(u16::try_from(SCREEN[1]).unwrap_or(u16::MAX)),
    );
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        events,
        ..egui::RawInput::default()
    };
    view.frame(input).platform_output
}

fn secondary(pressed: bool, pos: egui::Pos2) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Over the world the frame carries the game layer's arrow (its art); while
/// the right button drags the look it is hidden; after, the arrow again.
///
/// Fails when `set_world_cursor` is not called (no game cursor) or `looking` is
/// not passed (the arrow shows during the look).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_world_frame_writes_the_game_cursor_and_hides_it_while_looking() {
    /// The look's drag, points.
    const DRAG: egui::Vec2 = egui::vec2(40.0, 0.0);
    let Some(mut view) = real_view() else {
        return;
    };
    frame(&mut view, Vec::new());
    let over = frame(&mut view, vec![egui::Event::PointerMoved(WORLD)]);
    assert!(over.cursor_image.is_some(), "the game arrow's art");
    assert_eq!(over.cursor_icon, egui::CursorIcon::Default);

    frame(&mut view, vec![secondary(true, WORLD)]);
    let mut hidden = false;
    for step in 1..=4u8 {
        let to = WORLD + DRAG * f32::from(step) / 4.0;
        let out = frame(&mut view, vec![egui::Event::PointerMoved(to)]);
        hidden |= out.cursor_icon == egui::CursorIcon::None && out.cursor_image.is_none();
    }
    assert!(hidden, "hidden during the look");
    let end = WORLD + DRAG;
    frame(&mut view, vec![secondary(false, end)]);
    let after = frame(&mut view, vec![egui::Event::PointerMoved(end)]);
    assert!(after.cursor_image.is_some(), "the arrow again");
}
