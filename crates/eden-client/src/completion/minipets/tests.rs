use super::{CYCLE_BUTTON, DEVOTION_BODY, NAMES, in_dialog, lines};
use crate::npc_dialog::{Dialog, DialogMode, DialogOption};
use crate::ui_strings::WireText;

fn wire(units: &[u16]) -> WireText {
    let mut u = units.to_vec();
    u.push(0);
    WireText::from_wire(u)
}

fn option(units: &[u16]) -> DialogOption {
    DialogOption {
        icon: 0,
        text: Some(wire(units)),
        id: 0,
        skill: 0,
    }
}

fn dialog(body: &[u16], options: Vec<DialogOption>) -> Dialog {
    Dialog {
        mode: DialogMode::Interact,
        agent: 1,
        body: Some(wire(body)),
        options,
        generation: 1,
    }
}

/// `OnCycleDisplayedMinipetsButton`: the devotion body with its cycle
/// button reads every name after either marker (up to a stop unit); a
/// name not in the table is skipped; another body, or no cycle button
/// yet, reads nothing. Fails when the button test is dropped.
#[test]
fn the_devotion_dialog_lists_the_dedicated_minipets() {
    let mut body = DEVOTION_BODY.to_vec();
    // Each name ends at its marker's stop (`RunsAfter`'s `stops`).
    for (marker, name) in [
        ([0x2, 0x102, 0x2], NAMES[1].0),
        ([0x2, 0x109, 0x2], NAMES[4].0),
        ([0x2, 0x102, 0x2], &[0x8101, 0x7777][..]),
    ] {
        body.extend_from_slice(&marker);
        body.extend_from_slice(name);
        body.extend_from_slice(&[marker[1], 0x2]);
    }
    let without = dialog(&body, vec![option(&[0x8101, 0x1111])]);
    assert_eq!(in_dialog(&without), None, "no cycle button yet");
    let with = dialog(&body, vec![option(&CYCLE_BUTTON)]);
    assert_eq!(in_dialog(&with), Some(vec![1, 4]));
    let other = dialog(
        &[0x8101, 0x1111, 0x2222, 0x3333, 0x4444],
        vec![option(&CYCLE_BUTTON)],
    );
    assert_eq!(in_dialog(&other), None, "another body");
}

/// `Draw`: every minipet once, sorted by name, the dedicated ones marked.
#[test]
fn the_devotion_lines_are_sorted_with_marks() {
    let shown = lines(&[0b10]);
    assert_eq!(shown.len(), NAMES.len());
    assert!(shown.windows(2).all(|w| w[0].0 <= w[1].0));
    let done: Vec<&str> = shown.iter().filter(|l| l.1).map(|l| l.0).collect();
    assert_eq!(done, [NAMES[1].1]);
}

/// `OnSendDialog`: the sent button's first name after the dedication
/// marker, up to `\x1`, is the minipet dedicated; a name not in the table or
/// a button without the marker marks nothing; marking sets that one bit
/// once. Fails when the stop unit is dropped (the name runs on).
#[test]
fn a_sent_dedication_button_names_its_minipet() {
    let marker = [0x8102, 0x2B91, 0xDAA2, 0xD19F, 0x32DB, 0x10A];
    let mut button = vec![0x8101, 0x1234];
    button.extend_from_slice(&marker);
    button.extend_from_slice(NAMES[7].0);
    button.extend_from_slice(&[0x1, 0x2, 0x5555]);
    assert_eq!(super::dedicated(&wire(&button)), Some(7));
    let mut unknown = marker.to_vec();
    unknown.extend_from_slice(&[0x8101, 0x7777, 0x1]);
    assert_eq!(super::dedicated(&wire(&unknown)), None, "not a minipet");
    assert_eq!(super::dedicated(&wire(NAMES[7].0)), None, "no marker");
    let mut c = crate::completion::CharacterCompletion::default();
    assert!(c.mark_minipet(7));
    assert!(!c.mark_minipet(7), "once");
    assert_eq!(lines(&c.minipets).iter().filter(|l| l.1).count(), 1);
}
