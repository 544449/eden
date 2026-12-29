//! `fixup` against the behaviour of the client's fixup engine (module docs).

#![allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures"
)]

use super::{FixupError, TABLE, fixup, hash_any_case};
use crate::substitute::{Origin, Resolved, Run};

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn template(s: &str) -> Resolved {
    Resolved {
        runs: vec![Run {
            origin: Origin::Template,
            text: units(s),
        }],
    }
}

fn text(r: &Resolved) -> String {
    String::from_utf16_lossy(&r.to_units())
}

fn en(s: &str) -> String {
    text(&fixup(&template(s), 0, false).expect("fixes up"))
}

/// The client's fixup table: `(language, kind, hash, position)`, in order.
#[rustfmt::skip]
const STATED: [(u8, u8, u32, u8); 59] = [
    (18, 4, 0x0477_e01a, 1), (18, 4, 0x0b81_b762, 1), (18, 4, 0x0c5a_efec, 1),
    (18, 4, 0x0ee0_5402, 1), (4, 3, 0x0ee0_5432, 0), (3, 3, 0x0ee0_5432, 0),
    (1, 6, 0x0f42_f2a2, 2), (3, 5, 0x16b3_5bf5, 2), (18, 4, 0x1bff_de88, 1),
    (18, 4, 0x25a1_94eb, 1), (3, 5, 0x2bf9_bd5e, 2), (0, 5, 0x2d18_87e4, 2),
    (18, 4, 0x2f8d_e7be, 1), (5, 3, 0x33a5_eac2, 0), (0, 3, 0x33a5_eac2, 0),
    (2, 3, 0x33a5_eac2, 0), (3, 3, 0x33a5_eac2, 0), (4, 3, 0x37ca_9163, 0),
    (18, 4, 0x41cd_9892, 1), (18, 1, 0x45fb_21b0, 2), (1, 6, 0x46e6_b73d, 2),
    (3, 3, 0x4798_8030, 0), (5, 5, 0x4798_8080, 2), (2, 5, 0x4798_8080, 2),
    (4, 5, 0x4798_8080, 2), (18, 4, 0x48d6_33b8, 2), (4, 3, 0x5b02_36bf, 0),
    (3, 5, 0x5eaf_9055, 2), (5, 5, 0x66dd_f346, 2), (18, 1, 0x69d5_f712, 2),
    (4, 3, 0x6e0d_3f25, 0), (4, 3, 0x6f0d_9d1d, 0), (1, 6, 0x7339_72c1, 2),
    (3, 3, 0x7754_090c, 0), (18, 1, 0x782d_2cf2, 2), (3, 5, 0x7a25_3792, 2),
    (18, 4, 0x7e23_dcaa, 1), (18, 2, 0x81ff_8db2, 0), (3, 5, 0x820b_988d, 2),
    (3, 5, 0x86a1_75a2, 2), (18, 1, 0x9439_a742, 2), (3, 3, 0x9bb7_ceb3, 0),
    (18, 4, 0x9bb7_ceb3, 1), (18, 4, 0x9f43_9ecd, 2), (2, 5, 0x9faf_bbcc, 2),
    (18, 4, 0x9ffd_db59, 1), (5, 3, 0xaf66_ac63, 0), (3, 5, 0xb391_0700, 2),
    (0, 5, 0xc067_241e, 2), (2, 3, 0xcfdd_b272, 0), (18, 4, 0xd2d3_1168, 1),
    (3, 5, 0xdbef_e72d, 2), (1, 6, 0xe55c_d33a, 2), (4, 5, 0xe7dd_7daa, 2),
    (18, 3, 0xe87b_47c7, 0), (18, 0, 0xe87b_47e7, 2), (1, 6, 0xf29c_088e, 2),
    (18, 3, 0xf327_ad12, 0), (2, 3, 0xf868_32cc, 0),
];

#[test]
fn the_table_built_from_the_rows_is_the_stated_table() {
    let built: Vec<(u8, u8, u32, u8)> = TABLE
        .iter()
        .map(|e| (e.language, e.kind, e.hash, e.position))
        .collect();
    assert_eq!(built, STATED);
}

#[test]
fn the_hash_is_case_insensitive_over_a_to_z_and_stops_at_nul() {
    assert_eq!(hash_any_case(&units("SeP")), hash_any_case(&units("sep")));
    assert_eq!(
        hash_any_case(&units("sep\0x")),
        hash_any_case(&units("sep"))
    );
    assert_ne!(hash_any_case(&units("[")), hash_any_case(&units("{")));
}

#[test]
fn sep_is_a_comma_in_english_and_a_point_in_german() {
    assert_eq!(en("1[sep]234"), "1,234");
    let de = fixup(&template("1[sep]234"), 3, false).unwrap();
    assert_eq!(text(&de), "1.234");
    // `.` exactly for languages 2..=5; `,` for Korean (1) and 6 and up.
    for (language, sep) in [(1, ","), (2, "."), (5, "."), (6, ",")] {
        let r = fixup(&template("1[sep]234"), language, false).unwrap();
        assert_eq!(text(&r), format!("1{sep}234"), "language {language}");
    }
    assert_eq!(en("[nosep]1[sep]234"), "1234");
    // A punctuation span between the mark and the number cuts it off.
    assert_eq!(en("[nosep]. 1[sep]234"), ". 1,234");
}

#[test]
fn plur_and_sing_pick_the_plural_suffix() {
    assert_eq!(en("3[plur] Item[s]"), "3 Items");
    assert_eq!(en("1[sing] Item[s]"), "1 Item");
    assert_eq!(en("Item[s]"), "Item", "no mark: singular");
}

/// French and Spanish `[s]`, French `[x]`, Spanish `[es]`: the favor line
/// "… %num1% minute[s]." reads "45 minutes" in French and Spanish.
#[test]
fn french_and_spanish_plural_suffixes_follow_the_number() {
    assert_eq!(hash_any_case(&units("x")), super::name::X);
    assert_eq!(hash_any_case(&units("es")), super::name::ES);
    let fx = |s: &str, language: u32| text(&fixup(&template(s), language, false).unwrap());
    assert_eq!(fx("encore 45[plur] minute[s].", 2), "encore 45 minutes.");
    assert_eq!(fx("encore 1[sing] minute[s].", 2), "encore 1 minute.");
    assert_eq!(fx("45[plur] jeu[x]", 2), "45 jeux");
    assert_eq!(fx("1[sing] jeu[x]", 2), "1 jeu");
    assert_eq!(fx("45[plur] minuto[s]", 5), "45 minutos");
    assert_eq!(fx("1[sing] minuto[s]", 5), "1 minuto");
    assert_eq!(fx("2[plur] mes[es]", 5), "2 meses");
    assert_eq!(fx("1[sing] mes[es]", 5), "1 mes");
    // Italian `[i]` is still pending: recognised, writes nothing.
    assert_eq!(fx("2[plur] minut[i]", 4), "2 minut");
}

/// German `[e]`, `[en]`, `[er]`, `[n]`, `[s]`: the favor line
/// "%num1% Minute[n] Gunst der Götter übrig." reads "45 Minuten".
#[test]
fn german_plural_suffixes_follow_the_number() {
    for (name, hash) in [
        ("e", super::name::E),
        ("en", super::name::EN),
        ("er", super::name::ER),
        ("n", super::name::N),
    ] {
        assert_eq!(hash_any_case(&units(name)), hash, "{name}");
    }
    let de = |s: &str| text(&fixup(&template(s), 3, false).unwrap());
    assert_eq!(
        de("45[plur] Minute[n] Gunst der Götter übrig."),
        "45 Minuten Gunst der Götter übrig."
    );
    assert_eq!(
        de("1[sing] Minute[n] Gunst der Götter übrig."),
        "1 Minute Gunst der Götter übrig."
    );
    assert_eq!(de("3[plur] Tag[e]"), "3 Tage");
    assert_eq!(de("3[plur] Frau[en]"), "3 Frauen");
    assert_eq!(de("3[plur] Kind[er]"), "3 Kinder");
    assert_eq!(de("3[plur] Auto[s]"), "3 Autos");
    assert_eq!(de("1[sing] Kind[er]"), "1 Kind");
}

#[test]
fn a_quoted_plural_replaces_the_word() {
    assert_eq!(en("[plur]hero[\"heroes\"]"), "heroes");
    assert_eq!(en("[sing]hero[\"heroes\"]"), "hero");
    assert_eq!(en("[p]Mann[pl:\"Männer\"]"), "Männer");
}

#[test]
fn the_english_indefinite_article_follows_the_next_word() {
    assert_eq!(en("[an] apple"), "an apple");
    assert_eq!(en("[an] Egg"), "an Egg");
    assert_eq!(en("[an] pear"), "a pear");
    assert_eq!(en("[an] 8"), "an 8");
    assert_eq!(en("[an]"), "a(n)");
    assert_eq!(en("[the] sword"), "the sword");
}

#[test]
fn proper_and_u_drop_the_article_and_its_space() {
    assert_eq!(en("[an] [proper]Rurik"), "Rurik");
    assert_eq!(en("[the] [u]gold"), "gold");
    // An article in between ends the scan.
    assert_eq!(en("[the] x [an] [proper]y"), "the x y");
}

#[test]
fn brackets_escapes_and_unknown_directives() {
    assert_eq!(en("[lbracket]x[rbracket]"), "[x]");
    assert_eq!(en("\\[x\\]"), "[x]");
    assert_eq!(en("a\\\\b"), "a\\b");
    assert_eq!(en("[zzz]"), "[zzz]", "shown as the characters it is");
    assert_eq!(en("[null][b][plur][m]"), "", "marks write nothing");
    // Units 1 and 3 are dropped.
    assert_eq!(en("a\u{1}b\u{3}c"), "abc");
}

#[test]
fn a_position_mismatch_is_not_a_directive() {
    // `[s]` is a suffix: position 0, after a word only.
    assert_eq!(en("x [s]"), "x [s]");
}

#[test]
fn a_language_without_an_entry_falls_back_to_english() {
    // Language 8 has no entries; the lookup retries with 0.
    let r = fixup(&template("[an] apple"), 8, false).unwrap();
    assert_eq!(text(&r), "an apple");
}

#[test]
fn another_languages_own_directive_is_pending_and_writes_nothing() {
    let r = fixup(&template("[der] Mann"), 3, false).unwrap();
    assert_eq!(text(&r), " Mann");
}

#[test]
fn f_quote_follows_the_default_gender() {
    assert_eq!(en("Held[f:\"Heldin\"]"), "Held");
    let r = fixup(&template("Held[f:\"Heldin\"]"), 0, true).unwrap();
    assert_eq!(text(&r), "Heldin");
}

/// The run partition survives, and what the engine writes is
/// authored.
#[test]
fn the_run_partition_is_preserved() {
    let resolved = Resolved {
        runs: vec![
            Run {
                origin: Origin::Template,
                text: units("[an] "),
            },
            Run {
                origin: Origin::Coded,
                text: units("apple"),
            },
            Run {
                origin: Origin::Template,
                text: units(" x"),
            },
        ],
    };
    let out = fixup(&resolved, 0, false).unwrap();
    assert_eq!(
        out.runs,
        vec![
            Run {
                origin: Origin::Template,
                text: units("an "),
            },
            Run {
                origin: Origin::Coded,
                text: units("apple"),
            },
            Run {
                origin: Origin::Template,
                text: units(" x"),
            },
        ]
    );
    // A number's own separator and plural mark, as substitute emits them.
    let number = Resolved {
        runs: vec![Run {
            origin: Origin::Coded,
            text: units("1[sep]234[plur]"),
        }],
    };
    let out = fixup(&number, 0, false).unwrap();
    assert_eq!(text(&out), "1,234");
    assert_eq!(out.runs.len(), 3, "digits, the authored comma, digits");
    assert_eq!(out.runs[1].origin, Origin::Template);
}

#[test]
fn control_units_are_refused() {
    for bad in ["a\u{0}b", "a\u{2}b", "a\u{9}b"] {
        assert_eq!(
            fixup(&template(bad), 0, false).unwrap_err(),
            FixupError::ControlUnit
        );
    }
    assert!(fixup(&template("a\nb"), 0, false).is_ok());
}

#[test]
fn the_output_is_never_longer_than_the_input() {
    for s in [
        "[an]",
        "[the]",
        "x[s]",
        "[sep]",
        "[plur]a[\"b\"]",
        "[p]a[pl:\"\"]",
        "[",
        "]",
        "[[[",
        "\\",
        "[f:\"]",
        "[\"]",
    ] {
        let input = template(s);
        let out = fixup(&input, 0, true).unwrap();
        assert!(out.len() <= input.len(), "{s}");
    }
}
