//! The written summary against built records, and against logged ones when a
//! folder of them is named.

use super::super::{CharacterSummary, Guid, PieceDye, V8_LEN};
use super::{LivePiece, LivePlace, LiveSummary, NotWritten, SummaryRecord};

/// Names a folder of packet logs for
/// [`logged_summaries_are_written_byte_for_byte`]; unset, that test does
/// nothing.
const LOGS_ENV: &str = "EDEN_SUMMARY_LOGS";

/// The bits and bytes the record has and nobody writes: offset and mask.
const UNWRITTEN: [(usize, u8); 6] = [
    (0x1e, 0xFC),
    (0x1f, 0xFF),
    (0x21, 0xFF),
    (0x22, 0xFF),
    (0x23, 0xFF),
    (0x24, 0xFF),
];

/// A built record: a level-12 Ranger/Monk of Prophecies in outpost 55, in a
/// guild's hall, its headgear shown, three pieces, the unwritten bytes 0xAD.
fn built() -> Vec<u8> {
    let mut out = 8u16.to_le_bytes().to_vec();
    out.extend_from_slice(&55u16.to_le_bytes());
    out.extend_from_slice(&0x1122_3344u32.to_le_bytes());
    out.extend_from_slice(&(2u32 << 20 | 0x1_2345).to_le_bytes());
    out.extend_from_slice(&[0x5A; 16]);
    out.extend_from_slice(&(1u16 | 12 << 4 | 3 << 10 | 1 << 14).to_le_bytes());
    out.extend_from_slice(&[0xAD & 0xFC, 0xAD, 3, 0xAD, 0xAD, 0xAD, 0xAD]);
    for id in [300u16, 301, 302] {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&[7, 0, 1]);
    }
    out
}

/// The pieces a record declares.
fn pieces(bytes: &[u8]) -> Vec<LivePiece> {
    let of = |&[a, b, c, d, material]: &[u8; 5]| {
        let color = u16::from_le_bytes([c, d]);
        (u16::from_le_bytes([a, b]), PieceDye { color, material })
    };
    bytes[0x25..].as_chunks().0.iter().map(of).collect()
}

/// The state a record tells.
fn state<'a>(bytes: &[u8], pieces: &'a [LivePiece]) -> LiveSummary<'a> {
    let told = CharacterSummary::parse(bytes).expect("a record");
    let flags = u16::from_le_bytes([bytes[0x1c], bytes[0x1d]]);
    let guild = Guid::new(bytes[0x0c..0x1c].try_into().expect("16 bytes"));
    let word = |at: usize| u32::from_le_bytes(*bytes[at..].first_chunk().expect("4 bytes"));
    LiveSummary {
        place: Some(LivePlace {
            outpost: told.last_outpost,
            start_token: Some(word(4)),
            guild_hall: told.has_guild.then_some(guild),
        }),
        appearance_word: word(8),
        level: told.level,
        secondary_profession: told.secondary_profession,
        helm_shown: told.helm_shown,
        dhuums_covenant: flags & 1 << 15 != 0,
        reforged: bytes[0x1e] & 1 != 0,
        melandrus_accord: bytes[0x1e] & 2 != 0,
        pieces,
    }
}

/// `bytes` with every written field another value: what an older record of the
/// same character could hold. Campaign, `PvP` bit and primary profession stay.
fn older(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes[..0x25].to_vec();
    for at in (0x02..0x0a).chain(0x0c..0x1c) {
        out[at] ^= 0x55;
    }
    let flags = u16::from_le_bytes([out[0x1c], out[0x1d]]);
    // Level 0, another secondary, the headgear and the modes the other way.
    let flags = (flags & !(0x1F << 4)) ^ (0xF << 10 | 1 << 14 | 1 << 15);
    out[0x1c..0x1e].copy_from_slice(&flags.to_le_bytes());
    out[0x1e] ^= 3;
    out[0x20] = 1;
    out.extend_from_slice(&[0x11; 5]);
    out
}

/// From an older record of the same character, `bytes` comes out again whole.
fn comes_back(bytes: &[u8]) -> bool {
    let worn = pieces(bytes);
    let old = SummaryRecord::received(&older(bytes)).expect("an older record");
    let new = old.rewritten(&state(bytes, &worn)).expect("written");
    new.is_some_and(|new| new.bytes() == bytes)
}

/// Every field lands where the record has it, each of the three modes too,
/// and what nobody writes keeps its value. Fails when any one field is left out or written
/// elsewhere.
#[test]
fn an_older_record_is_written_up_to_date_byte_for_byte() {
    let mut bytes = built();
    for modes in 0..8u8 {
        bytes[0x1d] = bytes[0x1d] & 0x7F | (modes & 4) << 5;
        bytes[0x1e] = bytes[0x1e] & 0xFC | modes & 3;
        assert!(comes_back(&bytes), "modes {modes:03b}");
    }
    let old = older(&bytes);
    for at in (2..0x1e).filter(|at| !matches!(at, 0x0a | 0x0b)) {
        assert_ne!(old[at], bytes[at], "+{at:#x} is another in the older one");
    }
}

/// A state the record tells already writes nothing. Fails when the comparison
/// is dropped.
#[test]
fn the_same_state_writes_nothing() {
    let bytes = built();
    let worn = pieces(&bytes);
    let record = SummaryRecord::received(&bytes).expect("a record");
    let mut live = state(&bytes, &worn);
    assert_eq!(record.rewritten(&live), Ok(None));
    // The headgear alone is no difference, but goes along with one.
    live.helm_shown = false;
    assert_eq!(record.rewritten(&live), Ok(None));
    live.level += 1;
    let new = record.rewritten(&live).expect("written").expect("a change");
    let told = CharacterSummary::parse(new.bytes()).expect("a record");
    assert_eq!((told.level, told.helm_shown), (13, false));
}

/// Outside an outpost the record's place stays, and without a start token
/// the record's own does. Fails when either is written as zero.
#[test]
fn what_the_game_does_not_know_keeps_the_records_value() {
    let bytes = built();
    let worn = pieces(&bytes);
    let record = SummaryRecord::received(&bytes).expect("a record");
    let mut live = state(&bytes, &worn);
    live.level = 20;
    live.place = None;
    let new = record.rewritten(&live).expect("written").expect("a change");
    assert_eq!(new.bytes()[..0x1c], bytes[..0x1c]);
    live.place = Some(LivePlace {
        outpost: 77,
        start_token: None,
        guild_hall: None,
    });
    let new = record.rewritten(&live).expect("written").expect("a change");
    assert_eq!(new.bytes()[2..4], 77u16.to_le_bytes());
    assert_eq!(new.bytes()[4..8], bytes[4..8]);
    assert_eq!(new.bytes()[0x0c..0x1c], [0; 16], "no hall");
}

/// The length follows the pieces, both ways.
#[test]
fn the_record_is_as_long_as_its_pieces() {
    let bytes = built();
    let mut worn = pieces(&bytes);
    let record = SummaryRecord::received(&bytes).expect("a record");
    worn.truncate(2);
    let new = record.rewritten(&state(&bytes, &worn)).expect("written");
    assert_eq!(new.expect("a change").bytes().len(), 0x25 + 10);
    worn.extend(pieces(&bytes));
    let new = record.rewritten(&state(&bytes, &worn)).expect("written");
    assert_eq!(new.expect("a change").bytes().len(), V8_LEN);
}

/// A state that cannot be the character's whole one writes nothing. Fails when
/// its check is taken out.
#[test]
fn a_state_that_goes_back_is_refused() {
    let bytes = built();
    let worn = pieces(&bytes);
    let record = SummaryRecord::received(&bytes).expect("a record");
    let live = state(&bytes, &worn);
    let refused = |live: LiveSummary<'_>| record.rewritten(&live).expect_err("refused");
    let lower = LiveSummary { level: 11, ..live };
    assert_eq!(refused(lower), NotWritten::Level);
    let past = LiveSummary { level: 32, ..live };
    assert_eq!(refused(past), NotWritten::Level);
    let other = LiveSummary {
        appearance_word: 3 << 20,
        ..live
    };
    assert_eq!(refused(other), NotWritten::Profession);
    let bare = LiveSummary {
        pieces: &[],
        ..live
    };
    assert_eq!(refused(bare), NotWritten::Pieces);
    let mut six = worn.clone();
    six.extend(worn.clone());
    let six = LiveSummary {
        pieces: &six,
        ..live
    };
    assert_eq!(refused(six), NotWritten::Pieces);
    let mut empty = worn.clone();
    empty[1].0 = 0;
    let empty = LiveSummary {
        pieces: &empty,
        ..live
    };
    assert_eq!(refused(empty), NotWritten::Pieces);
}

/// Another version, a record cut short, one too long and one with a piece
/// too many are no records. Fails when one of the checks goes.
#[test]
fn a_record_that_is_not_understood_is_none() {
    let bytes = built();
    assert!(SummaryRecord::received(&bytes).is_some());
    for len in 0..bytes.len() {
        assert!(SummaryRecord::received(&bytes[..len]).is_none(), "{len}");
    }
    let with = |at: usize, value: u8| {
        let mut out = bytes.clone();
        out[at] = value;
        SummaryRecord::received(&out)
    };
    for version in (0..=255).filter(|v| *v != 8) {
        assert!(with(0, version).is_none(), "version {version}");
    }
    assert!(with(0x20, 2).is_none() && with(0x20, 4).is_none());
    let mut six = bytes.clone();
    six[0x20] = 6;
    six.extend_from_slice(&[1; 15]);
    assert!(SummaryRecord::received(&six).is_none());
}

/// The record's `Debug` tells its length and no byte of it.
#[test]
fn the_record_prints_its_length_only() {
    let record = SummaryRecord::received(&built()).expect("a record");
    assert_eq!(format!("{record:?}"), "SummaryRecord(52 bytes)");
}

/// The leading count and what follows it.
fn counted(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let (count, rest) = bytes.split_first_chunk()?;
    Some((usize::from(u16::from_le_bytes(*count)), rest))
}

/// The summary in one line of a packet log (tab separated: channel fourth,
/// opcode fifth in hex, the message in hex last), `None` for any other line.
fn logged(line: &str) -> Option<Vec<u8>> {
    let cells: Vec<&str> = line.trim_end().split('\t').collect();
    let opcode = u16::from_str_radix(cells.get(4)?.trim_start_matches("0x"), 16).ok()?;
    // Where the name's length stands: after the header, the transaction and,
    // in the list, the Guid and a word.
    let name_at = match (*cells.get(3)?, opcode & 0x7FFF) {
        ("AtoC", 7) => 26,
        ("CtoA", 9) => 6,
        _ => return None,
    };
    let hex: Vec<u8> = cells.get(8)?.bytes().filter(|b| *b != b' ').collect();
    let byte = |two: &[u8]| u8::from_str_radix(str::from_utf8(two).ok()?, 16).ok();
    let bytes: Vec<u8> = hex.chunks(2).map(byte).collect::<Option<_>>()?;
    let (letters, rest) = counted(bytes.get(name_at..)?)?;
    let (len, rest) = counted(rest.get(letters.checked_mul(2)?..)?)?;
    rest.get(..len).map(<[u8]>::to_vec)
}

/// Every version-8 summary in the logs of [`LOGS_ENV`]'s folder comes out of
/// an older record byte for byte. It prints counts and, for a miss, offsets:
/// never a byte of a record.
#[test]
fn logged_summaries_are_written_byte_for_byte() {
    let Some(folder) = std::env::var_os(LOGS_ENV) else {
        return;
    };
    let (mut seen, mut other, mut missed) = (0, 0, Vec::new());
    for file in std::fs::read_dir(folder).expect("the folder").flatten() {
        let Ok(text) = std::fs::read(file.path()) else {
            continue;
        };
        for bytes in String::from_utf8_lossy(&text).lines().filter_map(logged) {
            if SummaryRecord::received(&bytes).is_none() {
                other += 1;
                continue;
            }
            seen += 1;
            if !comes_back(&bytes) {
                missed.push(first_difference(&bytes));
            }
        }
    }
    println!("{seen} records of version 8, {other} others");
    assert!(seen > 0, "no record in the folder");
    assert!(missed.is_empty(), "first differences at {missed:?}");
}

/// Where the rewritten record first differs from `bytes`.
fn first_difference(bytes: &[u8]) -> Option<usize> {
    let worn = pieces(bytes);
    let old = SummaryRecord::received(&older(bytes))?;
    let new = old.rewritten(&state(bytes, &worn)).ok()??;
    new.bytes().iter().zip(bytes).position(|(a, b)| a != b)
}

/// The unwritten bits keep the received record's value, whatever is written
/// beside them. Fails when the record is built from zeros.
#[test]
fn unwritten_bits_are_carried_over() {
    let bytes = built();
    let worn = pieces(&bytes);
    for (at, mask) in UNWRITTEN {
        for value in [0, mask, 0x54 & mask] {
            let mut old = older(&bytes);
            old[at] = old[at] & !mask | value;
            let record = SummaryRecord::received(&old).expect("a record");
            let new = record.rewritten(&state(&bytes, &worn)).expect("written");
            let new = new.expect("a change");
            assert_eq!(new.bytes()[at] & mask, value, "+{at:#x}");
        }
    }
}
