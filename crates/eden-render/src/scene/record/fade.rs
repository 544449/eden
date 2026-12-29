//! A part's opacity this frame, and the state a faded unblended part draws with.

use crate::mesh::{DrawBand, Transform};

/// A faded unblended part's equation (`Scene::set_opacity`): the game's row 7,
/// the transparent material set's `SRCALPHA/INVSRCALPHA`.
pub(super) const FADE_BLEND: crate::mesh::Blend = crate::mesh::Blend {
    src: crate::mesh::BlendFactor::SrcAlpha,
    dst: crate::mesh::BlendFactor::InvSrcAlpha,
};

/// Whether `blend` writes the source whole: none, or `ONE/ZERO` (the
/// equation a cut-out row carries).
pub(super) fn writes_whole(blend: Option<crate::mesh::Blend>) -> bool {
    blend.is_none_or(|b| {
        b.src == crate::mesh::BlendFactor::One && b.dst == crate::mesh::BlendFactor::Zero
    })
}

/// A faded model's transparent set (
/// the client's default material set below 255 swaps to the layered
/// transparent material, for agents too): one pass, op 7, `SRCALPHA/INVSRCALPHA` tested
/// **`GEQUAL 1/255`** — the cut-out's own reference (`0.502`) is not kept — with alpha from the
/// texture when `op[0] ≠ 0` (a cut-out), else from the fade alone. `swapped` false keeps the
/// part's own test. Returns the test and whether the alpha reads the texture.
pub(super) fn transparent_set(
    swapped: bool,
    own: Option<crate::mesh::AlphaTest>,
) -> (Option<crate::mesh::AlphaTest>, bool) {
    if !swapped {
        return (own, true);
    }
    let test = crate::mesh::AlphaTest {
        greater_equal: true,
        reference: 1.0 / 255.0,
    };
    (Some(test), own.is_some())
}

/// Its band: 11, a painter-sorted bucket, where the client's blended agent
/// parts draw. Assumed: the transparent set's band.
pub(super) const FADE_BAND: DrawBand = match DrawBand::new(11) {
    Some(band) => band,
    None => DrawBand::OPAQUE,
};

/// [`crate::scene::Scene::set_keep_fade`]'s opacity: `1` inside `radius - band`,
/// falling linearly to `0` at the keep radius, by the 2-D distance
/// [`within_keep`] measures.
pub(super) fn keep_opacity(
    eye: [f32; 3],
    keep: Option<f32>,
    band: Option<f32>,
    (min, max): ([f32; 3], [f32; 3]),
) -> f32 {
    let (Some(radius), Some(band)) = (keep, band) else {
        return 1.0;
    };
    if band <= 0.0 {
        return 1.0;
    }
    let dx = min[0].midpoint(max[0]) - eye[0];
    let dy = min[1].midpoint(max[1]) - eye[1];
    ((radius - dx.hypot(dy)) / band).clamp(0.0, 1.0)
}

/// A part's model opacity this frame: [`crate::scene::Scene::set_opacity`]'s times
/// its [`crate::scene::Scene::set_prop_fade`] ramp.
pub(in crate::scene) fn model_opacity(eye: [f32; 3], part: &crate::scene::SubjectPart) -> f32 {
    part.opacity * prop_fade_opacity(eye, part.keep_radius, part.prop_fade, part.transform)
}

/// The opacity of `part`'s stage draws from `eye`: its model's, its keep
/// fade's and, while it fades in, `fade_in`.
pub(in crate::scene) fn part_opacity(
    eye: [f32; 3],
    part: &crate::scene::SubjectPart,
    fade_in: f32,
) -> f32 {
    let fade = if part.fade_in { fade_in } else { 1.0 };
    keep_opacity(eye, part.keep_radius, part.keep_fade, part.bounds)
        * fade
        * model_opacity(eye, part)
}

/// The client's prop opacity distance ramp (f32): `1` within
/// `start = end − band` of the origin, then
/// `clamp((end − d) / band, 0, 1)`, `0` (not drawn: the keep test) from `end`;
/// quantised as the model opacity `round(255 · o)` is.
pub(super) fn prop_fade_opacity(
    eye: [f32; 3],
    keep: Option<f32>,
    band: Option<f32>,
    at: Transform,
) -> f32 {
    let (Some(end), Some(band)) = (keep, band) else {
        return 1.0;
    };
    if band <= 0.0 {
        return 1.0;
    }
    let [x, y, _] = at.rows();
    let (dx, dy) = (eye[0] - x[3], eye[1] - y[3]);
    #[allow(clippy::suboptimal_flops, reason = "the client's unfused f32 sum")]
    let d2 = dx * dx + dy * dy;
    if d2 >= end * end {
        return 0.0;
    }
    let start = end - band;
    if d2 <= start * start {
        return 1.0;
    }
    let opacity = ((end - d2.sqrt()) / band).clamp(0.0, 1.0);
    (opacity * 255.0).round() / 255.0
}

/// The band `part`'s pass 0 draws in: its own, or [`FADE_BAND`] while a part
/// that writes its source whole fades.
pub(super) fn drawn_band(eye: [f32; 3], part: &crate::scene::SubjectPart) -> DrawBand {
    if model_opacity(eye, part) < 1.0 && writes_whole(part.appearance.blend) {
        FADE_BAND
    } else {
        part.band
    }
}

#[cfg(test)]
mod clothfade_tests {
    use super::{transparent_set, writes_whole};
    use crate::mesh::{AlphaTest, Blend, BlendFactor};

    /// **a faded cut-out takes the transparent set as its unblended siblings
    /// do**: its `ONE/ZERO` swaps like no equation, its `GEQUAL 0.502` becomes
    /// `GEQUAL 1/255` and its alpha reads the texture; an opaque part's reads
    /// the fade alone; a truly blended part and an unfaded one keep their own.
    /// Fails on: `ONE/ZERO` left out of the swap (the cloth drawn opaque in
    /// band 2 while its body fades in band 11, a visible jump) or the cut-out's
    /// reference kept.
    #[test]
    fn a_faded_cut_out_takes_the_transparent_set() {
        let one_zero = Blend {
            src: BlendFactor::One,
            dst: BlendFactor::Zero,
        };
        let additive = Blend {
            src: BlendFactor::One,
            dst: BlendFactor::One,
        };
        assert!(writes_whole(None));
        assert!(writes_whole(Some(one_zero)), "the cut-out's row swaps too");
        assert!(!writes_whole(Some(additive)));
        let cut = AlphaTest {
            greater_equal: true,
            reference: 0.502,
        };
        let (test, texture) = transparent_set(true, Some(cut));
        assert_eq!(test.map(|t| t.reference), Some(1.0 / 255.0));
        assert!(texture, "a cut-out's alpha is tex.a x fade");
        let (test, texture) = transparent_set(true, None);
        assert_eq!(test.map(|t| t.reference), Some(1.0 / 255.0));
        assert!(!texture, "an opaque part's alpha is the fade alone");
        assert_eq!(transparent_set(false, Some(cut)), (Some(cut), true));
    }
}
