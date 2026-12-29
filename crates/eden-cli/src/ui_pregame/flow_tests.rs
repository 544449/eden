//! The pregame screens over the offline session flow: typed credentials →
//! the flow's thread → the server's roster on the ring → Play → the map's
//! loading screen; and screens rebuilt after the world where the session
//! stands. The test plays the shell: it owns the flow and hands the screens
//! its updates ([`after`]). Headless (no device, no archive); nothing opens a
//! socket.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use eden_ui::game::{FrameId, Notify, Resources, Tree};

use eden_client::PregameCharacters;
use eden_client::session::flow::{FlowStage, FlowUpdate, PlayRefusal};
use eden_client::session::play::InstanceAsk;
use eden_ui::game::screens::char_select::CharSelectScreen;

use super::tests::{res, tree};
use super::{Content, PregameContent, PregameEvent, PregameModel, Screen, flow_request};
use crate::ui_flow::{
    FlowHost, FlowMode, FlowRefusal, MOCK_OTP, MOCK_PASSWORD, SessionInbox, SessionLink,
    SessionResume, SessionUpdate,
};

/// A headless shot never starts a session flow, whatever `EDEN_FLOW` says — so
/// it can never reach Play's world (a window). The window reads the variable as
/// before.
#[test]
fn a_shot_ignores_the_flow_variable() {
    for value in ["mock", "mock-otp", "live", "x"] {
        let value = std::ffi::OsStr::new(value);
        assert_eq!(flow_request(true, Some(value)), None, "{value:?}");
    }
    assert_eq!(
        flow_request(false, Some(std::ffi::OsStr::new("mock"))),
        Some(Ok(FlowMode::Mock {
            otp: false,
            accounts: 1
        }))
    );
    assert_eq!(
        flow_request(false, Some(std::ffi::OsStr::new("live"))),
        Some(Ok(FlowMode::Live))
    );
    assert_eq!(
        flow_request(false, Some(std::ffi::OsStr::new("x"))),
        Some(Err(FlowRefusal::Unknown))
    );
    assert_eq!(flow_request(false, None), None);
}

std::thread_local! {
    /// The test's flow and the screens' inbox: what the shell holds.
    /// Thread-local, as each test drives its screens on its own thread.
    static SESSION: RefCell<Option<(FlowHost, SessionInbox)>> = const { RefCell::new(None) };
}

/// A shell's flow for this test, and the link the screens take.
fn session(otp: bool) -> SessionLink {
    session_in(FlowMode::Mock { otp, accounts: 1 })
}

/// [`session`] in `mode`.
fn session_in(mode: FlowMode) -> SessionLink {
    let host = FlowHost::start(
        mode,
        &PregameModel::demo().roster,
        crate::ui_flow::mock_map(),
    )
    .expect("the mock flow starts");
    let inbox: SessionInbox = Rc::new(RefCell::new(VecDeque::new()));
    let link = SessionLink {
        commands: host.commands(),
        inbox: Rc::clone(&inbox),
        played: Rc::default(),
        launch: Rc::default(),
        reroll: Rc::default(),
        status: Rc::default(),
    };
    SESSION.with_borrow_mut(|session| *session = Some((host, inbox)));
    link
}

fn content(tree: &mut Tree, res: &mut Resources, otp: bool) -> PregameContent {
    let mut content = PregameContent::session_screens(tree, res, None);
    content.adopt_session(session(otp), None);
    content
}

/// Screens over `EDEN_FLOW=mock-accounts`'s flow.
fn content_accounts(tree: &mut Tree, res: &mut Resources) -> PregameContent {
    let mut content = PregameContent::session_screens(tree, res, None);
    content.adopt_session(
        session_in(FlowMode::Mock {
            otp: false,
            accounts: crate::ui_flow::MOCK_GAME_ACCOUNTS,
        }),
        None,
    );
    content
}

/// One frame as the shell runs it: the flow's updates into the screens'
/// inbox, then the screens' frame.
fn after(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources) {
    SESSION.with_borrow(|session| {
        if let Some((host, inbox)) = session {
            inbox
                .borrow_mut()
                .extend(host.drain().into_iter().map(SessionUpdate::from_flow));
        }
    });
    content.after_input(tree, res);
}

fn type_into(tree: &mut Tree, frame: FrameId, text: &str) {
    tree.set_key_focus(Some(frame));
    for ch in text.chars() {
        let _ = tree.text(ch);
    }
}

fn log_in(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources, password: &str) {
    let login = *content.ui.login().expect("the login screen is up");
    type_into(tree, login.account, "someone@example.invalid");
    type_into(tree, login.password, password);
    content.on_notify(tree, res, Notify::Activated(login.login));
    after(content, tree, res);
}

/// Frames until `done`, the flow's thread answering between them (≤ 4 s).
fn settle(
    content: &mut PregameContent,
    tree: &mut Tree,
    res: &mut Resources,
    done: impl Fn(&PregameContent) -> bool,
) -> bool {
    for _ in 0..800 {
        after(content, tree, res);
        if done(content) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn stage(content: &PregameContent) -> Option<FlowStage> {
    content.flow.as_ref().and_then(|f| f.stage)
}

fn demo_len() -> usize {
    PregameModel::demo().roster.characters().len()
}

/// The whole flow through the tree: a wrong password stays on login, the
/// right one brings the server's roster, Play reaches the map's load.
#[test]
fn the_login_screen_drives_the_offline_flow_into_the_world() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    assert_eq!(
        content.model.roster.characters().len(),
        0,
        "no roster before the server's"
    );

    log_in(&mut content, &mut tree, &mut res, "wrong");
    assert!(settle(&mut content, &mut tree, &mut res, |c| matches!(
        stage(c),
        Some(FlowStage::Login { failure: Some(_) })
    )));
    let failure = match stage(&content) {
        Some(FlowStage::Login { failure }) => failure,
        _ => None,
    };
    assert_eq!(failure.and_then(|f| f.code()), Some("EDEN-3201"));
    assert_eq!(
        content.ui.screen(),
        Screen::Login,
        "a refused password stays on login"
    );

    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    assert_eq!(
        content.model.roster.characters().len(),
        demo_len(),
        "the ring shows the roster the auth server sent"
    );

    let play = content
        .ui
        .char_select()
        .map(|c| c.play)
        .expect("char select");
    content.on_notify(&mut tree, &mut res, Notify::Activated(play));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Play);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.flow.as_ref().is_some_and(|f| f.in_world.is_some())
    }));
    let entry = content
        .flow
        .as_ref()
        .and_then(|f| f.in_world)
        .expect("in the world");
    assert_eq!(entry.map_file_id, 214_476, "the mock's StoC 405");
    assert!(
        content.loading.is_up(),
        "the map loads under the loading screen"
    );
    assert!(
        content.escape(),
        "Esc on a session's Play is taken and does nothing"
    );
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Play);
}

/// The refusal opens the login's error box with the client's text for the
/// portal's server code; its OK closes it; the same refusal again opens it
/// again (the flow reports no change, `ui_flow::repeated_refusal`). The text is
/// a table key and a number: no account, no password.
///
/// Fails at the first box when `flow_stage` keeps no `login_error`, at the
/// second when `repeated_refusal` is always `None`.
#[test]
fn a_wrong_password_opens_the_login_error_box_every_time() {
    const ACCOUNT: &str = "someone@example.invalid";
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    for attempt in 0..2 {
        log_in(&mut content, &mut tree, &mut res, "wrong");
        assert!(
            settle(&mut content, &mut tree, &mut res, |c| c.ui.login_error_up()),
            "attempt {attempt}: the error box is up"
        );
        let Some(FlowStage::Login {
            failure: Some(failure),
        }) = stage(&content)
        else {
            panic!("attempt {attempt}: a failure");
        };
        assert_eq!(failure.code(), Some("EDEN-3201"));
        // The mock's `<Error code>` is the client's network error code.
        let code = failure.server_code().map(u32::from);
        assert_eq!(code, Some(super::login_error::net_error(&failure)));
        let text = content.ui.login_error(&tree).expect("the box's text");
        assert_eq!(text, super::login_error::text(&failure));
        assert!(text.table_id().is_some(), "{text:?}: a client string");
        let said = format!("{failure} {failure:?} {text:?}");
        assert!(!said.contains(ACCOUNT) && !said.contains("wrong"), "{said}");
        assert_eq!(content.ui.screen(), Screen::Login);
        let ok = content.ui.login_error_ok(&tree).expect("OK");
        content.on_notify(&mut tree, &mut res, Notify::Activated(ok));
        after(&mut content, &mut tree, &mut res);
        assert_eq!(content.ui.login_error(&tree), None, "OK closes it");
    }
}

/// A refused sign-in leaves no "connecting" box and the `Login` dialog enabled;
/// a sign-in in flight opens the box hidden, shows it after 3 s with the dialog
/// disabled, and its end closes it.
///
/// Fails at the last check when `sync_connecting` never closes.
#[test]
fn the_connecting_box_follows_the_sign_in() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    log_in(&mut content, &mut tree, &mut res, "wrong");
    assert!(settle(&mut content, &mut tree, &mut res, |c| c
        .ui
        .login_error_up()));
    assert!(content.ui.connecting().is_none(), "the refusal closed it");
    let dialog = content.ui.login().expect("login").dialog;
    assert!(tree.is_enabled(dialog));
    let flow = content.flow.as_mut().expect("a session");
    flow.connecting_at = Some(std::time::Instant::now());
    after(&mut content, &mut tree, &mut res);
    let shown = |c: &PregameContent, t: &Tree| c.ui.connecting().map(|d| d.shown(t));
    assert_eq!(
        shown(&content, &tree),
        Some(false),
        "open, before its timer"
    );
    assert!(!tree.is_enabled(dialog));
    let flow = content.flow.as_mut().expect("a session");
    flow.connecting_at = std::time::Instant::now().checked_sub(Duration::from_secs(4));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(shown(&content, &tree), Some(true), "shown after 3 s");
    content.flow.as_mut().expect("a session").connecting_at = None;
    after(&mut content, &mut tree, &mut res);
    assert!(content.ui.connecting().is_none());
    assert!(tree.is_enabled(dialog));
}

/// The mock session's screens, signed in and at character select:
/// `(content, tree, res)`.
fn at_char_select() -> (PregameContent, Tree, Resources) {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    (content, tree, res)
}

/// Character select up on card 1 (card 0 stood first), the mock session's
/// own: `(content, tree, res)` ready for a Play.
fn at_char_select_on_card_1() -> (PregameContent, Tree, Resources) {
    let (mut content, mut tree, res) = at_char_select();
    assert!(demo_len() > 1, "two cards");
    assert_eq!(content.wanted_character(), Some(0), "card 0 stands first");
    let screen = content.ui.char_select_mut().expect("char select");
    screen.select(&mut tree, Some(1));
    content.follow_screen();
    assert_eq!(content.wanted_character(), Some(1), "the pick stands");
    (content, tree, res)
}

/// The client shows the loading screen at once after Play on character
/// select. From the first
/// frame after Play until the world: the loading screen is up and no
/// character stands (card 0 never comes back).
///
/// Fails at the first frame when Play shows no loading screen (`play_loading`
/// not set).
#[test]
fn play_shows_the_loading_screen_at_once_and_no_character() {
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    content.decide(PregameEvent::PlayClicked { slot: 1 });
    for frame in 0..800 {
        after(&mut content, &mut tree, &mut res);
        assert_eq!(content.ui.screen(), Screen::Play);
        assert!(content.loading.is_up(), "frame {frame}: the loading screen");
        assert_eq!(content.wanted_character(), None, "frame {frame}: nobody");
        if content.flow.as_ref().is_some_and(|f| f.in_world.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(content.flow.as_ref().is_some_and(|f| f.in_world.is_some()));
}

/// A Play that fails: the loading screen goes and character select comes back
/// on the played card. Refused by the server (the flow's `Stage(CharSelect)`
/// then `PlayRefused`, as `Flow::play_refused` sends them) it opens the error
/// box (the default error format's text); refused before anything was sent
/// (`FlowUpdate::PlayNotSent`, the flow still at character select) no box
/// opens.
///
/// Fails when `PlayRefused` is ignored (no box, the loading screen up).
#[test]
fn a_failed_play_returns_to_character_select_with_a_box_only_when_refused() {
    let refused = vec![
        FlowUpdate::Stage(FlowStage::CharSelect),
        FlowUpdate::PlayRefused {
            error: 5,
            refused: PlayRefusal::Select,
        },
    ];
    let text = eden_ui::game::screens::login::net_error_text(5);
    for (case, updates, error) in [
        ("refused", refused, Some(text)),
        ("not sent", vec![FlowUpdate::PlayNotSent], None),
    ] {
        let (mut content, mut tree, mut res) = at_char_select_on_card_1();
        content.decide(PregameEvent::PlayClicked { slot: 1 });
        content.after_input(&mut tree, &mut res);
        assert!(content.loading.is_up(), "{case}");
        content
            .flow
            .as_ref()
            .expect("a session")
            .link
            .inbox
            .borrow_mut()
            .extend(updates.into_iter().map(SessionUpdate::Flow));
        content.after_input(&mut tree, &mut res);
        assert_eq!(content.ui.screen(), Screen::CharSelect, "{case}");
        assert!(
            !content.loading.is_up(),
            "{case}: the loading screen is gone"
        );
        assert_eq!(ring(&content), Some(1), "{case}: the played card");
        assert_eq!(content.ui.login_error(&tree), error, "{case}");
    }
}

/// A game link lost in an outpost: the rebuilt character select stands on the
/// played card with the lost connection's box over it.
///
/// Fails when `GameLinkLost` is ignored (no box).
#[test]
fn a_lost_game_link_shows_its_box_over_character_select() {
    let (mut content, mut tree, mut res) = rebuilt_after_playing(|r| r.without(0).expect("card 0"));
    let card = ring(&content);
    content
        .flow
        .as_ref()
        .expect("a session")
        .link
        .inbox
        .borrow_mut()
        .push_back(SessionUpdate::Flow(FlowUpdate::GameLinkLost));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(
        content.ui.login_error(&tree),
        Some(eden_ui::game::screens::login::net_error_text(7))
    );
    let ok = content.ui.login_error_ok(&tree).expect("OK");
    content.on_notify(&mut tree, &mut res, Notify::Activated(ok));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.login_error(&tree), None, "OK closes it");
    assert_eq!(
        (content.ui.screen(), ring(&content)),
        (Screen::CharSelect, card)
    );
}

/// A creation's refused instance request (the same two updates, from the
/// type picker): character select comes back with the redirect's error box.
#[test]
fn a_refused_creation_returns_to_character_select_with_the_error() {
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    content.decide(PregameEvent::CreateClicked);
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CreateType);
    {
        let link = &content.flow.as_ref().expect("a session").link;
        let mut inbox = link.inbox.borrow_mut();
        for stage in [FlowStage::CreateJoining, FlowStage::CharSelect] {
            inbox.push_back(SessionUpdate::Flow(FlowUpdate::Stage(stage)));
        }
        inbox.push_back(SessionUpdate::Flow(FlowUpdate::PlayRefused {
            error: 19,
            refused: PlayRefusal::Instance(InstanceAsk {
                opcode: 41,
                map_id: 0,
                district: 0,
                asked_again: false,
            }),
        }));
    }
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(
        content.ui.login_error(&tree),
        Some(eden_ui::game::screens::login::instance_error_text(19, 0))
    );
}

/// (`NavigateToCharname` 707-711, `RerollFailed`
/// "Failed to select character to play"): a reroll's refused Play with
/// `return_on_fail` plays the first character instead, the reroll back
/// marked with the reason. Fails when `PlayRefused` ends the reroll.
#[test]
fn a_refused_reroll_play_goes_back_to_the_first_character() {
    use eden_client::qol::reroll::{Failure, Plan};
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    let roster = std::sync::Arc::clone(&content.model.roster);
    {
        let link = &content.flow.as_ref().expect("a session").link;
        link.reroll.replace(Some(crate::ui_flow::RerollRequest {
            to: crate::ui_flow::PlayedCard { roster, index: 1 },
            plan: Plan {
                revert: Some(0),
                ..Plan::default()
            },
            played: true,
        }));
    }
    content.decide(PregameEvent::PlayClicked { slot: 1 });
    content.after_input(&mut tree, &mut res);
    {
        let link = &content.flow.as_ref().expect("a session").link;
        let mut inbox = link.inbox.borrow_mut();
        inbox.push_back(SessionUpdate::Flow(FlowUpdate::Stage(
            FlowStage::CharSelect,
        )));
        inbox.push_back(SessionUpdate::Flow(FlowUpdate::PlayRefused {
            error: 5,
            refused: PlayRefusal::Select,
        }));
    }
    content.after_input(&mut tree, &mut res);
    content.after_input(&mut tree, &mut res);
    let link = &content.flow.as_ref().expect("a session").link;
    let pending = link.reroll.borrow();
    let back = pending.as_ref().expect("the reroll back");
    assert_eq!(back.to.index, 0, "the first character");
    assert_eq!(back.plan.failed, Some(Failure::NotPlayed));
    assert!(back.played, "played at once");
}

/// The same for a live create: `392` plays the new character from the creation
/// screen, whose card the roster does not hold yet; the Play screen stands
/// nobody, never the card selected before the create.
///
/// Fails when the creation screen's switch to Play keeps the selection.
#[test]
fn a_create_played_at_once_stands_nobody_not_the_old_card() {
    let (mut content, mut tree, mut res) = at_char_select();
    assert_eq!(content.wanted_character(), Some(0));
    content.next = Some(Screen::CharCreate);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharCreate);
    content.flow_stage(FlowStage::Joining);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Play);
    assert_eq!(content.wanted_character(), None);
}

/// The second-factor dialog's code: typed into its field, then OK.
fn submit_code(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources, code: &str) {
    let d = content.ui.second_factor().expect("the dialog is up");
    let (field, ok) = (d.code, d.ok);
    type_into(tree, field, code);
    content.on_notify(tree, res, Notify::Activated(ok));
    after(content, tree, res);
}

/// (`mock-otp`): the portal's prompt opens the client's
/// second-factor dialog over the login screen (the `Login` dialog hidden);
/// OK sends the code once. A rejected code closes the
/// dialog and brings the `Login` dialog back under the login's own error
/// box for the portal's code (the mock's bare refusal: `0xf3`), as the
/// client does; a new Log In asks again and the right code reaches character
/// select. Fails when the dialog is not opened on the prompt, or is kept open
/// on a rejection.
#[test]
fn a_code_prompt_opens_the_second_factor_dialog() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, true);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.ui.second_factor().is_some()
    }));
    assert_eq!(content.ui.screen(), Screen::Login);
    let login = *content.ui.login().expect("login");
    assert!(!tree.visible(login.dialog), "the Login dialog is hidden");

    submit_code(&mut content, &mut tree, &mut res, "999999");
    assert!(
        settle(&mut content, &mut tree, &mut res, |c| c.ui.login_error_up()),
        "a rejected code opens the login's error box"
    );
    let Some(FlowStage::Login {
        failure: Some(failure),
    }) = stage(&content)
    else {
        panic!("a rejected code ends the attempt");
    };
    assert_eq!(failure.code(), Some("EDEN-3205"));
    assert!(content.ui.second_factor().is_none(), "the dialog is closed");
    assert!(tree.visible(login.dialog), "the Login dialog is back");
    assert_eq!(
        content.ui.login_error(&tree),
        Some(eden_ui::game::screens::login::login_error_text(0xf3)),
        "the client's box for the portal's code"
    );
    let ok = content.ui.login_error_ok(&tree).expect("OK");
    content.on_notify(&mut tree, &mut res, Notify::Activated(ok));
    after(&mut content, &mut tree, &mut res);

    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(
        settle(&mut content, &mut tree, &mut res, |c| {
            c.ui.second_factor().is_some()
        }),
        "a new Log In asks again"
    );
    submit_code(&mut content, &mut tree, &mut res, MOCK_OTP);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    // The command that carries it logs no code.
    let command = crate::ui_flow::FlowCommand::Code(eden_core::OtpCode::new(MOCK_OTP.into()), true);
    assert!(!format!("{command:?}").contains(MOCK_OTP));
}

/// `mock-accounts`: the portal's two game accounts open the
/// client's `ChooseAccount` dialog over the login screen (the `Login` dialog
/// hidden), its rows sorted (`Eden Account 1` first, the portal's index 1)
/// and the first selected; OK closes it at once, brings the `Login` dialog
/// back, and the pick reaches character select. Fails when the dialog is not
/// opened on the stage (`session.rs`), or the pick is sent as the display row
/// instead of the portal index (the mock still signs in, so the index is
/// checked on the event).
///
/// First the chooser's Cancel: it leaves the choice (`Flow::cancel`), the
/// dialog closed and the `Login` dialog back, no error box. Fails when Cancel
/// is not sent to the flow (the stage stays `ChooseAccount`).
#[test]
fn several_accounts_open_the_chooser_which_cancel_leaves_and_ok_signs_in_from() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content_accounts(&mut tree, &mut res);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.ui.choose_account().is_some()
    }));
    let cancel = content.ui.choose_account().expect("up").cancel;
    content.on_notify(&mut tree, &mut res, Notify::Activated(cancel));
    after(&mut content, &mut tree, &mut res);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        matches!(stage(c), Some(FlowStage::Login { .. })) && c.ui.choose_account().is_none()
    }));
    let login = *content.ui.login().expect("login");
    assert!(
        tree.visible(login.dialog),
        "Cancel: the Login dialog is back"
    );
    assert_eq!(stage(&content), Some(FlowStage::Login { failure: None }));
    assert!(!content.ui.login_error_up(), "Cancel: no error box");

    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.ui.choose_account().is_some()
    }));
    let login = *content.ui.login().expect("login");
    assert!(!tree.visible(login.dialog), "the Login dialog is hidden");
    let d = content.ui.choose_account().expect("up");
    assert_eq!(d.rows.len(), 2);
    let ok = d.ok;
    let first = d.rows[0];
    assert_eq!(
        tree.control_mut::<eden_ui::game::screens::choose_account::AccountRow>(first)
            .map(|r| (r.index(), r.selected())),
        Some((1, true)),
        "Eden Account 1 sorts first and is selected"
    );
    let events = content.ui.events(
        &mut tree,
        &mut res,
        &[Notify::Activated(ok)],
        &content.model,
        None,
    );
    assert_eq!(events, [PregameEvent::AccountChosen { index: 1 }]);
    for event in events {
        content.decide(event);
    }
    after(&mut content, &mut tree, &mut res);
    assert!(content.ui.choose_account().is_none(), "closed at once");
    assert!(tree.visible(login.dialog), "the Login dialog is back");
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
}

/// Cancel leaves the prompt (`Flow::cancel`) and brings the
/// `Login` dialog back, as the client's notify to its parent. Fails when Cancel
/// is not sent to the flow. With no failure and no box: fails when
/// `Flow::cancel` ends with a failure.
#[test]
fn cancel_returns_to_the_login_dialog() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, true);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.ui.second_factor().is_some()
    }));
    let cancel = content.ui.second_factor().expect("up").cancel;
    content.on_notify(&mut tree, &mut res, Notify::Activated(cancel));
    after(&mut content, &mut tree, &mut res);
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        matches!(stage(c), Some(FlowStage::Login { .. })) && c.ui.second_factor().is_none()
    }));
    let login = *content.ui.login().expect("login");
    assert!(tree.visible(login.dialog), "the Login dialog is back");
    // The client shows no message: a cancel is not a failure.
    assert_eq!(stage(&content), Some(FlowStage::Login { failure: None }));
    assert!(!content.ui.login_error_up(), "no error box");
}

/// A confirmed delete goes to the server; the ring shrinks on its answer.
#[test]
fn a_confirmed_delete_is_the_servers_to_answer() {
    let (mut content, mut tree, mut res) = at_char_select();

    content.decide(PregameEvent::DeleteConfirmed { slot: 0 });
    assert_eq!(
        content.model.roster.characters().len(),
        demo_len(),
        "nothing changes before the server answers"
    );
    let shrunk = demo_len() - 1;
    assert!(settle(&mut content, &mut tree, &mut res, |c| {
        c.model.roster.characters().len() == shrunk
    }));
    assert_eq!(content.ui.screen(), Screen::CharSelect);
}

/// A session creates through its flow (`Flow::begin_create` / `create`), so
/// both Create buttons stay as the button states update sets them — enabled on
/// the server's roster with room for a character. A `CreateClicked` opens the
/// type picker, whose choice asks the flow for the creation instance; no card
/// is added by the click.
#[test]
fn creation_under_a_session_flow_is_offered_and_opens_the_type_picker() {
    let (mut content, mut tree, mut res) = at_char_select();
    let screen = content.ui.char_select().expect("char select");
    for name in ["CharCreate", "CharCreateNoChar"] {
        let id = screen.ids().child(name).expect("the button exists");
        assert!(tree.is_enabled(id), "{name} is disabled under a flow");
    }

    content.decide(PregameEvent::CreateClicked);
    assert_eq!(content.next, Some(Screen::CreateType));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CreateType);
    assert_eq!(content.model.roster.characters().len(), demo_len());
}

/// Character select's `CurrTerritory` selects the login blob's
/// preference 4 (the mock's invented blob has none: 0); a pick writes
/// preferences 4 and 3 (saved as the client does), which
/// the next character-select build selects and Play's district reads, and
/// marks the account save; a pair out of domain is refused. Fails when the pick
/// is not written (`set_district_prefs`), or the domain check is dropped (the
/// territory 7 clamps to 0).
#[test]
fn a_territory_pick_is_kept_for_the_next_character_select() {
    let (mut content, _tree, _res) = at_char_select();
    assert_eq!(content.model.district_territory, 0, "the blob's (unset)");
    content.decide(PregameEvent::TerritoryPicked {
        territory: 2,
        language: 3,
    });
    assert_eq!(content.model.district_territory, 2);
    assert_eq!(
        content.district_prefs(),
        (2, 3),
        "Play's `PlayWith` district"
    );
    let save = content.options.take_prefs_save();
    assert!(save.is_some_and(|c| c.account), "an account save is due");
    content.decide(PregameEvent::TerritoryPicked {
        territory: 7,
        language: 0,
    });
    assert_eq!(content.district_prefs(), (2, 3), "out of domain: refused");
    assert_eq!(content.model.district_territory, 2);
}

/// Log Out from character select clears `LastLoginMethod` and
/// `PlatformAutoLogin`, signs the session out and shows the login screen; a
/// new sign-in works.
///
/// Fails when the two writes are dropped.
#[test]
fn log_out_clears_the_login_prefs_and_a_new_sign_in_works() {
    use eden_client::options::{PrefId, flag, value};
    let method = PrefId::Value(value::LAST_LOGIN_METHOD);
    let auto = PrefId::Flag(flag::PLATFORM_AUTO_LOGIN);
    let (mut content, mut tree, mut res) = at_char_select();
    content.options.set_pref(method, 2);
    content.options.set_pref(auto, 1);

    content.decide(PregameEvent::LogoutClicked);
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Login);
    assert_eq!(
        (content.options.pref(method), content.options.pref(auto)),
        (0, 0)
    );

    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
}

/// The login screen's MOTD lists nothing before the client has
/// a location (the MOTD's text build stops on the location −1),
/// and after a login and a log out lists at least this week's two bonuses
/// (`login_motd::items`), the first expanded. Fails when the location is never
/// set (`login_succeeded`).
#[test]
fn the_motd_lists_its_items_once_the_client_has_a_location() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    let first = content.ui.motd().expect("the MOTD frame");
    assert_eq!(first.entries, [], "no location yet");
    assert_eq!(tree.opacity(first.frame), 0.0);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    content.decide(PregameEvent::LogoutClicked);
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Login);
    let motd = content.ui.motd().expect("the MOTD frame");
    assert!(motd.entries.len() >= 2, "the week's PvE and PvP bonuses");
    assert!(tree.is_fading(motd.frame), "fading in");
}

/// The shell drops these screens for the world and, on "Character Select",
/// builds new ones that take the session where it stands: character select on
/// the server's roster, the same link (a second Play works), and the Logout
/// button then reaches the login screen and stays there. They keep the login's
/// slot capacity (fails when `adopt_session` drops it).
#[test]
fn rebuilt_screens_stand_at_character_select_and_log_out_reaches_login() {
    let (mut first, _tree, _res) = at_char_select();
    let roster = std::sync::Arc::clone(&first.model.roster);
    let capacity = first.model.capacity;
    assert!(capacity.is_some(), "the login's capacity");
    let link = first.flow.take().map(|flow| flow.link).expect("a session");
    drop(first);

    // The shell's rebuild after the world, on a fresh tree.
    let mut res = self::res();
    let mut tree = self::tree(&res);
    let mut content = PregameContent::session_screens(&mut tree, &mut res, None);
    content.adopt_session(
        link,
        Some(SessionResume {
            roster: Some(roster),
            stage: FlowStage::CharSelect,
            account_prefs: None,
            played: None,
        }),
    );
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(content.model.roster.characters().len(), demo_len());
    // The rebuilt screens keep the login's slot capacity, so
    // `SlotCount` reads "n of m" (`0xa373`), not the bare count.
    assert_eq!(content.model.capacity, capacity);

    let logout = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("Logout"))
        .expect("Logout exists");
    content.on_notify(&mut tree, &mut res, Notify::Activated(logout));
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Login);
    assert!(settle(&mut content, &mut tree, &mut res, |c| stage(c)
        == Some(FlowStage::Login { failure: None })));
    for _ in 0..20 {
        after(&mut content, &mut tree, &mut res);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(content.ui.screen(), Screen::Login, "and stays there");
}

/// Screens rebuilt after a failure in the world stand at the login screen.
#[test]
fn rebuilt_screens_after_a_failure_stand_at_login() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::session_screens(&mut tree, &mut res, None);
    content.adopt_session(
        session(false),
        Some(SessionResume {
            roster: None,
            stage: FlowStage::Login {
                failure: Some(eden_client::session::flow::FlowFailure::GameDisconnected),
            },
            account_prefs: None,
            played: None,
        }),
    );
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::Login);
    assert_eq!(content.model.roster.characters().len(), 0);
}

/// The screens' Play of card 2, then the shell's rebuild after the world on
/// `roster` (the server's list now): `PlayedCard` as the link recorded it.
fn rebuilt_after_playing(
    roster: impl FnOnce(&PregameCharacters) -> PregameCharacters,
) -> (PregameContent, Tree, Resources) {
    let (mut first, _tree, _res) = at_char_select();
    assert!(demo_len() > 3, "four cards");
    first.decide(PregameEvent::PlayClicked { slot: 2 });
    let played = first
        .flow
        .as_ref()
        .and_then(|f| f.link.played.borrow().clone())
        .expect("the Play is recorded for the shell");
    assert_eq!(played.index, 2);
    let now = std::sync::Arc::new(roster(&first.model.roster));
    drop(first);

    let mut res = self::res();
    let mut tree = self::tree(&res);
    let mut content = PregameContent::session_screens(&mut tree, &mut res, None);
    content.adopt_session(
        session(false),
        Some(SessionResume {
            roster: Some(now),
            stage: FlowStage::CharSelect,
            account_prefs: None,
            played: Some(played),
        }),
    );
    after(&mut content, &mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    (content, tree, res)
}

/// The login's first character select: the flow's roster, then its `current`
/// character, then the stage, as `Flow::push_roster` / `set_stage` send them;
/// a fresh login screen with nothing selected yet, and `-character` `launch`
/// given to the shell.
fn first_select_launched(current: Option<usize>, launch: Option<&str>) -> PregameContent {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    if let Some(name) = launch {
        let link = &content.flow.as_ref().expect("a session").link;
        link.launch
            .replace(Some(eden_client::CharacterName::new(name.to_owned())));
    }
    let roster = std::sync::Arc::clone(&PregameModel::demo().roster);
    let link = &content.flow.as_ref().expect("a session").link;
    let mut inbox = link.inbox.borrow_mut();
    inbox.push_back(SessionUpdate::Roster(roster));
    inbox.push_back(SessionUpdate::Flow(FlowUpdate::CurrentCharacter(current)));
    inbox.push_back(SessionUpdate::Flow(FlowUpdate::Stage(
        FlowStage::CharSelect,
    )));
    drop(inbox);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    content
}

/// The first character select after login selects the account's current
/// character (the login's `AtoC 17`, `FlowUpdate::CurrentCharacter`), not card
/// 0, and nothing when no card is it, as the card update finds no name.
/// GWToolbox's `LoginModule.cpp` 45–58: `-character <name>` selects that card
/// instead and is used up (the slot is empty after); a name no card has leaves
/// the client's own selection, as `SelectCharacterToPlay` fails and does
/// nothing.
///
/// Fails when `flow_stage` ignores the flow's current character, when a `None`
/// current falls back to card 0, or when `launch_selection` returns `None`.
#[test]
fn the_first_select_is_the_launch_character_else_the_current_one() {
    for (current, launch, card) in [
        (Some(0), Some("Synthetic Charlie"), Some(2)),
        (Some(1), Some("Nobody Here"), Some(1)),
        (Some(2), None, Some(2)),
        (None, None, None),
    ] {
        let case = format!("current {current:?}, launch {launch:?}");
        let content = first_select_launched(current, launch);
        assert_eq!(ring(&content), card, "{case}");
        assert_eq!(content.wanted_character(), card, "{case}");
        let link = &content.flow.as_ref().expect("a session").link;
        assert!(
            link.launch.borrow().is_none(),
            "{case}: the first visit only"
        );
    }
}

/// The ring's selection.
fn ring(content: &PregameContent) -> Option<usize> {
    content
        .ui
        .char_select()
        .and_then(CharSelectScreen::selected)
}

/// The played character is gone from the server's list (deleted or
/// renamed): the client selects nothing, so nobody stands.
///
/// Fails when `reselect` falls back to card 0.
#[test]
fn back_from_the_world_a_missing_name_selects_nothing() {
    let (content, _tree, _res) = rebuilt_after_playing(|r| r.without(2).expect("card 2"));
    assert_eq!(content.wanted_character(), None);
    assert_eq!(ring(&content), None);
}

/// A roster arriving while character select is up rebuilds it on the name
/// it held, not on card 0.
///
/// Fails when the roster arm keeps no `held` (card 0 selected).
#[test]
fn a_new_roster_keeps_the_selected_name() {
    let (mut content, mut tree, mut res) = rebuilt_after_playing(|r| r.without(0).expect("card 0"));
    assert_eq!(content.wanted_character(), Some(1));
    let shorter = content.model.roster.without(2).expect("card 2");
    content
        .flow
        .as_ref()
        .expect("a session")
        .link
        .inbox
        .borrow_mut()
        .push_back(SessionUpdate::Roster(std::sync::Arc::new(shorter)));
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.wanted_character(), Some(1), "the same name");
    assert_eq!(ring(&content), Some(1));
}

/// With no backdrop the window sleeps until input, so a session asks for
/// frames only while something can arrive without one: an answer due or a
/// stage in passing. At rest on character select it sleeps.
#[test]
fn a_session_wants_frames_only_while_it_waits() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    assert!(!content.animating(), "the login screen at rest");
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(content.animating(), "the sign-in's answer is due");
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    after(&mut content, &mut tree, &mut res);
    assert!(!content.animating(), "character select at rest");
}

/// Card 0 played, then the screens rebuilt after the world on
/// `roster(played roster)` with the shell's reroll slot holding card `to`
/// of the played roster (the one the world listed), if any.
fn rebuilt_with_reroll(
    to: Option<usize>,
    roster: impl FnOnce(&PregameCharacters) -> PregameCharacters,
) -> (PregameContent, Tree, Resources) {
    rebuilt_with_reroll_plan(to, eden_client::qol::reroll::Plan::default(), roster)
}

/// [`rebuilt_with_reroll`] with the reroll's `plan`.
fn rebuilt_with_reroll_plan(
    to: Option<usize>,
    plan: eden_client::qol::reroll::Plan,
    roster: impl FnOnce(&PregameCharacters) -> PregameCharacters,
) -> (PregameContent, Tree, Resources) {
    let (mut first, _tree, _res) = at_char_select();
    first.decide(PregameEvent::PlayClicked { slot: 0 });
    let played = first
        .flow
        .as_ref()
        .and_then(|f| f.link.played.borrow().clone())
        .expect("card 0 played");
    let listed = std::sync::Arc::clone(&played.roster);
    let now = std::sync::Arc::new(roster(&first.model.roster));
    drop(first);

    let mut res = self::res();
    let mut tree = self::tree(&res);
    let mut content = PregameContent::session_screens(&mut tree, &mut res, None);
    let link = session(false);
    if let Some(index) = to {
        link.reroll.replace(Some(crate::ui_flow::RerollRequest {
            to: crate::ui_flow::PlayedCard {
                roster: listed,
                index,
            },
            plan,
            played: false,
        }));
    }
    content.adopt_session(
        link,
        Some(SessionResume {
            roster: Some(now),
            stage: FlowStage::CharSelect,
            account_prefs: None,
            played: Some(played),
        }),
    );
    after(&mut content, &mut tree, &mut res);
    (content, tree, res)
}

/// GWToolbox's reroll (`RerollWindow.cpp` `NavigateToCharname`,
/// `SelectCharacterToPlay(name, true)`): back from the world with a reroll in
/// flight, the screens select its character by name and play it at once, and mark it played for the
/// next world; without one they stand at character select on the played
/// card, and nothing is played.
///
/// Fails when `reroll_play` returns `false` (character select stays).
#[test]
fn a_reroll_plays_its_character_at_once_and_only_then() {
    // The server's list lost card 1: the reroll's card 2 is now at 1.
    let (content, _tree, _res) = rebuilt_with_reroll(Some(2), |r| r.without(1).expect("card 1"));
    assert_eq!(content.ui.screen(), Screen::Play, "played at once");
    let link = &content.flow.as_ref().expect("a session").link;
    assert!(
        link.reroll.borrow().as_ref().is_some_and(|r| r.played),
        "kept for the next world"
    );
    let played = link.played.borrow().clone().expect("the Play is recorded");
    assert_eq!(played.index, 1, "by name");

    let (content, _tree, _res) = rebuilt_with_reroll(None, |r| r.without(1).expect("card 1"));
    assert_eq!(
        content.ui.screen(),
        Screen::CharSelect,
        "no reroll: no Play"
    );
    assert_eq!(ring(&content), Some(0), "the played card");
}

/// (`RerollFailed`, `PendingLogout` 680-683):
/// back from the world with a reroll whose character no card has, the
/// screens play the first character instead when the plan carries
/// `return_on_fail`'s card, the reroll back marked with the reason (no
/// reroll back from it); without it nothing is played. Fails when
/// `reroll_selection` ends the reroll.
#[test]
fn a_reroll_to_a_lost_card_goes_back_to_the_first_character() {
    use eden_client::qol::reroll::{Failure, Plan};
    let plan = Plan {
        revert: Some(0),
        ..Plan::default()
    };
    let (content, _tree, _res) =
        rebuilt_with_reroll_plan(Some(2), plan, |r| r.without(2).expect("card 2"));
    assert_eq!(
        content.ui.screen(),
        Screen::Play,
        "the first character played"
    );
    let link = &content.flow.as_ref().expect("a session").link;
    let pending = link.reroll.borrow();
    let back = pending.as_ref().expect("the reroll back");
    assert!(back.played);
    assert_eq!(back.plan.failed, Some(Failure::NoCharacter));
    assert_eq!(back.plan.revert, None, "none from it");
    let played = link.played.borrow().clone().expect("the Play is recorded");
    assert_eq!(played.index, 0);
    drop(pending);
    let (content, _tree, _res) = rebuilt_with_reroll(Some(2), |r| r.without(2).expect("card 2"));
    assert_eq!(
        content.ui.screen(),
        Screen::CharSelect,
        "off: nothing played"
    );
    assert_eq!(ring(&content), Some(0), "the played card");
    let link = &content.flow.as_ref().expect("a session").link;
    assert!(link.reroll.borrow().is_none(), "the reroll ended");
}

/// The character select's `StatusOverride` drop list.
fn status_list(content: &PregameContent) -> FrameId {
    content
        .ui
        .char_select()
        .and_then(|s| s.ids().child("StatusOverride"))
        .expect("the status list")
}

/// The Play hands the flow the list's pick, and the shell's first world takes
/// it as the table's status. Fails when `picked_status` is not refreshed in
/// `feed` (online).
#[test]
fn the_play_carries_the_status_pick() {
    use eden_client::friends::status;
    use eden_ui::game::widgets::drop_list::DropList;
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    let list = status_list(&content);
    // Row 2 is "Do not disturb" (`STATUS_ITEMS`).
    tree.control_mut::<DropList>(list)
        .expect("a drop list")
        .set_selected(2);
    after(&mut content, &mut tree, &mut res);
    content.decide(PregameEvent::PlayClicked { slot: 1 });
    let link = &content.flow.as_ref().expect("a session").link;
    assert_eq!(link.status.borrow().sent, Some(status::DND));
}

/// (`OverrideDefaultOnlineStatus`): a character select built
/// with the switch on selects the status at the last map load; off (the
/// default), the client's item 0. Fails when `status_built` is not called from
/// `built`.
#[test]
fn character_select_selects_the_remembered_status_while_on() {
    use eden_client::friends::status;
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::widgets::drop_list::DropList;
    for (remember, row) in [(true, 1), (false, 0)] {
        let mut res = res();
        let mut tree = tree(&res);
        let mut content = PregameContent::session_screens(&mut tree, &mut res, None);
        content.options.set_pref(
            PrefId::Eden(EdenPref::RememberOnlineStatus),
            u32::from(remember),
        );
        let link = session(false);
        link.status.borrow_mut().memory.map_loaded(status::AWAY);
        content.adopt_session(
            link,
            Some(SessionResume {
                roster: Some(std::sync::Arc::clone(&PregameModel::demo().roster)),
                stage: FlowStage::CharSelect,
                account_prefs: None,
                played: None,
            }),
        );
        after(&mut content, &mut tree, &mut res);
        assert_eq!(content.ui.screen(), Screen::CharSelect);
        let list = status_list(&content);
        let picked = tree.control_mut::<DropList>(list).map(|l| l.selected());
        assert_eq!(picked, Some(row), "remember {remember}: Away is row 1");
    }
}

/// Play on a card whose own network error code is set opens the net-error box
/// and sends no play: no loading screen, character select stays.
///
/// Fails when the card's error is not read (the loading screen comes up).
#[test]
fn play_on_a_card_with_an_error_shows_the_box_and_does_not_play() {
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    // The roster is shared with the screen: a copy less card 0, so card 1
    // leads it, taken out and pushed back with its error set.
    let mut roster = content.model.roster.without(0).expect("card 0");
    let mut card = roster.remove(0).expect("card 1");
    card.error = 0x20;
    roster.push(card);
    content.model.roster = std::sync::Arc::new(roster);
    let last = content.model.roster.characters().len() - 1;
    content.decide(PregameEvent::PlayClicked { slot: last });
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert!(!content.loading.is_up(), "no play");
    assert_eq!(
        content.ui.login_error(&tree),
        Some(eden_ui::game::screens::login::net_error_text(0x20))
    );
}

/// A refused delete opens the net-error box over character select; result 1
/// (cancelled) does not.
///
/// Fails when the refusal is only logged (no box).
#[test]
fn a_refused_delete_shows_the_error_box() {
    use eden_client::session::DeleteOutcome;
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    let push = |content: &mut PregameContent, error: u32| {
        let link = &content.flow.as_ref().expect("a session").link;
        link.inbox
            .borrow_mut()
            .push_back(SessionUpdate::Flow(FlowUpdate::Deleted(
                DeleteOutcome::Refused { error },
            )));
    };
    push(&mut content, 1);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.login_error(&tree), None, "1: cancelled");
    push(&mut content, 7);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(
        content.ui.login_error(&tree),
        Some(eden_ui::game::screens::login::net_error_text(7))
    );
}

/// No characters on an unrestricted account opens creation; a restricted
/// account or a roster with a card does not; the Play error test is any
/// non-zero but pending.
#[test]
fn no_characters_opens_creation() {
    let mut empty = PregameModel::empty();
    assert!(super::opens_creation(&empty));
    empty.restrictions.account_restricted = true;
    assert!(!super::opens_creation(&empty));
    assert!(!super::opens_creation(&PregameModel::demo()));
    assert!(!super::card_error_blocks_play(0));
    assert!(!super::card_error_blocks_play(u32::MAX), "pending");
    assert!(super::card_error_blocks_play(0x6b));
}

/// A login's content-bit masks restrict an
/// account with no chapter and seed the creation model; a create's copy (the
/// same masks) leaves a `StoC 380`'s values alone.
///
/// Fails at the 380 check when `roster_masks` ignores `before`.
#[test]
fn the_login_masks_restrict_and_seed_creation() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::with_model(
        &mut tree,
        &mut res,
        None,
        Screen::CharSelect,
        PregameModel::demo(),
    );
    let none = PregameCharacters::from_login(2, 8, Vec::new()).with_content_bits(0, 0);
    content.model.roster = std::sync::Arc::new(none);
    content.roster_masks(None);
    assert!(content.model.restrictions.account_restricted);
    let owned = PregameCharacters::from_login(2, 8, Vec::new()).with_content_bits(1, 0);
    content.model.roster = std::sync::Arc::new(owned);
    content.roster_masks(None);
    assert!(!content.model.restrictions.account_restricted);
    assert_eq!(
        (
            content.model.creation.chapter_mask_pvm,
            content.model.creation.chapter_mask_pvp
        ),
        (3, 3)
    );
    content.model.creation.chapter_mask_pvm = 0x06;
    let same = content.model.roster.chapter_masks();
    content.roster_masks(same);
    assert_eq!(
        content.model.creation.chapter_mask_pvm, 0x06,
        "the 380's stays"
    );
}

/// `StoC 380`'s values as the client reads them
/// (the PvM chapter mask = v0 | v2, `…Pvp` = v1) reach the creation
/// model, and the type picker is built again on them.
///
/// Fails when `PvM` is read from v1, or the model is left at the demo's.
#[test]
fn the_chapter_masks_reach_the_creation_model() {
    use eden_ui::game::screens::CreationModel;
    assert_eq!(
        CreationModel::chapter_masks([0x02, 0x08, 0x04, 0xff]),
        (0x06, 0x08)
    );
    let (mut content, mut tree, mut res) = at_char_select_on_card_1();
    content.decide(PregameEvent::CreateClicked);
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.ui.screen(), Screen::CreateType);
    {
        let link = &content.flow.as_ref().expect("a session").link;
        link.inbox
            .borrow_mut()
            .push_back(SessionUpdate::ChapterMasks {
                pvm: 0x06,
                pvp: 0x02,
            });
    }
    content.after_input(&mut tree, &mut res);
    assert_eq!(content.model.creation.chapter_mask_pvm, 0x06);
    assert_eq!(content.model.creation.chapter_mask_pvp, 0x02);
    assert_eq!(
        content.ui.screen(),
        Screen::CreateType,
        "rebuilt, still the picker"
    );
}

// ---- the saved password --------------------------------------------------------

const ACCOUNT: &str = "someone@example.invalid";

/// The screens over `store` (in memory; never the OS's).
fn with_store(content: &mut PregameContent, store: &eden_platform::credentials::MemoryStore) {
    content.credentials = super::credentials::CredentialHost::new(Box::new(store.clone()));
}

/// Flag `0x5f` (and `0x2d`) as a tick of "remember password" sets them.
fn tick_remember_password(content: &mut PregameContent, tree: &mut Tree, res: &mut Resources) {
    use eden_ui::game::widgets::check_box::CheckBox;
    let login = *content.ui.login().expect("the login screen is up");
    if let Some(check) = tree.control_mut::<CheckBox>(login.remember_pass) {
        check.set_checked(true);
    }
    content.on_notify(tree, res, Notify::CheckedOn(login.remember_pass));
}

/// The login screen as built with flag `0x5f` set and `ACCOUNT`
/// remembered (the prefs file's part, which a test build has none of).
fn rebuilt_remembering(content: &mut PregameContent, tree: &mut Tree) {
    use eden_client::options::{PrefId, flag};
    content
        .options
        .set_pref(PrefId::Flag(flag::EMAIL_ADDRESS), 1);
    content
        .options
        .set_pref(PrefId::Flag(flag::SAVE_PASSWORD), 1);
    let login = *content.ui.login().expect("the login screen is up");
    let units: Vec<u16> = ACCOUNT.encode_utf16().collect();
    login.restore(tree, true, true, &units);
    content.restore_password(tree, login, true);
}

/// The remember-password box sets both flags at once (`RememberChanged`).
#[test]
fn remember_changed_sets_both_flags() {
    use eden_client::options::{PrefId, flag};
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    tick_remember_password(&mut content, &mut tree, &mut res);
    assert_eq!(content.options.pref(PrefId::Flag(flag::SAVE_PASSWORD)), 1);
    assert_eq!(content.options.pref(PrefId::Flag(flag::EMAIL_ADDRESS)), 1);
}

/// The round trip: ticked, typed, signed in: the store keeps the account
/// and password; a login screen built remembering them has the password edit
/// disabled and empty, and Log In with nothing typed signs in on the saved
/// password.
#[test]
fn remembered_password_round_trips_through_the_store() {
    let store = eden_platform::credentials::MemoryStore::default();
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, &store);
    tick_remember_password(&mut content, &mut tree, &mut res);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    assert!(settle(&mut content, &mut tree, &mut res, |_| store
        .account()
        .is_some()));
    assert_eq!(store.account().as_deref(), Some(ACCOUNT));
    assert!(
        store.password_is(MOCK_PASSWORD),
        "the typed password is kept"
    );

    let mut res = self::res();
    let mut tree = self::tree(&res);
    let mut fresh = self::content(&mut tree, &mut res, false);
    with_store(&mut fresh, &store);
    rebuilt_remembering(&mut fresh, &mut tree);
    let login = *fresh.ui.login().expect("the login screen is up");
    assert!(!tree.is_enabled(login.password), "the edit is disabled");
    assert!(settle(&mut fresh, &mut tree, &mut res, |c| c
        .credentials
        .stored
        .is_some()));
    assert!(
        tree.is_enabled(login.password),
        "answered: the edit is enabled"
    );
    // The edit holds the mask; Log In signs in with the held password (the
    // mask would be refused by the mock portal).
    fresh.on_notify(&mut tree, &mut res, Notify::Activated(login.login));
    assert!(settle(&mut fresh, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
}

/// A sign-in that completes before the storage question's answer was taken
/// is kept, and forgotten, all the same. **Fails if** the host waits for
/// that answer to send, as a quick sign-in then loses the password.
#[test]
fn a_sign_in_ahead_of_the_storage_answer_is_kept() {
    let wait = |done: &dyn Fn() -> bool| {
        (0..800).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            done()
        })
    };
    let store = eden_platform::credentials::MemoryStore::default();
    let mut host = super::credentials::CredentialHost::new(Box::new(store.clone()));
    let password = eden_core::Password::new(MOCK_PASSWORD.to_owned());
    host.signing_in(Some((ACCOUNT.to_owned(), password)));
    host.signed_in(true);
    assert_eq!(host.storage(), None, "no answer was taken");
    assert!(wait(&|| store.password_is(MOCK_PASSWORD)), "kept");
    host.signing_in(None);
    host.signed_in(false);
    assert!(wait(&|| store.account().is_none()), "forgotten");
}

/// A completed sign-in with "remember password" unticked forgets Eden's
/// entry.
#[test]
fn an_unticked_completed_sign_in_forgets_the_entry() {
    let store = eden_platform::credentials::MemoryStore::default();
    store.put(ACCOUNT, MOCK_PASSWORD);
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, &store);
    log_in(&mut content, &mut tree, &mut res, MOCK_PASSWORD);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
        == Screen::CharSelect));
    assert!(settle(&mut content, &mut tree, &mut res, |_| store
        .account()
        .is_none()));
}

/// A failed sign-in keeps nothing new and forgets nothing.
#[test]
fn a_failed_sign_in_keeps_and_forgets_nothing() {
    use eden_client::options::{PrefId, flag};
    let store = eden_platform::credentials::MemoryStore::default();
    store.put("kept@example.invalid", "kept");
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, &store);
    content
        .options
        .set_pref(PrefId::Flag(flag::SAVE_PASSWORD), 1);
    log_in(&mut content, &mut tree, &mut res, "wrong");
    assert!(settle(&mut content, &mut tree, &mut res, |c| matches!(
        stage(c),
        Some(FlowStage::Login { failure: Some(_) })
    )));
    for _ in 0..20 {
        after(&mut content, &mut tree, &mut res);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(store.account().as_deref(), Some("kept@example.invalid"));
    assert!(store.password_is("kept"));
}

/// A saved credential for another account is not used: the password edit
/// is given back.
#[test]
fn a_saved_password_for_another_account_is_not_used() {
    let store = eden_platform::credentials::MemoryStore::default();
    store.put("other@example.invalid", MOCK_PASSWORD);
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, &store);
    rebuilt_remembering(&mut content, &mut tree);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c
        .credentials
        .storage()
        .is_some()
        && !c.credentials.reading()));
    let login = *content.ui.login().expect("the login screen is up");
    assert!(tree.is_enabled(login.password), "the edit is given back");
    assert!(content.credentials.stored.is_none());
}

/// A read waiting on the store (a keyring's unlock prompt) leaves the screen
/// usable: the edit stays disabled and Log In signs nothing in; unticking the
/// box gives the edit back and calls the read off; its late answer is not
/// used.
#[test]
fn a_waiting_read_is_called_off_when_the_box_is_unticked() {
    use eden_ui::game::widgets::check_box::CheckBox;
    let store = eden_platform::credentials::MemoryStore::default();
    store.put(ACCOUNT, MOCK_PASSWORD);
    store.hold_reads();
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, &store);
    rebuilt_remembering(&mut content, &mut tree);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c
        .credentials
        .reading()));
    let login = *content.ui.login().expect("the login screen is up");
    assert!(
        tree.visible(login.remember_pass),
        "storage answered: the box is shown"
    );
    assert!(!tree.is_enabled(login.password));
    content.on_notify(&mut tree, &mut res, Notify::Activated(login.login));
    for _ in 0..10 {
        after(&mut content, &mut tree, &mut res);
    }
    assert!(stage(&content).is_none_or(|s| matches!(s, FlowStage::Login { .. })));
    if let Some(check) = tree.control_mut::<CheckBox>(login.remember_pass) {
        check.set_checked(false);
    }
    content.on_notify(&mut tree, &mut res, Notify::CheckedOff(login.remember_pass));
    assert!(settle(&mut content, &mut tree, &mut res, |_| !store.reads_held()));
    assert!(tree.is_enabled(login.password), "the edit is given back");
    assert!(!content.credentials.reading());
    for _ in 0..20 {
        after(&mut content, &mut tree, &mut res);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        content.credentials.stored.is_none(),
        "the late answer is dropped"
    );
}

/// Where the store says there is no storage, the remember-password box goes
/// and the password edit is given back even with flag `0x5f` set.
#[test]
fn without_storage_the_box_goes_and_the_edit_comes_back() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    content.credentials =
        super::credentials::CredentialHost::new(Box::new(eden_platform::credentials::NoStorage));
    rebuilt_remembering(&mut content, &mut tree);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c
        .credentials
        .storage()
        .is_some()));
    let login = *content.ui.login().expect("the login screen is up");
    assert!(tree.rect(login.remember_pass).is_none());
    assert!(tree.is_enabled(login.password));
}

/// The screen remembering `ACCOUNT` over `store`, its answer settled.
fn answered(store: &eden_platform::credentials::MemoryStore) -> (PregameContent, Tree, Resources) {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = content(&mut tree, &mut res, false);
    with_store(&mut content, store);
    rebuilt_remembering(&mut content, &mut tree);
    assert!(settle(&mut content, &mut tree, &mut res, |c| c
        .credentials
        .storage()
        .is_some()
        && !c.credentials.reading()));
    (content, tree, res)
}

/// Nothing saved: once answered the password edit is enabled and nothing
/// is held.
#[test]
fn with_nothing_saved_the_edit_is_enabled_and_empty() {
    let store = eden_platform::credentials::MemoryStore::default();
    let (content, tree, _res) = answered(&store);
    let login = *content.ui.login().expect("the login screen is up");
    assert!(tree.is_enabled(login.password));
    assert!(content.credentials.stored.is_none());
}

/// The player's change of the account or the password text, or unticking
/// the box, forgets the held password: the next Log In signs in with what
/// is typed (here the right password, where the held one is wrong).
#[test]
fn typing_or_unticking_forgets_the_held_password() {
    use eden_ui::game::widgets::check_box::CheckBox;
    for change in 0..3 {
        let store = eden_platform::credentials::MemoryStore::default();
        store.put(ACCOUNT, "held-but-wrong");
        let (mut content, mut tree, mut res) = answered(&store);
        assert!(content.credentials.stored.is_some(), "held");
        let login = *content.ui.login().expect("the login screen is up");
        let notify = match change {
            // The account's notify alone (its text kept for the mock portal).
            0 => Notify::EditChanged(login.account),
            1 => {
                type_into(&mut tree, login.password, "x");
                Notify::EditChanged(login.password)
            }
            _ => {
                if let Some(check) = tree.control_mut::<CheckBox>(login.remember_pass) {
                    check.set_checked(false);
                }
                Notify::CheckedOff(login.remember_pass)
            }
        };
        content.on_notify(&mut tree, &mut res, notify);
        assert!(
            content.credentials.stored.is_none(),
            "change {change}: forgotten"
        );
        assert!(tree.is_enabled(login.password));
        type_into(&mut tree, login.password, MOCK_PASSWORD);
        content.on_notify(&mut tree, &mut res, Notify::Activated(login.login));
        assert!(
            settle(&mut content, &mut tree, &mut res, |c| c.ui.screen()
                == Screen::CharSelect),
            "change {change}: the typed password signed in"
        );
    }
}

/// Edit Account under a session: opening it, picking each choice with
/// Next, the content page and back, and Cancel send nothing to any
/// server (the flow's command channel stays empty) and leave the session
/// at character select.
#[test]
fn edit_account_sends_nothing() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    let (commands, sent) = std::sync::mpsc::channel();
    content.adopt_session(
        SessionLink {
            commands,
            inbox: Rc::default(),
            played: Rc::default(),
            launch: Rc::default(),
            reroll: Rc::default(),
            status: Rc::default(),
        },
        None,
    );
    content.after_input(&mut tree, &mut res);
    let _before = sent.try_iter().count();
    let edit = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("EditAcct"))
        .expect("EditAcct exists");
    let stood = content.wanted_character();
    assert!(stood.is_some(), "a character stands on character select");
    content.on_notify(&mut tree, &mut res, Notify::Activated(edit));
    content.after_input(&mut tree, &mut res);
    let d = content.ui.edit_account().expect("Edit Account opens");
    assert_eq!(content.wanted_character(), None, "nobody stands under it");
    let (radios, next, prev, cancel, link) = (d.radios, d.next_button, d.prev, d.cancel, d.play_nc);
    // The four choices that send nothing (Manage Account and Account
    // Deletion, last, ask for the site link: `edit_account_site_link_*`).
    for radio in radios.into_iter().take(4) {
        content.on_notify(&mut tree, &mut res, Notify::CheckedOn(radio));
        content.on_notify(&mut tree, &mut res, Notify::Activated(next));
        content.after_input(&mut tree, &mut res);
    }
    content.on_notify(&mut tree, &mut res, Notify::Activated(prev));
    content.on_notify(&mut tree, &mut res, Notify::Activated(link));
    content.on_notify(&mut tree, &mut res, Notify::Activated(cancel));
    content.after_input(&mut tree, &mut res);
    assert!(content.ui.edit_account().is_none(), "Cancel closed it");
    assert_eq!(content.ui.screen(), Screen::CharSelect);
    assert_eq!(
        content.wanted_character(),
        stood,
        "the character stands again"
    );
    assert_eq!(sent.try_iter().count(), 0, "nothing was sent");
}

/// A fake browser: the links it was handed (test links only).
#[derive(Clone, Default)]
struct FakeOpener(Rc<RefCell<Vec<String>>>);

impl super::url_launch::UrlLaunch for FakeOpener {
    fn launch(&mut self, url: &str) -> std::io::Result<()> {
        self.0.borrow_mut().push(url.to_owned());
        Ok(())
    }
}

/// Character select under a session whose commands land in `sent`, Edit
/// Account open, a fake browser.
fn edit_account_with_link() -> (
    PregameContent,
    Tree,
    Resources,
    std::sync::mpsc::Receiver<crate::ui_flow::FlowCommand>,
    FakeOpener,
    SessionInbox,
) {
    let mut res = res();
    let mut tree = tree(&res);
    let mut content = PregameContent::new(&mut tree, &mut res, None, Screen::CharSelect);
    let (commands, sent) = std::sync::mpsc::channel();
    let inbox: SessionInbox = Rc::default();
    content.adopt_session(
        SessionLink {
            commands,
            inbox: Rc::clone(&inbox),
            played: Rc::default(),
            launch: Rc::default(),
            reroll: Rc::default(),
            status: Rc::default(),
        },
        None,
    );
    let opener = FakeOpener::default();
    content.urls = Box::new(opener.clone());
    content.after_input(&mut tree, &mut res);
    let _ = sent.try_iter().count();
    let edit = content
        .ui
        .char_select()
        .and_then(|c| c.ids().child("EditAcct"))
        .expect("EditAcct exists");
    content.on_notify(&mut tree, &mut res, Notify::Activated(edit));
    content.after_input(&mut tree, &mut res);
    (content, tree, res, sent, opener, inbox)
}

/// Picks radio `index` and presses Next: the one command sent, as
/// `(request, delete)`.
fn ask_link(
    content: &mut PregameContent,
    tree: &mut Tree,
    res: &mut Resources,
    sent: &std::sync::mpsc::Receiver<crate::ui_flow::FlowCommand>,
    index: usize,
) -> (u32, bool) {
    let d = content.ui.edit_account().expect("open");
    let (radio, next) = (d.radios[index], d.next_button);
    content.on_notify(tree, res, Notify::CheckedOn(radio));
    content.on_notify(tree, res, Notify::Activated(next));
    content.after_input(tree, res);
    let asked: Vec<_> = sent.try_iter().collect();
    let [crate::ui_flow::FlowCommand::AccountSiteLink { request, delete }] = asked[..] else {
        panic!("one site-link request, not {asked:?}");
    };
    (request, delete)
}

/// The fake answer for `request`.
fn answer(
    inbox: &SessionInbox,
    request: u32,
    link: Result<
        eden_client::session::flow::AccountLinkUrl,
        eden_client::session::flow::PortalError,
    >,
) {
    inbox
        .borrow_mut()
        .push_back(SessionUpdate::Flow(FlowUpdate::AccountSiteLink {
            request,
            link,
        }));
}

/// An invented link on no real host.
const FAKE_LINK: &str = "https://example.invalid/login?token=fake&client_id=gw1_game";

fn fake_link() -> eden_client::session::flow::AccountLinkUrl {
    eden_client::session::flow::AccountLinkUrl::new(FAKE_LINK.to_owned())
}

/// Account Deletion: one request to the flow, the answer's link handed to
/// the browser once and nowhere else, the box gone, the screen back on its
/// type page.
#[test]
fn edit_account_site_link_opens_the_answer_once() {
    let (mut content, mut tree, mut res, sent, opener, inbox) = edit_account_with_link();
    let (request, delete) = ask_link(&mut content, &mut tree, &mut res, &sent, 5);
    assert!(delete, "Account Deletion asks for the deletion link");
    assert!(content.ui.site_link_box().is_some(), "Connecting...");
    // The flow appends the redirect; here the answer is a test link.
    answer(&inbox, request, Ok(fake_link()));
    content.after_input(&mut tree, &mut res);
    assert_eq!(*opener.0.borrow(), [FAKE_LINK]);
    assert!(content.ui.site_link_box().is_none());
    let next = content
        .ui
        .edit_account()
        .map(|d| d.next_button)
        .expect("the screen stays");
    assert!(tree.is_enabled(next), "usable again");
    assert_eq!(sent.try_iter().count(), 0, "no retry, nothing more sent");
}

/// A failed request: the error box once, nothing opened, no retry.
#[test]
fn edit_account_site_link_failure_shows_the_error_once() {
    use eden_client::session::flow::PortalError;
    let (mut content, mut tree, mut res, sent, opener, inbox) = edit_account_with_link();
    let (request, _) = ask_link(&mut content, &mut tree, &mut res, &sent, 4);
    answer(
        &inbox,
        request,
        Err(PortalError::AccountSiteLinkFailed { status: Some(503) }),
    );
    content.after_input(&mut tree, &mut res);
    assert!(opener.0.borrow().is_empty());
    assert!(content.ui.login_error(&tree).is_some(), "the error box");
    assert!(content.ui.site_link_box().is_none());
    for _ in 0..3 {
        content.after_input(&mut tree, &mut res);
    }
    assert_eq!(sent.try_iter().count(), 0, "no retry");
}

/// Account Deletion, Cancel on the box, Manage Account: the deletion's
/// answer arrives while Manage waits and opens nothing (link or error, no
/// box); Manage's own answer opens Manage's link.
#[test]
fn edit_account_site_link_late_answer_opens_nothing() {
    use eden_client::session::flow::PortalError;
    let (mut content, mut tree, mut res, sent, opener, inbox) = edit_account_with_link();
    let (deletion, _) = ask_link(&mut content, &mut tree, &mut res, &sent, 5);
    let cancel = content
        .ui
        .site_link_box()
        .map(|b| b.cancel)
        .expect("the box");
    content.on_notify(&mut tree, &mut res, Notify::Activated(cancel));
    content.after_input(&mut tree, &mut res);
    let (manage, delete) = ask_link(&mut content, &mut tree, &mut res, &sent, 4);
    assert!(!delete);
    answer(&inbox, deletion, Ok(fake_link()));
    answer(
        &inbox,
        deletion,
        Err(PortalError::AccountSiteLinkFailed { status: None }),
    );
    content.after_input(&mut tree, &mut res);
    assert!(
        opener.0.borrow().is_empty(),
        "the deletion page never opens"
    );
    assert!(content.ui.login_error(&tree).is_none(), "no box");
    assert!(content.ui.site_link_box().is_some(), "Manage still waits");
    answer(&inbox, manage, Ok(fake_link()));
    content.after_input(&mut tree, &mut res);
    assert_eq!(opener.0.borrow().len(), 1);
}

/// The shop promotion's answer comes with the screen up: it shows the store
/// button on the same screen, the cards and the fade going on. Fails when the
/// promotion rebuilds character select (another ring).
#[test]
fn the_store_promotion_keeps_the_screen_that_is_up() {
    let (mut content, mut tree, mut res) = at_char_select();
    after(&mut content, &mut tree, &mut res);
    let screen = |c: &PregameContent| {
        let s = c.ui.char_select().expect("character select");
        (s.ring, s.ids().child("Purchase").expect("the store button"))
    };
    let (ring, store) = screen(&content);
    let on = !content.model.restrictions.store_promotion;
    let link = &content.flow.as_ref().expect("a session").link;
    link.inbox
        .borrow_mut()
        .push_back(SessionUpdate::Flow(FlowUpdate::StorePromotion(on)));
    // Not `after`: the mock's own answer may be on its way.
    content.after_input(&mut tree, &mut res);
    assert_eq!(screen(&content), (ring, store), "the same screen");
    assert_eq!(tree.visible(store), on);
}
