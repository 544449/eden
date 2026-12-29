//! Skins: the nine-slice, image and solid-fill quads that make up a frame's chrome.
//!
//! Covered: the 20-byte quad with half-texel UVs, solid fills, the nine-slice
//! and the pregame panels ([`nav_bar`], [`info_panel`]).
//!
//! Positions are frame units scaled by [`UiScale::px_per_unit`] with no
//! rounding: skins sit at the fractional device position the scale gives.
//! Nine-slice margins are `art / 3` **frame units**, so
//! they scale with the chrome factor.

use egui::epaint::{Color32, Mesh, Pos2, TextureId, Vertex};

use super::{Blend, DrawList, Rect, Resources, TextureRef, UiScale, WHITE};

/// The 54 indices: 9 quads over a 4×4 vertex grid
/// (vertex `4 r + c`), row-major, each `{tl, tr, bl, bl, tr, br}`.
const CORNER_INDICES: [u32; 54] = corner_indices();

/// [`CORNER_INDICES`]: quad `(r, c)` has `tl = 4 r + c`, `tr = tl + 1`,
/// `bl = tl + 4`, `br = tl + 5`.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_possible_truncation,
    reason = "a const loop over a fixed 54-entry table"
)]
const fn corner_indices() -> [u32; 54] {
    let mut out = [0u32; 54];
    let mut quad = 0;
    while quad < 9 {
        let tl = 4 * (quad / 3) + quad % 3;
        let corners = [tl, tl + 1, tl + 4, tl + 4, tl + 1, tl + 5];
        let mut k = 0;
        while k < 6 {
            out[quad as usize * 6 + k] = corners[k];
            k += 1;
        }
        quad += 1;
    }
    out
}

/// One axis of a nine-slice: the four grid lines in frame units and their four
/// texture coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliceAxis {
    /// `{lo, inner lo, inner hi, hi}` in frame units.
    pub pos: [f32; 4],
    /// The texture coordinate on each line.
    pub tex: [f32; 4],
}

impl SliceAxis {
    /// One axis of the grid.
    ///
    /// `lo`/`hi` are the rect's edges, the low / high margins (frame units,
    /// equal to texels) and `dim` the art's size on this axis in texels.
    /// Outer lines sit half a texel in. A rect narrower than its two margins
    /// splits them proportionally, and there the inner lines lose the
    /// half-texel inset.
    pub fn new(lo: f32, hi: f32, m_lo: f32, m_hi: f32, dim: f32) -> Self {
        let half = 0.5 / dim;
        let forward = hi > lo;
        let (in_lo, in_hi) = if forward {
            (lo + m_lo, hi - m_hi)
        } else {
            // A flipped rect mirrors its margins.
            (lo - m_lo, hi + m_hi)
        };
        let crossed = if forward {
            in_lo > in_hi
        } else {
            in_lo < in_hi
        };
        if crossed {
            let sum = m_lo + m_hi;
            let split = if sum > 0.0 {
                lo + (hi - lo) * m_lo / sum
            } else {
                lo
            };
            Self {
                pos: [lo, split, split, hi],
                tex: [
                    half,
                    (split - lo).abs() / dim,
                    1.0 - (hi - split).abs() / dim,
                    1.0 - half,
                ],
            }
        } else {
            let inner = 1.0 - 1.0 / dim;
            Self {
                pos: [lo, in_lo, in_hi, hi],
                tex: [
                    half,
                    half + inner * (m_lo / dim),
                    half + inner * (1.0 - m_hi / dim),
                    1.0 - half,
                ],
            }
        }
    }
}

/// A whole nine-slice grid in frame units, top-left origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSlice {
    /// Columns, left to right, with `u`.
    pub x: SliceAxis,
    /// Rows, top to bottom, with `v` (texture row 0 is the top).
    pub y: SliceAxis,
}

impl NineSlice {
    /// The 1-rect form: margins `art / 3` on every
    /// side. `None` for an empty art size.
    ///
    /// Eden draws any art size, because the size here is the decoded
    /// image's, not a literal.
    pub fn new(rect: Rect, art: [u32; 2]) -> Option<Self> {
        if art[0] == 0 || art[1] == 0 {
            return None;
        }
        let (dx, dy) = (to_f32(art[0]), to_f32(art[1]));
        let (mx, my) = (dx / 3.0, dy / 3.0);
        // The margins are symmetric, so only the direction v runs matters; it
        // is top-first here.
        Some(Self {
            x: SliceAxis::new(rect.x, rect.x + rect.w, mx, mx, dx),
            y: SliceAxis::new(rect.y, rect.y + rect.h, my, my, dy),
        })
    }

    /// The 16-vertex, 54-index mesh, in device pixels ([`UiScale::to_device`]).
    pub fn mesh(&self, scale: &UiScale, tex: TextureRef, colour: [u8; 4]) -> Mesh {
        let vertex_colour = colour32(colour);
        let mut vertices = Vec::with_capacity(16);
        for (&y, &v) in self.y.pos.iter().zip(&self.y.tex) {
            for (&x, &u) in self.x.pos.iter().zip(&self.x.tex) {
                let d = scale.to_device(Rect {
                    x,
                    y,
                    w: 0.0,
                    h: 0.0,
                });
                vertices.push(Vertex {
                    pos: Pos2::new(d.x, d.y),
                    uv: Pos2::new(u, v),
                    color: vertex_colour,
                });
            }
        }
        Mesh {
            indices: CORNER_INDICES.to_vec(),
            vertices,
            texture_id: TextureId::User(tex.0),
        }
    }
}

/// One cell of an image list: cell `index`, row-major
/// from the top-left, in a `sheet`-sized texture cut into `cell`-sized tiles.
#[derive(Clone, Copy, Debug)]
pub struct ImageCell {
    /// Cell number, row-major.
    pub index: u32,
    /// One cell's size in texels.
    pub cell: [u32; 2],
    /// The sheet's declared size in texels (the UV denominator).
    pub sheet: [u32; 2],
}

impl ImageCell {
    /// The cell's `{offset, extent}` in texels. A cell wider than the sheet
    /// counts as one column.
    pub fn texels(&self) -> ([u32; 2], [u32; 2]) {
        let cols = self.sheet[0].checked_div(self.cell[0]).unwrap_or(1).max(1);
        let col = self.index.checked_rem(cols).unwrap_or(0);
        let row = self.index.checked_div(cols).unwrap_or(0);
        (
            [
                col.saturating_mul(self.cell[0]),
                row.saturating_mul(self.cell[1]),
            ],
            self.cell,
        )
    }
}

/// An image's UVs: `(O + 0.5) / S` to
/// `(O + E − 0.5) / S` on each axis, as `[u0, v0, u1, v1]` with `v0` at the top.
pub fn image_uv(offset: [u32; 2], extent: [u32; 2], sheet: [u32; 2]) -> [f32; 4] {
    let axis = |s: u32, o: u32, e: u32| {
        let s = to_f32(s.max(1));
        let (o, e) = (to_f32(o), to_f32(e));
        ((o + 0.5) / s, (o + e - 0.5) / s)
    };
    let (u0, u1) = axis(sheet[0], offset[0], extent[0]);
    let (v0, v1) = axis(sheet[1], offset[1], extent[1]);
    [u0, v0, u1, v1]
}

/// `file_id` as a nine-slice over `rect`
/// (frame units). Draws nothing when the art is not available.
pub fn nine_slice(
    out: &mut DrawList,
    res: &mut Resources,
    file_id: u32,
    rect: Rect,
    scale: &UiScale,
    colour: [u8; 4],
    blend: Blend,
) {
    let Some((tex, size)) = res.image(file_id) else {
        return;
    };
    if let Some(grid) = NineSlice::new(rect, size) {
        out.push_mesh(grid.mesh(scale, tex, colour), blend);
    }
}

/// [`nine_slice`] at alpha blend, drawn upside down when `flip_v` (a drop
/// list opened above its bar: the art's border edge goes on top). The
/// margins are equal top and bottom, so the flip is reversing `v`.
pub fn nine_slice_flip(
    out: &mut DrawList,
    res: &mut Resources,
    file_id: u32,
    rect: Rect,
    scale: &UiScale,
    colour: [u8; 4],
    flip_v: bool,
) {
    let Some((tex, size)) = res.image(file_id) else {
        return;
    };
    if let Some(mut grid) = NineSlice::new(rect, size) {
        if flip_v {
            grid.y.tex.reverse();
        }
        out.push_mesh(grid.mesh(scale, tex, colour), Blend::Alpha);
    }
}

/// The whole image, or one image-list `cell`, stretched
/// over `rect` (frame units) with the half-texel inset. Draws nothing when the
/// art is not available.
#[expect(
    clippy::too_many_arguments,
    reason = "the contract signature, one argument per client parameter"
)]
pub fn image(
    out: &mut DrawList,
    res: &mut Resources,
    file_id: u32,
    cell: Option<ImageCell>,
    rect: Rect,
    scale: &UiScale,
    colour: [u8; 4],
    blend: Blend,
) {
    let Some((tex, size)) = res.image(file_id) else {
        return;
    };
    let uv = match cell {
        Some(cell) => {
            let (offset, extent) = cell.texels();
            image_uv(offset, extent, cell.sheet)
        }
        None => image_uv([0, 0], size, size),
    };
    out.push_quad(scale.to_device(rect), uv, tex, colour, blend);
}

/// A solid rectangle: the reserved
/// 1×1 white texture (`game::WHITE`) tinted by `colour`, straight alpha.
pub fn solid(out: &mut DrawList, rect: Rect, scale: &UiScale, colour: [u8; 4]) {
    out.push_quad(
        scale.to_device(rect),
        [0.5, 0.5, 0.5, 0.5],
        WHITE,
        colour,
        Blend::Alpha,
    );
}

// ---- pregame panels -------------------------------------------------------------

/// The pregame nav bar:
/// The archive `fileId 164426` (units `8549 0102`; 256×64 ATEX
/// DXT5, graded alpha, a gold rule near its top). Drawn by the character
/// select screen (layer 0), the login, account-create and account-edit bottom
/// bars (layer 1) and character creation.
pub const NAV_BAR: u32 = 164_426;
/// The nav bar's height: 64 units up from the frame's bottom edge,
/// whatever the frame's height.
pub const NAV_BAR_HEIGHT: f32 = 64.0;

/// The nav bar's rect for a frame: its full width, 64 units up from its
/// bottom edge (above the frame's top when the frame is shorter).
pub fn nav_bar_rect(frame: Rect) -> Rect {
    Rect {
        x: frame.x,
        y: frame.y + frame.h - NAV_BAR_HEIGHT,
        w: frame.w,
        h: NAV_BAR_HEIGHT,
    }
}

/// [`NAV_BAR`] whole (`{256, 64}`), stretched over [`nav_bar_rect`].
pub fn nav_bar(out: &mut DrawList, res: &mut Resources, frame: Rect, scale: &UiScale) {
    image(
        out,
        res,
        NAV_BAR,
        None,
        nav_bar_rect(frame),
        scale,
        [255; 4],
        Blend::Alpha,
    );
}

/// The character-select info panel (the info backdrop):
/// The archive `fileId 296984` (units `8d17 0104`; 128×128
/// ATEX DXT5, black with alpha fading left to right). The client fades the
/// whole info block, this panel with its text, in and out linearly over
/// 0.25 s;
/// Eden's `InfoBlock` (`screens/char_select.rs`) applies
/// that fade to this draw.
pub const INFO_PANEL: u32 = 296_984;
/// How far the panel rises above the info block's top: 36.
pub const INFO_PANEL_RISE: f32 = 36.0;

/// The info panel's rect for the info block's rect: the same, grown
/// [`INFO_PANEL_RISE`] upward.
pub fn info_panel_rect(info: Rect) -> Rect {
    Rect {
        x: info.x,
        y: info.y - INFO_PANEL_RISE,
        w: info.w,
        h: info.h + INFO_PANEL_RISE,
    }
}

/// [`INFO_PANEL`] whole (`{128, 128}`), stretched over
/// [`info_panel_rect`], layer 1, the text over it.
pub fn info_panel(out: &mut DrawList, res: &mut Resources, info: Rect, scale: &UiScale) {
    image(
        out,
        res,
        INFO_PANEL,
        None,
        info_panel_rect(info),
        scale,
        [255; 4],
        Blend::Alpha,
    );
}

/// The draw colour as a byte carrier: straight
/// values, never premultiplied.
pub(crate) fn colour32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])
}

/// Texture sizes and texel offsets are far below 2^24, so the conversion is
/// exact.
#[expect(
    clippy::cast_precision_loss,
    reason = "texel counts are < 2^24 and convert exactly"
)]
pub(crate) fn to_f32(v: u32) -> f32 {
    v as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::game::scale::{ScaleInputs, UiScaleLevel};

    const EPS: f32 = 1e-5;

    /// Every quad's two triangles cover its four grid vertices and share the
    /// `tr`-`bl` diagonal; the quads walk the 4 x 4 grid row-major.
    #[test]
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "grid arithmetic over 9 quads"
    )]
    fn the_corner_indices_are_nine_quads_split_on_one_diagonal() {
        for (quad, tris) in CORNER_INDICES.as_chunks::<6>().0.iter().enumerate() {
            let (r, c) = (quad / 3, quad % 3);
            let tl = u32::try_from(4 * r + c).unwrap();
            let (tr, bl, br) = (tl + 1, tl + 4, tl + 5);
            let (a, b) = tris.split_at(3);
            let mut all: Vec<u32> = tris.to_vec();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all, [tl, tr, bl, br], "quad {quad}");
            for tri in [a, b] {
                assert!(
                    tri.contains(&tr) && tri.contains(&bl),
                    "quad {quad}: {tri:?}"
                );
            }
        }
    }

    /// Large: 14/12 device pixels per unit.
    fn large() -> UiScale {
        UiScale {
            inputs: ScaleInputs {
                level: UiScaleLevel::Large,
                text_adjust: 0,
                dpi_step: 0,
                language: 0,
            },
            chrome: 14.0 / 12.0,
            px_per_unit: 14.0 / 12.0,
            font_unit: 12.0 / 14.0,
            screen: [1097.1, 685.7],
            device: [1280, 800],
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < EPS
    }

    fn assert_axis(axis: SliceAxis, pos: [f32; 4], tex: [f32; 4]) {
        for i in 0..4 {
            assert!(
                close(axis.pos[i], pos[i]),
                "pos[{i}] {:?} != {pos:?}",
                axis.pos
            );
            assert!(
                close(axis.tex[i], tex[i]),
                "tex[{i}] {:?} != {tex:?}",
                axis.tex
            );
        }
    }

    #[test]
    fn the_pregame_panels_sit_where_their_procs_put_them() {
        // A full-screen select frame at Normal: the bar is the bottom 64 units.
        let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(nav_bar_rect(screen), Rect::new(0.0, 736.0, 1280.0, 64.0));
        // A 38-unit login strip: the bar still 64 tall, overhanging upward.
        let strip = Rect::new(0.0, 762.0, 1280.0, 38.0);
        assert_eq!(nav_bar_rect(strip), Rect::new(0.0, 736.0, 1280.0, 64.0));
        // The info panel rises 36 above the Info frame.
        let info = Rect::new(15.0, 40.0, 300.0, 108.0);
        assert_eq!(info_panel_rect(info), Rect::new(15.0, 4.0, 300.0, 144.0));
        // Drawn whole with the half-texel inset, white.
        let mut res = crate::game::test_support::resources();
        for (id, w, h) in [(NAV_BAR, 256, 64), (INFO_PANEL, 128, 128)] {
            res.insert_image(crate::game::UiImage {
                file_id: id,
                width: w,
                height: h,
                rgba: std::sync::Arc::from(vec![9_u8; (w * h * 4) as usize]),
            });
        }
        let s = UiScale {
            px_per_unit: 1.0,
            chrome: 1.0,
            font_unit: 1.0,
            ..large()
        };
        let mut out = DrawList::new(s.to_device(screen));
        nav_bar(&mut out, &mut res, screen, &s);
        info_panel(&mut out, &mut res, info, &s);
        let d = out.draws();
        assert_eq!(d.len(), 2);
        let ys = |i: usize| {
            let v = &d[i].mesh.vertices;
            let lo = v.iter().map(|v| v.pos.y).fold(f32::MAX, f32::min);
            let hi = v.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max);
            (lo, hi)
        };
        // Device positions carry the D3D9 centre bias.
        let b = super::super::scale::PIXEL_CENTRE_BIAS;
        assert_eq!(ys(0), (736.0 + b, 800.0 + b));
        assert_eq!(ys(1), (4.0 + b, 148.0 + b));
        let u0 = d[0]
            .mesh
            .vertices
            .iter()
            .map(|v| v.uv.x)
            .fold(f32::MAX, f32::min);
        assert!(close(u0, 0.5 / 256.0));
    }

    /// 32×32 art: margins 32/3, half texel 1/64, inner lines at
    /// `1/64 + (31/32)·(1/3)` and `1/64 + (31/32)·(2/3)`.
    const T32: [f32; 4] = [
        1.0 / 64.0,
        1.0 / 64.0 + (31.0 / 32.0) / 3.0,
        1.0 / 64.0 + (31.0 / 32.0) * 2.0 / 3.0,
        63.0 / 64.0,
    ];

    #[test]
    fn nine_slice_grid_is_exact_for_a_wide_rect() {
        let g = NineSlice::new(
            Rect {
                x: 10.5,
                y: 20.25,
                w: 100.0,
                h: 24.0,
            },
            [32, 32],
        )
        .unwrap();
        let m = 32.0 / 3.0;
        assert_axis(g.x, [10.5, 10.5 + m, 110.5 - m, 110.5], T32);
        assert_axis(g.y, [20.25, 20.25 + m, 44.25 - m, 44.25], T32);
    }

    #[test]
    fn nine_slice_narrower_than_its_margins_splits_and_loses_the_inset() {
        // 16 units tall < 2 × 32/3: split at the proportional point, inner UVs
        // |split − lo| / dim with no half texel.
        let g = NineSlice::new(
            Rect {
                x: 0.0,
                y: 20.25,
                w: 64.0,
                h: 16.0,
            },
            [32, 32],
        )
        .unwrap();
        assert_axis(
            g.y,
            [20.25, 28.25, 28.25, 36.25],
            [1.0 / 64.0, 0.25, 0.75, 63.0 / 64.0],
        );
    }

    #[test]
    fn title_strip_margins_differ_per_axis() {
        // 134731 is 128×32: margins 42.67 × 10.67.
        let g = NineSlice::new(
            Rect {
                x: 0.0,
                y: 0.0,
                w: 406.0,
                h: 32.0,
            },
            [128, 32],
        )
        .unwrap();
        let mx = 128.0 / 3.0;
        assert_axis(
            g.x,
            [0.0, mx, 406.0 - mx, 406.0],
            [
                0.5 / 128.0,
                0.5 / 128.0 + (127.0 / 128.0) / 3.0,
                0.5 / 128.0 + (127.0 / 128.0) * 2.0 / 3.0,
                1.0 - 0.5 / 128.0,
            ],
        );
    }

    #[test]
    fn nine_slice_mesh_scales_positions_not_uvs_at_a_non_integer_factor() {
        let ppu = 14.0 / 12.0; // Large
        let g = NineSlice::new(
            Rect {
                x: 10.5,
                y: 20.25,
                w: 100.0,
                h: 24.0,
            },
            [32, 32],
        )
        .unwrap();
        let mesh = g.mesh(&large(), TextureRef(7), [255, 128, 64, 200]);
        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 54);
        assert_eq!(mesh.texture_id, TextureId::User(7));
        let m = 32.0 / 3.0;
        // Vertex (row 1, col 2): the inner top-right corner.
        let v = mesh.vertices[4 + 2];
        // Positions carry the D3D9 centre bias, after the scale.
        let b = super::super::scale::PIXEL_CENTRE_BIAS;
        assert!(close(v.pos.x, (110.5 - m) * ppu + b));
        assert!(close(v.pos.y, (20.25 + m) * ppu + b));
        assert!(close(v.uv.x, T32[2]));
        assert!(close(v.uv.y, T32[1]));
        // The colour is carried as-is, not premultiplied.
        assert_eq!(v.color.to_array(), [255, 128, 64, 200]);
        // Every index is in range and each cell is two triangles of its own quad.
        assert!(mesh.indices.iter().all(|&i| i < 16));
        assert_eq!(&mesh.indices[..6], &[0, 1, 4, 4, 1, 5]);
        assert_eq!(&mesh.indices[48..], &[10, 11, 14, 14, 11, 15]);
    }

    #[test]
    fn image_uv_insets_half_a_texel() {
        // Cell 4 of the 128×32 check sheet with 21×21 cells.
        let cell = ImageCell {
            index: 4,
            cell: [21, 21],
            sheet: [128, 32],
        };
        let (o, e) = cell.texels();
        assert_eq!((o, e), ([84, 0], [21, 21]));
        let uv = image_uv(o, e, cell.sheet);
        let want = [84.5 / 128.0, 0.5 / 32.0, 104.5 / 128.0, 20.5 / 32.0];
        for i in 0..4 {
            assert!(close(uv[i], want[i]), "{uv:?}");
        }
    }

    #[test]
    fn image_cell_wraps_rows() {
        let cell = ImageCell {
            index: 9,
            cell: [16, 16],
            sheet: [128, 32],
        };
        assert_eq!(cell.texels().0, [16, 16]);
    }

    #[test]
    fn empty_art_draws_nothing() {
        assert!(NineSlice::new(Rect::default(), [0, 32]).is_none());
    }
}
