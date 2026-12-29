//! A skill description through the string service
//! (`ui_strings::StringKey::Description`): synthetic text files, synthetic
//! skill rows. The green numbers must survive as coloured runs.

use std::collections::HashMap;

use crate::retail_dat::one;
use crate::ui_strings::{
    Language, NotServed, StringError, StringKey, StringService, TextFiles, UiText,
};

use super::{OFF, data, skill};
use crate::skill::{
    ATTRIBUTE_LINE, BARE_NUMBER, DescriptionKey, DescriptionKind, NUMBER_RANGE, SkillData, SkillId,
    TITLE_NONE, TYPE_BODY_ATTRIBUTE, WRAP_LITERAL,
};

/// One text file holding every id below [`SPF`].
const SPF: u32 = 0x400;

/// `skill(0, …)`'s description and name ids (`0x1001`, `0x1000`) are past
/// one file, so this test uses its own row.
const DESC: u32 = 0x300;
const CONCISE_DESC: u32 = 0x301;
/// Attribute 4's name in `data` is `0x4004`; this row uses its own.
const FIRE: u32 = 0x310;
/// A normal spell's type line.
const SPELL: u32 = 0x3b2;

struct Files(HashMap<u32, Vec<u8>>);

impl TextFiles for Files {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        Ok((language == Language::ENGLISH)
            .then(|| self.0.get(&file_index).cloned())
            .flatten())
    }
}

/// File 0: `templates` at their ids, every other record absent.
fn files(templates: &[(u32, &str)]) -> Files {
    let mut out = Vec::new();
    for id in 0..SPF {
        let payload: Vec<u8> = templates
            .iter()
            .find(|(t, _)| *t == id)
            .map_or_default(|(_, s)| s.encode_utf16().flat_map(u16::to_le_bytes).collect());
        let size = u16::try_from(6 + payload.len()).unwrap();
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes()); // base: raw UTF-16
        out.extend_from_slice(&[16, 0]);
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&[0, 0]);
    Files(HashMap::from([(0, out)]))
}

/// The game's template shapes; the words are Eden's.
fn templates() -> Files {
    files(&[
        (BARE_NUMBER, "%num1%"),
        (WRAP_LITERAL, "%str1%"),
        (NUMBER_RANGE, "%num1%..%num2%"),
        (TYPE_BODY_ATTRIBUTE, "%str1%. %str2% %str3%"),
        (ATTRIBUTE_LINE, "(%str1%)"),
        (SPELL, "Spell"),
        (DESC, "Deal %str1% for %str2%s, %str3%."),
        (CONCISE_DESC, "%str1% dmg."),
        (FIRE, "Fire"),
    ])
}

/// One spell (type 5) in attribute 4, named [`FIRE`].
fn skills() -> SkillData {
    let mut s = skill(0, 5, 0, 4, TITLE_NONE);
    s.description_id = DESC;
    s.concise_id = CONCISE_DESC;
    let d = data(vec![s]);
    let mut attrib: Vec<u32> = (0..0x33).collect();
    attrib[4] = FIRE;
    SkillData::from_parts(vec![*d.get(SkillId(0)).unwrap()], vec![0], attrib, vec![])
}

fn service() -> StringService {
    StringService::spawn(
        templates(),
        SPF,
        1,
        Language::ENGLISH,
        vec![Language::ENGLISH],
    )
    .expect("a thread")
}

fn key(kind: DescriptionKind) -> StringKey {
    StringKey::Description(DescriptionKey {
        skill: SkillId(0),
        kind,
        ctx: OFF,
    })
}

/// `(text, colour)` per run.
fn runs(t: &UiText) -> Vec<(String, Option<[u8; 4]>)> {
    t.rich()
        .runs
        .iter()
        .filter_map(|r| match &r.content {
            crate::ui_art::RunContent::Text(c) => Some((c.iter().collect(), r.style.colour)),
            crate::ui_art::RunContent::Slot(_) => None,
        })
        .collect()
}

const GREEN: Option<[u8; 4]> = Some([0x8f, 0xff, 0x8f, 0xff]);

/// The range description resolves three deep, and the scaling numbers are
/// green runs: the `<c=#8fff8f>` literals reached markup.
#[test]
fn a_description_resolves_with_its_scaling_numbers_green() {
    let mut s = service();
    s.set_skills(skills());
    let t = one(&mut s, key(DescriptionKind::Range)).expect("resolves");
    let runs = runs(&t);
    let text: String = runs.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(text, "Spell. Deal 5..17 for 3s, 1..13. (Fire)");
    let green: Vec<&str> = runs
        .iter()
        .filter(|(_, c)| *c == GREEN)
        .map(|(t, _)| t.as_str())
        .collect();
    assert_eq!(green, ["5..17", "1..13"], "flat 3 is not green");
    let at12 = one(&mut s, key(DescriptionKind::AtRank(12))).expect("resolves");
    let text: String = runs_text(&at12);
    assert_eq!(text, "Spell. Deal 17 for 3s, 13. (Fire)");
    let concise = one(&mut s, key(DescriptionKind::Forced { concise: true })).expect("resolves");
    assert_eq!(runs_text(&concise), "Spell. 5..17 dmg. (Fire)");
}

fn runs_text(t: &UiText) -> String {
    runs(t).into_iter().map(|(t, _)| t).collect()
}

/// No tables, or a skill past them, is `NoSkill`; a failed key draws the
/// outer template's digits like any authored key.
#[test]
fn without_skill_tables_a_description_is_no_skill() {
    let mut s = service();
    assert_eq!(
        one(&mut s, key(DescriptionKind::Range)).unwrap_err(),
        StringError::NoSkill
    );
    s.set_skills(skills());
    let past = StringKey::Description(DescriptionKey {
        skill: SkillId(9),
        kind: DescriptionKind::Range,
        ctx: OFF,
    });
    assert_eq!(one(&mut s, past).unwrap_err(), StringError::NoSkill);
    assert_eq!(past.table_id(), Some(TYPE_BODY_ATTRIBUTE));
}

/// `set_skills` supersedes what was in flight and the cache, as a language
/// switch does: a key asked for again describes from the new tables.
#[test]
fn new_skill_tables_supersede_the_cached_description() {
    let mut s = service();
    s.set_skills(skills());
    let before = one(&mut s, key(DescriptionKind::AtRank(0))).expect("resolves");
    let epoch = s.epoch();
    let mut changed = *skills().get(SkillId(0)).unwrap();
    changed.param1.at_rank0 = 7;
    s.set_skills(SkillData::from_parts(
        vec![changed],
        vec![0],
        skills_attrib(),
        vec![],
    ));
    assert_ne!(s.epoch(), epoch);
    let after = one(&mut s, key(DescriptionKind::AtRank(0))).expect("resolves");
    assert_eq!(runs_text(&before), "Spell. Deal 5 for 3s, 1. (Fire)");
    assert_eq!(runs_text(&after), "Spell. Deal 7 for 3s, 1. (Fire)");
}

fn skills_attrib() -> Vec<u32> {
    (0..0x33).map(|a| if a == 4 { FIRE } else { a }).collect()
}
