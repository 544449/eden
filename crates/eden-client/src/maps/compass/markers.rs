//! GWToolbox's minimap agent markers: each agent drawn as the shapes its
//! agent appearance rules resolve to ([`crate::qol::agent_appearance`]),
//! in game units, layer by layer. **OURS** in Eden (a GWToolbox mod; the
//! client compass draws its dot sprites).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`appearance`] | `AgentRenderer::Enqueue(agent)`: the active layers, the last first, so layer 0 draws on top |
//! | [`marker`] | `Enqueue(agent, marker)`: none at alpha 0; a border first (the shape at `size + border`, the border colour, no modifier, the circle's line `+ border`), then the shape at `size` |
//! | [`shape`] | `Enqueue(shape, pos, …)`: the tear, quad and star meshes turned by the agent's facing; vertex colours dark (`Sub(colour, modifier)`), light (`Add`) and centre (alpha less 50) |
//! | the circle | `EnqueueCircle`: `clamp(radius · 0.5, 8, 64)` segments; filled, a fan dark at the rim and light at the centre; else a ring `line_thickness` wide, dark outside and light inside |
//!
//! Source: transcribed from GWToolbox++ `Widgets/Minimap/AgentRenderer.cpp`
//! (`AgentRenderer()`, `Enqueue`, `EnqueueCircle`) and
//! `Windows/AgentAppearanceWindow.cpp` (`color_agent_modifier`).

use super::symbols::{Triangles, channels};
use crate::qol::agent_appearance::{Appearance, CircleStyle, LAYERS, Marker, Shape};

/// `color_agent_modifier`'s default (Eden has no setting for it).
pub const MODIFIER: u32 = 0x001E_1E1E;
/// The centre vertex's darkening: `IM_COL32(0, 0, 0, 50)`, alpha only.
const CENTRE_SUB: u32 = 0x3200_0000;
/// The circle's segments: per game unit of radius, and the bounds.
const SEGMENTS_PER_UNIT: f32 = 0.5;
const MIN_SEGMENTS: u16 = 8;
const MAX_SEGMENTS: u16 = 64;

/// A vertex's colour rule.
#[derive(Clone, Copy)]
enum Tone {
    Dark,
    Light,
    Plain,
    Centre,
}

use Tone::{Centre, Dark, Light, Plain};

/// The tear (pointing `+x`).
const TEAR: [([f32; 2], Tone); 24] = [
    ([1.8, 0.0], Dark),
    ([0.7, 0.7], Dark),
    ([0.0, 0.0], Light),
    ([0.7, 0.7], Dark),
    ([0.0, 1.0], Dark),
    ([0.0, 0.0], Light),
    ([0.0, 1.0], Dark),
    ([-0.7, 0.7], Dark),
    ([0.0, 0.0], Light),
    ([-0.7, 0.7], Dark),
    ([-1.0, 0.0], Dark),
    ([0.0, 0.0], Light),
    ([-1.0, 0.0], Dark),
    ([-0.7, -0.7], Dark),
    ([0.0, 0.0], Light),
    ([-0.7, -0.7], Dark),
    ([0.0, -1.0], Dark),
    ([0.0, 0.0], Light),
    ([0.0, -1.0], Dark),
    ([0.7, -0.7], Dark),
    ([0.0, 0.0], Light),
    ([0.7, -0.7], Dark),
    ([1.8, 0.0], Dark),
    ([0.0, 0.0], Light),
];

/// The quad.
const QUAD: [([f32; 2], Tone); 12] = [
    ([1.0, -1.0], Dark),
    ([1.0, 1.0], Dark),
    ([0.0, 0.0], Light),
    ([1.0, 1.0], Dark),
    ([-1.0, 1.0], Dark),
    ([0.0, 0.0], Light),
    ([-1.0, 1.0], Dark),
    ([-1.0, -1.0], Dark),
    ([0.0, 0.0], Light),
    ([-1.0, -1.0], Dark),
    ([1.0, -1.0], Dark),
    ([0.0, 0.0], Light),
];

/// The star: 16 triangles, alternating radii 1 and 1.5, the centre darker.
const STAR_TRIANGLES: u16 = 16;
const STAR_SMALL: f32 = 1.0;
const STAR_BIG: f32 = 1.5;

/// One agent's appearance at `at` (game units), turned by `facing`
/// (`[cos, sin]`).
pub fn appearance(out: &mut Triangles, at: [f32; 2], facing: [f32; 2], a: &Appearance) {
    for layer in (0..LAYERS).rev() {
        if a.active_layers & (1u8 << layer) == 0 {
            continue;
        }
        if let Some(m) = a.layers.get(layer) {
            marker(out, at, facing, m);
        }
    }
}

/// One layer's marker: its border, then its shape.
pub fn marker(out: &mut Triangles, at: [f32; 2], facing: [f32; 2], m: &Marker) {
    if m.color >> 24 == 0 {
        return;
    }
    if m.border_thickness > 0.0 {
        let circle = CircleStyle {
            line_thickness: m.circle.line_thickness + m.border_thickness,
            ..m.circle
        };
        shape(
            out,
            m.shape,
            (at, facing),
            m.size + m.border_thickness,
            (m.border_color, 0),
            circle,
        );
    }
    shape(
        out,
        m.shape,
        (at, facing),
        m.size,
        (m.color, MODIFIER),
        m.circle,
    );
}

/// `shape` at `size` game units in `(colour, modifier)`; none for
/// [`Shape::None`] or a colour of alpha 0.
pub fn shape(
    out: &mut Triangles,
    shape: Shape,
    (at, facing): ([f32; 2], [f32; 2]),
    size: f32,
    (colour, modifier): (u32, u32),
    circle: CircleStyle,
) {
    if colour >> 24 == 0 {
        return;
    }
    let tone = |t: Tone| match t {
        Dark => channels(colour, modifier, false),
        Light => channels(colour, modifier, true),
        Centre => channels(colour, CENTRE_SUB, false),
        Plain => colour,
    };
    let [c, s] = facing;
    let mut put = |[x, y]: [f32; 2], t: Tone| {
        let px = x.mul_add(c, -(y * s)).mul_add(size, at[0]);
        let py = x.mul_add(s, y * c).mul_add(size, at[1]);
        out.push([px, py], tone(t));
    };
    match shape {
        Shape::None => {}
        Shape::Circle => disc(out, at, size, (tone(Dark), tone(Light)), circle),
        Shape::Tear => TEAR.iter().for_each(|&(p, t)| put(p, t)),
        Shape::Quad => QUAD.iter().for_each(|&(p, t)| put(p, t)),
        Shape::Star => {
            let step = std::f32::consts::TAU / f32::from(STAR_TRIANGLES);
            let radius = |k: u16| {
                if k.is_multiple_of(2) {
                    STAR_SMALL
                } else {
                    STAR_BIG
                }
            };
            for i in 0..STAR_TRIANGLES {
                let j = i.saturating_add(1);
                let (a1, a2) = (step * f32::from(i), step * f32::from(j));
                put([a1.cos() * radius(i), a1.sin() * radius(i)], Plain);
                put([a2.cos() * radius(j), a2.sin() * radius(j)], Plain);
                put([0.0, 0.0], Centre);
            }
        }
    }
}

/// The circle's segment count for `radius` game units.
#[must_use]
pub fn segments(radius: f32) -> u16 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 8..=64 first"
    )]
    let n = (radius * SEGMENTS_PER_UNIT)
        .trunc()
        .clamp(f32::from(MIN_SEGMENTS), f32::from(MAX_SEGMENTS)) as u16;
    n
}

/// The filled disc or the ring.
fn disc(out: &mut Triangles, at: [f32; 2], radius: f32, (dark, light): (u32, u32), c: CircleStyle) {
    let n = segments(radius);
    let inner = if c.filled {
        0.0
    } else {
        (radius - c.line_thickness).max(0.0)
    };
    let point = |angle: f32, r: f32| [angle.cos().mul_add(r, at[0]), angle.sin().mul_add(r, at[1])];
    let step = std::f32::consts::TAU / f32::from(n);
    for i in 0..n {
        let (a1, a2) = (step * f32::from(i), step * f32::from(i.saturating_add(1)));
        let (o1, o2) = (point(a1, radius), point(a2, radius));
        if c.filled {
            out.push(o1, dark);
            out.push(o2, dark);
            out.push(at, light);
            continue;
        }
        let (i1, i2) = (point(a1, inner), point(a2, inner));
        out.push(o1, dark);
        out.push(o2, dark);
        out.push(i2, light);
        out.push(o1, dark);
        out.push(i2, light);
        out.push(i1, light);
    }
}

#[cfg(test)]
mod tests;
