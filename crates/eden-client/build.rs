//! Eden's own text from
//! `text/<lang>.tsv` into `$OUT_DIR/eden_text.rs` — `enum EdenText` (each
//! variant's doc is its English text), `EdenText::ALL`, and one `[&str; COUNT]`
//! table per language, all in `en.tsv`'s order.
//!
//! Every file is `Id<TAB>text`, one line per id; `en.tsv` is the id list. In
//! the others a missing line is an empty table entry, which
//! `eden_text::template` resolves to English. Fields escape `\\` `\n` `\t`, and
//! a final space as `\s`. Every file is LF and sorted by id (byte order), each
//! id once; an id in another language that `en.tsv` lacks fails the build, as
//! does any malformed line (`file:line` in the message).
//!
//! `text/client_ids.tsv` (`Id<TAB>client string
//! id`, sorted, each id in `en.tsv`) becomes
//! `EdenText::client_id`: the reviewed rows the client's own localized string
//! replaces.
//!
//! Source: many of the texts are GWToolbox++'s UI strings (MIT, `NOTICE`);
//! the generator is Eden's.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::Path;

/// The languages, each with its file stem and table name, in
/// `eden_text::table`'s slot order.
const LANGS: [(&str, &str); 12] = [
    ("en", "EN"),
    ("ko", "KO"),
    ("fr", "FR"),
    ("de", "DE"),
    ("it", "IT"),
    ("es", "ES"),
    ("zh_tw", "ZH_TW"),
    ("zh_cn", "ZH_CN"),
    ("ja", "JA"),
    ("pl", "PL"),
    ("ru", "RU"),
    ("bork", "BORK"),
];

/// A build failure, printed as its message.
struct Fail(String);

impl fmt::Debug for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One `en.tsv` line.
struct Id {
    name: String,
    text: String,
}

fn main() -> Result<(), Fail> {
    // Read at run time, not `env!`: a cached build script would otherwise read
    // the `text` folder of the checkout it was first compiled in.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| Fail("CARGO_MANIFEST_DIR is not set".to_owned()))?;
    let dir = Path::new(&manifest).join("text");
    println!("cargo::rerun-if-changed=text");
    let mut ids = Vec::new();
    let mut tables = Vec::new();
    for (stem, _) in LANGS {
        let path = dir.join(format!("{stem}.tsv"));
        println!("cargo::rerun-if-changed={}", path.display());
        let file =
            std::fs::read_to_string(&path).map_err(|e| Fail(format!("{}: {e}", path.display())))?;
        let rows = parse(&file, &format!("text/{stem}.tsv"))?;
        if stem == "en" {
            ids = rows
                .into_iter()
                .map(|(name, fields)| {
                    let text = fields.into_iter().next().unwrap_or_default();
                    Id { name, text }
                })
                .collect();
        } else {
            tables.push(rows);
        }
    }
    let mut out = generate(&ids, &tables)?;
    let client = dir.join("client_ids.tsv");
    println!("cargo::rerun-if-changed={}", client.display());
    let file =
        std::fs::read_to_string(&client).map_err(|e| Fail(format!("{}: {e}", client.display())))?;
    let rows = parse(&file, "text/client_ids.tsv")?;
    client_ids(&mut out, &ids, &rows)?;
    let target = Path::new(&std::env::var("OUT_DIR").map_err(|e| Fail(format!("OUT_DIR: {e}")))?)
        .join("eden_text.rs");
    std::fs::write(&target, out).map_err(|e| Fail(format!("{}: {e}", target.display())))
}

/// `file`'s lines as `(id, fields)`, checked: LF, sorted, each id once, two
/// columns, no empty field.
fn parse(file: &str, label: &str) -> Result<Vec<(String, Vec<String>)>, Fail> {
    let columns = 2;
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    for (line_no, line) in (1_usize..).zip(file.lines()) {
        let at = || format!("{label}:{line_no}");
        if line.contains('\r') {
            return Err(Fail(format!("{}: a CR (the files are LF)", at())));
        }
        let mut parts = line.split('\t');
        let name = parts.next().unwrap_or_default();
        let fields: Vec<&str> = parts.collect();
        if fields.len().checked_add(1) != Some(columns) {
            return Err(Fail(format!(
                "{}: want {columns} tab-separated columns",
                at()
            )));
        }
        let ident = name.starts_with(|c: char| c.is_ascii_uppercase())
            && name.chars().all(|c| c.is_ascii_alphanumeric());
        if !ident {
            return Err(Fail(format!(
                "{}: `{name}` is not an id (UpperCamelCase)",
                at()
            )));
        }
        if let Some((last, _)) = rows.last()
            && last.as_str() >= name
        {
            return Err(Fail(format!(
                "{}: `{name}` after `{last}` (each id once, the file sorted by id)",
                at()
            )));
        }
        let fields = fields
            .into_iter()
            .map(|f| unescape(f).map_err(|e| Fail(format!("{}: {e}", at()))))
            .collect::<Result<Vec<_>, _>>()?;
        if fields.iter().any(String::is_empty) {
            return Err(Fail(format!(
                "{}: `{name}` has an empty field (omit the line)",
                at()
            )));
        }
        rows.push((name.to_owned(), fields));
    }
    Ok(rows)
}

/// A field's text: `\\` `\n` `\t` `\s`; a raw final space is refused.
fn unescape(field: &str) -> Result<String, String> {
    if field.ends_with(' ') {
        return Err("a final space (write it as \\s)".to_owned());
    }
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next() {
            Some('\\') => '\\',
            Some('n') => '\n',
            Some('t') => '\t',
            Some('s') => ' ',
            other => return Err(format!("unknown escape \\{}", other.unwrap_or(' '))),
        });
    }
    Ok(out)
}

/// The generated module: the enum, `ALL`, and the 12 tables.
fn generate(ids: &[Id], tables: &[Vec<(String, Vec<String>)>]) -> Result<String, Fail> {
    let at: BTreeMap<&str, usize> = (0_usize..)
        .zip(ids)
        .map(|(i, id)| (id.name.as_str(), i))
        .collect();
    let mut out = String::from(
        "// @generated by eden-client's build.rs from text/*.tsv; edit those.\n\n\
         /// One Eden string.\n\
         #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\n\
         #[repr(u16)]\n\
         pub enum EdenText {\n",
    );
    for id in ids {
        let _ = writeln!(
            out,
            "    #[doc = {:?}]\n    {},",
            format!(" {}", id.text.replace('\n', " ")),
            id.name
        );
    }
    out.push_str("}\n\nimpl EdenText {\n    /// Every id, in table order (`en.tsv`'s).\n");
    out.push_str("    pub const ALL: &'static [Self] = &[\n");
    for id in ids {
        let _ = writeln!(out, "        Self::{},", id.name);
    }
    out.push_str("    ];\n}\n");
    let [english_lang, others @ ..] = LANGS;
    let english: Vec<&str> = ids.iter().map(|id| id.text.as_str()).collect();
    table(&mut out, english_lang, &english);
    for (lang, rows) in others.into_iter().zip(tables) {
        let mut texts = vec![""; ids.len()];
        for (name, fields) in rows {
            let slot = at
                .get(name.as_str())
                .and_then(|&i| texts.get_mut(i))
                .ok_or_else(|| Fail(format!("text/{}.tsv: `{name}` is not in en.tsv", lang.0)))?;
            *slot = fields.first().map_or("", String::as_str);
        }
        table(&mut out, lang, &texts);
    }
    Ok(out)
}

/// `EdenText::client_id` from `client_ids.tsv`'s rows (each an
/// `en.tsv` id with a numeric client string id).
fn client_ids(out: &mut String, ids: &[Id], rows: &[(String, Vec<String>)]) -> Result<(), Fail> {
    out.push_str(
        "\nimpl EdenText {\n    /// The client string id that replaces this text (`text/client_ids.tsv`).\n\
         #[must_use]\n    pub const fn client_id(self) -> Option<u32> {\n        match self {\n",
    );
    // Texts sharing a client id share one arm (clippy's `match_same_arms`),
    // in the file's order of first use.
    let mut arms: Vec<(u32, Vec<&str>)> = Vec::new();
    for (name, fields) in rows {
        if !ids.iter().any(|id| id.name == *name) {
            return Err(Fail(format!(
                "text/client_ids.tsv: `{name}` is not in en.tsv"
            )));
        }
        let id: u32 = fields
            .first()
            .and_then(|f| f.parse().ok())
            .ok_or_else(|| Fail(format!("text/client_ids.tsv: `{name}` has no numeric id")))?;
        match arms.iter_mut().find(|(arm, _)| *arm == id) {
            Some((_, names)) => names.push(name),
            None => arms.push((id, vec![name])),
        }
    }
    for (id, names) in arms {
        let pattern: Vec<String> = names.iter().map(|n| format!("Self::{n}")).collect();
        let _ = writeln!(out, "            {} => Some({id}),", pattern.join(" | "));
    }
    out.push_str("            _ => None,\n        }\n    }\n}\n");
    Ok(())
}

/// One `pub(super) static <NAME>: [&str; super::COUNT]` table.
fn table(out: &mut String, (stem, name): (&str, &str), texts: &[&str]) {
    let _ = writeln!(
        out,
        "\n/// The `{stem}` table, in [`EdenText::ALL`] order (`\"\"`: no line, English).\n\
         pub(super) static {name}: [&str; super::COUNT] = ["
    );
    for text in texts {
        let _ = writeln!(out, "    {text:?},");
    }
    out.push_str("];\n");
}
