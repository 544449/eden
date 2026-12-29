//! `EDEN_UI_INGAME_SHOT=<png>` beside `EDEN_MAP`: one picture of the game as
//! it is played — a real map frame (`EDEN_SHOT`'s, `crate::map_shot`) with
//! the world's game layer over it, every in-game window open at once at its
//! default place (`crate::world_ui::ingame`): skillbar, party window, target
//! bar and skill monitor, effect and upkeep monitors, experience bar and
//! clock, mission panels, quest log, weapon bar, Bundle button, chat, the
//! Inventory Bags window, the Inventory dialog with its doll, the compass and
//! the mission map (`crate::maps_hud`), and the agents' name tags. A dev tool.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> EDEN_MAP=<file id> EDEN_UI_INGAME_SHOT=<out.png> \
//!     [EDEN_CAMERA=…] [EDEN_SHOT_SIZE=WxH] [EDEN_AGENTS=1] eden-cli
//! ```
//!
//! The camera and size variables are `EDEN_SHOT`'s. With `EDEN_AGENTS` the
//! synthetic set walks the map, and the name tags and the compass dots follow
//! it (`crate::agent_view::selection::tag_view`). Writes `<out>.png` and beside it
//! `<out>_options.png`: the same frame with the Options window (General) open,
//! and `<out>.probe.txt` / `<out>_options.probe.txt`: the tree's rows (where
//! each frame is, device pixels). The world map is not shown, unless
//! `EDEN_UI_INGAME_WORLDMAP=1`: then it opens instead of the mission map,
//! every location unlocked by an invented `148`, its fade run to the end. The UI scale is
//! the default (`Normal`), whatever Interface size the saved prefs hold, unless
//! `EDEN_UI_INGAME_LEVEL` names one (`4`: the largest). `EDEN_UI_INGAME_TAG_EDGE=1`
//! puts the pointer on a name tag's left edge and reports its hover. The
//! quest log, the mission map, the Inventory dialog and the Bags window are
//! moved off the top-left corner, which they share with the experience bar
//! and the mission progress panel by default.
//!
//! `EDEN_UI_INGAME_DISTRICT=1` makes the instance an outpost district (an
//! invented `409`, home territory and counts) so the HUD's `District`
//! window shows; `=open` opens its list too, `=dialog` picks its "more
//! options" entry (the district dialog), `=confirm` its first district (the
//! travel confirm).
//!
//! `EDEN_UI_INGAME_STARTMENU=1` clicks the Start menu's button (the menu
//! opens) and hovers its second row; `EDEN_UI_INGAME_EFFECT_TIP=1` moves the
//! effect monitor right of the screen's centre and hovers its first icon, so
//! its skill tip shows. `EDEN_UI_INGAME_MONITORS=left` (`=right`) moves the
//! effect and upkeep monitors into that half of the screen, over the other
//! windows.
//!
//! `EDEN_UI_INGAME_TARGET_ITEMS=1` shows the Target Info window over a
//! made-up player's equipment (`WorldUi::target_info_shot_frame`); the
//! second picture, with no Options window, has its "Advanced" open.
//!
//! `EDEN_UI_INGAME_MISSION=<mission id>` is the mission the compass terrain and
//! the mission map window are given; default 10, the mission map shot page's —
//! **invented**: offline no mission is known for a map file id, so the disc and
//! the window show that mission, not `EDEN_MAP`'s.
//!
//! The map frame is drawn under the UI as the UI pass's first mesh: a
//! full-frame opaque quad sampling the map's pixels at their texel centres,
//! so it is the map shot's image unchanged.
//!
//! **Invented**: every window's view is a shot page's (`hud::shot`'s module
//! docs); no session feeds them. With `EDEN_UI_INGAME_FLAGS=1` (`=row`: Eden's
//! flag row, not the compass buttons) the
//! instance is explorable (the instance type is 1) and four heroes, three
//! placed flags and a local compass stroke are seeded about the player
//! (`MapsHud::seed_shot_heroes`), so the compass's hero-command buttons, the
//! flags and the pen show. Not drawn: the agents' character-bar health
//! bars (`crate::map_shot::markers` is not wired into a frame yet).
//!
//! Eden-original; no reference-project provenance.

pub(crate) use crate::run_env::INGAME_SHOT_ENV as SHOT_ENV;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use eden_render::OffscreenUi;
use eden_ui::game::{GameFrame, GameInput, UiScaleLevel};

use crate::epaint_adapter::{UiFrame, UiTextures};
use crate::maps_hud::MapsHud;
use crate::ui_demo::GameScene;
use crate::world_ui::{TagView, WorldUi};

/// How long a picture waits for its client strings.
const SETTLE_LIMIT: Duration = Duration::from_secs(3);

/// What the game layer is fed besides itself: the map's agents and rect.
struct World {
    view: Option<TagView>,
    map_rect: Option<[f32; 4]>,
    /// Texture work of frames run before the next picture ([`tag_edge`]).
    carried: UiTextures,
    /// [`TARGET_ITEMS_ENV`]: the window's "Advanced" is open.
    target_items: Option<bool>,
}

/// `EDEN_MAP` + `EDEN_UI_INGAME_SHOT`: the two pictures, then exit.
pub(crate) fn run(file_id: u32, path: &Path) -> ExitCode {
    crate::report(&format_args!(
        "{}={file_id} {SHOT_ENV}={}: one in-game frame, no window",
        crate::MAP_ENV,
        path.display()
    ));
    crate::headless_picture::run(|| {
        crate::map_shot::shoot::ShotRequest::from_env()
            .and_then(|request| shoot(file_id, path, &request))
    })
}

/// The mission the map surfaces are given. See the module docs.
pub(crate) const MISSION_ENV: &str = "EDEN_UI_INGAME_MISSION";
/// Seeds the compass's flags and pen (module docs).
const FLAGS_ENV: &str = "EDEN_UI_INGAME_FLAGS";
/// Seeds an NPC dialog (`WorldUi::seed_shot_npc`, invented content).
const NPC_ENV: &str = "EDEN_UI_INGAME_NPC";
/// Opens the guild window on an invented table through the live path
/// (`WorldUi::seed_shot_guild`); the value is the page index.
const GUILD_ENV: &str = "EDEN_UI_INGAME_GUILD";
/// Seeds a merchant (`WorldUi::seed_shot_vendor`, invented stock).
const VENDOR_ENV: &str = "EDEN_UI_INGAME_VENDOR";
/// Opens the world map over the windows, every location unlocked (an
/// invented `148 MissionBitsInit`): its location tags through the live path.
/// A path to a file instead of `1`: that file's hex is a `148` payload
/// ([`mission_bits_payload`]), whose bits are used.
const WORLD_MAP_ENV: &str = "EDEN_UI_INGAME_WORLDMAP";

/// Selects the drawn agent nearest the viewpoint (not the own one), so the
/// compass draws its target ring and the tags their selection (with
/// `EDEN_AGENTS`).
const TARGET_ENV: &str = "EDEN_UI_INGAME_TARGET";
/// The Target Info window over a made-up player's equipment (module docs).
const TARGET_ITEMS_ENV: &str = "EDEN_UI_INGAME_TARGET_ITEMS";

/// [`TARGET_ENV`]'s pick.
fn select_nearest(world: &mut World) {
    let Some(view) = world.view.as_mut() else {
        return;
    };
    let at = view.viewpoint.unwrap_or_default();
    let own = view.own;
    let d2 = |p: [f32; 3]| (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2);
    let nearest = view
        .agents
        .iter_mut()
        .filter(|a| Some(a.id) != own && d2(a.position) > 1.0)
        .min_by(|a, b| d2(a.position).total_cmp(&d2(b.position)));
    if let Some(a) = nearest {
        a.selected = true;
    }
}

/// `EDEN_UI_INGAME_TAG_EDGE=1` (with `EDEN_AGENTS`): the pointer one pixel
/// inside the left edge of the first drawn name tag, its hover read through
/// the live path (`WorldUi::tag_under`) and given to the agent as the agent
/// view's tag hover does; the result is reported.
const TAG_EDGE_ENV: &str = "EDEN_UI_INGAME_TAG_EDGE";

/// `EDEN_UI_INGAME_LEVEL=<-1..4>`: the Interface size the picture is taken
/// at, in place of `Normal`.
const LEVEL_ENV: &str = "EDEN_UI_INGAME_LEVEL";

/// [`LEVEL_ENV`]'s level; `Normal` unset or unknown.
fn shot_level() -> UiScaleLevel {
    std::env::var(LEVEL_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .and_then(|n| UiScaleLevel::ALL.into_iter().find(|l| *l as i32 == n))
        .unwrap_or(UiScaleLevel::Normal)
}

/// [`TAG_EDGE_ENV`]'s step.
fn tag_edge(scene: &mut GameScene, maps: &mut MapsHud, world: &mut World) {
    let (_, textures) = settle(scene, maps, world);
    world.carried.append(textures);
    let ids: Vec<u32> = world
        .view
        .as_ref()
        .map_or_default(|v| v.agents.iter().map(|a| a.id).collect());
    let edge = scene
        .with_content_strings(|content: &mut WorldUi, tree, _, _| {
            ids.iter().find_map(|&id| {
                let frame = content.names().frame(id).filter(|&f| tree.shown(f))?;
                let r = tree.scale().to_device(tree.rect(frame)?);
                Some((id, r, [r.x + 1.0, r.y + r.h * 0.5]))
            })
        })
        .flatten();
    let Some((id, rect, at)) = edge else {
        let tags = scene
            .with_content_strings(|content: &mut WorldUi, _, _, _| content.names().len())
            .unwrap_or_default();
        crate::report(&format_args!(
            "{TAG_EDGE_ENV}: no drawn tag ({tags} tags, {} agents)",
            ids.len()
        ));
        return;
    };
    scene.input(GameInput::PointerMoved(at));
    let (under, hovered) = scene
        .with_content_strings(|content: &mut WorldUi, tree, _, _| {
            (content.tag_under(tree), tree.hovered())
        })
        .unwrap_or_default();
    crate::report(&format_args!(
        "{TAG_EDGE_ENV}: agent {id}'s tag {rect:?}, pointer {at:?}: tag hover {under:?} \
         (tree hover {hovered:?})"
    ));
    if let (Some(hovered), Some(view)) = (under, world.view.as_mut()) {
        for agent in &mut view.agents {
            agent.hovered = agent.id == hovered;
        }
    }
}

/// A `148 MissionBitsInit` payload in hex (the opcode first): five arrays, each
/// a `u16` count and that many `u32`s.
fn mission_bits_payload(hex: &str) -> Option<[Vec<u32>; 5]> {
    let hex = hex.trim();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i.saturating_add(2))?, 16).ok())
        .collect::<Option<_>>()?;
    let mut at = 2usize;
    let mut arrays: [Vec<u32>; 5] = Default::default();
    for slot in &mut arrays {
        let end = at.saturating_add(2);
        let n = u16::from_le_bytes(bytes.get(at..end)?.try_into().ok()?);
        at = end;
        for _ in 0..n {
            let end = at.saturating_add(4);
            slot.push(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?));
            at = end;
        }
    }
    Some(arrays)
}
/// The mission map shot page's mission (`whole_tests::maps_hud_shot`), invented.
const DEFAULT_MISSION: u32 = 10;
/// `1`: the HUD's `District` window, `open`: with its list open. The
/// instance is an outpost district 2 of Europe/English (an invented `409`),
/// the home territory Europe, and the counts an invented `AtoC 26`: English
/// 3 districts, French 1, German 2 (`crate::maps_hud::district`).
const DISTRICT_ENV: &str = "EDEN_UI_INGAME_DISTRICT";
/// The district shot's territory (Europe).
const SHOT_TERRITORY: i32 = 2;
/// The district shot's district.
const SHOT_DISTRICT: u32 = 2;
/// The district shot's counts by language (invented).
const SHOT_COUNTS: [u32; 11] = [3, 0, 1, 2, 0, 0, 0, 0, 0, 0, 0];

/// Presses the Start menu's button (the menu opens) and hovers a row.
const START_MENU_ENV: &str = "EDEN_UI_INGAME_STARTMENU";
/// The row the Start menu shot hovers, from the top.
const SHOT_MENU_ROW: u8 = 1;
/// Hovers the effect monitor's first icon: its tip shows.
const EFFECT_TIP_ENV: &str = "EDEN_UI_INGAME_EFFECT_TIP";

/// Where the effect tip shot moves the effect monitor's top-left, as
/// fractions of the screen: off the mission map, and right of the centre,
/// so its first icon's tip (the client's placement: away from the nearer
/// screen corner's icon edge) opens on screen.
const EFFECTS_AT: [f32; 2] = [0.45, 0.3];

/// `left` / `right`: both monitors moved into that half of the screen and
/// raised over the other windows, to show which edge their icons grow from.
const MONITORS_ENV: &str = "EDEN_UI_INGAME_MONITORS";

/// Moves the effect monitor and the upkeep monitor to the screen's left
/// (`right` false) or right half, 2% in from the edge, and raises them.
fn move_monitors(tree: &mut eden_ui::game::Tree, right: bool) {
    use eden_ui::game::layout::{FramePosition, frame_flags};
    let root = tree.root();
    let Some(screen) = tree.rect(root) else {
        return;
    };
    let margin = screen.w * 0.02;
    for (name, y) in [("Effects", 0.3), ("SkillUpkeep", 0.72)] {
        let Some(frame) = tree.find_child_by_name(root, name) else {
            continue;
        };
        let Some(r) = tree.rect(frame) else {
            continue;
        };
        let x = if right {
            screen.w - r.w - margin
        } else {
            margin
        };
        let at = eden_ui::game::Rect::new(x, screen.h * y, r.w, r.h);
        let anchor = frame_flags::LEFT | frame_flags::TOP;
        tree.set_position(
            frame,
            FramePosition::from_rect(at, [screen.w, screen.h], anchor),
        );
        tree.raise_top_level(frame);
        if name == "SkillUpkeep" {
            eden_ui::game::upkeep::UpkeepUi { frame }.relayout(tree);
        }
    }
}

/// Moves the effect monitor to [`EFFECTS_AT`] (shot setup).
fn move_effects(tree: &mut eden_ui::game::Tree) {
    use eden_ui::game::layout::{FramePosition, frame_flags};
    let root = tree.root();
    let (Some(screen), Some(frame)) = (tree.rect(root), tree.find_child_by_name(root, "Effects"))
    else {
        return;
    };
    let Some(rect) = tree.rect(frame) else {
        return;
    };
    let [fx, fy] = EFFECTS_AT;
    let at = eden_ui::game::Rect::new(screen.w * fx, screen.h * fy, rect.w, rect.h);
    let anchor = frame_flags::LEFT | frame_flags::TOP;
    tree.set_position(
        frame,
        FramePosition::from_rect(at, [screen.w, screen.h], anchor),
    );
}

/// The Start menu shot: a click on the button through the tree (the menu
/// opens as a press does), then the pointer on [`SHOT_MENU_ROW`].
fn open_start_menu(scene: &mut GameScene) {
    // The button is made by an after-input.
    scene.after_input();
    let Some(p) = scene
        .with_content_strings(|c: &mut WorldUi, tree, _, _| c.start_menu_button_point(tree))
        .flatten()
    else {
        return;
    };
    for pressed in [true, false] {
        scene.input(GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
    }
    scene.after_input();
    if let Some(row) = scene
        .with_content_strings(|c: &mut WorldUi, tree, _, _| {
            c.start_menu_row_point(tree, SHOT_MENU_ROW)
        })
        .flatten()
    {
        scene.input(GameInput::PointerMoved(row));
    }
}

/// `EDEN_UI_INGAME_MISSION`, else [`DEFAULT_MISSION`].
fn mission() -> u32 {
    std::env::var(MISSION_ENV)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(DEFAULT_MISSION)
}

/// The windows the shot moves, and where their top-left goes, as fractions
/// of the screen: all four open at the top left by default, over the
/// experience bar and the mission progress panel and over each other.
const MOVED: [(&str, [f32; 2]); 4] = [
    ("Quest", [0.146, 0.213]),
    ("MapWindow", [0.004, 0.49]),
    ("InvAggregate", [0.47, 0.36]),
    ("Inventory", [0.599, 0.36]),
];

/// Moves [`MOVED`]'s windows so that none hides another (shot setup; their
/// default places are unchanged).
fn clear_top_left(tree: &mut eden_ui::game::Tree) {
    use eden_ui::game::layout::{FramePosition, frame_flags};
    let root = tree.root();
    let Some(screen) = tree.rect(root) else {
        return;
    };
    for (name, [fx, fy]) in MOVED {
        let Some(frame) = tree.find_child_by_name(root, name) else {
            continue;
        };
        let Some(rect) = tree.rect(frame) else {
            continue;
        };
        // An anchored placement, as the windows' own: a bare rect would be
        // re-resolved from the old anchor (the mission map's) on relayout.
        let at = eden_ui::game::Rect::new(screen.w * fx, screen.h * fy, rect.w, rect.h);
        let anchor = frame_flags::LEFT | frame_flags::TOP;
        tree.set_position(
            frame,
            FramePosition::from_rect(at, [screen.w, screen.h], anchor),
        );
    }
}

/// `<stem>_options.png` beside `path`.
fn options_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map_or_else(|| "ingame".to_owned(), |s| s.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}_options.png"))
}

#[allow(clippy::too_many_lines, reason = "one shot's setup sequence")]
fn shoot(
    file_id: u32,
    path: &Path,
    request: &crate::map_shot::shoot::ShotRequest,
) -> Result<(), String> {
    let extent = request.extent;
    let (pixels, mut world) = map_frame(file_id, request)?;
    if std::env::var_os(TARGET_ENV).is_some() {
        select_nearest(&mut world);
    }
    let map = Backdrop {
        extent,
        pixels: &pixels,
    };
    let mut scene = GameScene::open(extent, shot_level(), WorldUi::build)
        .map_err(|error| format!("the game layer will not open: {error}"))?;
    let mut ui = OffscreenUi::headless_with_viewports(extent).map_err(|e| e.to_string())?;
    scene.load_viewports(ui.viewports());
    // The Options model's saved Interface size is applied by the first
    // after-input; the picture is taken at the default level all the same,
    // and the windows are placed after it, at their final scale.
    scene.after_input();
    scene.set_level(shot_level());
    let mut maps = MapsHud::default();
    let flags = std::env::var_os(FLAGS_ENV).is_some();
    maps.set_mission(
        Some(mission()),
        flags.then_some(eden_client::instance::EXPLORABLE),
    );
    let (view, map_rect) = (world.view.as_ref(), world.map_rect);
    if flags {
        // `EDEN_UI_INGAME_FLAGS=7`: seven heroes.
        let heroes = if std::env::var(FLAGS_ENV).is_ok_and(|v| v == "7") {
            7
        } else {
            4
        };
        // `EdenPref::HeroFlagNumbers`' default (the shot's maps prefs are
        // the defaults of `MapPrefs`, not the Options model's).
        maps.prefs.hero_numbers = true;
        maps.seed_shot_heroes(
            view.and_then(|v| v.viewpoint).map(|[x, y, _]| [x, y]),
            heroes,
        );
        // `EDEN_UI_INGAME_FLAGS=row`: Eden's flag row under the compass.
        if std::env::var(FLAGS_ENV).is_ok_and(|v| v == "row") {
            maps.prefs.flag_layout = eden_client::maps::compass::flags::FlagLayout::Row;
        }
    }
    let npc = std::env::var_os(NPC_ENV).is_some();
    let vendor = std::env::var_os(VENDOR_ENV).is_some();
    let district = std::env::var(DISTRICT_ENV).ok();
    if district.is_some() {
        maps.set_mission(Some(mission()), Some(eden_client::instance::OUTPOST));
        maps.pump(vec![eden_link::game::MapMessage::InstanceInfo {
            mission: u16::try_from(mission()).unwrap_or(u16::MAX),
            map: 0,
            district: SHOT_DISTRICT,
            language: 0,
            observer: 0,
            tail: None,
        }]);
        maps.set_territories(SHOT_TERRITORY, SHOT_TERRITORY);
        maps.district
            .seed_counts(mission(), SHOT_TERRITORY, SHOT_COUNTS);
    }
    let open_district = district.as_deref() == Some("open");
    let district_shot = district.is_some();
    let world_map = std::env::var_os(WORLD_MAP_ENV).is_some();
    if world_map {
        // A file: a `148` payload (hex) instead of all unlocked.
        let arrays = std::env::var_os(WORLD_MAP_ENV)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|hex| mission_bits_payload(&hex))
            .unwrap_or_else(|| {
                [
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    vec![u32::MAX; 32],
                ]
            });
        maps.pump(vec![eden_link::game::MapMessage::MissionBits { arrays }]);
    }
    let guild_page = std::env::var(GUILD_ENV)
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let windows = scene.with_content_strings(|content: &mut WorldUi, tree, res, service| {
        let windows = content.open_ingame(tree, res);
        if npc {
            content.seed_shot_npc(tree, service);
        }
        if vendor {
            content.seed_shot_vendor(tree, service);
        }
        if let Some(page) = guild_page {
            content.seed_shot_guild(tree, service, page);
        }
        maps.frame(tree, res, service, view, map_rect);
        if world_map {
            maps.toggle_world_map(tree, view, map_rect);
        } else if !district_shot && guild_page.is_none() {
            // The district shot leaves the top left to the `District` window,
            // the guild shot the screen to the guild window.
            maps.toggle_mission_map(tree, view, map_rect);
        }
        clear_top_left(tree);
        if open_district {
            maps.district.open_hud_list();
        }
        if district.as_deref() == Some("dialog") {
            // The HUD window exists after a frame.
            maps.frame(tree, res, service, view, map_rect);
            maps.district.open_hud_dialog(tree);
        }
        if district.as_deref() == Some("confirm") {
            maps.frame(tree, res, service, view, map_rect);
            maps.district.open_hud_confirm(tree);
        }
        windows
    });
    // The world map's fade-in (0.3 s) run to its end.
    if world_map {
        scene.tick(1.0);
    }
    // No hover: the pages that hovered for a tooltip are let go.
    scene.input(GameInput::PointerLeft);
    if std::env::var_os(START_MENU_ENV).is_some() {
        open_start_menu(&mut scene);
    } else if std::env::var_os(EFFECT_TIP_ENV).is_some()
        && let Some(p) = scene
            .with_content_strings(|c: &mut WorldUi, tree, _, _| {
                move_effects(tree);
                c.effect_tip_point(tree)
            })
            .flatten()
    {
        scene.input(GameInput::PointerMoved(p));
    } else if std::env::var_os(TAG_EDGE_ENV).is_some() {
        tag_edge(&mut scene, &mut maps, &mut world);
    } else if let Ok(side) = std::env::var(MONITORS_ENV) {
        let right = side.trim() == "right";
        scene.with_content_strings(|_: &mut WorldUi, tree, _, _| move_monitors(tree, right));
    }
    world.target_items = std::env::var_os(TARGET_ITEMS_ENV).map(|_| false);
    picture(&mut scene, &mut ui, &mut maps, &mut world, &map, path)?;
    if let Some(raw) = world.target_items.as_mut() {
        *raw = true;
    } else {
        scene.with_content_strings(|content: &mut WorldUi, tree, _, _| {
            content.open_ingame_options(tree);
        });
    }
    picture(
        &mut scene,
        &mut ui,
        &mut maps,
        &mut world,
        &map,
        &options_path(path),
    )?;
    drop(windows);
    Ok(())
}

/// The map frame as `EDEN_SHOT` renders it (`crate::map_shot::shoot::shoot_map`'s steps,
/// without its walk), opaque, and the agents' view it was drawn with.
fn map_frame(
    file_id: u32,
    request: &crate::map_shot::shoot::ShotRequest,
) -> Result<(Vec<u8>, World), String> {
    let (Some(loader), Some(surfaces), Some(foliage)) = (
        crate::map_load::loaders::map_loader(),
        crate::map_load::loaders::surface_loader(),
        crate::map_load::loaders::foliage_loader(crate::ui_flow::live::live_permit),
    ) else {
        return Err("no asset chain; see above".to_owned());
    };
    crate::skill_feed::warm_exe_table();
    let content = crate::map_load::content::load_map_content(
        file_id,
        &loader,
        &surfaces,
        &foliage,
        request.spawn,
    )
    .ok_or_else(|| format!("map {file_id} would not load; see above"))?;
    let extent = request.extent;
    let (orbit, fov_y) = request.orbit(content.bounds, content.spawn)?;
    let viewport =
        crate::map_controls::viewport_at(extent, fov_y).map_err(|error| error.to_string())?;
    let fail = |error: eden_render::RenderError| crate::map_frame::error_chain(&error);
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        extent,
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .map_err(fail)?;
    let mut clock = crate::map_load::clock::MapClock::new();
    // `EDEN_WEATHER` (`crate::map_weather::shot_weather`).
    if let Some(weather) = crate::map_weather::shot_weather() {
        clock.weather = weather;
    }
    // `EDEN_DAY_NIGHT` (`crate::day_clock::shot_day`).
    if let Some((day, lights)) = crate::day_clock::shot_day() {
        clock.day = day;
        clock.lights.set(lights);
    }
    crate::day_shadows::fit_shot(&mut shot, &clock.day).map_err(fail)?;
    crate::upload_map(&content, &mut shot, &mut clock).map_err(fail)?;
    crate::load_clock::prepare_scene(file_id, &mut shot).map_err(fail)?;
    let held = crate::prop_clock::shot_time()?;
    crate::agent_view::hold(&mut clock, &content, held);
    crate::aim_map(&content, &orbit, &viewport, &mut clock, &mut shot);
    let finish = clock.day.finish(&clock.weather.applied());
    eden_render::WorldFrame::set_day_finish(&mut shot, finish);
    let clear = crate::map_frame::clear_colour(content.sky.as_ref());
    let began = Instant::now();
    let pixels = shot.render(clear).map_err(fail)?;
    crate::load_clock::report_since(&format!("map {file_id}: frame"), began);
    let world = World {
        view: crate::agent_view::selection::tag_view(Some(&content)),
        map_rect: crate::agent_view::api::map_rect(Some(&content)),
        carried: UiTextures::default(),
        target_items: None,
    };
    crate::report(&format_args!(
        "map {file_id}: {} agents in view",
        world.view.as_ref().map_or(0, |v| v.agents.len())
    ));
    Ok((crate::map_shot::opaque(pixels), world))
}

/// Frames until the strings the layer asked for landed (at most
/// [`SETTLE_LIMIT`]), each frame's name tags and map surfaces fed as the
/// viewer's world draw feeds them; the last frame and every frame's texture
/// work, in order.
fn settle(scene: &mut GameScene, maps: &mut MapsHud, world: &World) -> (GameFrame, UiTextures) {
    let deadline = Instant::now().checked_add(SETTLE_LIMIT);
    let mut textures = UiTextures::default();
    loop {
        scene.land_strings();
        scene.after_input();
        let (view, map_rect) = (world.view.as_ref(), world.map_rect);
        scene.with_content_strings(|content: &mut WorldUi, tree, res, service| {
            content.frame(tree, res, service, view);
            content.end_effect_pops(tree);
            maps.frame(tree, res, service, view, map_rect);
            // The mission map window re-places itself each frame.
            clear_top_left(tree);
            if let Some(raw) = world.target_items {
                content.target_info_shot_frame(tree, res, service, raw);
            }
        });
        let gw = scene.frame();
        textures.append(UiTextures::from_game_ui(&gw));
        let late = deadline.is_none_or(|deadline| Instant::now() >= deadline);
        if scene.strings_settled() || late {
            return (gw, textures);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// One map frame of `extent` pixels, under every picture.
struct Backdrop<'a> {
    extent: [u32; 2],
    pixels: &'a [u8],
}

/// One picture: the layer settled, the map under it, written to `path`.
#[allow(clippy::format_collect, reason = "a one-off probe file")]
fn picture(
    scene: &mut GameScene,
    ui: &mut OffscreenUi,
    maps: &mut MapsHud,
    world: &mut World,
    map: &Backdrop<'_>,
    path: &Path,
) -> Result<(), String> {
    let extent = map.extent;
    let mut textures = std::mem::take(&mut world.carried);
    let (mut gw, settled) = settle(scene, maps, world);
    textures.append(settled);
    if scene.shot_strings_landed() {
        let (again, more) = settle(scene, maps, world);
        textures.append(more);
        gw = again;
    }
    scene
        .feed_viewports(ui.viewports(), &gw)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let frame = UiFrame::game_then_egui(&gw, &[], 1.0);
    let meshes = frame.meshes();
    let segments = frame.segments(&meshes);
    let under = Some((map.pixels, extent));
    let pixels = crate::headless_picture::render(ui, scene.clear(), under, segments, &textures)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    crate::headless_picture::write_png(path, pixels, extent)?;
    // Hero 5's numbered cursor beside it (the OS draws
    // the cursor, so the picture cannot show it).
    if std::env::var(FLAGS_ENV).is_ok_and(|v| v == "7") {
        let mut out = egui::PlatformOutput::default();
        scene.apply_cursor(eden_ui::game::CursorKind::HeroFlag { number: 5 }, &mut out);
        if let Some(img) = out.cursor_image {
            let [w, h] = img.size.map(u32::from);
            let cursor =
                eden_render::png::rgba8_to_png(&img.rgba, [w, h]).map_err(|e| e.to_string())?;
            let at = path.with_extension("cursor5.png");
            std::fs::write(&at, &cursor).map_err(|e| format!("{}: {e}", at.display()))?;
        }
    }
    // The tree's rows beside it (`EDEN_UI_SHOT`'s `_probe.txt` rows), to
    // find a window the picture does not show.
    let probe = path.with_extension("probe.txt");
    let rows: String = eden_ui::game::inspect::snapshot(scene.tree())
        .rows
        .iter()
        .map(|row| format!("{}\n", crate::ui_demo::probe_line(row)))
        .collect();
    std::fs::write(&probe, rows).map_err(|e| format!("{}: {e}", probe.display()))?;
    crate::report(&format_args!(
        "wrote {} ({} draws, {} viewports)",
        path.display(),
        gw.draws.len(),
        gw.viewports.len()
    ));
    Ok(())
}
