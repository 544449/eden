//! What glows in a frame, what does not, and how deep it says it is.

use super::*;

/// **A map's frame makes the glow of its flames, behind what the frame
/// draws, and its finish lays it over the picture, with no other part of
/// the finish on.** The box hides the middle of a flame behind it. No
/// flame, no glow; a strength of 0 is the picture without a finish.
///
/// Fails with: the camera prepass not asked for (no glow); the glow not handed
/// to the finish (nothing is lit beside the flame).
#[test]
fn a_frame_makes_the_glow_of_its_flames() {
    let Some(device) = crate::gpu_tests::device_or_skip("a frame's glow") else {
        return;
    };
    // The middle, and beside the box but in the flame.
    let texel = |texels: &[[u8; 4]], x: usize| {
        let [r, g, b, _] = texels[12 * 32 + x];
        [r, g, b]
    };
    for (y, middle) in [(-60.0, [204, 102, 51]), (60.0, [0; 3])] {
        let (with, glow) = glowing(&device, Some(y), Some(0.8));
        let glow = glow.expect("a glow");
        assert_eq!(texel(&glow, 16), middle, "flame at {y}");
        assert_eq!(texel(&glow, 11), [204, 102, 51], "flame at {y}");
        assert_eq!(texel(&glow, 2), [0; 3], "flame at {y}");
        let (without, none) = glowing(&device, Some(y), Some(0.0));
        assert!(none.is_none(), "strength 0");
        // Two texels of the glow beside the flame, in the frame's pixels.
        let lit = |x: &usize| texel(&glow, *x) != [0; 3];
        let edge = (0..32).find(lit).expect("a flame");
        let beside = 50 * 128 + (edge - 2) * 4 + 2;
        let [is, was] = [&with, &without].map(|frame| frame.as_chunks::<4>().0[beside]);
        assert!(is[0] > was[0] + 20, "flame at {y}: {was:?}, now {is:?}");
        let (plain, _) = glowing(&device, Some(y), None);
        assert!(without == plain, "strength 0 is no change, flame at {y}");
    }
    let (dark, none) = glowing(&device, None, Some(0.8));
    assert!(none.is_none(), "no flame");
    let (plain, _) = glowing(&device, None, None);
    assert!(dark == plain, "nothing glows, nothing changes");
}

/// How deep the light takes what glows to be, at `texel` of its picture.
fn deep_at(device: &crate::RenderDevice, map: &OffscreenMap, texel: [u32; 2]) -> f32 {
    use vulkano::{
        buffer::{Buffer, BufferCreateInfo, BufferUsage},
        command_buffer::{BufferImageCopy, CopyImageToBufferInfo},
        memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    };
    let glow = map.world.glow.as_ref().expect("a glow");
    let from = std::sync::Arc::clone(glow.lights_from().expect("a light"));
    let read = Buffer::new_sized::<[u16; 4]>(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
    )
    .expect("a readback buffer");
    let mut copy = CopyImageToBufferInfo::image_buffer(std::sync::Arc::clone(&from), read.clone());
    copy.regions = [BufferImageCopy {
        image_subresource: from.subresource_layers(),
        image_offset: [texel[0], texel[1], 0],
        image_extent: [1, 1, 1],
        ..Default::default()
    }]
    .into();
    let target = crate::OffscreenTarget::new(device, [1, 1]).expect("a target");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    builder.copy_image_to_buffer(copy).expect("the copy");
    target.begin(&mut builder, [0.0; 4]).expect("the pass");
    let _ = target.finish(builder).expect("submit");
    // A positive half's value.
    let [r, g, b, deep] = (*read.read().expect("read back")).map(|bits| {
        let (exponent, rest) = (i32::from(bits >> 10), f32::from(bits & 0x3ff));
        (1.0 + rest / 1024.0) * 2_f32.powi(exponent.saturating_sub(15))
    });
    crate::glow::DEEP * deep / (r + g + b)
}

/// **Whatever glows leaves how deep it is**, at one sample and at four,
/// and a load that was told of the light has built all its pipelines.
///
/// Fails with: 1 for each kind's depth; the glow's pipelines not built with the
/// load.
#[test]
fn each_kind_that_glows_says_how_deep_it_is() {
    use crate::Subject::{Agents, Props};
    use crate::antialias::{AntiAlias, MsaaLevel};
    let Some(device) = crate::gpu_tests::device_or_skip("the depth of a glow") else {
        return;
    };
    for mode in [AntiAlias::None, AntiAlias::Msaa(MsaaLevel::X4)] {
        for kind in [
            None,
            Some((Card::Stage, Props, false)),
            Some((Card::Translated, Props, false)),
            Some((Card::Later { biased: false }, Agents, true)),
            Some((Card::TranslatedLater, Agents, true)),
        ] {
            let dark = Some(lit_alone(0.0));
            let mut map = box_scene_in(&device, mode, dark, |scene| match kind {
                None => flame(scene, Some(-60.0)),
                Some((kind, subject, write)) => {
                    let _part = card(scene, (kind, subject), (-60.0, write));
                }
            });
            // All that the frame draws with but for the light.
            let _ = frame(&mut map);
            map.set_day_finish(Some(lit_alone(STRONG)));
            map.scene().set_screen_light(true);
            let _keys = map.prepare_pipelines().expect("the pipelines");
            let before = map.scene().pipeline_stats().in_record;
            let _ = frame(&mut map);
            let built = map.scene().pipeline_stats().in_record - before;
            // A load is told its particles' kinds apart.
            assert!(kind.is_none() || built == 0, "{mode:?} {kind:?}: {built}");
            // The camera stands at -600.
            for x in [11, 16] {
                let deep = deep_at(&device, &map, [x, 12]);
                assert!((deep - 540.0).abs() < 3.0, "{mode:?} {kind:?}: {deep}");
            }
        }
    }
}

/// **Flames that share a texel are taken to be at their mean depth, by
/// brightness**, also where together they are brighter than white.
///
/// Fails with the mean without the brightness.
#[test]
fn flames_that_share_a_texel_have_their_mean_depth() {
    let Some(device) = crate::gpu_tests::device_or_skip("two flames in one") else {
        return;
    };
    // 540, 540 and 300 deep.
    let deep = |greys: [u8; 3]| {
        let mut map = box_scene(&device, Some(lit_alone(STRONG)), |scene| {
            let flames = [-60.0, -60.0, -300.0]
                .into_iter()
                .zip(greys)
                .map(|(y, grey)| ([0.0, y], 200.0, [grey; 3]));
            flames_of(scene, &flames.collect::<Vec<_>>(), false);
        });
        let _ = frame(&mut map);
        deep_at(&device, &map, [16, 12])
    };
    for (greys, want) in [([51, 0, 102], 380.0), ([255; 3], 460.0)] {
        let got = deep(greys);
        assert!((got - want).abs() < 3.0, "{greys:?}: {got} for {want}");
    }
}

/// **Cloth hides the glow of a flame behind it** where it is at least half
/// opaque, not that of one in front of it.
///
/// Fails with: the cloth's depth not handed to the glow, no cut at half the
/// alpha.
#[test]
fn cloth_hides_the_glow_behind_it() {
    let Some(device) = crate::gpu_tests::device_or_skip("a glow behind cloth") else {
        return;
    };
    for (alpha, y, lit) in [(140, 60.0, false), (100, 60.0, true), (140, -120.0, true)] {
        let (_, glow) = glowing_scene(&device, Some(0.8), |scene| {
            flame(scene, Some(y));
            cloth(scene, (crate::Subject::Props, alpha, false), (-60.0, true));
        });
        let glow = glow.expect("a glow");
        // Beside the box, in the flame and the cloth.
        let [r, ..] = glow[12 * 32 + 11];
        assert_eq!(r > 100, lit, "cloth of {alpha}, a flame at {y}: {r}");
    }
}

/// **What a part adds to the picture glows, by its stage passes, its
/// translated ones and those behind either**, and the box hides the
/// middle of a card behind it.
///
/// Fails with: no stage pass, no translated pass, a later pass at an equal
/// depth.
#[test]
fn the_parts_that_add_glow() {
    use crate::Subject::{Agents, Props};
    let Some(device) = crate::gpu_tests::device_or_skip("a part's glow") else {
        return;
    };
    for (kind, subject, write) in [
        (Card::Stage, Props, false),
        (Card::Translated, Props, false),
        (Card::Later { biased: false }, Agents, true),
        (Card::TranslatedLater, Agents, true),
        (Card::Stage, Agents, true),
        (Card::Later { biased: true }, Agents, true),
    ] {
        for y in [-60.0, 60.0] {
            let (_, glow) = glowing_scene(&device, Some(0.8), |scene| {
                let _part = card(scene, (kind, subject), (y, write));
            });
            let glow = glow.unwrap_or_else(|| panic!("{kind:?} of {subject:?} glows"));
            let lit = |x: usize| {
                let [r, g, b, _] = glow[12 * 32 + x];
                r > 100 && r > g && g > b
            };
            let seen = [16, 11, 2].map(lit);
            assert_eq!(seen, [y < 0.0, true, false], "{kind:?} {subject:?} at {y}");
        }
    }
}

/// **What GWToolbox's rule leaves out does not glow**: a prop's pass that
/// writes depth, a prop's later pass with a depth bias, a pass at the
/// depth of a first one that wrote none, and a hidden part.
///
/// Fails with: the bias not asked for, the first pass's depth write not asked
/// for, a hidden part taken.
#[test]
fn a_part_that_covers_or_is_biased_does_not_glow() {
    use crate::Subject::{Agents, Props};
    let Some(device) = crate::gpu_tests::device_or_skip("a part without glow") else {
        return;
    };
    let (plain, biased) = (Card::Later { biased: false }, Card::Later { biased: true });
    for (kind, subject, write, hidden) in [
        (Card::Stage, Props, true, false),
        (Card::Translated, Props, true, false),
        (biased, Props, false, false),
        (plain, Agents, false, false),
        (Card::Stage, Props, false, true),
    ] {
        let (_, glow) = glowing_scene(&device, Some(0.8), |scene| {
            let part = card(scene, (kind, subject), (-60.0, write));
            assert!(scene.set_hidden(part, hidden));
        });
        assert!(glow.is_none(), "{kind:?} of {subject:?}, hidden: {hidden}");
    }
}
