//! The pathing map's items on any map surface (**OURS**, a GWToolbox mod): the shadow, the fill, then the upper
//! planes' borders one unit wide, from an already projected and clipped
//! `eden_client::maps::pathing_overlay::draw::PathingDraw`, each with its
//! per-vertex colours. With the height gradient the ground samples the ramp
//! image (`eden_client::maps::pathing_overlay::ramp`) the host registered. Each
//! surface hands the map from its units to absolute frame units.

use eden_client::maps::pathing_overlay::draw::PathingDraw;

use super::content::{Geometry, Item, Pass};
use super::{Blend, Resources, TextureRef, Unit};

/// `p`'s items on `layer`; `at` takes a point of `p`'s units to absolute
/// frame units; `ramp` is the ground's ramp image, when registered. Empty
/// passes are left out.
pub fn items(
    p: &PathingDraw,
    layer: u8,
    at: &dyn Fn([f32; 2]) -> [Unit; 2],
    ramp: Option<TextureRef>,
    res: &mut Resources,
) -> Vec<Item> {
    let white = res.white();
    let pass = |texture: TextureRef| Pass {
        texture,
        transform: None,
        blend: Blend::Alpha,
        colour: [0xff; 4],
    };
    let list = |points: &[[f32; 2]], colours: &[[u8; 4]], uv: Option<&[[f32; 2]]>| {
        let positions: Vec<[Unit; 2]> = points.iter().map(|&q| at(q)).collect();
        let count = u32::try_from(positions.len()).unwrap_or(0);
        Geometry {
            tex_in: uv.map_or_else(|| vec![[0.0, 0.0]; positions.len()], <[_]>::to_vec),
            positions,
            indices: (0..count).collect(),
            colours: colours.to_vec(),
        }
    };
    let split = p.ground_len.min(p.fill.len()).min(p.fill_rgba.len());
    let (ground, upper) = p.fill.split_at(split);
    let (ground_rgba, upper_rgba) = p.fill_rgba.split_at(split);
    let mut items = vec![Item {
        layer,
        geometry: list(&p.shadow, &p.shadow_rgba, None),
        passes: vec![pass(white)],
    }];
    let textured = ramp.filter(|_| p.ground_uv.len() == ground.len() && !ground.is_empty());
    if let Some(ramp) = textured {
        items.push(Item {
            layer,
            geometry: list(ground, ground_rgba, Some(&p.ground_uv)),
            passes: vec![pass(ramp)],
        });
    } else {
        // The gradient's ground is white for the ramp: flat grey until the
        // image is registered.
        let [r, g, b, _] = p.flat;
        let flat: Vec<[u8; 4]> = if p.ground_uv.is_empty() {
            ground_rgba.to_vec()
        } else {
            ground_rgba.iter().map(|c| [r, g, b, c[3]]).collect()
        };
        items.push(Item {
            layer,
            geometry: list(ground, &flat, None),
            passes: vec![pass(white)],
        });
    }
    items.push(Item {
        layer,
        geometry: list(upper, upper_rgba, None),
        passes: vec![pass(white)],
    });
    let mut outline = Geometry::default();
    for (&[a, b], &colour) in p.outline.iter().zip(&p.outline_rgba) {
        outline.append(&Geometry::polyline(&[at(a), at(b)], 1.0), colour);
    }
    items.push(Item {
        layer,
        geometry: outline,
        passes: vec![pass(white)],
    });
    items.retain(|item| !item.geometry.indices.is_empty());
    items
}
