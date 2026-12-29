//! The hand-written response scanner. There is no XML library, deliberately.
//!
//! This scanner is not in `eden-text` because that crate owns the game's
//! **encoded strings**, an unrelated binary format, and it exists precisely so
//! that no XML library is admitted.
//!
//! Eden-original. The *element names* are the client's; the scanning
//! algorithm is not a copy of the client's parser.
//!
//! # The `<Reply>` wrapper, and why nothing here unwraps it
//!
//! **The envelope is asymmetric.** A success body is
//! `<Reply><Session>…</Session></Reply>`; a `400` from endpoint #2 is a
//! top-level, self-closing `<Error code="11" server="1014" module="8008"
//! line="207"/>` with **no wrapper at all**.
//!
//! The fix is to **not have the problem**: every function here searches the
//! whole document for a named element at any depth, so both shapes work and
//! neither is a special case. A scanner that unwrapped `<Reply>` first would
//! find every success body and **silently fail to find every error**, which
//! does not crash — it reports `EDEN-3202` ("4xx without an `<Error>`") where
//! `EDEN-3201` is correct, forever.
//!
//! # Tolerance, and why it is not laxness
//!
//! The server's responses must be tolerated the
//! way the real client tolerates them. A conforming XML parser rejects
//! documents this scanner accepts, and that is the point — the real client
//! looks for named elements and ignores everything else, so a server that
//! adds an element, a namespace or a comment does not break sign-in. What
//! Eden does **not** do is guess: an element that is absent is absent, and the
//! caller turns that into `EDEN-6201`.
//!
//! # The three answers required of a parser
//!
//! - **Minimum valid input:** the empty string. Every function returns
//!   [`None`] or an empty vector; nothing here has a "must be at least N
//!   bytes" precondition.
//! - **Maximum induced allocation:** bounded by the input. `elements`
//!   returns borrowed slices and allocates one `Vec` of at most one entry per
//!   `'<'` in the input; `element` allocates one closing-tag string of
//!   `name.len() + 3` bytes. The input itself is bounded before it reaches
//!   here, by `HttpRequest::max_response_bytes` at the transport seam — this
//!   module is never the first thing to check a size, and never the last.
//! - **Truncation, unknown version, invalid offset:** truncation yields
//!   [`None`] from whichever lookup runs off the end; there is no version
//!   field; there are no offsets. **Nothing here panics, indexes, or slices
//!   on an unchecked range** — every position goes through `str::get` and
//!   `checked_add`, so a byte index landing inside a UTF-8 sequence returns
//!   `None` rather than panicking.
//!
//! # Escaping
//!
//! None, in either direction, matching `creds`'s posture on the writing side.
//! Retail escapes nothing and decodes no entity. A `&amp;` in an alias therefore reaches
//! Eden as the literal five characters, which is what the real client sees. It is not
//! known whether the portal ever emits one.

use crate::error::ErrInfo;

/// Finds the first element named `name` and returns its text content.
///
/// A self-closing `<name/>` yields `Some("")`, which is how
/// `<AllowlistIp/>`-shaped presence markers are distinguished from absence.
/// Content is returned verbatim, un-trimmed and un-unescaped.
pub(crate) fn element<'a>(doc: &'a str, name: &str) -> Option<&'a str> {
    let tag = open_tag(doc, name, 0)?;
    if tag.self_closing {
        return Some("");
    }
    content_of(doc, name, tag.content_start)
}

/// Every element named `name`, in document order, each as its text content.
///
/// Used for `<Row>` in the account-list response (`Row` → `Alias`), where a nested [`element`] call
/// reads the alias out of
/// each row.
///
/// [`None`] when an open tag has no close — a truncated document. That is
/// not "fewer rows": an account list cut mid-`<Row>` read as zero rows would
/// become `EDEN-3206`, a claim about the user's account the reply never made.
pub(crate) fn elements<'a>(doc: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(tag) = open_tag(doc, name, cursor) {
        if tag.self_closing {
            out.push("");
            cursor = tag.content_start;
            continue;
        }
        let text = content_of(doc, name, tag.content_start)?;
        out.push(text);
        // Resume after this element's content. Nested elements of the same
        // name are not a shape any Leg A response has, and resuming here
        // means a malformed document cannot loop.
        cursor = tag.content_start.saturating_add(text.len());
    }
    // An open tag cut before its `>` is truncation too.
    if doc
        .get(cursor..)
        .is_some_and(|rest| truncated_open_tag(rest, name))
    {
        return None;
    }
    Some(out)
}

/// Whether `rest` ends in `<name` with no `>` after it.
fn truncated_open_tag(rest: &str, name: &str) -> bool {
    let Some(at) = rest.rfind('<') else {
        return false;
    };
    rest.get(at.saturating_add(1)..).is_some_and(|tail| {
        tail.starts_with(name)
            && !tail.contains('>')
            && tail
                .get(name.len()..)
                .is_some_and(|after| after.chars().next().is_none_or(char::is_whitespace))
    })
}

/// Reads the four attributes of an `<Error …/>` element.
///
/// `ErrInfo` is four `u16`s, from the `code`, `server`, `module` and `line`
/// attributes.
///
/// A missing or unparseable attribute reads as `0`. This is Eden's own parse of
/// an element that **is** present.
pub(crate) fn error_info(doc: &str) -> Option<ErrInfo> {
    let attrs = attributes(doc, "Error")?;
    Some(ErrInfo {
        code: attr_u16(attrs, "code"),
        server: attr_u16(attrs, "server"),
        module: attr_u16(attrs, "module"),
        line: attr_u16(attrs, "line"),
    })
}

/// Parses a `Guid` in text form into the 16 bytes `AUTH_CMSG` 56 carries.
///
/// `<UserId>` and `<Token>` are read into the **Microsoft mixed-endian
/// layout**: `Data1` (digits 1–8) as a little-endian `u32`, `Data2` and `Data3`
/// (digits 9–12, 13–16) as little-endian `u16`s, the last 16 digits as eight
/// bytes in text order. So `d8b9bf5d-90b1-4cbd-9b76-88da7be763b6` is `5d bf b9
/// d8 b1 90 bd 4c 9b 76 88 da 7b e7 63 b6`. These bytes go to the wire verbatim
/// (`eden-client`'s session copies them into opcode 56).
///
/// What is accepted is the client's hex rule, kept rather than
/// tidied: an optional `0x`/`0X` prefix; hex digits of either case; `-`
/// skipped **wherever it falls** (the groups are digit positions, not
/// hyphen positions); any other character before the 32nd digit fails; and
/// anything after the 32nd digit is ignored. No whitespace trimming and no
/// braces — retail fails both, and the element content arrives untrimmed.
///
/// Text with fewer than 32 digits is [`None`].
pub(crate) fn parse_guid(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    let digits = match bytes {
        [b'0', x, rest @ ..] if x.eq_ignore_ascii_case(&b'x') => rest,
        _ => bytes,
    };

    let mut text_order = [0u8; 16];
    let mut count = 0usize;
    let mut chars = digits.iter();
    while count < 32 {
        // Fewer than 32 digits: `None`.
        let byte = *chars.next()?;
        if byte == b'-' {
            continue;
        }
        let nibble = u8::try_from(char::from(byte).to_digit(16)?).ok()?;
        let slot = text_order.get_mut(count.checked_div(2)?)?;
        if count & 1 == 0 {
            *slot = nibble.wrapping_shl(4);
        } else {
            *slot |= nibble;
        }
        count = count.checked_add(1)?;
    }

    // Data1, Data2 and Data3 are stored little-endian; Data4 is a byte array.
    let mut wire = text_order;
    wire.get_mut(0..4)?.reverse();
    wire.get_mut(4..6)?.reverse();
    wire.get_mut(6..8)?.reverse();
    Some(wire)
}

// --- internals ---------------------------------------------------------

/// Where one `<name …>` open tag sits in a document.
#[derive(Clone, Copy)]
struct OpenTag {
    /// Byte index just past the element name — the start of the attribute
    /// region.
    name_end: usize,
    /// Byte index just past the open tag's `'>'`. For a self-closing tag this
    /// is where scanning resumes; there is no content.
    content_start: usize,
    /// Whether the tag closed itself, as `<AllowlistIp/>` does.
    self_closing: bool,
}

/// Locates the next `<name…>` at or after `from`.
fn open_tag(doc: &str, name: &str, from: usize) -> Option<OpenTag> {
    let mut cursor = from;
    loop {
        let rest = doc.get(cursor..)?;
        let tag_start = cursor.checked_add(rest.find('<')?)?;
        // Advance unconditionally, so a `<` that is not our tag cannot loop.
        cursor = tag_start.checked_add(1)?;

        let after = doc.get(cursor..)?;
        let Some(tail) = after.strip_prefix(name) else {
            continue;
        };
        // `<Errors>` must not match `Error`.
        match tail.chars().next() {
            Some(c) if c == '>' || c == '/' || c.is_whitespace() => {}
            _ => continue,
        }

        let close_rel = tail.find('>')?;
        let inside = tail.get(..close_rel)?;
        let name_end = cursor.checked_add(name.len())?;
        return Some(OpenTag {
            name_end,
            content_start: name_end.checked_add(close_rel)?.checked_add(1)?,
            self_closing: inside.trim_end().ends_with('/'),
        });
    }
}

/// The text between `content_start` and the next `</name>`.
fn content_of<'a>(doc: &'a str, name: &str, content_start: usize) -> Option<&'a str> {
    let rest = doc.get(content_start..)?;
    let closing = format!("</{name}>");
    let end = rest.find(closing.as_str())?;
    rest.get(..end)
}

/// The attribute region of the first `<name …>` — everything between the
/// element name and the closing `'>'`.
fn attributes<'a>(doc: &'a str, name: &str) -> Option<&'a str> {
    let tag = open_tag(doc, name, 0)?;
    let close = tag.content_start.checked_sub(1)?;
    doc.get(tag.name_end..close)
}

/// Reads one `key="value"` attribute as a `u16`. Anything unparseable is `0`.
fn attr_u16(attrs: &str, key: &str) -> u16 {
    let Some(value) = attr_value(attrs, key) else {
        return 0;
    };
    value.trim().parse::<u16>().unwrap_or(0)
}

fn attr_value<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut cursor = 0usize;
    loop {
        let rest = attrs.get(cursor..)?;
        let at = cursor.checked_add(rest.find(key)?)?;
        cursor = at.checked_add(key.len())?;

        // The match must be a whole attribute name: preceded by whitespace or
        // the start of the region, followed by `=` after optional whitespace.
        let preceded_ok = match attrs.get(..at).and_then(|s| s.chars().next_back()) {
            None => true,
            Some(c) => c.is_whitespace(),
        };
        if !preceded_ok {
            continue;
        }

        let after = attrs.get(cursor..)?.trim_start();
        let Some(eq) = after.strip_prefix('=') else {
            continue;
        };
        let quoted = eq.trim_start();
        let quote = quoted.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let body = quoted.get(quote.len_utf8()..)?;
        let end = body.find(quote)?;
        return body.get(..end);
    }
}

#[cfg(test)]
mod tests {
    use super::{attr_value, element, elements, error_info, parse_guid};

    const ACCOUNT_LIST: &str = "<Reply>\n\t<Row>\n\t\t<Alias>SentinelAlias</Alias>\n\t</Row>\n\t<Row>\n\t\t<Alias>Second</Alias>\n\t</Row>\n</Reply>\n";

    #[test]
    fn reads_a_named_element() {
        let doc = "<Reply>\n\t<Session>SENTINEL-SESSION-0123456789</Session>\n</Reply>\n";
        assert_eq!(element(doc, "Session"), Some("SENTINEL-SESSION-0123456789"));
        assert_eq!(element(doc, "UserId"), None);
    }

    #[test]
    fn both_envelope_shapes_scan_the_same_way() {
        // The trap this module exists to not have:
        // success is wrapped, errors are not, and neither is a special case.
        let wrapped = "<Reply>\n\t<Session>SENTINEL-SESSION-0123456789</Session>\n</Reply>\n";
        assert_eq!(
            element(wrapped, "Session"),
            Some("SENTINEL-SESSION-0123456789")
        );

        let bare = "<Error code=\"11\" server=\"1014\" module=\"8008\" line=\"207\"/>";
        let info = error_info(bare).expect("a top-level Error element");
        assert_eq!(
            (info.code, info.server, info.module, info.line),
            (11, 1014, 8008, 207)
        );

        // And an `<Error>` that *is* wrapped, which is not expected and
        // which must therefore work rather than be assumed away.
        let wrapped_error = "<Reply><Error code=\"11\" server=\"1014\"/></Reply>";
        assert_eq!(error_info(wrapped_error).map(|e| e.code), Some(11));

        // A success body carries no `<Error>`; that is what splits EDEN-3201
        // from EDEN-3202 and it must not be confused by the wrapper.
        assert_eq!(error_info(wrapped), None);
    }

    #[test]
    fn a_self_closing_element_is_present_and_empty() {
        assert_eq!(
            element("<Reply><AllowlistIp/></Reply>", "AllowlistIp"),
            Some("")
        );
        assert_eq!(element("<Reply/>", "AllowlistIp"), None);
    }

    #[test]
    fn a_longer_name_does_not_match_a_shorter_one() {
        // The failure that makes a naive `find("<Error")` wrong.
        let doc = "<Errors><Error code=\"243\"/></Errors>";
        assert_eq!(error_info(doc).map(|e| e.code), Some(243));
        assert_eq!(element("<UserIdentity>x</UserIdentity>", "UserId"), None);
    }

    #[test]
    fn attributes_survive_on_the_open_tag() {
        let doc = "<Reply><Session xml:lang=\"en\">abc</Session></Reply>";
        assert_eq!(element(doc, "Session"), Some("abc"));
    }

    #[test]
    fn the_row_alias_fan_out_reads_every_row() {
        let rows = elements(ACCOUNT_LIST, "Row").expect("complete");
        assert_eq!(rows.len(), 2);
        let aliases: Vec<&str> = rows.iter().filter_map(|r| element(r, "Alias")).collect();
        assert_eq!(aliases, vec!["SentinelAlias", "Second"]);

        assert_eq!(elements("<Reply>\n</Reply>\n", "Row"), Some(vec![]));
        assert_eq!(
            elements("<Row><Alias>one</Alias></Row>", "Row").map(|r| r.len()),
            Some(1)
        );
    }

    #[test]
    fn a_row_cut_short_is_truncation_not_fewer_rows() {
        for doc in [
            "<Reply><Row><Alias>one</Alias></Row><Row><Alias>tw",
            "<Reply><Row><Alias>one</Alias></Row><Row",
            "<Reply><Row><Alias>one</Alias></Row><Row type=\"x",
        ] {
            assert_eq!(elements(doc, "Row"), None, "{doc:?}");
        }
        // A longer name, and a stray `<`, are not a `<Row>` at all.
        assert_eq!(
            elements("<Reply><Row>a</Row><Rows", "Row").map(|r| r.len()),
            Some(1)
        );
        assert_eq!(
            elements("<Reply><Row>a</Row><", "Row").map(|r| r.len()),
            Some(1)
        );
    }

    #[test]
    fn error_attributes_are_the_four_named_ones() {
        let doc = "<Reply><Error code=\"243\" server=\"7\" module=\"11\" line=\"1389\"/></Reply>";
        let info = error_info(doc).expect("an Error element");
        assert_eq!(
            (info.code, info.server, info.module, info.line),
            (243, 7, 11, 1389)
        );
    }

    #[test]
    fn a_missing_or_unparseable_attribute_reads_as_zero() {
        let info = error_info("<Error code=\"42\"/>").expect("an Error element");
        assert_eq!(
            (info.code, info.server, info.module, info.line),
            (42, 0, 0, 0)
        );

        let info = error_info("<Error code=\"not a number\"/>").expect("an Error element");
        assert_eq!(info.code, 0);

        // 65536 does not fit a u16 -- the field is 16 bits wide, so a wider
        // value is not a value this field can hold, and 0 is the honest
        // answer rather than a truncation.
        let info = error_info("<Error code=\"65536\"/>").expect("an Error element");
        assert_eq!(info.code, 0);
    }

    #[test]
    fn an_attribute_name_must_be_whole() {
        // `subcode="1" code="2"` must read 2, not 1.
        assert_eq!(attr_value(" subcode=\"1\" code=\"2\"", "code"), Some("2"));
        assert_eq!(attr_value(" code='3'", "code"), Some("3"));
    }

    #[test]
    fn a_guid_parses_into_the_microsoft_layout_the_auth_server_decodes() {
        // OpenTyria's `tools/webgate.py` serves this token to the retail
        // client; its `AuthSrv.c` reads opcode 56 back with `uuid_dec_le` and
        // matches `db/seed.sql`'s text. Only the mixed-endian layout closes
        // that loop: Data1 (u32), Data2 and Data3 (u16) little-endian, the
        // last eight bytes in text order.
        let wire = [
            0x5d, 0xbf, 0xb9, 0xd8, 0xb1, 0x90, 0xbd, 0x4c, 0x9b, 0x76, 0x88, 0xda, 0x7b, 0xe7,
            0x63, 0xb6,
        ];
        assert_eq!(
            parse_guid("d8b9bf5d-90b1-4cbd-9b76-88da7be763b6"),
            Some(wire)
        );
        // `webgate.py` serves upper case; `seed.sql` stores lower case.
        assert_eq!(
            parse_guid("D8B9BF5D-90B1-4CBD-9B76-88DA7BE763B6"),
            Some(wire)
        );
        assert_eq!(parse_guid("d8b9bf5d90b14cbd9b7688da7be763b6"), Some(wire));
    }

    #[test]
    fn a_guid_is_read_by_the_clients_hex_rule() {
        // The client's hex rule: `0x` prefix, either case, `-`
        // skipped anywhere, stop after 32 digits.
        let canonical = parse_guid("deadbeef-0001-0203-0405-060708090a0b");
        assert!(canonical.is_some());
        assert_eq!(parse_guid("0xdeadbeef000102030405060708090a0b"), canonical);
        assert_eq!(
            parse_guid("0XDEADBEEF-0001-0203-0405-060708090A0B"),
            canonical
        );
        // Groups are digit positions: a moved hyphen is the same Guid.
        assert_eq!(
            parse_guid("deadbee-f0001-0203-0405-060708090a0b"),
            canonical
        );
        assert_eq!(parse_guid("-d-e-adbeef000102030405060708090a0b"), canonical);
        // Whatever follows the 32nd digit is never read.
        assert_eq!(
            parse_guid("deadbeef-0001-0203-0405-060708090a0b}"),
            canonical
        );
        assert_eq!(
            parse_guid("deadbeef-0001-0203-0405-060708090a0bzz"),
            canonical
        );

        // Retail fails all of these.
        assert_eq!(parse_guid(""), None);
        assert_eq!(parse_guid("deadbeef"), None);
        assert_eq!(parse_guid("deadbeef-0001-0203-0405-060708090a0"), None);
        assert_eq!(parse_guid("zzzzbeef-0001-0203-0405-060708090a0b"), None);
        assert_eq!(parse_guid(" deadbeef-0001-0203-0405-060708090a0b"), None);
        assert_eq!(parse_guid("\ndeadbeef-0001-0203-0405-060708090a0b"), None);
        assert_eq!(parse_guid("{deadbeef-0001-0203-0405-060708090a0b}"), None);
        assert_eq!(parse_guid("deadbeef-0001-0203-0405-06070809 a0b"), None);
        assert_eq!(parse_guid("dé-adbeef-0001-0203-0405-060708090a0b"), None);
    }

    #[test]
    fn malformed_input_never_panics_and_never_loops() {
        // Truncation at every byte boundary of a well-formed document, plus a
        // handful of adversarial shapes. The property under test is the one
        // demanded of every parser: it terminates and returns.
        let doc = ACCOUNT_LIST;
        for cut in 0..=doc.len() {
            let Some(truncated) = doc.get(..cut) else {
                continue; // a cut inside a multi-byte char; not this test's subject
            };
            let _ = element(truncated, "Alias");
            let _ = elements(truncated, "Row");
            let _ = error_info(truncated);
        }

        let adversarial = [
            "",
            "<",
            "<<<<<<<<",
            "<Row",
            "<Row>",
            "<Row><Row><Row>",
            "</Row>",
            "<Row></Row",
            "<Error",
            "<Error code=",
            "<Error code=\"",
            "<Error code=\"1",
            "<Alias>ünïcödé</Alias>",
            "<Alias>\u{0}\u{1}</Alias>",
        ];
        for doc in adversarial {
            let _ = element(doc, "Alias");
            let _ = elements(doc, "Row");
            let _ = error_info(doc);
            let _ = parse_guid(doc);
        }
    }

    #[test]
    fn a_document_of_many_open_tags_does_not_allocate_per_byte() {
        // The maximum-induced-allocation answer, asserted: one entry per
        // *matched* element, not per byte and not per `<`.
        let doc = "<Row>a</Row>".repeat(1000);
        assert_eq!(elements(&doc, "Row").map(|r| r.len()), Some(1000));
        assert_eq!(elements(&"<".repeat(10_000), "Row"), Some(vec![]));
    }
}
