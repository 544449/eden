use super::{Args, ArgsError, AutoLogin, CharacterName, Mode, parse};
use std::ffi::OsString;

fn argv(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

fn parsed(items: &[&str]) -> Args {
    parse(&argv(items)).expect("command line should parse")
}

fn rejected(items: &[&str]) -> ArgsError {
    parse(&argv(items)).expect_err("command line should be rejected")
}

// --- The minimum valid input --------------------------------------------

#[test]
fn the_empty_command_line_is_valid_and_runs_the_session_machine() {
    let args = parsed(&[]);
    assert_eq!(args.mode(), Mode::Session);
    assert!(args.auto_login().email().is_none());
    assert!(args.auto_login().password().is_none());
    assert!(args.auto_login().character().is_none());
    assert!(!args.auto_login().can_sign_in());
}

// --- The retail grammar ---------------------------------------

#[test]
fn single_dash_long_options_with_the_value_in_the_next_token() {
    let args = parsed(&[
        "-email",
        "player@example.com",
        "-password",
        "hunter2",
        "-character",
        "Devona Of Ascalon",
    ]);
    assert!(args.auto_login().can_sign_in());
    assert!(args.auto_login().character().is_some());
    assert_eq!(args.mode(), Mode::Session);
}

#[test]
fn a_forward_slash_prefix_is_accepted_because_retail_accepts_it() {
    // `L"-/"`, as retail.
    let args = parsed(&["/email", "player@example.com", "/image"]);
    assert!(args.auto_login().email().is_some());
    assert_eq!(args.mode(), Mode::Image);
}

#[test]
fn a_gnu_double_dash_works_because_retail_discards_empty_sub_tokens() {
    // Not a concession to GNU habit: the client discards the second dash too, so
    // `--email` reaches the same lookup as `-email`.
    let args = parsed(&["--email", "player@example.com"]);
    assert!(args.auto_login().email().is_some());
    assert_eq!(parsed(&["--image"]).mode(), Mode::Image);
    // Mixed prefixes in the run, for the same reason.
    assert_eq!(parsed(&["-/image"]).mode(), Mode::Image);
}

#[test]
fn names_fold_case_but_only_ascii() {
    assert!(parsed(&["-EMAIL", "a@b"]).auto_login().email().is_some());
    assert!(parsed(&["-EmAiL", "a@b"]).auto_login().email().is_some());
    assert_eq!(parsed(&["-IMAGE"]).mode(), Mode::Image);
    // Turkish dotless i is not ASCII, so it does not fold to `i`.
    assert!(matches!(
        rejected(&["-ema\u{0131}l", "a@b"]),
        ArgsError::UnknownArgument { .. }
    ));
}

#[test]
fn an_attached_value_after_equals_or_colon() {
    assert!(
        parsed(&["-email=player@example.com"])
            .auto_login()
            .email()
            .is_some()
    );
    assert!(
        parsed(&["-password:hunter2"])
            .auto_login()
            .password()
            .is_some()
    );
}

#[test]
fn only_the_first_separator_splits_so_a_password_may_contain_more() {
    // Nothing observable can assert the stored text -- that is the point of
    // the newtype -- so this asserts the parse succeeds where a naive
    // split-on-every-separator would have produced a different value or an
    // error.
    let args = parsed(&["-password=a=b:c"]);
    assert!(args.auto_login().password().is_some());
}

#[test]
fn the_next_token_is_taken_verbatim_even_when_it_looks_like_a_switch() {
    // Retail's pending-id branch consumes the next token unconditionally.
    let args = parsed(&["-password", "-image"]);
    assert!(args.auto_login().password().is_some());
    assert_eq!(
        args.mode(),
        Mode::Session,
        "-image was the password, not a flag"
    );
}

#[test]
fn a_flag_takes_a_plus_or_minus_suffix() {
    // `L"+-"`; maps '+' to 1 and '-' to 0.
    assert_eq!(parsed(&["-image"]).mode(), Mode::Image);
    assert_eq!(parsed(&["-image+"]).mode(), Mode::Image);
    assert_eq!(parsed(&["-image-"]).mode(), Mode::Session);
}

// --- `-image` combined with the login three -----------------------------

#[test]
fn image_and_the_login_three_together_are_accepted_and_the_credentials_are_kept() {
    // Retail's four options are independent table entries; `-image` does
    // not clear the others, and an `-image` run simply never reaches a
    // session. Eden matches that rather than rejecting the combination,
    // because a launcher that always passes credentials must not break.
    let args = parsed(&[
        "-image",
        "-email",
        "player@example.com",
        "-password",
        "hunter2",
        "-character",
        "Devona",
    ]);
    assert_eq!(args.mode(), Mode::Image);
    assert!(args.auto_login().can_sign_in());
    assert!(args.auto_login().character().is_some());
}

#[test]
fn order_does_not_matter() {
    let args = parsed(&["-password", "hunter2", "-image", "-email", "a@b"]);
    assert_eq!(args.mode(), Mode::Image);
    assert!(args.auto_login().can_sign_in());
}

// --- Malformed and hostile input ----------------------------------------

#[test]
fn a_missing_value_is_an_error_rather_than_a_silent_drop() {
    for opt in ["email", "password", "character"] {
        match rejected(&[&format!("-{opt}")]) {
            ArgsError::MissingValue { name } => assert_eq!(name, opt),
            other => panic!("expected MissingValue for -{opt}, got {other:?}"),
        }
    }
}

#[test]
fn an_empty_value_is_rejected_in_both_forms() {
    assert!(matches!(
        rejected(&["-password", ""]),
        ArgsError::EmptyValue { name: "password" }
    ));
    assert!(matches!(
        rejected(&["-password="]),
        ArgsError::EmptyValue { name: "password" }
    ));
    assert!(matches!(
        rejected(&["-email:"]),
        ArgsError::EmptyValue { name: "email" }
    ));
}

#[test]
fn a_repeated_option_is_an_error_rather_than_last_wins() {
    assert!(matches!(
        rejected(&["-password", "a", "-password", "b"]),
        ArgsError::RepeatedArgument { name: "password" }
    ));
    assert!(matches!(
        rejected(&["-email=a@b", "-email=c@d"]),
        ArgsError::RepeatedArgument { name: "email" }
    ));
    assert!(matches!(
        rejected(&["-character", "a", "-character", "b"]),
        ArgsError::RepeatedArgument { name: "character" }
    ));
    assert!(matches!(
        rejected(&["-image", "-image"]),
        ArgsError::RepeatedArgument { name: "image" }
    ));
    // Including the on/off forms: `-image -image-` is still two.
    assert!(matches!(
        rejected(&["-image", "-image-"]),
        ArgsError::RepeatedArgument { name: "image" }
    ));
}

#[test]
fn a_flag_given_a_value_is_an_error() {
    assert!(matches!(
        rejected(&["-image=1"]),
        ArgsError::UnexpectedValue { name: "image" }
    ));
    assert!(matches!(
        rejected(&["-image:yes"]),
        ArgsError::UnexpectedValue { name: "image" }
    ));
}

#[test]
fn a_suffix_on_a_string_option_is_an_error() {
    assert!(matches!(
        rejected(&["-password+"]),
        ArgsError::UnexpectedSuffix { name: "password" }
    ));
}

#[test]
fn a_bare_positional_is_rejected_and_the_error_carries_no_text() {
    // The commonest route here is a misspelt option, which strands that
    // option's value as a positional. The error must not echo it.
    let err = rejected(&["-passwrod", "hunter2"]);
    // The typo'd *name* is reported, and only the name.
    match err {
        ArgsError::UnknownArgument { ref name } => assert_eq!(name, "passwrod"),
        ref other => panic!("expected UnknownArgument, got {other:?}"),
    }
    assert!(!err.to_string().contains("hunter2"));

    let positional = rejected(&["hunter2"]);
    assert!(matches!(positional, ArgsError::UnexpectedPositional));
    assert!(!positional.to_string().contains("hunter2"));
    assert!(!format!("{positional:?}").contains("hunter2"));
}

#[test]
fn an_unknown_switch_reports_the_name_without_its_attached_value() {
    let err = rejected(&["-passwrod=hunter2"]);
    match err {
        ArgsError::UnknownArgument { ref name } => assert_eq!(name, "passwrod"),
        ref other => panic!("expected UnknownArgument, got {other:?}"),
    }
    assert!(!err.to_string().contains("hunter2"));
    assert!(!format!("{err:?}").contains("hunter2"));
}

#[test]
fn a_lone_dash_or_slash_is_an_unknown_empty_switch() {
    assert!(matches!(
        rejected(&["-"]),
        ArgsError::UnknownArgument { .. }
    ));
    assert!(matches!(
        rejected(&["/"]),
        ArgsError::UnknownArgument { .. }
    ));
}

#[test]
fn an_empty_token_is_a_positional_not_a_switch() {
    assert!(matches!(rejected(&[""]), ArgsError::UnexpectedPositional));
}

#[cfg(windows)]
#[test]
fn a_non_unicode_argument_is_rejected_rather_than_lossily_converted() {
    use std::os::windows::ffi::OsStringExt as _;

    // An unpaired high surrogate: legal in a Windows command line, with no
    // UTF-8 form. Retail stores wchar_t and never notices.
    let lone_surrogate = OsString::from_wide(&[0xd800]);

    let switch_token = vec![lone_surrogate.clone()];
    assert!(matches!(
        parse(&switch_token),
        Err(ArgsError::NotUnicode { name: None })
    ));

    let as_value = vec![OsString::from("-password"), lone_surrogate];
    assert!(matches!(
        parse(&as_value),
        Err(ArgsError::NotUnicode {
            name: Some("password")
        })
    ));
}

#[cfg(unix)]
#[test]
fn a_non_unicode_argument_is_rejected_rather_than_lossily_converted() {
    use std::os::unix::ffi::OsStringExt as _;

    // A bare 0x80 continuation byte: legal in a POSIX argument, not UTF-8.
    let invalid = OsString::from_vec(vec![0x80]);

    let switch_token = vec![invalid.clone()];
    assert!(matches!(
        parse(&switch_token),
        Err(ArgsError::NotUnicode { name: None })
    ));

    let as_value = vec![OsString::from("-password"), invalid];
    assert!(matches!(
        parse(&as_value),
        Err(ArgsError::NotUnicode {
            name: Some("password")
        })
    ));
}

#[test]
fn a_long_value_is_accepted_whole_where_retail_would_truncate() {
    // Retail copies a PARAM_STRING into a wchar_t[0x104] slot, so it
    // truncates at 259 characters. Eden keeps the value; the divergence is
    // in the module docs.
    let long = "a".repeat(4096);
    let args = parsed(&["-password", &long]);
    assert!(args.auto_login().password().is_some());
}

#[test]
fn a_value_that_is_only_separators_still_parses_from_the_next_token() {
    let args = parsed(&["-password", "=:=:"]);
    assert!(args.auto_login().password().is_some());
}

// --- The redaction property ---------------------------------------------

#[test]
fn nothing_the_parser_produces_renders_a_credential() {
    let args = parsed(&[
        "-email",
        "player@example.com",
        "-password",
        "hunter2-not-in-any-log",
        "-character",
        "Devona Of Ascalon",
    ]);

    // The whole point: a `#[derive(Debug)]` struct holding these is safe
    // without its author thinking about it.
    let rendered = format!("{args:?}");
    assert!(!rendered.contains("hunter2-not-in-any-log"));
    assert!(!rendered.contains("player@example.com"));
    assert!(!rendered.contains("Devona"));
    assert!(rendered.contains("[redacted password]"));
    assert!(rendered.contains("[redacted login name]"));
    assert!(rendered.contains("[redacted character name]"));
}

#[test]
fn the_character_name_redacts_like_every_other_personal_field() {
    let name = CharacterName::new("Devona Of Ascalon".to_owned());
    assert_eq!(format!("{name:?}"), "[redacted character name]");
    assert_eq!(name.to_string(), "[redacted]");
}

/// The `CtoA 56` copy leaves the select's value in place, and both
/// read back the same synthetic name through their own read-outs.
#[test]
fn the_login_character_is_a_copy_the_select_still_takes() {
    let mut args = parsed(&["-character", "Qz Login Pick"]);
    let login = args.login_character().expect("a copy");
    assert_eq!(login.as_str_for_login_message(), "Qz Login Pick");
    assert_eq!(format!("{login:?}"), "[redacted character name]");
    let select = args.take_character().expect("still there");
    assert!(select.matches_typed(&units("Qz Login Pick")));
    assert!(args.login_character().is_none());
    assert!(parsed(&[]).login_character().is_none());
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The typed-name guard's cases, synthetic names only.
#[test]
fn matches_typed_compares_after_the_clients_fixup() {
    let name = CharacterName::new("Ab Cd".to_owned());
    assert!(
        name.matches_typed(&units(" ab   CD")),
        "fixed up, then equal"
    );
    assert!(name.matches_typed(&units("Ab Cd")));
    assert!(!name.matches_typed(&units("AbCd")), "a missing space");
    assert!(!name.matches_typed(&units("Ab Cde")));
    assert!(!name.matches_typed(&[]));
    // The status is ignored: a one-letter name still compares.
    assert!(CharacterName::new("Q".to_owned()).matches_typed(&units(" q ")));
    // The stored name is not fixed up: only the typed side is.
    assert!(!CharacterName::new("ab cd".to_owned()).matches_typed(&units("ab cd")));
}

/// The client's string compare order, synthetic names only: ordinal UTF-16 units, so
/// case-sensitive (`Z` 0x5a before `b` 0x62), accented Latin-1 after
/// `z`, a prefix first, and `𝒜` (U+1D49C, units from `0xd835`) before
/// `Ａ` (U+FF21), which UTF-8 or `char` order would reverse.
#[test]
fn sorts_at_or_before_is_the_clients_ordinal_utf16_order() {
    let name = |s: &str| CharacterName::new(s.to_owned());
    let ascending = [
        "Syn",
        "Syn B",
        "Syn Z",
        "Syn b",
        "Syn z",
        "Syn \u{c9}",
        "Syn \u{1d49c}",
        "Syn \u{ff21}",
    ];
    for (i, a) in ascending.iter().enumerate() {
        for (j, b) in ascending.iter().enumerate() {
            assert_eq!(name(a).sorts_at_or_before(&name(b)), i <= j, "{i} vs {j}");
        }
    }
}

#[test]
fn an_empty_auto_login_debugs_without_panicking() {
    let empty = AutoLogin::default();
    assert!(!empty.can_sign_in());
    let _ = format!("{empty:?}");
}

/// `-portal`'s value is kept as typed, case-insensitive name, either prefix; a
/// second one is refused, a missing value is refused, and it is no credential
/// (the auto-login stays empty). Fails when `-portal` is left unknown.
#[test]
fn portal_takes_a_host_once() {
    let args = parsed(&["-portal", "portal.invalid"]);
    assert_eq!(args.portal(), Some("portal.invalid"));
    assert!(!args.auto_login().can_sign_in());
    assert_eq!(
        parsed(&["/PORTAL", "127.0.0.1"]).portal(),
        Some("127.0.0.1")
    );
    assert_eq!(parsed(&[]).portal(), None);
    assert!(matches!(
        rejected(&["-portal", "a.invalid", "-portal", "b.invalid"]),
        ArgsError::RepeatedArgument { name: "portal" }
    ));
    assert!(parse(&argv(&["-portal"])).is_err(), "a value is required");
}

/// `-password` moves out once for the auto sign-in;
/// the e-mail stays for the login screen's preset.
#[test]
fn the_password_moves_out_once() {
    let mut args = parsed(&["-email", "qz@example.invalid", "-password", "pw"]);
    let password = args.take_password().expect("given");
    assert_eq!(format!("{password:?}"), "[redacted password]");
    assert!(args.take_password().is_none());
    assert!(args.auto_login().email().is_some());
    assert!(!args.auto_login().can_sign_in());
    assert!(parsed(&[]).take_password().is_none());
}
