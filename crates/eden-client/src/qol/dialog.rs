//! GWToolbox's dialog shortcuts (`Modules/DialogModule.cpp`,
//! `DialogModule.h`, `ChatCommands.cpp` `CmdDialog`, `origin/dev`
//! `090f4ef59`), apart from the dialog window: the `/dialog` command and the
//! queue that answers the open dialog for it.
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `CmdDialog` (`ChatCommands.cpp` 2362–2393), `dialog_syntax` (301–302); GWCA `ChatMgr.cpp` 231–234: `CommandLineToArgvW`, the command lower-cased | [`parse_command`] |
//! | `TextUtils::ParseUInt` (`TextUtils.cpp` 653–664): `wcstoul` | [`parse_uint`] |
//! | `QuestDialogType`, `IsQuest`, `GetQuestID`, `GetDialogIDForQuestDialogType`, `GetQuestDialogType`, `IsUWTele` (`DialogModule.h` 51–99) | [`quest`], [`is_quest`], [`quest_of`], [`quest_dialog`], [`is_uw_teleport`] |
//! | `SendDialog(id, time)` (`DialogModule.cpp` 259–293): the id and its prerequisites, one timestamp | [`DialogQueue::send`] |
//! | `OnDialogSent` (207–229) | [`DialogQueue::sent`] |
//! | `Update` (308–330): one id per frame, 3000 ms each | [`DialogQueue::update`] |
//! | `AcceptFirstAvailableQuest` (346–403) | [`DialogQueue::update`]'s id 0 |
//!
//! GWToolbox blocks a reply whose id is not one of the open dialog's options
//! (`OnPreUIMessage` 131–142); Eden's `NpcDialogs::respond` already refuses
//! one, so [`DialogQueue::update`] only returns an option of the dialog.
//!
//! `AcceptFirstAvailableBounty` (405–446) is [`bounty`]:
//! [`DialogQueue::update_with`]'s id 0 tries it when no quest and no tick
//! option was taken. `ReloadDialog` and the body's embedded `<a=n>` options
//! (49–71) are not ported.
//!
//! Quest ids: GWCA `Constants/QuestIDs.h` (`UW_Escort` 108, `UW_Restore`
//! 109, counted from `UW_Chamber = 101`); dialog ids: GWCA
//! `Constants/Constants.h` 335–342. Nothing here sends: the composition root
//! answers the dialog with the id [`DialogQueue::update`] returns, on the
//! player's own `/dialog`.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) and GWCA.

use std::collections::BTreeMap;

use crate::npc_dialog::{Dialog, DialogOption};

pub mod bounty;
#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// `IsQuest`'s bit.
pub const QUEST_BIT: u32 = 0x80_0000;

/// `QuestDialogType`: the low byte and the quest bit of a quest dialog id.
pub mod quest {
    /// Quest available: add it to the log (green tick).
    pub const TAKE: u32 = 0x80_0001;
    /// Quest available (green exclamation mark).
    pub const ENQUIRE: u32 = 0x80_0003;
    /// Progressing on a current quest.
    pub const ENQUIRE_NEXT: u32 = 0x80_0004;
    /// Already taken (yellow question mark).
    pub const RECAP: u32 = 0x80_0005;
    /// Completed: discuss the reward.
    pub const ENQUIRE_REWARD: u32 = 0x80_0006;
    /// Accept the reward.
    pub const REWARD: u32 = 0x80_0007;
}

/// `GetQuestDialogType`'s mask.
const QUEST_TYPE_MASK: u32 = 0xf0_000f;

/// GWCA `QuestID::UW_Escort`.
pub const UW_ESCORT: u32 = 108;
/// GWCA `QuestID::UW_Restore`.
pub const UW_RESTORE: u32 = 109;
/// `AcceptFirstAvailableQuest`'s order: restore, then escort, then the first.
const UW_FIRST: [u32; 2] = [UW_RESTORE, UW_ESCORT];

/// GWCA `DialogID::UwTeleEnquire` ("where can you teleport us to").
pub const UW_TELE_ENQUIRE: u32 = 127;
/// GWCA `DialogID::UwTele{Planes,Wastes,Lab,Mnt,Pits,Pools,Vale}`.
pub const UW_TELEPORTS: [u32; 7] = [139, 140, 141, 142, 143, 144, 145];
/// A reaper teleport's own prerequisite: its id less this.
const UW_TELE_STEP: u32 = 0x7;

/// `SendDialog`'s profession change: the id's mask and the enquiry's low
/// byte.
const PROFESSION_MASK: u32 = 0xf84;
const PROFESSION_ENQUIRE: u32 = 0x85;

/// `Update`'s timeout per queued id, ms (`TIMER_DIFF(time) > 3000`).
pub const TIMEOUT_MS: u64 = 3000;

/// `AcceptFirstAvailableQuest`'s "tick" icons.
pub const TICK_ICONS: [u32; 3] = [0xb, 0xd, 0x18];

/// `IsQuest`.
#[must_use]
pub const fn is_quest(id: u32) -> bool {
    id & QUEST_BIT != 0
}

/// `GetQuestID`.
#[must_use]
pub const fn quest_of(id: u32) -> u32 {
    (id ^ QUEST_BIT) >> 8
}

/// `GetDialogIDForQuestDialogType`.
#[must_use]
pub const fn quest_dialog(quest: u32, kind: u32) -> u32 {
    quest << 8 | kind
}

/// `GetQuestDialogType`.
const fn quest_type(id: u32) -> u32 {
    id & QUEST_TYPE_MASK
}

/// `IsUWTele`.
#[must_use]
pub fn is_uw_teleport(id: u32) -> bool {
    UW_TELEPORTS.contains(&id)
}

/// What `/dialog` asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogCommand {
    /// Queue this id; 0 is "take the first available quest".
    Send(u32),
    /// No argument, or not a number: `Log::Warning(dialog_syntax)`.
    Syntax,
}

/// The command's name (`{L"dialog", CmdDialog}`, `ChatCommands.cpp` 2000).
pub const COMMAND: &str = "dialog";

/// `typed` as `/dialog` (`CmdDialog`): `None` when it is another line. The
/// arguments are cut at white space (`CommandLineToArgvW` without its
/// quoting, **OURS**); only the first is read.
#[must_use]
pub fn parse_command(typed: &[u16]) -> Option<DialogCommand> {
    let text = String::from_utf16_lossy(typed);
    let rest = text.strip_prefix('/')?;
    let mut argv = rest.split([' ', '\t']).filter(|a| !a.is_empty());
    if !argv.next()?.eq_ignore_ascii_case(COMMAND) {
        return None;
    }
    let Some(arg) = argv.next() else {
        return Some(DialogCommand::Syntax);
    };
    let (word, base) = arg.strip_prefix("0x").map_or((arg, 10), |hex| (hex, 16));
    if word == "take" || word == "0" {
        return Some(DialogCommand::Send(0));
    }
    // `ParseUInt(argv[1], &id, base) && id`: the argument as typed.
    Some(match parse_uint(arg, base) {
        Some(id) if id != 0 => DialogCommand::Send(id),
        _ => DialogCommand::Syntax,
    })
}

/// `wcstoul(s, &end, base)` as `ParseUInt` checks it: leading white space,
/// a sign, `0x` in base 16, the longest run of digits; `None` when no digit
/// was read or the value is past `u32` (`ERANGE`). A `-` negates, wrapping,
/// as `wcstoul` does.
#[must_use]
pub fn parse_uint(s: &str, base: u32) -> Option<u32> {
    let s = s.trim_start();
    let (negative, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let s = match s.get(..2) {
        Some("0x" | "0X")
            if base == 16 && s[2..].chars().next().is_some_and(|c| c.is_ascii_hexdigit()) =>
        {
            &s[2..]
        }
        _ => s,
    };
    let digits: Vec<u32> = s.chars().map_while(|c| c.to_digit(base)).collect();
    if digits.is_empty() {
        return None;
    }
    let value = digits
        .into_iter()
        .try_fold(0_u32, |v, d| v.checked_mul(base)?.checked_add(d))?;
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

/// `queued_dialogs_to_send`: each id with the time it was queued, ms; walked
/// in id order (`std::map`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogQueue {
    queued: BTreeMap<u32, u64>,
}

impl DialogQueue {
    /// Nothing queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queued.is_empty()
    }

    /// The queued ids, in order (for the tests and the trace).
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.queued.keys().copied()
    }

    /// `SendDialog(id, time)`: `id` and what it needs first — a quest's take
    /// its enquiries, a reward its reward enquiries, a profession change its
    /// enquiry, a reaper teleport the teleport enquiry and its own step.
    pub fn send(&mut self, id: u32, now_ms: u64) {
        self.queued.insert(id, now_ms);
        if is_quest(id) {
            let q = quest_of(id);
            match quest_type(id) {
                quest::TAKE => {
                    self.queued
                        .insert(quest_dialog(q, quest::ENQUIRE_NEXT), now_ms);
                    self.queued.insert(quest_dialog(q, quest::ENQUIRE), now_ms);
                }
                quest::REWARD => {
                    self.queued
                        .insert(quest_dialog(q, quest::ENQUIRE_NEXT), now_ms);
                    self.queued
                        .insert(quest_dialog(q, quest::ENQUIRE_REWARD), now_ms);
                }
                _ => return,
            }
        }
        if id & PROFESSION_MASK == id && (id & 0xfff) >> 8 != 0 {
            let profession = (id & 0xfff) >> 8;
            self.queued
                .insert(profession << 8 | PROFESSION_ENQUIRE, now_ms);
            return;
        }
        if is_uw_teleport(id) {
            self.queued.insert(UW_TELE_ENQUIRE, now_ms);
            self.queued.insert(id.saturating_sub(UW_TELE_STEP), now_ms);
        }
    }

    /// `SendDialogs`: each id with one timestamp.
    pub fn send_all(&mut self, ids: &[u32], now_ms: u64) {
        for &id in ids {
            self.send(id, now_ms);
        }
    }

    /// `OnDialogSent`: a reply went out (the queue's or the player's click).
    /// A quest's take or reward drops the rest of that quest's ids queued
    /// with it; a reaper teleport drops its prerequisites.
    pub fn sent(&mut self, id: u32) {
        let queued_at = self.queued.remove(&id).unwrap_or(0);
        if is_quest(id) {
            if !matches!(quest_type(id), quest::TAKE | quest::REWARD) {
                return;
            }
            let q = quest_of(id);
            self.queued
                .retain(|&other, &mut at| !(quest_of(other) == q && at == queued_at));
        }
        if is_uw_teleport(id) {
            self.queued.remove(&UW_TELE_ENQUIRE);
            self.queued.remove(&id.saturating_sub(UW_TELE_STEP));
        }
    }

    /// `Update`: walks the queue in id order and stops at the first id that
    /// timed out (dropped), or, with a dialog open, at id 0 (the first
    /// available quest queued instead) or at an id the dialog offers
    /// (dropped and returned: the caller answers it, then calls
    /// [`Self::sent`]).
    pub fn update(&mut self, open: Option<&Dialog>, now_ms: u64) -> Option<u32> {
        self.update_with(open, None, now_ms)
    }

    /// [`Self::update`] with the bounty's facts: id 0 is
    /// `AcceptFirstAvailableQuest || AcceptFirstAvailableBounty`
    /// ([`bounty`]; without facts, the quest alone).
    pub fn update_with(
        &mut self,
        open: Option<&Dialog>,
        facts: Option<bounty::BountyFacts<'_>>,
        now_ms: u64,
    ) -> Option<u32> {
        enum Step {
            TimedOut(u32),
            TakeFirst,
            Reply(u32),
        }
        let step = self.queued.iter().find_map(|(&id, &at)| {
            if now_ms.saturating_sub(at) > TIMEOUT_MS {
                return Some(Step::TimedOut(id));
            }
            let open = open?;
            if id == 0 {
                Some(Step::TakeFirst)
            } else {
                open.options
                    .iter()
                    .any(|o| o.id == id)
                    .then_some(Step::Reply(id))
            }
        })?;
        match step {
            Step::TimedOut(id) => {
                self.queued.remove(&id);
                None
            }
            Step::TakeFirst => {
                self.queued.remove(&0);
                if let Some(open) = open
                    && self.accept_first_quest(&open.options, now_ms) == 0
                    && let Some(facts) = facts
                {
                    self.accept_first_bounty(&open.options, facts, now_ms);
                }
                None
            }
            Step::Reply(id) => {
                self.queued.remove(&id);
                Some(id)
            }
        }
    }

    /// `AcceptFirstAvailableQuest`: the Underworld's restore, then its
    /// escort, then the first quest any option names — its take and its
    /// reward queued together; else the last tick option. The quest id, the
    /// tick's id, or 0 when nothing was queued.
    pub fn accept_first_quest(&mut self, options: &[DialogOption], now_ms: u64) -> u32 {
        let mut quests = Vec::new();
        let mut tick = 0;
        for o in options {
            if TICK_ICONS.contains(&o.icon) {
                tick = o.id;
            }
            if is_quest(o.id)
                && matches!(
                    quest_type(o.id),
                    quest::TAKE
                        | quest::ENQUIRE
                        | quest::ENQUIRE_NEXT
                        | quest::ENQUIRE_REWARD
                        | quest::REWARD
                )
            {
                quests.push(quest_of(o.id));
            }
        }
        let first = UW_FIRST
            .into_iter()
            .find(|q| quests.contains(q))
            .or_else(|| quests.first().copied());
        if let Some(q) = first {
            self.send_all(
                &[quest_dialog(q, quest::TAKE), quest_dialog(q, quest::REWARD)],
                now_ms,
            );
            return q;
        }
        if tick != 0 {
            self.send(tick, now_ms);
        }
        tick
    }
}
