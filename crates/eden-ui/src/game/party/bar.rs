//! A party row's health bar: the fill and frame of a progress bar, with the two
//! labels (profession tag and name) inside it.
//!
//! | Here | Client |
//! |---|---|
//! | [`MemberBar`], [`BarFill`] | skin by status, the placeholder |
//! | [`fill_source`] | the fill textures |
//! | [`fill_quads`] | the fill's quads |
//! | [`FRAME_ART`] | the frame: 205438, 16×16 template, inset 2 |
//! | [`health_cap`], [`DEEP_WOUND_CAP`] | Deep Wound (`0x20`): fill × 0.8, and the cap overlay (source 7, 205433) over the rest |
//! | [`health_dots`], [`dots_rect`] | the dots: enchanted, conditioned, hexed, weapon spell (143004), docked right |
//! | the labels | the profession tag, 6, the name, each `0x86`; effects `0x10` |
//! | a press | left button: the agent re-selected as the manual target ([`Notify::SelectAgent`]); a double click: its default world action too ([`Notify::ActAgent`]) |
//!
//! The party window's bars show health, the placeholder, agent tracking and the
//! selection overlays — **no energy bar**. So the native height is
//! [`BAR_HEIGHT`].
//!
//! Eden's divergences: no skin cross-fade (0.2 s), no cap from the character
//! stat (only Deep Wound's), no hi-dpi `+4`. The hover/selected ring and the
//! selected name's gold are drawn ([`RING_HOVER`], [`LABEL_SELECTED`]).

use eden_client::target_bar::{self, Dots};
use eden_client::ui_strings::StringKey;

use super::super::scale::UiScale;
use super::super::skin::{self, ImageCell, image_uv};
use super::super::strings::{Shown, TextSlot, shown, slot_values};
use super::super::target;
use super::super::text::{self, LayoutFlags, TextRequest, effect};
use super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, MouseButton, Notify, Rect,
    Resources, TextureRef, Unit,
};
use super::{BarView, ready};

/// A party bar's native height, without the HUD globe.
pub const BAR_HEIGHT: Unit = 22.0;
/// The bar's client border, `{2, 2, 2, 2}`.
pub const BAR_BORDER: Unit = 2.0;
/// The bar frame: 205438, a 16×16 template over the client grown by 2.
pub const FRAME_ART: u32 = 205_438;
/// The fill textures by fill source 0.=9: bleeding,
/// degen hex, disconnected, energy, green, health, violet, the cap overlay,
/// poisoned, unavailable. Each 16×16.
pub const FILL_ART: [u32; 10] = [
    205_426, 205_427, 205_428, 205_429, 205_430, 205_431, 205_432, 205_433, 205_434, 205_436,
];
/// Fill sources 10–17, skin 5 in team-colour mode: 205435 shifted by the team
/// colour.
pub const TEAM_FILL_ART: u32 = 205_435;
/// Colour id 8: no tint (`COLOR_IDS`); skin 5 at it is source 5.
const NO_TINT: u32 = 8;
/// The colour for an invalid agent, and the shift row colour 0 takes.
const GREY_TEAM: u32 = 7;
/// A fill texture's side, texels.
const FILL_TEXELS: u32 = 16;
/// The head quad spans `[x − 6, x + 12]`.
const HEAD_BEFORE: Unit = 6.0;
/// See [`HEAD_BEFORE`].
const HEAD_AFTER: Unit = 12.0;
/// `x = round((w + 1)·f + left)`: the head's place.
const EDGE_SPAN: Unit = 1.0;
/// The name label's left inset in the bar (2.0 for a living character).
const LABEL_INSET: Unit = 2.0;
/// The gap between the tag and the name.
const TAG_GAP: Unit = 6.0;
/// The labels sit one unit lower than the client's middle.
const LABEL_DROP: Unit = 1.0;
/// The first trim from the left, before the tick.
const TICK_LEFT: Unit = 3.0;
/// The labels' colour (connected, alive, present, unselected).
const LABEL_COLOUR: [u8; 4] = [0xff; 4];
/// The name label's colour for a dead agent (`0xFFA0A0A0`).
pub const LABEL_DEAD: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// The labels of a player who is not in the world (`0xFF808080`), before
/// every other state.
pub const LABEL_NOT_CONNECTED: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// The labels of a member whose agent is not in view (`0xFFC0C0C0`): after
/// dead, before selected.
pub const LABEL_ABSENT: [u8; 4] = [0xc0, 0xc0, 0xc0, 0xff];
/// The name label's colour for the selected agent in the party window's bars
/// (`0xFFFFEB46`).
pub const LABEL_SELECTED: [u8; 4] = [0xff, 0xeb, 0x46, 0xff];
/// The hover / selected ring (layer 9): a 16×16 template over the client rect grown
/// by 2, op 7, flags `0x1a`: hovered only 205439, selected only 205440, both 205441.
pub const RING_HOVER: u32 = 205_439;
/// See [`RING_HOVER`].
pub const RING_SELECTED: u32 = 205_440;
/// See [`RING_HOVER`].
pub const RING_BOTH: u32 = 205_441;
/// The faint variant: every model of the bar — fill, cap, frame, ring — is
/// drawn at alpha `0x3C`.
pub const FAINT_BAR_ALPHA: u8 = 0x3c;
/// … and the name line's opacity is 0.5.
pub const FAINT_NAME_OPACITY: f32 = 0.5;

/// Status bits the health update reads.
pub mod status {
    /// Bleeding: skin 0.
    pub const BLEEDING: u32 = 0x1;
    /// Dead: the fraction reads 0.
    pub const DEAD: u32 = 0x10;
    /// Deep Wound: the bar is capped at [`super::DEEP_WOUND_CAP`].
    pub const DEEP_WOUND: u32 = 0x20;
    /// Poisoned or diseased: skin 7.
    pub const POISONED: u32 = 0x40;
    /// A degeneration hex: skin 1.
    pub const DEGEN_HEX: u32 = 0x400;
}

/// What the health bar fills from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarFill {
    /// A status record: the current fraction and the status word.
    Stat {
        /// The current health, `0..=1`.
        fraction: f32,
        /// The status word.
        status: u32,
        /// The agent's combo state: the dagger combo state the player holds
        /// on this agent (`92 ComboState`), `0` none.
        combo: u8,
    },
    /// No status record: the full skin-5 placeholder bar.
    Placeholder,
    /// A player who is not in the world, whatever the status record says:
    /// the empty bar of the disconnected skin, no dots.
    NotConnected,
    /// A skin and fill the caller chose (the target bar with no status
    /// record: skin 8).
    Skin {
        /// The skin (fill source by [`fill_source`]).
        skin: u8,
        /// The drawn fill, `0..=1`.
        fraction: f32,
    },
}

/// The skin and fraction.
pub fn health_skin(fill: BarFill) -> (u8, f32) {
    match fill {
        BarFill::Placeholder => (SKIN_HEALTH, 1.0),
        BarFill::NotConnected => (SKIN_DISCONNECTED, 0.0),
        BarFill::Skin { skin, fraction } => (skin, fraction.clamp(0.0, 1.0)),
        BarFill::Stat {
            fraction, status, ..
        } => {
            let skin = if status & status::POISONED != 0 {
                SKIN_POISONED
            } else if status & status::BLEEDING != 0 {
                SKIN_BLEEDING
            } else if status & status::DEGEN_HEX != 0 {
                SKIN_DEGEN
            } else {
                SKIN_HEALTH
            };
            let fraction = if status & status::DEAD != 0 {
                0.0
            } else {
                fraction.clamp(0.0, 1.0)
            };
            (skin, fraction * health_cap(fill))
        }
    }
}

/// Deep Wound's cap: the bar's reach and the fill's scale.
pub const DEEP_WOUND_CAP: f32 = 0.8;

/// The reach of the bar, 1 but under Deep Wound ([`DEEP_WOUND_CAP`]): the
/// character stat is not tracked. Dead keeps it. The party bars and
/// [`super::super::stat_globe`] both read it here.
pub fn health_cap(fill: BarFill) -> f32 {
    match fill {
        BarFill::Stat { status, .. } if status & status::DEEP_WOUND != 0 => DEEP_WOUND_CAP,
        _ => 1.0,
    }
}

/// The cap overlay's fill source (layer 5): 205433, clear left of the head,
/// grey right of it.
const CAP_SOURCE: usize = 7;

/// The dots for a bar with a status record: the four status dots and the dagger
/// combo dot (the agent's combo state for any character, not only the target).
pub fn health_dots(fill: BarFill) -> Option<Dots> {
    match fill {
        BarFill::Stat { status, combo, .. } => Some(target_bar::dots(status, combo)),
        _ => None,
    }
}

/// After the trims (3 left, 4 right) the dots dock right, centred down, at `{16
/// · n, 16}`, then 4 more off the right. Returns the dots' rect and the right
/// edge left for the labels.
pub fn dots_rect(r: Rect, dots: &Dots) -> (Rect, Unit) {
    let right = r.x + r.w - DOCK_RIGHT;
    let n = target::DotFrame::cells(dots).len();
    let w = target::DOT_SIDE * Unit::from(u16::try_from(n).unwrap_or(u16::MAX));
    let side = target::DOT_SIDE.min(r.h);
    let rect = Rect::new(right - w, r.y + (r.h - side) * 0.5, w, side);
    (rect, rect.x - DOCK_RIGHT)
}

/// The right trim, before the dots and again after them.
const DOCK_RIGHT: Unit = 4.0;

/// Skin 0, bleeding.
const SKIN_BLEEDING: u8 = 0;
/// Skin 1, a degeneration hex.
const SKIN_DEGEN: u8 = 1;
/// Skin 2, disconnected.
const SKIN_DISCONNECTED: u8 = 2;
/// Skin 5, normal health.
const SKIN_HEALTH: u8 = 5;
/// Skin 7, poisoned or diseased.
const SKIN_POISONED: u8 = 7;

/// The fill source for `skin` at colour 8: skins 0..=6 are their own source, 7
/// → 8, 8 → 9, anything else none.
pub const fn fill_source(skin: u8) -> Option<usize> {
    match skin {
        0..=6 => Some(skin as usize),
        7 => Some(8),
        8 => Some(9),
        _ => None,
    }
}

/// The fill's quads over the client rect `r` at `fraction`, each `(rect, u0,
/// u1)` with `u` in texels `0..=16`: the solid fill left of the head (the first
/// column stretched), the head (the 16 texels over 18 units, texel 0 at `x −
/// 6`), the empty part right of it (the last column). The head's `x` rounds to
/// nearest, halves away from zero.
pub fn fill_quads(r: Rect, fraction: f32) -> Vec<(Rect, Unit, Unit)> {
    let (left, right) = (r.x, r.x + r.w);
    let x = ((r.w + EDGE_SPAN) * fraction + left).round();
    let (h0, h1) = (x - HEAD_BEFORE, x + HEAD_AFTER);
    let (c0, c1) = (h0.max(left), h1.min(right));
    let texels = to_unit(FILL_TEXELS);
    let u_at = |at: Unit| (at - h0) / (h1 - h0) * texels;
    let mut out = Vec::new();
    if c0 > left {
        out.push((Rect::new(left, r.y, c0 - left, r.h), 0.0, 0.0));
    }
    if c1 > c0 {
        out.push((Rect::new(c0, r.y, c1 - c0, r.h), u_at(c0), u_at(c1)));
    }
    if right > c1 {
        out.push((Rect::new(c1, r.y, right - c1, r.h), texels, texels));
    }
    out
}

/// Draws the fill with texture `art` over `client` at `fraction`.
fn draw_fill(
    out: &mut DrawList,
    image: Option<(TextureRef, [u32; 2])>,
    client: Rect,
    fraction: f32,
    scale: &UiScale,
) {
    let Some((tex, size)) = image else {
        return;
    };
    for (quad, u0, u1) in fill_quads(client, fraction) {
        let [s0, t0, s1, t1] = image_uv([0, 0], size, size);
        let texels = to_unit(FILL_TEXELS);
        let span = s1 - s0;
        let uv = [s0 + span * (u0 / texels), t0, s0 + span * (u1 / texels), t1];
        out.push_quad(
            scale.to_device(quad),
            uv,
            tex,
            ready::UNTINTED,
            Blend::Alpha,
        );
    }
}

/// The native health bar in `r` (the bar's fill, the
/// Deep Wound cap overlay and the 205438 frame, as [`MemberBar`] draws
/// them), for a window that draws its rows itself (the Enemy window).
pub fn draw_health_bar(
    out: &mut DrawList,
    res: &mut Resources,
    r: Rect,
    fill: BarFill,
    scale: &UiScale,
) {
    let client = bar_client(r);
    let (skin, fraction) = health_skin(fill);
    let art = fill_source(skin).and_then(|s| FILL_ART.get(s).copied());
    let image = art.and_then(|a| res.image(a));
    draw_fill(out, image, client, fraction, scale);
    // The cap overlay over the part the bar cannot reach.
    let cap = health_cap(fill);
    if cap < 1.0 {
        let image = FILL_ART.get(CAP_SOURCE).and_then(|&a| res.image(a));
        draw_fill(out, image, client, cap, scale);
    }
    skin::nine_slice(out, res, FRAME_ART, r, scale, ready::UNTINTED, Blend::Alpha);
}

/// The health bar in team-colour mode: skin 5 whatever the status, no cap,
/// colour `colour` (the agent's team color id); the fill is source `10 +
/// colour` ([`TEAM_FILL_ART`] shifted), or source 5 at `NO_TINT` and above.
pub fn draw_team_health_bar(
    out: &mut DrawList,
    res: &mut Resources,
    r: Rect,
    (fraction, colour): (f32, u32),
    scale: &UiScale,
) {
    let image = if colour >= NO_TINT {
        fill_source(SKIN_HEALTH)
            .and_then(|s| FILL_ART.get(s))
            .and_then(|&a| res.image(a))
    } else {
        let row = if colour == 0 { GREY_TEAM } else { colour };
        res.image_colour_shifted(TEAM_FILL_ART, row)
    };
    draw_fill(out, image, bar_client(r), fraction, scale);
    skin::nine_slice(out, res, FRAME_ART, r, scale, ready::UNTINTED, Blend::Alpha);
}

/// Team-colour mode for a bar (`team`, its colour) showing `agent`: a status
/// record's fraction (0 dead, the status's skins and cap ignored) and colour,
/// 7 for no agent; `None` draws the plain bar (no team mode, or no record: the
/// placeholder is skin 5 at colour 8).
#[must_use]
pub fn team_fill(fill: BarFill, team: Option<u32>, agent: Option<u32>) -> Option<(f32, u32)> {
    let (
        colour,
        BarFill::Stat {
            fraction, status, ..
        },
    ) = (team?, fill)
    else {
        return None;
    };
    let colour = if agent.is_some() { colour } else { GREY_TEAM };
    let fraction = if status & status::DEAD != 0 {
        0.0
    } else {
        fraction
    };
    Some((fraction.clamp(0.0, 1.0), colour))
}

/// The ring over the bar `r` for a bar under the pointer and / or selected;
/// none for neither. Shared with the Enemy window's rows.
pub fn draw_ring(
    out: &mut DrawList,
    res: &mut Resources,
    r: Rect,
    [hovered, selected]: [bool; 2],
    scale: &UiScale,
) {
    let ring = match (hovered, selected) {
        (true, true) => Some(RING_BOTH),
        (false, true) => Some(RING_SELECTED),
        (true, false) => Some(RING_HOVER),
        (false, false) => None,
    };
    if let Some(art) = ring {
        skin::nine_slice(out, res, art, r, scale, ready::UNTINTED, Blend::Alpha);
    }
}

/// The dots for the bar `r` showing `fill`, docked right ([`dots_rect`]);
/// returns the right edge left for the labels. Shared with the Enemy window's
/// rows.
pub fn draw_member_dots(
    out: &mut DrawList,
    res: &mut Resources,
    r: Rect,
    fill: BarFill,
    scale: &UiScale,
) -> Unit {
    match health_dots(fill) {
        Some(dots) => {
            let (rect, right) = dots_rect(r, &dots);
            target::draw_dots(out, res, rect, scale, &dots);
            right
        }
        None => r.x + r.w - DOCK_RIGHT,
    }
}

/// The labels' band in the bar `r` from `left` to `right`
/// (one unit below the client's top, its height).
#[must_use]
pub fn label_band(r: Rect, left: Unit, right: Unit) -> Rect {
    let client = bar_client(r);
    Rect::new(
        left,
        client.y + LABEL_DROP,
        (right - left).max(0.0),
        client.h,
    )
}

/// Where the labels start in the bar `r` without the tick: [`TICK_LEFT`] is
/// trimmed with or without one, then the name's inset.
#[must_use]
pub fn label_left(r: Rect) -> Unit {
    r.x + TICK_LEFT + LABEL_INSET
}

/// The client: the name's colour, dead before selected (selected gold only
/// in the party window's bars).
#[must_use]
pub fn name_colour(dead: bool, selected: bool) -> [u8; 4] {
    match (dead, selected) {
        (true, _) => LABEL_DEAD,
        (false, true) => LABEL_SELECTED,
        (false, false) => LABEL_COLOUR,
    }
}

/// Whether `fill`'s status record says dead.
#[must_use]
pub const fn is_dead(fill: BarFill) -> bool {
    matches!(fill, BarFill::Stat { status, .. } if status & status::DEAD != 0)
}

fn bar_client(r: Rect) -> Rect {
    Rect::new(
        r.x + BAR_BORDER,
        r.y + BAR_BORDER,
        (r.w - 2.0 * BAR_BORDER).max(0.0),
        (r.h - 2.0 * BAR_BORDER).max(0.0),
    )
}

fn to_unit(n: u32) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// One party member's bar: the fill, the profession tag and the name.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent control states")]
pub struct MemberBar {
    fill: BarFill,
    tag: Option<TextSlot>,
    name: TextSlot,
    /// The party signal's tick: `None` without one, else whether it shows. A
    /// hidden one keeps its room.
    tick: Option<bool>,
    /// The agent is dead ([`LABEL_DEAD`]).
    dead: bool,
    /// The agent is not in view ([`LABEL_ABSENT`]).
    absent: bool,
    /// The agent a press selects (`None`: no agent yet, nothing selected).
    agent: Option<u32>,
    /// The manual target is this bar's agent.
    selected: bool,
    /// The compact variant: no dot frame.
    compact: bool,
    /// Compact only: the width a host's own dot frame takes off the labels'
    /// right ([`Self::set_label_reserve`]).
    label_reserve: Unit,
    /// The name is centred ([`Self::set_name_centred`]).
    name_centred: bool,
    /// The faint variant: [`FAINT_BAR_ALPHA`], [`FAINT_NAME_OPACITY`].
    faint: bool,
    /// Team-colour mode and the agent's team colour
    /// ([`Self::team_coloured`]).
    team: Option<u32>,
}

impl MemberBar {
    /// A bar labelled `tag` (the profession tag, `None` for none) and `name`.
    pub fn new(fill: BarFill, tag: Option<StringKey>, name: StringKey) -> Self {
        let mut bar = Self {
            fill,
            tag: None,
            name: TextSlot::new(name),
            tick: None,
            dead: false,
            absent: false,
            agent: None,
            selected: false,
            compact: false,
            label_reserve: 0.0,
            name_centred: false,
            faint: false,
            team: None,
        };
        bar.set(fill, tag, name);
        bar
    }

    /// The bar of a party row.
    #[must_use]
    pub fn of(row: &BarView) -> Self {
        let mut bar = Self::new(row.fill, row.tag, row.name);
        bar.show(row);
        bar
    }

    /// Shows a party row.
    pub fn show(&mut self, row: &BarView) {
        self.set(row.fill, row.tag, row.name);
        self.agent = row.agent;
        self.absent = row.absent;
    }

    /// The labels' colour: not connected, dead, absent, selected, in that
    /// order.
    #[must_use]
    pub fn label_colour(&self) -> [u8; 4] {
        if self.fill == BarFill::NotConnected {
            LABEL_NOT_CONNECTED
        } else if self.absent && !self.dead {
            LABEL_ABSENT
        } else {
            name_colour(self.dead, self.selected)
        }
    }

    /// The faint variant: the observed-parties panels' bars. Its models draw
    /// at [`FAINT_BAR_ALPHA`], its name at [`FAINT_NAME_OPACITY`].
    #[must_use]
    pub const fn faint(mut self) -> Self {
        self.faint = true;
        self
    }

    /// The team-colour variant: the observed-parties panels' bars; its health
    /// fills in `colour` (the agent's team color id,
    /// [`draw_team_health_bar`]).
    #[must_use]
    pub const fn team_coloured(mut self, colour: u32) -> Self {
        self.team = Some(colour);
        self
    }

    /// A team-colour bar's colour changed (no effect on another bar).
    pub fn set_team_colour(&mut self, colour: u32) {
        if self.team.is_some() {
            self.team = Some(colour);
        }
    }

    /// The team-colour variant's colour, `None` for another bar.
    #[must_use]
    pub const fn team_colour(&self) -> Option<u32> {
        self.team
    }

    /// Whether it is the faint variant.
    #[must_use]
    pub const fn is_faint(&self) -> bool {
        self.faint
    }

    /// The compact variant: no status dots.
    #[must_use]
    pub const fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// A compact bar whose host draws the dots over its right end (the
    /// target window): the labels stop `w` further left, where the bar's own
    /// dots would dock.
    pub const fn set_label_reserve(&mut self, w: Unit) {
        self.label_reserve = w;
    }

    /// Centres the name: a character's name docks left, anything else's (an
    /// item, a gadget) is centred.
    pub const fn set_name_centred(&mut self, centred: bool) {
        self.name_centred = centred;
    }

    /// Whether it is the compact variant (no status dots).
    #[must_use]
    pub const fn is_compact(&self) -> bool {
        self.compact
    }

    /// The agent the bar shows: a press selects it.
    pub fn set_agent(&mut self, agent: Option<u32>) {
        self.agent = agent;
    }

    /// The member's agent (the Bonds widget's rows).
    #[must_use]
    pub const fn agent(&self) -> Option<u32> {
        self.agent
    }

    /// The manual target is `target`: the bar is selected when it shows that
    /// agent.
    pub fn set_selected(&mut self, target: Option<u32>) {
        self.selected = self.agent.is_some() && self.agent == target;
    }

    /// Whether the bar draws selected.
    pub fn selected(&self) -> bool {
        self.selected
    }

    /// The agent is dead: the labels draw [`LABEL_DEAD`].
    pub fn set_dead(&mut self, dead: bool) {
        self.dead = dead;
    }

    /// The tick ([`Self::tick`]'s field).
    pub fn set_tick(&mut self, tick: Option<bool>) {
        self.tick = tick;
    }

    /// Whether the tick shows.
    pub fn tick(&self) -> bool {
        self.tick == Some(true)
    }

    /// Where the labels start in the bar `r`: past the tick's room and a left
    /// trim of 2.
    pub fn labels_left(&self, r: Rect) -> Unit {
        let left = label_left(r);
        self.tick.map_or(left, |_| {
            let tick = Self::tick_rect(r);
            left.max(tick.x + tick.w + LABEL_INSET)
        })
    }

    /// The tick's rect in the bar `r` (3 from the left, at its native
    /// [`TICK_SIZE`](super::ready::TICK_SIZE), vertically centred, its width
    /// consumed).
    pub fn tick_rect(r: Rect) -> Rect {
        let side = super::ready::TICK_SIZE;
        Rect::new(r.x + TICK_LEFT, r.y + (r.h - side) * 0.5, side, side)
    }

    /// Shows `fill`, `tag` and `name`; the slots keep their generations.
    /// The name's text slot (tests: what it holds).
    pub fn name_slot(&self) -> &TextSlot {
        &self.name
    }

    /// [`Self::set`] for another agent: fresh text slots, so the
    /// old agent's name and tag are not held while the new ones resolve
    /// (`TextSlot`'s hold: a fresh slot draws nothing until its key lands,
    /// or the key's text at once when the store already has it).
    pub fn set_other(&mut self, fill: BarFill, tag: Option<StringKey>, name: StringKey) {
        self.tag = None;
        self.name = TextSlot::new(name);
        self.set(fill, tag, name);
    }

    /// The bar's values and labels.
    pub fn set(&mut self, fill: BarFill, tag: Option<StringKey>, name: StringKey) {
        self.fill = fill;
        self.dead = is_dead(fill);
        match (&mut self.tag, tag) {
            (Some(slot), Some(key)) => slot.set_key(key),
            (slot, key) => *slot = key.map(TextSlot::new),
        }
        self.name.set_key(name);
    }

    /// What it fills from.
    pub fn fill(&self) -> BarFill {
        self.fill
    }

    /// Draws one label at `at` (left edge, the bar's text band); returns its
    /// width, 0 while it loads.
    fn label(
        &self,
        slot: &TextSlot,
        at: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) -> Unit {
        let Some((text, generation)) = shown(slot, res.strings()) else {
            return 0.0;
        };
        // A coded player name is wire runs: its slots carry the glyphs.
        let slots = match &text {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: text.rich(),
            rect: at,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(self.label_colour()),
            flags: LayoutFlags(
                LayoutFlags::V_CENTRE
                    | LayoutFlags::NO_WRAP
                    | if self.name_centred {
                        LayoutFlags::H_CENTRE
                    } else {
                        0
                    },
            ),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let width = text::measure(res, &req, view.scale)[0];
        // The label stops at its band's right edge.
        text::client_text(out, res, &req, view, at);
        width
    }
}

impl Control for MemberBar {
    fn kind(&self) -> &'static str {
        "party_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        // The bar's models, faded together when faint.
        let models = out.mark();
        match team_fill(self.fill, self.team, self.agent) {
            Some(team) => draw_team_health_bar(out, res, r, team, view.scale),
            None => draw_health_bar(out, res, r, self.fill, view.scale),
        }
        // Mouse over the bar or selected → the ring over the client grown by
        // 2 (= `r`).
        draw_ring(out, res, r, [view.hovered, self.selected], view.scale);
        if self.faint {
            out.fade_from(models, f32::from(FAINT_BAR_ALPHA) / 255.0);
        }
        let left = self.labels_left(r);
        if self.tick() {
            let tick = Self::tick_rect(r);
            let cell = ImageCell {
                index: ready::TICK_CELL,
                cell: ready::TICK_CELL_SIZE,
                sheet: ready::TICK_SHEET,
            };
            skin::image(
                out,
                res,
                ready::TICK_ART,
                Some(cell),
                tick,
                view.scale,
                ready::UNTINTED,
                Blend::Alpha,
            );
        }
        let label_right = if self.compact {
            r.x + r.w - DOCK_RIGHT - self.label_reserve
        } else {
            draw_member_dots(out, res, r, self.fill, view.scale)
        };
        let mut at = label_band(r, left, label_right);
        let name_line = out.mark();
        if let Some(tag) = &self.tag {
            let w = self.label(tag, at, view, out, res);
            if w > 0.0 {
                let past_tag = w + TAG_GAP;
                at = Rect::new(at.x + past_tag, at.y, (at.w - past_tag).max(0.0), at.h);
            }
        }
        if self.name_centred {
            // The left trim is the left-docked name's alone.
            at = Rect::new(at.x - LABEL_INSET, at.y, at.w + LABEL_INSET, at.h);
        }
        self.label(&self.name, at, view, out, res);
        if self.faint {
            out.fade_from(name_line, FAINT_NAME_OPACITY);
        }
    }

    /// A press selects the agent; in an outpost the host's
    /// `PartyWindow::select_member` answers the same notify. Not built: the
    /// Ctrl chat alert (not the party's).
    fn event(&mut self, _: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let agent = self.agent?;
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::SelectAgent { agent })
    }

    /// A double click: the default world action ([`Notify::ActAgent`]).
    fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let agent = self.agent?;
        (ev.button == MouseButton::Primary && ev.pressed && ev.double)
            .then_some(Notify::ActAgent { agent })
    }
}
