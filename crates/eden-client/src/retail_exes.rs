//! The retail executables the `#[ignore]` tests read: every game executable in
//! `EDEN_GAME_EXE_DIR`, ordered by the build id each carries. With the variable
//! unset the tests skip (a failure under `EDEN_REQUIRE_GAME_EXE=1`).

#![allow(
    clippy::panic,
    reason = "a test helper: a failed setup read fails the test"
)]

use std::path::PathBuf;

/// One retail executable: its build id (0 when none is read) and path.
pub(crate) struct RetailExe {
    /// The build id the executable carries.
    pub(crate) build: u32,
    /// Where it is.
    pub(crate) path: PathBuf,
}

/// Each game executable in `EDEN_GAME_EXE_DIR`, oldest build first; `None` when the
/// variable is unset (the caller skips). Panics when the directory holds no
/// executable, or under `EDEN_REQUIRE_GAME_EXE=1` with the variable unset.
pub(crate) fn executables() -> Option<Vec<RetailExe>> {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_EXE").is_some_and(|v| v == "1");
    let Some(dir) = std::env::var_os("EDEN_GAME_EXE_DIR") else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_EXE=1 but EDEN_GAME_EXE_DIR is unset"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_EXE_DIR is unset");
        return None;
    };
    let dir = PathBuf::from(dir);
    let mut exes: Vec<RetailExe> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let exe = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("exe"));
            (name.starts_with("Gw") && exe).then_some(path)
        })
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let build = eden_exedata::pe::PeImage::parse(&bytes)
                .ok()
                .and_then(|pe| eden_exedata::idiom::build_id(&pe))
                .map_or(0, |b| b.0);
            RetailExe { build, path }
        })
        .collect();
    exes.sort_by(|a, b| (a.build, &a.path).cmp(&(b.build, &b.path)));
    assert!(!exes.is_empty(), "no Gw*.exe in {}", dir.display());
    Some(exes)
}

/// The seven game-program table readers on the newest build, each timed, as a
/// start-up opens them (a timing: `--ignored --nocapture`).
#[test]
#[ignore = "a timing on the retail executables; set EDEN_GAME_EXE_DIR"]
fn the_seven_table_readers_timed() {
    let Some(exes) = executables() else { return };
    let Some(exe) = exes.last() else { return };
    let path = exe.path.as_path();
    let all = std::time::Instant::now();
    let mut lap = std::time::Instant::now();
    let mut step = |what: &str, ok: bool| {
        eprintln!("{what}: {:?}", lap.elapsed());
        assert!(ok, "{what}");
        lap = std::time::Instant::now();
    };
    step(
        "map tables",
        crate::maps::world_map::tables::MapTables::open(path).is_ok(),
    );
    step(
        "mission names",
        crate::ui_missions::MissionNames::open(path).is_ok(),
    );
    step("skills", crate::skill::SkillData::from_exe(path).is_ok());
    step(
        "pvp catalogue",
        crate::pvp_catalogue::PvpCatalogue::open(path).is_ok(),
    );
    step(
        "formulas",
        crate::vendor::craft::load_formulas(path).is_ok(),
    );
    step(
        "effects",
        crate::agent_model::cast::EffectTable::from_exe(path).is_ok(),
    );
    step(
        "strings' file ids",
        crate::ui_strings::file_id_rows_of(path).is_ok(),
    );
    eprintln!("the seven: {:?}", all.elapsed());
}
