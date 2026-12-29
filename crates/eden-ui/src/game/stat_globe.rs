//! The player's own health and energy bars: `L"StatHealth"` and
//! `L"StatEnergy"`.
//!
//! - [`StatView::health`] / [`StatView::energy`]: what a bar shows: skin, `min(cur, cap)`, the
//!   number `floor(max(floor, max·f) + 0.001)` (0 dead), pips `round(rate·max / divisor)` (health
//!   2.0, floor 1; energy 0.33, floor 0); Deep Wound `0x20` scales fill and cap by 0.8
//! - [`StatGlobe`]: the bar: the fill, the cap overlay (source 7) where the cap is short of the
//!   range, the frame 205437 (32×32 template, inset `−7,−2,+7,+2`), the number centred in
//!   `0xFFF0F0F0`, the rate arrows (31522)
//! - a press: left button: the host sends the chat alert and selects the agent
//!   ([`Notify::Activated`])
//! - [`default_rect`]: `StatHealth` `295,694 210x12`, `StatEnergy` `519,694 210x12`: bottom-locked,
//!   centred across
//!
//! Size: the globe is `max(min(0.08·w, h), 4)` high — 12 for the default
//! 210-wide rect, so the default rect stands.
//!
//! The number is drawn in the default text style with the shadow effect,
//! colour `0xfff0f0f0`, layer 8.
//!
//! Assumed: the number's downward nudge is 0; a bar with no record draws skin
//! 8 at position 0. Not drawn: the 0.2 s skin cross-fade, the hover/selected
//! ring (the client draws none either here).

use std::cell::Cell;

use eden_client::agent_stats::AgentHealth;
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};

use super::layout::frame_flags;
use super::measure::{Measure, text_size};
use super::party::bar::{
    BarFill, FILL_ART, fill_quads, fill_source, health_cap, health_skin, status,
};
use super::skin::{self, ImageCell, image_uv};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, UiScale, Unit,
};

/// Which stat a bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    /// `L"StatHealth"`.
    Health,
    /// `L"StatEnergy"`.
    Energy,
}

impl Stat {
    /// The HUD builder's styles.
    pub const fn styles(self) -> u32 {
        match self {
            Self::Health => style::HEALTH,
            Self::Energy => style::ENERGY,
        }
    }

    /// The layout row's id and name.
    pub const fn identity(self) -> (u32, &'static str) {
        match self {
            Self::Health => (0x7a, "StatHealth"),
            Self::Energy => (0x79, "StatEnergy"),
        }
    }
}

/// The bar style bits this module reads.
pub mod style {
    /// Shows energy.
    pub const SHOW_ENERGY: u32 = 0x1_0000;
    /// Shows health.
    pub const SHOW_HEALTH: u32 = 0x2_0000;
    /// The numeric readout and the chat alert on a press.
    pub const NUMBER: u32 = 0x8_0000;
    /// The HUD globe.
    pub const GLOBE: u32 = 0x2000;
    /// `L"StatHealth"`.
    pub const HEALTH: u32 = NUMBER | SHOW_HEALTH | GLOBE;
    /// `L"StatEnergy"`.
    pub const ENERGY: u32 = NUMBER | SHOW_ENERGY | GLOBE;
}

/// The globe frame art: 205437, 32×32.
pub const GLOBE_FRAME_ART: u32 = 205_437;
/// Its inset outside the bar: left/right, top/bottom.
pub const GLOBE_FRAME_INSET: [Unit; 2] = [7.0, 2.0];
/// The rate arrows' image list: 31522, two 10×16 images in 32×16 (0 left,
/// degen; 1 right, regen).
pub const ARROW_ART: u32 = 31_522;
/// One arrow image, texels.
pub(crate) const ARROW_CELL: [u32; 2] = [10, 16];
/// The arrows' sheet.
pub(crate) const ARROW_SHEET: [u32; 2] = [32, 16];
/// The cap overlay's fill source (source 7).
const CAP_SOURCE: usize = 7;
/// The energy skin.
const SKIN_ENERGY: u8 = 3;
/// The skin with no record.
const SKIN_UNAVAILABLE: u8 = 8;
/// The health pip divisor (HP/s per pip) and readout floor.
const HEALTH_PIPS: (f32, u32) = (2.0, 1);
/// The energy pip divisor and floor.
const ENERGY_PIPS: (f32, u32) = (0.33, 0);
/// The number's colour.
const NUMBER_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];
/// The default rects' reference screen.
const REFERENCE: [Unit; 2] = [1024.0, 768.0];

/// What one bar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatView {
    /// The progress-bar skin id.
    pub skin: u8,
    /// The fill, `0..=1` of the range.
    pub fill: f32,
    /// The cap marker, `0..=1`.
    pub cap: f32,
    /// The number, when the bar has a record.
    pub value: Option<u32>,
    /// Regeneration (+) / degeneration (−) arrows.
    pub pips: i32,
}

impl Default for StatView {
    fn default() -> Self {
        Self::unavailable()
    }
}

impl StatView {
    /// No status record.
    pub const fn unavailable() -> Self {
        Self {
            skin: SKIN_UNAVAILABLE,
            fill: 0.0,
            cap: 1.0,
            value: None,
            pips: 0,
        }
    }

    /// The health bar over the health record.
    pub fn health(record: Option<&AgentHealth>) -> Self {
        let Some(h) = record else {
            return Self::unavailable();
        };
        let bar = BarFill::Stat {
            fraction: h.fraction(),
            status: h.status,
            combo: 0,
        };
        // `health_skin` already scales the fill by the cap.
        let (skin, fill) = health_skin(bar);
        let (value, pips) = readout(h, HEALTH_PIPS);
        Self {
            skin,
            fill,
            cap: health_cap(bar),
            value: Some(value),
            pips,
        }
    }

    /// The energy bar: `available` is whether the agent has a status record,
    /// `record` the energy slot (assumed: an agent with
    /// no energy update yet reads an empty pool).
    pub fn energy(available: bool, record: Option<&AgentHealth>, dead: bool) -> Self {
        if !available {
            return Self::unavailable();
        }
        let empty = AgentHealth {
            cur: 0.0,
            ..AgentHealth::default()
        };
        let mut e = *record.unwrap_or(&empty);
        if dead {
            e.status |= status::DEAD;
        }
        let fill = if dead { 0.0 } else { e.fraction() };
        let (value, pips) = readout(&e, ENERGY_PIPS);
        Self {
            skin: SKIN_ENERGY,
            fill,
            cap: 1.0,
            value: Some(value),
            pips,
        }
    }
}

/// A bar's number and pips for `(divisor,
/// floor)`; dead: `{0, rate 0}`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the client's float-to-int readout"
)]
fn readout(h: &AgentHealth, (divisor, floor): (f32, u32)) -> (u32, i32) {
    if h.status & status::DEAD != 0 {
        return (0, 0);
    }
    let max = h.max as f32;
    let value = ((floor as f32).max(max * h.fraction()) + 0.001).floor() as u32;
    // Rounded to the nearest, half away from zero.
    let pips = (h.rate * max / divisor).round() as i32;
    (value, pips)
}

/// The globe's thickness over the long side.
const GLOBE_THICKNESS: Unit = 0.08;
/// The globe's least thickness.
const GLOBE_MIN: Unit = 4.0;

/// The bar's default rect on `screen` (frame units).
pub fn default_rect(stat: Stat, screen: [Unit; 2]) -> Rect {
    let x = match stat {
        Stat::Health => 295.0,
        Stat::Energy => 519.0,
    };
    let [w, h] = [210.0, 12.0];
    let [rw, rh] = REFERENCE;
    let top = 694.0;
    Rect::new(
        (screen[0] * 0.5 - (rw * 0.5 - x)).max(0.0),
        (screen[1] - (rh - top)).max(0.0),
        w,
        h,
    )
}

/// Literal digits as one run.
fn digits(n: u32) -> RichText {
    RichText {
        runs: vec![TextRun {
            content: RunContent::Text(n.to_string().chars().collect()),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    }
}

/// The default text height: one line of the default style.
pub(crate) fn default_text_height(res: &mut Resources, scale: &UiScale) -> Unit {
    text_size(res, scale, &digits(0), &[], Measure::line(u32::MAX))[1]
}

/// One HUD stat bar.
#[derive(Debug)]
pub struct StatGlobe {
    stat: Stat,
    view: StatView,
    /// The bound agent; a press needs one.
    agent: Option<u32>,
    /// The widest number drawn so far.
    widest: Cell<Unit>,
    /// The globe style: the globe frame, no
    /// border. Without it (the hero commander's bars): the `{2, 2, 2, 2}`
    /// border
    globe: bool,
}

impl StatGlobe {
    /// A bar for `stat`, unbound.
    pub fn new(stat: Stat) -> Self {
        Self {
            stat,
            view: StatView::unavailable(),
            agent: None,
            widest: Cell::new(0.0),
            globe: true,
        }
    }

    /// A bar for `stat` without the HUD globe style (the number kept,
    /// [`style::NUMBER`]): the hero commander panel's bars.
    pub fn framed(stat: Stat) -> Self {
        Self {
            globe: false,
            ..Self::new(stat)
        }
    }

    /// Shows `view` (the agent is the host's).
    pub fn set_view(&mut self, view: StatView) {
        self.view = view;
    }

    /// Which stat it shows.
    pub fn stat(&self) -> Stat {
        self.stat
    }

    /// The bound agent.
    pub fn agent(&self) -> Option<u32> {
        self.agent
    }

    #[allow(
        clippy::unused_self,
        reason = "a method beside the globe's other draws"
    )]
    fn fill(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        client: Rect,
        source: usize,
        f: f32,
    ) {
        let Some((tex, size)) = FILL_ART.get(source).and_then(|&a| res.image(a)) else {
            return;
        };
        let [s0, t0, s1, t1] = image_uv([0, 0], size, size);
        let texels = 16.0;
        for (quad, u0, u1) in fill_quads(client, f) {
            let span = s1 - s0;
            let uv = [s0 + span * (u0 / texels), t0, s0 + span * (u1 / texels), t1];
            out.push_quad(view.scale.to_device(quad), uv, tex, WHITE, Blend::Alpha);
        }
    }

    /// The number (centred, never wrapped); returns the width drawn.
    #[allow(
        clippy::unused_self,
        reason = "a method beside the globe's other draws"
    )]
    fn number(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        client: Rect,
        n: u32,
    ) -> Unit {
        let rich = digits(n);
        let req = TextRequest {
            text: &rich,
            rect: client,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(NUMBER_COLOUR),
            flags: LayoutFlags(
                LayoutFlags::H_CENTRE
                    | LayoutFlags::V_CENTRE
                    | LayoutFlags::NO_WRAP
                    | LayoutFlags::CAP_BAND,
            ),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: n,
        };
        let width = text::measure(res, &req, view.scale)[0];
        text::frame_text(out, res, &req, view);
        width
    }

    /// The rate arrows beside the number, outward, one per pip.
    fn arrows(&self, out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, r: Rect) {
        let pips = self.view.pips;
        if pips == 0 {
            return;
        }
        let th = default_text_height(res, view.scale);
        if th <= 0.0 {
            return;
        }
        let aw = th * 10.0 / 16.0;
        let tw = self.widest.get();
        let span = if tw > 0.0 { 2.0 * aw + tw } else { 3.0 * aw };
        let n = pips.unsigned_abs();
        let ext = aw * (f32::from(u16::try_from(n).unwrap_or(u16::MAX)) + 1.0);
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let (left, right) = (r.x, r.x + r.w);
        let (mut x, step, index) = if pips > 0 {
            ((cx + span * 0.5).min(right - ext), aw, 1)
        } else {
            ((cx - span * 0.5).max(left + ext) - aw, -aw, 0)
        };
        for _ in 0..n {
            if x < left || x + aw > right {
                break;
            }
            let cell = ImageCell {
                index,
                cell: ARROW_CELL,
                sheet: ARROW_SHEET,
            };
            let rect = Rect::new(x, cy - th * 0.5, aw, th);
            skin::image(
                out,
                res,
                ARROW_ART,
                Some(cell),
                rect,
                view.scale,
                WHITE,
                Blend::Alpha,
            );
            x += step;
        }
    }
}

impl Control for StatGlobe {
    fn kind(&self) -> &'static str {
        "stat_globe"
    }

    /// The globe's size (module docs): the short side
    /// `max(min(0.08 · long, short), 4)`, so a saved or dragged size keeps
    /// its length and takes the globe's thickness.
    fn size_query(&self, [w, h]: [Unit; 2]) -> Option<[Unit; 2]> {
        let thick = |long: Unit, short: Unit| (long * GLOBE_THICKNESS).min(short).max(GLOBE_MIN);
        Some(if w >= h {
            [w, thick(w, h)]
        } else {
            [thick(h, w), h]
        })
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::party::bar::{BAR_BORDER, FRAME_ART};
        let v = self.view;
        let r = view.rect;
        let client = if self.globe {
            r
        } else {
            Rect::new(
                r.x + BAR_BORDER,
                r.y + BAR_BORDER,
                (r.w - 2.0 * BAR_BORDER).max(0.0),
                (r.h - 2.0 * BAR_BORDER).max(0.0),
            )
        };
        if let Some(source) = fill_source(v.skin) {
            self.fill(out, res, view, client, source, v.fill);
        }
        if v.cap < 1.0 {
            self.fill(out, res, view, client, CAP_SOURCE, v.cap);
        }
        if self.globe {
            let [ix, iy] = GLOBE_FRAME_INSET;
            let frame = Rect::new(r.x - ix, r.y - iy, r.w + 2.0 * ix, r.h + 2.0 * iy);
            skin::nine_slice(
                out,
                res,
                GLOBE_FRAME_ART,
                frame,
                view.scale,
                WHITE,
                Blend::Alpha,
            );
        } else {
            // 205438 over the inner rect grown by the border.
            skin::nine_slice(out, res, FRAME_ART, r, view.scale, WHITE, Blend::Alpha);
        }
        if let Some(n) = v.value {
            let w = self.number(out, res, view, client, n);
            if w > self.widest.get() {
                self.widest.set(w);
            }
        }
        self.arrows(out, res, view, client);
    }

    /// A press: the host sends the alert and the selection.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.agent?;
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// One open HUD stat bar.
#[derive(Debug)]
pub struct StatWindow {
    /// The frame.
    pub frame: FrameId,
}

impl StatWindow {
    /// Opens `stat`'s bar at its default rect, bottom-locked (`b`).
    pub fn open(tree: &mut Tree, stat: Stat) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(
                default_rect(stat, [screen.w, screen.h]),
                Box::new(StatGlobe::new(stat)),
            ),
            frame_flags::BOTTOM,
        );
        let (code, name) = stat.identity();
        tree.set_identity(frame, Some(code), Some(name));
        // Its saved row, preference-window id `0x21` / `0x1f`.
        let key = match stat {
            Stat::Health => super::layout::hud::STAT_HEALTH,
            Stat::Energy => super::layout::hud::STAT_ENERGY,
        };
        tree.set_hud_key(frame, key);
        Self { frame }
    }

    /// Binds `agent` and shows `view`.
    pub fn sync(&self, tree: &mut Tree, agent: Option<u32>, view: StatView) {
        if let Some(g) = tree.control_mut::<StatGlobe>(self.frame) {
            g.agent = agent;
            g.view = view;
        }
    }

    /// The bound agent when `n` is this bar's press.
    pub fn pressed(&self, tree: &mut Tree, n: Notify) -> Option<(Stat, u32)> {
        match n {
            Notify::Activated(id) if id == self.frame => tree
                .control_mut::<StatGlobe>(self.frame)
                .and_then(|g| Some((g.stat, g.agent?))),
            _ => None,
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::super::party::bar::DEEP_WOUND_CAP;
    use super::*;

    fn health(cur: f32, status: u32) -> AgentHealth {
        AgentHealth {
            cur,
            max: 600,
            status,
            ..AgentHealth::default()
        }
    }

    /// The bar with a 0.8 cap: the fill is `0.8 ·
    /// frac` once, the cap marker 0.8.
    #[test]
    fn deep_wound_scales_the_globe_once() {
        let v = StatView::health(Some(&health(0.5, status::DEEP_WOUND)));
        assert!((v.fill - 0.5 * DEEP_WOUND_CAP).abs() < 1e-6, "{v:?}");
        assert_eq!(v.cap, DEEP_WOUND_CAP);
        let full = StatView::health(Some(&health(1.0, status::DEEP_WOUND)));
        assert_eq!(full.fill, full.cap);
        assert_eq!(StatView::health(Some(&health(0.5, 0))).cap, 1.0);
    }

    /// A dead, deep-wounded agent keeps the cap:
    /// the globe and the party bar share [`health_cap`].
    #[test]
    fn a_dead_deep_wounded_globe_keeps_the_cap_like_the_party_bar() {
        let dead = status::DEAD | status::DEEP_WOUND;
        let v = StatView::health(Some(&health(0.5, dead)));
        assert_eq!(v.fill, 0.0);
        assert_eq!(v.cap, DEEP_WOUND_CAP);
        let row = BarFill::Stat {
            fraction: 0.5,
            status: dead,
            combo: 0,
        };
        assert_eq!(v.cap, health_cap(row));
    }

    fn energy(max: u32, rate: f32) -> StatView {
        let e = AgentHealth {
            cur: 0.5,
            max,
            rate,
            ..AgentHealth::default()
        };
        StatView::energy(true, Some(&e), false)
    }

    /// A warrior's two energy pips (`2 · 0.33` energy/s): `rate · max / 0.33`
    /// is rounded to the nearest, so a quotient a hair
    /// under 2 is 2. A truncate showed 1 for some pools.
    #[test]
    #[allow(clippy::cast_precision_loss, reason = "small test pools")]
    fn a_warriors_two_pips_show_two_at_every_pool() {
        for max in 1..=100 {
            let rate = 2.0 * 0.33 / max as f32;
            assert_eq!(energy(max, rate).pips, 2, "max {max}, rate {rate}");
        }
    }

    /// The rounding's edges: under half a pip is none, half rounds away from zero,
    /// degeneration rounds the same way to negative pips, dead shows none.
    #[test]
    fn energy_pips_round_to_the_nearest_with_their_sign() {
        assert_eq!(energy(30, 0.0).pips, 0);
        assert_eq!(energy(33, 0.004).pips, 0); // 0.4 pip
        assert_eq!(energy(33, 0.006).pips, 1); // 0.6 pip
        assert_eq!(energy(33, 0.0175).pips, 2); // 1.75 pips
        assert_eq!(energy(33, -0.0175).pips, -2);
        assert_eq!(energy(33, -0.004).pips, 0);
        let dead = AgentHealth {
            cur: 0.5,
            max: 33,
            rate: 0.02,
            ..AgentHealth::default()
        };
        assert_eq!(StatView::energy(true, Some(&dead), true).pips, 0);
    }

    /// Health pips round the same way over their 2 HP/s divisor.
    #[test]
    fn health_pips_round_over_two_hp_per_second() {
        let h = |rate: f32| AgentHealth {
            cur: 0.5,
            max: 480,
            rate,
            ..AgentHealth::default()
        };
        assert_eq!(StatView::health(Some(&h(0.0125))).pips, 3); // 6 HP/s
        assert_eq!(StatView::health(Some(&h(0.0035))).pips, 1); // 1.68 HP/s, 0.84 pip
        assert_eq!(StatView::health(Some(&h(-0.0035))).pips, -1);
    }
}
