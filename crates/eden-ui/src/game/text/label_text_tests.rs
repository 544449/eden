use super::*;

#[test]
fn a_pending_client_label_draws_nothing_and_asks_once() {
    let mut res = crate::game::test_support::resources();
    let authored = LabelText::from(RichText::plain("x"));
    let (now, generation) = authored.resolve(&mut res).expect("authored draws");
    assert_eq!((now.rich().runs.len(), generation), (1, 0));
    let client = LabelText::client(0x217);
    assert!(client.resolve(&mut res).is_none(), "pending: nothing");
    assert!(client.resolve(&mut res).is_none());
    assert!(client.authored().is_none());
    assert_eq!(
        res.strings().drain_requests(),
        vec![StringKey::Id(0x217)],
        "asked for once"
    );
}
