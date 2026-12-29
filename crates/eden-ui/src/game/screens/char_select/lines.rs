//! One line of runtime text, its measure, and `SlotCount`.

use crate::game::measure::{self, Measure};
use crate::game::strings::{TextSlot, id_digits};
use crate::game::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use crate::game::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use crate::game::{
    Control, DrawList, FrameId, FrameView, Rect, Resources, TextSource, UiScale, Unit,
};
use eden_client::pregame::PregameCharacters;
use eden_client::ui_strings::StringKey;
use std::cell::{Cell, RefCell};

/// One slot run, default style: a whole line of runtime text.
pub(super) fn slot_line() -> RichText {
    RichText {
        runs: vec![TextRun {
            content: RunContent::Slot(0),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    }
}

/// One text line's native height where no scale is at hand (a Body line
/// plus `info_rows`' half-line gap, 12 + 6 at every step up to 4).
pub const INFO_PITCH: Unit = 18.0;

/// `measure::text_size`, `None` when nothing lays out (no face yet), so the
/// caller keeps its stand-in.
pub(super) fn measure_rich(
    res: &mut Resources,
    scale: &UiScale,
    text: &RichText,
    slots: &[SlotValue<'_>],
    m: Measure,
) -> Option<[Unit; 2]> {
    let size = measure::text_size(res, scale, text, slots, m);
    (size[0] > 0.0).then_some(size)
}

/// `measure::label_size` of a client string key (numbered keys included);
/// `None` while it loads too, or with no face.
pub(in crate::game::screens) fn measure_key(
    res: &mut Resources,
    scale: &UiScale,
    key: StringKey,
    slots: &[SlotValue<'_>],
    m: Measure,
) -> Option<[Unit; 2]> {
    let label = LabelText::Client(TextSlot::new(key));
    measure::label_size(res, scale, &label, slots, m).filter(|s| s[0] > 0.0)
}

/// The text generation of a frame whose texts change together: it moves
/// whenever `state` (the frame's own generation plus each text's) does, also
/// when a text's own restarts (a fresh `TextSlot` draws its first text at
/// 1). While glyph bands were kept by it, the info block drew one card's
/// name over another's level; `BandKey` holds the text now.
#[derive(Debug, Default)]
pub(super) struct BandGen {
    state: RefCell<Vec<u32>>,
    band: Cell<u32>,
}

impl BandGen {
    pub(super) fn get(&self, state: &[u32]) -> u32 {
        let mut seen = self.state.borrow_mut();
        if seen.as_slice() != state {
            seen.clear();
            seen.extend_from_slice(state);
            self.band.set(self.band.get().wrapping_add(1));
        }
        self.band.get()
    }
}

pub(in crate::game::screens) fn line_request<'a>(
    text: &'a RichText,
    rect: Rect,
    style_row: u32,
    frame: FrameId,
    generation: u32,
    slots: &'a [SlotValue<'a>],
) -> TextRequest<'a> {
    TextRequest {
        text,
        rect,
        style: style_row,
        extra_effects: effect::SHADOW,
        colour: None,
        flags: LayoutFlags(LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots,
        frame,
        generation,
    }
}

/// `SlotCount`'s string: `%num2% of %num1% Character Slot[s] in Use`.
pub const SLOT_COUNT_TEXT: u32 = 0xa373;

/// `SlotCount`: `numbered(0xa373, [capacity, roster len])`. The capacity is
/// the login's (`PregameCharacters::slot_capacity`, set by the session shell);
/// with none the count alone, as authored digits.
#[derive(Debug)]
pub(super) struct SlotCount {
    text: LabelText,
    source: TextSource,
    /// Moves on every [`Self::set`], so the text's band does too ([`BandGen`]).
    pub(super) epoch: u32,
    pub(super) band: BandGen,
}

impl SlotCount {
    pub(super) fn new(roster: &PregameCharacters, capacity: Option<u32>) -> Self {
        let mut count = Self {
            text: LabelText::from(RichText::default()),
            source: TextSource::None,
            epoch: 0,
            band: BandGen::default(),
        };
        count.set(roster, capacity);
        count
    }

    pub(super) fn set(&mut self, roster: &PregameCharacters, capacity: Option<u32>) {
        let n = u32::try_from(roster.characters().len()).unwrap_or(u32::MAX);
        let key = capacity.and_then(|total| StringKey::numbered(SLOT_COUNT_TEXT, &[total, n]));
        // A client count keeps its slot: the old count holds until the new
        // one lands (the `strings` module doc's hold).
        match key {
            Some(key) => {
                self.text.set_client(key);
                self.source = TextSource::Authored(SLOT_COUNT_TEXT);
            }
            None => {
                (self.text, self.source) = (LabelText::from(id_digits(n)), TextSource::Authored(0));
            }
        }
        self.epoch = self.epoch.wrapping_add(1);
    }
}

impl Control for SlotCount {
    fn kind(&self) -> &'static str {
        "label"
    }
    fn text_source(&self) -> TextSource {
        self.source
    }
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let band = self.band.get(&[self.epoch, generation]);
        let req = TextRequest {
            flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::NO_WRAP),
            ..line_request(now.rich(), view.rect, 0, view.id, band, &[])
        };
        text::frame_text(out, res, &req, view);
    }
    fn min_size(&self) -> [Unit; 2] {
        [0.0, INFO_PITCH]
    }
}
