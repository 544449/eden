//! The clouds that stand in another prop's light: spray at the foot of a fall
//! that a light shaft falls on.
//!
//! OURS: the client draws a covering cloud after the shaft, in the cloud's own
//! unlit colour, so the spray is a dark patch in the light. Such a cloud is
//! drawn before the light instead. Which one it is does not depend on the
//! camera, so nothing changes as the camera moves: it is found once, from
//! where the particles are at rest.

use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Arc;

use super::{Bounds, EffectItem, PropEffects, union};
use crate::map_content::geometry::PartDrawState;

/// A prop part that only adds light and stands still.
#[derive(Debug, Clone, Copy)]
pub struct LightPart {
    /// The map prop it is a part of.
    pub prop: usize,
    /// Its `MapProps::part` index.
    pub part: usize,
    /// Its box in the world.
    pub bounds: Bounds,
}

/// A cloud that is drawn before the light it, or its prop's smoke, stands in.
#[derive(Debug, Clone)]
pub struct CloudInLight {
    /// [`EffectItem::Cloud`]'s instance.
    pub instance: usize,
    /// The model cloud's index.
    pub cloud: usize,
    /// The `MapProps::part` indices of the light.
    pub parts: Arc<[usize]>,
}

/// How long the particles run before they are looked at, how often they are
/// and how far apart, seconds.
const SETTLE: f32 = 4.0;
const LOOKS: usize = 40;
const STEP: f32 = 0.1;
/// A light is this much larger than its cloud on every side: a portal is
/// several props of one size, whose clouds and lights belong together.
const LARGER: f32 = 2.0;
/// A cloud is at most this far from the place of its prop.
const FAR: f32 = 2000.0;
/// How much farther a cloud may go than that of another prop of its model.
const ROOM: f32 = 1.5;

/// A cloud's index, the box of its sprites' centres, how far they reach around
/// them, and whether it covers.
type Seen = (usize, Bounds, f32, bool);

/// Whether `cloud`, its sprites `reach` around their centres, stands in
/// `light`: the middle in it, and small against it.
fn stands_in((lo, hi): Bounds, reach: f32, (low, high): Bounds) -> bool {
    (0..3).all(|k| {
        let axis = |v: [f32; 3]| v.get(k).copied().unwrap_or(f32::NAN);
        let (lo, hi, low, high) = (axis(lo), axis(hi), axis(low), axis(high));
        let middle = lo.midpoint(hi);
        low <= middle && middle <= high && high - low > LARGER * (hi - lo + 2.0 * reach)
    })
}

/// Whether `a`, grown by `by`, meets `b`.
fn meet((lo, hi): Bounds, by: f32, (low, high): Bounds) -> bool {
    let below = |a: [f32; 3], b: [f32; 3], by: f32| a.iter().zip(b).all(|(a, b)| a - by <= b);
    below(lo, high, by) && below(low, hi, by)
}

impl PropEffects {
    /// The clouds of the placed props whose smoke or spray stands in the light of
    /// `lights`, another prop's. One of a prop's clouds takes with it the
    /// others that touch the light, so a spray is not half in it, and those
    /// that glow too: a fire's embers stay among its smoke.
    #[must_use]
    pub fn clouds_in_light(&self, lights: &[LightPart]) -> Vec<CloudInLight> {
        // Where a prop stands and its scale.
        let place = |instance: &super::EffectInstance| {
            let [x, y, z] = instance.root.rows;
            let scale = eden_math::v3::length([x[0], y[0], z[0]]);
            ([x[3], y[3], z[3]], scale)
        };
        // Whether another prop's light is within `far` of it.
        let near = |instance: &super::EffectInstance, far: f32| {
            let (at, _) = place(instance);
            lights
                .iter()
                .any(|l| l.prop != instance.prop_index && meet((at, at), far, l.bounds))
        };
        let covers = |instance: &super::EffectInstance| {
            self.models.get(instance.model).is_some_and(|model| {
                let mut looks = model.clouds().iter().map(|cloud| &cloud.look.state);
                looks.any(PartDrawState::covers)
            })
        };
        // The first prop of each model tells how far its covering clouds go;
        // of the others only those that close to a light are looked at.
        let mut models = BTreeMap::new();
        let mut others = Vec::new();
        for (number, instance) in (0_u32..).zip(&self.instances) {
            if instance.keep.is_none() && covers(instance) && near(instance, FAR) {
                if let Entry::Vacant(first) = models.entry(instance.model) {
                    first.insert(number);
                } else {
                    others.push((number, instance));
                }
            }
        }
        let firsts: Vec<u32> = models.into_values().collect();
        let mut seen = self.run_apart(&firsts);
        let mut spread = BTreeMap::<usize, f32>::new();
        for (_, instance, clouds) in &seen {
            let (at, scale) = place(instance);
            for &(_, bounds, ..) in clouds.iter().filter(|(.., covers)| *covers) {
                // The box of the cloud and its prop's place, corner to corner.
                let (low, high) = union((at, at), bounds);
                let far = spread.entry(instance.model).or_default();
                *far = far.max(eden_math::v3::length(eden_math::v3::sub(high, low)) / scale);
            }
        }
        others.retain(|(_, instance)| {
            spread
                .get(&instance.model)
                .is_some_and(|far| near(instance, far * place(instance).1 * ROOM))
        });
        let others: Vec<u32> = others.into_iter().map(|(number, _)| number).collect();
        seen.extend(self.run_apart(&others));

        let mut out = Vec::new();
        for (number, instance, clouds) in seen {
            let lit: Vec<&LightPart> = lights
                .iter()
                .filter(|light| light.prop != instance.prop_index)
                .filter(|light| {
                    clouds.iter().any(|&(_, bounds, reach, covers)| {
                        covers && stands_in(bounds, reach, light.bounds)
                    })
                })
                .collect();
            for (cloud, bounds, reach, _) in clouds {
                if lit.iter().any(|light| meet(bounds, reach, light.bounds)) {
                    out.push(CloudInLight {
                        instance: number as usize,
                        cloud,
                        parts: lit.iter().map(|light| light.part).collect(),
                    });
                }
            }
        }
        out
    }

    /// Each of the instances `numbers`, its number first, with what a copy of
    /// it shows once its clouds are full: of each cloud that covers or adds
    /// light the box of its sprites' centres, their reach, and whether it
    /// covers.
    fn run_apart(&self, numbers: &[u32]) -> Vec<(u32, &super::EffectInstance, Vec<Seen>)> {
        let run = |number: u32| {
            let instance = self.instances.get(number as usize)?;
            let mut run = Self {
                models: vec![Arc::clone(self.models.get(instance.model)?)],
                static_pose: vec![*self.static_pose.get(instance.model)?],
                clouds_ride: vec![*self.clouds_ride.get(instance.model)?],
                instances: vec![super::EffectInstance {
                    model: 0,
                    ..instance.clone()
                }],
                wind: self.wind,
                ..Self::default()
            };
            let mut seen: Vec<Seen> = Vec::new();
            run.prime(SETTLE);
            for _ in 0..LOOKS {
                run.prime(STEP);
                run.for_each_item([0.0; 3], &mut |item| {
                    let EffectItem::Cloud {
                        cloud,
                        reach,
                        sprites,
                        ..
                    } = item
                    else {
                        return;
                    };
                    let model = run
                        .models
                        .first()
                        .and_then(|model| model.clouds().get(cloud));
                    let Some(state) = model.map(|cloud| cloud.look.state) else {
                        return;
                    };
                    let places = sprites.map(|sprite| (sprite.centre, sprite.centre));
                    let Some(bounds) = places
                        .reduce(union)
                        .filter(|_| state.covers() || state.adds_light())
                    else {
                        return;
                    };
                    match seen.iter_mut().find(|(held, ..)| *held == cloud) {
                        Some((_, held, ..)) => *held = union(*held, bounds),
                        None => seen.push((cloud, bounds, reach, state.covers())),
                    }
                });
            }
            Some((number, instance, seen))
        };
        // In the order of `numbers`, on as many threads as there are cores.
        let runs = crate::map_content::geometry::decode_models(numbers, run);
        runs.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, meet, stands_in};

    const LIGHT: Bounds = ([0.0; 3], [100.0; 3]);

    /// **A cloud stands in a light with its middle inside it and less than
    /// half its size, sprites and all, on every side.**
    #[test]
    fn a_cloud_stands_in_a_light_twice_its_size() {
        let cloud = |at: [f32; 3], half: f32| (at.map(|v| v - half), at.map(|v| v + half));
        assert!(stands_in(cloud([50.0; 3], 10.0), 14.0, LIGHT));
        assert!(!stands_in(cloud([50.0; 3], 10.0), 16.0, LIGHT), "too large");
        assert!(stands_in(cloud([99.0; 3], 10.0), 14.0, LIGHT), "at its rim");
        assert!(!stands_in(cloud([50.0, 50.0, 101.0], 10.0), 14.0, LIGHT));
        let flat = ([0.0; 3], [100.0, 100.0, 40.0]);
        assert!(!stands_in(cloud([50.0, 50.0, 20.0], 10.0), 14.0, flat));
    }

    /// **A cloud touches a light by its sprites' reach.**
    #[test]
    fn a_cloud_touches_a_light_by_its_reach() {
        let beside = ([110.0, 0.0, 0.0], [120.0, 10.0, 10.0]);
        assert!(!meet(beside, 9.0, LIGHT));
        assert!(meet(beside, 11.0, LIGHT));
    }
}
