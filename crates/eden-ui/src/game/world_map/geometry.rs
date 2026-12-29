//! The content items of the map's shapes: fog grids, sprites, discs and the
//! inset's callout.

use super::draw::{
    FogGrid, ICON_SIDE, MapArrow, MapDisc, MapIcon, MapMesh, MapQuad, MapSprite, MapStrip,
};
use crate::game::content::{Content, Geometry, Item, Pass, TexTransform};
use crate::game::{Blend, TextureRef, Unit};

/// A disc's fan and rim segments (assumed: `ImDrawList`'s auto count for a
/// small circle).
const DISC_SEGMENTS: u16 = 16;

/// [`MapDisc`]'s two content items: the fan, then the 1-unit rim.
pub(super) fn disc_items(
    d: &MapDisc,
    at: &impl Fn(f32, f32) -> [Unit; 2],
    white: TextureRef,
) -> [Item; 2] {
    let step = std::f32::consts::TAU / f32::from(DISC_SEGMENTS);
    let rim: Vec<[Unit; 2]> = (0..=DISC_SEGMENTS)
        .map(|k| {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            at(
                d.radius.mul_add(cos, d.at[0]),
                d.radius.mul_add(sin, d.at[1]),
            )
        })
        .collect();
    let mut fan = Geometry {
        positions: vec![at(d.at[0], d.at[1])],
        tex_in: vec![[0.0, 0.0]],
        ..Geometry::default()
    };
    for (k, &p) in (1u32..).zip(rim.iter().take(usize::from(DISC_SEGMENTS))) {
        fan.positions.push(p);
        fan.tex_in.push([0.0, 0.0]);
        let next = if k == u32::from(DISC_SEGMENTS) {
            1
        } else {
            k.saturating_add(1)
        };
        fan.indices.extend([0, k, next]);
    }
    let [r, g, b, _] = d.colour;
    let rim = Geometry::polyline(&rim, 1.0);
    [(fan, d.colour), (rim, [r, g, b, 0xff])]
        .map(|(shape, colour)| one_pass(0, shape, white, Blend::Alpha, colour))
}

/// The callout's inset of the frame rect, y-up `{left, bottom, right, top}`:
/// `x0 + 5`, `y0 + 4`, `x1 − 4`, `y1 + 3` as the client adds them.
pub(super) const CALLOUT_EDGES: [Unit; 4] = [5.0, 4.0, -4.0, 3.0];

/// Appends a quad split into its fog grid's cells, each vertex carrying the
/// quad's colour with its alpha scaled by the corner's.
///
/// A row's run of cells whose four corners share one alpha is
/// one quad (the interpolation is that alpha across it either way), and a
/// run at alpha 0 is left out where the op's alpha test drops it (7, 4);
/// every other cell is its own two triangles, split as before.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::many_single_char_names,
    reason = "grid indices bounded by a tile's cells (≤ 128); alpha ≤ 255·255"
)]
pub(super) fn fog_grid(
    g: &mut Geometry,
    fog: &FogGrid,
    q: &MapQuad,
    at: &impl Fn(f32, f32) -> [f32; 2],
) {
    let [x0, y0, x1, y1] = q.frame;
    let [u0, v0, u1, v1] = q.uv;
    let [nx, ny] = fog.cells.map(|n| n.max(1));
    let [r, gr, b, qa] = q.colour;
    let tested = matches!(q.blend, Blend::Alpha | Blend::AddAlpha);
    #[allow(clippy::cast_precision_loss, reason = "grid indices")]
    let lerp = |a: f32, b: f32, i: u32, n: u32| a + (b - a) * (i as f32 / n as f32);
    let alpha = |i: u32, j: u32| {
        let k = usize::try_from(j * (nx + 1) + i).unwrap_or(usize::MAX);
        let f = u16::from(fog.alpha.get(k).copied().unwrap_or(0xff));
        u8::try_from(u16::from(qa) * f / 0xff).unwrap_or(0xff)
    };
    // A quad over cells `i0..i1` of row `j`, its corners' alphas
    // `[tl, tr, bl, br]`; row 0 is the top: frame y1 (y up), texture v0.
    let quad = |g: &mut Geometry, j: u32, [i0, i1]: [u32; 2], a: [u8; 4]| {
        let base = u32::try_from(g.positions.len()).unwrap_or(u32::MAX);
        for (k, (i, jj)) in [(i0, j), (i1, j), (i0, j + 1), (i1, j + 1)]
            .into_iter()
            .enumerate()
        {
            g.positions
                .push(at(lerp(x0, x1, i, nx), lerp(y1, y0, jj, ny)));
            g.tex_in.push([lerp(u0, u1, i, nx), lerp(v0, v1, jj, ny)]);
            g.colours.push([r, gr, b, a.get(k).copied().unwrap_or(0)]);
        }
        g.indices
            .extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
    };
    for j in 0..ny {
        let mut i = 0;
        while i < nx {
            let a = [
                alpha(i, j),
                alpha(i + 1, j),
                alpha(i, j + 1),
                alpha(i + 1, j + 1),
            ];
            let [c, ..] = a;
            if a.iter().any(|&v| v != c) {
                quad(g, j, [i, i + 1], a);
                i += 1;
                continue;
            }
            // A constant run: as far as the next cell keeps that alpha.
            let start = i;
            while i + 1 < nx && alpha(i + 2, j) == c && alpha(i + 2, j + 1) == c {
                i += 1;
            }
            i += 1;
            if !(tested && c == 0) {
                quad(g, j, [start, i], a);
            }
        }
    }
}

/// The client's callout for the icon at `p` (frame-local, y up) on a
/// `size` frame: `None` when the icon is inside on both axes.
pub(super) fn callout_geometry(
    p: [f32; 2],
    size: [f32; 2],
    at: &impl Fn(f32, f32) -> [f32; 2],
) -> Option<Geometry> {
    let [left, bottom, right, top] = CALLOUT_EDGES;
    let (left, bottom, right, top) = (left, bottom, size[0] + right, size[1] + top);
    let vertical = top < p[1] || p[1] < bottom;
    let horizontal = right < p[0] || p[0] < left;
    if !vertical && !horizontal {
        return None;
    }
    let (near_x, far_x) = if p[0] < size[0] * 0.5 {
        (left, right)
    } else {
        (right, left)
    };
    let (near_y, far_y) = if p[1] < size[1] * 0.5 {
        (bottom, top)
    } else {
        (top, bottom)
    };
    let mut g = Geometry::default();
    for [x, y] in [p, [near_x, near_y], [far_x, near_y], [near_x, far_y]] {
        g.positions.push(at(x, y));
        g.tex_in.push([0.5, 0.5]);
    }
    if vertical {
        g.indices.extend([0, 2, 1]);
    }
    if horizontal {
        g.indices.extend([0, 1, 3]);
    }
    Some(g)
}

/// Adds `quads` to `content` in order, each its fog grid's cells or one quad:
/// neighbours of one texture and blend share an item, so a run of thousands
/// is one mesh and one draw.
pub(super) fn add_quads<'a>(
    content: &mut Content,
    quads: impl IntoIterator<Item = &'a MapQuad>,
    at: &impl Fn(f32, f32) -> [Unit; 2],
) {
    let mut quads = quads.into_iter().peekable();
    while let Some(first) = quads.peek().copied() {
        let mut geometry = Geometry::default();
        while let Some(q) = quads.next_if(|q| q.texture == first.texture && q.blend == first.blend)
        {
            if let Some(fog) = &q.fog {
                fog_grid(&mut geometry, fog, q, at);
                continue;
            }
            let [x0, y0, x1, y1] = q.frame;
            let [u0, v0, u1, v1] = q.uv;
            let quad = Geometry::quad(
                [at(x0, y1), at(x1, y1), at(x0, y0), at(x1, y0)],
                [[u0, v0], [u1, v0], [u0, v1], [u1, v1]],
            );
            geometry.append(&quad, q.colour);
        }
        content.add(one_pass(0, geometry, first.texture, first.blend, [0xff; 4]));
    }
}

/// `quads`' items in order.
pub(super) fn quads_content(quads: &[MapQuad], at: &impl Fn(f32, f32) -> [Unit; 2]) -> Content {
    let mut content = Content::new();
    add_quads(&mut content, quads, at);
    content
}

/// The elite markers' items. A marker is a run of sprites on one centre
/// (its colour square, black, icon, border). A marker draws one level over
/// the markers before it that it overlaps; within a level the order between
/// markers paints nothing differently, so the sprites go by level, by their
/// place in their marker, then by texture, each texture's run one item.
pub(super) fn elite_content(elites: &[MapSprite], at: &impl Fn(f32, f32) -> [Unit; 2]) -> Content {
    // Each sprite's level and place in its marker, and each marker's bound
    // `[x0, y0, x1, y1]` (its largest square, turned) and level.
    let mut place: Vec<(usize, usize)> = Vec::with_capacity(elites.len());
    let mut bounds: Vec<([f32; 4], usize)> = Vec::new();
    #[allow(clippy::float_cmp, reason = "one marker's sprites share the centre")]
    for marker in elites.chunk_by(|a, b| a.at == b.at) {
        let h = marker.iter().fold(0.0_f32, |h, s| {
            let (sin, cos) = s.angle.sin_cos();
            h.max(s.side * 0.5 * (sin.abs() + cos.abs()))
        });
        let [x, y] = marker.first().map_or([0.0; 2], |s| s.at);
        let b = [x - h, y - h, x + h, y + h];
        let level = bounds
            .iter()
            .filter(|(a, _)| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
            .map(|&(_, level)| level.saturating_add(1))
            .max()
            .unwrap_or(0);
        bounds.push((b, level));
        place.extend((0..marker.len()).map(|p| (level, p)));
    }
    let mut content = Content::new();
    let mut order: Vec<usize> = (0..elites.len()).collect();
    order.sort_by_key(|&i| {
        (
            place.get(i).copied().unwrap_or_default(),
            elites.get(i).map_or(0, |s| s.texture.0),
        )
    });
    let mut run: Option<Item> = None;
    for s in order.iter().filter_map(|&i| elites.get(i)) {
        let square = sprite_square(s, at);
        match run.as_mut() {
            Some(r) if r.passes.first().map(|p| p.texture) == Some(s.texture) => {
                r.geometry.append(&square, s.colour);
            }
            _ => {
                if let Some(r) = run.take() {
                    content.add(r);
                }
                let mut geometry = Geometry::default();
                geometry.append(&square, s.colour);
                run = Some(one_pass(0, geometry, s.texture, Blend::Alpha, [0xff; 4]));
            }
        }
    }
    if let Some(r) = run {
        content.add(r);
    }
    content
}

/// A sprite's content item.
pub(super) fn sprite_item(s: &MapSprite, at: &impl Fn(f32, f32) -> [Unit; 2]) -> Item {
    one_pass(0, sprite_square(s, at), s.texture, Blend::Alpha, s.colour)
}

/// A sprite's square, turned by its angle.
fn sprite_square(s: &MapSprite, at: &impl Fn(f32, f32) -> [Unit; 2]) -> Geometry {
    let (sin, cos) = s.angle.sin_cos();
    let h = s.side * 0.5;
    let corner = |x: f32, y: f32| {
        at(
            s.at[0] + (x * cos - y * sin) * h,
            s.at[1] + (x * sin + y * cos) * h,
        )
    };
    let [u0, v0, u1, v1] = s.uv;
    Geometry::quad(
        [
            corner(-1.0, 1.0),
            corner(1.0, 1.0),
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
        ],
        [[u0, v0], [u1, v0], [u0, v1], [u1, v1]],
    )
}

/// A frontier strip.
pub(super) fn strip_item(strip: &MapStrip, at: &impl Fn(f32, f32) -> [Unit; 2]) -> Item {
    let shape = Geometry {
        positions: strip.positions.iter().map(|&[x, y]| at(x, y)).collect(),
        tex_in: strip.uv.clone(),
        indices: strip.indices.clone(),
        colours: strip.alpha.iter().map(|&a| [0xff, 0xff, 0xff, a]).collect(),
    };
    one_pass(0, shape, strip.texture, Blend::Alpha, [0xff; 4])
}

/// A mesh's triangles.
pub(super) fn mesh_item(
    m: &MapMesh,
    at: &impl Fn(f32, f32) -> [Unit; 2],
    white: TextureRef,
) -> Item {
    let count = u32::try_from(m.positions.len()).unwrap_or(0);
    let shape = Geometry {
        positions: m.positions.iter().map(|&[x, y]| at(x, y)).collect(),
        tex_in: vec![[0.0, 0.0]; m.positions.len()],
        indices: (0..count).collect(),
        colours: m.colours.clone(),
    };
    one_pass(0, shape, white, Blend::Alpha, [0xff; 4])
}

/// The player icon, on layer 1.
pub(super) fn icon_item(icon: MapIcon, at: &impl Fn(f32, f32) -> [Unit; 2]) -> Item {
    let [left, bottom] = icon.at;
    let (right, top) = (left + ICON_SIDE, bottom + ICON_SIDE);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let alpha = (icon.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let shape = Geometry::quad(
        [
            at(left, top),
            at(right, top),
            at(left, bottom),
            at(right, bottom),
        ],
        [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
    );
    Item {
        layer: 1,
        geometry: shape,
        passes: vec![Pass {
            texture: icon.texture,
            transform: Some(TexTransform {
                u: icon.uv[0],
                v: icon.uv[1],
                scale: 1.0,
            }),
            blend: Blend::Alpha,
            colour: [0xff, 0xff, 0xff, alpha],
        }],
    }
}

/// The mission map's player arrow, on layer 1.
pub(super) fn arrow_item(arrow: MapArrow, at: &impl Fn(f32, f32) -> [Unit; 2]) -> Item {
    use eden_client::maps::compass::{ARROW_UVS, ARROW_VERTICES};
    let corner = |[x, y]: [f32; 2]| {
        at(
            arrow.at[0] + arrow.u[0] * x + arrow.u[1] * y,
            arrow.at[1] + arrow.v[0] * x + arrow.v[1] * y,
        )
    };
    let shape = Geometry::quad(ARROW_VERTICES.map(corner), ARROW_UVS);
    one_pass(1, shape, arrow.texture, Blend::Alpha, [0xff; 4])
}

/// An item of one untransformed pass.
pub(super) fn one_pass(
    layer: u8,
    geometry: Geometry,
    texture: TextureRef,
    blend: Blend,
    colour: [u8; 4],
) -> Item {
    Item {
        layer,
        geometry,
        passes: vec![Pass {
            texture,
            transform: None,
            blend,
            colour,
        }],
    }
}
