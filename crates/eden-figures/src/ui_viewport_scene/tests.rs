use super::camera::EYE_DISTANCE;
use super::camera::EYE_HORIZONTAL_AT_0;
use super::camera::EYE_RISE_AT_0;
use super::camera::FILL_BGR;
use super::camera::FOV_AT_0;
use super::camera::KEY_BGR;
use super::camera::MIN_ZOOM_FOV;
use super::camera::bgr;
use super::camera::key_direction;
use super::card_art::CARD_FALLBACK_COLOUR;
use super::card_art::CardArt;
use super::card_art::card_background_files;
use super::card_art::card_outpost;
use super::cards::Held;
use super::cards::Step;
use super::cards::geometry_only;
use super::cards::plan;
use super::cards::to_front;
use super::doll::rescaled_frame;
use super::portrait::CAPE_PRESET;
use super::portrait::FIGURE_PRESET;
use super::portrait::HEAD_PRESET;
use super::portrait::head_camera;
use super::portrait::posed_head_camera;
use super::portrait::process_zoom;
use super::*;
use eden_client::CharacterCard;
use eden_client::CharacterName;
use eden_client::PregameLoader;
use eden_render::UiTextureId;
use eden_ui::game::GameSceneTexture;
use eden_ui::game::ViewportEvent;
use eden_ui::game::viewport::CARD_TEXELS;
use eden_ui::game::viewport::card_index;
use eden_ui::game::viewport::card_scene;
use egui::epaint::TextureId;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::PathBuf;

const BOUNDS: ([f32; 3], [f32; 3]) = ([-20.0, -10.0, -72.0], [20.0, 10.0, 0.0]);

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// **A light colour's third byte is red**: the doll's and the cards' key `86 a4
/// d1` is the warm `(209, 164, 134)`, the fill `ff cd 7d` the cool `(125, 205,
/// 255)`, the ambient `70 62 62` `(98, 98, 112)`; the cards take the character
/// zone's scales (0.347, 0.323), not the doll's. Fails on the bytes read as R,
/// G, B (a blue key, greyer cards), or the doll's lights on the cards.
#[test]
fn the_cards_and_the_doll_take_a_warm_key_and_a_cool_fill() {
    assert_eq!(bgr(KEY_BGR), [209.0 / 255.0, 164.0 / 255.0, 134.0 / 255.0]);
    assert_eq!(bgr(FILL_BGR), [125.0 / 255.0, 205.0 / 255.0, 1.0]);
    for (what, rig) in [("doll", DollCamera::default().rig()), ("card", card_rig())] {
        assert!(rig.key_colour[0] > rig.key_colour[2], "{what}: a warm key");
        assert!(
            rig.fill_colour[2] > rig.fill_colour[0],
            "{what}: a cool fill"
        );
        assert!(
            rig.ambient_colour[2] > rig.ambient_colour[0],
            "{what}: a cool ambient"
        );
    }
    let card = card_rig();
    let key = eden_render::light::KEY;
    assert!(
        (card.key_colour[0] - key.colour[0] * 0.347).abs() < 1e-3
            || (card.key_colour[0] - key.colour[0]).abs() < 1e-6,
        "the card key is the character zone's: {:?}",
        card.key_colour
    );
}

#[test]
fn drag_turns_and_zooms_and_the_wheel_zooms_clamped() {
    let mut cam = DollCamera::default();
    let yaw0 = cam.yaw;
    assert!(cam.apply(
        DOLL,
        ViewportEvent::Drag {
            id: DOLL,
            delta: [100.0, 50.0],
            buttons: eden_ui::game::DRAG_LEFT
        }
    ));
    assert!((cam.yaw - (yaw0 - 0.2)).abs() < 1e-6, "{}", cam.yaw);
    assert!((cam.zoom - 0.1).abs() < 1e-6);
    cam.apply(
        DOLL,
        ViewportEvent::Wheel {
            id: DOLL,
            delta: 1e4,
        },
    );
    assert_eq!(cam.zoom, 1.0, "clamped high");
    cam.apply(
        DOLL,
        ViewportEvent::Wheel {
            id: DOLL,
            delta: -1e4,
        },
    );
    assert_eq!(cam.zoom, 0.0, "clamped low");
    cam.apply(
        DOLL,
        ViewportEvent::Wheel {
            id: DOLL,
            delta: 1.0,
        },
    );
    assert!(
        (cam.zoom - 0.24).abs() < 1e-6,
        "one notch = 120 units × 0.002"
    );
    assert!(
        !cam.apply(
            DOLL,
            ViewportEvent::Wheel {
                id: ViewportId(9),
                delta: 5.0
            }
        ),
        "another viewport's input"
    );
}

#[test]
fn the_zoom_runs_from_110_away_to_the_head_narrower() {
    let cam = DollCamera::default();
    let (pose, fov) = cam.frame(BOUNDS);
    assert_eq!(fov, FOV_AT_0);
    assert_eq!(pose.target, [0.0, 0.0, -34.0], "34 above the feet, centred");
    assert!((dist(pose.eye, pose.target) - 110.0).abs() < 0.01);
    assert!(pose.eye[2] < pose.target[2], "above it (−Z up)");
    assert!(
        pose.eye[1] > 100.0,
        "on +Y at the default yaw: {:?}",
        pose.eye
    );

    // Zoomed in.
    let cam = DollCamera {
        zoom: 1.0,
        ..DollCamera::default()
    };
    let (pose, fov) = cam.frame(BOUNDS);
    assert_eq!(pose.target[2], -60.0, "the top sixth");
    assert!((MIN_ZOOM_FOV..FOV_AT_0).contains(&fov));
}

/// Zoom preset 3: a sphere frames its centre at its radius; without one (the
/// retail player skeleton) point `0x9a20` raised 0.1, fitted to 0.7 of its
/// drop to the cylinder's top, never under 10°; the eye at zoom
/// 0 (`110 · 0.99254614` out, 13.4 above).
#[test]
fn the_head_camera_follows_process_zoom_preset_3() {
    let yaw = std::f32::consts::FRAC_PI_2;
    let (pose, fov) = head_camera(Some(([1.0, 2.0, -70.0], 20.0)), None, None, yaw);
    assert_eq!(pose.target, [1.0, 2.0, -70.0]);
    assert!((fov - 2.0 * 20.0_f32.atan2(110.0)).abs() < 1e-6);
    // The retail pregame character's point and cylinder.
    let point = [0.0, 0.5, -68.524];
    let (pose, fov) = head_camera(None, Some(point), Some([14.4, 75.844, 0.0]), yaw);
    assert!(
        (pose.target[2] - (-68.624)).abs() < 1e-4,
        "{:?}",
        pose.target
    );
    assert_eq!(fov, MIN_ZOOM_FOV, "0.7 · 7.32 fits under 10°");
    let (_, wide) = head_camera(None, Some(point), Some([14.4, 120.0, 0.0]), yaw);
    assert!((wide - 2.0 * (51.476_f32 * 0.7).atan2(110.0)).abs() < 1e-4);
    assert!((pose.eye[1] - pose.target[1] - 110.0 * EYE_HORIZONTAL_AT_0).abs() < 1e-3);
    assert!((pose.eye[2] - pose.target[2] - EYE_RISE_AT_0).abs() < 1e-4);
    let (none, _) = head_camera(None, None, None, yaw);
    assert_eq!(none.target, [0.0, 0.0, -0.1], "no point: the zero coord");
}

/// A portrait that plays its idle frames the head point where the drawn
/// model has it, not where the rest pose had it: the retail player's point
/// stands 3.6 lower in the idle (`-65.53` against `-69.03`), and the rest
/// pose's target framed the head at the frame's bottom edge (the hero
/// panel). The cylinder's top follows the model's scale; with no posed
/// point the rest pose's camera is unchanged.
///
/// **Fails if** the posed point is ignored (target `-69.13`), the cylinder
/// is left unscaled at scale 1.6 (the fit stays at 10°), or the fallback
/// moves.
#[test]
fn the_idle_portrait_frames_the_posed_head_point() {
    let yaw = std::f32::consts::FRAC_PI_2;
    let rest = [-0.013, 0.881, -69.031];
    let posed = [-1.048, -0.522, -65.527];
    let cylinder = Some([14.4, 75.844, 0.0]);
    let (pose, _) = posed_head_camera(None, (head(posed), Some(rest)), cylinder, 1.0, yaw);
    assert!(
        (pose.target[2] - (-65.627)).abs() < 1e-4,
        "{:?}",
        pose.target
    );
    assert!((pose.target[0] - posed[0]).abs() < 1e-6);
    let (fallback, fov) =
        posed_head_camera(None, (Posed::default(), Some(rest)), cylinder, 1.0, yaw);
    let (want, want_fov) = head_camera(None, Some(rest), cylinder, yaw);
    assert_eq!(
        (fallback.eye, fallback.target, fov),
        (want.eye, want.target, want_fov)
    );
    // At 1.6 the top is 121.35: 0.7 · |−121.35 + 65.53| fits wider than 10°.
    let (_, tall) = posed_head_camera(None, (head(posed), Some(rest)), cylinder, 1.6, yaw);
    let r = (75.844_f32 * 1.6 - 65.527) * 0.7;
    assert!((tall - 2.0 * r.atan2(110.0)).abs() < 1e-4, "{tall}");
}

fn head(point: [f32; 3]) -> Posed {
    Posed {
        sphere: None,
        head: Some(point),
    }
}

/// A model with a bounding sphere (a creature's) is framed on the sphere
/// as the drawn model has it: the client poses the model at its first frame,
/// centres on the posed sphere point and fits the radius at the
/// model's scale. **Fails if** the rest sphere point is kept (the head sits
/// off the doll's centre) or the radius stays unscaled.
#[test]
fn the_idle_portrait_centres_the_posed_sphere_at_the_models_scale() {
    let yaw = 0.0;
    let sphere = Some(([0.0, 10.0, -40.0], 12.0));
    let posed = Posed {
        sphere: Some([3.0, 18.0, -31.0]),
        head: Some([3.0, 20.0, -33.0]),
    };
    let (pose, fov) = posed_head_camera(sphere, (posed, None), None, 0.5, yaw);
    assert_eq!(pose.target, [3.0, 18.0, -31.0]);
    let want = (2.0 * 6.0_f32.atan2(110.0)).max(MIN_ZOOM_FOV);
    assert!((fov - want).abs() < 1e-6, "{fov} {want}");
    let (_, wide) = posed_head_camera(sphere, (posed, None), None, 2.0, yaw);
    assert!((wide - 2.0 * 24.0_f32.atan2(110.0)).abs() < 1e-6, "{wide}");
}

/// The client's fov is the frustum's diagonal over the posse
/// cell (`w × 1.5w`): the vertical half-angle's tangent is the client's
/// over `√((2/3)² + 1)` ≈ 1.2019, and the horizontal one 2/3 of that.
/// Fails when the fov is handed over as vertical.
#[test]
fn the_portrait_fov_is_the_cells_diagonal() {
    for fov in [MIN_ZOOM_FOV, 2.0 * 20.0_f32.atan2(110.0), FOV_AT_0] {
        let v = portrait_fov_y(fov);
        let want = (fov * 0.5).tan() / (4.0_f32 / 9.0 + 1.0).sqrt();
        assert!(((v * 0.5).tan() - want).abs() < 1e-6, "{fov}: {v}");
        assert!(v < fov, "narrower than the diagonal");
    }
}

/// Zoom presets 1 and 6, the guild emblemer's doll: preset 1 takes
/// point `0x8ebf` lowered 13.5 at 0.51 and turns the doll to
/// `atan2(−dir.y, −dir.x)` (no point: the zero coord facing `+Y`, so
/// the eye goes to `−Y`, behind); preset 6 takes its point raised 34 at
/// 52° and keeps the yaw; at zoom 0 the camera sits on that view.
/// Fails if the turn, the rise's sign or the rest view is dropped.
#[test]
fn the_emblemer_presets_turn_to_the_point_and_frame_it() {
    use std::f32::consts::{FRAC_PI_2, PI};
    let yaw = FRAC_PI_2;
    let (view, turned) = process_zoom(CAPE_PRESET, None, None, None, yaw);
    assert_eq!((view.target, view.fov), ([0.0, 0.0, 13.5], 0.51));
    assert!((turned + FRAC_PI_2).abs() < 1e-6, "{turned}");
    let point = ([1.0, 2.0, -50.0], [2.0, 0.0, 0.0]);
    let (cape, turned) = process_zoom(CAPE_PRESET, None, Some(point), None, yaw);
    assert_eq!(cape.target, [1.0, 2.0, -36.5]);
    assert!((turned.abs() - PI).abs() < 1e-6, "facing +X: the eye on −X");
    let (view, kept) = process_zoom(FIGURE_PRESET, None, None, None, yaw);
    assert_eq!(
        (view.target, view.fov, kept),
        ([0.0, 0.0, -34.0], FOV_AT_0, yaw)
    );
    let cam = DollCamera {
        yaw: turned,
        rest: Some(cape),
        ..DollCamera::default()
    };
    let (pose, fov) = cam.frame(BOUNDS);
    assert_eq!((pose.target, fov), (cape.target, 0.51));
    assert!(pose.eye[0] < -100.0, "behind the point: {:?}", pose.eye);
    assert_eq!(zoom_preset(1), Some(CAPE_PRESET));
    assert_eq!(zoom_preset(6), Some(FIGURE_PRESET));
    assert_eq!(zoom_preset(2), None, "a row Eden does not read");
}

/// The doll's fov runs across its frame's diagonal: `tan(v / 2) = tan(fov / 2)
/// / √(min(a, 16/9)² + 1)`; no slot yet, vertical.
#[test]
fn the_doll_fov_is_diagonal() {
    let fov = CAPE_PRESET.fov;
    let v = |a: Option<f32>| (doll_fov_y(fov, a) * 0.5).tan();
    let t = (fov * 0.5).tan();
    assert!((doll_fov_y(fov, None) - fov).abs() < 1e-6);
    assert!((v(Some(1.0)) - t / 2.0_f32.sqrt()).abs() < 1e-6);
    let tall = 150.0 / 232.0;
    assert!((v(Some(tall)) - t / (tall * tall + 1.0).sqrt()).abs() < 1e-6);
    assert!(
        (v(Some(3.0)) - v(Some(16.0 / 9.0))).abs() < 1e-6,
        "clamped at 16:9"
    );
}

/// A doll with an input preset (the hair stylist's 3): zoom 1
/// frames the preset's target at its fov, the eye 110 out and level with
/// it; zoom 0 is the whole figure at 52°, and the wheel moves between them.
/// Fails when `frame` ignores `near` and keeps Eden's own head framing.
#[test]
fn an_input_preset_doll_opens_on_the_preset() {
    let yaw = std::f32::consts::FRAC_PI_2;
    let point = ([0.0, 0.0, -60.0], [0.0, 1.0, 0.0]);
    let cylinder = Some([10.0, 66.0, 0.0]);
    let (head, kept) = process_zoom(HEAD_PRESET, None, Some(point), cylinder, yaw);
    assert_eq!(kept, yaw, "preset 3 does not turn");
    // 0.7 · |66 − 60| = 4.2 → 2·atan2(4.2, 110), under the 10° floor.
    assert_eq!(head.fov, MIN_ZOOM_FOV);
    let near = DollCamera {
        yaw,
        zoom: 1.0,
        rest: None,
        near: Some((HAIR_INPUT_PRESET, head)),
    };
    let (pose, fov) = near.frame(BOUNDS);
    assert_eq!(pose.target, head.target);
    assert!((fov - head.fov).abs() < 1e-6, "{fov}");
    let reach = (pose.eye[0] - pose.target[0]).hypot(pose.eye[1] - pose.target[1]);
    assert!((reach - EYE_DISTANCE).abs() < 1e-3, "{reach}");
    assert!(
        (pose.eye[2] - pose.target[2]).abs() < 1e-4,
        "level: {pose:?}"
    );
    let (_, out) = DollCamera { zoom: 0.0, ..near }.frame(BOUNDS);
    assert_eq!(out, FOV_AT_0);
}

/// The offline demo's player (armour and a cape) out of `EDEN_GAME_DAT`,
/// as the Inventory doll loads it; `None` without an archive.
fn retail_demo_player() -> Option<eden_client::agent_model::AgentModel> {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set but EDEN_GAME_DAT is not"
        );
        return None;
    };
    let loader = PregameLoader::open_container_then_legacy(None, Some(dat.as_ref()))
        .expect("the archive opens");
    let kinds = eden_client::agent_model::synthetic::demo_scene::demo_kinds();
    let player = kinds.first().cloned().expect("the demo player");
    Some(
        loader
            .agent_model(&player.into())
            .expect("the demo player loads"),
    )
}

/// `p` under palette rows `m`.
fn place(m: &eden_client::props::animation::PaletteRows, p: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

/// Real archive: the doll's cape is placed vertex by vertex, as the
/// world's `AgentScene::pose` places it. Its locked vertices sit on
/// their skin, every vertex inside the model's box, and it has settled.
/// Before: the group-table palette (a few matrices) drew vertex `i` on
/// group `min(i, last)`.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn a_doll_cape_hangs_on_its_shoulders_as_the_worlds() {
    use eden_client::agent_model::Placement;
    let Some(model) = retail_demo_player() else {
        return;
    };
    assert!(!model.cloths().is_empty(), "the demo player wears a cape");
    let placement = Placement {
        position: [0.0; 3],
        facing: [0.0, 1.0],
        scale: 1.0,
    };
    let rest = model.palettes_at_root(None, placement.root());
    let doll = doll_palettes(&model, &placement);
    let (lo, hi) = model.world_bounds(&placement);
    for (part, record) in model.cloths() {
        // **Settled: one more second after the settle moves no vertex 1 %
        // of what the first second moved** (and never more than 0.01
        // units for a piece that hardly falls), not an absolute hundredth of
        // a unit: on a newer archive this cape decays monotonically, 5.05 in
        // the first second, 0.0125 in the 8th, then 0.0039, 0.0015, ... to 0.
        // The relative bound holds on both series and fails on a piece that
        // keeps swinging or falling. Measured first, so a cloth that never
        // settles fails here and not on the box below.
        let mut sim = eden_client::agent_model::cloth::ClothSim::new(record);
        let (mut start, mut first, mut before) = (Vec::new(), 0.0_f32, Vec::new());
        let largest = |a: &[([f32; 3], [f32; 3])], b: &[([f32; 3], [f32; 3])]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| dist(a.0, b.0))
                .fold(0.0_f32, f32::max)
        };
        for step in 0..CLOTH_SETTLE_STEPS + 30 {
            sim.advance(record, (CLOTH_STEP, [0.0; 3]), &rest[*part], &|_| None);
            if step == 0 {
                start = sim.output(record, &rest[*part]);
            }
            if step + 1 == 30 {
                first = largest(&start, &sim.output(record, &rest[*part]));
            }
            if step + 1 == CLOTH_SETTLE_STEPS {
                before = sim.output(record, &rest[*part]);
            }
        }
        let after = sim.output(record, &rest[*part]);
        let moved = largest(&before, &after);
        println!("cloth part {part}: first second moved {first}, settled motion {moved}");
        assert!(
            moved < 0.01 * first.max(1.0),
            "still moving {moved} after the settle (first second {first})"
        );
        let palette = &doll[*part];
        assert_eq!(palette.len(), record.positions.len(), "one per vertex");
        let last = palette.len() - 1;
        let drawn: Vec<[f32; 3]> = record
            .positions
            .iter()
            .enumerate()
            .map(|(i, &p)| place(&palette[i.min(last)], p))
            .collect();
        for (k, at) in drawn.iter().enumerate().take(record.lock_count) {
            let group = usize::try_from(record.groups[k]).expect("fits");
            let skin = place(&rest[*part][group], record.positions[k]);
            assert!(dist(*at, skin) < 1e-3, "locked {k}: {at:?} vs {skin:?}");
        }
        for (i, at) in drawn.iter().enumerate() {
            let inside = (0..3).all(|c| (lo[c]..=hi[c]).contains(&at[c]));
            assert!(inside, "vertex {i} {at:?} outside {lo:?}..{hi:?}");
        }
        // What the group-table palette drew instead, for the record.
        let old_last = rest[*part].len() - 1;
        let off = record
            .positions
            .iter()
            .enumerate()
            .map(|(i, &p)| dist(place(&rest[*part][i.min(old_last)], p), drawn[i]))
            .fold(0.0_f32, f32::max);
        println!(
            "cloth part {part}: {} vertices, {} locked, {} table groups, \
             old draw off by up to {off}",
            record.positions.len(),
            record.lock_count,
            rest[*part].len()
        );
    }
}

/// A height change alone rescales; any other change, or none, does not.
#[test]
fn only_a_height_change_rescales_the_doll() {
    use eden_client::agent_model::synthetic::demo_scene::PLAYER_APPEARANCE;
    use eden_client::agent_model::{AgentKind, ModelKey};
    use eden_client::armory::style::{StyleChange, restyle};
    let player = |appearance: u32| ModelKey {
        kind: AgentKind::Player {
            appearance,
            worn: Vec::new(),
        },
        cape: None,
    };
    let word = PLAYER_APPEARANCE;
    let taller = restyle(word, StyleChange::Height(5)).expect("a height");
    let shorter = restyle(word, StyleChange::Height(-6)).expect("a height");
    assert_ne!(taller, shorter);
    assert!(rescales_only(&player(taller), &player(shorter)));
    assert!(
        (key_scale(&player(taller)) - key_scale(&player(shorter))).abs() > 0.01,
        "the two heights stand at different scales"
    );
    let hair = restyle(taller, StyleChange::HairStyle(1)).expect("a hair style");
    assert!(!rescales_only(&player(taller), &player(hair)), "a new file");
    assert!(
        !rescales_only(&player(taller), &player(taller)),
        "no change"
    );
    let mut cape = player(shorter);
    cape.cape = Some(eden_client::agent_model::model::DEFAULT_TABARD);
    assert!(!rescales_only(&player(taller), &cape), "a cape shown");
    let npc = ModelKey::from(AgentKind::Npc { model_file_id: 1 });
    assert!(!rescales_only(&npc, &npc));
}

/// The doll drawn at `ratio` its built scale sees the built model
/// exactly as the client's camera sees the scaled one: every built point
/// in the same direction from the eye, at the same fov, and the camera
/// moves (no rebuild needed).
#[test]
fn a_rescaled_doll_sees_the_scaled_model() {
    const RATIO: f32 = 1.12;
    let cam = DollCamera {
        zoom: 0.4,
        ..DollCamera::default()
    };
    let (pose, fov) = rescaled_frame(cam, BOUNDS, RATIO);
    let scaled = (BOUNDS.0.map(|v| v * RATIO), BOUNDS.1.map(|v| v * RATIO));
    let (client, client_fov) = cam.frame(scaled);
    assert_eq!(fov, client_fov);
    let dir = |from: [f32; 3], to: [f32; 3]| {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let len = dist(d, [0.0; 3]);
        d.map(|c| c / len)
    };
    for p in [[0.0, 0.0, -60.0], [20.0, -10.0, 0.0], [-20.0, 10.0, -72.0]] {
        let ours = dir(pose.eye, p);
        let theirs = dir(client.eye, p.map(|v| v * RATIO));
        assert!(dist(ours, theirs) < 1e-5, "{p:?}: {ours:?} vs {theirs:?}");
    }
    let (built, built_fov) = cam.frame(BOUNDS);
    assert!(dist(built.eye, pose.eye) > 0.5, "the camera moved");
    let (same, same_fov) = rescaled_frame(cam, BOUNDS, 1.0);
    assert_eq!(
        (same.eye, same.target, same_fov),
        (built.eye, built.target, built_fov)
    );
}

/// These modules open Eden's container and the retail archive only,
/// through the chain with no network arm, never the file service (the
/// needle is split so this test does not find itself).
#[test]
fn nothing_here_opens_the_network_chain() {
    // The negative control: the needles do fire (split like them).
    assert!(names_network_chain(concat!("x.open_or", "_network(None)")));
    assert!(names_network_chain(concat!(
        "PregameLoader::",
        "open(root)"
    )));
    for (file, source) in [
        ("ui_viewport_scene", include_str!("../ui_viewport_scene.rs")),
        ("camera", include_str!("camera.rs")),
        ("card_art", include_str!("card_art.rs")),
        ("cards", include_str!("cards.rs")),
        ("decode", include_str!("decode.rs")),
        ("doll", include_str!("doll.rs")),
        ("doll_motion", include_str!("doll_motion.rs")),
        ("doll_room", include_str!("doll_room.rs")),
        ("doll_worker", include_str!("doll_worker.rs")),
        ("portrait", include_str!("portrait.rs")),
        ("reward_model", include_str!("reward_model.rs")),
        ("workers", include_str!("workers.rs")),
    ] {
        assert!(
            !names_network_chain(source),
            "{file}.rs names the network chain"
        );
    }
    let decode = include_str!("decode.rs");
    assert!(decode.contains(concat!("open_container", "_then_legacy")));
}

/// Whether `source` names a constructor whose chain has a network arm.
fn names_network_chain(source: &str) -> bool {
    [
        concat!("open_or", "_network"),
        concat!("PregameLoader::", "open("),
    ]
    .iter()
    .any(|needle| source.contains(needle))
}

#[test]
fn the_card_camera_is_the_clients_offset_and_frustum() {
    let point = [1.0, 2.0, -64.8];
    let (pose, fov) = card_camera(Some(point));
    assert_eq!(pose.target, point, "the model's point 0x9a20");
    assert_eq!(pose.eye[1] - pose.target[1], 77.077_08, "on +Y, 77.08 away");
    assert!(
        (pose.eye[2] - pose.target[2] - 27.727_728).abs() < 1e-4,
        "27.7 below the point (−Z up)"
    );
    assert!((fov - 0.210_55).abs() < 1e-6, "2 × 0.105275");
    let (none, _) = card_camera(None);
    assert_eq!(
        none.target,
        [0.0, 0.0, -60.0],
        "the client's no-point target"
    );
}

#[test]
fn the_card_art_follows_the_clients_region_table() {
    assert_eq!(card_background_file(None), 164_404);
    assert_eq!(card_background_file(Some(0)), 164_400);
    assert_eq!(card_background_file(Some(1)), 164_406);
    assert_eq!(card_background_file(Some(7)), 164_404);
    assert_eq!(card_background_file(Some(24)), 164_412);
    assert_eq!(card_background_file(Some(25)), 164_400);
    assert_eq!(card_background_file(Some(26)), 164_400);
    assert_eq!(card_background_file(Some(27)), 164_404);
}

#[test]
fn without_a_mission_table_every_card_takes_the_no_summary_art() {
    let art = CardArt::default();
    for outpost in [None, Some(0), Some(55), Some(449), Some(u16::MAX)] {
        assert_eq!(art.file(outpost), CARD_BACKGROUND_DEFAULT, "{outpost:?}");
    }
    assert_eq!(card_background_files().len(), 22, "22 distinct art files");
}

/// Demo cards 7 and 11 carry cloth pieces, which the pregame geometry decodes,
/// so the two part lists match, every card (cloth included) is drawn, and the
/// idle moves it. Each card's geometry also decodes the cube maps its
/// techniques sample, the same set the world's agent model decodes.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn every_demo_card_takes_its_idle_and_the_idle_moves_it() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let loader = PregameLoader::open_container_then_legacy(None, Some(std::path::Path::new(&dat)))
        .expect("the archive");
    let roster = eden_ui::demo::demo_characters();
    let mut with_cloth = 0;
    for (i, card) in roster.characters().iter().enumerate() {
        let geometry = decode_card(&loader, i, Some(card)).expect("the card decodes");
        let mut clip = loader.character_idle(Some(card), 0).expect("an idle");
        assert_eq!(clip.drawn_len(), geometry.len(), "card {i}");
        assert_eq!(geometry.cubes().len(), clip.cube_count(), "card {i}");
        with_cloth += usize::from(clip.cloth_count() > 0);
        let before = clip.drawn_palettes().expect("it poses");
        assert_eq!(before.len(), geometry.len(), "card {i}");
        clip.advance(0.5);
        assert_ne!(
            Some(before),
            clip.drawn_palettes(),
            "card {i}: the idle moves it"
        );
    }
    assert!(with_cloth >= 2, "cards 7 and 11 carry cloth pieces");
}

#[test]
fn a_card_whose_summary_did_not_import_reads_no_outpost() {
    let roster = eden_ui::demo::demo_characters();
    let card = roster.characters().first().expect("a demo card");
    assert_eq!(card_outpost(card), Some(card.last_outpost), "imported");
    let blank = CharacterCard {
        campaign: 0,
        appearance_word: 0,
        ..geometry_only(card)
    };
    assert_eq!(card_outpost(&blank), None, "CharacterSummary::blank");
    let pvp = CharacterCard {
        campaign: 0,
        ..geometry_only(card)
    };
    assert_eq!(
        card_outpost(&pvp),
        Some(card.last_outpost),
        "PvP: campaign 0"
    );
}

/// Region names are GWCA's `Constants::Region`; the outposts' regions are known
/// geography.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT and its Gw.exe"]
fn a_cards_art_follows_its_outposts_region_in_the_retail_table() {
    let (missions, _) = eden_base::game_tables::exe_tables();
    if missions.is_empty() {
        println!("SKIPPED -- NOT A PASS: no Gw.exe mission table");
        return;
    }
    let art = CardArt {
        images: BTreeMap::new(),
        missions,
    };
    assert_eq!(art.file(Some(55)), 164_400, "Lion's Arch: Kryta (0)");
    assert_eq!(art.file(Some(449)), 256_672, "Kamadan: Istan (15)");
    assert_eq!(
        art.file(Some(u16::MAX)),
        CARD_BACKGROUND_DEFAULT,
        "past the table"
    );
    assert_eq!(art.file(None), CARD_BACKGROUND_DEFAULT, "no character");
    // So a blank (unimported) summary's outpost 0 must not reach the
    // table ([`card_outpost`]).
    assert_eq!(art.file(Some(0)), 164_400, "row 0: region 0");
}

#[test]
fn the_fill_faces_the_model_and_the_key_is_unit_and_turns_with_the_yaw() {
    let key = |yaw: f32| {
        let (s, c) = yaw.sin_cos();
        key_direction(c, s)
    };
    let k0 = key(0.0);
    assert!((dist(k0, [0.0; 3]) - 1.0).abs() < 1e-4, "{k0:?}");
    let k1 = key(1.0);
    let turned = [
        k0[0] * 1.0_f32.cos() - k0[1] * 1.0_f32.sin(),
        k0[0] * 1.0_f32.sin() + k0[1] * 1.0_f32.cos(),
        k0[2],
    ];
    assert!(dist(k1, turned) < 1e-4, "{k1:?} vs {turned:?}");
    assert!(k0[2].abs() > 0.3, "tilted out of level: {k0:?}");
}

/// Card `i`'s left edge in the test strip, texels.
const PITCH: u32 = 136;

fn card_x(i: u32) -> usize {
    let x = i.checked_mul(PITCH).and_then(|x| x.checked_add(4));
    usize::try_from(x.expect("a few cards")).expect("fits")
}

/// One 128² opaque quad per requested card, side by side, rendered.
fn draw_cards(
    ui: &mut eden_render::OffscreenUi,
    requests: &[GameSceneTexture],
    extent: [u32; 2],
) -> Vec<u8> {
    use eden_render::ui::{UiBlend, UiSegment};
    use eden_render::{UiMesh, UiRect, UiVertex};

    let quads: Vec<[UiVertex; 4]> = (0..requests.len())
        .map(|i| {
            let x = f32::from(u16::try_from(card_x(i.try_into().expect("small"))).expect("fits"));
            let v = |dx: f32, dy: f32| UiVertex {
                position: [x + dx * 128.0, 4.0 + dy * 128.0],
                tex_coord: [dx, dy],
                color: [255; 4],
            };
            [v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)]
        })
        .collect();
    let indices = [0, 1, 2, 2, 3, 0];
    let meshes: Vec<UiMesh<'_>> = quads
        .iter()
        .zip(requests)
        .map(|(q, r)| UiMesh {
            texture: eden_mapdraw::epaint_adapter::texture_id(TextureId::User(r.tex.0)),
            clip_rect: UiRect::covering(extent),
            vertices: q,
            indices: &indices,
            blend: UiBlend::Opaque,
        })
        .collect();
    ui.render_segments([0.0, 0.0, 0.0, 1.0], &[], &[UiSegment::Meshes(&meshes)])
        .expect("the cards draw")
}

const T1: UiTextureId = UiTextureId(1);
const T2: UiTextureId = UiTextureId(2);
const T3: UiTextureId = UiTextureId(3);

#[test]
fn a_card_shows_its_art_until_it_is_built_then_its_target() {
    let none = BTreeSet::new();
    assert_eq!(
        plan(&[(0, T1, true)], &BTreeMap::new(), &none),
        [Step::Art(0, T1)]
    );
    let art = BTreeMap::from([(0, Held::Art(T1))]);
    assert_eq!(plan(&[(0, T1, true)], &art, &none), [], "held");
    assert_eq!(
        plan(&[(0, T1, true)], &art, &BTreeSet::from([0])),
        [Step::Show(0, T1)],
        "built"
    );
}

#[test]
fn a_finished_card_is_kept_when_it_leaves_and_shown_again_without_a_build() {
    let held = BTreeMap::from([(0, Held::Finished(T1)), (1, Held::Art(T2))]);
    assert_eq!(
        plan(&[], &held, &BTreeSet::new()),
        [Step::Hide(0), Step::Hide(1)]
    );
    // Back, under the new texture the ring reserved for it.
    assert_eq!(
        plan(&[(0, T3, true)], &BTreeMap::new(), &BTreeSet::from([0])),
        [Step::Show(0, T3)]
    );
    let shown = BTreeMap::from([(0, Held::Finished(T1))]);
    assert_eq!(
        plan(&[(0, T3, true)], &shown, &BTreeSet::new()),
        [Step::Show(0, T3)],
        "re-pointed"
    );
    assert_eq!(plan(&[(0, T1, true)], &shown, &BTreeSet::new()), []);
}

#[test]
fn a_card_that_cannot_be_built_keeps_its_art() {
    let kept = BTreeSet::from([20]);
    assert_eq!(
        plan(&[(20, T1, false)], &BTreeMap::new(), &kept),
        [Step::Art(20, T1)]
    );
    let art = BTreeMap::from([(20, Held::Art(T1))]);
    assert_eq!(plan(&[(20, T2, false)], &art, &kept), [Step::Art(20, T2)]);
}

/// Real archive, real device: the ring scrolls to the far end and back,
/// each visit under new texture ids (the ring frees a card's id when it
/// leaves). Every card is built exactly once, and a card that comes back
/// is finished at once, without waiting.
#[test]
fn a_card_that_leaves_and_comes_back_is_not_built_again() {
    use eden_ui::game::TextureRef;

    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set but EDEN_GAME_DAT is not"
        );
        return;
    };
    let roster = eden_ui::demo::demo_characters();
    let cards = roster.characters();
    assert!(cards.len() > 8, "a roster longer than the ring");
    let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the card viewports", || {
        eden_render::OffscreenUi::headless_with_viewports([16, 16])
    }) else {
        return;
    };
    let visit = |range: std::ops::Range<usize>, base: u64| -> Vec<GameSceneTexture> {
        range
            .map(|i| GameSceneTexture {
                id: card_scene(i).expect("a card id"),
                tex: TextureRef(base + u64::try_from(i).expect("small")),
                size: CARD_TEXELS,
            })
            .collect()
    };
    let texture =
        |r: &GameSceneTexture| eden_mapdraw::epaint_adapter::texture_id(TextureId::User(r.tex.0));
    let mut thumbs = CardThumbnails::with_background(None, Some(PathBuf::from(&dat)));
    let viewports = ui.viewports().expect("a depth-capable pass");
    let near = visit(0..8, 100);
    let far = visit(8..cards.len(), 200);
    thumbs.sync(viewports, &near, cards, true).expect("near");
    thumbs.sync(viewports, &far, cards, true).expect("far");
    let back = visit(0..8, 300);
    thumbs.sync(viewports, &back, cards, false).expect("back");
    for r in &back {
        let card = card_index(r.id).expect("a card");
        assert_eq!(
            thumbs.held.get(&card),
            Some(&Held::Finished(texture(r))),
            "card {card} is finished at once"
        );
        assert_eq!(viewports.target_texture(r.id.0), Some(texture(r)));
    }
    for card in 8..cards.len() {
        assert!(thumbs.kept.contains_key(&card), "card {card} kept");
        assert!(!thumbs.held.contains_key(&card), "card {card} out of view");
    }
    assert_eq!(thumbs.arrived, cards.len(), "each card built once");
    assert!(thumbs.settled());

    // A card past the roster (an empty slot, were one asked for): a flat
    // stand-in, no character, no error.
    let past = visit(cards.len()..cards.len() + 2, 400);
    thumbs
        .sync(viewports, &past, cards, true)
        .expect("past the roster");
    for r in &past {
        let card = card_index(r.id).expect("a card");
        assert_eq!(thumbs.held.get(&card), Some(&Held::Art(texture(r))));
    }
    assert_eq!(thumbs.arrived, cards.len(), "nothing built for them");
}

/// Real archive (`EDEN_GAME_DAT`), real device: every fixture card renders
/// into its 128² target and a UI quad per card shows a character over
/// the background. Writes `captures/ui/viewport/cards.png` to look at.
#[test]
fn the_fixture_cards_render_into_their_targets() {
    use eden_ui::game::TextureRef;

    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        return;
    };
    let roster = eden_ui::demo::demo_characters();
    let cards = roster.characters();
    let count = u32::try_from(cards.len()).expect("a few cards");
    let extent = [PITCH * count, PITCH];
    let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the card viewports", || {
        eden_render::OffscreenUi::headless_with_viewports(extent)
    }) else {
        return;
    };
    let requests: Vec<GameSceneTexture> = (0..cards.len())
        .map(|i| GameSceneTexture {
            id: card_scene(i).expect("a card id"),
            tex: TextureRef(100 + u64::try_from(i).expect("small")),
            size: CARD_TEXELS,
        })
        .collect();
    let mut thumbs = CardThumbnails::with_background(None, Some(PathBuf::from(&dat)));
    let viewports = ui.viewports().expect("a depth-capable pass");
    thumbs
        .sync(viewports, &requests, cards, true)
        .expect("the cards load");
    // A second sync with the same requests builds nothing new.
    thumbs
        .sync(viewports, &requests, cards, true)
        .expect("idempotent");
    assert!(thumbs.settled());
    assert_eq!(thumbs.arrived, cards.len(), "each card built once");

    let pixels = draw_cards(&mut ui, &requests, extent);

    let background = CARD_FALLBACK_COLOUR.map(|c| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let b = (c * 255.0).round() as u8;
        b
    });
    let width = usize::try_from(extent[0]).expect("fits");
    for i in 0..count {
        let (x0, y0) = (card_x(i), 4);
        let inked = (y0..y0 + 128)
            .flat_map(|y| (x0..x0 + 128).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let at = (y * width + x) * 4;
                (0..3).any(|c| pixels[at + c].abs_diff(background[c]) > 8)
            })
            .count();
        assert!(
            inked > 3276, // a fifth of 128²
            "card {i}: only {inked} texels differ from the background"
        );
    }

    // The cards over the client's art, whose top-left texel (sky, above any
    // head) shows unchanged.
    let mut art = eden_client::ui_art::UiArt::open(std::path::Path::new(&dat)).expect("the art");
    let image = art.image(CARD_BACKGROUND_DEFAULT).expect("the card art");
    let corner_texel: [u8; 4] = image.rgba[..4].try_into().expect("a texel");
    let mut thumbs = CardThumbnails::with_background(Some(image), Some(PathBuf::from(&dat)));
    let viewports = ui.viewports().expect("a depth-capable pass");
    thumbs
        .sync(viewports, &requests, cards, true)
        .expect("the cards load over the art");
    let mut pixels = draw_cards(&mut ui, &requests, extent);
    for i in 0..count {
        let at = (4 * width + card_x(i)) * 4;
        assert_eq!(pixels[at..at + 4], corner_texel, "card {i}'s art corner");
    }
    // The window presents opaque; the framebuffer's alpha is what the
    // opaque armour texels carried (often 0), not coverage.
    for texel in pixels.as_chunks_mut::<4>().0 {
        texel[3] = 255;
    }
    let png = eden_render::png::rgba8_to_png(&pixels, extent).expect("encode");
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../captures/ui/viewport/cards.png");
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&out, png).expect("write the capture");
}

/// Real archive: **a hood's fur edge does not cut the eyebrows under it** on
/// a card, neither as loaded nor as its idle poses it. The edge drew first,
/// wrote depth and hid the brows' outer ends.
///
/// Fails on: `load_character_parts_with_uv` giving each part its own box (cut
/// as loaded) or no key (the edge without one would tie, not go first), or
/// `pose_character` not keying them again (still cut as posed).
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn a_hood_does_not_cut_the_eyebrows_on_a_card() {
    use eden_ui::game::TextureRef;

    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set but EDEN_GAME_DAT is not"
        );
        return;
    };
    let extent = [PITCH, PITCH];
    let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("a hooded card", || {
        eden_render::OffscreenUi::headless_with_viewports(extent)
    }) else {
        return;
    };
    // A bearded face under a hood with a fur edge.
    let mut card = super::cards::geometry_only(&eden_ui::demo::demo_characters().characters()[0]);
    card.appearance_word = 0x011b_1406;
    card.worn = vec![1912];
    card.dye = Vec::new();
    card.helm_shown = true;
    let cards = [card];
    let id = card_scene(0).expect("a card id");
    let requests = [GameSceneTexture {
        id,
        tex: TextureRef(100),
        size: CARD_TEXELS,
    }];
    let mut thumbs = CardThumbnails::with_background(None, Some(PathBuf::from(&dat)));
    thumbs
        .sync(ui.viewports().expect("a pass"), &requests, &cards, true)
        .expect("the card loads");
    let width = usize::try_from(PITCH).expect("fits");
    // The near-black texels of the brows' outer ends.
    let brows = |pixels: &[u8]| {
        (54..58)
            .flat_map(|y| (52..58).chain(78..84).map(move |x| (y * width + x) * 4))
            .filter(|&at| pixels[at..at + 3].iter().all(|&c| c < 34))
            .count()
    };
    let loaded = brows(&draw_cards(&mut ui, &requests, extent));

    let viewports = ui.viewports().expect("a pass");
    let scene = viewports.target_scene(id.0).expect("the card's scene");
    let idle = &thumbs.idles[&0];
    let siblings = idle.siblings.as_ref().expect("the beard and the edge");
    let edge = (0..idle.ids.len()).rfind(|&i| siblings.holds(i));
    let edge = edge.and_then(|i| idle.ids[i]).expect("the hood's edge");
    assert!(scene.set_sibling_bound(edge, None));
    let edge_first = brows(&draw_cards(&mut ui, &requests, extent));

    let viewports = ui.viewports().expect("a pass");
    thumbs.animate(viewports, (0.0, Some(0.0)), [0.0; 3]);
    let posed = brows(&draw_cards(&mut ui, &requests, extent));
    println!("dark brow texels: loaded {loaded}, edge first {edge_first}, posed {posed}");
    assert!(loaded >= 10, "as loaded: {loaded}");
    assert!(edge_first < 10, "the beard has no key: {edge_first}");
    assert!(posed >= 10, "as posed: {posed}");
}

/// Rebuilds cards offline from what the `card preload` line prints.
/// `EDEN_CARD_SPEC` = `<appearance hex>:<worn ids, commas>:
/// <helm 0|1>` (one card), else a bare male body of every profession;
/// each on its idle held at `EDEN_ANIM_T` seconds. Writes
/// `captures/ui/viewport/card-spec.png` to look at; asserts only that
/// every card built.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
#[allow(
    clippy::too_many_lines,
    reason = "the offline card driver, step by step"
)]
fn a_card_from_its_preload_line_renders_offline() {
    use eden_ui::game::TextureRef;

    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let bare = |appearance_word: u32, worn: Vec<u16>, helm_shown: bool| CharacterCard {
        name: CharacterName::new(String::new()),
        error: 0,
        last_outpost: 0,
        campaign: 0,
        level: 20,
        is_pvp: false,
        helm_shown,
        has_guild: false,
        primary_profession: 1,
        secondary_profession: 0,
        appearance_word,
        worn,
        dye: Vec::new(),
        beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
    };
    let cards: Vec<CharacterCard> = match std::env::var("EDEN_CARD_SPEC") {
        Ok(spec) => {
            let mut fields = spec.split(':');
            let hex = fields.next().expect("an appearance word");
            let appearance = u32::from_str_radix(hex.trim_start_matches("0x"), 16).expect("hex");
            let worn = fields
                .next()
                .unwrap_or_default()
                .split(',')
                .filter(|id| !id.is_empty())
                .map(|id| id.trim().parse().expect("a composite item id"))
                .collect();
            vec![bare(appearance, worn, fields.next() != Some("0"))]
        }
        // Profession bits 20..23, campaign of origin bits 30..31 (the
        // race whose lists carry the profession).
        Err(_) => (1_u32..=10)
            .map(|p| {
                let origin = match p {
                    1..=6 => 0,
                    7 | 8 => 1,
                    _ => 2,
                };
                bare((p << 20) | (origin << 30), vec![], true)
            })
            .collect(),
    };
    let hold = std::env::var("EDEN_ANIM_T")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0);
    // The idle poses the card's parts by index: each part's palette must
    // have the rows the card geometry's rest palette has.
    let loader = PregameLoader::open_container_then_legacy(None, Some(std::path::Path::new(&dat)))
        .expect("the archive");
    for (i, card) in cards.iter().enumerate() {
        let geometry = decode_card(&loader, i, Some(card)).expect("the card decodes");
        let clip = loader.character_idle(Some(card), 0).expect("an idle");
        let posed = clip.drawn_palettes().expect("it poses");
        let rows: Vec<(usize, usize)> = (0..geometry.len())
            .map(|part| {
                (
                    geometry.palette(part).map_or(0, <[_]>::len),
                    posed.get(part).map_or(0, Vec::len),
                )
            })
            .collect();
        println!("card {i}: palette rows (card, idle) per part: {rows:?}");
        // Fails without the seam-group pass: its seam vertices keep their own
        // groups and part under the idle.
        assert!(
            rows.iter().all(|&(card, idle)| card == 0 || card == idle),
            "card {i}: the idle's palettes are not the card's groups: {rows:?}"
        );
    }
    let count = u32::try_from(cards.len()).expect("a few cards");
    let extent = [PITCH * count, PITCH];
    let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the card viewports", || {
        eden_render::OffscreenUi::headless_with_viewports(extent)
    }) else {
        return;
    };
    let requests: Vec<GameSceneTexture> = (0..cards.len())
        .map(|i| GameSceneTexture {
            id: card_scene(i).expect("a card id"),
            tex: TextureRef(100 + u64::try_from(i).expect("small")),
            size: CARD_TEXELS,
        })
        .collect();
    let mut thumbs = CardThumbnails::with_background(None, Some(PathBuf::from(&dat)));
    let viewports = ui.viewports().expect("a depth-capable pass");
    thumbs
        .sync(viewports, &requests, &cards, true)
        .expect("the cards load");
    // `EDEN_CARD_REST`: the load-time rest pose, no idle.
    if std::env::var_os("EDEN_CARD_REST").is_none() {
        thumbs.animate(viewports, (0.0, Some(hold)), [0.0; 3]);
    }
    assert_eq!(thumbs.arrived, cards.len(), "each card built");
    println!(
        "cards with an idle: {} of {}",
        thumbs.idles.len(),
        cards.len()
    );

    let mut pixels = draw_cards(&mut ui, &requests, extent);
    for texel in pixels.as_chunks_mut::<4>().0 {
        texel[3] = 255;
    }
    let png = eden_render::png::rgba8_to_png(&pixels, extent).expect("encode");
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../captures/ui/viewport/card-spec.png");
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&out, png).expect("write the capture");
}

/// The card to stand goes ahead of the cards that still wait; one already
/// taken by a worker changes nothing.
#[test]
fn the_card_to_stand_is_built_next() {
    let mut queue = std::collections::VecDeque::from([3, 4, 5, 6]);
    to_front(&mut queue, 5);
    assert_eq!(queue, [5, 3, 4, 6]);
    to_front(&mut queue, 0);
    assert_eq!(queue, [5, 3, 4, 6]);
}

/// A doll steps only while its window is up: its first frame poses it either
/// way, and one drawn again moves on by a frame, not by the time it was shut.
///
/// Fails when the time is not noted while it is not drawn.
#[test]
fn a_doll_rests_while_its_window_is_shut() {
    let start = std::time::Instant::now();
    let at = |quarters: u32| start + std::time::Duration::from_millis(250) * quarters;
    let mut moved = None;
    assert_eq!(super::doll::step_of(&mut moved, at(0), false), Some(0.0));
    assert_eq!(super::doll::step_of(&mut moved, at(1), true), Some(0.25));
    assert_eq!(super::doll::step_of(&mut moved, at(2), false), None);
    assert_eq!(super::doll::step_of(&mut moved, at(40), false), None);
    assert_eq!(super::doll::step_of(&mut moved, at(41), true), Some(0.25));
}

/// **Every profession's doll moves**, for both sexes, with empty hands, a bow
/// and a sword: some point of the figure is elsewhere during the first second
/// of its idle. The Assassin's idles are in the model's additional animation
/// files. **Fails if** such an idle is refused and the doll stands in its rest
/// pose, arms out.
#[test]
#[ignore = "retail measurement: needs EDEN_GAME_DAT"]
fn retail_every_professions_doll_moves() {
    use eden_client::agent_model::emitter_vertices::PartVertices;
    use eden_client::agent_model::pregame_idle::{
        DOLL_SEQUENCE_FLAGS_CUT, select_animation_sequence,
    };
    use eden_client::agent_model::sequences::DEFAULT_WIELD;
    use eden_client::agent_model::wield::item_type;
    use eden_client::agent_model::{AgentFrame, AgentKind, AgentScene, Placement};
    /// The face, hair and race bits of the demo player.
    const LOOKS: u32 = 0x7ffe;
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            !std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is unset"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let loader = PregameLoader::open_legacy_archive(dat.as_ref()).expect("the archive");
    let base = eden_client::agent_model::synthetic::demo_scene::PLAYER_APPEARANCE & LOOKS;
    let mut still = Vec::new();
    for (profession, sex) in (1..=10_u32).flat_map(|p| [(p, 0), (p, 1)]) {
        let kind = AgentKind::Player {
            appearance: base | sex | (profession << 20),
            worn: Vec::new(),
        };
        for lead in [None, Some(item_type::BOW), Some(item_type::SWORD)] {
            let model = loader.agent_model(&kind.clone().into()).expect("loads");
            let index = model
                .skeleton()
                .and_then(|s| select_animation_sequence(&s, lead))
                .expect("an idle");
            let mut slot = Some(model);
            let mut scene = AgentScene::default();
            let _ = scene.sync_ready(
                |_| slot.take().map(Ok),
                &[AgentFrame {
                    agent_id: 1,
                    kind: kind.clone(),
                    placement: Placement {
                        position: [0.0; 3],
                        facing: [0.0, 1.0],
                        scale: 1.0,
                    },
                    state: None,
                    wield: DEFAULT_WIELD,
                    cape: None,
                }],
            );
            scene.set_sequence_index(1, index, DOLL_SEQUENCE_FLAGS_CUT);
            scene.advance(0.0);
            let points = |scene: &AgentScene| -> Vec<[f32; 3]> {
                let model = scene.agent_model(1).expect("the figure");
                let pose = scene.pose(1).expect("its pose");
                let vertices = PartVertices::new(model, &pose.palettes);
                (0..pose.palettes.len())
                    .flat_map(|part| vertices.positions(part))
                    .collect()
            };
            let first = points(&scene);
            let mut moved = 0.0_f32;
            for _ in 0..4 {
                scene.advance(0.25);
                for (a, b) in first.iter().zip(points(&scene)) {
                    moved = moved.max(dist(*a, b));
                }
            }
            println!("profession {profession} sex {sex} {lead:?}: {index} moves {moved:.2}");
            if moved < 0.05 {
                still.push((profession, sex, lead, index));
            }
        }
    }
    assert!(still.is_empty(), "these stand still: {still:?}");
}
