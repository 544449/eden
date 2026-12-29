use super::*;

fn parse(s: &str) -> FormsFile {
    FormsFile::parse(s.as_bytes()).unwrap()
}

fn ctl<'a>(f: &'a FormsFile, form: &str, name: &str) -> &'a ControlSpec {
    f.form(form).unwrap().control(name).unwrap()
}

/// The retail file's own shape: header comments, CRLF, padded fields.
const SAMPLE: &str = "; Control Fields\r\n\
    ; PosX, PosY, SizeX, SizeY, Locks, SizeMinX, SizeMinY\r\n\
    \r\n\
    [Dlg]\r\n\
    DefSize=                     640,  435\r\n\
    Header=           10,  -250,  620,    0, lt\r\n\
    BtnOk=           668,  566,  120,   32, rzb, 100, 20\r\n\
    Border=            0,  310,  640,  120\r\n\
    \r\n\
    [Other]\r\n\
    DefSize= 1024, 768\r\n\
    ScaleMode=  contain\r\n";

#[test]
fn a_retail_shaped_file_reads_every_field() {
    let f = parse(SAMPLE);
    assert_eq!(f.forms.len(), 2);
    let dlg = f.form("dlg").unwrap();
    assert_eq!(dlg.def_size, [640, 435]);
    assert!(!dlg.contain);
    assert_eq!(dlg.controls.len(), 3);
    assert_eq!(
        *ctl(&f, "Dlg", "header"),
        ControlSpec {
            name: "Header".into(),
            pos: [10, -250],
            size: [620, 0],
            locks: locks::LEFT | locks::TOP,
            min: [0, 0],
        }
    );
    let ok = ctl(&f, "Dlg", "BtnOk");
    assert_eq!(ok.locks, locks::RIGHT | locks::RIGHT_SAFE | locks::BOTTOM);
    assert_eq!(ok.min, [100, 20]);
    assert_eq!(ctl(&f, "Dlg", "Border").locks, 0);
    let other = f.form("OTHER").unwrap();
    assert!(other.contain && other.controls.is_empty());
}

#[test]
fn lock_letters_follow_the_client_switch() {
    assert_eq!(
        parse_locks("tzrzbz"),
        0x08 | 0x400 | 0x04 | 0x200 | 0x01 | 0x80
    );
    assert_eq!(
        parse_locks("LZT"),
        locks::LEFT | locks::LEFT_SAFE | locks::TOP
    );
    // `z` with no edge before it, or after a non-edge letter, does nothing.
    assert_eq!(parse_locks("z"), 0);
    assert_eq!(parse_locks("lhz"), locks::LEFT | locks::H_CENTRE);
    assert_eq!(parse_locks("l z"), locks::LEFT);
    assert_eq!(parse_locks("svh"), 0x10 | 0x40 | 0x20);
    // Retail's two stray letters, `c` and `itr`.
    assert_eq!(parse_locks("c"), 0);
    assert_eq!(parse_locks("itr"), locks::TOP | locks::RIGHT);
}

#[test]
fn a_semicolon_is_a_comment_only_after_whitespace() {
    let f = parse("[A]\nK=1,2 ; 3,4\nJ=5;6\n;x=9\n");
    let k = ctl(&f, "A", "K");
    assert_eq!((k.pos, k.size), ([1, 2], [0, 0]));
    // `5;6` is one field: the integer parse reads 5.
    assert_eq!(ctl(&f, "A", "J").pos, [5, 0]);
    assert!(f.form("A").unwrap().control(";x").is_none());
    // After `]` the line is at line start, and `;` follows `]`: a key.
    let f = parse("[A];x=7\n");
    assert_eq!(ctl(&f, "A", ";x").pos, [7, 0]);
}

#[test]
fn repeated_sections_and_keys_merge_field_by_field() {
    let f = parse("[A]\nK=1,2,3,4\n[a]\nk=9\nL=1\n");
    assert_eq!(f.forms.len(), 1);
    let k = ctl(&f, "A", "K");
    assert_eq!((k.pos, k.size), ([9, 2], [3, 4]));
    assert_eq!(f.form("A").unwrap().controls.len(), 2);
}

#[test]
fn empty_and_missing_fields_read_as_zero() {
    let f = parse("[A]\nK=,5,,x7,lt\nBare\nEq=\n");
    let k = ctl(&f, "A", "K");
    assert_eq!((k.pos, k.size, k.locks), ([0, 5], [0, 0], 0x0a));
    assert_eq!(ctl(&f, "A", "Bare").size, [0, 0]);
    assert_eq!(ctl(&f, "A", "Eq").pos, [0, 0]);
}

#[test]
fn values_wrap_to_their_stored_width() {
    let f = parse("[A]\nK=70000,-1,-1,65537\n");
    let k = ctl(&f, "A", "K");
    // 70000 - 65536.
    assert_eq!(k.pos, [4464, -1]);
    assert_eq!(k.size, [u16::MAX, 1]);
    // The string-to-int accumulates in 32 bits and wraps; it never saturates:
    // 12345678901234567890 mod 65536 = 2770 (a saturating read gives -1).
    let f = parse("[A]\nK=12345678901234567890\n");
    assert_eq!(ctl(&f, "A", "K").pos[0], 2770);
}

#[test]
fn numbers_read_as_str_to_int_reads_them() {
    // Radix 0: `0x` is hex, a leading zero is still decimal (no octal).
    let f = parse("[A]\nK=0x1F,010,0XfF,-0x10,\x0b7,+3,0x\n");
    let k = ctl(&f, "A", "K");
    assert_eq!(k.pos, [31, 10]);
    assert_eq!(k.size, [255, 0x10_u16.wrapping_neg()]);
    // C `isspace` skips a vertical tab; `+` is a sign; bare `0x` is 0.
    assert_eq!(k.locks, 0);
    let f = parse("[A]\nK=1,2,3,4,,\x0b7,+3\n");
    assert_eq!(ctl(&f, "A", "K").min, [7, 3]);
}

#[test]
fn quotes_keep_separators() {
    let f = parse("[A]\nScaleMode=\"con\"tain\nK=\"1,\"2\n");
    assert!(f.form("A").unwrap().contain);
    // The quoted `1,` then `2`: one field "1,2", the integer parse reads 1.
    assert_eq!(ctl(&f, "A", "K").pos, [1, 0]);
}

#[test]
fn section_names_are_not_trimmed_and_end_at_a_line_end() {
    let f = parse("[ A ]\nK=1\n[B\nL=2\n");
    assert!(f.form("A").is_none());
    assert_eq!(ctl(&f, " a ", "K").pos, [1, 0]);
    assert_eq!(ctl(&f, "B", "L").pos, [2, 0]);
}

#[test]
fn keys_and_values_are_trimmed() {
    let f = parse("[A]\nScaleMode =   contain  \t\nK \t=\t 4 \n");
    assert!(f.form("A").unwrap().contain);
    assert_eq!(ctl(&f, "A", "K").pos, [4, 0]);
    assert_eq!(f.form("A").unwrap().controls[0].name, "K");
}

#[test]
fn a_key_before_any_section_is_refused() {
    assert_eq!(
        FormsFile::parse(b"; c\r\n  K=3\n[A]\n"),
        Err(FormsError::KeyBeforeSection { offset: 7 })
    );
    // A header cut at a line end is still a section.
    assert!(FormsFile::parse(b"[A\nK=3\n").is_ok());
}

#[test]
fn truncation_keeps_what_was_read() {
    let full = "[A]\nK=1,2,3,4,lt\n[B]\n";
    for cut in 0..=full.len() {
        let f = FormsFile::parse(&full.as_bytes()[..cut]).unwrap();
        if cut >= "[A]\nK=1".len() {
            assert_eq!(ctl(&f, "A", "K").pos[0], 1, "cut {cut}");
        }
        // A header cut before its `]` is dropped.
        assert_eq!(f.form("B").is_some(), cut >= full.len() - 1, "cut {cut}");
    }
}

#[test]
fn a_nul_ends_the_text() {
    let f = FormsFile::parse(b"[A]\nK=1\0\xff[B]\n").unwrap();
    assert_eq!(f.forms.len(), 1);
    assert_eq!(ctl(&f, "A", "K").pos, [1, 0]);
}

#[test]
fn malformed_input_is_refused_not_guessed() {
    assert_eq!(
        FormsFile::parse(b"[A]\n\xefK=1"),
        Err(FormsError::NotAscii { offset: 4 })
    );
    let big = vec![b' '; MAX_FORMS_LEN + 1];
    assert_eq!(
        FormsFile::parse(&big),
        Err(FormsError::TooLarge {
            len: MAX_FORMS_LEN + 1
        })
    );
    assert_eq!(FormsFile::parse(b""), Ok(FormsFile::default()));
}

#[test]
fn fields_past_the_seventh_are_not_kept() {
    let f = parse("[A]\nK=1,2,3,4,lt,5,6,7,8,9\n");
    let k = ctl(&f, "A", "K");
    assert_eq!(k.min, [5, 6]);
    let key = Profile::parse(b"[A]\nK=1,2,3,4,lt,5,6,7,8,9\n").unwrap();
    assert!(key.sections[0].keys[0].fields.iter().all(Option::is_some));
}

/// The fuzz target's properties (`fuzz/fuzz_targets/forms.rs`), run on
/// text drawn from the grammar's own alphabet so it reaches every state.
fn grammar_text(bytes: &[u8]) -> Vec<u8> {
    const ALPHABET: &[u8] = b"[]=,;\"\r\n \t\x0bAaDefSizScaleMod-+0x19ltrbhvszc";
    bytes
        .iter()
        .map(|b| ALPHABET[usize::from(*b).rem_euclid(ALPHABET.len())])
        .collect()
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "quickcheck's `Testable` takes owned arguments"
)]
fn names_are_copied_unique_and_found(bytes: Vec<u8>) -> bool {
    let text = grammar_text(&bytes);
    let Ok(file) = FormsFile::parse(&text) else {
        return true;
    };
    let has = |n: &str| n.is_empty() || text.windows(n.len()).any(|w| w == n.as_bytes());
    let mut ok = FormsFile::parse(&text).as_ref() == Ok(&file);
    for (i, form) in file.forms.iter().enumerate() {
        ok &= has(&form.name)
            && file.forms[..i]
                .iter()
                .all(|f| !f.name.eq_ignore_ascii_case(&form.name))
            && std::ptr::eq(file.form(&form.name).unwrap(), form);
        for (j, c) in form.controls.iter().enumerate() {
            ok &= !c.name.is_empty()
                && has(&c.name)
                && c.locks & !0x7ff == 0
                && form.controls[..j]
                    .iter()
                    .all(|d| !d.name.eq_ignore_ascii_case(&c.name))
                && std::ptr::eq(form.control(&c.name).unwrap(), c);
        }
    }
    ok
}

/// 5000 texts of up to 300 characters: enough that a repeated key turns
/// up (a mutation that stops merging fails here, not only at 20 000).
#[test]
fn qc_names_are_copied_unique_and_found() {
    let property: fn(Vec<u8>) -> bool = names_are_copied_unique_and_found;
    quickcheck::QuickCheck::new()
        .tests(5000)
        .rng(quickcheck::Gen::new(300))
        .quickcheck(property);
}

// ---- the retail archive ---------------------------------------------------

/// The forms file from the retail archive: its counts and
/// three known rows.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_forms_file_parses() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let mut archive = match eden_container::legacy::LegacyArchive::open_path(&path) {
        Ok(archive) => archive,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and {} would not open: {error}",
                path.display()
            );
            println!(
                "SKIPPED -- NOT A PASS: {} would not open ({error}).",
                path.display()
            );
            return;
        }
    };
    let plain = archive.read_plain(96_337).expect("fileId 96337");
    assert!(plain.windows(2).any(|w| w == b"\r\n"));
    assert!(!plain.contains(&0) && plain.is_ascii());
    let f = FormsFile::parse(&plain).unwrap();
    assert_eq!(f.forms.len(), 205);
    assert_eq!(f.forms.iter().filter(|x| x.contain).count(), 7);
    let screen = f.form("SCREEN").unwrap();
    assert_eq!(screen.def_size, [1024, 768]);

    let friends = ctl(&f, "GmView-Dialog", "Friends");
    assert_eq!(
        (friends.pos, friends.size, friends.locks, friends.min),
        ([600, 60], [300, 500], locks::TOP | locks::RIGHT, [240, 150])
    );
    let skills = ctl(&f, "GmView", "SkillBar");
    assert_eq!(
        (skills.pos, skills.size, skills.locks),
        ([288, 712], [448, 56], locks::BOTTOM)
    );
    let ring = ctl(&f, "UiCharSelect", "Selector");
    assert_eq!(
        (ring.pos, ring.size, ring.locks),
        (
            [0, 480],
            [1024, 288],
            locks::LEFT | locks::RIGHT | locks::BOTTOM
        )
    );
    let play = ctl(&f, "UiCharSelect", "Play");
    assert_eq!(play.locks, locks::RIGHT | locks::RIGHT_SAFE | locks::BOTTOM);
    // The one repeated key merged into one control.
    let dialogs = f.form("GmView-Dialog").unwrap();
    assert_eq!(
        dialogs
            .controls
            .iter()
            .filter(|c| c.name == "PetCommanderHero2")
            .count(),
        1
    );
    let controls: usize = f.forms.iter().map(|x| x.controls.len()).sum();
    println!(
        "{} forms, {controls} controls, {} bytes",
        f.forms.len(),
        plain.len()
    );
}
