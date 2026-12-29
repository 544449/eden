//! What the mission map draws over its picture: the server's markers, the hero and party flags and
//! the selected quest's point.
//! Receive and draw only: the flag-by-drop sends `CtoS 26`/`27` and is **not
//! built**.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | A marker: `{id, MapPoint, colour, flags, file, name}` from `StoC 141`–`144`, stored by id | | |
//! | A marker shows when `flags & 1`, or the map is isolated, or its spot is explored (always true without a grid; else its 32-unit cell) | | Eden hides a marker outside the grid |
//! | Marker art: the icon file, tinted by the colour shift `(c)` when `c != 0`, 32 × 32 frame units at any zoom | `c` clamped to 7 | Assumed: the icon fills its cell (the blit does not scale) |
//! | The tint: identity, then the brightness/contrast adjust `(f0, f1)` unless `(0, 1)`, then the HSL adjust `(f2, f3, f4)` unless `(0, 1, 1)`; rows in 16.16 fixed point | | Assumed: the per-pixel kernel, `(Σ m·c + t) >> 16`, clamped |
//! | Flags: index 0 = the party point, 1–3 = the first three active heroes in the hero array's order (sorted by agent id); seeded at open, then moved by `StoC 103` and `StoC 102`; an unknown agent moves index `active + 1` when ≤ 3 | | Assumed: the seed's hero point before any 102 is `+∞` |
//! | Flag sprite: file 256682, 32 × 32 cells on a 128 × 64 sheet, column = index, row 1 when within 384 game units of a shown marker | | |
//! | Flags show when the map type `!= 0` and heroes are active (or a leader has henchmen) | | Eden has no henchmen state: heroes only |
//! | Quest point: the world position of the selected quest's point (of any quest, when none is selected) | | |
//! | Quest point art: the left half of 111829 (`translate 0, scale (0.5, 1)`), spun at `−2π/16` rad/s, side 24 world-map units, alpha 255, faded `· d/36` within 36 units of the player | | Assumed: the spin's screen sense (counter-clockwise, y up) and the half-texture's orientation |

use std::collections::BTreeMap;

use eden_assets::composite::color::ColorShift;

use crate::maps::transform::WorldMapPos;

use crate::maps::cartography::Cartography;

/// The flag sheet (file 256682, 8 cells).
pub const FLAG_TEXTURE: u32 = 256_682;
/// The quest locators: two 32 × 32 halves.
pub const QUEST_TEXTURE: u32 = 111_829;
/// A marker's and a flag's side, frame units (`32 / zoom` world-map units).
pub const SPRITE_SIDE: f32 = 32.0;
/// The quest point's side, world-map units.
pub const QUEST_SIDE: f32 = 24.0;
/// The near-player fade radius, world-map units (`1296 = 36²`).
pub const QUEST_FADE: f32 = 36.0;
/// The quest point's spin, radians per second (`dt · 0.0625 · −2π`).
pub const QUEST_SPIN: f32 = -std::f32::consts::TAU * 0.0625;
/// "On a marker", game units squared (`147456 = 384²`).
pub const ON_MARKER_SQ: f32 = 147_456.0;
/// Marker flag bit 0: always shown.
pub const MARKER_ALWAYS: u32 = 1;
/// Exploration cell, world-map units.
const CELL: f32 = 32.0;
/// Flags the mission map draws (party + three heroes): the client ignores heroes past 3.
pub const FLAG_COUNT: usize = 4;
/// (**OURS**): the flags kept, party + seven heroes;
/// heroes 4–7 are drawn only with `EdenPref::HeroFlagNumbers`.
pub const FLAG_SLOTS: usize = 8;

/// One map marker.
#[derive(Clone, Debug, PartialEq)]
pub struct CharMarker {
    /// Game position.
    pub pos: [f32; 2],
    /// The colour id.
    pub colour: u8,
    /// Flag bits.
    pub flags: u32,
    /// The icon's file id.
    pub file: u32,
    /// The name (encoded string).
    pub name: Vec<u16>,
}

/// The markers by id.
#[derive(Clone, Debug, Default)]
pub struct Markers {
    by_id: BTreeMap<u32, CharMarker>,
}

impl Markers {
    /// `141`.
    pub fn add(&mut self, id: u32, marker: CharMarker) {
        self.by_id.insert(id, marker);
    }

    /// `142`.
    pub fn remove(&mut self, id: u32) {
        self.by_id.remove(&id);
    }

    /// `143`.
    pub fn set_colour(&mut self, id: u32, colour: u8) {
        if let Some(m) = self.by_id.get_mut(&id) {
            m.colour = colour;
        }
    }

    /// `144`.
    pub fn set_file(&mut self, id: u32, file: u32) {
        if let Some(m) = self.by_id.get_mut(&id) {
            m.file = file;
        }
    }

    /// A map change: the markers go.
    pub fn clear(&mut self) {
        self.by_id.clear();
    }

    /// Every marker, by id.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &CharMarker)> {
        self.by_id.iter().map(|(id, m)| (*id, m))
    }
}

/// Whether a marker shows: `wm` is the marker through the view's map rect; `fog` the exploration
/// grid (`None` = zero width).
#[must_use]
pub fn marker_shown(
    marker: &CharMarker,
    isolated: bool,
    wm: WorldMapPos,
    fog: Option<&Cartography>,
) -> bool {
    if marker.flags & MARKER_ALWAYS != 0 || isolated {
        return true;
    }
    let Some(fog) = fog else {
        return true;
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a floor of a world-map position"
    )]
    let cell = |v: f32| (v / CELL).floor() as i64;
    fog.explored(cell(wm.x), cell(wm.y))
}

/// The last colour id with its own row; [`colour_shift`] reads later ids
/// as this one.
pub const LAST_COLOUR: u8 = 7;

/// A colour shift from its five `f32` bit patterns.
const fn shift_bits(brightness: u32, contrast: u32, hue: u32, sat: u32, light: u32) -> ColorShift {
    ColorShift {
        brightness: f32::from_bits(brightness),
        contrast: f32::from_bits(contrast),
        hue: f32::from_bits(hue),
        saturation: f32::from_bits(sat),
        lightness: f32::from_bits(light),
    }
}

/// The team colour shifts: entry `c − 1` is colour id `c` (`1 ..= 7`;
/// colour 0 is no tint). The one table both the map markers and the tabard
/// colours read.
pub const COLOUR_SHIFTS: [ColorShift; LAST_COLOUR as usize] = [
    shift_bits(0, 0x3f80_0000, 0x4078_f5c3, 0x3f17_0a3d, 0x3f80_0000), // 1
    shift_bits(0, 0x3f80_0000, 0, 0x3f81_47ae, 0x3f80_0000),           // 2
    shift_bits(0, 0x3f80_0000, 0x3f86_6666, 0x3f97_0a3d, 0x3f8a_3d71), // 3
    shift_bits(0, 0x3f80_0000, 0x4040_0000, 0x3f3a_e148, 0x3f80_0000), // 4
    shift_bits(0, 0x3f80_0000, 0x4095_c28f, 0x3f28_f5c3, 0x3f8b_851f), // 5
    shift_bits(0, 0x3f80_0000, 0x3ff1_eb85, 0x3f3a_e148, 0x3f80_0000), // 6
    shift_bits(0, 0x3f80_0000, 0, 0, 0x3f80_0000),                     // 7
];

/// A 3 × 4 colour matrix over `(b, g, r)`, rows `{b, g, r, translate}`
/// ([`adjust_colours`]).
pub type ColourMatrix = [[f32; 4]; 3];

const IDENTITY: ColourMatrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// `(b, g, r)` → the hue plane and the grey axis.
const TO_HSL: [[u32; 3]; 3] = [
    [0x3f35_04f7, 0, 0xbf35_04f7],
    [0xbed1_05e2, 0x3f51_05f3, 0xbed1_05e2],
    [0x3f13_cd36, 0x3f13_cd36, 0x3f13_cd36],
];
/// Its transpose.
const FROM_HSL: [[u32; 3]; 3] = [
    [0x3f35_04f7, 0xbed1_05e2, 0x3f13_cd36],
    [0, 0x3f51_05f3, 0x3f13_cd36],
    [0xbf35_04f7, 0xbed1_05e2, 0x3f13_cd36],
];

/// `m = a · m`, `a`'s translate added.
#[allow(
    clippy::indexing_slicing,
    reason = "i < 3, k < 3 into fixed 3 × 4 matrices"
)]
fn pre_multiply(a: &ColourMatrix, m: &ColourMatrix) -> ColourMatrix {
    let mut out = [[0.0; 4]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            let sum: f32 = (0..3).map(|k| a[i][k] * m[k][j]).sum();
            *cell = if j == 3 { sum + a[i][3] } else { sum };
        }
    }
    out
}

fn bits3(m: [[u32; 3]; 3]) -> ColourMatrix {
    m.map(|r| {
        [
            f32::from_bits(r[0]),
            f32::from_bits(r[1]),
            f32::from_bits(r[2]),
            0.0,
        ]
    })
}

/// The colour matrix for colour id `c` (`c ≥ 1`, clamped to 7), or `None`
/// for 0 (no tint).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the client's brightness/contrast/rotation names"
)]
pub fn colour_shift(c: u8) -> Option<ColourMatrix> {
    let row = COLOUR_SHIFTS.get(usize::from(c.min(LAST_COLOUR)).checked_sub(1)?)?;
    let (b, k, hue) = (row.brightness, row.contrast, row.hue);
    let (sat, val) = (row.saturation, row.lightness);
    let mut m = IDENTITY;
    #[allow(clippy::float_cmp, reason = "the client's exact skip tests")]
    if b != 0.0 || k != 1.0 {
        // Brightness/contrast: diagonal `k`, offset `((2b + 1) − k)·128`.
        let t = ((b + b + 1.0) - k) * 128.0;
        let bc = [[k, 0.0, 0.0, t], [0.0, k, 0.0, t], [0.0, 0.0, k, t]];
        m = pre_multiply(&bc, &m);
    }
    #[allow(clippy::float_cmp, reason = "the client's exact skip tests")]
    if hue != 0.0 || sat != 1.0 || val != 1.0 {
        m = pre_multiply(&bits3(TO_HSL), &m);
        let (s, c) = hue.sin_cos();
        let rot = [
            [c * sat, s * sat, 0.0, 0.0],
            [-s * sat, c * sat, 0.0, 0.0],
            [0.0, 0.0, val, 0.0],
        ];
        m = pre_multiply(&rot, &m);
        m = pre_multiply(&bits3(FROM_HSL), &m);
    }
    Some(m)
}

/// Applies the colour matrix to straight RGBA8; alpha is kept.
///
/// The matrix multiplies `(blue, green, red)` and its row 0 writes blue
/// (`eden_assets::composite::color`'s module docs). Taken as `(r, g, b)` it mirrors every hue:
/// colour 1 (faction colour `0`, Kurzick) would turn a red marker green instead of blue.
#[allow(
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "16.16 fixed point of matrix entries below 2^15; 4-byte pixels; sums fit i64"
)]
pub fn adjust_colours(rgba: &mut [u8], m: &ColourMatrix) {
    let fixed = m.map(|r| r.map(|v| (v * 65_536.0) as i32));
    for px in rgba.as_chunks_mut::<4>().0 {
        let c = [i64::from(px[2]), i64::from(px[1]), i64::from(px[0])];
        for (out, row) in [2, 1, 0].into_iter().zip(fixed.iter()) {
            let v = (i64::from(row[0]) * c[0]
                + i64::from(row[1]) * c[1]
                + i64::from(row[2]) * c[2]
                + i64::from(row[3]))
                >> 16;
            px[out] = u8::try_from(v.clamp(0, 255)).unwrap_or(0);
        }
    }
}

/// The flags the window shows, game positions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waypoints {
    /// Index 0 the party flag, 1–7 heroes; `None` hidden (`+∞`). The client
    /// keeps 0–3 ([`FLAG_COUNT`]).
    pub flags: [Option<[f32; 2]>; FLAG_SLOTS],
    /// (**OURS**, `EdenPref::HeroFlagNumbers`): heroes 4–7 drawn,
    /// numbered; else the client's four.
    pub numbered: bool,
}

impl Waypoints {
    /// The flags drawn: index and point.
    pub fn drawn(&self) -> impl Iterator<Item = (usize, [f32; 2])> + '_ {
        let n = if self.numbered {
            FLAG_SLOTS
        } else {
            FLAG_COUNT
        };
        self.flags
            .iter()
            .take(n)
            .enumerate()
            .filter_map(|(i, p)| p.map(|p| (i, p)))
    }
}

fn shown(p: [f32; 2]) -> Option<[f32; 2]> {
    (p[0] != f32::INFINITY || p[1] != f32::INFINITY).then_some(p)
}

impl Waypoints {
    /// The flags at open: the party point and the active heroes' points, in the hero array's order.
    #[must_use]
    pub fn seed(party: [f32; 2], heroes: &BTreeMap<u32, [f32; 2]>) -> Self {
        let mut w = Self::default();
        w.flags[0] = shown(party);
        for (slot, p) in w.flags.iter_mut().skip(1).zip(heroes.values()) {
            *slot = shown(*p);
        }
        w
    }

    /// The party flag moved (`StoC 103`).
    pub fn on_party(&mut self, p: [f32; 2]) {
        self.flags[0] = shown(p);
    }

    /// A hero's flag moved (`StoC 102`): `heroes` are the active ones, sorted.
    pub fn on_hero(&mut self, agent: u32, p: [f32; 2], heroes: &BTreeMap<u32, [f32; 2]>) {
        // `i = active + 1` when the agent is not found.
        let i = heroes
            .keys()
            .position(|a| *a == agent)
            .unwrap_or(heroes.len())
            .saturating_add(1);
        if let Some(slot) = self.flags.get_mut(i) {
            *slot = shown(p);
        }
    }
}

/// The flag sprite's `[u0, v0, u1, v1]`: column `i`, row 1 on a marker.
#[must_use]
pub fn flag_uv(i: usize, on_marker: bool) -> [f32; 4] {
    #[allow(clippy::cast_precision_loss, reason = "index < 4")]
    let u0 = i as f32 / 4.0;
    let v0 = if on_marker { 0.5 } else { 0.0 };
    [u0, v0, u0 + 0.25, v0 + 0.5]
}

/// An agent dot's half side, frame units (`7 / zoom` world-map units).
pub const DOT_HALF_SIDE: f32 = 7.0;
/// The viewpoint highlight's scale, so its side is `3 ·` [`DOT_HALF_SIDE`].
pub const DOT_HIGHLIGHT_SCALE: f32 = 3.0;
/// The viewpoint highlight's art.
pub const DOT_HIGHLIGHT_TEXTURE: u32 = 50_466;
/// The highlight's texture: `u` from `0.5` under `STYLE_ALT` (else 0), `0.5` wide in `u` and `v`.
pub const DOT_HIGHLIGHT_UV_SIDE: f32 = 0.5;

/// The viewpoint agent's highlight: drawn at the last dot of `viewpoint`, `uv` `[u0, 0, u0 + 0.5,
/// 0.5]` with `u0 = 0.5` under `STYLE_ALT`; none when the viewpoint agent has no dot.
#[must_use]
pub fn viewpoint_highlight(dots: &[MapDot], viewpoint: Option<u32>) -> Option<(MapDot, [f32; 4])> {
    use crate::maps::dots::STYLE_ALT;
    let v = viewpoint?;
    let d = *dots.iter().rev().find(|d| d.agent == v)?;
    let u0 = if d.style & STYLE_ALT != 0 {
        DOT_HIGHLIGHT_UV_SIDE
    } else {
        0.0
    };
    Some((
        d,
        [u0, 0.0, u0 + DOT_HIGHLIGHT_UV_SIDE, DOT_HIGHLIGHT_UV_SIDE],
    ))
}

/// The agent dots' hit test: the dot nearest `pointer` strictly within
/// [`DOT_HALF_SIDE`] (`(7 / zoom)²` in world-map units: the same in frame
/// units), `at` placing each dot in the pointer's space. The first of equals
/// wins (a strict `<`).
#[must_use]
pub fn dot_hit(
    dots: &[MapDot],
    at: impl Fn(&MapDot) -> [f32; 2],
    pointer: [f32; 2],
) -> Option<u32> {
    let mut best = (None, DOT_HALF_SIDE * DOT_HALF_SIDE);
    for d in dots {
        let p = at(d);
        let (dx, dy) = (pointer[0] - p[0], pointer[1] - p[1]);
        let d2 = dx * dx + dy * dy;
        if d2 < best.1 {
            best = (Some(d.agent), d2);
        }
    }
    best.0
}

/// GWToolbox's mission-map "Click to target" (`MissionMapWidget.cpp`
/// 767, the closest-agent pick): the dot nearest `pointer`, at any distance;
/// `None` without dots. `at` places a dot as [`dot_hit`]'s does.
pub fn nearest_dot(
    dots: &[MapDot],
    at: impl Fn(&MapDot) -> [f32; 2],
    pointer: [f32; 2],
) -> Option<u32> {
    dots.iter()
        .map(|d| {
            let p = at(d);
            let (dx, dy) = (pointer[0] - p[0], pointer[1] - p[1]);
            (d.agent, dx * dx + dy * dy)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(agent, _)| agent)
}

/// A press on a dot: a hit, by any button, picks the agent, [`DOT_PICK_DOUBLE`] on a double click
/// else [`DOT_PICK_SINGLE`], and is taken (no drag).
pub const DOT_PICK_SINGLE: u32 = 6;
/// The pick's flags for a double click on a dot.
pub const DOT_PICK_DOUBLE: u32 = 3;

/// One agent dot of the observer's mission map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapDot {
    /// The agent.
    pub agent: u32,
    /// Its game position (the agent's position).
    pub pos: crate::maps::compass::GamePos,
    /// The pass's style (`crate::maps::dots::STYLE_DIM` / `STYLE_ALT`).
    pub style: u32,
    /// `0xAARRGGBB` after the dim.
    pub colour: u32,
}

/// The agent dots, observer mode only: the compass's seven `(mask, style)` passes (the same table,
/// `crate::maps::dots::PASSES`), in draw order, each over every agent with no cull.
/// `colour` is the agent's consider colour (the team's), halved per channel under `STYLE_DIM`.
#[must_use]
pub fn agent_dots(
    agents: &[crate::maps::dots::DotAgent],
    colour: impl Fn(&crate::maps::dots::DotAgent) -> u32,
) -> Vec<MapDot> {
    use crate::maps::dots::{PASSES, STYLE_DIM, dim};
    let mut dots = Vec::new();
    for (mask, style) in PASSES {
        for agent in agents {
            if !crate::agent_text::filter::char_test_type(mask, &agent.ty) {
                continue;
            }
            let c = colour(agent);
            dots.push(MapDot {
                agent: agent.id,
                pos: agent.pos,
                style,
                colour: if style & STYLE_DIM != 0 { dim(c) } else { c },
            });
        }
    }
    dots
}

/// The under-marker test: within 384 game units of any shown marker.
#[must_use]
pub fn on_marker(p: [f32; 2], shown_markers: &[[f32; 2]]) -> bool {
    shown_markers.iter().any(|m| {
        let (dx, dy) = (p[0] - m[0], p[1] - m[1]);
        dx * dx + dy * dy < ON_MARKER_SQ
    })
}

/// The selected quest's point as the mission map keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuestPoint {
    /// The quest it belongs to.
    pub quest: u32,
    /// Record 1's position, game units (`None` = reset).
    pub pos: Option<[f32; 2]>,
    /// Record 1's angle, radians in `[0, 2π)`.
    pub angle: f32,
}

impl QuestPoint {
    /// Sets the point of `quest`: the angle restarts at 0.
    pub fn set(&mut self, quest: u32, pt: [f32; 2]) {
        *self = Self {
            quest,
            pos: shown(pt),
            angle: 0.0,
        };
    }

    /// Removes the point.
    pub fn reset(&mut self) {
        self.pos = None;
    }

    /// The spin.
    pub fn advance(&mut self, dt: f32) {
        if self.pos.is_some() {
            let a = dt * QUEST_SPIN + self.angle;
            self.angle = if a < 0.0 {
                a + std::f32::consts::TAU
            } else {
                a
            };
        }
    }

    /// The alpha: 255, faded by the distance to the player within 36 world-map units.
    #[must_use]
    pub fn alpha(at: WorldMapPos, player: WorldMapPos) -> u8 {
        let (dx, dy) = (at.x - player.x, at.y - player.y);
        let d2 = dx * dx + dy * dy;
        if d2 < QUEST_FADE * QUEST_FADE {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "floor of 0..255"
            )]
            let a = (255.0 * d2.sqrt() / QUEST_FADE).floor() as u8;
            return a;
        }
        0xff
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MapDot, adjust_colours, agent_dots, colour_shift, dot_hit, nearest_dot, viewpoint_highlight,
    };

    /// Colour 1, the Kurzick fill
    /// (faction colour `0`, hue 3.89 rad over `(b, g, r)`), turns a red
    /// texel blue as the client draws it; colour 2 (Luxon) keeps it red.
    /// **Fails if** the matrix runs over `(r, g, b)`: the hue mirrors and
    /// red turns green.
    #[test]
    fn the_kurzick_shift_turns_red_blue() {
        let tint = |colour: u8| {
            let mut px = [200_u8, 30, 30, 255];
            adjust_colours(&mut px, &colour_shift(colour).expect("a row"));
            px
        };
        let [r, g, b, a] = tint(1);
        assert!(b > r && b > g, "Kurzick blue: {:?}", [r, g, b]);
        assert_eq!(a, 255, "alpha kept");
        let [r, g, b, _] = tint(2);
        assert!(r > g && r > b, "Luxon red: {:?}", [r, g, b]);
    }

    /// Every team shift leaves brightness and contrast neutral and keeps hue
    /// in `[0, 2π)`; colour 7 is grey (saturation 0); ids past 7 read 7 and
    /// colour 0 has no tint.
    #[test]
    #[allow(clippy::float_cmp, reason = "neutral values are exact")]
    fn the_team_shifts_only_move_hue_saturation_and_lightness() {
        for (i, s) in super::COLOUR_SHIFTS.iter().enumerate() {
            assert_eq!((s.brightness, s.contrast), (0.0, 1.0), "colour {}", i + 1);
            assert!(
                (0.0..core::f32::consts::TAU).contains(&s.hue),
                "colour {}",
                i + 1
            );
        }
        assert_eq!(super::COLOUR_SHIFTS.last().map(|s| s.saturation), Some(0.0));
        assert_eq!(colour_shift(9), colour_shift(7));
        assert_eq!(colour_shift(0), None);
    }
    use crate::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation};
    use crate::maps::compass::GamePos;
    use crate::maps::dots::{DotAgent, STYLE_DIM, dim};

    fn agent(id: u32, relation: Relation, player: bool) -> DotAgent {
        DotAgent {
            id,
            pos: GamePos {
                x: 1000.0 * f32::from(u16::try_from(id).unwrap_or(0)),
                y: 0.0,
            },
            ty: CharType {
                type_word: LIVING_TYPE_WORD,
                relation: Some(relation),
                player,
                ..CharType::default()
            },
            party_size: None,
        }
    }

    /// The observer's mission map draws every agent
    /// the seven passes admit, with no compass cull: a player of each team,
    /// a hero, an NPC (the Guild Lord) and a far-off enemy all get a dot,
    /// coloured by the caller's consider colour, halved under
    /// `STYLE_DIM`. **Fails if** the layer is missing or culls by range.
    #[test]
    fn the_observer_map_dots_every_kind_of_agent() {
        const TEAM_RED: u32 = 0xffff_0000;
        let agents = [
            agent(1, Relation::Ally, true),
            agent(2, Relation::Enemy, true),
            agent(3, Relation::Ally, false),
            agent(4, Relation::Npc, false),
            agent(90, Relation::Enemy, false),
        ];
        let dots = agent_dots(&agents, |_| TEAM_RED);
        for a in &agents {
            assert!(
                dots.iter().any(|d| d.agent == a.id),
                "agent {} has a dot",
                a.id
            );
        }
        for d in &dots {
            let want = if d.style & STYLE_DIM != 0 {
                dim(TEAM_RED)
            } else {
                TEAM_RED
            };
            assert_eq!(d.colour, want);
        }
    }

    fn dot(agent: u32, x: f32, style: u32) -> MapDot {
        MapDot {
            agent,
            pos: crate::maps::compass::GamePos { x, y: 0.0 },
            style,
            colour: 0xffff_ffff,
        }
    }

    /// The viewpoint agent's last dot carries the highlight, its `u` half by
    /// that dot's `STYLE_ALT`; no viewpoint dot, no highlight. **Fails if** the
    /// first dot is taken or the style is ignored.
    #[test]
    fn the_viewpoint_highlight_sits_on_its_last_dot() {
        use crate::maps::dots::STYLE_ALT;
        let dots = [dot(1, 0.0, 0), dot(2, 5.0, 0), dot(2, 5.0, STYLE_ALT)];
        let (d, uv) = viewpoint_highlight(&dots, Some(2)).expect("a highlight");
        assert_eq!(d.style, STYLE_ALT);
        assert_eq!(uv, [0.5, 0.0, 1.0, 0.5]);
        let (_, uv) = viewpoint_highlight(&dots, Some(1)).expect("a highlight");
        assert_eq!(uv, [0.0, 0.0, 0.5, 0.5]);
        assert_eq!(viewpoint_highlight(&dots, Some(9)), None);
        assert_eq!(viewpoint_highlight(&dots, None), None);
    }

    /// The hit test: the nearest dot strictly inside 7 units,
    /// the first of equals. **Fails if** the radius is inclusive, or the
    /// first in range wins over a nearer one.
    #[test]
    fn a_press_picks_the_nearest_dot_within_seven() {
        let dots = [dot(1, 0.0, 0), dot(2, 4.0, 0), dot(3, 20.0, 0)];
        let at = |d: &MapDot| [d.pos.x, d.pos.y];
        assert_eq!(dot_hit(&dots, at, [3.0, 0.0]), Some(2), "nearest");
        assert_eq!(dot_hit(&dots, at, [2.0, 0.0]), Some(1), "first of equals");
        assert_eq!(dot_hit(&dots, at, [27.0, 0.0]), None, "7 away is out");
        assert_eq!(dot_hit(&dots, at, [26.5, 0.0]), Some(3));
    }

    /// "Click to target" takes the nearest dot at any distance, none
    /// without dots. Fails when `dot_hit`'s radius is kept.
    #[test]
    fn click_to_target_takes_the_nearest_dot_anywhere() {
        let dots = [dot(1, 0.0, 0), dot(2, 100.0, 0)];
        let at = |d: &MapDot| [d.pos.x, d.pos.y];
        assert_eq!(nearest_dot(&dots, at, [70.0, 0.0]), Some(2));
        assert_eq!(nearest_dot(&dots, at, [-5_000.0, 0.0]), Some(1), "far off");
        assert_eq!(nearest_dot(&[], at, [0.0, 0.0]), None);
    }
}
