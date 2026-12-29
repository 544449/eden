use super::*;

fn flat_pick() -> MapPick {
    let rect = [0.0, 0.0, 6144.0, 6144.0];
    MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false)
}

fn on() -> DangerRingPrefs {
    DangerRingPrefs {
        enabled: true,
        pulse_centihz: 0,
        ..eden_client::options::OptionsPrefs::new().danger_rings()
    }
}

fn view() -> LineView {
    LineView {
        eye: [3000.0, 3000.0, -1500.0],
        target: [3000.0, 3000.0, -100.0],
        px_per_distance: 0.001,
    }
}

/// An enemy Maelstrom (a 322-unit fixture disc) at 3000,3000, two seconds into
/// its ten.
fn maelstrom(uid: u64, x: f32) -> DangerEffect {
    DangerEffect {
        uid,
        pos: [x, 3000.0],
        plane: 0,
        range: 322.0,
        argb: 0xFF_FF_00_00,
        elapsed_ms: 2000,
        duration_ms: 10_000,
    }
}

/// The module is off by default (GWToolbox's optional module); on, an
/// effect is a disc of its range around its centre, on the ground lifted by
/// `z_lift`, a faint fill inside a 40-unit rim at 90%; no pick or no effect
/// draws nothing. **Fails if** the switch, the centre, the range, the rim /
/// fill split, the drape or the lift are not read.
#[test]
fn danger_rings_lie_on_the_ground() {
    let pick = flat_pick();
    let mut d = DangerRings::default();
    let effects = [maelstrom(1, 3000.0)];
    let ground = (Some(&pick), None);
    let off = eden_client::options::OptionsPrefs::new().danger_rings();
    assert!(!off.enabled, "GWToolbox's default: off");
    assert_eq!(off.thickness, 40);
    assert_eq!(off.rim_percent, 90);
    assert_eq!(off.fill_percent, 15);
    assert_eq!(off.max_distance, 5000);
    assert_eq!(off.pulse_centihz, 120);
    assert_eq!(d.frame(off, (&effects, 0), ground, Some(&view())), []);

    let v = d.frame(on(), (&effects, 0), ground, Some(&view())).to_vec();
    assert_ne!(v, []);
    let r = |p: &ParticleVertex| (p.position[0] - 3000.0).hypot(p.position[1] - 3000.0);
    let rim = on().rgba(0xFF_FF_00_00, true);
    let fill = on().rgba(0xFF_FF_00_00, false);
    // Faded by the distance from the look-at target (5000 at fog 1.0): at
    // most a few percent here, so the rim stays well above the fill.
    for p in &v {
        let radius = r(p);
        assert!(radius <= 322.0 + 1e-2, "{radius}");
        assert!((p.position[2] - (-100.0 - 5.0)).abs() < 1e-3, "lifted");
        if p.colour[3] > 100 {
            assert!(radius >= 322.0 - 40.0 - 1e-2, "rim at {radius}");
            assert!(p.colour[3] <= rim[3]);
        } else {
            assert!(p.colour[3] <= fill[3]);
        }
    }
    assert!(v.iter().any(|p| r(p) < 1.0), "filled to the centre");
    assert!(v.iter().any(|p| p.colour[3] > 150), "an opaque rim");

    assert_eq!(d.frame(on(), (&[], 0), ground, Some(&view())), []);
    assert_eq!(
        d.frame(on(), (&effects, 0), (None, None), Some(&view())),
        []
    );
}

/// One disc is draped per frame (`kMaxBuildsPerFrame`): a second effect
/// waits a frame; a changed thickness re-drapes; an effect gone drops its
/// disc; at its start the envelope hides it and past the render distance
/// nothing is drawn. **Fails if** the budget, the dirty test, the envelope or
/// the distance are not read.
#[test]
fn danger_rings_drape_one_per_frame_and_fade() {
    let pick = flat_pick();
    let mut d = DangerRings::default();
    let ground = (Some(&pick), None);
    let two = [maelstrom(1, 3000.0), maelstrom(2, 3800.0)];
    let near_second = |v: &[ParticleVertex]| v.iter().any(|p| p.position[0] > 3400.0);
    let v = d.frame(on(), (&two, 0), ground, Some(&view())).to_vec();
    assert!(!v.is_empty() && !near_second(&v), "the second waits");
    let v = d.frame(on(), (&two, 0), ground, Some(&view())).to_vec();
    assert!(near_second(&v), "drawn the frame after");

    let thick = DangerRingPrefs {
        thickness: 100,
        ..on()
    };
    let v = d.frame(thick, (&two, 0), ground, Some(&view())).to_vec();
    assert!(!near_second(&v), "re-draped one at a time");
    assert_eq!(d.meshes.len(), 2);
    d.frame(thick, (&two[..1], 0), ground, Some(&view()));
    assert_eq!(d.meshes.len(), 1, "a gone effect's disc dropped");

    let start = [DangerEffect {
        elapsed_ms: 0,
        ..maelstrom(1, 3000.0)
    }];
    assert_eq!(d.frame(on(), (&start, 0), ground, Some(&view())), []);
    let near = DangerRingPrefs {
        max_distance: 10,
        ..on()
    };
    let far = [maelstrom(9, 4000.0)];
    assert_eq!(d.frame(near, (&far, 0), ground, Some(&view())), []);
}
