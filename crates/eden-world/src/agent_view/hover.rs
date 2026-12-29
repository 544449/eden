//! The hover pick's rules: which frame picks, and the hover a new target
//! pins.

use eden_base::world_types::HoverPointer;

/// The hover pick is due when `counter & 3 == 0`: every fourth frame.
const HOVER_EVERY_MASK: u32 = 3;

/// One frame of the hover:
/// `counter` counts the frames; on every fourth one, over the map, the agent
/// `pick` finds under the pixel becomes the hover — unless a mouse button is
/// held, which keeps the old one (as off the map does). Returns the hover.
pub fn hover_step(
    counter: &mut u32,
    pointer: HoverPointer,
    hover: Option<u32>,
    pick: impl FnOnce([u32; 2]) -> Option<u32>,
) -> Option<u32> {
    let due = *counter & HOVER_EVERY_MASK == 0;
    *counter = counter.wrapping_add(1);
    match pointer {
        HoverPointer::Over {
            pixel,
            buttons: false,
        } if due => pick(pixel),
        _ => hover,
    }
}

/// The hover a new target pins.
/// When the active target changes, the client sets the hover to it and stops
/// the hover pick until the pointer stands at a new position. So a target
/// chosen any way is hovered (underlined tag, glow, hover ring) until the mouse
/// moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoverPin {
    /// The target the pin last saw.
    target: Option<u32>,
    /// The pick waits for a move.
    pinned: bool,
    /// The pointer's last pixel over the map.
    pixel: Option<[u32; 2]>,
}

impl HoverPin {
    /// The pointer moved: a new position lets the pick run again.
    pub fn pointer(&mut self, pointer: HoverPointer) {
        if let HoverPointer::Over { pixel, .. } = pointer
            && self.pixel.replace(pixel) != Some(pixel)
        {
            self.pinned = false;
        }
    }

    /// One frame: the hover (`target` when it just changed, else `hover`)
    /// and whether the hover pick may run ([`hover_step`]).
    pub fn frame(&mut self, target: Option<u32>, hover: Option<u32>) -> (Option<u32>, bool) {
        if target != self.target {
            self.target = target;
            self.pinned = true;
            return (target, false);
        }
        (hover, !self.pinned)
    }
}

#[cfg(test)]
mod tests {
    use super::{HoverPin, hover_step};
    use eden_base::world_types::HoverPointer;

    /// The cadence: the pick runs on frames 0, 4, 8…, over the map
    /// with no button held; a held button or a pointer off the map keeps the
    /// hover (and is not picked through).
    #[test]
    fn the_hover_is_picked_every_fourth_frame_with_no_button_held() {
        let over = HoverPointer::Over {
            pixel: [5, 6],
            buttons: false,
        };
        let mut counter = 0;
        let mut picks = 0;
        let mut hover = None;
        for frame in 0..8 {
            hover = hover_step(&mut counter, over, hover, |pixel| {
                assert_eq!(pixel, [5, 6]);
                picks += 1;
                Some(frame)
            });
        }
        assert_eq!((picks, hover), (2, Some(4)), "frames 0 and 4");
        let held = HoverPointer::Over {
            pixel: [5, 6],
            buttons: true,
        };
        counter = 0;
        let kept = hover_step(&mut counter, held, Some(9), |_| {
            panic!("picked under a held button")
        });
        assert_eq!(kept, Some(9));
        counter = 0;
        let off = hover_step(&mut counter, HoverPointer::Elsewhere, Some(9), |_| {
            panic!("picked off the map")
        });
        assert_eq!((off, counter), (Some(9), 1), "the frame still counts");
        counter = 0;
        assert_eq!(
            hover_step(&mut counter, over, Some(9), |_| None),
            None,
            "nothing under it"
        );
    }

    /// A target selected by a key, the party window or a
    /// click becomes the hover at once — the underlined tag (only while
    /// hovered), the glow and the hover ring. A change of the active target
    /// sets the hover to it and stops the pick until the pointer is at a new
    /// position. Fails when the pin sets no hover.
    #[test]
    fn a_new_target_is_the_hover_until_the_pointer_moves() {
        let at = |x| HoverPointer::Over {
            pixel: [x, 5],
            buttons: false,
        };
        let mut pin = HoverPin::default();
        pin.pointer(at(1));
        assert_eq!(
            pin.frame(None, Some(3)),
            (Some(3), true),
            "no target: the pick"
        );
        // Tab selects 9 while the cursor rests on 3.
        assert_eq!(pin.frame(Some(9), Some(3)), (Some(9), false), "pinned");
        pin.pointer(at(1));
        assert_eq!(pin.frame(Some(9), Some(9)), (Some(9), false), "still");
        pin.pointer(at(2));
        assert_eq!(
            pin.frame(Some(9), Some(9)),
            (Some(9), true),
            "moved: the pick"
        );
        assert_eq!(pin.frame(None, Some(4)), (None, false), "cleared: no hover");
    }
}
