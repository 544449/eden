use super::{
    DRAGON_FESTIVAL, Festival, HatLine, KEEPER_BODY, NAMES, OTHER_TOPIC, WINTERSDAY, in_dialog,
    lines,
};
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

/// The table's sections: 13 Halloween, 18 Wintersday, 8 Dragon Festival.
#[test]
fn the_three_festivals_split_the_table() {
    assert_eq!(NAMES.len(), 39);
    assert_eq!(Festival::Halloween.range(), 0..WINTERSDAY);
    assert_eq!(Festival::Wintersday.range().len(), 18);
    assert_eq!(Festival::DragonFestival.range(), DRAGON_FESTIVAL..39);
}

/// `OnFestivalHatButton`: the keeper's body and the "something else"
/// button mark every hat a button names (inside a longer button text, as
/// `wcsstr`); another dialog, or the keeper's before that button, marks
/// none. Fails when the body or button test is dropped.
#[test]
fn the_hat_keepers_buttons_mark_the_hats() {
    let mut body = KEEPER_BODY.to_vec();
    body.push(0x10a);
    let mut hat_button = vec![0x8102, 0x1234, 0x10a];
    hat_button.extend_from_slice(NAMES[5]);
    hat_button.push(0x1);
    let before = dialog(
        &body,
        vec![option(&hat_button), option(NAMES[WINTERSDAY + 1])],
    );
    assert_eq!(
        in_dialog(&before),
        Vec::<usize>::new(),
        "no other-topic button yet"
    );
    let mut full = before.clone();
    full.options.push(option(&OTHER_TOPIC));
    assert_eq!(in_dialog(&full), [5, WINTERSDAY + 1]);
    let other = dialog(
        &[0x8101, 0x1111, 0x2222, 0x3333, 0x4444],
        full.options.clone(),
    );
    assert_eq!(in_dialog(&other), Vec::<usize>::new(), "another body");
}

/// `Draw`'s sections: a heading per festival with its counts, the hats;
/// `hide_collected_hats` leaves a collected hat out, the heading stays.
#[test]
fn hat_lines_count_and_hide_collected() {
    let bits = vec![1u32 << 3];
    let all = lines(&bits, false);
    assert_eq!(
        all[0],
        HatLine::Header {
            festival: Festival::Halloween,
            done: 1,
            total: 13
        }
    );
    assert_eq!(all.len(), 3 + 39);
    assert!(all.contains(&HatLine::Hat {
        index: 3,
        done: true
    }));
    let hidden = lines(&bits, true);
    assert_eq!(hidden.len(), 3 + 38);
    assert!(!hidden.contains(&HatLine::Hat {
        index: 3,
        done: true
    }));
}
