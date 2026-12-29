//! Every byte in this file is constructed here, from invented names.
//!
//! The structs are built to the layouts `eden_account::msg::atoc`'s `+0x..` doc
//! comments give.

use eden_account::msg::Guid;
use eden_account::msg::atoc::opcode;
use eden_account::msg::summary::{V8_LEN, VERSION};
use std::fmt::Write as _;

use super::{
    ARRAY_COUNT_PADDING, FEATURES_SLOT_BYTES, NAME_SLOT_UNITS, SUMMARY_SLOT_BYTES, Transcript,
    TranscriptError, replay_login,
};
use crate::session::SessionError;

// --- Building the client's unpacked structs ---------------------------------

const LOGIN_TRANS: u32 = 1;
const RESELECT_TRANS: u32 = 6;
const TERRITORY: u32 = 2;
const BILLING: u32 = 8;

/// A version-8 summary, 62 bytes, with the fields
/// [`CharacterSummary::parse`](eden_account::msg::CharacterSummary::parse)
/// reads at the offsets it reads them.
fn summary(campaign: u8, level: u8, has_guild: bool) -> Vec<u8> {
    // Primary profession is bits 20..23 of the appearance word, and nothing
    // is worn.
    summary_with(campaign, level, has_guild, 1u32 << 20, &[])
}

/// The same, with the appearance word and the worn composite item ids chosen.
///
/// `worn` fills the leading `u16` of the `pieces[]` slots from `+0x25` and
/// sets `pieceCount` at `+0x20`; the three cosmetic bytes after each id are
/// [`ARMOURED_DYES`], written non-zero so a decode that read them into the id
/// would fail rather than pass by luck.
///
/// **They are also DISTINCT PER SLOT**, and that is the second job they do: a
/// dye decode that read every slot's colour from slot 0, or that paired slot
/// `i`'s id with slot `j`'s colour, produces the right *count* of dyes and the
/// wrong ones. Three copies of one value cannot tell those apart.
fn summary_with(
    campaign: u8,
    level: u8,
    has_guild: bool,
    appearance: u32,
    worn: &[u16],
) -> Vec<u8> {
    let mut blob = vec![0u8; V8_LEN];
    let flags = u16::from(campaign & 0xF) | (u16::from(level & 0x1F) << 4);
    // +0x00 version, +0x02 last outpost, +0x04 last played, +0x08 appearance,
    // +0x0c guild-hall GUID, +0x1c flags, +0x20 pieceCount, +0x25 pieces[5].
    write(&mut blob, 0, &VERSION.to_le_bytes());
    write(&mut blob, 2, &449u16.to_le_bytes());
    write(&mut blob, 8, &appearance.to_le_bytes());
    if has_guild {
        write(&mut blob, 12, &[0xAB; Guid::LEN]);
    }
    write(&mut blob, 28, &flags.to_le_bytes());
    write(&mut blob, 0x20, &[u8::try_from(worn.len()).unwrap()]);
    for (slot, id) in worn.iter().enumerate() {
        let at = 0x25usize.saturating_add(slot.saturating_mul(5));
        write(&mut blob, at, &id.to_le_bytes());
        let &(color, material) = ARMOURED_DYES
            .get(slot)
            .expect("this builder writes at most ARMOURED_DYES.len() pieces");
        write(&mut blob, at.saturating_add(2), &color.to_le_bytes());
        write(&mut blob, at.saturating_add(4), &[material]);
    }
    blob
}

/// An `AtoC 7` struct: `{u32 opcode, u32 trans, Guid, u32 error,
/// wchar_t name[20], u16 count, u16 pad, u8 summary[64]}`.
///
/// `residue` is written into the name slot **after** the terminator, which the
/// repack must refuse to emit.
fn character(trans: u32, name: &str, residue: &str, summary: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&u32::from(opcode::CHARACTER_LIST_DATA).to_le_bytes());
    buf.extend_from_slice(&trans.to_le_bytes());
    buf.extend_from_slice(&[0x11; Guid::LEN]);
    buf.extend_from_slice(&0u32.to_le_bytes());

    let mut slot = vec![0u8; NAME_SLOT_UNITS * 2];
    let mut at = 0usize;
    for unit in name.encode_utf16() {
        write(&mut slot, at, &unit.to_le_bytes());
        at = at.saturating_add(2);
    }
    // The NUL, then the residue after it.
    at = at.saturating_add(2);
    // Whatever fits. The slot is a fixed twenty units and a real record's
    // residue is whatever the client's buffer happened to hold.
    for unit in residue.encode_utf16() {
        if at.saturating_add(2) > slot.len() {
            break;
        }
        write(&mut slot, at, &unit.to_le_bytes());
        at = at.saturating_add(2);
    }
    buf.extend_from_slice(&slot);

    buf.extend_from_slice(&u16::try_from(summary.len()).unwrap().to_le_bytes());
    buf.extend_from_slice(&[0u8; ARRAY_COUNT_PADDING]);
    let mut reserve = vec![0u8; SUMMARY_SLOT_BYTES];
    write(&mut reserve, 0, summary);
    buf.extend_from_slice(&reserve);
    buf
}

/// An `AtoC 17` struct. `short` drops the trailing `unnamed_114`.
fn account(trans: u32, features: &[u32], short: bool) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&u32::from(opcode::ACCOUNT_INFO).to_le_bytes());
    buf.extend_from_slice(&trans.to_le_bytes());
    buf.extend_from_slice(&TERRITORY.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes());
    buf.extend_from_slice(&[0x22; Guid::LEN]);
    buf.extend_from_slice(&[0x33; Guid::LEN]);
    buf.extend_from_slice(&BILLING.to_le_bytes());

    let bytes: Vec<u8> = features.iter().flat_map(|f| f.to_le_bytes()).collect();
    buf.extend_from_slice(&u16::try_from(bytes.len()).unwrap().to_le_bytes());
    buf.extend_from_slice(&[0u8; ARRAY_COUNT_PADDING]);
    let mut reserve = vec![0u8; FEATURES_SLOT_BYTES];
    write(&mut reserve, 0, &bytes);
    buf.extend_from_slice(&reserve);
    // +0x110, a zero-extended four-byte slot.
    buf.extend_from_slice(&0x1bu32.to_le_bytes());
    if !short {
        buf.extend_from_slice(&0u32.to_le_bytes());
    }
    buf
}

/// An `AtoC 3` struct: `{u32 opcode, u32 trans, u32 error}`.
fn complete(trans: u32, error: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&u32::from(opcode::ERROR_RESPONSE).to_le_bytes());
    buf.extend_from_slice(&trans.to_le_bytes());
    buf.extend_from_slice(&error.to_le_bytes());
    buf
}

fn write(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at.saturating_add(bytes.len())].copy_from_slice(bytes);
}

// --- Building a log ---------------------------------------------------------

/// Renders one packet in the `fmt=pkt-2` format: a `P` header, then `H` lines
/// of sixteen bytes with the offset column and the ascii column the reader must
/// not mistake for data.
fn packet(direction: &str, opcode: u16, unpacked: &[u8]) -> String {
    let mut text = format!(
        "P 1 {direction} 0 0 {opcode} {opcode:#x} NAME {} table {}\n",
        unpacked.len(),
        unpacked.len()
    );
    for (row, chunk) in unpacked.chunks(16).enumerate() {
        let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
        // The ascii column is deliberately full of characters that would parse
        // as hex if the reader ever reached it.
        let _ = writeln!(
            text,
            "H {:08x}  {}  |{}|",
            row.saturating_mul(16),
            hex.join(" "),
            "ab".repeat(8)
        );
    }
    text
}

/// The whole login transaction: two characters, the account record, then the
/// completion — with unrelated traffic interleaved, because the link is a
/// subscription feed.
fn login_log() -> String {
    let mut text = String::from("# fmt=pkt-2\n");
    text.push_str(&packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, true)),
    ));
    // `AtoC 11 FriendNotify`. Skipped, not an error.
    text.push_str(&packet("AtoC", 11, &[0u8; 104]));
    // A `CtoS` packet, which is not this direction at all.
    text.push_str(&packet("CtoS", 61, &[0xFFu8; 28]));
    text.push_str(&packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(
            LOGIN_TRANS,
            "Synthetic Bravo",
            "Residue",
            &summary(0, 20, false),
        ),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ACCOUNT_INFO,
        &account(LOGIN_TRANS, &[1, 2, 3, 4, 5], true),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 0),
    ));
    text
}

/// A realistic appearance word: sex 1, height 5, skin colour 3, hair colour
/// 7, face style 9, **primary profession 1**, hair style 11, campaign of
/// origin 0.
///
/// The eight slots and their bit positions are
/// `eden_assets::composite::appearance`'s appearance-slot table;
/// they are written out here rather than
/// imported because this is a *capture* fixture and its job is to state the
/// bytes, not to agree with the unpacker by construction.
///
/// Every slot is chosen: the profession is 1 and the campaign of origin is 0
/// because that is the `(race, profession)` a composite fixture can resolve,
/// and the six cosmetic slots are non-zero precisely so a decode that dropped
/// or masked them would show.
pub(crate) const ARMOURED_APPEARANCE: u32 = 1        // sex
    | (5 << 1)          // height
    | (3 << 5)          // skin colour
    | (7 << 10)         // hair colour
    | (9 << 15)         // face style
    | (1 << 20)         // primary profession
    | (11 << 24); // hair style; campaign of origin at bits 30..31 stays 0

/// Three worn **composite item ids** — not `.dat` file ids.
///
/// Three rather than all five, so that a decode which returned the whole
/// five-slot array instead of the counted prefix produces the wrong number of
/// parts rather than the right one.
pub(crate) const ARMOURED_WORN: [u16; 3] = [6, 7, 8];

/// The `(color, material)` pair written into each `pieces[]` slot's other two
/// fields, one per slot of [`ARMOURED_WORN`].
///
/// **Every byte non-zero, and every pair different from the others.** The
/// first property is what makes a decode that read five bytes as the composite
/// id fail loudly; the second is what makes a decode that lost the slot
/// pairing fail at all.
///
/// Not colours anybody chose to look at: `material` is a palette row and
/// `color` four dye nibbles, and what these decode to is
/// `eden_assets::composite::dye`'s business. This file asserts the pair
/// arrives, not what it means.
pub(crate) const ARMOURED_DYES: [(u16, u8); 3] = [(0xEEE1, 1), (0xEEE2, 2), (0xEEE3, 3)];

/// A one-character login transaction whose character wears
/// [`ARMOURED_WORN`].
///
/// `pub(crate)` because [`crate::geometry`]'s tests replay it: the armour
/// proof needs a card that came out of the replay path rather than one built
/// beside it, and a second copy of this capture builder would be a second
/// chance to disagree with the layout.
pub(crate) fn armoured_login_log() -> String {
    let mut text = String::from(
        "# fmt=pkt-2
",
    );
    text.push_str(&packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(
            LOGIN_TRANS,
            "Synthetic Armoured",
            "",
            &summary_with(1, 20, false, ARMOURED_APPEARANCE, &ARMOURED_WORN),
        ),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ACCOUNT_INFO,
        &account(LOGIN_TRANS, &[1], true),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 0),
    ));
    text
}

fn replayed(capture: &str) -> Transcript {
    replay_login(capture).expect("the log replays")
}

// --- The tests --------------------------------------------------------------

/// The whole path: capture text → unpacked structs → wire → `AtoC::decode` →
/// `PregameCharacters`.
#[test]
fn a_login_transaction_replays_into_a_snapshot() {
    let out = replayed(&login_log());

    // The `CtoS` packet is not counted: only this direction is read.
    assert_eq!(out.packets, 5);
    assert_eq!(out.skipped, 1, "the AtoC 11 is skipped, nothing else");

    let pregame = out.pregame.expect("the transaction completed");
    assert_eq!(pregame.territory(), TERRITORY);
    assert_eq!(pregame.billing(), BILLING);
    assert_eq!(pregame.access_features().len(), 5);

    let cards = pregame.characters();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].campaign, 1);
    assert_eq!(cards[0].level, 20);
    assert!(cards[0].has_guild);
    assert_eq!(cards[0].primary_profession, 1);
    assert_eq!(cards[0].last_outpost, 449);
    assert_eq!(cards[1].campaign, 0);
    assert!(!cards[1].has_guild);
}

/// The appearance word and the worn item ids survive the whole replay:
/// capture text → unpacked struct → wire → `AtoC::decode` →
/// `CharacterSummary::parse` → the card.
///
/// This is the wire half of the armour path; `crate::geometry`'s
/// `a_replayed_character_draws_its_armour` is the other half and it replays
/// this same capture.
///
/// Fails on: a card that keeps carrying the synthetic `1 << 20`; an appearance
/// word masked to its profession bits on the way through; a worn list taken
/// from the five-slot array instead of the counted prefix (four ids instead of
/// three, or five); a `pieces[]` stride other than five, which would read a
/// neighbour's dye bytes into an id; a session machine that stopped copying
/// `worn_dyes` onto the card, or copied them out of order.
///
/// The dye is not dropped: `CharacterCard::dye` carries each slot's other two fields
/// and `eden_client::geometry` composites with them. The two arrays are the
/// same `piece_count`-long prefix, which is asserted here rather than assumed,
/// because the geometry side pairs them **by index**.
#[test]
fn a_replayed_card_carries_the_appearance_word_and_the_worn_item_ids() {
    let pregame = replayed(&armoured_login_log())
        .pregame
        .expect("the transaction completed");
    let cards = pregame.characters();
    assert_eq!(cards.len(), 1);

    let card = cards.first().expect("one card");
    assert_eq!(card.appearance_word, ARMOURED_APPEARANCE);
    assert_eq!(card.worn, ARMOURED_WORN, "the counted prefix");
    assert_eq!(
        card.dye.len(),
        card.worn.len(),
        "worn and dye are one prefix, and the geometry path pairs them by index"
    );
    let pairs: Vec<(u16, u8)> = card
        .dye
        .iter()
        .map(|dye| (dye.color, dye.material))
        .collect();
    assert_eq!(
        pairs, ARMOURED_DYES,
        "each slot's own (color, material), in slot order"
    );
    // The word carries its own professions, so the two readings must agree.
    assert_eq!(card.primary_profession, 1);
}

/// The name stops at its NUL and the residue after it is not emitted.
///
/// Asserted on the repacked **bytes** rather than through the card, because
/// `CharacterName` has no accessor here: `as_str_for_glyph` is confined to
/// `eden-ui`, and this crate names `tracing`.
#[test]
fn the_name_stops_at_its_nul_and_the_residue_is_dropped() {
    let name = "Synthetic Alpha";
    let unpacked = character(LOGIN_TRANS, name, "Residue", &summary(1, 20, true));
    let mut wire = Vec::new();
    super::repack(opcode::CHARACTER_LIST_DATA, &unpacked, &mut wire).expect("the record repacks");

    // opcode(2) + trans(4) + guid(16) + error(4) = 26, then the `u16` count.
    let at = 26;
    let units = u16::from_le_bytes([wire[at], wire[at.saturating_add(1)]]);
    assert_eq!(usize::from(units), name.encode_utf16().count());

    let expected: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let end = at.saturating_add(2).saturating_add(expected.len());
    assert_eq!(
        &wire[at.saturating_add(2)..end],
        &expected[..],
        "the name, and only it"
    );

    // What follows is the summary array's count, not another name unit.
    assert_eq!(
        u16::from_le_bytes([wire[end], wire[end.saturating_add(1)]]),
        u16::try_from(V8_LEN).unwrap()
    );
}

/// The capture's `AtoC 17` is four bytes short of the struct and still decodes.
///
/// The field is unnamed and unread, so the repack supplies zero; the test is
/// here because a reader would otherwise assume the short record is a defect.
#[test]
fn a_short_account_record_still_yields_the_account_fields() {
    for short in [true, false] {
        let mut text = packet(
            "AtoC",
            opcode::CHARACTER_LIST_DATA,
            &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
        );
        text.push_str(&packet(
            "AtoC",
            opcode::ACCOUNT_INFO,
            &account(LOGIN_TRANS, &[1, 2], short),
        ));
        text.push_str(&packet(
            "AtoC",
            opcode::ERROR_RESPONSE,
            &complete(LOGIN_TRANS, 0),
        ));

        let pregame = replayed(&text).pregame.expect("the transaction completed");
        assert_eq!(pregame.access_features().len(), 2, "short = {short}");
    }
}

/// A record on another transaction is discarded, exactly as the client
/// discards one with no matching in-flight transaction.
#[test]
fn a_record_from_another_transaction_is_skipped() {
    let mut text = packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
    );
    text.push_str(&packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(
            RESELECT_TRANS,
            "Synthetic Bravo",
            "",
            &summary(2, 10, false),
        ),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ACCOUNT_INFO,
        &account(LOGIN_TRANS, &[1], true),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 0),
    ));

    let out = replayed(&text);
    assert_eq!(out.skipped, 1);
    assert_eq!(out.pregame.expect("completed").characters().len(), 1);
}

/// The reduced re-select `AtoC 17` cannot blank the login fields.
///
/// The instance following `CtoA 10` carries zeros for both ownership words and
/// an **empty** access feature array; a snapshot rebuilt from it would show
/// the account losing every entitlement at the moment the character changes.
/// The refusal is structural in `PregameCharacters` and it is repeated here as
/// a behaviour, because a replay walks the whole capture and reaches the second
/// instance where a live session simply never re-enters this code.
#[test]
fn a_reduced_reselect_record_cannot_clear_the_login_fields() {
    let mut text = packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
    );
    text.push_str(&packet(
        "AtoC",
        opcode::ACCOUNT_INFO,
        &account(LOGIN_TRANS, &[1, 2, 3, 4, 5], true),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 0),
    ));
    // The re-select half of the log: a reduced `AtoC 17` and its own
    // completion, on a second transaction.
    text.push_str(&packet(
        "AtoC",
        opcode::ACCOUNT_INFO,
        &account(RESELECT_TRANS, &[], true),
    ));
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(RESELECT_TRANS, 0),
    ));

    let pregame = replayed(&text)
        .pregame
        .expect("the login transaction completed");
    assert_eq!(pregame.access_features().len(), 5);
    assert_eq!(pregame.characters().len(), 1);
}

/// A login transaction that completed with a non-zero net error is reported,
/// not silently rendered as an empty account.
#[test]
fn a_refused_login_is_reported() {
    let mut text = packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
    );
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 12),
    ));

    match replay_login(&text) {
        Err(TranscriptError::Session(SessionError::LoginRefused { error })) => {
            assert_eq!(error, 12);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A completion with no `AtoC 17` has no account-level fields to frame the
/// characters with, and fabricating them is what `PregameCharacters`'
/// single constructor exists to prevent.
#[test]
fn a_completion_with_no_account_info_is_reported() {
    let mut text = packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
    );
    text.push_str(&packet(
        "AtoC",
        opcode::ERROR_RESPONSE,
        &complete(LOGIN_TRANS, 0),
    ));

    assert!(matches!(
        replay_login(&text),
        Err(TranscriptError::Session(SessionError::AccountInfoMissing))
    ));
}

/// A capture that stops mid-transaction yields no snapshot and no error.
///
/// There is no count and no terminator on this wire, so an incomplete list is
/// indistinguishable from a short one until the transaction completes. `None`
/// is the honest answer.
#[test]
fn an_incomplete_transaction_yields_no_snapshot() {
    let text = packet(
        "AtoC",
        opcode::CHARACTER_LIST_DATA,
        &character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false)),
    );

    let out = replayed(&text);
    assert_eq!(out.packets, 1);
    assert!(out.pregame.is_none());
}

/// A torn tail is skipped rather than failed on.
#[test]
fn malformed_lines_are_skipped() {
    let mut text = String::from("P\nP 1\nP 1 AtoC\nH\nH 00\nnot a line at all\n");
    text.push_str(&login_log());
    text.push_str("P 9 AtoC 0 0 7 0x7 NAME 136 table 136\nH 00000000  zz zz  |..|\n");

    let out = replayed(&text);
    assert!(out.pregame.is_some(), "the good half still replays");
}

/// A struct that ends before a field the repack must read is reported with the
/// opcode and nothing else.
#[test]
fn a_truncated_struct_is_reported_with_its_opcode() {
    let mut unpacked = character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false));
    unpacked.truncate(40);
    let text = packet("AtoC", opcode::CHARACTER_LIST_DATA, &unpacked);

    match replay_login(&text) {
        Err(TranscriptError::Truncated { opcode, .. }) => {
            assert_eq!(opcode, opcode::CHARACTER_LIST_DATA);
        }
        other => panic!("expected a truncation, got {other:?}"),
    }
}

/// An array count past its fixed slot is refused before anything is copied.
#[test]
fn an_array_count_past_its_slot_is_refused() {
    let mut unpacked = character(LOGIN_TRANS, "Synthetic Alpha", "", &summary(1, 20, false));
    // +0x44 is the summary count.
    write(&mut unpacked, 0x44, &200u16.to_le_bytes());
    let text = packet("AtoC", opcode::CHARACTER_LIST_DATA, &unpacked);

    match replay_login(&text) {
        Err(TranscriptError::ArrayOverSlot {
            opcode,
            count,
            slot,
        }) => {
            assert_eq!(opcode, opcode::CHARACTER_LIST_DATA);
            assert_eq!(count, 200);
            assert_eq!(slot, SUMMARY_SLOT_BYTES);
        }
        other => panic!("expected an over-slot array, got {other:?}"),
    }
}

/// A name filling the whole slot with no terminator is refused **by the
/// decoder**, which is where `NAME_BOUND` lives.
#[test]
fn an_unterminated_name_is_refused_by_the_decoders_own_bound() {
    let unpacked = character(
        LOGIN_TRANS,
        &"S".repeat(NAME_SLOT_UNITS),
        "",
        &summary(1, 20, false),
    );
    let text = packet("AtoC", opcode::CHARACTER_LIST_DATA, &unpacked);

    assert!(matches!(
        replay_login(&text),
        Err(TranscriptError::Decode(_))
    ));
}

/// An empty capture is not an error, and it is not a snapshot either.
#[test]
fn an_empty_log_is_not_an_error() {
    let out = replayed("");
    assert_eq!(out.packets, 0);
    assert!(out.pregame.is_none());
}
