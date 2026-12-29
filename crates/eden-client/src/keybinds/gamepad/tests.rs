use super::{GamepadBinds, KeyAction, PadAction};

const A: u8 = 1;
const B: u8 = 2;
const LB: u8 = 7;
const LT: u8 = 9;
const RT: u8 = 10;
const D_UP: u8 = 15;

fn down(a: u16) -> PadAction {
    PadAction::Down(KeyAction(a))
}

fn up(a: u16) -> PadAction {
    PadAction::Up(KeyAction(a))
}

fn no_ui(_: u8) -> bool {
    false
}

/// A sends Interact
/// `0x80` down and up; LB tapped (< 250 ms) sends `0x132` down + up on the
/// release, LB held sends `0x93` down at 250 ms and up on the release.
/// Fails on: A tap that waits for the hold, a hold that fires early, or a key
/// sent on a tap-and-hold button's press.
#[test]
fn single_tap_and_hold_bindings_send_the_clients_actions() {
    let mut b = GamepadBinds::default();
    assert_eq!(b.down(A, &mut no_ui), [down(0x80)]);
    assert_eq!(b.up(A), [up(0x80)]);
    assert!(b.down(LB, &mut no_ui).is_empty(), "pending");
    assert!(b.advance(249).is_empty(), "expected none");
    assert_eq!(b.up(LB), [down(0x132), up(0x132)], "a tap");
    assert!(b.down(LB, &mut no_ui).is_empty(), "expected none");
    assert!(b.advance(200).is_empty(), "expected none");
    assert_eq!(b.advance(50), [down(0x93)], "held: TargetNearestEnemy");
    assert_eq!(b.up(LB), [up(0x93)]);
}

/// LT held selects set 1 (A = `UseSkill1` `0xa4`), RT set 2 (A = `0xa8`), the
/// modifier keys themselves reach no frame; released, A is Interact again.
/// In toggle mode (pref `0x5d`) LT stays on after its release and a second
/// press turns it off. Fails on: The modifier key sent as an action, a set kept
/// after the release without toggle mode, or toggle mode ignored.
#[test]
fn lt_and_rt_select_the_skill_sets() {
    let mut b = GamepadBinds::default();
    assert!(b.down(LT, &mut no_ui).is_empty(), "expected none");
    assert!(b.is_modifier_active(1));
    assert_eq!(b.down(A, &mut no_ui), [down(0xa4)]);
    assert_eq!(b.up(A), [up(0xa4)]);
    assert!(b.up(LT).is_empty(), "expected none");
    assert_eq!(b.active_set(), 0);
    assert!(b.down(RT, &mut no_ui).is_empty(), "expected none");
    assert_eq!(b.down(A, &mut no_ui), [down(0xa8)]);
    assert_eq!(b.up(A), [up(0xa8)]);
    assert!(b.up(RT).is_empty(), "expected none");
    assert_eq!(b.down(A, &mut no_ui), [down(0x80)]);
    assert_eq!(b.up(A), [up(0x80)]);

    b.set_toggle_mode(true);
    assert!(b.down(LT, &mut no_ui).is_empty(), "expected none");
    assert!(b.up(LT).is_empty(), "expected none");
    assert_eq!(b.active_set(), 1, "toggled on");
    assert!(b.down(LT, &mut no_ui).is_empty(), "expected none");
    assert!(b.up(LT).is_empty(), "expected none");
    assert_eq!(b.active_set(), 0, "toggled off");
}

/// A, B and the D-pad offer their UI action (1, 2, 5 for D-up) first; a
/// frame that takes it leaves no binding, and the release sends nothing.
/// Untaken, D-up is `TargetPartyMemberPrevious` on a tap. Fails on: A taken
/// press still binding, or the UI asked for X.
#[test]
fn the_ui_sees_a_b_and_the_d_pad_first() {
    let mut b = GamepadBinds::default();
    let mut asked = Vec::new();
    let mut take = |a: u8| {
        asked.push(a);
        true
    };
    assert!(b.down(A, &mut take).is_empty(), "expected none");
    assert!(b.up(A).is_empty(), "expected none");
    assert!(b.down(B, &mut take).is_empty(), "expected none");
    assert!(b.down(D_UP, &mut take).is_empty(), "expected none");
    assert_eq!(asked, [1, 2, 5]);
    let _ = b.up(B);
    let _ = b.up(D_UP);
    assert!(b.down(D_UP, &mut no_ui).is_empty(), "expected none");
    assert_eq!(b.up(D_UP), [down(0xcb), up(0xcb)]);
}

/// Set 0's LB taps 0x132 and holds 0x93; button 0 and buttons past 16 are
/// unbound in every set; set 1's D-down taps with no hold.
#[test]
fn the_default_sets_bind_the_stated_buttons() {
    use super::{BUTTONS, Binding, DEFAULT_SETS};
    let at = |set: usize, button: usize| DEFAULT_SETS.get(set).and_then(|s| s.get(button)).copied();
    let lb = at(0, usize::from(LB)).unwrap_or_default();
    assert_eq!((lb.key, lb.tap, lb.hold), (0, 0x132, 0x93));
    for set in 0..DEFAULT_SETS.len() {
        assert_eq!(at(set, 0), Some(Binding::default()));
        for button in 17..BUTTONS {
            assert_eq!(
                at(set, button),
                Some(Binding::default()),
                "set {set} {button}"
            );
        }
    }
    let d_down = at(1, 13).unwrap_or_default();
    assert_eq!((d_down.tap, d_down.hold), (0x9f, 0));
}
