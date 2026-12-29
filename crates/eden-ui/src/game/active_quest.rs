//! GWToolbox's Active Quest Info widget (`ActiveQuestWidget::Draw`): the
//! quest marker, the active quest's name in green and its steps, each with a
//! bullet, done ones in grey, all wrapped at the widget's width. **OURS**: an
//! Eden feature ported from GWToolbox; shown from the Options
//! (`EdenPref::ActiveQuestWidget`, hidden by default as GWToolbox's widgets).
//! The host feeds the strings (`eden-cli`'s quest host).
//!
//! | Here | GWToolbox (`origin/dev` `79cf94cf7`, `Widgets/ActiveQuestWidget.cpp`) |
//! |---|---|
//! | [`MARKER_FILE`], [`ICON_PX`] | `QUEST_MARKER_FILE_ID` 0x1b4d5 at 24 × 24, cropped square (`CalculateUvCrop`: the left half of the 2:1 sheet) |
//! | [`NAME_COLOUR`] | `TEXT_COLOR_ACTIVE`, at `FontSize::widget_label` |
//! | [`DONE_COLOUR`] | `TEXT_COLOR_COMPLETED`; an open step in the text colour, white; both at `FontSize::header2` |
//! | a step | `ImGui::Bullet()` then the text, wrapped (`PushTextWrapPos`) beside it |
//!
//! Eden's divergences: the steps are cut out of the decoded status text
//! (`super::quest_log::step_texts`, the client's own rule), where GWToolbox
//! cuts the coded one; the height follows the text (an `ImGui` window would
//! scroll); the text has its shadow and no background, as Eden's other
//! widgets; its first place is Eden's.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) `ActiveQuestWidget.cpp`.

use eden_client::qol::text_size::font_size;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::quest_log::step_texts;
use super::skin::{self, ImageCell};
use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, SlotValue, TextRequest, effect};
use super::text_size::{ITEM_SPACING_PX, SizedLine, gwtb_unit};
use super::widgets::window_frame;
use super::{Blend, Control, DrawList, FrameId, FrameView, Rect, Resources, Tree, UiScale, Unit};

/// The frame name.
pub const FRAME_NAME: &str = "EdenActiveQuest";
/// The quest marker's texture.
pub const MARKER_FILE: u32 = 0x1_b4d5;
/// The marker's side, px (`ICON_SIZE`).
const ICON_PX: f32 = 24.0;
/// The quest's name.
pub const NAME_COLOUR: [u8; 4] = [0, 0xff, 0, 0xff];
/// A done step.
pub const DONE_COLOUR: [u8; 4] = [0xbb, 0xbb, 0xbb, 0xff];
/// An open step.
pub const OPEN_COLOUR: [u8; 4] = [0xff; 4];
/// `ImGui`'s window padding, px (`WindowPadding` 8).
const PAD_PX: f32 = 8.0;
/// `ItemSpacing.x`, and `Bullet`'s gap (`FramePadding.x` × 2), px.
const GAP_PX: f32 = 8.0;
/// `Bullet`'s radius over the font size (`FontSize * 0.2`).
const BULLET_RADIUS: f32 = 0.2;
/// Where it opens and its first width, frame units (**OURS**: right of the
/// task tracker).
const DEFAULT_RECT: [Unit; 3] = [300.0, 150.0, 300.0];

/// One line under the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveStep {
    /// A quest's whole status text: its steps, each done or not.
    Status(StringKey),
    /// One mission goal.
    Goal {
        /// Its text.
        key: StringKey,
        /// Completed.
        done: bool,
    },
}

impl ActiveStep {
    const fn key(&self) -> StringKey {
        match *self {
            Self::Status(key) | Self::Goal { key, .. } => key,
        }
    }
}

/// What the widget shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveQuestView {
    /// The quest's name, or the map's for a mission.
    pub name: Option<StringKey>,
    /// The lines under it.
    pub steps: Vec<ActiveStep>,
}

/// The widget's frame.
#[derive(Debug, Default)]
struct QuestFrame {
    view: ActiveQuestView,
    name: Option<TextSlot>,
    steps: Vec<TextSlot>,
    /// The name's and the steps' text sizes.
    sizes: [SizedLine; 2],
}

impl QuestFrame {
    /// Takes `view`, a changed line holding its old text until the new one
    /// lands.
    fn set(&mut self, view: &ActiveQuestView) {
        if self.view == *view {
            return;
        }
        self.view.clone_from(view);
        self.name = view.name.map(|key| TextSlot::renew(self.name.take(), key));
        let mut old = std::mem::take(&mut self.steps).into_iter();
        self.steps = view
            .steps
            .iter()
            .map(|step| TextSlot::renew(old.next(), step.key()))
            .collect();
    }

    /// One wrapped text at `x`, `y` (its size `line`): drawn with `out`; its
    /// height either way.
    fn text(
        line: &SizedLine,
        (rich, slots, generation): (&RichText, &[SlotValue<'_>], u32),
        (rect, colour): (Rect, [u8; 4]),
        view: &FrameView<'_>,
        out: Option<&mut DrawList>,
        res: &mut Resources,
    ) -> Unit {
        let mut req = TextRequest {
            text: rich,
            rect,
            style: text::DEFAULT_STYLE,
            extra_effects: effect::SHADOW,
            colour: Some(colour),
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots,
            frame: view.id,
            generation,
        };
        let scale = line
            .grown_scale(res, &req, view.scale)
            .unwrap_or(*view.scale);
        let h = text::measure(res, &req, &scale)[1];
        req.rect.h = h;
        if let Some(out) = out {
            out.with_clip(text::client_clip(view), |l| {
                let _ = text::text(l, res, &req, &scale);
            });
        }
        h
    }

    /// The marker, the name and the steps from the frame's top: drawn with
    /// `out`; their height with the padding either way.
    fn pass(
        &self,
        view: &FrameView<'_>,
        mut out: Option<&mut DrawList>,
        res: &mut Resources,
    ) -> Unit {
        let unit = gwtb_unit(view.scale);
        let [pad, gap, icon, spacing] =
            [PAD_PX, GAP_PX, ICON_PX, ITEM_SPACING_PX].map(|p| p / unit);
        let r = view.rect;
        let right = r.right() - pad;
        let mut y = r.y + pad;
        if let Some(out) = out.as_deref_mut()
            && let Some((_, [w, h])) = res.image(MARKER_FILE)
        {
            let side = w.min(h);
            let cell = ImageCell {
                index: 0,
                cell: [side; 2],
                sheet: [w, h],
            };
            skin::image(
                out,
                res,
                MARKER_FILE,
                Some(cell),
                Rect::new(r.x + pad, y, icon, icon),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let [name_size, step_size] = &self.sizes;
        let mut row = icon;
        if let Some((t, generation)) = self
            .name
            .as_ref()
            .and_then(|slot| shown(slot, res.strings()))
        {
            let x = r.x + pad + icon + gap;
            let rect = Rect::new(x, y, (right - x).max(0.0), 0.0);
            let h = Self::text(
                name_size,
                (t.rich(), &t.slots(), generation),
                (rect, NAME_COLOUR),
                view,
                out.as_deref_mut(),
                res,
            );
            row = row.max(h);
        }
        y += row + spacing;
        #[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
        let font = font_size::HEADER2 as f32 / unit;
        for (step, slot) in self.view.steps.iter().zip(&self.steps) {
            let Some((text, generation)) = shown(slot, res.strings()) else {
                continue;
            };
            let slots = text.slots();
            let parts = match *step {
                ActiveStep::Status(_) => step_texts(text.rich()),
                ActiveStep::Goal { done, .. } => vec![(text.rich().clone(), done)],
            };
            for (rich, done) in &parts {
                let colour = if *done { DONE_COLOUR } else { OPEN_COLOUR };
                if let Some(out) = out.as_deref_mut() {
                    let at = [r.x + pad + font / 2.0, y + font / 2.0];
                    out.with_clip(text::client_clip(view), |l| {
                        bullet(l, view.scale, at, font * BULLET_RADIUS, colour);
                    });
                }
                let x = r.x + pad + font + gap;
                let rect = Rect::new(x, y, (right - x).max(0.0), 0.0);
                let h = Self::text(
                    step_size,
                    (rich, &slots, generation),
                    (rect, colour),
                    view,
                    out.as_deref_mut(),
                    res,
                );
                y += h.max(font) + spacing;
            }
        }
        y - spacing + pad - r.y
    }
}

/// `ImGui`'s bullet at `x`, `y`, `radius` units, its corners cut (Eden's draw
/// list has no circle).
fn bullet(out: &mut DrawList, scale: &UiScale, [x, y]: [Unit; 2], radius: Unit, colour: [u8; 4]) {
    /// The cross' arms over the radius (a circle's 45° point).
    const ARM: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let arm = radius * ARM;
    // The middle, then the strips above and below it.
    for rect in [
        Rect::new(x - radius, y - arm, radius * 2.0, arm * 2.0),
        Rect::new(x - arm, y - radius, arm * 2.0, radius - arm),
        Rect::new(x - arm, y + arm, arm * 2.0, radius - arm),
    ] {
        skin::solid(out, rect, scale, colour);
    }
}

impl Control for QuestFrame {
    fn kind(&self) -> &'static str {
        "eden_active_quest"
    }

    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let _ = self.pass(view, Some(out), res);
    }
}

/// The open widget.
#[derive(Debug)]
pub struct ActiveQuestWidget {
    /// Its frame.
    pub frame: FrameId,
}

impl ActiveQuestWidget {
    /// Opens it at its first place.
    #[must_use]
    pub fn open(tree: &mut Tree) -> Self {
        let unit = gwtb_unit(tree.scale());
        let [x, y, w] = DEFAULT_RECT;
        let h = (ICON_PX + PAD_PX * 2.0) / unit;
        let rect = super::tree::spec::keep_in_view(Rect::new(x, y, w, h), tree.scale().screen);
        let mut control = QuestFrame::default();
        let [name, steps] = &mut control.sizes;
        let _ = name.set(Some(font_size::WIDGET_LABEL));
        let _ = steps.set(Some(font_size::HEADER2));
        // Its width is the user's, as the title tracker's.
        let least = super::window_styles::GWTB_MIN_PX / unit;
        let frame =
            window_frame::add_toolbox_widget(tree, rect, Box::new(control), [least; 2], FRAME_NAME);
        Self { frame }
    }

    /// Shows `view`.
    pub fn update(&self, tree: &mut Tree, view: &ActiveQuestView) {
        if let Some(f) = tree.control_mut::<QuestFrame>(self.frame) {
            f.set(view);
        }
    }

    /// The height follows the text at the widget's width; read every frame,
    /// as a text lands after its key.
    pub fn fit(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let Some(r) = tree.rect(self.frame) else {
            return;
        };
        let Some(f) = tree.control_mut::<QuestFrame>(self.frame) else {
            return;
        };
        let page = FrameView::new(self.frame, Rect::new(0.0, 0.0, r.w, Unit::INFINITY), &scale);
        let h = f.pass(&page, None, res).ceil();
        if (h - r.h).abs() > 0.5 {
            tree.set_rect(self.frame, Rect::new(r.x, r.y, r.w, h));
        }
    }

    /// What it shows (tests).
    #[must_use]
    pub fn view(&self, tree: &mut Tree) -> ActiveQuestView {
        tree.control_mut::<QuestFrame>(self.frame)
            .map_or_default(|f| f.view.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests;
