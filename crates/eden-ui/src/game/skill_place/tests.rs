#![allow(clippy::expect_used, reason = "test fixtures")]

use super::*;

/// Made-up rows of the two forms (`[GmSkillPlace]`,
/// `[GmSkillPlace-NotOwned]`).
const FORMS: &str = "[GmSkillPlace]
DefSize=390,440
TxtTitle=0,0,390,0,ltr
TxtLearned=0,24,390,30,ltr
SkillInfo=0,58,390,150,ltr
TxtNoRoom=0,212,390,36,ltr
IconBorder=0,252,390,100,ltr
SkillIcon1=10,302,44,44,t
SkillIcon2=56,302,44,44,t
SkillIcon3=102,302,44,44,t
SkillIcon4=148,302,44,44,t
SkillIcon5=194,302,44,44,t
SkillIcon6=240,302,44,44,t
SkillIcon7=286,302,44,44,t
SkillIcon8=332,302,44,44,t
TxtLater=0,356,390,36,ltr
BtnCancel=250,440,140,0,br
BtnEquip=110,440,140,0,br
[GmSkillPlace-NotOwned]
DefSize=390,390
TxtTitle=0,0,390,0,ltr
TxtLearned=0,24,390,30,ltr
SkillInfo=0,58,390,150,ltr
TxtNoRoom=0,212,390,36,ltr
IconBorder=0,252,390,100,ltr
SkillIcon1=10,302,44,44,t
SkillIcon2=56,302,44,44,t
SkillIcon3=102,302,44,44,t
SkillIcon4=148,302,44,44,t
SkillIcon5=194,302,44,44,t
SkillIcon6=240,302,44,44,t
SkillIcon7=286,302,44,44,t
SkillIcon8=332,302,44,44,t
BtnCancel=260,390,130,0,br
BtnEquip=130,390,130,0,br
";

fn forms() -> UiForms {
    UiForms::parse(FORMS.as_bytes()).expect("forms")
}

fn skill(icon: u32) -> DialogSkill {
    DialogSkill {
        icon: Some(icon),
        elite: false,
    }
}

/// A bar with slots 0-2 filled.
fn view(owned: bool) -> SkillPlaceView {
    let mut bar = [DialogSkill::default(); SLOTS];
    for (s, icon) in bar.iter_mut().take(3).zip(100u32..) {
        *s = skill(icon);
    }
    SkillPlaceView {
        owned,
        offered: skill(7),
        bar,
    }
}

/// The form places the slots at its row,
/// Equip starts disabled, the default focus is the first empty slot; a
/// slot click enables Equip and moves the offered skill's marker above
/// it; Equip answers that slot, Cancel and the close box `0xFFFFFFFF`
/// (Cancel); the not-owned form has no `TxtLater`. Fails on Equip enabled
/// before a pick, the marker not over the slot, the wrong slot sent, or the
/// owned-only text in the other form.
#[test]
fn a_slot_pick_enables_equip_and_equip_sends_the_slot() {
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let forms = forms();
    let v = view(true);
    let mut d = SkillPlace::open(&mut tree, &forms, &v).expect("the dialog");
    assert!(!tree.is_enabled(d.equip), "Equip starts disabled");
    assert_eq!(d.default_focus(&v), 3, "the first empty slot");
    let s0 = tree.rect(d.slots[0]).expect("slot 0");
    let s1 = tree.rect(d.slots[1]).expect("slot 1");
    assert_eq!((s0.w, s0.h), (44.0, 44.0));
    assert_eq!(s1.x - s0.x, 46.0, "the form's 46 apart");
    assert_eq!(
        d.notify(&mut tree, Notify::Activated(d.equip)),
        None,
        "no slot yet"
    );
    let pick = d.slots[5];
    assert_eq!(
        d.notify(&mut tree, Notify::Activated(pick)),
        Some(SkillPlaceAction::Picked(5))
    );
    assert!(tree.is_enabled(d.equip));
    assert!(tree.visible(d.marker));
    let m = tree.rect(d.marker).expect("the marker");
    let s5 = tree.rect(pick).expect("slot 5");
    assert_eq!((m.x, m.y), (s5.x, s5.y - m.h - MARKER_GAP));
    assert_eq!(d.default_focus(&v), 5, "the selected slot");
    assert_eq!(
        d.notify(&mut tree, Notify::Activated(d.equip)),
        Some(SkillPlaceAction::Equip(5))
    );
    assert_eq!(
        d.notify(&mut tree, Notify::Activated(d.cancel)),
        Some(SkillPlaceAction::Cancel)
    );
    assert_eq!(
        d.notify(&mut tree, Notify::CloseClicked(d.window)),
        Some(SkillPlaceAction::Cancel)
    );
    d.close(&mut tree);
    let d = SkillPlace::open(&mut tree, &forms, &view(false)).expect("not owned");
    assert_eq!(
        tree.find_child_by_name(d.window, "TxtLater"),
        None,
        "no TxtLater without the skill"
    );
    d.close(&mut tree);
}

/// `IconBorder` is the rounded box under the slots; a hovered slot's image
/// grows by a tenth of its size on each side, an idle one fills its rect.
/// Fails when the grow is taken once, not per side.
#[test]
fn the_icon_border_is_the_box_and_a_hovered_slot_grows() {
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let d = SkillPlace::open(&mut tree, &forms(), &view(true)).expect("the dialog");
    let border = tree
        .find_child_by_name(d.window, "IconBorder")
        .expect("IconBorder");
    assert!(
        tree.control_mut::<crate::game::skills_window::parts::BorderBox>(border)
            .is_some(),
        "the border's box"
    );
    let r = Rect::new(10.0, 20.0, 50.0, 40.0);
    assert_eq!(drawn_rect(r, false), r);
    assert_eq!(drawn_rect(r, true), Rect::new(5.0, 16.0, 60.0, 48.0));
    d.close(&mut tree);
}
