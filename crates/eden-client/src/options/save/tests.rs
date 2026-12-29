#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use crate::prefs::{BlobLoad, PrefLocation, read_records};
use eden_account::msg::ctoa::{AccountSetAuthDataChunk, CtoA};

/// `id`'s wire serial in the client's tables.
fn serial(id: PrefId) -> u32 {
    let (serial, _) = match id {
        PrefId::Flag(i) => flags()[usize::from(i)],
        PrefId::Value(i) => values()[usize::from(i)],
        _ => panic!("{id:?} has no serial"),
    };
    u32::from(serial)
}

/// Every non-flag save row admits exactly what the model's own domain
/// holds, so a value the Options window accepts is never withheld.
#[test]
fn the_value_rows_admit_the_models_domains() {
    use crate::options::{Domain, spec};
    for row in RANGES {
        let (ClientRange::Range(..) | ClientRange::Set(_)) = row.range else {
            continue;
        };
        let domain = spec(row.id).expect("a spec row").domain;
        let same = match (row.range, domain) {
            (ClientRange::Range(a, b), Domain::Range(c, d)) => (a, b) == (c, d),
            (ClientRange::Set(a), Domain::Set(b)) => a == b,
            _ => false,
        };
        assert!(same, "{:?}: {:?} vs {domain:?}", row.id, row.range);
    }
}

/// In range goes out; out of range and no established range stay out.
#[test]
fn the_range_filter_sends_in_range_and_withholds_the_rest() {
    let clock = PrefId::Value(value::CLOCK_MODE);
    let invert = PrefId::Flag(flag::INVERT_CAMERA);
    // `AutoTournPartySort` (value 0): ACCT, no clamp, a disk mapping.
    let unknown = PrefId::Value(0);
    let got = filter(&[
        (clock, 2),
        (invert, 1),
        (PrefId::ChatFilter, 0),
        (clock, 3),
        (invert, 2),
        (PrefId::ChatFilter, 3),
        (unknown, 1),
    ]);
    assert_eq!(got.sent, [(clock, 2), (invert, 1), (PrefId::ChatFilter, 0)]);
    assert_eq!(
        got.withheld,
        [
            (clock, 3, Withheld::OutOfRange),
            (invert, 2, Withheld::OutOfRange),
            (PrefId::ChatFilter, 3, Withheld::OutOfRange),
            (unknown, 1, Withheld::UnknownRange),
        ]
    );
    // Every row is an account or a character pref.
    assert!(
        RANGES
            .iter()
            .all(|r| is_account_pref(r.id) || is_char_pref(r.id))
    );
}

/// `'f'`: the flag record carries camera invert and the chat filter's two
/// halves at their serials, and reads back.
#[test]
fn the_flag_record_carries_camera_invert_and_the_filter_bits() {
    let mut blob = AccountBlob::invented();
    blob.flags.values_mut().for_each(|on| *on = false);
    blob.apply(&[
        (PrefId::Flag(flag::INVERT_CAMERA), 1),
        (PrefId::ChatFilter, 0),
    ]);
    let on = |i| blob.flags[&serial(PrefId::Flag(i))];
    assert!(on(flag::INVERT_CAMERA));
    assert!(!on(flag::CHAT_FILTER_MAX));
    assert!(on(flag::CHAT_FILTER_NONE));
    let body = encode_flags(Location::Acct, &blob.flags);
    assert_eq!(decode_flags(Location::Acct, &body).unwrap(), blob.flags);
}

/// `'v'`: the value record reads back; `high bit position(v) + 1`: 8..=15
/// take 8 bits.
#[test]
fn the_value_record_carries_clock_mode() {
    let mut values: BTreeMap<u32, u32> = AccountBlob::invented().values;
    values.insert(serial(PrefId::Value(value::CLOCK_MODE)), 2);
    let body = encode_values(Location::Acct, &values);
    assert_eq!(decode_values(Location::Acct, &body).unwrap(), values);
    assert_eq!(width_code(0), 0);
    assert_eq!(width_code(7), 0);
    assert_eq!(width_code(8), 1);
    assert_eq!(width_code(255), 2);
    assert_eq!(width_code(0x8000), 3);
}

/// The upload over a base reads back, with the client's reader, as the
/// model set it; the framing is `CtoA 33 {trans, total}`, `CtoA 32 {trans,
/// arr}`.
#[test]
fn an_upload_reads_back_and_frames_as_the_client_sends() {
    let base = AccountBlob::invented().encode();
    assert_eq!(AccountBlob::decode(&base).unwrap().encode(), base);
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Value(value::CLOCK_MODE), 2);
    prefs.set(PrefId::Flag(flag::INVERT_CAMERA), 1);
    // LOCAL: never in the account blob.
    prefs.set(PrefId::Value(value::CAMERA_FOV), 90);
    let upload = build_upload(&base, &prefs).unwrap();
    assert_eq!(upload.withheld, []);
    let (load, records) = read_records(PrefLocation::Account, &upload.blob);
    assert_eq!(load, BlobLoad::Walked { complete: true });
    let clock = serial(PrefId::Value(value::CLOCK_MODE));
    assert!(records.values.contains(&(clock, 2)));
    let invert = serial(PrefId::Flag(flag::INVERT_CAMERA));
    assert!(records.flags.contains(&(invert, true)));
    let fov = serial(PrefId::Value(value::CAMERA_FOV));
    assert!(records.values.iter().all(|&(s, _)| s != fov));

    let begin = CtoA::AccountSetAuthDataBegin {
        trans: 4,
        total: 784,
    };
    assert_eq!(
        begin.to_vec(true).unwrap(),
        [0x21, 0x80, 4, 0, 0, 0, 0x10, 0x03, 0, 0]
    );
    let chunk = CtoA::AccountSetAuthDataChunk(AccountSetAuthDataChunk {
        trans: 4,
        chunk: &[8, 0, 0x66],
    });
    assert_eq!(
        chunk.to_vec(true).unwrap(),
        [0x20, 0x80, 4, 0, 0, 0, 3, 0, 8, 0, 0x66]
    );
}

/// A character blob is version 5 then `f s v w` and reads back; the
/// account reader refuses it.
#[test]
fn the_character_blob_is_version_5_f_s_v_w() {
    let blob = PrefBlob::invented_char().encode();
    assert_eq!(&blob[..3], [5, 0, b'f']);
    assert_eq!(PrefBlob::decode_char(&blob).unwrap().encode(), blob);
    assert_eq!(PrefBlob::decode(&blob), Err(BaseError::Version));
    // A weapon set holds a bit: 2 is out of the client's range.
    let set3 = PrefId::Flag(flag::WEAPON_SET_1 + 2);
    assert_eq!(
        filter(&[(set3, 2)]).withheld,
        [(set3, 2, Withheld::OutOfRange)]
    );
}

/// Only the playing character's own entries go out: another character's
/// line and the file's global line stay home.
#[test]
fn the_character_upload_carries_only_the_playing_characters_entries() {
    let base = PrefBlob::invented_char().encode();
    let set1 = PrefId::Flag(flag::WEAPON_SET_1);
    let set3 = PrefId::Flag(flag::WEAPON_SET_1 + 2);
    let mut prefs = OptionsPrefs::new();
    // The global line (no character yet): never a character's upload.
    prefs.set(set1, 0);
    prefs.set_character(Some("bb".repeat(16)));
    prefs.set(set1, 0);
    prefs.set_character(Some("aa".repeat(16)));
    prefs.set(set3, 0);
    let upload = build_char_upload(&base, &prefs).unwrap();
    assert_eq!(upload.sent, [(set3, 0)]);
    assert_eq!(upload.withheld, []);
    let (load, records) = read_records(PrefLocation::Character, &upload.blob);
    assert_eq!(load, BlobLoad::Walked { complete: true });
    assert!(
        records.flags.contains(&(serial(set1), true)),
        "set 1 stays on"
    );
    assert!(records.flags.contains(&(serial(set3), false)), "set 3 off");
}

/// The territory pick, pref 4 set to `t`, then pref 3 to `l`, goes out in the
/// account upload and a login's import of that blob reads it back; out of the
/// domain is withheld, and the model never holds it. Fails without the
/// `SaveRange` rows (withheld, `UnknownRange`) and when `ClientRange::Set`
/// admits all (7 sent).
#[test]
fn the_territory_pick_round_trips_through_the_account_blob() {
    let territory = PrefId::Value(value::DISTRICT_LAST_TERRITORY);
    let language = PrefId::Value(value::DISTRICT_LAST_LANGUAGE);
    let base = AccountBlob::invented().encode();
    let mut prefs = OptionsPrefs::new();
    assert!(prefs.set(territory, 2));
    assert!(prefs.set(language, 9));
    let upload = build_upload(&base, &prefs).unwrap();
    assert_eq!(upload.withheld, []);
    assert_eq!(upload.sent, [(language, 9), (territory, 2)]);
    let (load, records) = read_records(PrefLocation::Account, &upload.blob);
    assert_eq!(load, BlobLoad::Walked { complete: true });
    assert!(records.values.contains(&(serial(territory), 2)));
    assert!(records.values.contains(&(serial(language), 9)));
    let mut next = OptionsPrefs::new();
    crate::options::wire::import_account(&mut next, &upload.blob);
    assert_eq!((next.get(territory), next.get(language)), (2, 9));

    let international = 0xffff_fffe;
    let got = filter(&[(territory, international), (territory, 7), (language, 7)]);
    assert_eq!(got.sent, [(territory, international)]);
    assert_eq!(
        got.withheld,
        [
            (territory, 7, Withheld::OutOfRange),
            (language, 7, Withheld::OutOfRange),
        ]
    );
    prefs.set(territory, 7);
    assert_ne!(prefs.get(territory), 7, "the model clamps into the domain");
}

/// The client's tables give the blobs' shapes. `'f'`: 16 presence bytes (the 64
/// ACCT serials), camera invert serial 5, the chat filter's "none" half
/// serial 16. `'v'`: the 10 ACCT serials (24–27, 29–33, 40), `ClockMode` serial 40. A
/// character blob: 8 presence bytes for the 8 CHAR serials (6, 7, 10–13, 36,
/// 58), weapon sets 1 and 3 serials 10 and 12. The district prefs 4 and 3:
/// serials 30 and 29.
#[test]
fn the_tables_give_the_expected_blobs() {
    let mut blob = AccountBlob::invented();
    blob.flags.values_mut().for_each(|on| *on = false);
    blob.apply(&[
        (PrefId::Flag(flag::INVERT_CAMERA), 1),
        (PrefId::ChatFilter, 0),
    ]);
    let body = encode_flags(Location::Acct, &blob.flags);
    assert_eq!(body.len(), 33);
    assert_eq!(body[0], 16);
    let on = &body[17..];
    assert_eq!(on[0], 0x20, "serial 5");
    assert_eq!(on[2], 0x01, "serial 16 on, 17 off");
    assert!(
        on.iter()
            .enumerate()
            .all(|(i, &b)| i == 0 || i == 2 || b == 0)
    );

    let mut values: BTreeMap<u32, u32> = AccountBlob::invented().values;
    values.insert(40, 2);
    assert_eq!(
        encode_values(Location::Acct, &values),
        [
            8, 0, 0, 0, 0xef, 0x03, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02
        ]
    );
    assert_eq!(serial(PrefId::Value(value::CLOCK_MODE)), 40);
    assert_eq!(AccountBlob::invented().values.len(), 10);
    assert_eq!(AccountBlob::invented().flags.len(), 64);

    assert_eq!(
        PrefBlob::invented_char().encode(),
        [
            5, 0, //
            b'f', 17, 0, 8, 0xc0, 0x3c, 0, 0, 0x10, 0, 0, 0x04, 0, 0x3c, 0, 0, 0, 0, 0, 0, //
            b's', 0, 0, //
            b'v', 1, 0, 0, //
            b'w', 1, 0, 0,
        ]
    );
    assert_eq!(serial(PrefId::Flag(flag::WEAPON_SET_1)), 10);
    assert_eq!(serial(PrefId::Flag(flag::WEAPON_SET_1 + 2)), 12);
    assert_eq!(serial(PrefId::Value(value::DISTRICT_LAST_TERRITORY)), 30);
    assert_eq!(serial(PrefId::Value(value::DISTRICT_LAST_LANGUAGE)), 29);
}
