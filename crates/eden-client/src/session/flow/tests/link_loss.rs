//! A link lost while playing: the game link, the account link, both, and one
//! that dies without a word. No character select may stand whose Play cannot
//! work: it has its account link, or the login screen comes with the reason.

use std::io::ErrorKind;
use std::time::Duration;

use super::super::{ACCOUNT_ANSWER_WAIT, FlowError, FlowFailure, FlowUpdate, NO_ACCOUNT_LINK};
use super::{Agent, FlowStage, PASSWORD, Rig, TestFlow, failure, pump_until, sign_in};
use crate::labels::trace_tests::captured;
use crate::maps::world_map::district::District;
use crate::session::reconnect_data::LocalRecord;

/// `CtoA 14` then `CtoA 41`: an ordinary Play of the current character.
const PLAY: &[u16] = &[14, 41];

/// Slot 0 in the world, its updates taken.
fn in_world(flow: &mut TestFlow) {
    sign_in(flow, PASSWORD);
    pump_until(flow, |s| s == FlowStage::CharSelect);
    play(flow);
    flow.take_updates();
}

fn play(flow: &mut TestFlow) {
    flow.play(0).expect("play");
    let stage = pump_until(flow, |s| {
        matches!(s, FlowStage::InWorld(_) | FlowStage::Login { .. })
    });
    assert!(matches!(stage, FlowStage::InWorld(_)), "{stage:?}");
}

fn pump(flow: &mut TestFlow) {
    for _ in 0..4 {
        flow.pump(Duration::ZERO);
    }
}

fn login_with(reason: FlowFailure) -> FlowStage {
    FlowStage::Login {
        failure: Some(reason),
    }
}

/// What the screens are told of a loss, in order.
fn told(flow: &mut TestFlow) -> Vec<&'static str> {
    flow.take_updates()
        .iter()
        .filter_map(|update| match update {
            FlowUpdate::Stage(FlowStage::CharSelect) => Some("character select"),
            FlowUpdate::Stage(FlowStage::Login { .. }) => Some("login"),
            FlowUpdate::GameLinkLost => Some("lost"),
            FlowUpdate::ReconnectOfferTimed => Some("reconnect?"),
            _ => None,
        })
        .collect()
}

// --- the game link ------------------------------------------------------------

/// An outpost is never reconnected to: a link that is cut, or breaks with no
/// close (found by a read or by a send), leaves character select with the
/// reason, and Play asks for a new instance. Fails when an outpost's record is
/// kept (the reconnect prompt, and Play joins the dead instance) or the error
/// is a failure of the session (login).
#[test]
fn a_game_link_lost_in_an_outpost_leaves_a_character_select_that_plays() {
    for (cut, send) in [(true, false), (false, false), (false, true)] {
        let case = format!("cut {cut}, send {send}");
        let (mut flow, _) = Rig::new().build();
        in_world(&mut flow);
        if cut {
            flow.game.cut();
        } else {
            flow.game.break_link();
        }
        if send {
            flow.send_chat(1, &[65])
                .expect("the loss is told by the stage");
        }
        pump(&mut flow);
        assert_eq!(flow.stage(), FlowStage::CharSelect, "{case}");
        assert_eq!(told(&mut flow), ["character select", "lost"], "{case}");
        play(&mut flow);
        assert_eq!(
            flow.auth.flushes.last().map(Vec::as_slice),
            Some(PLAY),
            "{case}"
        );
        assert_eq!((flow.game.connects, flow.auth.connects), (2, 1), "{case}");
    }
}

/// An explorable instance keeps its reconnect prompt.
#[test]
fn a_broken_game_link_in_an_instance_offers_the_reconnect() {
    let (mut flow, _) = Rig::explorable().build();
    in_world(&mut flow);
    flow.game.break_link();
    pump(&mut flow);
    assert_eq!(told(&mut flow), ["character select", "reconnect?"]);
}

// --- the account link ---------------------------------------------------------

/// The world goes on; leaving it leads to the login screen with the reason,
/// and the next sign-in plays. Fails when the loss ends the session (no world)
/// or the leave goes to character select.
#[test]
fn an_account_link_cut_in_the_world_ends_with_the_world() {
    let (mut flow, clock) = Rig::new().build();
    in_world(&mut flow);
    flow.auth.cut();
    pump(&mut flow);
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
    // Two heartbeats later too, with a status set and a chat line sent.
    clock.advance(Duration::from_secs(241));
    flow.set_player_status(1).expect("dropped, not an error");
    flow.send_chat(1, &[65]).expect("the game link works");
    pump(&mut flow);
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
    assert_eq!(flow.game.chat_sends.len(), 1);
    assert_eq!(told(&mut flow), [""; 0]);
    flow.leave_world().expect("a leave");
    pump(&mut flow);
    assert_eq!(flow.stage(), login_with(FlowFailure::AuthDisconnected));
    assert_eq!(told(&mut flow), ["login"], "no character select between");
    in_world(&mut flow);
    assert_eq!(flow.auth.flushes.last().map(Vec::as_slice), Some(PLAY));
}

/// The warnings `act` logs.
fn warnings(act: impl FnOnce()) -> Vec<String> {
    let ((), records) = captured(act);
    records
        .into_iter()
        .filter(|record| record.level == tracing::Level::WARN)
        .map(|record| record.message)
        .collect()
}

/// The log's one line of a loss tells a clean close, a reset and another
/// read error apart, with ages and opcodes and nothing else. Fails when the
/// read's error is not kept (all three a clean close).
#[test]
fn the_log_tells_how_the_account_link_ended() {
    for (error, ending) in [
        (None, "a clean close by the server"),
        (Some(ErrorKind::ConnectionReset), "a reset"),
        (Some(ErrorKind::TimedOut), "a read error (timed out)"),
    ] {
        let (mut flow, clock) = Rig::new().build();
        in_world(&mut flow);
        clock.advance(Duration::from_secs(20));
        flow.set_player_status(1).expect("sent");
        clock.advance(Duration::from_millis(10_500));
        match error {
            Some(kind) => flow.auth.break_with(kind),
            None => flow.auth.cut(),
        }
        assert_eq!(
            warnings(|| pump(&mut flow)),
            [format!(
                "session flow: the account link was lost; the game goes on: {ending}; \
                 link open for 30.5 s; last in: AtoC 9, 30.5 s ago; \
                 last out: CtoA 14, 10.5 s ago; next heartbeat in 89.5 s"
            )]
        );
        assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
    }
}

/// Off the game too, before the login screen comes.
#[test]
fn the_log_tells_a_loss_on_character_select() {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.auth.break_with(ErrorKind::ConnectionReset);
    let lines = warnings(|| flow.pump(Duration::ZERO));
    assert_eq!(
        lines,
        [
            "session flow: the account link was lost: a reset; link open for 0.0 s; \
             last in: AtoC 3, 0.0 s ago; last out: CtoA 14, 0.0 s ago; next heartbeat in 120.0 s",
            "session flow: back to the login screen",
        ]
    );
}

/// An `AtoC 3` that answers nothing leaves its error in the log and changes
/// nothing else. Fails when the error is only counted.
#[test]
fn an_error_nobody_asked_for_is_logged_with_its_code() {
    let (mut flow, _) = Rig::new().build();
    in_world(&mut flow);
    flow.auth.send_error(9999, 0x23);
    let ((), records) = captured(|| pump(&mut flow));
    let told: Vec<_> = records
        .iter()
        .filter(|record| record.message.contains("answers no request"))
        .map(|record| record.fields.clone())
        .collect();
    assert_eq!(told, [[("error".to_owned(), "35".to_owned())]]);
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
}

/// An in-game redirect needs the account link: the world stays and shows the
/// error. Fails when the request is dropped in silence.
#[test]
fn a_redirect_with_no_account_link_shows_the_error() {
    let (mut flow, _) = Rig::new().build();
    in_world(&mut flow);
    flow.auth.cut();
    pump(&mut flow);
    let to = District {
        mission: 4,
        territory: 0,
        language: 0,
        district: 0,
    };
    assert_eq!(flow.redirect_mission(to), Ok::<(), FlowError>(()));
    assert!(flow.take_updates().iter().any(|update| matches!(
        update,
        FlowUpdate::RedirectRefused { error: NO_ACCOUNT_LINK, ask } if ask.map_id == 4
    )));
    pump(&mut flow);
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
}

/// On character select the login screen comes at once.
#[test]
fn an_account_link_cut_on_character_select_is_the_login_screen() {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.auth.cut();
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), login_with(FlowFailure::AuthDisconnected));
}

// --- both ---------------------------------------------------------------------

/// Whichever is seen first, the login screen comes with the reason and stays
/// usable. Fails when the game loss ignores the account link.
#[test]
fn both_links_cut_is_the_login_screen_with_the_reason() {
    for game_first in [false, true] {
        let (mut flow, _) = Rig::new().build();
        in_world(&mut flow);
        if game_first {
            flow.game.cut();
            flow.pump(Duration::ZERO);
        } else {
            flow.game.cut();
        }
        flow.auth.cut();
        pump(&mut flow);
        assert_eq!(
            failure(flow.stage()),
            Some(FlowFailure::AuthDisconnected),
            "game first: {game_first}"
        );
        in_world(&mut flow);
    }
}

/// Both cut in an explorable instance: the login screen, and the record on
/// disk still offers the reconnect at the next sign-in.
#[test]
fn both_links_cut_in_an_instance_keeps_the_reconnect_for_the_next_login() {
    #[derive(Clone, Default)]
    struct Kept(std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>);
    impl LocalRecord for Kept {
        fn read(&self) -> Option<Vec<u8>> {
            self.0.lock().ok().and_then(|kept| kept.clone())
        }
        fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
            if let Ok(mut kept) = self.0.lock() {
                *kept = Some(bytes.to_vec());
            }
            Ok(())
        }
        fn delete(&self) -> std::io::Result<()> {
            if let Ok(mut kept) = self.0.lock() {
                *kept = None;
            }
            Ok(())
        }
    }
    let (flow, _) = Rig::explorable().build();
    let mut flow = flow.with_reconnect_persist(super::super::ReconnectPersist {
        store: Box::new(Kept::default()),
        build_id: 1,
        minutes: Box::new(|| 13_000_000),
    });
    in_world(&mut flow);
    flow.game.cut();
    flow.auth.cut();
    pump(&mut flow);
    assert_eq!(flow.stage(), login_with(FlowFailure::AuthDisconnected));
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    assert!(
        flow.take_updates()
            .iter()
            .any(|update| matches!(update, FlowUpdate::ReconnectOffer))
    );
}

// --- a link that dies without a word --------------------------------------------

/// The game link closes, the account link is dead and silent: character
/// select's own request finds it out, and the login screen comes with the
/// reason. Fails without a deadline (character select stands for ever).
#[test]
fn a_silent_account_link_does_not_leave_character_select_standing() {
    let (mut flow, clock) = Rig::new().build();
    in_world(&mut flow);
    flow.auth.go_silent();
    flow.game.cut();
    pump(&mut flow);
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    flow.char_select_shown();
    clock.advance(ACCOUNT_ANSWER_WAIT.saturating_sub(Duration::from_millis(1)));
    pump(&mut flow);
    assert_eq!(
        flow.stage(),
        FlowStage::CharSelect,
        "a slow answer may come"
    );
    clock.advance(Duration::from_millis(1));
    pump(&mut flow);
    assert_eq!(flow.stage(), login_with(FlowFailure::AuthDisconnected));
    in_world(&mut flow);
}

/// Dead since character select was built: Play's own request finds it out.
#[test]
fn a_play_into_a_silent_account_link_is_the_login_screen() {
    let (mut flow, clock) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.char_select_shown();
    pump(&mut flow);
    flow.auth.go_silent();
    clock.advance(ACCOUNT_ANSWER_WAIT);
    pump(&mut flow);
    assert_eq!(flow.stage(), FlowStage::CharSelect, "answered; nothing due");
    flow.play(0).expect("play");
    pump(&mut flow);
    clock.advance(ACCOUNT_ANSWER_WAIT);
    pump(&mut flow);
    assert_eq!(flow.stage(), login_with(FlowFailure::AuthDisconnected));
}

/// The account server answers: character select stands as long as the player
/// likes, heartbeats unanswered (the mock answers none, as the real one may).
#[test]
fn an_answering_account_link_keeps_character_select() {
    let (mut flow, clock) = Rig::new().build();
    in_world(&mut flow);
    flow.game.cut();
    pump(&mut flow);
    flow.char_select_shown();
    pump(&mut flow);
    for _ in 0..5 {
        clock.advance(Duration::from_secs(121));
        pump(&mut flow);
        assert_eq!(flow.stage(), FlowStage::CharSelect);
    }
    play(&mut flow);
}

/// The reconnect's join asks the account server nothing: with that link
/// silent the game still goes on, and only the account link is given up.
#[test]
fn a_reconnect_over_a_silent_account_link_stays_in_the_world() {
    let mut rig = Rig::explorable();
    rig.game.world = vec![Agent(1)];
    let (mut flow, clock) = rig.build();
    in_world(&mut flow);
    flow.auth.go_silent();
    flow.game.cut();
    pump(&mut flow);
    flow.char_select_shown();
    flow.answer_reconnect(true).expect("yes");
    clock.advance(ACCOUNT_ANSWER_WAIT);
    pump(&mut flow);
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));
}
