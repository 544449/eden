//! The mesh draws one part can ask for: its pass 0, its later passes, and their states.

use super::fade::{FADE_BAND, FADE_BLEND, writes_whole};
use crate::mesh::{DepthRule, DrawBand, MeshDraw};

/// When a record asks for one of a part's stage pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::scene) enum Asked {
    /// While the stage program draws the part.
    Stage,
    /// Behind the part's translated passes.
    Behind,
    /// While the part fades.
    Fading,
}

/// Every state the stage program can be asked to draw `part` in.
pub(in crate::scene) fn stage_states(
    part: &crate::scene::SubjectPart,
) -> impl Iterator<Item = (Asked, crate::mesh::prepare::PartState<'_>)> {
    // A part that writes whole draws with [`FADE_BLEND`] while it fades (the
    // record's `swapped`), so that key is asked too.
    let faded = writes_whole(part.appearance.blend).then_some((
        (&part.mesh, Some(FADE_BLEND), part.depth, part.cull),
        FADE_BAND,
    ));
    // A rim writes its depth ahead of a see-through figure
    // (`order_around_wholes`).
    let rim = part.depth.write
        && part.soft != crate::scene::types::SoftAlpha::Whole
        && part.appearance.blend.is_some_and(crate::Blend::is_over);
    let rim = rim.then_some((
        (
            &part.mesh,
            Some(crate::Blend::DEPTH_ONLY),
            part.depth,
            part.cull,
        ),
        part.band,
    ));
    // The later passes' comparison as an unfaded record draws it.
    let pass0 = Pass0Depth {
        depth: part.depth,
        alpha_test: part.appearance.alpha_test,
        blend: part.appearance.blend,
    };
    let draw = |pass: &crate::scene::types::LaterPass, func, band| {
        let depth = DepthRule { func, ..part.depth };
        ((&part.mesh, pass.blend, depth, part.cull), band)
    };
    let later = part.later.iter().map(move |pass| {
        let func = later_depth_func(pass.depth_func, pass0);
        (Asked::Stage, draw(pass, func, part.band))
    });
    let behind = part.translated_later.iter().map(move |pass| {
        let state = draw(pass, pass.depth_func, band_after(part.band));
        (Asked::Behind, state)
    });
    let first = (&part.mesh, part.appearance.blend, part.depth, part.cull);
    std::iter::once((Asked::Stage, (first, part.band)))
        .chain(faded.map(|state| (Asked::Fading, state)))
        .chain(rim.map(|state| (Asked::Stage, state)))
        .chain(later)
        .chain(behind)
}

/// `part`'s state in the OIT pair pass, when its pass 0 is an over blend the
/// pair can take (`oit_split`).
pub(in crate::scene) fn pair_state(
    part: &crate::scene::SubjectPart,
) -> Option<(Asked, crate::mesh::prepare::PairState<'_>)> {
    // A fading whole-writing part routes [`FADE_BLEND`] (an over row) through
    // the pair too.
    let (asked, blend) = if writes_whole(part.appearance.blend) {
        (Asked::Fading, FADE_BLEND)
    } else {
        (Asked::Stage, part.appearance.blend.filter(|b| b.is_over())?)
    };
    (part.depth.write).then_some((asked, (&part.mesh, Some(blend), part.depth, part.cull)))
}

/// What a later pass's depth comparison needs to know of pass 0 as drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pass0Depth {
    depth: DepthRule,
    alpha_test: Option<crate::AlphaTest>,
    blend: Option<crate::Blend>,
}

impl Pass0Depth {
    pub(super) fn of(draw: &MeshDraw<'_>) -> Self {
        Self {
            depth: draw.depth,
            alpha_test: draw.alpha_test,
            blend: draw.blend,
        }
    }
}

/// The comparison a later pass draws with. The client's `EQUAL` keeps the
/// pass to the samples pass 0 won. Where pass 0 writes depth at every sample
/// it covers (depth written, no alpha test, no over row: MSAA turns a leaf's
/// alpha into coverage, and the OIT cut rides only over rows), the
/// buffer after it holds `min(old, d0) <= d0` and only ever falls, so
/// `LESSEQUAL` passes on exactly those samples too: the same picture. OURS:
/// under MSAA an `EQUAL` test against that depth failed in whole 4x4 screen
/// tiles (a later pass missing as a dark square on the hero flags), and
/// `LESSEQUAL` does not.
pub(super) fn later_depth_func(func: crate::DepthFunc, pass0: Pass0Depth) -> crate::DepthFunc {
    let writes_every_sample = pass0.depth.test
        && pass0.depth.write
        && pass0.alpha_test.is_none()
        && pass0.blend.is_none_or(|b| !b.is_over());
    if func == crate::DepthFunc::Equal && writes_every_sample {
        crate::DepthFunc::LessOrEqual
    } else {
        func
    }
}

/// The band after `band`, the last one's own: where the stage passes behind a
/// translated part draw.
pub(in crate::scene) fn band_after(band: DrawBand) -> DrawBand {
    let next = band.get().checked_add(1).and_then(DrawBand::new);
    next.unwrap_or(band)
}

/// `part`'s pass 0 on the stage path, unfaded.
pub(in crate::scene) fn stage_draw<'a>(
    part: &'a crate::scene::SubjectPart,
    (map_lights, poses): (
        &[crate::light::OmniLight],
        &'a crate::scene::poses::PoseFrame,
    ),
) -> MeshDraw<'a> {
    MeshDraw {
        mesh: &part.mesh,
        base_colour: part.appearance.base_colour,
        transform: part.transform,
        atlas: part.appearance.atlas,
        blend: part.appearance.blend,
        alpha_test: part.appearance.alpha_test,
        palette: poses.window(part),
        stages: part.stages.as_ref(),
        depth: part.depth,
        band: part.band,
        cull: part.cull,
        pass: 0,
        alpha: crate::DrawAlpha::FULL,
        lights: part_lights(map_lights, part, part.bounds),
    }
}

/// A draw's lamps over its box (`crate::map_light::select_draw_lights`),
/// packed for the shader; none without map lights.
pub(in crate::scene) fn draw_lights(
    lights: &[crate::light::OmniLight],
    (min, max): ([f32; 3], [f32; 3]),
) -> [u32; 4] {
    if lights.is_empty() {
        return crate::NO_LIGHTS;
    }
    crate::map_light::select_draw_lights(min, max, lights).pack()
}

/// [`draw_lights`] for `part` over `bounds`: none while its lamps are off
/// ([`crate::scene::Scene::set_part_lamps`]).
pub(in crate::scene) fn part_lights(
    lights: &[crate::light::OmniLight],
    part: &crate::scene::SubjectPart,
    bounds: ([f32; 3], [f32; 3]),
) -> [u32; 4] {
    if part.lamps_off {
        return crate::NO_LIGHTS;
    }
    draw_lights(lights, bounds)
}

#[cfg(test)]
mod later_depth_tests {
    use super::{Pass0Depth, later_depth_func};
    use crate::mesh::{AlphaTest, Blend, BlendFactor, DepthFunc, DepthRule};

    /// **A later pass tests `LESSEQUAL` behind a pass 0 that writes depth at
    /// every sample it covers, and keeps `EQUAL` behind one that may skip
    /// samples**: the hero flag's `SRCCOLOR/INVSRCCOLOR` pass 0 (and an opaque
    /// one) give `LESSEQUAL`; an alpha test, no depth write or an over row (a
    /// leaf's coverage under MSAA, the OIT cut) keep `EQUAL`; a `LESSEQUAL`
    /// pass stays. Fails on every later pass `EQUAL` (the dark 4x4 squares on
    /// the flags under MSAA).
    #[test]
    fn a_later_pass_tests_lessequal_behind_a_pass_0_writing_every_sample() {
        let blend = |src, dst| Some(Blend { src, dst });
        let flag = Pass0Depth {
            depth: DepthRule::OPAQUE,
            alpha_test: None,
            blend: blend(BlendFactor::SrcColour, BlendFactor::InvSrcColour),
        };
        let equal = DepthFunc::Equal;
        assert_eq!(later_depth_func(equal, flag), DepthFunc::LessOrEqual);
        let opaque = Pass0Depth {
            blend: None,
            ..flag
        };
        assert_eq!(later_depth_func(equal, opaque), DepthFunc::LessOrEqual);
        let tested = Pass0Depth {
            alpha_test: Some(AlphaTest {
                greater_equal: true,
                reference: 0.5,
            }),
            ..flag
        };
        let premultiplied = Pass0Depth {
            blend: blend(BlendFactor::One, BlendFactor::InvSrcAlpha),
            ..flag
        };
        let unwritten = Pass0Depth {
            depth: DepthRule {
                write: false,
                ..DepthRule::OPAQUE
            },
            ..flag
        };
        let over = Pass0Depth {
            blend: blend(BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha),
            ..flag
        };
        for pass0 in [tested, premultiplied, unwritten, over] {
            assert_eq!(later_depth_func(equal, pass0), equal, "{pass0:?}");
        }
        assert_eq!(
            later_depth_func(DepthFunc::LessOrEqual, flag),
            DepthFunc::LessOrEqual
        );
    }
}
