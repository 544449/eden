//! The launcher's CPU canvas — the client's download
//! control set drawn into an RGBA buffer, no GPU, no window.
//!
//! The art (logo, folder icon) is never shipped: it comes from the user's game executable at
//! runtime or not at all.
//!
//! | Here | What it is |
//! |---|---|
//! | [`Canvas::pattern`] | the stripes: the integer DPI cell, `colours[k % count]` per column run |
//! | [`Canvas::fill`] | a fill: `(a·c + (255−a)·d + 128) / 255` per channel |
//! | [`Canvas::frame`] | a frame `t` logical pixels thick; a window's frame has `t = 2` |
//! | [`Canvas::frame_dotted`] | a dotted frame: every other pixel |
//! | [`Canvas::bevel`] | a box with a light and a dark edge |
//! | [`Canvas::button`] | a button |
//! | [`Canvas::progress`] | the progress line: `{l, t, l + ((r−l)·v >> 12), b}` |
//! | [`Canvas::image`] | an image over [`dxt1::decode`] |
//! | [`text::TextPainter`] | text as GDI draws it, over `epaint`'s CPU atlas |
//!
//! The text face is the one Windows maps `"MS Shell Dlg"` to when the caller hands it in
//! (`TextPainter::with_face`), else **divergence**: `epaint`'s default face.
//!
//! Coordinates are the client's logical 512×360 space; every rect is scaled `x · devW / W`.
//! [`launcher`] lays out `eden_client::setup::machine::Screen`s with these controls.

pub mod dxt1;
pub mod launcher;
pub mod text;

#[cfg(test)]
mod tests;

/// The client's logical window width.
pub const LOGICAL_W: u32 = 512;
/// The client's logical window height.
pub const LOGICAL_H: u32 = 360;

/// A colour, `0xAARRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Argb(pub u32);

impl Argb {
    /// Alpha.
    pub fn a(self) -> u8 {
        self.0.to_be_bytes()[0]
    }
    /// Red.
    pub fn r(self) -> u8 {
        self.0.to_be_bytes()[1]
    }
    /// Green.
    pub fn g(self) -> u8 {
        self.0.to_be_bytes()[2]
    }
    /// Blue.
    pub fn b(self) -> u8 {
        self.0.to_be_bytes()[3]
    }

    /// Each colour channel plus `delta`, clamped to `0..=255`; alpha kept (a box's light and dark
    /// edge colours).
    #[must_use]
    pub fn offset(self, delta: i32) -> Self {
        let ch = |c: u8| -> u32 {
            u32::try_from(i32::from(c).saturating_add(delta).clamp(0, 255)).unwrap_or(0)
        };
        Self(
            (u32::from(self.a()) << 24) | (ch(self.r()) << 16) | (ch(self.g()) << 8) | ch(self.b()),
        )
    }

    /// Each colour channel halved; alpha kept (the box draw's outer dark line).
    #[must_use]
    pub fn halved(self) -> Self {
        Self((self.0 & 0xFF00_0000) | ((self.0 >> 1) & 0x007F_7F7F))
    }

    /// The same colour with alpha scaled by `coverage / 255`.
    #[must_use]
    #[allow(
        clippy::integer_division,
        reason = "the client's truncating integer formula"
    )]
    pub fn with_coverage(self, coverage: u8) -> Self {
        let a = u32::from(self.a()).saturating_mul(u32::from(coverage)) / 255;
        Self((a << 24) | (self.0 & 0x00FF_FFFF))
    }
}

/// A logical rect `{l, t, r, b}`, right and bottom exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub l: u32,
    /// Top.
    pub t: u32,
    /// Right (exclusive).
    pub r: u32,
    /// Bottom (exclusive).
    pub b: u32,
}

impl Rect {
    /// `{l, t, r, b}`.
    pub const fn new(l: u32, t: u32, r: u32, b: u32) -> Self {
        Self { l, t, r, b }
    }

    /// Shrunk by `d` on every side (saturating).
    #[must_use]
    pub fn inset(self, d: u32) -> Self {
        Self {
            l: self.l.saturating_add(d),
            t: self.t.saturating_add(d),
            r: self.r.saturating_sub(d).max(self.l.saturating_add(d)),
            b: self.b.saturating_sub(d).max(self.t.saturating_add(d)),
        }
    }

    /// Width.
    pub fn width(self) -> u32 {
        self.r.saturating_sub(self.l)
    }

    /// Height.
    pub fn height(self) -> u32 {
        self.b.saturating_sub(self.t)
    }
}

/// The four stripe colours of the choose-folder and option-list screens, in order.
pub const STRIPES: [Argb; 4] = [
    Argb(0xff73_7373),
    Argb(0xff73_7373),
    Argb(0xff7d_7d7d),
    Argb(0xff7d_7d7d),
];

/// The integer cell of the pattern / the image on a `dev_w` × `dev_h` canvas:
/// `max(1, min(devW / W, devH / H))`.
#[allow(
    clippy::integer_division,
    reason = "the client's truncating integer formula"
)]
#[must_use]
pub fn cell_of(dev_w: u32, dev_h: u32) -> u32 {
    (dev_w / LOGICAL_W).min(dev_h / LOGICAL_H).max(1)
}

/// The most texels [`screen_stripes`] makes (a stripe under a screen pixel
/// wide on a very wide screen gives none).
pub const SCREEN_STRIPES_MAX: usize = 8192;

/// [`STRIPES`] continued across a whole screen behind the launcher frame
/// (**OURS**: the frame is letterboxed on a phone): one texel per stripe,
/// sampled `nearest` on a quad over the screen's full width, `u` running
/// from `u[0]` at the screen's left edge to `u[1]` at its right.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenStripes {
    /// One row of RGBA texels, one per stripe.
    pub texels: Vec<u8>,
    /// Texels in the row.
    pub width: u32,
    /// `u` at the screen's left and right edges.
    pub u: [f32; 2],
}

/// The stripes for a `screen_w`-pixel-wide screen whose launcher frame, a
/// `frame_dev` canvas, is shown `frame_w` pixels wide from `frame_x`. Each
/// stripe is the frame's own on-screen width ([`cell_of`] canvas pixels,
/// scaled by `frame_w / frame_dev[0]`) and in the frame's phase: the stripe
/// starting at `frame_x` is the frame's column 0 ([`Canvas::pattern`]), so
/// nothing seams at its edges. `None` for an empty frame, or a row longer
/// than [`SCREEN_STRIPES_MAX`].
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "screen pixels and stripe counts, bounded by SCREEN_STRIPES_MAX"
)]
pub fn screen_stripes(
    screen_w: f32,
    frame_x: f32,
    frame_w: f32,
    frame_dev: [u32; 2],
) -> Option<ScreenStripes> {
    if frame_dev[0] == 0 || frame_w <= 0.0 || screen_w <= 0.0 {
        return None;
    }
    let stripe = cell_of(frame_dev[0], frame_dev[1]) as f32 * frame_w / frame_dev[0] as f32;
    // The stripe index (fractional) at the screen's left edge, and the first
    // whole stripe at or left of it.
    let left = -frame_x / stripe;
    let first = left.floor();
    let count = (screen_w / stripe).ceil() + 1.0;
    if !count.is_finite() || count > SCREEN_STRIPES_MAX as f32 {
        return None;
    }
    let width = count as usize;
    let first = first as i64;
    let len = i64::try_from(STRIPES.len()).unwrap_or(1);
    let mut texels = Vec::with_capacity(width.saturating_mul(4));
    for i in 0..i64::try_from(width).unwrap_or(0) {
        let k = first.saturating_add(i).rem_euclid(len);
        let c = STRIPES
            .get(usize::try_from(k).unwrap_or(0))
            .copied()
            .unwrap_or(BTN_FACE);
        texels.extend_from_slice(&[c.r(), c.g(), c.b(), 0xFF]);
    }
    let first = first as f32;
    Some(ScreenStripes {
        texels,
        width: width as u32,
        u: [
            (left - first) / count,
            ((screen_w - frame_x) / stripe - first) / count,
        ],
    })
}

/// The DIB's pre-fill: **Eden's own** stand-in for the operating system's
/// button-face colour (the classic `#D4D0C8`), which the stripes cover anyway.
pub const BTN_FACE: Argb = Argb(0xFFD4_D0C8);

/// The control flags.
pub mod flags {
    /// A push button.
    pub const BUTTON: u32 = 0x1;
    /// The default control (the "OK" of the choose-folder screen).
    pub const DEFAULT_CONTROL: u32 = 0x4;
    /// Takes the mouse.
    pub const INTERACTIVE: u32 = 0x8;
    /// A tab stop.
    pub const TAB_STOP: u32 = 0x10;
    /// Drawn as the default: a black frame, the bevel inset by 1.
    pub const DEFAULT: u32 = 0x20;
    /// Pressed: the bevel inverted, the label moved by 1.
    pub const PRESSED: u32 = 0x40;
    /// Keyboard focus: a dotted frame inset 4; a text button's second colour.
    pub const FOCUS: u32 = 0x80;
    /// The mouse is over it: a text button underlines.
    pub const HOVER: u32 = 0x100;
}

/// The text flags.
pub mod text_flags {
    /// Centre horizontally.
    pub const CENTRE: u32 = 0x1;
    /// Align right.
    pub const RIGHT: u32 = 0x2;
    /// Centre vertically.
    pub const VCENTRE: u32 = 0x4;
    /// Align to the bottom.
    pub const BOTTOM: u32 = 0x8;
    /// Wrap.
    pub const WRAP: u32 = 0x10;
    /// Bold.
    pub const BOLD: u32 = 0x20;
    /// Underline.
    pub const UNDERLINE: u32 = 0x40;
    /// Font size 1 (18 px).
    pub const SIZE1: u32 = 0x80;
    /// Font size 2 (22 px).
    pub const SIZE2: u32 = 0x100;
    /// Font size 3 (36 px).
    pub const SIZE3: u32 = 0x200;
}

/// A decoded image: `w × h` RGBA, alpha 0 where the DXT1 rule says transparent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// `w · h · 4` bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// The texel at `(x, y)`, RGBA; `None` outside.
    fn texel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let at = u64::from(y)
            .saturating_mul(u64::from(self.w))
            .saturating_add(u64::from(x));
        let texel = usize::try_from(at).ok()?;
        (x < self.w).then(|| self.rgba.as_chunks().0.get(texel).copied())?
    }
}

/// The device-pixel RGBA buffer the controls draw into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canvas {
    dev_w: u32,
    dev_h: u32,
    rgba: Vec<u8>,
}

#[allow(
    clippy::integer_division,
    reason = "the client's truncating integer formula"
)]
fn blend(dst: u8, src: u8, a: u32) -> u8 {
    let v = a
        .saturating_mul(u32::from(src))
        .saturating_add(255_u32.saturating_sub(a).saturating_mul(u32::from(dst)))
        .saturating_add(0x80)
        / 0xFF;
    u8::try_from(v).unwrap_or(u8::MAX)
}

impl Canvas {
    /// A canvas of `dev_w × dev_h` device pixels over the 512×360 logical
    /// space, pre-filled with [`BTN_FACE`].
    pub fn new(dev_w: u32, dev_h: u32) -> Self {
        let len = usize::try_from(
            u64::from(dev_w)
                .saturating_mul(u64::from(dev_h))
                .saturating_mul(4),
        )
        .unwrap_or(0);
        let mut rgba = vec![0; len];
        for px in rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[BTN_FACE.r(), BTN_FACE.g(), BTN_FACE.b(), 0xFF]);
        }
        Self { dev_w, dev_h, rgba }
    }

    /// The canvas at `dpi` (96 = 100 %): the logical size × `dpi / 96`.
    #[allow(
        clippy::integer_division,
        reason = "the client's truncating integer formula"
    )]
    pub fn for_dpi(dpi: u32) -> Self {
        let dpi = dpi.max(96);
        Self::new(
            LOGICAL_W.saturating_mul(dpi) / 96,
            LOGICAL_H.saturating_mul(dpi) / 96,
        )
    }

    /// Device width.
    pub fn width(&self) -> u32 {
        self.dev_w
    }

    /// Device height.
    pub fn height(&self) -> u32 {
        self.dev_h
    }

    /// The pixels, RGBA, rows top-down.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The pixel at device `(x, y)`, RGBA.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let i = self.index(x, y)?;
        self.rgba.get(i..i.checked_add(4)?)?.try_into().ok()
    }

    /// The integer cell of the pattern / the image ([`cell_of`]).
    pub fn cell(&self) -> u32 {
        cell_of(self.dev_w, self.dev_h)
    }

    /// The device-pixels-per-logical-pixel factor, for text.
    pub fn scale(&self) -> f32 {
        f32::from(u16::try_from(self.dev_w).unwrap_or(u16::MAX)) / 512.0
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.dev_w || y >= self.dev_h {
            return None;
        }
        let at = u64::from(y)
            .checked_mul(u64::from(self.dev_w))?
            .checked_add(u64::from(x))?
            .checked_mul(4)?;
        usize::try_from(at).ok()
    }

    /// Blends `c` over device pixel `(x, y)` with `c`'s alpha.
    #[allow(clippy::many_single_char_names, reason = "the pixel and its colour")]
    pub fn blend_px(&mut self, x: u32, y: u32, c: Argb) {
        let Some(i) = self.index(x, y) else {
            return;
        };
        let a = u32::from(c.a());
        if let Some(px) = self.rgba.get_mut(i..i.saturating_add(3)) {
            for (d, src) in px.iter_mut().zip([c.r(), c.g(), c.b()]) {
                *d = blend(*d, src, a);
            }
        }
    }

    fn sx(&self, x: u32) -> u32 {
        let scaled = u64::from(x).saturating_mul(u64::from(self.dev_w));
        u32::try_from(scaled.checked_div(u64::from(LOGICAL_W)).unwrap_or(0)).unwrap_or(u32::MAX)
    }

    fn sy(&self, y: u32) -> u32 {
        let scaled = u64::from(y).saturating_mul(u64::from(self.dev_h));
        u32::try_from(scaled.checked_div(u64::from(LOGICAL_H)).unwrap_or(0)).unwrap_or(u32::MAX)
    }

    /// A logical length as device pixels along x (the client scales every
    /// thickness by the horizontal factor).
    fn sl(&self, len: u32) -> u32 {
        self.sx(len)
    }

    /// The device rect of a logical one: `(x0, y0, w, h)`.
    pub fn device_rect(&self, rect: Rect) -> (u32, u32, u32, u32) {
        let x0 = self.sx(rect.l);
        let y0 = self.sy(rect.t);
        (
            x0,
            y0,
            self.sx(rect.r).saturating_sub(x0),
            self.sy(rect.b).saturating_sub(y0),
        )
    }

    fn span(&mut self, x0: u32, y: u32, len: u32, c: Argb) {
        for x in x0..x0.saturating_add(len) {
            self.blend_px(x, y, c);
        }
    }

    /// Fills `rect`.
    pub fn fill(&mut self, c: Argb, rect: Rect) {
        let (x0, y0, w, h) = self.device_rect(rect);
        for y in y0..y0.saturating_add(h) {
            self.span(x0, y, w, c);
        }
    }

    /// A frame: a band `t` logical pixels thick.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client's frame-draw terms"
    )]
    pub fn frame(&mut self, c: Argb, rect: Rect, t: u32) {
        let (x0, y0, w, h) = self.device_rect(rect);
        let t = self.sl(t);
        let top = t.min(h);
        for row in 0..h {
            let y = y0.saturating_add(row);
            if row < top || row.saturating_add(t) >= h {
                self.span(x0, y, w, c);
            } else {
                let left = t.min(w);
                let right = t.min(w.saturating_sub(t));
                self.span(x0, y, left, c);
                self.span(x0.saturating_add(w).saturating_sub(right), y, right, c);
            }
        }
    }

    /// A dotted frame: top and bottom rows at odd columns, the sides at odd rows.
    pub fn frame_dotted(&mut self, c: Argb, rect: Rect) {
        let (x0, y0, w, h) = self.device_rect(rect);
        if w == 0 || h == 0 {
            return;
        }
        let dots = |canvas: &mut Self, y: u32| {
            if w > 2 {
                for x in (1..w.saturating_sub(1)).step_by(2) {
                    canvas.blend_px(x0.saturating_add(x), y, c);
                }
            }
        };
        let (right, bottom) = (
            x0.saturating_add(w).saturating_sub(1),
            y0.saturating_add(h).saturating_sub(1),
        );
        dots(self, y0);
        for row in (1..h.saturating_sub(1)).step_by(2) {
            self.blend_px(x0, y0.saturating_add(row), c);
            self.blend_px(right, y0.saturating_add(row), c);
        }
        if h > 1 {
            dots(self, bottom);
        }
    }

    /// A box: `t1` logical pixels of the light colour `c + light` on the top and left, `t2` of
    /// `c + dark` on the bottom and right with its outermost line `(c + dark) / 2`, `c` inside.
    /// Every band carries `c`'s alpha.
    #[allow(clippy::many_single_char_names, reason = "the client's box-draw terms")]
    pub fn bevel(&mut self, c: Argb, rect: Rect, t1: u32, t2: u32, light: i32, dark: i32) {
        let (x0, y0, w, h) = self.device_rect(rect);
        let lit = c.offset(light);
        let shade = c.offset(dark);
        let outer = shade.halved();
        let a = self.sl(t1);
        let b = self.sl(t2);
        let b_short = b.saturating_sub(1);
        let g = u32::from(b > 1);
        // The left band, down to the bottom band's inner line.
        for row in 0..h.saturating_sub(b_short) {
            self.span(x0, y0.saturating_add(row), a.min(w), lit);
        }
        // The columns between the bands.
        if a.saturating_add(b) < w {
            let mid = w.saturating_sub(a).saturating_sub(b);
            for row in 0..h {
                let colour = if row < a {
                    lit
                } else if row.saturating_add(b) < h {
                    c
                } else if row.saturating_add(g) < h {
                    shade
                } else {
                    outer
                };
                self.span(x0.saturating_add(a), y0.saturating_add(row), mid, colour);
            }
        }
        // The right band, from the top band's last line.
        if a < w {
            let right = x0.saturating_add(w);
            let band = right.saturating_sub(b.min(w));
            for row in a.saturating_sub(1)..h {
                let y = y0.saturating_add(row);
                if row.saturating_add(g) < h {
                    self.span(band, y, b.min(w).saturating_sub(g), shade);
                    self.span(right.saturating_sub(g), y, g, outer);
                } else if b >= 1 {
                    self.span(band, y, b.min(w), outer);
                }
            }
        }
    }

    /// The stripes: column runs of `cell` device pixels, the k-th run in `colours[k % len]`,
    /// identical on every row (vertical stripes).
    pub fn pattern(&mut self, rect: Rect, colours: &[Argb]) {
        if colours.is_empty() {
            return;
        }
        let (x0, y0, w, h) = self.device_rect(rect);
        let cell = self.cell();
        for col in 0..w {
            let run = usize::try_from(col.checked_div(cell).unwrap_or(0)).unwrap_or(0);
            let Some(&c) = run.checked_rem(colours.len()).and_then(|k| colours.get(k)) else {
                continue;
            };
            for row in 0..h {
                self.blend_px(x0.saturating_add(col), y0.saturating_add(row), c);
            }
        }
    }

    /// The progress line: `value` in `0..=0x1000`; no track.
    pub fn progress(&mut self, c: Argb, rect: Rect, value: u16) {
        let v = u32::from(value.min(0x1000));
        let filled = Rect {
            r: rect.l.saturating_add(rect.width().saturating_mul(v) >> 12),
            ..rect
        };
        self.fill(c, filled);
    }

    /// A button: the bevel (`t1`, `t2`, light ±0x40, dark −0x40 by the pressed and default flags),
    /// a black frame when default, the label centred (moved 1 when pressed), the focus dots
    /// inset 4.
    pub fn button(
        &mut self,
        painter: &mut text::TextPainter,
        rect: Rect,
        face: Argb,
        label_colour: Argb,
        ctl_flags: u32,
        label: &str,
    ) {
        if rect.width() < 2 || rect.height() < 2 {
            return;
        }
        let default = u32::from(ctl_flags & flags::DEFAULT != 0);
        let pressed = u32::from(ctl_flags & flags::PRESSED != 0);
        let t1 = if pressed == 1 && default == 0 { 2 } else { 1 };
        let t2 = if pressed == 1 && default == 1 { 1 } else { 2 };
        let light = if pressed == 1 { -0x40 } else { 0x40 };
        self.bevel(face, rect.inset(default), t1, t2, light, -0x40);
        if default == 1 {
            self.frame(Argb(0xFF00_0000), rect, default);
        }
        if !label.is_empty() {
            let text_rect = Rect {
                l: rect.l.saturating_add(pressed),
                t: rect.t.saturating_add(pressed),
                r: rect.r.saturating_sub(pressed ^ 1),
                b: rect.b.saturating_sub(pressed ^ 1),
            };
            painter.draw(
                self,
                label_colour,
                text_rect,
                text_flags::CENTRE | text_flags::VCENTRE,
                label,
            );
        }
        if ctl_flags & flags::FOCUS != 0 && rect.width() > 8 && rect.height() > 8 {
            self.frame_dotted(Argb(0xFF00_0000), rect.inset(4));
        }
    }

    /// An image: integer-scaled by [`Canvas::cell`], centred in `rect`, the top-left snapped down
    /// to a multiple of `4 · cell`; transparent texels skipped.
    #[allow(
        clippy::integer_division,
        clippy::many_single_char_names,
        reason = "the client's truncating integer formula over texel coordinates"
    )]
    pub fn image(&mut self, rect: Rect, image: &Image) {
        let cell = self.cell();
        let (x0, y0, w, h) = self.device_rect(rect);
        let dw = image.w.saturating_mul(cell);
        let dh = image.h.saturating_mul(cell);
        let snap = cell.saturating_mul(4).max(1);
        let snapped = |v: u32| v.checked_div(snap).unwrap_or(0).saturating_mul(snap);
        let left = snapped(x0.saturating_add(w.saturating_sub(dw) / 2));
        let top = snapped(y0.saturating_add(h.saturating_sub(dh) / 2));
        for ty in 0..image.h {
            for tx in 0..image.w {
                let Some([r, g, b, a]) = image.texel(tx, ty) else {
                    continue;
                };
                if a == 0 {
                    continue;
                }
                let c =
                    Argb(0xFF00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b));
                let (px, py) = (
                    left.saturating_add(tx.saturating_mul(cell)),
                    top.saturating_add(ty.saturating_mul(cell)),
                );
                for dy in 0..cell {
                    for dx in 0..cell {
                        self.blend_px(px.saturating_add(dx), py.saturating_add(dy), c);
                    }
                }
            }
        }
    }

    /// **OURS**: the part of `image` from texel `from` on, over `rect`, one
    /// texel per logical pixel, drawn as a shadow only: each texel darkens
    /// what is under it by its brightness (white leaves it as it is). It is
    /// scaled as [`Self::fill`] scales, so it keeps to the control it belongs
    /// to at every DPI.
    #[allow(
        clippy::integer_division,
        reason = "the mean of three channels, and whole texels"
    )]
    pub fn shade(&mut self, rect: Rect, image: &Image, from: (u32, u32)) {
        // The logical pixel that covers a device pixel: `sx`, `sy` turned back.
        let logical = |device: u32, side: u32, dev_side: u32| {
            let end = u64::from(device).saturating_add(1);
            let last = end.saturating_mul(u64::from(side)).saturating_sub(1);
            u32::try_from(last.checked_div(u64::from(dev_side)).unwrap_or(0)).unwrap_or(u32::MAX)
        };
        let (left, top, w, h) = self.device_rect(rect);
        for y in top..top.saturating_add(h) {
            let ty = logical(y, LOGICAL_H, self.dev_h).saturating_sub(rect.t);
            for x in left..left.saturating_add(w) {
                let tx = logical(x, LOGICAL_W, self.dev_w).saturating_sub(rect.l);
                let texel = image.texel(from.0.saturating_add(tx), from.1.saturating_add(ty));
                if let Some([r, g, b, _]) = texel {
                    // Black at alpha 255 − brightness: a multiply by the
                    // texel under the normal blend.
                    let light = [r, g, b].map(u32::from).iter().sum::<u32>() / 3;
                    self.blend_px(x, y, Argb(255_u32.saturating_sub(light) << 24));
                }
            }
        }
    }
}
