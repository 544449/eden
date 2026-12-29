//! The two tests of "portable writes nothing outside its folder":
//! the **structural** one over the source tree, and the
//! **behavioural** one in a child process. Plus the override rule.
//!
//! Every folder here is a temp folder.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    reason = "source-scan offsets and one structural walk"
)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use eden_client::setup::profile::{
    PORTABLE_DIR, PORTABLE_MARKER, Profile, ProfileOrigin, resolve_profile,
};
use eden_client::setup::settings::SETTINGS_FILE;

// ---------------------------------------------------------------------------
// The structural test
// ---------------------------------------------------------------------------

/// The four things only `setup::profile` may name, assembled so that no
/// source line spells them (this file is a test module and is not scanned;
/// assembling them keeps that true if it ever is).
fn needles() -> [String; 4] {
    [
        ["LOCAL", "APPDATA"].concat(),
        ["XDG_", "DATA_HOME"].concat(),
        ["Application", " Support"].concat(),
        ["temp", "_dir("].concat(),
    ]
}

/// What a walk of one crate's module tree found.
#[derive(Debug, Default)]
struct Walk {
    /// Non-test files opened and scanned.
    scanned: Vec<PathBuf>,
    /// Files reached only through a `#[cfg(test)]` module (not scanned).
    test_only: Vec<PathBuf>,
    /// `(file, needle)` for every needle in a scanned file's non-test code.
    hits: Vec<(PathBuf, String)>,
}

/// Walks `src`'s module tree from each of `roots` (`lib.rs`, `main.rs`): each `mod
/// name;` that no `#[cfg(test)]` gates is followed and scanned; a gated one
/// is followed only to list its files as test-only. Comments are not code;
/// a `#[cfg(test)]` item (a `mod tests { … }`, a test fn, a gated `use`) is
/// cut out of the scanned text.
fn walk(src: &Path, roots: &[&str]) -> Walk {
    let mut out = Walk::default();
    let mut queue: Vec<(PathBuf, bool)> =
        roots.iter().map(|root| (src.join(root), false)).collect();
    while let Some((file, test)) = queue.pop() {
        let text = std::fs::read_to_string(&file).unwrap_or_else(|e| {
            panic!("{}: {e}", file.display());
        });
        let lexed = Lexed::new(&text);
        let gated = lexed.test_regions();
        for decl in lexed.mod_decls() {
            let child_test = test || gated.iter().any(|r| r.contains(&decl.at));
            let path = resolve_mod(&file, &decl);
            assert!(
                path.is_file(),
                "{}: `mod {}` resolves to no file ({})",
                file.display(),
                decl.name,
                path.display()
            );
            queue.push((path, child_test));
        }
        if test {
            out.test_only.push(file);
            continue;
        }
        let code = lexed.code_without(&gated);
        for needle in needles() {
            if code.contains(&needle) {
                out.hits.push((file.clone(), needle));
            }
        }
        out.scanned.push(file);
    }
    out
}

/// Every `.rs` file under `dir`.
fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out
}

/// The walk accounted for every file in the tree: each is scanned or
/// test-only, none twice, none missed (a missed file is one the walk did
/// not understand, and an unscanned file is a hole in the property).
fn assert_complete(src: &Path, walk: &Walk) {
    let mut seen: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for f in walk.scanned.iter().chain(&walk.test_only) {
        *seen.entry(normal(f)).or_default() += 1;
    }
    let twice: Vec<_> = seen
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(f, _)| f)
        .collect();
    assert!(twice.is_empty(), "reached twice: {twice:?}");
    let missed: Vec<_> = rs_files(src)
        .into_iter()
        .map(|f| normal(&f))
        .filter(|f| !seen.contains_key(f))
        .collect();
    assert!(
        missed.is_empty(),
        "files the walk never reached: {missed:?}"
    );
}

fn normal(path: &Path) -> PathBuf {
    path.components().collect()
}

/// The rule over the program's crates: no non-test file names a platform data
/// folder or calls `temp_dir(` (`setup::profile` is the only code that
/// names one, and it is in `eden-client`). The walk opens every non-test
/// file: their count is asserted equal to the tree's files less the
/// test-only ones, and above a floor, so a walk that silently reads nothing
/// cannot pass.
///
/// Fixture: the source tree (`CARGO_MANIFEST_DIR`). Fails when a non-test file
/// names `LOCALAPPDATA` or `XDG_DATA_HOME`, and when the scanner keeps inline
/// `mod tests { … }` blocks, whose `temp_dir(` calls would be hits.
#[test]
fn no_eden_cli_file_names_a_platform_folder() {
    let mut scanned = 0;
    for (name, src) in crate::split_crates::sources() {
        let roots: &[&str] = if name == "eden-cli" {
            &["lib.rs", "main.rs"]
        } else {
            &["lib.rs"]
        };
        let walk = walk(&src, roots);
        assert_complete(&src, &walk);
        assert!(!walk.scanned.is_empty(), "{name}: nothing opened");
        assert!(walk.hits.is_empty(), "{:?}", walk.hits);
        scanned += walk.scanned.len();
    }
    assert!(scanned > 450, "opened {scanned}");
}

/// The same over `eden-client`, where `setup/profile.rs` alone may name
/// them (and does: it is the platform table).
///
/// Fails when the exemption is dropped, or when `platform_dir` is copied into
/// another module.
#[test]
fn only_setup_profile_names_a_platform_folder_in_eden_client() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("eden-client")
        .join("src");
    let walk = walk(&src, &["lib.rs"]);
    assert_complete(&src, &walk);
    assert!(walk.scanned.len() > 200, "opened {}", walk.scanned.len());
    let exempt = normal(&src.join("setup").join("profile.rs"));
    let hits: Vec<_> = walk
        .hits
        .iter()
        .filter(|(f, _)| normal(f) != exempt)
        .collect();
    assert!(hits.is_empty(), "{hits:?}");
    assert!(
        walk.hits.iter().any(|(f, _)| normal(f) == exempt),
        "setup/profile.rs is the platform table; a scan that finds nothing there read nothing"
    );
}

/// The scanner's own pieces on a fixture: a comment is not code, a string
/// is, a `#[cfg(test)]` block and item are cut, a gated `mod x;` is
/// test-only, a `#[path]` is followed.
///
/// Fails when `Lexed::new` keeps comments.
#[test]
fn the_scanner_cuts_comments_and_test_items_and_keeps_strings() {
    let text = "// LOCALAPPDATA in a comment\n\
                /* XDG_DATA_HOME /* nested */ still a comment */\n\
                const A: &str = \"Application Support\";\n\
                #[cfg(test)]\nmod tests { fn f() { let _ = std::env::temp_dir(); let c = '}'; } }\n\
                #[cfg(test)]\nfn g() -> [u8; 2] { [0; 2] }\n\
                #[cfg(test)]\nmod gated;\n\
                #[path = \"other.rs\"]\npub(crate) mod named;\n\
                mod plain;\n";
    let lexed = Lexed::new(text);
    let gated = lexed.test_regions();
    let code = lexed.code_without(&gated);
    let [local, xdg, support, temp] = needles();
    assert!(!code.contains(&local), "{code}");
    assert!(!code.contains(&xdg), "{code}");
    assert!(code.contains(&support), "a string is code");
    assert!(!code.contains(&temp), "the test module is cut: {code}");
    let decls = lexed.mod_decls();
    let names: Vec<_> = decls.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["gated", "named", "plain"]);
    assert!(gated.iter().any(|r| r.contains(&decls[0].at)));
    assert!(!gated.iter().any(|r| r.contains(&decls[1].at)));
    assert_eq!(decls[1].path.as_deref(), Some("other.rs"));
}

/// A `mod name;` declaration.
#[derive(Debug)]
struct ModDecl {
    /// The byte offset of `mod`.
    at: usize,
    /// The module's name.
    name: String,
    /// Its `#[path = "…"]`, when it has one.
    path: Option<String>,
}

/// The file a declaration names.
fn resolve_mod(file: &Path, decl: &ModDecl) -> PathBuf {
    let parent = file.parent().unwrap_or_else(|| Path::new(""));
    if let Some(path) = &decl.path {
        return parent.join(path);
    }
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let dir = if matches!(stem, "main" | "lib" | "mod") {
        parent.to_path_buf()
    } else {
        parent.join(stem)
    };
    let flat = dir.join(format!("{}.rs", decl.name));
    if flat.is_file() {
        flat
    } else {
        dir.join(&decl.name).join("mod.rs")
    }
}

/// A source text in two views with the original byte offsets: `code`
/// without comments (strings kept: a string naming a folder counts), and
/// `bare` without comments, strings or char literals (for brace matching).
struct Lexed {
    code: String,
    bare: String,
}

impl Lexed {
    fn new(text: &str) -> Self {
        let mut code = String::with_capacity(text.len());
        let mut bare = String::with_capacity(text.len());
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let blank = |out: &mut String, c: char| {
            if c == '\n' {
                out.push('\n');
            } else {
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
            }
        };
        let at = |i: usize| chars.get(i).map(|&(_, c)| c);
        let mut i = 0;
        while let Some(c) = at(i) {
            // A line comment (docs included).
            if c == '/' && at(i + 1) == Some('/') {
                while let Some(c) = at(i) {
                    if c == '\n' {
                        break;
                    }
                    blank(&mut code, c);
                    blank(&mut bare, c);
                    i += 1;
                }
                continue;
            }
            // A block comment, nested.
            if c == '/' && at(i + 1) == Some('*') {
                let mut depth = 0_usize;
                while let Some(c) = at(i) {
                    if c == '/' && at(i + 1) == Some('*') {
                        depth += 1;
                        blank(&mut code, '/');
                        blank(&mut bare, '/');
                        blank(&mut code, '*');
                        blank(&mut bare, '*');
                        i += 2;
                        continue;
                    }
                    if c == '*' && at(i + 1) == Some('/') {
                        depth -= 1;
                        blank(&mut code, '*');
                        blank(&mut bare, '*');
                        blank(&mut code, '/');
                        blank(&mut bare, '/');
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    blank(&mut code, c);
                    blank(&mut bare, c);
                    i += 1;
                }
                continue;
            }
            // A raw string: r"…", r#"…"#, br"…".
            let raw_start = if c == 'r' && matches!(at(i + 1), Some('"' | '#')) {
                Some(i + 1)
            } else if c == 'b' && at(i + 1) == Some('r') && matches!(at(i + 2), Some('"' | '#')) {
                Some(i + 2)
            } else {
                None
            };
            let ident_before = i > 0 && at(i - 1).is_some_and(|p| p.is_alphanumeric() || p == '_');
            if let Some(mut j) = raw_start.filter(|_| !ident_before) {
                let mut hashes = 0;
                while at(j) == Some('#') {
                    hashes += 1;
                    j += 1;
                }
                if at(j) == Some('"') {
                    for k in i..=j {
                        let c = at(k).unwrap_or(' ');
                        code.push(c);
                        blank(&mut bare, c);
                    }
                    i = j + 1;
                    while let Some(c) = at(i) {
                        let closes = c == '"' && (1..=hashes).all(|h| at(i + h) == Some('#'));
                        code.push(c);
                        blank(&mut bare, c);
                        i += 1;
                        if closes {
                            for _ in 0..hashes {
                                code.push('#');
                                blank(&mut bare, '#');
                                i += 1;
                            }
                            break;
                        }
                    }
                    continue;
                }
            }
            // A string.
            if c == '"' {
                code.push(c);
                blank(&mut bare, c);
                i += 1;
                while let Some(c) = at(i) {
                    code.push(c);
                    blank(&mut bare, c);
                    i += 1;
                    if c == '\\' {
                        if let Some(next) = at(i) {
                            code.push(next);
                            blank(&mut bare, next);
                            i += 1;
                        }
                    } else if c == '"' {
                        break;
                    }
                }
                continue;
            }
            // A char literal ('x', '\n', '\u{..}'), not a lifetime.
            if c == '\'' {
                let len = if at(i + 1) == Some('\\') {
                    (i + 3..chars.len())
                        .find(|&k| at(k) == Some('\''))
                        .map(|k| k - i + 1)
                } else if at(i + 2) == Some('\'') {
                    Some(3)
                } else {
                    None
                };
                if let Some(len) = len {
                    for k in i..i + len {
                        let c = at(k).unwrap_or(' ');
                        code.push(c);
                        blank(&mut bare, c);
                    }
                    i += len;
                    continue;
                }
            }
            code.push(c);
            bare.push(c);
            i += 1;
        }
        Self { code, bare }
    }

    /// The byte ranges of every `#[cfg(test)]` attribute and the item it
    /// gates: up to the first `;` or `,` outside brackets (an item, a
    /// field, an arm), or through the block that opens first. Angle
    /// brackets are not tracked, so a gated generic item may end early:
    /// that over-scans (a false failure), never under-scans.
    fn test_regions(&self) -> Vec<std::ops::Range<usize>> {
        let bytes = self.bare.as_bytes();
        let mut out = Vec::new();
        let mut from = 0;
        // A test helper of a crate below is also gated by its `test-support`
        // feature (in `bare` the feature's name is blank).
        let attribute_from = |from: usize| {
            let rest = self.bare.get(from..)?;
            ["#[cfg(test)]", "#[cfg(any(test, feature = "]
                .iter()
                .filter_map(|attr| rest.find(attr).map(|at| (at, attr.len())))
                .min()
        };
        while let Some((found, len)) = attribute_from(from) {
            let start = from + found;
            // Past the attribute: its closing bracket.
            let mut k = start + len;
            if !self.bare.get(start..k).is_some_and(|a| a.ends_with(']')) {
                k += self
                    .bare
                    .get(k..)
                    .and_then(|s| s.find(']'))
                    .map_or(0, |at| at + 1);
            }
            let mut nest = 0_i32;
            let mut end = bytes.len();
            while let Some(&b) = bytes.get(k) {
                match b {
                    b'(' | b'[' => nest += 1,
                    b')' | b']' => nest -= 1,
                    b';' | b',' if nest == 0 => {
                        end = k + 1;
                        break;
                    }
                    // The enclosing block closes: a gated last field or arm.
                    b'}' if nest == 0 => {
                        end = k;
                        break;
                    }
                    b'{' if nest == 0 => {
                        let mut depth = 0_i32;
                        while let Some(&b) = bytes.get(k) {
                            if b == b'{' {
                                depth += 1;
                            } else if b == b'}' {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            k += 1;
                        }
                        end = k + 1;
                        break;
                    }
                    _ => {}
                }
                k += 1;
            }
            out.push(start..end.min(bytes.len()));
            from = end.max(start + 1);
        }
        out
    }

    /// `code` with `regions` blanked.
    fn code_without(&self, regions: &[std::ops::Range<usize>]) -> String {
        let mut bytes = self.code.clone().into_bytes();
        for r in regions {
            for b in bytes.get_mut(r.clone()).into_iter().flatten() {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Every `mod name;` (not an inline `mod name { … }`), with the
    /// `#[path]` written just before it.
    fn mod_decls(&self) -> Vec<ModDecl> {
        let bare = self.bare.as_bytes();
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(found) = self.bare.get(from..).and_then(|s| s.find("mod ")) {
            let at = from + found;
            from = at + 4;
            let word_start = at == 0
                || !at
                    .checked_sub(1)
                    .and_then(|before| bare.get(before))
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
            if !word_start {
                continue;
            }
            let rest = self.bare.get(at + 4..).unwrap_or("");
            let name: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let after = rest
                .trim_start()
                .get(name.len()..)
                .unwrap_or("")
                .trim_start();
            if name.is_empty() || !after.starts_with(';') {
                continue;
            }
            // `#[path = "…"]` on the lines just above (strings live in
            // `code`, not `bare`).
            let above = self.code.get(..at).unwrap_or("");
            let above = above.rsplit_once('\n').map_or("", |(lines, _)| lines);
            let attrs: Vec<&str> = above
                .lines()
                .rev()
                .map(str::trim)
                .skip_while(|l| l.is_empty())
                .take_while(|l| l.starts_with("#["))
                .collect();
            let path = attrs.iter().find_map(|a| {
                let a = a
                    .strip_prefix("#[path")?
                    .trim_start()
                    .strip_prefix('=')?
                    .trim();
                let a = a.strip_prefix('"')?;
                a.split_once('"').map(|(p, _)| p.to_owned())
            });
            out.push(ModDecl { at, name, path });
        }
        out
    }
}

// ---------------------------------------------------------------------------
// The behavioural test
// ---------------------------------------------------------------------------

/// The child's switch; set only by the parent below.
const CHILD_VAR: &str = "EDEN_TEST_PORTABLE_CHILD";
/// The child test's name, as the harness filters it.
const CHILD_TEST: &str = "launcher::profile::tests::portable_child";

/// Every file under `root` (relative path → bytes) and every folder.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("read dir") {
            let path = entry.expect("entry").path();
            let rel = path.strip_prefix(root).expect("under root").to_path_buf();
            if path.is_dir() {
                out.insert(rel, None);
                dirs.push(path);
            } else {
                out.insert(rel, Some(std::fs::read(&path).expect("read")));
            }
        }
    }
    out
}

/// A fresh temp folder.
fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-portable-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The behavioural test: a portable Eden folder in temp A (this test
/// binary hard-linked or copied there, the marker beside it), every platform
/// variable (`LOCALAPPDATA`, `XDG_DATA_HOME`, `HOME`, `USERPROFILE`,
/// `APPDATA`) and the temp variables pointing at a **writable** temp B, the
/// rest of the environment cleared. The child resolves its profile as
/// `main` does, then saves a setting, writes a chat line, saves the
/// pipeline cache, writes its run log and an exit line, and exits. B is
/// byte-identical afterwards; A's `EdenData` has each file.
///
/// Fixture: B holds a sentinel file, so "unchanged" is a comparison of a
/// non-empty tree, and it is writable, so a leak lands rather than fails.
/// Fails when `exit_log::path` points at the platform folder
/// (`setup::profile::legacy_dir`), or when `resolve_process` ignores the
/// marker.
#[test]
fn a_portable_profile_writes_nothing_outside_its_folder() {
    let a = temp("a");
    let b = temp("b");
    std::fs::write(b.join("sentinel.txt"), b"before").expect("sentinel");
    let exe = std::env::current_exe().expect("this test binary");
    let copy = a.join(exe.file_name().expect("a file name"));
    std::fs::hard_link(&exe, &copy)
        .or_else(|_| std::fs::copy(&exe, &copy).map(|_| ()))
        .expect("the binary in A");
    std::fs::write(a.join(PORTABLE_MARKER), b"").expect("marker");
    let before = snapshot(&b);

    let mut child = Command::new(&copy);
    child.env_clear();
    for var in [
        "LOCALAPPDATA",
        "XDG_DATA_HOME",
        "HOME",
        "USERPROFILE",
        "APPDATA",
    ] {
        child.env(var, &b);
    }
    for var in ["TEMP", "TMP", "TMPDIR"] {
        child.env(var, &b);
    }
    // Not a data folder: Windows itself needs it to start some services.
    if let Some(root) = std::env::var_os("SystemRoot") {
        child.env("SystemRoot", root);
    }
    child.env(CHILD_VAR, "1");
    child.args(["--exact", CHILD_TEST, "--ignored", "--test-threads=1"]);
    let out = child.output().expect("the child ran");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "child failed:\n{stdout}\n{stderr}");
    assert!(
        stdout.contains("1 passed"),
        "the child test did not run (a filter that matches nothing passes):\n{stdout}"
    );

    assert_eq!(
        snapshot(&b),
        before,
        "nothing may change outside the Eden folder"
    );
    let data = a.join(PORTABLE_DIR);
    assert!(data.join("eden.toml").is_file(), "the settings save");
    assert!(
        data.join("pipeline-cache.bin").is_file(),
        "the pipeline cache"
    );
    let logs = data.join("logs");
    assert!(logs.join("eden-exit.log").is_file(), "the exit line");
    assert!(
        !logs.join("running.txt").exists(),
        "an orderly exit removed the marker"
    );
    let run_logs = std::fs::read_dir(&logs)
        .expect("logs")
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(crate::log_file::is_run_log)
        })
        .count();
    assert_eq!(run_logs, 1, "one run log");
    let chat = std::fs::read_dir(data.join("Chat"))
        .expect("the chat dir")
        .filter_map(Result::ok)
        .any(|e| e.path().join("chat.txt").is_file());
    assert!(chat, "the chat line");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// The child half of [`a_portable_profile_writes_nothing_outside_its_folder`];
/// does nothing unless that test started it.
#[test]
#[ignore = "run by a_portable_profile_writes_nothing_outside_its_folder in a child process"]
fn portable_child() {
    if std::env::var_os(CHILD_VAR).is_none() {
        return;
    }
    let profile = super::resolve_process(None).expect("the portable profile");
    assert_eq!(profile.origin(), ProfileOrigin::PortableMarker);
    let root = profile.root().to_path_buf();
    super::install(Ok(profile));
    crate::chat_feed::prefs::migrate(&root);
    super::export_container(None).expect("the container order");
    let logs = super::logs_dir().expect("the logs folder");
    crate::log_file::open(&logs, &crate::version::header_line(Some(root.as_path())))
        .expect("the run log");
    crate::launcher::crash::start();

    // A settings save, through the store every pref writer uses.
    let store = crate::chat_feed::prefs::resolved_store().expect("the store");
    crate::chat_feed::prefs::write_key(&store, "ChatState", "2");
    // A chat line.
    let chat = crate::chat_feed::disk::resolved_root().expect("the chat dir");
    let account = eden_client::session::flow::AccountId([0xA1; 16]);
    crate::chat_feed::disk::save(
        &crate::chat_feed::disk::account_file(&chat, account),
        &crate::chat_feed::disk::one_line_keep(),
        &mut crate::saved_file::Held::default(),
    );
    // A pipeline-cache save: the file the renderer is given. With no device
    // the renderer's save writes nothing, so the bytes a device's save
    // would write are put at that path (a device save is a GPU test).
    let cache = crate::pipeline_cache_file::file().expect("the cache file");
    eden_render::pipeline_cache::set_file(Some(cache.clone()));
    let _nothing_without_a_device = eden_render::pipeline_cache::save();
    std::fs::write(&cache, b"pipeline cache stand-in").expect("the cache bytes");
    // An exit line, and the orderly exit.
    crate::exit_log::record(&format_args!("portable child: exit"));
    crate::launcher::crash::orderly_exit();
}

/// Each file's override variable wins over the profile, and with no
/// profile installed (this test process never installs one) a file without
/// its override is `None`: a unit test touches no user file.
///
/// Fails when `local_file` consults the profile first.
#[test]
fn an_override_wins_and_no_profile_is_no_file() {
    assert!(super::get().is_none(), "a test build installs no profile");
    assert_eq!(
        super::local_file("EDEN_TEST_SURELY_UNSET_9F2C", "x.txt"),
        None
    );
    // `PATH` is set in every test environment: as an override it names
    // itself, whatever the profile.
    let path = std::env::var("PATH").expect("PATH is set");
    if !path.is_empty() {
        assert_eq!(
            super::local_file("PATH", "x.txt"),
            Some(PathBuf::from(path))
        );
    }
}

/// The system `Guid`
/// record resolves under each profile's root, so two profiles get two
/// records. The name is `ui_flow/live.rs`'s `SYSTEM_GUID_FILE`, which
/// `live_sources` hands to [`super::data_file`], whose profile arm is
/// `Profile::file`.
///
/// Fails when `Profile::file` returns `name` alone (one shared record).
#[test]
fn each_profile_has_its_own_system_guid_record() {
    const FILE: &str = "system-guid.dat";
    let a = profile_with("guid-a", None);
    let b = profile_with("guid-b", None);
    let (ra, rb) = (a.file(FILE), b.file(FILE));
    assert_ne!(ra, rb, "two profiles, two records");
    assert_eq!(ra, a.root().join(FILE));
    assert_eq!(rb, b.root().join(FILE));
    let _ = std::fs::remove_dir_all(a.root());
    let _ = std::fs::remove_dir_all(b.root());
}

// ---------------------------------------------------------------------------
// The archive: one lookup, `EDEN_GAME_DAT` above `[paths] game_dat`
// ---------------------------------------------------------------------------

/// An absolute path that exists nowhere, spelled for a TOML literal string.
fn nowhere(name: &str) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(format!(r"D:\elsewhere\{name}"));
    #[cfg(not(windows))]
    return PathBuf::from(format!("/elsewhere/{name}"));
}

/// A profile at a temp root named by an absolute `--profile`, its
/// `eden.toml` holding `settings` when given.
fn profile_with(tag: &str, settings: Option<&str>) -> Profile {
    let root = temp(&format!("gwdat-{tag}"));
    if let Some(text) = settings {
        std::fs::write(root.join(SETTINGS_FILE), text).expect("settings");
    }
    let exe = temp(&format!("gwdat-{tag}-exe"));
    resolve_profile(Some(&root), &exe, |_| None).expect("an absolute --profile resolves")
}

/// The fixture's settings: `[paths] game_dat` AND `[paths] container`, so a
/// lookup reading the wrong key answers something and is caught.
fn both_paths() -> String {
    format!(
        "[paths]\ncontainer = '{}'\ngw_dat = '{}'\n",
        nowhere("eden.container").display(),
        nowhere("Gw.dat").display()
    )
}

/// An empty variable is still set, as `std::env::var_os` reports it: the
/// readers saw `Some("")` before the lookup and still do (no behaviour
/// change for a script that sets it empty).
///
/// Fails when an empty variable is filtered out.
#[test]
fn game_dat_an_empty_variable_still_wins() {
    let profile = profile_with("env-empty", Some(&both_paths()));
    let got = super::game_dat_from(Some(OsString::new()), None, Some(&profile)).expect("resolves");
    assert_eq!(got, Some(PathBuf::new()));
}

/// With the variable unset, `[paths] game_dat` answers (and not `[paths]
/// container`, which the fixture also holds).
///
/// Fails when an unset variable answers `Ok(None)` without reading the file, or
/// when `PathKey::Container` is read.
#[test]
fn game_dat_the_setting_answers_when_the_variable_is_unset() {
    let profile = profile_with("setting", Some(&both_paths()));
    let got = super::game_dat_from(None, None, Some(&profile)).expect("resolves");
    assert_eq!(got, Some(nowhere("Gw.dat")));
}

/// Neither: no variable and no `game_dat` (a settings file holding only the
/// container, a profile with no settings file, and no profile at all) is
/// `None`, never a default path.
///
/// Fails when an absent `game_dat` falls back to `[paths] container`.
#[test]
fn game_dat_neither_is_none() {
    let container_only = format!(
        "[paths]\ncontainer = '{}'\n",
        nowhere("eden.container").display()
    );
    let profile = profile_with("neither-container", Some(&container_only));
    assert_eq!(
        super::game_dat_from(None, None, Some(&profile)).expect("resolves"),
        None
    );
    let profile = profile_with("neither-nofile", None);
    assert_eq!(
        super::game_dat_from(None, None, Some(&profile)).expect("resolves"),
        None
    );
    assert_eq!(
        super::game_dat_from(None, None, None).expect("resolves"),
        None
    );
}

/// A relative stored path in a **portable** profile is under the profile
/// root (as `[paths] container` is), never the working directory: the
/// Eden folder is a temp folder, which the test's working directory is not.
///
/// Fails when `Profile::stored` returns a relative path as given.
#[test]
fn game_dat_a_relative_setting_is_under_the_portable_profile() {
    let eden = temp("gwdat-portable");
    std::fs::write(eden.join(PORTABLE_MARKER), b"").expect("marker");
    let profile = resolve_profile(None, &eden, |_| None).expect("the marker resolves");
    assert_eq!(profile.origin(), ProfileOrigin::PortableMarker);
    let root = eden.join(PORTABLE_DIR);
    std::fs::create_dir_all(&root).expect("EdenData");
    std::fs::write(
        root.join(SETTINGS_FILE),
        "[paths]\ngw_dat = '../Guild Wars/Gw_copy.dat'\n",
    )
    .expect("settings");
    let got = super::game_dat_from(None, None, Some(&profile)).expect("resolves");
    assert_eq!(got, Some(root.join("../Guild Wars/Gw_copy.dat")));
    let cwd = std::env::current_dir().expect("cwd");
    assert!(
        !got.as_deref().is_some_and(|p| p.starts_with(&cwd)),
        "not the working directory"
    );
}

/// A drive-relative stored path (`C:archive.dat`) is refused, as `[paths]
/// container`'s is: it is the working directory of some drive.
///
/// Fails when `Profile::stored` drops the `anchored` check.
#[cfg(windows)]
#[test]
fn game_dat_a_drive_relative_setting_is_refused() {
    let profile = profile_with(
        "drive-relative",
        Some("[paths]\ngw_dat = 'C:archive.dat'\n"),
    );
    let error = super::game_dat_from(None, None, Some(&profile)).expect_err("drive-relative");
    assert!(error.contains("[paths] gw_dat"), "names the key: {error}");
}

/// The in-memory hand-over: the launcher's value ranks between the
/// variable and the file. Fixture: the file names another archive, and the
/// launcher hands over "none set" (`Some(None)`), which must not fall
/// through to the file.
///
/// Fails when a handed `None` counts as "not handed" (`handed.flatten()`), or
/// when the handed value ranks above the variable.
#[test]
fn game_dat_the_launchers_value_ranks_between_the_variable_and_the_file() {
    let profile = profile_with("handed", Some(&both_paths()));
    let handed = Some(Some(PathBuf::from("handed.dat")));
    let env = Some(OsString::from("from-the-variable.dat"));
    let got = super::game_dat_from(env, handed.clone(), Some(&profile)).expect("resolves");
    assert_eq!(got, Some(PathBuf::from("from-the-variable.dat")));
    let got = super::game_dat_from(None, handed, Some(&profile)).expect("resolves");
    assert_eq!(got, Some(PathBuf::from("handed.dat")));
    let got = super::game_dat_from(None, Some(None), Some(&profile)).expect("resolves");
    assert_eq!(got, None, "the launcher said none; the file is not asked");
}
