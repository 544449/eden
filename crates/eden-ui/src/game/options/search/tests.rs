#![allow(clippy::indexing_slicing)]

use super::*;

/// The score of a thing with these `texts` for `query`.
fn found(texts: &[&str], query: &str) -> Option<u8> {
    let texts = texts.iter().map(|&t| t.to_owned()).collect();
    let (target, order) = (0, (0, 0));
    let thing = [Candidate {
        target,
        order,
        texts,
    }];
    rank(&thing, query).first().map(|&(score, _)| score)
}

/// GWToolbox's `MatchScore`: a prefix 0, a word's prefix 1, inside a word 2,
/// absent `None`; case-folded beyond ASCII (German, Polish, Russian). Catches
/// two scores swapped or a case-sensitive match.
#[test]
fn a_text_is_scored_by_prefix_word_prefix_and_substring() {
    assert_eq!(found(&["Ambient occlusion"], "amb"), Some(0));
    assert_eq!(found(&["Ambient occlusion"], "occ"), Some(1));
    assert_eq!(found(&["Ambient occlusion"], "clus"), Some(2));
    assert_eq!(found(&["Ambient occlusion"], "fog"), None);
    assert_eq!(found(&["Ambient occlusion"], ""), None);
    assert_eq!(found(&["Ambient occlusion"], " - "), None);
    assert_eq!(found(&["Schatten: Übergänge"], "ÜBER"), Some(1));
    assert_eq!(found(&["Żywotność"], "żyw"), Some(0));
    assert_eq!(found(&["Тени"], "ТЕН"), Some(0));
    let cjk = found(&["影のオプション"], "オプ");
    assert_eq!(cjk, Some(2), "CJK by substring");
}

/// A space, a hyphen or neither is the same. **Fails if** "Screen-space light"
/// is found only as it is written.
#[test]
fn the_signs_between_words_do_not_matter() {
    for typed in ["screenspace", "screen space", "screen-space", "Screen Spa"] {
        assert_eq!(found(&["Screen-space light"], typed), Some(0), "{typed}");
    }
    assert_eq!(found(&["Screen-space light"], "space-light"), Some(1));
    assert_eq!(found(&["Anti aliasing"], "antialiasing"), Some(0));
    // Letters of two words are no match inside a word.
    assert_eq!(found(&["Blue sky"], "es"), None);
}

/// Typed words are found in any order, over a thing's name, section and
/// keywords, and every one has to be there.
#[test]
fn the_words_are_found_in_any_order() {
    let texts = ["Screen-space light", "Graphics", "Renderer"];
    assert_eq!(found(&texts, "light screen"), Some(WORDS));
    assert_eq!(found(&texts, "graphics light"), Some(WORDS));
    assert_eq!(found(&texts, "light sound"), None);
}

/// A slip in a word still finds it, when nothing is found without one. Short
/// words have to be right. **Fails if** a near word stands beside a real hit.
#[test]
fn a_typing_slip_still_finds_the_option() {
    let shadows = ["Shadow quality"];
    for slip in ["shadwo", "shdow", "shaddow", "shafow", "qualty shadow"] {
        assert_eq!(found(&shadows, slip), Some(NEARLY), "{slip}");
    }
    assert_eq!(found(&["Screen-space light"], "scrensapce"), Some(NEARLY));
    assert_eq!(found(&["Fog"], "fig"), None, "a short word");
    assert_eq!(found(&shadows, "sound"), None);
    let named = |name: &str| Candidate {
        target: 0,
        order: (0, 0),
        texts: vec![name.to_owned()],
    };
    let both = [named("Right"), named("Light")];
    assert_eq!(rank(&both, "light"), [(0, 1)]);
}

/// The ranking: the best score among a candidate's texts counts; order is
/// score, then (tab, row); at most 50. Catches a worse text overriding a better
/// one, the order lost, or no cap.
#[test]
fn rank_orders_by_score_then_place_and_caps() {
    let c = |target, order, texts: &[&str]| Candidate {
        target,
        order,
        texts: texts.iter().map(|&t| t.to_owned()).collect(),
    };
    let candidates = [
        c(0, (6, 3), &["Sky"]),
        c(1, (1, 9), &["Sky quality"]),
        c(2, (0, 1), &["Show the sky", "sky"]),
        c(3, (0, 0), &["Heat haze"]),
        c(4, (2, 0), &["Blue sky"]),
    ];
    let ranked = rank(&candidates, "sky");
    let order: Vec<usize> = ranked.iter().map(|&(_, i)| i).collect();
    assert_eq!(order, [2, 1, 0, 4]);
    assert_eq!(ranked[0].0, 0, "its second text is a prefix");
    let many: Vec<Candidate> = (0..80).map(|i| c(i, (0, i), &["sky"])).collect();
    assert_eq!(rank(&many, "sky").len(), MAX_RESULTS);
}

/// The flash: full for a second, half at 1.5 s, gone at 2 s. Catches a fade
/// from the start or a flash that never ends.
#[test]
fn the_flash_holds_a_second_then_fades() {
    assert!((flash_alpha(0.0) - 1.0).abs() < f32::EPSILON);
    assert!((flash_alpha(1.0) - 1.0).abs() < f32::EPSILON);
    assert!((flash_alpha(1.5) - 0.5).abs() < 1e-6);
    assert!(flash_alpha(2.0).abs() < f32::EPSILON);
    let mut f = Flash { age: Some(1.9) };
    assert!(f.active());
    f.age = Some(2.0);
    assert!(!f.active());
}

/// The located row's top sits in the middle of the view, clamped at both
/// ends. Catches no clamp, or the row's bottom centred.
#[test]
fn the_located_row_is_centred_and_clamped() {
    assert_eq!(centre_pos(500.0, 200.0, 1000.0), 400);
    assert_eq!(centre_pos(50.0, 200.0, 1000.0), 0);
    assert_eq!(centre_pos(990.0, 200.0, 1000.0), 800);
    assert_eq!(centre_pos(100.0, 300.0, 150.0), 0, "shorter than the view");
}

/// A result's text starts [`RESULT_TEXT_INSET`] inside
/// its row (its fill's left edge), as a list row's text sits inside its
/// selection. Fails when the text is drawn at the row's left.
#[test]
fn a_result_s_text_is_inset_from_its_fill() {
    use crate::game::{DrawList, FrameId};
    let scale = crate::game::test_support::tree([1280, 800])
        .scale()
        .to_owned();
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let rect = Rect::new(100.0, 40.0, 400.0, RESULT_ROW);
    let row = ResultRow::new("Eden > Weather", true);
    let view = FrameView::new(FrameId(3), rect, &scale);
    let mut out = DrawList::new(scale.to_device(rect));
    row.draw(&view, &mut out, &mut res);
    let left = out
        .draws()
        .iter()
        .flat_map(|d| d.mesh.vertices.iter())
        .map(|v| v.pos.x)
        .fold(f32::INFINITY, f32::min);
    assert!(left >= rect.x + RESULT_TEXT_INSET - 0.01, "{left}");
    assert!(left < rect.x + RESULT_TEXT_INSET + 2.0, "{left}");
}
