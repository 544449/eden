//! GWToolbox's whisper redirect and its
//! "Temporarily add offline players you whisper as friends"
//! (`EdenFriendsAddOfflineWhispered`) on the world UI. The rules are
//! `eden_client::qol::offline_whisper`'s; here they meet the chat's sends,
//! the system texts and the friend table:
//!
//! - a whisper the player sends ([`super::WorldUi::offline_whisper_sent`]);
//! - the system texts: the whisper echo clears it, "not online" may be held
//!   back ([`super::WorldUi::offline_whisper_text`]);
//! - each friend pump: a refused add's notice (taken from the friends
//!   window, as GWToolbox blocks its line), the added friend's record, the
//!   timeout ([`super::WorldUi::offline_whisper_friends`]).
//!
//! The adds and removals go out as the friends window's requests
//! (`WorldRequest::Friend`), the redirected whisper as a chat send.
//!
//! Eden-original glue; the rules are `eden_client::qol::offline_whisper`'s.

use std::time::Instant;

use eden_client::chat::system_text::{self, SystemText};
use eden_client::friends::{FriendNotice, FriendRequest, FriendTable, category};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::offline_whisper::{Action, NOT_ONLINE, OfflineWhisper};

/// The rules' state and their clock.
#[derive(Debug, Default)]
pub(crate) struct OfflineWhisperHost {
    rules: OfflineWhisper,
    start: Option<Instant>,
}

impl OfflineWhisperHost {
    fn now_ms(&mut self) -> u64 {
        let start = *self.start.get_or_insert_with(Instant::now);
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// `"name,text` (a whisper's chat text, as `compose` builds it) split.
fn whisper_parts(text: &[u16]) -> Option<(&[u16], &[u16])> {
    let (&first, rest) = text.split_first()?;
    if first != eden_client::chat::channel::designator::WHISPER {
        return None;
    }
    let comma = rest.iter().position(|&u| u == u16::from(b','))?;
    Some((rest.get(..comma)?, rest.get(comma.saturating_add(1)..)?))
}

/// A whisper's chat text to `to`.
pub(crate) fn whisper_text(to: &[u16], text: &[u16]) -> Vec<u16> {
    let mut out = vec![eden_client::chat::channel::designator::WHISPER];
    out.extend_from_slice(to);
    out.push(u16::from(b','));
    out.extend_from_slice(text);
    out
}

impl super::WorldUi {
    /// The player's chat send `text`: a whisper becomes the pending one.
    pub(super) fn offline_whisper_sent(&mut self, text: &[u16]) {
        if let Some((name, message)) = whisper_parts(text) {
            self.offline_whisper.rules.sent(name, message);
        }
    }

    /// A system text before its lines: `true` when "not online" is held
    /// back (its whisper redirected, or its recipient being added).
    pub(super) fn offline_whisper_text(&mut self, t: &SystemText, table: &FriendTable) -> bool {
        if matches!(
            t.reason,
            system_text::WHISPER_SENT | system_text::WHISPER_NOTICE
        ) {
            self.offline_whisper.rules.echoed();
            return false;
        }
        if t.reason != NOT_ONLINE {
            return false;
        }
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::FriendsAddOfflineWhispered))
            != 0;
        let now = self.offline_whisper.now_ms();
        let mut out = Vec::new();
        let held = self
            .offline_whisper
            .rules
            .not_online(&t.str1, on, table, now, &mut out);
        self.offline_whisper_apply(out);
        held
    }

    /// Each friend pump: a refused add of the pending recipient taken out
    /// of `notices` (its line is the "not online" one), the added friend's
    /// record, the timeout.
    pub(super) fn offline_whisper_friends(
        &mut self,
        table: &FriendTable,
        notices: &mut Vec<FriendNotice>,
    ) {
        let mut out = Vec::new();
        let before = notices.len();
        let rules = &mut self.offline_whisper.rules;
        notices.retain(|n| {
            !matches!(n, FriendNotice::AddFailed { friend_name, .. } if rules.pending_name() == Some(friend_name.as_slice()))
        });
        if notices.len() != before {
            rules.add_failed(&mut out);
        }
        let now = self.offline_whisper.now_ms();
        self.offline_whisper.rules.update(table, now, &mut out);
        self.offline_whisper_apply(out);
    }

    fn offline_whisper_apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::AddFriend(name) => {
                    self.requests
                        .push(super::WorldRequest::Friend(FriendRequest::Add {
                            character_name: name.clone(),
                            friend_name: name,
                            category: category::FRIEND,
                        }));
                }
                Action::RemoveFriend(id) => {
                    self.requests
                        .push(super::WorldRequest::Friend(FriendRequest::Remove(id)));
                }
                Action::Resend { to, text } => self.requests.push(super::WorldRequest::Chat {
                    agent: 0,
                    text: whisper_text(&to, &text),
                }),
                Action::NotOnline(name) => {
                    if let Some(line) = eden_client::friends::error_line(NOT_ONLINE, &name) {
                        self.chat.system_line(
                            system_text::LINE_CHANNEL,
                            eden_client::guild_window::strip_final(&line).to_vec(),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::chat::system_text::SystemText;
    use eden_client::friends::{FriendNotice, FriendRequest, FriendTable};
    use eden_client::options::{EdenPref, PrefId};

    use super::super::{WorldRequest, WorldUi};
    use super::{whisper_parts, whisper_text};

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// The whisper text splits and joins as `compose` builds it.
    #[test]
    fn a_whisper_text_splits_at_the_first_comma() {
        let t = whisper_text(&u("Qz A"), &u("hi, there"));
        assert_eq!(
            whisper_parts(&t),
            Some((&u("Qz A")[..], &u("hi, there")[..]))
        );
        assert_eq!(whisper_parts(&u("!all")), None);
    }

    /// On by default. With the switch on, a whisper to an offline non-friend: "not
    /// online" held back and the recipient added; a refused add: its notice
    /// taken from the friends window and a "not online" line instead. Off:
    /// the line passes. Fails when the switch is not read.
    #[test]
    fn a_not_online_whisper_adds_the_recipient_with_the_switch() {
        let mut ui = WorldUi::default();
        let table = FriendTable::new();
        let not_online = SystemText {
            reason: super::NOT_ONLINE,
            value: 0,
            str1: u("Qz Alt"),
            str2: Vec::new(),
        };
        assert_ne!(
            ui.options
                .pref(PrefId::Eden(EdenPref::FriendsAddOfflineWhispered)),
            0,
            "on by default (GWToolbox's default)"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FriendsAddOfflineWhispered), 0);
        ui.offline_whisper_sent(&whisper_text(&u("Qz Alt"), &u("hi")));
        assert!(!ui.offline_whisper_text(&not_online, &table), "off");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FriendsAddOfflineWhispered), 1);
        assert!(ui.offline_whisper_text(&not_online, &table));
        assert!(matches!(
            ui.requests.last(),
            Some(WorldRequest::Friend(FriendRequest::Add { friend_name, .. })) if *friend_name == u("Qz Alt")
        ));
        let mut notices = vec![FriendNotice::AddFailed {
            error: 0x24,
            friend_name: u("Qz Alt"),
        }];
        ui.offline_whisper_friends(&table, &mut notices);
        assert!(notices.is_empty(), "taken from the friends window");
    }
}
