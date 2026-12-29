//! GWToolbox's Alcohol widget (`AlcoholWidget::Draw`): "Alcohol" over the
//! drunk time left, white with a hard black shadow, on no background.
//! **OURS**: an Eden feature ported from GWToolbox, not client behaviour;
//! shown from the Eden: Interface tab (`EdenPref::AlcoholWidget`, off by
//! default as GWToolbox's widgets are hidden by default). The rules
//! (explorable only, "only show when drunk", the timer) are
//! `eden_client::alcohol`'s; the host decides whether the widget is open.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `AlcoholWidget.cpp`) |
//! |---|---|
//! | [`DEFAULT_SIZE`] | `SetNextWindowSize(200, 90, FirstUseEver)` :154 |
//! | no background | `PushStyleColor(WindowBg, 0,0,0,0)` :153, `ToolboxWidget::GetWinFlags` (no title bar) |
//! | the heading | `FontSize::header1` (20 px), black at +1 px, then white :156–:161 |
//! | the timer | `FontSize::widget_large` (48 px), black at +2 px, then white :167–:172 |
//! | dragging it anywhere | an `ImGui` window without a title bar moves by its body |
//!
//! Eden's divergences, recorded: the text is the client's bitmap faces at
//! the size step whose digits are as tall as GWToolbox's font's at that size
//! (the measurement `super::widgets::countdown` records: Fremont's digit is
//! 712/1226 of its size, a client face's 0.61 of its line); the inner padding is
//! `ImGui`'s default 8 px; the place is Eden's ([`DEFAULT_RECT`]) and is not
//! saved.
//!
//! Source: transcribed from GWToolbox++ `AlcoholWidget.cpp`
//! (`origin/dev` `090f4ef59`).

use std::cell::Cell;

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::strings::StringState;
use super::text::{self, LayoutFlags, TextRequest};
use super::text_size::gwtb_unit;
use super::widgets::window_frame;
use super::{Control, DrawList, FrameId, FrameView, Rect, Resources, Tree, UiScale, Unit};

/// The frame name.
pub const FRAME_NAME: &str = "EdenAlcohol";
/// `SetNextWindowSize(ImVec2(200.0f, 90.0f))`, device px at 1×.
pub const DEFAULT_SIZE: [Unit; 2] = [200.0, 90.0];
/// Where it opens (**OURS**): the upper left, under the compass row.
pub const DEFAULT_RECT: Rect = Rect::new(16.0, 180.0, DEFAULT_SIZE[0], DEFAULT_SIZE[1]);
/// `FontSize::header1`.
const TITLE_PX: f32 = 20.0;
/// `FontSize::widget_large`.
const TIMER_PX: f32 = 48.0;
/// The heading's shadow offset, px (`cur.x + 1`).
const TITLE_SHADOW_PX: f32 = 1.0;
/// The timer's shadow offset, px (`cur.x + 2`).
const TIMER_SHADOW_PX: f32 = 2.0;
/// `ImGuiStyle::WindowPadding`'s default, px.
const PADDING_PX: f32 = 8.0;
/// `ImColor(0, 0, 0)`.
const SHADOW: [u8; 4] = [0, 0, 0, 0xff];
/// `ImGui::Text`'s colour (the default style's white).
pub(super) const TEXT: [u8; 4] = [0xff; 4];
/// Fremont's digit height over its `ImGui` size (`super::widgets::countdown`).
const GWTB_DIGIT_PER_SIZE: f32 = 712.0 / 1226.0;
/// A client face's digit over its line height (`super::widgets::countdown`).
const GAME_DIGIT_PER_LINE: f32 = 0.61;
/// The largest text-step offset tried.
const MAX_EXTRA_STEPS: i32 = 16;

/// What the widget shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlcoholView {
    /// The timer (`eden_client::alcohol::timer_text`).
    pub timer: String,
}

/// The step offset picked for one line, remembered for its inputs.
#[derive(Debug, Default)]
pub(super) struct Step(Cell<Option<([u32; 3], i32)>>);

impl Step {
    /// The offset whose line height is nearest `target` units.
    fn pick(
        &self,
        res: &mut Resources,
        req: &TextRequest<'_>,
        scale: &UiScale,
        target: Unit,
    ) -> i32 {
        let key = [
            scale.px_per_unit.to_bits(),
            scale.inputs.language,
            target.to_bits() ^ scale.text_step().cast_unsigned(),
        ];
        if let Some((k, offset)) = self.0.get()
            && k == key
        {
            return offset;
        }
        let mut best = (0, f32::INFINITY);
        for offset in scale.text_step().max(0).saturating_neg()..=MAX_EXTRA_STEPS {
            let h = text::measure(res, req, &stepped(scale, offset))[1];
            if h <= 0.0 {
                continue;
            }
            let d = (h - target).abs();
            if d < best.1 {
                best = (offset, d);
            }
            if h > target {
                break;
            }
        }
        self.0.set(Some((key, best.0)));
        best.0
    }
}

/// `scale` with its text `offset` steps larger.
fn stepped(scale: &UiScale, offset: i32) -> UiScale {
    let mut s = *scale;
    s.inputs.text_adjust = s.inputs.text_adjust.saturating_add(offset);
    s
}

/// `text` as one literal run.
pub(super) fn plain(text: &str) -> RichText {
    RichText::from_text(text)
}

/// The widget's one frame.
#[derive(Debug, Default)]
pub(super) struct AlcoholFrame {
    timer: String,
    /// Bumped when the timer's text changes (the band key).
    generation: u32,
    title_step: Step,
    timer_step: Step,
}

impl AlcoholFrame {
    /// One line at `rect`'s top: black at `shadow_px`, then `colour`, its
    /// digits as tall as GWToolbox's at `px`; its height. The Favor
    /// overlay's lines too (`super::favor`).
    #[allow(clippy::too_many_arguments, reason = "one line's inputs")]
    pub(super) fn line(
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        rich: &RichText,
        rect: Rect,
        px: f32,
        shadow_px: f32,
        step: &Step,
        generation: u32,
        colour: [u8; 4],
    ) -> Unit {
        Self::lines(
            out,
            res,
            view,
            (rich, rect, LayoutFlags(LayoutFlags::NO_WRAP)),
            px,
            shadow_px,
            step,
            generation,
            colour,
        )
    }

    /// [`AlcoholFrame::line`] laid out by `flags` (wrapping when they let
    /// it, as `TextWrapped`); its height.
    #[allow(clippy::too_many_arguments, reason = "one text's inputs")]
    pub(super) fn lines(
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        (rich, rect, flags): (&RichText, Rect, LayoutFlags),
        px: f32,
        shadow_px: f32,
        step: &Step,
        generation: u32,
        colour: [u8; 4],
    ) -> Unit {
        let scale = view.scale;
        let unit = gwtb_unit(scale);
        let mut req = TextRequest {
            text: rich,
            rect,
            style: text::DEFAULT_STYLE,
            extra_effects: 0,
            colour: Some(SHADOW),
            // The size is picked on one line.
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let target = px / unit * GWTB_DIGIT_PER_SIZE / GAME_DIGIT_PER_LINE;
        let s = stepped(scale, step.pick(res, &req, scale, target));
        req.flags = flags;
        let h = text::measure(res, &req, &s)[1];
        let offset = shadow_px / unit;
        req.rect = Rect::new(rect.x + offset, rect.y + offset, rect.w, rect.h);
        out.with_clip(text::client_clip(view), |l| {
            let _ = text::text(l, res, &req, &s);
        });
        req.rect = rect;
        req.colour = Some(colour);
        out.with_clip(text::client_clip(view), |l| {
            let _ = text::text(l, res, &req, &s);
        });
        h
    }
}

impl Control for AlcoholFrame {
    fn kind(&self) -> &'static str {
        "eden_alcohol"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let unit = gwtb_unit(view.scale);
        let pad = PADDING_PX / unit;
        let r = view.rect;
        let inner = Rect::new(
            r.x + pad,
            r.y + pad,
            (r.w - 2.0 * pad).max(0.0),
            (r.h - 2.0 * pad).max(0.0),
        );
        let key = StringKey::Eden {
            text: EdenText::AlcoholTitle,
            num: None,
        };
        let title = match res.strings().get(key) {
            StringState::Ready(t) => Some(t.rich().clone()),
            StringState::Pending | StringState::Failed(_) => None,
        };
        let title_version = res.strings().version(key);
        let mut y = inner.y;
        if let Some(rich) = title {
            y += Self::line(
                out,
                res,
                view,
                &rich,
                Rect::new(inner.x, y, inner.w, inner.h),
                TITLE_PX,
                TITLE_SHADOW_PX,
                &self.title_step,
                title_version,
                TEXT,
            );
        }
        let rich = plain(&self.timer);
        let rest = (inner.bottom() - y).max(0.0);
        let _ = Self::line(
            out,
            res,
            view,
            &rich,
            Rect::new(inner.x, y, inner.w, rest),
            TIMER_PX,
            TIMER_SHADOW_PX,
            &self.timer_step,
            self.generation,
            TEXT,
        );
    }
}

/// The open widget.
#[derive(Debug)]
pub struct AlcoholWidget {
    /// Its frame.
    pub frame: FrameId,
}

impl AlcoholWidget {
    /// Opens it at [`DEFAULT_RECT`] (its size in device px, as GWToolbox's).
    #[must_use]
    pub fn open(tree: &mut Tree, view: &AlcoholView) -> Self {
        let scale = *tree.scale();
        let unit = gwtb_unit(&scale);
        let size = [DEFAULT_SIZE[0] / unit, DEFAULT_SIZE[1] / unit];
        let rect = Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, size[0], size[1]);
        // No title bar: the body moves it.
        // GWToolbox's widget resizes (`GetWinFlags()`, no
        // `NoResize`; `window_styles::GWTB`), down to `ImGui`'s least size;
        // its body draws in the frame's rect, the body moves it.
        let least = super::window_styles::GWTB_MIN_PX / tree.scale().px_per_unit.max(f32::EPSILON);
        let frame = window_frame::add_toolbox_widget(
            tree,
            rect,
            Box::new(AlcoholFrame::default()),
            [least; 2],
            FRAME_NAME,
        );
        let out = Self { frame };
        out.update(tree, view);
        out
    }

    /// Re-projects `view`.
    pub fn update(&self, tree: &mut Tree, view: &AlcoholView) {
        if let Some(f) = tree.control_mut::<AlcoholFrame>(self.frame)
            && f.timer != view.timer
        {
            f.timer.clone_from(&view.timer);
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// The timer it shows.
    #[must_use]
    pub fn timer(&self, tree: &mut Tree) -> Option<String> {
        tree.control_mut::<AlcoholFrame>(self.frame)
            .map(|f| f.timer.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::float_cmp,
        reason = "test fixtures; the sizes are whole units"
    )]

    use super::*;
    use crate::game::test_support::unit_tree as tree;

    fn view(timer: &str) -> AlcoholView {
        AlcoholView {
            timer: timer.to_owned(),
        }
    }

    #[test]
    fn opens_named_at_gwtoolbox_size_and_follows_the_timer() {
        let mut tree = tree();
        let w = AlcoholWidget::open(&mut tree, &view("1:00"));
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), Some(w.frame));
        let r = tree.rect(w.frame).unwrap();
        assert_eq!([r.w, r.h], DEFAULT_SIZE);
        assert_eq!(w.timer(&mut tree).unwrap(), "1:00");
        w.update(&mut tree, &view("0:59"));
        assert_eq!(w.timer(&mut tree).unwrap(), "0:59");
        w.close(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    }
}
