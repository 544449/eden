//! The tables read once per process out of the game program and the game data:
//! the login screen's, the world map's and the skill table.

use std::sync::OnceLock;

use eden_client::maps::world_map::tables::MapTables;
use eden_client::skill::SkillData;
use eden_client::ui_card_mesh::{CardFrameMesh, UiCardMeshError};
use eden_client::ui_missions::{MissionNames, UiMissionsError};

mod early_read;
pub use early_read::FileState;

/// The mission-name table out of the same game executable the art and the
/// strings come from ([`crate::game_exe`]); empty without an archive or when it will
/// not open, and the location line then draws as digits. The WARN carries
/// the error's kind only.
fn mission_names_from(exe: Option<&std::path::Path>) -> MissionNames {
    let Some(exe) = exe else {
        return MissionNames::empty();
    };
    MissionNames::open(exe).unwrap_or_else(|error| {
        let kind = match error {
            UiMissionsError::Exe(_) => "exe",
            UiMissionsError::Shape => "shape",
        };
        tracing::warn!(kind, "pregame ui: no mission names; locations draw as ids");
        MissionNames::empty()
    })
}

/// The login screen's tables out of the game program.
type ExeTables = (MissionNames, CardFrameMesh);

/// [`exe_tables`] being read before they are asked for.
static EARLY_TABLES: early_read::EarlyRead<ExeTables> = early_read::EarlyRead::new();

fn exe_tables_from(exe: Option<&std::path::Path>) -> ExeTables {
    (mission_names_from(exe), card_frame_mesh_from(exe))
}

/// [`mission_names_from`] and [`card_frame_mesh_from`], read once per process: both
/// are constants of the one game executable the run reads ([`crate::game_exe`]), and screens
/// rebuilt after the world read them again (~0.1 s a switch). Retail reads them at startup.
pub fn exe_tables() -> ExeTables {
    static TABLES: std::sync::OnceLock<ExeTables> = std::sync::OnceLock::new();
    TABLES
        .get_or_init(|| {
            // The resolver, so the container's stored copy
            // serves a run with no archive too.
            let exe = crate::game_exe::resolve(crate::profile::game_dat().as_deref());
            (exe.as_deref())
                .and_then(|exe| EARLY_TABLES.take(exe))
                .unwrap_or_else(|| exe_tables_from(exe.as_deref()))
        })
        .clone()
}

/// GWToolbox's `MapPicker` maps, out of [`exe_tables`]' area table, built
/// once per process (the Info, String Decoder and Hotkeys windows share it).
pub fn map_catalog() -> eden_ui::game::widgets::map_picker::MapCatalog {
    static CATALOG: std::sync::OnceLock<eden_ui::game::widgets::map_picker::MapCatalog> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(
        CATALOG.get_or_init(|| eden_ui::game::widgets::map_picker::catalog(&exe_tables().0)),
    )
}

/// The ring's card-frame mesh out of a resolved game executable
/// ([`crate::game_exe`]): `None` (no archive) is empty without a read; an exe
/// that will not open is empty after a WARN that carries the error's kind
/// only. The ring then draws its parametric frame.
pub fn card_frame_mesh_from(exe: Option<&std::path::Path>) -> CardFrameMesh {
    let Some(exe) = exe else {
        return CardFrameMesh::empty();
    };
    CardFrameMesh::open(exe).unwrap_or_else(|error| {
        let kind = match error {
            UiCardMeshError::Exe(_) => "exe",
            UiCardMeshError::Anchor => "anchor",
            UiCardMeshError::Initializer => "initializer",
            UiCardMeshError::Shape => "shape",
        };
        tracing::warn!(
            kind,
            "pregame ui: no card frame mesh; the ring draws its own frame"
        );
        CardFrameMesh::empty()
    })
}

/// Reads [`exe_tables`] on a worker, for the login screen to find.
pub fn start_exe_tables() {
    if let Some(exe) = crate::game_exe::program() {
        EARLY_TABLES.start(&exe, |exe| exe_tables_from(Some(exe)));
    }
}

/// [`start_exe_tables`] from a program the caller names.
pub fn start_exe_tables_from(exe: &std::path::Path) {
    EARLY_TABLES.start(exe, |exe| exe_tables_from(Some(exe)));
}

/// Waits until no early read holds the program, and drops what it read.
pub fn end_exe_tables() {
    EARLY_TABLES.end();
}

/// Whether [`exe_table`] has been read.
pub fn exe_table_ready() -> bool {
    TABLE.get().is_some()
}

/// The exe's world-map tables (the zone table, the compass images), read from the one
/// resolved game program (`crate::game_exe::program`: the archive's, else the container's
/// copy), read once; empty when there is none or they will not read. A live
/// session fetches the program before its first read (`shell::launched_live`).
pub fn map_tables() -> &'static MapTables {
    static TABLES: OnceLock<MapTables> = OnceLock::new();
    TABLES.get_or_init(|| read_map_tables(crate::game_exe::program()))
}

/// The class lists the Codex Arena's skill pool is drawn from, out of the
/// same program, read once and only when a pool is asked for; `None` (logged)
/// when they will not read, and the arena then shows the learned skills.
pub fn sealed_lists() -> Option<&'static eden_client::skillbar::sealed::SealedLists> {
    static LISTS: OnceLock<Option<eden_client::skillbar::sealed::SealedLists>> = OnceLock::new();
    LISTS
        .get_or_init(|| {
            let dat = crate::profile::game_dat();
            table_from(
                dat.as_deref(),
                crate::game_exe::resolve,
                eden_client::skillbar::sealed::lists_from_exe,
            )
            .inspect_err(|why| tracing::warn!("Codex Arena skill lists: {why}"))
            .ok()
        })
        .as_ref()
}

/// The tables in `exe`; empty (logged) with no program or tables that will not read.
fn read_map_tables(exe: Option<std::path::PathBuf>) -> MapTables {
    let Some(exe) = exe else {
        tracing::warn!("compass: no game program; the disc stays black");
        return MapTables::default();
    };
    MapTables::open(&exe).unwrap_or_else(|error| {
        tracing::warn!(%error, "compass: no world-map tables; the disc stays black");
        MapTables::default()
    })
}

/// The forms file (the archive 96337), read once for the world map's info
/// panel; `None` without game data or when it will not read.
pub fn map_forms() -> Option<&'static eden_client::ui_forms::UiForms> {
    static FORMS: OnceLock<Option<eden_client::ui_forms::UiForms>> = OnceLock::new();
    FORMS
        .get_or_init(|| {
            // The container first, the archive behind it.
            let dat = crate::profile::game_dat();
            let source = eden_client::setup::profile::game_source(None, dat.as_deref()).ok()?;
            eden_client::ui_forms::UiForms::open_source(&*source)
                .inspect_err(|error| tracing::warn!(%error, "world map: no forms"))
                .ok()
        })
        .as_ref()
}

/// [`exe_table`]'s table, once per process.
static TABLE: std::sync::OnceLock<Option<SkillData>> = std::sync::OnceLock::new();

/// The skill table of the game executable every exe reader opens
/// (`crate::game_exe::resolve`: `EDEN_GAME_EXE`, beside the archive, else the
/// container's copy Eden keeps, so a run with no game install has it too),
/// read once per process; `None` without it, logged once with why. Its first caller reads it (~90 ms release,
/// ~120 ms debug): `skill_feed::warm_exe_table`'s thread, started by the map load, so
/// the world UI's first frame does not. A frame that
/// asks while that thread reads waits for the rest; in the window it never
/// does, as the world UI opens only on a finished load.
pub fn exe_table() -> Option<SkillData> {
    TABLE
        .get_or_init(|| {
            let dat = crate::profile::game_dat();
            let read = table_from(dat.as_deref(), crate::game_exe::resolve, |exe| {
                SkillData::from_exe(exe).map_err(|e| e.to_string())
            });
            read.inspect_err(|why| {
                tracing::warn!("skill table: {why}; the Skills window lists no skills");
            })
            .ok()
        })
        .clone()
}

/// The table `read` takes from the exe `resolve` names for `dat` (asked
/// with no archive too: the container's copy), or why there is none.
pub fn table_from<T>(
    dat: Option<&std::path::Path>,
    resolve: impl FnOnce(Option<&std::path::Path>) -> Option<std::path::PathBuf>,
    read: impl FnOnce(&std::path::Path) -> Result<T, String>,
) -> Result<T, String> {
    let exe = resolve(dat).ok_or_else(|| {
        "no Gw.exe (none set, none beside the Gw.dat, none in the container)".to_owned()
    })?;
    read(&exe).map_err(|error| format!("{} unreadable: {error}", exe.display()))
}
