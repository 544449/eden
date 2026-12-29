//! GWToolbox's minimap range layer's conditional
//! circles (`Widgets/Minimap/RangeRenderer.cpp` at `e5189c58c`): the Heart of
//! Shadow circle and line, the chain-aggro circle on an enemy target and the
//! res-aggro circle on a dead ally. **OURS** in Eden (a GWToolbox layer; the
//! client compass has no range geometry). Pure,
//! in game units; the mission map places them
//! (`eden-cli maps_hud/mission.rs`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`HOS_RADIUS`], [`CHAIN_AGGRO_RADIUS`], [`EARSHOT`] | `Initialize` (215–247): the special circles' radii |
//! | [`have_hos`] | `HaveHos` (380–398): Heart of Shadow or Viper's Defense on the player's bar |
//! | [`special_lines`] | `Render` (328–378): `HoS` circle on the player while `havehos_`; chain aggro (an alpha) on an enemy target; res aggro (an alpha) on a dead non-attackable ally in an explorable; the `HoS` line `260..460` from the player, away from a living target within spell range |
//!
//! | [`DEFAULT_CIRCLES`], [`user_circles`], [`user_lines`] | `circles_` (`LoadDefaultCircles` 23-32, the table 118-200, `Render`'s user loop 304-318): each visible circle with an alpha, on the player, or on the target when `on_target` (none: not drawn) |
//!
//! **Not here:** the shadow-step marker and lines (`PingsLinesRenderer`'s:
//! [`super::shadow_step`]). The user circles are the list
//! `crate::qol::lists::ListId::RangeCircles` (its editor is the Options list
//! editor).
//!
//! Source: transcribed from GWToolbox++ `RangeRenderer.{h,cpp}`; skill
//! numbers from GWCA `Constants/Skills.h`. Skill ids match the client's skill
//! table (`client_ids`); the ranges are the client's skill-table radii, except
//! Spellcast 1248, which is still GWCA's (no client figure).

/// The `HoS` circle's radius (`CreateCircle(360.f, …)`).
pub const HOS_RADIUS: f32 = 360.0;
/// The chain-aggro circle's radius (`700.f`).
pub const CHAIN_AGGRO_RADIUS: f32 = 700.0;
/// Earshot, the res-aggro circle: the client's skill-table radius;
/// GWToolbox/GWCA use 1012 (`Range::Earshot`).
pub const EARSHOT: f32 = 1000.0;
/// GWCA `Range::Spellcast`: the `HoS` line's reach. Kept: no skill in the
/// client's table has a 1248 radius, so there is no client figure to take.
pub const SPELLCAST: f32 = 1248.0;
/// The `HoS` line's ends from the player (`{260, 0}`, `{460, 0}`).
pub const HOS_LINE: [f32; 2] = [260.0, 460.0];
/// GWCA `SkillID::Heart_of_Shadow`.
pub const HEART_OF_SHADOW: u32 = 1032;
/// GWCA `SkillID::Vipers_Defense`.
pub const VIPERS_DEFENSE: u32 = 769;
/// Segments of a circle (Assumed, as the mission map's range rings).
const SEGMENTS: u16 = 96;

/// The special circles' colours, `0xAARRGGBB` (`RangeRenderer.cpp` 37–40).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialColours {
    /// `color_range_hos`.
    pub hos: u32,
    /// `color_range_chain_aggro` (alpha 0 by default: hidden).
    pub chain: u32,
    /// `color_range_res_aggro`.
    pub res: u32,
    /// `color_range_shadowstep_aggro`.
    pub shadow: u32,
}

impl Default for SpecialColours {
    fn default() -> Self {
        Self {
            hos: 0xFF88_1188,
            chain: 0x0099_4444,
            res: 0x64D6_D6D6,
            shadow: 0xC880_0080,
        }
    }
}

/// The current target as the circles read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeTarget {
    /// Its position, game units.
    pub pos: [f32; 2],
    /// `allegiance == Enemy`.
    pub enemy: bool,
    /// `allegiance == Ally_NonAttackable`.
    pub ally: bool,
    /// `GetIsDead`.
    pub dead: bool,
}

/// `HaveHos`: the player's bar holds Heart of Shadow or Viper's Defense.
#[must_use]
pub fn have_hos(bar: &[u32]) -> bool {
    bar.iter()
        .any(|&s| s == HEART_OF_SHADOW || s == VIPERS_DEFENSE)
}

/// A closed circle polyline around `c`.
pub(crate) fn circle(c: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let step = std::f32::consts::TAU / f32::from(SEGMENTS);
    (0..=SEGMENTS)
        .map(|k| {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            [radius.mul_add(cos, c[0]), radius.mul_add(sin, c[1])]
        })
        .collect()
}

/// GWCA `SkillID::Shadow_of_Haste` / `Shadow_Walk`: the casts that set
/// the shadow-step mark (`Minimap.cpp` `kSkillActivated` 902-909).
pub const SHADOW_OF_HASTE: u32 = 929;
/// See [`SHADOW_OF_HASTE`].
pub const SHADOW_WALK: u32 = 1650;

/// `Minimap`'s `shadowstep_location`: the controlled agent's position
/// at its Shadow of Haste / Shadow Walk, kept while one of the two is among
/// its effects (`Update` 1281-1298).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShadowStep {
    mark: Option<[f32; 2]>,
    /// `PingsLinesRenderer`'s Recall target.
    pub recall: super::shadow_step::Recall,
}

impl ShadowStep {
    /// The controlled agent used `skill` at `pos`.
    pub fn on_cast(&mut self, skill: u32, pos: [f32; 2]) {
        if skill == SHADOW_OF_HASTE || skill == SHADOW_WALK {
            self.mark = Some(pos);
        }
    }

    /// Each frame: `effect` whether either effect is still on the agent.
    pub fn keep(&mut self, effect: bool) {
        if !effect {
            self.mark = None;
        }
    }

    /// The mark.
    #[must_use]
    pub const fn mark(&self) -> Option<[f32; 2]> {
        self.mark
    }
}

/// `Render`'s shadow-step circle: Earshot around the mark while its
/// colour has an alpha.
#[must_use]
pub fn shadow_step_line(mark: Option<[f32; 2]>, colour: u32) -> Option<(Vec<[f32; 2]>, u32)> {
    let mark = mark.filter(|_| colour >> 24 != 0)?;
    Some((circle(mark, EARSHOT), colour))
}

/// `LoadDefaultCircles`: label, radius (the client's skill-table radii;
/// GWToolbox/GWCA use Spirit 2512 and Aggro 1012), `0xAARRGGBB`;
/// each visible, on the player, 1 px.
pub const DEFAULT_CIRCLES: [(&str, f32, u32); 5] = [
    ("Compass", 5000.0, 0xFF66_6611),
    ("Spirit Extended", 3500.0, 0xFF33_7733),
    ("Spirit", 2500.0, 0xFF33_7733),
    ("Cast", SPELLCAST, 0xFF11_7777),
    ("Aggro", EARSHOT, 0xFF99_4444),
];

/// One of the user's circles (`RangeRenderer`'s `circles_` row).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UserCircle {
    /// `visible`.
    pub visible: bool,
    /// `radius`, game units.
    pub radius: f32,
    /// `on_target`: around the current target, else the player.
    pub on_target: bool,
    /// `line_thickness`, pixels.
    pub width_px: f32,
    /// `color`, `0xAARRGGBB`.
    pub argb: u32,
}

/// The list's rows (`visible`, label, radius, origin 0 player / 1
/// target, width, `#RRGGBBAA`) as circles; a row that does not parse is
/// skipped.
#[must_use]
pub fn user_circles(rows: &[Vec<String>]) -> Vec<UserCircle> {
    rows.iter()
        .filter_map(|r| {
            let [visible, _label, radius, origin, width, colour] = r.as_slice() else {
                return None;
            };
            Some(UserCircle {
                visible: visible == "1",
                radius: radius.trim().parse().ok()?,
                on_target: origin == "1",
                width_px: width.trim().parse().ok()?,
                argb: crate::qol::colour::parse_hex(colour)?,
            })
        })
        .collect()
}

/// [`DEFAULT_CIRCLES`] as circles (the list's defaults).
#[must_use]
pub fn default_user_circles() -> Vec<UserCircle> {
    DEFAULT_CIRCLES
        .iter()
        .map(|&(_, radius, argb)| UserCircle {
            visible: true,
            radius,
            on_target: false,
            width_px: 1.0,
            argb,
        })
        .collect()
}

/// `Render`'s user circles: each visible one with a non-zero alpha,
/// around `player`, or around `target` when `on_target` (no target: not
/// drawn), as `(polyline, colour, width px)` in game units.
#[must_use]
pub fn user_lines(
    circles: &[UserCircle],
    player: [f32; 2],
    target: Option<[f32; 2]>,
) -> Vec<(Vec<[f32; 2]>, u32, f32)> {
    circles
        .iter()
        .filter(|c| c.visible && c.argb >> 24 != 0)
        .filter_map(|c| {
            let at = if c.on_target { target? } else { player };
            Some((circle(at, c.radius), c.argb, c.width_px))
        })
        .collect()
}

/// `Render`'s special circles and the `HoS` line, as `(polyline, colour)` in
/// game units. `player` the controlled agent (and whether it is dead),
/// `explorable` the instance type.
#[must_use]
pub fn special_lines(
    (player, player_dead): ([f32; 2], bool),
    have_hos: bool,
    target: Option<RangeTarget>,
    explorable: bool,
    c: SpecialColours,
) -> Vec<(Vec<[f32; 2]>, u32)> {
    let visible = |argb: u32| argb >> 24 != 0;
    let mut out = Vec::new();
    if have_hos {
        out.push((circle(player, HOS_RADIUS), c.hos));
    }
    if let Some(t) = target {
        if visible(c.chain) && t.enemy {
            out.push((circle(t.pos, CHAIN_AGGRO_RADIUS), c.chain));
        }
        if visible(c.res) && explorable && t.ally && t.dead {
            out.push((circle(t.pos, EARSHOT), c.res));
        }
        let v = [player[0] - t.pos[0], player[1] - t.pos[1]];
        let d = v[0].hypot(v[1]);
        if have_hos && !player_dead && !t.dead && d > 0.0 && d < SPELLCAST {
            let u = [v[0] / d, v[1] / d];
            let at = |r: f32| [u[0].mul_add(r, player[0]), u[1].mul_add(r, player[1])];
            out.push((vec![at(HOS_LINE[0]), at(HOS_LINE[1])], c.hos));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `HoS`: its circle on the player and, with a living target in spell
    /// range, the line 260..460 away from it; chain aggro only with an
    /// alpha and an enemy target; res aggro on a dead ally in an
    /// explorable. Fails when the line points toward the target, or chain aggro
    /// draws at its alpha-0 default.
    #[test]
    fn the_special_circles_follow_gwtoolbox() {
        let c = SpecialColours::default();
        assert!(have_hos(&[0, HEART_OF_SHADOW, 0]) && !have_hos(&[1, 2]));
        let foe = RangeTarget {
            pos: [1000.0, 0.0],
            enemy: true,
            ally: false,
            dead: false,
        };
        let lines = special_lines(([0.0, 0.0], false), true, Some(foe), true, c);
        assert_eq!(
            lines.len(),
            2,
            "the HoS circle and line; chain aggro hidden"
        );
        let (line, colour) = lines.get(1).expect("line");
        assert_eq!(*colour, c.hos);
        assert_eq!(line.first().map(|p| p[0].round()), Some(-260.0));
        assert_eq!(line.last().map(|p| p[0].round()), Some(-460.0));
        let shown = SpecialColours {
            chain: 0xFF99_4444,
            ..c
        };
        let lines = special_lines(([0.0, 0.0], false), false, Some(foe), true, shown);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines.first().map(|l| l.1), Some(0xFF99_4444));
        let dead_ally = RangeTarget {
            enemy: false,
            ally: true,
            dead: true,
            ..foe
        };
        assert_eq!(
            special_lines(([0.0, 0.0], false), false, Some(dead_ally), true, c).len(),
            1
        );
        assert_eq!(
            special_lines(([0.0, 0.0], false), false, Some(dead_ally), false, c),
            Vec::<(Vec<[f32; 2]>, u32)>::new()
        );
        let far = RangeTarget {
            pos: [2000.0, 0.0],
            ..foe
        };
        assert_eq!(
            special_lines(([0.0, 0.0], false), true, Some(far), true, c).len(),
            1,
            "no line"
        );
    }

    /// The list's rows become circles; a hidden one, a zero alpha and a
    /// target circle with no target draw nothing; the rest sit on the player
    /// or the target, closed, at their width. Fails when `on_target` is ignored
    /// (drawn on the player).
    #[test]
    fn user_circles_sit_on_the_player_or_the_target() {
        let row = |cells: [&str; 6]| cells.map(str::to_owned).to_vec();
        let rows = vec![
            row(["1", "Aggro", "1000", "0", "1", "#994444FF"]),
            row(["1", "On target", "700", "1", "2", "#FFFFFFFF"]),
            row(["0", "Hidden", "500", "0", "1", "#FFFFFFFF"]),
            row(["1", "Clear", "500", "0", "1", "#FFFFFF00"]),
            row(["1", "Bad", "x", "0", "1", "#FFFFFFFF"]),
        ];
        let circles = user_circles(&rows);
        assert_eq!(circles.len(), 4, "the bad row skipped");
        assert_eq!(circles[0].argb, 0xFF99_4444);
        let lines = user_lines(&circles, [0.0, 0.0], Some([100.0, 0.0]));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].0.first(), Some(&[1000.0, 0.0]));
        assert_eq!(lines[1].0.first(), Some(&[800.0, 0.0]), "on the target");
        assert!((lines[1].2 - 2.0).abs() < f32::EPSILON);
        assert_eq!(user_lines(&circles, [0.0, 0.0], None).len(), 1, "no target");
    }

    /// The shadow-step mark is the position at a Shadow of Haste /
    /// Shadow Walk, kept while the effect lasts; its circle is Earshot,
    /// only with an alpha. Fails when `keep` is ignored.
    #[test]
    fn the_shadow_step_mark_follows_the_cast_and_the_effect() {
        let mut s = ShadowStep::default();
        s.on_cast(1, [5.0, 5.0]);
        assert_eq!(s.mark(), None, "another skill");
        s.on_cast(SHADOW_WALK, [10.0, 20.0]);
        s.keep(true);
        assert_eq!(s.mark(), Some([10.0, 20.0]));
        let c = SpecialColours::default();
        let (points, colour) = shadow_step_line(s.mark(), c.shadow).expect("drawn");
        assert_eq!(colour, 0xC880_0080);
        assert_eq!(points.first(), Some(&[10.0 + EARSHOT, 20.0]));
        assert!(
            shadow_step_line(s.mark(), 0x0080_0080).is_none(),
            "no alpha"
        );
        s.keep(false);
        assert_eq!(s.mark(), None, "the effect ended");
    }
}
