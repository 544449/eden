//! GWToolbox's Health and Distance widgets on the HUD
//! (`Widgets/HealthWidget.cpp`, `Widgets/DistanceWidget.cpp`): a header and
//! value lines, white with a black drop shadow, over no background, through
//! clicks. `eden_client::qol::widgets` writes the lines; this module only
//! draws them.
//!
//! **OURS**: Eden draws one line per frame, stacked in a body that starts
//! at a top-left rect ([`HEALTH_RECT`], [`DISTANCE_RECT`], below the
//! experience bar). Each line at GWToolbox's text size for
//! it ([`LineWidget::set_sizes`], `super::text_size`; a widget given none
//! draws in the frame's default style). The body is placed by the user as
//! GWToolbox's widgets are ([`LineWidget::layout`], `super::widget_place`).
//!
//! Source: behaviour transcribed from GWToolbox++ `HealthWidget.cpp` /
//! `DistanceWidget.cpp` (`origin/dev` `090f4ef59`).

use eden_client::qol::widget_layout::WidgetPlace;
use eden_client::ui_art::{RichText, RunContent};
use eden_client::ui_strings::StringKey;

use super::strings::{StringState, slot_values};
use super::text::{LayoutFlags, TextRequest, effect};
use super::text_size::{self, SizedLine};
use super::widget_place;
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree,
    Unit,
};

/// One line's height, frame units (**OURS**).
pub const LINE_H: Unit = 18.0;
/// The widgets' width (GWToolbox's first-use size, 150).
pub const WIDTH: Unit = 150.0;
/// The Health widget's first line (**OURS**: under `XP_RECT`, 16,104 200x13).
pub const HEALTH_RECT: Rect = Rect::new(16.0, 124.0, WIDTH, LINE_H);
/// The Distance widget's first line (**OURS**: under the Health widget's
/// three lines).
pub const DISTANCE_RECT: Rect = Rect::new(16.0, 184.0, WIDTH, LINE_H);
/// The Clock widget's line (**OURS**: under the Distance widget's three).
pub const CLOCK_RECT: Rect = Rect::new(16.0, 244.0, WIDTH, LINE_H);
/// The Exploitable Corpses widget's line (**OURS**: under the Clock widget;
/// GWToolbox's first-use size is 250 × 90).
pub const CORPSES_RECT: Rect = Rect::new(16.0, 270.0, WIDTH, LINE_H);
/// GWToolbox's text colour (`ImGuiCol_Text`, white).
pub const TEXT_COLOUR: [u8; 4] = [0xff; 4];

/// The Server Info widget's line (**OURS**: under the
/// Exploitable Corpses widget; GWToolbox's first-use size is 200 × 90).
pub const SERVER_INFO_RECT: Rect = Rect::new(16.0, 296.0, 200.0, LINE_H);

/// One line.
#[derive(Debug, Default)]
pub struct WidgetLine {
    text: Option<RichText>,
    /// A client string drawn once it lands, in place of
    /// `text`.
    key: Option<StringKey>,
    /// Bumps with every text change: the band cache's key.
    generation: u32,
    /// The line's GWToolbox text size.
    size: SizedLine,
    /// The line's colour; `None`: [`TEXT_COLOUR`].
    colour: Option<[u8; 4]>,
}

impl Control for WidgetLine {
    fn kind(&self) -> &'static str {
        "qol_line"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(key) = self.key {
            let StringState::Ready(landed) = res.strings().get(key) else {
                return;
            };
            let version = res.strings().version(key);
            let slots = slot_values(&landed);
            let req = TextRequest {
                text: landed.rich(),
                rect: view.rect,
                style: u32::MAX,
                extra_effects: effect::SHADOW,
                colour: Some(self.colour.unwrap_or(TEXT_COLOUR)),
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation: self.generation.wrapping_add(version),
            };
            self.size.draw(out, res, &req, view);
            return;
        }
        let Some(rich) = &self.text else {
            return;
        };
        let req = TextRequest {
            text: rich,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(self.colour.unwrap_or(TEXT_COLOUR)),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: self.generation,
        };
        self.size.draw(out, res, &req, view);
    }

    /// A release over a line made clickable
    /// ([`LineWidget::set_clickable`]) activates it.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

/// The widget's body, the frame the user moves and sizes
/// (`super::widget_place`); it draws nothing, its lines are its children.
#[derive(Debug, Default)]
struct LineBox;

impl Control for LineBox {
    fn kind(&self) -> &'static str {
        "qol_widget"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// An open widget: its body and its line frames, top first.
#[derive(Debug)]
pub struct LineWidget {
    /// The line frames.
    pub lines: Vec<FrameId>,
    /// The body (named `name`), once a line was shown.
    body: Option<FrameId>,
    /// The first line's rect: the body's first-use place.
    origin: Rect,
    /// The body's frame name (`Tree::set_identity`), its layout key.
    name: &'static str,
    /// The saved place, the lock and the user's moves ([`Self::layout`];
    /// the widgets' one
    /// [`widget_place::Placement`], with its default place's rule).
    placement: widget_place::Placement,
    /// Each line's GWToolbox text size, top first (a line
    /// past the end draws in the frame's style, [`LINE_H`] tall).
    sizes: Vec<u32>,
}

impl LineWidget {
    /// Opens an empty widget at `origin` (its first line), named `name`.
    pub const fn new(origin: Rect, name: &'static str) -> Self {
        Self {
            lines: Vec::new(),
            body: None,
            origin,
            name,
            placement: widget_place::Placement::new(),
            sizes: Vec::new(),
        }
    }

    /// Each line's text size, px, top first, read every frame: a change restacks the lines at once.
    pub fn set_sizes(&mut self, tree: &mut Tree, sizes: &[u32]) {
        if self.sizes == sizes {
            return;
        }
        sizes.clone_into(&mut self.sizes);
        self.apply_sizes(tree);
        self.fit(tree);
        self.relayout(tree);
    }

    /// Line `i`'s colour (`None`: [`TEXT_COLOUR`]), read
    /// every frame (the Distance widget's range colour on the percent line).
    pub fn set_colour(&self, tree: &mut Tree, i: usize, colour: Option<[u8; 4]>) {
        if let Some(&frame) = self.lines.get(i)
            && let Some(c) = tree.control_mut::<WidgetLine>(frame)
            && c.colour != colour
        {
            c.colour = colour;
            c.generation = c.generation.wrapping_add(1);
        }
    }

    /// The colour line `i` draws in (a probe for tests).
    pub fn colour(&self, tree: &mut Tree, i: usize) -> Option<[u8; 4]> {
        let c = tree.control_mut::<WidgetLine>(*self.lines.get(i)?)?;
        Some(c.colour.unwrap_or(TEXT_COLOUR))
    }

    /// Each line's size as its control draws it.
    fn apply_sizes(&self, tree: &mut Tree) {
        for (i, &frame) in self.lines.iter().enumerate() {
            let px = self.sizes.get(i).copied();
            if let Some(c) = tree.control_mut::<WidgetLine>(frame)
                && c.size.set(px)
            {
                c.generation = c.generation.wrapping_add(1);
            }
        }
    }

    /// Each line's top and height.
    fn stacked(&self, tree: &Tree) -> Vec<(Unit, Unit)> {
        let sizes: Vec<Option<u32>> = (0..self.lines.len())
            .map(|i| self.sizes.get(i).copied())
            .collect();
        text_size::stack(&sizes, LINE_H, tree.scale())
    }

    /// The body grows to hold its lines (never shrinks: a size the user
    /// gave stays); not a user change, so not handed back.
    fn fit(&mut self, tree: &mut Tree) {
        let need: Unit = self.stacked(tree).iter().map(|&(_, h)| h).sum();
        if let Some(b) = self.body
            && let Some(r) = tree.rect(b)
            && need > r.h
        {
            tree.set_rect(b, Rect::new(r.x, r.y, r.w, need));
            self.placement.host_moved(tree, b);
        }
    }

    /// The body, added locked at `origin` (as tall as one line) on first use.
    fn body(&mut self, tree: &mut Tree) -> FrameId {
        if let Some(b) = self.body {
            return b;
        }
        let root = tree.root();
        let b = tree.add(root, FrameSpec::new(self.origin, Box::new(LineBox)));
        tree.set_identity(b, None, Some(self.name));
        widget_place::set_unlocked(tree, b, false);
        self.body = Some(b);
        b
    }

    /// The body moves to `saved` the first time (GWToolbox's
    /// layout file), takes `unlocked` (`widget_place::set_unlocked`), and a
    /// place the user finished moving or sizing to is handed back once for
    /// the host to save. Nothing before the first line is shown.
    pub fn layout(
        &mut self,
        tree: &mut Tree,
        saved: Option<WidgetPlace>,
        unlocked: impl Into<widget_place::Unlock>,
    ) -> Option<WidgetPlace> {
        let body = self.body?;
        let size = |tree: &Tree| tree.rect(body).map(|r| [r.w, r.h]);
        let before = size(tree);
        let now = self.placement.apply(tree, body, saved, unlocked);
        if size(tree) != before {
            self.relayout(tree);
        }
        now
    }

    /// The body back at its default place ([`widget_place::Placement::reset`]).
    pub fn reset_place(&mut self, tree: &mut Tree) {
        if let Some(body) = self.body {
            self.placement.reset(tree, body);
            self.relayout(tree);
        }
    }

    /// The body's frame (a probe for tests).
    #[must_use]
    pub const fn body_frame(&self) -> Option<FrameId> {
        self.body
    }

    /// The body's frame name, its layout key.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The lines stacked from the body's top at its width.
    fn relayout(&self, tree: &mut Tree) {
        let w = self
            .body
            .and_then(|b| tree.rect(b))
            .map_or(self.origin.w, |r| r.w);
        let stacked = self.stacked(tree);
        for (&frame, (y, h)) in self.lines.iter().zip(stacked) {
            tree.set_rect(frame, Rect::new(0.0, y, w, h));
        }
    }

    /// Shows `lines`, top first: frames are added or removed to match.
    pub fn set(&mut self, tree: &mut Tree, lines: &[String]) {
        while self.lines.len() > lines.len() {
            if let Some(frame) = self.lines.pop() {
                tree.remove(frame);
            }
        }
        let grew = self.lines.len() < lines.len();
        while self.lines.len() < lines.len() {
            let body = self.body(tree);
            let frame = tree.add(
                body,
                FrameSpec::new(Rect::default(), Box::new(WidgetLine::default())),
            );
            tree.set_mouse_enabled(frame, false);
            self.lines.push(frame);
        }
        if grew {
            self.apply_sizes(tree);
            self.fit(tree);
            self.relayout(tree);
        }
        for (&frame, line) in self.lines.iter().zip(lines) {
            if let Some(c) = tree.control_mut::<WidgetLine>(frame) {
                let rich = RichText::from_text(line);
                if c.text.as_ref() != Some(&rich) {
                    c.text = Some(rich);
                    c.generation = c.generation.wrapping_add(1);
                }
            }
        }
    }

    /// Shows `keys`, top first, as client strings (each
    /// drawn once it lands).
    pub fn set_keys(&mut self, tree: &mut Tree, keys: &[StringKey]) {
        self.set_texts_then_keys(tree, &[], keys);
    }

    /// Shows `texts` lines, then `keys` lines (the Server
    /// Info widget's address over its region).
    pub fn set_texts_then_keys(&mut self, tree: &mut Tree, texts: &[String], keys: &[StringKey]) {
        let mut lines = texts.to_vec();
        lines.resize(texts.len().saturating_add(keys.len()), String::new());
        self.set(tree, &lines);
        for (i, &frame) in self.lines.iter().enumerate() {
            let key = i
                .checked_sub(texts.len())
                .and_then(|k| keys.get(k))
                .copied();
            if let Some(c) = tree.control_mut::<WidgetLine>(frame)
                && c.key != key
            {
                c.key = key;
                c.generation = c.generation.wrapping_add(1);
            }
        }
    }

    /// The key each line shows (a probe for tests).
    pub fn keys(&self, tree: &mut Tree) -> Vec<StringKey> {
        self.lines
            .iter()
            .filter_map(|&f| tree.control_mut::<WidgetLine>(f)?.key)
            .collect()
    }

    /// The text each line shows (a probe for tests and shots).
    pub fn texts(&self, tree: &mut Tree) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|&f| {
                let c = tree.control_mut::<WidgetLine>(f)?;
                let rich = c.text.as_ref()?;
                Some(
                    rich.runs
                        .iter()
                        .filter_map(|r| {
                            if let RunContent::Text(chars) = &r.content {
                                Some(chars.iter().collect::<String>())
                            } else {
                                None
                            }
                        })
                        .collect(),
                )
            })
            .collect()
    }

    /// The lines take clicks (GWToolbox's Health widget takes
    /// input only while Ctrl is held with its print switch on); otherwise
    /// clicks pass through. Lines added later start without.
    pub fn set_clickable(&self, tree: &mut Tree, on: bool) {
        for &frame in &self.lines {
            tree.set_mouse_enabled(frame, on);
        }
    }

    /// Whether `frame` is one of the lines.
    #[must_use]
    pub fn has(&self, frame: FrameId) -> bool {
        self.lines.contains(&frame)
    }

    /// Removes every line and the body.
    pub fn close(self, tree: &mut Tree) {
        for frame in self.lines {
            tree.remove(frame);
        }
        if let Some(b) = self.body {
            tree.remove(b);
        }
    }
}

/// The shown qol widgets' rects on the screen
/// (this module's bodies and the timer widgets' `widget_place::WidgetBox`
/// bodies, each with its lines), for a window's clear-of placement.
#[must_use]
pub fn shown_rects(tree: &mut Tree) -> Vec<Rect> {
    shown_bodies(tree).into_iter().map(|(_, r)| r).collect()
}

/// [`shown_rects`] with each widget's body frame.
#[must_use]
pub fn shown_bodies(tree: &mut Tree) -> Vec<(FrameId, Rect)> {
    let root = tree.root();
    let mut out = Vec::new();
    for c in tree.children(root).to_vec() {
        if !tree.shown(c) {
            continue;
        }
        let widget = tree.control_mut::<LineBox>(c).is_some()
            || tree.control_mut::<widget_place::WidgetBox>(c).is_some();
        let Some(body) = tree.rect(c).filter(|_| widget) else {
            continue;
        };
        let union = tree
            .children(c)
            .to_vec()
            .into_iter()
            .filter(|&l| tree.shown(l))
            .filter_map(|l| tree.rect(l))
            .map(|l| Rect {
                x: body.x + l.x,
                y: body.y + l.y,
                ..l
            })
            .fold(body, |a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Rect::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            });
        if union.w > 0.0 && union.h > 0.0 {
            out.push((c, union));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    /// Catches a shown qol widget missing from [`super::shown_rects`] or
    /// another frame counted.
    #[test]
    fn shown_widgets_are_listed() {
        let mut t = tree();
        let mut w = LineWidget::new(CORPSES_RECT, "QolCorpses");
        w.set(&mut t, &["3 exploitable corpses".to_owned()]);
        let root = t.root();
        // Another top-level frame (a line control, not a widget body).
        let _other = t.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 50.0, 50.0),
                Box::new(WidgetLine::default()),
            ),
        );
        let rects = super::shown_rects(&mut t);
        assert_eq!(rects.len(), 1, "{rects:?}");
        assert!(rects[0].x <= CORPSES_RECT.x && rects[0].y <= CORPSES_RECT.y);
    }

    use super::*;
    use crate::game::test_support::unit_tree as tree;

    fn drag(t: &mut Tree, from: [f32; 2], to: [f32; 2]) {
        crate::game::test_support::drag(t, from, to);
    }

    /// (GWToolbox's widgets, `ToolboxWidget.h` 7 and
    /// `ToolboxWidget::GetWinFlags` 16–17): a widget opens at its saved
    /// place; locked it takes no mouse (a press reaches what is under it)
    /// and a drag does not move it; unlocked ("Unlock Move All") its body
    /// moves it and the new place is handed back once to be saved.
    /// Fails when the widget is always movable (no lock).
    #[test]
    fn a_widget_opens_where_saved_and_moves_only_unlocked() {
        let mut t = tree();
        let mut w = LineWidget::new(HEALTH_RECT, "QolHealth");
        w.set(&mut t, &["Health".to_owned(), "100%".to_owned()]);
        assert_eq!(w.layout(&mut t, Some([300, 200, 150, 36]), false), None);
        let body = w.body_frame().unwrap();
        assert_eq!(t.rect(body), Some(Rect::new(300.0, 200.0, 150.0, 36.0)));
        let line = t.abs_rect(w.lines[1]).unwrap();
        assert_eq!((line.x, line.y), (300.0, 200.0 + LINE_H), "lines follow");
        drag(&mut t, [310.0, 210.0], [410.0, 260.0]);
        assert_eq!(w.layout(&mut t, None, false), None, "locked: not moved");
        assert!(!t.mouse_enabled(body), "locked: clicks pass through");
        assert_eq!(
            w.layout(&mut t, None, true),
            None,
            "unlocking moves nothing"
        );
        drag(&mut t, [310.0, 210.0], [410.0, 260.0]);
        assert_eq!(w.layout(&mut t, None, true), Some([400, 250, 150, 36]));
        assert_eq!(w.layout(&mut t, None, true), None, "handed back once");
        let line = t.abs_rect(w.lines[0]).unwrap();
        assert_eq!((line.x, line.y), (400.0, 250.0));
    }
}
