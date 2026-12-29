//! The slot press truth table, plus the button, key and badge rules.

use super::super::MapKind;
use super::super::keys::{
    HeroKey, SkillKey, USE_SKILL_FIRST, alert_held, hero_key, key_badge, key_down, skill_key,
};
use super::super::press::{BarKind, Button, Press, PressInput, mouse_down, slot_press, style};
use crate::keybinds::{KeyAction, KeyBinds, KeySlot};

fn input(bar: BarKind, map: MapKind, alert: bool, has_skill: bool) -> PressInput {
    PressInput {
        style: bar.slot_style(map),
        map,
        alert_held: alert,
        suppress_held: false,
        is_hero: bar == BarKind::Hero,
        has_skill,
    }
}

const OUT: MapKind = MapKind::Outpost;
const EXP: MapKind = MapKind::Explorable;

#[test]
fn bar_styles_are_the_three_creators() {
    assert_eq!(BarKind::Hud.bar_style(EXP), 0xC000);
    assert_eq!(BarKind::Hud.bar_style(OUT), 0xE000);
    assert_eq!(BarKind::Hero.bar_style(EXP), 0x1_4100);
    assert_eq!(BarKind::Hero.bar_style(OUT), 0x1_6100);
    assert_eq!(BarKind::SkillsWindow.bar_style(OUT), 0x1_1100);
    assert_eq!(BarKind::SkillsWindow.slot_style(EXP), style::TIP_OVERRIDE);
}

/// Every bar's press: the alert key alerts in an outpost only; an outpost's HUD
/// and hero bars open the skills window; an explorable HUD casts a filled slot;
/// a hero's filled slot toggles priority, or with suppress-actions (checked
/// first, so in an outpost too) its AI; the rest drag.
#[test]
fn slot_press_truth_table() {
    use BarKind::{Hero, Hud, SkillsWindow};
    use Press::{
        AlertSimple, Cast, Drag, HeroAiToggle, HeroPriorityToggle, ToggleSkillsWindow as Toggle,
    };
    // (bar, map, alert, suppress, has_skill, want)
    for row in [
        (Hud, OUT, true, false, false, AlertSimple),
        (Hud, OUT, true, false, true, AlertSimple),
        (Hud, OUT, false, false, false, Toggle),
        (Hud, OUT, false, false, true, Toggle),
        (Hud, EXP, false, false, true, Cast),
        (Hud, EXP, true, false, true, Cast),
        (Hud, EXP, false, false, false, Drag),
        (Hud, EXP, true, false, false, Drag),
        (Hero, OUT, false, false, false, Toggle),
        (Hero, OUT, false, false, true, Toggle),
        (Hero, EXP, false, false, true, HeroPriorityToggle),
        (Hero, EXP, false, false, false, Drag),
        (Hero, EXP, false, true, true, HeroAiToggle),
        (Hero, EXP, false, true, false, Drag),
        (Hero, OUT, false, true, true, HeroAiToggle),
        (SkillsWindow, OUT, false, false, false, Drag),
        (SkillsWindow, OUT, false, false, true, Drag),
        (SkillsWindow, EXP, false, false, false, Drag),
        (SkillsWindow, EXP, false, false, true, Drag),
        (SkillsWindow, OUT, true, false, true, AlertSimple),
    ] {
        let (bar, map, alert, suppress_held, has_skill, want) = row;
        let press = slot_press(PressInput {
            suppress_held,
            ..input(bar, map, alert, has_skill)
        });
        assert_eq!(press, want, "{row:?}");
    }
}

#[test]
fn right_and_middle_buttons_do_nothing() {
    let i = input(BarKind::Hud, EXP, false, true);
    assert_eq!(mouse_down(Button::Left, i), Some(Press::Cast));
    assert_eq!(mouse_down(Button::Right, i), None);
    assert_eq!(mouse_down(Button::Middle, i), None);
}

#[test]
fn skill_keys_map_to_slots_and_heroes() {
    assert_eq!(
        skill_key(KeyAction(USE_SKILL_FIRST)),
        Some(SkillKey::Player { hot_key: 0 })
    );
    assert_eq!(
        skill_key(KeyAction(0xAB)),
        Some(SkillKey::Player { hot_key: 7 })
    );
    assert_eq!(skill_key(KeyAction(0xAC)), None, "MoveBackward");
    assert_eq!(
        skill_key(KeyAction(0xE5)),
        Some(SkillKey::Hero {
            hero: 0,
            hot_key: 0
        })
    );
    assert_eq!(
        skill_key(KeyAction(0x125)),
        Some(SkillKey::Hero {
            hero: 6,
            hot_key: 7
        })
    );
    assert_eq!(skill_key(KeyAction(0xFD)), None, "the gap before hero 3");
}

#[test]
fn a_held_key_does_not_refire() {
    assert!(key_down(KeyAction(0xA4), false).is_some());
    assert!(key_down(KeyAction(0xA4), true).is_none());
}

#[test]
fn the_alert_is_the_bound_action_not_a_raw_key() {
    let mut binds = KeyBinds::unbound();
    let ctrl = KeySlot::new(0x01).expect("slot");
    binds.set(ctrl, 0x94);
    assert!(alert_held(&binds, false, |s| s == ctrl));
    assert!(!alert_held(&binds, true, |s| s == ctrl), "observer");
    assert!(
        !alert_held(&KeyBinds::unbound(), false, |_| true),
        "unbound"
    );
}

#[test]
fn hero_keys_need_a_skill_and_act_only_in_an_explorable_area() {
    assert_eq!(hero_key(false, false, EXP), None);
    assert_eq!(hero_key(true, true, OUT), Some(HeroKey::DisableAi));
    assert_eq!(hero_key(true, false, EXP), Some(HeroKey::TogglePriority));
    assert_eq!(hero_key(true, false, OUT), None);
}

#[test]
fn only_the_controlled_casting_bar_shows_a_badge() {
    let hud = BarKind::Hud.slot_style(EXP);
    assert_eq!(key_badge(hud, true, 2), Some(KeyAction(0xA6)));
    assert_eq!(key_badge(hud, false, 2), None, "a hero bar");
    assert_eq!(
        key_badge(BarKind::SkillsWindow.slot_style(OUT), true, 2),
        None
    );
    // A casting slot with the background style shows none.
    assert_eq!(key_badge(style::CAST | style::BACKGROUND, true, 2), None);
}

/// A casting slot outside an explorable drags instead of
/// casting (the map must be explorable to cast).
#[test]
fn a_cast_style_slot_outside_an_explorable_drags() {
    let at = |map| {
        slot_press(PressInput {
            style: style::CAST,
            map,
            alert_held: false,
            suppress_held: false,
            is_hero: false,
            has_skill: true,
        })
    };
    assert_eq!(at(EXP), Press::Cast);
    assert_eq!(at(OUT), Press::Drag);
}
