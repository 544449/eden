use vulkano::format::Format;
use vulkano::image::{ImageUsage, SampleCount};

use super::Oit;
use crate::gpu_tests::device_or_skip;

/// The pair has one sample at every sample count of the scene, and an MSAA
/// scene's depth reaches it by a resolve: the composite samples the pair
/// itself. Fails at 4 samples when the passes are at the scene's count.
#[test]
fn the_pair_has_one_sample_under_msaa() {
    let Some(device) = device_or_skip("the OIT pair under MSAA") else {
        return;
    };
    for samples in [SampleCount::Sample1, SampleCount::Sample4] {
        if !super::supported(&device, samples) {
            println!("SKIPPED -- NOT A PASS: no OIT pair at {samples:?}");
            continue;
        }
        let mut oit = Oit::new(
            &device,
            [Format::B8G8R8A8_UNORM, Format::D32_SFLOAT],
            samples,
        )
        .expect("the passes and the composite build");
        let one = SampleCount::Sample1;
        assert_eq!(crate::antialias::subpass_samples(oit.pair_subpass()), one);
        assert_eq!(oit.multisampled(), samples != one, "{samples:?}");
        oit.ensure_targets([64, 32]).expect("the targets allocate");
        let targets = oit.targets.as_ref().expect("allocated");
        for view in [&targets.accum, &targets.reveal, &targets.depth_copy] {
            assert_eq!(view.image().samples(), one, "{samples:?}");
        }
        assert_eq!(
            targets
                .depth_copy
                .image()
                .usage()
                .intersects(ImageUsage::SAMPLED),
            samples == one,
            "{samples:?}: the depth copy is for a sampler at one sample only"
        );
    }
}
