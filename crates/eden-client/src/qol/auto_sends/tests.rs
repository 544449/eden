use super::{
    AutoSendPrefs, KEY_OPTION, LOCKPICK_OPTION, RedirectOffer, UNYIELDING_AURA, chest_option,
    skips_cinematic, unyielding_aura_drops,
};
use crate::casting::notify;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::qol::bonds::Buff;

/// Every switch on.
const ALL_ON: AutoSendPrefs = AutoSendPrefs {
    chest_key: true,
    chest_lockpick: true,
    drop_ua_on_cast: true,
    return_on_defeat: true,
    skip_cinematic: true,
};
/// Every switch off (the defaults).
const ALL_OFF: AutoSendPrefs = AutoSendPrefs {
    chest_key: false,
    chest_lockpick: false,
    drop_ua_on_cast: false,
    return_on_defeat: false,
    skip_cinematic: false,
};

fn terminated(option: &[u16]) -> Vec<u16> {
    let mut units = option.to_vec();
    units.push(eden_text::TERM_FINAL);
    units
}

/// The defaults are GWToolbox's: all four senders off
/// (`GameSettings.h` 96, 107, 115, 139–140). Catches a default-on switch.
#[test]
fn every_switch_defaults_off() {
    let prefs = OptionsPrefs::new();
    assert_eq!(AutoSendPrefs::from_prefs(&prefs), ALL_OFF);
    let mut on = OptionsPrefs::new();
    on.set(PrefId::Eden(EdenPref::AutoChestKey), 1);
    assert!(AutoSendPrefs::from_prefs(&on).chest_key);
}

/// The key's message answers with the key switch only, the
/// lockpick's with the lockpick switch only; a longer or shorter message
/// never; nothing while both are off. Catches a prefix match, the switches
/// swapped, or an answer while off.
#[test]
fn a_chest_option_is_answered_only_by_its_own_switch() {
    let key = terminated(KEY_OPTION);
    let pick = terminated(LOCKPICK_OPTION);
    assert!(!chest_option(ALL_OFF, &key));
    assert!(!chest_option(ALL_OFF, &pick));
    let key_only = AutoSendPrefs {
        chest_key: true,
        ..ALL_OFF
    };
    assert!(chest_option(key_only, &key));
    assert!(chest_option(key_only, KEY_OPTION), "no terminator");
    assert!(!chest_option(key_only, &pick));
    let pick_only = AutoSendPrefs {
        chest_lockpick: true,
        ..ALL_OFF
    };
    assert!(chest_option(pick_only, &pick));
    assert!(!chest_option(pick_only, &key));
    let mut longer = KEY_OPTION.to_vec();
    longer.push(0x0101);
    assert!(!chest_option(ALL_ON, &longer));
    assert!(!chest_option(ALL_ON, &KEY_OPTION[..5]));
}

/// A warmup of Unyielding Aura drops each of the caster's buffs of
/// it, nothing else; not on its execute, not for another skill, not while
/// off. Catches every buff dropped, a non-warmup notify taken, or a drop while
/// off.
#[test]
fn unyielding_aura_drops_the_casters_own_aura_at_warmup() {
    let buffs = [
        Buff {
            buff_id: 7,
            skill: UNYIELDING_AURA,
            target: 40,
        },
        Buff {
            buff_id: 8,
            skill: 263,
            target: 41,
        },
        Buff {
            buff_id: 9,
            skill: UNYIELDING_AURA,
            target: 42,
        },
    ];
    let drops = |prefs, id, skill| unyielding_aura_drops(prefs, id, skill, &buffs);
    assert_eq!(drops(ALL_ON, notify::SPELL_WARMUP, UNYIELDING_AURA), [7, 9]);
    assert_eq!(drops(ALL_ON, notify::SKILL_WARMUP, UNYIELDING_AURA), [7, 9]);
    assert!(
        drops(ALL_ON, notify::SPELL_EXECUTE, UNYIELDING_AURA).is_empty(),
        "expected none"
    );
    assert!(
        drops(ALL_ON, notify::SPELL_WARMUP, 263).is_empty(),
        "expected none"
    );
    assert!(
        drops(ALL_OFF, notify::SPELL_WARMUP, UNYIELDING_AURA).is_empty(),
        "expected none"
    );
}

/// A non-zero chain with a script skips; chain 0, no script, or the
/// switch off never. Catches chain 0 taken, a skip with no script, or a skip
/// while off.
#[test]
fn a_cinematic_is_skipped_at_its_non_zero_chain_with_a_script() {
    assert!(skips_cinematic(ALL_ON, 1, true));
    assert!(!skips_cinematic(ALL_ON, 0, true));
    assert!(!skips_cinematic(ALL_ON, 1, false));
    assert!(!skips_cinematic(ALL_OFF, 1, true));
}

/// The leader returns once per offer, again after a `473` clears
/// the selection; never during a redirect, never as a follower, never
/// while off; a new map forgets. Catches a resend before `473`, a send during a
/// countdown, a follower's send, or a send while off.
#[test]
fn the_leader_returns_once_per_offer_under_select_offers_guard() {
    let mut r = RedirectOffer::default();
    assert!(!r.offer(ALL_OFF, true), "off");
    assert!(!r.offer(ALL_ON, false), "a follower");
    assert!(r.offer(ALL_ON, true));
    assert!(!r.offer(ALL_ON, true), "selected: 0x4");
    r.redirect_state(0, 0);
    assert!(r.offer(ALL_ON, true), "473 cleared 0x4");
    r.redirect_state(2, 0);
    assert!(!r.offer(ALL_ON, true), "a redirect in progress");
    r.reset();
    assert!(r.offer(ALL_ON, true));
}

/// `473 {state, b}` marks the countdown only with both non-zero;
/// `/enter`'s plan turns into the cancel only past its guards with the
/// countdown on; the cancel sends once, then is busy until the next `473`
/// (which clears `0x2`). Catches the bit set with `b` 0, a cancel sent twice,
/// or a refused enter turned into a cancel.
#[test]
fn enter_during_the_countdown_cancels_once_per_redirect_state() {
    use super::RedirectCancel;
    use crate::qol::chat_commands::{EnterPlan, enter_or_cancel};
    let mut r = RedirectOffer::default();
    r.redirect_state(1, 0);
    assert!(!r.entering(), "no countdown");
    r.redirect_state(1, 5);
    assert!(r.entering());
    assert_eq!(
        enter_or_cancel(EnterPlan::Enter, r.entering()),
        EnterPlan::Cancel
    );
    assert_eq!(
        enter_or_cancel(EnterPlan::Line("x"), true),
        EnterPlan::Line("x"),
        "a guard's line stays"
    );
    assert_eq!(enter_or_cancel(EnterPlan::Enter, false), EnterPlan::Enter);
    assert_eq!(r.cancel(), RedirectCancel::Send);
    assert_eq!(r.cancel(), RedirectCancel::Busy, "0x2 pending");
    r.redirect_state(0, 0);
    assert!(!r.entering());
    assert_eq!(r.cancel(), RedirectCancel::Send, "473 cleared 0x2");
}

/// `443`'s flag is the countdown bit; a refused cancel (`470`) can be sent
/// again; `445`'s first bit, or state 3, is a tournament's entry, and the
/// flags stay over a map load. Fails when `470` is ignored.
#[test]
fn the_waits_other_messages() {
    use super::RedirectCancel;
    let mut r = RedirectOffer::default();
    r.enter_countdown(1);
    assert!(r.entering() && !r.redirecting());
    r.enter_countdown(0);
    assert!(!r.entering());
    r.redirect_state(1, 1);
    assert!(r.redirecting() && !r.entering_tournament());
    assert_eq!(r.cancel(), RedirectCancel::Send);
    r.cancel_refused();
    assert_eq!(r.cancel(), RedirectCancel::Send, "refused, so again");
    r.redirect_state(3, 1);
    assert!(r.entering_tournament());
    r.redirect_state(0, 0);
    r.global_state(1);
    r.reset();
    assert!(r.entering_tournament() && !r.redirecting());
}
