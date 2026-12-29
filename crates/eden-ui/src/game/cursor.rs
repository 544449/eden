//! The mouse cursor: which one the client shows, and its OS-cursor image.
//!
//! The model:
//!
//! | Rule | Client | Here |
//! |---|---|---|
//! | Six system cursors, cursor id 0–5, the archive art | | [`SystemCursor`] |
//! | Over a frame's client area: that frame's own cursor, else the arrow | | [`select`], [`CursorTarget::Client`] |
//! | Over a non-client element: grips 4–11 by the table `{5,4,5,4,3,2,3,2}`, anything else the arrow | | [`select`] |
//! | While a button is held the cursor's owner does not change | | the tree passes the CAPTURED target |
//! | Hardware cursor, 32×32, mask `alpha < 0x80`, no UI scale | | [`cursor_image`] |
//! | GWToolbox's "Guild Wars cursor size" 16–64 | `MouseFix::ScaleCursor` | [`scale_cursor`], [`CursorImages::set_side`] |
//! | Hidden during mouse-look, position restored after | the client's mouse-look | [`CursorKind::Hidden`]; `eden-platform`'s `capture_pointer` |
//!
//! Some widgets set their own art ([`CursorKind::Art`]), among them the
//! inventory slot, the world map frame and the skill slot.

use super::ui_art::UiImage;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Cursor id: the six registered cursors, in order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SystemCursor {
    /// 0: the gauntlet arrow; every frame's default.
    #[default]
    Arrow = 0,
    /// 1: the pointing hand.
    Hand = 1,
    /// 2: ↔, left and right resize grips.
    SizeHorizontal = 2,
    /// 3: ↕, top and bottom resize grips.
    SizeVertical = 3,
    /// 4: ⤢, the top-right and bottom-left corner grips.
    SizeNeSw = 4,
    /// 5: ⤡, the top-left and bottom-right corner grips.
    SizeNwSe = 5,
}

impl SystemCursor {
    /// All six, in cursor id order.
    pub const ALL: [Self; 6] = [
        Self::Arrow,
        Self::Hand,
        Self::SizeHorizontal,
        Self::SizeVertical,
        Self::SizeNeSw,
        Self::SizeNwSe,
    ];

    /// Cursor id value → cursor; `None` past 5.
    pub const fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(Self::Arrow),
            1 => Some(Self::Hand),
            2 => Some(Self::SizeHorizontal),
            3 => Some(Self::SizeVertical),
            4 => Some(Self::SizeNeSw),
            5 => Some(Self::SizeNwSe),
            _ => None,
        }
    }

    /// The archive file id.
    pub const fn file_id(self) -> u32 {
        match self {
            Self::Arrow => 8957,
            Self::Hand => 134_682,
            Self::SizeHorizontal => 134_688,
            Self::SizeVertical => 134_690,
            Self::SizeNeSw => 134_692,
            Self::SizeNwSe => 134_694,
        }
    }

    /// The registered hotspot, in cursor-image pixels.
    pub const fn hotspot(self) -> [u16; 2] {
        match self {
            Self::Arrow => [0, 0],
            Self::Hand => [8, 0],
            _ => [16, 16],
        }
    }

    /// The grip cursor for a resize edge: `x` −1 left, 1 right, 0 none; `y` −1
    /// top, 1 bottom, 0 none (screen orientation, y down). `None` for `(0, 0)`.
    ///
    /// The client's grip elements 4–11 map through `{5,4,5,4,3,2,3,2}`: each
    /// corner pair shares a diagonal, 8/10 (the pair whose drag zeroes the
    /// other axis) take ↕ and 9/11 take ↔.
    pub const fn for_grip(x: i8, y: i8) -> Option<Self> {
        match (x.signum(), y.signum()) {
            (0, 0) => None,
            (_, 0) => Some(Self::SizeHorizontal),
            (0, _) => Some(Self::SizeVertical),
            (-1, -1) | (1, 1) => Some(Self::SizeNwSe),
            _ => Some(Self::SizeNeSw),
        }
    }
}

/// The hero flag cursors' hotspot.
const HERO_FLAG_HOTSPOT: [u16; 2] = [0, 0];

/// What the cursor shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CursorKind {
    /// One of the six registered cursors.
    System(SystemCursor),
    /// A frame's own art.
    Art {
        /// The archive file id.
        file_id: u32,
        /// Hotspot in cursor-image pixels.
        hotspot: [u16; 2],
    },
    /// A frame's art with overlays on it.
    Layered {
        /// The archive file ids, bottom first; 0 for none.
        files: [u32; 3],
        /// Hotspot in cursor-image pixels.
        hotspot: [u16; 2],
    },
    /// No cursor (a mouse-look).
    Hidden,
    /// (**OURS**): hero `number`'s flag cursor, numbered
    /// ([`super::flag_numbers::cursor_flag`] over heroes 1–3's cursors).
    HeroFlag {
        /// 4–7.
        number: u8,
    },
}

impl Default for CursorKind {
    fn default() -> Self {
        Self::System(SystemCursor::Arrow)
    }
}

impl CursorKind {
    /// The arrow.
    pub const ARROW: Self = Self::System(SystemCursor::Arrow);
    /// The hand, over a link in a text.
    pub const HAND: Self = Self::System(SystemCursor::Hand);

    /// The art to load, bottom first (0: none), and its hotspot; `None` for
    /// [`Self::Hidden`].
    pub const fn art(self) -> Option<([u32; 3], [u16; 2])> {
        match self {
            Self::System(s) => Some(([s.file_id(), 0, 0], s.hotspot())),
            Self::Art { file_id, hotspot } => Some(([file_id, 0, 0], hotspot)),
            Self::Layered { files, hotspot } => Some((files, hotspot)),
            Self::Hidden | Self::HeroFlag { .. } => None,
        }
    }
}

/// What is under the pointer, as the cursor rules see it. The tree fills it
/// from its hit-test, or from the capture while a button is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorTarget {
    /// The pointer is not over the window.
    Outside,
    /// A frame's client area, with the cursor that frame set (`None`: never
    /// set, or reset to the default).
    Client {
        /// The frame's own cursor.
        own: Option<CursorKind>,
    },
    /// A window caption (element 12).
    Caption,
    /// A resize grip (elements 4–11); signs as [`SystemCursor::for_grip`].
    Grip {
        /// −1 left, 1 right, 0 neither.
        x: i8,
        /// −1 top, 1 bottom, 0 neither.
        y: i8,
    },
    /// A button in the non-client area (elements 14–18, e.g. close).
    NonclientButton,
}

/// The cursor for `target`.
///
/// Client area: the frame's own cursor, else the arrow. Non-client: the grip table, else the
/// arrow — a caption or a close button does not change it.
pub fn select(target: CursorTarget) -> CursorKind {
    match target {
        CursorTarget::Client { own } => own.unwrap_or(CursorKind::ARROW),
        CursorTarget::Grip { x, y } => {
            CursorKind::System(SystemCursor::for_grip(x, y).unwrap_or(SystemCursor::Arrow))
        }
        CursorTarget::Outside | CursorTarget::Caption | CursorTarget::NonclientButton => {
            CursorKind::ARROW
        }
    }
}

/// Why a cursor image was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorImageError {
    /// Width or height is 0 or larger than [`MAX_CURSOR_SIDE`].
    Size([u32; 2]),
    /// `rgba` is not `width × height × 4` bytes.
    Length {
        /// What the size needs.
        expected: usize,
        /// What was given.
        actual: usize,
    },
    /// The hotspot is outside the image.
    Hotspot([u16; 2]),
}

impl std::fmt::Display for CursorImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size([w, h]) => write!(f, "cursor image is {w}x{h}"),
            Self::Length { expected, actual } => {
                write!(f, "cursor image has {actual} bytes, needs {expected}")
            }
            Self::Hotspot([x, y]) => write!(f, "cursor hotspot ({x}, {y}) is outside the image"),
        }
    }
}

impl std::error::Error for CursorImageError {}

/// Largest side handed to the OS. The client builds every hardware cursor
/// 32×32; Eden passes any art up to this size through at its own size.
pub const MAX_CURSOR_SIDE: u32 = 256;

/// The client's transparency test for the cursor mask: `alpha < 0x80` is
/// transparent.
pub const CURSOR_ALPHA_THRESHOLD: u8 = 0x80;

/// Straight RGBA8 art → an OS cursor image, as the client builds its hardware
/// cursor: alpha thresholded at [`CURSOR_ALPHA_THRESHOLD`] to 0 or 255, colour
/// zeroed where transparent, native pixels (no UI scale).
///
/// # Errors
///
/// [`CursorImageError`] when a side is 0 or over [`MAX_CURSOR_SIDE`], the
/// buffer length does not match the size, or the hotspot is outside the image.
pub fn cursor_image(
    image: &UiImage,
    hotspot: [u16; 2],
) -> Result<egui::CustomCursorImage, CursorImageError> {
    let side = |v: u32| {
        u16::try_from(v)
            .ok()
            .filter(|&s| s != 0 && u32::from(s) <= MAX_CURSOR_SIDE)
    };
    let (Some(width), Some(height)) = (side(image.width), side(image.height)) else {
        return Err(CursorImageError::Size([image.width, image.height]));
    };
    let expected = usize::from(width)
        .saturating_mul(usize::from(height))
        .saturating_mul(4);
    if image.rgba.len() != expected {
        return Err(CursorImageError::Length {
            expected,
            actual: image.rgba.len(),
        });
    }
    if hotspot[0] >= width || hotspot[1] >= height {
        return Err(CursorImageError::Hotspot(hotspot));
    }
    let (texels, _) = image.rgba.as_chunks::<4>();
    let rgba: Vec<u8> = texels
        .iter()
        .flat_map(|&[r, g, b, a]| {
            if a >= CURSOR_ALPHA_THRESHOLD {
                [r, g, b, 255]
            } else {
                [0, 0, 0, 0]
            }
        })
        .collect();
    Ok(egui::CustomCursorImage {
        rgba: Arc::from(rgba),
        size: [width, height],
        hotspot,
    })
}

/// `over` blended on `base` from the top-left corner, both in their own
/// pixels; what reaches past `base` is cut off.
fn overlaid(base: &UiImage, over: &UiImage) -> UiImage {
    let row = |image: &UiImage| {
        let width = usize::try_from(image.width).unwrap_or(0);
        width.saturating_mul(4).max(1)
    };
    let mut rgba = base.rgba.to_vec();
    let rows = rgba.chunks_exact_mut(row(base));
    for (to, from) in rows.zip(over.rgba.chunks_exact(row(over))) {
        let (to, _) = to.as_chunks_mut::<4>();
        for (to, from) in to.iter_mut().zip(from.as_chunks::<4>().0) {
            let [r, g, b, a] = *from;
            for (d, s) in to.iter_mut().zip([r, g, b, u8::MAX]) {
                let mixed = u16::from(s).saturating_mul(u16::from(a)).saturating_add(
                    u16::from(*d).saturating_mul(u16::from(u8::MAX.saturating_sub(a))),
                );
                *d = u8::try_from(mixed.div_euclid(u16::from(u8::MAX))).unwrap_or(u8::MAX);
            }
        }
    }
    UiImage {
        rgba: rgba.into(),
        ..base.clone()
    }
}

/// GWToolbox's "Guild Wars cursor size" (`MouseFix.cpp` 517, 16–64,
/// default 32): the client's 32×32 cursor.
pub const CURSOR_SIDE: [u16; 3] = [32, 16, 64];

/// `MouseFix`'s `ScaleCursor` (297–343): the image stretched to `side` ×
/// `side` as `StretchBlt` in `WHITEONBLACK` mode does it (`ScaleBitmap`
/// 228–295). Growing repeats pixels; shrinking ORs the colours of the
/// pixels that fall on one, and the mask's bits too, so one transparent
/// pixel among them leaves it transparent. The hotspot is kept as it was
/// (`CreateIconIndirect` with the original `ICONINFO`), held inside the
/// image (**OURS**: an OS cursor needs it there).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "pixel coordinates of a cursor at most 256 a side"
)]
pub fn scale_cursor(image: &egui::CustomCursorImage, side: u16) -> egui::CustomCursorImage {
    let [w, h] = image.size;
    if side == 0 || (w == side && h == side) || w == 0 || h == 0 {
        return image.clone();
    }
    // The source pixels one output pixel takes on an axis of `from`.
    let span = |d: u16, from: u16| -> std::ops::Range<usize> {
        let (d, from, to) = (usize::from(d), usize::from(from), usize::from(side));
        if from > to {
            // Each source pixel `s` lands on `s * to / from`.
            d.saturating_mul(from).div_ceil(to)..(d + 1).saturating_mul(from).div_ceil(to)
        } else {
            let s = d.saturating_mul(from) / to;
            s..s + 1
        }
    };
    let width = usize::from(w);
    let mut rgba = Vec::with_capacity(usize::from(side) * usize::from(side) * 4);
    for dy in 0..side {
        for dx in 0..side {
            let mut colour = [0_u8; 3];
            let mut opaque = true;
            for sy in span(dy, h) {
                for sx in span(dx, w) {
                    let at = (sy * width + sx) * 4;
                    let Some(&[r, g, b, a]) = image
                        .rgba
                        .get(at..at + 4)
                        .and_then(|p| <&[u8; 4]>::try_from(p).ok())
                    else {
                        continue;
                    };
                    colour = [colour[0] | r, colour[1] | g, colour[2] | b];
                    opaque &= a == 255;
                }
            }
            if opaque {
                rgba.extend_from_slice(&[colour[0], colour[1], colour[2], 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    let last = side.saturating_sub(1);
    egui::CustomCursorImage {
        rgba: Arc::from(rgba),
        size: [side, side],
        hotspot: [image.hotspot[0].min(last), image.hotspot[1].min(last)],
    }
}

/// The stand-in `egui` icon when the art cannot be read (no archive).
pub const fn fallback_icon(kind: CursorKind) -> egui::CursorIcon {
    match kind {
        CursorKind::System(SystemCursor::Hand) => egui::CursorIcon::PointingHand,
        CursorKind::System(SystemCursor::SizeHorizontal) => egui::CursorIcon::ResizeHorizontal,
        CursorKind::System(SystemCursor::SizeVertical) => egui::CursorIcon::ResizeVertical,
        CursorKind::System(SystemCursor::SizeNeSw) => egui::CursorIcon::ResizeNeSw,
        CursorKind::System(SystemCursor::SizeNwSe) => egui::CursorIcon::ResizeNwSe,
        CursorKind::Hidden => egui::CursorIcon::None,
        CursorKind::System(SystemCursor::Arrow)
        | CursorKind::Art { .. }
        | CursorKind::Layered { .. }
        | CursorKind::HeroFlag { .. } => egui::CursorIcon::Default,
    }
}

/// Converted cursor images, one per kind. The platform dedupes OS cursors by
/// the `Arc` pointer, so reusing these is what keeps it from rebuilding one
/// every frame.
#[derive(Debug, Default)]
pub struct CursorImages {
    images: BTreeMap<CursorKind, Option<egui::CustomCursorImage>>,
    /// "Guild Wars cursor size" ([`Self::set_side`]); 0 is the default 32.
    side: u16,
}

impl CursorImages {
    /// GWToolbox's "Guild Wars cursor size" ([`CURSOR_SIDE`]): a change
    /// builds every cursor again at that size ([`scale_cursor`]).
    pub fn set_side(&mut self, side: u16) {
        let side = side.clamp(CURSOR_SIDE[1], CURSOR_SIDE[2]);
        if self.side != side {
            self.side = side;
            self.images.clear();
        }
    }

    /// `image` built at `side` (0 or 32: as it is; `MouseFix` leaves the
    /// cursor alone at 32).
    fn sized(side: u16, image: egui::CustomCursorImage) -> egui::CustomCursorImage {
        if side == 0 || side == CURSOR_SIDE[0] {
            image
        } else {
            scale_cursor(&image, side)
        }
    }

    /// The image for `kind`; `art` is asked for its files once per kind.
    /// `None` for [`CursorKind::Hidden`] or unreadable art (remembered); an
    /// unreadable overlay is left out.
    pub fn image(
        &mut self,
        kind: CursorKind,
        mut art: impl FnMut(u32) -> Option<Arc<UiImage>>,
    ) -> Option<egui::CustomCursorImage> {
        let side = self.side;
        if let CursorKind::HeroFlag { number } = kind {
            return self
                .images
                .entry(kind)
                .or_insert_with(|| {
                    use eden_client::maps::compass::flags::{
                        CURSOR_HERO_1, CURSOR_HERO_2, CURSOR_HERO_3,
                    };
                    let [a, b, c] = [CURSOR_HERO_1, CURSOR_HERO_2, CURSOR_HERO_3].map(&mut art);
                    let digits = art(super::flag_numbers::DIGITS)?;
                    let (a, b, c) = (a?, b?, c?);
                    let img = super::flag_numbers::cursor_flag([&*a, &*b, &*c], &digits, number)?;
                    cursor_image(&img, HERO_FLAG_HOTSPOT)
                        .ok()
                        .map(|c| Self::sized(side, c))
                })
                .clone();
        }
        let ([file_id, over @ ..], hotspot) = kind.art()?;
        self.images
            .entry(kind)
            .or_insert_with(|| {
                let mut image = art(file_id)?;
                for over in over.into_iter().filter(|&f| f != 0).filter_map(&mut art) {
                    image = Arc::new(overlaid(&image, &over));
                }
                let cursor = cursor_image(&image, hotspot).ok()?;
                Some(Self::sized(side, cursor))
            })
            .clone()
    }

    /// Writes `kind` into a frame's platform output: the art as
    /// `cursor_image`, else [`fallback_icon`]; [`CursorKind::Hidden`] clears
    /// the image and sets `CursorIcon::None`.
    pub fn apply(
        &mut self,
        kind: CursorKind,
        out: &mut egui::PlatformOutput,
        art: impl FnMut(u32) -> Option<Arc<UiImage>>,
    ) {
        let image = self.image(kind, art);
        out.cursor_icon = if image.is_some() {
            egui::CursorIcon::Default
        } else {
            fallback_icon(kind)
        };
        out.cursor_image = image;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: u32, h: u32, rgba: Vec<u8>) -> UiImage {
        UiImage {
            file_id: 1,
            width: w,
            height: h,
            rgba: Arc::from(rgba),
        }
    }

    #[test]
    fn grip_edges_and_corners_select_the_resize_cursors() {
        let sel = |x, y| select(CursorTarget::Grip { x, y });
        let sys = CursorKind::System;
        assert_eq!(sel(-1, 0), sys(SystemCursor::SizeHorizontal));
        assert_eq!(sel(1, 0), sys(SystemCursor::SizeHorizontal));
        assert_eq!(sel(0, -1), sys(SystemCursor::SizeVertical));
        assert_eq!(sel(0, 1), sys(SystemCursor::SizeVertical));
        assert_eq!(sel(-1, -1), sys(SystemCursor::SizeNwSe));
        assert_eq!(sel(1, 1), sys(SystemCursor::SizeNwSe));
        assert_eq!(sel(1, -1), sys(SystemCursor::SizeNeSw));
        assert_eq!(sel(-1, 1), sys(SystemCursor::SizeNeSw));
        assert_eq!(sel(0, 0), CursorKind::ARROW);
    }

    #[test]
    fn caption_button_background_and_outside_show_the_arrow() {
        for t in [
            CursorTarget::Caption,
            CursorTarget::NonclientButton,
            CursorTarget::Outside,
            CursorTarget::Client { own: None },
        ] {
            assert_eq!(select(t), CursorKind::ARROW, "{t:?}");
        }
    }

    #[test]
    fn client_area_shows_the_frames_own_cursor() {
        let hand = CursorKind::System(SystemCursor::Hand);
        assert_eq!(select(CursorTarget::Client { own: Some(hand) }), hand);
        let art = CursorKind::Art {
            file_id: 134_684,
            hotspot: [6, 6],
        };
        assert_eq!(select(CursorTarget::Client { own: Some(art) }), art);
    }

    /// `ScaleCursor`: growing repeats pixels and keeps the hotspot;
    /// shrinking ORs the colours and leaves a pixel transparent when any of
    /// its sources is. **Fails if** the hotspot is scaled, a shrunk pixel
    /// averages, or a part-transparent block stays opaque.
    #[test]
    fn the_cursor_size_stretches_as_gwtoolbox_s_stretch_blt() {
        let opaque = |r: u8| [r, 0, 0, 255];
        let clear = [0, 0, 0, 0];
        let src = |px: [[u8; 4]; 4], hotspot| egui::CustomCursorImage {
            rgba: Arc::from(px.concat()),
            size: [2, 2],
            hotspot,
        };
        let grown = scale_cursor(&src([opaque(1), opaque(2), opaque(4), clear], [1, 1]), 4);
        assert_eq!(grown.size, [4, 4]);
        assert_eq!(grown.hotspot, [1, 1], "kept, not scaled");
        assert_eq!(
            &grown.rgba[..16],
            &[opaque(1), opaque(1), opaque(2), opaque(2)].concat()[..]
        );
        assert_eq!(&grown.rgba[60..], &clear[..]);
        let shrunk = scale_cursor(
            &src([opaque(1), opaque(2), opaque(4), opaque(8)], [1, 1]),
            1,
        );
        assert_eq!(
            (&*shrunk.rgba, shrunk.hotspot),
            (&[15, 0, 0, 255][..], [0, 0])
        );
        let holed = scale_cursor(&src([opaque(1), opaque(2), opaque(4), clear], [0, 0]), 1);
        assert_eq!(&*holed.rgba, &clear[..]);
        let mut images = CursorImages::default();
        images.set_side(8);
        assert_eq!(images.side, CURSOR_SIDE[1], "clamped to 16");
    }

    #[test]
    fn image_thresholds_alpha_like_the_client_mask() {
        let mut rgba = vec![0_u8; 2 * 2 * 4];
        rgba[..4].copy_from_slice(&[10, 20, 30, 0x7f]); // transparent: below 0x80
        rgba[4..8].copy_from_slice(&[40, 50, 60, 0x80]); // opaque
        rgba[8..12].copy_from_slice(&[70, 80, 90, 255]);
        rgba[12..].copy_from_slice(&[1, 2, 3, 0]);
        let out = cursor_image(&img(2, 2, rgba), [1, 0]).expect("valid");
        assert_eq!(out.size, [2, 2]);
        assert_eq!(out.hotspot, [1, 0]);
        assert_eq!(
            &*out.rgba,
            &[0, 0, 0, 0, 40, 50, 60, 255, 70, 80, 90, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn image_is_native_pixels_at_32() {
        let out = cursor_image(&img(32, 32, vec![255; 32 * 32 * 4]), [16, 16]).expect("valid");
        assert_eq!(out.size, [32, 32]);
        assert_eq!(out.rgba.len(), 32 * 32 * 4);
    }

    #[test]
    fn malformed_images_are_refused() {
        assert_eq!(
            cursor_image(&img(0, 32, vec![]), [0, 0]),
            Err(CursorImageError::Size([0, 32]))
        );
        assert_eq!(
            cursor_image(&img(257, 1, vec![0; 257 * 4]), [0, 0]),
            Err(CursorImageError::Size([257, 1]))
        );
        assert_eq!(
            cursor_image(&img(2, 2, vec![0; 15]), [0, 0]),
            Err(CursorImageError::Length {
                expected: 16,
                actual: 15
            })
        );
        assert_eq!(
            cursor_image(&img(2, 2, vec![0; 16]), [2, 0]),
            Err(CursorImageError::Hotspot([2, 0]))
        );
    }

    #[test]
    fn images_are_converted_once_and_shared() {
        let mut cache = CursorImages::default();
        let mut asked = Vec::new();
        let mut fetch = |id: u32| {
            asked.push(id);
            Some(Arc::new(img(32, 32, vec![255; 32 * 32 * 4])))
        };
        let a = cache.image(CursorKind::ARROW, &mut fetch).expect("art");
        let b = cache.image(CursorKind::ARROW, &mut fetch).expect("art");
        assert!(Arc::ptr_eq(&a.rgba, &b.rgba));
        assert_eq!(asked, [8957]);
    }

    /// An overlay lies on the art from its top-left corner, blended by its
    /// alpha and cut at the art's edge; one that cannot be read is left out.
    #[test]
    fn overlays_lie_on_the_art() {
        let kind = CursorKind::Layered {
            files: [1, 2, 0],
            hotspot: [1, 1],
        };
        let base = [[200, 0, 0, 255], [200, 0, 0, 255], [0; 4], [0; 4]].concat();
        let clear = [9, 9, 9, 0];
        let green = [0, 100, 0, 255];
        let over = [clear, green, green, green, [0, 0, 0, 51], green].concat();
        let read = |with_overlay: bool| {
            CursorImages::default()
                .image(kind, |id| match id {
                    1 => Some(Arc::new(img(2, 2, base.clone()))),
                    2 if with_overlay => Some(Arc::new(img(3, 2, over.clone()))),
                    _ => None,
                })
                .expect("the art")
        };
        let both = read(true);
        assert_eq!((both.size, both.hotspot), ([2, 2], [1, 1]));
        assert_eq!(
            &*both.rgba,
            &[[200, 0, 0, 255], green, green, [0; 4]].concat()[..]
        );
        assert_eq!(&*read(false).rgba, &base[..]);
    }

    #[test]
    fn apply_falls_back_to_egui_icons_and_hides() {
        let mut cache = CursorImages::default();
        let mut out = egui::PlatformOutput::default();
        cache.apply(
            CursorKind::System(SystemCursor::SizeVertical),
            &mut out,
            |_| None,
        );
        assert_eq!(out.cursor_image, None);
        assert_eq!(out.cursor_icon, egui::CursorIcon::ResizeVertical);

        cache.apply(CursorKind::ARROW, &mut out, |_| {
            Some(Arc::new(img(32, 32, vec![255; 32 * 32 * 4])))
        });
        assert!(out.cursor_image.is_some());
        assert_eq!(out.cursor_icon, egui::CursorIcon::Default);

        cache.apply(CursorKind::Hidden, &mut out, |_| unreachable!());
        assert_eq!(out.cursor_image, None);
        assert_eq!(out.cursor_icon, egui::CursorIcon::None);
    }
}
