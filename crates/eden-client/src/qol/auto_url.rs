//! GWToolbox's "Automatically change urls into
//! build templates." (`ChatSettings.cpp` 599, `auto_url`, default on;
//! `OnSendChat` 207-285, `d67747b9b`): an outgoing guild, alliance, trade,
//! party or whisper line has each bare `http://` / `https://` URL turned
//! into a `[url;url]` template link, and a `[url;code]` link whose name is
//! a URL and whose code is not loses the code (`[url;url]`). A line past
//! 121 units after the change goes out unchanged.
//!
//! Source: transcribed from GWToolbox++ `ChatSettings.cpp` /
//! `TextUtils::IsUrl` (`d67747b9b`).

use crate::chat::channel::designator;

/// The longest composed line the change may make (`full_msg.length > 121`).
pub const MAX_UNITS: usize = 121;

const HTTP: &[u16] = &[0x68, 0x74, 0x74, 0x70, 0x3a, 0x2f, 0x2f];
const HTTPS: &[u16] = &[0x68, 0x74, 0x74, 0x70, 0x73, 0x3a, 0x2f, 0x2f];

/// `TextUtils::IsUrl`: starts with `http://` or `https://`.
fn is_url(s: &[u16]) -> bool {
    s.starts_with(HTTP) || s.starts_with(HTTPS)
}

/// A URL's end: the first space, tab, line break or `]` (`find_first_of(L"
/// \t\n\v\f\r]")`).
fn url_end(s: &[u16]) -> usize {
    s.iter()
        .position(|&c| matches!(c, 0x20 | 0x09 | 0x0a | 0x0b | 0x0c | 0x0d | 0x5d))
        .unwrap_or(s.len())
}

/// `[a;a]`.
fn link(out: &mut Vec<u16>, name: &[u16]) {
    out.push(0x5b);
    out.extend_from_slice(name);
    out.push(0x3b);
    out.extend_from_slice(name);
    out.push(0x5d);
}

/// The composed line `text` (designator first, as `compose` makes it) with
/// its URLs as template links, or `None` when nothing changed, the channel
/// is not one GWToolbox rewrites, or the result is over [`MAX_UNITS`].
#[must_use]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "indices found inside `msg` by the scan"
)]
pub fn rewrite(text: &[u16]) -> Option<Vec<u16>> {
    let (&first, rest) = text.split_first()?;
    let start = match first {
        designator::WHISPER => 1 + rest.iter().position(|&c| c == 0x2c)? + 1,
        designator::GUILD | designator::ALLIANCE | designator::TRADE | designator::PARTY => 1,
        _ => return None,
    };
    let msg = &text[start..];
    let mut out: Vec<u16> = text[..start].to_vec();
    let mut changed = false;
    let mut at = 0;
    while at < msg.len() {
        let rest = &msg[at..];
        let scheme = if rest.starts_with(HTTPS) {
            HTTPS.len()
        } else if rest.starts_with(HTTP) {
            HTTP.len()
        } else {
            0
        };
        if scheme > 0 {
            let end = scheme + url_end(&rest[scheme..]);
            if end > scheme {
                link(&mut out, &rest[..end]);
                changed = true;
                at += end;
                continue;
            }
        }
        if rest.first() == Some(&0x5b) {
            let semi = rest[1..]
                .iter()
                .position(|&c| c == 0x5d || c == 0x3b)
                .map(|p| p + 1);
            if let Some(semi) = semi.filter(|&s| s > 1 && rest[s] == 0x3b)
                && let Some(close) = rest[semi + 1..].iter().position(|&c| c == 0x5d)
            {
                let close = semi + 1 + close;
                let (name, code) = (&rest[1..semi], &rest[semi + 1..close]);
                if is_url(name) && !is_url(code) {
                    link(&mut out, name);
                    changed = true;
                } else {
                    out.extend_from_slice(&rest[..=close]);
                }
                at += close + 1;
                continue;
            }
        }
        out.push(rest[0]);
        at += 1;
    }
    (changed && out.len() <= MAX_UNITS).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Catches a bare URL not turned into `[url;url]`, a named link not losing
    /// a non-URL code, the wrong channels rewritten, or an over-long result
    /// sent.
    #[test]
    fn urls_become_template_links_as_gwtoolbox() {
        assert_eq!(
            rewrite(&u("#see https://example.invalid/b ok")),
            Some(u(
                "#see [https://example.invalid/b;https://example.invalid/b] ok"
            ))
        );
        assert_eq!(
            rewrite(&u("$[http://a.invalid;OwBj]")),
            Some(u("$[http://a.invalid;http://a.invalid]"))
        );
        assert_eq!(
            rewrite(&u("@[Build;OwBj] fine")),
            None,
            "a plain template stays"
        );
        assert_eq!(
            rewrite(&u("\"Ab Cd,http://x.invalid")),
            Some(u("\"Ab Cd,[http://x.invalid;http://x.invalid]"))
        );
        assert_eq!(
            rewrite(&u("!http://x.invalid")),
            None,
            "local is not rewritten"
        );
        assert_eq!(rewrite(&u("/http://x.invalid")), None, "a command is not");
        assert_eq!(rewrite(&u("#no links here")), None);
        let long = format!("#https://{}.invalid", "a".repeat(60));
        assert_eq!(rewrite(&u(&long)), None, "over 121 units: unchanged");
    }
}
