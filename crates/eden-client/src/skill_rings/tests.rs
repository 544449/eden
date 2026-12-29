use super::*;
use crate::skill::RECORD_LEN;

fn skill(id: u32, ty: SkillType, target: u8, aoe: f32, effect: f32) -> SkillRecord {
    SkillRecord {
        id: SkillId(id),
        skill_type: ty,
        target,
        aoe_range: aoe,
        const_effect: effect,
        ..SkillRecord::default()
    }
}

fn ring(radius: f32, kind: RingKind, at_target: bool) -> RingSpec {
    RingSpec {
        radius,
        kind,
        at_target,
    }
}

/// `SpecsForSkill`'s cases. **Fails if** a shout loses earshot, a ritual its
/// spirit range, a targeted spell's AoE stops following the target, an
/// out-of-band radius becomes a ring, or a radius doubles.
#[test]
fn skill_rings_specs_follow_gwtoolbox() {
    // A shout whose AoE is earshot: one ring.
    let shout = skill(1, SkillType::SHOUT, 0, 1010.0, 0.0);
    assert_eq!(specs(&shout), [ring(EARSHOT, RingKind::Earshot, false)]);
    // A ritual: the spirit's range, then its own AoE.
    let ritual = skill(2, SkillType::RITUAL, 0, 0.0, 0.0);
    assert_eq!(
        specs(&ritual),
        [ring(SPIRIT_RANGE, RingKind::Effect, false)]
    );
    // A targeted spell's AoE at the target; its constant effect around you.
    let spell = skill(3, SkillType::SPELL, 5, 156.0, 312.0);
    assert_eq!(
        specs(&spell),
        [
            ring(156.0, RingKind::Aoe, true),
            ring(312.0, RingKind::Effect, false)
        ]
    );
    // Untargeted, or not spell-like: around you.
    let self_spell = skill(4, SkillType::SPELL, 0, 240.0, 0.0);
    assert_eq!(specs(&self_spell), [ring(240.0, RingKind::Aoe, false)]);
    let attack = skill(5, SkillType::ATTACK, 5, 240.0, 0.0);
    assert_eq!(specs(&attack), [ring(240.0, RingKind::Aoe, false)]);
    // Spawn offsets and party-wide values are no rings.
    for r in [10.0, 50.0, 4990.0, 5000.0, f32::NAN] {
        assert_eq!(specs(&skill(6, SkillType::SPELL, 5, r, r)), []);
    }
    // Double Dragon: the constant effect is its AoE, and no effect ring.
    let dragon = skill(1091, SkillType::SPELL, 5, 2000.0, 240.0);
    assert_eq!(specs(&dragon), [ring(240.0, RingKind::Aoe, true)]);
}

/// The band: `RingSegments`' clamp, two triangles per segment, the inner and
/// outer radii and each vertex at its own height. **Fails if** the band is
/// not closed around the centre at the given heights.
#[test]
fn skill_rings_band_is_draped_per_vertex() {
    assert_eq!(segments(10.0, 24.0), MIN_SEGMENTS);
    assert_eq!(segments(5000.0, 24.0), MAX_SEGMENTS);
    assert_eq!(segments(1012.0, 24.0), 255);
    let v = band([100.0, 200.0], 1012.0, 24.0, |[x, _]| -x);
    assert_eq!(v.len(), 255 * 6);
    for p in &v {
        let r = (p[0] - 100.0).hypot(p[1] - 200.0);
        assert!((r - 1000.0).abs() < 0.1 || (r - 1024.0).abs() < 0.1, "{r}");
        assert!((p[2] + p[0]).abs() < 1e-3, "its own height");
    }
    // The last segment closes on the first point.
    assert_eq!(v[v.len() - 1], v[0]);
}

/// `WithOpacity`. **Fails if** the opacity does not scale the alpha.
#[test]
fn skill_rings_opacity_scales_alpha() {
    let prefs = SkillRingPrefs {
        enabled: true,
        at_target: true,
        max_distance: DISTANCE_DEFAULT,
        thickness: THICKNESS_DEFAULT,
        opacity_percent: OPACITY_DEFAULT,
        lift: LIFT_DEFAULT,
        aoe: 0xFFFF_7828,
        earshot: 0xFF50_DC78,
        effect: 0x80BE_64FF,
    };
    assert_eq!(prefs.rgba(RingKind::Aoe), [0xFF, 0x78, 0x28, 178]);
    assert_eq!(prefs.rgba(RingKind::Earshot), [0x50, 0xDC, 0x78, 178]);
    assert_eq!(prefs.rgba(RingKind::Effect), [0xBE, 0x64, 0xFF, 89]);
}

/// `aoe_range` is the row's `+0x6C` float. **Fails if** the column moves.
#[test]
fn skill_rings_aoe_range_decodes_at_0x6c() {
    let mut row = [0u8; RECORD_LEN];
    row[0x6C..0x70].copy_from_slice(&156.0f32.to_le_bytes());
    row[0x70..0x74].copy_from_slice(&2.5f32.to_le_bytes());
    let r = SkillRecord::decode(&row);
    assert!((r.aoe_range - 156.0).abs() < f32::EPSILON);
    assert!((r.const_effect - 2.5).abs() < f32::EPSILON);
}
