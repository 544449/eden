//! `EDEN_UI_SHOT=<dir>`: the game demo scene offscreen, once per `UiScaleLevel`.
//!
//! ```text
//! EDEN_UI_SHOT=<dir> EDEN_GAME_DAT=<archive> [EDEN_GAME_EXE=<game exe>] eden-cli
//! ```
//!
//! Writes `ui_demo_s{-1,0,1,2,3,4}.png` and beside each a `…_probe.txt`: the
//! `Snapshot` rows. `<dir>` of `1` or empty means `captures/ui/shots/`
//! (gitignored; the PNGs hold decoded game art and never enter the tree).
//!
//! The scene is `ui_demo`'s at 1280x800 over the same clear, with a scripted
//! input: button 1 hovered, button 2 held pressed,
//! button 3 disabled. The doll viewport renders through the same segment path
//! as the window. Each shot waits (at most 2 s) for the client strings it
//! asked for to land, so labels show text rather than blanks; a label whose
//! string failed draws as its id. Without `EDEN_GAME_DAT` it prints `SKIPPED — NOT A PASS`
//! and exits 0, or fails when `EDEN_REQUIRE_GAME_DAT=1`. A level that draws
//! nothing is a failure, not an empty PNG.
//!
//! `EDEN_UI_SHOT_LANGUAGES=<ids>` (comma-separated `language id` slots, or
//! `all` for every populated one) shoots every page once per language,
//! switched as `F8` switches it, into `{page}_l{id}_s{n}.png`. Unset: the
//! current language only, stems unchanged. A slot that is not populated is
//! reported and skipped.
//!
//! `EDEN_UI_SHOT_PAGES=<stems>` (comma-separated page stems, e.g.
//! `hud_target,party`) shoots only those pages, for a slow (software) device.
//! Unset: every page.

pub(crate) use crate::run_env::UI_SHOT_ENV as SHOT_ENV;
pub(crate) use crate::run_env::WORLD_SHOT_ENV;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use eden_client::ui_strings::Language;
use eden_ui::game::inspect::snapshot;
use eden_ui::game::{GameFrame, GameInput, UiScaleLevel};

use crate::epaint_adapter::{UiFrame, UiTextures};
use crate::ui_demo::{Build, DEMO_SIZE, DemoContent, DemoError, GameScene, level_tag, probe_line};

const SHOT_DEFAULT: &str = "captures/ui/shots";
/// The languages to shoot. See the module docs.
const LANGUAGES_ENV: &str = "EDEN_UI_SHOT_LANGUAGES";
/// The pages to shoot. See the module docs.
const PAGES_ENV: &str = "EDEN_UI_SHOT_PAGES";

/// Whether page `name` is shot: `EDEN_UI_SHOT_PAGES` names it, or is unset.
fn page_wanted(name: &str) -> bool {
    std::env::var(PAGES_ENV).map_or(true, |value| {
        value.split(',').map(str::trim).any(|stem| stem == name)
    })
}

/// The languages `value` names out of `populated`, in the order named, and
/// each id that is not a populated slot. `all` names every populated one.
fn parse_languages(value: &str, populated: &[Language]) -> (Vec<Language>, Vec<String>) {
    if value.trim() == "all" {
        return (populated.to_vec(), Vec::new());
    }
    let mut wanted = Vec::new();
    let mut refused = Vec::new();
    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.parse::<u8>().map(Language) {
            Ok(language) if populated.contains(&language) => wanted.push(language),
            _ => refused.push(part.to_string()),
        }
    }
    (wanted, refused)
}

/// The shot's language passes: `[None]` (the current language, plain stems)
/// unless `EDEN_UI_SHOT_LANGUAGES` names some.
fn language_passes(scene: &GameScene) -> Vec<Option<Language>> {
    let Some(value) = std::env::var_os(LANGUAGES_ENV) else {
        return vec![None];
    };
    let (wanted, refused) = parse_languages(&value.to_string_lossy(), &scene.languages());
    for id in refused {
        report(&format_args!(
            "{LANGUAGES_ENV}: {id} is not a populated language; skipped"
        ));
    }
    wanted.into_iter().map(Some).collect()
}

/// The directory `EDEN_UI_SHOT`'s value names.
pub(crate) fn shot_dir(value: &std::ffi::OsStr) -> PathBuf {
    if value.is_empty() || value == "1" {
        PathBuf::from(SHOT_DEFAULT)
    } else {
        PathBuf::from(value)
    }
}

/// Set to `1`, a missing archive fails the shot instead of skipping it.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

fn report(line: &std::fmt::Arguments<'_>) {
    crate::report(&format_args!("ui shot: {line}"));
}

/// A shot that cannot run: `SKIPPED — NOT A PASS` and exit 0, or, with
/// `EDEN_REQUIRE_GAME_DAT=1`, a failure (so a gate that needs the pictures
/// cannot pass without them).
fn announce_skip(reason: &str) -> ExitCode {
    use std::io::Write as _;
    if std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1") {
        report(&format_args!("{REQUIRE_ENV}=1 but {reason}"));
        return ExitCode::FAILURE;
    }
    let _lost = writeln!(std::io::stdout(), "SKIPPED — NOT A PASS: {reason}");
    ExitCode::SUCCESS
}

/// Renders the six shots into `dir`.
pub(crate) fn run_ui_shot(dir: &Path) -> ExitCode {
    run_shot(dir, SHOT_ENV, DemoContent::build)
}

/// `EDEN_UI_SHOT_SIZE=<w>x<h>` (dev): a shot's frame size, so a shot
/// can match a client reference's window; [`DEMO_SIZE`] otherwise.
const SHOT_SIZE_ENV: &str = "EDEN_UI_SHOT_SIZE";

/// `EDEN_UI_SHOT_LAYOUT=<file>` (dev): a saved layout file
/// (`eden_ui::game::LayoutFile`, as the live game keeps per account) applied
/// before the pages, so a shot shows the windows where a player left them.
const SHOT_LAYOUT_ENV: &str = "EDEN_UI_SHOT_LAYOUT";

/// [`SHOT_LAYOUT_ENV`]'s layout; `None` unset, or reported when it does not
/// read or decode.
fn shot_layout() -> Option<eden_ui::game::LayoutFile> {
    let path = std::env::var_os(SHOT_LAYOUT_ENV)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| report(&format_args!("{SHOT_LAYOUT_ENV}: {e}")))
        .ok()?;
    eden_ui::game::LayoutFile::decode(&text)
        .map_err(|e| report(&format_args!("{SHOT_LAYOUT_ENV}: {e}")))
        .ok()
}

/// The shot's frame size ([`SHOT_SIZE_ENV`], else [`DEMO_SIZE`]).
fn shot_size() -> [u32; 2] {
    parse_size(std::env::var(SHOT_SIZE_ENV).ok().as_deref()).unwrap_or(DEMO_SIZE)
}

/// `"<w>x<h>"`, each side `64..=8192`.
fn parse_size(value: Option<&str>) -> Option<[u32; 2]> {
    let (w, h) = value?.trim().split_once('x')?;
    let side = |v: &str| {
        v.trim()
            .parse::<u32>()
            .ok()
            .filter(|v| (64..=8192).contains(v))
    };
    Some([side(w)?, side(h)?])
}

/// Renders the world content's shot pages into `dir`.
pub(crate) fn run_world_ui_shot(dir: &Path) -> ExitCode {
    run_shot(dir, WORLD_SHOT_ENV, crate::world_ui::WorldUi::build)
}

/// Renders every shot page of `build`'s content at the six levels into
/// `dir`. `env` names the variable that asked, for the skip line.
pub(crate) fn run_shot(dir: &Path, env: &str, build: Build) -> ExitCode {
    let mut scene = match GameScene::open(shot_size(), UiScaleLevel::Normal, build) {
        Ok(scene) => scene,
        Err(DemoError::NoArchive) => {
            return announce_skip(&format!(
                "{env} needs EDEN_GAME_DAT (the skins and faces are game art); \
                 nothing was rendered"
            ));
        }
        Err(error) => {
            report(&format_args!("{error}"));
            return ExitCode::FAILURE;
        }
    };
    if let Some(file) = shot_layout() {
        scene.apply(&file);
    }
    match shoot(&mut scene, dir) {
        Ok(written) => {
            report(&format_args!("{written} shots in {}", dir.display()));
            ExitCode::SUCCESS
        }
        Err(error) => {
            report(&format_args!("{error}"));
            ExitCode::FAILURE
        }
    }
}

fn shoot(scene: &mut GameScene, dir: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Colour + depth, as the window: the 3D viewports draw inside the UI pass.
    let mut ui = eden_render::OffscreenUi::headless_with_viewports(shot_size())
        .map_err(|e| e.to_string())?;
    let [vendor, device] = ui.device_ids();
    report(&format_args!("device {vendor:#06x}:{device:#06x}"));
    // The content keeps its scenes' camera state for the run.
    scene.load_viewports(ui.viewports());

    let mut written = 0usize;
    for language in language_passes(scene) {
        // Switched as F8 switches it: the relayout on a language change is
        // part of what the pass shows.
        let tag = language.map_or_else(String::new, |language| {
            scene.set_language(language);
            format!("_l{}", language.0)
        });
        for (page, name) in scene.shot_pages().iter().enumerate() {
            if !page_wanted(name) {
                continue;
            }
            for level in UiScaleLevel::ALL {
                let stem = format!("{name}{tag}_{}", level_tag(level));
                shoot_one(scene, &mut ui, dir, page, level, &stem)?;
                written = written.saturating_add(1);
            }
        }
    }
    Ok(written)
}

/// One shot: page `page` at `level`, written as `{stem}.png` and
/// `{stem}_probe.txt`.
fn shoot_one(
    scene: &mut GameScene,
    ui: &mut eden_render::OffscreenUi,
    dir: &Path,
    page: usize,
    level: UiScaleLevel,
    stem: &str,
) -> Result<(), String> {
    scene.set_level(level);
    script(scene, page);
    let (mut gw, mut textures, mut sounds) = settle(scene);
    // The content's own Interface size (the
    // profile's pref, asked for once while the first shot settles) moved
    // the scene off `level`: that shot was drawn at the pref's level with
    // the page laid at `level`. The level is set again and the page re-laid at
    // it.
    if scene.level() != level {
        scene.set_level(level);
        script(scene, page);
        let (again, more, again_sounds) = settle(scene);
        textures.append(more);
        gw = again;
        sounds = again_sounds;
    }
    // Something sized by a string that was still pending re-lays once it
    // landed (a cold run's first level), then settles again. The re-lay's own
    // sounds are the shot's, not the page's: dropped.
    if scene.shot_strings_landed() {
        let (again, more, _relay_sounds) = settle(scene);
        textures.append(more);
        gw = again;
    }
    // The page's scene changes (a character to load) and the render targets
    // its draw list samples, as the window feeds them once per frame between
    // the draw list and the render.
    scene
        .feed_viewports(ui.viewports(), &gw)
        .map_err(|e| format!("{stem}: {e}"))?;
    if gw.draws.is_empty() && gw.viewports.is_empty() {
        return Err(format!("{stem} drew nothing"));
    }
    let frame = UiFrame::game_then_egui(&gw, &[], 1.0);
    let meshes = frame.meshes();
    let mut pixels = ui
        .render_segments(scene.clear(), &textures.uploads(), &frame.segments(&meshes))
        .map_err(|e| format!("{stem}: {e}"))?;
    for id in textures.frees() {
        ui.free_texture(*id);
    }
    // The window presents opaque; the framebuffer's alpha is whatever opaque
    // texels carried (armour atlases hold 0), not coverage, and a PNG viewer
    // would show it as holes.
    for texel in pixels.as_chunks_mut::<4>().0 {
        if let Some(alpha) = texel.get_mut(3) {
            *alpha = u8::MAX;
        }
    }

    let png = eden_render::png::rgba8_to_png(&pixels, shot_size()).map_err(|e| e.to_string())?;
    let png_path = dir.join(format!("{stem}.png"));
    std::fs::write(&png_path, png).map_err(|e| format!("{}: {e}", png_path.display()))?;
    let probe_path = dir.join(format!("{stem}_probe.txt"));
    std::fs::write(&probe_path, sidecar(scene, &sounds))
        .map_err(|e| format!("{}: {e}", probe_path.display()))?;
    report(&format_args!(
        "{} ({} draws, {} viewports, {} uploads)",
        png_path.display(),
        gw.draws.len(),
        gw.viewports.len(),
        gw.uploads.len()
    ));
    Ok(())
}

/// How long a shot waits for its client strings before it is taken anyway
/// (the labels then draw as their ids, which the PNG shows).
const SETTLE_LIMIT: Duration = Duration::from_secs(2);

/// Frames until every client string the scene asked for has landed, so the
/// shot shows text rather than pending blanks. Every frame's texture work is
/// kept, in order, for the one render, and every frame's UI sounds
/// (nothing plays them; the sidecar lists them).
pub(crate) fn settle(scene: &mut GameScene) -> (GameFrame, UiTextures, Vec<u32>) {
    let deadline = Instant::now().checked_add(SETTLE_LIMIT);
    let mut textures = UiTextures::default();
    let mut sounds = Vec::new();
    loop {
        scene.land_strings();
        // The window's frame order: the content's per-frame hook runs after
        // the strings land (a screen re-places what a landed string resized).
        scene.after_input();
        let mut gw = scene.frame();
        textures.append(UiTextures::from_game_ui(&gw));
        sounds.extend(gw.sounds.drain(..).map(|sound| sound.file_id));
        let late = deadline.is_none_or(|deadline| Instant::now() >= deadline);
        if scene.strings_settled() || late {
            return (gw, textures, sounds);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The scripted input for shot page `page`: the content's own hook, which
/// reads positions from the tree so they follow the scale. The demo's: button
/// 1 hovered, button 2 held pressed, button 3 as built (disabled); the
/// pregame's: the screen.
pub(crate) fn script(scene: &mut GameScene, page: usize) {
    // The previous level's popups and hover are dropped before the hook
    // opens and hovers them again.
    while scene.escape() {}
    scene.input(GameInput::PointerLeft);
    // No press is held here: a capture would stop a hook's move from
    // reaching its button.
    scene.shot_page(page);
    // Names the world page submits through the string service its hook lacks.
    scene.with_content_strings(
        |content: &mut crate::world_ui::WorldUi, tree, res, service| {
            content.shot_names(tree, res, service);
        },
    );
    // A screen the hook switched to is built here, as in the window.
    scene.after_input();
    // Once more, as each frame in the game: a page takes its size above, and
    // its lists follow it (the Titles page on the mobile interface).
    scene.with_content_strings(
        |content: &mut crate::world_ui::WorldUi, tree, res, service| {
            content.shot_names(tree, res, service);
        },
    );
}

/// The `Snapshot` as text: the scale, the UI sounds the frames asked for
/// (file ids), then one row per frame.
fn sidecar(scene: &GameScene, sounds: &[u32]) -> String {
    let shot = snapshot(scene.tree());
    let s = shot.scale;
    let mut out = format!(
        "# level {:?} chrome {} px_per_unit {} font_unit {} screen {}x{} device {}x{}\n",
        s.inputs.level,
        s.chrome,
        s.px_per_unit,
        s.font_unit,
        s.screen[0],
        s.screen[1],
        s.device[0],
        s.device[1]
    );
    out.push_str("# sounds");
    for id in sounds {
        let _ = write!(out, " {id}");
    }
    out.push('\n');
    for row in &shot.rows {
        let _ = writeln!(out, "{}", probe_line(row));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use eden_client::ui_strings::Language;

    use super::{parse_languages, shot_dir};

    /// `EDEN_UI_SHOT_SIZE` takes `<w>x<h>` with each side `64..=8192`, and
    /// nothing else.
    #[test]
    fn the_shot_size_switch_takes_width_by_height_and_nothing_else() {
        assert_eq!(super::parse_size(Some("960x1040")), Some([960, 1040]));
        assert_eq!(super::parse_size(Some(" 1280 x 800 ")), Some([1280, 800]));
        for bad in [
            Some("960"),
            Some("0x800"),
            Some("9000x10"),
            Some("axb"),
            None,
        ] {
            assert_eq!(super::parse_size(bad), None, "{bad:?}");
        }
    }

    /// Named slots in the order named; `all` is every populated one; a slot
    /// that is not populated (or not a number) is refused, not shot.
    #[test]
    fn the_languages_are_the_populated_slots_named() {
        let populated = [Language(0), Language(2), Language(8)];
        assert_eq!(
            parse_languages("8, 0", &populated),
            (vec![Language(8), Language(0)], Vec::new())
        );
        assert_eq!(
            parse_languages("all", &populated),
            (populated.to_vec(), Vec::new())
        );
        assert_eq!(
            parse_languages("0,7,x,", &populated),
            (vec![Language(0)], vec!["7".to_string(), "x".to_string()])
        );
    }

    #[test]
    fn the_default_directory() {
        assert_eq!(shot_dir(OsStr::new("")), PathBuf::from("captures/ui/shots"));
        assert_eq!(
            shot_dir(OsStr::new("1")),
            PathBuf::from("captures/ui/shots")
        );
        assert_eq!(shot_dir(OsStr::new("out")), PathBuf::from("out"));
    }
}
