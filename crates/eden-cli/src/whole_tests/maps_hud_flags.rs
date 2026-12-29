//! From `maps_hud/flags.rs`.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;

use crate::maps_hud::MapsHud;

/// The mobile interface on `device` at `chrome` pixels per unit and
/// `ppp` pixels per point, on when `on`.
fn mobile_world(
    device: [u32; 2],
    chrome: f32,
    ppp: f32,
    on: bool,
) -> (eden_ui::game::Tree, crate::world_ui::WorldUi) {
    use eden_client::options::{PrefId, flag};
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};
    #[allow(clippy::cast_precision_loss, reason = "a window size")]
    let screen = device.map(|side| side as f32 / chrome);
    let mut tree = Tree::new(UiScale {
        inputs: ScaleInputs::desktop(UiScaleLevel::Normal),
        chrome,
        px_per_unit: chrome,
        font_unit: 1.0 / chrome,
        screen,
        device,
    });
    let mut ui = crate::world_ui::WorldUi::default();
    ui.set_option_pref(PrefId::Flag(flag::MOBILE_HUD), u32::from(on));
    ui.set_mobile_view(&mut tree, ppp, false);
    ui.latch_mobile(&mut tree);
    (tree, ui)
}

/// A HUD with `heroes` heroes and the row under the compass.
fn hud_with_row(tree: &mut eden_ui::game::Tree, heroes: u16) -> MapsHud {
    use eden_ui::game::hero_flags::{Align, HeroFlagRow};
    let mut hud = MapsHud::default();
    for (hero, agent) in (1..=heroes).zip(0x10..) {
        hud.hero_activate(hero, agent);
    }
    let root = tree.root();
    let row = HeroFlagRow::open(tree, root, [0.0; 2], None, Align::Centre);
    hud.compass_flags = Some(row);
    hud
}

/// On the mobile interface the row and the arc are whole on the screen
/// for one to seven heroes, with tiles of half an inch, at every
/// interface size; off, the tiles are the desktop's under the compass.
///
/// Fails when `flag_frame` skips the mobile place (flag all lies off the left
/// edge).
#[test]
fn the_mobile_flag_row_is_whole_and_fits_a_finger() {
    use eden_client::maps::compass::flags::{FlagLayout, row_buttons};
    use eden_ui::game::compass::bezel_bottom;
    use eden_ui::game::hero_flags::{COMPASS_GAP, TILE};
    for (device, ppp) in [
        ([1280, 800], 1.0),
        ([2400, 1080], 1.0),
        ([2400, 1080], 2.625),
    ] {
        for chrome in [0.9, 1.0, 7.0 / 6.0, 4.0 / 3.0, 11.0 / 6.0, 13.0 / 6.0] {
            for (layout, on) in [
                (FlagLayout::Row, true),
                (FlagLayout::Arc, true),
                (FlagLayout::Row, false),
            ] {
                let (mut tree, _ui) = mobile_world(device, chrome, ppp, on);
                let compass = eden_ui::game::compass::Compass::open(&mut tree);
                let rect = tree.rect(compass.frame).expect("placed");
                let [width, height] = tree.scale().screen;
                for heroes in (1..=7).rev() {
                    let mut hud = hud_with_row(&mut tree, heroes);
                    hud.prefs.flag_layout = layout;
                    let _ = hud.flag_frame(&mut tree, &[], rect, None, [0.0, 1.0], 1, 0);
                    let row = hud.compass_flags.take().expect("made");
                    let tiles = row.tile_rects(&tree);
                    row.close(&mut tree);
                    let what = format!("{device:?} {chrome} {layout:?} {heroes}: {tiles:?}");
                    assert_eq!(
                        tiles.iter().map(|t| t.0).collect::<Vec<_>>(),
                        row_buttons(usize::from(heroes)),
                        "{what}"
                    );
                    if !on {
                        let [x, y] = bezel_bottom(rect);
                        let first = tiles.first().expect("flag all").1;
                        assert_eq!([first.w, first.h], [TILE; 2], "{what}");
                        assert!((first.y - (y + COMPASS_GAP)).abs() <= 0.5, "{what}");
                        let middle = x - TILE * f32::from(heroes + 2) * 0.5;
                        assert!((first.x - middle).abs() <= 0.5, "{what}");
                        continue;
                    }
                    // A point is a ninety-sixth of an inch.
                    let half_inch = 48.0 * ppp / chrome;
                    for (_, r) in &tiles {
                        assert!(r.x >= 0.0 && r.right() <= width, "{what}");
                        assert!(r.y >= 0.0 && r.bottom() <= height, "{what}");
                        assert!(r.w > half_inch - 1.0 && r.h > half_inch - 1.0, "{what}");
                    }
                }
            }
        }
    }
}

/// A tap on hero 2's tile, which stands in the stick's area, is the
/// tile's and starts the placing; a tap on the open ground right of it
/// is the world's click, whose drop is hero 2's order. So is one on the
/// ground in the stick's area; a drag there walks and places nothing.
///
/// Fails when the swipe zone has no click (no press on the world) or the stick
/// no tap (none in its area).
#[test]
fn a_tap_on_a_tile_and_one_on_the_ground_place_a_flag() {
    use eden_client::maps::compass::flags::ButtonHit;
    use eden_ui::game::{GameInput, Rect};
    use egui::{Event, Pos2, TouchDeviceId, TouchId, TouchPhase};
    let (mut tree, mut ui) = mobile_world([1280, 800], 1.0, 1.0, true);
    let mut hud = hud_with_row(&mut tree, 3);
    let compass = Rect::default();
    let frame = |hud: &mut MapsHud, tree: &mut eden_ui::game::Tree| {
        let _ = hud.flag_frame(tree, &[], compass, None, [0.0, 1.0], 1, 0);
    };
    frame(&mut hud, &mut tree);
    // A tap's events through the fingers, what is left to the frames;
    // the presses on no frame are the world's.
    let mut now = 0.0;
    let mut drag = |tree: &mut eden_ui::game::Tree, placing, pos: Pos2, to: Pos2| {
        let mut world = Vec::new();
        let mut walked = false;
        for (phase, pos) in [
            (TouchPhase::Start, pos),
            (TouchPhase::Move, to),
            (TouchPhase::End, to),
        ] {
            now += 50.0;
            let mut events = vec![Event::Touch {
                device_id: TouchDeviceId(0),
                id: TouchId(1),
                phase,
                pos,
                force: None,
            }];
            let input = ui.mobile_fingers(tree, &mut events, now, placing);
            walked |= input.walk.iter().any(|&c| c != 0.0);
            for event in events {
                match event {
                    Event::PointerMoved(p) => {
                        let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
                    }
                    Event::PointerButton { pos, pressed, .. } => {
                        if pressed && !tree.wants_pointer([pos.x, pos.y]) {
                            world.push(pos);
                        }
                        let _ = tree.input(GameInput::PointerButton {
                            pos: [pos.x, pos.y],
                            primary: true,
                            pressed,
                        });
                    }
                    Event::PointerGone => {
                        let _ = tree.input(GameInput::PointerLeft);
                    }
                    _ => {}
                }
            }
        }
        (world, walked)
    };
    let tiles = hud.compass_flags.as_ref().expect("made").tile_rects(&tree);
    let (_, tile) = tiles
        .into_iter()
        .find(|t| t.0 == ButtonHit::Flag(2))
        .expect("hero 2's");
    let on_tile = Pos2::new(tile.x + tile.w * 0.5, tile.y + tile.h * 0.5);
    assert!(on_tile.x < 1280.0 * 0.3, "in the stick's area");
    for ground in [Pos2::new(700.0, 400.0), Pos2::new(200.0, 400.0)] {
        let nothing = (vec![], false);
        assert_eq!(drag(&mut tree, false, on_tile, on_tile), nothing);
        frame(&mut hud, &mut tree);
        assert!(hud.flag_dropping());
        assert_eq!(hud.take_orders(), []);

        let (from, to) = (Pos2::new(200.0, 400.0), Pos2::new(200.0, 300.0));
        assert_eq!(drag(&mut tree, true, from, to), (vec![], true));
        assert_eq!(drag(&mut tree, true, ground, ground), (vec![ground], false));
        hud.drop_on_world(Some([100.0, 200.0]));
        frame(&mut hud, &mut tree);
        assert!(!hud.flag_dropping());
        assert_eq!(
            hud.take_orders(),
            [ItemOrder::Game(GameOrder::flag(Some(0x11), 100.0, 200.0))]
        );
    }
}
