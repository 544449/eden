//! The Skills window's described bar: the pane the "▲▲▲" grip opens in place
//! of the skill list and the bar — the eight equipped skills, each an icon
//! beside its name and full description.
//!
//! Each row's icon is `3 · default_text_height + 4` square, the gap after it a
//! quarter of the text height, the text across the rest; a row is as tall as
//! the taller of the two. A skill shows its name (`0xe609`) and its
//! description at the agent's rank; an empty slot shows the grey string
//! `0xe608` (`0x1345c` in a costume mission).
//!
//! Eden's: the name and the description draw as two pieces, the name on its
//! own line in `@Label`'s colour above the description (assumed); the gap
//! between rows is the icon gap's (assumed).

use eden_client::ui_strings::StringKey;

use super::super::screens::char_select::text_height;
use super::super::skillbar::slot::draw_skill_icon;
use super::super::strings::{Shown, TextSlot, shown, slot_values};
use super::super::text::{self as gwtext, LayoutFlags, TextRequest};
use super::super::{Control, DrawList, FrameView, Rect, Resources, UiScale, Unit};

/// `"<c=@Label>"`: the name's colour (`eden_text::markup`'s `Label`).
const NAME_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// `"<c=#B0B0B0>"`: an empty slot's text.
const EMPTY_COLOUR: [u8; 4] = [0xb0, 0xb0, 0xb0, 0xff];
/// An empty slot's text.
pub const EMPTY_TEXT: u32 = 0xe608;
/// … in a costume mission, whose bar cannot be filled.
const EMPTY_TEXT_COSTUME: u32 = 0x1_345c;
/// The slots.
pub const ROWS: usize = 8;

/// One row's content.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescribedSlot {
    /// The icon file; `None` draws the empty slot.
    pub icon: Option<u32>,
    /// The elite border.
    pub elite: bool,
    /// The skill's name string; `None` for an empty slot.
    pub name: Option<u32>,
    /// The description at the agent's rank.
    pub description: Option<StringKey>,
}

/// The eight rows, measured by [`Self::measure`].
#[derive(Debug, Default)]
pub struct DescribedBar {
    rows: Vec<Row>,
    costume_mission: bool,
    /// Each row's height at the last measure.
    heights: Vec<Unit>,
}

#[derive(Debug)]
struct Row {
    slot: DescribedSlot,
    name: TextSlot,
    body: Option<TextSlot>,
}

impl DescribedBar {
    /// The rows' content.
    pub fn set(&mut self, slots: &[DescribedSlot], costume_mission: bool) {
        if self.costume_mission == costume_mission
            && self.rows.iter().map(|r| &r.slot).eq(slots.iter())
        {
            return;
        }
        self.costume_mission = costume_mission;
        let empty = if costume_mission {
            EMPTY_TEXT_COSTUME
        } else {
            EMPTY_TEXT
        };
        self.rows = slots
            .iter()
            .map(|s| Row {
                slot: s.clone(),
                name: TextSlot::new(StringKey::Id(s.name.unwrap_or(empty))),
                body: s.description.map(TextSlot::new),
            })
            .collect();
        self.heights.clear();
    }

    /// The icon side and the gaps for `scale`.
    fn metrics(scale: &UiScale) -> (Unit, Unit, Unit) {
        let line = text_height(u32::MAX, scale);
        (3.0 * line + 4.0, line * 0.25, line)
    }

    /// Measures every row's text at `width`; the content height, and
    /// whether it changed since the last measure.
    pub fn measure(&mut self, res: &mut Resources, scale: &UiScale, width: Unit) -> (Unit, bool) {
        let (side, gap, line) = Self::metrics(scale);
        let text_w = (width - side - gap).max(0.0);
        let mut heights = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let body = row
                .body
                .as_ref()
                .and_then(|b| shown(b, res.strings()))
                .map_or(0.0, |(t, generation)| {
                    let slots = match &t {
                        Shown::Text(resolved) => slot_values(resolved),
                        Shown::Digits(_) => Vec::new(),
                    };
                    let req = body_request(t.rich(), &slots, text_w, generation);
                    gwtext::measure(res, &req, scale)[1]
                });
            heights.push(side.max(line + body));
        }
        let total = heights.iter().sum::<Unit>()
            + gap * Unit::from(u16::try_from(heights.len().saturating_sub(1)).unwrap_or(0));
        let changed = heights != self.heights;
        self.heights = heights;
        (total, changed)
    }
}

fn body_request<'a>(
    text: &'a eden_client::ui_art::RichText,
    slots: &'a [gwtext::SlotValue<'a>],
    width: Unit,
    generation: u32,
) -> TextRequest<'a> {
    TextRequest {
        text,
        rect: Rect::new(0.0, 0.0, width, 0.0),
        style: u32::MAX,
        extra_effects: 0,
        colour: None,
        flags: LayoutFlags(0),
        hovered_anchor: None,
        slots,
        frame: super::super::FrameId::synthetic(u32::MAX),
        generation,
    }
}

impl Control for DescribedBar {
    fn kind(&self) -> &'static str {
        "skill_bar_described"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (side, gap, line) = Self::metrics(view.scale);
        let r = view.rect;
        let text_x = r.x + side + gap;
        let text_w = (r.w - side - gap).max(0.0);
        let mut y = r.y;
        for (i, row) in self.rows.iter().enumerate() {
            draw_skill_icon(
                row.slot.icon,
                u32::from(row.slot.elite),
                Rect::new(r.x, y, side, side),
                [0xff; 4],
                out,
                res,
                view.scale,
            );
            let colour = if row.slot.name.is_some() {
                NAME_COLOUR
            } else {
                EMPTY_COLOUR
            };
            if let Some((t, generation)) = shown(&row.name, res.strings()) {
                let req = TextRequest {
                    text: t.rich(),
                    rect: Rect::new(text_x, y, text_w, line),
                    style: u32::MAX,
                    extra_effects: 0,
                    colour: Some(colour),
                    flags: LayoutFlags(LayoutFlags::NO_WRAP),
                    hovered_anchor: None,
                    slots: &[],
                    frame: view.id,
                    generation,
                };
                let _ = gwtext::frame_text(out, res, &req, view);
            }
            let height = self.heights.get(i).copied().unwrap_or(side);
            if let Some((t, generation)) = row.body.as_ref().and_then(|b| shown(b, res.strings())) {
                let slots = match &t {
                    Shown::Text(resolved) => slot_values(resolved),
                    Shown::Digits(_) => Vec::new(),
                };
                let req = TextRequest {
                    rect: Rect::new(text_x, y + line, text_w, (height - line).max(0.0)),
                    frame: view.id,
                    ..body_request(t.rich(), &slots, text_w, generation)
                };
                let _ = gwtext::frame_text(out, res, &req, view);
            }
            y += height + gap;
        }
    }
}
