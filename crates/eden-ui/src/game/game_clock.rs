//! The in-game clock (`StClock`), a pure projection of what
//! `eden_client::player_stats` computes.
//!
//! | Here | Client |
//! |---|---|
//! | [`ClockWindow`] | the clock: one text label, `850,260 100x25` right-anchored; hidden text in mode 0 |

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit};

/// `StClock`'s default rect at 1024 × 768, right-anchored (`[GmView]`
/// `StClock = 850,260,100,25,tr`).
pub const CLOCK_RECT: Rect = Rect::new(850.0, 260.0, 100.0, 25.0);
/// The layout's reference width (the anchor's other edge; `[GmView]`
/// `DefSize`).
const REFERENCE_W: Unit = 1024.0;
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];

/// The clock's text: the digits, and the AM/PM string after them.
#[derive(Debug, Default)]
pub struct ClockFrame {
    digits: Option<RichText>,
    am_pm: Option<TextSlot>,
    /// Bumps whenever `digits` changes: with the AM/PM slot's generation,
    /// what [`ClockFrame::band_generation`] follows.
    digits_generation: u32,
    /// `(digits_generation, AM/PM generation)` last drawn, and the band
    /// generation it was drawn with: monotonic, as `TextSlot`'s.
    band: std::cell::Cell<(Option<ClockGenerations>, u32)>,
}

/// `(digits_generation, AM/PM generation)`.
type ClockGenerations = (u32, Option<u32>);

impl ClockFrame {
    /// The band generation for the digits' and the word's generations: a
    /// new one whenever either moved. The digits change every minute at the
    /// same length, so a band keyed without them would draw the old time.
    fn band_generation(&self, am_pm: Option<u32>) -> u32 {
        let now = Some((self.digits_generation, am_pm));
        let (seen, band) = self.band.get();
        if seen == now {
            return band;
        }
        let band = band.wrapping_add(1);
        self.band.set((now, band));
        band
    }
}

impl Control for ClockFrame {
    fn kind(&self) -> &'static str {
        "clock"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(digits) = &self.digits else {
            return;
        };
        let mut rich = digits.clone();
        let mut word = None;
        if let Some((text, g)) = self.am_pm.as_ref().and_then(|s| shown(s, res.strings())) {
            rich.runs.extend(RichText::from_text(" ").runs);
            rich.runs.extend(text.rich().runs.iter().cloned());
            word = Some(g);
        }
        let generation = self.band_generation(word);
        let req = TextRequest {
            text: &rich,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(WHITE),
            flags: LayoutFlags(
                LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
            ),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let _ = text::frame_text(out, res, &req, view);
    }
}

/// The open clock.
#[derive(Debug)]
pub struct ClockWindow {
    /// The frame.
    pub frame: FrameId,
}

impl ClockWindow {
    /// Opens the clock at its right-anchored default rect.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let right = REFERENCE_W - CLOCK_RECT.x - CLOCK_RECT.w;
        let rect = Rect::new(
            (screen.w - right - CLOCK_RECT.w).max(0.0),
            CLOCK_RECT.y,
            CLOCK_RECT.w,
            CLOCK_RECT.h,
        );
        // Locks `tr`: kept against the right and top edges on a resize.
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(ClockFrame::default())),
            super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP,
        );
        tree.set_mouse_enabled(frame, false);
        tree.set_identity(frame, None, Some("StClock"));
        // Its saved row, preference-window id `0x06`.
        tree.set_hud_key(frame, super::layout::hud::ST_CLOCK);
        Self { frame }
    }

    /// Shows a reading, or hides the text (`None`, mode 0).
    pub fn set(&self, tree: &mut Tree, reading: Option<&eden_client::player_stats::ClockReading>) {
        if let Some(c) = tree.control_mut::<ClockFrame>(self.frame) {
            let digits = reading.map(|r| RichText::from_text(&format!("{}:{}", r.hour, r.minute)));
            if digits != c.digits {
                c.digits = digits;
                c.digits_generation = c.digits_generation.wrapping_add(1);
            }
            // AM → PM keeps the slot, so the old word holds until the new lands.
            let want = reading.and_then(|r| r.am_pm).map(StringKey::Id);
            c.am_pm = want.map(|key| TextSlot::renew(c.am_pm.take(), key));
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}
