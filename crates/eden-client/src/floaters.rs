//! Floaters: the numbers and short texts that rise over agents — damage,
//! heals, energy, a skill's icon or name, "Miss", "+N XP". This module holds
//! the client's rules: which notify raises which floater ([`FloaterFeed`]), the
//! number's glyphs and atlas, the motion splines, the scale (pref value 7) and
//! the stacking. `eden_ui::game::floaters` owns the frames.
//!
//! The rules are the client's: the number's geoset and atlas, the motion
//! curves, the frame scale, the line table and the collision stacking.

use eden_text::{TERM_FINAL, encode_u32};

use crate::agent_text::place;
use crate::chat::line::valid;
use crate::pick::PickCamera;
use crate::ui_strings::WireText;

/// The character notify ids that raise floaters.
pub mod notify {
    /// The skill the next health notify carries.
    pub const LATCH_SKILL: u32 = 0x0a;
    /// Damage, kinds 0, 1, 2 (a float, with its source).
    pub const DAMAGE: [u32; 3] = [0x10, 0x11, 0x12];
    /// A spell's health change.
    pub const HEALTH_ADJUST: u32 = 0x37;
    /// The same, raising no floater.
    pub const HEALTH_ADJUST_QUIET: u32 = 0x38;
    /// An energy number (a whole value).
    pub const ENERGY_FLOATER: u32 = 0x36;
    /// A miss; the value is its kind.
    pub const MISS: u32 = 0x26;
}

/// The floater type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloaterType {
    /// 0: health.
    Health,
    /// 1: energy.
    Energy,
    /// 2: XP, faction, a text.
    Text,
}

/// The skill beside a number, chosen by pref flag `0x11`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillMode {
    /// 1: the skill's icon (the pref clear, the default).
    Icon,
    /// 2: the skill's name.
    Name,
}

impl SkillMode {
    /// The mode for the pref.
    #[must_use]
    pub const fn from_pref(text: bool) -> Self {
        if text { Self::Name } else { Self::Icon }
    }
}

/// The five digit atlases, 4 × 4 cells of 0.25.
pub mod atlas {
    /// Blue: health, amount ≥ 1.
    pub const HEAL: u32 = 265_565;
    /// Green: type 2.
    pub const TEXT: u32 = 265_566;
    /// Red: health, amount ≤ 0, the relation agent none, unknown or a foe.
    pub const DAMAGE_FOE: u32 = 265_567;
    /// Yellow: health, amount ≤ 0, the relation agent known and no foe.
    pub const DAMAGE_FRIEND: u32 = 265_568;
    /// Magenta: energy (and any other type).
    pub const ENERGY: u32 = 265_569;
    /// Cells per row.
    pub const GRID: u8 = 4;
    /// One cell's side in UV.
    pub const CELL: f32 = 0.25;
    /// `'-'`.
    pub const MINUS: u8 = 10;
    /// `'+'`.
    pub const PLUS: u8 = 11;
}

/// One glyph's quad side, model units.
pub const GLYPH_SIZE: f32 = 32.0;
/// The advance between glyphs: half a glyph, so they overlap.
pub const GLYPH_ADVANCE: f32 = 16.0;
/// The number model's height.
pub const NUMBER_HEIGHT: f32 = 52.0;
/// The skill icon's gap right of the digits...
pub const ICON_GAP: f32 = 10.0;
/// ...and what it adds to the width.
pub const ICON_WIDTH: f32 = 42.0;
/// The skill name's drop below the floater's origin.
pub const NAME_DROP: f32 = 20.0;
/// The skill name's style.
pub const NAME_STYLE: u32 = 7;
/// Every floater text's effect flags.
pub const TEXT_EFFECTS: u32 = 0x10;

/// The number's character count for `|amount| = n`: 1 for 0, else
/// the digits plus the sign; 6 for anything past 9999.
#[must_use]
pub const fn char_count(n: u32) -> usize {
    match n {
        0 => 1,
        1..10 => 2,
        10..100 => 3,
        100..1000 => 4,
        1000..10_000 => 5,
        _ => 6,
    }
}

/// The glyphs of `amount`, left to right (atlas cells): `0`, or the sign
/// (`'-'` / `'+'`) then `count − 1` digits, most significant first (a
/// six-digit amount loses its top digit, as in the client).
#[must_use]
pub fn glyphs(amount: i32) -> Vec<u8> {
    let n = amount.unsigned_abs();
    let count = char_count(n);
    if n == 0 {
        return vec![0];
    }
    let mut digits = Vec::with_capacity(count);
    let mut rest = n;
    for _ in 1..count {
        digits.push(u8::try_from(rest % 10).unwrap_or(0));
        rest /= 10;
    }
    let mut out = Vec::with_capacity(count);
    out.push(if amount < 0 {
        atlas::MINUS
    } else {
        atlas::PLUS
    });
    out.extend(digits.iter().rev());
    out
}

/// Glyph `g`'s cell, `[u0, v0, u1, v1]`.
#[must_use]
pub fn glyph_uv(g: u8) -> [f32; 4] {
    let (col, row) = (
        f32::from(g % atlas::GRID),
        f32::from(g.div_euclid(atlas::GRID)),
    );
    let (u, v) = (col * atlas::CELL, row * atlas::CELL);
    [u, v, u + atlas::CELL, v + atlas::CELL]
}

/// The number's atlas: `type`, `amount`, and whether the relation agent
/// is none, unknown or an enemy.
#[must_use]
pub const fn atlas_file(ty: FloaterType, amount: i32, foe: bool) -> u32 {
    match ty {
        FloaterType::Health if amount >= 1 => atlas::HEAL,
        FloaterType::Health if foe => atlas::DAMAGE_FOE,
        FloaterType::Health => atlas::DAMAGE_FRIEND,
        FloaterType::Text => atlas::TEXT,
        FloaterType::Energy => atlas::ENERGY,
    }
}

/// The skill name's colour, `0xAARRGGBB`: `0xFFFF8080` when the relation
/// agent is none, unknown or an enemy, else `0xFFFFFF00`.
#[must_use]
pub const fn name_colour(foe: bool) -> u32 {
    if foe { 0xFFFF_8080 } else { 0xFFFF_FF00 }
}

/// One curve key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// Seconds.
    pub t: f32,
    /// The value.
    pub v: f32,
}

const fn k(t: f32, v: f32) -> Key {
    Key { t, v }
}

/// A keyed curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// The keys, by time.
    pub keys: &'static [Key],
    /// Catmull–Rom between keys; linear when clear.
    pub smooth: bool,
}

impl Curve {
    /// The curve at `t`: no keys → 0; the first key at or past `t` by binary
    /// search; past the last, or one key → the last value; before the first →
    /// the first; else the segment before it, linear or Catmull–Rom with the end
    /// neighbours clamped.
    #[must_use]
    #[allow(
        clippy::many_single_char_names,
        clippy::float_cmp,
        reason = "the client curve's own terms and its exact key-time equality"
    )]
    pub fn eval(&self, t: f32) -> f32 {
        let keys = self.keys;
        let Some(last) = keys.last() else {
            return 0.0;
        };
        // `lower_bound`: the first key with `t <= key.t`.
        let found = keys.partition_point(|key| key.t < t);
        if found >= keys.len() || keys.len() == 1 {
            return last.v;
        }
        let i = found.saturating_sub(1);
        let (Some(a), Some(b)) = (keys.get(i), keys.get(i.saturating_add(1))) else {
            return last.v;
        };
        if t < a.t {
            return a.v;
        }
        let s = if b.t == a.t {
            0.0
        } else {
            (t - a.t) / (b.t - a.t)
        };
        if !self.smooth {
            return (b.v - a.v) * s + a.v;
        }
        let p0 = keys.get(i.saturating_sub(1)).map_or(a.v, |key| key.v);
        let p3 = keys.get(i.saturating_add(2)).map_or(b.v, |key| key.v);
        let (p1, p2) = (a.v, b.v);
        ((((p2 + p2 + p0) - f32::midpoint(p1 * 5.0, p3))
            + (((p1 * 3.0 + p3) - p0) - p2 * 3.0) * 0.5 * s)
            * s
            + (p2 - p0) * 0.5)
            * s
            + p1
    }

    fn end(&self) -> f32 {
        self.keys.last().map_or(0.0, |key| key.t)
    }
}

/// One floater spline: scale, alpha, rise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spline {
    /// × the base scale.
    pub scale: Curve,
    /// The frame's alpha, clamped to `0..=1`.
    pub alpha: Curve,
    /// × the base scale, added to the rise base.
    pub rise: Curve,
}

impl Spline {
    /// The longest curve's last key.
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.scale.end().max(self.alpha.end()).max(self.rise.end())
    }
}

const GAIN_SCALE: [Key; 1] = [k(0.0, 0.757_401)];
const GAIN_ALPHA: [Key; 6] = [
    k(0.0, 0.001),
    k(0.200_865, 0.371_37),
    k(0.424_039, 1.0),
    k(0.837_391, 1.0),
    k(1.080_876, 0.371_37),
    k(1.25, 0.0),
];
const RISE: [Key; 2] = [k(0.0, 42.102_146), k(1.25, 150.0)];
const HIT_SCALE: [Key; 3] = [
    k(0.0, 0.757_401),
    k(0.078_79, 1.230_104),
    k(0.248_886, 0.884_14),
];
const HOLD_ALPHA: [Key; 3] = [k(0.0, 1.0), k(1.12, 1.0), k(1.25, 0.0)];
const TEXT_SCALE: [Key; 2] = [k(0.0, 0.432_134), k(0.218_691, 0.757_401)];
const TEXT_RISE: [Key; 1] = [k(0.0, 22.102_146)];

/// The three splines.
pub const SPLINES: [Spline; 3] = [
    Spline {
        scale: Curve {
            keys: &GAIN_SCALE,
            smooth: true,
        },
        alpha: Curve {
            keys: &GAIN_ALPHA,
            smooth: true,
        },
        rise: Curve {
            keys: &RISE,
            smooth: false,
        },
    },
    Spline {
        scale: Curve {
            keys: &HIT_SCALE,
            smooth: true,
        },
        alpha: Curve {
            keys: &HOLD_ALPHA,
            smooth: true,
        },
        rise: Curve {
            keys: &RISE,
            smooth: true,
        },
    },
    Spline {
        scale: Curve {
            keys: &TEXT_SCALE,
            smooth: false,
        },
        alpha: Curve {
            keys: &HOLD_ALPHA,
            smooth: false,
        },
        rise: Curve {
            keys: &TEXT_RISE,
            smooth: false,
        },
    },
];

/// The text floater's spline.
pub const SPLINE_TEXT: usize = 2;

/// The number's spline: `sign(amount) != 1` — a gain fades in (0), a hit or a
/// zero pops (1).
#[must_use]
pub const fn number_spline(amount: i32) -> usize {
    if amount > 0 { 0 } else { 1 }
}

/// A number's rise base.
pub const NUMBER_RISE_BASE: f32 = -20.0;
/// A text's (assumed 0).
pub const TEXT_RISE_BASE: f32 = 0.0;

/// One frame of a number or text floater.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelState {
    /// The draw scale (`max(0, curve·s0)`).
    pub scale: f32,
    /// The frame's alpha.
    pub alpha: f32,
    /// The offset over the anchor, frame units (y up).
    pub dy: f32,
}

/// The floater at age `t`: `None` once `t` is past the spline's
/// duration or the alpha or scale is zero (it is gone).
#[must_use]
pub fn model_state(spline: usize, t: f32, s0: f32, dy0: f32) -> Option<ModelState> {
    let spline = SPLINES.get(spline)?;
    if t > spline.duration() {
        return None;
    }
    let scale = (spline.scale.eval(t) * s0).max(0.0);
    let alpha = spline.alpha.eval(t).clamp(0.0, 1.0);
    let dy = dy0 + spline.rise.eval(t) * s0;
    (alpha != 0.0 && scale != 0.0).then_some(ModelState { scale, alpha, dy })
}

/// The distance term divides `d²` by this...
pub const SCALE_DIST_SQ: f32 = 3.0e6;
/// ...and the scale never drops under this.
pub const SCALE_FLOOR: f32 = 0.5;

/// A number or text floater's base scale: `min(1, 1/chrome)` (the font
/// scale), × `v/100·0.8 + 0.7` for pref value 7 (the floater scale), ×
/// `1.1 − d²/3e6·0.3` for the eye's squared distance to the agent, at
/// least 0.5.
#[must_use]
pub fn base_scale(chrome: f32, floater_scale: u32, dist_sq: Option<f32>) -> f32 {
    let inv = if chrome > 0.0 { 1.0 / chrome } else { 1.0 };
    let mut s = inv.min(1.0);
    #[allow(clippy::cast_precision_loss, reason = "a pref of 0..=100")]
    let v = floater_scale as f32;
    s *= (v / 100.0) * 0.8 + 0.7;
    if let Some(d2) = dist_sq {
        s *= 1.1 - (d2 / SCALE_DIST_SQ) * 0.3;
    }
    s.max(SCALE_FLOOR)
}

/// The producers' range gate: the eye within 5000 of the agent.
pub const RANGE: f32 = 5000.0;

/// A line floater's motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineRow {
    /// The rise at which it goes.
    pub travel: f32,
    /// Units per second.
    pub speed: f32,
    /// The fade-in's end, a fraction of `travel`.
    pub fade_in: f32,
    /// The fade-out's start.
    pub fade_out: f32,
}

/// Row 0 and row 1 (XP, faction).
pub const LINE_ROWS: [LineRow; 2] = [
    LineRow {
        travel: 50.0,
        speed: 40.0,
        fade_in: 0.05,
        fade_out: 0.5,
    },
    LineRow {
        travel: 50.0,
        speed: 25.0,
        fade_in: 0.25,
        fade_out: 0.75,
    },
];

/// A line floater starts at `dy = −15`.
pub const LINE_START: f32 = -15.0;

/// A line floater's alpha byte at offset `dy`; `None` once the
/// rise passes the row's travel (it is gone).
#[must_use]
pub fn line_alpha(row: &LineRow, dy: f32) -> Option<u8> {
    let p = dy - LINE_START;
    if row.travel < p {
        return None;
    }
    let f = p / row.travel;
    let a = if f < row.fade_in {
        (f * 255.0) / row.fade_in
    } else if f <= row.fade_out {
        255.0
    } else {
        ((1.0 - f) * 255.0) / (1.0 - row.fade_out)
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a byte"
    )]
    Some(a.round().clamp(0.0, 255.0) as u8)
}

/// A number or text floater's anchor: `0.75·h + 12` over the feet.
#[must_use]
pub fn model_lift(height: f32) -> f32 {
    height * 0.75 + 12.0
}

/// A line floater's: `h + 12`, over the head.
#[must_use]
pub fn line_lift(height: f32) -> f32 {
    height + 12.0
}

/// The frame rect for an anchor `lift` over `position` (the game's `z` grows
/// down): its NDC, or `None` when hidden.
#[must_use]
pub fn project(camera: &PickCamera, position: [f32; 3], lift: f32) -> Option<[f32; 2]> {
    place::project_point(camera, [position[0], position[1], position[2] - lift])
}

/// A floater's bound rect, y-up frame units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// Left.
    pub l: f32,
    /// Bottom.
    pub b: f32,
    /// Right.
    pub r: f32,
    /// Top.
    pub t: f32,
}

impl Bounds {
    /// The bounds test: not all four zero (laid out at least once).
    #[must_use]
    pub fn valid(&self) -> bool {
        !(self.l == 0.0 && self.r == 0.0 && self.b == 0.0 && self.t == 0.0)
    }

    fn overlaps(&self, o: &Self) -> bool {
        self.l.max(o.l) < self.r.min(o.r) && self.b.max(o.b) < self.t.min(o.t)
    }
}

/// The stacking pad of numbers and texts.
pub const MODEL_PAD: f32 = 10.0;
/// That of line floaters.
pub const LINE_PAD: f32 = 4.0;

/// The walk's bound (OURS: the client's loop has none; a push always
/// clears one overlap, so a real list never reaches it).
const STACK_WALKS: usize = 256;

/// The stacking, with its alternating direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stacker {
    left: bool,
}

impl Stacker {
    /// Flips the direction, then while `rect` overlaps
    /// any of `others` moves it sideways by `rect.r − other.l` (right when
    /// it goes right) and walks again; after any move, `pad` more on
    /// `dx` alone.
    pub fn prevent(&mut self, rect: &mut Bounds, dx: &mut f32, others: &[Bounds], pad: f32) {
        self.left = !self.left;
        let mut moved = false;
        for _ in 0..STACK_WALKS {
            let Some(other) = others.iter().find(|o| rect.overlaps(o)) else {
                break;
            };
            moved = true;
            let d = rect.r - other.l;
            let d = if self.left { -d } else { d };
            rect.l += d;
            rect.r += d;
            *dx += d;
        }
        if moved {
            *dx += if self.left { -pad } else { pad };
        }
    }
}

/// Shifts a floater right by `d`.
pub fn shift_right(rect: &mut Bounds, dx: &mut f32, d: f32) {
    rect.l += d;
    rect.r += d;
    *dx += d;
}

/// A number over an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberSpawn {
    /// The agent it rises over.
    pub agent: u32,
    /// Its type.
    pub ty: FloaterType,
    /// The amount.
    pub amount: i32,
    /// The agent whose relation colours it (0: none).
    pub relation_agent: u32,
    /// The skill beside it.
    pub skill: Option<(u32, SkillMode)>,
}

/// A text over an agent: a client string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpawn {
    /// The agent.
    pub agent: u32,
    /// The string id.
    pub string_id: u32,
    /// `0xAARRGGBB`.
    pub colour: u32,
    /// The text style.
    pub style: u32,
}

/// A line over an agent's head.
#[derive(Clone, Debug, PartialEq)]
pub struct LineSpawn {
    /// The agent.
    pub agent: u32,
    /// The coded text.
    pub text: WireText,
    /// `0xAARRGGBB`.
    pub colour: u32,
    /// The text style.
    pub style: u32,
    /// The [`LINE_ROWS`] row.
    pub row: usize,
}

/// One floater to raise.
#[derive(Clone, Debug, PartialEq)]
pub enum Spawn {
    /// A number.
    Number(NumberSpawn),
    /// A short client string.
    Text(TextSpawn),
    /// A coded line.
    Line(LineSpawn),
}

/// The miss strings by miss kind (an encoded id).
#[must_use]
pub const fn miss_string(kind: u32) -> u32 {
    match kind {
        0 => 0x1d7,
        1 => 0x1d9,
        2 => 0x1db,
        3 => 0x1dc,
        4 => 0x1de,
        _ => 0x1e0,
    }
}

/// The miss text's colour (`0xFFFFFF00`) and style (9).
pub const MISS_COLOUR: u32 = 0xFFFF_FF00;
/// See [`MISS_COLOUR`].
pub const MISS_STYLE: u32 = 9;

/// "+%num1% XP".
pub const XP_STRING: u32 = 0x47d;
/// "+%num1% Faction".
pub const FACTION_STRING: u32 = 0x47e;
/// The XP line's colour, green.
pub const XP_COLOUR: u32 = 0xFF00_FF00;
/// The XP and faction lines' style.
pub const LINE_STYLE: u32 = 8;

/// The faction line's colour by type.
#[must_use]
pub const fn faction_colour(ty: u32) -> u32 {
    match ty {
        0 => 0xFF00_00FF,
        1 => 0xFFFF_0000,
        2 => 0xFFFA_DC46,
        3 => 0xFF7D_6E96,
        _ => 0xFFFF_FFFF,
    }
}

/// The faction stats and their types: 1, 3, 5, 11 → 0, 1, 3, 2.
#[must_use]
pub const fn faction_type(stat: u32) -> Option<u32> {
    match stat {
        1 => Some(0),
        3 => Some(1),
        5 => Some(3),
        11 => Some(2),
        _ => None,
    }
}

/// String `id` with `%num1%` = `n`, terminated; `None` when it does not
/// validate.
#[must_use]
pub fn encode_amount(id: u32, n: u32) -> Option<WireText> {
    /// `%num1%`.
    const NUM1: u16 = 0x101;
    let mut units = encode_u32(id);
    units.push(NUM1);
    units.extend(encode_u32(n));
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// What the feed reads of the session for one notify.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeedContext {
    /// The player's own (viewpoint) agent.
    pub own: Option<u32>,
    /// Pref flag `0x11`.
    pub skill_text: bool,
}

/// The skill latch and the floaters each notify raises.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FloaterFeed {
    /// The latched skill.
    latch: u32,
}

impl FloaterFeed {
    /// One character notify (`value`: the dword, or the float's bits);
    /// `max_health` is the agent's maximum (0 unknown).
    #[allow(clippy::too_many_arguments, reason = "the notify's own words")]
    pub fn notify(
        &mut self,
        id: u32,
        agent: u32,
        src: u32,
        value: u32,
        float: bool,
        ctx: FeedContext,
        max_health: u32,
    ) -> Option<Spawn> {
        let f = f32::from_bits(value);
        match id {
            notify::LATCH_SKILL if !float => {
                self.latch = value;
                None
            }
            id if float && notify::DAMAGE.contains(&id) => {
                let skill = std::mem::take(&mut self.latch);
                // The damage effect: kind bit 2 (`0x12`) skips it.
                (id != 0x12)
                    .then(|| health(agent, src, f, skill, ctx, max_health))
                    .flatten()
            }
            notify::HEALTH_ADJUST | notify::HEALTH_ADJUST_QUIET if float => {
                let skill = std::mem::take(&mut self.latch);
                (id == notify::HEALTH_ADJUST)
                    .then(|| health(agent, src, f, skill, ctx, max_health))
                    .flatten()
            }
            notify::ENERGY_FLOATER if !float => Some(Spawn::Number(NumberSpawn {
                agent,
                ty: FloaterType::Energy,
                amount: value.cast_signed(),
                relation_agent: agent,
                skill: None,
            })),
            notify::MISS if !float => {
                (ctx.own == Some(src) && src != 0).then_some(Spawn::Text(TextSpawn {
                    agent,
                    string_id: miss_string(value),
                    colour: MISS_COLOUR,
                    style: MISS_STYLE,
                }))
            }
            _ => None,
        }
    }

    /// `238 StatUpdate {stat, delta}` for the player's agent `own`: a
    /// non-negative XP delta raises "+N XP", a faction stat "+N Faction".
    #[must_use]
    pub fn stat_update(stat: u32, delta: i32, own: Option<u32>) -> Option<Spawn> {
        let agent = own?;
        let n = u32::try_from(delta).ok()?;
        let (string, colour) = if stat == 0 {
            (XP_STRING, XP_COLOUR)
        } else {
            (FACTION_STRING, faction_colour(faction_type(stat)?))
        };
        Some(Spawn::Line(LineSpawn {
            agent,
            text: encode_amount(string, n)?,
            colour,
            style: LINE_STYLE,
            row: 1,
        }))
    }
}

/// A health change's floater: only when the player's agent is the
/// victim or the source; `points = round(max · fraction)` (half away from
/// zero); a latched skill shows beside the number.
fn health(
    agent: u32,
    src: u32,
    fraction: f32,
    skill: u32,
    ctx: FeedContext,
    max_health: u32,
) -> Option<Spawn> {
    let own = ctx.own?;
    if agent != own && (src == 0 || src != own) {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "health points")]
    let points = (max_health as f32 * fraction).round();
    #[allow(clippy::cast_possible_truncation, reason = "health points")]
    let amount = points as i32;
    Some(Spawn::Number(NumberSpawn {
        agent,
        ty: FloaterType::Health,
        amount,
        relation_agent: src,
        skill: (skill != 0).then_some((skill, SkillMode::from_pref(ctx.skill_text))),
    }))
}
