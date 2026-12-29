//! The game executable's readers, over the whole program (`game_exe`).

use std::path::{Path, PathBuf};

/// Every `.rs` file under `dir`, recursively, with its text.
fn sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(dir).expect("src").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            out.push((path, text));
        }
    }
}

/// Every reader of the game program's tables takes the one resolved program
/// (`game_exe::program` / `resolve`); none asks for an archive first. With no install the
/// container's copy is the only program, and the gated readers (the zone table, the
/// compass images, the skills, the hit effects ...) were left empty: a Play asked for
/// game type 0 and the compass stayed black. Fails when one archive gate is back.
#[test]
fn no_reader_asks_for_an_archive_before_the_program() {
    let gate = ["profile::", "game_dat()"].concat();
    // Its two spellings: eden-cli's old path, and `eden_base`'s own.
    let reads = ["ui_demo::", "game_exe::"].map(|path| [path, "game_exe("].concat());
    let mut files = Vec::new();
    for (_, src) in crate::split_crates::sources() {
        sources(&src, &mut files);
    }
    assert!(files.len() > 500, "{} files", files.len());
    let mut gated = Vec::new();
    for (path, text) in &files {
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let next = lines
                .get(at..at.saturating_add(4).min(lines.len()))
                .unwrap_or(&[]);
            if line.contains(&gate) && next.iter().any(|l| reads.iter().any(|r| l.contains(r))) {
                gated.push(format!("{}:{}", path.display(), at.saturating_add(1)));
            }
        }
    }
    assert!(gated.is_empty(), "{gated:#?}");
}

/// Retail: opening the map loader (every map mode's first step) reads the
/// exe tables, so items take upgrades with a game executable present. Set
/// `EDEN_GAME_EXE` (one build per run) and `EDEN_GAME_DAT`.
#[test]
#[ignore = "needs the retail executable and archive; set EDEN_GAME_EXE and EDEN_GAME_DAT"]
fn the_map_loader_reads_the_exe_tables() {
    assert!(
        crate::map_load::loaders::map_loader().is_some(),
        "the archive opens"
    );
    assert!((0..=u8::MAX).any(|t| eden_client::inventory::use_tool::item_type_word(t) != 0));
}
