use std::sync::OnceLock;

use super::{CLOUD_FAMILIES, CloudMass, FAMILY_CHANNELS, Image, SkyTexture};

/// The four at a size a debug build bakes quickly.
fn small(texture: SkyTexture) -> Image {
    texture.bake_sized(match texture {
        SkyTexture::Aurora => (512, 128),
        _ => (256, 256),
    })
}

/// One [`small`] bake of each cloud sheet, shared by the tests that read it.
fn shared_clouds(texture: SkyTexture) -> &'static Image {
    static CLOUDS: OnceLock<Image> = OnceLock::new();
    static VARIANTS: OnceLock<Image> = OnceLock::new();
    let cell = if texture == SkyTexture::Clouds {
        &CLOUDS
    } else {
        &VARIANTS
    };
    cell.get_or_init(|| small(texture))
}

/// The mean difference in `channel` between columns `a` and `b` (or `rows`).
fn step(image: &Image, channel: usize, rows: bool, a: usize, b: usize) -> f64 {
    let along = if rows { image.width } else { image.height };
    let at = |line: usize, k: usize| {
        let (x, y) = if rows { (k, line) } else { (line, k) };
        image.rgba[4 * (y * image.width + x) + channel]
    };
    let sum: u32 = (0..along)
        .map(|k| u32::from(at(a, k).abs_diff(at(b, k))))
        .sum();
    f64::from(sum) / along as f64
}

/// In every channel the step over the edge is like the steps inside.
fn assert_seamless(texture: SkyTexture, image: &Image, rows: bool) {
    let count = if rows { image.height } else { image.width };
    for channel in 0..4 {
        let step = |a, b| step(image, channel, rows, a, b);
        let inside = (1..count).map(|k| step(k - 1, k)).sum::<f64>() / (count - 1) as f64;
        let edge = step(count - 1, 0);
        assert!(
            edge <= 1.5 * inside,
            "{texture:?} {channel}, rows {rows}: edge {edge}, inside {inside}"
        );
    }
}

/// Clouds repeat both ways, the aurora around the horizon. Fails when the
/// altostratus sheet's `2.0 * v` is made `2.3 * v`.
#[test]
fn the_sky_textures_repeat_without_a_seam() {
    for texture in [SkyTexture::Clouds, SkyTexture::CloudVariants] {
        let image = shared_clouds(texture);
        assert_seamless(texture, image, false);
        assert_seamless(texture, image, true);
    }
    let aurora = small(SkyTexture::Aurora);
    assert_seamless(SkyTexture::Aurora, &aurora, false);
}

/// Two bakes give the same bytes, and every cloud channel spreads around
/// the mean of the full-size sheet.
#[test]
fn the_bake_repeats_and_keeps_its_levels() {
    let means = [
        (SkyTexture::Clouds, [144.6, 149.8, 126.2, 143.0]),
        (SkyTexture::CloudVariants, [165.4, 138.8, 133.2, 170.6]),
    ];
    for (texture, expected) in means {
        let image = shared_clouds(texture);
        assert_eq!(image, &small(texture));
        for (channel, want) in expected.into_iter().enumerate() {
            let texels = image.rgba.iter().skip(channel).step_by(4);
            let sum: u32 = texels.map(|&value| u32::from(value)).sum();
            let mean = f64::from(sum) / (256.0 * 256.0);
            assert!(
                (mean - want).abs() < 2.0,
                "{texture:?} {channel}: {mean}, not {want}"
            );
        }
    }
}

/// Nothing outside the dome's disc, and the Milky Way crosses its right side.
#[test]
fn the_dome_fills_the_disc_only() {
    let image = small(SkyTexture::Stars);
    let texel = |x: usize, y: usize| &image.rgba[4 * (y * 256 + x)..][..4];
    for (x, y) in [(0, 0), (255, 0), (0, 255), (255, 255), (30, 30)] {
        assert_eq!(texel(x, y), [0; 4], "({x}, {y})");
    }
    let green = |columns: std::ops::Range<usize>| -> u32 {
        columns.map(|x| u32::from(texel(x, 100)[1])).sum()
    };
    assert!(green(210..245) > 35 * 20);
    assert!(green(30..65) < 35 * 2);
}

/// Two sheets, 512 a side, whose every channel has a level of its own.
fn levels() -> [Image; 2] {
    [0_u8, 4].map(|first| {
        let mut image = Image::blank(512, 512);
        for texel in image.rgba.as_chunks_mut::<4>().0 {
            *texel = [0, 1, 2, 3].map(|channel| 20 * (first + channel));
        }
        image
    })
}

/// Each family reads its own channel of its own sheet, red first. Fails with
/// the source's blue-first table.
#[test]
fn each_cloud_family_reads_its_channel() {
    let [clouds, variants] = levels();
    let mass = CloudMass::new(&clouds, &variants).expect("two full sheets");
    // Cumulus, cirrus, stratus, altocumulus, lenticular, cumulonimbus, altostratus.
    let expected = [0.0, 40.0, 80.0, 100.0, 120.0, 140.0, 20.0];
    for (family, level) in expected.into_iter().enumerate() {
        let mut weights = [0.0; CLOUD_FAMILIES];
        weights[family] = 0.5;
        let read = mass.sample(&weights, -3.3, 7.9);
        assert!((read - level / 510.0).abs() < 1e-5, "{family}: {read}");
    }
    assert_eq!(FAMILY_CHANNELS.len(), CLOUD_FAMILIES);
}

/// The average of a block, blended across the edge; a wrong size is refused.
#[test]
fn the_cloud_mass_averages_and_wraps() {
    let blank = Image::blank(512, 512);
    let mut clouds = blank.clone();
    // The first block's four texels in the red channel: mean 100.
    for (texel, value) in [(0, 40), (1, 160), (512, 80), (513, 120)] {
        clouds.rgba[4 * texel] = value;
    }
    let mass = CloudMass::new(&clouds, &blank).expect("two full sheets");
    let cumulus = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let half_texel = 0.5 / 256.0;
    let centre = mass.sample(&cumulus, half_texel, half_texel);
    assert!((centre - 100.0 / 255.0).abs() < 1e-5, "{centre}");
    let edge = mass.sample(&cumulus, 1.0, half_texel);
    assert!((edge - 50.0 / 255.0).abs() < 1e-5, "{edge}");
    for (width, height) in [(128, 128), (300, 300), (512, 256)] {
        assert_eq!(CloudMass::new(&Image::blank(width, height), &blank), None);
    }
}
