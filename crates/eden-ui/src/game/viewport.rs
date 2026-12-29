//! A 3D viewport frame: a rect in which the composition root draws a scene, in
//! paint order (mechanism A).
//!
//! The client's hosts are the doll (the inventory / hero / pet paper
//! doll) and the 3D control model. Each draws its model straight into the UI
//! target at the frame's place in the UI's draw order. This control is
//! that frame's UI half: it reserves the rect and emits the slot; it draws no
//! skin of its own (a parent's frame art surrounds it, as in the client).
//!
//! Camera input is opt-in. In the client only the doll turns its camera by drag
//! and wheel; the 3D control model takes no mouse input. With
//! [`ViewportFrame::camera_input`] on, the tree queues this frame's drag, wheel, hover and leave as
//! [`ViewportEvent`](super::ViewportEvent)s for the composition root, which owns the camera.

use super::tree::{control::Control, control::FrameView, input::FrameEvent, input::Notify};
use super::{DrawList, Resources, ViewportId};

/// The style bit that turns on the doll's camera input.
pub const STYLE_CAMERA_INPUT: u32 = 0x4000;

/// The pregame world behind the pregame screens: the scene's render world, one
/// frame's in-order pass (mechanism A). A root-level
/// [`ViewportFrame`] with this id, first in paint order, covers the screen.
/// Eden's number (`ui_pregame.rs`'s `BACKDROP`).
pub const PREGAME_WORLD: ViewportId = ViewportId(100);

/// Texels of one character-select card target: 128 × 128.
pub const CARD_TEXELS: [u32; 2] = [128, 128];

/// The client makes 8 card targets.
pub const CARD_TARGETS: usize = 8;

/// The first card scene id; [`card_scene`] adds the roster index.
const CARD_SCENE_BASE: u32 = 0x200;

/// The mechanism-B scene id of roster card `index` (`GameSceneTexture::id`):
/// the composition root renders that character's thumbnail into the target
/// [`Resources::scene_texture`](super::Resources::scene_texture) reserves
/// for it. `None` past `u16::MAX` cards.
#[must_use]
pub fn card_scene(index: usize) -> Option<ViewportId> {
    let index = u16::try_from(index).ok()?;
    Some(ViewportId(CARD_SCENE_BASE + u32::from(index)))
}

/// The roster index of a [`card_scene`] id, or `None` for any other id.
#[must_use]
pub fn card_index(id: ViewportId) -> Option<usize> {
    let index = id.0.checked_sub(CARD_SCENE_BASE)?;
    if index > u32::from(u16::MAX) {
        return None;
    }
    usize::try_from(index).ok()
}

/// A behaviour-only control that owns a 3D scene slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportFrame {
    /// The scene the composition root draws here.
    pub id: ViewportId,
    /// Camera input (the doll): drag and wheel reach the scene's camera.
    pub camera_input: bool,
}

impl ViewportFrame {
    /// A viewport for scene `id`.
    pub const fn new(id: ViewportId, camera_input: bool) -> Self {
        Self { id, camera_input }
    }

    /// From a frame style: camera input iff [`STYLE_CAMERA_INPUT`] is set.
    pub const fn from_style(id: ViewportId, style: u32) -> Self {
        Self::new(id, style & STYLE_CAMERA_INPUT != 0)
    }
}

impl Control for ViewportFrame {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        // Snapped outward by `push_viewport` (as the client aligns its clip
        // rects).
        out.push_viewport(self.id, view.scale.to_device(view.rect));
    }

    // The tree turns this frame's pointer traffic into `ViewportEvent`s
    // itself (`camera_viewport`); the frame notifies nothing.
    fn event(&mut self, _: &FrameView<'_>, _: FrameEvent) -> Option<Notify> {
        None
    }

    fn kind(&self) -> &'static str {
        "viewport"
    }

    fn camera_viewport(&self) -> Option<ViewportId> {
        self.camera_input.then_some(self.id)
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // snapped edges are whole numbers, compared exactly
mod tests {
    use super::*;
    use crate::game::{
        Blend, DeviceRect, FaceHeights, FrameSpec, GameInput, Rect, ScaleInputs, Tree, UiScale,
        UiScaleLevel, ViewportEvent, WHITE,
    };

    /// A push control that paints a white quad: a stand-in for a game-UI button.
    #[derive(Debug)]
    struct Push;

    impl Control for Push {
        fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
            out.push_quad(
                view.scale.to_device(view.rect),
                [0.0, 0.0, 1.0, 1.0],
                WHITE,
                [255; 4],
                Blend::Alpha,
            );
        }
        fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
            matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
        }
    }

    /// A window that clips its children,
    /// with no chrome: its client rect is its rect.
    #[derive(Debug)]
    struct ClipWindow;

    impl Control for ClipWindow {
        fn clips_self(&self) -> bool {
            true
        }
        fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    }

    fn heights() -> FaceHeights {
        crate::game::test_support::heights()
    }

    fn tree(level: UiScaleLevel) -> Tree {
        Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &heights(),
            [1600, 900],
        ))
    }

    fn doll(id: u32) -> Box<dyn Control> {
        Box::new(ViewportFrame::new(ViewportId(id), true))
    }

    fn input(t: &mut Tree, ev: GameInput) {
        t.input(ev);
    }

    fn press(t: &mut Tree, pos: [f32; 2], pressed: bool) {
        input(
            t,
            GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            },
        );
    }

    #[test]
    fn card_scene_ids_round_trip_and_miss_the_world() {
        for i in [0, 1, 7, 8, 1000] {
            let id = card_scene(i).expect("in range");
            assert_eq!(card_index(id), Some(i));
            assert_ne!(id, PREGAME_WORLD);
        }
        assert_eq!(card_index(PREGAME_WORLD), None);
        assert_eq!(card_index(ViewportId(1)), None);
        assert_eq!(card_scene(usize::from(u16::MAX) + 1), None);
    }

    #[test]
    fn style_0x4000_is_camera_input() {
        assert!(ViewportFrame::from_style(ViewportId(1), 0x4000 | 0x20).camera_input);
        assert!(!ViewportFrame::from_style(ViewportId(1), 0x20).camera_input);
        assert_eq!(
            ViewportFrame::new(ViewportId(3), false).camera_viewport(),
            None
        );
    }

    /// at Large (14/12) the slot's edges are whole device pixels: those whose
    /// centre a picture on the same rect covers, within a pixel of its edges.
    /// A frame as large as the screen has the whole screen.
    #[test]
    #[allow(clippy::many_single_char_names, reason = "fixture tree and rects")]
    fn at_large_the_rect_is_the_whole_pixels_it_covers() {
        let mut t = tree(UiScaleLevel::Large);
        let rect = Rect::new(101.3, 57.7, 133.1, 171.9);
        let id = t.add(t.root(), FrameSpec::new(rect, doll(4)));
        let mut res = Resources::synthetic(heights());
        let f = t.frame(&mut res);
        let [v] = f.viewports.as_slice() else {
            panic!("one slot, got {:?}", f.viewports);
        };
        // The unsnapped rect without `to_device`'s D3D9 centre bias, which
        // the slot takes back (`DrawList::push_viewport`).
        let b = crate::game::scale::PIXEL_CENTRE_BIAS;
        let biased = t
            .scale()
            .to_device(t.abs_rect(id).expect("the frame is in the tree"));
        let exact = DeviceRect {
            x: biased.x - b,
            y: biased.y - b,
            ..biased
        };
        let r = v.rect;
        for e in [r.x, r.y, r.x + r.w, r.y + r.h] {
            assert_eq!(e, e.round(), "edge {e} is not a whole pixel");
        }
        for (near, from, size, len) in [(r.x, exact.x, exact.w, r.w), (r.y, exact.y, exact.h, r.h)]
        {
            assert!((0.0..1.0).contains(&(near - from)), "{r:?}, {exact:?}");
            assert!((0.0..1.0).contains(&(near + len - from - size)));
        }
        assert_eq!(v.clip, r, "unclipped: the clip is the rect");

        let mut t = tree(UiScaleLevel::Large);
        let [w, h] = t.scale().screen;
        let device = t.scale().device;
        t.add(t.root(), FrameSpec::new(Rect::new(0.0, 0.0, w, h), doll(5)));
        let full = t.frame(&mut res).viewports[0].rect;
        assert_eq!([full.x, full.y], [0.0; 2]);
        #[allow(clippy::cast_precision_loss, reason = "a screen's pixels")]
        let device = device.map(|d| d as f32);
        assert_eq!([full.w, full.h], device);
    }

    /// The UI half: a slot partly outside its window keeps the
    /// whole rect (the projection is fitted to it) and clips to the window.
    /// The window is a clipping frame: only those narrow the draw clip
    /// (windows do not clip).
    #[test]
    #[allow(clippy::many_single_char_names, reason = "fixture tree and rects")]
    fn a_slot_is_clipped_by_its_parent() {
        let mut t = tree(UiScaleLevel::Normal);
        let win = t.add(
            t.root(),
            FrameSpec::new(Rect::new(100.0, 100.0, 200.0, 200.0), Box::new(ClipWindow)),
        );
        t.add(
            win,
            FrameSpec::new(Rect::new(150.0, -20.0, 100.0, 100.0), doll(5)),
        );
        let mut res = Resources::synthetic(heights());
        let f = t.frame(&mut res);
        let v = f
            .viewports
            .iter()
            .find(|v| v.id == ViewportId(5))
            .expect("the child slot");
        let scale = *t.scale();
        // The window's clip without the D3D9 centre bias, which the slot
        // takes back (`DrawList::push_viewport`).
        let b = crate::game::scale::PIXEL_CENTRE_BIAS;
        let d = scale.to_device(Rect::new(100.0, 100.0, 200.0, 200.0));
        let parent = DeviceRect {
            x: d.x - b,
            y: d.y - b,
            ..d
        };
        assert_eq!(v.clip, parent.intersect(v.rect));
        assert!(v.clip.w < v.rect.w && v.clip.h < v.rect.h, "{v:?}");
    }

    /// The UI half: a later window's draws come after the slot.
    #[test]
    fn a_later_sibling_paints_after_the_slot() {
        let mut t = tree(UiScaleLevel::Normal);
        let root = t.root();
        t.add(
            root,
            FrameSpec::new(Rect::new(100.0, 100.0, 200.0, 200.0), doll(1)),
        );
        t.add(
            root,
            FrameSpec::new(Rect::new(150.0, 150.0, 100.0, 40.0), Box::new(Push)),
        );
        let mut res = Resources::synthetic(heights());
        let f = t.frame(&mut res);
        assert_eq!(f.viewports.len(), 1);
        assert_eq!(f.viewports[0].at, 0, "the scene draws before every draw");
        assert!(!f.draws.is_empty(), "the later button draws after it");
    }

    /// capture holds from press to release even off the
    /// viewport; the wheel counts only while hovered.
    #[test]
    fn drag_capture_holds_and_the_wheel_needs_hover() {
        let mut t = tree(UiScaleLevel::Normal);
        let root = t.root();
        t.add(
            root,
            FrameSpec::new(Rect::new(100.0, 100.0, 200.0, 200.0), doll(2)),
        );
        let px = |t: &Tree, p: [f32; 2]| {
            let d = t.scale().to_device(Rect::new(p[0], p[1], 0.0, 0.0));
            [d.x, d.y]
        };
        let a = px(&t, [150.0, 150.0]);
        let b = px(&t, [600.0, 600.0]);
        input(&mut t, GameInput::PointerMoved(a));
        press(&mut t, a, true);
        input(&mut t, GameInput::PointerMoved(b));
        input(&mut t, GameInput::Wheel { pos: b, delta: 1.0 });
        press(&mut t, b, false);
        let got = t.take_viewport_events();
        let drags = got
            .iter()
            .filter(|e| matches!(e, ViewportEvent::Drag { .. }))
            .count();
        assert_eq!(drags, 1, "{got:?}");
        assert!(
            !got.iter().any(|e| matches!(e, ViewportEvent::Wheel { .. })),
            "the wheel off the viewport is not the viewport's: {got:?}"
        );
        input(&mut t, GameInput::PointerMoved(a));
        input(
            &mut t,
            GameInput::Wheel {
                pos: a,
                delta: -2.0,
            },
        );
        assert!(t.take_viewport_events().contains(&ViewportEvent::Wheel {
            id: ViewportId(2),
            delta: -2.0
        }));
    }

    /// A game-UI button over the viewport takes the click, and the
    /// viewport gets no drag from it.
    #[test]
    fn a_button_over_the_viewport_takes_the_click() {
        let mut t = tree(UiScaleLevel::Normal);
        let root = t.root();
        t.add(
            root,
            FrameSpec::new(Rect::new(100.0, 100.0, 200.0, 200.0), doll(3)),
        );
        let button = t.add(
            root,
            FrameSpec::new(Rect::new(150.0, 150.0, 60.0, 30.0), Box::new(Push)),
        );
        let d = t.scale().to_device(Rect::new(170.0, 165.0, 0.0, 0.0));
        let p = [d.x, d.y];
        input(&mut t, GameInput::PointerMoved(p));
        press(&mut t, p, true);
        let d2 = t.scale().to_device(Rect::new(175.0, 168.0, 0.0, 0.0));
        input(&mut t, GameInput::PointerMoved([d2.x, d2.y]));
        let notes = t.input(GameInput::PointerButton {
            pos: [d2.x, d2.y],
            primary: true,
            pressed: false,
        });
        assert!(
            notes.contains(&Notify::Activated(button)),
            "the button activates: {notes:?}"
        );
        assert!(
            !t.take_viewport_events()
                .iter()
                .any(|e| matches!(e, ViewportEvent::Drag { .. })),
            "the viewport under the button gets no drag"
        );
    }
}
