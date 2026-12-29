use super::*;

/// An emailed code (`AuthType` 4) has its own text; the authenticator and every
/// other method the generic one. Fails when the test on 4 is dropped.
#[test]
fn the_method_picks_the_prompt_text() {
    use eden_portal::AuthType as A;
    assert_eq!(method_text(auth_type_value(A::Email)), text::METHOD_EMAIL);
    for m in [A::Totp, A::Sms, A::Smartphone, A::Vasco] {
        assert_eq!(method_text(auth_type_value(m)), text::METHOD_OTHER, "{m:?}");
    }
}
