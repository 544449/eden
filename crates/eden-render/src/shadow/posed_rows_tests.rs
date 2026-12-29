//! [`PaletteRows`] holds each palette's rows at its window, which a posed
//! caster hands the shadow vertex stages without the base's bias.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss
)]

use crate::gpu_tests::device_or_skip;
use crate::mesh::{PaletteMatrix, PaletteRows, PaletteWindow};

/// `count` matrices whose every float names (caster `tag`, matrix, row,
/// column): any row in the wrong place reads back as another's.
fn palette(tag: u8, count: usize) -> Vec<PaletteMatrix> {
    (0..count)
        .map(|m| {
            std::array::from_fn(|row| {
                std::array::from_fn(|col| {
                    f32::from(tag) * 1000.0 + (m * 100 + row * 10 + col) as f32
                })
            })
        })
        .collect()
}

/// **Each palette's rows sit at its window; an empty one takes none.**
/// Palettes A (2 matrices), empty, D (3): windows `[0, 2]`, none, `[2, 3]`,
/// the buffer's rows A's then D's. Then D alone over the same buffer
/// (`[0, 3]`, D's rows first), and more rows than it holds (another buffer,
/// rows in place).
///
/// Fails on a palette written at another's base, an empty palette taking rows
/// or a window, the bias left on a caster's base, a buffer too short written
/// past its end or cut. Every row is tagged with its palette and place.
#[test]
fn each_palettes_rows_sit_at_its_window() {
    let Some(device) = device_or_skip("the palette rows") else {
        return;
    };
    let (a, d, many) = (palette(1, 2), palette(4, 3), palette(7, 40));
    let windows = |rows: &PaletteRows, count: usize| -> Vec<Option<[u32; 2]>> {
        (0..count)
            .map(|at| rows.window(at).as_ref().map(PaletteWindow::unbiased))
            .collect()
    };
    let rows_of = |rows: &PaletteRows, count: usize| -> Vec<[f32; 4]> {
        let window = rows.window(0).expect("a window");
        window.rows.read().expect("read the rows")[..count].to_vec()
    };
    let flat = |palettes: &[&[PaletteMatrix]]| -> Vec<[f32; 4]> {
        palettes
            .iter()
            .flat_map(|p| p.as_flattened())
            .copied()
            .collect()
    };

    let rows = PaletteRows::new(&device, &[&a, &[], &d]).expect("the rows upload");
    assert_eq!(windows(&rows, 3), [Some([0, 2]), None, Some([2, 3])]);
    assert_eq!(rows_of(&rows, 15), flat(&[&a, &d]));

    let held = rows.into_buffer();
    let rows = PaletteRows::upload(&device, Some(held.clone()), [d.as_slice()]).expect("again");
    assert_eq!(windows(&rows, 1), [Some([0, 3])]);
    assert_eq!(rows_of(&rows, 9), flat(&[&d]));
    assert!(
        rows.into_buffer() == held,
        "the held buffer is written again"
    );

    let rows = PaletteRows::upload(&device, Some(held.clone()), [a.as_slice(), &many])
        .expect("more rows than it holds");
    assert_eq!(windows(&rows, 2), [Some([0, 2]), Some([2, 40])]);
    assert_eq!(rows_of(&rows, 126), flat(&[&a, &many]));
    assert!(rows.into_buffer() != held, "a longer buffer");
}
