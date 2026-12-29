//! One conformance pass over every [`WindowKind`]: the generic window
//! behaviours the tree gives any window from its kind alone (grip, caption
//! drag, saved row, rescale, Escape, a collapsed window's click).

use super::*;
use crate::game::widgets::window_frame::{Window, style};
use crate::game::window_styles::WindowKind;

/// Every kind, the client style kinds by each resizable-axis pair.
fn kinds() -> Vec<WindowKind> {
    let mut out: Vec<WindowKind> = [[false, false], [true, false], [false, true], [true, true]]
        .into_iter()
        .map(|axes| WindowKind::Style(style::resizable(axes)))
        .collect();
    out.extend([
        WindowKind::Dialog(0x4a),
        WindowKind::Prompt,
        WindowKind::Toolbox,
        WindowKind::ToolboxFixed,
        WindowKind::Customize,
    ]);
    out
}

/// The default rect every case opens at.
const RECT: Rect = Rect::new(100.0, 100.0, 400.0, 280.0);
/// A caption point clear of the close box.
const CAPTION: [f32; 2] = [200.0, 110.0];

/// A captioned window with a close box, of `kind`, saved under [`KEY`].
fn open(t: &mut Tree, kind: WindowKind) -> FrameId {
    let chrome = Window::new(
        crate::game::text::LabelText::client(1),
        crate::game::TextSource::Authored(1),
        style::CAPTION | style::BUTTON_AREA,
        [0; 4],
    );
    t.add(
        ROOT,
        FrameSpec {
            rect: RECT,
            control: Box::new(chrome),
            enabled: true,
            nonclient: Some(Nonclient::new(
                Rect::new(0.0, 0.0, RECT.w, 32.0),
                kind,
                [200.0, 150.0],
            )),
            window: Some(KEY),
            modal: false,
        },
    )
}

fn drag(t: &mut Tree, from: [f32; 2], by: [f32; 2]) -> Vec<Notify> {
    mv(t, from);
    let mut n = down(t, from);
    let to = [from[0] + by[0], from[1] + by[1]];
    n.extend(mv(t, to));
    n.extend(up(t, to));
    n
}

/// Grip: the bottom-right box resizes exactly the kind's axes. Drag: the
/// caption moves the window, size kept. Saved row: a new tree given the
/// rows opens the window where it was left. Rescale: the size in units is
/// kept and the window stays on screen. Escape: one close, recorded once.
/// Collapsed: a click under the caption strip passes through.
///
/// Fails when `Nonclient::new` ignores the kind (both axes always: the fixed
/// kinds' grip resizes) or the close is not recorded (the Escape check).
#[test]
fn every_window_kind_conforms() {
    for kind in kinds() {
        let axes = kind.axes();
        let mut t = tree();
        let w = open(&mut t, kind);
        // Grip.
        let corner = [RECT.x + RECT.w - 2.0, RECT.y + RECT.h - 2.0];
        let n = drag(&mut t, corner, [60.0, 40.0]);
        let grown = Rect::new(
            RECT.x,
            RECT.y,
            RECT.w + if axes[0] { 60.0 } else { 0.0 },
            RECT.h + if axes[1] { 40.0 } else { 0.0 },
        );
        assert_eq!(
            t.rect(w),
            Some(grown),
            "{kind:?}: the grip follows the axes {axes:?}"
        );
        assert_eq!(
            n.contains(&Notify::Resized(w)),
            axes != [false, false],
            "{kind:?}: Resized only when it resized"
        );
        // Caption drag.
        let n = drag(&mut t, CAPTION, [50.0, 30.0]);
        let moved = Rect::new(grown.x + 50.0, grown.y + 30.0, grown.w, grown.h);
        assert_eq!(t.rect(w), Some(moved), "{kind:?}: the caption drags");
        assert!(n.contains(&Notify::Moved(w)), "{kind:?}: Moved at the drop");
        // Saved row.
        let mut t2 = tree();
        t2.apply_placements(t.placements());
        let w2 = open(&mut t2, kind);
        assert_eq!(t2.rect(w2), Some(moved), "{kind:?}: restored from its row");
        // Rescale.
        t.set_scale(scale(UiScaleLevel::Larger, [1600, 900]));
        let r = t.rect(w).unwrap_or_default();
        let screen = t.scale().screen;
        assert_eq!(
            [r.w, r.h],
            [moved.w, moved.h],
            "{kind:?}: size kept in units"
        );
        assert!(
            r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= screen[0] && r.y + r.h <= screen[1],
            "{kind:?}: on screen after the rescale: {r:?} in {screen:?}"
        );
        t.set_scale(scale(UiScaleLevel::Normal, [1600, 900]));
        // Escape.
        let esc = press_key(&mut t, UiKey::Escape, false);
        assert!(esc.consumed, "{kind:?}: Escape reaches the close box");
        let closes = esc
            .notifies
            .iter()
            .filter(|&&n| n == Notify::CloseClicked(w))
            .count();
        assert_eq!(closes, 1, "{kind:?}: one close per Escape");
        assert!(
            t.take_closed(w) && !t.take_closed(w),
            "{kind:?}: recorded once"
        );
        // Collapsed click.
        let full = t.rect(w).unwrap_or_default();
        t.set_collapsible(w, true);
        assert!(t.set_collapsed(w, true), "{kind:?}: collapses");
        let below = [full.x + full.w / 2.0, full.y + full.h - 10.0];
        assert_ne!(
            t.hit(below).map(|h| h.0),
            Some(w),
            "{kind:?}: collapsed, a click below passes"
        );
        assert!(t.set_collapsed(w, false));
        assert_eq!(t.rect(w), Some(full), "{kind:?}: the height comes back");
    }
}
