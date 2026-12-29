//! The skill tooltip:
//! the name, a row of cost stats, and the body, inside the shared tip skin.
//!
//! ```text
//! SkillTip
//! ├── name           colour 0xFFFFEAB8, left
//! ├── stats          right to left: recharge, activation, adrenaline, energy,
//! │                  overcast, sacrifice, upkeep; each [value][16 × 16 icon
//! │                  of file 9131], at least 35 wide, reaching 4 above the
//! │                  header line
//! └── body           colour 0xFFF0F0F0, 5 below the header, wrapped at the
//!                    header's width
//! ```
//!
//! **The header decides the width**: name + Σ max(35, stat) + 2, raised
//! to `min(200, the body's natural width)` when below 200. No delay, no fade;
//! one tip at a time, placed by its owner.
//!
//! The text is the client's: the name is the skill's string id, the body is
//! the one description encoder's output, both as [`LabelText`]; the stat values
//! are numbers. A stat is as wide as its value and icon and as tall as the
//! taller: the icon at the right, centred, 4 trimmed off the top, the value
//! left of it, centred in what is left (the text 2 lower than the icon).
//! Upkeep renders `-1` and sacrifice `n%`.

use eden_client::skillbar::SkillRow;
use eden_client::skillbar::view::mixed_quarters;
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::StringKey;

use super::tooltip::{self, TipPlacement};
use crate::game::skin::{self, ImageCell};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::tree::FrameId;
use crate::game::{Blend, DrawList, Rect, Resources, UiScale, Unit};

/// Skill-stat type, each with its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatType {
    /// 1: adrenaline, in strikes.
    Adrenaline,
    /// 3: energy.
    Energy,
    /// 4: health sacrifice, percent.
    Sacrifice,
    /// 5: activation, a mixed number in quarters.
    Activation,
    /// 6: recharge, seconds.
    Recharge,
    /// 7: upkeep.
    Upkeep,
    /// 9: overcast.
    Overcast,
}

impl StatType {
    /// The fixed right-to-left placement order.
    pub const PLACEMENT: [Self; 7] = [
        Self::Recharge,
        Self::Activation,
        Self::Adrenaline,
        Self::Energy,
        Self::Overcast,
        Self::Sacrifice,
        Self::Upkeep,
    ];

    /// The icon cell of file 9131.
    #[must_use]
    pub const fn icon_cell(self) -> u32 {
        match self {
            Self::Adrenaline => 4,
            Self::Energy => 1,
            Self::Sacrifice => 7,
            Self::Activation => 2,
            Self::Recharge => 3,
            Self::Upkeep => 0,
            Self::Overcast => 10,
        }
    }
}

/// The stat icons: file 9131.
pub const STAT_ICONS: u32 = 9131;
/// One stat icon's side.
const STAT_ICON: Unit = 16.0;
/// The stat icons' cell.
const STAT_CELL: [u32; 2] = [16, 16];
/// The stat icons' sheet.
const STAT_SHEET: [u32; 2] = [128, 32];
/// Every stat at least this wide.
pub const STAT_MIN_W: Unit = 35.0;
/// Stats reach this far above the header line.
pub const STAT_RISE: Unit = 4.0;
/// The body starts this far below the header.
pub const BODY_GAP: Unit = 5.0;
/// Added to the header width.
pub const HEADER_PAD: Unit = 2.0;
/// The body may widen a short header up to this.
pub const BODY_MIN_W: Unit = 200.0;
/// A stat's text sits this much lower than its icon.
const STAT_TEXT_DROP: Unit = 2.0;
/// The name's colour, `0xFFFFEAB8`, RGBA.
pub const NAME_COLOUR: [u8; 4] = [0xFF, 0xEA, 0xB8, 0xFF];
/// The body's colour, `0xFFF0F0F0`, RGBA.
pub const BODY_COLOUR: [u8; 4] = [0xF0, 0xF0, 0xF0, 0xFF];
/// The skin's and the stat icons' tint: none (opaque white), RGBA.
const UNTINTED: [u8; 4] = [0xFF; 4];
/// A stat value's style row: Emphasis.
pub const STAT_STYLE: u32 = 1;
/// The duration value that adds the upkeep stat. Assumed: it marks a maintained
/// skill.
pub const UPKEEP_DURATION: u32 = 0x2_0000;
/// `Skill::recharge` meaning none.
const NO_RECHARGE: u32 = 0x7FFF_FFFF;
/// Adrenaline points per strike.
const POINTS_PER_STRIKE: u32 = 25;
/// Skill flag bit 0: overcast shows only with it.
const FLAG_OVERCAST: u32 = 0x1;
/// The activation fraction glyphs: none, ¼, ½, ¾.
const QUARTERS: [Option<char>; 4] = [None, Some('\u{BC}'), Some('\u{BD}'), Some('\u{BE}')];

/// One stat: its type and its value text (a number: never runtime text).
#[derive(Clone, Debug)]
pub struct Stat {
    /// The type.
    pub kind: StatType,
    /// The value's text.
    pub value: RichText,
}

/// A tip's content.
#[derive(Debug)]
pub struct SkillTip {
    /// The skill's name.
    pub name: LabelText,
    /// The body (description, type line, attribute line, hero hint); `None`
    /// until the description encoder serves it.
    pub body: Option<LabelText>,
    /// The stats present, any order.
    pub stats: Vec<Stat>,
}

fn plain(chars: Vec<char>) -> RichText {
    RichText {
        runs: vec![TextRun {
            content: RunContent::Text(chars),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    }
}

/// The number.
#[must_use]
pub fn number(n: u32) -> RichText {
    plain(n.to_string().chars().collect())
}

/// A mixed number: quarters, anything under ½ s raised to ¼; the whole part
/// (empty when 0) then a fraction glyph. `v <= 0` renders empty.
#[must_use]
pub fn mixed_number(v: f32) -> RichText {
    let Some((whole, quarter)) = mixed_quarters(v) else {
        return plain(Vec::new());
    };
    let mut chars: Vec<char> = if whole == 0 {
        Vec::new()
    } else {
        whole.to_string().chars().collect()
    };
    if let Some(Some(glyph)) = usize::try_from(quarter).ok().and_then(|q| QUARTERS.get(q)) {
        chars.push(*glyph);
    }
    plain(chars)
}

/// The stats a row has and their
/// values. `energy` is the skill's energy cost.
#[must_use]
pub fn stats_for(row: &SkillRow, energy: u32) -> Vec<Stat> {
    let mut out = Vec::new();
    let mut push = |kind, value| out.push(Stat { kind, value });
    if row.adrenaline != 0 {
        push(
            StatType::Adrenaline,
            number(u32::from(row.adrenaline).div_ceil(POINTS_PER_STRIKE)),
        );
    }
    if energy != 0 {
        push(StatType::Energy, number(energy));
    }
    if row.sacrifice != 0 {
        let mut chars: Vec<char> = row.sacrifice.to_string().chars().collect();
        chars.push('%');
        push(StatType::Sacrifice, plain(chars));
    }
    if row.overcast != 0 && row.flags & FLAG_OVERCAST != 0 {
        push(StatType::Overcast, number(u32::from(row.overcast)));
    }
    if row.recharge != 0 && row.recharge != NO_RECHARGE {
        push(StatType::Recharge, number(row.recharge));
    }
    if row.activation != 0.0 {
        push(StatType::Activation, mixed_number(row.activation));
    }
    if row.duration == UPKEEP_DURATION {
        push(StatType::Upkeep, plain(vec!['-', '1']));
    }
    out
}

/// Band-cache frames for the tip's texts: one per element, never the owner.
const NAME_FRAME: FrameId = FrameId::synthetic(u32::MAX - 1);
/// The body's.
const BODY_FRAME: FrameId = FrameId::synthetic(u32::MAX - 2);
/// The first stat's; stat `k` is `STAT_FRAME_BASE - k`.
const STAT_FRAME_BASE: u32 = u32::MAX - 3;

/// The laid-out tip, frame units, relative to the content's top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TipLayout {
    /// Content size (inside the skin border).
    pub content: [Unit; 2],
    /// The name's size.
    pub name: [Unit; 2],
    /// Header height: `max(name, stat − 4)`.
    pub header: Unit,
}

/// The skill tip's state: what is shown and the band generation.
#[derive(Clone, Debug, Default)]
pub struct SkillTipLayer {
    generation: u32,
    /// The content's width in a panel ([`Self::for_panel`]); `None`: a tip,
    /// as wide as its texts ask.
    panel: Option<Unit>,
    /// The name's and the body's keys and store versions last laid out: a
    /// change in either is a new band generation. The tip's labels are
    /// fresh every frame, so their own generations never move.
    last_labels: [Option<(StringKey, u32)>; 2],
    /// The body last laid out, drawn while a new body key is pending (an
    /// attribute raised under the pointer): the `strings` module doc's hold.
    /// Keyed by the name's key: another skill's tip holds nothing.
    held_body: Option<(Option<StringKey>, RichText)>,
    /// GWToolbox's hidden skill descriptions
    /// (`GameSettings::OnSetFrameSkillDescription` blanks the text):
    /// the body is neither laid out nor drawn.
    hide_body: bool,
}

/// A client label's key and the store's version for it.
fn label_state(label: &LabelText, res: &mut Resources) -> Option<(StringKey, u32)> {
    match label {
        LabelText::Client(slot) => Some((slot.key(), res.strings().version(slot.key()))),
        LabelText::Authored(_) | LabelText::Piece(_) => None,
    }
}

/// A skill's texts laid out at a panel's width.
#[derive(Debug)]
pub struct SkillTipText {
    tip: SkillTip,
    layer: SkillTipLayer,
    layout: TipLayout,
}

impl SkillTipText {
    /// The texts' height, without the skin's border.
    pub const fn height(&self) -> Unit {
        self.layout.content[1]
    }

    /// Draws the texts from `at`'s top-left.
    pub fn draw(&self, at: Rect, out: &mut DrawList, res: &mut Resources, scale: &UiScale) {
        let [w, h] = self.layout.content;
        let content = Rect::new(at.x, at.y, w, h);
        self.layer
            .texts(&self.tip, &self.layout, content, out, res, scale);
    }
}

impl SkillTipLayer {
    /// `tip`'s texts at a panel's `width` in place of a tip's; `None` while
    /// the name has not landed.
    pub fn for_panel(
        &mut self,
        tip: SkillTip,
        width: Unit,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<SkillTipText> {
        self.set_panel(Some(width));
        let layout = self.layout(&tip, res, scale)?;
        Some(SkillTipText {
            tip,
            layer: self.clone(),
            layout,
        })
    }

    fn set_panel(&mut self, panel: Option<Unit>) {
        if self.panel != panel {
            self.panel = panel;
            self.bump();
        }
    }

    /// Content changed (a new skill or owner): bands are rebuilt, and the
    /// last body is not held over.
    pub fn changed(&mut self) {
        self.bump();
        self.held_body = None;
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Hide every tip's body (the description) while `hide`
    /// (`eden_client::qol::QolPrefs::hides_skill_description`).
    pub fn set_hide_body(&mut self, hide: bool) {
        if self.hide_body != hide {
            self.hide_body = hide;
            self.bump();
        }
    }

    /// The body as shown: none while hidden.
    fn shown_body<'a>(&self, tip: &'a SkillTip) -> Option<&'a LabelText> {
        tip.body.as_ref().filter(|_| !self.hide_body)
    }

    /// Lays the tip out: the name's unwrapped native size and the stats, each
    /// at least 35 wide, summed with their tallest height, `+ 2`; under 200 the
    /// body's native width for 200 raises it; height = the body at that width +
    /// max(name, stats − 4) + 5. The content size, or `None` while the name has
    /// not landed.
    pub fn layout(
        &mut self,
        tip: &SkillTip,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<TipLayout> {
        let name_rich = tip.name.resolve(res).map(|(n, _)| n.rich().clone())?;
        // A description key is never `Wire`: `None` is pending, and the
        // last body of the same skill holds until it lands.
        let name_key = label_state(&tip.name, res).map(|(k, _)| k);
        if self.held_body.as_ref().is_some_and(|(k, _)| *k != name_key) {
            self.held_body = None;
        }
        let body = match self.shown_body(tip) {
            None => None,
            Some(b) => match b.resolve(res).map(|(b, _)| b.rich().clone()) {
                Some(rich) => {
                    self.held_body = Some((name_key, rich.clone()));
                    Some(rich)
                }
                None => self.held_body.as_ref().map(|(_, r)| r.clone()),
            },
        };
        let labels = [
            label_state(&tip.name, res),
            self.shown_body(tip).and_then(|b| label_state(b, res)),
        ];
        if labels != self.last_labels {
            self.last_labels = labels;
            self.bump();
        }
        let line = |r: &RichText, res: &mut Resources, style: u32| {
            text::measure(
                res,
                &self.request(
                    r,
                    Rect::new(0.0, 0.0, 0.0, 0.0),
                    style,
                    None,
                    LayoutFlags::NO_WRAP,
                    NAME_FRAME,
                ),
                scale,
            )
        };
        let name = line(&name_rich, res, u32::MAX);
        let mut stats_w = 0.0;
        let mut stat_h: Unit = 0.0;
        for s in &tip.stats {
            let size = stat_size(line(&s.value, res, STAT_STYLE));
            stats_w += size[0].max(STAT_MIN_W);
            stat_h = stat_h.max(size[1]);
        }
        let mut w = name[0] + stats_w + HEADER_PAD;
        let wrapped = |r: &RichText, res: &mut Resources, width: Unit| {
            text::measure(
                res,
                &self.request(
                    r,
                    Rect::new(0.0, 0.0, width, 0.0),
                    u32::MAX,
                    None,
                    0,
                    BODY_FRAME,
                ),
                scale,
            )
        };
        if w < BODY_MIN_W
            && let Some(b) = &body
        {
            w = w.max(wrapped(b, res, BODY_MIN_W)[0]);
        }
        let w = self.panel.unwrap_or(w);
        let header = name[1].max((stat_h - STAT_RISE).max(0.0));
        let body_h = body.as_ref().map_or(0.0, |b| wrapped(b, res, w)[1]);
        Some(TipLayout {
            content: [w, body_h + header + BODY_GAP],
            name,
            header,
        })
    }

    /// The tip's frame rect for an owner at `owner` (the content plus the
    /// skin's border), placed by `placement`.
    pub fn tip_rect(
        &mut self,
        tip: &SkillTip,
        owner: Rect,
        placement: &TipPlacement,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<Rect> {
        let l = self.layout(tip, res, scale)?;
        Some(tooltip::place_on_screen(
            owner,
            tooltip::frame_size(l.content),
            placement,
            scale,
        ))
    }

    /// Draws the tip for `owner` on top of what is there (after the tree's
    /// popups): the skin, the name, the stats right to left, the body.
    pub fn paint(
        &mut self,
        tip: &SkillTip,
        owner: Rect,
        placement: &TipPlacement,
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        self.set_panel(None);
        let Some(l) = self.layout(tip, res, scale) else {
            return;
        };
        let rect =
            tooltip::place_on_screen(owner, tooltip::frame_size(l.content), placement, scale);
        // Above every frame, as the client's tip frame is.
        out.on_top(|out| {
            skin::nine_slice(out, res, tooltip::SKIN, rect, scale, UNTINTED, Blend::Alpha);
            let [bl, bt, _, _] = tooltip::BORDER;
            let c = Rect::new(rect.x + bl, rect.y + bt, l.content[0], l.content[1]);
            self.texts(tip, &l, c, out, res, scale);
        });
    }

    /// The name, the stats right to left and the body of `l`, in the content
    /// rect `c`.
    fn texts(
        &self,
        tip: &SkillTip,
        l: &TipLayout,
        c: Rect,
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        if let Some((name, _)) = tip.name.resolve(res).map(|(n, g)| (n.rich().clone(), g)) {
            let req = self.request(
                &name,
                Rect::new(c.x, c.y, l.name[0], l.name[1]),
                u32::MAX,
                Some(NAME_COLOUR),
                LayoutFlags::NO_WRAP,
                NAME_FRAME,
            );
            text::text(out, res, &req, scale);
        }
        let mut right = c.right();
        for (k, kind) in (0u32..).zip(StatType::PLACEMENT) {
            let Some(stat) = tip.stats.iter().find(|s| s.kind == kind) else {
                continue;
            };
            let frame = FrameId::synthetic(STAT_FRAME_BASE.saturating_sub(k));
            let req = self.request(
                &stat.value,
                Rect::new(0.0, 0.0, 0.0, 0.0),
                STAT_STYLE,
                None,
                LayoutFlags::NO_WRAP,
                frame,
            );
            let value = text::measure(res, &req, scale);
            let size = stat_size(value);
            let box_w = size[0].max(STAT_MIN_W);
            let top = c.y - STAT_RISE;
            let icon = Rect::new(right - STAT_ICON, top, STAT_ICON, STAT_ICON);
            let cell = Some(ImageCell {
                index: kind.icon_cell(),
                cell: STAT_CELL,
                sheet: STAT_SHEET,
            });
            skin::image(
                out,
                res,
                STAT_ICONS,
                cell,
                icon,
                scale,
                UNTINTED,
                Blend::Alpha,
            );
            let text_y = top + (STAT_ICON - value[1]) / 2.0 + STAT_TEXT_DROP;
            let req = TextRequest {
                rect: Rect::new(icon.x - value[0], text_y, value[0], value[1]),
                ..req
            };
            text::text(out, res, &req, scale);
            right -= box_w;
        }
        // What `layout` just laid out: the body, or the held one.
        if let Some(body) = self
            .shown_body(tip)
            .and(self.held_body.as_ref().map(|(_, r)| r.clone()))
        {
            let y = c.y + l.header + BODY_GAP;
            let req = self.request(
                &body,
                Rect::new(c.x, y, l.content[0], c.bottom() - y),
                u32::MAX,
                Some(BODY_COLOUR),
                0,
                BODY_FRAME,
            );
            text::text(out, res, &req, scale);
        }
    }

    #[allow(clippy::too_many_arguments, reason = "one TextRequest field each")]
    fn request<'a>(
        &self,
        text: &'a RichText,
        rect: Rect,
        style: u32,
        colour: Option<[u8; 4]>,
        flags: u32,
        frame: FrameId,
    ) -> TextRequest<'a> {
        TextRequest {
            text,
            rect,
            style,
            extra_effects: 0,
            colour,
            flags: LayoutFlags(flags),
            hovered_anchor: None,
            slots: &[],
            frame,
            generation: self.generation,
        }
    }
}

/// A stat's own size: `[value][icon]`, as tall as the taller.
fn stat_size(value: [Unit; 2]) -> [Unit; 2] {
    [value[0] + STAT_ICON, value[1].max(STAT_ICON)]
}

#[cfg(test)]
mod tests;
