//! `ui_strings` against synthetic text files (the `Id`/`Numbered` keys).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::panic,
    reason = "test fixtures"
)]

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    CACHE_CAP, FETCH_RETRY, FileIdTable, Landed, Language, NotServed, Resolver, StringError,
    StringKey, StringService, StringServiceError, TextFiles, UiText, file_id_table, path_file_id,
};
use crate::retail_dat::plain;
use crate::ui_art::RunContent;

/// Records per synthetic file, and files per language: ids `0..16`.
const SPF: u32 = 4;
const FILES: u32 = 4;

/// A never-drawn marker that must not reach any `{:?}` or error text.
const SENTINEL: &str = "Zq9Sentinel";

/// One record as it sits on disk.
enum Rec {
    Text(String),
    Absent,
    /// Bit-packed: in retail, exactly the encrypted set.
    Packed,
}

fn file_bytes(language: u8, index: u8, records: &[Rec]) -> Vec<u8> {
    assert_eq!(records.len(), SPF as usize);
    raw_file(language, index, records)
}

/// A text file of any record count (the clock fixture's layout).
fn raw_file(language: u8, index: u8, records: &[Rec]) -> Vec<u8> {
    let mut out = Vec::new();
    for rec in records {
        let (base, bits, payload): (u16, u8, Vec<u8>) = match rec {
            Rec::Text(s) => (0, 16, s.encode_utf16().flat_map(u16::to_le_bytes).collect()),
            Rec::Absent => (0, 16, Vec::new()),
            Rec::Packed => (0x100, 8, vec![0x41, 0x42]),
        };
        let size = u16::try_from(6 + payload.len()).unwrap();
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&base.to_le_bytes());
        out.push(bits);
        out.push(0);
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&[language, index]);
    out
}

fn text(s: &str) -> Rec {
    Rec::Text(s.to_owned())
}

/// Language 0 files 0, 1 and 3, and language 1 file 0; nothing else.
fn fixture() -> Files {
    let mut files = HashMap::new();
    files.insert(
        (0, 0),
        file_bytes(
            0,
            0,
            &[text("Cancel"), text("x%num1%y"), Rec::Absent, Rec::Packed],
        ),
    );
    files.insert(
        (1, 0),
        file_bytes(
            1,
            0,
            &[text("Abbrechen"), text("n%num1%"), Rec::Absent, Rec::Absent],
        ),
    );
    files.insert(
        (0, 1),
        file_bytes(
            0,
            1,
            &[
                // 0x1F survives the fixup pass (which drops 1 and 3) and is
                // blanked by the blanking rule; 0x05 is refused by the fixup pass.
                text(&format!("{SENTINEL}\u{1f}")),
                text("<c=#ff0000>red</c>"),
                text("%num1%"),
                text(&format!("\u{5}{SENTINEL}")),
            ],
        ),
    );
    // The character-select slot line's shape (retail 0xa373, num1 = slot
    // total, num2 = characters): two numbers, the plural
    // keyed by the one written before the word.
    files.insert(
        (0, 3),
        file_bytes(
            0,
            3,
            &[
                text("%num2% of %num1% Slot[s] in Use"),
                text("Level: %num1%"),
                // The delete prompt's shape (0x1d5), plus the slot marker
                // unit as TABLE text: it must stay text.
                text("Delete \"%str1%\"\u{FDD0}"),
                // The profession pair's shape (0x2ff).
                text("%str1%/%str2%"),
            ],
        ),
    );
    Files {
        bytes: files,
        gate: None,
        panic: false,
    }
}

struct Files {
    bytes: HashMap<(u8, u32), Vec<u8>>,
    /// When set, every load waits for one unit from here.
    gate: Option<Mutex<Receiver<()>>>,
    panic: bool,
}

impl TextFiles for Files {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        if let Some(gate) = &self.gate
            && gate.lock().unwrap().recv().is_err()
        {
            return Ok(None);
        }
        assert!(!self.panic, "the worker dies here");
        Ok(self.bytes.get(&(language.0, file_index)).cloned())
    }
}

fn service(files: Files) -> StringService {
    StringService::spawn(
        files,
        SPF,
        FILES,
        Language::ENGLISH,
        vec![Language(0), Language(1)],
    )
    .expect("a thread")
}

/// Polls until `n` results have landed, or fails after a while.
fn wait(s: &mut StringService, n: usize) -> Vec<Landed> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut got = Vec::new();
    while got.len() < n {
        got.extend(s.poll());
        assert!(
            Instant::now() < deadline,
            "only {} of {n} landed",
            got.len()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    got
}

fn one(s: &mut StringService, key: StringKey) -> Result<Arc<UiText>, StringError> {
    s.request(key);
    let got = wait(s, 1);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].key, key);
    got[0].result.clone()
}

#[test]
fn the_module_never_names_the_logging_crate() {
    let source = include_str!("../ui_strings.rs");
    let forbidden = [
        ["tra", "cing"].concat(),
        ["print", "ln!"].concat(),
        ["dbg", "!"].concat(),
        ["log", "::"].concat(),
    ];
    for line in source.lines() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for needle in &forbidden {
            assert!(
                !line.contains(needle.as_str()),
                "ui_strings.rs names {needle}"
            );
        }
    }
}

/// `TableText` is minted in one place: `finish`, on table-lookup units. The
/// `compile_fail` doctest on the type covers callers outside the module.
#[test]
fn table_text_is_minted_only_by_the_service() {
    let needle = ["TableText::", "from_lookup("].concat();
    let source = include_str!("../ui_strings.rs");
    let calls: Vec<usize> = source
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//") && l.contains(needle.as_str()))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(calls.len(), 1, "one call site");
    // ...and it is inside `fn finish`: after its signature, before the
    // function's closing brace at column 0.
    let lines: Vec<&str> = source.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("fn finish("))
        .expect("fn finish");
    let end = start
        + lines[start..]
            .iter()
            .position(|l| *l == "}")
            .expect("finish ends");
    assert!(
        (start..end).contains(&calls[0]),
        "the call site is in finish()"
    );
    // The `pub(crate)` Template methods that take a TableText are consumers:
    // they cannot mint one.
    let art = include_str!("../ui_art.rs");
    assert!(art.contains("fn then_table(mut self, text: crate::ui_strings::TableText)"));
    for (file, text) in [
        ("ui_art.rs", include_str!("../ui_art.rs")),
        ("lib.rs", include_str!("../lib.rs")),
    ] {
        assert!(!text.contains("from_lookup"), "{file} mints a TableText");
    }
    // No leaked 'static forged from runtime units (the residual case).
    assert!(!source.contains(["Box::", "leak"].concat().as_str()));
}

#[test]
fn an_id_resolves_to_its_table_text() {
    let mut s = service(fixture());
    let t = one(&mut s, StringKey::Id(0)).expect("resolves");
    assert_eq!(plain(&t), "Cancel");
}

#[test]
fn table_markup_is_honoured() {
    let mut s = service(fixture());
    let t = one(&mut s, StringKey::Id(5)).expect("resolves");
    assert_eq!(plain(&t), "red");
    assert_eq!(t.rich().runs[0].style.colour, Some([0xff, 0, 0, 0xff]));
}

/// A [`StringKey::Plain`] key draws its markup as characters (the plain text control).
#[test]
fn a_plain_key_ignores_markup() {
    let mut s = service(fixture());
    let t = one(&mut s, StringKey::Plain(5)).expect("resolves");
    let text = plain(&t);
    assert_eq!(text, "<c=#ff0000>red</c>");
    let t = one(&mut s, StringKey::Plain(0)).expect("resolves");
    assert_eq!(plain(&t), "Cancel");
}

#[test]
fn each_failure_has_its_kind() {
    let mut s = service(fixture());
    assert_eq!(
        one(&mut s, StringKey::Id(2)).unwrap_err(),
        StringError::Absent
    );
    assert_eq!(
        one(&mut s, StringKey::Id(3)).unwrap_err(),
        StringError::Encrypted
    );
    assert_eq!(
        one(&mut s, StringKey::Id(16)).unwrap_err(),
        StringError::OutOfRange
    );
    // File 2 is not in the fixture.
    assert_eq!(
        one(&mut s, StringKey::Id(8)).unwrap_err(),
        StringError::NoTable
    );
    // The blanking rule: a unit below 0x20 other than \n blanks the string.
    assert_eq!(
        one(&mut s, StringKey::Id(4)).unwrap_err(),
        StringError::Blanked
    );
    // A unit the fixup pass refuses: kind only.
    assert_eq!(
        one(&mut s, StringKey::Id(7)).unwrap_err(),
        StringError::Malformed
    );
}

#[test]
fn a_numbered_key_fills_its_nums_with_digits() {
    let mut s = service(fixture());
    let key = StringKey::numbered(1, &[1234]).expect("one value");
    let t = one(&mut s, key).expect("resolves");
    assert_eq!(plain(&t), "x1,234y");
}

/// "N of M Character Slots in Use" is a `Numbered` key: both numbers fill in
/// any order, and the plural follows the number before the word
/// (`[plur]`/`[sing]` from substitution, in fixup).
#[test]
fn a_two_number_template_fills_both_and_pluralises() {
    let mut s = service(fixture());
    let mut slots = |total: u32, used: u32| {
        let key = StringKey::numbered(12, &[total, used]).expect("two values");
        plain(&one(&mut s, key).expect("resolves"))
    };
    assert_eq!(slots(8, 3), "3 of 8 Slots in Use");
    assert_eq!(slots(1, 1), "1 of 1 Slot in Use");
    assert_eq!(slots(1, 4), "4 of 1 Slot in Use", "the plural is num1's");
    assert_eq!(slots(1000, 12), "12 of 1,000 Slots in Use");
    let level = StringKey::numbered(13, &[20]).expect("one value");
    assert_eq!(plain(&one(&mut s, level).expect("resolves")), "Level: 20");
}

/// Runs as text, with a slot written `{n}`.
fn shape(t: &UiText) -> String {
    t.rich()
        .runs
        .iter()
        .map(|r| match &r.content {
            RunContent::Text(c) => c.iter().collect::<String>(),
            RunContent::Slot(n) => format!("{{{n}}}"),
        })
        .collect()
}

/// An unfilled `%strN%` is `RunContent::Slot(N - 1)` for `eden-ui` to fill;
/// the marker unit written in table text is not a slot.
#[test]
fn an_unfilled_str_placeholder_is_a_slot() {
    let mut s = service(fixture());
    let t = one(&mut s, StringKey::Id(14)).expect("resolves");
    assert_eq!(shape(&t), "Delete \"{0}\"\u{FDD0}");
    let slots = |t: &UiText| {
        t.rich()
            .runs
            .iter()
            .filter(|r| matches!(r.content, RunContent::Slot(_)))
            .count()
    };
    assert_eq!(slots(&t), 1);
    let t = one(&mut s, StringKey::Id(15)).expect("resolves");
    assert_eq!(shape(&t), "{0}/{1}");
    // A Numbered key's unfilled `%strN%` is a slot too.
    let key = StringKey::numbered(15, &[7]).expect("one value");
    assert_eq!(shape(&one(&mut s, key).expect("resolves")), "{0}/{1}");
}

/// Inner table ids fill `%strN%` as template text (markup honoured, loaded
/// from their own files); the rest stay slots.
#[test]
fn a_nested_key_fills_its_str_placeholders_from_the_table() {
    let mut s = service(fixture());
    let key = StringKey::nested(15, &[0, 5]).expect("two ids");
    let t = one(&mut s, key).expect("resolves");
    assert_eq!(shape(&t), "Cancel/red");
    let red = t.rich().runs.last().expect("a run");
    assert_eq!(red.style.colour, Some([0xff, 0, 0, 0xff]));
    let key = StringKey::nested(15, &[0]).expect("one id");
    assert_eq!(shape(&one(&mut s, key).expect("resolves")), "Cancel/{1}");
}

/// The error tags colour just the inner string they are round, with and
/// without an outer string; a failed inner id fails the key, an unused one
/// does not. **Fails if** the tags are drawn as text, or reach past their
/// string.
#[test]
fn a_warned_key_colours_the_inner_strings_in_the_error_tags() {
    let mut s = service(fixture());
    let named: Vec<u16> = "Warning".encode_utf16().collect();
    let red = s
        .palette()
        .named(&named)
        .map(crate::chat::channel::colour::rgba);
    assert!(red.is_some());
    let mut runs = |id, strs, warned| {
        let t = one(&mut s, StringKey::Warned { id, strs, warned }).expect("resolves");
        let mut out: Vec<(String, bool)> = Vec::new();
        for r in &t.rich().runs {
            let RunContent::Text(c) = &r.content else {
                panic!("a slot");
            };
            let warn = r.style.colour == red;
            assert!(warn || r.style.colour.is_none());
            match out.last_mut() {
                Some(last) if last.1 == warn => last.0.extend(c.iter()),
                _ => out.push((c.iter().collect(), warn)),
            }
        }
        out
    };
    let run = |t: &str, warn| (t.to_owned(), warn);
    assert_eq!(
        runs(Some(15), [0, 0], [true, false]),
        [run("Cancel", true), run("/Cancel", false)]
    );
    assert_eq!(
        runs(Some(15), [0, 0], [false, true]),
        [run("Cancel/", false), run("Cancel", true)]
    );
    assert_eq!(
        runs(Some(15), [0, 0], [false; 2]),
        [run("Cancel/Cancel", false)]
    );
    assert_eq!(runs(None, [0, 2], [true; 2]), [run("Cancel", true)]);
    let key = |id| StringKey::Warned {
        id,
        strs: [0, 2],
        warned: [true; 2],
    };
    assert_eq!(one(&mut s, key(Some(15))).unwrap_err(), StringError::Absent);
    assert_eq!(
        (key(Some(15)).table_id(), key(None).table_id()),
        (Some(15), Some(0))
    );
}

/// An Eden sentence with a client string as its `%str1%` (GWToolbox's
/// `Resources::GetCampaignName` in "%s (...)"): the table text, markup
/// dropped, and the number; a failed id leaves the word empty.
#[test]
fn an_eden_ids_key_puts_client_words_into_eden_text() {
    let mut s = service(fixture());
    let key = |id| StringKey::EdenIds {
        text: crate::eden_text::EdenText::CompletionCampaign,
        nums: [7, 9, 78, 0, 0],
        ids: [Some(id), None],
    };
    let tail = " (7 of 9 completed) - 78%";
    assert_eq!(
        plain(&one(&mut s, key(0)).expect("resolves")),
        format!("Cancel{tail}")
    );
    assert_eq!(
        plain(&one(&mut s, key(5)).expect("resolves")),
        format!("red{tail}")
    );
    assert_eq!(plain(&one(&mut s, key(2)).expect("resolves")), tail);
}

/// A nested key with `%num1%` fills both kinds of placeholder.
#[test]
fn a_nested_numbered_key_fills_strs_and_num1() {
    let mut s = service(fixture());
    let key = StringKey::nested_numbered(13, &[0], 20).expect("one id");
    assert_eq!(shape(&one(&mut s, key).expect("resolves")), "Level: 20");
    let key = StringKey::nested_numbered(15, &[0, 5], 20).expect("two ids");
    assert_eq!(shape(&one(&mut s, key).expect("resolves")), "Cancel/red");
    assert_eq!(key.table_id(), Some(15));
    assert_eq!(StringKey::nested_numbered(15, &[0; 4], 1), None);
}

/// An inner id fails the whole key with its own kind; more than three inner
/// ids is refused.
#[test]
fn a_nested_key_fails_with_its_inner_ids_kind() {
    let mut s = service(fixture());
    let fails = |s: &mut StringService, strs: &[u32]| {
        one(s, StringKey::nested(15, strs).expect("<= 3")).unwrap_err()
    };
    assert_eq!(fails(&mut s, &[0, 2]), StringError::Absent);
    assert_eq!(fails(&mut s, &[3]), StringError::Encrypted);
    assert_eq!(fails(&mut s, &[0, 16]), StringError::OutOfRange);
    // File 2 is not in the fixture.
    assert_eq!(fails(&mut s, &[8]), StringError::NoTable);
    assert_eq!(StringKey::nested(15, &[0; 4]), None);
    let long = StringKey::Nested {
        id: 15,
        strs: [0; super::MAX_NESTED],
        count: 4,
    };
    assert_eq!(one(&mut s, long).unwrap_err(), StringError::Malformed);
    assert_eq!(long.id(), 15);
}

/// Records per file in the clock fixture: the clock template `0x46a` is
/// record 2 of file 141 (`141 * 8 + 2`); a file index is one byte.
const CLOCK_SPF: u32 = 8;

/// A table with the clock template, a label (id 0), an absent id (1) and an
/// encrypted one (2).
fn clock_service() -> StringService {
    let mut records: Vec<Rec> = (0..CLOCK_SPF).map(|_| Rec::Absent).collect();
    records[0] = text("Label");
    records[2] = Rec::Packed;
    let mut bytes = HashMap::new();
    bytes.insert((0, 0), raw_file(0, 0, &records));
    let mut records: Vec<Rec> = (0..CLOCK_SPF).map(|_| Rec::Absent).collect();
    records[2] = text("%str1%:%str2%");
    bytes.insert((0, 141), raw_file(0, 141, &records));
    let files = Files {
        bytes,
        gate: None,
        panic: false,
    };
    StringService::spawn(files, CLOCK_SPF, 142, Language::ENGLISH, vec![Language(0)])
        .expect("a thread")
}

/// The timer: `%02i` minutes and seconds; wider minutes print in full; no slot.
#[test]
fn a_clock_prints_minutes_and_seconds() {
    let mut s = clock_service();
    for (secs, want) in [
        (0, "00:00"),
        (59, "00:59"),
        (60, "01:00"),
        (3599, "59:59"),
        (6000, "100:00"),
    ] {
        let t = one(&mut s, StringKey::clock(None, secs)).expect("resolves");
        assert_eq!(shape(&t), want, "{secs} s");
    }
    assert_eq!(StringKey::clock(None, 5).id(), 0x46a);
}

/// The hide-UI control: the label, one space, the clock. A failed label fails
/// the whole key with its kind, and the label is the id drawn.
#[test]
fn a_labelled_clock_is_label_space_clock() {
    let mut s = clock_service();
    let t = one(&mut s, StringKey::clock(Some(0), 10)).expect("resolves");
    assert_eq!(shape(&t), "Label 00:10");
    assert_eq!(StringKey::clock(Some(0), 10).id(), 0);
    let fails =
        |s: &mut StringService, label| one(s, StringKey::clock(Some(label), 1)).unwrap_err();
    assert_eq!(fails(&mut s, 1), StringError::Absent);
    assert_eq!(fails(&mut s, 2), StringError::Encrypted);
    assert_eq!(fails(&mut s, 5000), StringError::OutOfRange);
}

#[test]
fn numbered_zeroes_the_unused_tail_and_refuses_seven() {
    assert_eq!(
        StringKey::numbered(9, &[1, 2]),
        Some(StringKey::Numbered {
            id: 9,
            nums: [1, 2, 0, 0, 0, 0],
            count: 2
        })
    );
    assert_eq!(StringKey::numbered(9, &[0; 7]), None);
    let mut s = service(fixture());
    let bad = StringKey::Numbered {
        id: 1,
        nums: [0; 6],
        count: 7,
    };
    assert_eq!(one(&mut s, bad).unwrap_err(), StringError::Malformed);
}

#[test]
fn a_key_in_flight_is_asked_for_once() {
    let mut s = service(fixture());
    s.request(StringKey::Id(0));
    s.request(StringKey::Id(0));
    let got = wait(&mut s, 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(got.len() + s.poll().len(), 1);
}

#[test]
fn poll_never_waits_on_a_stalled_worker() {
    let (go, gate) = channel();
    let mut files = fixture();
    files.gate = Some(Mutex::new(gate));
    let mut s = service(files);
    s.request(StringKey::Id(0));
    let start = Instant::now();
    for _ in 0..100 {
        assert!(s.poll().is_empty());
    }
    assert!(start.elapsed() < Duration::from_millis(500), "poll blocked");
    go.send(()).unwrap();
    assert!(wait(&mut s, 1)[0].result.is_ok());
}

#[test]
fn a_language_switch_drops_the_old_epoch_and_relands() {
    let (go, gate) = channel();
    let mut files = fixture();
    files.gate = Some(Mutex::new(gate));
    let mut s = service(files);
    s.request(StringKey::Id(0));
    assert_eq!(s.epoch(), 0);
    s.set_language(Language(1));
    assert_eq!(s.epoch(), 1);
    // The old job loads (gate 1) and lands under epoch 0: dropped. The
    // re-request loads language 1's file (gate 2).
    s.request(StringKey::Id(0));
    go.send(()).unwrap();
    go.send(()).unwrap();
    let got = wait(&mut s, 1);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].epoch, 1);
    assert_eq!(plain(got[0].result.as_ref().unwrap()), "Abbrechen");
    std::thread::sleep(Duration::from_millis(50));
    assert!(s.poll().is_empty(), "the epoch-0 result never lands");
}

#[test]
fn a_dead_worker_fails_every_pending_key_once_and_every_later_one() {
    let mut files = fixture();
    files.panic = true;
    let mut s = service(files);
    s.request(StringKey::Id(0));
    s.request(StringKey::Id(1));
    let got = wait(&mut s, 2);
    assert_eq!(got.len(), 2);
    assert!(
        got.iter()
            .all(|l| l.result == Err(StringError::ServiceStopped))
    );
    std::thread::sleep(Duration::from_millis(20));
    assert!(s.poll().is_empty(), "once");
    assert_eq!(
        one(&mut s, StringKey::Id(2)).unwrap_err(),
        StringError::ServiceStopped
    );
}

#[test]
fn unavailable_fails_every_id_with_no_table_once() {
    let mut s = StringService::unavailable();
    s.request(StringKey::Id(7));
    s.request(StringKey::Id(7));
    let got = s.poll();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].result.clone().unwrap_err(), StringError::NoTable);
    assert!(s.poll().is_empty());
    assert_eq!(s.languages(), []);
    assert_eq!(s.next_language(), Language::ENGLISH);
}

#[test]
fn next_language_cycles_the_populated_rows() {
    let mut s = service(fixture());
    assert_eq!(s.next_language(), Language(1));
    s.set_language(Language(1));
    assert_eq!(s.next_language(), Language(0));
}

/// A source whose first fetch fails, then serves the fixture.
struct FailsOnce(Files, std::cell::Cell<bool>);

impl TextFiles for FailsOnce {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        if self.1.replace(true) {
            self.0.file(language, file_index)
        } else {
            Err(NotServed)
        }
    }
}

/// A text file whose fetch failed once (a lost connection) is fetched again
/// after [`FETCH_RETRY`], not given up; before that it is left alone.
/// Catches a passing failure that leaves the file's strings as digits until the
/// restart.
#[test]
fn a_file_that_was_not_served_is_fetched_again() {
    let mut r = Resolver::new(FailsOnce(fixture(), false.into()), SPF, FILES);
    let ask = |r: &mut Resolver<FailsOnce>| {
        r.resolve(Language::ENGLISH, StringKey::Id(0))
            .map(|t| plain(&t))
    };
    assert_eq!(ask(&mut r), Err(StringError::NotServed));
    assert_eq!(ask(&mut r), Err(StringError::NotServed), "left alone");
    for tried in r.not_served.values_mut() {
        *tried = tried.checked_sub(FETCH_RETRY).expect("an uptime past it");
    }
    assert_eq!(ask(&mut r), Ok("Cancel".to_owned()));
}

#[test]
fn the_result_cache_is_bounded() {
    let mut r = Resolver::new(fixture(), SPF, FILES);
    for n in 0..=u32::try_from(CACHE_CAP).unwrap() {
        let key = StringKey::numbered(6, &[n]).unwrap();
        r.resolve(Language::ENGLISH, key).expect("resolves");
    }
    assert_eq!(r.cache.len(), CACHE_CAP);
    assert_eq!(r.order.len(), CACHE_CAP);
}

/// The sentinel: a string carrying a marker as its first units fails, and
/// neither the error nor any `{:?}` on the way carries it.
#[test]
fn no_error_or_debug_carries_the_strings_text() {
    let mut s = service(fixture());
    // Id 4 is blanked; id 7 is malformed at a unit just before the sentinel.
    for key in [StringKey::Id(4), StringKey::Id(7)] {
        s.request(key);
        let landed = wait(&mut s, 1).remove(0);
        let error = landed.result.clone().unwrap_err();
        let len = SENTINEL.len().to_string();
        for shown in [
            format!("{error}"),
            format!("{error:?}"),
            format!("{landed:?}"),
            format!("{s:?}"),
        ] {
            assert!(!shown.contains(SENTINEL), "{shown}");
            assert!(
                !shown.contains("0x0005") && !shown.contains(&len),
                "{shown}"
            );
        }
    }
    let ok = one(&mut s, StringKey::Id(0)).unwrap();
    assert_eq!(format!("{ok:?}"), "UiText { .. }");
}

/// A `Wire` string's wire runs are slots `0..`, at most 256 (a slot index is a
/// `u8`); the 257th is refused, never wrapped onto slot 0.
#[test]
fn a_wire_string_has_at_most_256_wire_runs() {
    use eden_text::{Resolved, Run};
    let runs = |n: usize| Resolved {
        runs: (0..n)
            .flat_map(|_| {
                [
                    Run {
                        origin: eden_text::Origin::Template,
                        text: vec![u16::from(b'-')],
                    },
                    Run {
                        origin: eden_text::Origin::Coded,
                        text: vec![u16::from(b'x')],
                    },
                ]
            })
            .collect(),
    };
    let t = super::finish(
        &runs(256),
        (Language::ENGLISH, &eden_text::markup::Palette::CLIENT),
        true,
        false,
    )
    .expect("256 fit");
    assert_eq!(t.params().len(), 256);
    assert!(shape(&t).ends_with("-{255}"));
    assert_eq!(
        super::finish(
            &runs(257),
            (Language::ENGLISH, &eden_text::markup::Palette::CLIENT),
            true,
            false
        )
        .unwrap_err(),
        StringError::Malformed
    );
    // The same runs as an authored key: no params, the text stays text.
    let t = super::finish(
        &runs(257),
        (Language::ENGLISH, &eden_text::markup::Palette::CLIENT),
        false,
        false,
    )
    .expect("authored");
    assert_eq!(t.params(), []);
}

/// **A number inside a tag is the tag's value**: the answers of a dialog whose
/// ids are parameters. It is no slot, and the text around it is as it was. A
/// name there, whatever it holds, gives neither an id nor markup.
///
/// Fails when digits in a tag are kept as a slot, or any text is taken as it is.
#[test]
fn a_number_in_a_tag_is_its_value_and_a_name_is_not() {
    const BODY: &str = "Go, %str1%?<a=[nosep]%num1%>Yes %num2%</a><a=[nosep]%num2%>No</a>";
    let finished = |template: &str, name: &str, nums: [u32; 2]| {
        struct One(Vec<u16>);
        impl eden_text::TemplateSource for One {
            fn template(&self, _: u32) -> Option<Vec<u16>> {
                Some(self.0.clone())
            }
        }
        let [a, b] = nums.map(|value| u16::try_from(value).expect("one word"));
        let mut units = vec![0x100, 0x107];
        units.extend(name.encode_utf16());
        units.extend([0x1, 0x101, 0x100 + a, 0x102, 0x100 + b, 0x0]);
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let string = eden_text::parse(&bytes).expect("parses");
        let table = One(template.encode_utf16().collect());
        let resolved = eden_text::substitute(&string, &table).expect("fills");
        let palette = eden_text::markup::Palette::CLIENT;
        super::finish(&resolved, (Language::ENGLISH, &palette), true, false).expect("finishes")
    };
    let ids = |t: &UiText| t.rich().anchors.iter().map(|a| a.id).collect::<Vec<_>>();

    let t = finished(BODY, "Bo", [129, 152]);
    assert_eq!(ids(&t), [Some(129), Some(152)]);
    assert_eq!(shape(&t), "Go, {0}?Yes {1}No");
    assert_eq!(t.params().len(), 2, "the name and the drawn number");
    // Over a thousand, with the separators off and on: a separator ends it.
    let t = finished(BODY, "Bo", [1_234, 20_000]);
    assert_eq!(ids(&t), [Some(1_234), Some(20_000)]);
    let t = finished("<a=%num1%>x</a>", "Bo", [1_234, 1]);
    assert_eq!((ids(&t), shape(&t)), (vec![Some(1)], "x".to_owned()));

    let hostile = ["1><img=5", "1><c=#ff0000", "0x81", "@Label", "1 color=2"];
    for name in hostile {
        let t = finished("<a=%str1%>x</a> %num1%", name, [7, 1]);
        assert_eq!(ids(&t), [None], "{name}");
        assert_eq!(shape(&t), "x {1}", "{name}");
        assert_eq!(t.rich().runs[0].style.colour, None, "{name}");
    }
    let t = finished("<a=%str1%>x</a>", "42", [7, 1]);
    assert_eq!(ids(&t), [Some(42)]);

    // A parameter in an answer's own text belongs to the answer.
    let t = finished(
        "Go?<br><a=5>Pay %num1% gold</a><a=6>Ask %str1%</a> %num2%",
        "Bo",
        [150, 3],
    );
    let answers: Vec<_> = t.anchor_texts();
    let shown: Vec<_> = answers
        .iter()
        .map(|(id, text)| {
            let runs = &text.rich().runs;
            assert!(runs.iter().all(|r| r.style.anchor.is_none()));
            let slot = runs.iter().find_map(|r| match r.content {
                RunContent::Slot(n) => Some(usize::from(n)),
                RunContent::Text(_) => None,
            });
            (
                *id,
                shape(text),
                text.params()[slot.expect("a slot")].clone(),
            )
        })
        .collect();
    let value = super::ParamText::expected;
    assert_eq!(
        shown,
        [
            (Some(5), "Pay {0} gold".to_owned(), value("150")),
            (Some(6), "Ask {1}".to_owned(), value("Bo")),
        ]
    );
}

/// `submit_wire` keeps, `request` resolves, `release` forgets (a later
/// `request` is ignored), and past `MAX_WIRES` the oldest text is dropped. A
/// `Wire` key alone resolves nothing.
#[test]
fn wire_text_is_kept_from_submit_to_release() {
    let mut s = service(fixture());
    // `0x100 0x107 "Zq9" 0x1 0x0`: id 0 ("Cancel", no %str1%) with a literal.
    let mut units = vec![0x100, 0x107];
    units.extend(SENTINEL.encode_utf16());
    units.extend([0x1, 0x0]);
    let h = s.submit_wire(super::WireText::from_wire(units.clone()));
    assert_eq!(s.wires(), 1);
    let t = one(&mut s, StringKey::Wire(h)).expect("resolves");
    assert_eq!(shape(&t), "Cancel");
    assert!(!format!("{t:?} {s:?} {:?}", t.params()).contains(SENTINEL));
    s.release(h);
    assert_eq!(s.wires(), 0);
    s.request(StringKey::Wire(h));
    std::thread::sleep(Duration::from_millis(20));
    assert!(s.poll().is_empty(), "a released handle resolves nothing");
    for _ in 0..=super::MAX_WIRES {
        s.submit_wire(super::WireText::from_wire(units.clone()));
    }
    assert_eq!(s.wires(), super::MAX_WIRES);
    // Malformed wire units fail by kind only.
    let bad = s.submit_wire(super::WireText::from_wire(vec![0x41, 0x0]));
    assert_eq!(
        one(&mut s, StringKey::Wire(bad)).unwrap_err(),
        StringError::Malformed
    );
    assert_eq!(StringKey::Wire(bad).table_id(), None);
}

/// A wire string asked for goes through the Obfuscator's
/// swaps once they are set, and not before.
#[test]
fn a_wire_string_takes_the_name_swaps() {
    use crate::qol::hide_names::{HideNames, HidePrefs, Seen};
    let mut s = StringService::unavailable();
    let prefs = HidePrefs {
        enabled: true,
        rename_friends: true,
        rename_others: true,
        rename_self: false,
    };
    let mut names = HideNames::new(prefs, 1);
    let bo: Vec<u16> = "Bo".encode_utf16().collect();
    let seen = Seen {
        in_char_select: false,
        map_loaded: true,
        own: &[],
        friends: &[],
    };
    let swap = names.name(&bo, seen).expect("swapped");
    let coded = |name: &[u16]| {
        let mut units = vec![0xaa9, 0x107];
        units.extend_from_slice(name);
        units.extend([0x1, 0x0]);
        units
    };
    let text = super::WireText::from_wire(coded(&bo));
    assert_eq!(s.rewritten(&text).units(), coded(&bo).as_slice());
    s.set_name_rewrite(Some(Arc::new(names.rewrite())));
    assert_eq!(s.rewritten(&text).units(), coded(&swap).as_slice());
    s.set_name_rewrite(None);
    assert_eq!(s.rewritten(&text).units(), coded(&bo).as_slice());
}

/// A `Wire` request in flight when its handle is released never lands: the
/// owner dropped the row, so nothing may re-create it downstream.
#[test]
fn a_wire_released_in_flight_never_lands() {
    let (go, gate) = channel();
    let mut files = fixture();
    files.gate = Some(Mutex::new(gate));
    let mut s = service(files);
    let h = s.submit_wire(super::WireText::from_wire(vec![0x100, 0x0]));
    s.request(StringKey::Wire(h));
    s.release(h);
    go.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(s.poll().is_empty(), "released before it landed: dropped");
    assert_eq!(s.in_flight(), 0);
}

/// The encoding `path_file_id` reads: `{w0, w1, 0, 0}` for `id`.
fn path_of(id: u32) -> [u8; 8] {
    let (w0, w1) = (0x100 + (id - 1) % 0xFF00, 0x100 + (id - 1) / 0xFF00);
    let mut out = [0u8; 8];
    out[..2].copy_from_slice(&u16::try_from(w0).unwrap().to_le_bytes());
    out[2..4].copy_from_slice(&u16::try_from(w1).unwrap().to_le_bytes());
    out
}

/// A synthetic file-id table: 18 rows of `columns` pointers, rows 0 and 17
/// populated with ids `base + row * 1000 + column`, the rest NULL. Pointers
/// are `8 * slot + 8`; `paths[slot]` is what each one targets.
fn file_rows(columns: u32) -> (Vec<u8>, Vec<[u8; 8]>) {
    file_rows_padded(columns, 0)
}

/// [`file_rows`] with `pad` zero bytes after each row's pointers, so the
/// stride is `columns * 4 + pad`: a table that is well-formed in every way
/// except that its stride is not whole pointers.
fn file_rows_padded(columns: u32, pad: usize) -> (Vec<u8>, Vec<[u8; 8]>) {
    let mut bytes = Vec::new();
    let mut paths = Vec::new();
    for row in 0..18u32 {
        for column in 0..columns {
            let pointer = if row == 0 || row == 17 {
                paths.push(path_of(13_230 + row * 1000 + column));
                u32::try_from(8 * paths.len()).unwrap()
            } else {
                0
            };
            bytes.extend_from_slice(&pointer.to_le_bytes());
        }
        bytes.extend(std::iter::repeat_n(0u8, pad));
    }
    (bytes, paths)
}

fn read_table(
    count: u32,
    stride: u32,
    bytes: &[u8],
    paths: &[[u8; 8]],
) -> Result<FileIdTable, StringServiceError> {
    file_id_table(count, stride, bytes, |p| {
        let slot = usize::try_from(p / 8).ok()?.checked_sub(1)?;
        paths.get(slot).map(<[u8; 8]>::as_slice)
    })
}

/// Fails on a reader that assumes 99 columns: a table of 18 x 100 (stride 400)
/// must read too. The column count and the last column's id are both read from
/// the table, not from the fixture's intent.
#[test]
fn file_id_columns_come_from_the_stride_99_and_100() {
    for columns in [99u32, 100] {
        let (bytes, paths) = file_rows(columns);
        let table = read_table(18, columns * 4, &bytes, &paths)
            .unwrap_or_else(|e| panic!("{columns} columns: {e:?}"));
        assert_eq!(table.columns, columns);
        assert_eq!(table.rows.len(), 18);
        let row0 = table.rows[0].as_ref().expect("row 0 populated");
        assert_eq!(row0.len(), usize::try_from(columns).unwrap());
        assert_eq!(row0.last(), Some(&(13_230 + columns - 1)));
        assert_eq!(table.rows[17].as_ref().map(|r| r[0]), Some(30_230));
        assert!(table.rows[1..17].iter().all(Option::is_none));
    }
}

/// Every malformed shape is refused, and none panics: a count other than 18,
/// a stride of zero, of part of a pointer, or past a one-byte file index,
/// bytes that are not `18 * stride`, a partly-NULL row, a pointer that names
/// no path, and a table with no populated row.
#[test]
fn a_misshapen_file_id_table_is_refused() {
    let (bytes, paths) = file_rows(100);
    let refused = |count, stride, bytes: &[u8], paths: &[[u8; 8]]| {
        read_table(count, stride, bytes, paths) == Err(StringServiceError::BadFileIdTable)
    };
    assert!(refused(17, 400, &bytes[..17 * 400], &paths));
    assert!(refused(18, 0, &[], &paths));
    assert!(refused(18, 398, &bytes[..18 * 398], &paths));
    let wide = vec![0u8; 18 * 257 * 4];
    assert!(refused(18, 257 * 4, &wide, &paths));
    assert!(refused(18, 400, &bytes[..bytes.len() - 4], &paths));
    let mut partly = bytes.clone();
    partly[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert!(refused(18, 400, &partly, &paths));
    let mut stray = bytes.clone();
    stray[4..8].copy_from_slice(&0xdead_beefu32.to_le_bytes());
    assert!(refused(18, 400, &stray, &paths));
    assert!(refused(18, 400, &vec![0u8; 18 * 400], &paths));
}

/// Each stride rule is load-bearing on its own. Every fixture here is
/// well-formed except for the one rule it breaks, so it is the rule that
/// refuses it, not a later check.
///
/// Fails on each of three mutants: dropping "whole pointers" (stride 398 with 2
/// bytes of padding per row would read as 99 columns and be accepted); dropping
/// the 256-file ceiling (a populated 257-column row would be accepted); and
/// dropping the one-column floor (stride 0 reaches `chunks_exact(0)` and
/// panics). The positive controls (stride 396 and 256 columns) are the same
/// fixtures with the rule satisfied, and they are accepted.
#[test]
fn each_file_id_stride_rule_refuses_on_its_own() {
    // Whole pointers: 99 pointers plus 2 bytes per row.
    let (padded, paths) = file_rows_padded(99, 2);
    assert_eq!(
        read_table(18, 99 * 4 + 2, &padded, &paths),
        Err(StringServiceError::BadFileIdTable)
    );
    let (whole, paths) = file_rows(99);
    assert!(read_table(18, 99 * 4, &whole, &paths).is_ok(), "control");

    // At most 256 files: the trailer's one-byte file index.
    let (wide, paths) = file_rows(257);
    assert_eq!(
        read_table(18, 257 * 4, &wide, &paths),
        Err(StringServiceError::BadFileIdTable)
    );
    let (widest, paths) = file_rows(256);
    let table = read_table(18, 256 * 4, &widest, &paths).expect("256 files is addressable");
    assert_eq!(table.columns, 256);

    // At least one file: a zero stride is refused, not walked.
    assert_eq!(
        read_table(18, 0, &[], &paths),
        Err(StringServiceError::BadFileIdTable)
    );
}

#[test]
fn a_file_id_path_decodes_two_units() {
    // {0x100 + 5, 0x100 + 2, 0, 0} -> 5 + 2 * 0xFF00 + 1.
    let path = [0x05, 0x01, 0x02, 0x01, 0, 0, 0, 0];
    assert_eq!(path_file_id(&path), Some(5 + 2 * 0xFF00 + 1));
    assert_eq!(path_file_id(&[0x05, 0x01, 0x02, 0x01, 1, 0, 0, 0]), None);
    assert_eq!(path_file_id(&[0xff, 0x00, 0x02, 0x01, 0, 0, 0, 0]), None);
}

/// The guild window's sentinel, its unnamed category and the language
/// table's empty entries are all [`super::NO_STRING`].
#[test]
fn the_no_string_sentinels_are_no_string() {
    use super::NO_STRING;
    assert_eq!(crate::guild_window::generic_text(), NO_STRING);
    assert_eq!(crate::guild_window::category_name(0), NO_STRING);
    assert_eq!(
        crate::maps::world_map::district::language_name(11),
        NO_STRING,
        "the language table's empty entries"
    );
}

/// Under German, a key asked in English lands through
/// `poll_in` as the English text, never through `poll`; the same key asked
/// in the current language still lands German through `poll`. A language
/// with no file-id row is refused (`false`); a wire key is taken.
/// A language
/// switch drops a named-language request in flight. Fails on the English result
/// in `poll`, the current-language result in English, or a row-less language
/// accepted.
#[test]
fn a_key_asked_in_english_lands_in_english_beside_the_current_language() {
    let mut s = service(fixture());
    s.set_language(Language(1));
    assert!(s.request_in(StringKey::Id(0), Language::ENGLISH));
    assert_eq!(
        plain(one(&mut s, StringKey::Id(0)).as_ref().unwrap()),
        "Abbrechen"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut english = Vec::new();
    while english.is_empty() {
        assert!(s.poll().is_empty(), "nothing else was asked");
        assert!(
            s.poll_in(|_, k| k == StringKey::Id(9)).is_empty(),
            "an unwanted key stays"
        );
        english.extend(s.poll_in(|_, _| true));
        assert!(Instant::now() < deadline, "the English text never landed");
        std::thread::sleep(Duration::from_millis(1));
    }
    let (language, landed) = &english[0];
    assert_eq!(*language, Language::ENGLISH);
    assert_eq!(landed.key, StringKey::Id(0));
    assert_eq!(plain(landed.result.as_ref().unwrap()), "Cancel");
    assert!(!s.request_in(StringKey::Id(0), Language(5)), "no row");
    let wire = s.submit_wire(super::WireText::from_wire(vec![0x101, 0]));
    // A wire key is asked in a named language too.
    assert!(s.request_in(StringKey::Wire(wire), Language::ENGLISH));
    assert!(s.request_in(StringKey::Id(1), Language::ENGLISH));
    s.set_language(Language(0));
    std::thread::sleep(Duration::from_millis(50));
    let _ = s.poll();
    assert!(
        s.poll_in(|_, _| true).is_empty(),
        "the old epoch's request never lands"
    );
}
