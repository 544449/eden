//! (after Legit Profiler): the in-game frame
//! profiler's graphs, the Performance window's first tab
//! (`super::performance_window`): two stacked
//! frame-time graphs, the CPU marks on top and the GPU passes below: one bar
//! per frame over the last [`FRAMES`] frames, one colour per scope, a legend
//! at the right with each scope's milliseconds, which the wheel or a finger
//! scrolls where it is longer than its graph, and a header line
//! with the fps and the CPU and GPU totals. The host feeds it Eden's
//! existing marks (`eden-cli`'s `perf_tap`); the page measures nothing
//! itself.
//!
//! **OURS** (an Eden tool; Legit Profiler is the look's reference only).

use std::cell::Cell;

use eden_client::ui_art::RichText;

use super::tree::input::{Swipe, Swipes};
use super::widgets::glide::RowScroll;
use super::{Control, DrawList, FrameView, Notify, Rect, Resources, Unit, skin, text};

/// The frames a graph holds.
pub const FRAMES: usize = 300;
/// The legend's width.
const LEGEND_W: Unit = 240.0;
/// The width of the legend's milliseconds.
const MS_W: Unit = 40.0;
/// A text line's height.
const LINE_H: Unit = 16.0;
/// The milliseconds a graph's full height stands for (30 fps).
const FULL_MS: f32 = 33.3;
/// Guide lines: 60 and 144 fps.
const GUIDES_MS: [f32; 2] = [16.7, 6.94];
/// The graphs' ground and guide colours.
const GROUND: [u8; 4] = [0x10, 0x10, 0x14, 0xe0];
const GUIDE: [u8; 4] = [0xff, 0xff, 0xff, 0x40];
const TEXT: [u8; 4] = [0xff; 4];
/// The first scopes' colours, by index ([`colour`]).
const PALETTE: [[u8; 4]; 12] = [
    [0xe6, 0x4b, 0x3c, 0xff],
    [0xf3, 0x9c, 0x12, 0xff],
    [0xf1, 0xc4, 0x0f, 0xff],
    [0x2e, 0xcc, 0x71, 0xff],
    [0x1a, 0xbc, 0x9c, 0xff],
    [0x34, 0x98, 0xdb, 0xff],
    [0x9b, 0x59, 0xb6, 0xff],
    [0xe8, 0x43, 0x93, 0xff],
    [0x95, 0xa5, 0xa6, 0xff],
    [0xd3, 0x54, 0x00, 0xff],
    [0x27, 0xae, 0x60, 0xff],
    [0x29, 0x80, 0xb9, 0xff],
];

/// The palette's shades: as it is, lighter, darker.
const SHADES: [fn(u8) -> u8; 3] = [|c| c, |c| (c >> 1) | 0x80, |c| c >> 1];

/// A scope's colour: the palette, then its lighter and its darker shades.
#[must_use]
pub fn colour(index: usize) -> [u8; 4] {
    SHADES
        .iter()
        .cycle()
        .flat_map(|shade| PALETTE.map(|[r, g, b, a]| [shade(r), shade(g), shade(b), a]))
        .nth(index)
        .unwrap_or_default()
}

/// One line of a graph's legend.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// The scope's place in each frame, which gives its colour.
    pub scope: usize,
    /// Its name.
    pub name: String,
    /// Its milliseconds.
    pub ms: f32,
}

/// One graph: its legend from the top, and the frames, oldest first, each
/// the milliseconds per scope.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    /// The legend.
    pub rows: Vec<Row>,
    /// The frames, oldest first: milliseconds per scope.
    pub frames: Vec<Vec<f32>>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfilerView {
    /// The header line (fps, CPU and GPU ms).
    pub header: String,
    /// The CPU marks.
    pub cpu: Graph,
    /// The GPU passes.
    pub gpu: Graph,
}

/// The header and the two graphs.
#[derive(Debug, Default)]
pub(crate) struct Graphs {
    view: ProfilerView,
    /// Bumped when a text changes (`TextRequest::generation`).
    generation: u32,
    /// The scrolling of the two legends.
    scrolls: [RowScroll; 2],
    /// The graph the finger went down on.
    touched: Cell<usize>,
}

/// The two graphs' areas in the page's `r`.
fn areas(r: Rect) -> [Rect; 2] {
    let top = r.y + LINE_H + 4.0;
    let h = ((r.h - LINE_H - 8.0) / 2.0).max(0.0);
    [top, top + h + 4.0].map(|y| Rect::new(r.x, y, r.w, h))
}

/// The graph at the height `y` of the page's `r`.
fn graph_at(r: Rect, y: Unit) -> usize {
    let [_, gpu] = areas(r);
    usize::from(y >= gpu.y)
}

/// The legend's lines under its title in an area `h` high.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "lines that fit"
)]
fn fit(h: Unit) -> usize {
    (h / LINE_H - 1.0).floor().max(0.0) as usize
}

impl Graphs {
    /// The two legends' greatest first lines: their last pages are full.
    fn lasts(&self, r: Rect) -> [usize; 2] {
        let [area, _] = areas(r);
        [&self.view.cpu, &self.view.gpu].map(|g| g.rows.len().saturating_sub(fit(area.h)))
    }

    /// One graph and its legend, from the line `first_row` on, in `area`.
    #[allow(clippy::too_many_arguments, reason = "one graph's inputs")]
    fn graph(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        graph: &Graph,
        title: &str,
        first_row: usize,
        area: Rect,
    ) {
        let plot = Rect::new(area.x, area.y, (area.w - LEGEND_W).max(0.0), area.h);
        skin::solid(out, plot, view.scale, GROUND);
        let per_ms = plot.h / FULL_MS;
        #[allow(clippy::cast_precision_loss, reason = "300 frames")]
        let bar = plot.w / FRAMES as Unit;
        let bottom = plot.y + plot.h;
        let first = graph.frames.len().saturating_sub(FRAMES);
        let shown = graph.frames.get(first..).unwrap_or_default();
        #[allow(clippy::cast_precision_loss, reason = "300 frames")]
        let left = plot.x + plot.w - bar * shown.len() as Unit;
        // Worked out once, not for each of up to 300 bars a scope.
        let scopes = shown.iter().map(Vec::len).max().unwrap_or(0);
        let colours: Vec<_> = (0..scopes).map(colour).collect();
        for (column, frame) in shown.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "300 frames")]
            let x = left + bar * column as Unit;
            let mut top = bottom;
            for (&ms, &colour) in frame.iter().zip(&colours) {
                let height = (ms * per_ms).min(top - plot.y);
                if height <= 0.0 {
                    continue;
                }
                top -= height;
                let cell = Rect::new(x, top, bar.max(1.0), height);
                skin::solid(out, cell, view.scale, colour);
            }
        }
        for ms in GUIDES_MS {
            let line = bottom - ms * per_ms;
            skin::solid(out, Rect::new(plot.x, line, plot.w, 1.0), view.scale, GUIDE);
        }
        // The legend's title says which of its lines show, if not all.
        let x = plot.x + plot.w + 6.0;
        let rows = graph.rows.iter().skip(first_row).take(fit(area.h));
        let heading = if rows.len() < graph.rows.len() {
            let from = first_row.saturating_add(1);
            let to = first_row.saturating_add(rows.len());
            format!("{title}, {from}-{to} of {}", graph.rows.len())
        } else {
            title.to_owned()
        };
        let heading = RichText::from_text(&heading);
        let rect = Rect::new(x, area.y, LEGEND_W - 6.0, LINE_H);
        text::cell_text(out, res, view, &heading, &[], rect, TEXT, self.generation);
        let mut y = area.y + LINE_H;
        for row in rows {
            skin::solid(
                out,
                Rect::new(x, y + 4.0, 8.0, 8.0),
                view.scale,
                colour(row.scope),
            );
            // The number first: a long name cannot cut it off.
            let ms = RichText::from_text(&format!("{:.2}", row.ms));
            let rect = Rect::new(x + 12.0, y, MS_W, LINE_H);
            text::cell_text(out, res, view, &ms, &[], rect, TEXT, self.generation);
            let name = RichText::from_text(&row.name);
            let rect = Rect::new(x + 12.0 + MS_W, y, LEGEND_W - 18.0 - MS_W, LINE_H);
            text::cell_text(out, res, view, &name, &[], rect, TEXT, self.generation);
            y += LINE_H;
        }
    }
}

impl Control for Graphs {
    fn kind(&self) -> &'static str {
        "profiler_graphs"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let header = RichText::from_text(&self.view.header);
        text::cell_text(
            out,
            res,
            view,
            &header,
            &[],
            Rect::new(r.x, r.y, r.w, LINE_H),
            TEXT,
            self.generation,
        );
        let graphs = [
            (&self.view.cpu, "CPU marks (ms)"),
            (&self.view.gpu, "GPU passes (ms)"),
        ];
        let places = areas(r).into_iter().zip(self.scrolls).zip(self.lasts(r));
        for ((graph, title), ((area, scroll), last)) in graphs.into_iter().zip(places) {
            // A window made taller shows a full last page.
            let first = scroll.first.min(last);
            self.graph(out, res, view, graph, title, first, area);
        }
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        let Some([_, y]) = view.pointer else {
            return false;
        };
        let at = graph_at(view.rect, y);
        let lasts = self.lasts(view.rect);
        if let (Some(scroll), Some(&last)) = (self.scrolls.get_mut(at), lasts.get(at)) {
            scroll.wheel(delta, last, &mut self.generation);
        }
        true
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        let at = graph_at(view.rect, p[1]);
        self.touched.set(at);
        RowScroll::swipes(self.lasts(view.rect).get(at).copied().unwrap_or(0))
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        let at = self.touched.get();
        let lasts = self.lasts(view.rect);
        let (Some(scroll), Some(&last)) = (self.scrolls.get_mut(at), lasts.get(at)) else {
            return false;
        };
        scroll.swipe(ev, LINE_H, last, &mut self.generation)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let lasts = self.lasts(view.rect);
        for (scroll, last) in self.scrolls.iter_mut().zip(lasts) {
            scroll.advance(dt, LINE_H, last, &mut self.generation);
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.scrolls.iter().find_map(RowScroll::next_tick)
    }
}

impl Graphs {
    /// Shows `view`; `texts` when the header or the legend changed.
    pub(crate) fn set(&mut self, view: ProfilerView, texts: bool) {
        self.view = view;
        if texts {
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::super::{FrameSpec, GameInput};
    use super::*;

    /// A graph of `n` scopes in legend order.
    fn graph_of(n: usize) -> Graph {
        let row = |scope| Row {
            scope,
            name: format!("pass {scope}"),
            ms: 1.0,
        };
        Graph {
            rows: (0..n).map(row).collect(),
            frames: Vec::new(),
        }
    }

    /// At the window's opening size the wheel and a finger bring the last
    /// line of the legend under them into view, and leave the other one.
    /// Fails when one scroll moves both legends.
    #[test]
    fn each_legend_scrolls_to_its_last_line() {
        let [w, h] = crate::game::performance_window::SIZE;
        let mut t = crate::game::test_support::tree([1280, 800]);
        let r = Rect::new(0.0, 0.0, w, h - 36.0);
        let id = t.add(t.root(), FrameSpec::new(r, Box::new(Graphs::default())));
        let view = ProfilerView {
            header: String::new(),
            cpu: graph_of(20),
            gpu: graph_of(31),
        };
        let page = t.control_mut::<Graphs>(id).unwrap();
        page.set(view, true);
        let lasts = page.lasts(r);
        assert!(lasts[0] > 0 && lasts[1] > lasts[0], "{lasts:?}");
        let firsts = |t: &mut crate::game::Tree| {
            let page = t.control_mut::<Graphs>(id).unwrap();
            page.scrolls.map(|s| s.first)
        };
        let at = |i: usize| {
            let area = areas(r)[i];
            [area.x + area.w - 40.0, area.y + area.h * 0.5]
        };
        for _ in 0..20 {
            t.input(GameInput::Wheel {
                pos: at(1),
                delta: -1.0,
            });
        }
        assert_eq!(firsts(&mut t), [0, lasts[1]]);
        crate::game::test_support::swipe(&mut t, at(0), [0.0, -500.0]);
        assert_eq!(firsts(&mut t), lasts);
    }

    /// Every bar has its scope's colour, in frames from before a scope was
    /// first seen too. Fails with only as many colours as the oldest frame has
    /// scopes.
    #[test]
    fn every_bar_has_its_scopes_colour() {
        let mut res = crate::game::test_support::resources();
        let mut t = crate::game::test_support::tree([1280, 800]);
        let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
        let id = t.add(t.root(), FrameSpec::new(rect, Box::new(Graphs::default())));
        let cpu = Graph {
            rows: Vec::new(),
            frames: vec![vec![2.0], vec![1.0, 0.0, 3.0]],
        };
        let view = ProfilerView {
            cpu,
            ..ProfilerView::default()
        };
        t.control_mut::<Graphs>(id).unwrap().set(view, true);
        let bars: Vec<[u8; 4]> = (t.frame(&mut res).draws.iter())
            .flat_map(|draw| draw.mesh.vertices.chunks(4))
            .map(|bar| bar[0].color.to_array())
            .filter(|&c| ![GROUND, GUIDE].contains(&c))
            .collect();
        assert_eq!(bars, [colour(0), colour(0), colour(2)]);
    }

    /// No two of the scopes a frame can have share a colour. Fails when the
    /// palette is repeated as it is.
    #[test]
    fn every_scope_has_its_own_colour() {
        let all: Vec<_> = (0..36).map(colour).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(a), "{i}");
        }
    }

    /// All the window's texts have one generation, which moves with each new
    /// number: still only the changed number bakes a glyph band, and equal
    /// lines of the two graphs share one. **Fails if** a band is kept by the
    /// generation, or by the text's place in its window.
    #[test]
    fn one_changed_number_bakes_one_band() {
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut t = crate::game::test_support::tree([1280, 800]);
        let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
        let id = t.add(t.root(), FrameSpec::new(rect, Box::new(Graphs::default())));
        // `(uploads, bands kept)` of a frame that shows the scopes' `ms`.
        let mut frame = |ms: [f32; 3]| {
            let names = ["ui", "world", "agents"].map(str::to_owned);
            let graph = Graph {
                rows: (names.into_iter().zip(ms).enumerate())
                    .map(|(scope, (name, ms))| Row { scope, name, ms })
                    .collect(),
                frames: Vec::new(),
            };
            let view = ProfilerView {
                header: "60 fps".to_owned(),
                cpu: graph.clone(),
                gpu: graph,
            };
            t.control_mut::<Graphs>(id).unwrap().set(view, true);
            let uploads = t.frame(&mut res).uploads.len();
            (uploads, res.sheets().len())
        };
        // The header, two titles, and three names and numbers both graphs show.
        assert_eq!(frame([1.0, 2.0, 3.0]).1, 9);
        assert_eq!(frame([1.0, 2.0, 3.0]), (0, 9), "only the generation moved");
        assert_eq!(frame([1.0, 2.5, 3.0]), (1, 9), "one number changed");
    }
}
