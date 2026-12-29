//! Per-model footprints: Eden's own print for each foot of
//! a model, generated from the model's sole, where the client stamps every
//! walker with its one atlas (`.dat 191423`, [`crate::footprints`]).
//!
//! **An Eden feature, not a client routine** (nothing in the client to match).
//! The method, per model, once:
//!
//! 1. Pose the model at rest, facing `+x`, unit scale, at the origin.
//! 2. The feet are the two points the client's footstep trigger places a print at
//!    ([`FOOT_POINT_0`], [`FOOT_POINT_1`]); a model without both takes the
//!    client's print.
//! 3. Each foot owns the vertices nearer to it than to the other foot within
//!    `REACH_OF_HEIGHT` of the model's height; its **sole** is those within
//!    `SOLE_BAND_OF_HEIGHT` of their lowest (`+z`: the game's up is `-Z`).
//!    `Eden choice:` the game's format has no weights (`MeshDesc::group_offset`: a
//!    group is a rigid unweighted mean of up to four transforms), so the split is
//!    by distance to the foot's own point instead.
//! 4. The sole's triangles are projected onto the ground in the walker's frame
//!    into the foot's cell (one half of a layer: payload 0 left, 1 right),
//!    each texel keeping the sole's LOWEST point over it; the depth there
//!    falls off with its height above the contact plane (`press`:
//!    a heel lifts the arch, so a heeled shoe
//!    prints heel and forefoot apart). Only the rim is blurred (the print's
//!    soft wall); the inside keeps the sole's own shape. It is written as a
//!    tangent-space normal map in the client's convention (`u` along the
//!    print's side, `v` from toe to heel), and in alpha the sole's shade
//!    (`eden_render::footprints::SHADE`): the CAVITY, the depth's slope (walls, creases,
//!    tread lines darken at any sun angle, where the bump alone loses the
//!    lines parallel to the sun), plus a small tint of the depth itself
//!    ([`DEFAULT_FLOOR_TINT`]): the flat floor of a
//!    print stays near the ground's own shade.
//! 5. The cell's size is the sole's, so the quad built around the foot point
//!    fits it; its depth is a "sense of weight": `V / A` (the model's box volume
//!    over the sole's area, both unscaled), against a human's
//!    ([`DEPTH_REFERENCE`]).
//! 6. **The sole's imprint**: while its
//!    triangles fill the cell, their texcoord 0 is interpolated and the part's
//!    layer-0 texture sampled (the draw's own order: a filled composite blit
//!    slot, else the base texture; both decoded on the CPU at model load), the
//!    lowest triangle at a texel winning. Its luma, high-passed against its
//!    local mean over the sole and normalised by its spread, modulates the
//!    blurred depression (`depth x (1 + DETAIL_DEPTH x detail)`): the blur
//!    stays on the shape, the detail is unblurred and fades with the depth at
//!    the rim. Bright texels press deeper (a sole's raised tread). `Eden
//!    choice` throughout: the client's print carries no sole.

use crate::agent_model::{AgentModel, FOOT_POINT_0, FOOT_POINT_1, Placement};

/// The layer side, texels (the client's `.dat 191423` is 128 x 128).
pub const STYLE_EXTENT: u32 = 128;
/// How far from its foot point a vertex may be and still be that foot's, as a
/// fraction of the model's height.
const REACH_OF_HEIGHT: f32 = 0.3;
/// The sole's thickness, as a fraction of the model's height (at least
/// [`MIN_SOLE_BAND`]).
const SOLE_BAND_OF_HEIGHT: f32 = 0.04;
/// The thinnest sole band, world units.
const MIN_SOLE_BAND: f32 = 1.0;
/// Room around the sole inside its cell, so the blur stays inside.
const CELL_MARGIN: f32 = 1.3;
/// The smallest half-extent of a print, world units.
const MIN_HALF_EXTENT: f32 = 1.0;
/// The client's half-width and half-length per unit of print size
/// (the footprint geometry's `3.5` and `7`).
const CLIENT_HALF_WIDTH: f32 = 3.5;
const CLIENT_HALF_LENGTH: f32 = 7.0;
/// Box-blur passes and radius, texels: the print's soft wall.
const BLUR_PASSES: usize = 2;
const BLUR_RADIUS: i32 = 3;
/// Slope gain from the blurred depth to the normal map.
const SLOPE_GAIN: f32 = 4.0;
/// `V / A` of the reference human (`p100000`, measured 835): its depth is `1`.
/// The crane (270415) measures ~11,400, so it presses ~14 times deeper (and
/// is capped, `crate::footprints::MAX_STRENGTH`).
pub const DEPTH_REFERENCE: f32 = 835.0;
/// How far the sole's texture moves the depth: `x (1 +- DETAIL_DEPTH)`.
const DETAIL_DEPTH: f32 = 0.3;
/// The detail's full swing, in standard deviations of the high-passed luma.
const DETAIL_SPAN: f32 = 2.0;
/// The least luma spread taken as detail (of 1): a flat-coloured sole stays
/// flat rather than its noise being stretched into tread.
const MIN_CONTRAST: f32 = 0.02;
/// How far above the contact plane the sole still presses, as a fraction of
/// the model's height (OURS): the depth falls from 1 at the plane to 0 here
/// ([`press`]), well inside the sole band, so a heel's arch prints nothing.
const PRESS_OF_HEIGHT: f32 = 0.012;
/// The thinnest press band, world units (OURS).
const MIN_PRESS: f32 = 0.5;
/// The shade per unit of depth slope per texel (OURS): a wall falling 1 over
/// the blur's ~6 texels shades about fully.
const CAVITY_GAIN: f32 = 5.0;
/// The depth's own share of the shade by default (OURS, low): the old sole
/// shade was the whole depth (1).
pub const DEFAULT_FLOOR_TINT: f32 = 0.1;

/// One foot's print in the generated layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootCell {
    /// `[u0, v0, u1, v1]` in the layer, toe at `v0`.
    pub cell: [f32; 4],
    /// Multipliers on the client's half-width and half-length.
    pub size: [f32; 2],
    /// `V / A` over [`DEPTH_REFERENCE`].
    pub depth: f32,
}

/// One model's generated layer and its two feet (payload 0, payload 1).
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedPrints {
    /// [`STYLE_EXTENT`] squared RGBA8 texels.
    pub rgba: Vec<u8>,
    /// Each foot's cell, `None` where it found no sole.
    pub feet: [Option<FootCell>; 2],
}

/// `model`'s prints with the default floor tint ([`generate_tinted`]).
#[must_use]
pub fn generate(model: &AgentModel) -> Option<GeneratedPrints> {
    generate_tinted(model, DEFAULT_FLOOR_TINT)
}

/// `model`'s prints, the depth's own share of the shade `floor_tint`
/// ([`DEFAULT_FLOOR_TINT`] in play), or `None` when it has no foot points or no sole.
#[must_use]
pub fn generate_tinted(model: &AgentModel, floor_tint: f32) -> Option<GeneratedPrints> {
    let placement = Placement {
        position: [0.0; 3],
        facing: [1.0, 0.0],
        scale: 1.0,
    };
    let root = placement.root();
    let palettes = model.palettes_at_root(None, root);
    let skeleton = model.skeleton()?;
    let frames = model.action_point_frames_at(i32::MIN, root);
    let point = |id: u32| {
        let at = skeleton.action_points().iter().position(|p| p.id == id)?;
        let rows = frames.get(at)?.rows;
        Some([rows[0][3], rows[1][3], rows[2][3]])
    };
    let feet = [point(FOOT_POINT_0)?, point(FOOT_POINT_1)?];
    let vertices = crate::agent_model::emitter_vertices::PartVertices::new(model, &palettes);
    let parts = posed_parts(model, &vertices);
    let (lo, hi) = bounds(&parts)?;
    let height = hi[2] - lo[2];
    let volume = (hi[0] - lo[0]) * (hi[1] - lo[1]) * height;
    if !(height > 0.0 && volume > 0.0) {
        return None;
    }
    let side = STYLE_EXTENT as usize;
    let mut rgba = flat_layer(side);
    let mut out = [None, None];
    for (k, slot) in out.iter_mut().enumerate() {
        let (foot, other) = if k == 0 {
            (feet[0], feet[1])
        } else {
            (feet[1], feet[0])
        };
        *slot = foot_cell(
            &parts,
            (foot, other),
            (height, volume),
            (k, &mut rgba, floor_tint),
        );
    }
    out.iter()
        .any(Option::is_some)
        .then_some(GeneratedPrints { rgba, feet: out })
}

/// One part's posed vertices, its triangles and, for the imprint, its surface.
struct PosedPart<'m> {
    posed: Vec<[f32; 3]>,
    triangles: Vec<[usize; 3]>,
    /// `None` without texcoord 0 or a decoded layer-0 texture.
    surface: Option<Surface<'m>>,
}

/// A part's texcoord 0 per vertex and the texture it samples at layer 0.
struct Surface<'m> {
    uvs: Vec<[f32; 2]>,
    texels: Texels<'m>,
}

/// Straight `R8G8B8A8` texels, `4 x width x height` bytes.
#[derive(Clone, Copy)]
struct Texels<'m> {
    width: usize,
    height: usize,
    rgba: &'m [u8],
}

impl<'m> Texels<'m> {
    fn new(width: u32, height: u32, rgba: &'m [u8]) -> Option<Self> {
        let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        let size = width.checked_mul(height)?.checked_mul(4)?;
        (size > 0 && rgba.len() == size).then_some(Self {
            width,
            height,
            rgba,
        })
    }

    /// The luma (Rec. 601, of 1) at `uv`, bilinear, wrapping as the draw's
    /// sampler repeats.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::many_single_char_names,
        reason = "texel maths on a decoded texture (sides far below 2^31): rem_euclid keeps \
                  indices in [0, width) x [0, height)"
    )]
    fn luma(&self, [u, v]: [f32; 2]) -> f32 {
        let (w, h) = (self.width as i64, self.height as i64);
        let (x, y) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        // A texcoord past i64 (an infinite or huge model value) casts to
        // `i64::MAX`: the neighbour saturates instead of overflowing.
        let at = |dx: i64, dy: i64| -> f32 {
            let xi = (x0 as i64).saturating_add(dx).rem_euclid(w) as usize;
            let yi = (y0 as i64).saturating_add(dy).rem_euclid(h) as usize;
            let i = (yi * self.width + xi) * 4;
            match self.rgba.get(i..i + 3) {
                Some(&[r, g, b]) => {
                    (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
                }
                _ => 0.0,
            }
        };
        let top = at(0, 0) + (at(1, 0) - at(0, 0)) * fx;
        let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * fx;
        top + (bottom - top) * fy
    }
}

/// Part `index`'s layer-0 texels in the draw's order (`eden-cli`
/// `upload_model`): a filled composite blit slot, else its base texture. A
/// `DXTN` file is left out: its texels are a normal map, not a colour.
fn part_texels(model: &AgentModel, slot: Option<usize>, base: Option<u32>) -> Option<Texels<'_>> {
    if let Some(atlas) = slot.and_then(|s| model.atlases().iter().find(|a| a.slot() == s)) {
        return Texels::new(atlas.width(), atlas.height(), atlas.pixels());
    }
    let texture = model
        .textures()
        .iter()
        .find(|t| Some(t.file_id()) == base && !t.is_dxtn())?;
    Texels::new(texture.width(), texture.height(), texture.pixels())
}

/// Each vertex's texcoord 0, two `f32` at `texcoord0_offset`.
fn texcoords(desc: &eden_assets::model::MeshDesc, bytes: &[u8]) -> Option<Vec<[f32; 2]>> {
    let at = usize::from(desc.texcoord0_offset?.get());
    bytes
        .chunks_exact(usize::from(desc.stride.get()))
        .map(|vertex| {
            let word = |k: usize| -> Option<f32> {
                let start = at.checked_add(k.checked_mul(4)?)?;
                Some(f32::from_le_bytes(
                    vertex.get(start..start.checked_add(4)?)?.try_into().ok()?,
                ))
            };
            Some([word(0)?, word(1)?])
        })
        .collect()
}

fn posed_parts<'m>(
    model: &'m AgentModel,
    vertices: &crate::agent_model::emitter_vertices::PartVertices<'_>,
) -> Vec<PosedPart<'m>> {
    use eden_particles::EmitterVertices as _;
    (0..model.len())
        .filter_map(|index| {
            let (desc, bytes, indices, _, _, slot, base, _) = model.part(index)?;
            let posed: Vec<[f32; 3]> = vertices
                .submodel_vertices(0, u32::try_from(index).ok()?)
                .iter()
                .map(|v| v.position)
                .collect();
            if posed.len() != usize::try_from(desc.vertex_count).ok()? {
                return None;
            }
            let surface = texcoords(&desc, bytes)
                .filter(|uvs| uvs.len() == posed.len())
                .and_then(|uvs| {
                    Some(Surface {
                        uvs,
                        texels: part_texels(model, slot, base)?,
                    })
                });
            let triangles = indices
                .as_chunks::<6>()
                .0
                .iter()
                .filter_map(|t| {
                    let i = |at: usize| -> Option<usize> {
                        Some(usize::from(u16::from_le_bytes(
                            t.get(at..at.saturating_add(2))?.try_into().ok()?,
                        )))
                    };
                    Some([i(0)?, i(2)?, i(4)?])
                })
                .filter(|t| t.iter().all(|&i| i < posed.len()))
                .collect();
            Some(PosedPart {
                posed,
                triangles,
                surface,
            })
        })
        .collect()
}

fn bounds(parts: &[PosedPart<'_>]) -> Option<([f32; 3], [f32; 3])> {
    let mut all = parts.iter().flat_map(|part| part.posed.iter());
    let first = *all.next()?;
    Some(all.fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
            [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
        )
    }))
}

/// One foot: its sole, its cell in half `k` of the layer, and its numbers.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division,
    clippy::many_single_char_names,
    reason = "texel maths on one STYLE_EXTENT² layer: counts and indices stay far below 2^23"
)]
fn foot_cell(
    parts: &[PosedPart<'_>],
    (foot, other): ([f32; 3], [f32; 3]),
    (height, volume): (f32, f32),
    (k, rgba, floor_tint): (usize, &mut [u8], f32),
) -> Option<FootCell> {
    let flat = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let reach = height * REACH_OF_HEIGHT;
    let mine = |p: &[f32; 3]| flat(*p, foot) < reach && flat(*p, foot) < flat(*p, other);
    // The game's up is -Z: the sole is the largest z.
    let sole_z = parts
        .iter()
        .flat_map(|part| part.posed.iter())
        .filter(|p| mine(p))
        .map(|p| p[2])
        .fold(f32::NEG_INFINITY, f32::max);
    if !sole_z.is_finite() {
        return None;
    }
    let band = (height * SOLE_BAND_OF_HEIGHT).max(MIN_SOLE_BAND);
    let on_sole = |p: &[f32; 3]| mine(p) && p[2] >= sole_z - band;
    // The walker's frame: forward +x, the print's side N x f = (0, -1, 0).
    let local = |p: &[f32; 3]| (p[0] - foot[0], foot[1] - p[1]);
    let (mut half_len, mut half_wid) = (MIN_HALF_EXTENT, MIN_HALF_EXTENT);
    let mut count = 0_usize;
    for p in parts
        .iter()
        .flat_map(|part| part.posed.iter())
        .filter(|p| on_sole(p))
    {
        let (f, s) = local(p);
        half_len = half_len.max(f.abs() * CELL_MARGIN);
        half_wid = half_wid.max(s.abs() * CELL_MARGIN);
        count += 1;
    }
    if count < 3 {
        return None;
    }
    // The cell: half `k` of the layer across, the whole layer down.
    let side = STYLE_EXTENT as usize;
    let (w, h) = (side / 2, side);
    let to_texel = |p: &[f32; 3]| {
        let (f, s) = local(p);
        let u = (0.5 + s / (2.0 * half_wid)) * w as f32;
        let v = (0.5 - f / (2.0 * half_len)) * h as f32;
        (u, v)
    };
    let lowest = sole_heights(parts, &on_sole, &to_texel, (w, h));
    let filled = lowest.iter().filter(|z| z.is_finite()).count();
    if filled == 0 {
        return None;
    }
    let area = (2.0 * half_wid) * (2.0 * half_len) * filled as f32 / (w * h) as f32;
    let band = (height * PRESS_OF_HEIGHT).max(MIN_PRESS);
    let mut mask = soften_rim(&pressed(&lowest, sole_z, band), (w, h));
    // The imprint rides on the shape, itself unblurred (step 6).
    if let Some(detail) = imprint(parts, &on_sole, &to_texel, (w, h)) {
        for (m, d) in mask.iter_mut().zip(detail) {
            *m *= 1.0 + DETAIL_DEPTH * d;
        }
    }
    write_normals(rgba, side, k * w, (&mask, w, h), floor_tint);
    let u0 = k as f32 * 0.5;
    Some(FootCell {
        cell: [u0, 0.0, u0 + 0.5, 1.0],
        size: [half_wid / CLIENT_HALF_WIDTH, half_len / CLIENT_HALF_LENGTH],
        depth: volume / area.max(f32::EPSILON) / DEPTH_REFERENCE,
    })
}

/// Per texel of a `w x h` cell, the sole's lowest point over it (the largest
/// `z`: the game's up is `-Z`), `-inf` where none: every sole triangle by its
/// interpolated `z`, and a texel-sized triangle at each sole vertex (a sparse
/// mesh still lands).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "texel maths on one STYLE_EXTENT² layer: w, h <= 128; texel coordinates"
)]
fn sole_heights(
    parts: &[PosedPart<'_>],
    on_sole: &dyn Fn(&[f32; 3]) -> bool,
    to_texel: &dyn Fn(&[f32; 3]) -> (f32, f32),
    (w, h): (usize, usize),
) -> Vec<f32> {
    let mut lowest = vec![f32::NEG_INFINITY; w * h];
    let mut keep = |at: usize, z: f32| {
        if let Some(low) = lowest.get_mut(at)
            && z > *low
        {
            *low = z;
        }
    };
    for PosedPart {
        posed, triangles, ..
    } in parts
    {
        for &[ia, ib, ic] in triangles {
            let corner = |i: usize| posed.get(i).copied();
            let (Some(a), Some(b), Some(c)) = (corner(ia), corner(ib), corner(ic)) else {
                continue;
            };
            if [a, b, c].iter().all(on_sole) {
                let texels = [to_texel(&a), to_texel(&b), to_texel(&c)];
                raster((w, h), texels, |at, [wa, wb, wc]| {
                    keep(at, wa * a[2] + wb * b[2] + wc * c[2]);
                });
            }
        }
        for p in posed.iter().filter(|p| on_sole(p)) {
            let (u, v) = to_texel(p);
            let dot = [(u - 1.0, v - 1.0), (u + 1.0, v - 1.0), (u, v + 1.0)];
            raster((w, h), dot, |at, _| keep(at, p[2]));
        }
    }
    lowest
}

/// The press at `lift` above the contact plane: 1 on it, falling smoothly to
/// 0 at `band` and above (OURS).
fn press(lift: f32, band: f32) -> f32 {
    let t = (1.0 - lift / band).clamp(0.0, 1.0);
    t * t
}

/// [`sole_heights`]' depth under a sole touching the ground at `sole_z`.
fn pressed(lowest: &[f32], sole_z: f32, band: f32) -> Vec<f32> {
    lowest
        .iter()
        .map(|&z| {
            if z.is_finite() {
                press(sole_z - z, band)
            } else {
                0.0
            }
        })
        .collect()
}

/// `depth` with only its rim blurred: a texel whose blur reach is all pressed
/// keeps its own depth; any other takes the blurred one (the print's soft
/// wall, [`BLUR_PASSES`] of [`BLUR_RADIUS`]).
fn soften_rim(depth: &[f32], dims: (usize, usize)) -> Vec<f32> {
    /// A blurred coverage this close to 1 is inside.
    const INSIDE: f32 = 1.0 - 1.0e-4;
    let core: Vec<f32> = depth
        .iter()
        .map(|&d| if d > 0.0 { 1.0 } else { 0.0 })
        .collect();
    let (mut blurred, mut reach) = (depth.to_vec(), core.clone());
    for _ in 0..BLUR_PASSES {
        blurred = box_blur(&blurred, dims);
        reach = box_blur(&reach, dims);
    }
    depth
        .iter()
        .zip(core.iter().zip(reach.iter().zip(blurred)))
        .map(|(&d, (&c, (&r, b)))| if c > 0.0 && r >= INSIDE { d } else { b })
        .collect()
}

/// A flat normal everywhere: `(0, 0, 1)` packed, depth 0.
fn flat_layer(side: usize) -> Vec<u8> {
    [128_u8, 128, 255, 0].repeat(side.saturating_mul(side))
}

/// The sole's texture as detail in `[-1, 1]` per texel of a `w x h` cell (0
/// where no textured sole triangle lands), or `None` where none does
/// (step 6).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "texel maths on one STYLE_EXTENT² layer; a, b, c the triangle's corners"
)]
fn imprint(
    parts: &[PosedPart<'_>],
    on_sole: &dyn Fn(&[f32; 3]) -> bool,
    to_texel: &dyn Fn(&[f32; 3]) -> (f32, f32),
    (w, h): (usize, usize),
) -> Option<Vec<f32>> {
    let mut luma = vec![0.0_f32; w * h];
    let mut lowest = vec![f32::NEG_INFINITY; w * h];
    for part in parts {
        let Some(surface) = &part.surface else {
            continue;
        };
        for &[ia, ib, ic] in &part.triangles {
            let corner = |i: usize| Some((*part.posed.get(i)?, *surface.uvs.get(i)?));
            let (Some(a), Some(b), Some(c)) = (corner(ia), corner(ib), corner(ic)) else {
                continue;
            };
            if ![a.0, b.0, c.0].iter().all(on_sole) {
                continue;
            }
            let texels = [to_texel(&a.0), to_texel(&b.0), to_texel(&c.0)];
            raster((w, h), texels, |at, [wa, wb, wc]| {
                // The game's up is -Z: the sole's underside is the largest z.
                let z = wa * a.0[2] + wb * b.0[2] + wc * c.0[2];
                if let (Some(low), Some(l)) = (lowest.get_mut(at), luma.get_mut(at))
                    && z >= *low
                {
                    *low = z;
                    *l = surface.texels.luma([
                        wa * a.1[0] + wb * b.1[0] + wc * c.1[0],
                        wa * a.1[1] + wb * b.1[1] + wc * c.1[1],
                    ]);
                }
            });
        }
    }
    let covered: Vec<f32> = lowest
        .iter()
        .map(|z| if z.is_finite() { 1.0 } else { 0.0 })
        .collect();
    let count: f32 = covered.iter().sum();
    if count < 1.0 {
        return None;
    }
    // The local mean over the textured sole only: the blurred luma over the
    // blurred coverage.
    let (mut sum, mut weight): (Vec<f32>, Vec<f32>) = (
        luma.iter().zip(&covered).map(|(l, c)| l * c).collect(),
        covered.clone(),
    );
    for _ in 0..BLUR_PASSES {
        sum = box_blur(&sum, (w, h));
        weight = box_blur(&weight, (w, h));
    }
    let mut detail: Vec<f32> = luma
        .iter()
        .zip(&covered)
        .zip(sum.iter().zip(&weight))
        .map(|((l, c), (s, wt))| {
            if *c > 0.0 && *wt > 0.0 {
                l - s / wt
            } else {
                0.0
            }
        })
        .collect();
    let spread = (detail.iter().map(|d| d * d).sum::<f32>() / count).sqrt();
    let scale = (DETAIL_SPAN * spread).max(MIN_CONTRAST);
    for d in &mut detail {
        *d = (*d / scale).clamp(-1.0, 1.0);
    }
    Some(detail)
}

/// Calls `each(index, [wa, wb, wc])` for every texel centre inside the
/// triangle `t` (texel coordinates), with its barycentric weights.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "texel maths on one STYLE_EXTENT² layer: bounds clamped to [0, w] × [0, h]"
)]
fn raster((w, h): (usize, usize), t: [(f32, f32); 3], mut each: impl FnMut(usize, [f32; 3])) {
    let [(ax, ay), (bx, by), (cx, cy)] = t;
    let min_x = ax.min(bx).min(cx).floor().max(0.0) as usize;
    let max_x = (ax.max(bx).max(cx).ceil().max(0.0) as usize).min(w);
    let min_y = ay.min(by).min(cy).floor().max(0.0) as usize;
    let max_y = (ay.max(by).max(cy).ceil().max(0.0) as usize).min(h);
    let edge = |(x0, y0): (f32, f32), (x1, y1): (f32, f32), (px, py): (f32, f32)| {
        (x1 - x0) * (py - y0) - (y1 - y0) * (px - x0)
    };
    let area = edge((ax, ay), (bx, by), (cx, cy));
    if area == 0.0 {
        return;
    }
    for y in min_y..max_y {
        for x in min_x..max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let e = [
                edge((ax, ay), (bx, by), p),
                edge((bx, by), (cx, cy), p),
                edge((cx, cy), (ax, ay), p),
            ];
            if e.iter().all(|&v| v * area >= 0.0) {
                each(y * w + x, [e[1] / area, e[2] / area, e[0] / area]);
            }
        }
    }
}

/// One separable box blur of [`BLUR_RADIUS`].
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "texel maths on one STYLE_EXTENT² layer: x, y < 128, sx, sy checked non-negative"
)]
fn box_blur(src: &[f32], (w, h): (usize, usize)) -> Vec<f32> {
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for d in -BLUR_RADIUS..=BLUR_RADIUS {
                    let (sx, sy) = if horizontal {
                        (x as i32 + d, y as i32)
                    } else {
                        (x as i32, y as i32 + d)
                    };
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        sum += src
                            .get(sy as usize * w + sx as usize)
                            .copied()
                            .unwrap_or(0.0);
                    }
                }
                if let Some(o) = out.get_mut(y * w + x) {
                    *o = sum / (2 * BLUR_RADIUS + 1) as f32;
                }
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

/// The depression `-depth` as normals into columns `x0..x0 + w` of the layer,
/// and in alpha the sole's shade: [`CAVITY_GAIN`] times the depth's slope
/// per texel, plus `floor_tint` times the depth.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "texel maths on one STYLE_EXTENT² layer: clamped indices, colours clamped to 0..=255"
)]
fn write_normals(
    rgba: &mut [u8],
    side: usize,
    x0: usize,
    (depth, w, h): (&[f32], usize, usize),
    floor_tint: f32,
) {
    let at = |x: i32, y: i32| -> f32 {
        let (x, y) = (
            x.clamp(0, w as i32 - 1) as usize,
            y.clamp(0, h as i32 - 1) as usize,
        );
        depth.get(y * w + x).copied().unwrap_or(0.0)
    };
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            // The surface is -depth: its normal leans toward rising depth.
            let su = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
            let sv = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
            let (du, dv) = (su * SLOPE_GAIN, sv * SLOPE_GAIN);
            let len = (du * du + dv * dv + 1.0).sqrt();
            let n = [du / len, dv / len, 1.0 / len];
            let texel = (y * side + x0 + x) * 4;
            if let Some(px) = rgba.get_mut(texel..texel + 4) {
                for (c, v) in px.iter_mut().zip(n) {
                    *c = ((v * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                // The sole's shade in alpha (`footprints::SHADE`): the
                // cavity, and a little of the depth.
                let cavity = CAVITY_GAIN * su.hypot(sv);
                let shade = cavity + floor_tint * at(xi, yi);
                if let Some(a) = px.get_mut(3) {
                    *a = (shade * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test fixtures on one layer"
    )]

    use super::*;

    /// A model 100 tall: the sole band is 4, the press band 1.2.
    const HEIGHT: f32 = 100.0;
    /// The other foot, far to the side.
    const OTHER: [f32; 3] = [0.0, 40.0, 0.0];

    /// Flat quads `[x0, x1, z]` across `y` -2..2 (the walker faces `+x`; the game's
    /// up is `-Z`, so a smaller `z` is higher).
    fn sole(quads: &[[f32; 3]]) -> Vec<PosedPart<'static>> {
        let mut posed = Vec::new();
        let mut triangles = Vec::new();
        for &[x0, x1, z] in quads {
            let at = posed.len();
            posed.extend([[x0, -2.0, z], [x1, -2.0, z], [x1, 2.0, z], [x0, 2.0, z]]);
            triangles.extend([[at, at + 1, at + 2], [at, at + 2, at + 3]]);
        }
        vec![PosedPart {
            posed,
            triangles,
            surface: None,
        }]
    }

    /// The layer's alpha (of 1) down the centre of foot 0's cell at the
    /// texel row of forward offset `f`, for a sole whose `|f|` reaches
    /// `reach`.
    fn alpha_at(layer: &[u8], f: f32, reach: f32) -> f32 {
        let half_len = reach * CELL_MARGIN;
        let side = STYLE_EXTENT as usize;
        let v = ((0.5 - f / (2.0 * half_len)) * side as f32) as usize;
        f32::from(layer[(v * side + side / 4) * 4 + 3]) / 255.0
    }

    fn print(quads: &[[f32; 3]], floor_tint: f32) -> Vec<u8> {
        let parts = sole(quads);
        let mut rgba = flat_layer(STYLE_EXTENT as usize);
        let cell = foot_cell(
            &parts,
            ([0.0; 3], OTHER),
            (HEIGHT, 1.0e6),
            (0, &mut rgba, floor_tint),
        );
        assert!(cell.is_some(), "a sole");
        rgba
    }

    /// A heel and a
    /// forefoot on the ground with the arch 3 above them (inside the 4-unit
    /// sole band) print two blobs with nothing between. Fails on a one-depth
    /// fill, which presses the arch as deep as the heel.
    #[test]
    fn a_heeled_sole_prints_two_blobs_with_a_gap() {
        let heel = [-6.0, -3.0, 0.0];
        let arch = [-3.0, 2.0, -3.0];
        let toe = [2.0, 6.0, 0.0];
        // The depth's own share at 1: the alpha reads the depth.
        let layer = print(&[heel, arch, toe], 1.0);
        let (heel_a, arch_a, toe_a) = (
            alpha_at(&layer, -4.5, 6.0),
            alpha_at(&layer, -0.5, 6.0),
            alpha_at(&layer, 4.0, 6.0),
        );
        assert!(heel_a > 0.9 && toe_a > 0.9, "{heel_a} {toe_a}");
        assert!(arch_a < 0.02, "the arch: {arch_a}");
    }

    /// With the default tint a flat-floored print's centre shades by
    /// a few per cent (the render's 0.35 x alpha shade), its wall far
    /// more. Fails on the depth taken as shade (a fully dark floor).
    #[test]
    fn a_flat_floor_stays_near_neutral_and_its_wall_darkens() {
        let layer = print(&[[-6.0, 6.0, 0.0]], DEFAULT_FLOOR_TINT);
        let centre = alpha_at(&layer, 0.0, 6.0);
        let shade = 1.0 - 0.35 * centre;
        assert!(shade > 0.95, "the floor: {shade}");
        let wall = (0..=40)
            .map(|k| alpha_at(&layer, 4.0 + k as f32 * 0.1, 6.0))
            .fold(0.0_f32, f32::max);
        assert!(
            wall > 4.0 * centre && wall > 0.3,
            "wall {wall}, centre {centre}"
        );
    }

    /// A model texcoord that is infinite or past `i64` samples without
    /// panicking: its texel index cast saturated and the neighbour's `+ 1`
    /// overflowed. A huge finite one reads a texel of the image.
    #[test]
    fn an_extreme_texcoord_samples_without_overflow() {
        let rgba = [255_u8; 2 * 2 * 4];
        let texels = Texels::new(2, 2, &rgba).expect("a 2x2 image");
        let _ = texels.luma([f32::INFINITY, 0.5]);
        let _ = texels.luma([0.5, f32::INFINITY]);
        let huge = texels.luma([1.0e30, 0.5]);
        assert!((huge - 1.0).abs() < 1e-3, "{huge}");
    }
}
