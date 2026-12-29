//! The environment names and the few constants that more than one part of the
//! program reads, and Android's two folders.

/// The fallback a plant draws in when it has no texture of its own.
///
/// Distinct from `PROP_COLOUR` on purpose: with both under
/// `Subject::Props`, one hue for both would make "is that a crate or a bush"
/// unanswerable in a frame dump.
pub const FOLIAGE_COLOUR: [f32; 3] = [0.34, 0.52, 0.28];

/// Names a retail archive: the only source for a map (the pregame reads it
/// behind Eden's container, `ui_pregame`'s own `EDEN_GAME_DAT`).
///
/// The file service answers with MFT stream 0 and the runtime form is in the
/// directory record's head stream. `eden-client` expands a model's and a
/// skeleton's stream 0 itself; a map's stream 0 it cannot expand, so maps read
/// this archive alone.
///
/// The same variable the retail-gated tests take, so one export serves both.
/// Set it to a **copy** of the install if the game is running: the client holds
/// the archive with a share mode that excludes readers.
pub const GAME_DAT_ENV: &str = "EDEN_GAME_DAT";

/// Cells per textured terrain patch.
///
/// `eden_render::terrain::MAX_TEXTURED_PATCH_CELLS` is 128 and this is half
/// it.
pub const MAP_PATCH_CELLS: u32 = 64;

/// The game's world up, `−Z`.
pub const MAP_GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// The client executable; defaults to the game executable beside [`GAME_DAT_ENV`].
pub const GAME_EXE_ENV: &str = "EDEN_GAME_EXE";

/// The output directory. See `ui_shot`'s module docs.
pub const UI_SHOT_ENV: &str = "EDEN_UI_SHOT";

/// `EDEN_UI_WORLD_SHOT=<dir>`: the world's game content's shot pages
/// (`world_ui::WorldUi`, e.g. the synthetic skillbar) at the six levels.
pub const WORLD_SHOT_ENV: &str = "EDEN_UI_WORLD_SHOT";

/// The shot's output directory (`1` or empty: `captures/ui/shots/`).
pub const PREGAME_SHOT_ENV: &str = "EDEN_UI_PREGAME_SHOT";

/// The output path. See `ingame_shot`'s module docs.
pub const INGAME_SHOT_ENV: &str = "EDEN_UI_INGAME_SHOT";

/// The output path. See `map_shot`'s module docs.
pub const MAP_SHOT_ENV: &str = "EDEN_SHOT";

/// The camera override. See [`parse_camera`].
pub const CAMERA_ENV: &str = "EDEN_CAMERA";
/// The ground-level camera, `x,y`. See [`parse_spawn`].
pub const SPAWN_ENV: &str = "EDEN_SPAWN";
/// `EDEN_WEATHER_FRAME=<n>` (dev): `EDEN_WEATHER`'s
/// condition starts at the `n`-th of `SHOT_FRAMES_ENV`'s frames, not with
/// the shot, so a run sees the weather turn on.
pub const WEATHER_FRAME_ENV: &str = "EDEN_WEATHER_FRAME";

/// `EDEN_CAMERA`: `x,y,z,yaw,pitch,distance`, six finite decimals.
///
/// Returns `(focus, yaw, pitch, distance)` for `Orbit::new`, which does its own
/// range checks; this only refuses what is not six numbers.
///
/// # Errors
///
/// A sentence naming what was wrong, for the caller to report.
pub fn parse_camera(text: &str) -> Result<([f32; 3], f32, f32, f32), String> {
    let values: Vec<f32> = text
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{CAMERA_ENV}: {part:?} is not a finite number"))
        })
        .collect::<Result<_, _>>()?;
    match values.as_slice() {
        &[x, y, z, yaw, pitch, distance] => Ok(([x, y, z], yaw, pitch, distance)),
        _ => Err(format!(
            "{CAMERA_ENV} wants six values x,y,z,yaw,pitch,distance; got {}",
            values.len()
        )),
    }
}

/// `EDEN_SPAWN`: `x,y`, two finite decimals in game world units.
///
/// # Errors
///
/// A sentence naming what was wrong.
pub fn parse_spawn(text: &str) -> Result<(f32, f32), String> {
    let values: Vec<f32> = text
        .split(',')
        .map(|part| part.trim().parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("{SPAWN_ENV} wants two finite numbers x,y; got {text:?}"))?;
    match values.as_slice() {
        &[x, y] => Ok((x, y)),
        _ => Err(format!(
            "{SPAWN_ENV} wants two values x,y; got {}",
            values.len()
        )),
    }
}

/// Android: the shared (external) files folder, set by `android_main`: where
/// the user puts `Gw.dat` and `eden-env.txt` by hand.
#[cfg(target_os = "android")]
static ANDROID_SHARED: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Android: [`ANDROID_SHARED`].
#[cfg(target_os = "android")]
pub fn android_shared_dir() -> Option<&'static std::path::Path> {
    ANDROID_SHARED.get().map(std::path::PathBuf::as_path)
}

/// Android: the app's private files folder, set by `android_main`; the
/// Eden folder there (`launcher::profile::eden_folder`).
#[cfg(target_os = "android")]
static ANDROID_PRIVATE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Android: [`ANDROID_PRIVATE`].
#[cfg(target_os = "android")]
pub fn android_private_dir() -> Option<&'static std::path::Path> {
    ANDROID_PRIVATE.get().map(std::path::PathBuf::as_path)
}

/// `android_main` hands over both folders, before anything reads them.
#[cfg(target_os = "android")]
pub fn set_android_dirs(shared: std::path::PathBuf, private: std::path::PathBuf) {
    let _ = ANDROID_SHARED.set(shared);
    let _ = ANDROID_PRIVATE.set(private);
}
