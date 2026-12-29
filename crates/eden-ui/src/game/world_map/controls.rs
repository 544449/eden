//! The frame's own controls (the module's second table) and their places.

use super::WorldMap;
use crate::game::measure::{Measure, label_size, string_size};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::widgets::button::{self, Button, ButtonSkin};
use crate::game::widgets::tooltip::{self};
use crate::game::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree, Unit,
};
use eden_client::ui_strings::StringKey;

/// The world map's child codes for its own controls.
pub mod code {
    /// Close.
    pub const CLOSE: u32 = 0;
    /// Leave Guild Hall.
    pub const LEAVE_GUILD_HALL: u32 = 1;
    /// Mission Map (the inset toggle).
    pub const MISSION_MAP: u32 = 2;
    /// The gamepad input guide.
    pub const INPUT_GUIDE: u32 = 6;
    /// The title.
    pub const TITLE: u32 = 8;
}

/// "Close".
pub const CLOSE_TEXT: u32 = 0x28;
/// "Leave Guild Hall".
pub const LEAVE_GUILD_HALL_TEXT: u32 = 0x200;
/// "Mission Map".
pub const MISSION_MAP_TEXT: u32 = 699;
/// "Currently in %str1%." (`%str1%` = the zone's name).
pub const TITLE_TEXT: u32 = 0x2b0;
/// "Interact with any map marker to travel there.", after string 2 (a line
/// feed).
pub const TITLE_HINT_TEXT: u32 = 0x2ba;
/// The title's default text style (Header2).
const TITLE_STYLE: u32 = 8;
/// Close's style word: skinned, cancel (Escape clicks it).
const CLOSE_STYLE: u32 = 0x4_2100;
/// Leave Guild Hall's and Mission Map's style word.
pub(super) const BUTTON_STYLE: u32 = 0x4_0100;
/// The controls' frame layer.
pub(super) const CONTROL_LAYER: i32 = 2;
/// A button's least width.
pub(super) const BUTTON_MIN_W: Unit = 120.0;
/// The right inset's floor (`max(safe zone right, 4.0)`).
const RIGHT_INSET_MIN: Unit = 4.0;
/// Mission Map's corner, y up.
pub(super) const MISSION_MAP_AT: [Unit; 2] = [4.0, 4.0];

/// The title: text drawn with the tip skin ([`tooltip::SKIN`] inside
/// [`tooltip::BORDER`]), text style 8, one line per part.
#[derive(Debug)]
struct MapTitle {
    lines: Vec<LabelText>,
}

impl MapTitle {
    fn request(
        text: &eden_client::ui_art::RichText,
        rect: Rect,
        frame: FrameId,
        generation: u32,
    ) -> TextRequest<'_> {
        TextRequest {
            text,
            rect,
            style: TITLE_STYLE,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame,
            generation,
        }
    }

    /// Each line's size; `None` until every line has landed.
    fn line_sizes(
        &self,
        res: &mut Resources,
        scale: &crate::game::UiScale,
    ) -> Option<Vec<[Unit; 2]>> {
        self.lines
            .iter()
            .map(|l| label_size(res, scale, l, &[], Measure::line(TITLE_STYLE)))
            .collect()
    }

    /// The native size: the lines stacked, plus the tip border.
    fn native_size(&self, res: &mut Resources, scale: &crate::game::UiScale) -> Option<[Unit; 2]> {
        let sizes = self.line_sizes(res, scale)?;
        let w = sizes.iter().fold(0.0, |a: Unit, s| a.max(s[0]));
        let h = sizes.iter().map(|s| s[1]).sum();
        Some(tooltip::frame_size([w, h]))
    }
}

impl Control for MapTitle {
    fn kind(&self) -> &'static str {
        "world_map_title"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(sizes) = self.line_sizes(res, view.scale) else {
            return;
        };
        let r = tooltip::draw_box(out, res, view.rect, view.scale, [0xff; 4], None);
        let [left, top, ..] = tooltip::BORDER;
        let mut y = r.y + top;
        for (line, [w, h]) in self.lines.iter().zip(sizes) {
            if let Some((now, generation)) = line.resolve(res) {
                let rich = now.rich().clone();
                let req = Self::request(&rich, Rect::new(r.x + left, y, w, h), view.id, generation);
                text::frame_layer_text(out, res, &req, view);
            }
            y += h;
        }
    }
}

/// What the map shows when it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlsSpec {
    /// The current zone is a guild hall.
    pub guild_hall: bool,
    /// Instance mode with an offered inset: Mission Map exists.
    pub mission_map: bool,
    /// The zone's name string; `None` draws the hint line only.
    pub zone_name: Option<u32>,
    /// The world is zoomable: the gamepad input guide exists.
    pub zoomable: bool,
}

/// A control of the map's own that was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapControl {
    /// Close: the game hides the map.
    Close,
    /// Leave Guild Hall.
    LeaveGuildHall,
    /// Mission Map: the inset opens or closes.
    MissionMap,
}

/// The world map's own controls: Close, Leave Guild Hall, Mission Map and
/// the title.
#[derive(Debug)]
pub struct WorldMapControls {
    pub(super) map: FrameId,
    pub(super) close: FrameId,
    pub(super) leave: Option<FrameId>,
    pub(super) mission_map: Option<FrameId>,
    pub(super) title: FrameId,
    /// The gamepad input guide, on a zoomable world.
    pub(super) guide: Option<FrameId>,
}

/// A button's native size, its label on one line (`None` while the label is
/// pending).
fn button_size(
    res: &mut Resources,
    scale: &crate::game::UiScale,
    text: u32,
    style: u32,
) -> Option<[Unit; 2]> {
    let label = string_size(res, scale, text, Measure::line(u32::MAX))?;
    Some(button::native_size(label, style, 0.0))
}

/// A skinned button labelled `text`, child `code` of `map` on the controls'
/// layer.
fn map_button(tree: &mut Tree, map: FrameId, code: u32, text: u32, style: u32) -> FrameId {
    let button = Button::new(
        LabelText::client(text),
        TextSource::Authored(text),
        ButtonSkin::of_style(style),
    )
    .with_style(style);
    add_control(tree, map, code, Box::new(button))
}

/// `control` as child `code` of `map` on the controls' layer, unplaced.
fn add_control(tree: &mut Tree, map: FrameId, code: u32, control: Box<dyn Control>) -> FrameId {
    let id = tree.add(map, FrameSpec::new(Rect::default(), control));
    tree.set_identity(id, Some(code), None);
    tree.set_layer(id, CONTROL_LAYER);
    id
}

/// Sets `id`'s rect only when it differs: a set rect costs a layout pass.
pub(super) fn set_changed(tree: &mut Tree, id: FrameId, rect: Rect) {
    if tree.rect(id) != Some(rect) {
        tree.set_rect(id, rect);
    }
}

impl WorldMapControls {
    /// Creates them over `map` in order: the title, Close,
    /// Leave Guild Hall, Mission Map. Close is the map's cancel button.
    pub fn open(tree: &mut Tree, map: &WorldMap, spec: ControlsSpec) -> Self {
        let mut lines = Vec::new();
        if let Some(name) = spec.zone_name {
            lines.push(LabelText::Client(crate::game::strings::TextSlot::new(
                StringKey::nested(TITLE_TEXT, &[name]).unwrap_or(StringKey::Id(TITLE_TEXT)),
            )));
        }
        lines.push(LabelText::client(TITLE_HINT_TEXT));
        let title = add_control(tree, map.frame, code::TITLE, Box::new(MapTitle { lines }));
        tree.set_mouse_enabled(title, false);
        let close = map_button(tree, map.frame, code::CLOSE, CLOSE_TEXT, CLOSE_STYLE);
        let leave = spec.guild_hall.then(|| {
            map_button(
                tree,
                map.frame,
                code::LEAVE_GUILD_HALL,
                LEAVE_GUILD_HALL_TEXT,
                BUTTON_STYLE,
            )
        });
        let mission_map = spec.mission_map.then(|| {
            map_button(
                tree,
                map.frame,
                code::MISSION_MAP,
                MISSION_MAP_TEXT,
                BUTTON_STYLE,
            )
        });
        let guide = spec.zoomable.then(|| {
            let guide = Box::new(crate::game::input_guide::InputGuide::default());
            let id = add_control(tree, map.frame, code::INPUT_GUIDE, guide);
            tree.set_mouse_enabled(id, false);
            id
        });
        Self {
            map: map.frame,
            close,
            leave,
            mission_map,
            title,
            guide,
        }
    }

    /// The input guide's rows (none while the pad is not the input).
    pub fn set_guide_rows(
        &self,
        tree: &mut Tree,
        rows: &[eden_client::keybinds::gamepad::input_guide::GuideRow],
    ) {
        if let Some(guide) = self
            .guide
            .and_then(|id| tree.control_mut::<crate::game::input_guide::InputGuide>(id))
        {
            guide.set_rows(rows);
        }
    }

    /// Which control `id` is, if one of these.
    #[must_use]
    pub fn control(&self, id: FrameId) -> Option<MapControl> {
        if id == self.close {
            Some(MapControl::Close)
        } else if Some(id) == self.leave {
            Some(MapControl::LeaveGuildHall)
        } else if Some(id) == self.mission_map {
            Some(MapControl::MissionMap)
        } else {
            None
        }
    }

    /// Places them for the map's size. A button
    /// or the title waits at the origin until its text has landed. Call each
    /// frame.
    pub fn place(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(map) = tree.rect(self.map) else {
            return;
        };
        if map.w <= 0.0 || map.h <= 0.0 {
            return;
        }
        if let Some(guide) = self.guide {
            let rect = crate::game::input_guide::world_map_rect([map.w, map.h]);
            set_changed(tree, guide, rect);
        }
        let scale = *tree.scale();
        let rects = layout(
            [map.w, map.h],
            button_size(res, &scale, CLOSE_TEXT, CLOSE_STYLE),
            self.leave
                .and_then(|_| button_size(res, &scale, LEAVE_GUILD_HALL_TEXT, BUTTON_STYLE)),
            self.mission_map
                .and_then(|_| button_size(res, &scale, MISSION_MAP_TEXT, BUTTON_STYLE)),
            tree.control_mut::<MapTitle>(self.title)
                .and_then(|t| t.native_size(res, &scale)),
        );
        let ids = [
            Some(self.close),
            self.leave,
            self.mission_map,
            Some(self.title),
        ];
        for (id, rect) in ids.into_iter().zip(rects) {
            if let (Some(id), Some(rect)) = (id, rect) {
                set_changed(tree, id, rect);
            }
        }
    }

    /// Removes them (the map's own removal takes them too).
    pub fn close(self, tree: &mut Tree) {
        for id in [
            Some(self.close),
            self.leave,
            self.mission_map,
            Some(self.title),
            self.guide,
        ]
        .into_iter()
        .flatten()
        {
            tree.remove(id);
        }
    }
}

/// The placement on a `size` map (parent-local, top-down):
/// `[close, leave, mission_map, title]` for the native sizes given.
///
/// Close then Leave Guild Hall from the bottom-right corner, right to left
/// (each `max(native w, 120)` by its native height), in from the
/// right by `RIGHT_INSET_MIN`; the title centred on the bottom edge, or
/// above the buttons when its right edge would pass their left one; Mission
/// Map at `(4, 4)` from the bottom-left, at least 120 wide.
#[must_use]
pub fn layout(
    size: [Unit; 2],
    close: Option<[Unit; 2]>,
    leave: Option<[Unit; 2]>,
    mission_map: Option<[Unit; 2]>,
    title: Option<[Unit; 2]>,
) -> [Option<Rect>; 4] {
    let [w, h] = size;
    // The right inset comes off first, then each button's width from the right.
    let mut right = w - RIGHT_INSET_MIN;
    let mut buttons_h: Unit = 0.0;
    let mut stack = |n: Option<[Unit; 2]>| {
        n.map(|[nw, nh]| {
            let bw = nw.max(BUTTON_MIN_W);
            right -= bw;
            buttons_h = buttons_h.max(nh);
            Rect::new(right, h - nh, bw, nh)
        })
    };
    let close = stack(close);
    let leave = stack(leave);
    let title = title.map(|[tw, th]| {
        let x = w * 0.5 - tw * 0.5;
        let up = if x + tw <= right { 0.0 } else { buttons_h };
        Rect::new(x, h - up - th, tw, th)
    });
    let mission_map = mission_map.map(|[nw, nh]| {
        let [x, y] = MISSION_MAP_AT;
        Rect::new(x, h - y - nh, nw.max(BUTTON_MIN_W), nh)
    });
    [close, leave, mission_map, title]
}
