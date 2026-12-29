use super::*;

/// The handshake names Eden and carries the key.
#[test]
fn the_handshake_carries_the_key() {
    assert_eq!(
        handshake("k1"),
        "{\"type\":\"auth\",\"payload\":{\"identifier\":\"eden.gw-client\",\"version\":\"1.0.0\",\
         \"name\":\"Eden Teamspeak 5\",\
         \"description\":\"Allows Eden retrieve info from Teamspeak 5\",\"content\":{\"apiKey\":\"k1\"}}}"
    );
}

/// `auth` fills the servers by index, my channel and the current one;
/// the updates follow GWToolbox's handlers.
#[test]
fn the_messages_keep_the_servers() {
    let mut t = Ts5::new();
    let auth = "{\"type\":\"auth\",\"payload\":{\"apiKey\":\"new\",\"currentConnectionId\":1,\
        \"connections\":[{\"properties\":{\"ip\":\"a.example\",\"name\":\"A\",\"port\":9987,\
        \"clientsOnline\":2},\"clientId\":7,\"clientInfos\":[{\"id\":7,\"channelId\":\"3\"}]},\
        {\"properties\":{\"ip\":\"b.example\",\"name\":\"B\",\"port\":9988,\"clientsOnline\":5},\
        \"clientId\":9,\"clientInfos\":[{\"id\":8,\"channelId\":\"1\"},\
        {\"id\":9,\"channelId\":\"4\"}]}]}}";
    assert_eq!(t.apply(auth), Some("new".to_owned()));
    let b = t.current().expect("the current server");
    assert_eq!(
        (b.name.as_str(), b.host.as_str(), b.port.as_str()),
        ("B", "b.example", "9988")
    );
    assert_eq!(
        (b.users, b.client_id.as_str(), b.channel_id.as_str()),
        (5, "9", "4")
    );
    let moved = "{\"type\":\"clientMoved\",\"payload\":{\"connectionId\":1,\"clientId\":9,\
        \"newChannelId\":\"6\"}}";
    assert_eq!(t.apply(moved), None);
    assert_eq!(t.current().map(|s| s.channel_id.as_str()), Some("6"));
    let other = "{\"type\":\"clientMoved\",\"payload\":{\"connectionId\":1,\"clientId\":8,\
        \"newChannelId\":\"2\"}}";
    t.apply(other);
    assert_eq!(t.current().map(|s| s.channel_id.as_str()), Some("6"));
    let props = "{\"type\":\"serverPropertiesUpdated\",\"payload\":{\"connectionId\":1,\
        \"properties\":{\"ip\":\"b.example\",\"name\":\"B2\",\"port\":9988,\"clientsOnline\":6}}}";
    t.apply(props);
    assert_eq!(
        t.current().map(|s| (s.name.as_str(), s.users)),
        Some(("B2", 6))
    );
    let gone = "{\"type\":\"connectStatusChanged\",\"payload\":{\"connectionId\":1,\"status\":0}}";
    t.apply(gone);
    assert_eq!(t.current(), None);
    assert_eq!(t.current, NO_SERVER);
    let back = "{\"type\":\"connectStatusChanged\",\"payload\":{\"connectionId\":0,\"status\":1}}";
    t.apply(back);
    assert_eq!(t.current().map(|s| s.name.as_str()), Some("A"));
    assert_eq!(t.apply("not json"), None);
}
