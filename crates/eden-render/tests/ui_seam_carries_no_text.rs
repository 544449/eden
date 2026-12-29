//! No type crossing eden-render's UI seam can carry text.
//!
//! The seam's types are positions, indices, scissor rects, an integer id and
//! RGBA bytes; a character name reaches the screen only as texels in an atlas
//! eden-ui already tessellated. Wanting text here is a design change, not a
//! convenience.
//!
//! The check reads the seam's source files, skips comments and string
//! literals, and refuses the type names `String` and `str`, except
//! `&'static str`: a compile-time literal can never be a character name, so a
//! diagnostic label stays legal, while `&'a str` on a generic lifetime can
//! carry runtime text and is refused. A `str::` path (a module or an
//! associated function) is not a type and is not refused.
//!
//! Scope is the seam modules, not the crate: eden-render holds `String`
//! legitimately elsewhere (`error.rs`, `device.rs`, ...). A file joins the
//! list while it is clean, not after it fails.

use std::path::Path;

/// The seam's source files, relative to the crate root.
const SEAM_FILES: [&str; 4] = [
    "src/ui.rs",
    "src/vertex.rs",
    "src/compose.rs",
    "src/scene.rs",
];

/// `source` with comments and the contents of string literals blanked to
/// spaces (line breaks kept, so offsets still give line numbers).
fn code_only(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                out.push(' ');
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                    out.push(' ');
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                out.push(' ');
                let mut last = ' ';
                for n in chars.by_ref() {
                    out.push(if n == '\n' { '\n' } else { ' ' });
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
            }
            '"' => {
                out.push('"');
                let mut escaped = false;
                for n in chars.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if n == '\\' {
                        escaped = true;
                    } else if n == '"' {
                        out.push('"');
                        break;
                    }
                    out.push(if n == '\n' { '\n' } else { ' ' });
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Each `(line, word)` in `code` that names a text type.
fn text_types(code: &str) -> Vec<(usize, &'static str)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    let mut at = 0;
    while at < code.len() {
        let rest = &code[at..];
        let Some(c) = rest.chars().next() else { break };
        if !is_word(c) {
            at = at.saturating_add(c.len_utf8());
            continue;
        }
        let len = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
        let word = &rest[..len];
        let before = &code[..at];
        let fresh = !before.ends_with(is_word);
        let line = before.matches('\n').count().saturating_add(1);
        let after = &rest[len..];
        if fresh && word == "String" {
            found.push((line, "String"));
        } else if fresh
            && word == "str"
            && !after.trim_start().starts_with("::")
            && !before.trim_end().ends_with("&'static")
        {
            found.push((line, "str"));
        }
        at = at.saturating_add(len);
    }
    found
}

#[test]
fn no_seam_type_carries_text() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut violations = Vec::new();
    for file in SEAM_FILES {
        let source = std::fs::read_to_string(root.join(file)).expect("a seam file reads");
        for (line, word) in text_types(&code_only(&source)) {
            violations.push(format!("{file}:{line}: `{word}`"));
        }
    }
    assert!(
        violations.is_empty(),
        "text-carrying types on the UI seam:\n{}",
        violations.join("\n")
    );
}

/// The scanner's own controls: what it must refuse and what it must pass.
#[test]
fn the_scan_refuses_text_types_and_passes_the_rest() {
    let refused = [
        "struct A { name: String }",
        "fn f(s: &str) {}",
        "fn f<'a>(s: &'a str) {}",
        "fn f() -> String { todo!() }",
    ];
    for code in refused {
        assert!(!text_types(&code_only(code)).is_empty(), "{code}");
    }
    let passed = [
        "fn f(what: &'static str) {}",
        "const LABEL: &'static str = \"ui pass\";",
        "// a String in a comment\nfn f() {}",
        "/// a `&str` in a doc comment\nfn f() {}",
        "fn f() { g(\"String or str in a literal\"); }",
        "fn f(b: &[u8]) { let _ = std::str::from_utf8(b); }",
        "struct Strings; fn strip() {}",
    ];
    for code in passed {
        assert!(text_types(&code_only(code)).is_empty(), "{code}");
    }
}
