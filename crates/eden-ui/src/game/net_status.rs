//! The client's network status light, `DnStat`: a 16 × 16 light in the
//! bottom-right corner, its download icon and its hover tip.
//! `eden_client::qol::net_status` holds the rules; this module draws them.
//!
//! | Part | What |
//! |---|---|
//! | [`dnstat_rect`] | `[UiPregame] DnStat` and `[GmView] DnStat`, both `1020,722 0x0 br` at `DefSize 1024,768`: native size 16 × 16, anchored bottom-right |
//! | the light | drawn while its cell is ≤ 2 |
//! | the download icon | 16 × 16, centred, above the light |
//! | [`tip_placement`] | the tip's top-right corner on the light's bottom-left |
//!
//! **Eden's**: the tip is drawn by the light while hovered, not as a popup
//! (as `tooltip::draw_line_tip` tips are), with the text tip's skin, border
//! and width ([`tooltip::SKIN`], [`tooltip::BORDER`], [`tooltip::max_width`]
//! of style 0).

use std::cell::RefCell;

use eden_client::qol::net_status::{CELL, DOWNLOAD_ICON, Light, SHEET, SHEET_SIZE, TipLine, text};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::strings::StringState;
use super::text::SlotValue;
use super::widgets::tooltip::{self, TipPlacement, side};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree,
    Unit, skin,
};

/// `DnStat`'s form point (`1020,722`), anchored `br` at `DefSize 1024,768`.
pub const DNSTAT_POINT: [Unit; 2] = [1020.0, 722.0];
/// The forms' reference size.
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// The light's native side.
pub const SIDE: Unit = 16.0;
/// The tip text's band cache frame: not the light's, whose rect the tip
/// leaves.
const TIP_FRAME: FrameId = FrameId::synthetic(u32::MAX - 3);

/// The light's rect in a `screen` (a frame placed at native size whose
/// bottom-right corner keeps the form point's distance from the screen's).
#[must_use]
pub fn dnstat_rect(screen: Rect) -> Rect {
    let right = REFERENCE[0] - DNSTAT_POINT[0];
    let bottom = REFERENCE[1] - DNSTAT_POINT[1];
    Rect::new(
        (screen.x + screen.w - right - SIDE).max(screen.x),
        (screen.y + screen.h - bottom - SIDE).max(screen.y),
        SIDE,
        SIDE,
    )
}

/// Anchor the light's bottom-left, pivot the tip's top-right.
#[must_use]
pub const fn tip_placement() -> TipPlacement {
    TipPlacement {
        anchor: side::BOTTOM | side::LEFT,
        pivot: side::TOP | side::RIGHT,
        offset: [0.0, 0.0],
    }
}

/// The `DnStat` control.
#[derive(Debug, Default)]
pub struct NetStatusLight {
    light: Option<Light>,
    download: bool,
    tip: Vec<TipLine>,
    /// Bumps with every tip change: the text band's key.
    generation: u32,
    /// The last tip text that had landed, drawn while a changed
    /// tip's new strings are still on their way (as in the client, the old text
    /// stays until a ready one replaces it).
    shown_tip: RefCell<Option<TipText>>,
}

/// A landed tip: its text, the address slot, its band generation.
type TipText = (RichText, Option<String>, u32);

impl NetStatusLight {
    /// The light's cell, if any (a probe for tests).
    #[must_use]
    pub const fn light(&self) -> Option<Light> {
        self.light
    }

    /// The download icon shown (a probe for tests).
    #[must_use]
    pub const fn download_shown(&self) -> bool {
        self.download
    }

    /// The tip's parts (a probe for tests).
    #[must_use]
    pub fn tip(&self) -> &[TipLine] {
        &self.tip
    }

    /// The tip's text: every part's landed text, one after another; `None`
    /// until all have landed. The address is the one slot.
    fn tip_text(&self, res: &mut Resources) -> Option<TipText> {
        let mut runs = Vec::new();
        let mut address = None;
        let mut generation = self.generation;
        for part in &self.tip {
            let key = match part {
                TipLine::Key(key) => *key,
                TipLine::Address(host) => {
                    address = Some(host.line());
                    StringKey::Id(text::ADDRESS)
                }
            };
            let StringState::Ready(landed) = res.strings().get(key) else {
                return None;
            };
            generation = generation.wrapping_add(res.strings().version(key));
            runs.extend(landed.rich().runs.iter().cloned());
        }
        (!runs.is_empty()).then(|| {
            let rich = RichText {
                runs,
                anchors: Vec::new(),
            };
            (rich, address, generation)
        })
    }

    fn draw_tip(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(now) = self.tip_text(res) {
            *self.shown_tip.borrow_mut() = Some(now);
        }
        let Some((rich, address, generation)) = self.shown_tip.borrow().clone() else {
            return;
        };
        let slots: Vec<SlotValue<'_>> = address
            .as_deref()
            .map(SlotValue::Glyphs)
            .into_iter()
            .collect();
        tooltip::draw_text_tip(
            out,
            res,
            view.scale,
            view.rect,
            &tip_placement(),
            &rich,
            &slots,
            TIP_FRAME,
            generation,
        );
    }
}

impl Control for NetStatusLight {
    fn kind(&self) -> &'static str {
        "net_status"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(light) = self.light {
            let cell = skin::ImageCell {
                index: light.cell(),
                cell: CELL,
                sheet: SHEET_SIZE,
            };
            skin::image(
                out,
                res,
                SHEET,
                Some(cell),
                view.rect,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        if self.download {
            let r = view.rect;
            let icon = Rect::new(
                r.x + (r.w - SIDE) * 0.5,
                r.y + (r.h - SIDE) * 0.5,
                SIDE,
                SIDE,
            );
            skin::image(
                out,
                res,
                DOWNLOAD_ICON,
                None,
                icon,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        if view.pointer.is_some() {
            self.draw_tip(view, out, res);
        }
    }
}

/// An open `DnStat`.
#[derive(Debug)]
pub struct NetStatus {
    /// The frame.
    pub frame: FrameId,
}

impl NetStatus {
    /// Opens the light at its bottom-right rect under `parent`, empty (cell 3:
    /// nothing drawn) until [`Self::set`].
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let screen = tree.rect(parent).unwrap_or_default();
        let rect = dnstat_rect(Rect::new(0.0, 0.0, screen.w, screen.h));
        let frame = tree.add_anchored(
            parent,
            FrameSpec::new(rect, Box::new(NetStatusLight::default())),
            super::layout::frame_flags::RIGHT | super::layout::frame_flags::BOTTOM,
        );
        tree.set_identity(frame, None, Some("DnStat"));
        // Its saved row, preference-window id `0x0b`.
        tree.set_hud_key(frame, super::layout::hud::DN_STAT);
        Self { frame }
    }

    /// The light, the icon and the tip's parts.
    pub fn set(&self, tree: &mut Tree, light: Option<Light>, download: bool, tip: Vec<TipLine>) {
        if let Some(c) = tree.control_mut::<NetStatusLight>(self.frame) {
            c.light = light;
            c.download = download;
            if c.tip != tip {
                c.tip = tip;
                c.generation = c.generation.wrapping_add(1);
            }
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests;
