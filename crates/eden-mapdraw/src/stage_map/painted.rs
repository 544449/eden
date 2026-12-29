//! OURS, beyond the client: which of a map's props are lights themselves and
//! which are the sun's beams, for what no light reaches at night
//! ([`super::StageMapper::apply_prop`]).

use std::collections::{BTreeMap, BTreeSet};

use eden_client::{
    map_content::geometry::MapProps, part_stages::PartStages, scene::geometry::SceneTexture,
};
use eden_render::{Blend, BlendFactor};

/// A sunbeam's prop is longer than this; what burns or shines is smaller.
const BEAM_LENGTH: f32 = 1000.0;
/// Daylight is nearly white: the least of a beam's colours is at least this
/// share of the most. Red, orange and blue beams are magic or fire.
const DAYLIGHT: f32 = 0.75;

/// What the two rules ask of one part of a prop.
#[derive(Debug, Clone, Copy)]
struct PropPart {
    instance: usize,
    blend: Option<Blend>,
    /// Its textures move, or a translated program draws it. A colour that comes
    /// and goes is no reason: the sunbeams' do.
    moves: bool,
    /// Its longest side.
    length: f32,
    texture: Option<u32>,
}

/// The props of a map that shine, by their place in its list.
#[derive(Debug, Default)]
pub struct PropLights {
    /// One of their parts adds light: a lantern, a lit window.
    adding: BTreeSet<usize>,
    /// They have particles or bolts: a brazier.
    burning: BTreeSet<usize>,
    /// They are a beam of the sun and nothing else.
    beams: BTreeSet<usize>,
}

impl PropLights {
    /// Those of `props`.
    pub fn of(props: &MapProps) -> Self {
        let parts = (0..props.len()).filter_map(|index| {
            let (.., min, max, texture, _) = props.part(index)?;
            let stages = props.part_stages(index, false).and_then(Result::ok);
            Some(PropPart {
                instance: props.part_origin(index)?.instance,
                blend: props
                    .part_state(index)
                    .and_then(crate::part_draw::part_blend),
                moves: props.part_dx9s(index).is_some()
                    || stages.is_none_or(PartStages::has_uv_animation),
                length: min
                    .into_iter()
                    .zip(max)
                    .map(|(low, high)| high - low)
                    .fold(0.0, f32::max),
                texture,
            })
        });
        let burning = props.effects().burning_props().collect();
        let textures: BTreeMap<u32, &SceneTexture> =
            props.textures().iter().map(|t| (t.file_id(), t)).collect();
        Self::among(parts, burning, |id| {
            textures.get(&id).is_some_and(|t| is_daylight(t.pixels()))
        })
    }

    /// Those among `parts`; `daylight`: whether a texture has its colour,
    /// asked once for each.
    fn among(
        parts: impl Iterator<Item = PropPart>,
        burning: BTreeSet<usize>,
        daylight: impl Fn(u32) -> bool,
    ) -> Self {
        let mut adding = BTreeSet::new();
        // Per prop: whether all of it so far may be a beam, and its length.
        let mut beams: BTreeMap<usize, (bool, f32)> = BTreeMap::new();
        let mut known = BTreeMap::new();
        for part in parts {
            if part
                .blend
                .is_some_and(|b| matches!(b.dst, BlendFactor::One | BlendFactor::InvSrcColour))
            {
                adding.insert(part.instance);
            }
            let beam = !part.moves
                && part
                    .blend
                    .is_some_and(|b| b.src == BlendFactor::SrcAlpha && b.dst == BlendFactor::One)
                && part
                    .texture
                    .is_some_and(|id| *known.entry(id).or_insert_with(|| daylight(id)));
            let (all, length) = beams.entry(part.instance).or_insert((true, 0.0));
            *all &= beam;
            *length = length.max(part.length);
        }
        Self {
            adding,
            burning,
            beams: beams
                .into_iter()
                .filter(|(_, (all, length))| *all && *length > BEAM_LENGTH)
                .map(|(instance, _)| instance)
                .collect(),
        }
    }

    /// Whether what covers in prop `instance` may be the glass of a light and
    /// keeps its colour at night. Leaves (`cut_out`) beside a fire do not.
    pub(super) fn shines(&self, instance: usize, cut_out: bool) -> bool {
        self.adding.contains(&instance) || (!cut_out && self.burning.contains(&instance))
    }

    /// Whether prop `instance` is a beam of the sun. A lamp's stands with its
    /// lamp in one prop.
    pub(super) fn is_sunbeam(&self, instance: usize) -> bool {
        self.beams.contains(&instance)
    }
}

/// Whether what `rgba` shows, each pixel by its alpha, has daylight's colour.
fn is_daylight(rgba: &[u8]) -> bool {
    let mut sum = [0.0_f32; 3];
    for pixel in rgba.as_chunks::<4>().0 {
        let [r, g, b, a] = pixel.map(f32::from);
        for (total, channel) in sum.iter_mut().zip([r, g, b]) {
            *total += channel * a / 255.0;
        }
    }
    let most = sum.into_iter().fold(0.0, f32::max);
    let least = sum.into_iter().fold(f32::INFINITY, f32::min);
    most > 0.0 && least >= DAYLIGHT * most
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAVES: u32 = 1;
    const PALE: u32 = 2;
    const RED: u32 = 3;

    fn part(instance: usize, blend: Option<(u32, u32)>, length: f32, texture: u32) -> PropPart {
        PropPart {
            instance,
            blend: blend.map(|(src, dst)| Blend::from_d3d(src, dst).expect("a blend")),
            moves: false,
            length,
            texture: Some(texture),
        }
    }

    /// **A lantern keeps its glass bright and a tree does not**: the prop with
    /// a part that adds, and the one with particles, whose leaves alone are
    /// taken out.
    ///
    /// Fails when neither set is asked, or when leaves are asked about
    /// particles too.
    #[test]
    fn a_prop_with_a_light_in_it_shines() {
        let parts = [
            part(0, None, 300.0, LEAVES),
            part(1, None, 40.0, LEAVES),
            part(1, Some((2, 2)), 90.0, PALE),
            part(2, None, 70.0, LEAVES),
        ];
        let lights = PropLights::among(parts.into_iter(), BTreeSet::from([2]), |t| t == PALE);
        assert!(
            !lights.shines(0, false) && !lights.shines(0, true),
            "a tree"
        );
        assert!(
            lights.shines(1, false) && lights.shines(1, true),
            "a lantern"
        );
        assert!(lights.shines(2, false), "a brazier");
        assert!(!lights.shines(2, true), "leaves beside a fire");
    }

    /// **Only a prop that is all still, pale, long beam is the sun's**: not a
    /// lamp's beam, a red one, a halo, water, or one that moves. Each texture is
    /// looked at once.
    ///
    /// Fails when any one of the conditions is dropped, or when what a texture
    /// answered is forgotten.
    #[test]
    fn a_sunbeam_is_a_prop_of_nothing_but_pale_beam() {
        let beam = Some((5, 2));
        let parts = [
            part(0, beam, 1800.0, PALE),
            part(0, beam, 700.0, PALE),
            part(1, beam, 1800.0, PALE),
            part(1, None, 100.0, LEAVES),
            part(2, beam, 1800.0, RED),
            part(3, beam, 200.0, PALE),
            part(4, Some((2, 4)), 1800.0, PALE),
            PropPart {
                moves: true,
                ..part(5, beam, 1800.0, PALE)
            },
        ];
        let asked = std::cell::RefCell::new(Vec::new());
        let lights = PropLights::among(parts.into_iter(), BTreeSet::new(), |t| {
            asked.borrow_mut().push(t);
            t == PALE
        });
        let found: Vec<_> = (0..6).filter(|&i| lights.is_sunbeam(i)).collect();
        assert_eq!(found, [0]);
        assert_eq!(asked.into_inner(), [PALE, RED]);
    }

    /// **The colour is that of what is seen**: a clear pixel's does not count.
    ///
    /// Fails when the alpha is left out.
    #[test]
    fn daylight_is_nearly_white_where_it_is_seen() {
        assert!(is_daylight(&[244, 255, 207, 255]));
        assert!(!is_daylight(&[137, 164, 255, 255]), "blue");
        assert!(!is_daylight(&[255, 131, 0, 255]), "orange");
        assert!(is_daylight(&[244, 255, 207, 200, 255, 0, 0, 0]));
        assert!(!is_daylight(&[]) && !is_daylight(&[255, 255, 255, 0]));
    }
}
