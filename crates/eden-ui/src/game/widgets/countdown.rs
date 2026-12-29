//! GWToolbox's countdowns over an icon. **OURS**: an Eden feature taken
//! from GWToolbox, not client behaviour (the client draws no number on a
//! skill or an effect). Each is a switch on the Eden: Interface tab
//! (`eden_client::options::TimerPrefs`), off by default as GWToolbox's
//! widgets are hidden by default.
//!
//! - **The skill bar** (`crate::game::skillbar::slot`), GWToolbox's
//!   `SkillbarWidget`: the recharge left, centred on the slot, white, no
//!   outline (`color_text_outline` 0), at a text size of the slot's width
//!   up to the "Text size" setting (`min(font_recharge, m_skill_width)`,
//!   `font_recharge` 0–48 px, Eden's default 24 (GWToolbox's 64 clamps to 48); Eden's
//!   `EdenSkillTextPx`); a 1-px border
//!   [`BORDER`] round every slot; and, with `display_skill_overlay`, the
//!   slot filled by the time left on the player's own effect of that skill
//!   (not a hex; the longest of several) — [`uptime_colour`].
//! - **The effect monitor** (`crate::game::effects`), GWToolbox's
//!   `EffectsMonitorWidget`: the time left on each timed effect (the
//!   longest per skill; none for an effect with no duration) at the icon's
//!   bottom-right corner, over a [`EFFECT_BACKGROUND`] box with the same
//!   space on both sides of the digits, white with a
//!   black 1-px shadow (`color_text_shadow`, drawn one pixel right and
//!   down), 18 px tall at the Normal interface size (growing with the
//!   interface as the icons do; GWToolbox's stays the same
//!   device px), shrunk to fit the icon's width.
//!
//! The text ([`Format::text`]: `skill_cooldown_to_string`,
//! `UptimeToString`): nothing at 0 or over the cap (30 min on the bar,
//! `only_under_seconds` on the monitor); whole seconds at or above the
//! decimal threshold — rounded up by adding a second, then truncated, so
//! exactly 1000 ms reads "2", as GWToolbox's does — and one decimal below
//! it (`%.1f` of a `float` quotient on the bar, a `double` one on the
//! monitor).
//!
//! Eden's divergences, recorded: Eden draws text with the client's bitmap
//! faces, so a size is the face size step whose line height is nearest the
//! one whose digits are as tall as GWToolbox's (its size is Fremont's
//! `ascent − descent`, a digit 0.58 of it; a client face's digit is 0.61 of its
//! line) ([`StepCache`]; past the authored steps the client's own 15 %
//! magnification), and "shrunk to fit" is a smaller step; the monitor's
//! colours are settable (its "Text color",
//! "Text shadow", "Effect duration background", drawn as `DrawTextOverlay`),
//! as is its text size. The bar's effect
//! bars (`display_effect_monitor`) are `crate::game::skillbar_effects`.
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Widgets/SkillbarWidget.{h,cpp}` and
//! `EffectsMonitorWidget.{h,cpp}`.

use std::cell::Cell;

use eden_client::options::TimerPrefs;
use eden_client::qol::colour::{self, SkillColours};

use crate::game::text::{self, LayoutFlags, TextRequest, effect};
use crate::game::tree::control::FrameView;
use crate::game::ui_art::RichText;
use crate::game::{DrawList, Rect, Resources, UiScale, Unit, skin};

/// Milliseconds per second.
const MS_PER_SECOND: u32 = 1000;
/// `skill_cooldown_to_string`: no text past 30 minutes.
pub const SKILL_MAX_MS: u32 = 1_800_000;
/// Set in a decimal text's band generation, so `0.5` and `5` differ.
const DECIMAL_KEY: u32 = 0x8000_0000;

/// `color_long`, `ARGB(50, 0, 255, 0)`, as RGBA.
pub const LONG: [u8; 4] = [0, 0xff, 0, 50];
/// `color_medium`, `ARGB(50, 255, 255, 0)`.
pub const MEDIUM: [u8; 4] = [0xff, 0xff, 0, 50];
/// `color_short`, `ARGB(80, 255, 0, 0)`.
pub const SHORT: [u8; 4] = [0xff, 0, 0, 80];
/// `color_border`, `ARGB(100, 255, 255, 255)`.
pub const BORDER: [u8; 4] = [0xff, 0xff, 0xff, 100];
/// `color_text_recharge` / `color_text_effects`: white.
const TEXT: [u8; 4] = [0xff; 4];
/// `EffectsMonitorWidget`'s `color_background`, `ARGB(128, 0, 0, 0)`.
pub const EFFECT_BACKGROUND: [u8; 4] = [0, 0, 0, 128];
/// `font_recharge`, never past the slot's width: its default 64 is clamped
/// to `FontLoader::text_size_max` = `FontSize::widget_large` = 48 on load
/// (`SkillbarWidget::LoadSettings`, `Utils/FontLoader.h`).
const SKILL_TEXT_PX: f32 = 48.0;
/// `EffectsMonitorWidget`'s `font_effects` range, px (`LoadSettings` 364:
/// `std::clamp(font_effects, 16.f, 48.f)`; its default 18 is
/// `eden_client::qol::text_size::EFFECTS_DEFAULT`).
const EFFECT_TEXT_PX_RANGE: [u32; 2] = [16, 48];
/// An `ImGui` font size is the TTF's `ascent − descent`; GWToolbox's
/// `Font.ttf` (Fremont: hhea 965 / −261) draws a `5` 712 units tall (glyf
/// bbox −17..695), so its digits are this fraction of the size.
const GWTB_DIGIT_PER_SIZE: f32 = 712.0 / 1226.0;
/// A client face's digit ink over its line height (a `5` is 31 px on a ~50 px
/// face, `45` 11 px on an 18 px face).
const GAME_DIGIT_PER_LINE: f32 = 0.61;
/// GWToolbox's size → the client line height whose digits are as tall (also
/// `crate::game::text_size`'s).
pub(in crate::game) const LINE_PER_GWTB_SIZE: f32 = GWTB_DIGIT_PER_SIZE / GAME_DIGIT_PER_LINE;
/// The space left and right of the monitor's digits in their box, device px
/// at the Normal interface size (GWToolbox's box has none; its font's own
/// side bearings are about this).
const EFFECT_PAD_PX: f32 = 2.0;
/// The largest step offset tried: the client's magnification runs on past
/// the authored sizes (`1 + 0.15 × overflow`).
const MAX_EXTRA_STEPS: i32 = 16;

/// A countdown's text rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// Decimals below this many ms.
    pub decimal_ms: u32,
    /// Whole seconds rounded up.
    pub round_up: bool,
    /// No text past this many ms.
    pub max_ms: u32,
    /// The decimal's quotient in `double` (the monitor), else `float`.
    pub double: bool,
    /// The text size, GWToolbox px (`font_recharge`,
    /// `font_effects`).
    pub text_px: u32,
}

impl Format {
    /// The skill bar's, when its countdown is on.
    #[must_use]
    pub const fn skill(p: &TimerPrefs) -> Option<Self> {
        if !p.skill_recharge {
            return None;
        }
        Some(Self {
            decimal_ms: p.skill_decimal_ms,
            round_up: p.skill_round_up,
            max_ms: SKILL_MAX_MS,
            double: false,
            text_px: p.skill_text_px,
        })
    }

    /// The effect monitor's, when its countdown is on.
    #[must_use]
    pub const fn effect(p: &TimerPrefs) -> Option<Self> {
        if !p.effect_durations {
            return None;
        }
        Some(Self {
            decimal_ms: p.effect_decimal_ms,
            round_up: p.effect_round_up,
            max_ms: p.effect_max_seconds.saturating_mul(MS_PER_SECOND),
            double: true,
            text_px: p.effect_text_px,
        })
    }

    /// The text for `ms` left, and the band generation that changes with
    /// it; `None` for no text.
    #[must_use]
    pub fn text(self, ms: u32) -> Option<(String, u32)> {
        if ms == 0 || ms > self.max_ms {
            return None;
        }
        if ms >= self.decimal_ms {
            let up = if self.round_up { MS_PER_SECOND } else { 0 };
            #[allow(clippy::integer_division, reason = "whole seconds")]
            let whole = ms.saturating_add(up) / MS_PER_SECOND;
            return Some((whole.to_string(), whole));
        }
        let seconds = if self.double {
            f64::from(ms) / f64::from(MS_PER_SECOND)
        } else {
            #[allow(
                clippy::cast_precision_loss,
                reason = "the float quotient is the point"
            )]
            let s = ms as f32 / MS_PER_SECOND as f32;
            f64::from(s)
        };
        let s = format!("{seconds:.1}");
        let tenths = s
            .chars()
            .filter_map(|c| c.to_digit(10))
            .fold(0u32, |k, d| k.saturating_mul(10).saturating_add(d));
        Some((s, tenths | DECIMAL_KEY))
    }
}

/// Seconds as whole ms (truncated; `+INF` and past `u32` saturate).
#[must_use]
pub fn ms_of(seconds: f32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "saturating float to int"
    )]
    let ms = (seconds.max(0.0) * 1000.0) as u32;
    ms
}

/// `SkillbarWidget::UptimeToColor`: `color_long` above `medium_ms`, fading
/// to `color_medium` down to `short_ms`, then to `color_short` towards 0;
/// clear at 0. The three colours are the prefs'
/// (`colours`; [`LONG`], [`MEDIUM`], [`SHORT`] their defaults).
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "thresholds are below 2^24")]
pub fn uptime_colour(ms: u32, medium_ms: u32, short_ms: u32, colours: &SkillColours) -> [u8; 4] {
    let [long, medium, short] = [colours.long, colours.medium, colours.short].map(colour::rgba);
    if ms > medium_ms {
        return long;
    }
    if ms > short_ms {
        let diff = medium_ms.saturating_sub(short_ms) as f32;
        let fraction = 1.0 - medium_ms.saturating_sub(ms) as f32 / diff;
        return mix(medium, long, fraction);
    }
    if ms > 0 {
        let fraction = ms as f32 / short_ms.max(1) as f32;
        return mix(short, medium, fraction);
    }
    [0; 4]
}

/// `(1 − f)·new + f·old` per channel, truncated (`static_cast<int>`).
fn mix(new: [u8; 4], old: [u8; 4], f: f32) -> [u8; 4] {
    let mut out = [0u8; 4];
    for ((o, n), d) in out.iter_mut().zip(new).zip(old) {
        let v = (1.0 - f) * f32::from(n) + f * f32::from(d);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255"
        )]
        let byte = v.clamp(0.0, 255.0) as u8;
        *o = byte;
    }
    out
}

/// A 1-device-pixel outline round `rect` (`ImGui` `AddRect`).
pub fn draw_border(out: &mut DrawList, rect: Rect, scale: &UiScale, colour: [u8; 4]) {
    let px = 1.0 / scale.px_per_unit.max(f32::EPSILON);
    for edge in [
        Rect::new(rect.x, rect.y, rect.w, px),
        Rect::new(rect.x, rect.bottom() - px, rect.w, px),
        Rect::new(rect.x, rect.y + px, px, (rect.h - 2.0 * px).max(0.0)),
        Rect::new(
            rect.right() - px,
            rect.y + px,
            px,
            (rect.h - 2.0 * px).max(0.0),
        ),
    ] {
        skin::solid(out, edge, scale, colour);
    }
}

/// The step offset a countdown's text is drawn at, remembered for the
/// scale and size it was picked for (the pick measures the text up to
/// `MAX_EXTRA_STEPS` times).
#[derive(Clone, Debug, Default)]
pub struct StepCache(Cell<Option<(StepKey, i32)>>);

/// What a [`StepCache`] pick depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StepKey {
    px_per_unit: u32,
    step: i32,
    language: u32,
    target: u32,
}

impl StepCache {
    /// The offset whose line height is nearest `target` frame units.
    #[allow(clippy::arithmetic_side_effects, reason = "small text-step offsets")]
    pub(in crate::game) fn pick(
        &self,
        res: &mut Resources,
        req: &TextRequest<'_>,
        scale: &UiScale,
        target: Unit,
    ) -> i32 {
        let key = StepKey {
            px_per_unit: scale.px_per_unit.to_bits(),
            step: scale.text_step(),
            language: scale.inputs.language,
            target: target.to_bits(),
        };
        if let Some((k, offset)) = self.0.get()
            && k == key
        {
            return offset;
        }
        let mut best = (0, f32::INFINITY);
        for offset in (-key.step.max(0))..=MAX_EXTRA_STEPS {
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
pub(in crate::game) fn stepped(scale: &UiScale, offset: i32) -> UiScale {
    let mut s = *scale;
    s.inputs.text_adjust = s.inputs.text_adjust.saturating_add(offset);
    s
}

/// One line of countdown text in `rect`.
fn request<'a>(
    view: &FrameView<'_>,
    text: &'a RichText,
    rect: Rect,
    extra: u32,
    flags: u32,
    generation: u32,
) -> TextRequest<'a> {
    TextRequest {
        text,
        rect,
        style: text::DEFAULT_STYLE,
        extra_effects: extra,
        colour: Some(TEXT),
        flags: LayoutFlags(flags | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    }
}

/// A skill countdown to draw: its text (and band generation) and the
/// "Text size" setting (`font_recharge`, device px).
#[derive(Clone, Copy, Debug)]
pub struct SkillText<'a> {
    /// [`Format::text`]'s.
    pub label: &'a (String, u32),
    /// `font_recharge`.
    pub px: u32,
    /// `color_text_recharge`.
    pub colours: [u8; 4],
    /// `color_text_outline` (alpha 0: none).
    pub outline: [u8; 4],
}

/// The skill bar's countdown: the label centred on the slot `icon`, its
/// size `min(font_recharge, slot width)` (`SkillbarWidget::Draw`), its
/// digits as tall as GWToolbox's at that size (`LINE_PER_GWTB_SIZE`).
#[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
pub fn draw_skill(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    icon: Rect,
    text: &SkillText<'_>,
    cache: &StepCache,
) {
    let scale = view.scale;
    let label = text.label;
    let rich = RichText::from_text(&label.0);
    let flags = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;
    let req = request(view, &rich, icon, 0, flags, label.1);
    // **OURS**: size 0 draws nothing (`ImGui::PushFont` with 0 keeps the
    // current size; that size is not Eden's to know).
    if text.px == 0 {
        return;
    }
    let px = (text.px as f32).min(SKILL_TEXT_PX);
    let size = (px / scale.px_per_unit.max(f32::EPSILON)).min(icon.w);
    let target = size * LINE_PER_GWTB_SIZE;
    let s = stepped(scale, cache.pick(res, &req, scale, target));
    // `DrawTextWithOutline` (`ImGuiAddons.cpp`
    // 816–828) while the outline has alpha: four copies 1 px left, right,
    // up and down, then the text.
    let one = 1.0 / scale.px_per_unit.max(f32::EPSILON);
    let offsets: &[[f32; 2]] = if text.outline[3] == 0 {
        &[]
    } else {
        &[[-one, 0.0], [one, 0.0], [0.0, -one], [0.0, one]]
    };
    out.with_clip(text::client_clip(view), |l| {
        for &[dx, dy] in offsets {
            let r = Rect::new(icon.x + dx, icon.y + dy, icon.w, icon.h);
            let copy = TextRequest {
                rect: r,
                colour: Some(text.outline),
                ..request(view, &rich, r, 0, flags, label.1)
            };
            let _ = text::text(l, res, &copy, &s);
        }
        let req = TextRequest {
            colour: Some(text.colours),
            ..req
        };
        let _ = text::text(l, res, &req, &s);
    });
}

/// A `DrawTextOverlay`'s three colours as RGBA
/// (`BountyKillTrackerWidget::Settings` `color_text`, `color_text_shadow`,
/// `color_background`): the box and the shadow are drawn only while their
/// alpha is not 0, the shadow one device pixel right and down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverlayColours {
    /// `color_text`.
    pub text: [u8; 4],
    /// `color_text_shadow`.
    pub shadow: [u8; 4],
    /// `color_background`.
    pub background: [u8; 4],
}

/// A text's box: `ink` ([`text::drawn_ink`]) with `pad` left and right of it,
/// `line` high round its caps, to the whole glyph texel `texel`.
fn ink_box(ink: Rect, pad: Unit, line: Unit, texel: Unit) -> Rect {
    let above = to_texel((line - ink.h) * 0.5, texel).max(0.0);
    Rect::new(
        ink.x - pad,
        ink.y - above,
        ink.w + 2.0 * pad,
        ink.h + 2.0 * above,
    )
}

/// `v` down to a whole `texel`, so a text moved by it lands on the glyph grid
/// as before.
fn to_texel(v: Unit, texel: Unit) -> Unit {
    if texel <= 0.0 {
        return v;
    }
    (v / texel + 1.0e-3).floor() * texel
}

/// The effect monitor's countdown: `label` at the bottom-right of `icon`
/// over its box, `text_px` device px tall (`font_effects`;
/// 18 by default), a smaller step while its box is wider than the icon. `colours`
/// `None` is the monitor's fixed look (white, the text's own shadow,
/// [`EFFECT_BACKGROUND`]); the bounty counter's are set.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::too_many_arguments,
    reason = "small text-step offsets, floored; a pixel size up to 48; the draw's inputs"
)]
pub fn draw_effect(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    icon: Rect,
    label: &(String, u32),
    text_px: u32,
    colours: Option<&OverlayColours>,
    cache: &StepCache,
) {
    let scale = view.scale;
    let rich = RichText::from_text(&label.0);
    let probe = request(view, &rich, icon, effect::SHADOW, 0, label.1);
    // `std::clamp(font_effects, 16, 48)` (`EffectsMonitorWidget.cpp` 364).
    let px = text_px.clamp(EFFECT_TEXT_PX_RANGE[0], EFFECT_TEXT_PX_RANGE[1]) as f32;
    // The size at the Normal interface size, grown with the interface as the
    // icons it sits on (`chrome`); GWToolbox's stays the same device px at
    // every size, so it shrank against a growing icon (Eden's choice).
    let target = px * scale.chrome / scale.px_per_unit.max(f32::EPSILON) * LINE_PER_GWTB_SIZE;
    let mut offset = cache.pick(res, &probe, scale, target);
    let floor = -scale.text_step().max(0);
    let texel = scale.font_unit;
    let pad = (EFFECT_PAD_PX * scale.chrome).round() * texel;
    // The box of the digits drawn at the icon's corner, `None` without a face.
    let placed = |res: &mut Resources, offset: i32| {
        let s = stepped(scale, offset);
        let line = text::measure(res, &probe, &s)[1];
        Some(ink_box(text::drawn_ink(res, &probe, &s)?, pad, line, texel))
    };
    let mut drawn = placed(res, offset);
    while drawn.is_some_and(|b| b.w > icon.w) && offset > floor {
        offset -= 1;
        drawn = placed(res, offset);
    }
    let Some(drawn) = drawn else {
        return;
    };
    // Box and text move together, by whole texels, into the lower right.
    let by = [
        to_texel(icon.right() - drawn.right(), texel),
        to_texel(icon.bottom() - drawn.bottom(), texel),
    ];
    let at = drawn.translate(by);
    let line = icon.translate(by);
    let s = stepped(scale, offset);
    let Some(colours) = colours else {
        skin::solid(out, at, scale, EFFECT_BACKGROUND);
        let req = request(view, &rich, line, effect::SHADOW, 0, label.1);
        out.with_clip(text::client_clip(view), |l| {
            let _ = text::text(l, res, &req, &s);
        });
        return;
    };
    // `DrawTextOverlay`: the box, the shadow at +1 px, the text.
    if colours.background[3] != 0 {
        skin::solid(out, at, scale, colours.background);
    }
    let one = 1.0 / scale.px_per_unit.max(f32::EPSILON);
    out.with_clip(text::client_clip(view), |l| {
        if colours.shadow[3] != 0 {
            let r = line.translate([one, one]);
            let shadow = TextRequest {
                colour: Some(colours.shadow),
                ..request(view, &rich, r, 0, 0, label.1)
            };
            let _ = text::text(l, res, &shadow, &s);
        }
        let req = TextRequest {
            colour: Some(colours.text),
            ..request(view, &rich, line, 0, 0, label.1)
        };
        let _ = text::text(l, res, &req, &s);
    });
}

#[cfg(test)]
mod tests;
