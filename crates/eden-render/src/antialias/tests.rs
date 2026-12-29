#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]
use super::{AntiAlias, MsaaLevel, clamp_samples, copy_resolve};
use vulkano::image::{SampleCount, SampleCounts};

/// The client's six rows, 3x at 4x. Fails when row 3 maps to `X2` or the 3x arm
/// is gone.
#[test]
fn the_client_rows_map_to_the_modes_eden_draws() {
    let modes: Vec<AntiAlias> = (0..=6).map(AntiAlias::from_client_row).collect();
    assert_eq!(
        modes,
        [
            AntiAlias::None,
            AntiAlias::Fxaa,
            AntiAlias::Msaa(MsaaLevel::X2),
            AntiAlias::Msaa(MsaaLevel::X4),
            AntiAlias::Msaa(MsaaLevel::X4),
            AntiAlias::Msaa(MsaaLevel::X8),
            AntiAlias::None,
        ]
    );
    assert_eq!(AntiAlias::Fxaa.sample_count(), SampleCount::Sample1);
    assert_eq!(
        AntiAlias::from_client_row(5).sample_count(),
        SampleCount::Sample8
    );
}

/// Adreno (Qualcomm) resolves MSAA colour by a copy, another vendor in the
/// resolve pass; the switch's `0` / any other value forces either way.
/// Fails when the vendor default is dropped, or `0` is read as on.
#[test]
fn adreno_resolves_msaa_colour_by_a_copy_unless_switched() {
    assert!(copy_resolve(0x5143, None));
    assert!(!copy_resolve(0x1002, None));
    assert!(!copy_resolve(0x5143, Some(" 0")));
    assert!(copy_resolve(0x10de, Some("1")));
}

/// A device without 8x draws 4x; one with only 1 draws 1.
#[test]
fn a_count_the_device_lacks_falls_to_the_next_lower() {
    let to_four = SampleCounts::SAMPLE_1 | SampleCounts::SAMPLE_2 | SampleCounts::SAMPLE_4;
    assert_eq!(
        clamp_samples(SampleCount::Sample8, to_four),
        SampleCount::Sample4
    );
    assert_eq!(
        clamp_samples(SampleCount::Sample2, to_four),
        SampleCount::Sample2
    );
    assert_eq!(
        clamp_samples(SampleCount::Sample4, SampleCounts::SAMPLE_1),
        SampleCount::Sample1
    );
}
