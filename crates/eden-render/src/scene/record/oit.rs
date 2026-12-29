//! The split of a record's draws between the scene pass, the OIT pair and after its composite.

use super::painter::{far_first, overlaps};
use super::queue::{Ordered, Painter};
use crate::mesh::{DrawBand, MeshDraw};

/// The solid-half threshold: alpha `>= 0.5`
/// writes depth, the rest goes to the OIT pair.
pub(super) const SOLID_CUT: f32 = 0.5;

/// The mip-0 grass's (while OIT is on): the blade's rim
/// leaves the depth write.
pub(super) const GRASS_CUT: f32 = 0.9;

/// Where a depth-writing over row draws while the frame has the OIT pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum OitRoute {
    /// Alpha at or over this in the scene pass, the rim below it in the pair.
    Split(f32),
    /// In one piece after the composite: what is see-through as a whole is
    /// one blended layer over all that is behind it, rims in the pair too.
    Late,
    /// In one piece in the scene pass: a prop at its far fade has the rims
    /// of all nearer grass in front of it, and nothing but ground behind. One
    /// the camera fades has the player behind it, and is [`Self::Late`].
    Scene,
}

impl OitRoute {
    /// `part`'s, `faded` while its model opacity is below 1.
    pub(super) fn of(part: &crate::scene::SubjectPart, faded: bool) -> Self {
        let agent = part.reflect == crate::scene::types::ReflectClass::Agents;
        // `Scene::set_opacity`'s fade, not the distance ramp's.
        let near = part.opacity < 1.0;
        if faded && !agent && !near {
            Self::Scene
        } else if faded || part.soft == crate::scene::types::SoftAlpha::Whole {
            Self::Late
        } else if part.keep_fade.is_some() {
            Self::Split(GRASS_CUT)
        } else {
            Self::Split(SOLID_CUT)
        }
    }
}

/// Routes `draw` through the OIT pair: an over row that writes depth goes by
/// `route`, its rim, if split, returned for the pair; any other blend draws
/// after the composite. So does an over row that writes no depth, a layer over
/// all that is behind it: the pair's average has no order, and a dark haze
/// close to the eye took the colour of every rim behind it.
pub(super) fn oit_split<'a>(draw: &mut MeshDraw<'a>, route: OitRoute) -> Option<MeshDraw<'a>> {
    let blend = draw.blend.filter(|b| !b.is_identity())?;
    let route = if blend.is_over() && draw.depth.write {
        route
    } else {
        OitRoute::Late
    };
    let threshold = match route {
        OitRoute::Split(threshold) => threshold,
        OitRoute::Late => {
            draw.alpha.phase = crate::DrawPhase::Late;
            return None;
        }
        OitRoute::Scene => return None,
    };
    draw.alpha.cut = threshold;
    Some(MeshDraw {
        alpha: edge_half(draw.alpha, threshold),
        ..*draw
    })
}

/// The edge half of a depth-writing over row cut at `threshold`: alpha `<
/// threshold`, in the pair (its depth rule kept).
pub(super) const fn edge_half(alpha: crate::DrawAlpha, threshold: f32) -> crate::DrawAlpha {
    crate::DrawAlpha {
        cut: -threshold,
        phase: crate::DrawPhase::Oit,
        ..alpha
    }
}

/// Puts the pair's draws in the client's order around the parts drawn whole
/// after its composite: the staged over rows ([`oit_split`]) and `spliced`,
/// the translated ones. A rim the queue has before such a part it overlaps
/// writes its depth ahead of it, so the part stays behind a rim in front of
/// it; a draw the queue has after it follows it, blended. A leaf's rim only
/// ever writes its depth: leaves have no order among them.
pub(super) fn order_around_wholes(
    ordered: &mut Vec<Ordered<'_>>,
    spliced: Vec<(DrawBand, Painter)>,
) {
    use crate::DrawPhase::{Late, Oit};
    let whole = |draw: &MeshDraw<'_>| {
        draw.alpha.phase == Late && draw.blend.is_some_and(crate::Blend::is_over)
    };
    // One in a band before every pair draw's stays in the scene pass
    // (`phase_order`), ahead of them all.
    let Some(first) = first_oit_band(ordered.iter().map(|(draw, _)| draw)) else {
        return;
    };
    let mut wholes = spliced;
    wholes.extend(
        ordered
            .iter()
            .filter(|(draw, _)| whole(draw))
            .map(|&(draw, (_, at))| (draw.band, at)),
    );
    wholes.retain(|&(band, _)| band >= first);
    if wholes.is_empty() {
        return;
    }
    let mut rims = Vec::new();
    for (draw, (instances, at)) in ordered.iter_mut() {
        if draw.alpha.phase != Oit {
            continue;
        }
        let (band, (key, print)) = (draw.band, *at);
        let over = |whole: &(DrawBand, Painter)| overlaps(whole.1.1, print);
        let before = |&(other, (far, _)): &(DrawBand, Painter)| {
            other < band || (other == band && far_first(far, key).is_lt())
        };
        let follows = !draw.mesh.is_leaf() && wholes.iter().any(|w| over(w) && before(w));
        if follows {
            draw.alpha.phase = Late;
            // What it covers in turn follows it.
            wholes.push((band, *at));
        } else if draw.depth.write && wholes.iter().any(over) {
            let mut rim = *draw;
            rim.blend = Some(crate::Blend::DEPTH_ONLY);
            rim.alpha.phase = Late;
            // Farthest of its band, ahead of every late draw of it
            // (`phase_order` is stable).
            let farthest = ((f32::INFINITY, f32::INFINITY), print);
            rims.push((rim, (*instances, farthest)));
        }
    }
    drop(ordered.splice(0..0, rims));
}

/// The first band with a draw for the pair.
pub(super) fn first_oit_band<'d, 'a: 'd>(
    draws: impl Iterator<Item = &'d MeshDraw<'a>>,
) -> Option<DrawBand> {
    draws
        .filter(|draw| draw.alpha.phase == crate::DrawPhase::Oit)
        .map(|draw| draw.band)
        .min()
}

/// Puts `ordered` in phase order, stably, by band within each. A frame
/// with no [`first_oit_band`] draws everything in the scene pass.
///
/// A late draw (a multiply or additive row) in a band
/// BEFORE that one stays in the scene pass, in band order: the
/// client draws it before them anyway, and moved after the composite it was
/// drawn after the water splice (band 5) too, so a multiply row under the
/// water darkened the water's pixels (the dock wall's dark band;
/// the client draws the water over it).
pub(super) fn phase_order<T>(ordered: &mut [(MeshDraw<'_>, T)]) {
    use crate::DrawPhase::{Late, Scene};
    let first_oit = first_oit_band(ordered.iter().map(|(draw, _)| draw));
    for (draw, _) in ordered.iter_mut() {
        if draw.alpha.phase == Late && first_oit.is_none_or(|first| draw.band < first) {
            draw.alpha.phase = Scene;
        }
    }
    if first_oit.is_none() {
        return;
    }
    ordered.sort_by_key(|(draw, _)| (draw.alpha.phase, draw.band.phase(), draw.band));
}

#[cfg(test)]
mod edge_half_tests {
    use super::{GRASS_CUT, edge_half};
    use crate::DrawPhase::Oit;
    use crate::mesh::DrawAlpha;

    /// The OIT split's edge half (alpha `< 0.9`) goes to the pair.
    /// **Fails if** it keeps the core's cut or phase.
    #[test]
    fn the_edge_half_goes_to_the_pair() {
        let alpha = edge_half(DrawAlpha::FULL, GRASS_CUT);
        assert_eq!((alpha.cut, alpha.phase), (-GRASS_CUT, Oit));
    }
}
