//! Desktop notifications and their taskbar flash (GWToolbox's
//! `ToastNotifications`): which in-game event raises which toast,
//! when the window's state lets it through, and the window-title tags.
//!
//! - **Triggers** ([`Trigger`]): a whisper (`kRecvWhisper`, 164–175), guild
//!   and alliance chat (`StoC MessageGlobal`, 237–277), team chat
//!   (`kPlayerChatMessage` on the group channel, own lines excepted,
//!   177–203), a party invite while leading in an outpost (359–375), the
//!   ready check (last to tick / everyone ticked, 279–316, [`ready_check`])
//!   and the player's resurrection (331–357, [`resurrected`]).
//! - **Per trigger** two switches, a toast and a taskbar flash
//!   (`ToastNotifications.h` 29–45); both pass [`ToastPrefs::can_notify`]
//!   (`CanNotify`, 42–72: minimised / in the background / focused, then the
//!   instance type, outpost / explorable, else never).
//! - **Text** ([`Toast`]): the whisper's sender as title and its message as
//!   body; the chats' "Guild Chat" / "Alliance Chat" / "Team Chat" over
//!   `sender [guild]: message`; fixed titles and bodies for the rest
//!   (Eden's translations of GWToolbox's English). A chat line whose words
//!   are coded text is the whole composed line as the string tables decode
//!   it ([`ChatBody::Decoded`], GWToolbox's `AsyncDecodeStr`).
//! - **Resurrection** ([`LifeWatch`]): the controlled agent's dead bit
//!   cleared while it was set, on the same agent.
//! - **No repeats** ([`ToastLog`]): a toast with the title and body of the one
//!   still shown under that title is not sent again (`SendToast` 476–481).
//! - **Title tags** ([`TitleTags`], `change_title_on_notification`, 81–132):
//!   `"(PM) Eden"` while unfocused, `"(2) Eden"` for more, cleared when the
//!   window is activated (`WndProc`, `WM_ACTIVATE`, 543).
//!
//! Source: transcribed from GWToolbox++ `ToastNotifications.cpp` /
//! `ToastNotifications.h` (`origin/dev` `090f4ef59`; line numbers above are
//! the `.cpp`'s unless named).

use std::collections::HashMap;

use crate::eden_text::EdenText;
use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// An event that can raise a toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// A whisper received.
    Whisper,
    /// A guild chat line.
    Guild,
    /// An alliance chat line.
    Alliance,
    /// Another party member's team chat line.
    Team,
    /// A party invite while leading in an outpost.
    Invite,
    /// Everyone else in the party ticked; the player has not.
    LastToReady,
    /// Everyone in the party ticked.
    EveryoneReady,
    /// The player was resurrected.
    Resurrected,
}

impl Trigger {
    /// Every trigger, in GWToolbox's settings order.
    pub const ALL: [Self; 8] = [
        Self::Whisper,
        Self::Guild,
        Self::Alliance,
        Self::Team,
        Self::Invite,
        Self::LastToReady,
        Self::EveryoneReady,
        Self::Resurrected,
    ];

    /// Its toast switch and its flash switch.
    #[must_use]
    pub const fn prefs(self) -> (EdenPref, EdenPref) {
        match self {
            Self::Whisper => (EdenPref::ToastWhisper, EdenPref::FlashWhisper),
            Self::Guild => (EdenPref::ToastGuild, EdenPref::FlashGuild),
            Self::Alliance => (EdenPref::ToastAlliance, EdenPref::FlashAlliance),
            Self::Team => (EdenPref::ToastTeam, EdenPref::FlashTeam),
            Self::Invite => (EdenPref::ToastInvite, EdenPref::FlashInvite),
            Self::LastToReady => (EdenPref::ToastLastToReady, EdenPref::FlashLastToReady),
            Self::EveryoneReady => (EdenPref::ToastEveryoneReady, EdenPref::FlashEveryoneReady),
            Self::Resurrected => (EdenPref::ToastResurrected, EdenPref::FlashResurrected),
        }
    }

    /// Its window-title tag (`AddWindowTitleNotification`'s descriptor;
    /// GWToolbox tags alliance chat "Zone").
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Whisper => "PM",
            Self::Guild => "Guild",
            Self::Alliance => "Zone",
            Self::Team => "Team",
            Self::Invite => "Inv",
            Self::LastToReady => "Ticked",
            Self::EveryoneReady => "Ready",
            Self::Resurrected => "Rez",
        }
    }
}

/// The game window's state (`IsIconic`, `GetActiveWindow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    /// The active window.
    Focused,
    /// Shown, not active.
    Background,
    /// Minimised.
    Minimised,
}

/// The instance type (`GW::Map::GetInstanceType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance {
    /// An outpost or town.
    Outpost,
    /// An explorable area.
    Explorable,
    /// Loading, or no map.
    Other,
}

/// A toast's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastText {
    /// One of Eden's strings (translated).
    Eden(EdenText),
    /// Runtime text: a player's name or words.
    Runtime(String),
}

/// One desktop notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// Its title.
    pub title: ToastText,
    /// Its body.
    pub body: ToastText,
    /// Private, so a secure lock screen shows that it came but not its title or
    /// body. Whispers only.
    pub private: bool,
}

/// What a trigger asks of the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// A toast to show.
    pub toast: Option<Toast>,
    /// Flash the taskbar.
    pub flash: bool,
    /// A window-title tag to add.
    pub tag: Option<&'static str>,
}

/// A chat line's parts, as the toast shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatText {
    /// The sender's name.
    pub sender: String,
    /// The sender's guild tag, for guild and alliance chat.
    pub guild: Option<String>,
    /// The words.
    pub message: String,
}

/// A chat trigger's line, as the toast's body comes from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatBody {
    /// Its parts: the sender, the guild tag and literal words.
    Parts(ChatText),
    /// The whole composed line (`sender [guild]: words`) as the string
    /// tables decoded it: coded words (`AsyncDecodeStr` of GWToolbox's
    /// `"\x108\x107{sender}: \x1\x2{message}"`).
    Decoded(String),
}

/// `ToastNotifications::Settings`, as the Options model holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastPrefs {
    on: HashMap<EdenPref, bool>,
}

impl ToastPrefs {
    /// The switches from `prefs`.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let mut on = HashMap::new();
        // The module off: every switch reads off, so nothing notifies.
        if !prefs.on(PrefId::Eden(EdenPref::ToastModule)) {
            return Self { on };
        }
        for t in Trigger::ALL {
            let (toast, flash) = t.prefs();
            on.insert(toast, prefs.on(PrefId::Eden(toast)));
            on.insert(flash, prefs.on(PrefId::Eden(flash)));
        }
        for p in [
            EdenPref::ToastWhenFocused,
            EdenPref::ToastWhenBackground,
            EdenPref::ToastWhenMinimised,
            EdenPref::ToastInOutpost,
            EdenPref::ToastInExplorable,
            EdenPref::ToastChangeTitle,
        ] {
            on.insert(p, prefs.on(PrefId::Eden(p)));
        }
        Self { on }
    }

    fn get(&self, pref: EdenPref) -> bool {
        self.on.get(&pref).copied().unwrap_or(false)
    }

    /// `ShouldNotifyInstanceType`: the instance's switch, never elsewhere.
    fn instance_allows(&self, instance: Instance) -> bool {
        match instance {
            Instance::Outpost => self.get(EdenPref::ToastInOutpost),
            Instance::Explorable => self.get(EdenPref::ToastInExplorable),
            Instance::Other => false,
        }
    }

    /// `CanNotify`: the window state's switch, then the instance's.
    #[must_use]
    pub fn can_notify(&self, state: WindowState, instance: Instance) -> bool {
        let state_on = match state {
            WindowState::Minimised => self.get(EdenPref::ToastWhenMinimised),
            WindowState::Background => self.get(EdenPref::ToastWhenBackground),
            WindowState::Focused => self.get(EdenPref::ToastWhenFocused),
        };
        state_on && self.instance_allows(instance)
    }

    /// `CanChangeTitle`: the switch, and never while focused.
    #[must_use]
    pub fn can_change_title(&self, state: WindowState, instance: Instance) -> bool {
        let state_on = match state {
            WindowState::Minimised => self.get(EdenPref::ToastWhenMinimised),
            WindowState::Background => self.get(EdenPref::ToastWhenBackground),
            WindowState::Focused => false,
        };
        self.get(EdenPref::ToastChangeTitle) && state_on && self.instance_allows(instance)
    }

    /// What `trigger` asks for in `state` and `instance`; `chat` is a chat
    /// trigger's line.
    #[must_use]
    pub fn outcome(
        &self,
        trigger: Trigger,
        state: WindowState,
        instance: Instance,
        chat: Option<&ChatBody>,
    ) -> Outcome {
        let (toast_pref, flash_pref) = trigger.prefs();
        let allowed = self.can_notify(state, instance);
        let toast = (allowed && self.get(toast_pref))
            .then(|| toast(trigger, chat))
            .flatten();
        Outcome {
            toast,
            flash: allowed && self.get(flash_pref),
            tag: self
                .can_change_title(state, instance)
                .then_some(trigger.tag()),
        }
    }
}

/// The toast `trigger` shows (`None`: a chat trigger without its line, or a
/// whisper without its parts).
fn toast(trigger: Trigger, chat: Option<&ChatBody>) -> Option<Toast> {
    let eden = |title, body| {
        Some(Toast {
            title: ToastText::Eden(title),
            body: ToastText::Eden(body),
            private: false,
        })
    };
    let chat_toast = |title| {
        let body = match chat? {
            ChatBody::Parts(c) => match &c.guild {
                Some(g) => format!("{} [{g}]: {}", c.sender, c.message),
                None => format!("{}: {}", c.sender, c.message),
            },
            ChatBody::Decoded(line) => line.clone(),
        };
        Some(Toast {
            title: ToastText::Eden(title),
            body: ToastText::Runtime(body),
            private: false,
        })
    };
    match trigger {
        Trigger::Whisper => match chat? {
            ChatBody::Parts(c) => Some(Toast {
                title: ToastText::Runtime(c.sender.clone()),
                body: ToastText::Runtime(c.message.clone()),
                private: true,
            }),
            ChatBody::Decoded(_) => None,
        },
        Trigger::Guild => chat_toast(EdenText::ToastGuildChat),
        Trigger::Alliance => chat_toast(EdenText::ToastAllianceChat),
        Trigger::Team => chat_toast(EdenText::ToastTeamChat),
        Trigger::Invite => eden(EdenText::ToastPartyInvite, EdenText::ToastInviteBody),
        Trigger::LastToReady => eden(EdenText::ToastPartyReady, EdenText::ToastLastBody),
        Trigger::EveryoneReady => eden(EdenText::ToastPartyReady, EdenText::ToastEveryoneBody),
        Trigger::Resurrected => eden(EdenText::ToastResurrected, EdenText::ToastResurrectedBody),
    }
}

/// `CheckLastToReady`: over the party's `(is_the_player, ticked)` members,
/// the ready trigger, if any: none in a party of one or while another member
/// is not ticked; else "last to tick" when the player is not, "everyone"
/// when they are.
#[must_use]
pub fn ready_check(members: &[(bool, bool)]) -> Option<Trigger> {
    if members.len() < 2 {
        return None;
    }
    if members.iter().any(|&(me, ticked)| !me && !ticked) {
        return None;
    }
    let me_ticked = members.iter().any(|&(me, ticked)| me && ticked);
    Some(if me_ticked {
        Trigger::EveryoneReady
    } else {
        Trigger::LastToReady
    })
}

/// `OnAgentUpdateEffects`: the player's state update clears the dead bit
/// (`0x10`) while the player was dead (`type_map & 0x8`).
#[must_use]
pub const fn resurrected(was_dead: bool, dead_now: bool) -> bool {
    was_dead && !dead_now
}

/// The controlled agent's dead bit from one frame to the next: a
/// [`resurrected`] on the same agent. A frame without one (no agent, no
/// record, a map loading) forgets it, so a reused agent id in the next
/// instance never counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifeWatch {
    last: Option<(u32, bool)>,
}

impl LifeWatch {
    /// This frame's `(agent, dead)`; whether it was a resurrection.
    pub fn observe(&mut self, now: Option<(u32, bool)>) -> bool {
        let rez = match (self.last, now) {
            (Some((was, was_dead)), Some((agent, dead))) => {
                was == agent && resurrected(was_dead, dead)
            }
            _ => false,
        };
        self.last = now;
        rez
    }
}

/// A party invite counts only while leading in an outpost
/// (`OnPartyInviteReceived`).
#[must_use]
pub const fn invite_counts(instance: Instance, leading: bool) -> bool {
    matches!(instance, Instance::Outpost) && leading
}

/// The toasts shown, by title (`toasts` keyed by title): the same body
/// under the same title is not shown again.
#[derive(Clone, Debug, Default)]
pub struct ToastLog {
    shown: HashMap<String, String>,
}

impl ToastLog {
    /// Whether a toast `title` / `body` (as shown) goes out, and records it.
    pub fn admit(&mut self, title: &str, body: &str) -> bool {
        if self.shown.get(title).is_some_and(|b| b == body) {
            return false;
        }
        self.shown.insert(title.to_owned(), body.to_owned());
        true
    }

    /// Forgets `title` (`DismissToast`; GWToolbox drops "Party Ready" on a
    /// map change).
    pub fn forget(&mut self, title: &str) {
        self.shown.remove(title);
    }
}

/// The window-title tags waiting for the window to be activated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleTags {
    pending: Vec<&'static str>,
}

impl TitleTags {
    /// Adds `tag`.
    pub fn push(&mut self, tag: &'static str) {
        self.pending.push(tag);
    }

    /// The window was activated: every tag goes.
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// `original` with the tags (`UpdateWindowTitle`): `"(PM) original"`
    /// for one, `"(3) original"` for more, `original` for none.
    #[must_use]
    pub fn title(&self, original: &str) -> String {
        match self.pending.as_slice() {
            [] => original.to_owned(),
            [one] => format!("({one}) {original}"),
            many => format!("({}) {original}", many.len()),
        }
    }
}

/// A chat body's literal text: the words of an encoded literal
/// (`0x108 0x107 … 0x1`, the form a player's words take); `None` for any
/// other coded text, which needs the string tables ([`ChatBody::Decoded`]).
#[must_use]
pub fn literal_text(units: &[u16]) -> Option<String> {
    /// The string encoder's literal-string opener and its end.
    const LITERAL: [u16; 2] = [0x108, 0x107];
    let [a, b, rest @ ..] = units else {
        return None;
    };
    if [*a, *b] != LITERAL {
        return None;
    }
    let end = rest
        .iter()
        .position(|&u| u == eden_text::TERM_INTERMEDIATE)?;
    String::from_utf16(rest.get(..end)?).ok()
}

/// A whisper's toast text (`kRecvWhisper`'s `from` and `message`): the
/// sender's plain name and the words — a literal, or the plain units a
/// whisper's body carries; `None` when either is empty or holds control
/// units (coded text: no toast body).
#[must_use]
pub fn whisper_text(sender: &[u16], line: &[u16]) -> Option<ChatText> {
    let plain = |u: &[u16]| {
        let u: Vec<u16> = u.iter().copied().take_while(|&c| c != 0).collect();
        (!u.is_empty() && u.iter().all(|&c| c >= 0x20)).then(|| String::from_utf16_lossy(&u))
    };
    Some(ChatText {
        sender: plain(sender)?,
        guild: None,
        message: literal_text(line).or_else(|| plain(line))?,
    })
}

#[cfg(test)]
mod tests;
