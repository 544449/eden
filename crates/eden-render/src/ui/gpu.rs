use super::{UiBlend, UiMesh, UiPass, UiRect, UiTextureId, UiTextureUpload, UiVertex};
use crate::{
    gpu_tests::{device_or_skip, texel},
    offscreen::OffscreenTarget,
};

/// 4x2 straight texels; alpha spans 0, the 0x7f/0x80 cut-out edge and 255.
const TEXELS: [[u8; 4]; 8] = [
    [200, 40, 90, 0],
    [30, 220, 70, 1],
    [180, 170, 20, 0x7f],
    [60, 90, 240, 0x80],
    [250, 250, 250, 0xc0],
    [10, 130, 200, 0x40],
    [240, 110, 30, 0xff],
    [90, 60, 150, 0xe6],
];
const SIZE: [u32; 2] = [4, 2];
const ORIGIN: [u32; 2] = [2, 3];
const EXTENT: [u32; 2] = [8, 8];
/// Clear with α < 1, so the alpha channel's blend is measured too.
const CLEAR: [f32; 4] = [0.2, 0.4, 0.6, 0.6];

/// Renders the fixture texture 1:1 (texel centres on pixel centres).
fn render(colour: [u8; 4], blend: UiBlend) -> Option<(Vec<u8>, [u8; 4])> {
    let device = device_or_skip("UiPass texel identity")?;
    let target = OffscreenTarget::new(&device, EXTENT).expect("target");
    let mut pass = UiPass::new(&device, target.subpass()).expect("UI pass");
    let mut builder = target.begin_command_buffer().expect("begin");
    let pixels: Vec<u8> = TEXELS.into_iter().flatten().collect();
    pass.upload_texture(
        &mut builder,
        &UiTextureUpload {
            id: UiTextureId(1),
            offset: [0, 0],
            size: SIZE,
            pixels: &pixels,
            whole: true,
            nearest: false,
        },
    )
    .expect("upload");
    let [x0, y0] = ORIGIN.map(|v| f32::from(u16::try_from(v).expect("small")));
    let [w, h] = SIZE.map(|v| f32::from(u16::try_from(v).expect("small")));
    let corner = |x: f32, y: f32, u: f32, v: f32| UiVertex {
        position: [x, y],
        tex_coord: [u, v],
        color: colour,
    };
    let vertices = [
        corner(x0, y0, 0.0, 0.0),
        corner(x0 + w, y0, 1.0, 0.0),
        corner(x0 + w, y0 + h, 1.0, 1.0),
        corner(x0, y0 + h, 0.0, 1.0),
    ];
    target.begin(&mut builder, CLEAR).expect("begin pass");
    pass.record(
        &mut builder,
        EXTENT,
        &[UiMesh {
            texture: UiTextureId(1),
            clip_rect: UiRect::covering(EXTENT),
            vertices: &vertices,
            indices: &[0, 1, 2, 2, 3, 0],
            blend,
        }],
    )
    .expect("record");
    let out = target.finish(builder).expect("read back");
    let clear = texel(&out, EXTENT, 0, 0);
    Some((out, clear))
}

fn unit(v: u8) -> f64 {
    f64::from(v) / 255.0
}

/// The UNORM8 values a conforming device may write for `v`.
///
/// Vulkan's float-to-UNORM conversion writes *"one of the two closest"*
/// values, so a non-integral result may land on either neighbour (measured:
/// 61.47 written as 62 on the reference machine). An integral result has
/// one answer, and that is where identity is exact: an opaque texel under a
/// white vertex, or a texel the cut-out or α = 0 leaves as the clear.
fn allowed(v: f64) -> [u8; 2] {
    let scaled = v.clamp(0.0, 1.0) * 255.0;
    let near = scaled.round();
    let (lo, hi) = if (scaled - near).abs() < 1e-9 {
        (near, near)
    } else {
        (scaled.floor(), scaled.ceil())
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 above"
    )]
    {
        [lo as u8, hi as u8]
    }
}

/// UNORM8 steps a blended, non-integral channel may land past [`allowed`]:
/// Vulkan blends at the destination's precision, and the Arc 140V's 8-bit
/// fixed-point blend writes 190 for 191.008.
const BLEND_SLACK: u8 = 1;

/// [`allowed`]'s pair widened by `slack` each way; an integral result
/// (one value) stays exact.
fn widened([lo, hi]: [u8; 2], slack: u8) -> [u8; 2] {
    if lo == hi {
        [lo, hi]
    } else {
        [lo.saturating_sub(slack), hi.saturating_add(slack)]
    }
}

/// Asserts every fixture texel against `model(source, destination)`;
/// `blended(source)` says whether the destination enters the texel's
/// result (then [`BLEND_SLACK`] applies to its non-integral channels).
fn check(
    out: &[u8],
    clear: [u8; 4],
    colour: [u8; 4],
    model: impl Fn([f64; 4], [f64; 4]) -> [f64; 4],
    blended: impl Fn([f64; 4]) -> bool,
) {
    let dst = clear.map(unit);
    let at = (0..SIZE[1]).flat_map(|row| (0..SIZE[0]).map(move |col| [col, row]));
    for (index, (texel_in, [col, row])) in TEXELS.into_iter().zip(at).enumerate() {
        let src = [0, 1, 2, 3].map(|ch| unit(texel_in[ch]) * unit(colour[ch]));
        let slack = if blended(src) { BLEND_SLACK } else { 0 };
        let want = model(src, dst).map(|v| widened(allowed(v), slack));
        let got = texel(
            out,
            EXTENT,
            ORIGIN[0].checked_add(col).expect("in the target"),
            ORIGIN[1].checked_add(row).expect("in the target"),
        );
        let ok = (0..4).all(|ch| (want[ch][0]..=want[ch][1]).contains(&got[ch]));
        assert!(
            ok,
            "texel {index} {texel_in:?} x colour {colour:?} over {clear:?}: \
             got {got:?}, allowed {want:?}"
        );
    }
}

/// egui's path, unchanged: `ONE / ONE_MINUS_SRC_ALPHA`, coverage accumulated.
fn premultiplied(s: [f64; 4], d: [f64; 4]) -> [f64; 4] {
    [
        s[0] + d[0] * (1.0 - s[3]),
        s[1] + d[1] * (1.0 - s[3]),
        s[2] + d[2] * (1.0 - s[3]),
        s[3] * (1.0 - d[3]) + d[3],
    ]
}

#[test]
fn premultiplied_texel_identity() {
    for colour in [[255, 255, 255, 255], [230, 200, 140, 180]] {
        let Some((out, clear)) = render(colour, UiBlend::Premultiplied) else {
            return;
        };
        // `ONE_MINUS_SRC_ALPHA`: the destination enters below α = 1.
        check(&out, clear, colour, premultiplied, |s| s[3] < 1.0);
    }
}

/// A tinted, faded vertex colour. α = 170 = ⅔·255, so no fixture alpha
/// lands on the alpha test's rounding tie.
const TINT: [u8; 4] = [230, 200, 140, 170];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// The fragment alpha as the shader's test sees it, `floor(a·255 + 0.5)`.
fn alpha8(a: f64) -> f64 {
    let scaled = a * 255.0;
    assert!(
        (scaled - scaled.floor() - 0.5).abs() > 0.01,
        "fixture alpha {scaled} is on the test's rounding tie"
    );
    scaled.round()
}

/// Draws `blend` with both vertex colours and checks each against `model`.
fn identity(blend: UiBlend, model: fn([f64; 4], [f64; 4]) -> [f64; 4]) {
    for colour in [WHITE, TINT] {
        let Some((out, clear)) = render(colour, blend) else {
            return;
        };
        check(&out, clear, colour, model, |_| false);
    }
}

fn keep_alpha(rgb: [f64; 3], d: [f64; 4]) -> [f64; 4] {
    [rgb[0], rgb[1], rgb[2], d[3]]
}

#[test]
fn opaque_texel_identity() {
    identity(UiBlend::Opaque, |s, _| s);
}

#[test]
fn cut_out_texel_identity() {
    identity(
        UiBlend::CutOut,
        |s, d| if alpha8(s[3]) >= 128.0 { s } else { d },
    );
}

#[test]
fn cut_out_inverse_texel_identity() {
    identity(UiBlend::CutOutInverse, |s, d| {
        if alpha8(s[3]) <= 127.0 { s } else { d }
    });
}

#[test]
fn add_texel_identity() {
    identity(UiBlend::Add, |s, d| {
        keep_alpha([s[0] + d[0], s[1] + d[1], s[2] + d[2]], d)
    });
}

#[test]
fn add_alpha_texel_identity() {
    identity(UiBlend::AddAlpha, |s, d| {
        if alpha8(s[3]) < 1.0 {
            return d;
        }
        keep_alpha(
            [
                s[0].mul_add(s[3], d[0]),
                s[1].mul_add(s[3], d[1]),
                s[2].mul_add(s[3], d[2]),
            ],
            d,
        )
    });
}

#[test]
fn alpha_texel_identity() {
    identity(UiBlend::Alpha, |s, d| {
        if alpha8(s[3]) < 1.0 {
            return d;
        }
        let over = |src: f64, dst: f64| src.mul_add(s[3], dst * (1.0 - s[3]));
        [
            over(s[0], d[0]),
            over(s[1], d[1]),
            over(s[2], d[2]),
            s[3] + d[3] * (1.0 - s[3]),
        ]
    });
}

#[test]
fn multiply_texel_identity() {
    identity(UiBlend::Multiply, |s, d| {
        keep_alpha([s[0] * d[0], s[1] * d[1], s[2] * d[2]], d)
    });
}

fn mod2x(s: [f64; 4], d: [f64; 4]) -> [f64; 4] {
    keep_alpha([2.0 * s[0] * d[0], 2.0 * s[1] * d[1], 2.0 * s[2] * d[2]], d)
}

#[test]
fn mod2x_texel_identity() {
    identity(UiBlend::Mod2x, mod2x);
}
