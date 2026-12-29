use super::*;

/// `BuildRingMesh`'s radii. **Fails if** the centre, the 25-unit steps, the
/// rim's inner edge or the range go missing or repeat, or a range thinner
/// than the rim stops being all rim.
#[test]
fn danger_rings_radii_follow_gwtoolbox() {
    assert_eq!(
        radii(100.0, 40.0),
        (vec![0.0, 25.0, 50.0, 60.0, 100.0], 60.0)
    );
    // The rim's edge on a step: not repeated.
    assert_eq!(radii(90.0, 40.0), (vec![0.0, 25.0, 50.0, 90.0], 50.0));
    // Thinner than the rim: the centre to the range, all rim.
    assert_eq!(radii(30.0, 40.0), (vec![0.0, 30.0], 0.0));
}

/// The disc: two triangles per segment and band, the rim's bands flagged,
/// every vertex at its own draped height but the centre's. **Fails if** a
/// band is lost, the rim / fill flag moves, or the centre is draped per
/// angle.
#[test]
fn danger_rings_disc_bands_and_heights() {
    let mut asked = 0;
    let tris = disc([1000.0, 2000.0], 100.0, 40.0, |p| {
        asked += 1;
        -(p[0] - 1000.0)
    });
    let n = crate::skill_rings::MIN_SEGMENTS;
    // 5 radii: 4 bands.
    assert_eq!(tris.len(), 4 * n * 6);
    // Bands 0..2 (inner 0, 25, 50) fill; band 3 (inner 60) rim.
    let rim: Vec<bool> = tris.chunks(n * 6).map(|b| b[0].1).collect();
    assert_eq!(rim, [false, false, false, true]);
    assert!(tris.chunks(n * 6).all(|b| b.iter().all(|v| v.1 == b[0].1)));
    // One height for the centre, one per point of the 4 other circles.
    assert_eq!(asked, 1 + 4 * n);
    for (p, _) in &tris {
        assert!((p[2] + (p[0] - 1000.0)).abs() < 1e-3, "{p:?}");
        let r = (p[0] - 1000.0).hypot(p[1] - 2000.0);
        assert!(r <= 100.0 + 1e-3);
    }
}

/// `AlphaEnvelope`. **Fails if** the 200 ms fade-in, the 400 ms fade-out
/// or the 0.8 ± 0.2 pulse changes, or pulse 0 stops meaning none.
#[test]
fn danger_rings_envelope_fades_and_pulses() {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert!(near(envelope(0, 5000, 0.0, 0), 0.0));
    assert!(near(envelope(100, 5000, 0.0, 0), 0.5));
    assert!(near(envelope(2000, 5000, 0.0, 0), 1.0));
    assert!(near(envelope(4800, 5000, 0.0, 0), 0.5));
    assert!(near(envelope(6000, 5000, 0.0, 0), 0.0));
    // 1 Hz: a quarter second is the crest, three quarters the trough.
    assert!(near(envelope(2000, 5000, 0.25, 100), 1.0));
    assert!(near(envelope(2000, 5000, 0.75, 100), 0.6));
    assert!(near(envelope(2000, 5000, 0.0, 100), 0.8));
}

/// `band_color`. **Fails if** the rim and fill opacities swap or the colour
/// channels move.
#[test]
fn danger_rings_band_colour_takes_its_opacity() {
    let prefs = DangerRingPrefs {
        rim_percent: RIM_DEFAULT,
        fill_percent: FILL_DEFAULT,
        ..DangerRingPrefs::default()
    };
    let red = 0xC8_FF_00_00;
    assert_eq!(prefs.rgba(red, true), [0xFF, 0, 0, 180]);
    assert_eq!(prefs.rgba(red, false), [0xFF, 0, 0, 30]);
}
