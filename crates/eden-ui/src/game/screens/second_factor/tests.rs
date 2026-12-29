use super::*;

fn tree() -> (Tree, Resources) {
    let res = crate::game::test_support::stepped_resources();
    let t = crate::game::test_support::stepped_tree([1280, 800]);
    (t, res)
}

/// The method text at the top, the label two lines lower, the edit (100 wide)
/// under it, the box half a line lower; Cancel at the bottom right with OK left
/// of it, both at least 100 wide, each on the client's bottom edge at its own
/// height; the URL line one line in from the left and one line up from the
/// bottom. The fixture's content ends at 144, well short of the 200-high
/// client, and the two buttons differ in height, so a content-sized dialog or a
/// shared button row would move them. Fails with OK right of Cancel, or the URL
/// line without the left trim.
#[test]
fn the_dialog_lays_out_as_the_client() {
    let r = layout(
        [400.0, 200.0],
        14.0,
        42.0,
        [150.0, 16.0],
        (20.0, [400.0, 18.0], [60.0, 24.0], [70.0, 26.0]),
    );
    assert_eq!(r.method, Rect::new(0.0, 14.0, 400.0, 42.0));
    assert_eq!(r.label, Rect::new(0.0, 84.0, 400.0, 14.0));
    assert_eq!(r.code, Rect::new(0.0, 99.0, 100.0, 20.0));
    assert_eq!(r.remember, Rect::new(0.0, 126.0, 400.0, 18.0));
    assert_eq!(r.cancel, Rect::new(300.0, 174.0, 100.0, 26.0));
    assert_eq!(r.ok, Rect::new(200.0, 176.0, 100.0, 24.0));
    assert_eq!(r.url, Rect::new(14.0, 200.0 - 14.0 - 16.0, 150.0, 16.0));
}

/// The client area is 400 × 200, the window that plus the dialog border,
/// centred on the screen. Fails with a width of 500.
#[test]
#[allow(clippy::many_single_char_names, reason = "fixture tree and rects")]
fn the_dialog_is_the_clients_size() {
    let (mut t, mut res) = tree();
    let root = t.root();
    let d = SecondFactorDialog::open(&mut t, root, 5);
    d.relayout(&mut t, &mut res);
    let [l, top, r, b] = client_border(0);
    let rect = t.rect(d.window).expect("the window");
    assert_eq!([rect.w, rect.h], [400.0 + l + r, 200.0 + top + b]);
    let screen = t.rect(root).expect("the root");
    assert_eq!(rect.x, ((screen.w - rect.w) * 0.5).trunc(), "centred");
}

/// The URL line is `0x187b6` with the account
/// site as its `%str1%`, an authored (not credential) text. A click on it asks
/// for the account site and leaves the code and OK alone. Fails when the URL line's
/// code changes.
#[test]
fn child_one_is_the_url_line() {
    let (mut t, _res) = tree();
    let root = t.root();
    let d = SecondFactorDialog::open(&mut t, root, 4);
    for ch in "123456".chars() {
        t.text(ch);
    }
    assert_eq!(t.code(d.url), Some(1));
    assert!(t.control_mut::<UrlLine>(d.url).is_some(), "a URL line");
    let slots = UrlLine::slots();
    let filled: Vec<_> = slots.iter().map(SlotValue::literal).collect();
    assert_eq!(filled, ["https://account.arena.net"]);
    assert!(t.mouse_enabled(d.url), "it takes the click");
    let scale = *t.scale();
    let view = FrameView::new(d.url, Rect::new(0.0, 0.0, 100.0, 14.0), &scale);
    let line = t.control_mut::<UrlLine>(d.url).expect("a URL line");
    assert_eq!(line.event(&view, FrameEvent::Enter), None);
    assert_eq!(line.event(&view, FrameEvent::Press([1.0, 1.0])), None);
    let click = line
        .event(&view, FrameEvent::Release { inside: true })
        .expect("a click");
    assert_eq!(
        d.notify(&mut t, click),
        Some(SecondFactorEvent::OpenAccountSite)
    );
    assert!(t.is_enabled(d.ok), "nothing submitted");
    let code = d.take_code(&mut t).expect("the field");
    assert_eq!(code.opaque_on_wire().as_bytes_on_wire(), b"123456");
}

/// The dialog's parts: the email text for `AuthType` 4, the generic one
/// otherwise; the box checked; OK submits once (it disables itself), Cancel
/// leaves; the code leaves the field once and the field is a credential to
/// the tree (no dump shows it). Fails when OK is not disabled.
#[test]
fn ok_submits_once_and_the_code_is_a_credential() {
    let (mut t, _res) = tree();
    let root = t.root();
    let email = SecondFactorDialog::open(&mut t, root, 4);
    assert_eq!(email.method_text(), text::METHOD_EMAIL);
    email.close(&mut t);
    let d = SecondFactorDialog::open(&mut t, root, 5);
    assert_eq!(d.method_text(), text::METHOD_OTHER);
    assert!(d.remember(&mut t), "checked at create");
    t.set_key_focus(Some(d.code));
    // Digits only: the letter and the space go.
    for ch in "12 a3456".chars() {
        t.text(ch);
    }
    assert_eq!(
        d.notify(&mut t, Notify::Activated(d.ok)),
        Some(SecondFactorEvent::Submit)
    );
    assert!(!t.is_enabled(d.ok), "OK disables itself");
    let code = d.take_code(&mut t).expect("the field");
    assert_eq!(code.opaque_on_wire().as_bytes_on_wire(), b"123456");
    let again = d.take_code(&mut t).expect("the field");
    assert!(
        again.opaque_on_wire().as_bytes_on_wire().is_empty(),
        "taken once"
    );
    let dump = crate::game::inspect::snapshot(&t);
    assert!(!format!("{dump:?}").contains("123456"));
    assert_eq!(
        d.notify(&mut t, Notify::Activated(d.cancel)),
        Some(SecondFactorEvent::Cancel)
    );
}
