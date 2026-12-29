//! Streaks: the ribbon a projectile (or a swing) trails, drawn by the composition root as
//! ready-placed triangles.
//!
//! [`classes`] is the client's streak class table; [`Streak::new`], [`Streak::advance`] and the
//! segments make and age a ribbon; [`projectile_class`] and [`swing_class`] pick the class of
//! an attack.
//! A row is the segment count, the fade seconds, the texture file, a hue /
//! saturation / lightness shift and the alpha. The streak lays down its
//! `segments` evenly over its duration (`segments / duration` a second), each between the
//! previous and the current pair of `0x5d820664` action points
//! (a sub-step is a cubic through the last two pairs), and every vertex's alpha
//! falls by `alpha / fade` per second; a segment whose newest edge reaches 0 is
//! freed.
//!
//! The classes ([`projectile_class`], [`swing_class`]) follow the agent's
//! status word (`StoC 240/241`): a weapon spell (byte 2 in 6..=15) picks
//! 12..=21 for both; else the weapon's own class only under
//! [`STATUS_WEAPON_STREAKS`], else the defaults (swing 1, a bow's arrow 2).
//!
//! **Assumed / not here**: the vertex RGB is taken as white (a solid class's colour rides in
//! it instead of on a recoloured solid texture); the weapon is told by the wield, not the
//! item's type byte; the ribbon is taken to be always shown.

/// The action point a streak's two edges sit on (`0x5d820664`).
pub const STREAK_POINT: u32 = 0x5d82_0664;
/// The fallback edge's half height about point 0 (`±5` in `z`).
pub const FALLBACK_HALF: f32 = 5.0;
/// The classes of an attack by an agent with no weapon spell (status byte 2 outside 6..15):
/// by weapon under [`STATUS_WEAPON_STREAKS`], else the defaults [`class::SWING`] /
/// [`class::PROJECTILE`].
pub mod class {
    /// Every other swing, and every swing without [`STATUS_WEAPON_STREAKS`].
    pub const SWING: usize = 1;
    /// A bow's projectile (lead type 5 / 28).
    pub const PROJECTILE: usize = 2;
    /// A scythe's swing.
    pub const SCYTHE: usize = 9;
    /// A sword's or a spear's swing; a spear's projectile.
    pub const SWORD_SPEAR: usize = 10;
    /// A hammer's swing.
    pub const HAMMER: usize = 11;
}

/// The status word's (`StoC 240/241`) weapon-spell byte: `(status >> 16) &
/// 0xff`.
const STATUS_WEAPON_SPELL_SHIFT: u32 = 16;
/// The status bits (`0x7f000000`) that, equal to [`STATUS_WEAPON_STREAKS`],
/// give a swing its weapon's class.
const STATUS_STREAK_MODE_MASK: u32 = 0x7f00_0000;
/// See `STATUS_STREAK_MODE_MASK`.
pub const STATUS_WEAPON_STREAKS: u32 = 0x0200_0000;

/// The weapon spell's streak class: `Some` for a status word whose weapon-spell byte is in
/// `6..=15` (6..=14 → 13..=21, 15 → 12; it is both the swing's and the projectile's class).
#[must_use]
pub const fn weapon_spell_class(status: u32) -> Option<usize> {
    match (status >> STATUS_WEAPON_SPELL_SHIFT) & 0xff {
        6 => Some(13),
        7 => Some(14),
        8 => Some(15),
        9 => Some(16),
        10 => Some(17),
        11 => Some(18),
        12 => Some(19),
        13 => Some(20),
        14 => Some(21),
        15 => Some(12),
        _ => None,
    }
}

/// Whether the status word picks the weapon's own swing class
/// (`status & 0x7f000000 == 0x2000000`).
const fn weapon_streaks(status: u32) -> bool {
    status & STATUS_STREAK_MODE_MASK == STATUS_WEAPON_STREAKS
}

/// The class a projectile of an agent wielding `wield` with status word `status` trails (`0`:
/// none): a weapon spell's class for any lead; else the spear's (10) under
/// [`STATUS_WEAPON_STREAKS`], and class 2 for a bow (`0x05` / `0x1c`). Any other lead leaves
/// none (a wand's or a staff's bolt).
#[must_use]
pub const fn projectile_class(wield: u8, status: u32) -> usize {
    use super::wield::{WIELD_BOW, WIELD_SPEAR};
    if let Some(class) = weapon_spell_class(status) {
        return class;
    }
    match wield {
        WIELD_BOW => class::PROJECTILE,
        WIELD_SPEAR if weapon_streaks(status) => class::SWORD_SPEAR,
        _ => 0,
    }
}

/// The class a swing of `wield` with status word `status` draws: a weapon spell's class; else,
/// under [`STATUS_WEAPON_STREAKS`], the weapon's (hammer 11, scythe 9, spear and sword 10, the
/// rest 1); else 1. `WIELD_WEAPON` is an axe or a sword, and only the sword's (`0x1b`) is 10 —
/// the wield cannot tell them, so both draw 1.
#[must_use]
pub const fn swing_class(wield: u8, status: u32) -> usize {
    use super::wield::{WIELD_HAMMER, WIELD_SCYTHE, WIELD_SPEAR};
    if let Some(class) = weapon_spell_class(status) {
        return class;
    }
    if !weapon_streaks(status) {
        return class::SWING;
    }
    match wield {
        WIELD_HAMMER => class::HAMMER,
        WIELD_SCYTHE => class::SCYTHE,
        WIELD_SPEAR => class::SWORD_SPEAR,
        _ => class::SWING,
    }
}

/// Which links a swing streaks: the lead weapon's — link 0 for a bow, a hammer or a scythe,
/// link 1 for the other leads — and for daggers the off-hand's too; `None` (unarmed) streaks
/// the agent's own model.
#[must_use]
pub fn swing_links(wield: u8) -> Vec<Option<usize>> {
    use super::link::{LINK_0, LINK_1};
    use super::wield::{WIELD_BOW, WIELD_DAGGERS, WIELD_HAMMER, WIELD_SCYTHE, WIELD_UNARMED};
    match wield {
        WIELD_UNARMED => vec![None],
        WIELD_BOW | WIELD_HAMMER | WIELD_SCYTHE => vec![Some(LINK_0)],
        WIELD_DAGGERS => vec![Some(LINK_1), Some(LINK_0)],
        _ => vec![Some(LINK_1)],
    }
}

/// A swing streak lasts until the hit: the attack's duration `· 0.5` (`0.4` for a dual strike).
#[must_use]
pub fn swing_duration(duration: f32, dual: bool) -> f32 {
    duration * if dual { 0.4 } else { 0.5 }
}

/// A streak's duration is below 60.
const MAX_DURATION: f32 = 60.0;
/// `u` advances this per segment.
const U_STEP: f32 = 0.1;

use std::cell::Cell;
use std::sync::OnceLock;

use eden_assets::composite::ColorShift;

/// One streak-class row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakClass {
    /// Segments laid over the streak's duration.
    pub segments: u32,
    /// Seconds a vertex takes to fade from `alpha` to 0.
    pub fade: f32,
    /// The texture file; 0 is a solid `0xffc04040` texture.
    pub texture: u32,
    /// The colour shift (hue, saturation, lightness).
    pub hsl: [i8; 3],
    /// A new edge's alpha.
    pub alpha: u8,
}

const fn row(segments: u32, fade: f32, texture: u32, hsl: [i8; 3], alpha: u8) -> StreakClass {
    StreakClass {
        segments,
        fade,
        texture,
        hsl,
        alpha,
    }
}

/// The client's streak classes. Row 0 makes nothing; 1..=4 are solid, the
/// rest textured; 12..=21 are the weapon spells' (6..=15).
const CLASSES: [StreakClass; 22] = [
    row(0, 0.0, 0, [0, 0, 0], 0x0),
    row(128, 0.1, 0, [0, -100, 100], 0x20),
    row(128, 0.1, 0, [0, -100, 100], 0x40),
    row(128, 0.3, 0, [19, 0, -10], 0x80),
    row(128, 0.3, 0, [6, 50, 10], 0x80),
    row(128, 0.2, 9192, [35, 10, 30], 0xc0),
    row(128, 0.2, 9192, [0, 0, 0], 0xc0),
    row(128, 0.2, 85014, [91, 4, -7], 0xc0),
    row(128, 0.2, 85014, [39, 98, 0], 0xc0),
    row(128, 1.5, 9192, [-120, -120, -120], 0xc8),
    row(128, 0.5, 0, [46, 20, 125], 0x64),
    row(128, 1.0, 9192, [-2, 120, 120], 0x80),
    row(128, 1.0, 9192, [83, 100, 50], 0x80),
    row(128, 1.0, 9192, [33, 100, 50], 0x80),
    row(128, 1.0, 9192, [65, 100, 75], 0x80),
    row(128, 1.0, 9192, [0, 100, 75], 0x80),
    row(128, 1.0, 9192, [10, 100, 58], 0x80),
    row(128, 1.0, 9192, [40, 100, 58], 0x80),
    row(128, 1.0, 9192, [72, 42, 91], 0x80),
    row(128, 1.0, 9192, [50, 100, 78], 0x80),
    row(128, 1.0, 9192, [17, 43, 97], 0x80),
    row(128, 1.0, 9192, [3, 27, 71], 0x80),
];

thread_local! {
    /// A test's made-up table ([`use_test_classes`]), this thread only.
    static TEST_CLASSES: Cell<Option<&'static [StreakClass]>> = const { Cell::new(None) };
}

/// The streak-class table: this thread's test rows, else the client's.
#[must_use]
pub fn classes() -> &'static [StreakClass] {
    TEST_CLASSES.get().unwrap_or(&CLASSES)
}

/// Makes a made-up table this thread's: for tests (here and in other
/// crates), which read no exe. Not the client's rows: row 0 makes nothing,
/// the rest lay 100 segments; row 11 fades over two seconds, the others
/// over a fifth; rows 0..=4 are solid, the rest textured.
#[doc(hidden)]
pub fn use_test_classes() {
    static MADE_UP: OnceLock<Vec<StreakClass>> = OnceLock::new();
    let made_up = MADE_UP.get_or_init(|| {
        (0..12_u8)
            .map(|k| match k {
                0 => row(0, 0.0, 0, [0, 0, 0], 0),
                11 => row(100, 2.0, 4321, [12, 34, 56], 0x60),
                1..=4 => row(100, 0.2, 0, [5, -50, 40], 0x60),
                _ => row(100, 0.2, 4321, [0, 0, 0], 0x60),
            })
            .collect()
    });
    TEST_CLASSES.set(Some(made_up));
}

/// One ribbon vertex: world position, alpha, texcoord.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakVertex {
    /// World position.
    pub position: [f32; 3],
    /// Alpha.
    pub alpha: u8,
    /// Texcoord.
    pub uv: [f32; 2],
}

/// An edge: the two action-point positions, `[a, b]`.
pub type Edge = [[f32; 3]; 2];

/// A projectile streak's edge: the first two [`STREAK_POINT`] positions of the posed model
/// when there are two, else `origin` (point 0) `±`[`FALLBACK_HALF`] in `z`. The points are
/// those of the posed, moved model, so a streak starts on the flying model's pair, not on the
/// fallback.
#[must_use]
pub fn edge_from_points(points: &[[f32; 3]], origin: [f32; 3]) -> Edge {
    if let [a, b, ..] = points {
        [*a, *b]
    } else {
        let [x, y, z] = origin;
        [[x, y, z - FALLBACK_HALF], [x, y, z + FALLBACK_HALF]]
    }
}

/// One live streak.
#[derive(Debug, Clone, PartialEq)]
pub struct Streak {
    index: usize,
    class: StreakClass,
    /// Segments per second.
    create_rate: f32,
    /// Alpha per second.
    fade_rate: f32,
    /// The fraction of an alpha unit earlier frames' fade left over: carried
    /// so a frame shorter than one unit's fade still counts toward the next.
    fade_carry: f32,
    /// Seconds since the create.
    age: f32,
    /// Segments laid so far.
    created: u32,
    /// The previous edge.
    prev: Edge,
    /// The edge before that.
    prev_prev: Edge,
    /// The six-vertex slots; `None` is free.
    slots: Vec<Option<[StreakVertex; 6]>>,
    /// The newest segment's slot.
    last: Option<usize>,
}

impl Streak {
    /// A streak of `class` from `edge` laying its segments over `duration` seconds. `None` for
    /// class 0, a class past the table, a duration outside `(0, 60)` or a non-finite edge.
    #[must_use]
    pub fn new(class: usize, edge: Edge, duration: f32) -> Option<Self> {
        let index = class;
        let class = *classes().get(class)?;
        if class.segments == 0 || !(duration > 0.0 && duration < MAX_DURATION) {
            return None;
        }
        if !edge.iter().flatten().all(|c| c.is_finite()) {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "the client's u32 to float")]
        let create_rate = class.segments as f32 / duration;
        let fade_rate = if class.fade > 0.0 {
            f32::from(class.alpha) / class.fade
        } else {
            f32::INFINITY
        };
        Some(Self {
            index,
            class,
            create_rate,
            fade_rate,
            fade_carry: 0.0,
            age: 0.0,
            created: 0,
            prev: edge,
            prev_prev: edge,
            slots: Vec::new(),
            last: None,
        })
    }

    /// Its class's index in [`classes`].
    #[must_use]
    pub const fn class_index(&self) -> usize {
        self.index
    }

    /// The row it was made from.
    #[must_use]
    pub const fn class(&self) -> &StreakClass {
        &self.class
    }

    /// One frame of `dt`: the fade, then the segments due by now from the previous edge to
    /// `edge` (`None`: its model is gone, nothing new). `false` once nothing is left to draw or
    /// lay.
    pub fn advance(&mut self, dt: f32, edge: Option<Edge>) -> bool {
        let total = self.fade_carry + dt.max(0.0) * self.fade_rate;
        let fade = fade_step(total);
        self.fade_carry = if total.is_finite() {
            (total - f32::from(fade)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut alive = false;
        for slot in &mut self.slots {
            let Some(v) = slot else {
                continue;
            };
            for i in [0, 1, 2, 5] {
                if let Some(x) = v.get_mut(i) {
                    x.alpha = x.alpha.saturating_sub(fade);
                }
            }
            v[3].alpha = v[0].alpha;
            v[4].alpha = v[2].alpha;
            if v[2].alpha == 0 && v[5].alpha == 0 {
                *slot = None;
            } else {
                alive = true;
            }
        }
        if let Some(last) = self.last
            && self.slots.get(last).is_none_or(Option::is_none)
        {
            self.last = None;
        }
        self.age += dt.max(0.0);
        #[allow(clippy::cast_precision_loss, reason = "the client's u32 to float")]
        let cap = self.class.segments as f32;
        let due = (self.age * self.create_rate).min(cap);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the client's unsigned floor of a value in [0, segments]"
        )]
        let target = due.max(0.0).floor() as u32;
        let spawning = self.created < self.class.segments;
        if self.created < target
            && let Some(edge) = edge.filter(|e| e.iter().flatten().all(|c| c.is_finite()))
        {
            let n = target.saturating_sub(self.created);
            #[allow(clippy::cast_precision_loss, reason = "a segment count")]
            let step = 1.0 / n as f32;
            let mut t = step;
            for _ in 0..n {
                self.add_segment(&edge, t);
                t += step;
            }
            self.prev_prev = self.prev;
            self.prev = edge;
            alive = true;
        }
        alive || (spawning && edge.is_some())
    }

    /// Lays one segment toward `cur` at fraction `t`.
    fn add_segment(&mut self, cur: &Edge, t: f32) {
        let base = self.class.alpha;
        let (prev_a, prev_b, alpha_a, alpha_b) =
            match self.last.and_then(|i| self.slots.get(i).copied().flatten()) {
                Some(v) => (v[4].position, v[5].position, v[4].alpha, v[5].alpha),
                None => (self.prev[0], self.prev[1], base, base),
            };
        #[allow(clippy::float_cmp, reason = "the client's exact `t != 1.0`")]
        let (new_a, new_b, new_alpha_a, new_alpha_b) = if t == 1.0 {
            (cur[0], cur[1], base, base)
        } else {
            let h = t * t * 0.75 + t * t * t * -0.25;
            let wa = h - t * 0.5;
            let wb = 1.0 - (h + h);
            let wc = t * 0.5 + h;
            let blend = |[a0, a1, a2]: [f32; 3], [b0, b1, b2]: [f32; 3], [c0, c1, c2]: [f32; 3]| {
                [
                    wa * a0 + wb * b0 + wc * c0,
                    wa * a1 + wb * b1 + wc * c1,
                    wa * a2 + wb * b2 + wc * c2,
                ]
            };
            let lerp = |from: u8| {
                let v = (f32::from(base) - f32::from(from)) * t + f32::from(from);
                fade_step(v)
            };
            (
                blend(self.prev_prev[0], self.prev[0], cur[0]),
                blend(self.prev_prev[1], self.prev[1], cur[1]),
                lerp(alpha_a),
                lerp(alpha_b),
            )
        };
        #[allow(clippy::cast_precision_loss, reason = "a segment count")]
        let u0 = self.created as f32 * U_STEP;
        let u1 = u0 + U_STEP;
        let v0 = StreakVertex {
            position: prev_b,
            alpha: alpha_b,
            uv: [u0, 0.0],
        };
        let v2 = StreakVertex {
            position: new_a,
            alpha: new_alpha_a,
            uv: [u1, 1.0],
        };
        let segment = [
            v0,
            StreakVertex {
                position: prev_a,
                alpha: alpha_a,
                uv: [u0, 1.0],
            },
            v2,
            v0,
            v2,
            StreakVertex {
                position: new_b,
                alpha: new_alpha_b,
                uv: [u1, 0.0],
            },
        ];
        let slot = if let Some(free) = self.slots.iter().position(Option::is_none) {
            free
        } else {
            self.slots.push(None);
            self.slots.len().saturating_sub(1)
        };
        if let Some(s) = self.slots.get_mut(slot) {
            *s = Some(segment);
        }
        self.last = Some(slot);
        self.created = self.created.saturating_add(1);
    }

    /// The live segments' triangles, six vertices each.
    pub fn triangles(&self) -> impl Iterator<Item = &StreakVertex> + '_ {
        self.slots.iter().flatten().flatten()
    }
}

/// The client's float-to-unsigned conversion into a byte: truncated, clamped to `0..=255`.
fn fade_step(v: f32) -> u8 {
    if v.is_nan() || v <= 0.0 {
        0
    } else if v >= 255.0 {
        u8::MAX
    } else {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "in 0..255"
        )]
        let b = v as u8;
        b
    }
}

/// The class's colour shift: hue `(h < 0 ? h + 100 : h) · 0.06283186` radians (a hundredth of
/// a turn), saturation and lightness `1 + v · 0.01`.
#[must_use]
pub fn class_shift(class: &StreakClass) -> ColorShift {
    let [h, s, l] = class.hsl.map(i16::from);
    let h = if h < 0 { h.saturating_add(100) } else { h };
    ColorShift {
        brightness: 0.0,
        contrast: 1.0,
        hue: f32::from(h) * HUE_PER_UNIT,
        saturation: f32::from(s) * 0.01 + 1.0,
        lightness: f32::from(l) * 0.01 + 1.0,
    }
}

/// Radians per hue unit.
const HUE_PER_UNIT: f32 = 0.062_831_86;
/// The solid texture's colour for a class with no texture (`0xffc04040`).
const SOLID: u32 = 0xffc0_4040;

/// The RGB a class's vertices carry: a solid class (`texture == 0`) is a `0xffc04040` texture
/// recoloured by [`class_shift`] (Eden draws it white-textured, its colour here); a textured
/// class is white (its texture is recoloured instead, [`recolour_rgba`]). Assumed: the vertex
/// colour reads white.
#[must_use]
pub fn class_colour(class: &StreakClass) -> [u8; 3] {
    if class.texture != 0 {
        return [u8::MAX; 3];
    }
    let texel = class_shift(class)
        .matrix()
        .to_fixed()
        .adjust_argb8888(SOLID);
    let [b, g, r, _] = texel.to_le_bytes();
    [r, g, b]
}

/// Recolours a decoded `R8G8B8A8` texture: every texel through [`class_shift`]'s matrix, alpha
/// untouched.
pub fn recolour_rgba(class: &StreakClass, pixels: &mut [u8]) {
    let matrix = class_shift(class).matrix().to_fixed();
    let (texels, _) = pixels.as_chunks_mut::<4>();
    for texel in texels {
        let [r, g, b, a] = *texel;
        let [b, g, r, _] = matrix
            .adjust_argb8888(u32::from_le_bytes([b, g, r, a]))
            .to_le_bytes();
        *texel = [r, g, b, a];
    }
}

#[cfg(test)]
mod tests {
    use super::{Streak, class, class_colour, classes, use_test_classes};

    fn edge(x: f32) -> super::Edge {
        [[x, 0.0, 0.0], [x, 0.0, 10.0]]
    }

    /// A projectile streak lays its (made-up) 100 segments evenly over its
    /// flight, each fading out over its class's 0.2 s, and dies once all have. Catches all
    /// segments at once, a streak that never fades, or one that dies while still visible.
    #[test]
    fn a_streak_lays_over_its_flight_then_fades_away() {
        use_test_classes();
        let mut s = Streak::new(class::PROJECTILE, edge(0.0), 1.0).expect("class 2");
        assert!(s.advance(0.5, Some(edge(50.0))));
        assert_eq!(
            s.triangles().count(),
            50 * 6,
            "half the flight, half the segments"
        );
        assert!(s.advance(0.5, Some(edge(100.0))));
        assert_eq!(
            s.triangles().count(),
            50 * 6,
            "the first half faded in its 0.2 s; the second half just laid"
        );
        let mut steps = 0;
        while s.advance(0.02, None) {
            steps += 1;
            assert!(steps < 100, "it fades out");
        }
        assert_eq!(s.triangles().count(), 0);
        assert!(steps >= 3, "{steps}: 0.2 s at 0.02 s a step");
    }

    /// **A PROJECTILE'S TRAIL ALONG +X LIES ALONG X** (the client draws them horizontally). An
    /// arrow (file 8502: its two `0x5d820664` points 2.4 apart across the flight) flies +X at a
    /// constant height; the streak starts on the posed pair and every vertex it lays stays at
    /// that height, spanning x, 2.4 wide in y. Without points the edge is point 0 `±5` in `z`.
    /// Fails on starting on the `±5` fallback while the pair is there.
    #[test]
    fn a_projectile_trail_along_x_lies_along_x() {
        use super::{FALLBACK_HALF, edge_from_points};
        use_test_classes();
        let z = -2700.0;
        let posed = |x: f32| [[x, -1.2, z], [x, 1.2, z]];
        let mut s = Streak::new(
            class::PROJECTILE,
            edge_from_points(&posed(0.0), [0.0, 0.0, z]),
            0.9,
        )
        .expect("class 2");
        for i in 1..=30_u16 {
            let x = f32::from(i) * 12.0;
            s.advance(1.0 / 60.0, Some(edge_from_points(&posed(x), [x, 0.0, z])));
        }
        let span = |axis: usize| {
            let (lo, hi) = s.triangles().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                (lo.min(v.position[axis]), hi.max(v.position[axis]))
            });
            hi - lo
        };
        assert!(s.triangles().count() > 0);
        assert!(span(2) < 1e-3, "vertical extent {}", span(2));
        // Class 2 fades in 0.2 s: about twelve frames of 12 units are left.
        assert!(span(0) > 50.0, "along the flight {}", span(0));
        assert!((span(1) - 2.4).abs() < 1e-3, "across {}", span(1));
        let fallback = edge_from_points(&[], [5.0, 6.0, z]);
        assert_eq!(
            fallback,
            [[5.0, 6.0, z - FALLBACK_HALF], [5.0, 6.0, z + FALLBACK_HALF]]
        );
    }

    /// Half a second fades a hammer streak (48 alpha a second) by the
    /// same amount at 200 fps as at 60 fps, within one unit. **Fails if**
    /// each frame's fraction of a unit is dropped again (no fade at all
    /// above 128 fps).
    #[test]
    fn the_fade_over_a_time_does_not_depend_on_the_frame_rate() {
        use_test_classes();
        let faded = |fps: u16| {
            let mut s = Streak::new(class::HAMMER, edge(0.0), 0.5).expect("class 11");
            s.advance(0.5, Some(edge(100.0)));
            let before = s.triangles().next().expect("laid").alpha;
            for _ in 0..fps.div_euclid(2) {
                s.advance(1.0 / f32::from(fps), None);
            }
            let after = s.triangles().next().expect("still visible").alpha;
            before - after
        };
        let (fast, slow) = (faded(200), faded(60));
        assert!(
            fast.abs_diff(slow) <= 1,
            "200 fps faded {fast}, 60 fps {slow}"
        );
    }

    /// Class 0 and an out-of-range duration make nothing.
    #[test]
    fn no_streak_for_class_zero_or_a_bad_duration() {
        use_test_classes();
        assert!(Streak::new(0, edge(0.0), 1.0).is_none());
        assert!(Streak::new(2, edge(0.0), 0.0).is_none());
        assert!(Streak::new(2, edge(0.0), 60.0).is_none());
        assert!(Streak::new(classes().len(), edge(0.0), 1.0).is_none());
    }

    /// The classes and links by wield,
    /// under status `0x2000000`: a bow's arrow class 2, a spear's 10, a
    /// wand's bolt none; the hammer, scythe and spear swings 11, 9, 10, the
    /// rest 1; daggers streak both hands, a bow / hammer / scythe its link
    /// 0, unarmed its own body. Catches a wand bolt with a streak or a swing on
    /// the wrong link.
    #[test]
    fn the_classes_and_links_follow_the_weapon() {
        use super::super::wield::{
            WIELD_BOW, WIELD_DAGGERS, WIELD_HAMMER, WIELD_SCYTHE, WIELD_SPEAR, WIELD_UNARMED,
            WIELD_WAND, WIELD_WEAPON,
        };
        use super::{STATUS_WEAPON_STREAKS, projectile_class, swing_class, swing_links};
        let s = STATUS_WEAPON_STREAKS;
        assert_eq!(projectile_class(WIELD_BOW, s), 2);
        assert_eq!(projectile_class(WIELD_SPEAR, s), 10);
        assert_eq!(projectile_class(WIELD_WAND, s), 0);
        assert_eq!(
            [WIELD_HAMMER, WIELD_SCYTHE, WIELD_SPEAR, WIELD_WEAPON].map(|w| swing_class(w, s)),
            [11, 9, 10, 1]
        );
        assert_eq!(swing_links(WIELD_DAGGERS), [Some(1), Some(0)]);
        assert_eq!(swing_links(WIELD_BOW), [Some(0)]);
        assert_eq!(swing_links(WIELD_WEAPON), [Some(1)]);
        assert_eq!(swing_links(WIELD_UNARMED), [None]);
    }

    /// **A WEAPON SPELL PICKS ITS OWN STREAK; WITHOUT ONE, THE WEAPON'S CLASS NEEDS STATUS
    /// `0x2000000`**: weapon-spell byte 6..=14 → classes 13..=21 and 15 → 12, for the swing and
    /// the projectile alike (a wand's bolt too); 5 and 16 are no spell. With no spell and the
    /// status's top field not 2 (a word of 0, the common case), every swing is 1, a bow's arrow
    /// 2, a spear's throw none.
    ///
    /// Fails without the `0x2000000` gate on the weapon classes (the hammer
    /// swings 11 at status 0) or with the table shifted by one.
    #[test]
    fn a_weapon_spell_picks_its_streak_and_the_weapon_needs_the_mode() {
        use super::super::wield::{WIELD_BOW, WIELD_HAMMER, WIELD_SPEAR, WIELD_WAND};
        use super::{STATUS_WEAPON_STREAKS, projectile_class, swing_class, weapon_spell_class};
        let spell = |byte: u32| byte << 16;
        assert_eq!(
            (6..=15)
                .map(|b| weapon_spell_class(spell(b)))
                .collect::<Vec<_>>(),
            [13, 14, 15, 16, 17, 18, 19, 20, 21, 12].map(Some)
        );
        assert_eq!(weapon_spell_class(spell(5)), None);
        assert_eq!(weapon_spell_class(spell(16)), None);
        // `0x2090000`: spell 9 wins.
        assert_eq!(swing_class(WIELD_HAMMER, 0x0209_0000), 16);
        assert_eq!(projectile_class(WIELD_WAND, spell(12) | 0x80), 19);
        assert_eq!(swing_class(WIELD_HAMMER, 0), 1);
        assert_eq!(swing_class(WIELD_HAMMER, STATUS_WEAPON_STREAKS), 11);
        assert_eq!(projectile_class(WIELD_BOW, 0), 2);
        assert_eq!(projectile_class(WIELD_SPEAR, 0), 0);
    }

    /// A zero shift (row 6) leaves a texture as it is; any shift keeps alpha
    /// and moves colour (row 11). Catches swapped channels or a touched alpha.
    #[test]
    fn recolouring_keeps_alpha_and_a_zero_shift_changes_nothing() {
        use super::recolour_rgba;
        use_test_classes();
        let texel = [200u8, 60, 30, 77];
        let mut same = texel;
        recolour_rgba(&classes()[6], &mut same);
        assert_eq!(same, texel);
        let mut shifted = texel;
        recolour_rgba(&classes()[11], &mut shifted);
        assert_eq!(shifted[3], 77, "alpha untouched");
        assert_ne!(shifted, texel);
    }

    /// A solid class under its colour shift: saturation `-100` leaves `0xc04040`'s grey part,
    /// and a higher lightness makes it lighter; a textured class is white. Catches a solid class
    /// drawn white, or saturation and lightness swapped.
    #[test]
    fn a_solid_class_without_saturation_is_a_grey() {
        let solid = |l: i8| super::StreakClass {
            segments: 1,
            fade: 1.0,
            texture: 0,
            hsl: [0, -100, l],
            alpha: 1,
        };
        let [r, g, b] = class_colour(&solid(0));
        assert!(r == g && g == b, "{r} {g} {b}");
        let [lighter, ..] = class_colour(&solid(50));
        assert!(lighter > r, "{lighter} > {r}");
        let textured = super::StreakClass {
            texture: 1,
            ..solid(0)
        };
        assert_eq!(class_colour(&textured), [255; 3]);
    }

    /// Without a test table the client's rows stand: row 0 makes nothing,
    /// the default swing and arrow rows are solid, every weapon spell's row
    /// is textured and lasts a second.
    #[test]
    fn the_client_classes_stand_without_a_test_table() {
        let rows = classes();
        assert_eq!(rows.len(), 22);
        assert_eq!(rows.first().map(|c| c.segments), Some(0));
        for k in [super::class::SWING, super::class::PROJECTILE] {
            assert_eq!(rows.get(k).map(|c| c.texture), Some(0), "{k}");
        }
        for c in rows.get(12..).unwrap_or(&[]) {
            assert_ne!(c.texture, 0);
            assert!((c.fade - 1.0).abs() < f32::EPSILON);
        }
    }
}
