use super::*;
use crate::game::inspect::snapshot;
use crate::game::test_support::announce_skip;
use crate::game::{
    FaceHeights, GameInput, KeyEvent, Modifiers, ScaleInputs, UiKey, UiScale, UiScaleLevel,
};

fn heights() -> FaceHeights {
    crate::game::test_support::stepped_heights()
}

fn scale_at(level: UiScaleLevel, size: [u32; 2]) -> UiScale {
    let inputs = ScaleInputs {
        level,
        text_adjust: 0,
        dpi_step: 0,
        language: 0,
    };
    UiScale::new(inputs, &heights(), size)
}

fn scale(level: UiScaleLevel) -> UiScale {
    scale_at(level, [1280, 800])
}

/// The login screen built in a root-filling screen frame of `t`, as
/// `PregameUi`'s.
fn screen_in(
    t: &mut Tree,
    res: &mut Resources,
    forms: Option<&UiForms>,
    mobile: bool,
) -> (FrameId, LoginScreen) {
    let root = t.root();
    let whole = t.rect(root).unwrap_or_default();
    let spec = FrameSpec::new(whole, Box::new(Container("screen")));
    let screen = t.add_anchored(root, spec, LEFT | RIGHT | TOP | BOTTOM);
    let ids = build_login(t, res, screen, forms, mobile);
    (screen, ids)
}

/// A tree with `PregameUi`'s root-filling screen frame and the login
/// screen built in it.
fn built_with(level: UiScaleLevel, forms: Option<&UiForms>) -> (Tree, FrameId, LoginScreen) {
    let mut t = Tree::new(scale(level));
    let mut res = Resources::synthetic(heights());
    let (screen, ids) = screen_in(&mut t, &mut res, forms, false);
    (t, screen, ids)
}

fn built(level: UiScaleLevel) -> (Tree, FrameId, LoginScreen) {
    built_with(level, None)
}

fn key(key: UiKey) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    }
}

fn inside(outer: Rect, r: Rect) -> bool {
    const E: f32 = 1e-3;
    r.x >= outer.x - E
        && r.y >= outer.y - E
        && r.right() <= outer.right() + E
        && r.bottom() <= outer.bottom() + E
}

fn click(t: &mut Tree, id: FrameId) -> Vec<Notify> {
    let b = t.abs_rect(id).expect("frame");
    let px = t.scale().px_per_unit;
    let at = [(b.x + b.w * 0.5) * px, (b.y + b.h * 0.5) * px];
    crate::game::test_support::click(t, at)
}

/// The dialog's children sit in its CLIENT area: the outer rect less
/// the border `[14, 10, 14, 16]`, with no further offset from the panel.
#[test]
fn the_dialog_children_sit_inside_its_client_border() {
    let (t, _, ids) = built(UiScaleLevel::Normal);
    let dialog = t.abs_rect(ids.dialog).expect("dialog");
    let near = |a: &[Unit], b: &[Unit]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
    assert!(
        near(&[dialog.w, dialog.h], &DIALOG_SIZE),
        "438×364: the form's 410×338 + border"
    );
    let border = crate::game::widgets::window_frame::client_border(0);
    assert!(near(&border, &[14.0, 10.0, 14.0, 16.0]));
    let [left, top, right, bottom] = border;
    let client = Rect::new(
        dialog.x + left,
        dialog.y + top,
        dialog.w - left - right,
        dialog.h - top - bottom,
    );
    let rel = |id: FrameId| {
        let a = t.abs_rect(id).expect("frame");
        [a.x - dialog.x, a.y - dialog.y]
    };
    assert!(
        near(&rel(ids.account), &[14.0, 31.0]),
        "EditAccount 0,21 + border"
    );
    assert!(
        near(&rel(ids.password), &[14.0, 105.0]),
        "EditPassword 0,95 + border"
    );
    assert!(
        near(&rel(ids.login), &[14.0, 155.0]),
        "BtnLogin 0,145 + border"
    );
    for p in [ids.dialog, ids.panel] {
        for &c in t.children(p) {
            if c == ids.caps_tip {
                continue;
            }
            let a = t.abs_rect(c).expect("child");
            assert!(inside(client, a), "{:?}: {a:?} in {client:?}", t.name(c));
        }
    }
    // Captionless: no title strip is drawn (style 0).
    let body = crate::game::widgets::window_frame::Chrome::new(dialog, 0, [0; 4]);
    assert_eq!(body.body.1, crate::game::widgets::window_frame::CAPTIONLESS);
}

/// Every level builds, every child sits inside its parent, and the
/// dialog is on screen wherever it fits the screen. The client applies
/// the global UI scale to the pregame and never clamps: at levels 3 and 4 on a 1280×800 window its
/// dialog runs off screen, in retail too. Eden centres
/// the dialog ([`LoginScreen::centre_dialog`]), so it is on screen
/// whenever its size fits; the other children keep the client's rows.
#[test]
fn the_screen_builds_at_every_ui_size() {
    for level in UiScaleLevel::ALL {
        let (t, _, ids) = built(level);
        let whole = t.abs_rect(t.root()).expect("root");
        let rows_fit = 200.0 + DIALOG_SIZE[1] <= whole.h;
        let fits = DIALOG_SIZE[0] <= whole.w && DIALOG_SIZE[1] <= whole.h;
        let parents: &[FrameId] = if rows_fit {
            &[ids.frame, ids.dialog, ids.panel]
        } else {
            &[ids.dialog, ids.panel]
        };
        for &p in parents {
            let outer = t.abs_rect(p).expect("parent");
            for &c in t.children(p) {
                let r = t.abs_rect(c).expect("child");
                let why = format!("{level:?} {:?}: {r:?} in {outer:?}", t.name(c));
                assert!(inside(outer, r), "{why}");
            }
        }
        let dialog = t.abs_rect(ids.dialog).expect("dialog");
        assert_eq!(
            inside(whole, dialog),
            fits,
            "{level:?}: {dialog:?} in {whole:?}"
        );
    }
}

/// At three window sizes and every interface scale, and after a resize and a
/// re-scale, the dialog's centre is the window's (±1 px).
///
/// Fails with the centring off (the client's `Login=310,200,0,0,t`): at Small
/// on 1280×800 the centre sits 182 px left of the window's and 56 px above it.
#[test]
fn the_login_dialog_is_centred_at_every_size_and_scale() {
    let centred = |t: &Tree, ids: &LoginScreen, why: &str| {
        let k = t.scale().px_per_unit;
        let whole = t.abs_rect(t.root()).expect("root");
        let d = t.abs_rect(ids.dialog).expect("dialog");
        let dx = (d.x + d.w * 0.5 - (whole.x + whole.w * 0.5)) * k;
        let dy = (d.y + d.h * 0.5 - (whole.y + whole.h * 0.5)) * k;
        assert!(
            dx.abs() <= 1.0 && dy.abs() <= 1.0,
            "{why}: off by ({dx}, {dy}) px, {d:?} in {whole:?}"
        );
    };
    for size in [[1280, 800], [1920, 1080], [1024, 768]] {
        for level in UiScaleLevel::ALL {
            let mut t = Tree::new(scale_at(level, size));
            let mut res = Resources::synthetic(heights());
            let (_, ids) = screen_in(&mut t, &mut res, None, false);
            centred(&t, &ids, &format!("{level:?} {size:?}"));
            // A resize, then a re-scale (and the re-place that follows).
            t.set_scale(scale_at(level, [size[0] - 200, size[1] - 100]));
            centred(&t, &ids, &format!("{level:?} {size:?} resized"));
            t.set_scale(scale_at(UiScaleLevel::Level4, size));
            ids.place(&mut t, &mut res, None);
            centred(&t, &ids, &format!("{level:?} {size:?} at Level4"));
        }
    }
}

/// Where it fits, the `Motd` panel keeps the client's relation to the dialog
/// ([`MOTD_FROM_LOGIN`]: centre 420 right, top 10 up) and sits right of it,
/// inside the screen; where it does not, it is hidden.
#[test]
fn the_motd_sits_beside_the_centred_dialog_where_it_fits() {
    let mut beside = 0;
    let mut hidden = 0;
    for size in [[1280, 800], [1920, 1080], [1024, 768]] {
        for level in UiScaleLevel::ALL {
            let mut t = Tree::new(scale_at(level, size));
            let mut res = Resources::synthetic(heights());
            let (_, ids) = screen_in(&mut t, &mut res, None, false);
            let motd = t
                .find_child_by_name(ids.frame, frames::screen::MOTD.1)
                .expect("the Motd");
            let whole = t.rect(t.root()).unwrap_or_default();
            let (d, m) = (t.rect(ids.dialog).unwrap(), t.rect(motd).unwrap());
            let fits = d.x + d.w * 0.5 + MOTD_FROM_LOGIN[0] + m.w * 0.5 <= whole.w
                && d.y + MOTD_FROM_LOGIN[1] >= 0.0
                && d.y + MOTD_FROM_LOGIN[1] + m.h <= whole.h;
            let why = format!("{level:?} {size:?}: {d:?} / {m:?} in {whole:?}");
            assert_eq!(t.visible(motd), fits, "{why}");
            if fits {
                beside += 1;
                assert!(m.x >= d.right(), "{why}");
                assert!(m.right() <= whole.w + 1e-3, "{why}");
                let dx = m.x + m.w * 0.5 - (d.x + d.w * 0.5);
                assert!((dx - MOTD_FROM_LOGIN[0]).abs() < 1e-3, "{why}");
                assert!((m.y - d.y - MOTD_FROM_LOGIN[1]).abs() < 1e-3, "{why}");
            } else {
                hidden += 1;
            }
        }
    }
    assert!(beside > 0, "a wide enough case was measured");
    assert!(hidden > 0, "a narrow enough case was measured");
}

#[test]
fn every_frame_carries_the_clients_code_and_name() {
    use frames::{dialog as d, panel as p, screen as s};
    let (t, _, ids) = built(UiScaleLevel::Normal);
    let named = |parent: FrameId| -> Vec<(u32, &str)> {
        t.children(parent)
            .iter()
            .filter_map(|&c| Some((t.code(c)?, t.name(c)?)))
            .collect()
    };
    assert_eq!(
        t.children(ids.dialog).last(),
        Some(&ids.caps_tip),
        "tip last"
    );
    assert_eq!(
        named(ids.panel),
        [
            p::TXT_ACCOUNT,
            p::EDIT_ACCOUNT,
            p::BTN_REMEMBER,
            p::TXT_PASSWORD,
            p::BTN_REMEMBER_PASS,
            p::EDIT_PASSWORD
        ]
    );
    assert_eq!(
        named(ids.dialog),
        [
            d::LOGIN,
            d::BTN_LOGIN,
            d::BTN_CREATE,
            d::BTN_FORGOT,
            d::BTN_NET_DIAG,
            d::URL_SUPPORT
        ]
    );
    assert_eq!(
        named(ids.frame),
        [
            s::EDEN_LOGO,
            s::BOTTOM_BAR,
            s::LOGIN,
            s::MOTD,
            s::OPTIONS_BTN
        ],
        "layer −2 (OURS: the logo's hit rect), −1, 0, 0, 1; creation order within a layer"
    );
    let layers = |p: FrameId| -> Vec<i32> { t.children(p).iter().map(|&c| t.layer(c)).collect() };
    assert_eq!(layers(ids.frame), [-2, -1, 0, 0, 1]);
    assert_eq!(layers(ids.dialog), [-1, 0, 0, 0, 0, 0, 0]);
    let mut t = t;
    let b = t.abs_rect(ids.links[0]).expect("link");
    let px = t.scale().px_per_unit;
    t.input(GameInput::PointerMoved([
        (b.x + 4.0) * px,
        (b.y + 4.0) * px,
    ]));
    assert_eq!(
        t.cursor_target(),
        crate::game::CursorTarget::Client {
            own: Some(CursorKind::System(SystemCursor::Hand))
        },
        "the link's hand"
    );
}

/// Types `s` into the focused field, then re-sends validity, as
/// `PregameUi::events` does after every input.
fn type_in(t: &mut Tree, ids: &LoginScreen, s: &str) {
    for ch in s.chars() {
        assert!(t.text(ch).consumed);
    }
    ids.refresh(t);
}

/// Backspaces the focused field `n` times, then re-sends validity.
fn backspace(t: &mut Tree, ids: &LoginScreen, n: usize) {
    for _ in 0..n {
        t.key(key(UiKey::Backspace));
        t.key(KeyEvent {
            pressed: false,
            ..key(UiKey::Backspace)
        });
    }
    ids.refresh(t);
}

/// Enter, then a click: the `LoginClicked` events they raise.
fn try_login(t: &mut Tree, ids: &LoginScreen) -> usize {
    let mut n = t.key(key(UiKey::Enter)).notifies;
    t.key(KeyEvent {
        pressed: false,
        ..key(UiKey::Enter)
    });
    n.extend(click(t, ids.login));
    n.iter()
        .filter(|n| ids.event(n) == Some(PregameEvent::LoginClicked))
        .count()
}

/// `BtnLogin` takes Enter and a click only with an account and a password, or
/// an account holding a `\`; it starts disabled. `TxtAccount` and `TxtPassword`
/// take text style 8. Fails with `LABEL_STYLE` 0.
#[test]
fn the_account_and_password_labels_are_text_style_8() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    for l in ids.labels {
        let style = t.control_mut::<Label>(l).map(|l| l.style());
        assert_eq!(style, Some(8));
    }
}

#[test]
fn log_in_is_enabled_only_as_is_valid_says() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    assert_eq!(try_login(&mut t, &ids), 0, "the empty form");
    type_in(&mut t, &ids, "a");
    assert_eq!(try_login(&mut t, &ids), 0, "an account only");
    t.set_key_focus(Some(ids.password));
    type_in(&mut t, &ids, "p");
    assert_eq!(try_login(&mut t, &ids), 2, "both: Enter and the click");
    backspace(&mut t, &ids, 1);
    assert_eq!(try_login(&mut t, &ids), 0, "the password cleared");
    t.set_key_focus(Some(ids.account));
    backspace(&mut t, &ids, 1);
    t.set_key_focus(Some(ids.password));
    type_in(&mut t, &ids, "p");
    assert_eq!(try_login(&mut t, &ids), 0, "a password only");
    backspace(&mut t, &ids, 1);
    t.set_key_focus(Some(ids.account));
    type_in(&mut t, &ids, "dom\\user");
    assert_eq!(try_login(&mut t, &ids), 2, "an account with a backslash");
}

/// The two boxes couple as the client's: `BtnRememberPass` on checks
/// `BtnRemember`; `BtnRemember` off unchecks `BtnRememberPass`; each change
/// reports both flags.
#[test]
fn remember_boxes_couple_and_report_both_flags() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let n = click(&mut t, ids.remember_pass);
    let events: Vec<_> = n
        .iter()
        .filter_map(|n| ids.remember_event(&mut t, n))
        .collect();
    assert_eq!(
        events,
        [PregameEvent::RememberChanged {
            account: true,
            password: true
        }]
    );
    let n = click(&mut t, ids.remember);
    let events: Vec<_> = n
        .iter()
        .filter_map(|n| ids.remember_event(&mut t, n))
        .collect();
    assert_eq!(
        events,
        [PregameEvent::RememberChanged {
            account: false,
            password: false
        }]
    );
}

/// `restore` checks the boxes from the flags, presets the account and
/// moves the focus to the password.
#[test]
fn restore_checks_the_boxes_and_presets_the_account() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let account: Vec<u16> = "someone@example.invalid".encode_utf16().collect();
    ids.restore(&mut t, true, true, &account);
    for id in [ids.remember, ids.remember_pass] {
        assert!(t.control_mut::<CheckBox>(id).is_some_and(|c| c.checked()));
    }
    assert_eq!(ids.account_units(&mut t), Some(account));
    assert_eq!(t.key_focus(), Some(ids.password));
}

/// The saved credential awaited: the password edit is disabled and empty,
/// Log In shut. Answered with a held password: enabled, showing the eight
/// asterisks, Log In open. Answered with none: enabled and empty. The
/// player's change of either edit is reported; unticking the box while the
/// answer is awaited gives the edit back.
#[test]
fn a_held_saved_password_shows_eight_asterisks_once_answered() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let account: Vec<u16> = "someone@example.invalid".encode_utf16().collect();
    ids.restore(&mut t, true, true, &account);
    ids.wait_for_stored_password(&mut t);
    assert!(ids.waits_for_stored_password(&t));
    assert_eq!(try_login(&mut t, &ids), 0, "no password yet");
    ids.show_stored_password(&mut t, true);
    assert!(t.is_enabled(ids.password));
    assert_eq!(STORED_PASSWORD_MASK, "********");
    let mut mask = CredentialEdit::new(64);
    mask.set_text_for_shot(STORED_PASSWORD_MASK);
    let shown = t
        .control_mut::<CredentialEdit>(ids.password)
        .map(|e| e.text_digest());
    assert_eq!(
        shown,
        Some(mask.text_digest()),
        "the edit holds the eight asterisks"
    );
    assert_eq!(try_login(&mut t, &ids), 2, "the mask opens Log In");
    ids.forget_shown_password(&mut t);
    assert!(t.is_enabled(ids.password));
    assert_eq!(try_login(&mut t, &ids), 0, "forgotten: empty again");
    assert!(ids.typed_in(&Notify::EditChanged(ids.account)));
    assert!(ids.typed_in(&Notify::EditChanged(ids.password)));
    assert!(!ids.typed_in(&Notify::EditChanged(ids.login)));
    ids.wait_for_stored_password(&mut t);
    let n = click(&mut t, ids.remember_pass);
    let _ = n
        .iter()
        .filter_map(|n| ids.remember_event(&mut t, n))
        .count();
    assert!(
        !ids.waits_for_stored_password(&t),
        "unticked: the edit is back"
    );
}

/// Where the platform keeps no credentials the remember-password box goes.
#[test]
fn without_storage_the_remember_password_box_is_dropped() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    ids.drop_remember_pass(&mut t);
    assert!(t.rect(ids.remember_pass).is_none());
    assert!(t.rect(ids.remember).is_some());
}

/// A shut gate draws `BtnLogin` with the shared disabled body; an open
/// one with its own.
#[test]
fn log_in_draws_disabled_while_the_gate_is_shut() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let mut res = Resources::synthetic(heights());
    let solid = |file_id| crate::game::UiImage {
        file_id,
        width: 4,
        height: 4,
        rgba: std::sync::Arc::from(vec![0x80; 4 * 4 * 4]),
    };
    let disabled = crate::game::widgets::button::BODY_DISABLED;
    res.insert_image(solid(disabled));
    let tex = res.image(disabled).map(|(t, _)| t.0).expect("tex");
    let greys = |t: &mut Tree, res: &mut Resources| {
        t.frame(res)
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == egui::TextureId::User(tex))
            .count()
    };
    assert!(greys(&mut t, &mut res) > 0, "the empty form");
    type_in(&mut t, &ids, "a");
    t.set_key_focus(Some(ids.password));
    type_in(&mut t, &ids, "p");
    assert_eq!(greys(&mut t, &mut res), 0, "both typed");
}

/// The four dumps of a tree: the snapshot, a probe over `BtnLogin` and
/// one over the password, and the tree's own `Debug`.
fn dumps(t: &Tree, ids: &LoginScreen) -> [String; 4] {
    let at = |id: FrameId| {
        let b = t.abs_rect(id).expect("frame");
        let px = t.scale().px_per_unit;
        #[expect(clippy::cast_possible_truncation, reason = "on-screen px")]
        let p = [
            ((b.x + b.w * 0.5) * px) as i32,
            ((b.y + b.h * 0.5) * px) as i32,
        ];
        p
    };
    [
        format!("{:?}", snapshot(t)),
        format!("{:?}", crate::game::inspect::probe(t, at(ids.login))),
        format!("{:?}", crate::game::inspect::probe(t, at(ids.password))),
        format!("{t:?}"),
    ]
}

/// Where two dumps first differ, with 80 bytes of context each side.
fn diff(a: &str, b: &str) -> String {
    let at = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let cut = |s: &str| {
        let lo = (at.saturating_sub(80)..=at)
            .find(|&i| s.is_char_boundary(i))
            .unwrap_or(0);
        let hi = (at.saturating_add(80)..=s.len())
            .find(|&i| s.is_char_boundary(i))
            .unwrap_or(s.len());
        s.get(lo..hi.min(s.len())).unwrap_or("").to_owned()
    };
    format!("at byte {at}:\n  {}\n  {}", cut(a), cut(b))
}

/// The same actions in every state: the pointer moves onto `BtnLogin`,
/// presses and releases it, then Enter goes down and up, with the
/// password focused. Returns the `LoginClicked` count and the frame's UI sounds
/// (the sidecar's `# sounds` line).
fn poke(t: &mut Tree, ids: &LoginScreen, res: &mut Resources) -> (usize, Vec<u32>) {
    t.set_key_focus(Some(ids.password));
    let b = t.abs_rect(ids.login).expect("login");
    let px = t.scale().px_per_unit;
    t.input(GameInput::PointerMoved([
        (b.x + b.w * 0.5) * px,
        (b.y + b.h * 0.5) * px,
    ]));
    let mut n = click(t, ids.login);
    n.extend(t.key(key(UiKey::Enter)).notifies);
    n.extend(
        t.key(KeyEvent {
            pressed: false,
            ..key(UiKey::Enter)
        })
        .notifies,
    );
    t.set_key_focus(Some(ids.password));
    let clicked = n
        .iter()
        .filter(|n| ids.event(n) == Some(PregameEvent::LoginClicked))
        .count();
    let sounds = t.frame(res).sounds.iter().map(|s| s.file_id).collect();
    (clicked, sounds)
}

/// Typing into the password and clearing it leaves every dump byte-identical:
/// the snapshot, a probe over `BtnLogin` and over the password, the tree's
/// `Debug`, and the frame's sounds. Each state is a fresh screen given the same
/// script (the account, then the password's typing, then a hover, press,
/// release and Enter on `BtnLogin`), so the input history (a double click, say)
/// is the same and only the password differs. With the account empty the gate
/// stays shut; with it filled it opens for "typed", and only the `LoginClicked`
/// count shows it.
#[test]
fn the_password_gate_leaves_every_dump_byte_identical() {
    for account in ["", "someone@example.com"] {
        let state = |password: &str, clear: usize| {
            let (mut t, _, ids) = built(UiScaleLevel::Normal);
            let mut res = Resources::synthetic(heights());
            type_in(&mut t, &ids, account);
            t.set_key_focus(Some(ids.password));
            type_in(&mut t, &ids, password);
            backspace(&mut t, &ids, clear);
            let (clicked, sounds) = poke(&mut t, &ids, &mut res);
            let row = snapshot(&t)
                .rows
                .into_iter()
                .find(|r| r.id == ids.login)
                .expect("row");
            assert_eq!(row.enabled, crate::game::inspect::Enabled::CredentialGated);
            assert_eq!(row.enabled.label(), "credential-gated");
            let [snap, over_login, over_password, tree] = dumps(&t, &ids);
            let sounds = format!("{sounds:?}");
            (clicked, [snap, over_login, over_password, tree, sounds])
        };
        // The empty field takes the same nine Backspaces as the cleared one.
        let (none, empty) = state("", 9);
        let (some, typed) = state("Qz7secret", 0);
        let (none_again, cleared) = state("Qz7secret", 9);
        assert_eq!([none, none_again], [0, 0], "{account:?}");
        assert_eq!(
            some,
            if account.is_empty() { 0 } else { 2 },
            "{account:?}: the gate is live"
        );
        for (i, ((e, ty), c)) in empty.iter().zip(&typed).zip(&cleared).enumerate() {
            assert!(
                e == ty,
                "{account:?}: dump {i}, empty vs typed: {}",
                diff(e, ty)
            );
            assert!(
                e == c,
                "{account:?}: dump {i}, empty vs cleared: {}",
                diff(e, c)
            );
        }
    }
}

#[test]
fn enter_and_a_click_on_log_in_raise_login_clicked_and_nothing_else_does() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    type_in(&mut t, &ids, "a");
    t.set_key_focus(Some(ids.password));
    type_in(&mut t, &ids, "p");
    t.set_key_focus(Some(ids.account));
    let r = t.key(key(UiKey::Enter));
    assert_eq!(r.notifies, vec![Notify::Activated(ids.login)]);
    let events: Vec<_> = r.notifies.iter().filter_map(|n| ids.event(n)).collect();
    assert_eq!(events, vec![PregameEvent::LoginClicked]);
    let n = click(&mut t, ids.login);
    let events: Vec<_> = n.iter().filter_map(|n| ids.event(n)).collect();
    assert_eq!(events, vec![PregameEvent::LoginClicked]);
    // Options and Remember raise nothing (the links:
    // `each_login_link_raises_the_clients_url`).
    for id in [ids.options, ids.remember] {
        let n = click(&mut t, id);
        let events: Vec<_> = n.iter().filter_map(|n| ids.event(n)).collect();
        assert_eq!(events, [], "{:?}", t.name(id));
    }
    let remember = t.control_mut::<CheckBox>(ids.remember).expect("check");
    assert!(
        remember.checked(),
        "toggles; its own event is remember_event's"
    );
    // Escape: no cancel button, nothing happens.
    let r = t.key(key(UiKey::Escape));
    assert_eq!(r.notifies, []);
}

/// No `HideUi` frame and no Hide UI
/// label anywhere on the screen; the UI stays shown after a long idle.
///
/// Fails when a Hide UI button is built.
#[test]
fn the_login_screen_offers_no_hide_ui() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let (code, name) = frames::screen::HIDE_UI;
    let rows = crate::game::inspect::snapshot(&t).rows;
    assert!(
        rows.iter()
            .all(|r| r.name != Some(name) && r.kind != "hide-ui"),
        "a HideUi frame is up"
    );
    assert!(
        t.children(ids.frame)
            .iter()
            .all(|&c| t.code(c) != Some(code)),
        "the login form is built"
    );
    assert!(
        rows.iter()
            .all(|r| r.text != TextSource::Authored(HIDE_UI_LABEL)),
        "a Hide UI label is up"
    );
    for _ in 0..30 {
        t.advance(1.0);
        ids.refresh(&mut t);
    }
    assert!(t.ui_shown(), "nothing hides the UI");
}

/// **Each link sits at the client's rect and a click raises its URL**, never
/// the login:
/// `BtnCreate` at `20,236` → account.arena.net, `BtnForgot` at `20,262` → its
/// password-reset page, `UrlSupport` at `20,314` → the help site; `BtnNetDiag`
/// (`20,288`) raises the bug report.
///
/// Fails if a link raises nothing or the wrong URL.
#[test]
fn each_login_link_raises_the_clients_url() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let [create, forgot, diag, support] = ids.links;
    // The dialog's content inset, read off the first link's place.
    let first = t.rect(create).expect("a link");
    let (dx, dy) = (first.x - 20.0, first.y - 236.0);
    for (id, y, want) in [
        (create, 236.0, None),
        (
            forgot,
            262.0,
            Some(PregameEvent::UrlLaunch(link_urls::FORGOT)),
        ),
        (diag, 288.0, Some(PregameEvent::BugReport)),
        (
            support,
            314.0,
            Some(PregameEvent::UrlLaunch(link_urls::SUPPORT)),
        ),
    ] {
        let r = t.rect(id).expect("a link");
        assert_eq!(
            (r.x - dx, r.y - dy, r.w, r.h),
            (20.0, y, 370.0, 20.0),
            "{want:?}"
        );
        let raised: Vec<_> = click(&mut t, id)
            .iter()
            .filter_map(|n| ids.event(n))
            .collect();
        assert_eq!(raised, want.into_iter().collect::<Vec<_>>(), "{want:?}");
    }
    assert_eq!(
        link_urls::FORGOT,
        "https://account.arena.net/password-reset"
    );
}

/// The client's `HideUi` label, "Hide UI".
const HIDE_UI_LABEL: u32 = 0xc551;

/// The login's own error texts first, then the default: server code 11 (a wrong
/// password) is `0x4f1`, "The password you have provided is incorrect."; `0xf4`
/// is the login's own `0x1857c`, not the default; the composed texts nest;
/// anything unlisted is `0x4f8`.
///
/// Fails at `0x15` when the login's own texts are dropped.
#[test]
fn a_sign_in_error_takes_the_login_context_then_format_default() {
    for (error, id) in [
        (0x0b, 0x4f1),
        (0x15, 0x4fd),
        (0x12, 0x500),
        (0xf4, 0x1_857c),
        (0xf9, 0x4f8),
        (0x07, 0x4e9),
        (0x3a, 0x1_36f1),
        (0x30, 0x4ee),
        (0xf3, 0x4f8),
        (1, 0x4f8),
        (0, 0x4f8),
    ] {
        assert_eq!(login_error_text(error), StringKey::Id(id), "{error:#x}");
    }
    for (error, outer, inner) in [
        (0xe1, 0x1_3fd1, 0x1_3fc8),
        (0x80, 0x1_3fd0, 0x1_3fc6),
        (0xa7, 0x7ab5, 0x7ab4),
    ] {
        assert_eq!(
            Some(login_error_text(error)),
            StringKey::nested(outer, &[inner]),
            "{error:#x}"
        );
    }
}

/// A refused instance request's error 19 is `0x509` for district 0 and `0x50a`
/// for a district; error 33 is `0x50b`; any other error is the error format's
/// default (20: the shared `0x4ee`).
#[test]
fn instance_errors_19_and_33_have_their_own_texts() {
    for (error, district, id) in [
        (19, 0, 0x509),
        (19, 2, 0x50a),
        (33, 0, 0x50b),
        (20, 0, 0x4ee),
    ] {
        assert_eq!(
            instance_error_text(error, district),
            StringKey::Id(id),
            "{error} in district {district}"
        );
    }
    assert_eq!(instance_error_text(20, 0), net_error_text(20));
}

/// `UrlSupport`: label `0xe6a4`, the text button control's blue (nobody sets a
/// colour on it), the hand, below `BtnNetDiag`.
#[test]
fn url_support_is_a_blue_link_below_network_diagnostics() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let [.., net_diag, url] = ids.links;
    assert_eq!((t.code(url), t.name(url)), (Some(8), Some("UrlSupport")));
    let (Some(u), Some(n)) = (t.rect(url), t.rect(net_diag)) else {
        panic!("both links");
    };
    assert!((u.y - n.y - 26.0).abs() < 1e-3, "314 − 288");
    let snap = snapshot(&t);
    let row = snap.rows.iter().find(|r| r.id == url).expect("row");
    assert_eq!(row.text, TextSource::Authored(string_ids::SUPPORT));
    let link = t.control_mut::<TextButton>(url).expect("text button");
    assert_eq!(
        link.colour(true),
        crate::game::widgets::text_button::TEXT_BUTTON_COLOURS[0]
    );
}

#[test]
fn focus_starts_on_the_account_and_tab_swaps_the_two_fields() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    assert_eq!(t.key_focus(), Some(ids.account));
    t.key(key(UiKey::Tab));
    assert_eq!(t.key_focus(), Some(ids.password));
    t.key(key(UiKey::Tab));
    assert_eq!(t.key_focus(), Some(ids.account), "never the buttons");
}

#[test]
fn the_account_takes_63_characters_and_marks_bad_ones() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    for ch in "Ab c".chars() {
        assert!(t.text(ch).consumed);
    }
    let e = t.control_mut::<EditBox>(ids.account).expect("account");
    assert!(e.has_invalid(), "the space is marked, not refused");
    assert_eq!(e.typed_units().len(), 4);
    assert_eq!(
        account_invalid(&"Az09+-.@_;\\ !*é".encode_utf16().collect::<Vec<_>>()),
        [
            false, false, false, false, false, false, false, false, false, false, false, true,
            true, true, true
        ]
    );
    for _ in 0..80 {
        t.text('q');
    }
    let e = t.control_mut::<EditBox>(ids.account).expect("account");
    assert_eq!(e.typed_units().len(), 63);
}

#[test]
fn the_password_is_a_credential_edit_and_probes_masked() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    assert!(t.control_mut::<CredentialEdit>(ids.password).is_some());
    assert!(t.control_mut::<EditBox>(ids.password).is_none());
    t.set_key_focus(Some(ids.password));
    assert!(!t.key_focus_ime_allowed());
    let empty = format!("{:?}", snapshot(&t));
    for ch in "Qz7secret".chars() {
        assert!(t.text(ch).consumed);
    }
    assert_eq!(format!("{:?}", snapshot(&t)), empty, "typing shows nothing");
    let snap = snapshot(&t);
    let row = snap
        .rows
        .iter()
        .find(|r| r.id == ids.password)
        .expect("row");
    assert_eq!(row.text.label(), "masked");
    let account = snap.rows.iter().find(|r| r.id == ids.account).expect("row");
    assert_eq!(account.text, TextSource::Typed);
}

#[test]
fn the_caps_tip_frame_sits_at_the_passwords_top_right_at_every_size() {
    for level in UiScaleLevel::ALL {
        let (mut t, _, ids) = built(level);
        let pw = t.abs_rect(ids.password).expect("password");
        let tip = t.abs_rect(ids.caps_tip).expect("tip");
        assert!(
            (tip.right() - (pw.right() - CAPS_TIP_INSET)).abs() < 1e-3,
            "{level:?}"
        );
        assert!((tip.y - pw.y).abs() < 1e-3, "{level:?}");
        assert!(!t.mouse_enabled(ids.caps_tip));
        // Re-placed after a scale change.
        t.set_scale(scale(UiScaleLevel::Normal));
        let pw = t.abs_rect(ids.password).expect("password");
        let tip = t.abs_rect(ids.caps_tip).expect("tip");
        assert!((tip.y - pw.y).abs() < 1e-3);
    }
    // `place` re-seats it wherever the panel went.
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    let moved = t.rect(ids.panel).expect("panel").translate([7.0, 30.0]);
    let size = t.content_size(ids.dialog);
    let at = crate::game::layout::FramePosition::from_rect(moved, size, LEFT | TOP);
    t.set_position(ids.panel, at);
    let pw = t.abs_rect(ids.password).expect("password");
    let tip = t.abs_rect(ids.caps_tip).expect("tip");
    assert!(
        (tip.y - pw.y).abs() > 1.0,
        "the panel moved, the tip not yet"
    );
    let forms = UiForms::parse(b"").expect("empty forms");
    ids.place(&mut t, &mut Resources::synthetic(heights()), Some(&forms));
    let pw = t.abs_rect(ids.password).expect("password");
    let tip = t.abs_rect(ids.caps_tip).expect("tip");
    assert!(
        (tip.y - pw.y).abs() < 1e-3 && (tip.right() - pw.right() + CAPS_TIP_INSET).abs() < 1e-3
    );
}

#[test]
fn removing_the_screen_zeroes_both_fields() {
    let (mut t, screen, ids) = built(UiScaleLevel::Normal);
    t.text('a');
    t.set_key_focus(Some(ids.password));
    t.text('b');
    let _ = crate::game::widgets::edit_box::take_edit_drops();
    t.remove(screen);
    let drops = crate::game::widgets::edit_box::take_edit_drops();
    assert_eq!(drops.len(), 2, "{drops:?}");
    assert!(drops.iter().all(|d| d.zeroed), "{drops:?}");
    assert_eq!(drops.iter().filter(|d| d.credential).count(), 1);
    assert!(!t.keyboard_captured());
}

/// Glyph faces for every face at the Normal scale's step (each glyph 5
/// wide, spacing 1, cell 12), as `measure`'s tests build them.
pub(in crate::game::screens) fn measuring_res() -> Resources {
    use crate::game::{UiGlyph, UiGlyphFace};
    use std::sync::Arc;
    let mut res = Resources::synthetic(heights());
    let glyph = UiGlyph {
        atlas: [0, 0, 5, 8],
        bearing_y: 2,
        advance: 5,
        kern_left: [0; 4],
        kern_width: [5; 4],
        kerned: false,
    };
    let face = Arc::new(UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![255_u8; 64]),
        glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
    });
    let step = scale(UiScaleLevel::Normal).text_step();
    for f in 0..8 {
        res.insert_face(0, step, f, Arc::clone(&face));
    }
    res
}

fn land(res: &mut Resources, id: u32, text: &'static str) {
    use eden_client::ui_strings::{Landed, UiText};
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Id(id),
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain(text),
        ))),
    });
}

/// F8: text-sized frames take their measured text, and a
/// language switch (strings invalidated, longer ones landed) re-sizes
/// them on the next `place`.
#[test]
fn text_sized_frames_follow_the_language() {
    use string_ids as s;
    let mut t = Tree::new(scale(UiScaleLevel::Normal));
    let mut res = measuring_res();
    let (_, ids) = screen_in(&mut t, &mut res, None, false);
    let size = |t: &Tree, id| t.rect(id).map(|r| [r.w, r.h]).expect("frame");
    let before: Vec<_> = [ids.links[0], ids.remember, ids.labels[0], ids.login]
        .iter()
        .map(|&id| size(&t, id))
        .collect();
    assert!(
        (before[0][0] - 370.0).abs() < 1e-3,
        "pending: the stand-in stays"
    );
    let english = [
        (s::CREATE, "Create Account"),
        (s::FORGOT, "Forgot Password"),
        (s::NET_DIAG, "Network Diagnostics"),
        (s::SUPPORT, "Support"),
        (s::REMEMBER, "_Remember Account Name"),
        (s::ACCOUNT, "Account:"),
        (s::PASSWORD, "Password:"),
        (s::LOGIN, "Log In"),
    ];
    for (id, text) in english {
        land(&mut res, id, text);
    }
    ids.place(&mut t, &mut res, None);
    let en = [size(&t, ids.links[0]), size(&t, ids.remember)];
    assert!(
        en[0][0] > 0.0 && en[0][0] < 370.0,
        "{en:?}: the measured link"
    );
    assert!(en[1][0] > CHECK_SIZE + CHECK_GAP, "glyph, gap and text");
    let label = size(&t, ids.labels[0]);
    assert!((label[0] - LABEL_W).abs() < 1e-3 && label[1] > 0.0);
    let login = size(&t, ids.login);
    assert!((login[0] - 100.0).abs() < 1e-3 && login[1] > BUTTON_BORDER_H);
    // The switch: every string goes, longer ones land.
    res.strings().invalidate_all(1);
    let longer = [
        (s::CREATE, "Account erstellen (lang)"),
        (s::FORGOT, "Passwort vergessen (lang)"),
        (s::NET_DIAG, "Netzwerkdiagnose (lang)"),
        (s::SUPPORT, "Support (lang)"),
        (s::REMEMBER, "Accountnamen _merken (lang)"),
        (s::ACCOUNT, "Accountname (lang):"),
        (s::PASSWORD, "Passwort (lang):"),
        (s::LOGIN, "Anmelden"),
    ];
    for (id, text) in longer {
        land(&mut res, id, text);
    }
    ids.place(&mut t, &mut res, None);
    let de = [size(&t, ids.links[0]), size(&t, ids.remember)];
    assert!(
        de[0][0] > en[0][0] && de[1][0] > en[1][0],
        "{en:?} -> {de:?}"
    );
    // Idempotent.
    ids.place(&mut t, &mut res, None);
    assert_eq!([size(&t, ids.links[0]), size(&t, ids.remember)], de);
}

/// Strings already resident when the screen is built raise no
/// `TextLanded`, so `build_login` must measure by itself: the frames
/// have their text sizes straight out of the build, with no further
/// `place`.
#[test]
fn a_build_with_resident_strings_is_measured_at_once() {
    use string_ids as s;
    let mut res = measuring_res();
    let normal = scale(UiScaleLevel::Normal);
    for (id, text) in [
        (s::CREATE, "Create Account"),
        (s::REMEMBER, "_Remember Account Name"),
        (s::LOGIN, "Log In"),
    ] {
        // Asked and landed before this screen (an earlier one used it).
        let _ = measure::string_size(&mut res, &normal, id, Measure::line(0));
        land(&mut res, id, text);
    }
    let mut t = Tree::new(scale(UiScaleLevel::Normal));
    let (_, ids) = screen_in(&mut t, &mut res, None, false);
    let size = |id| t.rect(id).map(|r| [r.w, r.h]).expect("frame");
    let link = size(ids.links[0]);
    assert!(link[0] > 0.0 && (link[0] - 370.0).abs() > 1e-3, "{link:?}");
    assert!(size(ids.remember)[0] > CHECK_SIZE + CHECK_GAP);
    // A string not resident keeps its stand-in until it lands.
    assert!((size(ids.links[1])[0] - 370.0).abs() < 1e-3);
}

/// With the retail forms file (`EDEN_GAME_DAT`), the three sections place
/// the screen and the dialog stays inside the screen at Normal.
#[test]
fn the_retail_forms_place_the_screen() {
    let Ok(dat) = std::env::var("EDEN_GAME_DAT") else {
        announce_skip("EDEN_GAME_DAT unset");
        return;
    };
    let forms = match UiForms::open(std::path::Path::new(&dat)) {
        Ok(forms) => forms,
        Err(e) => {
            announce_skip(&format!("the forms file would not open: {e}"));
            return;
        }
    };
    for name in ["ActFrLogin", "ActDlgLogin", "ActCtlLogin"] {
        assert!(forms.form(name).is_some(), "{name}");
    }
    let (t, _, ids) = built_with(UiScaleLevel::Normal, Some(&forms));
    let whole = t.abs_rect(t.root()).expect("root");
    let dialog = t.abs_rect(ids.dialog).expect("dialog");
    assert!(inside(whole, dialog), "{dialog:?}");
    let panel = t.abs_rect(ids.panel).expect("panel");
    let pw = t.abs_rect(ids.password).expect("password");
    assert!(inside(panel, pw), "{pw:?} in {panel:?}");
}

/// Log In's read (`EDEN_FLOW`): the account and the password come out
/// redacted, and the password field is emptied, so a second read has
/// nothing; the code read empties it the same way.
#[test]
fn the_credentials_are_taken_once_and_render_nothing() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    t.set_key_focus(Some(ids.account));
    for ch in "a@example.invalid".chars() {
        t.text(ch);
    }
    t.set_key_focus(Some(ids.password));
    for ch in "Qz7secret".chars() {
        t.text(ch);
    }
    let (account, password) = ids.take_credentials(&mut t).expect("both fields");
    let shown = format!("{account:?} {account} {password:?} {password}");
    assert!(
        !shown.contains("Qz7secret") && !shown.contains("example"),
        "{shown}"
    );
    assert_eq!(password.opaque_on_wire().as_bytes_on_wire(), b"Qz7secret");
    let p = t
        .control_mut::<CredentialEdit>(ids.password)
        .expect("password");
    assert!(p.is_empty(), "the password field is emptied by the read");
    let (_, again) = ids.take_credentials(&mut t).expect("both fields");
    assert_eq!(again.opaque_on_wire().as_bytes_on_wire(), []);
}

/// Presses and releases at `at` (absolute frame units).
fn click_at(t: &mut Tree, at: [Unit; 2]) -> Vec<Notify> {
    let px = t.scale().px_per_unit;
    let pos = [at[0] * px, at[1] * px];
    crate::game::test_support::click(t, pos)
}

/// (OURS): each row draws at its own size and `yOffset`,
/// centred (the client's rect rule); the table is the client's, in its order.
#[test]
fn each_logo_row_has_its_own_rect() {
    let frame = Rect::new(0.0, 0.0, 1024.0, 768.0);
    let files: Vec<u32> = LOGOS.iter().map(|r| r.file).collect();
    assert_eq!(
        files,
        [
            134_737, 164_309, 199_311, 164_311, 229_241, 300_841, 382_140, 387_619
        ]
    );
    assert_eq!(
        logo_rect(0, frame),
        Rect::new(256.0, 18.0, 512.0, 128.0),
        "512x128, 18 below"
    );
    assert_eq!(logo_rect(1, frame), Rect::new(256.0, 0.0, 512.0, 256.0));
    assert_eq!(logo_rect(2, frame), Rect::new(256.0, -26.0, 512.0, 256.0));
    for row in 3..8 {
        assert_eq!(
            logo_rect(row, frame),
            Rect::new(256.0, -33.0, 512.0, 256.0),
            "{row}"
        );
    }
    assert_eq!(
        (LOGO, LOGO_SIZE, LOGO_RISE),
        (382_140, [512.0, 256.0], 33.0),
        "the client's row 6"
    );
}

/// A click on the logo shows the next row, through all eight, wrapping;
/// the hit rect follows the row; a fresh screen shows row 0.
///
/// Fails without the wrap: the eighth click returns 8.
#[test]
fn a_click_on_the_logo_cycles_and_wraps() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    assert_eq!(ids.logo_row(&mut t), DEFAULT_LOGO);
    assert_eq!(DEFAULT_LOGO, 0, "row 0 on a fresh profile");
    let screen = t.abs_rect(ids.frame).expect("frame");
    for expected in [1, 2, 3, 4, 5, 6, 7, 0, 1] {
        let n = click(&mut t, ids.logo);
        assert!(n.contains(&Notify::Activated(ids.logo)), "{n:?}");
        assert_eq!(ids.cycle_logo(&mut t), expected);
        let hit = t.abs_rect(ids.logo).expect("hit rect");
        let want = logo_rect(expected, screen);
        assert!(
            (hit.y - want.y).abs() < 1e-3 && (hit.h - want.h).abs() < 1e-3,
            "{hit:?} vs {want:?}"
        );
    }
}

/// A saved row is restored; a value that names no row is row 0.
///
/// Fails when the saved value is taken unchecked: 99 indexes past the table.
#[test]
fn a_saved_logo_is_restored_and_a_bad_one_is_row_0() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    ids.set_logo(&mut t, 6);
    assert_eq!(ids.logo_row(&mut t), 6);
    ids.set_logo(&mut t, 99);
    assert_eq!(ids.logo_row(&mut t), 0);
    assert_eq!((logo_row(7), logo_row(8), logo_row(u32::MAX)), (7, 0, 0));
    assert_eq!(next_logo_row(7), 0);
}

/// The fields and the dialog keep their clicks where the logo lies
/// behind them: only the logo's own area cycles it.
///
/// Fails when the hit rect is above the other children: a click on the dialog
/// where it overlaps the logo cycles.
#[test]
fn a_click_on_a_field_or_the_dialog_does_not_cycle() {
    let (mut t, _, ids) = built(UiScaleLevel::Normal);
    ids.set_logo(&mut t, 6);
    let n = click(&mut t, ids.account);
    assert!(!n.contains(&Notify::Activated(ids.logo)), "{n:?}");
    let dialog = t.abs_rect(ids.dialog).expect("dialog");
    let logo = t.abs_rect(ids.logo).expect("logo");
    assert!(
        dialog.y < logo.bottom(),
        "the dialog overlaps the logo's foot"
    );
    let at = [
        dialog.x + dialog.w * 0.5,
        f32::midpoint(dialog.y, logo.bottom()),
    ];
    let n = click_at(&mut t, at);
    assert!(
        !n.contains(&Notify::Activated(ids.logo)),
        "the dialog keeps its area: {n:?}"
    );
    assert_eq!(ids.logo_row(&mut t), 6);
}

/// The sign-in's account check passes an address with one `@` (or the client's
/// `\`) and text on both sides, a domain without a dot included
/// (`"*@*"`); it refuses no `@`, two, an empty side, a bad character or a
/// trailing symbol. Error 8 is the location text. Fails at `a@b` with the
/// account-create pattern (`"*@*.*"`).
#[test]
fn the_sign_in_account_check_and_the_location_text() {
    let ok = |s: &str| login_account_valid(&s.encode_utf16().collect::<Vec<_>>());
    for good in [
        "a@b",
        "Player@Example.com",
        r"name\host",
        "a+b@c-d.e9",
        "x;y@z",
    ] {
        assert!(ok(good), "{good}");
    }
    for bad in [
        "", "ab", "a@b@c", "@b", "a@", "a b@c", "a@b.", "a@b_", "é@b",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    assert_eq!(account_invalid_text(), StringKey::Id(0x4fc));
    assert_eq!(
        Some(login_error_text(0x08)),
        StringKey::nested(0x50f, &[eden_client::ui_strings::NO_STRING, 0x11])
    );
}

/// The block text's three branches: no length, a permanent block (past `0x2237`
/// units) by reason, a timed one with the rounded-up count. Fails at 61 without
/// the rounding (`value / 60`).
#[test]
fn a_block_takes_the_clients_ban_text() {
    assert_eq!(block_text(0, 7), StringKey::Id(0x4f7));
    assert_eq!(
        block_text(1, 7),
        StringKey::numbered(0x524, &[1]).expect("a key")
    );
    assert_eq!(
        block_text(61, 1),
        StringKey::numbered(0x527, &[2]).expect("a key")
    );
    assert_eq!(block_text(60 * 0x2238, 4), StringKey::Id(0x523));
    assert_eq!(block_text(60 * 0x2238, 99), StringKey::Id(0x51e));
    assert_eq!(
        block_text(120, 99),
        StringKey::numbered(0x52b, &[2]).expect("a key")
    );
}

/// Under pref flag `0x71` the login screen builds no `Motd`, and the dialog is
/// `[ActDlgLoginMobile]`'s 410 x 238 plus its border, centred across and 123
/// from the top (`[ActFrLoginMobile]` `Login=0,123,0,0,ht`), not centred on the
/// screen; the account, password and both remember boxes are the same frames as
/// on the desktop.
///
/// Fails when the desktop dialog is built whatever the flag.
#[test]
fn the_mobile_flag_builds_the_mobile_login() {
    let mut t = Tree::new(scale(UiScaleLevel::Normal));
    let mut res = Resources::synthetic(heights());
    let (_, ids) = screen_in(&mut t, &mut res, None, true);
    assert!(ids.mobile);
    assert!(
        t.child(ids.frame, frames::screen::MOTD.0).is_none(),
        "no Motd"
    );
    let d = t.rect(ids.dialog).expect("dialog");
    let [w, _] = t.content_size(ids.frame);
    assert_eq!((d.w, d.h), (438.0, 264.0));
    assert_eq!((d.x, d.y), ((w - d.w) * 0.5, 123.0));
    let (_, _, desktop) = built(UiScaleLevel::Normal);
    assert!(!desktop.mobile);
    for id in [ids.account, ids.password, ids.remember, ids.remember_pass] {
        assert!(t.rect(id).is_some(), "{id:?}");
    }
}

/// OURS: on the touch login at every interface size on 1280 x 800 the
/// dialog ends above the bottom bar (its Support link shows) and starts on
/// the screen; at the normal size it stays at the mobile row's 123.
///
/// Fails when the dialog stays at the row's place at every size.
#[test]
fn the_mobile_dialog_fits_above_the_bottom_bar_at_every_size() {
    for level in UiScaleLevel::ALL {
        let mut t = Tree::new(scale(level));
        let mut res = Resources::synthetic(heights());
        let (_, ids) = screen_in(&mut t, &mut res, None, true);
        let d = t.rect(ids.dialog).expect("dialog");
        let bar = t
            .child(ids.frame, frames::screen::BOTTOM_BAR.0)
            .and_then(|b| t.rect(b))
            .expect("bottom bar");
        assert!(d.y >= 0.0, "{level:?}: {d:?}");
        assert!(d.y + d.h <= bar.y + 1e-3, "{level:?}: {d:?} over {bar:?}");
        if level == UiScaleLevel::Normal {
            assert_eq!(d.y, 123.0, "fits: the row's place");
        }
    }
}
