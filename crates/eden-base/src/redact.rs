//! The user's home folder and name taken out of a text before it is kept.

/// The variables that name the user's home folder.
const HOME_VARS: [&str; 2] = ["USERPROFILE", "HOME"];
/// The variables that name the user.
const USER_VARS: [&str; 2] = ["USERNAME", "USER"];
/// What a home folder becomes.
pub const HOME_MARK: &str = "<home>";
/// What a user-name path component becomes.
pub const USER_MARK: &str = "<user>";

/// `text` with the user's home folder (with single or doubled backslashes,
/// or `/`) replaced by [`HOME_MARK`] and the
/// user's name, where it is a path component, by [`USER_MARK`]
/// ASCII case is ignored, as Windows paths ignore
/// it. A value shorter than 3 (home) or 2 (name) characters is not
/// searched for.
pub fn redact(text: &str, env: impl Fn(&str) -> Option<String>) -> String {
    let mut out = text.to_owned();
    for var in HOME_VARS {
        if let Some(home) = env(var).filter(|h| h.chars().count() >= 3) {
            // As written, with its backslashes doubled (a TOML string) and
            // with `/` for them.
            for spelling in [home.replace('\\', "\\\\"), home.replace('\\', "/"), home] {
                out = replace_ascii_ci(&out, &spelling, HOME_MARK, |_| true);
            }
        }
    }
    for var in USER_VARS {
        let Some(name) = env(var).filter(|n| n.chars().count() >= 2) else {
            continue;
        };
        for sep in ['\\', '/'] {
            let needle = format!("{sep}{name}");
            let with = format!("{sep}{USER_MARK}");
            out = replace_ascii_ci(&out, &needle, &with, |rest| {
                rest.chars()
                    .next()
                    .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
            });
        }
    }
    out
}

/// Every ASCII-case-insensitive occurrence of `needle` in `text` whose
/// remainder satisfies `ends_ok`, replaced by `with`. ASCII lower-casing
/// keeps every byte offset, so the offsets found in the lowered copy are
/// the original's.
fn replace_ascii_ci(
    text: &str,
    needle: &str,
    with: &str,
    ends_ok: impl Fn(&str) -> bool,
) -> String {
    let lowered = text.to_ascii_lowercase();
    let needle_lowered = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lowered
        .get(at..)
        .and_then(|rest| rest.find(&needle_lowered))
    {
        let start = at.saturating_add(found);
        let end = start.saturating_add(needle_lowered.len());
        let (Some(before), Some(matched), Some(rest)) =
            (text.get(at..start), text.get(start..end), text.get(end..))
        else {
            break;
        };
        out.push_str(before);
        out.push_str(if ends_ok(rest) { with } else { matched });
        at = end;
    }
    out.push_str(text.get(at..).unwrap_or(""));
    out
}

#[cfg(test)]
mod tests;
