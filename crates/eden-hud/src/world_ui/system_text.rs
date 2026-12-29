//! `AtoC 13` system texts into the chat (`eden_client::chat::system_text`),
//! with GWToolbox's friend alias on the outgoing whisper's echo
//! (`FriendListWindow.cpp:452`–`:454`: `OUTGOING_WHISPER` →
//! `AddFriendAliasToMessage`, as for the incoming `0x66d`). The game server's
//! `StoC 14` texts take the same path.

use eden_client::chat::system_text::{self, Effect, SystemText};
use eden_client::chat::{ChatUnits, Incoming, Sender};
use eden_client::friends::FriendTable;

/// The game server's texts kept until the next `pump_system_texts` (the
/// oldest dropped past it, as the shell's `AtoC 13` queue).
pub(super) const MAX_GAME_TEXTS: usize = 64;

impl super::WorldUi {
    /// `StoC 14 SendText` from the item feed, kept for
    /// `pump_system_texts`: the client shows it as it shows `AtoC 13`.
    pub(super) fn system_text_item(&mut self, m: &eden_link::game::ItemMessage) {
        let eden_link::game::ItemMessage::SystemText(t) = m else {
            return;
        };
        if self.game_texts.len() >= MAX_GAME_TEXTS {
            self.game_texts.remove(0);
        }
        self.game_texts.push(SystemText {
            reason: t.reason,
            value: t.value,
            str1: t.str1.0.clone(),
            str2: t.str2.0.clone(),
        });
    }

    /// The texts' effects in order: each line on chat channel 10, each
    /// reply name to the chat's edit. The account login (reason `0x7b`) and the
    /// broadcast (`0xe7`) are not built: logged, nothing sent. The account
    /// server's texts (`texts`, `AtoC 13`) first, then the game server's (`StoC
    /// 14`).
    pub fn pump_system_texts(&mut self, texts: Vec<SystemText>, table: &FriendTable) {
        let game = std::mem::take(&mut self.game_texts);
        for t in texts.into_iter().chain(game) {
            // The shop's auth whisper's echo is hidden; "not online" may be
            // held back.
            if self.market_auth_echo(&t) || self.offline_whisper_text(&t, table) {
                continue;
            }
            for effect in self.system_text_effects(&t, table) {
                match effect {
                    Effect::Line(line) => self.chat.push_incoming(Incoming {
                        // "Redirect outgoing whispers to whisper
                        // channel" (`chat_redirect`).
                        channel: eden_client::qol::chat_redirect::whisper_echo_channel(
                            system_text::LINE_CHANNEL,
                            &line,
                            self.chat_redirects().whisper_echo_to_whisper,
                        ),
                        sender: Sender::System,
                        text: ChatUnits::from_wire(
                            eden_client::guild_window::strip_final(&line).to_vec(),
                        ),
                    }),
                    Effect::ReplyName(name) => self.chat.push_reply_name(&name),
                    Effect::Relogin => tracing::info!(
                        reason = t.reason,
                        "system text: the client re-logs in here (not built)"
                    ),
                    Effect::Broadcast => {
                        tracing::debug!(reason = t.reason, "system text: broadcast (not built)");
                    }
                }
            }
        }
    }

    /// A system text's effects, the whisper echo's line through the friend
    /// alias (`friend_alias_line`, its recipient `str1`).
    pub(super) fn system_text_effects(
        &mut self,
        t: &SystemText,
        table: &FriendTable,
    ) -> Vec<Effect> {
        system_text::effects(t)
            .into_iter()
            .map(|effect| match effect {
                Effect::Line(line) if system_text::is_whisper_echo(&line) => {
                    Effect::Line(self.friend_alias_line(&t.str1, table, line))
                }
                other => other,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use eden_client::chat::system_text::{Effect, SystemText, is_whisper_echo};
    use eden_client::friend_alias::mode;
    use eden_client::friends::{FriendTable, category, status};
    use eden_client::options::{EdenPref, PrefId};

    use super::super::WorldUi;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn lines(effects: &[Effect]) -> Vec<String> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Line(l) => Some(String::from_utf16_lossy(l)),
                _ => None,
            })
            .collect()
    }

    /// The sent whisper's echo shows the recipient's alias only with the
    /// option on (GWToolbox's NONE by default); the `0x76` notice before it
    /// and any other reason's line never change. Catches the alias missing from
    /// the echo, applied while off, or applied to a line that is not the echo.
    #[test]
    fn the_whisper_echo_shows_the_alias_only_when_asked() {
        let mut ui = WorldUi::default();
        let mut table = FriendTable::default();
        let _ = table.add(
            category::FRIEND,
            status::ONLINE,
            [3; 16],
            &units("Mimi"),
            &units("Mia Stone"),
        );
        let text = |reason| SystemText {
            reason,
            value: 0,
            str1: units("Mia Stone"),
            str2: units("hello"),
        };
        let plain = ui.system_text_effects(&text(2), &table);
        assert_eq!(plain, eden_client::chat::system_text::effects(&text(2)));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FriendAliasWhisper), mode::APPEND);
        let shown = lines(&ui.system_text_effects(&text(2), &table));
        assert_eq!(shown.len(), 1);
        assert!(shown[0].contains("Mia Stone (Mimi)"), "{}", shown[0]);
        let notice = ui.system_text_effects(&text(0x76), &table);
        let Effect::Line(first) = &notice[0] else {
            panic!("the notice first")
        };
        assert!(!is_whisper_echo(first));
        let notice = lines(&notice);
        assert!(!notice[0].contains("Mimi") && notice[1].contains("Mia Stone (Mimi)"));
        let other = lines(&ui.system_text_effects(&text(0x1c), &table));
        assert!(!other[0].contains("Mimi"), "{}", other[0]);
    }

    /// Through the chat: the echo and a refusal land on chat channel 10,
    /// `0x7b` prints nothing, and the echo's recipient becomes the reply
    /// name. Catches a text not reaching the chat, a line on another channel, a
    /// `0x7b` line, or the reply name not kept.
    #[test]
    fn system_texts_land_on_the_notice_channel_with_the_reply_name() {
        use eden_client::chat::CommType;
        use eden_client::ui_forms::UiForms;
        use eden_client::ui_strings::StringService;
        use eden_ui::game::strings::Strings;

        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.chat.open(
            &mut tree,
            &UiForms::parse(eden_ui::game::test_support::CHAT_FORMS.as_bytes()).expect("forms"),
        );
        let text = |reason| SystemText {
            reason,
            value: 0,
            str1: units("Mia Stone"),
            str2: units("hello"),
        };
        ui.pump_system_texts(
            vec![text(2), text(0x7b), text(0x1c)],
            &FriendTable::default(),
        );
        let mut service = StringService::unavailable();
        let mut strings = Strings::default();
        let mut sinks = eden_feeds::chat_feed::Sinks {
            service: &mut service,
            strings: &mut strings,
        };
        ui.chat.pump(&mut tree, &mut sinks);
        let comms: Vec<CommType> = ui.chat.model().lines().map(|l| l.comm).collect();
        assert_eq!(comms, [CommType::Global, CommType::Global]);
        // "Redirect outgoing whispers to whisper channel" moves the
        // echo (only) to the whisper channel. Fails when the switch is not read
        // at the line.
        ui.options.set_pref(
            eden_client::options::PrefId::Eden(
                eden_client::options::EdenPref::WhisperEchoToWhisper,
            ),
            1,
        );
        ui.pump_system_texts(
            vec![text(2), text(0x7b), text(0x1c)],
            &FriendTable::default(),
        );
        let mut sinks = eden_feeds::chat_feed::Sinks {
            service: &mut service,
            strings: &mut strings,
        };
        ui.chat.pump(&mut tree, &mut sinks);
        let comms: Vec<CommType> = ui.chat.model().lines().map(|l| l.comm).collect();
        assert_eq!(
            comms.iter().filter(|&&c| c == CommType::Whisper).count(),
            1,
            "{comms:?}"
        );
        let window = ui.chat.window().expect("open");
        assert_eq!(
            window.whispers().most_recent(),
            Some(units("Mia Stone").as_slice())
        );
    }

    /// A game server's `StoC 14` from the item feed
    /// takes `AtoC 13`'s path at the next pump: its line on chat channel 10,
    /// its whisper echo's reply name; the queue is bounded and drained once.
    /// Catches `14` never reaching the chat, or replayed.
    #[test]
    fn a_game_server_text_takes_the_account_texts_path() {
        use eden_client::chat::CommType;
        use eden_client::ui_forms::UiForms;
        use eden_client::ui_strings::StringService;
        use eden_link::game::{ChatText, ItemMessage};
        use eden_ui::game::strings::Strings;

        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut ui = WorldUi::default();
        ui.chat.open(
            &mut tree,
            &UiForms::parse(eden_ui::game::test_support::CHAT_FORMS.as_bytes()).expect("forms"),
        );
        let game = |reason| {
            ItemMessage::SystemText(eden_network::game::typed::SystemText::new(
                reason,
                0,
                ChatText(units("Mia Stone")),
                ChatText(units("hello")),
            ))
        };
        for _ in 0..=super::MAX_GAME_TEXTS {
            ui.system_text_item(&game(0x1c));
        }
        assert_eq!(ui.game_texts.len(), super::MAX_GAME_TEXTS, "bounded");
        ui.game_texts.clear();
        ui.system_text_item(&game(2));
        ui.pump_system_texts(Vec::new(), &FriendTable::default());
        ui.pump_system_texts(Vec::new(), &FriendTable::default());
        let mut service = StringService::unavailable();
        let mut strings = Strings::default();
        let mut sinks = eden_feeds::chat_feed::Sinks {
            service: &mut service,
            strings: &mut strings,
        };
        ui.chat.pump(&mut tree, &mut sinks);
        let comms: Vec<CommType> = ui.chat.model().lines().map(|l| l.comm).collect();
        assert_eq!(comms, [CommType::Global], "one line, once");
        let window = ui.chat.window().expect("open");
        assert_eq!(
            window.whispers().most_recent(),
            Some(units("Mia Stone").as_slice())
        );
    }
}
