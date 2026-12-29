use super::*;
use crate::npc_dialog::{DialogMode, DialogUpdate, NpcDialogs, string_units};

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// An open NPC dialog offering `options` (icon, id).
fn dialog(options: &[(u32, u32)]) -> NpcDialogs {
    let mut d = NpcDialogs::new();
    d.apply(DialogUpdate::Data {
        units: string_units(0x100),
    });
    d.apply(DialogUpdate::Finalize {
        mode: DialogMode::Interact,
        agent: 7,
    });
    for &(icon, id) in options {
        d.apply(DialogUpdate::Button {
            icon,
            units: Vec::new(),
            id,
            skill: bounty::NO_SKILL,
        });
    }
    d
}

/// `CmdDialog`: `0x` reads hex, `take` and `0` take the first quest, a
/// missing or zero or unreadable id is the syntax warning, the command's
/// name is lower-cased; other lines are not `/dialog`.
///
/// Fails when the `0x` argument is read in base 10.
#[test]
fn dialog_reads_hex_decimal_and_take() {
    let p = |s: &str| parse_command(&u(s));
    assert_eq!(p("/dialog 0x184"), Some(DialogCommand::Send(0x184)));
    assert_eq!(p("/dialog 132"), Some(DialogCommand::Send(132)));
    assert_eq!(p("/Dialog  take"), Some(DialogCommand::Send(0)));
    assert_eq!(p("/dialog 0"), Some(DialogCommand::Send(0)));
    assert_eq!(p("/dialog 0x0"), Some(DialogCommand::Send(0)));
    assert_eq!(p("/dialog"), Some(DialogCommand::Syntax));
    assert_eq!(p("/dialog abc"), Some(DialogCommand::Syntax));
    assert_eq!(p("/dialog 0X10"), Some(DialogCommand::Syntax), "base 10");
    assert_eq!(p("/dialogs 1"), None);
    assert_eq!(p("dialog 1"), None);
}

/// `wcstoul` as `ParseUInt` takes it: trailing text ignored, a sign wraps,
/// past `u32` fails.
///
/// Fails when `-` does not negate.
#[test]
fn parse_uint_is_wcstoul() {
    assert_eq!(parse_uint("12abc", 10), Some(12));
    assert_eq!(parse_uint("0x1F", 16), Some(31));
    assert_eq!(parse_uint("-1", 10), Some(u32::MAX));
    assert_eq!(parse_uint("4294967296", 10), None);
    assert_eq!(parse_uint("x", 10), None);
}

/// `SendDialog`: a take queues its two enquiries, a reward its reward
/// enquiries, a profession change its enquiry, a reaper teleport the
/// teleport enquiry and its step.
///
/// Fails when the take's `ENQUIRE` is not queued.
#[test]
fn a_dialog_queues_its_prerequisites() {
    let ids = |id| {
        let mut q = DialogQueue::default();
        q.send(id, 0);
        q.ids().collect::<Vec<_>>()
    };
    assert_eq!(ids(0x80_0501), [0x80_0501, 0x80_0503, 0x80_0504]);
    assert_eq!(ids(0x80_0507), [0x80_0504, 0x80_0506, 0x80_0507]);
    assert_eq!(ids(0x384), [0x384, 0x385]);
    assert_eq!(ids(141), [UW_TELE_ENQUIRE, 134, 141]);
    assert_eq!(ids(0x84), [0x84]);
}

/// `Update` and `OnDialogSent`: one reply per frame, the lowest id the open
/// dialog offers; the take drops the quest's other ids queued with it.
/// Nothing is answered while no dialog is open.
///
/// Fails when `sent` keeps the quest's siblings.
#[test]
fn the_queue_answers_in_order_then_drops_the_quest() {
    let mut q = DialogQueue::default();
    q.send(0x80_0501, 0);
    assert_eq!(q.update(None, 10), None, "no dialog: nothing");
    assert_eq!(q.ids().count(), 3);
    let first = dialog(&[(0x1, 0x80_0503), (0x2, 0x84)]);
    assert_eq!(q.update(first.open(), 20), Some(0x80_0503));
    q.sent(0x80_0503);
    let second = dialog(&[(0xb, 0x80_0501)]);
    assert_eq!(q.update(second.open(), 30), Some(0x80_0501));
    q.sent(0x80_0501);
    assert!(q.is_empty(), "{:?}", q.ids().collect::<Vec<_>>());
}

/// `Update`'s 3000 ms: an id older than that is dropped, one per frame,
/// dialog or none.
///
/// Fails without the timeout.
#[test]
fn a_queued_dialog_times_out_after_3_seconds() {
    let mut q = DialogQueue::default();
    q.send(0x84, 0);
    assert_eq!(q.update(None, TIMEOUT_MS), None);
    assert!(!q.is_empty(), "3000 ms is not past");
    assert_eq!(q.update(None, TIMEOUT_MS + 1), None);
    assert!(q.is_empty());
    q.send(0x84, 0);
    let d = dialog(&[(0x1, 0x84)]);
    assert_eq!(
        q.update(d.open(), TIMEOUT_MS + 1),
        None,
        "dropped, not sent"
    );
}

/// `/dialog take` (id 0) with a dialog open: `AcceptFirstAvailableQuest`
/// queues the Underworld's restore before any other quest, else the first
/// quest, else the last tick option.
///
/// Fails when the restore/escort order is skipped.
#[test]
fn take_picks_restore_then_first_quest_then_tick() {
    let pools_enquire = quest_dialog(107, quest::ENQUIRE);
    let restore_enquire = quest_dialog(UW_RESTORE, quest::ENQUIRE);
    let mut q = DialogQueue::default();
    q.send(0, 0);
    let d = dialog(&[(0xb, 0x84), (0x1, pools_enquire), (0x1, restore_enquire)]);
    assert_eq!(q.update(d.open(), 5), None, "queued, not yet answered");
    assert!(q.ids().all(|id| id != 0));
    assert!(q.ids().all(|id| quest_of(id) == UW_RESTORE));
    assert_eq!(q.update(d.open(), 6), Some(restore_enquire));

    let mut q = DialogQueue::default();
    let d = dialog(&[(0x1, pools_enquire)]);
    assert_eq!(q.accept_first_quest(&d.open().unwrap().options, 0), 107);
    let mut q2 = DialogQueue::default();
    let d = dialog(&[(0xd, 0x86), (0x18, 0x87), (0x2, 0x88)]);
    assert_eq!(q2.accept_first_quest(&d.open().unwrap().options, 0), 0x87);
    assert_eq!(q2.ids().collect::<Vec<_>>(), [0x87]);
    assert_eq!(q.accept_first_quest(&[], 0), 0);
}

/// An open dialog offering `options` (icon, id, skill word).
fn skill_dialog(options: &[(u32, u32, u32)]) -> NpcDialogs {
    let mut d = dialog(&[]);
    for &(icon, id, skill) in options {
        d.apply(DialogUpdate::Button {
            icon,
            units: Vec::new(),
            id,
            skill,
        });
    }
    d
}

/// `AcceptFirstAvailableBounty`: a priest's chain unless the player has
/// the blessing; anyone else's first bounty option that names a skill; no
/// name, no options: nothing. Catches the blessing check dropped, the two
/// priests swapped, or a bounty option without a skill taken.
#[test]
fn bounty_takes_the_priests_chain_or_the_skill_option() {
    use super::bounty::{
        BLESSING_OF_THE_KURZICKS, BLESSING_OF_THE_LUXONS, BOUNTY_ICON, BountyFacts,
        KURZICK_DIALOGS, KURZICK_PRIEST, LUXON_DIALOGS, LUXON_PRIEST, NO_SKILL, priest_name,
    };
    let none = |_| false;
    let d = skill_dialog(&[(0x1, 0x85, NO_SKILL)]);
    let options = &d.open().expect("open").options;
    for (priest, blessing, chain) in [
        (LUXON_PRIEST, BLESSING_OF_THE_LUXONS, &LUXON_DIALOGS[..]),
        (
            KURZICK_PRIEST,
            BLESSING_OF_THE_KURZICKS,
            &KURZICK_DIALOGS[..],
        ),
    ] {
        let name = priest_name(priest);
        let facts = BountyFacts {
            speaker: Some(&name),
            has_effect: &none,
        };
        let mut q = DialogQueue::default();
        assert_eq!(q.accept_first_bounty(options, facts, 0), 1);
        let mut want = chain.to_vec();
        want.sort_unstable();
        assert_eq!(q.ids().collect::<Vec<_>>(), want);
        let blessed = move |s| s == blessing;
        let facts = BountyFacts {
            speaker: Some(&name),
            has_effect: &blessed,
        };
        let mut q = DialogQueue::default();
        assert_eq!(
            q.accept_first_bounty(options, facts, 0),
            0,
            "already blessed"
        );
        assert!(q.is_empty());
    }

    let other = priest_name(&[0x0108, 0x0107, 0x0041, 0x0001]);
    let facts = BountyFacts {
        speaker: Some(&other),
        has_effect: &none,
    };
    let d = skill_dialog(&[
        (BOUNTY_ICON, 0x81, NO_SKILL),
        (0x1, 0x82, 2000),
        (BOUNTY_ICON, 0x83, 2000),
        (BOUNTY_ICON, 0x84, 2001),
    ]);
    let mut q = DialogQueue::default();
    assert_eq!(
        q.accept_first_bounty(&d.open().expect("open").options, facts, 0),
        1
    );
    assert_eq!(q.ids().collect::<Vec<_>>(), [0x83]);

    let mut q = DialogQueue::default();
    let nameless = BountyFacts {
        speaker: None,
        has_effect: &none,
    };
    assert_eq!(
        q.accept_first_bounty(&d.open().expect("open").options, nameless, 0),
        0
    );
    assert_eq!(q.accept_first_bounty(&[], facts, 0), 0);
    assert!(q.is_empty());
}

/// `/dialog take` (id 0): a quest first; with none and no tick option, the
/// bounty (with facts); without facts nothing. Catches the bounty tried before
/// the quest, or never.
#[test]
fn take_falls_back_to_the_bounty() {
    use super::bounty::{BOUNTY_ICON, BountyFacts, priest_name};
    let none = |_| false;
    let name = priest_name(&[0x0108, 0x0107, 0x0041, 0x0001]);
    let facts = BountyFacts {
        speaker: Some(&name),
        has_effect: &none,
    };
    let pools_enquire = quest_dialog(107, quest::ENQUIRE);
    let d = skill_dialog(&[(0x1, pools_enquire, 0), (BOUNTY_ICON, 0x83, 2000)]);
    let mut q = DialogQueue::default();
    q.send(0, 0);
    assert_eq!(q.update_with(d.open(), Some(facts), 1), None);
    assert!(q.ids().all(|id| quest_of(id) == 107), "the quest first");

    let d = skill_dialog(&[(BOUNTY_ICON, 0x83, 2000)]);
    let mut q = DialogQueue::default();
    q.send(0, 0);
    assert_eq!(q.update(d.open(), 1), None);
    assert!(q.is_empty(), "no facts: nothing");
    q.send(0, 0);
    assert_eq!(q.update_with(d.open(), Some(facts), 1), None);
    assert_eq!(q.ids().collect::<Vec<_>>(), [0x83]);
    assert_eq!(q.update_with(d.open(), Some(facts), 2), Some(0x83));
}
