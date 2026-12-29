//! GWToolbox's slider with a default (`SliderFloatWithDefault`,
//! `SliderIntWithDefault`, `SliderPercentWithDefault`): a slider, its value
//! and a small button that puts the default back. The first click arms the
//! button (its arrow becomes an exclamation mark), the second resets, and the
//! pointer leaving it disarms; it is greyed out at the default. A slider
//! without a default has no button.
//!
//! **OURS**: built from the client's slider and button, so the value stands
//! right of the slider (`ImGui` draws it inside). The name is the window's
//! own label left of the row: the button lies between the name and the slider,
//! as GWToolbox's does with its name on the right.
//!
//! Source: GWToolbox++ `ImGuiAddons.cpp` (MIT): `SliderWithResetButton`, its
//! order of clicks and its tips.

use eden_client::eden_text::{EdenText, resolve_words};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::Language;

use super::button::{Button, ButtonSkin};
use super::glyph_button::draw_glyph;
use super::slider::Slider;
use super::tooltip::{TipPlacement, draw_text_tip};
use crate::game::form::{Grow, Placed};
use crate::game::main_window::icons::Glyph;
use crate::game::options::values::{ValueText, ValueUnit, format, generation};
use crate::game::options::{slider_at, slider_value};
use crate::game::text::LabelText;
use crate::game::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, toolbox,
};

/// The reset button's width: an icon button's (`playbooks_window::ICON_W`).
pub const RESET_W: Unit = crate::game::playbooks_window::ICON_W;
/// The value's column (**OURS**).
pub const VALUE_W: Unit = 72.0;
/// Between the button, the slider and the value.
const GAP: Unit = crate::game::form::ROW_GAP;
/// The band cache key of the button's tip.
const TIP_FRAME: FrameId = FrameId::synthetic(u32::MAX - 0x31);
/// The steps a logarithmic slider's arrow keys divide its range into: each
/// is at least one stored step.
const LOG_STEPS: u32 = 100;

/// How the values lie along the slider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// Evenly.
    #[default]
    Linear,
    /// `ImGuiSliderFlags_Logarithmic`: each length is a factor. A range from
    /// 0 has none and lies evenly.
    Log,
}

/// A slider over stored whole numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliderSpec {
    /// How a stored value reads.
    pub unit: ValueUnit,
    /// The least stored value.
    pub min: u32,
    /// The largest.
    pub max: u32,
    /// What the button puts back; `None`: no button.
    pub default: Option<u32>,
    /// How the values lie along it.
    pub curve: Curve,
}

impl SliderSpec {
    /// The range's ends when it lies logarithmically.
    fn log_ends(&self) -> Option<[f32; 2]> {
        #[allow(clippy::cast_precision_loss, reason = "slider ranges are small")]
        let ends = [self.min as f32, self.max as f32];
        (self.curve == Curve::Log && self.min > 0 && self.max > self.min).then_some(ends)
    }

    /// Where the thumb stands for `stored`, 0..=1.
    #[must_use]
    pub fn position(&self, stored: u32) -> f32 {
        let Some([lo, hi]) = self.log_ends() else {
            return slider_at(stored, self.min, self.max);
        };
        #[allow(clippy::cast_precision_loss, reason = "slider ranges are small")]
        let v = stored.clamp(self.min, self.max) as f32;
        (v / lo).ln() / (hi / lo).ln()
    }

    /// The stored value at `position`.
    #[must_use]
    pub fn stored(&self, position: f32) -> u32 {
        let Some([lo, hi]) = self.log_ends() else {
            return slider_value(position, self.min, self.max);
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between the range's ends"
        )]
        let v = (lo * (hi / lo).powf(position.clamp(0.0, 1.0))).round() as u32;
        v.clamp(self.min, self.max)
    }
}

/// The frames of one slider in a window's form.
#[derive(Clone, Copy, Debug)]
pub struct ResetSlider {
    /// The slider.
    pub slider: FrameId,
    /// Its value.
    pub value: FrameId,
    /// The button; `None` without a default.
    pub reset: Option<FrameId>,
    spec: SliderSpec,
}

impl ResetSlider {
    /// Adds the slider's frames to `parent` in `row` (the form row right of
    /// the name) and to `placed`, showing `stored`. In a wider window the
    /// slider takes the width.
    pub fn add(
        tree: &mut Tree,
        parent: FrameId,
        row: Rect,
        spec: SliderSpec,
        stored: u32,
        placed: &mut Vec<Placed>,
    ) -> Self {
        let mut put = |tree: &mut Tree, rect, grow, control: Box<dyn Control>| {
            let id = tree.add(parent, FrameSpec::new(rect, control));
            placed.push((id, rect, grow));
            id
        };
        let mut x = row.x;
        let reset = spec.default.map(|default| {
            // The drawn body centred on the slider's track.
            let body = toolbox::button_body(row);
            let down = row.y + row.h * 0.5 - (body.y + body.h * 0.5);
            let rect = Rect::new(row.x, row.y + down, RESET_W, row.h);
            x += RESET_W + GAP;
            let button = Box::new(ResetButton::new(spec.unit, default));
            put(tree, rect, Grow::Keep, button)
        });
        let w = (row.right() - x - GAP - VALUE_W).max(0.0);
        let mut slider = Slider::new(spec.position(stored));
        slider.set_steps(match spec.log_ends() {
            Some(_) => LOG_STEPS,
            None => spec.max.saturating_sub(spec.min),
        });
        let rect = Rect::new(x, row.y, w, row.h);
        let slider = put(tree, rect, Grow::Fill, Box::new(slider));
        let rect = Rect::new(row.right() - VALUE_W, row.y, VALUE_W, row.h);
        let text = Box::new(ValueText::new(spec.unit));
        let value = put(tree, rect, Grow::Right, text);
        tree.set_mouse_enabled(value, false);
        let made = Self {
            slider,
            value,
            reset,
            spec,
        };
        made.set(tree, stored, true);
        made
    }

    /// Shows `stored`; greyed out unless `enabled`.
    pub fn set(&self, tree: &mut Tree, stored: u32, enabled: bool) {
        if let Some(s) = tree.control_mut::<Slider>(self.slider) {
            s.set_value(self.spec.position(stored));
        }
        tree.set_enabled(self.slider, enabled);
        if let Some(v) = tree.control_mut::<ValueText>(self.value) {
            v.set(stored);
        }
        let Some(reset) = self.reset else {
            return;
        };
        let on = enabled && self.spec.default != Some(stored);
        if !on && let Some(b) = tree.control_mut::<ResetButton>(reset) {
            b.armed = false;
        }
        tree.set_enabled(reset, on);
    }

    /// Whether `id` is one of its frames.
    #[must_use]
    pub fn owns(&self, id: FrameId) -> bool {
        id == self.slider || id == self.value || Some(id) == self.reset
    }

    /// The stored value `n` asks for: the thumb moved, or the button clicked
    /// a second time. `None` when nothing changes.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<u32> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let asked = if id == self.slider {
            let at = tree.control_mut::<Slider>(id)?.value();
            self.spec.stored(at)
        } else if Some(id) == self.reset {
            self.spec.default?
        } else {
            return None;
        };
        let shown = tree.control_mut::<ValueText>(self.value)?.stored();
        (shown != Some(asked)).then_some(asked)
    }
}

/// The button: it reports only the click that resets.
#[derive(Debug)]
struct ResetButton {
    button: Button,
    unit: ValueUnit,
    default: u32,
    /// Clicked once, the pointer still over it.
    armed: bool,
}

impl ResetButton {
    fn new(unit: ValueUnit, default: u32) -> Self {
        Self {
            button: Button::new(
                LabelText::Authored(RichText::default()),
                TextSource::Runtime,
                ButtonSkin::Standard,
            ),
            unit,
            default,
            armed: false,
        }
    }

    const fn glyph(&self) -> Glyph {
        if self.armed {
            Glyph::Exclamation
        } else {
            Glyph::Undo
        }
    }

    fn tip(&self, language: Language) -> String {
        let text = if self.armed {
            EdenText::SliderResetConfirm
        } else {
            EdenText::SliderResetTip
        };
        let default = format(self.unit, self.default, language);
        resolve_words(text, [0; 3], [&default, ""], language)
    }
}

impl Control for ResetButton {
    fn kind(&self) -> &'static str {
        "glyph_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
        draw_glyph(self.glyph(), view, out, res);
        if view.hovered {
            let tip = self.tip(res.strings().language());
            draw_text_tip(
                out,
                res,
                view.scale,
                view.rect,
                &TipPlacement::default(),
                &RichText::from_text(&tip),
                &[],
                TIP_FRAME,
                generation(&tip),
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if matches!(ev, FrameEvent::Enter | FrameEvent::Leave) {
            self.armed = false;
        }
        let clicked = self.button.event(view, ev)?;
        self.armed = !self.armed;
        (!self.armed).then_some(clicked)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use crate::game::GameInput;

    const MINUTES: SliderSpec = SliderSpec {
        unit: ValueUnit::Minutes,
        min: 10,
        max: 1440,
        default: Some(180),
        curve: Curve::Log,
    };
    const ROW: Rect = Rect {
        x: 100.0,
        y: 100.0,
        w: 400.0,
        h: 32.0,
    };

    fn open(spec: SliderSpec, stored: u32) -> (Tree, ResetSlider, Vec<Placed>) {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let (root, mut placed) = (tree.root(), Vec::new());
        let row = ResetSlider::add(&mut tree, root, ROW, spec, stored, &mut placed);
        (tree, row, placed)
    }

    /// Moves the pointer to the middle of `id`, and clicks it if asked.
    fn point(tree: &mut Tree, id: FrameId, click: bool) -> Vec<Notify> {
        let r = tree.abs_rect(id).expect("a frame");
        let d = tree
            .scale()
            .to_device(Rect::new(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 0.0));
        let pos = [d.x, d.y];
        let mut out = tree.input(GameInput::PointerMoved(pos));
        for pressed in [true, false].into_iter().filter(|_| click) {
            out.extend(tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        out
    }

    fn asked(tree: &mut Tree, row: &ResetSlider, notes: Vec<Notify>) -> Vec<u32> {
        notes
            .into_iter()
            .filter_map(|n| row.notify(tree, n))
            .collect()
    }

    /// Every stored value comes back from its own place on the slider, so a
    /// release without a move changes nothing; the logarithmic middle is the
    /// ends' geometric mean.
    ///
    /// Fails when `position` is linear on a logarithmic range.
    #[test]
    fn a_value_survives_its_place_on_the_slider() {
        let linear = SliderSpec {
            curve: Curve::Linear,
            ..MINUTES
        };
        for spec in [MINUTES, linear] {
            for v in spec.min..=spec.max {
                assert_eq!(spec.stored(spec.position(v)), v, "{spec:?}");
            }
        }
        assert_eq!(MINUTES.stored(0.5), 120);
        assert_eq!(linear.stored(0.5), 725);
        assert_eq!(MINUTES.stored(-1.0), 10);
        assert_eq!(MINUTES.stored(2.0), 1440);
        // A logarithm from 0 has no ends: evenly, and no NaN.
        let from_zero = SliderSpec { min: 0, ..MINUTES };
        assert_eq!(from_zero.stored(0.5), 720);
        // Each arrow key step moves the value.
        for v in MINUTES.min..MINUTES.max {
            assert!(MINUTES.stored(MINUTES.position(v) + 0.01) > v, "{v}");
        }
    }

    /// One click arms, the second resets; leaving between the two disarms.
    ///
    /// Fails when `armed` is kept on `Leave` and `Enter`.
    #[test]
    fn the_second_click_resets_and_leaving_disarms() {
        let (mut t, row, _) = open(MINUTES, 60);
        let reset = row.reset.expect("a default");
        let glyph = |t: &mut Tree| t.control_mut::<ResetButton>(reset).map(|b| b.glyph());
        let click = |t: &mut Tree| {
            let notes = point(t, reset, true);
            asked(t, &row, notes)
        };
        assert_eq!(click(&mut t), [], "armed only");
        assert_eq!(glyph(&mut t), Some(Glyph::Exclamation));
        point(&mut t, row.slider, false);
        assert_eq!(glyph(&mut t), Some(Glyph::Undo), "left");
        assert_eq!(click(&mut t), [], "armed again");
        assert_eq!(click(&mut t), [180]);
        assert_eq!(glyph(&mut t), Some(Glyph::Undo));

        // At the default it is greyed out, and not armed when it wakes.
        row.set(&mut t, 60, true);
        assert_eq!(click(&mut t), []);
        row.set(&mut t, 180, true);
        assert!(!t.is_enabled(reset));
        row.set(&mut t, 60, true);
        assert!(t.is_enabled(reset));
        assert_eq!(glyph(&mut t), Some(Glyph::Undo));
        row.set(&mut t, 60, false);
        assert!(!t.is_enabled(reset) && !t.is_enabled(row.slider));
    }

    /// The tips name the default as the slider shows it.
    ///
    /// Fails when the default shows as its stored number.
    #[test]
    fn the_tip_names_the_default() {
        let mut b = ResetButton::new(ValueUnit::BiasedDegrees(180), 147);
        assert_eq!(b.tip(Language::ENGLISH), "Reset to -33°");
        b.armed = true;
        assert_eq!(
            b.tip(Language::ENGLISH),
            "Click again to confirm reset to -33°"
        );
    }

    /// The thumb reports the value under it once; button, slider and value
    /// share the row without touching, and only the slider widens.
    ///
    /// Fails when `notify` does not test for the shown value.
    #[test]
    fn the_row_holds_button_slider_and_value() {
        // The thumb at the left end, clear of the middle.
        let (mut t, row, placed) = open(MINUTES, 10);
        let notes = point(&mut t, row.slider, true);
        let values = asked(&mut t, &row, notes);
        let first = *values.first().expect("a value");
        assert!((110..=130).contains(&first), "{values:?}");
        assert!(values.iter().all(|&v| v == first), "{values:?}");
        row.set(&mut t, first, true);
        let notes = point(&mut t, row.slider, true);
        assert_eq!(asked(&mut t, &row, notes), [], "already there");

        let rects = |t: &Tree, row: &ResetSlider| {
            [row.reset.expect("a default"), row.slider, row.value]
                .map(|id| t.rect(id).expect("a frame"))
        };
        let [b, s, v] = rects(&t, &row);
        assert!(b.right() < s.x && s.right() < v.x, "{b:?} {s:?} {v:?}");
        assert!((b.x - ROW.x).abs() < 0.01 && (v.right() - ROW.right()).abs() < 0.01);
        crate::game::form::lay(&mut t, &placed, 50.0);
        let [b2, s2, v2] = rects(&t, &row);
        assert_eq!(b2, b);
        assert!((s2.w - s.w - 50.0).abs() < 0.01);
        assert!((v2.w - v.w).abs() < 0.01 && (v2.x - v.x - 50.0).abs() < 0.01);

        // Without a default the slider begins the row.
        let spec = SliderSpec {
            default: None,
            ..MINUTES
        };
        let (t, row, _) = open(spec, 60);
        assert!(row.reset.is_none());
        assert!((t.rect(row.slider).expect("a frame").x - ROW.x).abs() < 0.01);
    }
}
