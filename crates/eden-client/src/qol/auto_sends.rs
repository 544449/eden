//! Four of GWToolbox's automatic senders
//! (`Modules/GameSettings.cpp`, `origin/dev` `090f4ef59`), each its own
//! switch, **off** by default as GWToolbox's (`GameSettings.h` 96, 107, 115,
//! 139–140). This module decides; the composition root sends one `CtoS` for
//! each decision and nothing else.
//!
//! | here | GWToolbox | Eden's send |
//! |---|---|---|
//! | [`chest_option`] | `OnDialogButton` 1089–1099 on `kDialogButton` (post): a button whose message is exactly [`KEY_OPTION`] / [`LOCKPICK_OPTION`] → `SendDialog(dialog_id)` | the open dialog's reply (`CtoS 83` for a gadget, `59` for an NPC), as its click |
//! | [`unyielding_aura_drops`] | `OnAgentStartCast` 2416–2429 on `kAgentSkillStartedCast`: the caster's buffs of [`UNYIELDING_AURA`] → `DropBuff(buff_id)` each | `CtoS 41` per buff |
//! | [`RedirectOffer`] | `OnPostUIMessage` 1220–1222 on `kPartyDefeated`, `GetIsLeader` → `ReturnToOutpost` (clicks the redirect dialog's button) | `CtoS 167 SelectOfferRequest` |
//! | [`skips_cinematic`] | `OnCinematic` 2352–2358 on `CinematicPlay` with `play` non-zero → `SkipCinematic` | `CtoS 99 AbortRequest` while a script exists |
//!
//! **The return offer**: `472 RedirectOffer` opens the redirect dialog
//! (`eden_ui::game::redirect_dialog`, the host in `world_ui::auto_sends`; its
//! button is [`RedirectOffer::select`], and the automation presses it). The
//! leader gets the button. It sends `CtoS 167` only while nothing else of the
//! offer is pending and the state written by `473 RedirectState` is 0.
//! Assumed: the dialog closes with the Game view at a map load.
//!
//! Source: behaviour transcribed from GWToolbox++ `GameSettings.cpp` and GWCA (`Skills.h`,
//! `UIMessages.h`). The message and party-context names are GWCA's.

#[cfg(test)]
mod tests;

use eden_text::TERM_FINAL;

use crate::casting::notify;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::qol::bonds::Buff;

/// The key option's message (`OnDialogButton` 1091).
pub const KEY_OPTION: &[u16] = &[0x8101, 0x7F88, 0x010A, 0x8101, 0x13BE, 0x0001];
/// The lockpick option's message (1095).
pub const LOCKPICK_OPTION: &[u16] = &[0x8101, 0x7F88, 0x010A, 0x8101, 0x730E, 0x0001];
/// GWCA `SkillID::Unyielding_Aura` (`Skills.h`; 263 `Protective_Bond`, five
/// rows up, is the Bonds widget's). Its name is string 25744, "Unyielding
/// Aura". Its `PvP` split is 2891 ("Unyielding Aura (`PvP`)", name 82844).
/// GWToolbox drops 268 only, and so does Eden.
pub const UNYIELDING_AURA: u32 = 268;
/// The party's offer bits that block selecting an offer: none of `0x1 | 0x2 |
/// 0x4` may be set.
const SELECT_OFFER_BUSY: u32 = 0x7;
/// The bit set when an offer selection is sent.
const OFFER_SELECTED: u32 = 0x4;
/// The bits `473 RedirectState` clears.
const REDIRECT_STATE_CLEARS: u32 = 0xe;
/// The countdown bit.
const ENTERING: u32 = 0x8;
/// The bits under which a redirect cancel is refused.
const CANCEL_BUSY: u32 = 0x6;
/// The bit set when the cancel is sent.
const CANCEL_SENT: u32 = 0x2;
/// The chat line shown when a cancel is refused as busy (string `0xa27`).
pub const CANCEL_BUSY_LINE: u32 = 0xa27;

/// What a redirect cancel does ([`RedirectOffer::cancel`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectCancel {
    /// `CtoS 163` sent.
    Send,
    /// Busy: the [`CANCEL_BUSY_LINE`].
    Busy,
}

/// The four switches as the Options model holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct AutoSendPrefs {
    /// `auto_open_locked_chest_with_key` (off).
    pub chest_key: bool,
    /// `auto_open_locked_chest` (off): the lockpick.
    pub chest_lockpick: bool,
    /// `drop_ua_on_cast` (off).
    pub drop_ua_on_cast: bool,
    /// `auto_return_on_defeat` (off).
    pub return_on_defeat: bool,
    /// `auto_skip_cinematic` (off).
    pub skip_cinematic: bool,
}

impl AutoSendPrefs {
    /// The switches from Eden's prefs.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let on = |pref| prefs.get(PrefId::Eden(pref)) != 0;
        Self {
            chest_key: on(EdenPref::AutoChestKey),
            chest_lockpick: on(EdenPref::AutoChestLockpick),
            drop_ua_on_cast: on(EdenPref::DropUaOnCast),
            return_on_defeat: on(EdenPref::AutoReturnOnDefeat),
            skip_cinematic: on(EdenPref::AutoSkipCinematic),
        }
    }
}

/// `wcscmp(packet->message, option) == 0`: the units up to the terminator.
fn is_message(units: &[u16], option: &[u16]) -> bool {
    let end = units
        .iter()
        .position(|&u| u == TERM_FINAL)
        .unwrap_or(units.len());
    units.get(..end) == Some(option)
}

/// `OnDialogButton`: whether the dialog option with message `units`
/// is answered at once (the key's with `chest_key`, the lockpick's with
/// `chest_lockpick`).
#[must_use]
pub fn chest_option(prefs: AutoSendPrefs, units: &[u16]) -> bool {
    (prefs.chest_key && is_message(units, KEY_OPTION))
        || (prefs.chest_lockpick && is_message(units, LOCKPICK_OPTION))
}

/// `OnAgentStartCast`: on a warmup notify (`notify_id`, the skill
/// `skill`) the caster's buffs (`caster_buffs`, `GetAgentBuffs`) of
/// Unyielding Aura, to drop; empty with the switch off or for any other
/// notify or skill.
#[must_use]
pub fn unyielding_aura_drops(
    prefs: AutoSendPrefs,
    notify_id: u32,
    skill: u32,
    caster_buffs: &[Buff],
) -> Vec<u32> {
    let warmup = matches!(notify_id, notify::SPELL_WARMUP | notify::SKILL_WARMUP);
    if !(prefs.drop_ua_on_cast && warmup && skill == UNYIELDING_AURA) {
        return Vec::new();
    }
    caster_buffs
        .iter()
        .filter(|b| b.skill == skill)
        .map(|b| b.buff_id)
        .collect()
}

/// `OnCinematic`: whether `256 ActivateChain {chain}` skips the
/// cinematic (`play` non-zero, a script running).
#[must_use]
pub const fn skips_cinematic(prefs: AutoSendPrefs, chain: u8, has_script: bool) -> bool {
    prefs.skip_cinematic && chain != 0 && has_script
}

/// The party's redirect-offer state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RedirectOffer {
    /// The offer bits kept here: `0x20` (offered), `0x4` (selected).
    flags: u32,
    /// The last `473 RedirectState`'s state.
    state: u32,
    /// The last `445 GlobalStateFlags`.
    global: u32,
}

/// The offer bit.
const OFFERED: u32 = 0x20;
/// The redirect state of a party that enters a tournament.
const STATE_TOURNAMENT: u32 = 3;
/// `445`'s bit for the same.
const GLOBAL_TOURNAMENT: u32 = 0x1;

impl RedirectOffer {
    /// `473 RedirectState {state, b}`: `flag & ~0xe`, then `| 0x8` when both
    /// `state` and `b` (the countdown) are non-zero (GWToolbox's `party->flag &
    /// 0x8`, GWCA `PartyContext::flag`).
    pub const fn redirect_state(&mut self, state: u32, b: u32) {
        self.flags &= !REDIRECT_STATE_CLEARS;
        if state != 0 && b != 0 {
            self.flags |= ENTERING;
        }
        self.state = state;
    }

    /// `443 EnterCountdown {…, flag, …}`: the countdown bit follows its flag.
    pub const fn enter_countdown(&mut self, flag: u8) {
        if flag == 0 {
            self.flags &= !ENTERING;
        } else {
            self.flags |= ENTERING;
        }
    }

    /// `445 GlobalStateFlags`.
    pub const fn global_state(&mut self, flags: u32) {
        self.global = flags;
    }

    /// The party waits to go somewhere.
    #[must_use]
    pub const fn redirecting(&self) -> bool {
        self.state != 0
    }

    /// The party enters a tournament.
    #[must_use]
    pub const fn entering_tournament(&self) -> bool {
        self.state == STATE_TOURNAMENT || self.global & GLOBAL_TOURNAMENT != 0
    }

    /// The mission-enter countdown runs.
    #[must_use]
    pub const fn entering(&self) -> bool {
        self.flags & ENTERING != 0
    }

    /// Cancelling a redirect: with a cancel or a selection pending, nothing is
    /// sent and string `0xa27` is shown ([`RedirectCancel::Busy`]); else `CtoS
    /// 163` goes.
    pub const fn cancel(&mut self) -> RedirectCancel {
        if self.flags & CANCEL_BUSY != 0 {
            return RedirectCancel::Busy;
        }
        self.flags |= CANCEL_SENT;
        RedirectCancel::Send
    }

    /// `470 RedirectCancelError`: the cancel is no longer out.
    pub const fn cancel_refused(&mut self) {
        self.flags &= !CANCEL_SENT;
    }

    /// `472 RedirectOffer` (`kPartyDefeated`): with `return_on_defeat` on
    /// and `leader`, `true` = send `CtoS 167` now
    /// ([`RedirectOffer::select`]).
    pub const fn offer(&mut self, prefs: AutoSendPrefs, leader: bool) -> bool {
        self.flags |= OFFERED;
        // The automation presses the dialog's button
        // ([`RedirectOffer::select`]).
        prefs.return_on_defeat && self.select(leader)
    }

    /// The redirect dialog's button: `true` = send `CtoS 167` now, only when
    /// the offer is open, `leader`, nothing else of it is pending and the
    /// redirect state is 0.
    pub const fn select(&mut self, leader: bool) -> bool {
        if self.flags & OFFERED == 0 || !leader {
            return false;
        }
        if self.flags & SELECT_OFFER_BUSY != 0 || self.state != 0 {
            return false;
        }
        self.flags |= OFFER_SELECTED;
        true
    }

    /// Whether `472` has offered a return since the last map.
    #[must_use]
    pub const fn offered(&self) -> bool {
        self.flags & OFFERED != 0
    }

    /// A new map: a new party context (assumed: cleared at each server
    /// change).
    pub const fn reset(&mut self) {
        *self = Self {
            flags: 0,
            state: 0,
            // The server says it once a connection, in the load.
            global: self.global,
        };
    }
}
