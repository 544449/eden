//! The movement stick's picture: the disc where the finger came down and the
//! knob where the finger pulls it.

use super::super::skin;
use super::super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit,
};

/// The disc's picture.
const DISC_ART: u32 = 387_623;
/// The knob's picture.
const KNOB_ART: u32 = 387_625;
/// The knob's side.
const KNOB_SIDE: Unit = 32.0;
/// Under every other part of the HUD.
const LAYER: i32 = -2;

/// Shows the stick with its middle at `at`, frame units, and `tilt` in
/// `-1..=1`, `y` up; `None` takes it away. `frame` is its frame between calls.
pub fn show(
    tree: &mut Tree,
    frame: &mut Option<FrameId>,
    stick: Option<([Unit; 2], Unit, [f32; 2])>,
) {
    let Some(([x, y], radius, tilt)) = stick else {
        if let Some(id) = frame.take() {
            tree.remove(id);
        }
        return;
    };
    let rect = Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0);
    let id = *frame.get_or_insert_with(|| {
        let root = tree.root();
        let id = tree.add(root, FrameSpec::new(rect, Box::new(StickFrame::default())));
        tree.set_layer(id, LAYER);
        tree.set_mouse_enabled(id, false);
        id
    });
    tree.set_rect(id, rect);
    if let Some(s) = tree.control_mut::<StickFrame>(id) {
        s.tilt = tilt;
    }
}

#[derive(Debug, Default)]
struct StickFrame {
    tilt: [f32; 2],
}

impl Control for StickFrame {
    fn kind(&self) -> &'static str {
        "movement_stick"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let disc = view.rect;
        let radius = disc.w * 0.5;
        let half = KNOB_SIDE * 0.5;
        let knob = Rect::new(
            disc.x + radius * (1.0 + self.tilt[0]) - half,
            disc.y + radius * (1.0 - self.tilt[1]) - half,
            KNOB_SIDE,
            KNOB_SIDE,
        );
        for (art, rect) in [(DISC_ART, disc), (KNOB_ART, knob)] {
            skin::image(
                out,
                res,
                art,
                None,
                rect,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }
}
