//! The particle batches the agent view draws from `maps_hud`'s world-space
//! triangles: the quest ribbon, the rings and the loot beacons.

use std::collections::BTreeMap;

use eden_client::loot_beacons::RING_TEXTURE_FILE_ID;
use eden_render::scene::particles::{ParticleBatch, ParticleVertex};

use super::modulate_batch;

/// The agent view's in-world overlay batches and whether
/// each is depth tested. The quest line follows `EdenPref::QuestLineOcclude` (GWToolbox's
/// shared `occlude_behind_terrain`, `GameWorldRenderer.cpp` 514); the skill rings' and AoE
/// discs' triangles always are (`SkillRangeRingsModule.cpp` 238, `DangerRingsModule.cpp` 176:
/// `SetupPipeline(device, true, ...)`, "Static depth keeps walls/props occluding overlays"),
/// as the loot beacons' are ([`beam_batch`]). All draw with the scene's
/// own camera, so they share its near / far planes (GWToolbox's shared `kZNear` / `kZFar`).
pub(crate) fn overlay_batches<'a>(
    line: (&'a [ParticleVertex], bool),
    rings: &'a [ParticleVertex],
) -> [(&'a [ParticleVertex], bool); 2] {
    [line, (rings, true)]
}

/// The ribbon's triangles as a particle batch: the streaks' untextured material (the white
/// texture modulated by the vertex colour), `SRCALPHA / INVSRCALPHA`, depth tested only with
/// `occludes`, no depth write, in the transparent band. `None` for no
/// triangles.
pub(crate) fn batch(
    stages: &eden_mapdraw::stage_map::StageMapper,
    triangles: &[ParticleVertex],
    occludes: bool,
) -> Option<ParticleBatch> {
    if triangles.is_empty() {
        return None;
    }
    modulate_batch(
        stages,
        (None, &BTreeMap::new()),
        occludes,
        None,
        triangles.iter().copied(),
    )
}

/// The beams as a particle batch: the streaks' untextured material (white
/// modulated by the vertex colour), alpha blended, depth tested, no depth
/// write. `None` for none.
pub(crate) fn beam_batch(
    stages: &eden_mapdraw::stage_map::StageMapper,
    triangles: &[ParticleVertex],
) -> Option<ParticleBatch> {
    if triangles.is_empty() {
        return None;
    }
    modulate_batch(
        stages,
        (None, &BTreeMap::new()),
        true,
        None,
        triangles.iter().copied(),
    )
}

/// The rings as a particle batch: the ring sprite modulated by the vertex
/// colour (`loot_beacon_ring_ps`: `tex2D(sprite, uv) * color`), alpha
/// blended, depth tested. `None` for none.
pub(crate) fn ring_batch(
    stages: &eden_mapdraw::stage_map::StageMapper,
    triangles: &[ParticleVertex],
    sprite: eden_render::AtlasId,
) -> Option<ParticleBatch> {
    if triangles.is_empty() {
        return None;
    }
    let uploaded = BTreeMap::from([(RING_TEXTURE_FILE_ID, sprite)]);
    modulate_batch(
        stages,
        (Some(RING_TEXTURE_FILE_ID), &uploaded),
        true,
        None,
        triangles.iter().copied(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quest line is depth tested only with "Occlude behind terrain";
    /// the skill rings and AoE discs always are, in their own batch, whatever that setting
    /// (GWToolbox `SetupPipeline(device, true, ...)`). **Fails if** the rings follow the line's
    /// setting or share its batch.
    #[test]
    fn rings_are_depth_tested_whatever_the_line_occlusion() {
        let v = |x: f32| ParticleVertex {
            position: [x, 0.0, -100.0],
            colour: [0xFF; 4],
            uv: [0.0, 0.0],
        };
        let line = [v(1.0), v(2.0), v(3.0)];
        let rings = [v(10.0), v(11.0), v(12.0)];
        for occlude in [false, true] {
            let [(l, l_tested), (r, r_tested)] = overlay_batches((&line, occlude), &rings);
            assert_eq!((l, l_tested), (&line[..], occlude), "the line: its setting");
            assert_eq!((r, r_tested), (&rings[..], true), "the rings: always");
        }
    }
}
