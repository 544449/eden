use super::*;
use crate::game::widgets::window_frame::close_box;
use crate::game::{Blend, Control, DrawList, FrameView, Notify, Resources, TextureRef};
use eden_client::ui_strings::StringKey;
use std::sync::Arc;

const MAP: [Unit; 2] = [1280.0, 800.0];
const BUTTON: [Unit; 2] = [80.0, 32.0];

/// Close sits in the bottom-right corner, 4 in from the right, at least
/// 120 wide; Leave Guild Hall to its left. Fails without the 120 floor, or with
/// the stack running left to right.
#[test]
fn the_buttons_stack_from_the_bottom_right() {
    let [close, leave, ..] = layout(MAP, Some(BUTTON), Some([150.0, 32.0]), None, None);
    assert_eq!(
        close,
        Some(Rect::new(1280.0 - 4.0 - 120.0, 768.0, 120.0, 32.0))
    );
    assert_eq!(
        leave,
        Some(Rect::new(1280.0 - 4.0 - 120.0 - 150.0, 768.0, 150.0, 32.0))
    );
}

/// The title sits on the bottom edge while it clears the buttons, and
/// moves up by their height when it would reach them. Fails on the wide title
/// when it always sits on the bottom edge.
#[test]
fn the_title_moves_up_only_over_the_buttons() {
    let [.., narrow] = layout(MAP, Some(BUTTON), None, None, Some([400.0, 50.0]));
    assert_eq!(narrow, Some(Rect::new(440.0, 750.0, 400.0, 50.0)));
    let [.., wide] = layout(MAP, Some(BUTTON), None, None, Some([1200.0, 50.0]));
    assert_eq!(
        wide,
        Some(Rect::new(40.0, 800.0 - 32.0 - 50.0, 1200.0, 50.0))
    );
}

/// The inset wears the dialog style 7: a click on its close box (the
/// box's centre, press and release) is `CloseClicked` for the inset; a
/// click elsewhere on it is not. Fails when the child opens without the dialog
/// style.
#[test]
fn the_inset_close_box_closes_it() {
    use super::super::GameInput;
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let map = WorldMap::open_opaque(&mut tree);
    let inset = WorldMap::open_child(
        &mut tree,
        map.frame,
        Rect::new(300.0, 100.0, 280.0, 240.0),
        7,
    );
    let at = tree.abs_rect(inset.frame).expect("the inset");
    let click = |tree: &mut Tree, p: [Unit; 2]| {
        let mut out = Vec::new();
        for pressed in [true, false] {
            out.extend(tree.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            }));
        }
        out
    };
    let hit = close_box(INSET_DIALOG_STYLE, at.w).expect("style 7 has the box");
    let centre = [at.x + hit.x + hit.w * 0.5, at.y + hit.y + hit.h * 0.5];
    assert!(
        click(&mut tree, centre).contains(&Notify::CloseClicked(inset.frame)),
        "the close box"
    );
    let middle = [at.x + at.w * 0.5, at.y + at.h * 0.5];
    assert!(
        !click(&mut tree, middle).contains(&Notify::CloseClicked(inset.frame)),
        "the map itself"
    );
}

/// The gamepad stick over the map scrolls it both ways. Fails if it falls
/// back to the wheel, which has one axis (and may zoom).
#[test]
fn the_stick_scrolls_the_map_both_ways() {
    use super::super::GameInput;
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let map = WorldMap::open_opaque(&mut tree);
    let _ = tree.input(GameInput::PadScroll {
        pos: [640.0, 400.0],
        delta: [2.0, -1.0],
    });
    let scrolled = (map.take_inputs(&mut tree).into_iter())
        .filter(|i| matches!(i, WorldMapInput::Scroll([2.0, -1.0])))
        .count();
    assert_eq!(scrolled, 1);
}

/// The inset's map draws in the dialog's client area: style 7 (no
/// caption, the close box) leaves 14 at the sides and 16 above and
/// below. Fails when the map takes the whole frame rect.
#[test]
fn the_inset_map_fills_the_dialog_client_area() {
    let c = content_rect(Rect::new(300.0, 100.0, 280.0, 240.0), INSET_DIALOG_STYLE);
    assert_eq!(c, Rect::new(314.0, 116.0, 252.0, 208.0));
}

/// Mission Map sits 4 from the bottom-left, at least 120 wide.
#[test]
fn mission_map_sits_at_the_bottom_left() {
    let [_, _, toggle, _] = layout(MAP, None, None, Some(BUTTON), None);
    assert_eq!(
        toggle,
        Some(Rect::new(4.0, 800.0 - 4.0 - 32.0, 120.0, 32.0))
    );
}

/// Leave Guild Hall exists only in a guild hall, Mission Map only when
/// offered; Close always, and it is the cancel button (Escape clicks it).
#[test]
fn the_create_tail_makes_only_what_the_zone_offers() {
    use super::super::{KeyEvent, Modifiers};
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let map = WorldMap::open_opaque(&mut tree);
    let plain = WorldMapControls::open(&mut tree, &map, ControlsSpec::default());
    assert!(plain.leave.is_none() && plain.mission_map.is_none() && plain.guide.is_none());
    let esc = tree.key(KeyEvent {
        key: super::super::UiKey::Escape,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    });
    assert_eq!(esc.notifies, vec![Notify::Activated(plain.close)]);
    assert_eq!(plain.control(plain.close), Some(MapControl::Close));
    plain.close(&mut tree);
    let hall = WorldMapControls::open(
        &mut tree,
        &map,
        ControlsSpec {
            guild_hall: true,
            mission_map: true,
            zone_name: Some(1),
            zoomable: true,
        },
    );
    let (leave, toggle) = (
        hall.leave.expect("leave"),
        hall.mission_map.expect("toggle"),
    );
    assert_eq!(hall.control(leave), Some(MapControl::LeaveGuildHall));
    assert_eq!(hall.control(toggle), Some(MapControl::MissionMap));
    assert_eq!(hall.control(map.frame), None);
    let guide = hall.guide.expect("a zoomable world has the input guide");
    assert_eq!(tree.code(guide), Some(code::INPUT_GUIDE));
}

/// The mission map window's map must not paint past the window over the
/// screen, hiding its caption, close box and grip. Its map clips at its rect;
/// the world map's frame keeps its parent's clip. Fails when `map_window` does
/// not clip.
#[test]
fn a_map_window_clips_its_map_at_its_rect() {
    use super::super::{DeviceRect, ScaleInputs, UiScale, UiScaleLevel};
    let mut res = crate::game::test_support::resources();
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    );
    let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let rect = Rect::new(10.0, 380.0, 228.0, 210.0);
    let view = FrameView {
        clip: screen,
        ..FrameView::new(FrameId(2), rect, &scale)
    };
    let draw = WorldMapDraw {
        quads: vec![MapQuad {
            texture: res.white(),
            frame: [-500.0, -500.0, 1500.0, 1500.0],
            uv: [0.0, 0.0, 1.0, 1.0],
            colour: [0xff; 4],
            fog: None,
            blend: Blend::Alpha,
        }],
        ..WorldMapDraw::default()
    };
    let mut clips = |mut frame: WorldMapFrame| -> Vec<DeviceRect> {
        frame.draw = draw.clone();
        let mut out = DrawList::new(scale.to_device(screen));
        Control::draw(&frame, &view, &mut out, &mut res);
        out.draws().iter().map(|d| d.clip).collect()
    };
    let window = clips(WorldMapFrame::map_window());
    assert_ne!(window.len(), 0, "the map window drew nothing");
    let inside = scale.to_device(rect);
    for c in window {
        assert_eq!(c.intersect(inside), c, "inside the window's map");
    }
    let world = clips(WorldMapFrame::default());
    assert!(
        world.contains(&scale.to_device(screen)),
        "the parent's clip"
    );
    assert!(Control::clips_self(&WorldMapFrame::map_window()));
    assert!(!Control::clips_self(&WorldMapFrame::default()));
}

/// `draw`'s layers on a 1280 × 800 map at the default scale.
fn layers(res: &mut Resources, draw: WorldMapDraw) -> Vec<crate::game::GameLayer> {
    use super::super::{ScaleInputs, UiScale, UiScaleLevel};
    let inputs = ScaleInputs::desktop(UiScaleLevel::Normal);
    let scale = UiScale::new(inputs, &res.heights(0), [1280, 800]);
    let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let view = FrameView {
        clip: screen,
        ..FrameView::new(FrameId(2), screen, &scale)
    };
    let frame = WorldMapFrame {
        draw,
        ..WorldMapFrame::default()
    };
    let mut out = DrawList::new(scale.to_device(screen));
    Control::draw(&frame, &view, &mut out, res);
    out.take_layers()
}

fn vertices(layer: &crate::game::GameLayer) -> usize {
    layer.draws.iter().map(|d| d.mesh.vertices.len()).sum()
}

fn marker(texture: TextureRef, at: [f32; 2]) -> MapSprite {
    MapSprite {
        texture,
        at,
        side: 20.0,
        angle: 0.0,
        uv: [0.0, 0.0, 1.0, 1.0],
        colour: [0xff; 4],
    }
}

/// The elite layer is built from the markers that
/// reach its rect only (the clip and its margin); one far off the map's
/// view is left out. Fails when every marker is built (8 vertices).
#[test]
fn the_elite_layer_leaves_out_markers_off_its_rect() {
    let mut res = crate::game::test_support::resources();
    let white = res.white();
    let draw = WorldMapDraw {
        elites: vec![
            marker(white, [400.0, 300.0]),
            marker(white, [9000.0, 300.0]),
        ],
        ..WorldMapDraw::default()
    };
    let layers = layers(&mut res, draw);
    assert_eq!(layers.iter().map(vertices).sum::<usize>(), 4, "one square");
}

/// Overlapping markers keep their order, and markers apart share their
/// textures' draws. Fails when every marker is on level 0: the second marker's
/// lower texture draws first.
#[test]
fn overlapping_elites_draw_in_order_and_the_others_share_draws() {
    let mut res = crate::game::test_support::resources();
    let [low, high] = [TextureRef(1000), TextureRef(1001)];
    let draw = WorldMapDraw {
        elites: vec![
            marker(high, [400.0, 300.0]),
            marker(low, [410.0, 300.0]),
            marker(high, [600.0, 300.0]),
        ],
        ..WorldMapDraw::default()
    };
    let layers = layers(&mut res, draw);
    let drawn: Vec<_> = layers
        .iter()
        .flat_map(|l| l.draws.iter())
        .map(|d| (d.mesh.texture_id, d.mesh.vertices.len()))
        .collect();
    assert_eq!(drawn, [(high.texture_id(), 8), (low.texture_id(), 4)]);
}

/// The Cartographer's squares are one draw, without those off the run's
/// rect. Fails with an item a square (two draws) or without the cull (12
/// vertices).
#[test]
fn the_cartographer_is_one_draw_of_the_squares_in_reach() {
    let mut res = crate::game::test_support::resources();
    let square = |x: f32| MapQuad {
        texture: res.white(),
        frame: [x, 100.0, x + 32.0, 132.0],
        uv: [0.0, 0.0, 1.0, 1.0],
        colour: [1, 2, 3, 200],
        fog: Some(FogGrid {
            cells: [1, 1],
            alpha: vec![0xff; 4],
        }),
        blend: Blend::Alpha,
    };
    let draw = WorldMapDraw {
        carto: SharedQuads([square(100.0), square(132.0), square(9000.0)].into()),
        ..WorldMapDraw::default()
    };
    let layers = layers(&mut res, draw);
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].draws.len(), 1);
    assert_eq!(vertices(&layers[0]), 8);
}

/// A label's fade keeps its name's texture and is on the vertices; a
/// label off the run's rect makes none. Fails with the fade in the text's
/// colour (another texture) or without the cull (two draws).
#[test]
fn a_fading_label_keeps_its_texture() {
    use eden_client::ui_strings::{Landed, UiText};
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let draw = |res: &mut Resources, alpha: f32| {
        let label = |x: f32| MapLabel {
            name: 7,
            at: [x, 300.0],
            icon: None,
            style: 7,
            green: false,
            alpha,
        };
        let draw = WorldMapDraw {
            labels: vec![label(400.0), label(9000.0)],
            ..WorldMapDraw::default()
        };
        layers(res, draw)
    };
    // The first draw asks for the name.
    assert_eq!(vertices(&draw(&mut res, 1.0)[0]), 0, "pending");
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Id(7),
        epoch,
        result: Ok(Arc::new(UiText::from_rich(
            eden_client::ui_art::RichText::plain("Ascalon"),
        ))),
    });
    let mut drawn = |alpha: f32| {
        let layers = draw(&mut res, alpha);
        let draws = &layers[0].draws;
        assert_eq!(draws.len(), 1, "the label in reach");
        (
            draws[0].mesh.texture_id,
            draws[0].mesh.vertices[0].color.a(),
        )
    };
    let (full, half) = (drawn(1.0), drawn(0.5));
    assert_eq!(full.0, half.0, "one texture through the fade");
    assert_eq!([full.1, half.1], [0xff, 0x80]);
}

/// A tag's label sits under its icon, centred across, its top on the
/// icon's bottom edge (`0x103`, label placed first); without an icon it
/// is centred on the location. The hard-mode banner's
/// region name sits between the red lines below the helmet, not above.
/// Fails with the label in the tag's top band, or left-aligned in a tag wider
/// than it.
#[test]
fn a_tag_label_sits_centred_under_its_icon() {
    /// The vanquish banner (list 49: 256 × 64) and a 100 × 16 name.
    const BANNER: [f32; 2] = [256.0, 64.0];
    const NAME: [f32; 2] = [100.0, 16.0];
    let at = [500.0, 300.0];
    assert_eq!(
        label_rect(at, Some(BANNER), NAME),
        [450.0, 300.0 - 32.0 - 16.0, 550.0, 300.0 - 32.0]
    );
    assert_eq!(
        label_rect(at, None, NAME),
        [450.0, 300.0 - 8.0, 550.0, 300.0 + 8.0]
    );
}
