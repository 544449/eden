//! The bug report's archive (`/bug`, Ctrl+Shift+F9; the window is
//! `eden_ui::game::bug_report`): what was grabbed when the window opened,
//! and the one `.zip` Save writes in the captures folder.
//!
//! | Entry | What |
//! |---|---|
//! | [`REPORT_TXT`] | the note at the top, which Eden ran on what ([`machine`]), the last refused play ([`refused`]), then the triage report (`crate::triage`) |
//! | [`SCREENSHOT_PNG`] | the presented frame, interface included |
//! | [`SCENE_PNG`] | the next frame with the interface hidden: the 3D view alone |
//!
//! | [`LOG_TXT`] | opt-in: this run's log, its last [`LOG_TAIL_LINES`] lines |
//! | `settings/<file>` | opt-in: Eden's settings files (`eden.toml` with its account, servers, folders and characters hidden, the lists file without its keys, tokens and names) |
//!
//! A shot that could not be read is left out, and the report says why. Every
//! text has home folders (`crate::launcher::crash::redact`) and e-mail
//! addresses ([`mask_emails`]) hidden; the remembered-login store, account
//! data and packet captures are never added.
//!
//! Eden-original; no reference-project provenance.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use eden_client::setup::settings::{SETTINGS_FILE, Settings};
use eden_ui::game::bug_report::OptIns;
pub(crate) use eden_ui::game::bug_report::mark::Mark;

pub(crate) mod machine;
pub(crate) mod refused;

/// The archive's file name before its stamp.
pub(crate) const ARCHIVE_PREFIX: &str = "eden-bug-";
/// The report's entry: the note, then the triage text.
pub(crate) const REPORT_TXT: &str = "report.txt";
/// The frame with its interface.
pub(crate) const SCREENSHOT_PNG: &str = "screenshot.png";
/// The 3D view alone.
pub(crate) const SCENE_PNG: &str = "scene.png";
/// The note's heading in [`REPORT_TXT`].
pub(crate) const NOTE_HEADING: &str = "=== note ===";

/// What was grabbed when the window opened.
#[derive(Debug)]
pub(crate) struct Captured {
    /// `YYYYMMDD_HHMMSS_mmm` (`crate::triage::stamp`).
    pub(crate) stamp: String,
    /// The triage report's text.
    pub(crate) text: String,
    /// The frame with its interface, or why there is none.
    pub(crate) ui: Result<eden_render::Screenshot, String>,
    /// The frame without it, or why there is none.
    pub(crate) scene: Result<eden_render::Screenshot, String>,
    /// The user's mark on the grabbed frame, once made.
    pub(crate) mark: Option<Mark>,
    /// Made on the login screen: nothing to mark there, so the report has no
    /// [`MARK_HEADING`].
    pub(crate) login: bool,
}

/// The mark's heading in [`REPORT_TXT`].
pub(crate) const MARK_HEADING: &str = "=== mark ===";
/// A rectangle's ray grid: this many rays a side at most ([`ray_grid`]).
pub(crate) const GRID_SIDE: u32 = 8;

/// [`REPORT_TXT`]'s mark line: where on `screenshot.png` the mark is, and
/// what the triage below was read at.
pub(crate) fn mark_line(mark: Option<Mark>) -> String {
    match mark {
        None => "none: the triage below is at the frame's centre (/bug) or the pointer \
                 (Ctrl+Shift+F9)"
            .to_owned(),
        Some(Mark::Point([x, y])) => {
            format!("point ({x}, {y}) px of {SCREENSHOT_PNG}; the triage below is read through it")
        }
        Some(Mark::Rect([x0, y0, x1, y1])) => format!(
            "rectangle ({x0}, {y0})-({x1}, {y1}) px of {SCREENSHOT_PNG} ({}x{}); the triage \
             below is read at its centre, then over a grid of {} rays inside it",
            x1.saturating_sub(x0),
            y1.saturating_sub(y0),
            ray_grid([x0, y0, x1, y1], GRID_SIDE).len()
        ),
    }
}

/// The pixels a rectangle `[x0, y0, x1, y1]` (far edges excluded) is read
/// through: up to `side` x `side` evenly spread, each at its cell's centre,
/// inside the rectangle, no pixel twice (a rectangle narrower than `side`
/// pixels gives one per column).
pub(crate) fn ray_grid([x0, y0, x1, y1]: [u32; 4], side: u32) -> Vec<[u32; 2]> {
    let axis = |a: u32, b: u32| -> Vec<u32> {
        let len = b.saturating_sub(a);
        let n = side.min(len);
        let mut v: Vec<u32> = (0..n)
            .map(|i| {
                let odd = u64::from(i).saturating_mul(2).saturating_add(1);
                let centre = odd
                    .saturating_mul(u64::from(len))
                    .checked_div(u64::from(n).saturating_mul(2))
                    .unwrap_or(0);
                a.saturating_add(u32::try_from(centre).unwrap_or(0))
            })
            .collect();
        v.dedup();
        v
    };
    let (xs, ys) = (axis(x0, x1), axis(y0, y1));
    ys.iter()
        .flat_map(|&y| xs.iter().map(move |&x| [x, y]))
        .collect()
}

/// A rectangle's centre pixel.
pub(crate) fn rect_centre([x0, y0, x1, y1]: [u32; 4]) -> [u32; 2] {
    [
        x0.saturating_add(x1.saturating_sub(x0) >> 1),
        y0.saturating_add(y1.saturating_sub(y0) >> 1),
    ]
}

/// The report's line for the grabbed frame (`shot`, `None` before one was
/// presented).
pub(crate) fn image_line(
    shot: Option<&Result<eden_render::Screenshot, String>>,
    ui_hidden: bool,
) -> String {
    match shot {
        Some(Ok(s)) => format!(
            "{SCREENSHOT_PNG} in this archive: the presented frame, {}x{}, {}",
            s.extent[0],
            s.extent[1],
            if ui_hidden {
                "the interface hidden (Ctrl+Shift+H)"
            } else {
                "interface included"
            }
        ),
        Some(Err(why)) => format!("no {SCREENSHOT_PNG}: {why}"),
        None => format!("no {SCREENSHOT_PNG}: no frame was presented"),
    }
}

/// The archive's file name for `stamp`.
pub(crate) fn archive_name(stamp: &str) -> String {
    format!("{ARCHIVE_PREFIX}{stamp}.zip")
}

/// [`REPORT_TXT`]'s text: the note under [`NOTE_HEADING`], the mark under
/// [`MARK_HEADING`], then `text`, the whole with home folders and e-mail
/// addresses hidden.
pub(crate) fn report_text(
    (note, mark): (&str, Option<Mark>),
    text: &str,
    env: impl Fn(&str) -> Option<String>,
) -> String {
    let mark = mark_line(mark);
    noted(note, &format!("{MARK_HEADING}\n{mark}\n\n{text}"), env)
}

/// `rest` after the note under [`NOTE_HEADING`], the whole [`hidden`].
fn noted(note: &str, rest: &str, env: impl Fn(&str) -> Option<String>) -> String {
    let note = if note.trim().is_empty() {
        "(no note)"
    } else {
        note.trim_end()
    };
    let whole = format!("{NOTE_HEADING}\n{note}\n\n{rest}");
    hidden(&whole, env)
}

/// `text` with home folders, the user's name in a path and e-mail addresses
/// hidden.
fn hidden(text: &str, env: impl Fn(&str) -> Option<String>) -> String {
    mask_emails(&crate::launcher::crash::redact(text, env))
}

/// The opt-in log's entry.
pub(crate) const LOG_TXT: &str = "log.txt";
/// The opt-in settings files' folder in the archive.
pub(crate) const SETTINGS_DIR: &str = "settings/";
/// The log's last lines the opt-in adds.
pub(crate) const LOG_TAIL_LINES: usize = 2000;
/// The most of the log read from its end, bytes (its last lines fit).
const LOG_TAIL_BYTES: u64 = 4 << 20;
/// The largest settings file added, bytes.
const SETTINGS_MAX_BYTES: u64 = 1 << 20;
/// What stands for an e-mail address.
pub(crate) const EMAIL_MARK: &str = "<email>";

/// An opt-in file as read when Save is pressed: its entry name and text.
pub(crate) type Extra = (String, String);

/// The last `lines` lines of the text file at `path` (at most
/// [`LOG_TAIL_BYTES`] from its end).
///
/// # Errors
///
/// A sentence naming `path`.
pub(crate) fn log_tail(path: &Path, lines: usize) -> Result<String, String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = std::fs::File::open(path).map_err(fail)?;
    let len = file.metadata().map_err(fail)?.len();
    let from = len.saturating_sub(LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(from)).map_err(fail)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(fail)?;
    let text = String::from_utf8_lossy(&bytes);
    let all: Vec<&str> = text.lines().collect();
    // A read from mid-file starts mid-line: that first piece goes.
    let skip = usize::from(from > 0);
    let start = all.len().saturating_sub(lines).max(skip);
    let mut out = all.get(start..).unwrap_or_default().join("\n");
    out.push('\n');
    Ok(out)
}

/// `text` with every e-mail address (`local@domain.tld`) replaced by
/// [`EMAIL_MARK`].
pub(crate) fn mask_emails(text: &str) -> String {
    let local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let domain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars.get(i) == Some(&'@') {
            let mut a = out.len();
            let tail: Vec<char> = out.chars().rev().take_while(|&c| local(c)).collect();
            a = a.saturating_sub(tail.iter().map(|c| c.len_utf8()).sum::<usize>());
            let mut j = i.saturating_add(1);
            while chars.get(j).is_some_and(|&c| domain(c)) {
                j = j.saturating_add(1);
            }
            let dom: String = chars
                .get(i.saturating_add(1)..j)
                .unwrap_or_default()
                .iter()
                .collect();
            let dom = dom.trim_end_matches('.');
            if !tail.is_empty() && dom.contains('.') && !dom.starts_with('.') {
                out.truncate(a);
                out.push_str(EMAIL_MARK);
                i = i.saturating_add(1).saturating_add(dom.chars().count());
                continue;
            }
        }
        if let Some(&c) = chars.get(i) {
            out.push(c);
        }
        i = i.saturating_add(1);
    }
    out
}

/// The opt-in files: this run's log's tail when `log` is `Some`, then each of
/// `settings` (an `eden.toml`: the login account, the servers and the folders
/// outside the home folder hidden, [`Settings::for_report`], and the
/// characters, [`hide_characters`]) and the lists file `lists` under
/// [`SETTINGS_DIR`], the lists file rewritten with its keys, tokens and names
/// emptied (`Lists::without_private`). A file that cannot be read, or a
/// settings file that does not parse, is named with why.
pub(crate) fn extras(
    log: Option<&Path>,
    settings: &[PathBuf],
    lists: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Vec<Extra> {
    let in_home = |path: &str| {
        crate::launcher::crash::redact(path, &env)
            .strip_prefix(crate::launcher::crash::HOME_MARK)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
    };
    let mut out = Vec::new();
    if let Some(path) = log {
        let text =
            log_tail(path, LOG_TAIL_LINES).unwrap_or_else(|why| format!("(not read: {why})\n"));
        out.push((LOG_TXT.to_owned(), text));
    }
    for path in settings {
        let text = settings_text(path)
            .and_then(|text| Settings::parse(&text).map_err(|e| format!("(not added: {e})\n")))
            .map_or_else(|why| why, |s| hide_characters(&s.for_report(in_home)));
        out.push((settings_entry(path), text));
    }
    if let Some(path) = lists {
        use eden_client::qol::lists::{decode, encode};
        let text = settings_text(path)
            .map_or_else(|why| why, |text| encode(&decode(&text).0.without_private()));
        out.push((settings_entry(path), text));
    }
    out
}

/// What the character in a per-character preference key becomes, before
/// its number: `@character1`, `@character2`, ...
pub(crate) const CHARACTER_MARK: &str = "character";

/// `text` (an `eden.toml`) with the character in each per-character
/// preference key (`"@<character> <Key>"`) replaced by [`CHARACTER_MARK`]
/// and a number, the same number for the same character, counted in the
/// order the file first names them. The preference itself stays readable.
pub(crate) fn hide_characters(text: &str) -> String {
    let at = eden_client::options::CHARACTER_LINE;
    let mut seen: Vec<String> = Vec::new();
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let key = line.trim_start();
        let indent = line
            .get(..line.len().saturating_sub(key.len()))
            .unwrap_or("");
        let hidden = ['"', '\''].into_iter().find_map(|quote| {
            let rest = key.strip_prefix(quote)?.strip_prefix(at)?;
            // The preference's own key is the quoted key's last word.
            let quoted = rest.get(..rest.find(quote)?)?;
            let (character, tail) = rest.split_at(quoted.rfind(char::is_whitespace)?);
            let n = seen
                .iter()
                .position(|c| c.as_str() == character)
                .unwrap_or_else(|| {
                    seen.push(character.to_owned());
                    seen.len().saturating_sub(1)
                });
            Some(format!(
                "{indent}{quote}{at}{CHARACTER_MARK}{}{tail}",
                n.saturating_add(1)
            ))
        });
        out.push_str(hidden.as_deref().unwrap_or(line));
    }
    out
}

/// A settings file's entry name: its file name under [`SETTINGS_DIR`].
fn settings_entry(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    format!("{SETTINGS_DIR}{name}")
}

/// A settings file's text.
///
/// # Errors
///
/// The line that stands in for it: too large, or not read.
fn settings_text(path: &Path) -> Result<String, String> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > SETTINGS_MAX_BYTES => Err(format!(
            "(not added: {} bytes, past {SETTINGS_MAX_BYTES})\n",
            m.len()
        )),
        _ => std::fs::read_to_string(path)
            .map_err(|e| format!("(not read: {}: {e})\n", path.display())),
    }
}

/// The archive's entries, in order: the report, each shot that exists
/// (PNG-encoded; a shot that will not encode is named in the report), then
/// the opt-in `extras`, home folders and e-mail addresses hidden.
pub(crate) fn entries(
    note: &str,
    captured: &Captured,
    extras: &[Extra],
    env: impl Fn(&str) -> Option<String>,
) -> Vec<(String, Vec<u8>)> {
    let mut missing = String::new();
    let mut pngs = Vec::new();
    for (name, shot) in [(SCREENSHOT_PNG, &captured.ui), (SCENE_PNG, &captured.scene)] {
        let encoded = shot.as_ref().map_err(Clone::clone).and_then(|s| {
            eden_render::png::rgba8_to_png(&s.rgba, s.extent).map_err(|e| e.to_string())
        });
        match encoded {
            Ok(png) => pngs.push((name.to_owned(), png)),
            Err(why) => {
                let _ = writeln!(missing, "no {name}: {why}");
            }
        }
    }
    let text = format!(
        "{}{}\n{}{missing}",
        machine::section(),
        refused::line(),
        captured.text
    );
    let report = if captured.login {
        noted(note, &text, &env)
    } else {
        report_text((note, captured.mark), &text, &env)
    };
    let mut out = vec![(REPORT_TXT.to_owned(), report.into_bytes())];
    out.extend(pngs);
    for (name, text) in extras {
        out.push((name.clone(), hidden(text, &env).into_bytes()));
    }
    out
}

/// Writes `entries` as a deflated `.zip` at `path`.
///
/// # Errors
///
/// A sentence naming `path`.
pub(crate) fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = std::fs::File::create(path).map_err(|e| fail(&e))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        zip.start_file(name.as_str(), options)
            .map_err(|e| fail(&e))?;
        zip.write_all(bytes).map_err(|e| fail(&e))?;
    }
    zip.finish().map_err(|e| fail(&e))?;
    Ok(())
}

/// Save: the archive for `note` and the opt-in `extras` in `dir` (created
/// when missing); its path.
///
/// # Errors
///
/// A sentence naming what could not be written.
pub(crate) fn save(
    dir: &Path,
    note: &str,
    captured: &Captured,
    extras: &[Extra],
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(archive_name(&captured.stamp));
    let entries = entries(
        note,
        captured,
        extras,
        crate::launcher::profile::process_env,
    );
    write_zip(&path, &entries)?;
    Ok(path)
}

/// The window's Save: the archive for `note` in the captures folder, with the
/// opt-ins as ticked read now (this run's log, Eden's settings files); its
/// path.
///
/// # Errors
///
/// As [`save`].
pub(crate) fn save_ticked(note: &str, opt: OptIns, captured: &Captured) -> Result<PathBuf, String> {
    let log = opt.log.then(crate::log_file::path).flatten();
    let (settings, lists): (Vec<PathBuf>, Option<PathBuf>) = if opt.settings {
        (
            crate::launcher::profile::data_file(SETTINGS_FILE)
                .into_iter()
                .collect(),
            crate::launcher::profile::data_file(crate::options::lists::STORE_FILE),
        )
    } else {
        (Vec::new(), None)
    };
    let extras = extras(
        log,
        &settings,
        lists.as_deref(),
        crate::launcher::profile::process_env,
    );
    let saved = save(&crate::triage::capture_dir(), note, captured, &extras);
    match &saved {
        Ok(path) => crate::report(&format_args!("bug report: wrote {}", path.display())),
        Err(error) => crate::report(&format_args!("bug report: not saved: {error}")),
    }
    saved
}

/// Open folder: the saved `zip` in the file manager.
pub(crate) fn open_folder(zip: &Path) {
    if let Some((program, arg)) = reveal_command(zip)
        && let Err(error) = std::process::Command::new(program).arg(arg).spawn()
    {
        crate::report(&format_args!("bug report: open folder: {error}"));
    }
}

/// The file manager command that shows the saved `zip`: on Windows its
/// folder with the file selected (`explorer /select,<path>`, the path in
/// the one argument, no shell), elsewhere its folder. `None` for a path with
/// no folder.
fn reveal_command(zip: &Path) -> Option<(&'static str, std::ffi::OsString)> {
    if cfg!(windows) {
        let mut arg = std::ffi::OsString::from(SELECT_ARG);
        arg.push(zip.as_os_str());
        return Some((crate::launcher::FILE_MANAGER, arg));
    }
    let dir = zip.parent()?;
    Some((crate::launcher::FILE_MANAGER, dir.as_os_str().to_owned()))
}

/// Explorer's switch that opens a file's folder with the file selected.
const SELECT_ARG: &str = "/select,";

#[cfg(test)]
mod tests;
