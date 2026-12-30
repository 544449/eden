//! `EDEN_SHOT_OVERLAYS` (headless map shots only) feeds GWToolbox's in-world
//! overlays at their default settings (the module switched on) around the shot's
//! look-at point before the shot's frame: the skill range rings of a targeted
//! spell (`maps_hud`'s `skill_rings`) around the focus, an enemy Maelstrom's
//! danger disc (`danger_rings`) to the west, a gold and a purple drop's loot
//! beacons (`loot_beacons`) to the north and south and a white drop's, picked by
//! its trader price (the high gold-value tier), to the south-east; the markers
//! file's terrain shapes (`ground_shapes`): a green line to the east, a filled
//! blue marker to the north-east, a yellow outline polygon to the south-east and
//! a filled marker without alpha to the south-west, in the custom marker colour
//! (the prefs'); with `EDEN_SHOT_PLAYBOOK` set, that playbook's drawings alone
//! instead. Any value but `0` turns it on. Each fed piece is reported (`overlay
//! shot: ...`), so a shot with nothing on the ground says why.
//!
//! `EDEN_SHOT_QUEST_LINE=x,y,z;x,y;...` draws the quest line on the ground from a
//! player standing at the first point, as the window does ([`shot_quest_line`]).

use eden_client::danger_rings::DangerEffect;
use eden_client::drop_filter::Rarity;
use eden_client::loot_beacons::LootDrop;
use eden_client::pick::{MapPick, POINT_RADIUS};
use eden_client::quest_path::drape::LineView;
use eden_client::skill::{SkillId, SkillRecord, SkillType};
use eden_pathing::MapPoint;
use eden_render::scene::particles::ParticleVertex;

use crate::maps_hud::overlay_shot::shot_playbook;
use crate::maps_hud::{danger_rings, ground_shapes, loot_beacons, skill_rings};

/// The switch (module docs).
pub(crate) const SHOT_OVERLAYS_ENV: &str = "EDEN_SHOT_OVERLAYS";

/// The quest line's switch (module docs).
const SHOT_QUEST_LINE_ENV: &str = "EDEN_SHOT_QUEST_LINE";

/// The player and the line's points of [`SHOT_QUEST_LINE_ENV`]'s `text`.
fn parse_quest_line(text: &str) -> Option<([f32; 3], Vec<[f32; 2]>)> {
    let mut points = text.split(';').map(|point| {
        point
            .split(',')
            .map(|n| n.trim().parse::<f32>().ok())
            .collect::<Option<Vec<f32>>>()
    });
    let &[x, y, z] = points.next()??.as_slice() else {
        return None;
    };
    let mut line = vec![[x, y]];
    for point in points {
        let &[x, y] = point?.as_slice() else {
            return None;
        };
        line.push([x, y]);
    }
    (line.len() > 1).then_some(([x, y, z], line))
}

/// Feeds the quest line of [`SHOT_QUEST_LINE_ENV`] (module docs) at its default
/// look, hidden behind what stands before it, on `map`'s walkable surfaces.
pub(crate) fn shot_quest_line(
    content: &crate::map_load::content::MapContent,
    map: impl FnOnce() -> Option<eden_pathing::PathMap>,
    view: &LineView,
) {
    use eden_client::maps::overlay::{OverlayPrim, Polyline, Space};
    let Some(text) = eden_render::switches::var(SHOT_QUEST_LINE_ENV) else {
        return;
    };
    let (Some((me, points)), Some(pick)) = (
        parse_quest_line(&text),
        crate::agent_view::api::map_pick(Some(content)),
    ) else {
        crate::report(&format_args!(
            "{SHOT_QUEST_LINE_ENV}: not x,y,z;x,y;... or the shot has no agent view"
        ));
        return;
    };
    let map = map();
    let prefs = eden_client::options::QuestPathPrefs {
        enabled: true,
        terrain: true,
        ..eden_client::options::OptionsPrefs::new().quest_path()
    };
    let line = [OverlayPrim::Polyline(Polyline {
        planes: vec![0; points.len()],
        points,
        space: Space::Game,
        width: prefs.width(),
        rgba: prefs.line_colour,
    })];
    let mut ribbon = crate::maps_hud::ribbon::QuestRibbon::default();
    let ground = (Some(pick), map.as_ref());
    let vertices = ribbon.frame(prefs, &line, ground, Some(me), Some(view));
    crate::report(&format_args!(
        "{SHOT_QUEST_LINE_ENV}: {} vertices, navmesh {}",
        vertices.len(),
        map.is_some()
    ));
    crate::agent_view::selection::set_quest_ribbon(Some(content), vertices, true);
}

/// The colour a marker without alpha takes in the shot: the prefs' custom
/// marker colour.
fn marker_fallback(prefs: &eden_client::options::OptionsPrefs) -> u32 {
    prefs.get(eden_client::options::PrefId::Eden(
        eden_client::options::EdenPref::MinimapMarkerColour,
    ))
}

/// The white drop that only its trader price picks, and that price (gold,
/// past the high tier's 15000).
const VALUED_DROP: u32 = 3;
const VALUED_PRICE: u32 = 20_000;

/// A targeted spell: a 156 AoE (adjacent ×2), a 312 effect (nearby).
fn spell() -> SkillRecord {
    SkillRecord {
        id: SkillId(7),
        skill_type: SkillType::SPELL,
        target: 5,
        aoe_range: 156.0,
        const_effect: 312.0,
        ..SkillRecord::default()
    }
}

/// The ground height at `x, y` on plane 0, or the focus's.
fn ground(pick: &MapPick, [x, y]: [f32; 2], fallback: f32) -> f32 {
    pick.altitude_known(MapPoint::new(x, y, 0), POINT_RADIUS)
        .unwrap_or(fallback)
}

/// Feeds the overlays (module docs) for the shot's camera `view` at `focus`.
pub(crate) fn shot_feed(
    content: &crate::map_load::content::MapContent,
    view: &LineView,
    focus: [f32; 3],
) {
    if eden_render::switches::var(SHOT_OVERLAYS_ENV).is_none_or(|v| v.trim() == "0") {
        return;
    }
    let Some(pick) = crate::agent_view::api::map_pick(Some(content)) else {
        crate::report(&format_args!(
            "{SHOT_OVERLAYS_ENV}: no pick (the shot has no agent view)"
        ));
        return;
    };
    let fed = overlays(pick, view, focus);
    crate::report(&format_args!(
        "{SHOT_OVERLAYS_ENV}: focus {focus:?} (ground {:?}), skill rings {} vertices, danger disc {}, terrain shapes {}, loot beams {}, loot rings {}",
        fed.ground,
        fed.skill_rings,
        fed.rings
            .len()
            .saturating_sub(fed.skill_rings)
            .saturating_sub(fed.ground_shapes),
        fed.ground_shapes,
        fed.beams.len(),
        fed.loot_rings.len()
    ));
    crate::agent_view::selection::set_ground_rings(Some(content), &fed.rings);
    crate::agent_view::api::set_loot_beacons(Some(content), &fed.beams, &fed.loot_rings);
}

/// What [`overlays`] built.
struct Fed {
    /// The focus's ground height.
    ground: f32,
    /// The skill rings' then the danger disc's triangles.
    rings: Vec<ParticleVertex>,
    /// How many of `rings` are the skill rings'.
    skill_rings: usize,
    /// …and the terrain shapes' (last).
    ground_shapes: usize,
    /// The loot beams and rings.
    beams: Vec<ParticleVertex>,
    loot_rings: Vec<ParticleVertex>,
}

/// The overlays at their default settings (each module on) around `focus`
/// on `pick`, for `view` (module docs).
#[allow(clippy::too_many_lines, reason = "one fixture per overlay, in order")]
fn overlays(pick: &MapPick, view: &LineView, focus: [f32; 3]) -> Fed {
    let prefs = eden_client::options::OptionsPrefs::new();
    let [fx, fy, fz] = focus;
    let at = |dx: f32, dy: f32| {
        let p = [fx + dx, fy + dy];
        [p[0], p[1], ground(pick, p, fz)]
    };
    let me = at(0.0, 0.0);
    // A playbook file given: its drawings alone on the ground.
    let book = shot_playbook([fx, fy]);
    if !book.is_empty() {
        let mut shapes = ground_shapes::GroundShapes::default();
        let rings = shapes
            .frame(
                prefs.quest_path(),
                eden_client::qol::playbook::ground(&book),
                (Some(pick), None),
                None,
                Some(view),
            )
            .to_vec();
        return Fed {
            ground: me[2],
            ground_shapes: rings.len(),
            rings,
            skill_rings: 0,
            beams: Vec::new(),
            loot_rings: Vec::new(),
        };
    }
    let mut skills = skill_rings::SkillRings::default();
    let mut rings = skills
        .frame(
            eden_client::skill_rings::SkillRingPrefs {
                enabled: true,
                ..prefs.skill_rings()
            },
            Some(&spell()),
            (Some(me), Some(at(400.0, 0.0))),
            (Some(pick), None),
            Some(view),
        )
        .to_vec();
    let skill_count = rings.len();
    let disc = DangerEffect {
        uid: 1,
        pos: [fx - 600.0, fy],
        plane: 0,
        range: 322.0,
        argb: 0xFF_FF_00_00,
        elapsed_ms: 2000,
        duration_ms: 10_000,
    };
    let mut danger = danger_rings::DangerRings::default();
    let danger_at = rings.len();
    rings.extend_from_slice(danger.frame(
        eden_client::danger_rings::DangerRingPrefs {
            enabled: true,
            ..prefs.danger_rings()
        },
        (&[disc], 2000),
        (Some(pick), None),
        Some(view),
    ));
    let drop = |agent: u32, (dx, dy): (f32, f32), rarity: Rarity| {
        let [x, y, z] = at(dx, dy);
        (
            LootDrop {
                agent,
                pos: [x, y],
                plane: 0,
                z,
                rarity,
                mine: true,
                quote: None,
            },
            None,
        )
    };
    let drops = [
        drop(1, (0.0, 350.0), Rarity::Gold),
        drop(2, (0.0, -350.0), Rarity::Purple),
        drop(VALUED_DROP, (250.0, -250.0), Rarity::White),
    ];
    let danger_count = rings.len().saturating_sub(danger_at);
    // Three terrain shapes.
    let shape = |points: Vec<[f32; 2]>, argb: u32, filled: bool| {
        eden_client::maps::ground_shapes::GroundShape {
            points,
            argb,
            filled,
            width: None,
        }
    };
    let ring = |c: [f32; 2], r: f32| -> Vec<[f32; 2]> {
        (0..=48_u16)
            .map(|k| {
                let a = std::f32::consts::TAU * f32::from(k) / 48.0;
                [r.mul_add(a.cos(), c[0]), r.mul_add(a.sin(), c[1])]
            })
            .collect()
    };
    let mut terrain = ground_shapes::GroundShapes::default();
    let shapes = vec![
        shape(
            vec![[fx + 300.0, fy - 200.0], [fx + 900.0, fy + 200.0]],
            0xFF00_FF00,
            false,
        ),
        shape(ring([fx + 500.0, fy + 500.0], 150.0), 0xC000_80FF, true),
        shape(
            vec![
                [fx + 400.0, fy - 400.0],
                [fx + 800.0, fy - 400.0],
                [fx + 600.0, fy - 700.0],
                [fx + 400.0, fy - 400.0],
            ],
            0xFFFF_FF00,
            false,
        ),
        // A marker without alpha takes the custom marker colour.
        shape(
            ring([fx - 500.0, fy - 300.0], 150.0),
            eden_client::maps::shapes::marker_colour(0x00FF_FFFF, marker_fallback(&prefs)),
            true,
        ),
    ];
    rings.extend_from_slice(terrain.frame(
        prefs.quest_path(),
        shapes,
        (Some(pick), None),
        None,
        Some(view),
    ));
    let ground_count = rings
        .len()
        .saturating_sub(danger_at)
        .saturating_sub(danger_count);
    let mut loot = loot_beacons::LootBeacons::default();
    // The white drop's trader price, past the high gold-value tier.
    loot.prices.insert(VALUED_DROP, VALUED_PRICE);
    let (beams, loot_rings) = loot.frame(
        eden_client::loot_beacons::LootBeaconPrefs {
            enabled: true,
            ..prefs.loot_beacons()
        },
        (&drops, 0),
        (Some(pick), None),
        Some((view.eye, view.target)),
    );
    Fed {
        ground: me[2],
        rings,
        skill_rings: skill_count,
        ground_shapes: ground_count,
        beams: beams.to_vec(),
        loot_rings: loot_rings.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shot feeds every overlay: on flat ground under a camera looking
    /// down at the focus, the skill rings, the danger disc and the three
    /// beacons (beams, rings) are all built, on the ground. **Fails if**
    /// a module's switch, its fixture or the ground height is lost.
    #[test]
    fn the_overlay_shot_feeds_every_overlay() {
        let rect = [0.0, 0.0, 6144.0, 6144.0];
        let pick = MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false);
        let view = LineView {
            eye: [3000.0, 3000.0, -1500.0],
            target: [3000.0, 3000.0, -100.0],
            px_per_distance: 0.001,
        };
        let fed = overlays(&pick, &view, [3000.0, 3000.0, -100.0]);
        assert_eq!(fed.ground, -100.0);
        assert!(fed.skill_rings > 0, "skill rings");
        assert!(
            fed.rings.len() > fed.skill_rings + fed.ground_shapes,
            "the danger disc"
        );
        assert!(fed.ground_shapes > 0, "the terrain shapes");
        // Gold and purple by rarity, the white one by its trader price.
        assert_eq!(fed.beams.len(), 3 * 24, "three beams");
        assert!(!fed.loot_rings.is_empty(), "the beacons' rings");
        assert!(
            fed.rings
                .iter()
                .all(|v| (v.position[2] + 100.0).abs() < 10.0),
            "on the ground (lifted)"
        );
    }
}
