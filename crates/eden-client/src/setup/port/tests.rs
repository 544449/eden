//! The Port job against a synthetic archive in a temp folder,
//! and the machine it drives. No test touches a real archive or the real
//! local data folder.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "synthetic archive offsets"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::{PortJob, PortOutcome, PortSpec, PortUpdate};
use crate::setup::machine::{Event, code};
use crate::setup::test_dir::TempDir;

/// The dependency table's kind id, hard-linked beside it.
const DEPEND_TABLE_KIND: u32 = 0x1001;
/// The dependency table's own file id in these archives.
const TABLE: u32 = 391_833;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn push_entry(out: &mut Vec<u8>, offset: u64, size: u32, flags: u8, crc: u32) {
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.push(flags);
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
}

fn write_at(file: &mut Vec<u8>, offset: u64, bytes: &[u8]) {
    let start = usize::try_from(offset).expect("small");
    let end = start + bytes.len();
    if file.len() < end {
        file.resize(end, 0);
    }
    file[start..end].copy_from_slice(bytes);
}

/// A synthetic archive (the layout `eden-container/tests/legacy_ingest.rs`
/// and `eden-store/tests/container_then_legacy.rs` write): `count` stored
/// files, ids from `100_001`, plus a dependency table hard-linked with
/// `0x1001`.
fn write_game_dat(path: &Path, count: u32) {
    const MFT_OFFSET: u64 = 0x200;
    const PAYLOAD_STRIDE: u64 = 0x40;
    const USED: u8 = 1;
    const FIRST_STREAM: u8 = 2;
    let mut table = 0u32.to_le_bytes().to_vec();
    for id in [1u32, 1, 0] {
        table.extend_from_slice(&id.to_le_bytes());
    }
    // Ids from 100 000: clear of the 0x1001 / 0x1006 kind ids.
    let mut files: Vec<(u32, Vec<u8>)> = (1..=count)
        .map(|n| (100_000 + n, format!("file {n}").into_bytes()))
        .collect();
    files.push((TABLE, table));
    let system_slots = 4u32;
    let entry_count = system_slots + u32::try_from(files.len()).expect("small");
    let mft_size = entry_count * 24;
    let dir_offset = MFT_OFFSET + u64::from(mft_size) + 0x40;

    let mut directory = Vec::new();
    for (i, (file_id, _)) in files.iter().enumerate() {
        directory.extend_from_slice(&file_id.to_le_bytes());
        let slot = system_slots + u32::try_from(i).expect("small");
        directory.extend_from_slice(&slot.to_le_bytes());
    }
    let table_slot = system_slots + count;
    directory.extend_from_slice(&DEPEND_TABLE_KIND.to_le_bytes());
    directory.extend_from_slice(&table_slot.to_le_bytes());
    let payload_base = (dir_offset + directory.len() as u64 + 0x100) & !0xFF;

    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0x922Fu32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    push_entry(&mut mft, 0, 32, USED, crc32(&[0u8; 32]));
    let dir_len = u32::try_from(directory.len()).expect("small");
    push_entry(&mut mft, dir_offset, dir_len, USED, crc32(&directory));
    push_entry(&mut mft, MFT_OFFSET, mft_size, USED, 0);

    let mut file = vec![0u8; 0x200];
    for (i, (_, payload)) in files.iter().enumerate() {
        let at = payload_base + PAYLOAD_STRIDE * i as u64;
        let len = u32::try_from(payload.len()).expect("small");
        push_entry(&mut mft, at, len, USED | FIRST_STREAM, crc32(payload));
        write_at(&mut file, at, payload);
    }
    let mut header = Vec::with_capacity(32);
    header.extend_from_slice(&0x1a4e_4133u32.to_le_bytes());
    header.extend_from_slice(&0x20u32.to_le_bytes());
    header.extend_from_slice(&0x200u32.to_le_bytes());
    let crc = crc32(&header);
    header.extend_from_slice(&crc.to_le_bytes());
    header.extend_from_slice(&MFT_OFFSET.to_le_bytes());
    header.extend_from_slice(&mft_size.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    write_at(&mut file, 0, &header);
    write_at(&mut file, MFT_OFFSET, &mft);
    write_at(&mut file, dir_offset, &directory);
    std::fs::write(path, &file).expect("write synthetic Gw.dat");
}

/// Polls `job` until it finishes (10 s at most), every update in order.
fn drain(job: &mut PortJob) -> Vec<PortUpdate> {
    let until = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while !job.is_finished() {
        all.extend(job.poll());
        assert!(Instant::now() < until, "the port did not finish: {all:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    all
}

fn spec(dir: &Path, delete_source: bool) -> (PortSpec, PathBuf) {
    let game_dat = dir.join("Gw.dat");
    write_game_dat(&game_dat, 2_000);
    let container = dir.join("game-data");
    (
        PortSpec {
            game_dat: game_dat.clone(),
            container,
            delete_source,
        },
        game_dat,
    )
}

/// **A port runs on its own thread, reports growing progress to the end,
/// marks success, and keeps the source unless asked.** Then a second port of
/// the same archive with the box ticked deletes exactly that file.
///
/// Catches: no progress, progress that shrinks or stops short of the total, a
/// container without its `SUPERBLOCK`, a source deleted with the box unticked.
#[test]
fn a_port_reports_growing_progress_and_deletes_the_source_only_when_asked() {
    let dir = TempDir::new("port-ok");
    let (spec, game_dat) = spec(dir.path(), false);
    let mut job = PortJob::start(spec.clone());
    let updates = drain(&mut job);
    let progress: Vec<(u64, u64)> = updates
        .iter()
        .filter_map(|u| match u {
            PortUpdate::Progress { done, total } => Some((*done, *total)),
            PortUpdate::Finished(_) => None,
        })
        .collect();
    assert!(!progress.is_empty(), "{updates:?}");
    assert!(
        progress.windows(2).all(|w| w[0].0 <= w[1].0),
        "{progress:?}"
    );
    assert_eq!(
        progress.last(),
        Some(&(2_002, 2_002)),
        "every directory record"
    );
    let last = updates.last().expect("an outcome");
    assert!(
        matches!(
            last,
            PortUpdate::Finished(PortOutcome::Ported {
                records: 2_002,
                failed: 0,
                source_deleted: None,
                ..
            })
        ),
        "{last:?}"
    );
    assert_eq!(last.event(), Some(Event::JobDone));
    assert!(spec.container.join("SUPERBLOCK").is_file());
    assert!(game_dat.is_file(), "the box was not ticked");

    // Again, ticked: everything is held already, and the source goes.
    let mut job = PortJob::start(PortSpec {
        delete_source: true,
        ..spec
    });
    let updates = drain(&mut job);
    assert!(
        matches!(
            updates.last(),
            Some(PortUpdate::Finished(PortOutcome::Ported {
                ingested: 0,
                already_held: 2_002,
                source_deleted: Some(Ok(())),
                ..
            }))
        ),
        "{updates:?}"
    );
    assert!(!game_dat.exists(), "the source was deleted");
}

/// **Cancel stops the port and keeps the source, whatever the box says**;
/// the container stays valid, and the machine is sent nothing.
///
/// Catches a cancel that runs to the end, a cancelled port that deletes the
/// source, or one that leaves the writer held (the second port then fails
/// `4502`).
#[test]
fn a_cancelled_port_stops_keeps_the_source_and_a_later_port_resumes() {
    let dir = TempDir::new("port-cancel");
    let (spec, game_dat) = spec(dir.path(), true);
    let mut job = PortJob::spawn(spec.clone(), Arc::new(AtomicBool::new(true)));
    let updates = drain(&mut job);
    let last = updates.last().expect("an outcome");
    assert!(
        matches!(
            last,
            PortUpdate::Finished(PortOutcome::Cancelled { done: 0, .. })
        ),
        "{last:?}"
    );
    assert_eq!(last.event(), None, "the machine left the job on its press");
    assert!(game_dat.is_file(), "a cancelled port never deletes");
    drop(job);

    let mut job = PortJob::start(PortSpec {
        delete_source: false,
        ..spec
    });
    let updates = drain(&mut job);
    assert!(
        matches!(
            updates.last(),
            Some(PortUpdate::Finished(PortOutcome::Ported {
                records: 2_002,
                ..
            }))
        ),
        "{updates:?}"
    );
}

/// **A port that cannot start shows a coded line**: no file at the path is
/// `EDEN-5102`, a file that is not an archive `EDEN-2501`.
///
/// Catches a silent stall (no outcome), or `5109` for both.
#[test]
fn a_failed_port_answers_a_coded_problem() {
    let dir = TempDir::new("port-fail");
    let missing = PortSpec {
        game_dat: dir.path().join("absent").join("Gw.dat"),
        container: dir.path().join("c1"),
        delete_source: true,
    };
    let junk = dir.path().join("Gw.dat");
    std::fs::write(&junk, b"not an archive at all").expect("write");
    let not_archive = PortSpec {
        game_dat: junk.clone(),
        container: dir.path().join("c2"),
        delete_source: true,
    };
    for (spec, expected) in [
        (missing, code::NO_GAME_DAT),
        (not_archive, code::NOT_AN_ARCHIVE),
    ] {
        let mut job = PortJob::start(spec);
        let updates = drain(&mut job);
        match updates.last().and_then(PortUpdate::event) {
            Some(Event::JobFailed(problem)) => assert_eq!(problem.code, expected, "{problem:?}"),
            other => panic!("no coded failure: {other:?}"),
        }
    }
    assert!(junk.is_file(), "a failed port never deletes");
}

/// **A first run ports into a NEW container**. The machine, from the welcome screen with a
/// synthetic archive
/// and no container anywhere: the data-source screen's "Eden's container" is choosable, Next
/// shows the port screen, Port's request runs as the wiring runs it ([`PortJob`]), and
/// its events bring the machine to the account-folders screen with the container present on disk
/// in a folder that did not exist.
///
/// Catches a disabled row, an ignored choice, Next to the account-folders screen with no port, and
/// a port that needs the folder to exist first.
#[test]
fn a_first_run_ports_into_a_new_container_end_to_end() {
    use crate::setup::machine::{
        Button, Choice, DataSource, Defaults, DetectedInstall, FoundExe, Machine, Request,
        ScreenId, Startup,
    };
    let dir = TempDir::new("port-first-run");
    let game_dat = dir.path().join("Guild Wars").join("Gw.dat");
    std::fs::create_dir_all(game_dat.parent().expect("a folder")).expect("mkdir");
    write_game_dat(&game_dat, 300);
    let root = dir.path().join("Eden");
    let start = Startup {
        eden_version: "Eden 0.0.0 (test)".to_owned(),
        newest_known_build: 12_345,
        developer_switch: None,
        shift_held: false,
        developer: false,
        run_marker: None,
        profile: None,
        defaults: Defaults {
            install_root: root.clone(),
            portable_root: dir.path().join("Portable"),
            present_containers: Vec::new(),
        },
        earlier_eden: None,
        detected: vec![DetectedInstall {
            dir: dir.path().join("Guild Wars"),
            game_dat: Some(game_dat.clone()),
            game_dat_bytes: None,
            exe: Some(FoundExe {
                path: dir.path().join("Guild Wars").join("Gw.exe"),
                build: 12_345,
            }),
        }],
    };
    let (mut m, _) = Machine::start(start);
    for event in [
        Event::Press(Button::Install),
        Event::Press(Button::Ok),
        Event::Press(Button::Next),
        Event::Choose(Choice::Source(DataSource::Container)),
        Event::Press(Button::Next),
    ] {
        m = m.step(event).0;
    }
    assert_eq!(m.screen().map(|s| s.id), Some(ScreenId::PortGameDat));
    let (mut m, out) = m.step(Event::Press(Button::Port));
    let [
        Request::PortGameDat {
            game_dat: from,
            container,
            delete_source,
        },
    ] = out.as_slice()
    else {
        panic!("no port request: {out:?}");
    };
    assert_eq!(from, &game_dat);
    assert!(!container.exists(), "the game-data folder is new");
    let mut job = PortJob::start(PortSpec {
        game_dat: from.clone(),
        container: container.clone(),
        delete_source: *delete_source,
    });
    for update in drain(&mut job) {
        if let Some(event) = update.event() {
            m = m.step(event).0;
        }
    }
    assert!(container.join("SUPERBLOCK").is_file(), "a container now");
    assert!(m.profile().container_present);
    assert_eq!(m.screen().map(|s| s.id), Some(ScreenId::AccountFolders));
    assert!(game_dat.is_file(), "the box was not ticked");
}

/// [`PortJob`] (the launcher's own worker) over a real archive COPY into a
/// scratch container, printing the progress it reports, the time and the
/// counts. `EDEN_PORT_SOURCE=<a copy of the archive>`, `EDEN_PORT_INTO=<an
/// empty scratch folder>`; never the delete box.
#[test]
#[ignore = "ports a real Gw.dat copy; set EDEN_PORT_SOURCE and EDEN_PORT_INTO"]
fn port_a_real_archive_copy() {
    let source = PathBuf::from(std::env::var("EDEN_PORT_SOURCE").expect("EDEN_PORT_SOURCE"));
    let into = PathBuf::from(std::env::var("EDEN_PORT_INTO").expect("EDEN_PORT_INTO"));
    let started = Instant::now();
    let mut job = PortJob::start(PortSpec {
        game_dat: source.clone(),
        container: into,
        delete_source: false,
    });
    let mut last_print = Instant::now();
    let mut polls = 0u64;
    let outcome = loop {
        polls += 1;
        let mut finished = None;
        for update in job.poll() {
            match update {
                PortUpdate::Progress { done, total } => {
                    if last_print.elapsed() >= Duration::from_secs(15) {
                        last_print = Instant::now();
                        println!(
                            "{:>6.1} s: {done} of {total} ({} %)",
                            started.elapsed().as_secs_f64(),
                            u128::from(done) * 100 / u128::from(total.max(1))
                        );
                    }
                }
                PortUpdate::Finished(outcome) => finished = Some(outcome),
            }
        }
        if let Some(outcome) = finished {
            break outcome;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    println!(
        "{:.1} s, {polls} polls: {outcome:?}",
        started.elapsed().as_secs_f64()
    );
    assert!(matches!(outcome, PortOutcome::Ported { .. }), "{outcome:?}");
    assert!(source.is_file(), "the source is never deleted here");
}
