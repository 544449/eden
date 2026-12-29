//! The crash hook's text test. The hook itself is a process-global and is not
//! installed by a test; it records `redact`'s output, so this is the test of
//! what it writes.

use super::{HOME_MARK, USER_MARK, redact};

fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

/// A panic message's home folder and user-name path component are taken
/// out, in either case and either separator; a longer name that merely
/// starts with the user's is kept, and text with neither is unchanged.
///
/// Fixture: a Windows home in another case, a unix path naming the user, a
/// path naming `jdoex` (not the user), a plain word `jdoe` (no
/// separator before it).
/// Fails when `redact` returns `text` unchanged, or the boundary check
/// `ends_ok` is always true (`/home/jdoex` becomes `/home/<user>x`).
#[test]
fn the_hook_text_names_neither_the_home_nor_the_user() {
    let env = env(&[("USERPROFILE", r"C:\Users\Jdoe"), ("USERNAME", "jdoe")]);
    let text = r"panicked at c:\users\jdoe\repos\eden\x.rs: open D:\Data\jdoe\f and /home/jdoex/g; jdoe said";
    let out = redact(text, &env);
    assert_eq!(
        out,
        format!(
            r"panicked at {HOME_MARK}\repos\eden\x.rs: open D:\Data\{USER_MARK}\f and /home/jdoex/g; jdoe said"
        )
    );
    assert_eq!(redact("nothing here", &env), "nothing here");
    assert_eq!(
        redact(text, |_: &str| None),
        text,
        "no variables, no change"
    );
}

/// The home folder is found with its backslashes doubled (as `eden.toml`
/// writes it) and with `/`, also when its folder is not named like the user.
/// Catches a home folder left in either spelling.
#[test]
fn the_home_folder_is_hidden_in_each_spelling() {
    let env = env(&[("USERPROFILE", r"C:\Users\Owner01"), ("USERNAME", "jdoe")]);
    let text = r#"container = "C:\\Users\\Owner01\\gw"; dat C:/users/owner01/gw/notes.txt; C:\Users\Owner01\x"#;
    assert_eq!(
        redact(text, &env),
        format!(r#"container = "{HOME_MARK}\\gw"; dat {HOME_MARK}/gw/notes.txt; {HOME_MARK}\x"#)
    );
}
