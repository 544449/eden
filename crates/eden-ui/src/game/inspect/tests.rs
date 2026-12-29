use super::*;
use crate::game::scale::{Rect, ScaleInputs, UiScaleLevel};
use crate::game::tree::{
    control::Control, control::FrameView, input::FrameEvent, input::Notify, spec::FrameSpec,
};
use crate::game::ui_art::FaceHeights;
use crate::game::{DrawList, Resources};

#[derive(Debug)]
struct Label;

impl Control for Label {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn kind(&self) -> &'static str {
        "label"
    }
    fn text_source(&self) -> TextSource {
        TextSource::Authored(7)
    }
}

/// A dialog-like control whose skin overhangs its frame by {3, 12, 3, 5}.
#[derive(Debug)]
struct Skinned;

impl Control for Skinned {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn skin_rect(&self, f: Rect) -> Option<Rect> {
        Some(Rect::new(f.x - 3.0, f.y - 12.0, f.w + 6.0, f.h + 17.0))
    }
}

#[test]
#[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)] // pixel centre
fn grip_rects_are_what_the_hit_test_grabs() {
    let s = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Larger),
        &FaceHeights {
            per_step: vec![12, 14, 16],
            base: 12,
        },
        [1600, 900],
    );
    let mut t = Tree::new(s);
    let nc = |kind| crate::game::Nonclient::new(Rect::new(0.0, 0.0, 0.0, 20.0), kind, [0.0, 0.0]);
    let w = t.add(
        t.root(),
        FrameSpec {
            nonclient: Some(nc(crate::game::window_styles::WindowKind::Toolbox)),
            ..FrameSpec::new(Rect::new(30.0, 30.0, 300.0, 240.0), Box::new(Label))
        },
    );
    let fixed = t.add(
        t.root(),
        FrameSpec {
            nonclient: Some(nc(crate::game::window_styles::WindowKind::Prompt)),
            ..FrameSpec::new(Rect::new(400.0, 30.0, 100.0, 100.0), Box::new(Label))
        },
    );
    let rects = grip_rects(&t, w);
    // 28 × 24 units at the bottom-right of 30..330 × 30..270, × 16/12.
    let k = s.px_per_unit;
    assert_eq!(
        rects,
        vec![s.to_device(Rect::new(302.0, 246.0, 28.0, 24.0))]
    );
    let r = rects.first().copied().unwrap_or_default();
    // The region's centre, in device px, is a grip in the probe.
    let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0].map(|v| v.round() as i32);
    assert_eq!(probe(&t, centre).0.last().map(|row| row.id), Some(w));
    assert_eq!(grip_rects(&t, fixed), []);
    assert!((r.w - 28.0 * k).abs() < 1e-3);
}

#[test]
#[allow(
    clippy::many_single_char_names,
    reason = "fixture tree, scale and rects"
)]
fn probe_rows_carry_the_skin_extent_in_device_px() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    let w = t.add(
        t.root(),
        FrameSpec {
            nonclient: Some(crate::game::Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, 20.0),
                crate::game::window_styles::WindowKind::Style(
                    crate::game::widgets::window_frame::style::BODY_08,
                ),
                [0.0, 0.0],
            )),
            ..FrameSpec::new(Rect::new(100.0, 100.0, 400.0, 280.0), Box::new(Skinned))
        },
    );
    let l = t.add(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 60.0, 30.0), Box::new(Label)),
    );
    let rows = snapshot(&t).rows;
    let skin = |id| rows.iter().find(|r| r.id == id).and_then(|r| r.skin);
    let resizable = |id| rows.iter().find(|r| r.id == id).map(|r| r.resizable);
    assert_eq!(resizable(w), Some([true, false]));
    assert_eq!(resizable(l), Some([false, false]));
    // `to_device` positions carry the D3D9 centre bias.
    let b = crate::game::scale::PIXEL_CENTRE_BIAS;
    assert_eq!(
        skin(w),
        Some(DeviceRect {
            x: 97.0 + b,
            y: 88.0 + b,
            w: 406.0,
            h: 297.0
        })
    );
    assert_eq!(skin(l), None, "a control without skin reports none");
}

#[test]
#[allow(clippy::many_single_char_names)]
fn probe_and_snapshot_report_device_rects() {
    let s = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Larger),
        &FaceHeights {
            per_step: vec![12, 14, 16],
            base: 12,
        },
        [1600, 900],
    );
    let mut t = Tree::new(s);
    let w = t.add(
        t.root(),
        FrameSpec::new(Rect::new(30.0, 30.0, 300.0, 300.0), Box::new(Label)),
    );
    let l = t.add(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 60.0, 30.0), Box::new(Label)),
    );
    let p = probe(&t, [45, 45]);
    assert_eq!(
        p.0.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![t.root(), w, l]
    );
    let last = p.0.last().copied();
    assert_eq!(
        last.map(|r| (r.kind, r.text)),
        Some(("label", TextSource::Authored(7)))
    );
    // `to_device` positions carry the D3D9 centre bias.
    let b = crate::game::scale::PIXEL_CENTRE_BIAS;
    assert_eq!(
        last.map(|r| r.rect),
        Some(DeviceRect {
            x: 40.0 + b,
            y: 40.0 + b,
            w: 80.0,
            h: 40.0
        })
    );
    let snap = snapshot(&t);
    assert_eq!(snap.rows.len(), 3);
    assert_eq!(snap.rows.first().map(|r| r.kind), Some("root"));
    assert_eq!(snap.scale, s);
}

#[test]
fn text_source_labels() {
    assert_eq!(TextSource::None.label(), "none");
    assert_eq!(TextSource::Authored(7).label(), "authored:7");
    assert_eq!(TextSource::Runtime.label(), "runtime");
    assert_eq!(TextSource::Typed.label(), "runtime:typed");
    assert_eq!(TextSource::Credential.label(), "masked");
    assert!(TextSource::Typed.is_typed() && TextSource::Credential.is_typed());
    assert!(!TextSource::Runtime.is_typed() && !TextSource::None.is_typed());
}

/// A masked edit holding a sentinel: its `Debug` redacts like `EditBox`'s.
struct Masked(String);

impl std::fmt::Debug for Masked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Masked")
    }
}

impl Control for Masked {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn kind(&self) -> &'static str {
        "edit"
    }
    fn text_source(&self) -> TextSource {
        TextSource::Credential
    }
    fn focusable(&self) -> bool {
        true
    }
    fn text(&mut self, _: &FrameView<'_>, ch: char) -> bool {
        self.0.push(ch);
        true
    }
}

#[test]
fn a_credential_edit_probes_as_masked_never_its_text_or_length() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    let e = t.add(
        t.root(),
        FrameSpec::new(
            Rect::new(10.0, 10.0, 200.0, 20.0),
            Box::new(Masked(String::new())),
        ),
    );
    t.set_key_focus(Some(e));
    let dumps = |t: &Tree| {
        [
            format!("{:?}", snapshot(t)),
            format!("{:?}", probe(t, [20, 15])),
            format!("{t:?}"),
            snapshot(t)
                .rows
                .iter()
                .map(|r| r.text.label())
                .collect::<String>(),
        ]
    };
    let empty = dumps(&t);
    for ch in "SENTINEL7".chars() {
        let _ = t.text(ch);
    }
    assert_eq!(
        t.control_mut::<Masked>(e).map(|m| m.0.len()),
        Some(9),
        "the text reached the control"
    );
    let row = probe(&t, [20, 15]).0.last().copied();
    assert_eq!(row.map(|r| r.text), Some(TextSource::Credential));
    let typed = dumps(&t);
    for d in &typed {
        assert!(!d.contains("SENTINEL"), "text leaked: {d}");
    }
    // Nothing derived from the text (its length included) changes a dump.
    assert_eq!(typed, empty);
}

/// Activates on release inside, like a push button.
#[derive(Debug)]
struct Push;

impl Control for Push {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

#[test]
fn a_credential_gate_probes_the_same_open_or_closed_hovered_and_pressed() {
    use crate::game::tree::input::GameInput;
    let s = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1600, 900],
    );
    let gated = |open| {
        let mut t = Tree::new(s);
        let b = t.add(
            t.root(),
            FrameSpec::new(Rect::new(10.0, 10.0, 80.0, 24.0), Box::new(Push)),
        );
        t.set_credential_gate(b, open);
        (t, b)
    };
    let dumps = |t: &Tree| {
        [
            format!("{:?}", snapshot(t)),
            format!("{:?}", probe(t, [20, 15])),
            format!("{t:?}"),
        ]
    };
    let press = |pressed| GameInput::PointerButton {
        pos: [20.0, 15.0],
        primary: true,
        pressed,
    };
    // The same inputs on a closed and an open gate; the release is the
    // one place they part (only the open one activates).
    let mut seen = Vec::new();
    for open in [false, true] {
        let (mut t, _) = gated(open);
        let idle = dumps(&t);
        let _ = t.input(GameInput::PointerMoved([20.0, 15.0]));
        let hovered = dumps(&t);
        let _ = t.input(press(true));
        let pressed = dumps(&t);
        let row = probe(&t, [20, 15]).0.last().copied();
        assert_eq!(row.map(|r| r.enabled), Some(Enabled::CredentialGated));
        assert_eq!(
            row.map(|r| (r.hovered, r.pressed, r.focused)),
            Some((false, false, false)),
            "the label is the only state fact"
        );
        assert!(t.has_capture(), "yet the press was taken, as when open");
        let activated = t.input(press(false));
        assert_eq!(activated.is_empty(), !open);
        seen.push([idle, hovered, pressed, dumps(&t)]);
    }
    assert_eq!(seen.first(), seen.last(), "a dump shows the gate");
    assert_eq!(Enabled::CredentialGated.label(), "credential-gated");
    assert_eq!((Enabled::On.label(), Enabled::Off.label()), ("1", "0"));
    let (mut t, b) = gated(false);
    t.set_enabled(b, false);
    let row = probe(&t, [20, 15]).0.last().copied();
    assert_eq!(
        row.map(|r| r.enabled),
        Some(Enabled::Off),
        "the ancestor rule"
    );
}
