//! The northern lights: two curtains around the horizon, each with its low
//! and its high glow in a channel of its own.
//!
//! Source: GWToolbox++ `Windows/GwForever/SkyTextures.cpp`, `Aurora` (MIT).

use std::f32::consts::TAU;

use super::{Image, lerp, pack, scramble, square, to_unit, wrap};

/// Value noise around the horizon, 0 to 1.
fn noise(u: f32, period: i32, seed: u32) -> f32 {
    let random = |i: i32| {
        to_unit(scramble(
            (wrap(i, period) as u32)
                .wrapping_mul(0x9e37_79b9)
                .wrapping_add(seed.wrapping_mul(0x85eb_ca6b)),
        ))
    };
    let s = u * period as f32;
    let i = s.floor() as i32;
    let t = s - i as f32;
    lerp(random(i), random(i + 1), t * t * (3.0 - 2.0 * t))
}

/// One curtain: `far` in blue and alpha, the near one in red and green.
fn bake_curtain(image: &mut Image, far: bool) {
    let (width, height) = (image.width, image.height);
    let (columns, rows) = (width as f32, height as f32);
    let column = |k: i32| k as usize & (width - 1);
    let strands = 4 * width;
    let mut lower = vec![0.0_f32; width * height];
    let mut upper = lower.clone();
    let (layer, seed, floor) = if far {
        (1.0, 614, 0.394)
    } else {
        (0.0, 29, 0.218)
    };
    for strand in 0..strands {
        let u = (strand as f32 + 0.5) / strands as f32;
        let angle = u * TAU;
        let fold = angle * 8.0 + 3.9 * noise(u, 9, seed + 7) + 1.2 * (angle * 3.0 + 2.0).sin();
        let x = u
            + 0.015 * fold.sin()
            + 0.0058 * (fold * 2.0 + 2.0).sin()
            + 0.0017 * (51.0 * angle).sin();
        let base = floor
            + 0.092 * (angle * 3.0 + 0.4 + 3.0 * layer).sin()
            + 0.061 * (angle * 5.0 + layer).cos()
            + 0.047 * fold.cos()
            + 0.017 * (fold * 2.0 + 3.0).sin()
            + 0.014 * (noise(u, 76, seed + 1) - 0.5);
        let extent = 0.12 + 0.169 * noise(u, 11, seed + 2) + 0.052 * noise(u, 53, seed + 3);
        let light = (0.15 + 0.98 * noise(u, 7, seed + 14)) * (0.52 + 0.59 * noise(u, 24, seed + 8));
        let rays = 0.18
            + 0.49 * noise(u, 427, seed + 4)
            + 0.48 * noise(u, 982, seed + 11)
            + 0.34 * noise(u, 191, seed + 9);
        let lean = 0.040 * (angle * 2.0 + layer * 2.0).sin() + 0.009 * fold.cos();
        let first = ((base - 0.095) * rows).max(0.0) as usize;
        let last = height.min(((base + extent * 1.7) * rows).max(0.0) as usize + 1);
        for j in first..last {
            let h = (j as f32 + 0.5) / rows;
            let t = (h - base) / extent;
            let hot = (-square((t - 0.155) * 2.87)).exp() * (1.0 + 6.6 * t).clamp(0.0, 1.0);
            let trail = (-square((t - 0.578) * 2.35)).exp() * ((t + 0.03) * 4.2).clamp(0.0, 1.0);
            let position = (x + lean * (h - base)) * columns - 0.5;
            let blur = 0.86 + t.clamp(0.0, 1.0) * 1.6;
            let center = position.floor() as i32;
            for k in center - 5..=center + 5 {
                let weight = (-0.5 * square((k as f32 - position) / blur)).exp()
                    * (0.1 / blur)
                    * light
                    * rays;
                let index = j * width + column(k);
                lower[index] += weight * (hot + 0.17 * trail);
                upper[index] += weight * trail;
            }
        }
    }
    let expose = |value: f32| pack(1.0 - (-value).exp());
    let (low, high) = if far { (2, 3) } else { (0, 1) };
    for y in 0..height {
        for x in 0..width {
            let mut halo = 0.0;
            for n in -5..=5 {
                let row = (y as i32 + n * 4).clamp(0, height as i32 - 1) as usize * width;
                for m in -3..=3 {
                    halo += lower[row + column(x as i32 + 4 * m)];
                }
            }
            halo /= 77.0;
            let index = y * width + x;
            image.rgba[4 * index + low] = expose(1.38 * lower[index] + 0.55 * halo);
            image.rgba[4 * index + high] = expose(1.25 * upper[index] + 0.12 * halo);
        }
    }
}

/// Fills `image`, whose width is a power of two.
pub(super) fn bake(image: &mut Image) {
    bake_curtain(image, false);
    bake_curtain(image, true);
}
