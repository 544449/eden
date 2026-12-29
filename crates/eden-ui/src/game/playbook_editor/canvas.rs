//! The playbook editor's map (`PlaybookWindow.cpp` `Editor::DrawMap`,
//! `DrawWalkable`, `DrawCardMarkers`, `DrawPlotPreview`, the card tooltip):
//! the dark pane, the map's walkable trapezoids in the map colour, every
//! entry drawn, the drawing being plotted, the plot's hint, and the hovered
//! entry's name and lines as a tip. The mouse and keys go to
//! `eden_client::qol::playbook::map_view::Canvas`; what they ask is taken by
//! the editor ([`MapCanvas::take_events`]).
//!
//! **OURS**: the continent's map art under the trapezoids is not drawn
//! (GWToolbox's `DrawContinentTiles`); while the map's trapezoids are read
//! the pane is empty; the tip uses the client's tip box.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT).

use std::sync::Arc;

use eden_client::eden_text::EdenText;
use eden_client::qol::playbook::map_view::{
    BACKGROUND, Canvas, MARKER, MARKER_SELECTED, MapButton, MapEvent, MapGeometry, MapKey,
    NO_WALKABLE, PREVIEW, ZOOM_RANGE,
};
use eden_client::qol::playbook::{Card, EntryKind, geometry};
use eden_client::ui_art::RichText;

use crate::game::content::{Content, Geometry, Item, Pass};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::widgets::tooltip::{TipPlacement, draw_label_tip_in};
use crate::game::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, KeyEvent, KeyOutcome,
    MouseButton, Notify, Rect, Resources, UiKey, UiScale, Unit,
};

/// A circle's segments (`AddCircle(…, 48)`).
const SEGMENTS: u16 = 48;
/// The hint's and the no-data text's offset from the pane's top-left.
const TEXT_AT: Unit = 8.0;
/// A label's offset from its marker (`center + (6, −6)`).
const LABEL_AT: [Unit; 2] = [6.0, -6.0];
/// The text style of the pane's texts (**OURS**: `ImGui`'s default font).
const TEXT_STYLE: u32 = 0;
/// White.
const WHITE: [u8; 4] = [0xff; 4];
/// A selected drawing's corner handle (`AddCircleFilled(corner, 4)`).
const HANDLE_RADIUS: Unit = 4.0;

/// The map's trapezoids: being read, or read (`None`: the map has none).
#[derive(Clone, Debug, Default)]
pub enum MapData {
    /// Being read.
    #[default]
    Loading,
    /// Read.
    Ready(Arc<MapGeometry>),
}

/// The map pane.
#[derive(Debug, Default)]
pub struct MapCanvas {
    state: Canvas,
    cards: Vec<Card>,
    selected: Option<usize>,
    data: MapData,
    /// The walkable fill, `0xAARRGGBB`.
    walkable: u32,
    events: Vec<MapEvent>,
    /// Buttons held.
    held: u32,
    /// The map colour swatch, frame-local: its tip.
    swatch: Rect,
    /// The pane's size and the zoom when the zoom was last chosen, and the
    /// zoom [`Self::resize`] last left.
    chosen: ([Unit; 2], f32),
    zoom_left: f32,
}

impl MapCanvas {
    /// An empty pane filling walkable ground with `walkable`.
    #[must_use]
    pub fn new(walkable: u32) -> Self {
        Self {
            walkable,
            ..Self::default()
        }
    }

    /// The entries drawn and the open one.
    pub fn set_cards(&mut self, cards: &[Card], selected: Option<usize>) {
        self.cards = cards.to_vec();
        self.selected = selected;
        self.state.sync(cards.len());
    }

    /// The map's trapezoids; a new map fits the view again.
    pub fn set_data(&mut self, data: MapData) {
        let same = match (&self.data, &data) {
            (MapData::Ready(a), MapData::Ready(b)) => Arc::ptr_eq(a, b),
            (MapData::Loading, MapData::Loading) => true,
            _ => false,
        };
        if !same {
            self.data = data;
            self.state.unfit();
        }
    }

    /// The pane's size (`DrawMap`'s resize): the view fitted once the
    /// trapezoids are read, then kept to the pane's scale.
    ///
    /// **OURS**: the scale is taken from the size the zoom was last chosen
    /// at (a fit, the wheel), so a pane dragged wider and back shows the
    /// same view; `DrawMap` takes it from the last frame's size, and each
    /// such drag leaves the map smaller.
    pub fn resize(&mut self, size: [Unit; 2]) {
        if !matches!(self.data, MapData::Ready(_)) && !self.state.fitted {
            return;
        }
        let was = self.state.view;
        let scaled = self.state.fitted && was.size[0] > 0.0 && was.size[1] > 0.0;
        #[allow(clippy::float_cmp, reason = "any other zoom was chosen since")]
        if was.zoom != self.zoom_left {
            self.chosen = (was.size, was.zoom);
        }
        let bounds = self.bounds();
        self.state.resize(size, bounds);
        if scaled {
            let ([w, h], zoom) = self.chosen;
            let k = (size[0] / w).min(size[1] / h);
            self.state.view.zoom = (zoom * k).clamp(ZOOM_RANGE[0], ZOOM_RANGE[1]);
        } else {
            self.chosen = (size, self.state.view.zoom);
        }
        self.zoom_left = self.state.view.zoom;
    }

    /// The view's zoom.
    #[cfg(test)]
    pub(super) const fn zoom(&self) -> f32 {
        self.state.view.zoom
    }

    /// The walkable fill, `0xAARRGGBB`.
    pub const fn set_walkable(&mut self, argb: u32) {
        self.walkable = argb;
    }

    /// The colour swatch's frame-local rect (its tip).
    pub const fn set_swatch(&mut self, rect: Rect) {
        self.swatch = rect;
    }

    /// "Reset zoom and rotation" (`FitView`).
    pub fn fit(&mut self) {
        let bounds = self.bounds();
        self.state.fit(bounds);
    }

    /// The menu's "Draw line" / "Draw circle" / "Draw polygon".
    pub fn start_plot(&mut self, kind: EntryKind) {
        self.state.start_plot(kind);
    }

    /// What the mouse and keys asked since the last call.
    pub fn take_events(&mut self) -> Vec<MapEvent> {
        std::mem::take(&mut self.events)
    }

    /// The canvas state (the view).
    #[must_use]
    pub const fn state(&self) -> &Canvas {
        &self.state
    }

    fn bounds(&self) -> Option<[f32; 4]> {
        match &self.data {
            MapData::Ready(g) => g.bounds,
            MapData::Loading => None,
        }
    }

    fn push(&mut self, e: Option<MapEvent>) {
        self.events.extend(e);
    }

    /// Everything but the texts as one coloured geometry, then the plot
    /// preview's.
    #[expect(
        clippy::many_single_char_names,
        reason = "layout maths in the usual x, y, w, h, l, t, r, b names"
    )]
    fn geometry(&self, origin: [Unit; 2], scale: &UiScale) -> (Geometry, Geometry) {
        let v = &self.state.view;
        let at = |p: [f32; 2]| {
            let s = v.to_screen(p);
            [origin[0] + s[0], origin[1] + s[1]]
        };
        let mut g = Geometry::default();
        if let MapData::Ready(map) = &self.data {
            // `DrawWalkable`: the quads that meet the view's game bounds.
            let corners =
                [[0.0, 0.0], [v.size[0], 0.0], v.size, [0.0, v.size[1]]].map(|c| v.to_game(c));
            let lo = corners
                .iter()
                .fold([f32::MAX; 2], |m, c| [m[0].min(c[0]), m[1].min(c[1])]);
            let hi = corners
                .iter()
                .fold([f32::MIN; 2], |m, c| [m[0].max(c[0]), m[1].max(c[1])]);
            let colour = rgba(self.walkable);
            for q in &map.quads {
                let [a, _, c, _] = *q;
                if a[0].max(c[0]) < lo[0]
                    || a[0].min(c[0]) > hi[0]
                    || a[1].max(c[1]) < lo[1]
                    || a[1].min(c[1]) > hi[1]
                {
                    continue;
                }
                let [p0, p1, p2, p3] = q.map(at);
                add(
                    &mut g,
                    &Geometry::quad([p0, p1, p3, p2], [[0.0; 2]; 4]),
                    colour,
                );
            }
        }
        for (i, card) in self.cards.iter().enumerate() {
            self.card_geometry(&mut g, card, self.selected == Some(i), (scale, &at));
        }
        let mut preview = Geometry::default();
        if let (Some(plot), Some(mouse)) = (&self.state.plot, self.state.pointer) {
            let points: Vec<[Unit; 2]> = plot.points.iter().map(|&p| at(p)).collect();
            let m = [origin[0] + mouse[0], origin[1] + mouse[1]];
            match (plot.kind, points.as_slice()) {
                (EntryKind::Line, [a]) => {
                    add(&mut preview, &Geometry::polyline(&[*a, m], 1.5), PREVIEW);
                }
                (EntryKind::Circle, [a]) => {
                    let r = (m[0] - a[0]).hypot(m[1] - a[1]);
                    add(&mut preview, &ring(*a, r, 1.0), PREVIEW);
                }
                (EntryKind::Polygon, [.., last]) => {
                    add(&mut preview, &Geometry::polyline(&points, 1.5), PREVIEW);
                    add(&mut preview, &Geometry::polyline(&[*last, m], 1.0), PREVIEW);
                }
                _ => {}
            }
        }
        (g, preview)
    }

    /// `DrawCardMarkers` for one entry.
    fn card_geometry(
        &self,
        g: &mut Geometry,
        card: &Card,
        selected: bool,
        (scale, at): (&UiScale, &impl Fn([f32; 2]) -> [Unit; 2]),
    ) {
        let zoom = self.state.view.zoom;
        #[allow(clippy::cast_precision_loss, reason = "a thickness of 1..200")]
        let outline = scale.at_least_a_pixel(card.thickness as f32 * zoom);
        // An entry off the map (disabled, or "Draw on map" unticked) is dimmed.
        let tint = |c: [u8; 4]| {
            if card.enabled && geometry::is_drawn(card) {
                c
            } else {
                [c[0], c[1], c[2], c[3].div_euclid(3)]
            }
        };
        let colour = tint(rgba(card.colour));
        if card.kind == EntryKind::Instruction {
            let c = at(card.location);
            let marker = tint(if selected { MARKER_SELECTED } else { MARKER });
            add(
                g,
                &ring(
                    c,
                    card.radius * zoom,
                    scale.at_least_a_pixel(if selected { 2.5 } else { 1.0 }),
                ),
                marker,
            );
            add(g, &disc(c, if selected { 5.0 } else { 3.0 }), marker);
            return;
        }
        // `BuildCardTriangles`: the fill, the outline, the arrows.
        let triangles = |tris: &mut dyn Iterator<Item = [[f32; 2]; 3]>| {
            let mut fill = Geometry::default();
            for t in tris {
                let base = u32::try_from(fill.positions.len()).unwrap_or(u32::MAX);
                fill.positions.extend(t.map(at));
                fill.tex_in.extend([[0.0; 2]; 3]);
                fill.indices
                    .extend([base, base.saturating_add(1), base.saturating_add(2)]);
            }
            fill
        };
        if card.filled {
            match card.kind {
                EntryKind::Circle => add(g, &disc(at(card.location), card.radius * zoom), colour),
                EntryKind::Polygon if card.points.len() >= 3 => {
                    let tris =
                        eden_client::maps::ground_shapes::fill_triangles_stepped(&card.points, 1);
                    add(g, &triangles(&mut tris.into_iter()), colour);
                }
                _ => {}
            }
        }
        let Some(path) = geometry::outline(card) else {
            return;
        };
        let line: Vec<[Unit; 2]> = path.into_iter().map(at).collect();
        add(g, &Geometry::polyline(&line, outline), colour);
        add(
            g,
            &triangles(&mut geometry::arrows(card).into_iter()),
            colour,
        );
        // The selected line's or polygon's corner handles.
        if selected && matches!(card.kind, EntryKind::Line | EntryKind::Polygon) {
            for &p in &card.points {
                add(g, &disc(at(p), HANDLE_RADIUS), MARKER_SELECTED);
            }
        }
    }

    /// One line of text at `rect`.
    fn text(
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        label: &LabelText,
        rect: Rect,
        colour: [u8; 4],
    ) {
        let Some((now, generation)) = label.resolve(res) else {
            return;
        };
        let rich = now.rich().clone();
        let req = TextRequest {
            text: &rich,
            rect,
            style: TEXT_STYLE,
            extra_effects: 0,
            colour: Some(colour),
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let _ = text::text(out, res, &req, view.scale);
    }

    fn local(view: &FrameView<'_>, abs: [Unit; 2]) -> [f32; 2] {
        [abs[0] - view.rect.x, abs[1] - view.rect.y]
    }
}

/// `0xAARRGGBB` as straight RGBA.
#[must_use]
pub const fn rgba(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// `other` appended in `colour`.
fn add(g: &mut Geometry, other: &Geometry, colour: [u8; 4]) {
    g.append(other, colour);
}

/// A filled circle (`AddCircleFilled`).
fn disc(c: [Unit; 2], r: Unit) -> Geometry {
    let mut g = Geometry::default();
    g.positions.push(c);
    g.tex_in.push([0.0; 2]);
    let step = std::f32::consts::TAU / f32::from(SEGMENTS);
    for k in 0..SEGMENTS {
        let (sin, cos) = (step * f32::from(k)).sin_cos();
        g.positions
            .push([r.mul_add(cos, c[0]), r.mul_add(sin, c[1])]);
        g.tex_in.push([0.0; 2]);
    }
    let n = u32::from(SEGMENTS);
    for k in 1..=n {
        g.indices
            .extend([0, k, if k == n { 1 } else { k.saturating_add(1) }]);
    }
    g
}

/// A circle's outline `width` wide (`AddCircle`).
fn ring(c: [Unit; 2], r: Unit, width: Unit) -> Geometry {
    let step = std::f32::consts::TAU / f32::from(SEGMENTS);
    let points: Vec<[Unit; 2]> = (0..=SEGMENTS)
        .map(|k| {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            [r.mul_add(cos, c[0]), r.mul_add(sin, c[1])]
        })
        .collect();
    Geometry::polyline(&points, width)
}

/// A key's map meaning.
const fn map_key(key: UiKey) -> Option<MapKey> {
    match key {
        UiKey::Escape => Some(MapKey::Escape),
        UiKey::Enter => Some(MapKey::Enter),
        UiKey::Delete => Some(MapKey::Delete),
        _ => None,
    }
}

/// A mouse button's map meaning.
const fn map_button(b: MouseButton) -> MapButton {
    match b {
        MouseButton::Primary => MapButton::Left,
        MouseButton::Middle => MapButton::Middle,
        MouseButton::Secondary => MapButton::Right,
    }
}

impl Control for MapCanvas {
    fn kind(&self) -> &'static str {
        "playbook_map"
    }

    fn focusable(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let dev = view.scale.to_device(r);
        let white = res.white();
        out.with_clip(dev, |out| {
            out.push_quad(dev, [0.0, 0.0, 1.0, 1.0], white, BACKGROUND, Blend::Alpha);
            let (shapes, preview) = self.geometry([r.x, r.y], view.scale);
            let pass = Pass {
                texture: white,
                transform: None,
                blend: Blend::Alpha,
                colour: WHITE,
            };
            let draw = |g: Geometry, out: &mut DrawList| {
                let mut c = Content::new();
                c.add(Item {
                    layer: 0,
                    geometry: g,
                    passes: vec![pass],
                });
                c.draw(out, view.scale);
            };
            draw(shapes, out);
            // The instructions' names (`AddText(center + (6, −6))`).
            for card in self
                .cards
                .iter()
                .filter(|c| c.kind == EntryKind::Instruction)
            {
                let s = self.state.view.to_screen(card.location);
                let at = Rect::new(r.x + s[0] + LABEL_AT[0], r.y + s[1] + LABEL_AT[1], r.w, 0.0);
                let label = LabelText::Authored(RichText::from_text(&card.name));
                Self::text(view, out, res, &label, at, WHITE);
            }
            draw(preview, out);
            let corner = Rect::new(
                r.x + TEXT_AT,
                r.y + TEXT_AT,
                (r.w - 2.0 * TEXT_AT).max(0.0),
                0.0,
            );
            let hint = self.state.plot.as_ref().and_then(|p| match p.kind {
                EntryKind::Line => Some(EdenText::PlaybookMapLineHint),
                EntryKind::Circle => Some(EdenText::PlaybookMapCircleHint),
                EntryKind::Polygon => Some(EdenText::PlaybookMapPolygonHint),
                EntryKind::Instruction => None,
            });
            let empty = matches!(&self.data, MapData::Ready(g) if g.quads.is_empty());
            let (text, colour) = match (hint, empty) {
                (Some(h), _) => (Some(h), WHITE),
                (None, true) => (Some(EdenText::PlaybookMapNoWalkable), NO_WALKABLE),
                (None, false) => (None, WHITE),
            };
            if let Some(text) = text {
                let label = LabelText::eden(text);
                Self::text(view, out, res, &label, corner, colour);
            }
        });
        // The hovered entry's tip (`DrawCardTooltip`), or the swatch's.
        let Some(p) = self.state.pointer.filter(|_| view.hovered) else {
            return;
        };
        let screen = Rect::new(0.0, 0.0, view.scale.screen[0], view.scale.screen[1]);
        let owner = Rect::new(r.x + p[0], r.y + p[1], 1.0, 1.0);
        let placement = TipPlacement::default();
        let s = self.swatch;
        if p[0] >= s.x && p[0] < s.x + s.w && p[1] >= s.y && p[1] < s.y + s.h {
            let label = LabelText::eden(EdenText::PlaybookMapColourTip);
            draw_label_tip_in(out, res, view.scale, owner, &placement, screen, &[label]);
            return;
        }
        let Some(card) = self
            .state
            .hovered(&self.cards)
            .and_then(|i| self.cards.get(i))
        else {
            return;
        };
        let name = if card.name.is_empty() {
            LabelText::eden(EdenText::PlaybookEditorUnnamed)
        } else {
            LabelText::Authored(RichText::from_text(&card.name))
        };
        let lines: Vec<LabelText> = std::iter::once(name)
            .chain(
                card.lines
                    .iter()
                    .map(|l| LabelText::Authored(RichText::from_text(l))),
            )
            .collect();
        draw_label_tip_in(out, res, view.scale, owner, &placement, screen, &lines);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if let FrameEvent::Drag(abs) = ev {
            let e = self.state.moved(Self::local(view, abs));
            self.push(e);
        }
        None
    }

    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let bit = 1u32 << ev.button.index();
        let b = map_button(ev.button);
        let e = if ev.pressed {
            self.held |= bit;
            self.state.down(b, ev.pos, &self.cards, self.selected)
        } else {
            self.held &= !bit;
            self.state.up(b, ev.pos, &self.cards)
        };
        self.push(e);
        None
    }

    fn held_move(
        &mut self,
        view: &FrameView<'_>,
        _: MouseButton,
        pos: [Unit; 2],
        _: bool,
    ) -> Option<Notify> {
        let e = self.state.moved(Self::local(view, pos));
        self.push(e);
        None
    }

    fn wheel(&mut self, _view: &FrameView<'_>, delta: f32) -> bool {
        self.state.wheel(delta);
        true
    }

    fn key(&mut self, _view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        let Some(key) = map_key(ev.key).filter(|_| ev.pressed) else {
            return KeyOutcome::Ignored;
        };
        let (taken, e) = self.state.key(key, self.selected);
        self.push(e);
        if taken {
            KeyOutcome::Consumed(None)
        } else {
            KeyOutcome::Ignored
        }
    }

    /// The pane's size each tick (`DrawMap`'s resize and first fit), and
    /// the pointer between presses.
    fn advance(&mut self, view: &FrameView<'_>, _dt: f32) -> Option<Notify> {
        self.resize([view.rect.w, view.rect.h]);
        if self.held == 0 {
            match view.pointer {
                Some(p) if view.hovered => {
                    let _ = self.state.moved(Self::local(view, p));
                }
                _ => self.state.pointer = None,
            }
        }
        None
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}
