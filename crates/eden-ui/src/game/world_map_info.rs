//! The world map's location info panel: opened
//! by a single click on a location tag, it names the location, shows its
//! thumbnail, describes it, offers the district, the ports of a landmark,
//! and Travel and Cancel.
//!
//! - It sits on layer 3 at the tag's icon: `x = icon.x ≥ W/2 ? icon.x − w − 28 : icon.x + 28`,
//!   the same for `y` (frame y up).
//! - The panel is its native size, placed and never clamped or shrunk to the map or the screen
//!   ([`place`] alone).
//! - A map resize keeps the panel's left and bottom offsets.
//! - The callout's icon point is taken once when the panel opens; Eden's [`MapInfo::follow`]
//!   moves it to the tag's current icon (**OURS**).
//! - The description is wrapped multi-line text clipped at its cell (the client's scroll bar
//!   for it is not built).
//! - Parts: the thumbnail and its border, Cancel (text `0x18`), Travel (text `0x2af`), the
//!   district list (not for type 4), for the flag `0x10000` a gap, a heading (`0x2b9`, style 8)
//!   and the port list (each port's name), the alliance tabard, the description and the title
//!   (style 8).
//! - The ports are the landmark's, less those in its own world; the panel's mission is the
//!   list's selection, not the landmark.
//! - Placed by form `GmMapInfo`, `GmMapInfo-GuildHall` (type 4, no `0x10000`) or
//!   `GmMapInfo-UsingPortList` (flag `0x10000`, any type), chosen from the mission's data alone
//!   (archive file 96337 holds all three). The district list exists for every type but 4,
//!   whatever its text.
//! - The title is the mission's name. The description is the mission's without a capture, else
//!   the capture text, a line feed and the description; the tabard shows only with a capture.
//! - The thumbnail is the mission's picture (file 0 → opaque magenta; mission 0 → file
//!   164483), a square of `min(w, h)`.
//! - A port list selection re-seeds the district and updates the panel for the new mission; a
//!   double click travels.
//! - The panel is a dialog window ([`PANEL_STYLE`]: `0x08` implies the caption; `0x20` the
//!   narrow border).
//! - The callout: a translucent black (`0x60000000`, layer 0) wedge from the tag's icon to the
//!   panel's facing edges, `(icon, far-x, near-x)` along the nearer horizontal edge when the
//!   icon is above or below the panel, `(icon, near-x/near-y, near-x/far-y)` along the nearer
//!   vertical edge when it is beside it; the edges are the rect's top `+3` / bottom `+4` (y up)
//!   and left `+5` / right `−4`.
//! - The thumbnail border: the 144524 template (32²) over its rect, frame layer 2, no client
//!   border.
//! - The port list has the 134698 box under the rows, client border `{6, 4, 6, 4}`.
//!
//! **Built here:** the title, the thumbnail and its border, the description
//! (the host composes it), the district list (a [`DistrictBar`] the host
//! fills, opens and reads: `super::district`, `eden_client::maps::world_map::
//! district::shortcuts`; its pick sets the panel's `{territory, language,
//! district}`), the port list
//! (box, rows, selection, double click), the two buttons, the callout, the
//! form placement. **Not built**: the alliance tabard (the capture: `StoC 282`
//! is not decoded); the panel neither moves by its caption nor resizes (its
//! `0x08` grip was not wired). **OURS:** its size is the form's `DefSize` plus
//! the window's border; the port rows' pitch is the drop list's [`ROW_PITCH`]
//! (an item is its line plus its 2-unit border, 14 at the default scale). The
//! rows' colours, border, selection and hover art are the client's
//! selectable text row's (highlighted = selectable and under the mouse).
//!
//! The buttons and the list do not notify the tree's caller: the host polls
//! [`MapInfo::take_action`], as the world map is not a `GameView` content.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::content::{Content, Geometry, Item, Pass};
use super::district::DistrictBar;
use super::forms::{SafeZone, place_form};
use super::inspect::TextSource;
use super::layout::frame_flags;
use super::screens::logout::BUTTON_H;
use super::skills_window::parts::{BOX_ART, BOX_BORDER};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::tree::spec::Nonclient;
use super::ui_art::RichText;
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::ROW_PITCH;
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window};
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Notify, Rect, Resources, Tree, Unit, skin,
};

/// The default form.
pub const FORM: &str = "GmMapInfo";
/// A guild hall's form (type 4: no district list).
pub const FORM_GUILD_HALL: &str = "GmMapInfo-GuildHall";
/// A landmark's form (flag `0x10000`: the port list).
pub const FORM_PORTS: &str = "GmMapInfo-UsingPortList";

/// Which form: the port list
/// flag first, then type 4, else the default.
#[must_use]
pub const fn form_name(guild_hall: bool, port_list: bool) -> &'static str {
    if port_list {
        FORM_PORTS
    } else if guild_hall {
        FORM_GUILD_HALL
    } else {
        FORM
    }
}
/// The Cancel button's label.
pub const CANCEL_TEXT: u32 = 0x18;
/// The Travel button's label.
pub const TRAVEL_TEXT: u32 = 0x2af;
/// The port list heading's label.
pub const PORTS_TEXT: u32 = 0x2b9;
/// The text style of the title and the port list heading.
pub const TITLE_STYLE: u32 = 8;
/// The gutter between the tag and the panel, frame units.
pub const GUTTER: Unit = 28.0;
/// The solid colour drawn for a missing thumbnail (`0xffff00ff`).
pub const THUMBNAIL_MISSING: [u8; 4] = [0xff, 0x00, 0xff, 0xff];
/// The panel's dialog style.
pub const PANEL_STYLE: u32 = 0x28;
/// The Travel button's style word: the default button.
const TRAVEL_STYLE: u32 = 0x44_4000;
/// The Cancel button's style word: the cancel button.
const CANCEL_STYLE: u32 = 0x44_2000;
/// The callout's colour.
pub const CALLOUT_COLOUR: [u8; 4] = [0, 0, 0, 0x60];
/// The thumbnail border's art.
pub const THUMB_BORDER_ART: u32 = 144_524;
/// The thumbnail border's frame layer (over the thumbnail's 0).
const THUMB_BORDER_LAYER: i32 = 2;
/// The panel's own layer on the map, over its buttons and title (2).
const PANEL_LAYER: i32 = 3;
/// A button's stand-in width until the form sizes it.
const BUTTON_W: Unit = 100.0;
/// A stand-in height for the controls the form sizes.
const STAND_IN_H: Unit = 32.0;

/// The child codes and form names.
mod code {
    pub(super) const BORDER_THUMB: (u32, &str) = (0, "BorderThumb");
    pub(super) const CANCEL: (u32, &str) = (1, "BtnCancel");
    pub(super) const TRAVEL: (u32, &str) = (2, "BtnTravel");
    pub(super) const DISTRICT: (u32, &str) = (3, "District");
    pub(super) const GAP_PORTS: (u32, &str) = (4, "GapPorts");
    pub(super) const LIST_PORTS: (u32, &str) = (5, "ListPorts");
    pub(super) const THUMB: (u32, &str) = (6, "ImgThumb");
    pub(super) const DESC: (u32, &str) = (8, "TxtDesc");
    pub(super) const TXT_PORTS: (u32, &str) = (9, "TxtPorts");
    pub(super) const TITLE: (u32, &str) = (10, "TxtTitle");
}

/// What the panel shows for its current mission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapInfoView {
    /// The location (map id), carried back with Travel.
    pub mission: u32,
    /// The location's name string.
    pub title: Option<u32>,
    /// The description text.
    pub description: Option<StringKey>,
    /// The thumbnail's file (0: none, drawn magenta).
    pub thumbnail: u32,
    /// The district list's closed text; `None` when it has none to show.
    pub district: Option<StringKey>,
    /// Type 4: no district list.
    pub guild_hall: bool,
    /// Flag `0x10000`: the port list form.
    pub port_list: bool,
}

/// One port row: its mission and name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapInfoPort {
    /// The port's map id.
    pub mission: u32,
    /// Its name.
    pub name: Option<u32>,
}

/// What the panel asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapInfoAction {
    /// The Travel button, or a double click on a port.
    Travel,
    /// The Cancel button: the panel goes.
    Cancel,
    /// The port list's selection moved to this row.
    Port(usize),
}

/// A button whose click is kept for the host.
#[derive(Debug)]
struct LatchButton {
    inner: Button,
    clicked: bool,
}

impl Control for LatchButton {
    fn kind(&self) -> &'static str {
        self.inner.kind()
    }

    fn text_source(&self) -> TextSource {
        self.inner.text_source()
    }

    fn button_style(&self) -> u32 {
        self.inner.button_style()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.inner.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if let Some(Notify::Activated(_)) = self.inner.event(view, ev) {
            self.clicked = true;
        }
        None
    }

    fn min_size(&self) -> [Unit; 2] {
        self.inner.min_size()
    }
}

/// The thumbnail over `r` (screen units): `file`'s picture as a square of
/// `min(w, h)` at the top-left, opaque magenta for file 0. Also the observer
/// card's mission picture
/// (`super::observer_window`).
pub(crate) fn draw_thumbnail(
    file: u32,
    r: Rect,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let side = r.w.min(r.h);
    let square = Rect::new(r.x, r.y, side, side);
    if file == 0 {
        skin::solid(out, square, view.scale, THUMBNAIL_MISSING);
    } else {
        skin::image(
            out,
            res,
            file,
            None,
            square,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// The thumbnail's border over `r` (screen units).
pub(crate) fn draw_thumb_border(
    r: Rect,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    skin::nine_slice(
        out,
        res,
        THUMB_BORDER_ART,
        r,
        view.scale,
        [0xff; 4],
        Blend::Alpha,
    );
}

/// The description: wrapped text that stops at its frame
/// instead of running past its form cell. The client's scroll bar and wheel,
/// when the text is taller than the cell, are not built: Eden clips only.
#[derive(Debug)]
struct DescView(Label);

impl Control for DescView {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        self.0.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.0.draw(view, out, res);
    }

    fn clips_self(&self) -> bool {
        true
    }
}

/// The thumb: the mission's picture, a square of `min(w, h)` at the
/// frame's top-left.
#[derive(Debug)]
struct Thumbnail {
    file: u32,
}

impl Control for Thumbnail {
    fn kind(&self) -> &'static str {
        "mission_thumbnail"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_thumbnail(self.file, view.rect, view, out, res);
    }
}

/// The thumbnail's border, the 144524 frame over its rect.
#[derive(Debug)]
struct ThumbBorder;

impl Control for ThumbBorder {
    fn kind(&self) -> &'static str {
        "thumb_border"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_thumb_border(view.rect, view, out, res);
    }
}

/// The callout, drawn by a mouse-off frame over
/// the whole world map under the panel: `panel` is world-map local,
/// top-down; `icon_up` is world-map local, y up (from the map's bottom-left,
/// as the client keeps it), so a map resize keeps it with the panel.
#[derive(Debug)]
struct Callout {
    panel: Rect,
    icon_up: [Unit; 2],
}

impl Callout {
    /// The wedge's triangles, world-map local and top-down (module docs), in
    /// a map `h` units high.
    fn triangles(&self, h: Unit) -> Vec<[[Unit; 2]; 3]> {
        let p = self.panel;
        let [px, py] = [self.icon_up[0], h - self.icon_up[1]];
        let (top, bottom) = (p.y - 3.0, p.y + p.h - 4.0);
        let (left, right) = (p.x + 5.0, p.x + p.w - 4.0);
        let above = py <= p.y + p.h * 0.5;
        let (y_near, y_far) = if above { (top, bottom) } else { (bottom, top) };
        let beside_left = px < p.x + p.w * 0.5;
        let (x_near, x_far) = if beside_left {
            (left, right)
        } else {
            (right, left)
        };
        let mut tris = Vec::new();
        if py < top || py > bottom {
            tris.push([[px, py], [x_far, y_near], [x_near, y_near]]);
        }
        if px > right || px < left {
            tris.push([[px, py], [x_near, y_near], [x_near, y_far]]);
        }
        tris
    }
}

impl Control for Callout {
    fn kind(&self) -> &'static str {
        "map_info_callout"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let origin = [view.rect.x, view.rect.y];
        let mut geometry = Geometry::default();
        for tri in self.triangles(view.rect.h) {
            let base = u32::try_from(geometry.positions.len()).unwrap_or(u32::MAX);
            for [x, y] in tri {
                geometry.positions.push([origin[0] + x, origin[1] + y]);
                geometry.tex_in.push([0.5, 0.5]);
            }
            geometry
                .indices
                .extend([base, base.saturating_add(1), base.saturating_add(2)]);
        }
        if geometry.indices.is_empty() {
            return;
        }
        let mut content = Content::new();
        content.add(Item {
            layer: 0,
            geometry,
            passes: vec![Pass {
                texture: res.white(),
                transform: None,
                blend: Blend::Alpha,
                colour: CALLOUT_COLOUR,
            }],
        });
        content.draw(out, view.scale);
    }
}

/// A port row's text colour, `0xfff0f0f0`…
const ITEM_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// …`0xffffeab8` while selected (`0xffa0a0a0` disabled, not used here)…
const ITEM_SELECTED: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// …its client border (y-up `{1, 0, 1, 2}`), top-down
/// `[left, top, right, bottom]`…
const ITEM_BORDER: [Unit; 4] = [1.0, 2.0, 1.0, 0.0];
/// …and the selection art's growth.
const SELECTION_GROW: Unit = 2.0;

/// The port list: the port names, one row each, the selection marked.
#[derive(Debug)]
struct PortList {
    rows: Vec<LabelText>,
    selected: usize,
    /// A selection change or a double click since the host last looked.
    changed: bool,
    travel: bool,
}

impl PortList {
    /// Row `i` inside the box's client border.
    fn row(view: &FrameView<'_>, i: usize) -> Rect {
        let i = Unit::from(u16::try_from(i).unwrap_or(u16::MAX));
        let r = view.rect;
        let [left, top, right, _] = BOX_BORDER;
        Rect::new(
            r.x + left,
            r.y + top + i * ROW_PITCH,
            (r.w - left - right).max(0.0),
            ROW_PITCH,
        )
    }
}

impl Control for PortList {
    fn kind(&self) -> &'static str {
        "map_info_ports"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The box under the rows.
        skin::nine_slice(
            out,
            res,
            BOX_ART,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
        for (i, row) in self.rows.iter().enumerate() {
            let rect = Self::row(view, i);
            let selected = i == self.selected;
            // The row under the pointer
            // is highlighted; the art over the row grown 2.
            let hovered = view.pointer.is_some_and(|p| {
                p[0] >= rect.x && p[0] < rect.x + rect.w && p[1] >= rect.y && p[1] < rect.y + rect.h
            });
            if let Some(art) = super::widgets::drop_list::selection_art(selected, hovered) {
                let g = SELECTION_GROW;
                skin::nine_slice(
                    out,
                    res,
                    art,
                    Rect::new(rect.x - g, rect.y - g, rect.w + 2.0 * g, rect.h + 2.0 * g),
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            let Some((now, generation)) = row.resolve(res) else {
                continue;
            };
            let rich = now.rich().clone();
            let [bl, bt, br, bb] = ITEM_BORDER;
            let req = TextRequest {
                text: &rich,
                rect: Rect::new(
                    rect.x + bl,
                    rect.y + bt,
                    (rect.w - bl - br).max(0.0),
                    (rect.h - bt - bb).max(0.0),
                ),
                style: u32::MAX,
                extra_effects: effect::SHADOW,
                colour: Some(if selected { ITEM_SELECTED } else { ITEM_COLOUR }),
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation,
            };
            text::frame_text(out, res, &req, view);
        }
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if !ev.pressed || ev.button != MouseButton::Primary {
            return None;
        }
        let abs = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
        let hit = (0..self.rows.len()).find(|&i| {
            let r = Self::row(view, i);
            abs[0] >= r.x && abs[0] < r.x + r.w && abs[1] >= r.y && abs[1] < r.y + r.h
        })?;
        if hit != self.selected {
            self.selected = hit;
            self.changed = true;
        }
        if ev.double {
            self.travel = true;
        }
        None
    }
}

/// The info panel's placement: the panel's bottom-left corner (frame y up)
/// for a tag icon at `icon` in a `frame`-sized map, the panel `size` big.
#[must_use]
#[allow(clippy::indexing_slicing, reason = "i is 0 or 1 into [Unit; 2]")]
pub fn place(icon: [Unit; 2], size: [Unit; 2], frame: [Unit; 2]) -> [Unit; 2] {
    let axis = |i: usize| {
        if frame[i] * 0.5 <= icon[i] {
            icon[i] - size[i] - GUTTER
        } else {
            icon[i] + GUTTER
        }
    };
    [axis(0), axis(1)]
}

/// The open panel.
#[derive(Debug)]
pub struct MapInfo {
    /// The panel frame.
    pub frame: FrameId,
    /// The callout's frame (a sibling under the panel).
    callout: FrameId,
    /// Its current location (the selected port's, on a landmark).
    pub mission: u32,
    /// The clicked tag's location (the landmark itself, on a landmark): the
    /// host's [`Self::follow`] looks its icon up. `mission` at open.
    pub tag: u32,
    travel: FrameId,
    cancel: FrameId,
    title: FrameId,
    desc: FrameId,
    thumb: FrameId,
    district: Option<FrameId>,
    ports: Option<FrameId>,
}

impl MapInfo {
    /// Opens the panel over `parent` (the world map frame) for a tag whose
    /// icon is at `icon` (parent-local, y up). The form is
    /// [`form_name`]`(view.guild_hall, view.port_list)`; `ports` non-empty
    /// adds the port list, `view` then being the first port's. `None` when
    /// the forms file lacks that form.
    #[allow(clippy::too_many_lines, reason = "one panel build, child by child")]
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        forms: &UiForms,
        view: &MapInfoView,
        ports: &[MapInfoPort],
        icon: [Unit; 2],
    ) -> Option<Self> {
        let name = form_name(view.guild_hall, view.port_list);
        let form = forms.form(name)?;
        let [dw, dh] = form.def_size.map(Unit::from);
        let [left, top, right, below] = window_frame::client_border(PANEL_STYLE);
        let size = [dw + left + right, dh + top + below];
        let host = tree.rect(parent).unwrap_or_default();
        let [x, y_up] = place(icon, size, [host.w, host.h]);
        let rect = Rect::new(
            x.trunc(),
            (host.h - y_up - size[1]).trunc(),
            size[0],
            size[1],
        );
        // The callout under the panel, over the whole map (mouse off): it
        // follows the map's size.
        let callout = tree.add_anchored(
            parent,
            FrameSpec::new(
                Rect::new(0.0, 0.0, host.w, host.h),
                Box::new(Callout {
                    panel: rect,
                    icon_up: icon,
                }),
            ),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        tree.set_mouse_enabled(callout, false);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                RichText::default(),
                TextSource::None,
                PANEL_STYLE,
                [0; 4],
            )),
        );
        // Style `0x28` carries `0x08`, so the client's
        // panel offers the width grip; at least its form's size. The
        // children are the form's (`place_form`): their lock letters follow
        // a resize.
        spec.nonclient = Some(Nonclient::new(
            Rect::default(),
            super::window_styles::WindowKind::Style(PANEL_STYLE),
            size,
        ));
        // Anchored left + bottom: a map resize keeps the
        // panel's left and bottom offsets.
        let frame = tree.add_anchored(parent, spec, frame_flags::LEFT | frame_flags::BOTTOM);
        tree.set_identity(frame, Some(5), Some(name));
        tree.set_layer(frame, PANEL_LAYER);
        tree.set_content_inset(frame, [left, top, right, below]);
        let child = |tree: &mut Tree,
                     (c, n): (u32, &'static str),
                     size: [Unit; 2],
                     control: Box<dyn Control>| {
            let id = tree.add(
                frame,
                FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), control),
            );
            tree.set_identity(id, Some(c), Some(n));
            id
        };
        let label = |id: Option<u32>, style: u32, flags: u32| -> Box<dyn Control> {
            let text = id.map_or_else(|| RichText::default().into(), LabelText::client);
            let source = id.map_or(TextSource::None, TextSource::Authored);
            Box::new(Label::new(text, source, style, 0, LayoutFlags(flags)))
        };
        let thumb = child(
            tree,
            code::THUMB,
            [STAND_IN_H, STAND_IN_H],
            Box::new(Thumbnail {
                file: view.thumbnail,
            }),
        );
        tree.set_mouse_enabled(thumb, false);
        let border = child(
            tree,
            code::BORDER_THUMB,
            [STAND_IN_H, STAND_IN_H],
            Box::new(ThumbBorder),
        );
        tree.set_mouse_enabled(border, false);
        tree.set_layer(border, THUMB_BORDER_LAYER);
        let title = child(
            tree,
            code::TITLE,
            [dw, 20.0],
            label(view.title, TITLE_STYLE, LayoutFlags::NO_WRAP),
        );
        tree.set_mouse_enabled(title, false);
        let desc = child(
            tree,
            code::DESC,
            [dw, dh],
            Box::new(DescView(Label::new(
                RichText::default(),
                TextSource::None,
                u32::MAX,
                0,
                LayoutFlags(0),
            ))),
        );
        tree.set_mouse_enabled(desc, false);
        // The district list (`super::district`): the host fills and opens it.
        let district = (!view.guild_hall).then(|| {
            child(
                tree,
                code::DISTRICT,
                [dw, STAND_IN_H],
                Box::new(DistrictBar::new(view.district.into_iter().collect(), 0)),
            )
        });
        let ports = (!ports.is_empty()).then(|| {
            let gap = child(tree, code::GAP_PORTS, [dw, 0.0], label(None, u32::MAX, 0));
            tree.set_mouse_enabled(gap, false);
            let txt = child(
                tree,
                code::TXT_PORTS,
                [dw, 20.0],
                label(Some(PORTS_TEXT), TITLE_STYLE, LayoutFlags::NO_WRAP),
            );
            tree.set_mouse_enabled(txt, false);
            let rows = ports
                .iter()
                .map(|p| {
                    p.name
                        .map_or_else(|| RichText::default().into(), LabelText::client)
                })
                .collect();
            child(
                tree,
                code::LIST_PORTS,
                [dw, STAND_IN_H],
                Box::new(PortList {
                    rows,
                    selected: 0,
                    changed: false,
                    travel: false,
                }),
            )
        });
        let button = |tree: &mut Tree, at: (u32, &'static str), text: u32, style: u32| {
            child(
                tree,
                at,
                [BUTTON_W, BUTTON_H],
                Box::new(LatchButton {
                    inner: Button::new(
                        LabelText::client(text),
                        TextSource::Authored(text),
                        ButtonSkin::Standard,
                    )
                    .with_style(style),
                    clicked: false,
                }),
            )
        };
        let cancel = button(tree, code::CANCEL, CANCEL_TEXT, CANCEL_STYLE);
        let travel = button(tree, code::TRAVEL, TRAVEL_TEXT, TRAVEL_STYLE);
        // Travel is the default button (Enter / numpad
        // Enter / Space) and Cancel the cancel button
        // (Escape).
        let _ = place_form(tree, frame, forms, name, SafeZone::NONE);
        let mut info = Self {
            frame,
            callout,
            mission: view.mission,
            tag: view.mission,
            travel,
            cancel,
            title,
            desc,
            thumb,
            district,
            ports,
        };
        info.update(tree, view);
        Some(info)
    }

    /// Updates the panel for `view`'s mission: the title, the description,
    /// the thumbnail and the district.
    pub fn update(&mut self, tree: &mut Tree, view: &MapInfoView) {
        self.mission = view.mission;
        if let (Some(id), Some(l)) = (view.title, tree.control_mut::<Label>(self.title)) {
            l.set_key(StringKey::Id(id));
        }
        match view.description {
            Some(key) => {
                if let Some(d) = tree.control_mut::<DescView>(self.desc) {
                    d.0.set_key(key);
                }
                tree.set_visible(self.desc, true);
            }
            None => tree.set_visible(self.desc, false),
        }
        if let Some(t) = tree.control_mut::<Thumbnail>(self.thumb) {
            t.file = view.thumbnail;
        }
        if let (Some(id), Some(key)) = (self.district, view.district)
            && let Some(d) = tree.control_mut::<DistrictBar>(id)
            && d.keys().is_empty()
        {
            d.set_entries(&[key], 0);
        }
    }

    /// After a window resize the wedge still starts at the ship icon: the
    /// callout from the panel's
    /// current rect to `icon` (world-map local, y up), the clicked tag's
    /// icon where it is now; `None` (the tag is hidden) keeps the last one.
    /// **OURS**: the client keeps the point taken when the panel opened, so
    /// after a resize its wedge stays with the panel, not the
    /// icon.
    pub fn follow(&self, tree: &mut Tree, icon: Option<[Unit; 2]>) {
        let Some(panel) = tree.rect(self.frame) else {
            return;
        };
        if let Some(c) = tree.control_mut::<Callout>(self.callout) {
            c.panel = panel;
            if let Some(icon) = icon {
                c.icon_up = icon;
            }
        }
    }

    /// The district list's drop list, if the panel has one.
    #[must_use]
    pub const fn district(&self) -> Option<FrameId> {
        self.district
    }

    /// Whether the panel is still on the tree.
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<LatchButton>(self.travel).is_some()
    }

    /// A key's press of the default (Travel) or cancel button
    /// (`Tree::key`'s `Notify::Activated`), latched as a click; `false` when
    /// `id` is neither.
    pub fn press(&self, tree: &mut Tree, id: FrameId) -> bool {
        if id != self.travel && id != self.cancel {
            return false;
        }
        if let Some(b) = tree.control_mut::<LatchButton>(id) {
            b.clicked = true;
        }
        true
    }

    /// What was asked since the last call: Travel first, then a port
    /// selection, then Cancel.
    pub fn take_action(&self, tree: &mut Tree) -> Option<MapInfoAction> {
        let mut took = |id: FrameId| {
            tree.control_mut::<LatchButton>(id)
                .is_some_and(|b| std::mem::take(&mut b.clicked))
        };
        if took(self.travel) {
            return Some(MapInfoAction::Travel);
        }
        let cancel = took(self.cancel);
        if let Some(list) = self.ports.and_then(|id| tree.control_mut::<PortList>(id)) {
            let (changed, travel) = (
                std::mem::take(&mut list.changed),
                std::mem::take(&mut list.travel),
            );
            if changed {
                // A selection change is handled before a double
                // click's travel; the host travels on the next call.
                list.travel = travel;
                return Some(MapInfoAction::Port(list.selected));
            }
            if travel {
                return Some(MapInfoAction::Travel);
            }
        }
        cancel.then_some(MapInfoAction::Cancel)
    }

    /// Removes the panel.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
        tree.remove(self.callout);
    }
}

#[cfg(test)]
mod tests {
    use eden_client::ui_forms::UiForms;

    use super::{Callout, MapInfo, MapInfoView};
    use crate::game::world_map::WorldMapFrame;
    use crate::game::{FrameSpec, Rect, Tree};

    /// After a window resize the panel and its wedge still match the map.
    /// The client places the panel
    /// left + bottom and a map resize
    /// never moves it: a smaller map keeps the panel's left
    /// and bottom offsets. The callout covers the resized map and, with
    /// `follow`, runs from the panel's current rect to the tag's current
    /// icon. Fails when the panel is added with `tree.add` (top-anchored) or
    /// `follow` leaves the icon.
    #[test]
    fn a_map_resize_keeps_the_panel_bottom_left_and_the_wedge_follows() {
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let root = tree.root();
        let map = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 1280.0, 800.0),
                Box::new(WorldMapFrame::default()),
            ),
        );
        let forms = UiForms::parse(b"[GmMapInfo]\nDefSize=300,200\n").expect("forms");
        let view = MapInfoView {
            mission: 7,
            title: None,
            description: None,
            thumbnail: 0,
            district: None,
            guild_hall: false,
            port_list: false,
        };
        let info = MapInfo::open(&mut tree, map, &forms, &view, &[], [100.0, 100.0]).expect("open");
        let before = tree.rect(info.frame).expect("panel");
        assert_eq!(before.x, 128.0, "28 right of the icon");
        let bottom = 800.0 - before.bottom();
        assert_eq!(bottom, 128.0, "28 above the icon (y up)");
        tree.set_rect(map, Rect::new(0.0, 0.0, 1000.0, 600.0));
        let after = tree.rect(info.frame).expect("panel");
        assert_eq!(after.x, before.x, "left kept");
        assert_eq!(600.0 - after.bottom(), bottom, "bottom kept");
        assert_eq!((after.w, after.h), (before.w, before.h), "native size");
        let callout = tree.rect(info.callout).expect("callout");
        assert_eq!(
            (callout.w, callout.h),
            (1000.0, 600.0),
            "over the whole map"
        );
        info.follow(&mut tree, Some([60.0, 70.0]));
        let c = tree.control_mut::<Callout>(info.callout).expect("callout");
        assert_eq!(c.panel, after);
        assert_eq!(c.icon_up, [60.0, 70.0]);
        info.follow(&mut tree, None);
        let c = tree.control_mut::<Callout>(info.callout).expect("callout");
        assert_eq!(c.icon_up, [60.0, 70.0], "a hidden tag keeps the last point");
        // Style `0x28` resizes the width only, never below the
        // form's size. Fails with `resizable: [false, false]`.
        assert_eq!(tree.resizable(info.frame), [true, false]);
        let [r0, r1] = crate::game::toolbox::drag_grip(&mut tree, info.frame, [80.0, 50.0]);
        assert!((r1.w - r0.w - 80.0).abs() < 1e-3, "{r1:?}");
        assert!((r1.h - r0.h).abs() < 1e-3, "{r1:?}");
        let [_, r2] = crate::game::toolbox::drag_grip(&mut tree, info.frame, [-500.0, 0.0]);
        assert!((r2.w - r0.w).abs() < 1e-3, "{r2:?}");
    }

    /// A district picked from the panel's list, then
    /// Space presses Travel (the default button), as with nothing picked:
    /// the drop list takes no key focus (not a tab stop).
    #[test]
    fn space_after_a_district_pick_presses_travel() {
        use crate::game::{GameInput, KeyEvent, Modifiers, Notify, UiKey};
        use eden_client::ui_strings::StringKey;
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let root = tree.root();
        let map = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 1280.0, 800.0),
                Box::new(WorldMapFrame::default()),
            ),
        );
        let forms = UiForms::parse(b"[GmMapInfo]\nDefSize=300,200\n").expect("forms");
        let view = MapInfoView {
            mission: 7,
            title: None,
            description: None,
            thumbnail: 0,
            district: Some(StringKey::Id(1)),
            guild_hall: false,
            port_list: false,
        };
        let info = MapInfo::open(&mut tree, map, &forms, &view, &[], [100.0, 100.0]).expect("open");
        let bar = info.district.expect("a district list");
        crate::game::district::set_entries(
            &mut tree,
            bar,
            &[StringKey::Id(1), StringKey::Id(2), StringKey::Id(3)],
            0,
        );
        let click = |tree: &mut Tree, at: [f32; 2]| {
            let mut out = tree.input(GameInput::PointerMoved(at));
            for pressed in [true, false] {
                out.extend(tree.input(GameInput::PointerButton {
                    pos: at,
                    primary: true,
                    pressed,
                }));
            }
            out
        };
        let centre = |r: Rect| [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let at = centre(tree.abs_rect(bar).unwrap());
        click(&mut tree, at);
        assert!(crate::game::district::take_click(&mut tree, bar));
        crate::game::district::open_list(&mut tree, bar);
        let popup = tree.popup_of(bar).expect("open");
        let list = tree.abs_rect(popup).unwrap();
        // The second row.
        let row = [list.x + list.w / 2.0, list.y + list.h * 0.5];
        click(&mut tree, row);
        let picked = crate::game::district::take_pick(&mut tree, bar);
        assert!(picked.is_some(), "a row picked");
        assert_eq!(tree.key_focus(), None, "a drop list takes no focus");
        let r = tree.key(KeyEvent {
            key: UiKey::Space,
            pressed: true,
            mods: Modifiers::default(),
            repeat: false,
        });
        assert!(
            r.notifies.contains(&Notify::Activated(info.travel)),
            "Space presses Travel: {:?}",
            r.notifies
        );
    }
}
