//! The loading screen's tests, over a synthetic resource set (no
//! archive, no device).

#![allow(
    clippy::float_cmp,
    reason = "the layout arithmetic is exact at these sizes; a tolerance would hide a wrong constant"
)]

use std::sync::Arc;

use eden_client::ui_art::UiImage;
use eden_client::ui_strings::StringKey;

use super::*;
use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

fn res() -> Resources {
    crate::game::test_support::stepped_resources()
}

fn image(res: &mut Resources, file_id: u32) {
    res.insert_image(UiImage {
        file_id,
        width: 1,
        height: 1,
        rgba: Arc::from([255_u8; 4].as_slice()),
    });
}

const SPEC: LoadingSpec = LoadingSpec {
    mission: 449,
    image_file: 134_761,
    name_id: Some(0x6083),
    server_address: None,
    mobile: false,
};

fn built(res: &mut Resources, tree: &mut Tree, spec: &LoadingSpec) -> LoadingScreen {
    let root = tree.root();
    LoadingScreen::build(tree, res, root, None, spec)
}

fn at(percent: u8) -> LoadingProgress {
    LoadingProgress {
        percent,
        ..LoadingProgress::map_load(0.0)
    }
}

// ---- the cover fit --------------------------------------------------------------

#[test]
fn the_cover_fit_crops_the_overflow_and_is_the_identity_at_4_3() {
    let (s, o) = cover_uv(
        IMAGE_NATIVE,
        IMAGE_UV_SCALE,
        IMAGE_UV_OFFSET,
        [1024.0, 768.0],
    );
    assert_eq!(
        (s, o),
        (IMAGE_UV_SCALE, IMAGE_UV_OFFSET),
        "4:3 shows all of it"
    );
    for (w, h) in [(1600.0, 900.0), (2560.0, 1080.0)] {
        let (s, o) = cover_uv(IMAGE_NATIVE, IMAGE_UV_SCALE, IMAGE_UV_OFFSET, [w, h]);
        // Wider than 4:3: the whole width, the middle of the height.
        let sy = (4.0 / 3.0) / (w / h);
        assert_eq!(s[0], IMAGE_UV_SCALE[0]);
        assert!((s[1] - IMAGE_UV_SCALE[1] * sy).abs() < 1e-6, "{w}x{h}");
        assert!((o[1] - (IMAGE_UV_OFFSET[1] + 0.5 * IMAGE_UV_SCALE[1] * (1.0 - sy))).abs() < 1e-6);
        assert_eq!(o[0], IMAGE_UV_OFFSET[0]);
    }
    // Taller than 4:3: the whole height, the middle of the width.
    let (s, _) = cover_uv(
        IMAGE_NATIVE,
        IMAGE_UV_SCALE,
        IMAGE_UV_OFFSET,
        [600.0, 800.0],
    );
    assert_eq!(s[1], IMAGE_UV_SCALE[1]);
    assert!(s[0] < IMAGE_UV_SCALE[0]);
    // Malformed: a zero-height frame takes the plain UVs.
    let (s, _) = cover_uv(IMAGE_NATIVE, IMAGE_UV_SCALE, IMAGE_UV_OFFSET, [100.0, 0.0]);
    assert_eq!(s, IMAGE_UV_SCALE);
}

// ---- the top bar ------------------------------------------------------------------

#[test]
fn the_top_bar_is_a_128_unit_band_with_mirrored_caps() {
    for w in [1280.0, 792.0] {
        let (xs, us, ys) = top_bar_geometry(w, 800.0, |v| v);
        assert_eq!(xs, [0.0, 384.0, w - 384.0, w], "{w}");
        assert_eq!(us, [1.0 / 1024.0, 0.75, 0.75, 0.0], "the right cap mirrors");
        assert_eq!(ys, [0.0, 128.0], "the top 128 units");
    }
    // Below 768 the client's `/ 384` (sic).
    let (xs, us, _) = top_bar_geometry(600.0, 800.0, |v| v);
    assert_eq!(xs[1], 300.0);
    assert_eq!(us[1], 300.0 / 384.0);
    // The outer columns and both rows snap; the inner columns do not.
    let (xs, _, ys) = top_bar_geometry(1280.5, 800.25, f32::ceil);
    assert_eq!(xs, [0.0, 384.0, 1280.5 - 384.0, 1281.0]);
    assert_eq!(ys, [800.25 - 801.0, 800.25 - 673.0]);
}

// ---- the resize rule ----------------------------------------------------------------

#[test]
fn the_bar_is_80_percent_wide_and_h_over_48_above_the_bottom() {
    let (w, h) = (1200.0, 960.0);
    let l = layout([w, h], 16.0, [60.0, 14.0], [80.0, 14.0]);
    assert_eq!(l.bar, Rect::new(120.0, h - 20.0 - 16.0, 960.0, 16.0));
    // The lines' bottoms are 4 above the bar's top.
    assert_eq!(
        l.status,
        Rect::new(120.0, h - 20.0 - 16.0 - 4.0 - 14.0, 60.0, 14.0)
    );
    let r = l.remaining.expect("room for both");
    assert_eq!(
        (r.x + r.w, r.y),
        (120.0 + 960.0, l.status.y),
        "right-aligned"
    );
    // The band covers the bottom 100/768.
    assert_eq!(l.band.y + l.band.h, h);
    assert!((l.band.h - h * 100.0 / 768.0).abs() < 1e-3);
    assert_eq!(l.band.w, w);
}

#[test]
fn the_count_hides_when_it_would_overlap_the_status_line() {
    // Malformed: a width-0 frame, so a 0-wide bar.
    let l = layout([0.0, 768.0], 16.0, [10.0, 14.0], [10.0, 14.0]);
    assert_eq!(l.remaining, None);
    // Just wide enough: shown; one unit less: hidden.
    let fits = layout([100.0, 768.0], 16.0, [40.0, 14.0], [40.0, 14.0]);
    assert!(fits.remaining.is_some());
    let tight = layout([100.0, 768.0], 16.0, [40.0, 14.0], [41.0, 14.0]);
    assert_eq!(tight.remaining, None);
}

// ---- the status strings ---------------------------------------------------------------

#[test]
fn each_state_has_its_string_and_the_kb_mb_switch_is_at_1_024_000() {
    let with = |state, bytes, rate| LoadingProgress {
        state,
        bytes,
        rate,
        ..LoadingProgress::CONNECTING
    };
    let id = |p| match status_key(p) {
        StringKey::Id(id) | StringKey::Numbered { id, .. } => id,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        id(with(DownloadState::Connecting, 0, 0)),
        strings::CONNECTING
    );
    assert_eq!(
        id(with(DownloadState::Decompressing, 0, 0)),
        strings::DECOMPRESSING
    );
    assert_eq!(id(with(DownloadState::Loading, 0, 0)), strings::LOADING);
    assert_eq!(id(with(DownloadState::Failed, 0, 0)), strings::FAILED);
    // The client's own digits, `>> 10` and `(rate + 512) >> 10`.
    assert_eq!(
        status_key(with(DownloadState::Downloading, 1_023_999, 1535)),
        StringKey::numbered(strings::DOWNLOADING_KB, &[999, 1]).expect("two")
    );
    assert_eq!(
        status_key(with(DownloadState::Downloading, 1_024_000, 1536)),
        StringKey::numbered(strings::DOWNLOADING_MB, &[1, 0, 2]).expect("three")
    );
    assert_eq!(
        status_key(with(DownloadState::Downloading, 2_457_600, 0)),
        StringKey::numbered(strings::DOWNLOADING_MB, &[2, 4, 0]).expect("three")
    );
    assert_eq!(
        remaining_key(LoadingProgress::CONNECTING),
        StringKey::Id(strings::EMPTY)
    );
    assert_eq!(
        remaining_key(LoadingProgress {
            remaining: Some(7),
            ..LoadingProgress::CONNECTING
        }),
        StringKey::numbered(strings::FILES_REMAINING, &[7]).expect("one")
    );
}

#[test]
fn eden_s_map_load_reads_as_loading_with_the_fraction() {
    let p = LoadingProgress::map_load(0.426);
    assert_eq!(
        (p.percent, p.state, p.remaining),
        (43, DownloadState::Loading, None)
    );
    assert_eq!(LoadingProgress::map_load(f32::NAN).percent, 0);
    assert_eq!(LoadingProgress::map_load(7.0).percent, 100);
}

// ---- the throttle -------------------------------------------------------------------

#[test]
fn a_reading_applies_at_most_every_100_ms_and_only_when_it_changed() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut s = built(&mut res, &mut tree, &SPEC);
    let percent =
        |t: &mut Tree, s: &LoadingScreen| t.control_mut::<ProgressBar>(s.bar).map(|b| b.percent());
    assert!(
        s.update(&mut tree, &mut res, at(10), 1_000),
        "the first applies"
    );
    assert!(!s.update(&mut tree, &mut res, at(20), 1_050), "50 ms later");
    assert_eq!(percent(&mut tree, &s), Some(10));
    assert!(!s.update(&mut tree, &mut res, at(10), 1_200), "unchanged");
    assert!(s.update(&mut tree, &mut res, at(30), 1_200));
    assert_eq!(percent(&mut tree, &s), Some(30));
    let status = tree
        .control_mut::<LoadingText>(s.status)
        .and_then(|t| t.string_key());
    assert_eq!(status, Some(StringKey::Id(strings::LOADING)));
}

// ---- the close -----------------------------------------------------------------------

#[test]
fn full_progress_alone_never_closes_the_screen() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut s = built(&mut res, &mut tree, &SPEC);
    assert!(s.update(&mut tree, &mut res, at(100), 0));
    for now in [0, 1_500, 60_000] {
        assert_eq!(s.advance(&mut tree, now), LoadingPhase::Showing);
    }
    assert_eq!(s.opacity(), 1.0);
    assert!(tree.rect(s.frame).is_some());
}

#[test]
fn the_close_fades_over_1_5_s_then_removes_the_subtree() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut s = built(&mut res, &mut tree, &SPEC);
    s.close(LoadingClose::AgentInit, 10_000);
    s.close(LoadingClose::CinematicStart, 10_500); // a second close: nothing
    assert_eq!(s.advance(&mut tree, 10_000), LoadingPhase::Fading);
    assert_eq!(s.opacity(), 1.0);
    assert_eq!(s.advance(&mut tree, 10_750), LoadingPhase::Fading);
    assert!((s.opacity() - 0.5).abs() < 1e-6, "linear");
    assert!(
        !s.update(&mut tree, &mut res, at(50), 10_800),
        "closing: ignored"
    );
    assert_eq!(s.advance(&mut tree, 11_500), LoadingPhase::Gone);
    assert_eq!(s.phase(), LoadingPhase::Gone);
    // Removal hygiene: nothing of the screen is reachable.
    for id in [
        s.frame,
        s.image,
        s.bar,
        s.status,
        s.remaining,
        s.top_bar,
        s.band,
    ] {
        assert!(tree.rect(id).is_none());
    }
    assert_eq!(tree.children(tree.root()), []);
    assert!(!s.update(&mut tree, &mut res, at(60), 20_000));
    assert_eq!(s.advance(&mut tree, 20_000), LoadingPhase::Gone);
}

#[test]
fn a_fading_screen_draws_at_its_opacity_and_a_gone_one_draws_nothing() {
    let mut res = res();
    for file in [SPEC.image_file, art::TOP_BAR, art::BAND] {
        image(&mut res, file);
    }
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut s = built(&mut res, &mut tree, &SPEC);
    let alphas = |tree: &mut Tree, res: &mut Resources| {
        tree.frame(res)
            .draws
            .iter()
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.color.a()))
            .collect::<Vec<u8>>()
    };
    let full = alphas(&mut tree, &mut res);
    assert!(
        !full.is_empty() && full.iter().all(|&a| a == 255),
        "{full:?}"
    );
    s.close(LoadingClose::AgentInit, 0);
    s.advance(&mut tree, 750);
    let half = alphas(&mut tree, &mut res);
    assert!(half.iter().all(|&a| a == 127 || a == 128), "{half:?}");
    s.advance(&mut tree, 1_500);
    assert_eq!(alphas(&mut tree, &mut res), []);
}

// ---- the progress bar ---------------------------------------------------------------

/// The fill art's `u` with the image list's half-texel inset.
const U: [f32; 2] = [0.5 / 256.0, 255.5 / 256.0];

fn quad(x: [Unit; 2], u: [f32; 2]) -> FillQuad {
    FillQuad { x, u }
}

#[test]
fn the_fill_is_the_client_s_three_quads_at_0_37_and_100_percent() {
    let du = U[1] - U[0];
    // 0 %: the head's texels 180.. sit at the left edge; no stretched head.
    assert_eq!(
        fill_quads(800.0, 0.0, U),
        vec![
            quad([0.0, 76.0], [U[0] + 180.0 / 256.0 * du, U[1]]),
            quad([76.0, 800.0], [U[1], U[1]]),
        ]
    );
    // 37 %: round(0.37 × (800 − 6)) = 294; the art 1:1 over 114..370.
    assert_eq!(
        fill_quads(800.0, 0.37, U),
        vec![
            quad([0.0, 114.0], [U[0], U[0]]),
            quad([114.0, 370.0], [U[0], U[1]]),
            quad([370.0, 800.0], [U[1], U[1]]),
        ]
    );
    // 100 %: the head's last texel at the right edge, the tail cut off.
    assert_eq!(
        fill_quads(800.0, 1.0, U),
        vec![
            quad([0.0, 614.0], [U[0], U[0]]),
            quad([614.0, 800.0], [U[0], U[1] - 70.0 / 256.0 * du]),
        ]
    );
    // Malformed: a bar narrower than the head's tail clamps both sides.
    let q = fill_quads(10.0, 0.5, U);
    assert_eq!(q.len(), 1, "{q:?}");
    assert_eq!(q[0].x, [0.0, 10.0]);
}

#[test]
fn the_frame_is_the_bar_grown_3_2_4_3_with_16_unit_margins() {
    let bar = Rect::new(100.0, 700.0, 800.0, 16.0);
    assert_eq!(frame_rect(bar), Rect::new(97.0, 698.0, 807.0, 21.0));
    let grid = frame_grid(bar);
    assert_eq!(grid.x.pos, [97.0, 113.0, 888.0, 904.0]);
    // 21 units is under two margins: split in half.
    assert_eq!(grid.y.pos, [698.0, 708.5, 708.5, 719.0]);
    assert_eq!(grid.x.tex[0], 0.5 / 32.0, "half a texel in");
}

#[test]
fn the_percent_text_is_one_pixel_lower_and_needs_0_7_of_a_line() {
    let bar = Rect::new(100.0, 700.0, 800.0, 16.0);
    assert_eq!(text_rect(bar, 0.5), Rect::new(100.0, 700.5, 800.0, 16.0));
    assert!(shows_text(14.0, 20.0), "0.7 × 20 = 14");
    assert!(!shows_text(13.9, 20.0));
    assert_eq!(percent_glyphs(0), "0%");
    assert_eq!(percent_glyphs(37), "37%");
}

#[test]
fn the_bar_draws_its_fill_its_text_then_its_frame() {
    let mut res = res();
    for file in [art::BAR_SKINS[art::BAR_SKIN], art::BAR_FRAME] {
        image(&mut res, file);
    }
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut s = built(&mut res, &mut tree, &SPEC);
    assert!(s.update(&mut tree, &mut res, at(37), 0));
    let draws = tree.frame(&mut res).draws;
    let sizes: Vec<usize> = draws.iter().map(|d| d.mesh.vertices.len()).collect();
    // The three fill quads (one texture, one mesh) first; the 16-vertex
    // frame last; the text between.
    assert!(sizes.len() >= 3, "{sizes:?}");
    assert_eq!(sizes.first(), Some(&12), "{sizes:?}");
    assert_eq!(sizes.last(), Some(&16), "{sizes:?}");
}

// ---- the tree and the address -------------------------------------------------------------

#[test]
fn the_tree_is_the_client_s_eight_children_by_code_and_layer() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let s = built(&mut res, &mut tree, &SPEC);
    let codes: Vec<u32> = [
        code::SERVER_IP,
        code::IMAGE,
        code::MISSION,
        code::BAR,
        code::STATUS,
        code::REMAINING,
        code::TOP_BAR,
        code::BAND,
    ]
    .into_iter()
    .filter(|&c| tree.child(s.frame, c).is_some())
    .collect();
    assert_eq!(codes.len(), 8, "no ad, no disclaimer");
    assert!(tree.child(s.frame, 7).is_none());
    assert_eq!(tree.children(s.frame).len(), 8);
    // The image fills the frame; ServerIp is hidden without an address.
    assert_eq!(tree.rect(s.image), tree.rect(s.frame));
    assert!(!tree.visible(s.server_ip));
    // `Mission` from the plain form: centred, in the upper half.
    let m = tree.rect(s.mission).expect("placed");
    let f = tree.rect(s.frame).expect("placed");
    assert!((m.x + m.w * 0.5 - f.w * 0.5).abs() <= 1.0, "{m:?} in {f:?}");
    assert!(m.w > 0.0 && m.h > 0.0 && m.bottom() < f.h * 0.5, "{m:?}");
}

/// Eden's warning stands over the status line, wrapped to the bar's width, on
/// a narrow window too; a second one changes nothing.
///
/// Fails when the warning is measured on one line.
#[test]
fn a_warning_stands_over_the_status_line() {
    let mut heights = Vec::new();
    for device in [[1280, 800], [420, 800]] {
        let mut res = res();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut tree = crate::game::test_support::stepped_tree(device);
        let mut s = built(&mut res, &mut tree, &SPEC);
        for _ in 0..2 {
            s.warn(&mut tree, &mut res, EdenText::CardMemoryShort);
        }
        assert_eq!(tree.children(s.frame).len(), 9);
        let id = tree.child(s.frame, code::WARNING).expect("the warning");
        let (at, bar) = (tree.rect(id), tree.rect(s.bar));
        let (at, bar) = at.zip(bar).expect("both placed");
        let status = tree.rect(s.status).expect("placed");
        assert_eq!((at.x, at.w), (bar.x, bar.w));
        assert!((at.bottom() + TEXT_GAP - status.y).abs() < 0.01, "{at:?}");
        assert!(at.y > 0.0, "{at:?}");
        heights.push(at.h);
    }
    assert!(heights[1] > heights[0] && heights[0] > 0.0, "{heights:?}");
}

/// `ServerIp` wraps (style 0), so its frame must be as wide as the text that
/// measured it: at every scale, with the form and without, the address lays
/// out on one line.
#[test]
fn the_address_lays_out_on_one_line_at_every_scale() {
    /// Every face id a text style can name.
    const FACES: u32 = 16;
    const FORMS: &str =
        "[Loading]\nDefSize=1000,700\nMission=300,50,400,60,t\nServerIp=8,9,0,0,lt\n";
    let forms = UiForms::parse(FORMS.as_bytes()).expect("forms");
    let spec = LoadingSpec {
        server_address: Some(ServerAddress::new([192, 0, 2, 1])),
        mobile: false,
        ..SPEC
    };
    // Digits and dots: 5 wide, spacing 1 (the face's own pixels).
    let glyph = crate::game::UiGlyph {
        atlas: [0, 0, 5, 8],
        bearing_y: 2,
        advance: 5,
        kern_left: [0; 4],
        kern_width: [5; 4],
        kerned: false,
    };
    let face = Arc::new(crate::game::UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![255_u8; 64]),
        glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
    });
    for level in UiScaleLevel::ALL {
        for device in [[1024, 768], [1280, 800], [1920, 1080], [2560, 1440]] {
            for with_forms in [None, Some(&forms)] {
                let mut res = res();
                let mut tree = Tree::new(UiScale::new(
                    ScaleInputs::desktop(level),
                    &res.heights(0),
                    device,
                ));
                let step = tree.scale().text_step();
                for f in 0..FACES {
                    res.insert_face(0, step, f, Arc::clone(&face));
                }
                let root = tree.root();
                let s = LoadingScreen::build(&mut tree, &mut res, root, with_forms, &spec);
                let scale = *tree.scale();
                let rect = tree.rect(s.server_ip).expect("placed");
                let t = tree
                    .control_mut::<LoadingText>(s.server_ip)
                    .expect("ServerIp");
                let digits = ServerAddress::new([192, 0, 2, 1]).dotted_for_glyph();
                let slots = [SlotValue::Glyphs(&digits)];
                let rich = slot_text();
                // What `draw` asks for (`LoadingText::request` over the view).
                let drawn = TextRequest {
                    text: &rich,
                    rect,
                    style: t.style,
                    extra_effects: t.effects,
                    colour: t.colour,
                    flags: t.flags,
                    hovered_anchor: None,
                    slots: &slots,
                    frame: s.server_ip,
                    generation: 0,
                };
                let one_line = t.address_size(&mut res, &scale).expect("an address");
                assert!(one_line[0] > 0.0, "the faces measured it");
                let laid = text::measure(&mut res, &drawn, &scale);
                assert_eq!(
                    laid[1],
                    one_line[1],
                    "{level:?} {device:?} forms={}: wrapped in a {}-wide frame",
                    with_forms.is_some(),
                    rect.w
                );
            }
        }
    }
}

#[test]
fn the_address_shows_only_on_screen_and_never_in_debug() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let spec = LoadingSpec {
        server_address: Some(ServerAddress::new([192, 0, 2, 7])),
        mobile: false,
        ..SPEC
    };
    let s = built(&mut res, &mut tree, &spec);
    assert!(tree.visible(s.server_ip));
    for printed in [
        format!("{spec:?}"),
        format!("{s:?}"),
        format!("{:?}", ServerAddress::new([192, 0, 2, 7])),
    ] {
        assert!(!printed.contains("192"), "{printed}");
    }
}

/// Under pref flag `0x71` the loading frame is placed by `[LoadingMobile]`:
/// `Mission` higher (top 11, not 43), the same size.
///
/// Fails when `[Loading]` places it whatever the flag.
#[test]
fn the_mobile_flag_places_by_loading_mobile() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let desktop = built(&mut res, &mut tree, &SPEC);
    let d = tree.rect(desktop.mission).expect("placed");
    let mobile = LoadingSpec {
        mobile: true,
        ..SPEC
    };
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let m = built(&mut res, &mut tree, &mobile);
    let m = tree.rect(m.mission).expect("placed");
    assert_eq!((m.w, m.h), (d.w, d.h));
    assert!(m.y < d.y, "higher on mobile: {m:?} against {d:?}");
}
