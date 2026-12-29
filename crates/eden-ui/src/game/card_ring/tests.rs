use super::*;
use crate::game::card_select::model::{
    bone_offset, dot, frame_geometry, frame_lit, frame_normal, project_point, specular_uv,
};
use crate::game::{
    FaceHeights, FrameId, FrameSpec, GameInput, Modifiers, ScaleInputs, Tree, UiImage, UiKey,
    UiScale, UiScaleLevel,
};
use egui::epaint::Vertex;

/// The ring's camera for a frame of `size`.
fn ring_camera(size: [Unit; 2]) -> SelectCamera {
    SelectCamera::new(size, &CardSelectParams::RING)
}

/// The ring's face half extents.
const FACE_HALF: [f32; 2] = [CARD_SIZE * CARD_INNER * 0.5; 2];
use eden_client::{CharacterCard, CharacterName};

/// The Selector's form rect, `0,480 1024×288`.
const BAND: Rect = Rect::new(0.0, 480.0, 1024.0, 288.0);

fn heights() -> FaceHeights {
    crate::game::test_support::heights()
}

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1024, 768],
    )
}

/// `n` synthetic cards (fixture names only, never read by the ring).
fn roster(n: usize) -> Arc<PregameCharacters> {
    let mut r = PregameCharacters::from_login(0, 0, Vec::new());
    for _ in 0..n {
        r.push(CharacterCard {
            name: CharacterName::new("Synthetic Ring".to_owned()),
            error: 0,
            last_outpost: 0,
            campaign: 0,
            level: 1,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            primary_profession: 1,
            secondary_profession: 0,
            appearance_word: 0,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
        });
    }
    Arc::new(r)
}

/// A ring with its intro finished (cards upright).
fn ring(n: usize) -> CardRing {
    let mut r = CardRing::new(roster(n), (n > 0).then_some(0));
    r.finish_intro();
    r
}

fn key(key: UiKey) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    }
}

fn centre_x(r: Rect) -> Unit {
    r.x + r.w / 2.0
}

fn settle(ring: &mut CardRing, view: &FrameView<'_>) {
    for _ in 0..600 {
        ring.advance(view, 1.0 / 60.0);
    }
}

#[test]
fn the_camera_and_spline_are_fixed() {
    let cam = ring_camera([BAND.w, BAND.h]);
    assert_eq!(cam.width, 2.0);
    assert!((cam.tan_half - (1.308_997_f32 * 0.5).tan()).abs() < 1e-6);
    // The eye sees x = ±1 at z = 0: R = 2 spans the frame.
    assert!((-EYE_Z * cam.tan_half - 1.0).abs() < 1e-4);
    assert_eq!(f32::from_bits(0xbfa6_d016), EYE_Z);
    let pts = spline_points(VISIBLE_CARDS, &cam);
    assert_eq!(pts.len(), 7);
    assert!((pts[0][0] + 1.2).abs() < 1e-6 && pts[0][2].abs() < 1e-6);
    assert!(pts[3][0].abs() < 1e-6 && (pts[3][2] - 1.2).abs() < 1e-6);
    assert!((pts[6][0] - 1.2).abs() < 1e-6);
    // Catmull-Rom passes through its points; there `ceil u == floor u`,
    // so the tangent is half the chord from the previous point.
    let (p, d) = spline(&pts, 0.5);
    assert!((p[0] - pts[3][0]).abs() < 1e-6 && (p[2] - pts[3][2]).abs() < 1e-6);
    assert!((d[0] - (pts[3][0] - pts[2][0]) * 0.5).abs() < 1e-6);
    // Between points: the ordinary derivative, symmetric about the middle.
    let (_, a) = spline(&pts, 0.4);
    let (_, b) = spline(&pts, 0.6);
    assert!((a[0] - b[0]).abs() < 1e-4 && (a[2] + b[2]).abs() < 1e-4);
    // A very wide frame widens R and narrows nothing else.
    let wide = ring_camera([5000.0, 288.0]);
    assert!(wide.width > 2.0);
}

#[test]
fn card_t_centres_the_list_and_view_limit_follows_the_client() {
    // 8 cards, 8 visible, view 0: t spans 0..=1 exactly.
    assert_eq!(card_t(0, 8, 8, 0.0), 0.0);
    assert!((card_t(7, 8, 8, 0.0) - 1.0).abs() < 1e-6);
    // One card: at the centre.
    assert_eq!(card_t(0, 1, 8, 0.0), 0.5);
    assert_eq!(view_limit(6, 8), None, "n <= v - 2: held at 0");
    assert!((view_limit(8, 8).unwrap() - 1.5 / 7.0).abs() < 1e-6);
    assert!((view_limit(20, 8).unwrap() - 7.5 / 7.0).abs() < 1e-6);
}

#[test]
fn no_cards_draw_nothing_and_keys_do_nothing() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(0);
    assert_eq!(r.places(BAND), []);
    assert_eq!(r.selected(), None);
    assert_eq!(r.key(&view, key(UiKey::Right)), KeyOutcome::Consumed(None));
    assert_eq!(r.step(-1), None);
    assert_eq!(r.take_events(), []);
}

#[test]
fn one_card_sits_centred_and_largest_when_selected() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(1);
    // The player's select (a key, wrapping onto itself) grows the card.
    r.step(1);
    settle(&mut r, &view);
    let p = r.places(BAND);
    assert_eq!(p.len(), 1);
    assert!(p[0].selected);
    assert_eq!(p[0].t, 0.5);
    // At an exact spline point the client's tangent is the half chord from
    // the previous point, so a lone card is turned a little: its centre
    // is off 512 by a few units, not more.
    assert!((centre_x(p[0].rect) - 512.0).abs() < 8.0);
    assert!((p[0].rect.y + p[0].rect.h / 2.0 - (BAND.y + BAND.h / 2.0)).abs() < 1e-3);
    // Side = 0.4 · 1.2 · (w/2) / (depth · tan): depth = 1.2 − EYE_Z.
    let cam = ring_camera([BAND.w, BAND.h]);
    let want = CARD_SIZE * SCALE_SELECTED * 512.0 / ((1.2 - EYE_Z) * cam.tan_half);
    assert!(
        (p[0].rect.h - want).abs() < 0.05,
        "{} vs {want}",
        p[0].rect.h
    );
    assert!((p[0].face.w - p[0].rect.w * CARD_INNER).abs() < 1e-3);
}

#[test]
fn eight_cards_fill_the_half_circle_symmetrically() {
    // No selection: the view stays at 0 (a selected card 0 would scroll).
    let mut r = CardRing::new(roster(8), None);
    r.finish_intro();
    let places = r.places(BAND);
    assert_eq!(places.len(), 8, "view 0: t = 0..=1, all drawn");
    let at = |i: usize| places.iter().find(|p| p.index == i).unwrap();
    // Mirror pairs (ignore card 0's selection scale: compare 1↔6, 2↔5, 3↔4).
    for (a, b) in [(1, 6), (2, 5), (3, 4)] {
        let (pa, pb) = (at(a), at(b));
        assert!((centre_x(pa.rect) + centre_x(pb.rect) - 1024.0).abs() < 0.01);
        assert!((pa.rect.h - pb.rect.h).abs() < 0.01);
    }
    // Nearer the ends = nearer the eye = taller; far first in paint order.
    assert!(at(1).rect.h > at(3).rect.h);
    assert!(places.windows(2).all(|w| w[0].depth >= w[1].depth));
    // The end of the half circle (x = 1.2) projects past the frame edge.
    assert!(centre_x(at(7).rect) > 1024.0);
}

#[test]
fn select_scrolls_a_card_into_the_middle_span_only_when_outside_it() {
    let mut r = ring(12);
    r.select(0, false);
    let t0 = card_t(0, 12, 8, r.view_pos());
    assert!((KEEP_IN[0]..=KEEP_IN[1]).contains(&t0), "t = {t0}");
    let v = r.view_pos();
    r.select(1, false);
    assert_eq!(r.view_pos(), v, "inside the span: no scroll");
    r.select(11, false);
    let t11 = card_t(11, 12, 8, r.view_pos());
    assert!((KEEP_IN[0]..=KEEP_IN[1]).contains(&t11), "t = {t11}");
}

#[test]
fn keys_wrap_both_ways_and_notify() {
    let s = scale();
    let view = FrameView::new(FrameId(7), BAND, &s);
    let mut r = ring(3);
    assert_eq!(
        r.key(&view, key(UiKey::Left)),
        KeyOutcome::Consumed(Some(Notify::Selected {
            id: FrameId(7),
            index: 2
        }))
    );
    r.key(&view, key(UiKey::Up));
    assert_eq!(r.selected(), Some(0), "next from the last wraps to 0");
    r.key(&view, key(UiKey::Down));
    assert_eq!(r.selected(), Some(2));
    r.key(&view, key(UiKey::Right));
    assert_eq!(r.selected(), Some(0));
    assert_eq!(r.key(&view, key(UiKey::Home)), KeyOutcome::Ignored);
    let mut up = key(UiKey::Right);
    up.pressed = false;
    assert_eq!(r.key(&view, up), KeyOutcome::Ignored);
    assert_eq!(r.take_events().len(), 4);
}

#[test]
fn the_wheel_scrolls_the_view_not_the_selection_and_only_when_settled() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(12);
    r.select(5, false);
    let v = r.view_pos();
    assert!(r.wheel(&view, -30.0));
    let want = v + 30.0 * (WHEEL_RATE / 8.0);
    assert!((r.view_pos() - want).abs() < 1e-6);
    assert_eq!(r.selected(), Some(5));
    // Not settled: ignored.
    r.select(11, true);
    let before = r.view_pos();
    r.wheel(&view, -30.0);
    assert_eq!(r.view_pos(), before);
    // Clamped to the limit.
    let mut r = ring(12);
    for _ in 0..100 {
        r.wheel(&view, 120.0);
    }
    assert!((r.view_pos() - view_limit(12, 8).unwrap()).abs() < 1e-6);
}

#[test]
fn hovering_the_outer_eighth_scrolls_quadratically_and_clamps() {
    let sc = scale();
    let mut view = FrameView::new(FrameId(1), BAND, &sc);
    let mut rg = ring(20);
    rg.select(10, false);
    let before = rg.view_pos();
    view.pointer = Some([BAND.right() - 1.0, BAND.y + 10.0]);
    rg.advance(&view, 0.1);
    let ndc = (BAND.w - 1.0) / 512.0 - 1.0;
    let depth = (ndc - HOVER_EDGE) * 4.0;
    assert!((rg.view_pos() - (before - depth * depth * 0.1 * 1.0)).abs() < 1e-4);
    assert_eq!(rg.selected(), Some(10), "hover moves the view only");
    view.pointer = Some([BAND.x + 600.0, BAND.y + 10.0]);
    let before = rg.view_pos();
    rg.advance(&view, 0.1);
    assert_eq!(rg.view_pos(), before, "inside: no scroll");
    view.pointer = Some([BAND.x, BAND.y + 10.0]);
    for _ in 0..200 {
        rg.advance(&view, 0.1);
    }
    assert!((rg.view_pos() - view_limit(20, 8).unwrap()).abs() < 1e-5);
    // Few cards: held at 0.
    let mut few = ring(4);
    few.advance(&view, 1.0);
    assert_eq!(few.view_pos(), 0.0);
}

#[test]
fn scales_spring_to_selected_hovered_and_rest() {
    let s = scale();
    let mut view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(8);
    // new()'s select is the parent's: hovered scale only.
    settle(&mut r, &view);
    assert!((r.sel.anims[0].scale[0] - SCALE_HOVERED).abs() < 1e-3);
    assert_eq!(r.grown(), None);
    // The player's select (a key) grows card 1 alone.
    r.step(1);
    let two = r.places(BAND).into_iter().find(|p| p.index == 2).unwrap();
    view.pointer = Some([centre_x(two.face), two.face.y + two.face.h / 2.0]);
    settle(&mut r, &view);
    assert_eq!(r.grown(), Some(1));
    assert!((r.sel.anims[1].scale[0] - SCALE_SELECTED).abs() < 1e-3);
    assert!((r.sel.anims[2].scale[0] - SCALE_HOVERED).abs() < 1e-3);
    assert!((r.sel.anims[0].scale[0] - 1.0).abs() < 1e-3);
    assert!((r.sel.anims[4].scale[0] - 1.0).abs() < 1e-3);
    // A programmatic select moves the selection, not the grown card.
    r.select(4, false);
    settle(&mut r, &view);
    assert!((r.sel.anims[4].scale[0] - SCALE_HOVERED).abs() < 1e-3);
    assert!((r.sel.anims[1].scale[0] - SCALE_SELECTED).abs() < 1e-3);
    // Fresh cards (a rebuild) have none.
    r.set_order((0..8).rev().collect());
    assert_eq!(r.grown(), None);
    view.pointer = None;
    settle(&mut r, &view);
    assert_eq!(r.next_tick(), Some(0.0), "the selected card's glow scrolls");
    let mut idle = CardRing::new(roster(3), None);
    idle.finish_intro();
    settle(&mut idle, &view);
    assert_eq!(idle.next_tick(), None, "no selection, settled: asleep");
}

#[test]
fn set_roster_keeps_the_index_clamped_and_empties_to_none() {
    let mut r = ring(8);
    r.select(6, false);
    r.set_roster(roster(4));
    assert_eq!(r.selected(), Some(3));
    r.set_roster(roster(0));
    assert_eq!(r.selected(), None);
    // A new roster leaves the selection alone: no selection stays none.
    r.set_roster(roster(2));
    assert_eq!(r.selected(), None);
    assert_eq!(CardRing::new(roster(3), Some(9)).selected(), Some(2));
    assert_eq!(CardRing::new(roster(0), Some(0)).selected(), None);
}

#[test]
fn placeholder_until_faces_go_live_then_targets_and_frees() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    let mut r = ring(12);
    let draw = |r: &CardRing, res: &mut Resources| {
        let mut out = DrawList::new(s.to_device(BAND));
        r.draw(&view, &mut out, res);
        out.into_parts().2
    };
    assert!(draw(&r, &mut res).is_empty(), "off: no scene texture");
    r.set_faces_live(true);
    let scenes = draw(&r, &mut res);
    assert!(!scenes.is_empty() && scenes.len() <= CARD_TARGETS);
    assert!(scenes.iter().all(|sc| sc.size == CARD_TEXELS));
    let ids: Vec<usize> = scenes
        .iter()
        .filter_map(|sc| viewport::card_index(sc.id))
        .collect();
    assert!(ids.contains(&0));
    // Scroll card 0 out of view: its target is freed once.
    r.select(11, false);
    let scenes = draw(&r, &mut res);
    let now: Vec<usize> = scenes
        .iter()
        .filter_map(|sc| viewport::card_index(sc.id))
        .collect();
    assert!(!now.contains(&0));
    let (_, frees, _) = res.drain();
    assert!(!frees.is_empty(), "the targets that left were freed");
}

#[test]
fn the_arrow_strip_is_three_quads_mirrored_on_the_right() {
    let q = arrow_quads(BAND);
    assert_eq!(q[0].0, Rect::new(0.0, 480.0, 502.0, 256.0));
    assert_eq!(q[1].0, Rect::new(502.0, 480.0, 20.0, 256.0));
    assert_eq!(q[2].0, Rect::new(522.0, 480.0, 502.0, 256.0));
    assert_eq!(q[0].1[2], 0.980_468_75);
    assert_eq!(q[1].1[0], q[1].1[2], "the middle stretches one column");
    assert_eq!((q[2].1[0], q[2].1[2]), (0.980_468_75, 0.0), "mirrored");
    // Narrow: split at the centre.
    let n = arrow_quads(Rect::new(0.0, 0.0, 800.0, 288.0));
    assert_eq!(n[0].0.w, 400.0);
    assert_eq!(n[1].0.w, 0.0);
    assert!((n[0].1[2] - 400.0 / 502.0).abs() < 1e-6);
    // Drawn with op 7.
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    res.insert_image(UiImage {
        file_id: ART_ARROWS,
        width: 4,
        height: 2,
        rgba: Arc::from(vec![255_u8; 32]),
    });
    let mut out = DrawList::new(s.to_device(BAND));
    ring(0).draw(&view, &mut out, &mut res);
    let draws = out.into_draws();
    assert_eq!(draws.len(), 1);
    assert_eq!(draws[0].mesh.vertices.len(), 12);
    assert_eq!(draws[0].blend, Blend::Alpha);
}

#[test]
fn the_intro_flips_cards_up_staggered_from_the_third_prepare() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = CardRing::new(roster(5), Some(0));
    let height = |r: &CardRing, i: usize| {
        r.places(BAND)
            .iter()
            .find(|p| p.index == i)
            .map_or(0.0, |p| p.rect.h)
    };
    assert_eq!(height(&r, 0), 0.0, "flat before the intro");
    // Stages 0 and 1: nothing moves, however long.
    r.advance(&view, 1.0);
    r.advance(&view, 1.0);
    assert_eq!(height(&r, 0), 0.0);
    // Stage 2: card 0 starts at once, card 4 only after 0.5 s.
    r.advance(&view, 0.1);
    assert!(height(&r, 0) > 0.0);
    assert_eq!(height(&r, 4), 0.0);
    for _ in 0..5 {
        r.advance(&view, 0.1);
    }
    assert!(height(&r, 4) > 0.0, "started by 0.6 s");
    assert!(
        height(&r, 0) > height(&r, 4),
        "earlier cards are further up"
    );
    for _ in 0..60 {
        r.advance(&view, 0.1);
    }
    let mut done = CardRing::new(roster(5), Some(0));
    done.finish_intro();
    assert!((height(&r, 4) - height(&done, 4)).abs() < 0.01);
    // One card: started at once (the client's 0/0; a divergence).
    let mut one = CardRing::new(roster(1), Some(0));
    for _ in 0..30 {
        one.advance(&view, 0.1);
    }
    assert!(height(&one, 0) > 0.0);
}

#[test]
fn only_the_selected_card_glows_additively_and_the_strip_scrolls() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    res.insert_image(UiImage {
        file_id: ART_SELECTION,
        width: 4,
        height: 4,
        rgba: Arc::from(vec![255_u8; 64]),
    });
    let glow = res.image(ART_SELECTION).unwrap().0.texture_id();
    let mut r = ring(8);
    let draw = |r: &CardRing, res: &mut Resources| {
        let mut out = DrawList::new(s.to_device(BAND));
        r.draw(&view, &mut out, res);
        out.into_draws()
            .into_iter()
            .filter(|d| d.mesh.texture_id == glow)
            .collect::<Vec<_>>()
    };
    let d = draw(&r, &mut res);
    assert_eq!(d.len(), 1, "one glow: the selected card's");
    assert_eq!(d[0].blend, Blend::Add);
    // Phase 0: 4 edges × 2 bands, u exactly 0 → 1 around.
    assert_eq!(d[0].mesh.vertices.len(), 32);
    assert!(
        d[0].mesh
            .vertices
            .iter()
            .all(|v| (0.0..=1.0).contains(&v.uv.x))
    );
    // The band lies inside the card rect.
    let card = r
        .places(BAND)
        .into_iter()
        .find(|p| p.selected)
        .unwrap()
        .rect;
    let dev = s.to_device(card);
    assert!(d[0].mesh.vertices.iter().all(|v| {
        v.pos.x >= dev.x - 1e-3
            && v.pos.x <= dev.x + dev.w + 1e-3
            && v.pos.y >= dev.y - 1e-3
            && v.pos.y <= dev.y + dev.h + 1e-3
    }));
    // After 0.3 s the phase is 0.15: one extra cut, u still in 0..=1.
    for _ in 0..3 {
        r.advance(&view, 0.1);
    }
    assert!((r.sel.anims[0].phase - 0.15).abs() < 1e-5);
    let d = draw(&r, &mut res);
    assert_eq!(d[0].mesh.vertices.len(), 40);
    assert!(
        d[0].mesh
            .vertices
            .iter()
            .all(|v| (-1e-5..=1.0 + 1e-5).contains(&v.uv.x))
    );
    // No selection: no glow.
    let mut none = CardRing::new(roster(3), None);
    none.finish_intro();
    assert!(draw(&none, &mut res).is_empty());
}

/// `mesh`'s x and z extents.
fn extents(mesh: &CardFrameMesh) -> ([f32; 2], [f32; 2]) {
    let span = |k: usize| {
        let it = mesh.vertices().iter().map(|v| v[k]);
        [
            it.clone().fold(f32::MAX, f32::min),
            it.fold(f32::MIN, f32::max),
        ]
    };
    (span(0), span(2))
}

#[test]
fn the_parametric_frame_fits_the_geosets_extents_and_faces_the_eye() {
    let mesh = parametric_frame();
    assert!(!mesh.is_empty());
    let (x, z) = extents(&mesh);
    assert!((x[0] + 0.1946).abs() < 1e-3 && (x[1] - 0.1946).abs() < 1e-3);
    assert!(
        z[0] < GLOW_Z && z[1] >= 0.0,
        "the rim stands in front of the glow"
    );
    // Every stored normal, swapped back, faces the eye (−z) or sideways.
    assert!(mesh.vertices().iter().all(|v| v[4] <= 0.0));
    // The inner corners cover the face's corners.
    let h = CARD_SIZE * CARD_INNER * 0.5;
    let inner_corner = mesh
        .vertices()
        .iter()
        .filter(|v| (v[2] + 0.0087).abs() < 1e-4 && v[0] > 0.0 && v[1] > 0.0)
        .map(|v| v[0].min(v[1]))
        .fold(f32::MIN, f32::max);
    assert!(inner_corner < h + 0.004, "{inner_corner}");
    // An empty mesh selects it; a real one replaces it.
    let mut r = ring(1);
    r.set_frame_mesh(CardFrameMesh::empty());
    assert_eq!(r.frame_mesh(), &mesh);
    let one = CardFrameMesh::from_parts(vec![[0.0; 6]; 3], vec![0, 1, 2]).unwrap();
    r.set_frame_mesh(one.clone());
    assert_eq!(r.frame_mesh(), &one);
}

/// The exe's geoset (`EDEN_GAME_EXE`): its extents; its normals agree with
/// its faces only with y and z swapped back, and then in sign with the
/// winding's normal (the back-face cull).
#[test]
#[ignore = "requires a real Gw.exe (EDEN_GAME_EXE)"]
fn the_exe_frame_normals_are_swapped_and_the_winding_faces_out() {
    let Some(exe) = std::env::var_os("EDEN_GAME_EXE") else {
        println!("SKIPPED -- NOT A PASS: no EDEN_GAME_EXE");
        return;
    };
    let mesh = CardFrameMesh::open(std::path::Path::new(&exe)).unwrap();
    let (x, z) = extents(&mesh);
    assert!((x[0] + 0.1946).abs() < 1e-3 && (x[1] - 0.1946).abs() < 1e-3);
    assert!(z[0] < GLOW_Z && z[1] > 0.0);
    let agree = |swap: bool, signed: bool| {
        mesh.indices()
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| {
                let v = t
                    .iter()
                    .map(|&i| mesh.vertices()[usize::from(i)])
                    .collect::<Vec<_>>();
                let edge = |k: usize| [0, 1, 2].map(|i| v[k][i] - v[0][i]);
                let (e1, e2) = (edge(1), edge(2));
                let face = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                let normal = v.iter().fold([0.0; 3], |acc, vert| {
                    let each = if swap {
                        [vert[3], vert[5], vert[4]]
                    } else {
                        [vert[3], vert[4], vert[5]]
                    };
                    [acc[0] + each[0], acc[1] + each[1], acc[2] + each[2]]
                });
                if signed {
                    return dot(face, normal) > 0.0;
                }
                let lengths = (dot(face, face) * dot(normal, normal)).sqrt();
                lengths > 1e-12 && (dot(face, normal) / lengths).abs() > 0.8
            })
            .count()
    };
    assert!(
        agree(true, false) > 250 && agree(false, false) < 160,
        "{} {}",
        agree(true, false),
        agree(false, false)
    );
    assert!(agree(true, true) >= 330, "{}", agree(true, true));
    // Cull NONE: all 338 triangles reach the paint parts, upright and
    // mid-flip.
    let s = scale();
    let camera = ring_camera([BAND.w, BAND.h]);
    for flip in [1.0, 0.5] {
        let g = frame_geometry(&mesh, &centre_place(flip), BAND, &camera, &s);
        assert_eq!(g.parts.iter().map(Vec::len).sum::<usize>(), 1014, "{flip}");
    }
}

#[test]
fn a_card_draws_its_lit_frame_around_the_face_in_depth_order() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    let r = ring(1);
    let mut out = DrawList::new(s.to_device(BAND));
    r.draw(&view, &mut out, &mut res);
    let draws = out.into_draws();
    let sizes: Vec<usize> = draws.iter().map(|d| d.mesh.vertices.len()).collect();
    // [behind, face, between, front]; the face is the cut quad
    // (`FACE_VERTICES`). The parametric rim lies wholly in front of the
    // face plane, so nothing of it paints before the face.
    let face = sizes
        .iter()
        .position(|&n| n == crate::game::card_select::model::FACE_VERTICES)
        .unwrap();
    let frame_len = r.frame_mesh().vertices().len();
    assert_eq!(face, 0, "{sizes:?}");
    assert!(sizes[face + 1..].contains(&frame_len), "{sizes:?}");
    // The frame's outline is the card's, less the plate's 0.195 / 0.2.
    let place = r.places(BAND)[0];
    let card = s.to_device(place.rect);
    let frame = &draws[face + 1].mesh;
    let used: Vec<&Vertex> = frame
        .indices
        .iter()
        .map(|&i| &frame.vertices[i as usize])
        .collect();
    let xs = used.iter().map(|v| v.pos.x);
    let (left, right) = (
        xs.clone().fold(f32::MAX, f32::min),
        xs.fold(f32::MIN, f32::max),
    );
    assert!(left > card.x && right < card.x + card.w);
    assert!(
        right - left > card.w * 0.9,
        "{} vs {}",
        right - left,
        card.w
    );
}

#[test]
fn the_frame_is_lit_by_the_backdrop_chapters_light() {
    let ch4 = FrameLight::CH4;
    let len = dot(ch4.dir, ch4.dir).sqrt();
    let toward = ch4.dir.map(|c| -c / len);
    // Facing the light: sat(2·texel·(ambient + diffuse)).
    assert_eq!(frame_lit(toward, FRAME_TEXEL, &ch4), [77, 83, 85, 255]);
    // Facing away: the ambient alone. Ch4 is dim and blue.
    assert_eq!(
        frame_lit(toward.map(|c| -c), FRAME_TEXEL, &ch4),
        [17, 26, 33, 255]
    );
    // Ch4's light travels up, so a down-facing bevel is the lit one.
    let lum = |c: [u8; 4]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
    assert!(
        lum(frame_lit([0.0, -1.0, 0.0], FRAME_TEXEL, &ch4))
            > lum(frame_lit([0.0, 1.0, 0.0], FRAME_TEXEL, &ch4))
    );
    // Pref values: 0 = Ch1 … 3 = Ch4, saturating.
    assert_eq!(FrameLight::for_chapter_pref(0), FrameLight::CH1);
    assert_eq!(FrameLight::for_chapter_pref(1), FrameLight::CH2);
    assert_eq!(FrameLight::for_chapter_pref(2), FrameLight::CH3);
    assert_eq!(FrameLight::for_chapter_pref(3), FrameLight::CH4);
    assert_eq!(FrameLight::for_chapter_pref(99), FrameLight::CH4);
    // The ring starts under Ch4 (the demo's backdrop) and follows set_light.
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    let mut r = ring(1);
    assert_eq!(r.light(), &FrameLight::CH4);
    let colours = |r: &CardRing, res: &mut Resources| {
        let mut out = DrawList::new(s.to_device(BAND));
        r.draw(&view, &mut out, res);
        out.into_draws()
            .into_iter()
            .filter(|d| {
                d.blend == Blend::Opaque
                    && d.mesh.vertices.len() != crate::game::card_select::model::FACE_VERTICES
            })
            .flat_map(|d| d.mesh.vertices.into_iter().map(|v| v.color))
            .collect::<Vec<_>>()
    };
    let dim = colours(&r, &mut res);
    r.set_light(FrameLight::CH2);
    assert_ne!(colours(&r, &mut res), dim);
}

#[test]
fn the_specular_blob_is_the_clients_formula() {
    let t = specular_texture();
    assert_eq!(t.len(), 32 * 32 * 4);
    let at = |x: usize, y: usize| &t[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
    assert_eq!(at(16, 16), [200, 200, 200, 255], "the peak");
    // r = 0.5: 200 · 0.25.
    assert_eq!(at(8, 16), [50, 50, 50, 255]);
    assert_eq!(at(16, 24)[0], 50);
    // r = 1 on the axes, beyond it in the corners: black, still opaque.
    assert_eq!(at(0, 16), [0, 0, 0, 255]);
    assert_eq!(at(31, 31), [0, 0, 0, 255]);
    // r = 1/16: floor(200 · (15/16)²) = floor(175.78).
    assert_eq!(at(17, 16)[0], 175);
    assert!(
        t.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2])
    );
}

#[test]
fn corner_bones_pull_each_group_toward_the_centre() {
    let d = BONE_INSET - CARD_SIZE * CARD_INNER * 0.5;
    let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
    assert!((d - 0.005_36).abs() < 1e-6, "{d}");
    let half = FACE_HALF;
    assert!(close(bone_offset(Some(0), [0.0; 2], half), [d, -d]));
    assert!(close(bone_offset(Some(1), [0.0; 2], half), [-d, -d]));
    assert!(close(bone_offset(Some(2), [0.0; 2], half), [d, d]));
    assert!(close(bone_offset(Some(3), [0.0; 2], half), [-d, d]));
    // No groups: by the position's sign; an axis point stays on it.
    assert!(close(bone_offset(None, [-0.19, 0.19], half), [d, -d]));
    assert!(close(bone_offset(None, [0.0, -0.19], half), [0.0, d]));
    // The drawn outline is the geoset's less the offset.
    let mesh = CardFrameMesh::from_parts(
        vec![
            [-0.195, 0.195, 0.0, 0.0, -1.0, 0.0],
            [0.195, 0.195, 0.0, 0.0, -1.0, 0.0],
            [0.195, -0.195, 0.0, 0.0, -1.0, 0.0],
        ],
        vec![0, 2, 1],
    )
    .unwrap()
    .with_groups(vec![0, 1, 3])
    .unwrap();
    let pose = CardPose::new([0.0; 3], [1.0, 0.0, 0.0], 1.0, 1.0);
    let camera = ring_camera([BAND.w, BAND.h]);
    let place = CardPlace {
        index: 0,
        t: 0.5,
        rect: BAND,
        face: BAND,
        depth: 1.0,
        selected: false,
        pose,
    };
    let s = scale();
    let g = frame_geometry(&mesh, &place, BAND, &camera, &s);
    let at = |x: f32, y: f32| {
        let p = project_point(BAND, &camera, pose.apply([x, y, 0.0], true));
        s.to_device(Rect::new(p[0], p[1], 0.0, 0.0))
    };
    let e = 0.195 - d;
    for (k, [x, y]) in [[-e, e], [e, e], [e, -e]].into_iter().enumerate() {
        let want = at(x, y);
        let got = g.device[k];
        assert!(
            (got.x - want.x).abs() < 1e-3 && (got.y - want.y).abs() < 1e-3,
            "{k}"
        );
    }
    // The group decides, not the position: all in group 1 move by (−d, −d).
    let one = CardFrameMesh::from_parts(mesh.vertices().to_vec(), mesh.indices().to_vec())
        .unwrap()
        .with_groups(vec![1, 1, 1])
        .unwrap();
    let got = frame_geometry(&one, &place, BAND, &camera, &s).device[0];
    let want = at(-0.195 - d, 0.195 - d);
    assert!((got.x - want.x).abs() < 1e-3 && (got.y - want.y).abs() < 1e-3);
    // Light and specular take the stored normal as it is.
    assert_eq!(
        frame_normal(&[0.0, 0.0, 0.0, 0.0, 0.6, -0.8]),
        [0.0, 0.6, -0.8]
    );
}

/// A card at the ring's centre, flipped `flip` of the way up.
fn centre_place(flip: f32) -> CardPlace {
    CardPlace {
        index: 0,
        t: 0.5,
        rect: BAND,
        face: BAND,
        depth: 1.0,
        selected: false,
        pose: CardPose::new([0.0; 3], [1.0, 0.0, 0.0], 1.0, flip),
    }
}

#[test]
fn no_triangle_is_culled_and_the_far_one_paints_first() {
    let s = scale();
    let camera = ring_camera([BAND.w, BAND.h]);
    let v = |x: f32, y: f32, z: f32| [x, y, z, 0.0, -1.0, 0.0];
    // One triangle wound both ways: cull NONE draws both.
    let both = CardFrameMesh::from_parts(
        vec![v(-0.1, 0.1, 0.0), v(0.1, 0.1, 0.0), v(0.0, -0.1, 0.0)],
        vec![0, 2, 1, 0, 1, 2],
    )
    .unwrap();
    for flip in [1.0, 0.5] {
        let g = frame_geometry(&both, &centre_place(flip), BAND, &camera, &s);
        assert_eq!(g.parts.iter().map(Vec::len).sum::<usize>(), 6, "{flip}");
    }
    // Half flipped, the top leans toward the eye: a top triangle at card
    // z 0 is nearer than a bottom one at z −0.004, though its card depth
    // is further back. The eye distance decides: the bottom one first.
    let tilt = CardFrameMesh::from_parts(
        vec![
            v(-0.1, 0.15, 0.0),
            v(0.1, 0.15, 0.0),
            v(0.0, 0.1, 0.0),
            v(-0.1, -0.15, -0.004),
            v(0.1, -0.15, -0.004),
            v(0.0, -0.1, -0.004),
        ],
        vec![0, 1, 2, 3, 4, 5],
    )
    .unwrap();
    let g = frame_geometry(&tilt, &centre_place(0.5), BAND, &camera, &s);
    assert_eq!(g.parts[0], vec![3, 4, 5, 0, 1, 2]);
}

#[test]
fn the_specular_coordinate_is_the_reflected_eye_vector_sphere_mapped() {
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
    // Facing the eye, on its axis: R points back at the eye, the peak.
    assert!(near(
        specular_uv([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        [0.5, 0.5]
    ));
    // A normal tilted up reflects the eye ray up: v below the centre
    // (the transform's −0.5 on v); tilted right: u past it.
    let up = specular_uv([0.0; 3], [0.0, 0.6, -0.8]);
    assert!(up[1] < 0.5 && (up[0] - 0.5).abs() < 1e-5, "{up:?}");
    let right = specular_uv([0.0; 3], [0.6, 0.0, -0.8]);
    assert!(right[0] > 0.5, "{right:?}");
    // R = 2(N·E)N − E with E = (0, 0, −1): (2·0.8·0.6, …) → u = 0.5 + 0.48.
    assert!((right[0] - 0.98).abs() < 1e-5, "{right:?}");
    // Edge-on (N ⊥ E): R = −E = (0, 0, 1). Only R's xy reach the
    // texture, so this too samples the centre.
    let side = specular_uv([0.0; 3], [1.0, 0.0, 0.0]);
    assert!(near(side, [0.5, 0.5]), "{side:?}");
}

#[test]
fn the_frame_adds_its_specular_layer_after_each_lit_part() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    let r = ring(2);
    let draw = |res: &mut Resources| {
        let mut out = DrawList::new(s.to_device(BAND));
        r.draw(&view, &mut out, res);
        out.into_draws()
    };
    let draws = draw(&mut res);
    let white = res.white().texture_id();
    let spec: Vec<_> = draws
        .iter()
        .filter(|d| d.blend == Blend::Add && d.mesh.texture_id != white)
        .collect();
    assert!(!spec.is_empty());
    let tex = spec[0].mesh.texture_id;
    assert!(spec.iter().all(|d| d.mesh.texture_id == tex));
    // Each follows a lit frame part with the same triangles.
    for (k, d) in draws.iter().enumerate() {
        if d.blend == Blend::Add && d.mesh.texture_id == tex {
            let lit = &draws[k - 1];
            assert_eq!(lit.blend, Blend::Opaque);
            assert_eq!(lit.mesh.indices, d.mesh.indices);
            assert!(
                d.mesh
                    .vertices
                    .iter()
                    .all(|v| (0.0..=1.0).contains(&v.uv.x))
            );
        }
    }
    // Registered once, not per card or per draw.
    assert_eq!(
        draw(&mut res)
            .iter()
            .filter(|d| d.mesh.texture_id == tex)
            .count(),
        spec.len()
    );
    // No cards: nothing registered.
    let empty = CardRing::new(roster(0), None);
    let mut res2 = Resources::synthetic(heights());
    let mut out = DrawList::new(s.to_device(BAND));
    empty.draw(&view, &mut out, &mut res2);
    assert!(empty.sel.specular.borrow().is_none());
}

#[test]
fn set_order_places_by_position_and_speaks_roster_indices() {
    let mut r = ring(3);
    r.set_order(vec![2, 0, 1]);
    r.finish_intro();
    assert_eq!(r.order(), &[2, 0, 1]);
    assert_eq!(r.selected(), Some(0), "the selection is kept");
    let t = |r: &CardRing, i: usize| r.places(BAND).iter().find(|p| p.index == i).unwrap().t;
    assert!(
        t(&r, 2) < t(&r, 0) && t(&r, 0) < t(&r, 1),
        "left to right: 2, 0, 1"
    );
    // Keys walk the display order, wrapping; events carry roster indices.
    assert_eq!(r.step(1), Some(1));
    assert_eq!(r.step(1), Some(2));
    assert_eq!(r.step(-1), Some(1));
    assert_eq!(
        r.take_events(),
        [
            RingEvent::Selected(1),
            RingEvent::Selected(2),
            RingEvent::Selected(1)
        ]
    );
    // Not a permutation: the roster order.
    for bad in [vec![0, 0, 1], vec![0, 1], vec![0, 1, 3]] {
        r.set_order(bad);
        assert_eq!(r.order(), &[0, 1, 2]);
    }
    r.set_order(vec![1, 2, 0]);
    r.set_roster(roster(4));
    assert_eq!(r.order(), &[0, 1, 2, 3], "a new roster resets the order");
}

#[test]
fn set_order_keeps_the_view_glides_the_selection_in_and_flips_in_by_position() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(12);
    r.select(0, false);
    let before = r.view_pos();
    r.set_order((0..12).rev().collect());
    // The rebuild keeps the view; only the target moves.
    assert_eq!(r.view_pos(), before);
    // Every card flips in again, the leftmost place first.
    for _ in 0..3 {
        r.advance(&view, 0.01);
    }
    assert!(r.sel.anims[11].flipping, "roster 11 is at place 0");
    assert!(!r.sel.anims[0].flipping, "roster 0 is at place 11");
    settle(&mut r, &view);
    let sel = r.places(BAND).into_iter().find(|p| p.selected).unwrap();
    assert_eq!(sel.index, 0);
    assert!(
        (KEEP_IN[0]..=KEEP_IN[1]).contains(&sel.t),
        "roster 0 is now last, and in view: {}",
        sel.t
    );
}

#[test]
fn the_first_build_glides_the_selection_to_the_second_slot() {
    // 14 cards, card 0 selected, view 0.
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = CardRing::new(roster(14), Some(0));
    assert_eq!(r.view_pos(), 0.0, "the view starts at 0 and glides");
    assert!((r.sel.target - 4.0 / 7.0).abs() < 1e-5, "{}", r.sel.target);
    // The view springs from the first prepare (only the intro clock
    // waits for the third).
    r.advance(&view, 0.1);
    assert!(r.view_pos() > 0.0 && r.view_pos() < 4.0 / 7.0);
    settle(&mut r, &view);
    let t0 = r.places(BAND).iter().find(|p| p.index == 0).unwrap().t;
    assert!((t0 - 1.0 / 7.0).abs() < 1e-4, "{t0}");
    // finish_intro settles the glide for a still.
    let mut still = CardRing::new(roster(14), Some(0));
    still.finish_intro();
    assert!((still.view_pos() - 4.0 / 7.0).abs() < 1e-5);
}

#[test]
fn a_click_scrolls_like_a_key() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(14);
    // Half a slot back: card 6 sits at t = 0.929, beyond 0.9, on screen.
    let v = 3.5 / 7.0;
    (r.sel.view, r.sel.target) = ([v, 0.0], v);
    // The rightmost drawn card sits beyond 0.9.
    let edge = r
        .places(BAND)
        .into_iter()
        .filter(|p| p.t > KEEP_IN[1])
        .max_by(|a, b| a.rect.w.total_cmp(&b.rect.w))
        .unwrap();
    let (vx, target) = (r.view_pos(), r.sel.target);
    let c = [
        edge.rect.x + edge.rect.w / 2.0,
        edge.rect.y + edge.rect.h / 2.0,
    ];
    let local = [c[0] - BAND.x, c[1] - BAND.y];
    assert!(r.event(&view, FrameEvent::Press(local)).is_some());
    assert_eq!(r.selected(), Some(edge.index));
    assert_eq!(r.view_pos(), vx, "the press glides, it does not jump");
    assert!(
        r.sel.target != target,
        "a mouse press scrolls (Select(i, 0))"
    );
    r.event(&view, FrameEvent::Release { inside: true });
    // The same card selected by key scrolls, from the same view.
    (r.sel.view, r.sel.target) = ([v, 0.0], v);
    r.select(edge.index.saturating_sub(1), false);
    let before = r.sel.target;
    r.step(1);
    assert_eq!(r.selected(), Some(edge.index));
    assert!(r.sel.target != before, "a key scrolls");
}

/// The ring's queued sounds, as file ids.
fn drain(r: &mut CardRing) -> Vec<u32> {
    let mut out = Vec::new();
    r.take_sounds(&mut out);
    out.into_iter().map(|s| s.file_id).collect()
}

#[test]
fn a_player_select_sounds_and_the_parents_select_does_not() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut r = ring(8);
    settle(&mut r, &view);
    assert!(drain(&mut r).is_empty(), "settled, nothing changed");
    r.select(3, false);
    assert!(drain(&mut r).is_empty(), "0x5d: silent");
    r.key(&view, key(UiKey::Right));
    assert_eq!(drain(&mut r), vec![SOUND_SELECT]);
    assert!(drain(&mut r).is_empty(), "drained once");
    // A press plays Select even on the selected card; a miss is silent.
    let four = r.places(BAND).into_iter().find(|p| p.index == 4).unwrap();
    let at = [
        centre_x(four.face) - BAND.x,
        four.face.y + four.face.h / 2.0 - BAND.y,
    ];
    r.event(&view, FrameEvent::Press(at));
    r.event(&view, FrameEvent::Release { inside: true });
    r.event(&view, FrameEvent::Press(at));
    assert_eq!(drain(&mut r), vec![SOUND_SELECT, SOUND_SELECT]);
    r.event(&view, FrameEvent::Press([1.0, 1.0]));
    assert_eq!(drain(&mut r), []);
    // The lit flags follow at the next prepare: 3 off, 4 on.
    r.advance(&view, 1.0 / 60.0);
    assert_eq!(drain(&mut r), vec![SOUND_HOVER, SOUND_HOVER]);
}

#[test]
fn the_intro_sounds_once_per_card_as_each_starts() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let count = |v: &[u32], id: u32| v.iter().filter(|&&x| x == id).count();
    let mut r = CardRing::new(roster(5), Some(0));
    r.advance(&view, 0.1);
    r.advance(&view, 0.1);
    assert!(drain(&mut r).is_empty(), "stages 0 and 1: no card starts");
    r.advance(&view, 0.1);
    assert_eq!(drain(&mut r), vec![SOUND_INTRO], "card 0 at once");
    let mut rest = Vec::new();
    for _ in 0..60 {
        r.advance(&view, 0.1);
        rest.extend(drain(&mut r));
    }
    assert_eq!(count(&rest, SOUND_INTRO), 4, "one each for cards 1..=4");
    // Re-added cards flip again, together (the clock keeps running).
    r.set_roster(roster(3));
    r.advance(&view, 0.1);
    let again = drain(&mut r);
    assert_eq!(count(&again, SOUND_INTRO), 3);
    assert_eq!(count(&again, SOUND_HOVER), 1, "the selection lights again");
    // finish_intro: upright and silent.
    let mut still = CardRing::new(roster(5), Some(0));
    still.finish_intro();
    settle(&mut still, &view);
    assert_eq!(drain(&mut still), []);
}

#[test]
fn a_hover_change_sounds_except_in_the_first_prepare() {
    let s = scale();
    let mut view = FrameView::new(FrameId(1), BAND, &s);
    // The first prepare lights the selection silently; the second
    // changes nothing.
    let mut fresh = CardRing::new(roster(8), Some(0));
    fresh.advance(&view, 1.0 / 60.0);
    assert!(fresh.sel.anims[0].lit);
    fresh.advance(&view, 1.0 / 60.0);
    assert_eq!(drain(&mut fresh), []);
    let mut r = ring(8);
    settle(&mut r, &view);
    drain(&mut r);
    let face = |r: &CardRing, i: usize| {
        let p = r.places(BAND).into_iter().find(|p| p.index == i).unwrap();
        Some([centre_x(p.face), p.face.y + p.face.h / 2.0])
    };
    view.pointer = face(&r, 2);
    r.advance(&view, 1.0 / 60.0);
    assert_eq!(drain(&mut r), vec![SOUND_HOVER], "2 lit");
    r.advance(&view, 1.0 / 60.0);
    assert!(drain(&mut r).is_empty(), "no change");
    // Onto the selected card: 2 goes out, 0 was lit already.
    view.pointer = face(&r, 0);
    r.advance(&view, 1.0 / 60.0);
    assert_eq!(drain(&mut r), vec![SOUND_HOVER]);
    view.pointer = None;
    r.advance(&view, 1.0 / 60.0);
    assert!(drain(&mut r).is_empty(), "the selection stays lit");
}

#[test]
fn in_a_tree_the_cards_are_up_within_a_second_and_the_sounds_reach_the_frame() {
    let s = scale();
    let mut tree = Tree::new(s);
    let root = tree.root();
    let ring = CardRing::new(roster(8), Some(0));
    let id = tree.add(root, FrameSpec::new(BAND, Box::new(ring)));
    // Never advanced (a shot without a tick): every card is flat.
    let flat = tree.control_mut::<CardRing>(id).unwrap().places(BAND);
    assert!(!flat.is_empty() && flat.iter().all(|p| p.rect.h == 0.0));
    let mut res = Resources::synthetic(heights());
    let mut sounds = Vec::new();
    for _ in 0..60 {
        let _ = tree.advance(1.0 / 60.0);
        sounds.extend(tree.frame(&mut res).sounds);
    }
    let r = tree.control_mut::<CardRing>(id).unwrap();
    for (i, a) in r.sel.anims.iter().enumerate() {
        let tilt = (a.flip[0].clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin();
        assert!(tilt > 0.99, "card {i} at {tilt} after 1 s");
    }
    let intro = sounds.iter().filter(|x| x.file_id == SOUND_INTRO).count();
    // One per card, drawn or not (the flip loop runs over every card).
    assert_eq!(intro, 8, "{sounds:?}");
    assert!(!sounds.iter().any(|x| x.file_id != SOUND_INTRO));
}

/// The window's frame sequence (`eden-cli` pregame): the first tick carries 0 s, the second the
/// first present's stall (1.9 s, ticked as `MAX_TICK`), then ~60 Hz. The view springs from the
/// first prepare, so the stall moves it; the flip-in waits for the third prepare's intro clock.
#[test]
fn in_a_tree_the_view_springs_in_the_load_stall_and_the_flip_in_waits() {
    let s = scale();
    let mut tree = Tree::new(s);
    let root = tree.root();
    let id = tree.add(
        root,
        FrameSpec::new(BAND, Box::new(CardRing::new(roster(14), Some(0)))),
    );
    let goal = 4.0 / 7.0;
    let state = |tree: &mut Tree| {
        let r = tree.control_mut::<CardRing>(id).unwrap();
        let up = r.sel.anims.iter().filter(|a| a.flip[0] > 0.5).count();
        (
            r.view_pos() / goal,
            r.sel.anims.iter().any(|a| a.flipping),
            up,
        )
    };
    let _ = tree.advance(0.0);
    let _ = tree.advance(2.0);
    let (v, flipping, up) = state(&mut tree);
    assert!(v > 0.0 && v < 1.0, "the stall moves the view: {v}");
    assert_eq!((flipping, up), (false, 0), "the intro clock waits");
    let _ = tree.advance(1.0 / 60.0);
    assert!(state(&mut tree).1, "the third prepare starts the flip-in");
    for _ in 2..=90 {
        let _ = tree.advance(1.0 / 60.0);
    }
    let (v, _, up) = state(&mut tree);
    assert_eq!(up, 14, "every card up by 1.5 s");
    assert!(v > 0.95 && v <= 1.0, "the glide done: {v}");
}

#[test]
fn in_a_tree_press_selects_drag_does_not_and_double_click_activates() {
    let s = scale();
    let mut tree = Tree::new(s);
    let root = tree.root();
    let id = tree.add(root, FrameSpec::new(BAND, Box::new(ring(8))));
    let places = tree.control_mut::<CardRing>(id).unwrap().places(BAND);
    let centre = |i: usize| {
        let p = places.iter().find(|p| p.index == i).unwrap();
        let d = s.to_device(Rect::new(
            centre_x(p.face),
            p.face.y + p.face.h / 2.0,
            0.0,
            0.0,
        ));
        [d.x, d.y]
    };
    let (c3, c4) = (centre(3), centre(4));
    let c5 = centre(5);
    let btn = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    let n = tree.input(btn(c3, true));
    assert_eq!(n, vec![Notify::Selected { id, index: 3 }]);
    assert_eq!(tree.key_focus(), Some(id));
    // Drag onto card 4 while held: nothing (the gamepad cursor's rule).
    let n = tree.input(GameInput::PointerMoved(c4));
    assert!(!n.contains(&Notify::Selected { id, index: 4 }), "{n:?}");
    tree.input(btn(c4, false));
    // Two presses at one place: the second is a double click.
    tree.input(GameInput::PointerMoved(c5));
    let mut n = tree.input(btn(c5, true));
    n.extend(tree.input(btn(c5, false)));
    n.extend(tree.input(btn(c5, true)));
    n.extend(tree.input(btn(c5, false)));
    assert!(n.contains(&Notify::Activated(id)), "{n:?}");
    let ring = tree.control_mut::<CardRing>(id).unwrap();
    assert_eq!(ring.take_events().last(), Some(&RingEvent::Activated(5)));
    // Keys through the focus.
    assert!(tree.key(key(UiKey::Right)).consumed);
    assert_eq!(
        tree.control_mut::<CardRing>(id).unwrap().selected(),
        Some(6)
    );
}
/// The player's select of an empty slot sounds and grows the card, but it comes back through the
/// parent: no selection, so no gold band and no scroll.
#[test]
fn selecting_an_empty_slot_grows_it_with_no_band_and_no_scroll() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    // 14 characters in 16 slots; card 12 shown at 0.714, 13 at 0.857,
    // 14 at 1.0 (beyond 0.9: a character there would scroll).
    let mut r = CardRing::new(roster(14), None);
    r.set_capacity(16);
    r.finish_intro();
    r.select(12, false);
    assert_eq!(r.step(1), Some(13));
    drain(&mut r);
    let target = r.sel.target;
    assert_eq!(r.step(1), Some(14));
    assert_eq!(drain(&mut r), vec![SOUND_SELECT], "the normal select sound");
    assert_eq!(r.take_events().last(), Some(&RingEvent::Selected(14)));
    assert_eq!((r.selected(), r.grown()), (None, Some(14)));
    assert_eq!(r.sel.target, target, "no scroll");
    // The control: sixteen characters, the same key scrolls.
    let mut full = CardRing::new(roster(16), None);
    full.finish_intro();
    full.select(12, false);
    full.step(1);
    let before = full.sel.target;
    assert_eq!(full.step(1), Some(14));
    assert_ne!(full.sel.target, before, "a character there scrolls");
    // A press on a drawn empty card: notified as any card, grows to
    // 1.2, no band.
    let lim = view_limit(16, VISIBLE_CARDS).unwrap();
    (r.sel.view, r.sel.target) = ([-lim, 0.0], -lim);
    let p = r.places(BAND).into_iter().find(|p| p.index == 15).unwrap();
    let at = [
        centre_x(p.face) - BAND.x,
        p.face.y + p.face.h / 2.0 - BAND.y,
    ];
    let n = r.event(&view, FrameEvent::Press(at));
    r.event(&view, FrameEvent::Release { inside: true });
    assert_eq!(
        n,
        Some(Notify::Selected {
            id: view.id,
            index: 15
        })
    );
    assert_eq!((r.selected(), r.grown()), (None, Some(15)));
    settle(&mut r, &view);
    assert!((r.sel.anims[15].scale[0] - SCALE_SELECTED).abs() < 1e-3);
    assert!(
        (r.sel.anims[14].scale[0] - 1.0).abs() < 1e-3,
        "flag 8 moved"
    );
    assert!(r.places(BAND).iter().all(|p| !p.selected));
    let mut res = Resources::synthetic(heights());
    res.insert_image(UiImage {
        file_id: ART_SELECTION,
        width: 2,
        height: 2,
        rgba: Arc::from(vec![255_u8; 16]),
    });
    let gold = res.image(ART_SELECTION).unwrap().0.texture_id();
    let bands = |r: &CardRing, res: &mut Resources| {
        let mut out = DrawList::new(s.to_device(BAND));
        r.draw(&view, &mut out, res);
        let (draws, _, _) = out.into_parts();
        draws.iter().filter(|d| d.mesh.texture_id == gold).count()
    };
    assert_eq!(bands(&r, &mut res), 0, "no gold band");
    // The parent's select of an empty slot clears the selection too.
    r.select(13, false);
    assert_eq!(bands(&r, &mut res), 1, "a character has its band");
    r.select(14, false);
    assert_eq!(r.selected(), None);
    assert_eq!(r.grown(), Some(15), "0x5d never moves flag 8");
}

#[test]
fn empty_slots_are_cards_with_the_silhouette_and_no_render() {
    // 14 characters in 16 slots.
    let mut r = CardRing::new(roster(14), None);
    r.set_capacity(16);
    assert_eq!(r.card_count(), 16);
    assert!(!r.is_empty_slot(13) && r.is_empty_slot(14) && r.is_empty_slot(15));
    assert!(!r.is_empty_slot(16), "past the cards");
    // n counts every card: card 0 selected scrolls to 5/7 (lim 0.7857).
    r.select(0, true);
    assert!((r.sel.target - 5.0 / 7.0).abs() < 1e-5, "{}", r.sel.target);
    // Keys walk into the empties and wrap.
    r.select(13, false);
    assert_eq!(r.step(1), Some(14));
    // An empty select leaves no selection: next restarts at the first card, previous at the last
    // (an arrow key with no selection).
    assert_eq!(r.selected(), None);
    assert_eq!(r.step(1), Some(0));
    assert_eq!(r.step(-1), Some(15));
    assert_eq!(r.step(-1), Some(15), "previous from none: the last again");
    // A permutation covers the empties too: under None one can sit
    // between characters.
    let mut order: Vec<usize> = (0..16).collect();
    order.swap(1, 14);
    r.set_order(order.clone());
    assert_eq!(r.order(), order.as_slice());
    // Fewer slots than characters: no empties; a new roster keeps the capacity.
    r.set_capacity(3);
    assert_eq!(r.card_count(), 14);
    r.set_capacity(16);
    r.set_roster(roster(15));
    assert_eq!(r.card_count(), 16);
    assert!(r.is_empty_slot(15) && !r.is_empty_slot(14));
    // Faces live: empties take no render target and draw the silhouette.
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let mut res = Resources::synthetic(heights());
    res.insert_image(UiImage {
        file_id: ART_PLACEHOLDER,
        width: 2,
        height: 2,
        rgba: Arc::from(vec![128_u8; 16]),
    });
    let silhouette = res.image(ART_PLACEHOLDER).unwrap().0.texture_id();
    let mut few = CardRing::new(roster(2), Some(0));
    few.set_capacity(6);
    few.finish_intro();
    few.set_faces_live(true);
    let mut out = DrawList::new(s.to_device(BAND));
    few.draw(&view, &mut out, &mut res);
    let (draws, _, scenes) = out.into_parts();
    assert_eq!(scenes.len(), 2, "one target per character, none per empty");
    let faces = draws
        .iter()
        .filter(|d| d.mesh.texture_id == silhouette)
        .count();
    assert_eq!(faces, 4, "the four empty cards show the silhouette");
}

/// While the faces load the cards stay edge-on, for a second at most, then
/// flip in from the first; a card order arriving meanwhile moves the cards
/// without starting them over. Fails when `on_advance` ignores the hold (up
/// while held) or `reorder` acts as `set_order` (flat again).
#[test]
fn a_held_intro_waits_for_the_faces_and_a_new_order_keeps_it_going() {
    let s = scale();
    let view = FrameView::new(FrameId(1), BAND, &s);
    let up = |r: &CardRing| r.sel.anims.iter().filter(|a| a.flip[0] > 0.0).count();
    let mut r = CardRing::new(roster(5), Some(0));
    r.hold_intro(true);
    for _ in 0..8 {
        r.advance(&view, 0.1);
    }
    assert_eq!(up(&r), 0, "held");
    r.hold_intro(false);
    for _ in 0..5 {
        r.advance(&view, 0.1);
    }
    let shown = up(&r);
    assert!(shown > 0);
    let first = r.sel.anims[0].flip;
    r.reorder(vec![4, 3, 2, 1, 0]);
    assert_eq!(r.order(), &[4, 3, 2, 1, 0]);
    assert_eq!((up(&r), r.sel.anims[0].flip), (shown, first));

    let mut never = CardRing::new(roster(5), Some(0));
    never.hold_intro(true);
    for _ in 0..20 {
        never.advance(&view, 0.1);
    }
    assert!(up(&never) > 0, "a second at most");
}
