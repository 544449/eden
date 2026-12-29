#![allow(
    clippy::many_single_char_names,
    reason = "p / g / t / a / w: prefs and one outcome per trigger"
)]

use super::*;

fn prefs(on: &[EdenPref]) -> ToastPrefs {
    let mut p = OptionsPrefs::new();
    for &pref in on {
        p.set(PrefId::Eden(pref), 1);
    }
    ToastPrefs::from_prefs(&p)
}

fn line(guild: Option<&str>) -> ChatBody {
    ChatBody::Parts(ChatText {
        sender: "Ann".to_owned(),
        guild: guild.map(str::to_owned),
        message: "hi".to_owned(),
    })
}

/// `CanNotify` with GWToolbox's defaults: minimised and in the background,
/// not focused; outpost and explorable, never while loading. Catches the
/// focused window notified, or an instance switch ignored.
#[test]
fn the_window_state_and_instance_gate_every_toast() {
    let p = prefs(&[]);
    assert!(p.can_notify(WindowState::Minimised, Instance::Outpost));
    assert!(p.can_notify(WindowState::Background, Instance::Explorable));
    assert!(!p.can_notify(WindowState::Focused, Instance::Outpost));
    assert!(!p.can_notify(WindowState::Background, Instance::Other));
    let focus = prefs(&[EdenPref::ToastWhenFocused]);
    assert!(focus.can_notify(WindowState::Focused, Instance::Outpost));
    let mut q = OptionsPrefs::new();
    q.set(PrefId::Eden(EdenPref::ToastInExplorable), 0);
    let q = ToastPrefs::from_prefs(&q);
    assert!(!q.can_notify(WindowState::Background, Instance::Explorable));
    // A gated trigger raises nothing at all.
    let out = p.outcome(
        Trigger::Whisper,
        WindowState::Focused,
        Instance::Outpost,
        Some(&line(None)),
    );
    assert_eq!(out, Outcome::default());
}

/// The private mark: a whisper's toast carries it, a party invite's does not.
/// Catches a whisper shown on a lock screen, or every toast hidden there.
#[test]
fn only_a_whisper_toast_is_private() {
    let p = prefs(&[EdenPref::ToastInvite]);
    let bg = (WindowState::Background, Instance::Outpost);
    let whisper = p.outcome(Trigger::Whisper, bg.0, bg.1, Some(&line(None)));
    let invite = p.outcome(Trigger::Invite, bg.0, bg.1, None);
    assert_eq!(whisper.toast.map(|t| t.private), Some(true));
    assert_eq!(invite.toast.map(|t| t.private), Some(false));
}

/// Chat: a whisper toasts and flashes by default (sender over the words);
/// guild, alliance and team only when switched on, over `sender [guild]:
/// words`; no line, no toast. Catches a default off, the wrong title or body,
/// or a chat toast without its line.
#[test]
fn chat_triggers_toast_their_lines() {
    let p = prefs(&[]);
    let bg = (WindowState::Background, Instance::Outpost);
    let w = p.outcome(Trigger::Whisper, bg.0, bg.1, Some(&line(None)));
    assert_eq!(
        w.toast,
        Some(Toast {
            title: ToastText::Runtime("Ann".to_owned()),
            body: ToastText::Runtime("hi".to_owned()),
            private: true,
        })
    );
    assert!(w.flash);
    let g = p.outcome(Trigger::Guild, bg.0, bg.1, Some(&line(Some("ABC"))));
    assert_eq!((g.toast, g.flash), (None, false), "off by default");
    let p = prefs(&[
        EdenPref::ToastGuild,
        EdenPref::ToastTeam,
        EdenPref::FlashAlliance,
    ]);
    let g = p.outcome(Trigger::Guild, bg.0, bg.1, Some(&line(Some("ABC"))));
    assert_eq!(
        g.toast,
        Some(Toast {
            title: ToastText::Eden(EdenText::ToastGuildChat),
            body: ToastText::Runtime("Ann [ABC]: hi".to_owned()),
            private: false,
        })
    );
    let t = p.outcome(Trigger::Team, bg.0, bg.1, Some(&line(None)));
    assert_eq!(
        t.toast.map(|t| t.body),
        Some(ToastText::Runtime("Ann: hi".to_owned()))
    );
    assert!(p.outcome(Trigger::Team, bg.0, bg.1, None).toast.is_none());
    let a = p.outcome(Trigger::Alliance, bg.0, bg.1, Some(&line(None)));
    assert_eq!((a.toast, a.flash), (None, true));
}

/// Coded words: the decoded composed line is the chat toast's whole body;
/// a whisper has no decoded form (its sender is the title). Catches a decoded
/// line dropped, re-prefixed with a sender, or a whisper toasted without its
/// sender.
#[test]
fn a_decoded_line_is_the_chat_body() {
    let p = prefs(&[EdenPref::ToastGuild]);
    let bg = (WindowState::Background, Instance::Outpost);
    let decoded = ChatBody::Decoded("Ann [ABC]: Hello there".to_owned());
    let g = p.outcome(Trigger::Guild, bg.0, bg.1, Some(&decoded));
    assert_eq!(
        g.toast,
        Some(Toast {
            title: ToastText::Eden(EdenText::ToastGuildChat),
            body: ToastText::Runtime("Ann [ABC]: Hello there".to_owned()),
            private: false,
        })
    );
    let w = p.outcome(Trigger::Whisper, bg.0, bg.1, Some(&decoded));
    assert_eq!((w.toast, w.flash), (None, true));
}

/// The party: the ready check names "last to tick" or "everyone" only when
/// every other member ticked, in a party of two or more; an invite counts
/// only while leading in an outpost; their toasts are Eden's fixed texts.
/// Catches a ready toast while someone is unticked, or for one player, or an
/// invite in an explorable.
#[test]
fn party_triggers_follow_the_ready_check_and_the_lead() {
    assert_eq!(ready_check(&[(true, false)]), None);
    assert_eq!(ready_check(&[(true, false), (false, false)]), None);
    assert_eq!(
        ready_check(&[(true, false), (false, true)]),
        Some(Trigger::LastToReady)
    );
    assert_eq!(
        ready_check(&[(true, true), (false, true), (false, true)]),
        Some(Trigger::EveryoneReady)
    );
    assert!(invite_counts(Instance::Outpost, true));
    assert!(!invite_counts(Instance::Outpost, false));
    assert!(!invite_counts(Instance::Explorable, true));
    let p = prefs(&[EdenPref::ToastInvite, EdenPref::ToastEveryoneReady]);
    let bg = (WindowState::Minimised, Instance::Outpost);
    assert_eq!(
        p.outcome(Trigger::Invite, bg.0, bg.1, None).toast,
        Some(Toast {
            title: ToastText::Eden(EdenText::ToastPartyInvite),
            body: ToastText::Eden(EdenText::ToastInviteBody),
            private: false,
        })
    );
    assert_eq!(
        p.outcome(Trigger::EveryoneReady, bg.0, bg.1, None).toast,
        Some(Toast {
            title: ToastText::Eden(EdenText::ToastPartyReady),
            body: ToastText::Eden(EdenText::ToastEveryoneBody),
            private: false,
        })
    );
    assert_eq!(
        p.outcome(Trigger::LastToReady, bg.0, bg.1, None).toast,
        None
    );
}

/// Resurrection: the dead bit cleared while dead; its toast when on. Catches a
/// toast on a death or on a living update.
#[test]
fn resurrection_is_the_dead_bit_cleared() {
    assert!(resurrected(true, false));
    assert!(!resurrected(false, false));
    assert!(!resurrected(true, true));
    let mut watch = LifeWatch::default();
    assert!(!watch.observe(Some((7, true))), "a first sight is no rez");
    assert!(watch.observe(Some((7, false))));
    assert!(!watch.observe(Some((7, false))), "once");
    watch.observe(Some((7, true)));
    assert!(!watch.observe(Some((8, false))), "another agent");
    watch.observe(Some((8, true)));
    watch.observe(None);
    assert!(!watch.observe(Some((8, false))), "a gap forgets");
    let p = prefs(&[EdenPref::ToastResurrected, EdenPref::FlashResurrected]);
    let out = p.outcome(
        Trigger::Resurrected,
        WindowState::Background,
        Instance::Explorable,
        None,
    );
    assert!(out.flash);
    assert_eq!(
        out.toast.map(|t| t.title),
        Some(ToastText::Eden(EdenText::ToastResurrected))
    );
}

/// No repeat of the same title and body; a new body under the title goes;
/// a forgotten title goes again. Title tags: one shows itself, more their
/// count, none the title; never while focused; only with the switch. Catches a
/// repeat spam, a tag while focused, or the count wrong.
#[test]
fn repeats_are_held_and_the_title_tags_count() {
    let mut log = ToastLog::default();
    assert!(log.admit("Party Ready", "a"));
    assert!(!log.admit("Party Ready", "a"));
    assert!(log.admit("Party Ready", "b"));
    log.forget("Party Ready");
    assert!(log.admit("Party Ready", "b"));
    let mut tags = TitleTags::default();
    assert_eq!(tags.title("Eden"), "Eden");
    tags.push("PM");
    assert_eq!(tags.title("Eden"), "(PM) Eden");
    tags.push("Team");
    assert_eq!(tags.title("Eden"), "(2) Eden");
    tags.clear();
    assert_eq!(tags.title("Eden"), "Eden");
    let p = prefs(&[EdenPref::ToastChangeTitle]);
    assert!(!p.can_change_title(WindowState::Focused, Instance::Outpost));
    let out = p.outcome(
        Trigger::Team,
        WindowState::Background,
        Instance::Outpost,
        None,
    );
    assert_eq!(out.tag, Some("Team"), "the tag goes with the switch alone");
    assert_eq!(
        prefs(&[])
            .outcome(
                Trigger::Team,
                WindowState::Background,
                Instance::Outpost,
                None
            )
            .tag,
        None
    );
}

/// A chat body's literal words: the encoded literal's inside; nothing for
/// other coded text or an unterminated literal. Catches markup or a string id
/// leaking into a toast.
#[test]
fn a_literal_body_is_its_words() {
    let lit: Vec<u16> = [0x108, 0x107]
        .into_iter()
        .chain("hello".encode_utf16())
        .chain([0x1])
        .collect();
    assert_eq!(literal_text(&lit).as_deref(), Some("hello"));
    assert_eq!(literal_text(&[0x8102, 0x1234, 0x0]), None);
    assert_eq!(literal_text(&lit[..lit.len() - 1]), None, "no end");
}

/// The chat model's toast line: guild chat from outside the instance with
/// its tag, team chat by player slot (the slot handed back for the own-line
/// test), nothing for local chat; a whisper's plain sender and words. Catches
/// the wrong channel mapped, the tag lost, or a slot's name missed.
#[test]
fn chat_lines_map_to_their_triggers() {
    use crate::chat::{ChatModel, ChatUnits, Incoming, Sender};
    let units = |s: &str| ChatUnits::from_wire(s.encode_utf16().collect());
    let words = |s: &str| -> Vec<u16> {
        [0x108, 0x107]
            .into_iter()
            .chain(s.encode_utf16())
            .chain([0x1])
            .collect()
    };
    let mut model = ChatModel::new();
    model.set_player(4, units("Bo"));
    let guild = Incoming {
        channel: 9,
        sender: Sender::External {
            name: units("Ann"),
            guild_tag: units("ABC"),
        },
        text: ChatUnits::from_wire(words("hi")),
    };
    let (trigger, text, slot) = model.toast_line(&guild).expect("guild chat");
    assert_eq!((trigger, slot), (Trigger::Guild, None));
    assert_eq!(
        text,
        Some(ChatText {
            sender: "Ann".to_owned(),
            guild: Some("ABC".to_owned()),
            message: "hi".to_owned(),
        })
    );
    // Coded words: the trigger, without parts (the caller decodes the line).
    let coded = Incoming {
        text: ChatUnits::from_wire(vec![0x8102, 0x1234, 0x0]),
        ..guild
    };
    let (trigger, text, _) = model.toast_line(&coded).expect("coded guild chat");
    assert_eq!((trigger, text), (Trigger::Guild, None));
    let team = Incoming {
        channel: 11,
        sender: Sender::PlayerSlot(4),
        text: ChatUnits::from_wire(words("go")),
    };
    let (trigger, text, slot) = model.toast_line(&team).expect("team chat");
    assert_eq!(
        (trigger, slot, text.map(|t| t.sender).as_deref()),
        (Trigger::Team, Some(4), Some("Bo"))
    );
    let local = Incoming { channel: 3, ..team };
    assert!(model.toast_line(&local).is_none());
    let w =
        whisper_text(&"Ann".encode_utf16().collect::<Vec<_>>(), &words("psst")).expect("a whisper");
    assert_eq!((w.sender.as_str(), w.message.as_str()), ("Ann", "psst"));
}
