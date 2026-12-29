//! GWToolbox's minimap **symbols** layer
//! (`Widgets/Minimap/SymbolsRenderer.cpp` at `e5189c58c`): a star on each
//! quest marker, an arrow at the compass edge towards a far one, and a north
//! arrow. **OURS** in Eden (a GWToolbox layer; the client compass draws only
//! its own quest locator). The geometry is
//! here, in game units; the mission map places it
//! (`eden-cli maps_hud/mission.rs`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`star`], [`quest_arrow`], [`north_arrow`] | `Initialize` (88–130): the three meshes |
//! | [`advance_tau`] | `Render`'s `tau += 0.05 · 60 / fps`, wrapped at 10π |
//! | [`symbols`] | `Render` (132–231): the active quest first, the others with `render_all_quests`; one marker per position; a colour of alpha 0 skips the quest; the star turned `−tau/5` and pulsing `1 + 0.3 sin tau`; beyond `(Compass − 250) / zoom` an arrow at that radius pointing at the marker; the north arrow 5000 north of the player |
//!
//! The quest symbols draw through `constant_colour_ps`
//! (`Shaders/constant_colour_ps.hlsl`: `return color;` from `c0`, set by
//! `SetPixelShaderConstantF(0, quest_color)` in `draw_quest_marker`), so the shader
//! constant wins over the mesh's `Sub` / `Add` vertex colours (`Initialize` 101-115):
//! a quest star or arrow is one flat colour (`QuestModule::GetQuestColor`), alpha
//! included, and the symbol modifier shades only the north arrow (drawn after
//! `SetPixelShader(nullptr)`, its vertex colours). A quest whose colour has alpha 0 is
//! skipped (`draw_quest_marker` 168-171, "Skip invisible quests"), so at GWToolbox's
//! defaults (`color_other_quests` `0x00006400`) only the active quest has a star. (The
//! world map's markers differ in GWToolbox itself: `DrawQuestMarkerOnWorldMap` draws
//! an alpha-0 tint white, `WorldMapWidget.cpp` 701 / 729;
//! `maps_hud::world::markers::quest_tint`.)
//!
//! Source: transcribed from GWToolbox++ `SymbolsRenderer.{h,cpp}` and
//! `Color.h` (`Colors::Add` / `Sub`, per channel, clamped).

/// `star_size_big`, game units.
pub const STAR_BIG: f32 = 300.0;
/// `star_size_small`.
pub const STAR_SMALL: f32 = 150.0;
/// `star_ntriangles`.
pub const STAR_TRIANGLES: u16 = 16;
/// `GW::Constants::Range::Compass`.
pub const COMPASS_RANGE: f32 = 5000.0;
/// The arrow sits this far inside the compass range.
pub const ARROW_INSET: f32 = 250.0;
/// The zoom that fits GWToolbox's 5000-unit minimap
/// onto the client compass's 4500-unit disc (Assumed: the symbols keep their
/// game positions; the edge arrow and the sizes follow the zoom, as on a zoomed
/// GWToolbox minimap).
pub const COMPASS_ZOOM: f32 = COMPASS_RANGE / super::COMPASS_REACH;

/// `tau` wraps here (`10π`).
const TAU_WRAP: f32 = 10.0 * std::f32::consts::PI;

/// The layer's colours, `0xAARRGGBB` (`SymbolsRenderer.h` 21–25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SymbolColours {
    /// `color_quest`: the active quest.
    pub quest: u32,
    /// `color_other_quests`.
    pub other: u32,
    /// `color_north`.
    pub north: u32,
    /// `color_modifier`.
    pub modifier: u32,
}

impl Default for SymbolColours {
    fn default() -> Self {
        Self {
            quest: 0xFF22_EF22,
            other: 0x0000_6400,
            north: 0xFFFF_8000,
            modifier: 0x001E_1E1E,
        }
    }
}

/// A triangle list in game units, a colour (`0xAARRGGBB`) per vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Triangles {
    /// Positions, three per triangle.
    pub positions: Vec<[f32; 2]>,
    /// Colours, one per position.
    pub colours: Vec<u32>,
}

impl Triangles {
    pub(crate) fn push(&mut self, p: [f32; 2], colour: u32) {
        self.positions.push(p);
        self.colours.push(colour);
    }
}

/// `Colors::Add` / `Sub`: per channel, clamped to `0..=255`.
pub(crate) fn channels(a: u32, b: u32, add: bool) -> u32 {
    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
    let mut out = [0u8; 4];
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = if add {
            x.saturating_add(y)
        } else {
            x.saturating_sub(y)
        };
    }
    u32::from_be_bytes(out)
}

/// `XMMatrixRotationZ(angle) · Scaling(scale) · Translation(at)` applied to
/// a mesh point (D3D row vectors: rotate, then scale, then move).
fn place(p: [f32; 2], angle: f32, scale: f32, at: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    let x = p[0].mul_add(cos, -(p[1] * sin));
    let y = p[0].mul_add(sin, p[1] * cos);
    [x.mul_add(scale, at[0]), y.mul_add(scale, at[1])]
}

/// The quest star at `at`, turned `angle`, scaled `scale`, in `colour`.
pub fn star(out: &mut Triangles, at: [f32; 2], angle: f32, scale: f32, colour: u32) {
    let step = std::f32::consts::TAU / f32::from(STAR_TRIANGLES);
    for i in 0..STAR_TRIANGLES {
        let size = |k: u16| {
            if k.is_multiple_of(2) {
                STAR_SMALL
            } else {
                STAR_BIG
            }
        };
        let a1 = step * f32::from(i);
        let a2 = step * f32::from(i.saturating_add(1));
        let p1 = [a1.cos() * size(i), a1.sin() * size(i)];
        let p2 = [
            a2.cos() * size(i.saturating_add(1)),
            a2.sin() * size(i.saturating_add(1)),
        ];
        for p in [p1, p2, [0.0, 0.0]] {
            out.push(place(p, angle, scale, at), colour);
        }
    }
}

/// The quest arrow (pointing `+y` before the turn).
pub fn quest_arrow(out: &mut Triangles, at: [f32; 2], angle: f32, scale: f32, colour: u32) {
    for p in [
        [0.0, -125.0],
        [250.0, -250.0],
        [0.0, 250.0],
        [0.0, 250.0],
        [-250.0, -250.0],
        [0.0, -125.0],
    ] {
        out.push(place(p, angle, scale, at), colour);
    }
}

/// The north arrow at `at` (5000 north of the player), shaded by the
/// modifier: its two inner points `Add(north, modifier)`.
pub fn north_arrow(out: &mut Triangles, at: [f32; 2], c: SymbolColours) {
    let inner = channels(c.north, c.modifier, true);
    for (p, colour) in [
        ([0.0, -375.0], inner),
        ([250.0, -500.0], c.north),
        ([0.0, 0.0], c.north),
        ([0.0, 0.0], c.north),
        ([-250.0, -500.0], c.north),
        ([0.0, -375.0], inner),
    ] {
        out.push(place(p, 0.0, 1.0, at), colour);
    }
}

/// `Render`'s clock: `tau += 0.05 · 60 · dt`, wrapped at 10π.
#[must_use]
pub fn advance_tau(tau: f32, dt: f32) -> f32 {
    let t = (0.05 * 60.0f32).mul_add(dt, tau);
    if t > TAU_WRAP { t - TAU_WRAP } else { t }
}

/// The layer for one frame: `quests` the log's `(id, marker)` (game units),
/// `active` the active quest, `all` `render_all_quests`, `player` the
/// observed agent, `zoom` the map's zoom scale (1 on the mission map),
/// `north` the north arrow's distance (GWToolbox's 5000; the compass's rim on
/// the compass).
#[must_use]
#[allow(clippy::too_many_arguments, reason = "GWToolbox's render inputs")]
pub fn symbols(
    quests: &[(u32, [f32; 2])],
    active: Option<u32>,
    all: bool,
    player: [f32; 2],
    (zoom, north): (f32, f32),
    tau: f32,
    c: SymbolColours,
) -> Triangles {
    let mut out = Triangles::default();
    let zoom = zoom.max(f32::EPSILON);
    let marker_scale = 1.0 / zoom;
    let pulse = (0.3 * tau.sin()).mul_add(marker_scale, marker_scale);
    let reach = (COMPASS_RANGE - ARROW_INSET) / zoom;
    let mut drawn: Vec<[f32; 2]> = Vec::new();
    let ordered = quests
        .iter()
        .filter(|q| Some(q.0) == active)
        .chain(quests.iter().filter(|q| Some(q.0) != active));
    for &(id, at) in ordered {
        let is_active = Some(id) == active;
        if !(all || is_active) || !at.iter().all(|v| v.is_finite()) || drawn.contains(&at) {
            continue;
        }
        let colour = if is_active { c.quest } else { c.other };
        if colour >> 24 == 0 {
            continue;
        }
        star(&mut out, at, -tau / 5.0, pulse, colour);
        let v = [at[0] - player[0], at[1] - player[1]];
        let len = v[0].hypot(v[1]);
        if len > reach {
            let k = reach / len;
            let edge = [v[0].mul_add(k, player[0]), v[1].mul_add(k, player[1])];
            let angle = v[1].atan2(v[0]) - std::f32::consts::FRAC_PI_2;
            quest_arrow(&mut out, edge, angle, pulse, colour);
        }
        drawn.push(at);
    }
    north_arrow(&mut out, [player[0], player[1] + north], c);
    out
}

/// The compass disc's radius on the canvas (`0.40625`, 4500 game units).
const RIM: f32 = 0.406_25;

/// `t` (game units) on the compass canvas (`u, v` in
/// `0..1`, `v` up) around `origin`, turned by `basis`
/// (`world_to_compass`'s arithmetic). A triangle
/// whose centre is off the 4500 disc is dropped and a corner past the rim
/// is pulled onto it (Assumed: GWToolbox's circular minimap clips at its rim;
/// the edge arrow and the north arrow touch it).
#[must_use]
#[expect(
    clippy::many_single_char_names,
    reason = "GWToolbox's k, c, s, p and r"
)]
pub fn on_compass(t: &Triangles, origin: super::GamePos, basis: super::CompassBasis) -> Triangles {
    let k = crate::maps::transform::COMPASS_INV_SPAN;
    let (c, s) = (basis.x, basis.y);
    let canvas = |[x, y]: [f32; 2]| {
        let (dx, dy) = ((x - origin.x) * k, (y - origin.y) * k);
        [s * dx - c * dy, s * dy + c * dx]
    };
    let mut out = Triangles::default();
    for (tri, colours) in t
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .zip(t.colours.as_chunks::<3>().0)
    {
        let pts: Vec<[f32; 2]> = tri.iter().map(|&p| canvas(p)).collect();
        let centre = pts
            .iter()
            .fold([0.0f32; 2], |a, p| [a[0] + p[0] / 3.0, a[1] + p[1] / 3.0]);
        if centre[0].hypot(centre[1]) > RIM {
            continue;
        }
        for (p, &colour) in pts.into_iter().zip(colours) {
            let r = p[0].hypot(p[1]);
            let p = if r > RIM {
                [p[0] * RIM / r, p[1] * RIM / r]
            } else {
                p
            };
            out.push([p[0] + 0.5, p[1] + 0.5], colour);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A star is 16 triangles with tips at 150 / 300; a far quest gets an
    /// edge arrow at 4750; an other quest only with "all"; a shared position
    /// draws once; the north arrow sits 5000 north, its inner points
    /// shaded. Fails when the arrow is at the full range, or other quests
    /// always draw.
    #[test]
    fn the_symbols_follow_gwtoolbox() {
        let c = SymbolColours::default();
        let quests = [(1, [100.0, 0.0]), (2, [9000.0, 0.0]), (3, [100.0, 0.0])];
        let only_active = symbols(&quests, Some(2), false, [0.0, 0.0], (1.0, 5000.0), 0.0, c);
        // The active star (48) + its arrow (6) + north (6).
        assert_eq!(only_active.positions.len(), 48 + 6 + 6);
        let arrow_tip = only_active.positions.get(48 + 2).copied().expect("arrow");
        assert!((arrow_tip[0] - 5000.0).abs() < 0.01, "{arrow_tip:?}");
        let mut c2 = c;
        c2.other = 0xFF00_00FF;
        let all = symbols(&quests, Some(2), true, [0.0, 0.0], (1.0, 5000.0), 0.0, c2);
        assert_eq!(
            all.positions.len(),
            48 + 6 + 48 + 6,
            "quest 3 shares quest 1's point"
        );
        let none = symbols(&quests, Some(2), true, [0.0, 0.0], (1.0, 5000.0), 0.0, c);
        assert_eq!(
            none.positions.len(),
            48 + 6 + 6,
            "other colour alpha 0: skipped"
        );
        // A translucent other colour draws its
        // star in that colour, alpha kept; the stars are flat (the shader
        // constant), only the north arrow takes the modifier.
        let mut half = c;
        half.other = 0x8000_6400;
        let some = symbols(&quests, Some(2), true, [0.0, 0.0], (1.0, 5000.0), 0.0, half);
        let other_star = some.colours.get(54..54 + 48).expect("quest 1's star");
        assert!(other_star.iter().all(|&k| k == 0x8000_6400));
        let active_star = some.colours.get(..48).expect("the active star");
        assert!(active_star.iter().all(|&k| k == c.quest));
        let first = all.positions.first().copied().expect("star");
        assert!((first[0] - STAR_SMALL - 9000.0).abs() < 0.01);
        let tip = all
            .positions
            .len()
            .checked_sub(4)
            .and_then(|i| all.positions.get(i))
            .copied()
            .expect("north");
        assert!(
            tip[0].abs() < 0.01 && (tip[1] - 5000.0).abs() < 0.01,
            "{tip:?}"
        );
        assert_eq!(all.colours.last(), Some(&0xFFFF_9E1E));
        assert!((advance_tau(0.0, 1.0) - 3.0).abs() < 1e-6);
        // On the compass, the far star is off the disc
        // (dropped), the near one and the north arrow at the rim stay.
        let basis = super::super::CompassBasis { x: 0.0, y: 1.0 };
        let origin = super::super::GamePos { x: 0.0, y: 0.0 };
        let on = symbols(
            &quests,
            Some(2),
            true,
            [0.0, 0.0],
            (COMPASS_ZOOM, super::super::COMPASS_REACH),
            0.0,
            c2,
        );
        let drawn = on_compass(&on, origin, basis);
        assert_eq!(
            drawn.positions.len(),
            48 + 6 + 6,
            "quest 1's star, the edge arrow, north"
        );
        assert!(
            drawn
                .positions
                .iter()
                .all(|p| p.iter().all(|v| (0.0..=1.0).contains(v)))
        );
    }
}
