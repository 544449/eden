//! GWToolbox's Timer and Latency widgets on the HUD
//! (`Widgets/TimerWidget.cpp`, `Widgets/LatencyWidget.cpp`): lines of text
//! with a drop shadow over no background, through clicks, each in its own
//! colour (the extra timers' green / red, the ping's threshold colour).
//! `eden_client::timers` writes the lines; this module only draws them.
//! The Gold widget's rows (`GoldWidget.cpp` `DrawCurrencyRow`) are lines
//! whose platinum and gold follow the text, each after its currency sprite
//! ([`TimerWidget::set_amounts`]).
//!
//! **OURS**: Eden draws one line per row, stacked in a body that starts at a
//! rect ([`TIMER_RECT`], [`LATENCY_RECT`], under the quality-of-life widgets).
//! Each line at GWToolbox's text size for it
//! ([`TimerWidget::set_sizes`], `super::text_size`; the Vanquish and
//! Objective widgets, given none, draw in the frame's default style).
//! The body is placed by the user as GWToolbox's `ImGui`
//! windows are (`super::widget_place`, the host's layout store).
//!
//! Source: behaviour transcribed from GWToolbox++ `TimerWidget.cpp` /
//! `LatencyWidget.cpp` / `GoldWidget.cpp` (`origin/dev` `090f4ef59`).

use eden_client::qol::gold_fps;
use eden_client::ui_art::{RichText, RunContent};

use super::skin;
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::text_size::{self, SizedLine};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit,
};

/// One line's height, frame units (**OURS**, the quality-of-life widgets' `LINE_H`).
pub const LINE_H: Unit = 18.0;
/// The widgets' width (GWToolbox's first-use width, 250).
pub const WIDTH: Unit = 250.0;
/// The Timer widget's first line (**OURS**: under the Clock line,
/// 16,244).
pub const TIMER_RECT: Rect = Rect::new(16.0, 268.0, WIDTH, LINE_H);
/// The gap between the Timer's column and the Latency's (**OURS**).
pub const COLUMN_GAP: Unit = 8.0;
/// The Latency widget's first line (**OURS**; GWToolbox sets no first-use
/// place, only its size). Beside the Timer, not
/// under it: the Timer's lines are drawn at GWToolbox's text sizes, taller
/// than [`LINE_H`], so a place under six of them ran into them at every
/// interface size. A place the user moved it to is kept (the widget layout
/// store).
pub const LATENCY_RECT: Rect = Rect::new(16.0 + WIDTH + COLUMN_GAP, 268.0, WIDTH, LINE_H);

/// One coloured line.
#[derive(Debug, Default)]
pub struct TimerLine {
    text: Option<(RichText, [u8; 4])>,
    /// Bumps with every change: the band cache's key.
    generation: u32,
    /// The line's GWToolbox text size.
    size: SizedLine,
    /// A Gold widget row's platinum and gold, drawn after the text with
    /// their sprites ([`TimerWidget::set_amounts`]).
    amounts: Option<[RichText; 2]>,
}

/// `DrawCurrencyRow`'s gaps, px (`ImGui::SameLine`'s spacing): after the
/// label, after a sprite, between the two amounts.
const AFTER_LABEL_PX: f32 = 8.0;
const AFTER_SPRITE_PX: f32 = 4.0;
const BETWEEN_AMOUNTS_PX: f32 = 12.0;

impl TimerLine {
    /// `DrawCurrencyRow`: the label, then each amount after its half of
    /// the currency sprites (`ImGui::Image`, a square as tall as the text
    /// line, untinted), left to right at the line's size; an amount
    /// without the sprites loaded stands alone, as GWToolbox's.
    fn draw_amounts(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        req: &TextRequest<'_>,
        amounts: &[RichText; 2],
    ) {
        if self.size.px() == Some(eden_client::qol::text_size::NOT_DRAWN) {
            return;
        }
        let scale = self
            .size
            .grown_scale(res, req, view.scale)
            .unwrap_or(*view.scale);
        let per_px = 1.0 / text_size::gwtb_unit(view.scale);
        // `GetTextLineHeight`: the size (the line less its item spacing).
        #[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
        let icon = self.size.px().map_or(view.rect.h, |px| px as f32 * per_px);
        let r = view.rect;
        let sprites = res.image(gold_fps::CURRENCY_SPRITES);
        out.with_clip(text::client_clip(view), |out| {
            let mut put = |out: &mut DrawList, text: &RichText, x: Unit| {
                let req = TextRequest {
                    text,
                    rect: Rect::new(x, r.y, (r.right() - x).max(0.0), r.h),
                    ..*req
                };
                let _ = text::text(out, res, &req, &scale);
                text::measure(res, &req, &scale)[0]
            };
            let mut x = r.x + put(out, req.text, r.x) + AFTER_LABEL_PX * per_px;
            for (half, amount) in (0_u32..).zip(amounts) {
                if let Some((tex, size)) = sprites {
                    let w = size[0].div_euclid(2);
                    let uv = skin::image_uv([w.saturating_mul(half), 0], [w, size[1]], size);
                    let at = Rect::new(x, r.y + (r.h - icon) * 0.5, icon, icon);
                    out.push_quad(view.scale.to_device(at), uv, tex, [255; 4], Blend::Alpha);
                    x += icon + AFTER_SPRITE_PX * per_px;
                }
                x += put(out, amount, x) + BETWEEN_AMOUNTS_PX * per_px;
            }
        });
    }
}

impl Control for TimerLine {
    fn kind(&self) -> &'static str {
        "timer_line"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((rich, colour)) = &self.text else {
            return;
        };
        let req = TextRequest {
            text: rich,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(*colour),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: self.generation,
        };
        match &self.amounts {
            Some(amounts) => self.draw_amounts(view, out, res, &req, amounts),
            None => self.size.draw(out, res, &req, view),
        }
    }

    /// A release over a line made clickable
    /// ([`TimerWidget::set_clickable`]) activates it.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

/// An open widget: its body and its line frames, top first.
#[derive(Debug)]
pub struct TimerWidget {
    lines: Vec<FrameId>,
    /// The body the lines sit in, named `name`: the frame
    /// the user places (`super::widget_place`), once a line was shown.
    body: Option<FrameId>,
    origin: Rect,
    name: &'static str,
    /// Each line's GWToolbox text size, top first (a line
    /// past the end draws in the frame's style, [`LINE_H`] tall).
    sizes: Vec<u32>,
}

impl TimerWidget {
    /// Opens an empty widget at `origin` (its first line), named `name`.
    pub const fn new(origin: Rect, name: &'static str) -> Self {
        Self {
            lines: Vec::new(),
            body: None,
            origin,
            name,
            sizes: Vec::new(),
        }
    }

    /// Each line's text size, px, top first, read every frame: a change restacks the lines at once.
    pub fn set_sizes(&mut self, tree: &mut Tree, sizes: &[u32]) {
        if self.sizes == sizes {
            return;
        }
        sizes.clone_into(&mut self.sizes);
        self.restack(tree);
    }

    /// Each line at its size, stacked from the body's top; the body grows
    /// to hold them (never shrinks: a size the user gave stays).
    fn restack(&self, tree: &mut Tree) {
        let sizes = self.line_sizes();
        let stacked = text_size::stack(&sizes, LINE_H, tree.scale());
        let w = self
            .body
            .and_then(|b| tree.rect(b))
            .map_or(self.origin.w, |r| r.w);
        for ((&frame, (y, h)), px) in self.lines.iter().zip(&stacked).zip(&sizes) {
            tree.set_rect(frame, Rect::new(0.0, *y, w, *h));
            if let Some(c) = tree.control_mut::<TimerLine>(frame)
                && c.size.set(*px)
            {
                c.generation = c.generation.wrapping_add(1);
            }
        }
        let need: Unit = stacked.iter().map(|&(_, h)| h).sum();
        if let Some(b) = self.body
            && let Some(r) = tree.rect(b)
            && need > r.h
        {
            tree.set_rect(b, Rect::new(r.x, r.y, r.w, need));
        }
    }

    /// Each shown line's text size, top first (`None`: the frame's style).
    fn line_sizes(&self) -> Vec<Option<u32>> {
        (0..self.lines.len())
            .map(|i| self.sizes.get(i).copied())
            .collect()
    }

    /// The height its lines take, frame units (the
    /// body never shrinks, so its rect can be taller).
    #[must_use]
    pub fn height(&self, tree: &Tree) -> Unit {
        text_size::stack(&self.line_sizes(), LINE_H, tree.scale())
            .iter()
            .map(|&(_, h)| h)
            .sum()
    }

    /// The default place of its first line.
    #[must_use]
    pub const fn origin(&self) -> Rect {
        self.origin
    }

    /// The body, added at `origin` (locked: no mouse) on first use.
    fn body(&mut self, tree: &mut Tree) -> FrameId {
        if let Some(b) = self.body {
            return b;
        }
        let root = tree.root();
        let b = tree.add(
            root,
            FrameSpec::new(self.origin, Box::new(super::widget_place::WidgetBox)),
        );
        tree.set_identity(b, None, Some(self.name));
        super::widget_place::set_unlocked(tree, b, false);
        self.body = Some(b);
        b
    }

    /// The body's frame, once a line was shown (a probe, and the frame the
    /// layout places).
    #[must_use]
    pub const fn body_frame(&self) -> Option<FrameId> {
        self.body
    }

    /// Shows `lines` (text, colour), top first: frames are added or removed
    /// to match.
    pub fn set(&mut self, tree: &mut Tree, lines: &[(String, [u8; 4])]) {
        while self.lines.len() > lines.len() {
            if let Some(frame) = self.lines.pop() {
                tree.remove(frame);
            }
        }
        let grew = self.lines.len() < lines.len();
        while self.lines.len() < lines.len() {
            let body = self.body(tree);
            let rect = Rect::new(0.0, 0.0, self.origin.w, LINE_H);
            let frame = tree.add(body, FrameSpec::new(rect, Box::new(TimerLine::default())));
            tree.set_mouse_enabled(frame, false);
            self.lines.push(frame);
        }
        if grew {
            self.restack(tree);
        }
        for (&frame, (line, colour)) in self.lines.iter().zip(lines) {
            if let Some(c) = tree.control_mut::<TimerLine>(frame) {
                let next = (RichText::from_text(line), *colour);
                if c.text.as_ref() != Some(&next) {
                    c.text = Some(next);
                    c.generation = c.generation.wrapping_add(1);
                }
            }
        }
    }

    /// The Gold widget's rows: line `i` draws `amounts[i]` (platinum, gold)
    /// after its text, each after its currency sprite; a line past the end
    /// is plain text again. Call after [`Self::set`].
    pub fn set_amounts(&mut self, tree: &mut Tree, amounts: &[[u32; 2]]) {
        for (i, &frame) in self.lines.iter().enumerate() {
            let next = amounts
                .get(i)
                .map(|a| a.map(|n| RichText::from_text(&n.to_string())));
            if let Some(c) = tree.control_mut::<TimerLine>(frame)
                && c.amounts != next
            {
                c.amounts = next;
                c.generation = c.generation.wrapping_add(1);
            }
        }
    }

    /// Keeps its first `n` lines, the rest go.
    pub fn truncate(&mut self, tree: &mut Tree, n: usize) {
        for frame in self.lines.drain(n.min(self.lines.len())..) {
            tree.remove(frame);
        }
    }

    /// Each line's text and colour (a probe for tests and shots).
    pub fn lines(&self, tree: &mut Tree) -> Vec<(String, [u8; 4])> {
        self.lines
            .iter()
            .filter_map(|&f| {
                let c = tree.control_mut::<TimerLine>(f)?;
                let (rich, colour) = c.text.as_ref()?;
                let plain = |rich: &RichText| -> String {
                    rich.runs
                        .iter()
                        .filter_map(|r| match &r.content {
                            RunContent::Text(chars) => Some(chars.iter().collect::<String>()),
                            RunContent::Slot(_) => None,
                        })
                        .collect()
                };
                // A Gold row reads "label [ingot] plat [coins] gold".
                let mut text = plain(rich);
                for (sprite, amount) in ["[ingot]", "[coins]"]
                    .iter()
                    .zip(c.amounts.iter().flatten())
                {
                    text = format!("{text} {sprite} {}", plain(amount));
                }
                Some((text, *colour))
            })
            .collect()
    }

    /// The lines take clicks (GWToolbox's Vanquish widget
    /// takes input only while Ctrl is held, `GetWinFlags(0, !ctrl_pressed)`);
    /// otherwise clicks pass through.
    pub fn set_clickable(&self, tree: &mut Tree, on: bool) {
        for &frame in &self.lines {
            tree.set_mouse_enabled(frame, on);
        }
    }

    /// How many lines it shows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// No line shown.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Whether `frame` is one of the lines.
    #[must_use]
    pub fn has(&self, frame: FrameId) -> bool {
        self.lines.contains(&frame)
    }

    /// Removes every line, and the body with them.
    pub fn close(self, tree: &mut Tree) {
        for frame in self.lines {
            tree.remove(frame);
        }
        if let Some(b) = self.body {
            tree.remove(b);
        }
    }
}

#[cfg(test)]
mod gold_tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use std::sync::Arc;

    use eden_client::qol::gold_fps::CURRENCY_SPRITES;
    use eden_client::ui_art::{RichText, UiImage};

    use super::TimerLine;
    use crate::game::{Control, DeviceRect, DrawList, FrameId, FrameView, Rect};

    /// `DrawCurrencyRow`: the ingot (the sprites' left half) then the coins
    /// (the right half), squares as tall as the text, the ingot first, both
    /// right of the label. Catches the halves swapped, the words drawn instead,
    /// or a sprite over the label.
    #[test]
    fn a_gold_row_draws_the_ingot_then_the_coins() {
        let tree = crate::game::test_support::tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        res.insert_image(UiImage {
            file_id: CURRENCY_SPRITES,
            width: 64,
            height: 32,
            rgba: Arc::from(vec![255_u8; 64 * 32 * 4].as_slice()),
        });
        let line = TimerLine {
            text: Some((RichText::from_text("Carried:"), [255; 4])),
            amounts: Some(["12", "345"].map(RichText::from_text)),
            ..TimerLine::default()
        };
        let mut out = DrawList::new(DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 800.0,
        });
        let rect = Rect::new(10.0, 10.0, 250.0, 18.0);
        let view = FrameView::new(FrameId(1), rect, tree.scale());
        line.draw(&view, &mut out, &mut res);
        let (tex, _) = res.image(CURRENCY_SPRITES).expect("loaded");
        // Each quad's [left, width, height, least u, most u].
        let span = |v: &mut dyn Iterator<Item = f32>| {
            v.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        let quads: Vec<[f32; 5]> = out
            .draws()
            .iter()
            .filter(|d| d.mesh.texture_id == tex.texture_id())
            .flat_map(|d| d.mesh.vertices.chunks(4))
            .map(|q| {
                let (x0, x1) = span(&mut q.iter().map(|v| v.pos.x));
                let (y0, y1) = span(&mut q.iter().map(|v| v.pos.y));
                let (u0, u1) = span(&mut q.iter().map(|v| v.uv.x));
                [x0, x1 - x0, y1 - y0, u0, u1]
            })
            .collect();
        assert_eq!(quads.len(), 2, "{quads:?}");
        let (ingot, coins) = (quads[0], quads[1]);
        assert!(ingot[4] < 0.5 && coins[3] > 0.5, "the halves: {quads:?}");
        assert!((ingot[1] - ingot[2]).abs() < 0.5, "a square: {quads:?}");
        let start = tree.scale().to_device(rect).x;
        assert!(ingot[0] > start + 10.0, "after the label: {quads:?}");
        assert!(coins[0] > ingot[0] + ingot[1], "the ingot first: {quads:?}");
    }
}
