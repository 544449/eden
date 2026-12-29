//! GWToolbox's compiled-out Market selling path in the world
//! (`eden_client::web_feeds::market::shop`). The shop is off until the
//! player opens My Shop.
//!
//! - **The certification whisper** (`OnShopCertificationSecret`): each
//!   `uuid|secret` goes to [`AUTH_NAME`] as a chat whisper (the existing
//!   chat send, `WorldRequest::Chat`). For [`AUTH_ECHO_HIDE_MS`] after it,
//!   a system text naming that player is hidden (`BlockMessageForMs`).
//! - **Shop errors** (`OnShopError`): `[Market] <text>` as a local warning
//!   line, never sent.
//!
//! The secret, the uuid and the shop's contents are never logged.

use std::time::{Duration, Instant};

use eden_client::chat::CommType;
use eden_client::chat::system_text::SystemText;
use eden_client::web_feeds::market::shop::{AUTH_ECHO_HIDE_MS, AUTH_NAME, mentions_auth};

use super::super::WorldUi;

impl WorldUi {
    /// After a market frame: the certification whispers sent (their echo
    /// hidden from `now`) and the shop's warnings written.
    pub(super) fn market_shop_sends(&mut self, now: Instant) {
        let Some((whispers, warnings)) = self
            .web_feeds
            .with_market(|d| (d.state.take_auth_whispers(), d.state.take_warnings()))
        else {
            return;
        };
        self.market_shop_apply(whispers, warnings, now);
    }

    fn market_shop_apply(&mut self, whispers: Vec<String>, warnings: Vec<String>, now: Instant) {
        let to: Vec<u16> = AUTH_NAME.encode_utf16().collect();
        for line in whispers {
            tracing::info!("market shop: certification whisper sent");
            self.hud.market_window.auth_echo_until =
                now.checked_add(Duration::from_millis(u64::from(AUTH_ECHO_HIDE_MS)));
            let text: Vec<u16> = line.encode_utf16().collect();
            self.requests.push(super::super::WorldRequest::Chat {
                agent: 0,
                text: super::super::offline_whisper::whisper_text(&to, &text),
            });
        }
        for warning in warnings {
            self.chat.system_text(CommType::Warning.wire(), &warning);
        }
    }

    /// `IsSuppressedMessage`: `true` (hide it) when `t` names the auth
    /// player within the hide time.
    pub(in crate::world_ui) fn market_auth_echo(&mut self, t: &SystemText) -> bool {
        self.market_auth_echo_at(t, Instant::now())
    }

    fn market_auth_echo_at(&mut self, t: &SystemText, now: Instant) -> bool {
        let until = &mut self.hud.market_window.auth_echo_until;
        if until.is_some_and(|u| now > u) {
            *until = None;
        }
        until.is_some() && (mentions_auth(&t.str1) || mentions_auth(&t.str2))
    }
}

#[cfg(test)]
mod tests {
    use eden_client::chat::system_text::{self, SystemText};

    use super::super::super::{WorldRequest, WorldUi};
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn echo(to: &str) -> SystemText {
        SystemText {
            reason: system_text::WHISPER_SENT,
            value: 0,
            str1: u(to),
            str2: u("u-1|s3"),
        }
    }

    /// Catches the secret not whispered to the auth player as `uuid|secret`,
    /// its echo shown, another player's echo hidden, the hiding lasting past
    /// 500 ms, or a shop error not written.
    #[test]
    fn the_certification_whisper_goes_out_and_its_echo_is_hidden() {
        let mut ui = WorldUi::default();
        let now = Instant::now();
        assert!(
            !ui.market_auth_echo_at(&echo(AUTH_NAME), now),
            "nothing sent yet"
        );
        ui.market_shop_apply(
            vec!["u-1|s3".to_owned()],
            vec!["[Market] Full".to_owned()],
            now,
        );
        let sent: Vec<&Vec<u16>> = ui
            .requests
            .iter()
            .filter_map(|r| match r {
                WorldRequest::Chat { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        let mut want = vec![eden_client::chat::channel::designator::WHISPER];
        want.extend(u("Gwmarket Auth,u-1|s3"));
        assert_eq!(sent, [&want]);
        let soon = now + Duration::from_millis(400);
        assert!(ui.market_auth_echo_at(&echo(AUTH_NAME), soon));
        assert!(!ui.market_auth_echo_at(&echo("Synthetic Friend"), soon));
        let late = now + Duration::from_millis(501);
        assert!(
            !ui.market_auth_echo_at(&echo(AUTH_NAME), late),
            "500 ms only"
        );
        assert_eq!(ui.chat.queued(), 1, "the warning line");
    }
}
