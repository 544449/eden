//! The carousel's models and camera: the parameters, the spline and its camera, each card's pose,
//! frame geoset, specular layer, face quad and selection glow, all posed and projected on the CPU.
//! The rules and the divergences are listed in [`super`].

use eden_client::ui_card_mesh::CardFrameMesh;
use egui::epaint::{Mesh, Pos2, Vertex};

use super::super::TextureRef;
use super::super::scale::{Rect, UiScale, Unit};
use super::super::skin;
use super::{
    BONE_INSET, CARD_INNER, EYE_Z, FACE_Z, GLOW_Z, SELECTION_BAND, SPECULAR_SIZE, idx_f32,
};

/// The carousel's parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardSelectParams {
    /// Card width and height, spline (world) units.
    pub card: [f32; 2],
    /// Spline depth at the ends and the depth the middle reaches; `z = depth0 +
    /// s·(depth1 − depth0)·sin a`.
    pub depth: [f32; 2],
    /// The card-pixel divisor.
    pub divisor: f32,
    /// `visibleCards`.
    pub visible: usize,
}

impl CardSelectParams {
    /// The character-select ring.
    pub const RING: Self = Self {
        card: [0.4, 0.4],
        depth: [0.0, 1.0],
        divisor: 1.0,
        visible: 8,
    };
    /// The character-type picker, `{0.6, 0.6, −0.2, 0, 1, 4}`.
    pub const TYPE_PICKER: Self = Self {
        card: [0.6, 0.6],
        depth: [-0.2, 0.0],
        divisor: 1.0,
        visible: 4,
    };

    /// The face's half extents, world units.
    pub fn face_half(&self) -> [f32; 2] {
        self.card.map(|c| c * CARD_INNER * 0.5)
    }
}

/// The light the frame is lit by: the pregame backdrop's one directional light. Per vertex
/// `D = sat(ambient + diffuse · max(0, n · −dir))`, drawn as `sat(2 · texel · D)`.
///
/// **Under Ch4 (the demo's backdrop) the frames are a dim grey-blue plus the
/// specular. That is the client's look.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameLight {
    /// Ambient, RGB 0–1.
    pub ambient: [f32; 3],
    /// Diffuse, RGB 0–1.
    pub diffuse: [f32; 3],
    /// The direction the light TRAVELS, carousel world space. Normalised in use.
    pub dir: [f32; 3],
}

impl FrameLight {
    /// Ch1.
    pub const CH1: Self = Self {
        ambient: [0.3843, 0.3843, 0.4392],
        diffuse: [0.2844, 0.2232, 0.1823],
        dir: [0.6879, -0.7123, 0.1392],
    };
    /// Ch2.
    pub const CH2: Self = Self {
        ambient: [0.3843, 0.3843, 0.4392],
        diffuse: [0.8196, 0.6431, 0.5255],
        dir: [-0.4706, 0.8763, 0.1030],
    };
    /// Ch3 (Ch4's direction).
    pub const CH3: Self = Self {
        ambient: [0.1153, 0.0612, 0.1035],
        diffuse: [0.7686, 0.6902, 0.6588],
        dir: [0.5195, 0.8091, 0.2747],
    };
    /// Ch4.
    pub const CH4: Self = Self {
        ambient: [0.0714, 0.1057, 0.1359],
        diffuse: [0.2510, 0.2290, 0.2196],
        dir: [0.5195, 0.8091, 0.2747],
    };

    /// The light of the backdrop chapter with pregame pref value `pref`
    /// (0 = Ch1 … 3 = Ch4; larger saturates to Ch4, as the backdrop does).
    pub fn for_chapter_pref(pref: u32) -> Self {
        match pref {
            0 => Self::CH1,
            1 => Self::CH2,
            2 => Self::CH3,
            _ => Self::CH4,
        }
    }
}

/// What the carousel did, besides the [`Notify`](crate::game::Notify) it returns. Indices, never
/// names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingEvent {
    /// The player selected a card (press, drag, key). For a hollow card
    /// ([`super::CardSelect::set_hollow_from`]) the carousel is left with no
    /// selection.
    Selected(usize),
    /// The player double-clicked a card.
    Activated(usize),
}

/// Where one card is drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPlace {
    /// The card index.
    pub index: usize,
    /// Its spline parameter, `0 ..= 1`.
    pub t: f32,
    /// The card, frame included, absolute frame units.
    pub rect: Rect,
    /// The face, absolute frame units.
    pub face: Rect,
    /// Distance from the eye (paint order: far first).
    pub depth: f32,
    /// The selected card.
    pub selected: bool,
    /// The card's 3D pose, for its models.
    pub pose: CardPose,
}

/// A card's world transform (the basis from the spline tangent, then the flip's rotation about card
/// `x`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPose {
    /// The spline position.
    pub pos: [f32; 3],
    /// Card `x`: the normalised tangent (`(1, 0, 0)` when it is ~0).
    pub right: [f32; 3],
    /// Card `y`: `back × right`.
    pub up: [f32; 3],
    /// Card `z`, away from the eye: `(−right.z, 0, right.x)`, normalised.
    pub back: [f32; 3],
    /// The card's scale spring.
    pub scale: f32,
    /// The flip-in turn about card `x`, `(flip − 1) · π/2`.
    pub turn: f32,
}

impl CardPose {
    /// The pose at spline `pos` / `tan` with `scale` and `flip` (0 … 1).
    pub fn new(pos: [f32; 3], tan: [f32; 3], scale: f32, flip: f32) -> Self {
        let norm = |v: [f32; 3]| {
            let len2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            (len2 >= 1e-8).then(|| v.map(|c| c / len2.sqrt()))
        };
        let right = norm(tan).unwrap_or([1.0, 0.0, 0.0]);
        let back = norm([-right[2], 0.0, right[0]]).unwrap_or([0.0, 0.0, 1.0]);
        let up = [
            back[1] * right[2] - back[2] * right[1],
            back[2] * right[0] - back[0] * right[2],
            back[0] * right[1] - back[1] * right[0],
        ];
        Self {
            pos,
            right,
            up,
            back,
            scale,
            turn: (flip.clamp(0.0, 1.0) - 1.0) * std::f32::consts::FRAC_PI_2,
        }
    }

    /// Card-space `v` in world space: a point (scaled, moved to `pos`) or a
    /// direction.
    pub fn apply(&self, v: [f32; 3], point: bool) -> [f32; 3] {
        let (sin, cos) = self.turn.sin_cos();
        let turned = [v[0], v[1] * cos - v[2] * sin, v[1] * sin + v[2] * cos];
        let (size, base) = if point {
            (self.scale, self.pos)
        } else {
            (1.0, [0.0; 3])
        };
        [0, 1, 2].map(|i| {
            let axis = |a: [f32; 3]| a.get(i).copied().unwrap_or(0.0);
            let along = axis(self.right) * turned[0]
                + axis(self.up) * turned[1]
                + axis(self.back) * turned[2];
            axis(base) + size * along
        })
    }
}

/// World point `w` in `frame` (absolute units), seen by the carousel's camera.
pub(crate) fn project_point(frame: Rect, camera: &SelectCamera, w: [f32; 3]) -> [f32; 2] {
    let half_w = frame.w * 0.5;
    let k = half_w / ((w[2] - EYE_Z).max(1e-3) * camera.tan_half);
    [
        frame.x + half_w + w[0] * k,
        frame.y + frame.h * 0.5 - w[1] * k,
    ]
}

/// Eden's parametric stand-in for the client's frame geoset, used when no
/// exe gave the real one ([`super::CardSelect::set_frame_mesh`]).
/// **Deviation:** Eden-authored geometry fitted to the geoset's extents: a
/// rounded rim from the ±0.1946 outline (`z = 0`) up to a crest (±0.186, `z =
/// −0.019`) and down to the inner wall (±0.1784, `z = −0.0087`). Its sides sag
/// 0.004 at their middle, and its inner corners (radius 0.03) cover the face's
/// corners. Normals are in the stored convention (y and z swapped).
pub fn parametric_frame() -> CardFrameMesh {
    /// `(half size, corner radius, side sag, z, outward normal xy, normal z)`
    /// per loop, outside in.
    const LOOPS: [(f32, f32, f32, f32, f32, f32); 3] = [
        (0.1946, 0.02, 0.004, 0.0, 0.8, -0.6),
        (0.186, 0.024, 0.004, -0.019, 0.0, -1.0),
        (0.1784, 0.03, 0.002, -0.0087, -0.6, -0.8),
    ];
    const ARC: usize = 6;
    /// `ARC − 1`, the arc's steps.
    const ARC_SPAN: f32 = 5.0;
    const SIDE: usize = 4;
    /// Points per loop: four arcs and four sides' inner points.
    const PER_LOOP: u16 = 36;
    let mut vertices = Vec::new();
    for (half, radius, sag, z, out_xy, out_z) in LOOPS {
        let centre = half - radius;
        for corner in 0..4 {
            // Corners anticlockwise from top-right; each is an arc, then its
            // side to the next corner.
            let base = idx_f32(corner) * std::f32::consts::FRAC_PI_2;
            let sign = |a: f32| [a.cos().signum(), a.sin().signum()];
            let quadrant = sign(base + std::f32::consts::FRAC_PI_4);
            for step in 0..ARC {
                let angle = base + idx_f32(step) / ARC_SPAN * std::f32::consts::FRAC_PI_2;
                let (dy, dx) = angle.sin_cos();
                let at = [
                    quadrant[0] * centre + radius * dx,
                    quadrant[1] * centre + radius * dy,
                ];
                // Stored convention: y and z swapped.
                vertices.push([at[0], at[1], z, dx * out_xy, out_z, dy * out_xy]);
            }
            let next = sign(base + 3.0 * std::f32::consts::FRAC_PI_4);
            let end = |q: [f32; 2]| {
                let a = base + std::f32::consts::FRAC_PI_2;
                [
                    q[0] * centre + radius * a.cos(),
                    q[1] * centre + radius * a.sin(),
                ]
            };
            let (from, to) = (end(quadrant), end(next));
            let (s, c) = (base + std::f32::consts::FRAC_PI_2).sin_cos();
            for k in 1..SIDE {
                let f = idx_f32(k) / idx_f32(SIDE);
                let bow = sag * (std::f32::consts::PI * f).sin();
                let p = [
                    from[0] + (to[0] - from[0]) * f - c * bow,
                    from[1] + (to[1] - from[1]) * f - s * bow,
                ];
                vertices.push([p[0], p[1], z, c * out_xy, out_z, s * out_xy]);
            }
        }
    }
    let mut indices = Vec::new();
    for outer in 0..2_u16 {
        let inner = outer.saturating_add(1);
        for point in 0..PER_LOOP {
            let at = |ring: u16, i: u16| {
                ring.saturating_mul(PER_LOOP)
                    .saturating_add(i.checked_rem(PER_LOOP).unwrap_or(0))
            };
            let after = point.saturating_add(1);
            let (o0, o1) = (at(outer, point), at(outer, after));
            let (i0, i1) = (at(inner, point), at(inner, after));
            // Wound like the geoset: `(b − a) × (c − a)` points out.
            indices.extend([o0, i1, o1, o0, i0, i1]);
        }
    }
    CardFrameMesh::from_parts(vertices, indices).unwrap_or_default()
}

/// A frame vertex's normal in card space: the stored one, normalised. Its y
/// and z are swapped against the positions' axes, and the client uses it as stored
/// (the geoset). Eden lights a back face one-sided.
pub(crate) fn frame_normal(v: &[f32; 6]) -> [f32; 3] {
    let n = [v[3], v[4], v[5]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-6 {
        n.map(|c| c / len)
    } else {
        [0.0, 0.0, -1.0]
    }
}

/// The frame's per-vertex colour for a world normal `n` under `light`:
/// `sat(2 · texel · D)` ([`FrameLight`]).
pub(crate) fn frame_lit(normal: [f32; 3], texel: [u8; 3], light: &FrameLight) -> [u8; 4] {
    let len = dot(light.dir, light.dir).sqrt();
    let facing = if len > 1e-6 {
        (-dot(normal, light.dir) / len).max(0.0)
    } else {
        0.0
    };
    let mut out = [255_u8; 4];
    let terms = light.ambient.iter().zip(light.diffuse).zip(texel);
    for (channel, ((ambient, diffuse), texel)) in out.iter_mut().zip(terms) {
        let light = (ambient + diffuse * facing).min(1.0);
        let value = (2.0 * f32::from(texel) / 255.0 * light).clamp(0.0, 1.0) * 255.0;
        *channel = unit_byte(value);
    }
    out
}

/// `value` (already `0 ..= 255`) as a byte, rounded.
pub(super) fn unit_byte(value: f32) -> u8 {
    // 0 ..= 255 after the clamp.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "see above"
    )]
    let byte = value.clamp(0.0, 255.0).round() as u8;
    byte
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The specular texture, the frame's second layer: RGBA rows, top down, of an opaque grey blob
/// `floor(200 · max(0, 1 − r)²)`, `r` the length of `(x / 32 − 0.5, y / 32 − 0.5) · 2`. Generated,
/// as the client does; no game bytes.
pub fn specular_texture() -> Vec<u8> {
    let n = f32::from(SPECULAR_SIZE);
    let mut out = Vec::with_capacity(usize::from(SPECULAR_SIZE).pow(2).saturating_mul(4));
    for y in 0..SPECULAR_SIZE {
        let fy = f32::from(y) / n - 0.5;
        let fy = fy + fy;
        let fy2 = fy * fy;
        for x in 0..SPECULAR_SIZE {
            let fx = f32::from(x) / n - 0.5;
            let fx = fx + fx;
            let v = (1.0 - (fx * fx + fy2).sqrt()).max(0.0);
            // 0 ..= 200 after the clamp.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "see above"
            )]
            let grey = (v * v * 200.0).floor() as u8;
            out.extend([grey, grey, grey, 255]);
        }
    }
    out
}

/// A frame vertex's bone offset, card space (bone `b` is the translation to the face rect's corner
/// moved [`BONE_INSET`] inward; group `g` uses bone `g`), for a face of half extents `h`. Group 0
/// is the `(−x, +y)` corner, 1 `(+x, +y)`, 2 `(−x, −y)`, 3 `(+x, −y)`. A mesh without groups (the
/// parametric frame) moves each vertex by the sign of its position.
pub(crate) fn bone_offset(group: Option<u8>, at: [f32; 2], h: [f32; 2]) -> [f32; 2] {
    let (x0, y0, x1, y1) = (-h[0], -h[1], h[0], h[1]);
    match group {
        Some(0) => [x0 + BONE_INSET, y1 - BONE_INSET],
        Some(1) => [x1 - BONE_INSET, y1 - BONE_INSET],
        Some(2) => [x0 + BONE_INSET, y0 + BONE_INSET],
        Some(_) => [x1 - BONE_INSET, y0 + BONE_INSET],
        None => {
            let sign = |c: f32| if c == 0.0 { 0.0 } else { c.signum() };
            [
                sign(at[0]) * (h[0] - BONE_INSET),
                sign(at[1]) * (h[1] - BONE_INSET),
            ]
        }
    }
}

/// The specular layer's texture coordinate for a vertex at world `at` with
/// world normal `n`: the eye vector reflected about the normal, view space,
/// then `Translate(0.5, 0.5) · Scale(0.5, −0.5)`.
pub(crate) fn specular_uv(at: [f32; 3], n: [f32; 3]) -> [f32; 2] {
    let to_eye = [-at[0], -at[1], EYE_Z - at[2]];
    let len = dot(to_eye, to_eye).sqrt();
    let e = if len > 1e-6 {
        to_eye.map(|c| c / len)
    } else {
        [0.0, 0.0, -1.0]
    };
    let twice = 2.0 * dot(n, e);
    let r = [twice * n[0] - e[0], twice * n[1] - e[1]];
    [0.5 * r[0] + 0.5, -0.5 * r[1] + 0.5]
}

/// A card's frame geoset through its pose: per vertex the device position,
/// world normal and specular `uv`, and every triangle in three paint parts
/// (see [`frame_meshes`]), each far from the eye first.
pub(crate) struct FrameGeometry {
    pub(crate) device: Vec<Pos2>,
    pub(crate) normals: Vec<[f32; 3]>,
    pub(crate) specular: Vec<Pos2>,
    pub(crate) parts: [Vec<u32>; 3],
}

/// The frame mesh of a card as three meshes in paint order: behind the face ([`FACE_Z`]), between
/// the face and the glow ([`GLOW_Z`]), and in front of the glow. No triangle is culled: the client
/// draws both sides and depth-tests per pixel. Divergence: Eden paints each part's triangles far
/// first by the eye distance of their centres.
pub(crate) fn frame_meshes(
    geometry: &FrameGeometry,
    texel: [u8; 3],
    light: &FrameLight,
    tex: TextureRef,
) -> [Mesh; 3] {
    let vertices: Vec<Vertex> = geometry
        .device
        .iter()
        .zip(&geometry.normals)
        .map(|(&pos, n)| Vertex {
            pos,
            uv: Pos2::new(0.5, 0.5),
            color: skin::colour32(frame_lit(*n, texel, light)),
        })
        .collect();
    parts_meshes(&geometry.parts, &vertices, tex)
}

/// The frame's second layer over the same three parts: [`specular_texture`]
/// at [`specular_uv`], white, for an additive pass after each lit part.
/// Divergence: two triangles of one part that overlap on screen both add their
/// specular where the client adds only the front one's.
pub(crate) fn specular_meshes(geometry: &FrameGeometry, tex: TextureRef) -> [Mesh; 3] {
    let white = skin::colour32([255; 4]);
    let vertices: Vec<Vertex> = geometry
        .device
        .iter()
        .zip(&geometry.specular)
        .map(|(&pos, &uv)| Vertex {
            pos,
            uv,
            color: white,
        })
        .collect();
    parts_meshes(&geometry.parts, &vertices, tex)
}

fn parts_meshes(parts: &[Vec<u32>; 3], vertices: &[Vertex], tex: TextureRef) -> [Mesh; 3] {
    parts.clone().map(|indices| {
        let mut mesh = Mesh::with_texture(tex.texture_id());
        if !indices.is_empty() {
            mesh.vertices = vertices.to_vec();
            mesh.indices = indices;
        }
        mesh
    })
}

/// [`FrameGeometry`] of card `place` of a carousel whose face half extents
/// are `face_half`.
pub(crate) fn frame_geometry(
    mesh: &CardFrameMesh,
    place: &CardPlace,
    frame: Rect,
    camera: &SelectCamera,
    scale: &UiScale,
) -> FrameGeometry {
    let pose = &place.pose;
    let eye = [0.0, 0.0, EYE_Z];
    let groups = mesh.groups();
    let h = camera.face_half();
    let world: Vec<[f32; 3]> = mesh
        .vertices()
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let off = bone_offset(groups.get(k).copied(), [v[0], v[1]], h);
            pose.apply([v[0] + off[0], v[1] + off[1], v[2]], true)
        })
        .collect();
    let normals: Vec<[f32; 3]> = mesh
        .vertices()
        .iter()
        .map(|v| pose.apply(frame_normal(v), false))
        .collect();
    let specular = world
        .iter()
        .zip(&normals)
        .map(|(w, n)| {
            let [u, v] = specular_uv(*w, *n);
            Pos2::new(u, v)
        })
        .collect();
    let device = world
        .iter()
        .map(|w| {
            let p = project_point(frame, camera, *w);
            let d = scale.to_device(Rect::new(p[0], p[1], 0.0, 0.0));
            Pos2::new(d.x, d.y)
        })
        .collect();
    // No culling: every triangle is drawn, and the eye-distance order below stands in for the depth
    // test.
    let mut parts: [Vec<(f32, [u16; 3])>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for tri in mesh.indices().as_chunks::<3>().0 {
        let &[i0, i1, i2] = tri;
        let centre = [i0, i1, i2].iter().fold([0.0; 3], |acc, &i| {
            let v = world.get(usize::from(i)).copied().unwrap_or([0.0; 3]);
            [acc[0] + v[0], acc[1] + v[1], acc[2] + v[2]]
        });
        let ray = [
            centre[0] / 3.0 - eye[0],
            centre[1] / 3.0 - eye[1],
            centre[2] / 3.0 - eye[2],
        ];
        let distance = dot(ray, ray).sqrt();
        let z = [i0, i1, i2]
            .iter()
            .map(|&i| mesh.vertices().get(usize::from(i)).map_or(0.0, |v| v[2]))
            .sum::<f32>()
            / 3.0;
        let part = if z > FACE_Z {
            0
        } else if z > GLOW_Z {
            1
        } else {
            2
        };
        if let Some(p) = parts.get_mut(part) {
            p.push((distance, [i0, i1, i2]));
        }
    }
    FrameGeometry {
        device,
        normals,
        specular,
        parts: parts.map(|mut tris| {
            tris.sort_by(|x, y| y.0.total_cmp(&x.0));
            tris.iter().flat_map(|(_, t)| t.map(u32::from)).collect()
        }),
    }
}

/// The carousel's camera for a frame of a given size, with the parameters' card and depths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectCamera {
    /// `R`: the spline's width at `z = 0`.
    pub width: f32,
    /// `tan(fov / 2)`.
    pub tan_half: f32,
    /// Frame width / height.
    pub aspect: f32,
    /// The card size.
    pub card: [f32; 2],
    /// The spline depths.
    pub depth: [f32; 2],
}

impl SelectCamera {
    /// The camera for a frame of `size` (frame units).
    pub fn new(size: [Unit; 2], params: &CardSelectParams) -> Self {
        let aspect = if size[0] > 0.0 && size[1] > 0.0 {
            size[0] / size[1]
        } else {
            1.0
        };
        let tall = params.card[1] * 1.2;
        let (width, fov) = if tall < 2.0 / aspect {
            (2.0, 1.308_997)
        } else {
            let w = aspect * tall;
            (w, 2.0 * (w * 0.383_663_5).atan())
        };
        Self {
            width,
            tan_half: (fov * 0.5).tan(),
            aspect,
            card: params.card,
            depth: params.depth,
        }
    }

    /// The half circle's radius: `(R + card width) / 2`.
    pub fn radius(&self) -> f32 {
        self.width * 0.5 + self.card[0] * 0.5
    }

    /// The face's half extents, world units.
    pub fn face_half(&self) -> [f32; 2] {
        self.card.map(|c| c * CARD_INNER * 0.5)
    }
}

/// The spline's points: `count = visibleCards − 1` on a half circle in the `xz` plane, from
/// `x = −r` to `x = +r`, at depth `depth0 + r·(depth1 − depth0)·sin a`.
pub fn spline_points(visible: usize, camera: &SelectCamera) -> Vec<[f32; 3]> {
    let count = visible.saturating_sub(1).max(2);
    let r = camera.radius();
    let [d0, d1] = camera.depth;
    let last = idx_f32(count.saturating_sub(1));
    (0..count)
        .map(|i| {
            let a = idx_f32(i) / last * std::f32::consts::PI;
            [-r * a.cos(), 0.0, d0 + r * (d1 - d0) * a.sin()]
        })
        .collect()
}

/// The spline: position and tangent at `t` (clamped to `0..=1`).
pub fn spline(points: &[[f32; 3]], t: f32) -> ([f32; 3], [f32; 3]) {
    let count = points.len();
    let Some(&first) = points.first() else {
        return ([0.0; 3], [1.0, 0.0, 0.0]);
    };
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let u = t * idx_f32(count.saturating_sub(1));
    // `u` is in `0 ..= count − 1`: the float-to-unsigned floor / Ceil.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "see above"
    )]
    let (i0, i1) = (u.floor() as usize, u.ceil() as usize);
    let last = count.saturating_sub(1);
    let (i0, i1) = (i0.min(last), i1.min(last));
    let prev = i0.saturating_sub(usize::from(i0 != 0));
    let next = if i1.saturating_add(1) >= count {
        i1
    } else {
        i1.saturating_add(1)
    };
    let at = |i: usize| points.get(i).copied().unwrap_or(first);
    let (pp, pa, pb, pn) = (at(prev), at(i0), at(i1), at(next));
    let f = u - idx_f32(i0);
    let mut pos = [0.0; 3];
    let mut tan = [0.0; 3];
    for k in 0..3 {
        let c = |p: [f32; 3]| p.get(k).copied().unwrap_or(0.0);
        let (p0, p1, p2, p3) = (c(pp), c(pa), c(pb), c(pn));
        let c1 = (p2 - p0) * 0.5;
        let c2 = (p0 + p2 + p2) - f32::midpoint(p1 * 5.0, p3);
        let c3 = ((p1 * 3.0 + p3) - p0 - p2 * 3.0) * 0.5;
        if let (Some(o), Some(d)) = (pos.get_mut(k), tan.get_mut(k)) {
            *o = p1 + f * (c1 + f * (c2 + f * c3));
            *d = c1 + f * (c2 + c2 + f * c3 * 3.0);
        }
    }
    (pos, tan)
}

/// Card `index`'s spline parameter.
pub fn card_t(index: usize, count: usize, visible: usize, view: f32) -> f32 {
    let span = idx_f32(visible.saturating_sub(1).max(1));
    view + idx_f32(index) / span + (0.5 - idx_f32(count.saturating_sub(1)) * 0.5 / span)
}

/// The view's limit for `count` cards: `Some(lim)` clamps to `±lim`, `None` holds it at 0.
pub fn view_limit(count: usize, visible: usize) -> Option<f32> {
    if count.saturating_add(2) <= visible {
        return None;
    }
    let span = idx_f32(visible.saturating_sub(1).max(1));
    let lim = (idx_f32(count.saturating_sub(1)) * 0.5 - (idx_f32(visible) * 0.5 - 2.0)) / span;
    (lim >= 0.0).then_some(lim)
}

/// A card at spline pose (`pos`, `tan`) and `scale`, projected into `frame`:
/// `(card, face, depth)`.
pub fn project_card(
    frame: Rect,
    camera: &SelectCamera,
    pos: [f32; 3],
    tan: [f32; 3],
    scale: f32,
) -> (Rect, Rect, f32) {
    let [tx, _, tz] = tan;
    let len = (tx * tx + tz * tz).sqrt();
    let (ux, uz) = if len < 1e-4 {
        (1.0, 0.0)
    } else {
        (tx / len, tz / len)
    };
    let half = camera.card[0] * 0.5 * scale;
    let half_w = frame.w * 0.5;
    let ndc_x = |x: f32, z: f32| x / ((z - EYE_Z).max(1e-3) * camera.tan_half);
    let x0 = ndc_x(pos[0] - ux * half, pos[2] - uz * half);
    let x1 = ndc_x(pos[0] + ux * half, pos[2] + uz * half);
    let depth = (pos[2] - EYE_Z).max(1e-3);
    // Height: ndc over the vertical half extent `tan_half / aspect`, back to units.
    let h = camera.card[1] * scale / (depth * camera.tan_half) * half_w;
    let (left, right) = (x0.min(x1), x0.max(x1));
    let cx = frame.x + half_w;
    let cy = frame.y + frame.h * 0.5 - pos[1] / (depth * camera.tan_half) * half_w;
    let card = Rect::new(cx + left * half_w, cy - h * 0.5, (right - left) * half_w, h);
    let inset = [
        card.w * (1.0 - CARD_INNER) * 0.5,
        card.h * (1.0 - CARD_INNER) * 0.5,
    ];
    let face = Rect::new(
        card.x + inset[0],
        card.y + inset[1],
        card.w - 2.0 * inset[0],
        card.h - 2.0 * inset[1],
    );
    (card, face, depth)
}

/// The card-pixel size: the FACE rect (the card's inner [`CARD_INNER`]) at `z = depth1`, projected
/// into a frame `frame_w` units wide, halved, over the divisor. Uniform on both axes: `[w, h]`
/// frame units.
pub fn card_pixels(frame_w: Unit, camera: &SelectCamera, divisor: f32) -> [Unit; 2] {
    let depth = (camera.depth[1] - EYE_Z).max(1e-3);
    let k = frame_w * 0.5 / (depth * camera.tan_half) / if divisor > 0.0 { divisor } else { 1.0 };
    camera.card.map(|c| c * CARD_INNER * k)
}

/// A critically damped spring step (the client's ease: `ω = 2 / smooth`,
/// the exponential to third order), `[value, velocity]` toward `target`.
pub(crate) fn ease(state: &mut [f32; 2], target: f32, smooth: f32, dt: f32) {
    let omega = 2.0 / smooth;
    let change = state[0] - target;
    let temp = dt * (state[1] + omega * change);
    let x = dt * omega;
    let k = 1.0 / (x * (x * (x * (1.0 / 6.0) + 0.5) + 1.0) + 1.0);
    state[1] = (state[1] - omega * temp) * k;
    state[0] = target + (change + temp) * k;
}

/// `r` with its height scaled by `k` about its centre.
pub(super) fn squash(r: Rect, k: f32) -> Rect {
    let h = r.h * k;
    Rect::new(r.x, r.y + (r.h - h) * 0.5, r.w, h)
}

/// Card-space `(x, y)` at depth `z` of `place`, in device pixels.
pub(super) fn card_point(
    place: &CardPlace,
    frame: Rect,
    camera: &SelectCamera,
    scale: &UiScale,
    p: [f32; 3],
) -> Pos2 {
    let q = project_point(frame, camera, place.pose.apply(p, true));
    let d = scale.to_device(Rect::new(q[0], q[1], 0.0, 0.0));
    Pos2::new(d.x, d.y)
}

/// How many cells a side the face quad is cut into ([`face_mesh`]).
pub(crate) const FACE_CELLS: u16 = 8;
/// The face mesh's vertex count.
#[cfg(test)]
pub(crate) const FACE_VERTICES: usize = (FACE_CELLS as usize + 1) * (FACE_CELLS as usize + 1);

/// The face quad (the face rect at [`FACE_Z`]) through the card's pose, `uv` `[u0, v0, u1, v1]`
/// from its top-left corner.
///
/// **Cut into [`FACE_CELLS`]² cells** (else the face droops on the turned end
/// cards). The client draws its quad through the 3D pipeline, which
/// interpolates the texture perspective-correct. This mesh is projected on the
/// CPU and drawn by the UI pass, which interpolates `uv` linearly on screen (no
/// `w`): two triangles over a turned card's trapezoid bend the picture along
/// the diagonal and squeeze it toward the far edge. Each cell's corners are
/// projected exactly, so the error left is within one cell.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "vertex indices inside the FACE_CELLS grid"
)]
pub(super) fn face_mesh(
    place: &CardPlace,
    frame: Rect,
    camera: &SelectCamera,
    scale: &UiScale,
    tex: TextureRef,
    uv: [f32; 4],
    colour: [u8; 4],
) -> Mesh {
    let [hx, hy] = camera.face_half();
    let colour = skin::colour32(colour);
    let mut mesh = Mesh::with_texture(tex.texture_id());
    let cells = f32::from(FACE_CELLS);
    for row in 0..=FACE_CELLS {
        // Top (`+y`, `v0`) to bottom.
        let fy = f32::from(row) / cells;
        for column in 0..=FACE_CELLS {
            let fx = f32::from(column) / cells;
            let (x, y) = (hx * (2.0 * fx - 1.0), hy * (1.0 - 2.0 * fy));
            mesh.vertices.push(Vertex {
                pos: card_point(place, frame, camera, scale, [x, y, FACE_Z]),
                uv: Pos2::new(uv[0] + (uv[2] - uv[0]) * fx, uv[1] + (uv[3] - uv[1]) * fy),
                color: colour,
            });
        }
    }
    let side = u32::from(FACE_CELLS) + 1;
    for row in 0..u32::from(FACE_CELLS) {
        for column in 0..u32::from(FACE_CELLS) {
            let at = row * side + column;
            mesh.indices
                .extend([at, at + 1, at + side + 1, at, at + side + 1, at + side]);
        }
    }
    mesh
}

/// The selection glow's two bands inside the card's FACE rect, at [`GLOW_Z`], through the card's
/// pose: a strip [`SELECTION_BAND`] wide inside the edge, `u` running 0 → 1 clockwise from the
/// top-left corner, shifted by `−phase`. Band 0 samples `v` 0.5 (edge) → 1 (inside), band 1 `v` 0 →
/// 0.5. The UI sampler clamps, so the strip is split where `u − phase` wraps.
pub(super) fn selection_glow(
    place: &CardPlace,
    frame: Rect,
    camera: &SelectCamera,
    scale: &UiScale,
    phase: f32,
    tex: TextureRef,
) -> Mesh {
    let [hx, hy] = camera.face_half();
    let corners = |x: f32, y: f32| [[-x, y], [x, y], [x, -y], [-x, -y], [-x, y]];
    let outer = corners(hx, hy);
    let inner = corners(
        (hx - SELECTION_BAND).max(0.0),
        (hy - SELECTION_BAND).max(0.0),
    );
    let at = |ring: &[[f32; 2]; 5], along: f32| {
        let quarter = (along * 4.0).clamp(0.0, 4.0);
        // `quarter` is in 0..=4: the edge index.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "see above"
        )]
        let edge = (quarter.floor() as usize).min(3);
        let frac = quarter - idx_f32(edge);
        let (from, to) = (
            ring.get(edge).copied().unwrap_or_default(),
            ring.get(edge.saturating_add(1))
                .copied()
                .unwrap_or_default(),
        );
        [
            from[0] + (to[0] - from[0]) * frac,
            from[1] + (to[1] - from[1]) * frac,
        ]
    };
    let phase = phase.rem_euclid(1.0);
    let mut cuts = vec![0.0, 0.25, 0.5, 0.75, 1.0, phase];
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    let colour = skin::colour32([255; 4]);
    let mut mesh = Mesh::with_texture(tex.texture_id());
    let vertex = |p: [f32; 2], u: f32, v: f32| Vertex {
        pos: card_point(place, frame, camera, scale, [p[0], p[1], GLOW_Z]),
        uv: Pos2::new(u, v),
        color: colour,
    };
    for [v_edge, v_in] in [[0.5, 1.0], [0.0, 0.5]] {
        for (&a, &b) in cuts.iter().zip(cuts.iter().skip(1)) {
            // `u − phase`, wrapped on the side of the cut this piece lies on.
            let wrap = if f32::midpoint(a, b) < phase {
                1.0
            } else {
                0.0
            };
            let (ua, ub) = (a - phase + wrap, b - phase + wrap);
            let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
            mesh.vertices.extend([
                vertex(at(&outer, a), ua, v_edge),
                vertex(at(&outer, b), ub, v_edge),
                vertex(at(&inner, b), ub, v_in),
                vertex(at(&inner, a), ua, v_in),
            ]);
            mesh.indices
                .extend([0, 1, 2, 0, 2, 3].map(|k| base.saturating_add(k)));
        }
    }
    mesh
}
