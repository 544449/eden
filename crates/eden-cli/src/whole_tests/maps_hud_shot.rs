//! The compass offscreen through the game layer's real render path
//! (`crate::ui_shot::run_shot`): a visual check, `#[ignore]`d (it needs a
//! GPU and `EDEN_GAME_DAT`). Run it with
//! `cargo test -p eden-cli maps_hud -- --ignored`; the PNGs land in
//! `%TEMP%/eden-maps-shot`. Each window's pages are in their own file
//! (`compass`, `world`, `mission`, `party`); `cpu` is the raster without a
//! GPU.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    reason = "test fixtures"
)]

use eden_client::maps::compass::GamePos;
use eden_ui::game::Resources;

use compass::{CompassShot, PAGES};
use inset::{INSET_PAGES, InsetShot};
use mission::MissionShot;
use party::{PARTY_PAGES, PartyShot};
use world::{WORLD_PAGE_SPECS, WorldShot};

mod compass;
mod inset;
mod mission;
mod party;
mod world;

/// The camera 30° clockwise of north (`(sin, cos)`).
const TURNED: [f32; 2] = [0.5, 0.866_025_4];

/// Tyria's grid (256 × 288 cells) explored along a band through the zone's
/// rect: reveals at every other cell of its middle rows.
fn synthetic_fog(
    zone: eden_client::maps::world_map::Rect4u,
) -> eden_client::maps::cartography::Cartography {
    let mut fog = eden_client::maps::cartography::Cartography::default();
    fog.init_start([256, 288], 0).expect("dims");
    let (x0, x1) = (zone.x0 / 32, zone.x1 / 32);
    let ym = (zone.y0 + zone.y1) / 64;
    for y in ym.saturating_sub(2)..=ym + 2 {
        for x in (x0..x1.min(x0 + 14)).step_by(2) {
            fog.update([x, y], 1, [zone.x0, zone.y0, zone.x1, zone.y1]);
        }
    }
    fog
}

/// The Cartographer on `mission` with the
/// synthetic fog over its rect, the player on its first playable
/// trapezoid. The bake comes from `EDEN_GAME_DAT`, cached in the temp dir;
/// nothing without the archive.
fn carto_draw(
    mission: u32,
    world_open: bool,
    fog: Option<&eden_client::maps::cartography::Cartography>,
) -> crate::maps_hud::carto::CartoDraw {
    use eden_client::maps::cartography::bake;
    use std::sync::OnceLock;
    static MASKS: OnceLock<Vec<bake::ContinentMasks>> = OnceLock::new();
    let tables = crate::maps_hud::map_tables();
    let Some(dat) = crate::launcher::profile::game_dat() else {
        return crate::maps_hud::carto::CartoDraw::default();
    };
    let Ok(mut archive) = eden_container::legacy::LegacyArchive::open_path(&dat) else {
        return crate::maps_hud::carto::CartoDraw::default();
    };
    let files: std::collections::BTreeMap<u32, u32> =
        eden_pathing::milepath::service::default_map_files()
            .into_iter()
            .map(|(m, f)| (m.0, f))
            .collect();
    let masks = MASKS.get_or_init(|| {
        let cache = std::env::temp_dir().join("eden-carto-shot");
        let key = bake::dat_key(&dat).unwrap_or_default();
        let mut fetch = |id: u32| archive.read_plain(id).ok();
        bake::load_or_bake(&cache, key, || {
            bake::bake(&tables.zones, &files, &mut fetch)
        })
        .0
    });
    let (Some(zone), Some(&file)) = (tables.zone(mission), files.get(&mission)) else {
        return crate::maps_hud::carto::CartoDraw::default();
    };
    let Some(ground) = archive
        .read_plain(file)
        .ok()
        .and_then(|b| bake::map_ground(&b))
    else {
        return crate::maps_hud::carto::CartoDraw::default();
    };
    let play = bake::playable(&ground.path, &ground.gates);
    let Some(start) = play
        .gated
        .iter()
        .min()
        .and_then(|&id| ground.path.trapezoid(id))
    else {
        return crate::maps_hud::carto::CartoDraw::default();
    };
    let (plane, t) = start;
    let at = [
        (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) * 0.25,
        f32::midpoint(t.y_top, t.y_bottom),
    ];
    let band = synthetic_fog(bake::world_map_bounds(zone));
    let fog = fog.unwrap_or(&band);
    let game = ground.rect;
    let mut host = crate::maps_hud::carto::CartoHost::default();
    host.stored.settings.enabled = true;
    host.set_masks(masks.clone());
    host.set_ground(file, ground);
    host.frame(
        Some(fog),
        Some(zone),
        Some(game),
        Some((at, plane)),
        world_open,
    );
    // The second frame scores against the stand cells the first built.
    host.frame(
        Some(fog),
        Some(zone),
        Some(game),
        Some((at, plane)),
        world_open,
    );
    println!(
        "  cartographer: {} fog squares, {} uncoverable, target {:?}",
        host.draw.fog.len(),
        host.draw.uncoverable.len(),
        host.target
    );
    host.draw
}

/// The bridge map's height gradient for a shot page: its style (gradient
/// on, contours on) and the ramp image registered with `res`.
fn bridge_gradient(b: &BridgeMap, res: &mut Resources) -> Option<eden_ui::game::TextureRef> {
    let ground = b.overlay.ground.as_ref()?;
    let step = eden_client::maps::pathing_overlay::ramp::CONTOUR_STEP;
    let (size, rgba) = ground.image(b.overlay.range, Some(step));
    println!("  ramp image {size:?}, heights {:?}", b.overlay.range);
    Some(res.register(size, rgba.into()))
}

/// The gradient's draw style.
const GRADIENT: eden_client::maps::pathing_overlay::draw::DrawStyle<'static> =
    eden_client::maps::pathing_overlay::draw::DrawStyle {
        gradient: true,
        blocked: None,
        fill: eden_client::maps::pathing_overlay::draw::FILL_COLOUR,
        shadow: eden_client::maps::pathing_overlay::draw::SHADOW_COLOUR,
        outline: eden_client::maps::pathing_overlay::draw::OUTLINE_COLOUR,
    };

/// The pathing pages' map: the demo map, whose bridge is path plane 12
/// (`eden_client::agent_ground`'s tests).
const BRIDGE_MAP_FILE: u32 = 214_476;
/// See [`BRIDGE_MAP_FILE`].
const BRIDGE_PLANE: usize = 12;

/// The pathing pages' data: the overlay, the map rect, the mission and the
/// bridge plane's centre.
struct BridgeMap {
    overlay: eden_client::maps::pathing_overlay::PathingOverlay,
    rect: [f32; 4],
    mission: Option<u32>,
    at: GamePos,
}

/// [`BridgeMap`] from the archive; `None` without it.
fn bridge_map() -> Option<BridgeMap> {
    let dat = crate::launcher::profile::game_dat()?;
    let loader = eden_client::map_content::geometry::MapLoader::open_legacy_archive(
        std::path::Path::new(&dat),
    )
    .ok()?;
    let overlay = eden_client::maps::pathing_overlay::PathingOverlay::load(
        loader.asset_source().as_ref(),
        BRIDGE_MAP_FILE,
    )
    .ok()?;
    let rect = loader.pick(BRIDGE_MAP_FILE).ok()?.map_rect();
    let bridge = overlay.planes.get(BRIDGE_PLANE)?;
    let n = bridge.vertices.len().max(1) as f32;
    let (x, y) = bridge
        .vertices
        .iter()
        .fold((0.0, 0.0), |(x, y), v| (x + v[0] / n, y + v[1] / n));
    let mission = eden_pathing::milepath::service::default_map_files()
        .into_iter()
        .find(|&(_, file)| file == BRIDGE_MAP_FILE)
        .map(|(m, _)| m.0);
    println!(
        "pathing pages: map {BRIDGE_MAP_FILE}, mission {mission:?}, bridge at ({x:.0}, {y:.0}); {}",
        overlay.stats.line()
    );
    Some(BridgeMap {
        overlay,
        rect,
        mission,
        at: GamePos { x, y },
    })
}

/// Pages 3–5's client hero-command buttons (**invented**): `heroes` active
/// heroes, the party flag and hero 2's placed, hero 1 being placed.
fn hero_buttons(heroes: usize) -> Vec<eden_client::maps::compass::flags::ButtonCell> {
    use eden_client::maps::compass::flags::{FlagContext, Flagging, NO_POINT, button_cells};
    let agents: Vec<u32> = (1..=u32::try_from(heroes).unwrap_or(0)).collect();
    let mut points = vec![NO_POINT; heroes];
    if let Some(p) = points.get_mut(1) {
        *p = GamePos { x: 900.0, y: 0.0 };
    }
    let ctx = FlagContext {
        map: 1,
        heroes: &agents,
        party: GamePos { x: 0.0, y: 900.0 },
        hero_points: &points,
    };
    let flagging = Flagging {
        mode: 1,
        hover: None,
    };
    button_cells(&flagging, &ctx).to_vec()
}

/// The flag row's states as [`hero_buttons`]' (the party
/// flag and hero 2's placed, hero 1 being placed).
fn shot_row_state(
    b: eden_client::maps::compass::flags::ButtonHit,
) -> eden_ui::game::hero_flags::TileState {
    use eden_client::maps::compass::flags::ButtonHit;
    eden_ui::game::hero_flags::TileState {
        placed: matches!(b, ButtonHit::Flag(0 | 2) | ButtonHit::Cancel),
        placing: b == ButtonHit::Flag(1),
        disabled: false,
    }
}

/// No flag placed (the clear disabled).
fn shot_row_none(
    b: eden_client::maps::compass::flags::ButtonHit,
) -> eden_ui::game::hero_flags::TileState {
    eden_ui::game::hero_flags::TileState {
        disabled: b == eden_client::maps::compass::flags::ButtonHit::Cancel,
        ..eden_ui::game::hero_flags::TileState::default()
    }
}

/// [`BRIDGE_MAP_FILE`]'s mission (`default_map_files`).
const BRIDGE_MISSION: u32 = 429;

#[test]
#[ignore = "EDEN_GAME_DAT; writes PNGs for a visual check"]
fn party_min_shot_cpu() {
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    let dir = std::env::temp_dir().join("eden-maps-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let mut scene = GameScene::open(
        DEMO_SIZE,
        eden_ui::game::UiScaleLevel::Normal,
        PartyShot::build,
    )
    .expect("EDEN_GAME_DAT");
    let mut textures = cpu::Textures::new();
    for (page, name) in PARTY_PAGES.iter().enumerate() {
        scene.shot_page(page);
        let png = cpu::shoot(&mut scene, &mut textures, DEMO_SIZE);
        // The window at the form's top-right (y 250), whole.
        let crop = cpu::top_right(&png, DEMO_SIZE, 320, 540, 2);
        std::fs::write(dir.join(format!("cpu_{name}_x2.png")), crop).expect("write");
    }
}

#[test]
#[ignore = "EDEN_GAME_DAT; writes PNGs for a visual check"]
fn mission_map_shot_cpu() {
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    let dir = std::env::temp_dir().join("eden-maps-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let mut scene = GameScene::open(
        DEMO_SIZE,
        eden_ui::game::UiScaleLevel::Normal,
        MissionShot::build,
    )
    .expect("EDEN_GAME_DAT");
    let mut textures = cpu::Textures::new();
    for (page, name) in [
        "mission_z1",
        "mission_z2",
        "mission_quest_path",
        "mission_real_route",
        "mission_edge",
    ]
    .iter()
    .enumerate()
    {
        scene.shot_page(page);
        let png = cpu::shoot(&mut scene, &mut textures, DEMO_SIZE);
        let crop = cpu::top_left(&png, DEMO_SIZE, 300, 360, 2);
        std::fs::write(dir.join(format!("cpu_{name}_x2.png")), crop).expect("write");
    }
}

#[test]
#[ignore = "EDEN_GAME_DAT; writes PNGs for a visual check"]
fn world_map_shot_cpu() {
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    let dir = std::env::temp_dir().join("eden-maps-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let mut scene = GameScene::open(
        DEMO_SIZE,
        eden_ui::game::UiScaleLevel::Normal,
        WorldShot::build,
    )
    .expect("EDEN_GAME_DAT");
    let mut textures = cpu::Textures::new();
    for (page, spec) in WORLD_PAGE_SPECS.iter().enumerate() {
        scene.shot_page(page);
        let png = cpu::shoot(&mut scene, &mut textures, DEMO_SIZE);
        let name = spec.stem;
        if spec.zoomed_in {
            // The tags around the player, ×2: the labels under their icons.
            let crop = cpu::centre(&png, DEMO_SIZE, 480, 360, 2);
            std::fs::write(dir.join(format!("cpu_{name}_x2.png")), crop).expect("write");
        }
        std::fs::write(dir.join(format!("cpu_{name}.png")), png).expect("write");
    }
}

/// The world map's inset by Sunspear Sanctuary (no GPU):
/// `%TEMP%/eden-maps-shot/cpu_world_inset.png`.
#[test]
#[ignore = "EDEN_GAME_DAT; writes PNGs for a visual check"]
fn world_inset_shot_cpu() {
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    let dir = std::env::temp_dir().join("eden-maps-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let mut scene = GameScene::open(
        DEMO_SIZE,
        eden_ui::game::UiScaleLevel::Normal,
        InsetShot::build,
    )
    .expect("EDEN_GAME_DAT");
    let mut textures = cpu::Textures::new();
    for (page, name) in INSET_PAGES.iter().enumerate() {
        scene.shot_page(page);
        let png = cpu::shoot(&mut scene, &mut textures, DEMO_SIZE);
        std::fs::write(dir.join(format!("cpu_{name}.png")), png).expect("write");
    }
}

/// The inset page through the GPU path (headless): the continent's tiles are a
/// cached layer, which the CPU raster does not composite.
#[test]
#[ignore = "GPU and EDEN_GAME_DAT; writes PNGs for a visual check"]
fn world_inset_shot() {
    let dir = std::env::temp_dir().join("eden-maps-shot");
    let code = crate::ui_shot::run_shot(&dir, "maps_hud test", InsetShot::build);
    assert_eq!(code, std::process::ExitCode::SUCCESS);
}

#[test]
#[ignore = "GPU and EDEN_GAME_DAT; writes PNGs for a visual check"]
fn world_map_shot() {
    let dir = std::env::temp_dir().join("eden-maps-shot");
    let code = crate::ui_shot::run_shot(&dir, "maps_hud test", WorldShot::build);
    assert_eq!(code, std::process::ExitCode::SUCCESS);
}

// The mission map's pages through the GPU path.
#[test]
#[ignore = "GPU and EDEN_GAME_DAT; writes PNGs for a visual check"]
fn mission_map_shot() {
    let dir = std::env::temp_dir().join("eden-maps-shot");
    let code = crate::ui_shot::run_shot(&dir, "maps_hud test", MissionShot::build);
    assert_eq!(code, std::process::ExitCode::SUCCESS);
}

#[test]
#[ignore = "GPU and EDEN_GAME_DAT; writes PNGs for a visual check"]
fn compass_shot() {
    let dir = std::env::temp_dir().join("eden-maps-shot");
    let code = crate::ui_shot::run_shot(&dir, "maps_hud test", CompassShot::build);
    assert_eq!(code, std::process::ExitCode::SUCCESS);
}

/// The same pages through [`cpu::raster`] (no GPU): `%TEMP%/eden-maps-shot/cpu_*.png`.
#[test]
#[ignore = "EDEN_GAME_DAT; writes PNGs for a visual check"]
fn compass_shot_cpu() {
    use crate::ui_demo::{DEMO_SIZE, GameScene};
    let dir = std::env::temp_dir().join("eden-maps-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let mut scene = GameScene::open(
        DEMO_SIZE,
        eden_ui::game::UiScaleLevel::Normal,
        CompassShot::build,
    )
    .expect("EDEN_GAME_DAT");
    let mut textures = cpu::Textures::new();
    for (page, name) in PAGES.iter().enumerate() {
        scene.shot_page(page);
        let png = cpu::shoot(&mut scene, &mut textures, DEMO_SIZE);
        let crop = cpu::top_right(&png, DEMO_SIZE, 250, 250, 3);
        std::fs::write(dir.join(format!("cpu_{name}.png")), png).expect("write");
        std::fs::write(dir.join(format!("cpu_{name}_x3.png")), crop).expect("write");
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    clippy::integer_division,
    reason = "a test raster over the frame's own bounds"
)]
pub(crate) mod cpu;

/// The map windows' shot contents, for the overflow census
/// (`crate::ui_demo::overflow`): the compass, the world map, the mission map
/// and the party window page, each a `Build` over its own pages.
pub(crate) const CENSUS_CONTENTS: [(&str, crate::ui_demo::Build); 4] = [
    ("compass", CompassShot::build),
    ("world_map", WorldShot::build),
    ("mission_map", MissionShot::build),
    ("party", PartyShot::build),
];
