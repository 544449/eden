//! The map frame's control: the picture layer by layer, and the pointer.

use super::draw::{
    MapLabel, MapPathing, MapQuad, MapSprite, SharedQuads, WorldMapDraw, WorldMapInput,
};
use super::geometry::{
    add_quads, arrow_item, callout_geometry, disc_items, elite_content, icon_item, mesh_item,
    one_pass, quads_content, sprite_item, strip_item,
};
use super::labels::{draw_label, draw_status, reaches};
use crate::game::content::{Content, Geometry};
use crate::game::layer::LayerCache;
use crate::game::widgets::tooltip::{TipPlacement, draw_line_tip_icon, side};
use crate::game::widgets::window_frame::{TITLE_BUTTONS, client_border, close_art_rect, close_box};
use crate::game::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, MouseButton, Notify, Rect,
    Resources, Unit, skin,
};

/// The tip's offset from the pointer, frame units.
const TIP_OFFSET: Unit = 32.0;

/// The inset's callout (inset only):
/// up to two triangles from the zone's icon to the inset's
/// near edges, solid `0x60000000`.
const CALLOUT_COLOUR: [u8; 4] = [0, 0, 0, 0x60];

/// The world map's control.
#[derive(Debug, Default)]
pub struct WorldMapFrame {
    pub(super) draw: WorldMapDraw,
    /// The ground and [`WorldMapDraw::base`], cached.
    pub(super) base_layer: LayerCache<Vec<MapQuad>>,
    /// [`WorldMapDraw::elites`], cached.
    pub(super) elite_layer: LayerCache<Vec<MapSprite>>,
    /// [`WorldMapDraw::tags`], cached.
    pub(super) tag_layer: LayerCache<Vec<MapQuad>>,
    /// [`WorldMapDraw::carto`], cached.
    pub(super) carto_layer: LayerCache<SharedQuads>,
    /// [`WorldMapDraw::pathing`], cached.
    pub(super) pathing_layer: LayerCache<MapPathing>,
    /// [`WorldMapDraw::vanquish`], cached.
    pub(super) vanquish_layer: LayerCache<MapPathing>,
    /// [`WorldMapDraw::labels`], cached.
    pub(super) label_layer: LayerCache<Vec<MapLabel>>,
    pub(super) inputs: Vec<WorldMapInput>,
    pub(super) held: u32,
    /// The pointer over the frame, frame-local, top-down (`None` away).
    pub(super) pointer: Option<[Unit; 2]>,
    /// The mission map window, whose content clips at
    /// its rect ([`Self::map_window`]).
    pub(super) clips: bool,
    /// The world map's inset: the dialog chrome its window wears, by the
    /// dialog style word ([`INSET_DIALOG_STYLE`]).
    pub(super) dialog: Option<u32>,
    /// A press on the dialog's close box: held, and still over it.
    pub(super) close: (bool, bool),
}

/// The inset's dialog style: `7`, no caption
/// (the captionless skin) with the close box; no pin.
pub const INSET_DIALOG_STYLE: u32 = 7;

/// The client area of a frame `rect` in the dialog chrome of `style`: the
/// rect less the dialog's client border ([`client_border`]), where the map
/// of a framed map window draws (its content size).
#[must_use]
pub fn content_rect(rect: Rect, style: u32) -> Rect {
    let [left, top, right, bottom] = client_border(style);
    Rect::new(
        rect.x + left,
        rect.y + top,
        (rect.w - left - right).max(0.0),
        (rect.h - top - bottom).max(0.0),
    )
}

impl WorldMapFrame {
    /// The mission map window's content: the map window, clipped at its rect.
    /// Unclipped, the zone's detail chunks paint past the window over the
    /// screen and over its own caption, close box and grip.
    #[must_use]
    pub fn map_window() -> Self {
        Self {
            clips: true,
            ..Self::default()
        }
    }
}

fn bit(button: MouseButton) -> u32 {
    1u32 << button.index()
}

impl Control for WorldMapFrame {
    fn kind(&self) -> &'static str {
        "world_map"
    }

    fn clips_self(&self) -> bool {
        self.clips
    }

    #[allow(clippy::too_many_lines, reason = "one map draw, layer by layer")]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let outer = view.rect;
        // In the dialog chrome the map draws in the dialog's client area.
        let r = self.dialog.map_or(outer, |s| content_rect(outer, s));
        // Frame-local y-up → absolute top-down.
        let at = |x: f32, y: f32| [r.x + x, r.y + r.h - y];
        let at_outer = |x: f32, y: f32| [outer.x + x, outer.y + outer.h - y];
        // The inset's callout reaches past the frame; its content does not.
        let clip = match self.draw.inset_icon {
            Some(icon) => {
                let mut callout = Content::new();
                if let Some(geometry) = callout_geometry(icon, [outer.w, outer.h], &at_outer) {
                    callout.add(one_pass(
                        0,
                        geometry,
                        res.white(),
                        Blend::Alpha,
                        CALLOUT_COLOUR,
                    ));
                }
                out.with_clip(view.scale.to_device(view.clip), |out| {
                    callout.draw(out, view.scale);
                    // The dialog's skin round the frame, under the map.
                    if let Some(style) = self.dialog {
                        let c =
                            crate::game::widgets::window_frame::Chrome::new(outer, style, [0; 4]);
                        skin::nine_slice(
                            out,
                            res,
                            c.body.1,
                            c.body.0,
                            view.scale,
                            c.body_colour,
                            Blend::Alpha,
                        );
                    }
                });
                view.clip.intersect(r)
            }
            // The mission map window: its own rect.
            None if self.clips => view.clip.intersect(r),
            None => view.clip,
        };
        let mut content = Content::new();
        // The frontier strips at their place among the quads.
        let strips = |content: &mut Content| {
            for strip in &self.draw.strips {
                content.add(strip_item(strip, &at));
            }
        };
        let quads = &self.draw.quads;
        let (under, above) = quads.split_at(self.draw.strips_at.min(quads.len()));
        add_quads(&mut content, under, &at);
        strips(&mut content);
        add_quads(&mut content, above, &at);
        // After the elites (all layer 0): the lines, then layer 1.
        let mut over = Content::new();
        for line in &self.draw.lines {
            let points: Vec<[Unit; 2]> = line.points.iter().map(|&[x, y]| at(x, y)).collect();
            let [a, red, green, blue] = line.rgba.to_be_bytes();
            let width = view.scale.at_least_a_pixel(line.width_px);
            over.add(one_pass(
                0,
                Geometry::polyline(&points, width),
                res.white(),
                Blend::Alpha,
                [red, green, blue, a],
            ));
        }
        if let Some(icon) = self.draw.icon.filter(|i| i.alpha > 0.0) {
            over.add(icon_item(icon, &at));
        }
        if let Some(arrow) = self.draw.arrow {
            over.add(arrow_item(arrow, &at));
        }
        let anchor = view.scale.to_device(r);
        out.with_clip(view.scale.to_device(clip), |out| {
            // The ground and the tiles (their fog grids), one
            // cached layer while the map holds still; the mission map has
            // no base and draws its ground here.
            let ground = |out: &mut DrawList| {
                crate::game::skin::solid(out, r, view.scale, [0, 0, 0, 0xff]);
            };
            if self.draw.base.is_empty() {
                ground(out);
            } else {
                self.base_layer.draw(
                    out,
                    res,
                    (&self.draw.base, anchor, view.scale.px_per_unit),
                    |out, _| {
                        ground(out);
                        quads_content(&self.draw.base, &at).draw(out, view.scale);
                        true
                    },
                );
            }
            content.draw(out, view.scale);
            if !self.draw.carto.0.is_empty() {
                self.carto_layer.draw(
                    out,
                    res,
                    (&self.draw.carto, anchor, view.scale.px_per_unit),
                    |out, _| {
                        // Only the squares that reach the run's rect.
                        let shown = self.draw.carto.0.iter().filter(|q| {
                            let [x0, y0, x1, y1] = q.frame;
                            let [left, top] = at(x0, y1);
                            reaches(out, view.scale, Rect::new(left, top, x1 - x0, y1 - y0))
                        });
                        let mut content = Content::new();
                        add_quads(&mut content, shown, &at);
                        content.draw(out, view.scale);
                        true
                    },
                );
            }
            let placed_items = |p: &MapPathing, out: &mut DrawList, res: &mut Resources| {
                let mut content = Content::new();
                let placed = |q: [f32; 2]| {
                    let [x, y] = p.place(q);
                    at(x, y)
                };
                for item in crate::game::pathing::items(&p.draw, 0, &placed, p.ramp, res) {
                    content.add(item);
                }
                content.draw(out, view.scale);
            };
            // The Vanquish overlay under the pathing map.
            if let Some(p) = &self.draw.vanquish {
                self.vanquish_layer.draw(
                    out,
                    res,
                    (p, anchor, view.scale.px_per_unit),
                    |out, res| {
                        placed_items(p, out, res);
                        true
                    },
                );
            }
            if let Some(p) = &self.draw.vanquish_live {
                placed_items(p, out, res);
            }
            if let Some(p) = &self.draw.pathing {
                self.pathing_layer.draw(
                    out,
                    res,
                    (p, anchor, view.scale.px_per_unit),
                    |out, res| {
                        placed_items(p, out, res);
                        true
                    },
                );
            }
            // The tags, cached; their blinking layers over them.
            if !self.draw.tags.is_empty() {
                self.tag_layer.draw(
                    out,
                    res,
                    (&self.draw.tags, anchor, view.scale.px_per_unit),
                    |out, _| {
                        quads_content(&self.draw.tags, &at).draw(out, view.scale);
                        true
                    },
                );
            }
            let mut sprites = quads_content(&self.draw.tag_blinks, &at);
            for d in &self.draw.discs {
                for item in disc_items(d, &at, res.white()) {
                    sprites.add(item);
                }
            }
            for s in &self.draw.sprites {
                sprites.add(sprite_item(s, &at));
            }
            for m in &self.draw.meshes {
                sprites.add(mesh_item(m, &at, res.white()));
            }
            sprites.draw(out, view.scale);
            if !self.draw.elites.is_empty() {
                self.elite_layer.draw(
                    out,
                    res,
                    (&self.draw.elites, anchor, view.scale.px_per_unit),
                    |out, _| {
                        // Only the markers that reach the
                        // run's rect (its clip and margin).
                        let shown: Vec<MapSprite> = self
                            .draw
                            .elites
                            .iter()
                            .filter(|sprite| {
                                let half = sprite.side * std::f32::consts::FRAC_1_SQRT_2;
                                let [left, top] = at(sprite.at[0] - half, sprite.at[1] + half);
                                let side = 2.0 * half;
                                reaches(out, view.scale, Rect::new(left, top, side, side))
                            })
                            .copied()
                            .collect();
                        elite_content(&shown, &at).draw(out, view.scale);
                        true
                    },
                );
            }
            over.draw(out, view.scale);
        });
        // The labels, cached (built again while a name is
        // pending).
        if !self.draw.labels.is_empty() {
            self.label_layer.draw(
                out,
                res,
                (&self.draw.labels, anchor, view.scale.px_per_unit),
                |out, res| {
                    let mut complete = true;
                    for label in &self.draw.labels {
                        complete &= draw_label(view, out, res, label);
                    }
                    complete
                },
            );
        }
        if let Some(key) = self.draw.status {
            draw_status(view, out, res, key, self.clips);
        }
        if let Some(tip) = self.draw.tip {
            let (owner, placement) = if let Some(o) = tip.owner {
                (
                    Rect::new(r.x + o.x, r.y + o.y, o.w, o.h),
                    TipPlacement::default(),
                )
            } else {
                #[allow(clippy::cast_precision_loss, reason = "frame units")]
                let offset = [
                    tip.at[0] as Unit + TIP_OFFSET,
                    -(tip.at[1] as Unit + TIP_OFFSET),
                ];
                let pointer = TipPlacement {
                    anchor: side::LEFT | side::TOP,
                    pivot: side::LEFT | side::TOP,
                    offset,
                };
                (r, pointer)
            };
            draw_line_tip_icon(
                out,
                res,
                view.scale,
                owner,
                &placement,
                &tip.lines(),
                tip.icon(),
            );
        }
        // The dialog's close box over the map.
        if let Some(hit) = self.dialog.and_then(|s| close_box(s, outer.w)) {
            let art = close_art_rect(hit).translate([outer.x, outer.y]);
            let over = view
                .pointer
                .is_some_and(|[x, y]| hit.hit([x - outer.x, y - outer.y]));
            let index = match self.close {
                (true, true) => 2,
                _ => u32::from(view.hovered && over),
            };
            skin::image(
                out,
                res,
                TITLE_BUTTONS,
                Some(skin::ImageCell {
                    index,
                    cell: [16, 16],
                    sheet: [128, 16],
                }),
                art,
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
        }
    }

    /// The inset's close box as a push button: a press in it, released over
    /// it, is [`Notify::CloseClicked`] for the frame.
    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.dialog
            .and_then(|s| close_box(s, size[0]))
            .is_some_and(|r| r.hit(local))
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let close = self.dialog.and_then(|s| close_box(s, view.rect.w));
        match (ev, close) {
            (FrameEvent::Press(local), Some(hit)) if hit.hit(local) => {
                self.close = (true, true);
                return None;
            }
            (FrameEvent::Drag([x, y]), Some(hit)) if self.close.0 => {
                self.close.1 = hit.hit([x - view.rect.x, y - view.rect.y]);
                return None;
            }
            (FrameEvent::Release { inside }, Some(_)) if self.close.0 => {
                let click = inside && self.close.1;
                self.close = (false, false);
                return click.then_some(Notify::CloseClicked(view.id));
            }
            _ => {}
        }
        if let FrameEvent::Drag(abs) = ev {
            self.inputs.push(WorldMapInput::Move {
                pos: [abs[0] - view.rect.x, abs[1] - view.rect.y],
                buttons: self.held,
            });
        }
        None
    }

    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.pressed {
            self.held |= bit(ev.button);
            self.inputs.push(WorldMapInput::Down {
                button: u32::try_from(ev.button.index()).unwrap_or(0),
                pos: ev.pos,
                double: ev.double,
            });
        } else {
            self.held &= !bit(ev.button);
            self.inputs.push(WorldMapInput::Up { buttons: self.held });
        }
        None
    }

    fn held_move(
        &mut self,
        view: &FrameView<'_>,
        _button: MouseButton,
        pos: [Unit; 2],
        _inside: bool,
    ) -> Option<Notify> {
        self.inputs.push(WorldMapInput::Move {
            pos: [pos[0] - view.rect.x, pos[1] - view.rect.y],
            buttons: self.held,
        });
        None
    }

    fn wheel(&mut self, _view: &FrameView<'_>, delta: f32) -> bool {
        self.inputs.push(WorldMapInput::Wheel(delta));
        true
    }

    fn pad_scroll(&mut self, _view: &FrameView<'_>, delta: [f32; 2]) -> bool {
        self.inputs.push(WorldMapInput::Scroll(delta));
        true
    }

    /// The pointer between presses (no button held): Eden's tree
    /// sends moves only to a capture, so the hover is read here each tick.
    fn advance(&mut self, view: &FrameView<'_>, _dt: f32) -> Option<Notify> {
        let p = view
            .pointer
            .map(|p| [p[0] - view.rect.x, p[1] - view.rect.y]);
        if p != self.pointer {
            self.pointer = p;
            if let (Some(pos), 0) = (p, self.held) {
                self.inputs.push(WorldMapInput::Move { pos, buttons: 0 });
            }
        }
        None
    }

    /// The right button scrolls the map.
    fn takes_other_buttons(&self) -> bool {
        true
    }
}
