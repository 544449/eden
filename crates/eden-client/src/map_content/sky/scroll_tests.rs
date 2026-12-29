use super::SkyScroll;

/// **THE CLOUDS TURN AND THE SHEET DRIFTS** (the sky's per-frame update
/// `acc += rate · dt · 0.03125`, phase `frac(acc / 2π)`; the cloud's update
/// `(u, v) += wind.xy · dt · rate · 0.01`). Two one-second frames at
/// shell rate 0.125 and sheet rate 4 along wind (0.6, 0.8, 0); a negative
/// rate wraps below 1. Fails when `advance` does not add.
#[test]
fn the_cloud_layers_scroll_at_the_clients_rates() {
    let mut scroll = SkyScroll::default();
    for _ in 0..2 {
        scroll.advance(1.0, ([0.125, 0.25], 4.0), [0.6, 0.8, 0.0]);
    }
    let want = 2.0 * 0.125 * 0.031_25 / std::f32::consts::TAU;
    assert!((scroll.shell_phase() - want).abs() < 1e-7, "{scroll:?}");
    // Layer 2 on its own accumulator at its own rate.
    assert!(
        (scroll.shell_phase_2() - 2.0 * want).abs() < 1e-7,
        "{scroll:?}"
    );
    let [u, v] = scroll.sheet();
    assert!(
        (u - 0.048).abs() < 1e-6 && (v - 0.064).abs() < 1e-6,
        "{scroll:?}"
    );
    let mut back = SkyScroll::default();
    back.advance(1.0, ([-0.125, 0.0], 0.0), [0.0; 3]);
    let phase = back.shell_phase();
    assert!(phase > 0.99 && phase < 1.0, "{phase}");
}
