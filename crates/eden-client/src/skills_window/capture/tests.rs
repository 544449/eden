use super::*;
use crate::skillbar::data::SkillRow;

struct Rows;

impl SkillRows for Rows {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        // Skill n: elite when odd, chapter n % 5; none past 100.
        (skill.0 < 100).then(|| SkillRow {
            flags: if skill.0 % 2 == 1 { flag::ELITE } else { 0 },
            campaign: skill.0 % 5,
            ..SkillRow::default()
        })
    }

    fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
        None
    }
}

fn ids(r: &[CaptureRow]) -> Vec<u32> {
    r.iter().map(|r| r.skill.0).collect()
}

/// `215` / `216` build the lists in arrival order; `212` hands them over and
/// empties them. Fails when `begin` does not empty the lists.
#[test]
fn the_lists_build_up_until_the_begin() {
    let mut lists = CaptureLists::default();
    lists.add_bosses(&[7]);
    lists.add_skills(&[30, 31]);
    lists.add_skills(&[32]);
    let b = lists.begin();
    assert_eq!(b.bosses, [7]);
    assert_eq!(b.skills, [30, 31, 32].map(SkillId));
    assert_eq!(lists.begin(), CaptureBegin::default(), "emptied");
}

/// The dialog's rows: one row per offered skill in the server's order, a
/// learned one flagged known; `hide_known_skills` leaves the known rows out,
/// `hide_nonelites_on_capture` the non-elite ones (a skill the table lacks
/// passes). Fails when the switch's elite test is dropped.
#[test]
fn the_rows_follow_the_offer_and_both_switches() {
    let begin = CaptureBegin {
        bosses: vec![],
        skills: [31, 30, 33, 200].map(SkillId).to_vec(),
    };
    let learned: BTreeSet<SkillId> = [33].map(SkillId).into();
    let all = capture_rows(&begin, &learned, &Rows, CaptureFilter::default());
    assert_eq!(ids(&all), [31, 30, 33, 200]);
    assert_eq!(all[2].flags, KNOWN);
    let known = CaptureFilter {
        hide_known: true,
        ..CaptureFilter::default()
    };
    assert_eq!(
        ids(&capture_rows(&begin, &learned, &Rows, known)),
        [31, 30, 200]
    );
    let elites = CaptureFilter {
        hide_non_elites: true,
        ..CaptureFilter::default()
    };
    assert_eq!(
        ids(&capture_rows(&begin, &learned, &Rows, elites)),
        [31, 33, 200]
    );
}

/// The dialog's text counts every offered skill, the hidden ones too. Fails
/// when any known skill gives `ALL_KNOWN`.
#[test]
fn the_message_counts_every_offered_skill() {
    let learned: BTreeSet<SkillId> = [30].map(SkillId).into();
    let of = |s: &[u32]| CaptureBegin {
        bosses: vec![],
        skills: s.iter().copied().map(SkillId).collect(),
    };
    assert_eq!(message(&of(&[]), &learned), text::NONE);
    assert_eq!(message(&of(&[30]), &learned), text::ALL_KNOWN);
    assert_eq!(message(&of(&[30, 31]), &learned), text::SOME_NEW);
}

/// Accept: on for a selected unknown row of an owned chapter; off for none or a
/// known row; off with the tip for a chapter not owned. Fails when the chapter
/// test is dropped.
#[test]
fn accept_wants_a_new_skill_of_an_owned_chapter() {
    let new = CaptureRow {
        skill: SkillId(31),
        flags: 0,
    };
    let known = CaptureRow {
        skill: SkillId(30),
        flags: KNOWN,
    };
    assert_eq!(accept(None, 1, None), Accept::Off);
    assert_eq!(accept(Some(&known), 1, None), Accept::Off);
    assert_eq!(accept(Some(&new), 1, None), Accept::On);
    assert_eq!(accept(Some(&new), 1, Some(0b10)), Accept::On);
    assert_eq!(accept(Some(&new), 2, Some(0b10)), Accept::NotOwned);
}

/// The not-owned tip is `0x11688 {skill name, product
/// name}` by the chapter's product table; past the table, none. Fails when the
/// table is read one chapter off.
#[test]
fn the_not_owned_tip_names_the_skill_and_the_product() {
    use crate::ui_strings::StringKey;
    assert_eq!(
        not_owned_tip(77, 2),
        StringKey::nested(text::NOT_OWNED, &[77, 0x9fdd])
    );
    assert_eq!(
        not_owned_tip(77, 0),
        StringKey::nested(text::NOT_OWNED, &[77, 0x86a])
    );
    assert_eq!(
        not_owned_tip(77, 6),
        StringKey::nested(text::NOT_OWNED, &[77, 0x1_8f06]),
        "the seventh chapter"
    );
    assert_eq!(not_owned_tip(77, 7), None);
}

/// While open: a listed skill learned turns known in place; with
/// `hide_known_skills` on its row goes; an unlisted skill changes nothing. Fails
/// when the re-add is not filtered.
#[test]
fn a_skill_learned_while_open_turns_known() {
    let mut rows = vec![
        CaptureRow {
            skill: SkillId(31),
            flags: 0,
        },
        CaptureRow {
            skill: SkillId(33),
            flags: 0,
        },
    ];
    let off = CaptureFilter::default();
    assert!(!learned(&mut rows, SkillId(35), &Rows, off));
    assert!(learned(&mut rows, SkillId(31), &Rows, off));
    assert_eq!(rows[0].flags, KNOWN);
    let hide = CaptureFilter {
        hide_known: true,
        ..off
    };
    assert!(learned(&mut rows, SkillId(33), &Rows, hide));
    assert_eq!(ids(&rows), [31]);
}
