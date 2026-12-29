#![allow(clippy::assert_is_empty, reason = "test fixtures")]

use super::*;

const ALL: Show = Show {
    messages: true,
    join: true,
    leave: true,
};

/// The bodies, encoded as `UrlEncode` does.
#[test]
fn the_bodies_are_encoded() {
    assert_eq!(url_encode("a b:c*-._~"), "a+b%3Ac*-._%7E");
    assert_eq!(
        device_body(),
        "client_id=8vlivyypw5qmaxtknh44t98h9uun6l&scopes=chat%3Aedit+chat%3Aread"
    );
    assert!(poll_body("d/1").contains("&device_code=d%2F1&grant_type=urn:ietf"));
    assert_eq!(
        refresh_body("r"),
        "client_id=8vlivyypw5qmaxtknh44t98h9uun6l&grant_type=refresh_token&refresh_token=r"
    );
    assert_eq!(
        login("abc"),
        "PASS oauth:abc\r\nUSER unused\r\nNICK unused\r\n"
    );
    assert_eq!(
        login("oauth:abc"),
        "PASS oauth:abc\r\nUSER unused\r\nNICK unused\r\n"
    );
    assert!(!usable_token(TOKEN_PLACEHOLDER) && !usable_token("") && usable_token("x"));
}

/// The sign-in answers.
#[test]
fn the_answers_are_read() {
    let ok = "{\"verification_uri\":\"https://x.example/a\",\"device_code\":\"d\",\"interval\":5}";
    assert_eq!(
        device_auth(ok),
        Ok(DeviceAuth {
            verification_uri: "https://x.example/a".to_owned(),
            device_code: "d".to_owned(),
            interval: 5,
        })
    );
    assert_eq!(
        device_auth("{\"device_code\":\"d\"}"),
        Err(DeviceError::Invalid)
    );
    assert_eq!(device_auth("nope"), Err(DeviceError::Parse));
    let t = token("{\"access_token\":\"a\",\"refresh_token\":\"r\"}").expect("a token");
    assert_eq!(
        (t.access_token.as_str(), t.refresh_token.as_str()),
        ("a", "r")
    );
    let pending = token("{\"error\":\"authorization_pending\"}").expect("an answer");
    assert_eq!(pending.error, "authorization_pending");
    // `Debug` prints no token, code or page. Fails with a derived `Debug`.
    let auth = device_auth(ok).expect("an answer");
    assert_eq!(
        format!("{t:?} {auth:?}"),
        "Token { error: \"\", .. } DeviceAuth { interval: 5, .. }"
    );
}

/// The session: the end of the MOTD joins (the username's channel when
/// none is set); joins, parts and messages become lines; the pings.
#[test]
fn the_replies_become_lines_and_answers() {
    let mut irc = Irc::new("");
    let send = |s: &str| Effect::Send(s.to_owned());
    let chat = |s: &str, t: &str| Effect::Chat(s.to_owned(), t.to_owned());
    let notice = |text, who: &str| Effect::Notice(text, [who.to_owned(), String::new()]);
    assert_eq!(
        irc.handle(":tmi.twitch.tv 376 me :>", ALL),
        [
            send("JOIN #me\r\n"),
            send("CAP REQ :twitch.tv/membership twitch.tv/commands\r\n")
        ]
    );
    assert_eq!(
        irc.handle(":me!me@me.tmi.twitch.tv JOIN #me", ALL),
        [notice(EdenText::Ts3ConnectedButton, "")]
    );
    assert_eq!(
        irc.handle(":a!a@a.tmi.twitch.tv JOIN #me", ALL),
        [notice(EdenText::TwitchJoined, "a")]
    );
    let quiet = Show { join: false, ..ALL };
    assert!(
        irc.handle(":a!a@a.tmi.twitch.tv JOIN #me", quiet)
            .is_empty()
    );
    assert_eq!(
        irc.handle(":a!a@a.tmi.twitch.tv PART #me", ALL),
        [notice(EdenText::TwitchLeft, "a")]
    );
    assert_eq!(
        irc.handle(":a!a@a.tmi.twitch.tv PRIVMSG #me :hi there", ALL),
        [chat("a @ Twitch", "hi there")]
    );
    assert_eq!(
        irc.handle(
            ":a!a@a.tmi.twitch.tv PRIVMSG #me :\u{1}ACTION waves\u{1}",
            ALL
        ),
        [chat("a @ Twitch", "*waves*")]
    );
    let off = Show {
        messages: false,
        ..ALL
    };
    assert!(
        irc.handle(":a!a@a.tmi.twitch.tv PRIVMSG #me :hi", off)
            .is_empty()
    );
    assert_eq!(
        irc.handle("PING :tmi.twitch.tv", ALL),
        [send("PONG tmi.twitch.tv\r\n")]
    );
    assert_eq!(
        irc.handle(":tmi.twitch.tv PONG tmi.twitch.tv :tmi.twitch.tv", ALL),
        [Effect::Pong]
    );
    assert_eq!(
        irc.handle(":tmi.twitch.tv NOTICE * :Login authentication failed", ALL),
        [Effect::AuthFailed]
    );
    assert_eq!(
        irc.handle(":tmi.twitch.tv NOTICE * :Invalid NICK", ALL),
        [Effect::InvalidNick]
    );
    assert_eq!(
        irc.echo("yo", ALL),
        Some(("me @ Twitch".to_owned(), "yo".to_owned()))
    );
}

/// Another channel: "Connected to <channel> as <me>"; the whisper rules.
#[test]
fn another_channel_and_the_whispers() {
    let mut irc = Irc::new("Some_Channel");
    irc.handle(":tmi.twitch.tv 376 me :>", ALL);
    assert_eq!(irc.channel, "some_channel");
    assert_eq!(
        irc.handle(":me!me@me.tmi.twitch.tv JOIN #some_channel", ALL),
        [Effect::Notice(
            EdenText::TwitchConnectedTo,
            ["some_channel".to_owned(), "me".to_owned()]
        )]
    );
    assert_eq!(whisper_content("Twitch", "hi"), Some("hi"));
    assert_eq!(whisper_content("Someone", "hi"), None);
    assert_eq!(whisper_name("a @ Twitch"), Some("Twitch"));
    assert_eq!(whisper_name("a"), None);
    assert_eq!(privmsg("c", "hi"), "PRIVMSG #c :hi\r\n");
    let long = "x".repeat(300);
    assert_eq!(chat_line(&long, None).map(|(_, t)| t.len()), Some(CHAT_MAX));
    assert_eq!(chat_line("", None), None);
}
