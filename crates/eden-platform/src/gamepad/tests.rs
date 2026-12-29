use super::{
    Axis, DEAD_RADIUS, PadEvent, PadSource, PadState, Pads, RawPad, button, buttons, stick, xinput,
};

/// A scripted reader: pad 0's next read (`None`: not answering).
#[derive(Debug, Default)]
struct Script(Option<RawPad>);

impl PadSource for Script {
    fn read(&mut self, index: u8) -> Option<RawPad> {
        if index == 0 { self.0 } else { None }
    }
}

/// The client's remap: each `XInput` bit to the client's, a trigger's
/// non-zero byte as a button. Catches a swapped pair (the d-pad's up/down,
/// `A`/`B`, the shoulders) or a trigger not a button.
#[test]
fn the_buttons_take_the_client_s_bits() {
    let raw = |b: u16| RawPad {
        buttons: b,
        ..RawPad::default()
    };
    assert_eq!(buttons(&raw(xinput::DPAD_UP)), button::DPAD_UP);
    assert_eq!(buttons(&raw(xinput::DPAD_DOWN)), button::DPAD_DOWN);
    assert_eq!(buttons(&raw(xinput::DPAD_LEFT)), button::DPAD_LEFT);
    assert_eq!(buttons(&raw(xinput::DPAD_RIGHT)), button::DPAD_RIGHT);
    assert_eq!(buttons(&raw(xinput::A)), button::A);
    assert_eq!(buttons(&raw(xinput::Y)), button::Y);
    assert_eq!(buttons(&raw(xinput::START)), button::START);
    assert_eq!(buttons(&raw(xinput::BACK)), button::BACK);
    assert_eq!(buttons(&raw(xinput::LEFT_SHOULDER)), button::LEFT_SHOULDER);
    assert_eq!(buttons(&raw(xinput::RIGHT_THUMB)), button::RIGHT_THUMB);
    let triggers = RawPad {
        left_trigger: 1,
        right_trigger: 200,
        ..RawPad::default()
    };
    assert_eq!(
        buttons(&triggers),
        button::LEFT_TRIGGER | button::RIGHT_TRIGGER
    );
    assert_eq!(button::A, 0x2);
    assert_eq!(button::DPAD_RIGHT, 0x1_0000);
}

/// The stick: zero inside the 0.24 radius; full tilt is 1; half-way
/// along an axis rescales past the dead radius. Catches no dead zone or no
/// rescale.
#[test]
fn a_stick_has_the_client_s_dead_zone() {
    assert_eq!(stick([0, 0]), [0.0, 0.0]);
    assert_eq!(stick([7_000, 0]), [0.0, 0.0], "0.21 is inside");
    let [x, y] = stick([i16::MAX, 0]);
    assert!((x - 1.0).abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
    let [x, _] = stick([16_384, 0]);
    let want = (16_384.5 / 32_767.5 - DEAD_RADIUS) / (1.0 - DEAD_RADIUS);
    assert!((x - want).abs() < 1e-4, "{x} {want}");
    let [x, y] = stick([i16::MIN, i16::MIN]);
    assert!(x >= -1.0 && y >= -1.0);
}

/// Each frame: connect once, then the changes (axes, then buttons lowest bit
/// first); a failed read zeroes the pad (its releases posted) then disconnects
/// once; nothing is read while not focused (GWToolbox). Catches a missing
/// connect/disconnect, a change not posted, or a read while unfocused.
#[test]
fn the_pads_post_the_client_s_events() {
    let mut pads = Pads::default();
    let mut src = Script(Some(RawPad {
        buttons: xinput::A | xinput::B,
        right_trigger: 255,
        ..RawPad::default()
    }));
    let ev = pads.update(&mut src, true);
    assert_eq!(ev[0], PadEvent::Connected { pad: 0 });
    assert_eq!(
        ev[1],
        PadEvent::Axis {
            pad: 0,
            axis: Axis::RightTrigger,
            value: [1.0, 0.0]
        }
    );
    let downs: Vec<u8> = ev[2..]
        .iter()
        .filter_map(|e| match *e {
            PadEvent::Button { button, down, .. } if down => Some(button),
            _ => None,
        })
        .collect();
    assert_eq!(downs, [1, 2, 10], "A, B, the right trigger");
    assert!(pads.update(&mut src, true).is_empty(), "no change");
    let ev = pads.update(&mut src, false);
    assert_eq!(ev.last(), Some(&PadEvent::Disconnected { pad: 0 }));
    assert!(ev.iter().any(|e| matches!(
        e,
        PadEvent::Button {
            button: 1,
            down: false,
            ..
        }
    )));
    assert_eq!(pads.state(0), Some(&PadState::default()));
    assert!(pads.update(&mut src, false).is_empty(), "once");
}

/// Reads per slot.
#[derive(Debug, Default)]
struct Counted([u32; 4]);

impl PadSource for Counted {
    fn read(&mut self, index: u8) -> Option<RawPad> {
        if let Some(n) = self.0.get_mut(usize::from(index)) {
            *n = n.saturating_add(1);
        }
        None
    }
}

/// An empty slot is read once, then rests: the next frames inside
/// `EMPTY_SLOT_RETRY` read none of the four (each read of an empty slot costs
/// tens of microseconds). Catches every slot read every frame.
#[test]
fn an_empty_slot_rests_between_reads() {
    let mut pads = Pads::default();
    let mut src = Counted::default();
    for _ in 0..10 {
        assert_eq!(pads.update(&mut src, true), Vec::<PadEvent>::new());
    }
    assert_eq!(src.0, [1; 4]);
}
