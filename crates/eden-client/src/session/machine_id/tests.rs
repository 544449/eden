//! The client's system GUID rule over Eden's record. Offline: the draw is a
//! fixed `Guid` except in the one file round trip, which writes under the
//! OS temp directory and never logs the value.

use eden_account::crypto::EntropyError;
use eden_account::msg::{ComputerName, Guid};

use super::{
    Outcome, SYSTEM_GUID_RECORD_LEN, SystemGuidRecord, load_or_create_machine_id, name_hash,
    resolve,
};

const HASH: u32 = 0x1234_5678;
const OTHER_HASH: u32 = 0x0BAD_F00D;
const STORED: Guid = Guid::new([0x5A; Guid::LEN]);
const DRAWN: Guid = Guid::new([0xC3; Guid::LEN]);

fn record(generations: u32, name_hash: u32) -> [u8; SYSTEM_GUID_RECORD_LEN] {
    SystemGuidRecord {
        guid: STORED,
        generations,
        name_hash,
    }
    .encode()
}

fn never() -> Result<Guid, EntropyError> {
    panic!("a standing record draws nothing")
}

/// `{Guid, count, hash}`, little-endian, 24 bytes, and back.
#[test]
fn the_record_is_the_clients_24_bytes() {
    let bytes = record(3, HASH);
    assert_eq!(bytes.get(16..20), Some(&3u32.to_le_bytes()[..]));
    assert_eq!(bytes.get(20..24), Some(&HASH.to_le_bytes()[..]));
    let back = SystemGuidRecord::decode(&bytes).expect("24 bytes");
    assert!(back == SystemGuidRecord::decode(&record(3, HASH)).unwrap());
    assert!(SystemGuidRecord::decode(&bytes[..23]).is_none());
    let mut long = bytes.to_vec();
    long.push(0);
    assert!(SystemGuidRecord::decode(&long).is_none());
}

/// The same computer name keeps the `Guid` and writes nothing.
#[test]
fn a_record_for_this_name_is_reused() {
    let stored = record(1, HASH);
    assert!(resolve(Some(&stored), HASH, never).unwrap() == Outcome::Reuse(STORED));
}

/// A renamed computer regenerates while the count is at most 2, counting up.
#[test]
fn a_rename_regenerates_and_counts() {
    let stored = record(2, OTHER_HASH);
    let Outcome::Write(new) = resolve(Some(&stored), HASH, || Ok(DRAWN)).unwrap() else {
        panic!("a rename at count 2 regenerates");
    };
    assert_eq!(new.guid, DRAWN);
    assert_eq!((new.generations, new.name_hash), (3, HASH));
}

/// Past 2 the `Guid` sticks whatever the name (`2 < count`).
#[test]
fn past_two_generations_the_guid_sticks() {
    let stored = record(3, OTHER_HASH);
    assert!(resolve(Some(&stored), HASH, never).unwrap() == Outcome::Reuse(STORED));
}

/// No file, or a file of another size, starts the count at 1.
#[test]
fn no_record_writes_generation_one() {
    for stored in [None, Some(&[0u8; 7][..])] {
        let Outcome::Write(new) = resolve(stored, HASH, || Ok(DRAWN)).unwrap() else {
            panic!("nothing to reuse");
        };
        assert_eq!((new.generations, new.name_hash), (1, HASH));
    }
}

/// A failed draw is an error, never a zero `Guid`.
#[test]
fn a_failed_draw_is_an_error() {
    let failed = resolve(None, HASH, || Err(EntropyError::Unavailable));
    assert!(matches!(failed, Err(EntropyError::Unavailable)));
}

/// The hash is case-insensitive, so case does not matter.
#[test]
fn the_name_hash_ignores_case() {
    let upper = name_hash(&ComputerName::new("EDEN-TEST".to_owned()));
    let lower = name_hash(&ComputerName::new("eden-test".to_owned()));
    assert_eq!(upper, lower);
}

/// First run writes a version-4 record; the second reads the same `Guid`
/// back and leaves the file as it was.
#[test]
fn the_file_is_written_once_and_read_back() {
    let dir = std::env::temp_dir().join(format!("eden-system-guid-{}", std::process::id()));
    let path = dir.join("system-guid.dat");
    let _ = std::fs::remove_file(&path);
    let name = ComputerName::new("EDEN-TEST".to_owned());

    let first = load_or_create_machine_id(&path, &name).expect("written");
    let written = std::fs::read(&path).expect("the record");
    assert_eq!(written.len(), SYSTEM_GUID_RECORD_LEN);
    let guid = first.as_guid_on_wire().as_bytes();
    assert_eq!(guid.get(7).map(|b| b & 0xF0), Some(0x40), "version 4");
    assert_eq!(
        guid.get(8).map(|b| b & 0xC0),
        Some(0x80),
        "RFC 4122 variant"
    );

    let second = load_or_create_machine_id(&path, &name).expect("read");
    assert_eq!(second.as_guid_on_wire(), first.as_guid_on_wire());
    assert_eq!(std::fs::read(&path).expect("unchanged"), written);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A rename's new record is written atomically: a write that fails leaves
/// the old record as it was. Catches the record written in place, where a
/// failed write loses the old one.
#[test]
fn a_failed_record_write_leaves_the_old_record() {
    let dir = std::env::temp_dir().join(format!("eden-machine-id-atomic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("system-guid.dat");
    let old = record(1, OTHER_HASH);
    std::fs::write(&path, old).expect("the old record");
    crate::setup::settings::FAIL_TEMP_WRITE.set(true);
    let name = ComputerName::new("EDEN-TEST".to_owned());
    assert!(load_or_create_machine_id(&path, &name).is_err());
    assert_eq!(std::fs::read(&path).expect("read"), old);
    let _ = std::fs::remove_dir_all(&dir);
}
