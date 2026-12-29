//! **OURS**: draw every hero's number.
//!
//! The client draws heroes 4–7's flags with hero 1's art on the compass and the
//! placement cursor, and not at all on the mission map. Eden can number them
//! instead.
//!
//! The art is made at run time from the client's own texels, never stored:
//!
//! 1. the blank flag: per texel and channel, the median of the three
//!    numbered flags (heroes 1–3) — each digit sits on texels the other two
//!    leave bare, so the median is the flag without a number;
//! 2. the number box: the largest patch of bright grey texels (the
//!    numbers' fill) in any numbered flag; it is cleared, a texel round,
//!    but for the coloured texels all three share (the pole, the cloth);
//! 3. the digit: the client's floater digit art ([`DIGITS`], `0`–`9` in
//!    32-texel cells, 4 a row), its fill (its green) fitted to the box and
//!    area-sampled, in the numbered flags' own digit colour, with a
//!    one-texel black outline round it, laid over the blank flag.
//!
//! The composition is Eden's own; the texels come from the archive at run time ([`FLAG_SHEET`], the
//! hero cursors, [`DIGITS`]).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel coordinates bounded by a cell or cursor side (at most a few dozen texels); \
              every buffer access is a checked get"
)]

use eden_client::ui_art::UiImage;

/// The compass / mission map flag sheet (32 × 32 cells, 4 a row; row 1 the
/// flags on a marker).
pub const FLAG_SHEET: u32 = eden_client::maps::compass::flags::FLAG_SHEET;
/// The floater digits (the model number's green atlas): `0`–`9` in 32-texel
/// cells, 4 a row.
pub const DIGITS: u32 = eden_client::floaters::atlas::TEXT;
/// A sheet flag's side, texels.
const CELL: usize = 32;

/// RGBA texels of the `side`-square cell `index` (`columns` a row) of `img`;
/// `None` when it falls outside.
fn cell(img: &UiImage, index: usize, columns: usize, side: usize) -> Option<Vec<u8>> {
    let w = usize::try_from(img.width).ok()?;
    let (x0, y0) = ((index % columns) * side, (index / columns) * side);
    let mut out = Vec::with_capacity(side * side * 4);
    for y in y0..y0 + side {
        let at = (y * w + x0) * 4;
        out.extend_from_slice(img.rgba.get(at..at + side * 4)?);
    }
    Some(out)
}

/// The median of three texel buffers, per byte.
fn median3(a: &[u8], b: &[u8], c: &[u8]) -> Vec<u8> {
    a.iter()
        .zip(b)
        .zip(c)
        .map(|((&a, &b), &c)| a.max(b).min(a.min(b).max(c)))
        .collect()
}

/// The numbers' box: the largest 8-connected patch of texels bright and
/// grey in any of `marked`, inclusive `[x0, y0, x1, y1]`; `None` when none.
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "texel coordinates inside a 32-texel cell; r, g, b, a, x, y, n, b the flood's own"
)]
fn number_box(marked: &[&[u8]], side: usize) -> Option<[usize; 4]> {
    // A number's fill is bright and grey (the poles' and cloths' shades are
    // green), in some of the three flags and not all (what all three share,
    // the cursors' arrow, is no number).
    let bright = |t: &[u8], i: usize| {
        t.get(i * 4..i * 4 + 4)
            .and_then(|p| <&[u8; 4]>::try_from(p).ok())
            .is_some_and(|&[r, g, b, a]| {
                let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                a > 128 && r + g + b > 3 * 170 && (r - g).abs() < 24 && (g - b).abs() < 24
            })
    };
    let mask: Vec<bool> = (0..side * side)
        .map(|i| marked.iter().any(|m| bright(m, i)) && !marked.iter().all(|m| bright(m, i)))
        .collect();
    // The largest 8-connected patch: a stray highlight elsewhere is not it.
    let mut seen = vec![false; mask.len()];
    let mut best: Option<(usize, [usize; 4])> = None;
    let set = |seen: &mut [bool], i: usize| {
        if let Some(s) = seen.get_mut(i) {
            *s = true;
        }
    };
    let open = |seen: &[bool], i: usize| {
        mask.get(i).copied().unwrap_or(false) && !seen.get(i).copied().unwrap_or(true)
    };
    for start in 0..mask.len() {
        if !open(&seen, start) {
            continue;
        }
        let (mut stack, mut n) = (vec![start], 0usize);
        set(&mut seen, start);
        let (sx, sy) = (start % side, start / side);
        let mut b = [sx, sy, sx, sy];
        while let Some(i) = stack.pop() {
            n += 1;
            let (x, y) = (i % side, i / side);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            for (dx, dy) in [
                (-1i32, -1i32),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx as usize >= side || ny as usize >= side {
                    continue;
                }
                let j = ny as usize * side + nx as usize;
                if open(&seen, j) {
                    set(&mut seen, j);
                    stack.push(j);
                }
            }
        }
        if best.is_none_or(|(m, _)| n > m) {
            best = Some((n, b));
        }
    }
    best.map(|(_, b)| b)
}

/// The numbered flags' digit colour: their brightest grey texel (white
/// when none).
fn digit_colour(marked: &[&[u8]]) -> [u8; 3] {
    marked
        .iter()
        .flat_map(|m| m.as_chunks::<4>().0)
        .filter(|p| {
            let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
            p[3] > 128 && (r - g).abs() < 24 && (g - b).abs() < 24
        })
        .max_by_key(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]))
        .map_or([0xff; 3], |p| [p[0], p[1], p[2]])
}

/// `digit`'s ink in the digit atlas: its 32-texel cell's texels and the
/// inclusive box of its opaque texels.
fn digit_ink(digits: &UiImage, digit: u8) -> Option<(Vec<u8>, [usize; 4])> {
    let texels = cell(digits, usize::from(digit), 4, CELL)?;
    let mut b: Option<[usize; 4]> = None;
    for i in 0..CELL * CELL {
        if texels.get(i * 4 + 3).copied().unwrap_or(0) > 32 {
            let (x, y) = (i % CELL, i / CELL);
            b = Some(match b {
                None => [x, y, x, y],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
            });
        }
    }
    Some((texels, b?))
}

/// The blank flag `numbered` (heroes 1–3's `side`-square texels) share,
/// numbered `number` from `digits`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "texel coordinates and byte channels; one composition"
)]
#[must_use]
pub fn numbered(
    numbered: [&[u8]; 3],
    side: usize,
    digits: &UiImage,
    number: u8,
) -> Option<Vec<u8>> {
    let [a, b, c] = numbered;
    let mut out = median3(a, b, c);
    let [bx0, by0, bx1, by1] = number_box(&numbered, side)?;
    let fill = digit_colour(&numbered);
    let (glyph, [gx0, gy0, gx1, gy1]) = digit_ink(digits, number)?;
    // The numbers overlap, so the median keeps their shared strokes: the
    // number's area (its outline a texel round) is cleared but for what all
    // three flags share and is coloured (the pole, the cloth).
    let (cx0, cy0) = (bx0.saturating_sub(1), by0.saturating_sub(1));
    let (cx1, cy1) = ((bx1 + 1).min(side - 1), (by1 + 1).min(side - 1));
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let d = (y * side + x) * 4;
            let same = numbered.iter().all(|m| m.get(d..d + 4) == a.get(d..d + 4));
            let coloured = a
                .get(d..d + 3)
                .and_then(|p| <&[u8; 3]>::try_from(p).ok())
                .is_some_and(|&[r, g, b]| {
                    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                    (r - g).abs() >= 24 || (g - b).abs() >= 24
                });
            if !(same && coloured)
                && let Some(t) = out.get_mut(d..d + 4)
            {
                t.copy_from_slice(&[0; 4]);
            }
        }
    }
    let (bw, bh) = ((bx1 - bx0 + 1) as f32, (by1 - by0 + 1) as f32);
    let (gw, gh) = ((gx1 - gx0 + 1) as f32, (gy1 - gy0 + 1) as f32);
    // The glyph's brightest green is its fill: full digit colour.
    let top = glyph
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 128)
        .map(|p| p[1])
        .max()
        .map_or(1.0, |g| f32::from(g.max(1)) / 255.0);
    // Fitted to the box's height (with its outline), centred across it.
    let scale = ((bh + 2.0) / gh).min((bw + 2.0) / gw.max(1.0) * 1.5);
    let (dw, dh) = (gw * scale, gh * scale);
    let ox = bx0 as f32 + (bw - dw) * 0.5;
    let oy = by0 as f32 + (bh - dh) * 0.5;
    // The fill's coverage per texel: the glyph's footprint averaged (area
    // sampling), its green over the fill's (the glyph's outline is too
    // thin to keep at this size: one of our own goes round it below).
    let (cw, chh) = (cx1 - cx0 + 1, cy1 - cy0 + 1);
    let mut cover = vec![0.0f32; cw * chh];
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let (u0, v0) = ((x as f32 - ox) / scale, (y as f32 - oy) / scale);
            let (u1, v1) = (u0 + 1.0 / scale, v0 + 1.0 / scale);
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            let (su0, su1) = (u0.max(0.0).floor() as usize, u1.min(gw).ceil() as usize);
            let (sv0, sv1) = (v0.max(0.0).floor() as usize, v1.min(gh).ceil() as usize);
            for sy in sv0..sv1 {
                for sx in su0..su1 {
                    let s = ((gy0 + sy) * CELL + gx0 + sx) * 4;
                    if let (Some(&g), Some(&al)) = (glyph.get(s + 1), glyph.get(s + 3)) {
                        sum += (f32::from(g) / 255.0 / top).min(1.0) * f32::from(al) / 255.0;
                    }
                    n += 1.0;
                }
            }
            if let Some(c) = cover.get_mut((y - cy0) * cw + x - cx0) {
                *c = if n > 0.0 {
                    (sum / n * 2.5).min(1.0)
                } else {
                    0.0
                };
            }
        }
    }
    let at = |x: usize, y: usize| cover.get((y - cy0) * cw + x - cx0).copied().unwrap_or(0.0);
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let c = at(x, y);
            let d = (y * side + x) * 4;
            // A texel next to the fill and not of it: the outline.
            let edge = c < 0.35
                && [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|&(dx, dy)| {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        nx >= cx0 as i32
                            && ny >= cy0 as i32
                            && nx <= cx1 as i32
                            && ny <= cy1 as i32
                            && at(nx as usize, ny as usize) > 0.5
                    });
            let (colour, alpha) = if edge { ([0u8; 3], 0.85) } else { (fill, c) };
            if alpha <= 0.0 {
                continue;
            }
            for (k, &channel) in colour.iter().enumerate() {
                if let Some(p) = out.get_mut(d + k) {
                    *p = (f32::from(*p) * (1.0 - alpha) + f32::from(channel) * alpha).round() as u8;
                }
            }
            if let Some(p) = out.get_mut(d + 3) {
                *p = (*p).max((alpha * 255.0).round() as u8);
            }
        }
    }
    Some(out)
}

/// Hero `number`'s flag cut from the flag sheet `sheet` (its marker row when
/// `on_marker`): a 32-texel image.
#[must_use]
pub fn sheet_flag(
    sheet: &UiImage,
    digits: &UiImage,
    number: u8,
    on_marker: bool,
) -> Option<UiImage> {
    let row = if on_marker { 4 } else { 0 };
    let [c1, c2, c3] = [1, 2, 3].map(|i| cell(sheet, row + i, 4, CELL));
    let rgba = numbered([&c1?, &c2?, &c3?], CELL, digits, number)?;
    Some(UiImage {
        file_id: sheet.file_id,
        width: 32,
        height: 32,
        rgba: rgba.into(),
    })
}

/// Hero `number`'s cursor from heroes 1–3's cursors (same size each).
#[must_use]
pub fn cursor_flag(cursors: [&UiImage; 3], digits: &UiImage, number: u8) -> Option<UiImage> {
    let [a, b, c] = cursors;
    if a.width != a.height
        || [b, c]
            .iter()
            .any(|i| i.width != a.width || i.height != a.height)
    {
        return None;
    }
    let side = usize::try_from(a.width).ok()?;
    let rgba = numbered([&a.rgba, &b.rgba, &c.rgba], side, digits, number)?;
    Some(UiImage {
        file_id: a.file_id,
        width: a.width,
        height: a.height,
        rgba: rgba.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three 8-texel flags, red, each with a white "digit" texel of its own
    /// (one shared row), give a blank red flag and a box over the marks; a
    /// solid digit cell lands inside the box in the marks' colour.
    #[test]
    fn the_blank_flag_is_the_median_and_the_number_fills_the_box() {
        let side = 8;
        let red = [200, 0, 0, 255];
        let flag = |mark: usize| {
            let mut t: Vec<u8> = (0..side * side).flat_map(|_| red).collect();
            t[(6 * side + mark) * 4..(6 * side + mark) * 4 + 4].copy_from_slice(&[255; 4]);
            t
        };
        let (a, b, c) = (flag(5), flag(6), flag(7));
        let blank = median3(&a, &b, &c);
        assert!(
            blank.as_chunks::<4>().0.iter().all(|p| *p == red),
            "the median has no mark"
        );
        assert_eq!(number_box(&[&a, &b, &c], side), Some([5, 6, 7, 6]));
        assert_eq!(digit_colour(&[&a, &b, &c]), [255, 255, 255]);
        // A digit atlas whose cell 4 is solid green ink.
        let mut atlas = vec![0u8; 128 * 128 * 4];
        for y in 32..64 {
            for x in 0..32 {
                atlas[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4].copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        let digits = UiImage {
            file_id: DIGITS,
            width: 128,
            height: 128,
            rgba: atlas.into(),
        };
        let out = numbered([&a, &b, &c], side, &digits, 4).expect("numbered");
        let at = |x: usize, y: usize| &out[(y * side + x) * 4..(y * side + x) * 4 + 4];
        assert_eq!(at(6, 6), [255, 255, 255, 255], "the digit in the box");
        assert_eq!(at(1, 1), red, "the flag around it");
    }
}
