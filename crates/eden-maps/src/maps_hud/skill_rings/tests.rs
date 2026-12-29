use super::*;
use eden_client::skill::{SkillId, SkillType};

fn flat_pick() -> MapPick {
    let rect = [0.0, 0.0, 6144.0, 6144.0];
    MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false)
}

fn on() -> SkillRingPrefs {
    SkillRingPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().skill_rings()
    }
}

/// A targeted spell: a 156 AoE at the target, a 312 effect around you.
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

fn view() -> LineView {
    LineView {
        eye: [3000.0, 3000.0, -1500.0],
        target: [3000.0, 3000.0, -100.0],
        px_per_distance: 0.001,
    }
}

/// The ring centres and radii of `v` per colour (the mean of each colour's
/// vertices, and the distance range from it).
fn rings(v: &[ParticleVertex], prefs: SkillRingPrefs) -> Vec<([f32; 2], f32, f32)> {
    [RingKind::Aoe, RingKind::Effect]
        .into_iter()
        .filter_map(|kind| {
            let c = prefs.rgba(kind);
            let pts: Vec<_> = v.iter().filter(|p| p.colour == c).collect();
            if pts.is_empty() {
                return None;
            }
            #[allow(clippy::cast_precision_loss, reason = "a few thousand points")]
            let n = pts.len() as f32;
            let cx = pts.iter().map(|p| p.position[0]).sum::<f32>() / n;
            let cy = pts.iter().map(|p| p.position[1]).sum::<f32>() / n;
            let r = |p: &&ParticleVertex| (p.position[0] - cx).hypot(p.position[1] - cy);
            let lo = pts.iter().map(r).fold(f32::MAX, f32::min);
            let hi = pts.iter().map(r).fold(0.0, f32::max);
            Some(([cx, cy], lo, hi))
        })
        .collect()
}

/// The module is off by default (GWToolbox's optional module); on, a
/// targeted spell's AoE lies around the target and its effect around you,
/// on the ground lifted by `z_lift`; "at target" off puts both around you;
/// no skill, no player or no pick draws nothing. **Fails if** the switch,
/// the anchors, the drape or the lift are not read.
#[test]
fn skill_rings_lie_around_their_anchors() {
    let pick = flat_pick();
    let mut r = SkillRings::default();
    let me = [3000.0, 3000.0, -100.0];
    let target = [3500.0, 3000.0, -100.0];
    let anchors = (Some(me), Some(target));
    let ground = (Some(&pick), None);
    let off = eden_client::options::OptionsPrefs::new().skill_rings();
    assert!(!off.enabled, "GWToolbox's default: off");
    assert_eq!(
        r.frame(off, Some(&spell()), anchors, ground, Some(&view())),
        []
    );

    let v = r
        .frame(on(), Some(&spell()), anchors, ground, Some(&view()))
        .to_vec();
    let found = rings(&v, on());
    assert_eq!(found.len(), 2, "{found:?}");
    let ([ax, ay], lo, hi) = found[0];
    assert!(
        (ax - 3500.0).abs() < 1.0 && (ay - 3000.0).abs() < 1.0,
        "AoE at the target"
    );
    assert!(
        (lo - 144.0).abs() < 1.0 && (hi - 168.0).abs() < 1.0,
        "{lo}..{hi}"
    );
    let ([ex, ey], lo, hi) = found[1];
    assert!(
        (ex - 3000.0).abs() < 1.0 && (ey - 3000.0).abs() < 1.0,
        "effect around you"
    );
    assert!(
        (lo - 300.0).abs() < 1.0 && (hi - 324.0).abs() < 1.0,
        "{lo}..{hi}"
    );
    assert_eq!(on().lift, 5, "GWToolbox's z_lift");
    let lift = 5.0;
    assert!(
        v.iter()
            .all(|p| (p.position[2] - (-100.0 - lift)).abs() < 1e-3),
        "on the ground, lifted"
    );

    let mine = SkillRingPrefs {
        at_target: false,
        ..on()
    };
    let v = r
        .frame(mine, Some(&spell()), anchors, ground, Some(&view()))
        .to_vec();
    assert!(
        rings(&v, mine)
            .iter()
            .all(|&([x, _], _, _)| (x - 3000.0).abs() < 1.0)
    );

    assert_eq!(r.frame(on(), None, anchors, ground, Some(&view())), []);
    assert_eq!(
        r.frame(on(), Some(&spell()), (None, None), ground, Some(&view())),
        []
    );
    assert_eq!(
        r.frame(on(), Some(&spell()), anchors, (None, None), Some(&view())),
        []
    );
}

/// Past the render distance from the camera's target nothing is drawn, and
/// the bands follow a moved anchor. **Fails if** the distance is not read or
/// the cached bands are reused after the player moved.
#[test]
fn skill_rings_fade_out_and_follow_the_player() {
    let pick = flat_pick();
    let mut r = SkillRings::default();
    let ground = (Some(&pick), None);
    let near = SkillRingPrefs {
        max_distance: 50,
        ..on()
    };
    let me = [3000.0, 3000.0, -100.0];
    assert_eq!(
        r.frame(
            near,
            Some(&spell()),
            (Some(me), None),
            ground,
            Some(&view())
        ),
        [],
        "every ring is past 50 from the look-at target"
    );
    let moved = [4000.0, 3000.0, -100.0];
    let v = r
        .frame(
            on(),
            Some(&spell()),
            (Some(moved), None),
            ground,
            Some(&view()),
        )
        .to_vec();
    let found = rings(&v, on());
    assert_ne!(found, []);
    assert!(
        found.iter().all(|&([x, _], _, _)| (x - 4000.0).abs() < 1.0),
        "{found:?}"
    );
}
