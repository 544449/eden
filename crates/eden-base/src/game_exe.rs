//! The one game executable resolver. Every reader of the client executable (the UI
//! art, the client strings, the mission names, the key binds, the link
//! inputs, the zone table, the compass …) asks [`resolve`], through [`program`]
//! or [`game_exe`], in this order:
//!
//! 1. the path: `EDEN_GAME_EXE`, else the game executable beside the archive in use when
//!    that file is there;
//! 2. Eden's stored copy: `Gw-<file id>.exe` in Eden's data directory, the
//!    executable the container's provisioning record names (`latest_exe`);
//! 3. that executable read out of the container (else out of the archive) (`-image` keeps it there,
//!    `eden_client::setup::profile::stored_executable`) and written to (2) first, so the
//!    readers open a file. Never into the user's install.
//!
//! With none of them the readers get the path of (1) and report it missing,
//! as before.
//!
//! Eden-original.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The game executable beside `dat`.
fn beside(dat: &Path) -> PathBuf {
    dat.parent().unwrap_or(Path::new(".")).join("Gw.exe")
}

/// The stored copy's file name for the executable of file id `id`.
fn stored_name(id: u32) -> String {
    format!("Gw-{id}.exe")
}

/// Steps 2 and 3 for the container at `container` (resolved as every open
/// is when `None`) into `data_dir`: the stored copy when it is there with the
/// container's length, else the container's bytes written to it.
pub fn from_container(container: Option<&Path>, data_dir: &Path) -> Option<PathBuf> {
    let (id, bytes) = match eden_client::setup::profile::stored_executable(container) {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(error) => {
            crate::report(&format_args!(
                "Gw.exe: the container's copy is unreadable: {error}"
            ));
            return None;
        }
    };
    store(id, &bytes, data_dir)
}

/// The executable inside the retail archive at `dat`, written to `data_dir`
/// as the container's copy is ([`from_container`]).
pub fn from_dat(dat: &Path, data_dir: &Path) -> Option<PathBuf> {
    let (id, bytes) = match eden_client::setup::profile::legacy_executable(dat) {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(error) => {
            crate::report(&format_args!("Gw.exe: not readable from Gw.dat: {error}"));
            return None;
        }
    };
    store(id, &bytes, data_dir)
}

/// `bytes`, executable `id`, stored in `data_dir` (kept when already there
/// with that length).
pub fn store(id: u32, bytes: &[u8], data_dir: &Path) -> Option<PathBuf> {
    let path = data_dir.join(stored_name(id));
    let len = u64::try_from(bytes.len()).ok()?;
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == len) {
        return Some(path);
    }
    // Written beside, then renamed: a reader never opens half a file.
    let partial = data_dir.join(format!("{}.partial", stored_name(id)));
    let written = std::fs::create_dir_all(data_dir)
        .and_then(|()| std::fs::write(&partial, bytes))
        .and_then(|()| std::fs::rename(&partial, &path));
    match written {
        Ok(()) => Some(path),
        Err(error) => {
            crate::report(&format_args!(
                "Gw.exe: cannot store {}: {error}",
                path.display()
            ));
            None
        }
    }
}

/// [`resolve`] with its inputs named: the variable, the archive in use, and
/// the stored copy's source (the container and Eden's data directory).
pub fn resolve_with(
    env: Option<OsString>,
    dat: Option<&Path>,
    stored: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(path) = env {
        return Some(PathBuf::from(path));
    }
    let next_to = dat.map(beside);
    if let Some(p) = next_to.as_ref().filter(|p| p.is_file()) {
        return Some(p.clone());
    }
    stored().or(next_to)
}

/// The data directory the stored copy lives in: the profile root, else (no
/// profile: developer runs, tests) the container's parent folder.
fn data_dir() -> Option<PathBuf> {
    if let Some(profile) = crate::profile::get() {
        return Some(profile.root().to_path_buf());
    }
    let container = eden_client::setup::profile::container_location(None).ok()?;
    container.parent().map(Path::to_path_buf)
}

/// The game executable this process reads ([`resolve_with`] on the process's
/// variable, `dat`, and the container); the container's copy, once found, is
/// kept for the process (until then each call looks again: a live session may
/// fetch it after the first look).
pub fn resolve(dat: Option<&Path>) -> Option<PathBuf> {
    static STORED: Mutex<Option<PathBuf>> = Mutex::new(None);
    resolve_with(std::env::var_os(crate::run_env::GAME_EXE_ENV), dat, || {
        let mut held = STORED.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_none() {
            *held = data_dir()
                .and_then(|dir| from_container(None, &dir).or_else(|| from_dat(dat?, &dir)));
        }
        held.clone()
    })
}

/// The game program every reader of its tables opens (the zone table, the compass
/// images, the skills, the strings ...): [`resolve`] on the archive in use, else Eden's
/// stored copy of the container's. With no install the container's copy is the only one,
/// so no reader may ask for an archive first.
pub fn program() -> Option<PathBuf> {
    let dat = crate::profile::game_dat().filter(|dat| !dat.as_os_str().is_empty());
    resolve(dat.as_deref())
}

/// The game executable the UI art, the client strings and the mission names are
/// read from: [`resolve`] (`EDEN_GAME_EXE`, the game executable beside
/// `dat`, then Eden's stored copy of the container's executable). One
/// answer for all three, so the tables match the build the art came from.
pub fn game_exe(dat: &Path) -> PathBuf {
    resolve(Some(dat)).unwrap_or_else(|| dat.parent().unwrap_or(Path::new(".")).join("Gw.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order: the variable, then the game executable beside the archive when it is
    /// there, then the stored copy, then the missing path beside the archive.
    #[test]
    fn the_variable_then_beside_then_the_stored_copy() {
        let dir = std::env::temp_dir().join(format!("eden-gw-exe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let dat = dir.join("Gw.dat");
        let stored = || Some(PathBuf::from("stored.exe"));
        assert_eq!(
            resolve_with(Some("x.exe".into()), Some(&dat), stored),
            Some(PathBuf::from("x.exe"))
        );
        assert_eq!(
            resolve_with(None, Some(&dat), stored),
            Some(PathBuf::from("stored.exe"))
        );
        assert_eq!(
            resolve_with(None, Some(&dat), || None),
            Some(dir.join("Gw.exe"))
        );
        assert_eq!(resolve_with(None, None, || None), None);
        std::fs::write(dir.join("Gw.exe"), b"MZ").expect("write");
        assert_eq!(
            resolve_with(None, Some(&dat), stored),
            Some(dir.join("Gw.exe"))
        );
        drop(std::fs::remove_dir_all(&dir));
    }

    /// Retail: the program stored from a container (no install) carries the zone table
    /// and the compass sources: map 148 has a zone kind (its Play's game type) and map 248's
    /// outpost compass has art (no isolated image: its world's chunks under rect A), and
    /// some maps carry an isolated image. Set `EDEN_GAME_EXE` to a retail Gw.exe.
    #[test]
    #[ignore = "needs the retail executable; set EDEN_GAME_EXE"]
    fn the_container_s_program_has_the_zone_table_and_the_compass_images() {
        let exe = PathBuf::from(std::env::var_os("EDEN_GAME_EXE").expect("EDEN_GAME_EXE"));
        let bytes = std::fs::read(&exe).expect("exe");
        let dir = std::env::temp_dir().join(format!("eden-zones-{}", std::process::id()));
        let stored = store(391_835, &bytes, &dir).expect("the stored copy");
        let tables =
            eden_client::maps::world_map::tables::MapTables::open(&stored).expect("the tables");
        assert!(tables.zone_kinds().kind(148).is_some(), "map 148's zone");
        let zone = tables.zone(248).expect("map 248's row");
        let source = eden_client::maps::compass::terrain::TerrainSource::for_zone(
            tables.isolated_image(248),
            zone.world,
            zone.rect_a,
            zone.rect_b,
            eden_client::instance::OUTPOST,
        );
        let has_art = match source {
            eden_client::maps::compass::terrain::TerrainSource::Isolated { image } => image != 0,
            eden_client::maps::compass::terrain::TerrainSource::World { world, rect } => {
                rect.x1 > rect.x0
                    && rect.y1 > rect.y0
                    && tables.world(world).is_some()
                    && tables.chunk.files().next().is_some()
            }
        };
        assert!(has_art, "map 248's outpost compass source: {source:?}");
        assert!(
            tables.isolated.iter().any(|&image| image != 0),
            "the isolated-image column reads"
        );
        drop(std::fs::remove_dir_all(&dir));
    }

    /// A container holding the executable (the
    /// provisioning record's `latest_exe`, as `-image` leaves it) serves the
    /// UI art, the client strings and the mission names through Eden's
    /// stored copy, with no game executable anywhere the readers look: the copy is
    /// written into the data directory and opened from there. Retail: the
    /// exe's bytes from `EDEN_GAME_EXE_DIR`, the archive from `EDEN_GAME_DAT`.
    #[test]
    #[ignore = "needs the retail executable and archive; set EDEN_GAME_EXE_DIR and EDEN_GAME_DAT"]
    fn a_container_s_executable_serves_the_readers_with_no_game_exe_on_disk() {
        use eden_container::{Container, ContainerOptions};
        use eden_core::AssetId;
        let exe_dir =
            PathBuf::from(std::env::var_os("EDEN_GAME_EXE_DIR").expect("EDEN_GAME_EXE_DIR"));
        let dat = PathBuf::from(std::env::var_os("EDEN_GAME_DAT").expect("EDEN_GAME_DAT"));
        let mut exes: Vec<PathBuf> = std::fs::read_dir(&exe_dir)
            .expect("EDEN_GAME_EXE_DIR")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                name.starts_with("Gw") && name.to_ascii_lowercase().ends_with(".exe")
            })
            .collect();
        // The last by name: dated copies sort by date, after a plain the game executable.
        exes.sort();
        let source = exes.pop().expect("a retail Gw.exe");
        let bytes = std::fs::read(&source).expect("exe");
        let dir = std::env::temp_dir().join(format!("eden-game-exe-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let root = dir.join("eden.container");
        std::fs::create_dir_all(&root).expect("root");
        Container::create(&root, ContainerOptions::default()).expect("create");
        let container = Container::open(&root).expect("open");
        let mut writer = container.open_writer().expect("writer");
        let id = 391_835;
        writer
            .put_and_commit(AssetId::from_raw(u64::from(id)), &bytes)
            .expect("exe");
        let record = eden_client::setup::profile::ProvisioningRecord {
            depend_table: 1,
            latest_exe: id,
        };
        writer
            .put_and_commit(
                eden_client::setup::profile::PROVISIONING_RECORD_ID,
                &record.to_bytes(),
            )
            .expect("record");
        writer.close().expect("close");
        drop(container);

        let data = dir.join("data");
        let exe = from_container(Some(&root), &data).expect("the stored copy");
        assert_eq!(exe, data.join("Gw-391835.exe"));
        assert_eq!(std::fs::read(&exe).expect("copy"), bytes, "byte for byte");
        assert!(!dir.join("Gw.exe").exists() && !data.join("Gw.exe").exists());
        // A second resolve keeps the copy (same length): no rewrite.
        assert_eq!(from_container(Some(&root), &data), Some(exe.clone()));

        assert!(
            !eden_client::ui_missions::MissionNames::open(&exe)
                .expect("missions")
                .is_empty()
        );
        eden_client::ui_art::UiArt::open(&dat).expect("the UI art");
        eden_client::ui_strings::StringService::open(
            &dat,
            &exe,
            eden_client::ui_strings::Language::ENGLISH,
        )
        .expect("the client strings");
        drop(std::fs::remove_dir_all(&dir));
    }
}
