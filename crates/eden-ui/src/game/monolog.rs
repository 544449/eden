//! The client's speech bubbles over agents
//! (the monolog): one per
//! agent, the text in white at most [`TEXT_MAX_W`] wide inside the bubble art
//! ([`BUBBLE_ART`], a 6 × 4 textured mesh whose middle bottom band is the
//! tail, placed under the agent), shown for the text's reading time
//! ([`reading_time`]) and faded out over [`FADE_S`].
//!
//! Assumed: the bubble sits above the agent's name tag (the host hands each bubble its
//! anchor, the tag's top centre); the texture's `u` runs down the bubble and `v` across
//! it; the insets `{4, 10, 4, 4}` are left, bottom (the tail), right, top.

use std::collections::BTreeMap;

use egui::epaint::{Mesh, Pos2, TextureId, Vertex};

use eden_client::chat::WireSink;
use eden_client::ui_strings::{StringKey, WireHandle, WireText};

use super::inspect::TextSource;
use super::measure::{Measure, label_size};
use super::screens::loading::faded;
use super::strings::TextSlot;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::tree::{Tree, control::Control, control::FrameView, spec::FrameSpec};
use super::{Blend, DrawList, FrameId, Rect, Resources, Unit};

/// The bubble's art (path words `0x3799, 0x102`, the
/// client's file-reference encoding).
pub const BUBBLE_ART: u32 = 144_538;
/// The text's width bound.
pub const TEXT_MAX_W: Unit = 256.0;
/// The native size's padding each way.
pub const TEXT_PAD: Unit = 2.0;
/// The insets: left, bottom (the tail), right, top.
pub const INSETS: [Unit; 4] = [4.0, 10.0, 4.0, 4.0];
/// The fade out after the reading time.
pub const FADE_S: f64 = 1.0;
/// The mesh's corner band and the tail's width.
const CORNER: Unit = 4.0;
/// The tail's width.
const TAIL_W: Unit = 8.0;
/// The tail band's height (the bottom inset).
const TAIL_H: Unit = 10.0;
/// The text style (text control default).
const STYLE: u32 = text::DEFAULT_STYLE;
/// The frame id base (`agent + 0x2000000`).
pub const CHILD_ID_BASE: u32 = 0x200_0000;

/// The reading display time of a text: `1 + 0.075 × length` seconds.
#[must_use]
pub fn reading_time(units: usize) -> f64 {
    #[allow(clippy::cast_precision_loss, reason = "a text length")]
    let n = units as f64;
    n.mul_add(0.075, 1.0)
}

/// The opacity at `t` seconds after the text landed, for a reading time
/// `life`: 1, then down to 0 over [`FADE_S`]; `None` once gone.
#[must_use]
pub fn opacity(t: f64, life: f64) -> Option<f32> {
    if t < life {
        return Some(1.0);
    }
    let f = (t - life) / FADE_S;
    #[allow(clippy::cast_possible_truncation, reason = "a fraction")]
    (f < 1.0).then_some((1.0 - f) as f32)
}

/// The tail's left edge from the bubble's left: under `anchor_x` (bubble
/// local), clamped to the bubble's width.
#[must_use]
pub fn tail_offset(anchor_x: Unit, width: Unit) -> Unit {
    let max = (width - CORNER - TAIL_W).max(CORNER);
    (anchor_x - TAIL_W * 0.5).clamp(CORNER, max)
}

/// The bubble's mesh positions (frame units, y down) and texture
/// coordinates for `rect` with the tail at `tail` from its left: six
/// columns across (`v`), four rows down (`u`).
#[must_use]
pub fn mesh_points(rect: Rect, tail: Unit) -> Vec<([Unit; 2], [f32; 2])> {
    let xs = [
        (rect.x, 0.0),
        (rect.x + CORNER, 1.0 / 16.0),
        (rect.x + tail, 7.0 / 16.0),
        (rect.x + tail + TAIL_W, 9.0 / 16.0),
        (rect.x + rect.w - CORNER, 15.0 / 16.0),
        (rect.x + rect.w, 1.0),
    ];
    let bottom = rect.y + rect.h;
    let ys = [
        (rect.y, 0.0),
        (rect.y + CORNER, 1.0 / 16.0),
        (bottom - TAIL_H, 27.0 / 32.0),
        (bottom, 1.0),
    ];
    let mut out = Vec::with_capacity(xs.len().saturating_mul(ys.len()));
    for &(y, u) in &ys {
        for &(x, v) in &xs {
            out.push(([x, y], [u, v]));
        }
    }
    out
}

/// One bubble.
#[derive(Debug)]
pub struct Bubble {
    handle: WireHandle,
    label: LabelText,
    /// The text's native size, once measured.
    text: Option<[Unit; 2]>,
    /// When the text landed (the reading time starts), and the time.
    landed: Option<(f64, f64)>,
    /// A life fixed at creation, seconds, in place of the reading time.
    fixed: Option<f64>,
    /// The first frame it was placed at (a fixed life counts from it).
    born: Option<f64>,
    opacity: f32,
    /// The tail's offset from the left.
    tail: Unit,
}

impl Control for Bubble {
    fn kind(&self) -> &'static str {
        "agent_monolog"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        let Some((tex, _)) = res.image(BUBBLE_ART) else {
            return;
        };
        let rect = view.rect;
        let points = mesh_points(rect, self.tail);
        let opacity = self.opacity;
        let slots = now.slots();
        faded(opacity, out, |out| {
            let colour = super::skin::colour32([255; 4]);
            let vertices = points
                .iter()
                .map(|&([x, y], [u, v])| {
                    let d = view.scale.to_device(Rect::new(x, y, 0.0, 0.0));
                    Vertex {
                        pos: Pos2::new(d.x, d.y),
                        uv: Pos2::new(v, u),
                        color: colour,
                    }
                })
                .collect();
            let mut indices = Vec::with_capacity(90);
            for row in 0..3u32 {
                for col in 0..5u32 {
                    let a = row.saturating_mul(6).saturating_add(col);
                    indices.extend([0, 1, 6, 1, 7, 6].map(|d| a.saturating_add(d)));
                }
            }
            out.push_mesh(
                Mesh {
                    indices,
                    vertices,
                    texture_id: TextureId::User(tex.0),
                },
                Blend::Alpha,
            );
            let [l, b, r, t] = INSETS;
            let req = TextRequest {
                text: now.rich(),
                rect: Rect::new(
                    rect.x + l + TEXT_PAD * 0.5,
                    rect.y + t + TEXT_PAD * 0.5,
                    (rect.w - l - r - TEXT_PAD).max(0.0),
                    (rect.h - t - b - TEXT_PAD).max(0.0),
                ),
                style: STYLE,
                extra_effects: 0,
                colour: Some([255; 4]),
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::frame_layer_text(out, res, &req, view);
        });
    }
}

/// The bubbles, by agent.
#[derive(Debug, Default)]
pub struct Monologs {
    bubbles: BTreeMap<u32, FrameId>,
}

impl Monologs {
    /// Agent `agent`'s bubble frame.
    #[must_use]
    pub fn frame(&self, agent: u32) -> Option<FrameId> {
        self.bubbles.get(&agent).copied()
    }

    /// `agent`'s new bubble with `text` (an existing one goes first).
    pub fn show(&mut self, tree: &mut Tree, sink: &mut dyn WireSink, agent: u32, text: WireText) {
        self.show_for(tree, sink, agent, text, None);
    }

    /// [`Self::show`] with a life fixed at creation (`life` seconds, then the
    /// fade), as a player's chat line's bubble (3 s); `None`: the reading time once
    /// the text lands.
    pub fn show_for(
        &mut self,
        tree: &mut Tree,
        sink: &mut dyn WireSink,
        agent: u32,
        text: WireText,
        life: Option<f64>,
    ) {
        self.hide(tree, sink, agent);
        let handle = sink.submit(text);
        let bubble = Bubble {
            handle,
            label: LabelText::Client(TextSlot::new(StringKey::Wire(handle))),
            text: None,
            landed: None,
            fixed: life,
            born: None,
            opacity: 1.0,
            tail: CORNER,
        };
        let frame = tree.add(
            tree.root(),
            FrameSpec::new(Rect::default(), Box::new(bubble)),
        );
        tree.set_identity(frame, Some(CHILD_ID_BASE.wrapping_add(agent)), None);
        tree.set_mouse_enabled(frame, false);
        tree.set_visible(frame, false);
        self.bubbles.insert(agent, frame);
    }

    /// Removes `agent`'s bubble.
    pub fn hide(&mut self, tree: &mut Tree, sink: &mut dyn WireSink, agent: u32) {
        if let Some(frame) = self.bubbles.remove(&agent) {
            if let Some(b) = tree.control_mut::<Bubble>(frame) {
                sink.release(b.handle);
            }
            tree.remove(frame);
        }
    }

    /// Removes every bubble.
    pub fn close(&mut self, tree: &mut Tree, sink: &mut dyn WireSink) {
        let agents: Vec<u32> = self.bubbles.keys().copied().collect();
        for agent in agents {
            self.hide(tree, sink, agent);
        }
    }

    /// One frame at `now` seconds: each bubble measured once its text
    /// lands (its reading time starts then), placed with its bottom centre
    /// on its agent's `anchors` point (frame units, y down; none: hidden),
    /// faded; the agents whose bubble faded out are returned (the host
    /// [`Self::hide`]s them with its sink).
    #[must_use]
    pub fn place(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        anchors: &BTreeMap<u32, [Unit; 2]>,
        now: f64,
    ) -> Vec<u32> {
        let Some(root) = tree.rect(tree.root()) else {
            return Vec::new();
        };
        let scale = *tree.scale();
        let mut gone = Vec::new();
        for (&agent, &frame) in &self.bubbles {
            let Some(b) = tree.control_mut::<Bubble>(frame) else {
                continue;
            };
            let born = *b.born.get_or_insert(now);
            if b.text.is_none() {
                b.text = label_size(
                    res,
                    &scale,
                    &b.label,
                    &[],
                    Measure::wrapped(STYLE, TEXT_MAX_W),
                );
                if b.text.is_some() {
                    let units = b.label.resolve(res).map_or(0, |(t, _)| {
                        let slots = t.slots();
                        t.rich()
                            .runs
                            .iter()
                            .map(|run| match &run.content {
                                eden_client::ui_art::RunContent::Text(chars) => chars.len(),
                                eden_client::ui_art::RunContent::Slot(n) => slots
                                    .get(usize::from(*n))
                                    .map_or(0, |v| v.literal().chars().count()),
                            })
                            .sum()
                    });
                    b.landed = Some(match b.fixed {
                        Some(life) => (born, life),
                        None => (now, reading_time(units)),
                    });
                }
            }
            let (Some([tw, th]), Some((at, life))) = (b.text, b.landed) else {
                tree.set_visible(frame, false);
                continue;
            };
            let Some(opacity) = opacity(now - at, life) else {
                gone.push(agent);
                continue;
            };
            b.opacity = opacity;
            let Some(&[ax, ay]) = anchors.get(&agent) else {
                tree.set_visible(frame, false);
                continue;
            };
            let [left, bottom, right, top] = INSETS;
            let w = tw.min(TEXT_MAX_W) + TEXT_PAD + left + right;
            let h = th + TEXT_PAD + top + bottom;
            let at_x = (ax - w * 0.5).clamp(0.0, (root.w - w).max(0.0));
            b.tail = tail_offset(ax - at_x, w);
            tree.set_rect(frame, Rect::new(at_x, ay - h, w, h));
            tree.set_visible(frame, true);
        }
        gone
    }

    /// The agents with a bubble.
    pub fn agents(&self) -> impl Iterator<Item = u32> + '_ {
        self.bubbles.keys().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{CORNER, mesh_points, opacity, reading_time, tail_offset};
    use crate::game::Rect;

    /// The reading display time and the fade: 1 s + 0.075 s per unit, then
    /// 1 s down to nothing.
    #[test]
    fn a_bubble_reads_then_fades() {
        assert!((reading_time(20) - 2.5).abs() < 1e-9);
        assert_eq!(opacity(2.0, 2.5), Some(1.0));
        assert_eq!(opacity(3.0, 2.5), Some(0.5));
        assert_eq!(opacity(3.6, 2.5), None);
    }

    /// The mesh: 24 points, the tail band under the anchor and clamped to
    /// the corners; the bottom band 10 high. Fails when the tail is not
    /// clamped.
    #[test]
    fn the_mesh_puts_the_tail_under_the_anchor() {
        assert!((tail_offset(50.0, 100.0) - 46.0).abs() < 1e-6);
        assert!((tail_offset(0.0, 100.0) - CORNER).abs() < 1e-6);
        assert!((tail_offset(200.0, 100.0) - 88.0).abs() < 1e-6);
        let p = mesh_points(Rect::new(10.0, 20.0, 100.0, 40.0), 46.0);
        assert_eq!(p.len(), 24);
        assert_eq!(p[2].0, [56.0, 20.0]);
        assert_eq!(p[3].0, [64.0, 20.0]);
        assert_eq!(p[12].0[1], 50.0, "the tail band's top");
        assert_eq!(p[23], ([110.0, 60.0], [1.0, 1.0]));
    }
}
