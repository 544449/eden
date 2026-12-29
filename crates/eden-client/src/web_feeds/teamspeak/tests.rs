use super::*;

/// `PollSocket`: an error chunk ends the answer; the content is the chunks
/// before it.
#[test]
fn an_error_chunk_ends_the_answer() {
    let chunks = vec![
        b"clid=1 cid=2\n\r".to_vec(),
        b"error id=0 msg=ok\n\r".to_vec(),
    ];
    let a = answer(&chunks).expect("an answer");
    // OURS: the line ends trimmed, so `whoami` reads it.
    assert_eq!(a.content, "clid=1 cid=2");
    assert_eq!(whoami(&a.content), Some(("1".to_owned(), "2".to_owned())));
    assert_eq!(a.error_id, "0");
    assert_eq!(a.error_text, "ok");
    assert!(is_error_chunk(b"error id=256 msg=command\\snot\\sfound"));
    assert!(!is_error_chunk(b"clid=1 cid=2"));
    assert_eq!(answer(&[]), None);
}

/// `GetServerInfoBlocking`'s readings, as GWToolbox splits them.
#[test]
fn the_server_is_read_from_its_answers() {
    assert_eq!(
        connect_info("ip=ts.example port=9987"),
        Some(("ts.example".to_owned(), "9987".to_owned()))
    );
    assert_eq!(connect_info("ip=ts.example port=x"), None);
    assert_eq!(connect_info("ip= port=9987"), None);
    assert_eq!(
        whoami("clid=5 cid=12"),
        Some(("5".to_owned(), "12".to_owned()))
    );
    assert_eq!(whoami("clid=5 cid=a"), None);
    assert_eq!(
        server_name("virtualserver_name=My\\sServer"),
        Some("My Server".to_owned())
    );
    assert_eq!(server_name("virtualserver_name=a\nb"), None);
    assert_eq!(server_name("virtualserver_name="), None);
    assert_eq!(user_count("clid=1 cid=1|clid=2 cid=1|clid=3 cid=4"), 3);
    assert_eq!(auth_request("K-1"), "auth apikey=K-1\r\n");
}

/// The invite request and its answer; the party lines, cut at 119 units.
#[test]
fn the_invite_and_the_chat_lines_follow_gwtoolbox() {
    let server = Server {
        client_id: "5".to_owned(),
        channel_id: "12".to_owned(),
        name: "My \"Server\"".to_owned(),
        host: "ts.example".to_owned(),
        port: "9987".to_owned(),
        users: 3,
    };
    assert_eq!(
        invite_body(&server),
        "{\"address\":\"ts.example:9987\",\"name\":\"My \\\"Server\\\"\",\"password\":\"\",\
         \"channel_id\":\"12\",\"channel_name\":\"12\",\"expires_in_days\":1}"
    );
    assert_eq!(
        invite_link("{\"id\":\"abc\"}"),
        Ok("https://tmspk.gg/abc".to_owned())
    );
    assert_eq!(invite_link("{\"id\":\"\"}"), Err(3));
    assert_eq!(invite_link("not json"), Err(2));
    let [a, b] = chat_lines(&server);
    assert_eq!(a, "My \"Server\" (3 users)");
    assert_eq!(
        b,
        "TS3: [https://invite.teamspeak.com/ts.example/?port=9987;xx]"
    );
    assert_eq!(
        invite_line("https://tmspk.gg/abc"),
        "TS5: [https://tmspk.gg/abc;xx]"
    );
    assert_eq!(cut(&"x".repeat(200)).len(), LINE_MAX);
}
