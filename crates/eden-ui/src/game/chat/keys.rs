//! The chat keyboard: the game's bound actions that open the chat ([`ChatKey`]), the chat's Shift
//! shortcuts ([`shift_tab`]), and the message edit's own keys ([`ChatWindow::edit_key`]; Enter
//! leaves the line for [`ChatWindow::take_sent`]).
//!
//! **Order**: the focused control takes every key but the default/cancel buttons', so while the
//! message edit has the focus only [`ChatWindow::edit_key`] runs — no game action fires and nothing
//! walks. With no focus, the Shift shortcuts beat the game's bound actions; the caller offers keys
//! to neither while a modal frame is up (the logout dialog).

use eden_client::chat::ChatTab;
use eden_client::chat::channel::tab_enabled;

use super::super::widgets::edit_box::EditBox;
use super::super::{KeyEvent, Tree, UiKey};
use super::{ChatEvent, ChatState, ChatWindow, SentLine};

/// The bound of adding text: the edit's length plus the added text, at most `0x78` units.
pub const ADD_TEXT_MAX: usize = 0x78;
/// The refusal's string, queued on the chat channel [`ADD_TEXT_TOO_LONG_COMM`].
pub const ADD_TEXT_TOO_LONG: u32 = 0xf7e1;
/// The refusal's chat channel id.
pub const ADD_TEXT_TOO_LONG_COMM: u8 = 7;

/// What [`ChatWindow::add_text`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddText {
    /// The text is in the edit; the state event when the chat opened.
    Added(Option<ChatEvent>),
    /// Over [`ADD_TEXT_MAX`]: nothing changed but the open.
    TooLong,
}

/// The game's bound actions that reach the chat.
pub mod action {
    /// `0x88`: Enter, numpad Enter — open and focus the input.
    pub const OPEN: u16 = 0x88;
    /// `0xbe`: Backspace — whisper whoever whispered last.
    pub const REPLY: u16 = 0xbe;
    /// `0xc0`: `/` — the chat's own action.
    pub const SLASH: u16 = 0xc0;
    /// `0xa1`, the backquote key: toggle the chat.
    pub const TOGGLE: u16 = 0xa1;
}

/// A key that reaches the chat with nothing focused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKey {
    /// [`action::OPEN`]: a closed chat opens quick, then the input takes the focus.
    Open,
    /// [`action::REPLY`]: a closed chat opens quick, then a whisper starts to the most
    /// recent whisperer.
    Reply,
    /// [`action::SLASH`]: quick-open with `"/"` in the input.
    Slash,
    /// [`action::TOGGLE`]: closed → open, else closed.
    Toggle,
    /// A Shift shortcut: a message starts on the tab.
    Tab(ChatTab),
}

/// The chat's key for a bound `action`, if it is one of [`action`]'s.
#[must_use]
pub const fn action_key(action: u16) -> Option<ChatKey> {
    Some(match action {
        action::OPEN => ChatKey::Open,
        action::REPLY => ChatKey::Reply,
        action::SLASH => ChatKey::Slash,
        action::TOGGLE => ChatKey::Toggle,
        _ => return None,
    })
}

/// The Shift shortcut's tab for `key` — the channel prefix characters `" ! @ # $ %` (`'` and
/// `1`–`5` with Shift).
#[must_use]
pub const fn shift_tab(key: UiKey) -> Option<ChatTab> {
    Some(match key {
        UiKey::Char('\'') => ChatTab::Whisper,
        UiKey::Char('1') => ChatTab::All,
        UiKey::Char('2') => ChatTab::Guild,
        UiKey::Char('3') => ChatTab::Party,
        UiKey::Char('4') => ChatTab::Trade,
        UiKey::Char('5') => ChatTab::Alliance,
        _ => return None,
    })
}

/// The shortcuts are raw keys (the digits `1`–`5`), read here as the key [`shift_tab`] names. The
/// platform names Shift+`1` by its logical character (`!`), which no shortcut matches; the client
/// goes by the key.
#[must_use]
pub const fn raw_key(ui_key: u8) -> Option<UiKey> {
    Some(UiKey::Char(match ui_key {
        0x03 => '\'',
        0x31 => '1',
        0x32 => '2',
        0x33 => '3',
        0x34 => '4',
        0x35 => '5',
        _ => return None,
    }))
}

/// The shortcuts' modifier rule: Shift alone.
const fn shift_only(ev: &KeyEvent) -> bool {
    ev.mods.shift && !ev.mods.ctrl && !ev.mods.alt
}

/// The `"/"` [`ChatKey::Slash`] types.
const SLASH_TEXT: [u16; 1] = [0x2f];

impl ChatWindow {
    /// A Shift registration for an unfocused chat (`ev` down, Shift alone):
    /// its key, if `ev` is one.
    #[must_use]
    pub fn registered(ev: &KeyEvent) -> Option<ChatKey> {
        (ev.pressed && !ev.repeat && shift_only(ev))
            .then(|| shift_tab(ev.key))
            .flatten()
            .map(ChatKey::Tab)
    }

    /// `key` with nothing focused; the state change to save, if any.
    pub fn on_key(&mut self, tree: &mut Tree, key: ChatKey) -> Option<ChatEvent> {
        let before = self.state;
        match key {
            ChatKey::Open => {
                self.open_quick(tree);
                self.focus_input(tree);
            }
            ChatKey::Reply => {
                let name = self.whispers.most_recent().map(<[u16]>::to_vec);
                self.start_whisper(tree, name.as_deref().unwrap_or_default());
            }
            ChatKey::Slash => {
                self.open_quick(tree);
                self.with_edit(tree, |e| e.set_text(&SLASH_TEXT));
                self.focus_input(tree);
            }
            ChatKey::Toggle => {
                let next = if self.state == ChatState::Closed {
                    ChatState::Open
                } else {
                    ChatState::Closed
                };
                self.set_state(tree, next);
            }
            ChatKey::Tab(tab) => self.start_tab(tree, tab),
        }
        (self.state != before).then_some(ChatEvent::State(self.state))
    }

    /// The message edit's own keys while it has the focus: `Some` when the chat used `ev` (then the
    /// edit does not see it), with the state change to save, if any.
    pub fn edit_key(&mut self, tree: &mut Tree, ev: &KeyEvent) -> Option<Option<ChatEvent>> {
        if !ev.pressed {
            return None;
        }
        let focus = tree.key_focus()?;
        if focus == self.name {
            return self.name_key(tree, ev);
        }
        if focus != self.edit {
            return None;
        }
        // The open suggestions' keys. Enter is one only after the arrows chose
        // a row.
        if self.suggest_key(tree, ev) {
            return Some(None);
        }
        let before = self.state;
        match ev.key {
            // Tab: to the name edit, when shown.
            UiKey::Tab if tree.visible(self.name) => tree.set_key_focus(Some(self.name)),
            // Escape: emptied, focus dropped, a quick chat closes. Enter: the same after the
            // message is sent (not in rage mode), which the caller runs on the line
            // ([`ChatWindow::take_sent`]). Up / Down: the sent log's older / newer entry into the
            // edit; past either end nothing changes.
            UiKey::Up | UiKey::Down => {
                let entry = if ev.key == UiKey::Up {
                    self.sent_log.older()
                } else {
                    self.sent_log.newer()
                }
                .map(<[u16]>::to_vec);
                if let Some(text) = entry {
                    self.with_edit(tree, |e| e.set_text(&text));
                    self.suggest_recalled(tree);
                }
            }
            UiKey::Escape | UiKey::Enter => {
                if ev.key == UiKey::Enter && self.state != ChatState::Rage {
                    let typed = self
                        .with_edit(tree, |e| e.typed_units().to_vec())
                        .unwrap_or_default();
                    // The sent line goes into the log.
                    self.sent_log.add(&typed);
                    let name = if self.tab == ChatTab::Whisper {
                        self.name_units(tree)
                    } else {
                        Vec::new()
                    };
                    self.sent = (!typed.is_empty()).then_some(SentLine {
                        tab: self.tab,
                        typed,
                        name,
                    });
                }
                self.with_edit(tree, EditBox::clear);
                self.sent_log.reset();
                tree.set_key_focus(None);
                if self.state == ChatState::Quick {
                    self.set_state(tree, ChatState::Closed);
                }
            }
            _ => {
                let empty = tree
                    .control_mut::<EditBox>(self.edit)
                    .is_some_and(|e| e.is_empty());
                let tab = shift_tab(ev.key).filter(|_| empty && ev.mods.shift)?;
                self.start_tab(tree, tab);
            }
        }
        Some((self.state != before).then_some(ChatEvent::State(self.state)))
    }

    /// A closed chat opens quick.
    fn open_quick(&mut self, tree: &mut Tree) {
        if self.state == ChatState::Closed {
            self.set_state(tree, ChatState::Quick);
        }
    }

    /// `EditName`'s keys: Tab goes on to the message edit; Enter does too when the name is not
    /// empty, else it drops the focus as Escape does, and either closes a quick chat.
    #[allow(
        clippy::option_option,
        reason = "outer: consumed or not; inner: the event, as the other key handlers"
    )]
    fn name_key(&mut self, tree: &mut Tree, ev: &KeyEvent) -> Option<Option<ChatEvent>> {
        let before = self.state;
        let named = !self.name_units(tree).is_empty();
        match ev.key {
            UiKey::Tab => tree.set_key_focus(Some(self.edit)),
            UiKey::Enter if named => tree.set_key_focus(Some(self.edit)),
            UiKey::Enter | UiKey::Escape => {
                tree.set_key_focus(None);
                if self.state == ChatState::Quick {
                    self.set_state(tree, ChatState::Closed);
                }
            }
            _ => return None,
        }
        Some((self.state != before).then_some(ChatEvent::State(self.state)))
    }

    /// `EditName`'s units.
    pub(super) fn name_units(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.name)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Gives the input the focus: the name edit if it is shown and empty, else the message edit if
    /// shown.
    fn focus_input(&self, tree: &mut Tree) {
        let name_empty = tree
            .control_mut::<EditBox>(self.name)
            .is_some_and(|e| e.is_empty());
        if tree.visible(self.name) && name_empty {
            tree.set_key_focus(Some(self.name));
        } else if tree.visible(self.edit) {
            tree.set_key_focus(Some(self.edit));
        }
    }

    /// A message starts on `tab`: quick if closed, the tab selected, the input emptied and focused.
    /// (The reply key goes through [`Self::start_whisper`].) Nothing on a shut tab.
    fn start_tab(&mut self, tree: &mut Tree, tab: ChatTab) {
        if !tab_enabled(tab, self.gate) {
            return;
        }
        self.open_quick(tree);
        self.select_tab(tree, tab);
        self.with_edit(tree, EditBox::clear);
        self.focus_input(tree);
    }

    /// A whisper starts to `name`: the whisper tab (quick if closed), the message edit emptied; a
    /// non-empty `name` fills the name edit and the message edit takes the focus. With no name: the
    /// message edit if the name edit holds one, else the most recent whisperer fills the name edit
    /// and the message edit takes the focus, else the name edit does. The whisper tab is never
    /// shut. Public for the friends window's whisper.
    pub fn start_whisper(&mut self, tree: &mut Tree, name: &[u16]) {
        // GWToolbox's Twitch `StartWhisperCallback` (`TwitchModule.cpp`
        // 308-319): a `nick @ Twitch` sender is whispered as `Twitch`.
        let alias: Vec<u16>;
        let name =
            match eden_client::web_feeds::twitch::whisper_name(&String::from_utf16_lossy(name)) {
                Some(a) => {
                    alias = a.encode_utf16().collect();
                    &alias[..]
                }
                None => name,
            };
        self.open_quick(tree);
        self.select_tab(tree, ChatTab::Whisper);
        self.with_edit(tree, EditBox::clear);
        let fill = if !name.is_empty() {
            Some(name.to_vec())
        } else if self.name_units(tree).is_empty() {
            self.whispers.most_recent().map(<[u16]>::to_vec)
        } else {
            None
        };
        if let Some(fill) = fill
            && let Some(e) = tree.control_mut::<EditBox>(self.name)
        {
            e.set_text(&fill);
        }
        let target = if self.name_units(tree).is_empty() {
            self.name
        } else {
            self.edit
        };
        tree.set_key_focus(Some(target));
    }

    /// Adds text (a paste such as the template's Send to chat): a closed chat opens full; when the
    /// message edit's length plus `units` passes [`ADD_TEXT_MAX`] nothing changes and the caller
    /// queues [`ADD_TEXT_TOO_LONG`]; else `units` go after the typed text (the caret at the end).
    /// Nothing is sent. The edit takes the focus (the client's open state focuses it; assumed so
    /// when already open).
    pub fn add_text(&mut self, tree: &mut Tree, units: &[u16]) -> AddText {
        let before = self.state;
        if self.state == ChatState::Closed {
            self.set_state(tree, ChatState::Open);
        }
        let typed = self
            .with_edit(tree, |e| e.typed_units().to_vec())
            .unwrap_or_default();
        if typed.len().saturating_add(units.len()) > ADD_TEXT_MAX {
            return AddText::TooLong;
        }
        let mut text = typed;
        text.extend_from_slice(units);
        self.with_edit(tree, |e| e.set_text(&text));
        tree.set_key_focus(Some(self.edit));
        AddText::Added((self.state != before).then_some(ChatEvent::State(self.state)))
    }

    fn with_edit<R>(&self, tree: &mut Tree, f: impl FnOnce(&mut EditBox) -> R) -> Option<R> {
        tree.control_mut::<EditBox>(self.edit).map(f)
    }
}
