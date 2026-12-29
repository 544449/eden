//! The in-world name tags: the name frames,
//! one per agent the agent view
//! shows a tag for (`eden_client::agent_text::NameEvent`), placed every
//! frame on their agents' projected anchors and kept from overlapping.
//!
//! - [`AgentNames::apply`] makes, updates and removes the tags.
//! - [`frame_size`]: a tag's size.
//! - [`bind_rect`]: a tag centred on its anchor, kept inside the view's sides.
//! - [`avoid`]: overlapping tags move apart.
//! - [`NameTag`]: the backing and the press.
//!
//! **Frame space is y-up**: the placement runs in it and converts to the tree's top-down rects only
//! at the end. So the avoidance sorts the tags bottom of the screen first and pushes an overlapping
//! tag **up** onto the one below it (`n.b = o.t`): name tags stack upward.
//!
//! **The title line**: the host sets it ([`AgentNames::set_title`]). The frame grows by the title
//! and `5` ([`frame_size_titled`]) **downward**: the y-up position is lowered by
//! `frame h − name h`, the name sits at y-up `H − nameH − 1` (the top) and the title (`W − 2` ×
//! `H − nameH − 6`) at `(1, 1)` (the bottom): the name stays on the anchor and the title sits
//! **under** it. A press hits only the name line with `10` of slack ([`name_hit`]).
//!
//! **The badges**: the player's beta-mode badges (`eden_client::qol::beta_modes`), set by the host
//! ([`AgentNames::set_badges`]). They show while the word is not zero; the frame widens by `4 +`
//! their native size ([`frame_size_badged`]) and they sit right of the name ([`badge_rect`]), one
//! mode icon (the creation screen's beta-box icons) per badge ([`badge_icons`]). Assumed: the tight
//! step follows the title as shown now.
//!
//! **The title box**: a titled tag's backing is the art [`TITLE_BACKING_ART`] as a nine-slice over
//! the frame grown `7` × `9` on every side ([`title_backing_rect`]); an untitled tag keeps the
//! solid box. The status marker (status bit 31, [`STATUS_MARKER_ART`]) sits right of the frame
//! ([`status_marker_rect`]).
//!
//! **Not built**: the badge tooltips; the backing's second material. A projected point maps into
//! the given rect as `((x + 1)/2·W, (y + 1)/2·H)`, `W`, `H` the rect's size, y-up and local to that
//! rect. Eden passes the root (assumed: the tags' parent spans the screen).

use std::collections::BTreeMap;

use eden_client::agent_text::{NameEvent, NameMessage};
use eden_client::chat::WireSink;
use eden_client::qol::beta_modes::BetaModes;
use eden_client::ui_strings::{StringKey, WireHandle};

use super::inspect::TextSource;
use super::measure::{Measure, label_size};
use super::screens::loading::faded;
use super::skin;
use super::strings::TextSlot;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::tree::{
    Tree, control::Control, control::FrameView, input::ButtonEvent, input::FrameEvent,
    input::MouseButton, input::Notify, spec::FrameSpec,
};
use super::{DrawList, FrameId, Rect, Resources, Unit};

/// A tag's child id: `agent + 0x3000000`.
pub const CHILD_ID_BASE: u32 = 0x300_0000;

/// The bound rect is the name line's native size plus `2.0 + 1.0` in each axis.
pub const BIND_PAD: Unit = 3.0;

/// The bound rect is kept this far inside the view's sides.
pub const VIEW_MARGIN: Unit = 1.0;

/// The frame is the name's width plus this...
pub const FRAME_PAD_W: Unit = 2.0;
/// ...and the name's height plus this (no title).
pub const FRAME_PAD_H: Unit = 1.0;

/// The name is measured at most this wide.
pub const NAME_WIDTH_MAX: Unit = 400.0;

/// The name line sits this far from the frame's left.
pub const NAME_LEFT: Unit = 1.0;

/// The plain backing: black at alpha `0x40`.
pub const BACKING: [u8; 4] = [0, 0, 0, 0x40];

/// With the backing bit and the title shown, the tag's backing is this art (32 × 32, layer 0), not
/// the solid box.
pub const TITLE_BACKING_ART: u32 = 143_005;
/// ... over the content rect grown by this on the left and the right...
pub const TITLE_BACKING_GROW_X: Unit = 7.0;
/// ... and this on the bottom and the top.
pub const TITLE_BACKING_GROW_Y: Unit = 9.0;

/// The status marker's art (two red flags, 32 × 32, layer 5).
pub const STATUS_MARKER_ART: u32 = 379_423;
/// The name tag's marker flag is the agent's status word bit 31. Its meaning is not known;
/// recorded, never gated on.
pub const STATUS_MARKER_BIT: u32 = 0x8000_0000;
/// The marker's square sits this far right of the frame...
pub const STATUS_MARKER_GAP: Unit = 3.0;
/// ... this far up (y-up `+2`) ...
pub const STATUS_MARKER_RAISE: Unit = 2.0;
/// ... grown by this on every side.
pub const STATUS_MARKER_GROW: Unit = 5.0;

/// A rect in y-up frame space, `{l, b, r, t}`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpRect {
    /// Left.
    pub l: Unit,
    /// Bottom.
    pub b: Unit,
    /// Right.
    pub r: Unit,
    /// Top.
    pub t: Unit,
}

/// A tag's bound rect of `size` at `point` in a `view`-sized game view: the rect centred on the
/// point, kept `VIEW_MARGIN` inside the sides (the vertical clamp never applies to a name tag), and
/// the frame's position (its rect's left and bottom).
#[must_use]
pub fn bind_rect(point: [Unit; 2], size: [Unit; 2], view: [Unit; 2]) -> (UpRect, [Unit; 2]) {
    let [px, py] = point;
    let [w, h] = size;
    let mut rect = UpRect {
        l: px - w * 0.5,
        b: py - h * 0.5,
        r: w * 0.5 + px,
        t: h * 0.5 + py,
    };
    let right = view[0] - VIEW_MARGIN;
    if right < rect.r {
        rect.l -= (rect.r - view[0]) + VIEW_MARGIN;
        rect.r = right;
    } else if rect.l < VIEW_MARGIN {
        rect.r += VIEW_MARGIN - rect.l;
        rect.l = VIEW_MARGIN;
    }
    (rect, [rect.l, rect.b])
}

/// The frame's size for a name line of native size `name`, without a title or badges.
#[must_use]
pub fn frame_size(name: [Unit; 2]) -> [Unit; 2] {
    frame_size_titled(name, None)
}

/// The frame's size with a title: width `max(name w, title w) + 2` (the name measured at most 400
/// wide), height `name h + title h + (title ? 5 : 0) + 1`.
#[must_use]
pub fn frame_size_titled(name: [Unit; 2], title: Option<[Unit; 2]>) -> [Unit; 2] {
    frame_size_badged(name, title, None)
}

/// [`frame_size_titled`] with the badge list shown (`badges`: its native size,
/// [`badge_native`]): the name line is `name w + 4 + badges w` wide; the badges
/// add no height.
#[must_use]
pub fn frame_size_badged(
    name: [Unit; 2],
    title: Option<[Unit; 2]>,
    badges: Option<[Unit; 2]>,
) -> [Unit; 2] {
    let [tw, th] = title.unwrap_or([0.0, 0.0]);
    let gap = if title.is_some() { TITLE_GAP } else { 0.0 };
    let line = name[0].min(NAME_WIDTH_MAX) + badges.map_or(0.0, |[bw, _]| BADGE_GAP + bw);
    [line.max(tw) + FRAME_PAD_W, name[1] + th + gap + FRAME_PAD_H]
}

/// The badges sit this far right of the name line.
pub const BADGE_GAP: Unit = 4.0;

/// A badge's natural side.
pub const BADGE_ICON: Unit = 64.0;

/// The step between two badges' left edges when the tag has no title ...
pub const BADGE_STEP_TIGHT: Unit = 16.0;
/// ...and without it.
pub const BADGE_STEP: Unit = 48.0;

/// A badge count (at most 32, a word's bits) as units.
fn badge_units(count: u32) -> Unit {
    Unit::from(u8::try_from(count).unwrap_or(u8::MAX))
}

/// The badge list's natural size for a badge word with `count` set bits:
/// `count · 64` wide, or `64 + 16 · (count − 1)` with `tight` (the tag has no
/// title); 64 high.
#[must_use]
pub fn badge_natural(count: u32, tight: bool) -> [Unit; 2] {
    let n = badge_units(count);
    let w = if count == 0 || !tight {
        n * BADGE_ICON
    } else {
        (n - 1.0) * BADGE_STEP_TIGHT + BADGE_ICON
    };
    [w, BADGE_ICON]
}

/// The badges' native size: the natural size scaled to fit `max` (an axis of `0` is unbounded; both
/// `0`: natural), never enlarged.
#[must_use]
pub fn badge_native(count: u32, tight: bool, max: [Unit; 2]) -> [Unit; 2] {
    let [w, h] = badge_natural(count, tight);
    if max == [0.0, 0.0] {
        return [w, h];
    }
    let sx = if max[0] == 0.0 { 1.0 } else { max[0] / w };
    let sy = if max[1] == 0.0 { 1.0 } else { max[1] / h };
    let s = if sy <= sx { sy } else { sx };
    let s = if s <= 1.0 { s } else { 1.0 };
    [w * s, h * s]
}

/// The badges' rect, frame-local top-down, in a tag `frame_w` wide whose name line is `name`: from
/// `name w + 3` and `2` above the frame, `frame_w − 1 − name w + 4 · count` wide and `name h + 4`
/// high (y-up `(nameW + 1 + 4 − 2, H − nameH − 1 − 2 + 1)`).
#[must_use]
pub fn badge_rect(frame_w: Unit, name: [Unit; 2], count: u32) -> Rect {
    Rect::new(
        NAME_LEFT + name[0] + BADGE_GAP - 2.0,
        -2.0,
        (frame_w - 1.0 - name[0]) + badge_units(count) * BADGE_GAP,
        name[1] + BADGE_GAP,
    )
}

/// The badges in a list of `size`: the scale `min(w / natural w, h / 64, 1)`, each badge
/// `round(64 · scale)` square, centred in the height, the next one `round(scale · step)` to the
/// right. Returns `(side, step, top)`, frame-local top-down.
#[must_use]
#[allow(clippy::similar_names, reason = "the scale and its side")]
pub fn badge_icons(count: u32, tight: bool, size: [Unit; 2]) -> (Unit, Unit, Unit) {
    let [w, _] = badge_natural(count, tight);
    let sx = size[0] / w;
    let sy = size[1] / BADGE_ICON;
    let s = if sy <= sx { sy } else { sx };
    let s = if s <= 1.0 { s } else { 1.0 };
    let side = (s * BADGE_ICON).round();
    let step = if tight { BADGE_STEP_TIGHT } else { BADGE_STEP };
    (side, (s * step).round(), (size[1] - side) * 0.5)
}

/// The gap between the title and the name.
pub const TITLE_GAP: Unit = 5.0;

/// The press's slack around the name line with a title.
pub const HIT_SLACK: Unit = 10.0;

/// The title's text style (`0` from every text data).
pub const TITLE_STYLE: u32 = 0;

/// The title's text generations sit this far from the name's (the two share
/// the tag's frame id). No glyph band needs it: `BandKey` holds the text.
const TITLE_GENERATION: u32 = 0x4000_0000;
/// A title's later lines sit this far from each other's generations.
const TITLE_LINE_GENERATION: u32 = 0x0100_0000;

/// The hit test of a clickable tag: the whole frame without a title, else the name line only, y-up
/// `y > H − (nameH + 10)` and `x < nameW + 10` — the name is the frame's top, so frame-local
/// top-down that is `y < nameH + 10`.
#[must_use]
pub fn name_hit(local: [Unit; 2], name: [Unit; 2], titled: bool) -> bool {
    !titled || (local[1] < name[1] + HIT_SLACK && local[0] < name[0] + HIT_SLACK)
}

/// The name line's top, frame-local top-down: y-up `H − nameH − 1` with height `nameH` is `1` from
/// the top.
pub const NAME_TOP: Unit = 1.0;

/// One tag in the avoidance list: its bound rect and its position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Avoiding {
    /// The bound rect.
    pub rect: UpRect,
    /// The frame position.
    pub position: [Unit; 2],
}

/// `max(a, b)`: `a <= b ? b : a`.
fn hi(a: Unit, b: Unit) -> Unit {
    if a <= b { b } else { a }
}

/// `min(a, b)`: `b <= a ? b : a`.
fn lo(a: Unit, b: Unit) -> Unit {
    if b <= a { b } else { a }
}

/// The avoidance pass: `tags` in registration order (Eden: agent order) become the list sorted by
/// vertical centre, bottom first (a later tag with an equal centre goes after); each tag is then
/// tested against the ones before it, and on an overlap in both axes it moves up onto the other
/// (`d = o.t − n.b` added to its rect and position) and the test starts again. Returns the sorted
/// order (indices into `tags`).
pub fn avoid(tags: &mut [Avoiding]) -> Vec<usize> {
    let centre = |a: &Avoiding| (a.rect.t - a.rect.b) * 0.5 + a.rect.b;
    let mut order: Vec<usize> = Vec::with_capacity(tags.len());
    for (i, tag) in tags.iter().enumerate() {
        let c = centre(tag);
        let at = order
            .iter()
            .position(|&j| tags.get(j).is_some_and(|o| c < centre(o)))
            .unwrap_or(order.len());
        order.insert(at, i);
    }
    for (k, &n) in order.iter().enumerate() {
        let placed = order.get(..k).unwrap_or(&[]);
        // Each push leaves the tag on top of the one it met, which it can
        // then never meet again: at most `k` pushes.
        let mut pushes = 0;
        'again: while pushes <= k {
            for &o in placed.iter().rev() {
                let (Some(&other), Some(tag)) = (tags.get(o), tags.get(n)) else {
                    continue;
                };
                let (n_rect, o_rect) = (tag.rect, other.rect);
                let across = hi(o_rect.l, n_rect.l) < lo(o_rect.r, n_rect.r);
                if across && hi(o_rect.b, n_rect.b) < lo(o_rect.t, n_rect.t) {
                    let d = o_rect.t - n_rect.b;
                    if let Some(tag) = tags.get_mut(n) {
                        tag.rect.t += d;
                        tag.rect.b += d;
                        tag.position[1] += d;
                    }
                    pushes = pushes.saturating_add(1);
                    continue 'again;
                }
            }
            break;
        }
    }
    order
}

/// ARGB as the tag's text colour: applied only when its alpha byte is not
/// zero (the name tag's colour rule); RGBA for the text request.
#[must_use]
pub const fn text_colour(argb: u32) -> Option<[u8; 4]> {
    let [a, r, g, b] = argb.to_be_bytes();
    if a == 0 { None } else { Some([r, g, b, a]) }
}

/// The titled tag's backing rect, the frame grown by
/// `r` moved so its top-left corner lands on a whole device pixel, as a
/// window's does. A name tag follows its agent to fractional positions, and
/// the backing art's edge is one texel: between pixels that line is lost to
/// sampling, so some tags showed their top border and some did not.
fn pixel_snapped(r: Rect, scale: &super::UiScale) -> Rect {
    let k = scale.px_per_unit;
    Rect {
        x: (r.x * k).round() / k,
        y: (r.y * k).round() / k,
        ..r
    }
}

/// [`TITLE_BACKING_GROW_X`] / [`TITLE_BACKING_GROW_Y`] on every side
/// (`{l − 7, b − 9, r + 7, t + 9}`).
#[must_use]
pub fn title_backing_rect(frame: Rect) -> Rect {
    Rect::new(
        frame.x - TITLE_BACKING_GROW_X,
        frame.y - TITLE_BACKING_GROW_Y,
        frame.w + 2.0 * TITLE_BACKING_GROW_X,
        frame.h + 2.0 * TITLE_BACKING_GROW_Y,
    )
}

/// The marker's rect: a square of the frame's height, its left edge [`STATUS_MARKER_GAP`] right of
/// the frame, raised [`STATUS_MARKER_RAISE`], grown [`STATUS_MARKER_GROW`] on every side (y-up:
/// `{r + 3 − 5, b + 2 − 5, r + 3 + h + 5, t + 2 + 5}`).
#[must_use]
pub fn status_marker_rect(frame: Rect) -> Rect {
    let side = frame.h + 2.0 * STATUS_MARKER_GROW;
    Rect::new(
        frame.x + frame.w + STATUS_MARKER_GAP - STATUS_MARKER_GROW,
        frame.y - STATUS_MARKER_RAISE - STATUS_MARKER_GROW,
        side,
        side,
    )
}

/// The name tag frame's control: the backing box and the name line.
#[derive(Debug)]
pub struct NameTag {
    agent: u32,
    handle: WireHandle,
    label: LabelText,
    colour: Option<[u8; 4]>,
    style: u32,
    effects: u32,
    backing: bool,
    clickable: bool,
    opacity: f32,
    /// The name line's native size, last measured.
    name: [Unit; 2],
    /// The title, set by the host: one line, or a ground item's sections a line
    /// each in its own colour (GWToolbox's `<c=…>` runs).
    title: Vec<TitleLine>,
    /// The title's native size, every line stacked, last measured (`None`:
    /// no title shown).
    title_size: Option<[Unit; 2]>,
    /// The player's badge word, set by the host.
    badges: BetaModes,
    /// The status marker ([`STATUS_MARKER_BIT`]), set by the host.
    status_marker: bool,
}

/// A tag's title line: its text (kept in the string service), colour, and
/// the text it was set from (a change submits a new handle).
#[derive(Debug)]
struct TitleLine {
    handle: WireHandle,
    label: LabelText,
    colour: Option<[u8; 4]>,
    text: eden_client::ui_strings::WireText,
    /// Its native size, last measured.
    size: [Unit; 2],
}

impl NameTag {
    fn new(message: &NameMessage, handle: WireHandle) -> Self {
        Self {
            agent: message.agent,
            handle,
            label: LabelText::Client(TextSlot::new(StringKey::Wire(handle))),
            colour: text_colour(message.colour),
            style: message.style,
            effects: message.effects,
            backing: message.backing,
            clickable: message.clickable,
            opacity: 1.0,
            name: [0.0, 0.0],
            title: Vec::new(),
            title_size: None,
            badges: BetaModes::NONE,
            status_marker: false,
        }
    }

    /// The badge word the tag shows.
    #[must_use]
    pub const fn badges(&self) -> BetaModes {
        self.badges
    }

    /// The badges are shown while the word is not zero; the tight step while no title shows.
    fn badge_layout(&self) -> Option<(u32, bool)> {
        (self.badges != BetaModes::NONE).then(|| (self.badges.count(), self.title_size.is_none()))
    }

    /// Whether a title line is shown.
    #[must_use]
    pub const fn titled(&self) -> bool {
        self.title_size.is_some()
    }

    /// Whether the host set a title (shown once its text lands).
    #[must_use]
    pub const fn title_set(&self) -> bool {
        !self.title.is_empty()
    }

    /// The agent.
    #[must_use]
    pub const fn agent(&self) -> u32 {
        self.agent
    }

    /// Takes clicks.
    #[must_use]
    pub const fn clickable(&self) -> bool {
        self.clickable
    }

    /// Draws its backing box.
    #[must_use]
    pub const fn backing(&self) -> bool {
        self.backing
    }

    /// The text colour, RGBA.
    #[must_use]
    pub const fn colour(&self) -> Option<[u8; 4]> {
        self.colour
    }

    /// The name line's effects.
    #[must_use]
    pub const fn effects(&self) -> u32 {
        self.effects
    }

    /// The opacity.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    fn measure(&self) -> Measure {
        Measure::line(self.style).effects(self.effects)
    }

    /// The badges, one mode icon per shown badge, left to right; each later one a layer lower
    /// (`0, −1, −2`), so drawn first.
    fn draw_badges(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::screens::char_create::name::{MODE_ICON_CELLS, MODE_ICONS};
        let Some((count, tight)) = self.badge_layout() else {
            return;
        };
        let list = badge_rect(view.rect.w, self.name, count);
        let (side, step, top) = badge_icons(count, tight, [list.w, list.h]);
        let shown: Vec<_> = self.badges.shown().collect();
        for (k, badge) in shown.iter().enumerate().rev() {
            let Some(&index) = MODE_ICON_CELLS.get(usize::from(badge.icon())) else {
                continue;
            };
            let x = badge_units(u32::try_from(k).unwrap_or(u32::MAX)) * step;
            let rect = Rect::new(
                view.rect.x + list.x + x,
                view.rect.y + list.y + top,
                side,
                side,
            );
            let cell = skin::ImageCell {
                index,
                cell: [64, 64],
                sheet: [256, 64],
            };
            skin::image(
                out,
                res,
                MODE_ICONS,
                Some(cell),
                rect,
                view.scale,
                [255; 4],
                super::Blend::Alpha,
            );
        }
    }
}

impl Control for NameTag {
    fn kind(&self) -> &'static str {
        "agent_name"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        // The name at the frame's top (y-up `H − nameH − 1`).
        let line = Rect::new(
            view.rect.x + NAME_LEFT,
            view.rect.y + NAME_TOP,
            self.name[0],
            self.name[1],
        );
        // The whole coded name is drawn: its wire runs fill the slots.
        let slots = now.slots();
        let req = TextRequest {
            text: now.rich(),
            rect: line,
            style: self.style,
            extra_effects: self.effects,
            colour: self.colour,
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let title = self.title_size.filter(|_| !self.title.is_empty());
        faded(self.opacity, out, |out| {
            if self.backing && title.is_some() {
                skin::nine_slice(
                    out,
                    res,
                    TITLE_BACKING_ART,
                    pixel_snapped(title_backing_rect(view.rect), view.scale),
                    view.scale,
                    [0xff; 4],
                    super::Blend::Alpha,
                );
            } else if self.backing {
                skin::solid(out, view.rect, view.scale, BACKING);
            }
            let _ = text::frame_layer_text(out, res, &req, view);
            // The title at y-up `(1, 1)`, under the name; its lines stacked top-down.
            if let Some([_, total]) = title {
                let mut top = view.rect.y + view.rect.h - FRAME_PAD_H - total;
                for (i, t) in (0u32..).zip(&self.title) {
                    let [w, h] = t.size;
                    let rect = Rect::new(view.rect.x + NAME_LEFT, top, w, h);
                    top += h;
                    let Some((line, generation)) = t.label.resolve(res) else {
                        continue;
                    };
                    let slots = line.slots();
                    let req = TextRequest {
                        text: line.rich(),
                        rect,
                        style: TITLE_STYLE,
                        extra_effects: 0,
                        colour: t.colour,
                        flags: LayoutFlags(LayoutFlags::NO_WRAP),
                        hovered_anchor: None,
                        slots: &slots,
                        frame: view.id,
                        // Each line its own band generation.
                        generation: generation
                            .wrapping_add(TITLE_GENERATION)
                            .wrapping_add(i.wrapping_mul(TITLE_LINE_GENERATION)),
                    };
                    let _ = text::frame_layer_text(out, res, &req, view);
                }
            }
            self.draw_badges(view, out, res);
            if self.status_marker {
                skin::image(
                    out,
                    res,
                    STATUS_MARKER_ART,
                    None,
                    status_marker_rect(view.rect),
                    view.scale,
                    [0xff; 4],
                    super::Blend::Alpha,
                );
            }
        });
    }

    fn hit_test(&self, local: [Unit; 2], _size: [Unit; 2]) -> bool {
        name_hit(local, self.name, self.titled())
    }

    /// No: a tag does not take the wheel, so the wheel over it reaches the game view, which zooms.
    fn takes_wheel(&self) -> bool {
        false
    }

    /// A left press on a clickable tag targets its agent with the press's double-click bit, as a
    /// world pick does ([`Notify::ClickAgent`]; a non-clickable tag is out of the hit test, so the
    /// click reaches the world).
    fn event(&mut self, _: &FrameView<'_>, _: FrameEvent) -> Option<Notify> {
        None
    }

    fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (self.clickable && ev.button == MouseButton::Primary && ev.pressed).then_some(
            Notify::ClickAgent {
                agent: self.agent,
                double: ev.double,
            },
        )
    }
}

/// One frame's input for a tag: the anchor's NDC (`None`: hidden) and the
/// fade's opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagInput {
    /// `eden_client::agent_text::place::project`.
    pub ndc: Option<[f32; 2]>,
    /// `eden_client::agent_text::place::fade_opacity`.
    pub opacity: f32,
}

/// The agent glyph's side (`16 × 16`).
pub const GLYPH_SIZE: Unit = 16.0;
/// The agent glyph's layer.
pub const GLYPH_LAYER: i32 = 6;
/// The target glyph's badge: action `0x80` (Interact), A (button 1) in the
/// default pad set.
pub const TARGET_BUTTON: u8 = 1;

/// The agent glyph: a pad button's badge over an agent, an agent text that joins the tags' avoid
/// pass.
#[derive(Debug)]
struct Glyph {
    button: u8,
}

impl Control for Glyph {
    fn kind(&self) -> &'static str {
        "agent_glyph"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use eden_client::keybinds::gamepad::input_guide::{
            BADGE_CELL, BADGE_SHEET, BADGE_SHEET_SIZE, badge_cell,
        };
        let Some(index) = badge_cell(self.button) else {
            return;
        };
        let cell = skin::ImageCell {
            index,
            cell: BADGE_CELL,
            sheet: BADGE_SHEET_SIZE,
        };
        skin::image(
            out,
            res,
            BADGE_SHEET,
            Some(cell),
            view.rect,
            view.scale,
            [0xff; 4],
            super::Blend::Alpha,
        );
    }
}

/// The marks over the party leaders' heads, by agent: what each shows, its
/// frame and its anchor's NDC (`None`: hidden).
type Marks = BTreeMap<u32, (party_mark::PartyMark, FrameId, Option<[f32; 2]>)>;

/// The tags, by agent, the party marks and the agent glyphs.
#[derive(Debug, Default)]
pub struct AgentNames {
    tags: BTreeMap<u32, FrameId>,
    /// The interaction list's glyph: its agent and frame.
    glyph: Option<(u32, FrameId)>,
    /// The target's glyph: its agent and frame.
    target_glyph: Option<(u32, FrameId)>,
    marks: Marks,
}

impl AgentNames {
    /// Agent `agent`'s tag frame.
    #[must_use]
    pub fn frame(&self, agent: u32) -> Option<FrameId> {
        self.tags.get(&agent).copied()
    }

    /// The agent whose tag is under the pointer (a clickable tag whose agent is valid is
    /// highlighted while hovered). The tree's hover is the topmost frame under the pointer, so of
    /// two overlapping tags the upper one.
    ///
    /// **OURS**: a tag that is not clickable (a transient-only one, the nearby names) is out of the
    /// hit test, as the client's, so its press reaches the world; it is hovered here over its whole
    /// rect when nothing but the world lies under the pointer, the topmost drawn first. The client
    /// hovers it through the cursor cone, which Eden does not port; without this the tag
    /// highlighted only where the world pick found the agent, near its middle. The hover makes it
    /// clickable.
    pub fn hovered_agent(&self, tree: &mut Tree) -> Option<u32> {
        let tag_of = |frame| {
            self.tags
                .iter()
                .find(|&(_, &f)| f == frame)
                .map(|(&agent, _)| agent)
        };
        if let Some(frame) = tree.hovered() {
            if let Some(mark) = tree.control_mut::<party_mark::Mark>(frame) {
                return Some(mark.agent);
            }
            let agent = tag_of(frame)?;
            return tree
                .control_mut::<NameTag>(frame)
                .filter(|tag| tag.clickable)
                .map(|_| agent);
        }
        let p = tree.pointer()?;
        // A held button freezes the hover, as the tree's own.
        if tree.has_capture() {
            return None;
        }
        // A frame under the pointer: a window (no tag hover), or a tag made
        // clickable since the pointer last moved.
        if let Some(top) = tree.hit_path(p).last().copied()
            && top != tree.root()
        {
            return tag_of(top);
        }
        // Every frame drawn is looked up: the tags by frame, once.
        let by_frame: BTreeMap<FrameId, u32> = self
            .tags
            .iter()
            .map(|(&agent, &frame)| (frame, agent))
            .collect();
        tree.paint_order().into_iter().rev().find_map(|frame| {
            let agent = *by_frame.get(&frame)?;
            (tree.shown(frame) && tree.rect(frame)?.hit(p)).then_some(agent)
        })
    }

    /// How many tags exist (shown or not).
    #[must_use]
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// One agent-view message: a show creates the frame (an existing one is updated), an update
    /// changes it (ignored when there is no frame), a hide destroys it. The name is kept in `sink`
    /// from the show to the hide.
    pub fn apply(&mut self, tree: &mut Tree, sink: &mut dyn WireSink, event: NameEvent) {
        match event {
            NameEvent::Show(message) => {
                if let Some(frame) = self.frame(message.agent) {
                    Self::update(tree, sink, frame, &message);
                } else {
                    let handle = sink.submit(message.name.clone());
                    let tag = NameTag::new(&message, handle);
                    let spec = FrameSpec::new(Rect::new(0.0, 0.0, 0.0, 0.0), Box::new(tag));
                    let frame = tree.add(tree.root(), spec);
                    tree.set_identity(frame, Some(CHILD_ID_BASE.wrapping_add(message.agent)), None);
                    tree.set_layer(frame, message.state.layer());
                    tree.set_mouse_enabled(frame, message.clickable);
                    tree.set_visible(frame, false);
                    self.tags.insert(message.agent, frame);
                }
            }
            NameEvent::Update(message) => {
                if let Some(frame) = self.frame(message.agent) {
                    Self::update(tree, sink, frame, &message);
                }
            }
            NameEvent::Hide(agent) => {
                if let Some(frame) = self.tags.remove(&agent) {
                    if let Some(tag) = tree.control_mut::<NameTag>(frame) {
                        sink.release(tag.handle);
                        for title in std::mem::take(&mut tag.title) {
                            sink.release(title.handle);
                        }
                    }
                    tree.remove(frame);
                }
            }
        }
    }

    /// An update: the new look, a new name handle (the old one released), the layer.
    fn update(tree: &mut Tree, sink: &mut dyn WireSink, frame: FrameId, message: &NameMessage) {
        let handle = sink.submit(message.name.clone());
        if let Some(tag) = tree.control_mut::<NameTag>(frame) {
            sink.release(tag.handle);
            let opacity = tag.opacity;
            // The label's slot is kept: the old name holds until the new
            // handle lands (the `strings` module doc's hold).
            let label = std::mem::replace(
                &mut tag.label,
                LabelText::Authored(eden_client::ui_art::RichText::default()),
            );
            // The title is the host's ([`Self::set_title`]): kept.
            let title = std::mem::take(&mut tag.title);
            let badges = tag.badges;
            let marker = tag.status_marker;
            *tag = NameTag::new(message, handle);
            tag.opacity = opacity;
            tag.title = title;
            tag.badges = badges;
            tag.status_marker = marker;
            tag.label = label;
            tag.label.set_client(StringKey::Wire(handle));
        }
        tree.set_layer(frame, message.state.layer());
        tree.set_mouse_enabled(frame, message.clickable);
    }

    /// Agent `agent`'s title line: `title`'s coded text and ARGB colour
    /// (applied only with a non-zero alpha, as the name's), or none. The text
    /// is kept in `sink` while shown; the same text again changes nothing.
    pub fn set_title(
        &mut self,
        tree: &mut Tree,
        sink: &mut dyn WireSink,
        agent: u32,
        title: Option<(eden_client::ui_strings::WireText, u32)>,
    ) {
        self.set_title_lines(tree, sink, agent, title.into_iter().collect());
    }

    /// [`Self::set_title`] as `lines`, stacked top-down, each its own coded
    /// text and ARGB colour (a ground item's sections, GWToolbox's
    /// `EncodedColouredString` per section); empty: no title.
    pub fn set_title_lines(
        &mut self,
        tree: &mut Tree,
        sink: &mut dyn WireSink,
        agent: u32,
        lines: Vec<(eden_client::ui_strings::WireText, u32)>,
    ) {
        let Some(tag) = self
            .frame(agent)
            .and_then(|frame| tree.control_mut::<NameTag>(frame))
        else {
            return;
        };
        let same = tag.title.len() == lines.len()
            && tag
                .title
                .iter()
                .zip(&lines)
                .all(|(old, (new, argb))| old.text == *new && old.colour == text_colour(*argb));
        if same {
            return;
        }
        for old in std::mem::take(&mut tag.title) {
            sink.release(old.handle);
        }
        tag.title_size = None;
        tag.title = lines
            .into_iter()
            .map(|(text, argb)| {
                let handle = sink.submit(text.clone());
                TitleLine {
                    handle,
                    label: LabelText::Client(TextSlot::new(StringKey::Wire(handle))),
                    colour: text_colour(argb),
                    text,
                    size: [0.0, 0.0],
                }
            })
            .collect();
    }

    /// Agent `agent`'s badge word, the player row's; a tag without one is left alone.
    pub fn set_badges(&mut self, tree: &mut Tree, agent: u32, badges: BetaModes) {
        if let Some(tag) = self
            .frame(agent)
            .and_then(|frame| tree.control_mut::<NameTag>(frame))
        {
            tag.badges = badges;
        }
    }

    /// Agent `agent`'s status word: bit 31 shows the marker ([`STATUS_MARKER_ART`]).
    pub fn set_status(&mut self, tree: &mut Tree, agent: u32, status: u32) {
        if let Some(tag) = self
            .frame(agent)
            .and_then(|frame| tree.control_mut::<NameTag>(frame))
        {
            tag.status_marker = status & STATUS_MARKER_BIT != 0;
        }
    }

    /// Every tag: `sink` gets their names back and the frames go.
    pub fn close(&mut self, tree: &mut Tree, sink: &mut dyn WireSink) {
        let agents: Vec<u32> = self.tags.keys().copied().collect();
        for agent in agents {
            self.apply(tree, sink, NameEvent::Hide(agent));
        }
        self.set_glyph(tree, None);
        self.set_target_glyph(tree, None);
        self.set_marks(tree, BTreeMap::new());
    }

    /// The marks this frame ([`party_mark`]), each with its anchor's NDC
    /// (`None`: off screen); the others go. A mark that shows something else
    /// is made anew, as the client's party change does.
    pub fn set_marks(
        &mut self,
        tree: &mut Tree,
        marks: BTreeMap<u32, (party_mark::PartyMark, Option<[f32; 2]>)>,
    ) {
        self.marks.retain(|agent, (shown, frame, _)| {
            let keep = marks.get(agent).is_some_and(|(now, _)| now == shown);
            if !keep {
                tree.remove(*frame);
            }
            keep
        });
        for (agent, (shown, ndc)) in marks {
            if let Some(old) = self.marks.get_mut(&agent) {
                old.2 = ndc;
            } else if let Some(frame) = party_mark::add(tree, agent, shown) {
                self.marks.insert(agent, (shown, frame, ndc));
            }
        }
    }

    /// Agent `agent`'s party mark: what it shows and its frame.
    #[must_use]
    pub fn mark(&self, agent: u32) -> Option<(party_mark::PartyMark, FrameId)> {
        self.marks
            .get(&agent)
            .map(|&(shown, frame, _)| (shown, frame))
    }

    /// The interaction list's glyph: pad `button`'s badge over `agent`, or
    /// none.
    pub fn set_glyph(&mut self, tree: &mut Tree, glyph: Option<(u32, u8)>) {
        put_glyph(tree, &mut self.glyph, glyph);
    }

    /// The target's glyph: pad `button`'s badge over `agent`, or none.
    pub fn set_target_glyph(&mut self, tree: &mut Tree, glyph: Option<(u32, u8)>) {
        put_glyph(tree, &mut self.target_glyph, glyph);
    }

    /// The interaction list's glyph: its agent and frame.
    #[must_use]
    pub const fn glyph(&self) -> Option<(u32, FrameId)> {
        self.glyph
    }

    /// The target's glyph: its agent and frame.
    #[must_use]
    pub const fn target_glyph(&self) -> Option<(u32, FrameId)> {
        self.target_glyph
    }
}

/// One agent glyph in `slot`: the old one goes first, before a new one is made.
fn put_glyph(tree: &mut Tree, slot: &mut Option<(u32, FrameId)>, glyph: Option<(u32, u8)>) {
    if let Some((agent, frame)) = *slot
        && let Some((new_agent, button)) = glyph
        && agent == new_agent
        && let Some(g) = tree.control_mut::<Glyph>(frame)
    {
        g.button = button;
        return;
    }
    if let Some((_, frame)) = slot.take() {
        tree.remove(frame);
    }
    let Some((agent, button)) = glyph else {
        return;
    };
    let root = tree.root();
    let frame = tree.add(
        root,
        FrameSpec::new(
            Rect::new(0.0, 0.0, GLYPH_SIZE, GLYPH_SIZE),
            Box::new(Glyph { button }),
        ),
    );
    tree.set_layer(frame, GLYPH_LAYER);
    tree.set_mouse_enabled(frame, false);
    tree.set_visible(frame, false);
    *slot = Some((agent, frame));
}

impl AgentNames {
    /// One frame's placement (bind, then avoid): each tag with an anchor on screen and a measured
    /// name is centred on it, the avoidance pass keeps them apart, and the frames move; the rest
    /// hide.
    pub fn place(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        inputs: &BTreeMap<u32, TagInput>,
    ) {
        let Some(root) = tree.rect(tree.root()) else {
            return;
        };
        let view = [root.w, root.h];
        let scale = *tree.scale();
        let mut shown = Vec::new();
        let mut placed = Vec::new();
        for (&agent, &frame) in &self.tags {
            let input = inputs.get(&agent).copied();
            let Some(tag) = tree.control_mut::<NameTag>(frame) else {
                continue;
            };
            if let Some(input) = input {
                tag.opacity = input.opacity;
            }
            // A coded name's literal runs are its slots (a player's
            // `0xaa9 %str1%` is nothing else): `label_size` fills them, as
            // the draw does; without them the line is empty and the frame
            // shrinks to its padding (a tiny box, no text).
            let size = label_size(res, &scale, &tag.label, &[], tag.measure());
            let (Some(ndc), Some(name)) = (input.and_then(|i| i.ndc), size) else {
                tree.set_visible(frame, false);
                continue;
            };
            tag.name = name;
            // The title line, once its text measures. Every line stacked: the
            // widest, the heights summed; shown once each line's text measures.
            // Every line is measured (and so asked for) each pass.
            let sizes: Vec<Option<[Unit; 2]>> = tag
                .title
                .iter_mut()
                .map(|t| {
                    let s = label_size(res, &scale, &t.label, &[], Measure::line(TITLE_STYLE))
                        .filter(|s| s[0] > 0.0)?;
                    t.size = s;
                    Some(s)
                })
                .collect();
            tag.title_size = if sizes.is_empty() {
                None
            } else {
                sizes
                    .into_iter()
                    .try_fold([0.0, 0.0], |[w, h]: [Unit; 2], s| {
                        let [sw, sh] = s?;
                        Some([w.max(sw), h + sh])
                    })
            };
            let point = [
                f32::midpoint(ndc[0], 1.0) * view[0],
                f32::midpoint(ndc[1], 1.0) * view[1],
            ];
            let bound = [name[0] + BIND_PAD, name[1] + BIND_PAD];
            let (rect, mut position) = bind_rect(point, bound, view);
            // The second use of the native size: the frame is `FRAME_PAD_H` taller than the name
            // line, so it sits that much lower. The badges' native size, at most as high as the
            // name and as wide as the 400 the name leaves.
            let badges = tag.badge_layout().map(|(count, tight)| {
                let left = NAME_WIDTH_MAX - (name[0].min(NAME_WIDTH_MAX) + BADGE_GAP);
                badge_native(count, tight, [left, name[1]])
            });
            let size = frame_size_badged(name, tag.title_size, badges);
            position[1] -= size[1] - name[1];
            shown.push((frame, size));
            placed.push(Avoiding { rect, position });
        }
        // The party marks: their whole frame is bound (they have no name line).
        for &(_, frame, ndc) in self.marks.values() {
            let size = tree
                .control_mut::<party_mark::Mark>(frame)
                .and_then(|m| m.measure(res, &scale));
            let (Some(ndc), Some(size)) = (ndc, size) else {
                tree.set_visible(frame, false);
                continue;
            };
            let point = [
                f32::midpoint(ndc[0], 1.0) * view[0],
                f32::midpoint(ndc[1], 1.0) * view[1],
            ];
            let bound = [size[0] + BIND_PAD, size[1] + BIND_PAD];
            let (rect, position) = bind_rect(point, bound, view);
            shown.push((frame, size));
            placed.push(Avoiding { rect, position });
        }
        // The glyphs, last: on their agent's anchor, pushed above a tag there.
        for (agent, frame) in [self.target_glyph, self.glyph].into_iter().flatten() {
            match inputs.get(&agent).and_then(|i| i.ndc) {
                Some(ndc) => {
                    let point = [
                        f32::midpoint(ndc[0], 1.0) * view[0],
                        f32::midpoint(ndc[1], 1.0) * view[1],
                    ];
                    let size = [GLYPH_SIZE, GLYPH_SIZE];
                    let (rect, position) = bind_rect(point, size, view);
                    shown.push((frame, size));
                    placed.push(Avoiding { rect, position });
                }
                None => tree.set_visible(frame, false),
            }
        }
        avoid(&mut placed);
        for ((frame, size), tag) in shown.into_iter().zip(placed) {
            let [x, y] = tag.position;
            tree.move_rect(
                frame,
                Rect::new(x, view[1] - (y + size[1]), size[0], size[1]),
            );
            tree.set_visible(frame, true);
        }
    }
}

pub mod party_mark;
#[cfg(test)]
mod tests;
