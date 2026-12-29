//! The retail executables the `#[ignore]` tests read: every `Gw*.exe` in
//! `EDEN_GAME_EXE_DIR`, sorted by name. With the variable unset the tests skip
//! (a failure under `EDEN_REQUIRE_GAME_EXE=1`).

use std::path::{Path, PathBuf};

/// Each `Gw*.exe` in `EDEN_GAME_EXE_DIR`, sorted by file name; `None` when the
/// variable is unset (the caller skips). Panics when the directory holds no
/// executable, or under `EDEN_REQUIRE_GAME_EXE=1` with the variable unset.
pub(crate) fn executables() -> Option<Vec<PathBuf>> {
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
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let exe = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("exe"));
            (name.starts_with("Gw") && exe).then_some(path)
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no Gw*.exe in {}", dir.display());
    Some(paths)
}

/// `path`'s bytes; a read failure fails the test.
pub(crate) fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every retail build: the seven readers' tables read from the program opened
/// once are the tables a per-image find reads (the file ids with relocations).
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn the_opened_program_reads_the_seven_tables_as_before() {
    use crate::idiom::{self, FindOptions};
    let Some(exes) = executables() else { return };
    let relocs = FindOptions {
        allow_relocations: true,
    };
    for path in &exes {
        let bytes = read(path);
        let image = crate::pe::PeImage::parse(&bytes).expect("parse");
        let program = crate::program::open(path).expect("open");
        for name in ["s_missionClientData", "s_effect"] {
            let (a, b) = (idiom::find(&image, name), program.find(name));
            assert_eq!(
                a.map(|t| t.bytes),
                b.map(|t| t.bytes),
                "{} {name}",
                path.display()
            );
        }
        let (a, b) = (
            idiom::find_with(&image, "s_fileId", relocs),
            program.find_with("s_fileId", relocs),
        );
        assert_eq!(
            a.map(|t| t.bytes),
            b.map(|t| t.bytes),
            "{} s_fileId",
            path.display()
        );
        for (file, expr) in [
            ("ConstItemPvp.cpp", "index < ITEM_PVP_ITEM_COUNT"),
            ("ConstItemPvp.cpp", "unlockIndex < ITEM_PVP_UNLOCK_COUNT"),
            ("ConstItem.cpp", "formula < ITEM_FORMULAS"),
        ] {
            let (a, b) = (
                idiom::find_by_assertion(&image, file, expr, relocs),
                program.find_by_assertion(file, expr, relocs),
            );
            assert_eq!(
                a.map(|t| t.bytes),
                b.map(|t| t.bytes),
                "{} {expr}",
                path.display()
            );
        }
        let (a, b) = (idiom::skill_tables(&image), program.skill_tables());
        assert_eq!(
            a.map(|t| [t.skill.bytes, t.energy.bytes, t.attrib.bytes, t.title.bytes]),
            b.map(|t| [t.skill.bytes, t.energy.bytes, t.attrib.bytes, t.title.bytes]),
            "{} skill tables",
            path.display()
        );
    }
}
