#![allow(clippy::float_cmp, reason = "exact fixture heights")]

use super::*;

fn line(zs: &[f32]) -> Vec<(f32, [f32; 3])> {
    #[allow(clippy::cast_precision_loss, reason = "a few samples")]
    let n = zs.len().saturating_sub(1) as f32;
    zs.iter()
        .enumerate()
        .map(|(i, &z)| {
            #[allow(clippy::cast_precision_loss, reason = "a few samples")]
            let t = i as f32 / n;
            (t, [t * 100.0, 0.0, z])
        })
        .collect()
}

#[test]
fn a_flat_or_even_slope_keeps_its_ends() {
    let flat = simplify(&line(&[3.0; 21]));
    assert_eq!(flat, vec![[0.0, 0.0, 3.0], [100.0, 0.0, 3.0]]);
    let slope: Vec<f32> = (0..=20u8).map(|i| f32::from(i) * 2.0).collect();
    assert_eq!(simplify(&line(&slope)).len(), 2);
}

#[test]
fn a_step_keeps_the_samples_around_it() {
    let mut zs = vec![0.0; 11];
    zs.extend([-40.0; 10]);
    let kept = simplify(&line(&zs));
    assert!(kept.len() >= 4, "{kept:?}");
    assert!(kept.iter().any(|p| p[2] == 0.0 && p[0] == 50.0), "{kept:?}");
    assert!(
        kept.iter().any(|p| p[2] == -40.0 && p[0] == 55.0),
        "{kept:?}"
    );
    assert_eq!(kept.last(), Some(&[100.0, 0.0, -40.0]));
}

#[test]
fn a_bend_under_the_tolerance_is_dropped() {
    assert_eq!(simplify(&line(&[0.0, FLAT * 0.5, 0.0])).len(), 2);
    assert_eq!(simplify(&line(&[0.0, FLAT * 2.0, 0.0])).len(), 3);
}

#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn too_few_samples_stay_as_they_are() {
    assert!(simplify(&[]).is_empty());
    assert_eq!(simplify(&line(&[1.0, 2.0])).len(), 2);
}

#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn off_draws_nothing() {
    let mut o = NavmeshOverlay::default();
    let quest = eden_client::options::OptionsPrefs::new().quest_path();
    let v = o.frame(
        (NavmeshOverlayPrefs::default(), quest),
        (None, None, Some(1)),
        Some([0.0; 3]),
        None,
    );
    assert!(v.is_empty());
    assert!(!o.building());
}

/// A long flat edge keeps a sample every `MAX_RUN` or so, which bounds the
/// work per sample: 10,000 flat samples are not one run re-scanned from its
/// start for every new sample. **Fails if** a run grows without bound (two
/// points kept after ~5·10^7 tests).
#[test]
fn a_long_flat_edge_keeps_a_sample_every_bounded_run() {
    let n = 10_000;
    let kept = simplify(&line(&vec![3.0; n]));
    assert!(kept.len() > 2, "{}", kept.len());
    assert!(kept.len() <= n.div_euclid(MAX_RUN) + 3, "{}", kept.len());
    assert!(kept.iter().all(|p| (p[2] - 3.0).abs() < f32::EPSILON));
}
