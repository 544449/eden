//! The version line: one line under the page, as the client's, holding the
//! client's build and Eden's version; Eden's folders (the profile, the game
//! data) are its hover tip, one per line.

use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};

use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::label::Label;
use super::super::widgets::tooltip::{self, TipPlacement};
use super::super::{Control, DrawList, FrameId, FrameView, Resources, TextSource};

/// The tip text's band cache frame (the tip is drawn by the line, apart
/// from the line's own text).
const TIP_FRAME: FrameId = FrameId::synthetic(u32::MAX - 0x30);

/// The line and its tip.
#[derive(Debug)]
pub(super) struct VersionLine {
    /// The line's text, one line, cut at the frame.
    label: Label,
    /// The tip's lines, one run each; `None` without any.
    tip: Option<RichText>,
}

impl VersionLine {
    /// `line` drawn as a label, `tip` (each one line) shown while hovered.
    pub(super) fn new(line: &str, tip: &[String]) -> Self {
        let runs: Vec<TextRun> = tip
            .iter()
            .enumerate()
            .map(|(i, t)| TextRun {
                content: RunContent::Text(t.chars().collect()),
                style: RunStyle::default(),
                break_before: if i == 0 { Break::None } else { Break::Line },
                indent: 0,
                bullet: false,
            })
            .collect();
        Self {
            label: Label::new(
                LabelText::Authored(RichText::from_text(line)),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            ),
            tip: (!runs.is_empty()).then_some(RichText {
                runs,
                anchors: Vec::new(),
            }),
        }
    }

    /// The tip's lines (a probe).
    #[cfg(test)]
    pub(super) fn tip_lines(&self) -> usize {
        self.tip.as_ref().map_or(0, |t| t.runs.len())
    }
}

impl Control for VersionLine {
    fn kind(&self) -> &'static str {
        "version_line"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.label.draw(view, out, res);
        if view.hovered
            && let Some(tip) = &self.tip
        {
            tooltip::draw_text_tip(
                out,
                res,
                view.scale,
                view.rect,
                &TipPlacement::default(),
                tip,
                &[],
                TIP_FRAME,
                0,
            );
        }
    }
}

/// The version band under the page.
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use eden_client::options::OptionsPrefs;

    use super::super::super::Tree;
    use super::super::{OptionsContext, OptionsWindow, TEXT_ROW, VERSION_LINE};

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 720])
    }

    /// The version line is ONE line under the page, as the client's: the page
    /// loses exactly one row, the line sits right under it, and the folders are
    /// its hover tip (two lines), not more rows.
    ///
    /// Fails with a frame per tip line (the page height and the count), or with
    /// `relayout` without `version_h` (the page bottom overlaps the line).
    #[test]
    fn child_zero_is_one_line_with_the_folders_in_its_tip() {
        let mut t = tree();
        let prefs = OptionsPrefs::new();
        let context = OptionsContext {
            pregame: false,
            tab: 0,
            category: 0,
        };
        let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), None);
        w.relayout(&mut t);
        let before = t.rect(w.views[0]).expect("page").h;
        let line = "Game build 12345 - Eden 0.0.0 (0123456789+)";
        let tip = [
            "Profile: D:\\Eden\\EdenData".to_owned(),
            "Game data: D:\\Eden\\EdenData\\eden.container (container; origin not recorded)"
                .to_owned(),
        ];
        w.set_version_line(&mut t, line, &tip);
        assert_eq!(w.version.len(), 1);
        let page = t.rect(w.views[0]).expect("page");
        assert!(
            (before - page.h - TEXT_ROW).abs() < 0.01,
            "{before} {}",
            page.h
        );
        let r = t.rect(w.version[0]).expect("line");
        assert!((r.y - (page.y + page.h)).abs() < 0.01, "{r:?} {page:?}");
        assert!((r.h - TEXT_ROW).abs() < 0.01);
        assert_eq!(
            t.children(t.children(w.window)[0])
                .iter()
                .filter(|&&c| t.name(c) == Some(VERSION_LINE))
                .count(),
            1
        );
        let tip_lines = t
            .control_mut::<super::VersionLine>(w.version[0])
            .expect("the line")
            .tip_lines();
        assert_eq!(tip_lines, 2, "the profile and the game data");
        w.set_version_line(&mut t, line, &tip);
        assert_eq!(w.version.len(), 1, "set once per open");
        w.close(&mut t);
    }
}
