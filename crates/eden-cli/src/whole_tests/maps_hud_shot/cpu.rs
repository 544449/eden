//! A CPU stand-in for the UI pass, for machines without a GPU: nearest
//! sampling, clamped, the eight game blends on straight colours.

use std::collections::BTreeMap;

use eden_ui::game::{Blend, GameFrame};
use egui::epaint::TextureId;

use crate::ui_demo::GameScene;

/// Uploaded textures by id, kept across shots (an upload comes once).
pub(crate) type Textures = BTreeMap<u64, ([u32; 2], std::sync::Arc<[u8]>)>;

/// Frames of `scene` until its client strings have landed (at most 2 s,
/// as `crate::ui_shot`'s settle: without the landing, every title and
/// label stays a pending blank and the raster shows no text), keeping
/// every frame's uploads, then the raster as a PNG.
pub(crate) fn shoot(scene: &mut GameScene, textures: &mut Textures, size: [u32; 2]) -> Vec<u8> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut frames = 0u32;
    let gw = loop {
        scene.land_strings();
        scene.after_input();
        let gw = scene.frame();
        for u in gw.uploads.iter().filter(|u| u.patch.is_none()) {
            textures.insert(u.tex.0, (u.size, u.rgba.clone()));
        }
        frames += 1;
        // At least three frames (the art registers on the second).
        let settled = frames >= 3 && scene.strings_settled();
        if settled || std::time::Instant::now() >= deadline {
            break gw;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let pixels = raster(&gw, textures, size);
    LAST.with(|l| l.borrow_mut().clone_from(&pixels));
    eden_render::png::rgba8_to_png(&pixels, size).expect("png")
}

/// The top-right `w × h` of a `size` raster, scaled ×`k` (nearest), as
/// a PNG: the compass up close.
pub(crate) fn top_right(png: &[u8], size: [u32; 2], w: u32, h: u32, k: u32) -> Vec<u8> {
    crop(png, size, [size[0] - w, 0], w, h, k)
}

/// The top-left `w × h`, scaled ×`k`.
pub(crate) fn top_left(png: &[u8], size: [u32; 2], w: u32, h: u32, k: u32) -> Vec<u8> {
    crop(png, size, [0, 0], w, h, k)
}

/// The centre `w × h`, scaled ×`k`.
pub(crate) fn centre(png: &[u8], size: [u32; 2], w: u32, h: u32, k: u32) -> Vec<u8> {
    crop(png, size, [(size[0] - w) / 2, (size[1] - h) / 2], w, h, k)
}

fn crop(png: &[u8], size: [u32; 2], at: [u32; 2], w: u32, h: u32, k: u32) -> Vec<u8> {
    let full = image_rgba(png, size);
    let mut out = Vec::with_capacity((w * h * k * k * 4) as usize);
    for y in 0..h * k {
        for x in 0..w * k {
            let sx = at[0] + x / k;
            let sy = at[1] + y / k;
            let i = ((sy * size[0] + sx) * 4) as usize;
            out.extend_from_slice(&full[i..i + 4]);
        }
    }
    eden_render::png::rgba8_to_png(&out, [w * k, h * k]).expect("png")
}

/// The raster behind [`shoot`]'s PNG, kept beside it.
fn image_rgba(_png: &[u8], _size: [u32; 2]) -> Vec<u8> {
    LAST.with(|l| l.borrow().clone())
}

thread_local! {
    static LAST: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The frame's draws over a dark clear.
pub(crate) fn raster(gw: &GameFrame, textures: &Textures, size: [u32; 2]) -> Vec<u8> {
    let [w, h] = size;
    let mut px = vec![[0.08_f32, 0.08, 0.09]; (w * h) as usize];
    for draw in &gw.draws {
        let TextureId::User(id) = draw.mesh.texture_id else {
            continue;
        };
        let Some((tsize, rgba)) = textures.get(&id) else {
            continue;
        };
        let clip = draw.clip;
        for tri in draw.mesh.indices.as_chunks::<3>().0 {
            let v = [0, 1, 2].map(|k| draw.mesh.vertices[tri[k] as usize]);
            let (x0, x1) = (
                v.iter()
                    .map(|p| p.pos.x)
                    .fold(f32::MAX, f32::min)
                    .max(clip.x),
                v.iter()
                    .map(|p| p.pos.x)
                    .fold(f32::MIN, f32::max)
                    .min(clip.x + clip.w)
                    .min(w as f32),
            );
            let (y0, y1) = (
                v.iter()
                    .map(|p| p.pos.y)
                    .fold(f32::MAX, f32::min)
                    .max(clip.y),
                v.iter()
                    .map(|p| p.pos.y)
                    .fold(f32::MIN, f32::max)
                    .min(clip.y + clip.h)
                    .min(h as f32),
            );
            let area = edge(v[0].pos, v[1].pos, v[2].pos);
            if area.abs() < 1e-6 {
                continue;
            }
            for y in (y0.max(0.0).floor() as u32)..(y1.ceil().max(0.0) as u32).min(h) {
                for x in (x0.max(0.0).floor() as u32)..(x1.ceil().max(0.0) as u32).min(w) {
                    let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let b0 = edge(v[1].pos, v[2].pos, p) / area;
                    let b1 = edge(v[2].pos, v[0].pos, p) / area;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let u = b0 * v[0].uv.x + b1 * v[1].uv.x + b2 * v[2].uv.x;
                    let t = b0 * v[0].uv.y + b1 * v[1].uv.y + b2 * v[2].uv.y;
                    let tx = sample(*tsize, rgba, u, t);
                    let [c0, c1, c2] = [0, 1, 2].map(|i| v[i].color.to_array());
                    let c = [0, 1, 2, 3].map(|k| {
                        b0 * f32::from(c0[k]) + b1 * f32::from(c1[k]) + b2 * f32::from(c2[k])
                    });
                    let src: [f32; 4] = [0, 1, 2, 3].map(|k| tx[k] * c[k] / 255.0);
                    let dst = &mut px[(y * w + x) as usize];
                    blend(draw.blend, src, dst);
                }
            }
        }
    }
    px.iter()
        .flat_map(|c| {
            let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            [r, g, b, 255]
        })
        .collect()
}

fn edge(a: egui::Pos2, b: egui::Pos2, p: egui::Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

fn sample(size: [u32; 2], rgba: &[u8], u: f32, v: f32) -> [f32; 4] {
    let x = ((u * size[0] as f32) as i64).clamp(0, i64::from(size[0]) - 1) as usize;
    let y = ((v * size[1] as f32) as i64).clamp(0, i64::from(size[1]) - 1) as usize;
    let i = (y * size[0] as usize + x) * 4;
    [0, 1, 2, 3].map(|k| f32::from(rgba.get(i + k).copied().unwrap_or(0)) / 255.0)
}

fn blend(mode: Blend, s: [f32; 4], d: &mut [f32; 3]) {
    let a = s[3];
    for k in 0..3 {
        d[k] = match mode {
            Blend::Opaque => s[k],
            Blend::CutOut if a >= 0.5 => s[k],
            Blend::CutOutInverse if a < 0.5 => s[k],
            Blend::CutOut | Blend::CutOutInverse => d[k],
            Blend::Add => d[k] + s[k],
            Blend::AddAlpha => d[k] + s[k] * a,
            Blend::Alpha => s[k] * a + d[k] * (1.0 - a),
            Blend::Multiply => d[k] * s[k],
            Blend::Mod2x => 2.0 * d[k] * s[k],
            Blend::Darken => d[k] * (1.0 - s[k]),
        };
    }
}
