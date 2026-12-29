//! One slot: the icon and the effects drawn over it in
//! layer order.
//!
//! The slot owns no skill state: it draws a [`SlotModel`] the bar computes
//! from `eden_client::skillbar` each sync, plus the one piece of local
//! animation state kept here — the recharge sweep's clock
//! ([`RechargeClock`]), advanced by the frame delta.
//!
//! Art, layer by layer (all the archive file ids):
//!
//! - icon: the skill icon in border cell 0 / 1 of [`art::FRAMES`]; empty = [`art::EMPTY`]
//! - layer 1: requirements failed + badges — [`art::FAILED`], [`art::LINK_PROVIDED`],
//!   [`art::LINK_REQUIRED`], [`art::WEAPON`]
//! - layer 3: adrenaline charge, 16-frame loop — [`art::CHARGE`] (op `0xD`)
//! - layer 4: recharge wedge — solid `0xA0000000`
//! - layer 5: drop target — [`art::TARGETTED`]
//! - layer 6: pending, 16-frame loop at 16 fps — [`art::PENDING`] (op `0xE`)
//! - layer 7: ready — [`art::READY`] (op `0xE`)
//! - layer 8 / 9: AI disabled / prioritised (hero) — [`art::HERO`] cells 3 / 1
//! - layer 11: inaccessible — [`art::INACCESSIBLE`], tint `0x80FFFFFF`
//! - layer 13: hover — [`art::HOVER`] (op `0xE`)
//! - darkener: picker && a skills window is open — solid `0xA0000000`
//! - over all: GWToolbox's duration paint, border and recharge countdown ([`SlotOverlay`],
//!   `super::super::widgets::countdown`)
//!
//! The icon material's blend program is drawn as layers — the icon over black, then the border (see
//! [`draw_skill_icon`]); Assumed: with a model alpha below 1 Eden fades the three layers, the
//! client the one composite. ⚠ **Pending**: the desaturating material for the darkened icon; the
//! key badge's image.
//!
//! Source: [`SlotOverlay`] is transcribed from GWToolbox++ `SkillbarWidget` (see
//! `super::super::widgets::countdown`).

use eden_client::skillbar::view::{
    EffectInputs, Effects, NO_COMBO, NO_WEAPON, RechargeClock, RechargePair, Stipulations,
    choose_effects,
};

use super::super::skin::{self, ImageCell};
use super::super::tree::{control::Control, control::FrameView, input::FrameEvent, input::Notify};
use super::super::widgets::countdown::{self, Format, StepCache};
use super::super::{Blend, DrawList, Rect, Resources, TextureRef, UiScale, Unit, WHITE};
use super::wedge;

/// The slot's art.
pub mod art {
    /// `sm_framesTexture`: 256 × 256, 4 × 3 cells of 56.
    pub const FRAMES: u32 = 265_556;
    /// The empty-skill icon.
    pub const EMPTY: u32 = 265_559;
    /// The adrenaline charge loop (64 cells of 256, 16 frames).
    pub const CHARGE: u32 = 143_772;
    /// Inaccessible.
    pub const INACCESSIBLE: u32 = 122_685;
    /// Hover.
    pub const HOVER: u32 = 144_753;
    /// The pending loop (64 cells of 256, 16 frames).
    pub const PENDING: u32 = 143_774;
    /// The hero image list (32 cells of 64, 4).
    pub const HERO: u32 = 157_942;
    /// Ready.
    pub const READY: u32 = 143_776;
    /// Requirements failed.
    pub const FAILED: u32 = 158_162;
    /// The provided combo link (32 cells of 128 × 64, 6).
    pub const LINK_PROVIDED: u32 = 164_476;
    /// The required combo link (32 cells of 128 × 64, 6).
    pub const LINK_REQUIRED: u32 = 164_477;
    /// The required weapon (21 × 64 cells of 128 × 128, 9).
    pub const WEAPON: u32 = 158_160;
    /// The drop-target highlight.
    pub const TARGETTED: u32 = 265_562;
    /// The keyboard key badges, `1`-`9`, `10` (the `0` key) and
    /// F1-F12 (22 cells of 24 in a 128 × 128 sheet).
    pub const KEY_BADGES: u32 = 143_032;
}

/// The border atlas: cell side and sheet.
const FRAME_CELL: [u32; 2] = [56, 56];
/// The 256 × 256 border sheet.
const FRAME_SHEET: [u32; 2] = [256, 256];
/// The 16-frame loops' cells (64 of 256).
const LOOP_CELL: [u32; 2] = [64, 64];
/// The loops' sheet.
const LOOP_SHEET: [u32; 2] = [256, 256];
/// Frames in a loop.
const LOOP_FRAMES: f32 = 16.0;
/// A loop's rate: one frame every 0.0625 s.
const LOOP_FPS: f32 = 16.0;
/// The hero image list's cells.
const HERO_CELL: [u32; 2] = [32, 32];
/// Its sheet.
const HERO_SHEET: [u32; 2] = [64, 64];
/// Hero image: prioritised.
const HERO_PRIORITIZED: u32 = 1;
/// Hero image: AI disabled.
const HERO_AI_DISABLED: u32 = 3;
/// The combo-link lists' cells.
const LINK_CELL: [u32; 2] = [32, 32];
/// Their sheet.
const LINK_SHEET: [u32; 2] = [128, 64];
/// The one image of the drop-target highlight, of the lock and of the failed
/// requirements: 56 × 56 of a 64 × 64 sheet, over the whole icon. The rest of
/// the sheet is empty.
const COVER_CELL: [u32; 2] = [56, 56];
/// See [`COVER_CELL`].
const COVER_SHEET: [u32; 2] = [64, 64];
/// The key badges' cells.
const KEY_BADGE_CELL: [u32; 2] = [24, 24];
/// The badge's largest side, units (its native size).
const KEY_BADGE_SIDE: Unit = 24.0;
/// Their sheet.
const KEY_BADGE_SHEET: [u32; 2] = [128, 128];
/// The weapon list's cells.
const WEAPON_CELL: [u32; 2] = [21, 64];
/// Its sheet.
const WEAPON_SHEET: [u32; 2] = [128, 128];
/// The provided-link image per `kind` (`0→3, 1→0, 2→1, 3→2, 4→4, 5→5`).
const LINK_PROVIDED_CELL: [u32; 6] = [3, 0, 1, 2, 4, 5];
/// The required-link image per `link` (`0→3, 1→0, 2→1, 3→2, 4→4`).
const LINK_REQUIRED_CELL: [u32; 5] = [3, 0, 1, 2, 4];
/// The weapon image per badge (`0→3, 1→0, 2→4, 3→2, 4→5, 5→7, 6→8, 7→6, 8→1`).
const WEAPON_CELLS: [u32; 9] = [3, 0, 4, 2, 5, 7, 8, 6, 1];
/// Badge extents as fractions of the icon (the client's placement): links 4/7.
const LINK_FRACTION: Unit = 4.0 / 7.0;
/// The weapon badge: 3/8 wide, 8/7 tall (overhanging the bottom).
const WEAPON_FRACTION: [Unit; 2] = [3.0 / 8.0, 8.0 / 7.0];
/// The icon texture's inset on each side (UV0 `1/16 .. 15/16`).
const ICON_UV_INSET: f32 = 1.0 / 16.0;
/// Inaccessible's tint, RGBA.
const INACCESSIBLE_TINT: [u8; 4] = [255, 255, 255, 0x80];
/// The darkener, RGBA.
pub const DARKENER: [u8; 4] = [0, 0, 0, 0xA0];
/// Opaque white: art drawn untinted.
const WHITE_TINT: [u8; 4] = [255; 4];

/// What a slot draws this frame, computed by the bar from the client state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per overlay, as the slot keeps them"
)]
pub struct SlotModel {
    /// The icon file id; `None` = the empty slot.
    pub icon: Option<u32>,
    /// Border cell: 0 normal, 1 elite.
    pub border_cell: u32,
    /// The displayed-effects choice's inputs but the sweep, which the slot owns.
    pub inputs: EffectInputs,
    /// The charge fill `have / need`, while shown.
    pub charge_ratio: f32,
    /// The stipulation badges, when they apply.
    pub stipulations: Option<Stipulations>,
    /// Hero: this slot is prioritised.
    pub prioritized: bool,
    /// Hero: this slot's AI is disabled.
    pub ai_disabled: bool,
    /// Picker && a skills window is open.
    pub darkened: bool,
    /// Not a picker: hover draws while this slot has the mouse.
    /// A picker's hover is the bar's ([`SkillSlot::set_bar_focus`]).
    pub hover_allowed: bool,
    /// A drag over the slot would be accepted.
    pub drop_target: bool,
    /// The key badge's cell of [`art::KEY_BADGES`] (the key bound to
    /// the slot's skill use), on a casting slot of the controlled agent's bar.
    pub key_badge: Option<u32>,
}

/// GWToolbox's `SkillbarWidget` over a slot (an Eden feature, not client
/// behaviour; `super::super::widgets::countdown`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotOverlay {
    /// The widget is shown: the border, and the recharge countdown in this
    /// format.
    pub recharge: Option<Format>,
    /// `display_skill_overlay`: the fill's colour now (by the time left on
    /// the player's effect of this skill).
    pub paint: Option<[u8; 4]>,
    /// `font_recharge`: the countdown's text size, device px.
    pub text_px: u32,
    /// The bar's colours.
    pub colours: eden_client::qol::colour::SkillColours,
}

impl SlotOverlay {
    /// The overlay `prefs` ask for, with `uptime_ms` left on the player's
    /// own effect of the slot's skill (0 for none).
    #[must_use]
    pub fn from_prefs(prefs: &eden_client::options::TimerPrefs, uptime_ms: u32) -> Self {
        Self {
            recharge: Format::skill(prefs),
            paint: prefs.skill_paint.then(|| {
                countdown::uptime_colour(
                    uptime_ms,
                    prefs.medium_ms,
                    prefs.short_ms,
                    &prefs.skill_colours,
                )
            }),
            text_px: prefs.skill_text_px,
            colours: prefs.skill_colours,
        }
    }
}

/// A slot frame's control.
#[derive(Debug)]
pub struct SkillSlot {
    /// The slot's hotkey.
    pub hot_key: u8,
    model: SlotModel,
    clock: Option<RechargeClock>,
    /// Seconds since the slot was built: the loops' clock.
    time: f32,
    overlay: SlotOverlay,
    steps: StepCache,
    /// A picker bar has the mouse ([`Self::set_bar_focus`]).
    bar_focus: bool,
}

impl SkillSlot {
    /// Slot `hot_key`, empty.
    #[must_use]
    pub fn new(hot_key: u8) -> Self {
        Self {
            hot_key,
            model: SlotModel::default(),
            clock: None,
            time: 0.0,
            overlay: SlotOverlay::default(),
            steps: StepCache::default(),
            bar_focus: false,
        }
    }

    /// GWToolbox's overlay ([`SlotOverlay`]).
    pub fn set_overlay(&mut self, overlay: SlotOverlay) {
        self.overlay = overlay;
    }

    /// A picker slot's hover: the new mouse focus is the bar or inside it, with
    /// no skill test — every slot of a picker bar lights while the pointer is
    /// over any of it. `true` when it changed.
    pub fn set_bar_focus(&mut self, focus: bool) -> bool {
        let changed = self.bar_focus != focus;
        self.bar_focus = focus;
        changed
    }

    /// GWToolbox's overlay over the drawn slot: the paint, the border, the
    /// recharge left while a sweep runs.
    fn draw_overlay(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(format) = self.overlay.recharge else {
            return;
        };
        if let Some(colour) = self.overlay.paint.filter(|c| c[3] != 0) {
            skin::solid(out, view.rect, view.scale, colour);
        }
        let colours = &self.overlay.colours;
        let rgba = eden_client::qol::colour::rgba;
        countdown::draw_border(out, view.rect, view.scale, rgba(colours.border));
        if let Some(label) = self
            .clock
            .and_then(|c| format.text(countdown::ms_of(c.remaining())))
        {
            let size = countdown::SkillText {
                label: &label,
                px: self.overlay.text_px,
                colours: rgba(colours.text),
                outline: rgba(colours.outline),
            };
            countdown::draw_skill(out, res, view, view.rect, &size, &self.steps);
        }
    }

    /// The model drawn now.
    #[must_use]
    pub const fn model(&self) -> &SlotModel {
        &self.model
    }

    /// Replaces the model.
    pub fn set_model(&mut self, model: SlotModel) {
        self.model = model;
    }

    /// (Re)seats the sweep with a `{remaining, total}` pair, or removes it when
    /// nothing remains.
    pub fn set_recharge(&mut self, pair: RechargePair) {
        self.clock = RechargeClock::start(pair);
    }

    /// Whether a sweep is running (`effects.recharge` input).
    #[must_use]
    pub const fn recharging(&self) -> bool {
        self.clock.is_some()
    }

    /// Advances the loops and the sweep by `dt` seconds. `true` when the
    /// sweep finished now (the bar re-chooses the effects).
    pub fn advance(&mut self, dt: f32) -> bool {
        self.time += dt;
        if let Some(clock) = self.clock.as_mut()
            && !clock.advance(dt)
        {
            self.clock = None;
            return true;
        }
        false
    }

    /// The displayed-effects choice now: the model's inputs with the sweep's
    /// state (a finished sweep is what lets ready appear).
    #[must_use]
    pub const fn effects(&self) -> Effects {
        let mut i = self.model.inputs;
        i.recharging = self.clock.is_some();
        choose_effects(i)
    }

    /// The sweep's elapsed fraction, while one runs.
    #[must_use]
    pub fn sweep_fraction(&self) -> Option<f32> {
        self.clock.map(|c| c.fraction())
    }

    /// The loop frame at the slot's clock.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative frame count below 16"
    )]
    fn loop_frame(&self) -> u32 {
        ((self.time * LOOP_FPS).max(0.0) % LOOP_FRAMES) as u32
    }
}

impl Control for SkillSlot {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_slot(self, view.rect, view.hovered, out, res, view.scale);
        self.draw_overlay(view, out, res);
    }

    /// Fire on press: a primary press is the slot's activation; the bar maps
    /// it to the slot use (`eden_client::skillbar::press`).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) => Some(Notify::Activated(view.id)),
            _ => None,
        }
    }

    fn kind(&self) -> &'static str {
        "SkillSlot"
    }
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "every caller hands it to skin::image's Option"
)]
fn cell(index: u32, cell: [u32; 2], sheet: [u32; 2]) -> Option<ImageCell> {
    Some(ImageCell { index, cell, sheet })
}

/// The key badge's rect: its native size (24 units a side, no larger than the
/// slot), placed in the slot's bottom-right corner.
fn key_badge_rect(slot: Rect) -> Rect {
    let side = |v: Unit| v.min(KEY_BADGE_SIDE);
    let (w, h) = (side(slot.w), side(slot.h));
    Rect::new(slot.right() - w, slot.bottom() - h, w, h)
}

/// Draws one slot in layer order.
#[allow(clippy::too_many_lines, reason = "one layer per block, in draw order")]
fn draw_slot(
    slot: &SkillSlot,
    rect: Rect,
    hovered: bool,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    let m = &slot.model;
    draw_icon(m, rect, out, res, scale);
    if let Some(s) = m.stipulations {
        draw_stipulations(&s, rect, out, res, scale);
    }
    let e = slot.effects();
    if e.charge {
        draw_charge(m.charge_ratio, slot.loop_frame(), rect, out, res, scale);
    }
    if e.recharge
        && let Some(f) = slot.sweep_fraction()
    {
        out.push_mesh(wedge::wedge(scale.to_device(rect), f), Blend::Alpha);
    }
    if m.drop_target {
        skin::image(
            out,
            res,
            art::TARGETTED,
            cell(0, COVER_CELL, COVER_SHEET),
            rect,
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    }
    if e.pending {
        let frame = cell(slot.loop_frame(), LOOP_CELL, LOOP_SHEET);
        skin::image(
            out,
            res,
            art::PENDING,
            frame,
            rect,
            scale,
            WHITE_TINT,
            Blend::Mod2x,
        );
    }
    if e.ready {
        skin::image(
            out,
            res,
            art::READY,
            None,
            rect,
            scale,
            WHITE_TINT,
            Blend::Mod2x,
        );
    }
    let hero = |out: &mut DrawList, res: &mut Resources, index| {
        let c = cell(index, HERO_CELL, HERO_SHEET);
        skin::image(
            out,
            res,
            art::HERO,
            c,
            rect,
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    };
    if m.ai_disabled {
        hero(out, res, HERO_AI_DISABLED);
    }
    if m.prioritized {
        hero(out, res, HERO_PRIORITIZED);
    }
    if let Some(index) = m.key_badge {
        skin::image(
            out,
            res,
            art::KEY_BADGES,
            cell(index, KEY_BADGE_CELL, KEY_BADGE_SHEET),
            key_badge_rect(rect),
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    }
    if e.inaccessible {
        draw_inaccessible(rect, out, res, scale);
    }
    // A picker lights with its bar, skill or not (`set_bar_focus`).
    let picker_hover = !m.hover_allowed && slot.bar_focus;
    if (hovered && m.hover_allowed && m.icon.is_some()) || picker_hover {
        skin::image(
            out,
            res,
            art::HOVER,
            None,
            rect,
            scale,
            WHITE_TINT,
            Blend::Mod2x,
        );
    }
    if m.darkened {
        skin::solid(out, rect, scale, DARKENER);
    }
}

/// The icon and its border cell.
pub(in crate::game) fn draw_icon(
    m: &SlotModel,
    rect: Rect,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    draw_skill_icon(m.icon, m.border_cell, rect, WHITE_TINT, out, res, scale);
}

/// The icon-plus-border quad: the skill icon
/// ([`art::EMPTY`] for none) and border cell `border_cell` of [`art::FRAMES`],
/// tinted `tint` (the frame alpha in its fourth byte). The effect monitors draw
/// the same.
pub fn draw_skill_icon(
    icon: Option<u32>,
    border_cell: u32,
    rect: Rect,
    tint: [u8; 4],
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    for (tex, uv, colour) in skill_icon_layers(icon, border_cell, tint, res)
        .into_iter()
        .flatten()
    {
        out.push_quad(scale.to_device(rect), uv, tex, colour, Blend::Alpha);
    }
}

/// The lock over the icon in `rect` of a skill that is not accessible here.
pub fn draw_inaccessible(rect: Rect, out: &mut DrawList, res: &mut Resources, scale: &UiScale) {
    skin::image(
        out,
        res,
        art::INACCESSIBLE,
        cell(0, COVER_CELL, COVER_SHEET),
        rect,
        scale,
        INACCESSIBLE_TINT,
        Blend::Alpha,
    );
}

/// The border cell of an elite skill ([`SlotModel::border_cell`]).
pub const BORDER_ELITE: u32 = 1;

/// One quad of [`skill_icon_layers`]: the texture, `[u0, v0, u1, v1]` and
/// the straight RGBA colour.
pub type IconLayer = (TextureRef, [f32; 4], [u8; 4]);

/// [`draw_skill_icon`]'s quads over one rect, bottom first, all op 7
/// (alpha); `None` where the art is not available. For a caller that draws
/// quads of its own (the world map's sprites).
pub fn skill_icon_layers(
    icon: Option<u32>,
    border_cell: u32,
    tint: [u8; 4],
    res: &mut Resources,
) -> [Option<IconLayer>; 3] {
    let icon = icon.unwrap_or(art::EMPTY);
    // The icon over black, the border over that, the whole at the model's
    // alpha. Black first, then the icon at its alpha, then the border.
    let (lo, hi) = (ICON_UV_INSET, 1.0 - ICON_UV_INSET);
    let (offset, extent) = ImageCell {
        index: border_cell,
        cell: FRAME_CELL,
        sheet: FRAME_SHEET,
    }
    .texels();
    [
        Some((WHITE, [0.5; 4], [0, 0, 0, tint[3]])),
        res.image(icon)
            .map(|(tex, _)| (tex, [lo, lo, hi, hi], tint)),
        res.image(art::FRAMES)
            .map(|(tex, _)| (tex, skin::image_uv(offset, extent, FRAME_SHEET), tint)),
    ]
}

/// The charge: two images of the current loop frame at op `0xD` (Multiply),
/// split at `ratio` of the height from the bottom. The lower (charged) part
/// samples the cell's first `ratio` of its rows from its top; the upper part
/// samples one row, the cell's top, stretched. The blink (a timed flash which
/// draws the whole slot as the upper part) is `Pending`.
fn draw_charge(
    ratio: f32,
    frame: u32,
    rect: Rect,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    let Some((tex, _)) = res.image(art::CHARGE) else {
        return;
    };
    let ratio = ratio.clamp(0.0, 1.0);
    let fill = rect.h * ratio;
    let Some(c) = cell(frame, LOOP_CELL, LOOP_SHEET) else {
        return;
    };
    let (offset, extent) = c.texels();
    let [u0, v0, u1, v1] = skin::image_uv(offset, extent, LOOP_SHEET);
    let upper = Rect::new(rect.x, rect.y, rect.w, rect.h - fill);
    let charged = Rect::new(rect.x, rect.bottom() - fill, rect.w, fill);
    for (part, uv) in [
        (upper, [u0, v0, u1, v0]),
        (charged, [u0, v0, u1, v0 + (v1 - v0) * ratio]),
    ] {
        if part.h > 0.0 {
            out.push_quad(scale.to_device(part), uv, tex, WHITE_TINT, Blend::Multiply);
        }
    }
}

/// The failure overlay and the badges.
pub(crate) fn draw_stipulations(
    s: &Stipulations,
    rect: Rect,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    if s.failed {
        skin::image(
            out,
            res,
            art::FAILED,
            cell(0, COVER_CELL, COVER_SHEET),
            rect,
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    }
    let link_rect = |right: bool| {
        let (w, h) = (rect.w * LINK_FRACTION, rect.h * LINK_FRACTION);
        let x = if right { rect.right() - w } else { rect.x };
        Rect::new(x, rect.y, w, h)
    };
    if let Some(&index) = usize::try_from(s.kind)
        .ok()
        .and_then(|k| LINK_PROVIDED_CELL.get(k))
        && s.kind != NO_COMBO
    {
        let c = cell(index, LINK_CELL, LINK_SHEET);
        skin::image(
            out,
            res,
            art::LINK_PROVIDED,
            c,
            link_rect(true),
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    }
    if s.weapon != NO_WEAPON {
        if let Some(&index) = usize::try_from(s.weapon)
            .ok()
            .and_then(|w| WEAPON_CELLS.get(w))
        {
            let r = Rect::new(
                rect.x,
                rect.y,
                rect.w * WEAPON_FRACTION[0],
                rect.h * WEAPON_FRACTION[1],
            );
            let c = cell(index, WEAPON_CELL, WEAPON_SHEET);
            skin::image(out, res, art::WEAPON, c, r, scale, WHITE_TINT, Blend::Alpha);
        }
    } else if let Some(&index) = usize::try_from(s.link)
        .ok()
        .and_then(|l| LINK_REQUIRED_CELL.get(l))
        && s.link != NO_COMBO
    {
        let c = cell(index, LINK_CELL, LINK_SHEET);
        skin::image(
            out,
            res,
            art::LINK_REQUIRED,
            c,
            link_rect(false),
            scale,
            WHITE_TINT,
            Blend::Alpha,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::scale::{ScaleInputs, UiScaleLevel};
    use crate::game::ui_art::UiImage;

    /// The drop highlight, the lock and the failed requirements are each one
    /// 56 × 56 image of a 64 × 64 sheet, drawn over the whole slot: the UV ends
    /// at 56/64. **Fails if** one of them maps the whole sheet, which shrinks
    /// its art towards the slot's top left corner.
    #[test]
    fn what_covers_a_slot_draws_its_cell_over_the_whole_slot() {
        let heights = crate::game::test_support::heights();
        let scale = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1024, 768],
        );
        let drop = SlotModel {
            drop_target: true,
            ..SlotModel::default()
        };
        let mut locked = SlotModel::default();
        locked.inputs.inaccessible = true;
        let failed = SlotModel {
            stipulations: Some(Stipulations {
                kind: NO_COMBO,
                link: NO_COMBO,
                weapon: NO_WEAPON,
                failed: true,
            }),
            ..SlotModel::default()
        };
        for (file_id, model) in [
            (art::TARGETTED, drop),
            (art::INACCESSIBLE, locked),
            (art::FAILED, failed),
        ] {
            let mut res = crate::game::test_support::resources();
            res.insert_image(UiImage {
                file_id,
                width: COVER_SHEET[0],
                height: COVER_SHEET[1],
                rgba: vec![0xff; 64 * 64 * 4].into(),
            });
            let (tex, _) = res.image(file_id).expect("staged");
            let mut slot = SkillSlot::new(0);
            slot.set_model(model);
            let rect = Rect::new(0.0, 0.0, 56.0, 56.0);
            let mut out = DrawList::new(scale.to_device(rect));
            draw_slot(&slot, rect, false, &mut out, &mut res, &scale);
            let cover = out
                .draws()
                .iter()
                .find(|d| d.mesh.texture_id == tex.texture_id())
                .expect("the cover");
            let uv = cover.mesh.vertices.iter().map(|v| v.uv);
            let far = uv.fold(0.0_f32, |m, p| m.max(p.x).max(p.y));
            // The cell's edge (less `image_uv`'s half-texel inset), not the sheet's.
            assert!(
                (55.0 / 64.0..=56.0 / 64.0).contains(&far),
                "{file_id}: uv reaches {far}"
            );
            let pos = cover.mesh.vertices.iter().map(|v| v.pos);
            let right = pos.fold(0.0_f32, |m, p| m.max(p.x));
            // The slot's right edge: `to_device` moves it by the D3D9 centre
            // bias, so it is x + w, not w.
            let d = scale.to_device(rect);
            assert_eq!(right, d.x + d.w, "{file_id}: the whole slot");
        }
    }

    /// The key badge: its cell of the 128 × 128 sheet (cell 7, the "8", is
    /// the second row's third), drawn 24 × 24 in the slot's bottom-right
    /// corner; no badge, no quad. **Fails if** the slot draws no badge.
    #[test]
    fn the_key_badge_draws_its_cell_in_the_bottom_right_corner() {
        let heights = crate::game::test_support::heights();
        let scale = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1024, 768],
        );
        let mut res = crate::game::test_support::resources();
        res.insert_image(UiImage {
            file_id: art::KEY_BADGES,
            width: KEY_BADGE_SHEET[0],
            height: KEY_BADGE_SHEET[1],
            rgba: vec![0xff; 128 * 128 * 4].into(),
        });
        let (tex, _) = res.image(art::KEY_BADGES).expect("staged");
        let rect = Rect::new(100.0, 200.0, 56.0, 56.0);
        let badge = |key_badge, res: &mut Resources| {
            let mut slot = SkillSlot::new(7);
            slot.set_model(SlotModel {
                key_badge,
                ..SlotModel::default()
            });
            let mut out = DrawList::new(scale.to_device(rect));
            draw_slot(&slot, rect, false, &mut out, res, &scale);
            out.draws()
                .iter()
                .find(|d| d.mesh.texture_id == tex.texture_id())
                .map(|d| d.mesh.vertices.clone())
        };
        assert!(badge(None, &mut res).is_none(), "no badge");
        let v = badge(Some(7), &mut res).expect("the badge");
        let d = scale.to_device(Rect::new(132.0, 232.0, 24.0, 24.0));
        let (min_x, max_x) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), p| {
            (a.min(p.pos.x), b.max(p.pos.x))
        });
        let (min_y, max_y) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), p| {
            (a.min(p.pos.y), b.max(p.pos.y))
        });
        assert_eq!(
            [min_x, min_y, max_x, max_y],
            [d.x, d.y, d.x + d.w, d.y + d.h]
        );
        // Cell 7: column 2, row 1 of 24-texel cells.
        let u = v.iter().fold(f32::MAX, |m, p| m.min(p.uv.x)) * 128.0;
        let w = v.iter().fold(f32::MAX, |m, p| m.min(p.uv.y)) * 128.0;
        assert!(
            (48.0..49.0).contains(&u) && (24.0..25.0).contains(&w),
            "{u} {w}"
        );
    }
}
