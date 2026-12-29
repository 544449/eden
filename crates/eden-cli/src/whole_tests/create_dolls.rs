use crate::ui_pregame::backdrop::{CreateLook, backdrop_loader, create_slot_card};
use std::collections::VecDeque;
use std::path::PathBuf;

use crate::create_dolls::*;
use crate::ui_viewport_scene::CARD_POINT;
use eden_client::ui_creation::AppearanceProperty;
use eden_render::UiTextureId;
use eden_ui::game::GameSceneTexture;
use eden_ui::game::TextureRef;
use eden_ui::game::screens::char_create::context::PreviewLook;
use eden_ui::game::screens::char_create::create_scene;
use eden_ui::game::screens::char_create::{CreateDoll, DollKind};
use eden_ui::game::viewport::CARD_TEXELS;

/// A doll of `appearance` (chapter 1, the first starter dye).
fn doll(appearance: u32, kind: DollKind) -> CreateDoll {
    CreateDoll {
        look: PreviewLook {
            appearance,
            chapter: 1,
            dye: eden_client::ui_creation::STARTER_DYES[0],
        },
        kind,
        worn: None,
    }
}

fn face(appearance: u32) -> DollKey {
    key(&doll(appearance, DollKind::Face(AppearanceProperty::Face)))
}

fn job(appearance: u32, urgent: bool) -> Job {
    Job {
        key: face(appearance),
        card: create_slot_card(CreateLook {
            appearance,
            chapter: 1,
            dye: eden_client::ui_creation::STARTER_DYES[0],
        }),
        urgent,
    }
}

/// What is on show is built before what is fetched ahead, each in the order
/// asked.
#[test]
fn the_shown_dolls_go_ahead_of_the_prefetched() {
    let mut queue = VecDeque::new();
    for (look, urgent) in [(1, false), (2, true), (3, false), (4, true)] {
        push(&mut queue, job(look, urgent));
    }
    let order: Vec<u32> = queue.iter().map(|j| j.key.0).collect();
    assert_eq!(order, [2, 4, 1, 3]);
}

/// When the asks change, what still waited is asked for again if it is still
/// wanted; a doll in hand is not built a second time; the same asks change
/// nothing.
#[test]
fn a_change_in_what_is_asked_takes_back_what_waits() {
    let mut book = DollBook::<u32>::default();
    let (in_hand, waiting, new) = (face(1), face(2), face(3));
    assert!(book.publish(vec![(in_hand, true), (waiting, false)]));
    book.sent(in_hand);
    book.sent(waiting);
    assert!(!book.publish(vec![(in_hand, true), (waiting, false)]));
    assert!(!book.wants(waiting, None), "still queued");
    assert!(book.publish(vec![(new, true), (waiting, true), (in_hand, true)]));
    book.taken_back([waiting].into_iter());
    assert!(book.wants(waiting, Some(1)), "sent again, now on show");
    assert!(!book.wants(in_hand, Some(2)), "being built");
}

/// The build never reads a face's pick, so the same
/// look asked by two picks is one doll, built once.
#[test]
fn one_look_is_one_face_whichever_pick_asks() {
    let hair = doll(7, DollKind::Face(AppearanceProperty::HairStyle));
    let face = doll(7, DollKind::Face(AppearanceProperty::Face));
    assert_eq!(key(&hair), key(&face));
    let mut book = DollBook::<u32>::default();
    book.sent(key(&hair));
    assert!(!book.wants(key(&face), None));
    let sex = doll(7, DollKind::SexCard(0));
    assert_ne!(key(&sex), key(&face), "a Sex card is another build");
}

/// The caveat: one finished target shows in one scene, so a second
/// scene wanting the same look gets its own build; a prefetch of a look
/// on show is not built again.
#[test]
fn two_scenes_showing_one_look_each_get_their_own_doll() {
    let k = face(7);
    let mut book = DollBook::<u32>::default();
    book.shown.insert(
        0,
        Shown {
            key: k,
            texture: UiTextureId(1),
            finished: true,
        },
    );
    assert!(!book.wants(k, Some(0)), "scene 0 has it");
    assert!(book.wants(k, Some(1)), "scene 1 needs its own");
    assert!(!book.wants(k, None), "a prefetch is not rebuilt");
}

/// A still runs another round while a scene sharing a look still shows its
/// stand-in: `all_finished` is false until every scene has its finished doll.
///
/// Fails when a stand-in counts as finished.
#[test]
fn a_stand_in_scene_is_not_finished() {
    let k = face(7);
    let mut book = DollBook::<u32>::default();
    for (i, finished) in [(0, true), (1, false)] {
        book.shown.insert(
            i,
            Shown {
                key: k,
                texture: UiTextureId(1),
                finished,
            },
        );
    }
    assert!(book.all_finished([0].into_iter()));
    assert!(!book.all_finished([0, 1].into_iter()));
    assert!(!book.all_finished([2].into_iter()), "a scene not shown");
}

/// A wait that times out gives up on the dolls it waited for
/// only; the prefetch behind them stays queued. Only a worker that is
/// gone fails everything.
#[test]
fn a_wait_timeout_fails_only_the_waited_for_dolls() {
    let (shown, prefetch) = (face(1), face(2));
    let mut book = DollBook::<u32>::default();
    book.sent(shown);
    book.sent(prefetch);
    assert_eq!(book.silent(false, &[shown]), 1);
    assert!(book.failed.contains(&shown));
    assert!(!book.failed.contains(&prefetch));
    assert!(book.queued.contains(&prefetch));
    assert_eq!(book.silent(true, &[]), 1);
    assert!(book.failed.contains(&prefetch));
    assert!(book.queued.is_empty());
}

/// Leaving creation forgets every doll, shown, kept, queued or
/// failed, and re-entering asks for each again.
#[test]
fn leaving_forgets_everything_and_reentering_asks_again() {
    let (kept, shown, queued, failed) = (face(1), face(2), face(3), face(4));
    let mut book = DollBook::<u32>::default();
    assert!(book.publish(vec![(shown, true), (kept, false)]));
    book.keep(kept, 10);
    book.shown.insert(
        3,
        Shown {
            key: shown,
            texture: UiTextureId(1),
            finished: true,
        },
    );
    book.sent(queued);
    book.finished(failed, None);
    assert_eq!(book.leave(), [3]);
    for k in [kept, shown, queued, failed] {
        assert!(book.wants(k, Some(0)), "{k:?}");
    }
    assert!(book.order.is_empty() && book.asked.is_empty());
}

/// The instrument counts the image each finished doll holds. Two scenes
/// showing one look hold two images (one doll per scene); a stand-in holds
/// no doll.
#[test]
fn the_dolls_hold_one_image_each() {
    assert_eq!(
        u64::try_from(RGBA8_BYTES).ok(),
        Some(eden_render::offscreen::OFFSCREEN_FORMAT.block_size()),
        "the target's texel size"
    );
    let (look, sex) = (face(7), key(&doll(7, DollKind::SexCard(1))));
    let mut book = DollBook::<u32>::default();
    let shown = |key, finished| Shown {
        key,
        texture: UiTextureId(1),
        finished,
    };
    book.shown.insert(0, shown(look, true));
    book.shown.insert(1, shown(look, true));
    book.shown.insert(2, shown(face(8), false));
    book.keep(sex, 0);
    assert_eq!(book.image_bytes_held(), 2 * 128 * 128 * 4 + 256 * 512 * 4);
}

/// Doll `i` is scene `i`'s; a look that did not resolve leaves
/// its scene without a doll, and the next scene keeps its own.
#[test]
fn doll_i_is_look_i_and_a_failed_look_leaves_a_hole() {
    let requests: Vec<GameSceneTexture> = (0..3)
        .map(|i| GameSceneTexture {
            id: create_scene(i).expect("a scene"),
            tex: TextureRef(u64::try_from(i).expect("small")),
            size: CARD_TEXELS,
        })
        .collect();
    let pick = DollKind::Face(AppearanceProperty::HairStyle);
    let dolls = [Some(doll(10, pick)), None, Some(doll(12, pick))];
    let got: Vec<(usize, u32)> = wanted(&requests, &dolls)
        .into_iter()
        .map(|(i, _, d)| (i, d.look.appearance))
        .collect();
    assert_eq!(got, [(0, 10), (2, 12)]);
}

#[test]
fn the_sex_card_frustum_is_one_by_two_and_looks_level_at_the_point() {
    let half_y = (sex_fov_y() * 0.5).tan();
    assert!((half_y - 2.0 * SEX_HALF_FOV_X.tan()).abs() < 1e-6);
    let p_z = -55.0;
    let (pose, _) = sex_card_camera(Some([0.0, 0.0, p_z]));
    assert!((pose.target[2] - (p_z + SEX_TARGET_DROP)).abs() < 1e-4);
    assert!((pose.eye[1] - SEX_EYE_OFFSET[1]).abs() < 1e-4);
    assert!((pose.eye[2] - (p_z + SEX_EYE_OFFSET[2])).abs() < 1e-4);
    let (none, _) = sex_card_camera(None);
    let [x, y, z] = none.target;
    assert!(
        x.abs() + y.abs() + (z - SEX_TARGET_DROP).abs() < 1e-6,
        "the origin"
    );
}

/// Says a retail test was skipped; a failure under `EDEN_REQUIRE_GAME_DAT=1`.
fn announce_skip(reason: &str) {
    assert!(
        std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
        "EDEN_REQUIRE_GAME_DAT=1 but {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}

/// The creation preview: every campaign's professions, both sexes, decode
/// wearing their starter clothing (more parts than the bare body), and each
/// skeleton carries both camera points: the Sex card's `0x8ebf` and the
/// card's `0x9a20` (printed: their heights in the figure).
#[test]
#[ignore = "requires Eden's container or EDEN_GAME_DAT"]
fn every_creation_look_decodes_clothed_with_the_card_points() {
    use eden_ui::game::screens::char_create::context::CreateContext;
    let game_dat = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from);
    let Some(loader) = backdrop_loader(None, game_dat.as_deref()) else {
        announce_skip("no container and no EDEN_GAME_DAT");
        return;
    };
    let bare = loader.character(None).map_or(0, |g| g.len());
    let mut ctx = CreateContext::new(1);
    for chapter in 1..=3 {
        ctx.set_chapter(chapter);
        let available: Vec<u8> = (1..=10)
            .filter(|&p| ctx.is_profession_available(p))
            .collect();
        for profession in available {
            ctx.set_profession(profession);
            for sex in 0..2 {
                ctx.set_sex(sex);
                let look = ctx.preview().expect("a look");
                let card = create_slot_card(CreateLook {
                    appearance: look.appearance,
                    chapter: look.chapter,
                    dye: look.dye,
                });
                assert_eq!(card.worn.len(), 4, "{chapter}/{profession}");
                let g = loader.character(Some(&card)).expect("decodes");
                let parts = g.len();
                assert!(
                    parts > bare,
                    "{chapter}/{profession}/{sex}: {parts} parts vs bare {bare}"
                );
                let (min, max) = g.union_bounds().expect("parts");
                let sex_p = g.action_point(SEX_POINT);
                let card_p = g.action_point(CARD_POINT);
                eprintln!(
                    "{chapter}/{profession}/{sex}: crown {:.1} feet {:.1} 0x8ebf {sex_p:?} 0x9a20 {card_p:?}",
                    min[2], max[2]
                );
                assert!(
                    sex_p.is_some() && card_p.is_some(),
                    "{chapter}/{profession}/{sex}"
                );
            }
        }
    }
}

/// A hair or skin colour pick changes the
/// composited atlases (the client's colour tables, read from the game executable).
#[test]
#[ignore = "requires EDEN_GAME_DAT with Gw.exe beside it"]
fn a_hair_or_skin_colour_pick_recolours_the_doll() {
    use eden_client::ui_creation::AppearanceProperty;
    use eden_ui::game::screens::char_create::context::CreateContext;
    let game_dat = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from);
    let Some(loader) = backdrop_loader(None, game_dat.as_deref()) else {
        announce_skip("no container and no EDEN_GAME_DAT");
        return;
    };
    let atlases = |ctx: &CreateContext| {
        let look = ctx.preview().expect("a look");
        let card = create_slot_card(CreateLook {
            appearance: look.appearance,
            chapter: look.chapter,
            dye: look.dye,
        });
        let g = loader.character(Some(&card)).expect("decodes");
        g.atlases()
            .iter()
            .map(|a| a.pixels().to_vec())
            .collect::<Vec<_>>()
    };
    let exe = game_dat.as_deref().map(|d| d.with_file_name("Gw.exe"));
    assert!(
        exe.is_some_and(|e| eden_client::geometry::load_body_colours(&e).is_some()),
        "the colour tables read"
    );
    let mut ctx = CreateContext::new(1);
    ctx.set_chapter(1);
    ctx.set_profession(1);
    ctx.set_sex(0);
    for property in [
        AppearanceProperty::HairColour,
        AppearanceProperty::SkinColour,
    ] {
        ctx.set_appearance_value(property, 0);
        let before = atlases(&ctx);
        assert!(ctx.set_appearance_value(property, 1), "{property:?}");
        assert_ne!(before, atlases(&ctx), "{property:?} recolours");
    }
}

/// Faces whose renderer was lost are built again on the next one, a device
/// of its own, and drawn there. Fails if the book still says "shown", or the
/// worker still builds on the lost device.
#[test]
fn a_new_renderer_gets_the_faces_again() {
    use eden_render::ui::{UiBlend, UiSegment};
    use eden_render::{OffscreenUi, UiMesh, UiRect, UiVertex};
    const SIDE: u32 = 64;
    let device = || {
        crate::gpu_test::or_skip("the faces after a lost device", || {
            OffscreenUi::headless_with_viewports([SIDE; 2])
        })
    };
    let (Some(mut lost), Some(mut next)) = (device(), device()) else {
        return;
    };
    let scene = create_scene(0).expect("a scene");
    let texture = TextureRef(1 << 40);
    let asked = [GameSceneTexture {
        id: scene,
        size: CARD_TEXELS,
        tex: texture,
    }];
    let dolls = [Some(doll(0, DollKind::Face(AppearanceProperty::Face)))];
    let mut faces = CreateDolls::default();
    let sync = |faces: &mut CreateDolls, on: &mut OffscreenUi| {
        let viewports = on.viewports().expect("viewports");
        let card = &crate::ui_pregame::backdrop::create_doll_card;
        faces
            .sync(viewports, &asked, &dolls, &[], card, true)
            .expect("no GPU condition");
        assert!(faces.shows_finished(&[0]));
        viewports.target_texture(scene.0)
    };
    assert!(sync(&mut faces, &mut lost).is_some());
    drop(lost);
    faces.new_renderer();
    assert!(faces.holds_nothing());
    let shown = sync(&mut faces, &mut next).expect("shown again");
    let corner = |x: f32, y: f32| UiVertex {
        position: [x * 64.0, y * 64.0],
        tex_coord: [x, y],
        color: [255; 4],
    };
    let mesh = UiMesh {
        texture: shown,
        clip_rect: UiRect::covering([SIDE; 2]),
        vertices: &[
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ],
        indices: &[0, 1, 2, 2, 3, 0],
        blend: UiBlend::Opaque,
    };
    let pixels = next
        .render_segments([0.0, 0.0, 1.0, 1.0], &[], &[UiSegment::Meshes(&[mesh])])
        .expect("drawn on the new device");
    let (texels, _) = pixels.as_chunks::<4>();
    let inked = texels.iter().filter(|t| t[..3] != [0, 0, 0]).count();
    assert!(inked > 50, "the face: {inked} texels");
}
