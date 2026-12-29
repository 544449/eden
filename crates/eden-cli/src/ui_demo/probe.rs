//! The F6 probe (`ui_demo`): the outlines of the focused
//! window's subtree and the probe rows, fields only.

use eden_ui::game::inspect::ProbeRow;

/// What an F6 outline marks, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OutlineClass {
    Window,
    Control,
    Popup,
    Viewport,
}

impl OutlineClass {
    const fn colour(self) -> egui::Color32 {
        match self {
            Self::Window => egui::Color32::from_rgb(255, 210, 0),
            Self::Control => egui::Color32::from_rgb(0, 200, 255),
            Self::Popup => egui::Color32::from_rgb(255, 0, 200),
            Self::Viewport => egui::Color32::from_rgb(0, 255, 90),
        }
    }
}

/// One F6 outline: a frame of the focused window's subtree (authored fields only).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Outline {
    pub(super) id: eden_ui::game::FrameId,
    /// Device pixels.
    rect: eden_ui::game::DeviceRect,
    /// The drawn skin extent, device pixels, when the control reports one:
    /// a window's art overhangs its frame rect.
    pub(super) skin: Option<eden_ui::game::DeviceRect>,
    /// The frame's resize-grip hit regions, device pixels: exactly what the
    /// tree's hit-test grabs (`inspect::grip_rects`), empty when it does not
    /// resize. Today the client's one bottom-right box.
    pub(super) grips: Vec<eden_ui::game::DeviceRect>,
    pub(super) class: OutlineClass,
    hovered: bool,
    name: Option<&'static str>,
    code: Option<u32>,
}

/// The outlines F6 draws: none when it is off, else every frame in the
/// focused window's subtree (the window included), plus each popup one of
/// them owns and the popup's own subtree. A popup's parent is the root, so it
/// is found through `popup_of`, not through `parent`. `grips_of` is the
/// tree's grip hit regions for a frame.
pub(super) fn outlines(
    on: bool,
    rows: &[ProbeRow],
    focused: Option<eden_ui::game::FrameId>,
    popup_of: impl Fn(eden_ui::game::FrameId) -> Option<eden_ui::game::FrameId>,
    grips_of: impl Fn(eden_ui::game::FrameId) -> Vec<eden_ui::game::DeviceRect>,
) -> Vec<Outline> {
    use std::collections::BTreeSet;

    let (true, Some(focused)) = (on, focused) else {
        return Vec::new();
    };
    // Grown to a fixpoint, so the rows' order does not matter: a child joins
    // when its parent is in, a popup when its owner is in. `popups` holds the
    // popup frames and their descendants, for the colour.
    let mut members = BTreeSet::from([focused]);
    let mut popups = BTreeSet::new();
    loop {
        let before = members.len();
        for row in rows {
            let Some(parent) = row.parent else { continue };
            if members.contains(&parent) && members.insert(row.id) && popups.contains(&parent) {
                popups.insert(row.id);
            }
        }
        let owners: Vec<_> = members.iter().copied().collect();
        for popup in owners.into_iter().filter_map(&popup_of) {
            if members.insert(popup) {
                popups.insert(popup);
            }
        }
        if members.len() == before {
            break;
        }
    }
    rows.iter()
        .filter(|row| members.contains(&row.id))
        .map(|row| Outline {
            id: row.id,
            rect: row.rect,
            skin: row.skin,
            grips: grips_of(row.id),
            class: if popups.contains(&row.id) {
                OutlineClass::Popup
            } else if row.kind == "window" {
                OutlineClass::Window
            } else if row.kind == "viewport" {
                OutlineClass::Viewport
            } else {
                OutlineClass::Control
            },
            hovered: row.hovered,
            name: row.name,
            code: row.code,
        })
        .collect()
}

/// The window F6 outlines before anything was pressed: `Tree::focused_window`
/// is `None` until the first press, and an F6 that draws nothing at start
/// reads as broken. The top-most root child in paint order (the last), popups
/// excluded.
pub(super) fn topmost_window(rows: &[ProbeRow]) -> Option<eden_ui::game::FrameId> {
    let root = rows.iter().find(|row| row.parent.is_none())?.id;
    rows.iter()
        .rev()
        .find(|row| row.parent == Some(root) && !row.kind.ends_with("_popup"))
        .map(|row| row.id)
}

/// A window's drawn skin extent in F6: dim yellow, dashed, beside the frame
/// rect's solid yellow.
const SKIN_COLOUR: egui::Color32 = egui::Color32::from_rgb(140, 115, 0);

/// A resizable window's grip regions in F6: orange.
const GRIP_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 130, 0);

/// A rectangle's corners as a closed polyline, for a dashed stroke.
fn closed_outline(rect: egui::Rect) -> [egui::Pos2; 5] {
    [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ]
}

/// Paints `outlines` on egui's foreground layer, which takes no input, above
/// the game layer and its 3D viewports (egui records last). Rects are device
/// pixels; egui wants points, so each is divided by `ppp`, and a 1 px stroke
/// is `1 / ppp` points.
pub(super) fn paint_outlines(ctx: &egui::Context, outlines: &[Outline], ppp: f32) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("game_outlines"),
    ));
    let px = 1.0 / ppp;
    let to_points = |r: eden_ui::game::DeviceRect| {
        egui::Rect::from_min_size(
            egui::pos2(r.x * px, r.y * px),
            egui::vec2(r.w * px, r.h * px),
        )
    };
    for outline in outlines {
        // The drawn skin first, dashed and dim, so the frame rect's solid
        // line sits on top where the two meet.
        if let Some(skin) = outline.skin {
            let dashes = egui::Shape::dashed_line(
                &closed_outline(to_points(skin)),
                egui::Stroke::new(px, SKIN_COLOUR),
                4.0 * px,
                3.0 * px,
            );
            painter.extend(dashes);
        }
        for grip in &outline.grips {
            painter.extend(egui::Shape::dotted_line(
                &closed_outline(to_points(*grip)),
                GRIP_COLOUR,
                3.0 * px,
                0.5 * px,
            ));
        }
        let rect = to_points(outline.rect);
        let (width, colour) = if outline.hovered {
            (2.0 * px, egui::Color32::WHITE)
        } else {
            (px, outline.class.colour())
        };
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(width, colour),
            egui::StrokeKind::Inside,
        );
        if let Some(name) = outline.name {
            let code = outline
                .code
                .map_or_else(String::new, |code| format!(" {code}"));
            painter.text(
                rect.left_top(),
                egui::Align2::LEFT_BOTTOM,
                format!("{name}{code}"),
                egui::FontId::monospace(9.0),
                colour,
            );
        }
    }
}

/// One probe row as text: fields only, never game text.
pub(crate) fn probe_line(row: &ProbeRow) -> String {
    let text = row.text.label();
    // `name` is an authored `&'static str` (`Tree::set_identity`), never
    // runtime text, so it may cross into egui and the sidecar.
    let code = row
        .code
        .map_or_else(|| "-".to_string(), |code| code.to_string());
    format!(
        "{:>4} {:<12} {:<20} code {code:>4} x {:8.2} y {:8.2} w {:8.2} h {:8.2} hov {} prs {} \
         en {} text {text}",
        row.id.0,
        row.kind,
        row.name.unwrap_or("-"),
        row.rect.x,
        row.rect.y,
        row.rect.w,
        row.rect.h,
        u8::from(row.hovered),
        u8::from(row.pressed),
        row.enabled.label(),
    )
}
