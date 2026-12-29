//! GWToolbox's Twitch module (`Modules/TwitchModule.cpp`) in the world:
//! its Options rows, the channel's lines in chat (GWCA1, the sender
//! `nick @ Twitch`), the whisper to "Twitch", and the driver
//! (`web_feeds::twitch`). **Sends**: with "Enable Twitch integration"
//! (off), a TLS socket to Twitch's chat with the player's token; a whisper
//! to "Twitch" goes to the channel; "Click Here to get a Twitch Oauth Token"
//! posts to Twitch's sign-in service and opens its page.
//!
//! - `LoadSettings` (529) connects once at start when on; the switch
//!   (460-464) disconnects and, on, connects; the status button (469-477).
//! - The token's edit clears the refresh token (495-498); a new token from
//!   the sign-in or a refresh is saved into the token row, the refresh
//!   token in [`REFRESH_FILE`] in the profile (in place of GWToolbox's settings
//!   file, which has no row for it).
//! - The rows under the switch show only while it is on (466-516).
//!
//! Eden-original glue; the rules are the module's.

use std::time::Instant;

use eden_client::chat::{ChatUnits, CommType, Incoming, Sender};
use eden_client::eden_text::{EdenText, resolve, resolve_words};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::lists::ListId;
use eden_client::ui_strings::{Language, StringKey};
use eden_client::web_feeds::twitch::{Show, Token, chat_line};
use eden_ui::game::Tree;
use eden_ui::game::options::pages::{Action, Row, Status};

use super::WorldUi;
use eden_session::web_feeds::twitch::TwEvent;

/// `TextDisabled`'s colour.
const DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// The saved refresh token (`refresh_token`).
pub(super) const REFRESH_FILE: &str = "twitch_refresh_token.txt";

/// The module's state in the world. It holds the player's tokens: `Debug`
/// prints whether each is set, never its text.
#[derive(Default)]
pub(crate) struct TwitchHost {
    /// The switch last frame (`None` before the first).
    was_on: Option<bool>,
    /// The status button was pressed.
    status: bool,
    /// "Click Here to get a Twitch Oauth Token" was pressed.
    get_token: bool,
    /// The token row last frame (an edit clears the refresh token).
    token: Option<String>,
    /// The refresh token (read once from [`REFRESH_FILE`]).
    refresh: Option<String>,
}

impl std::fmt::Debug for TwitchHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let set = |t: &Option<String>| t.as_ref().map(|t| !t.is_empty());
        f.debug_struct("TwitchHost")
            .field("was_on", &self.was_on)
            .field("status", &self.status)
            .field("get_token", &self.get_token)
            .field("token_set", &set(&self.token))
            .field("refresh_set", &set(&self.refresh))
            .finish()
    }
}

/// The profile's refresh token file; `None` in a test build.
fn refresh_path() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(REFRESH_FILE)
    }
}

/// A one-row list's text.
fn single(lists: &eden_client::qol::lists::Lists, id: ListId) -> String {
    lists
        .get(id)
        .first()
        .and_then(|r| r.first())
        .map_or_default(|s| s.trim().to_owned())
}

impl WorldUi {
    /// The Options' buttons.
    pub(super) fn twitch_pressed(&mut self, action: Action) {
        match action {
            Action::TwitchStatus => self.twitch.status = true,
            Action::TwitchGetToken => self.twitch.get_token = true,
            _ => {}
        }
    }

    /// `SendChatCallback`: a whisper to "Twitch" while connected; `true`
    /// when it went to the channel (never to the game).
    pub(super) fn twitch_whisper(&mut self, name: &[u16], typed: &[u16]) -> bool {
        let (to, message) = (
            String::from_utf16_lossy(name),
            String::from_utf16_lossy(typed),
        );
        let Some(d) = self.web_feeds.twitch() else {
            return false;
        };
        let (ours, events) = d.whisper(to.trim(), &message);
        for e in events {
            self.twitch_event(None, e);
        }
        ours
    }

    /// Each frame: the switch, the settings, the driver's events, the rows.
    pub(super) fn twitch_frame(&mut self, tree: &mut Tree) {
        let pref = |w: &Self, p| w.options.pref(PrefId::Eden(p)) != 0;
        let on = pref(self, EdenPref::TwitchEnabled);
        let show = Show {
            messages: pref(self, EdenPref::TwitchShowMessages),
            join: pref(self, EdenPref::TwitchNotifyJoin),
            leave: pref(self, EdenPref::TwitchNotifyLeave),
        };
        let token = single(self.options.lists(), ListId::TwitchToken);
        let channel = single(self.options.lists(), ListId::TwitchChannel);
        let refresh = self
            .twitch
            .refresh
            .get_or_insert_with(|| {
                refresh_path()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .map_or_default(|s| s.trim().to_owned())
            })
            .clone();
        let edited = self.twitch.token.as_ref().is_some_and(|t| *t != token);
        self.twitch.token = Some(token.clone());
        let refresh = if edited {
            // `settings.refresh_token.clear()`.
            if let Some(p) = refresh_path() {
                let _ = std::fs::remove_file(p);
            }
            self.twitch.refresh = Some(String::new());
            String::new()
        } else {
            refresh
        };
        let was_on = self.twitch.was_on.replace(on);
        let status = std::mem::take(&mut self.twitch.status);
        let get_token = std::mem::take(&mut self.twitch.get_token);
        let Some(d) = self.web_feeds.twitch() else {
            return;
        };
        d.set_settings(show, &token, &refresh, &channel);
        if edited {
            d.token_edited();
        }
        if was_on != Some(on) {
            d.set_enabled(on);
            if on {
                d.request_connect();
            }
        }
        if status && on {
            if d.connected() {
                d.disconnect();
            } else {
                d.request_connect();
            }
        }
        if get_token {
            d.get_token();
        }
        let events = d.frame(Instant::now());
        let connected = d.connected();
        for e in events {
            self.twitch_event(Some(tree), e);
        }
        self.twitch_rows(tree, on, connected);
    }

    pub fn twitch_event(&mut self, tree: Option<&mut Tree>, event: TwEvent) {
        match event {
            TwEvent::Chat(sender, text) => {
                let Some(body) = eden_client::qol::lines::literal_body(&text) else {
                    return;
                };
                self.chat.push_incoming(Incoming {
                    channel: CommType::Type2.wire(),
                    sender: Sender::External {
                        name: ChatUnits::from_wire(sender.encode_utf16().collect()),
                        guild_tag: ChatUnits::from_wire(Vec::new()),
                    },
                    text: ChatUnits::from_wire(body),
                });
            }
            TwEvent::Line(text) => {
                let line = resolve(text, None, self.chat_language());
                self.cmd_text(&line);
            }
            TwEvent::Notice(text, [first, second]) => {
                let line = resolve_words(text, [], [&first, &second], self.chat_language());
                if let Some((sender, line)) = chat_line(&line, None) {
                    self.twitch_event(tree, TwEvent::Chat(sender, line));
                }
            }
            TwEvent::Text(text) => self.cmd_text(&text),
            // The address comes from a server's answer.
            TwEvent::Open(url) if is_twitch_page(&url) => self.web.open_link(url),
            TwEvent::Open(_) => tracing::warn!("twitch: not a Twitch https page; refused"),
            TwEvent::Token(Token {
                access_token: token,
                refresh_token: refresh,
                ..
            }) => {
                let saved = refresh_path().is_none_or(|p| std::fs::write(p, &refresh).is_ok());
                if !saved {
                    self.twitch_event(None, TwEvent::Line(EdenText::TwitchSaveFailed));
                }
                self.twitch.refresh = Some(refresh);
                self.twitch.token = Some(token.clone());
                if let Some(tree) = tree {
                    self.options
                        .replace_list(tree, ListId::TwitchToken, vec![vec![token]]);
                }
            }
        }
    }

    /// The rows under the switch, the button's label and the note.
    fn twitch_rows(&mut self, tree: &mut Tree, on: bool, connected: bool) {
        let under = |r: &Row| {
            matches!(
                r,
                Row::Button {
                    action: Action::TwitchStatus | Action::TwitchGetToken,
                    ..
                } | Row::Check {
                    pref: PrefId::Eden(
                        EdenPref::TwitchShowMessages
                            | EdenPref::TwitchNotifyLeave
                            | EdenPref::TwitchNotifyJoin
                    ),
                    ..
                } | Row::Colour {
                    pref: PrefId::Eden(EdenPref::TwitchColour),
                    ..
                } | Row::List {
                    list: ListId::TwitchToken | ListId::TwitchChannel,
                    ..
                }
            )
        };
        self.options.set_rows_shown(tree, under, on);
        let label = if connected {
            EdenText::Ts3ConnectedButton
        } else {
            EdenText::Ts3Disconnected
        };
        let eden = |text| StringKey::Eden { text, num: None };
        self.options
            .set_action_label(tree, Action::TwitchStatus, eden(label));
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        let note = on.then(|| resolve(EdenText::OptionsTwitchNote, None, language));
        self.options.set_status_text(
            tree,
            Status::TwitchNote,
            note.as_deref().map(|t| (t, Some(DISABLED))),
        );
    }
}

/// Twitch's host; its pages are on it or on a host under it.
const TWITCH_HOST: &str = "twitch.tv";

/// Whether `url` is an `https` page of [`TWITCH_HOST`].
fn is_twitch_page(url: &str) -> bool {
    eden_web::Url::parse(url).is_ok_and(|page| {
        page.secure
            && !page.websocket
            && page
                .host
                .strip_suffix(TWITCH_HOST)
                .is_some_and(|under| under.is_empty() || under.ends_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::TwitchHost;

    /// `Debug` says whether each token is set and never prints it. Fails
    /// with a derived `Debug`: both tokens appear in clear.
    #[test]
    fn debug_never_prints_the_tokens() {
        let host = TwitchHost {
            token: Some("oauth-token-text".to_owned()),
            refresh: Some("refresh-token-text".to_owned()),
            ..TwitchHost::default()
        };
        let shown = format!("{host:?}");
        assert!(!shown.contains("oauth-token-text"), "{shown}");
        assert!(!shown.contains("refresh-token-text"), "{shown}");
        assert!(shown.contains("token_set: Some(true)"), "{shown}");
    }
}
