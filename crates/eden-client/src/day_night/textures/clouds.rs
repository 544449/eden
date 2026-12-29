//! The two cloud sheets: seven cloud families drawn from layered, repeating noise.
//!
//! Source: GWToolbox++ `Windows/GwForever/SkyTextures.cpp`, `Clouds` (MIT).

#![allow(
    clippy::approx_constant,
    reason = "the source's four digits of the diagonal"
)]

use std::f32::consts::TAU;

use super::{Image, lerp, pack, scramble, square, to_unit, wrap};

/// The eight gradient directions.
const DIRECTIONS: [[f32; 2]; 8] = [
    [1.0, 0.0],
    [0.7071, 0.7071],
    [0.0, 1.0],
    [-0.7071, 0.7071],
    [-1.0, 0.0],
    [-0.7071, -0.7071],
    [0.0, -1.0],
    [0.7071, -0.7071],
];

fn random(x: i32, y: i32, period: i32, seed: u32) -> f32 {
    to_unit(scramble(
        (wrap(x, period) as u32)
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add((wrap(y, period) as u32).wrapping_mul(0x85eb_ca6b))
            .wrapping_add(seed.wrapping_mul(0x27d4_eb2d)),
    ))
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// A point on a noise lattice: its cell, and itself in cells.
struct Cell {
    i: i32,
    j: i32,
    x: f32,
    y: f32,
}

impl Cell {
    fn at(u: f32, v: f32, period: i32) -> Self {
        let (x, y) = (u * period as f32, v * period as f32);
        Self {
            i: x.floor() as i32,
            j: y.floor() as i32,
            x,
            y,
        }
    }

    /// The cell's four corner values blended at the point.
    fn interpolate(&self, corner: impl Fn(i32, i32) -> f32) -> f32 {
        let s = fade(self.x - self.i as f32);
        let t = fade(self.y - self.j as f32);
        lerp(
            lerp(corner(0, 0), corner(1, 0), s),
            lerp(corner(0, 1), corner(1, 1), s),
            t,
        )
    }

    /// The cell and its eight neighbours, column by column.
    fn neighbours(&self) -> impl Iterator<Item = (i32, i32)> + use<> {
        let (i, j) = (self.i, self.j);
        (i - 1..=i + 1).flat_map(move |a| (j - 1..=j + 1).map(move |b| (a, b)))
    }
}

fn value_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let cell = Cell::at(u, v, period);
    cell.interpolate(|a, b| random(cell.i + a, cell.j + b, period, seed))
}

fn gradient_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let cell = Cell::at(u, v, period);
    cell.interpolate(|a, b| {
        let k = (8.0 * random(cell.i + a, cell.j + b, period, seed)) as usize;
        let [dx, dy] = DIRECTIONS[k];
        dx * (cell.x - cell.i as f32 - a as f32) + dy * (cell.y - cell.j as f32 - b as f32)
    })
}

/// Value noise in `octaves`, 0 to 1.
fn fbm(u: f32, v: f32, mut period: i32, octaves: u32, seed: u32, decay: f32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for octave in 0..octaves {
        sum += weight * value_noise(u, v, period, seed + octave);
        total += weight;
        period *= 2;
        weight *= decay;
    }
    sum / total
}

/// Gradient noise in `octaves`, around 0.
fn turbulence(u: f32, v: f32, mut period: i32, octaves: u32, seed: u32, decay: f32) -> f32 {
    let (mut sum, mut weight) = (0.0, 1.0);
    for octave in 0..octaves {
        let shift = octave as f32;
        sum += weight * gradient_noise(u + 0.318 * shift, v + 0.073 * shift, period, seed + octave);
        period *= 2;
        weight *= decay;
    }
    sum
}

/// [`turbulence`]'s usual decay.
const DECAY: f32 = 0.585;

/// Rounded heaps, joined softly.
fn bank(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let cell = Cell::at(u, v, period);
    let mut best = -1.0_f32;
    for (a, b) in cell.neighbours() {
        let r = |offset: u32| random(a, b, period, seed + offset);
        let dx = cell.x - a as f32 - 0.15 - 0.70 * r(0);
        let dy = cell.y - b as f32 - 0.15 - 0.70 * r(7);
        let rx = 0.51 + 0.49 * r(2);
        let ry = 0.38 + 0.45 * r(3);
        let dome = 1.0 - (square(dx / rx) + square(dy / ry));
        let bulb = dome.max(0.0).sqrt() * (0.62 + 0.38 * r(1));
        let join = (0.19 - (best - bulb).abs()).max(0.0);
        best = best.max(bulb) + join * join / 0.76;
    }
    best
}

/// Cauliflower edges: the distance to scattered points, joined softly.
fn billow(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let cell = Cell::at(u, v, period);
    let mut best = 1.2_f32;
    for (a, b) in cell.neighbours() {
        let r = |offset: u32| random(a, b, period, seed + offset);
        let dx = cell.x - a as f32 - 0.06 - 0.88 * r(0);
        let dy = cell.y - b as f32 - 0.06 - 0.88 * r(7);
        let distance = dx * dx + dy * dy + 0.077 * r(11);
        let join = (0.11 - (best - distance).abs()).max(0.0);
        best = best.min(distance) - join * join * (0.25 / 0.11);
    }
    0.505 - best.max(0.0).sqrt()
}

/// The stacked lenses that stand over mountains.
fn mountain_lens(lx: f32, ly: f32) -> f32 {
    let cell = Cell::at(lx, ly, 1);
    let mut lens = 0.0_f32;
    for (m, n) in cell.neighbours() {
        let key = (wrap(m, 4) + 4 * wrap(n, 7)) as u32;
        let r = |seed: u32| random(0, 0, 1, seed + key);
        let dx = (lx - m as f32 - 0.21 - 0.57 * r(277)) / (0.53 + 0.39 * r(411));
        let dy = ly - n as f32 - 0.16 - 0.54 * r(545) + 0.143 * dx * dx;
        let body = 0.89 - 0.64 * (dx * dx + dy * dy * 8.6);
        let top = 0.77 - 0.57 * (dx * dx * 1.52 + square(dy + 0.247) * 25.0);
        let rim = 0.65 - 0.46 * (dx * dx * 1.14 + square(dy - 0.238) * 49.0);
        lens = lens.max(body).max(top).max(rim);
    }
    lens
}

/// One RGBA texel of the first sheet, or of the `variants`.
#[allow(
    clippy::too_many_lines,
    reason = "one recipe: every family mixes the same shared layers"
)]
fn texel(u: f32, v: f32, variants: bool) -> [u8; 4] {
    let wx = fbm(u, v, 4, 6, 7, 0.55) - 0.5;
    let wy = fbm(u, v, 4, 6, 19, 0.55) - 0.5;
    let x = u + 0.155 * wx + 0.045 * wy;
    let y = v + 0.138 * wy - 0.042 * wx;
    let macro_ = fbm(x, y, 5, 4, 61, 0.49) - 0.5;
    let mid = fbm(x, y, 10, 5, 85, 0.51) - 0.5;
    let air = fbm(u, v, 3, 4, 146, 0.49) - 0.5;
    let flow_x = turbulence(u, v, 8, 6, 913, DECAY);
    let flow_y = turbulence(u, v, 8, 6, 712, DECAY);
    let w = x + 0.037 * flow_x;
    let h = y + 0.037 * flow_y;
    let rag = turbulence(w, h, 31, 5, 71, 0.65);
    let rim = turbulence(w, h, 73, 4, 43, 0.62);
    let billow_mid = billow(w, h, 40, 204);
    let roil = 0.203 * billow(w, h, 18, 532)
        + 0.149 * billow_mid
        + 0.096 * billow(w + 0.004 * rag, h + 0.005 * rim, 96, 855)
        + 0.091 * rag
        + 0.059 * rim;
    let locality = turbulence(w, h, 7, 5, 24, DECAY);
    let hook =
        v + 0.115 * wy + 0.051 * wx + 0.026 * (TAU * (u * 2.0 + wy * 0.61)).sin() + 0.011 * flow_y;
    let fibre = turbulence(u + 0.032 * flow_x, hook * 13.0, 16, 3, 436, 0.54);
    let shear = turbulence(u + 0.08 * wx, hook * 3.0, 5, 5, 665, 0.56);

    if !variants {
        let density = 0.49
            + 0.79 * macro_
            + 0.30 * (bank(x, y, 6, 31) - 0.59)
            + 0.21 * air
            + 0.30 * mid
            + 0.16 * locality;
        let cumulus = density + roil + 0.128 * (bank(x, y, 13, 16) - 0.565);
        let stroke = turbulence(u + 0.038 * flow_x, hook * 10.0, 7, 4, 415, 0.56);
        let cirrus = 0.422
            + 0.68 * air
            + 0.52 * macro_
            + 0.256 * shear
            + 0.168 * locality
            + 0.173 * stroke
            + 0.127 * fibre
            + 0.085 * rag;
        let sheet = turbulence(u + 0.09 * wx, 2.0 * v + 0.12 * wy, 4, 6, 938, 0.53);
        let altostratus = 0.570
            + 0.32 * air
            + 0.227 * sheet
            + 0.190 * mid
            + 0.085 * shear
            + 0.059 * rag
            + 0.026 * rim;
        return [cumulus, altostratus, cirrus, air + 0.5].map(pack);
    }
    let ragged = turbulence(w + 0.05 * wy, 2.0 * h + 0.071 * wx, 6, 6, 173, 0.61);
    let stratus = 0.618
        + 0.59 * air
        + 0.30 * ragged
        + 0.23 * mid
        + 0.117 * locality
        + 0.071 * rag
        + 0.036 * rim
        + 0.055 * billow_mid;
    let wave = v + 0.052 * wy + 0.019 * flow_y + 0.014 * (TAU * (u * 3.0 + 0.4 * wx)).sin();
    let row = 0.5 * (TAU * (wave * 18.0 + 0.40 * wx)).cos();
    let flock = billow(u + 0.071 * wx + 0.015 * flow_x, wave, 29, 137);
    let altocumulus = 0.46
        + 0.47 * flock
        + 0.57 * macro_
        + 0.41 * air
        + 0.105 * row
        + 0.16 * mid
        + 0.63 * roil
        + 0.129 * locality;
    let lens = mountain_lens(
        (u + 0.051 * wx + 0.008 * flow_x) * 4.0,
        (v + 0.048 * wy + 0.006 * flow_y) * 7.0,
    );
    let lenticular = 0.231
        + 0.553 * lens
        + 0.41 * air
        + 0.100 * shear
        + 0.053 * rag
        + 0.024 * fibre
        + 0.025 * rim
        + 0.106 * locality;
    let tower = bank(x - 0.057 * wy, y + 0.043 * wx, 4, 311) - 0.59;
    let cap = bank(x + wx * 0.042, y + wy * 0.021, 11, 371) - 0.586;
    let cumulonimbus = 0.602
        + 0.86 * macro_
        + 0.56 * tower
        + 0.32 * cap
        + 0.39 * mid
        + 0.142 * locality
        + 0.93 * roil;
    [stratus, altocumulus, lenticular, cumulonimbus].map(pack)
}

/// Fills `image` with the first sheet, or with the `variants`.
pub(super) fn bake(image: &mut Image, variants: bool) {
    let (width, height) = (image.width as f32, image.height as f32);
    for (j, row) in image.rgba.chunks_exact_mut(4 * image.width).enumerate() {
        let v = (j as f32 + 0.5) / height;
        for (i, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            out.copy_from_slice(&texel((i as f32 + 0.5) / width, v, variants));
        }
    }
}
