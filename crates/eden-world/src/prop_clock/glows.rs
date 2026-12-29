//! The glowing parts of the map's props, for the lights of the night
//! (`crate::day_lights`): crystals, lamps, the star over a shrine. They stay
//! where the prop was placed.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT): `map_glows`
//! and `ObserveDraw`.

use eden_client::day_night::lights::{Bearer, DrawKind, Glow};
use eden_client::map_content::geometry::MapProps;
use eden_math::v3::{length, sub};
use eden_render::{PartId, Scene};

use super::PropClock;
use super::fires::mesh;
use crate::day_lights::{Shown, emission_of};

/// The op of a material that always adds; one with another op does when it is
/// drawn.
const OP_ADDS: u32 = 3;
/// What is smaller than this is a card that faces the camera, its corners all
/// in one point: how large it is drawn gives its size,
const MIN_SIZE: f32 = 8.0;
/// by this share.
const CARD_SHARE: f32 = 0.5;

/// A part that glows.
#[derive(Debug)]
pub(super) struct Glowing {
    glow: Glow,
    /// What is drawn.
    id: PartId,
    /// The posed instance and which of its parts.
    posed: Option<(usize, usize)>,
}

impl Glowing {
    /// What is drawn, and the posed instance and which of its parts.
    pub(super) const fn drawn(&self) -> (PartId, Option<(usize, usize)>) {
        (self.id, self.posed)
    }

    /// The glow as it is now, a card's drawn bounds being `drawn`; `None`:
    /// the part is hidden. One that is only out of the picture is not.
    ///
    /// The source's glows on once it was drawn; this one does not.
    fn now(&self, scene: &Scene, drawn: Option<([f32; 3], [f32; 3])>) -> Option<Glow> {
        if scene.is_hidden(self.id) != Some(false) {
            return None;
        }
        let mut glow = self.glow;
        if let Some((low, high)) = drawn.filter(|_| glow.size < MIN_SIZE) {
            glow.size = glow.size.max(0.5 * length(sub(high, low)) * CARD_SHARE);
        }
        Some(glow)
    }
}

/// How part `index` of `props` glows; `None` also for one that burns
/// ([`super::fires`]). `mod2x`: the map's.
fn glow_of(props: &MapProps, index: usize, mod2x: bool) -> Option<Glow> {
    let (position, size) = props.part_glow(index)?.sphere;
    let part = props.part(index)?;
    let (desc, .., base, alpha_test) = part;
    let state = props.part_state(index)?;
    let program = props.part_stages(index, mod2x).and_then(Result::ok);
    // Unlike in the source, a part that burns does not glow as well: that would
    // be two lights in one place.
    if mesh(part, (program, Some(state)), props.textures()).is_some() {
        return None;
    }
    let emission = emission_of((program, base), props.textures())?;
    let always = props.part_origin(index)?.op == Some(OP_ADDS);
    let kind = DrawKind::of_mesh(&desc, state, alpha_test.is_some());
    Some(Glow {
        // `show_glows` numbers them.
        key: 0,
        position,
        size,
        sample: emission.sample(!always && kind.uses_alpha()),
        fixed: true,
        bearer: Bearer::Nobody,
        worn: false,
    })
}

impl PropClock {
    /// The glowing parts of the map's props.
    pub(super) fn glowing_parts(&self, props: &MapProps, mod2x: bool) -> Vec<Glowing> {
        let mut out = Vec::new();
        let glows: Vec<_> = (0..props.len()).map(|i| glow_of(props, i, mod2x)).collect();
        let posed = self.posed_templates();
        for (i, (glow, &id)) in glows.iter().zip(&self.parts).enumerate() {
            if let (&Some(glow), false) = (glow, posed.contains(&i)) {
                out.push(Glowing {
                    glow,
                    id,
                    posed: None,
                });
            }
        }
        for (id, template, posed) in self.posed_parts() {
            let (Some(&Some(glow)), Some(rest), Some(root)) = (
                glows.get(template),
                props.part_glow(template),
                self.animation.instance_root(posed.0),
            ) else {
                continue;
            };
            let (position, size) = rest.placed(root).sphere;
            out.push(Glowing {
                glow: Glow {
                    position,
                    size,
                    ..glow
                },
                id,
                posed: Some(posed),
            });
        }
        out
    }

    /// Shows `lights` the parts among `glowing` that are lights now.
    pub(super) fn show_glows(&self, scene: &Scene, glowing: &[Glowing], lights: &mut Shown) {
        for (key, part) in (0..).zip(glowing) {
            if !lights.near(part.glow.position) {
                continue;
            }
            let drawn = part
                .posed
                .and_then(|(instance, part)| self.animation.part_pose(instance, part))
                .filter(|(palette, _)| !palette.is_empty())
                .map(|(_, bounds)| bounds);
            if let Some(glow) = part.now(scene, drawn) {
                lights.see_glow(Glow { key, ..glow });
            }
        }
    }
}

#[cfg(test)]
mod survey;

#[cfg(test)]
mod tests {
    use super::*;
    use eden_mapdraw::gpu_test::WHITE;

    use eden_mapdraw::gpu_test::small_map;

    use eden_client::day_night::lights::TextureSample;
    use eden_mapdraw::gpu_test::triangle;
    use eden_render::{Subject, Transform};

    /// A crystal that is drawn, and its part.
    fn crystal(scene: &mut Scene, size: f32) -> Glowing {
        let part =
            triangle(|geometry| scene.load(Subject::Props, geometry, Transform::IDENTITY, WHITE));
        Glowing {
            glow: Glow {
                key: 0,
                position: [500.0, 0.0, -50.0],
                size,
                sample: TextureSample {
                    mean: [0.1, 0.2, 0.4],
                    bright: [0.2, 0.5, 1.0],
                    bright_weight: 10.0,
                    lit_strength: 0.5,
                },
                fixed: true,
                bearer: Bearer::Nobody,
                worn: false,
            },
            id: part.expect("a part"),
            posed: None,
        }
    }

    /// A part is a light while it is not hidden, each time anew, and a card is
    /// as large as it is drawn.
    ///
    /// Fails when hidden is not looked at, or with every size from the drawn
    /// bounds, or none.
    #[test]
    fn a_card_is_a_light_while_shown_and_as_large_as_drawn() {
        let Some(mut map) = small_map("a glowing prop") else {
            return;
        };
        let scene = map.scene();
        let star = crystal(scene, 30.0);
        for hidden in [true, false, true, false] {
            assert!(scene.set_hidden(star.id, hidden));
            assert_eq!(star.now(scene, None).is_none(), hidden);
        }

        let drawn = Some(([0.0; 3], [60.0, 0.0, 80.0]));
        let mut size = |own| {
            let scene = map.scene();
            let glow = crystal(scene, own).now(scene, drawn);
            glow.expect("a glow").size
        };
        assert!((size(1.0) - 25.0).abs() < 1e-3);
        assert!((size(30.0) - 30.0).abs() < 1e-3);
    }
}
