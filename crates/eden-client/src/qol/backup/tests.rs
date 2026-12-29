#![allow(
    clippy::indexing_slicing,
    clippy::assert_is_empty,
    reason = "test fixtures"
)]

use super::*;

fn entry(name: &str, data: &[u8]) -> Entry {
    Entry {
        name: name.to_owned(),
        data: data.to_vec(),
    }
}

/// `zip_write` then `zip_extract`: the archive starts with a local header
/// (an empty one with the end record), every entry comes back by name and
/// bytes, stored with GWToolbox's CRC-32 and UTF-8 flag.
/// Fails on an archive GWToolbox could not read back.
#[test]
fn an_archive_round_trips_its_entries() {
    let entries = vec![
        info_entry("2026-12-06_16-30-00", "1.0"),
        entry("eden.ini", b"[eden]\nx=1\n"),
        entry("notes/a.txt", b""),
        entry("maps/\u{e9}t\u{e9}.json", b"{}"),
    ];
    let dt = dos_date_time(2026, 12, 6, 16, 30, 1);
    let bytes = zip(&entries, dt);
    assert!(is_zip(&bytes));
    assert!(is_zip(&zip(&[], dt)), "an empty archive is the end record");
    assert!(!is_zip(b"MZ\x90\0"));
    assert_eq!(unzip(&bytes), entries);
    // Local header: version 20, UTF-8 flag, stored, the CRC of its bytes.
    assert_eq!(&bytes[4..10], &[20, 0, 0x00, 0x08, 0, 0]);
    let crc = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    assert_eq!(crc, crc32(&entries[0].data));
    assert_eq!(dt, ((16 << 11) | (30 << 5), (46 << 9) | (12 << 5) | 6));
}

/// `zip_extract`'s guards: a name with `..` or a leading `/` (and, OURS, a
/// `\`-rooted or drive name) is not extracted; a compressed entry is
/// skipped; a cut archive yields nothing past the cut, without a panic.
/// Fails on an unsafe name extracted or a panic on a short file.
#[test]
fn unsafe_names_and_cut_archives_are_skipped() {
    let entries = vec![
        entry("../evil.ini", b"x"),
        entry("/abs.ini", b"x"),
        entry("\\abs.ini", b"x"),
        entry("C:/abs.ini", b"x"),
        entry("ok.ini", b"ok"),
    ];
    let bytes = zip(&entries, (0, 0));
    assert_eq!(unzip(&bytes), [entry("ok.ini", b"ok")]);
    for cut in 0..bytes.len() {
        let _ = unzip(&bytes[..cut]);
    }
    let mut deflated = zip(&[entry("a.ini", b"a")], (0, 0));
    // The central record's method field (after the local entry).
    let cd = deflated.len() - 22 - (46 + 5);
    deflated[cd + 10] = 8;
    assert!(unzip(&deflated).is_empty());
}

/// A crafted archive whose 100 central records all name one 1000-byte
/// entry restores it once, not once per record (100,000 bytes from a 6 KB
/// file; 65535 records on a large entry would ask for terabytes).
#[test]
fn records_naming_one_entry_restore_it_once() {
    const COPIES: u16 = 100;
    let data = vec![7_u8; 1000];
    let one = zip(&[entry("a.ini", &data)], (0, 0));
    let central = one.len() - END_LEN - (CENTRAL_LEN + 5);
    let record = one[central..one.len() - END_LEN].to_vec();
    let mut crafted = one[..central].to_vec();
    for _ in 0..COPIES {
        crafted.extend_from_slice(&record);
    }
    let cd_size = u32::try_from(record.len() * usize::from(COPIES)).unwrap_or(0);
    w32(&mut crafted, END_SIG);
    for word in [0, 0, COPIES, COPIES] {
        w16(&mut crafted, word);
    }
    w32(&mut crafted, cd_size);
    w32(&mut crafted, u32::try_from(central).unwrap_or(0));
    w16(&mut crafted, 0);
    assert_eq!(unzip(&crafted), [entry("a.ini", &data)]);
}

/// The file filter: never the always-excluded kinds; text, image, audio
/// by their switches (text on, the others off by default); the auto
/// backup's text only. Names and stamps as GWToolbox's.
/// Fails on a file kind taken or left against GWToolbox.
#[test]
fn the_filter_and_names_follow_gwtoolbox() {
    let d = Kinds::default();
    assert!(included(".INI", d) && included(".tsv", d));
    assert!(!included(".png", d) && !included(".mp3", d));
    let all = Kinds {
        text: true,
        image: true,
        audio: true,
    };
    assert!(included(".png", all) && included(".ogg", all));
    for never in ALWAYS_EXCLUDED {
        assert!(!included(never, all), "{never}");
    }
    assert!(!included(".rs", all));
    assert!(!included(".png", Kinds::TEXT_ONLY));
    let ts = filename_timestamp(2026, 1, 2, 3, 4, 5);
    assert_eq!(ts, "2026-01-02_03-04-05");
    assert_eq!(backup_name(&ts), "backup_2026-01-02_03-04-05.zip");
    assert_eq!(auto_backup_name(&ts), "auto_2026-01-02_03-04-05.zip");
}
