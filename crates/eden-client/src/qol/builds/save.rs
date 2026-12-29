//! GWToolbox's build files written as GWToolbox
//! writes them (`BuildsWindow::SaveToFile` 637–661,
//! `HeroBuildsWindow` `SaveToFile`, `e5189c58c`): glaze `glz::write` with
//! `prettify` (3-space indent, `"key": value`, members in the struct's
//! declaration order, `BuildsWindow.h` 32–46, `HeroBuildsWindow.h` 43–66).
//!
//! Eden writes these files only into **its own** data folder (the copies it
//! reads, `eden-cli` `hud/builds.rs`), never into GWToolbox's.
//!
//! Assumed: glaze's string escapes are `\"`, `\\`, `\b`, `\f`, `\n`, `\r`, `\t`
//! and `\u00XX` for the other control characters; anything else is written raw
//! (UTF-8); an empty array is `[]`. The hero id is written as its number (glaze
//! writes an enum without `glz::meta` as its value).
//!
//! Source: file schema transcribed from GWToolbox++ `BuildsWindow.h` /
//! `HeroBuildsWindow.h`.

use std::fmt::Write as _;

use super::json::{self, Value};
use super::{BuildsError, TeamBuild};

/// A `herobuilds.json` group (`GroupEntry`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// `name`.
    pub name: String,
    /// `sort_order`.
    pub sort_order: u32,
}

/// One JSON value to write (the writer's own small tree; shared with
/// `qol::playstyle`).
pub(crate) enum Out<'a> {
    Str(&'a str),
    Num(u64),
    Bool(bool),
    /// A number already formatted (signed, fractional).
    Raw(&'a str),
    /// A number formatted on the spot.
    Number(String),
    Array(Vec<Out<'a>>),
    Object(Vec<(&'static str, Out<'a>)>),
}

fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn indent(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("   ");
    }
}

fn value(out: &mut String, v: &Out<'_>, depth: usize) {
    match v {
        Out::Str(s) => string(out, s),
        Out::Num(n) => {
            let _ = write!(out, "{n}");
        }
        Out::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Out::Raw(s) => out.push_str(s),
        Out::Number(s) => out.push_str(s),
        Out::Array(items) if items.is_empty() => out.push_str("[]"),
        Out::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth.saturating_add(1));
                value(out, item, depth.saturating_add(1));
            }
            indent(out, depth);
            out.push(']');
        }
        Out::Object(members) => {
            out.push('{');
            for (i, (key, item)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth.saturating_add(1));
                string(out, key);
                out.push_str(": ");
                value(out, item, depth.saturating_add(1));
            }
            if !members.is_empty() {
                indent(out, depth);
            }
            out.push('}');
        }
    }
}

pub(crate) fn text(v: &Out<'_>) -> String {
    let mut out = String::new();
    value(&mut out, v, 0);
    out
}

/// `BuildsWindow::SaveToFile`: `builds.json` with `preferred` (the
/// preferred skill orders' codes) and `teams` (player builds).
#[must_use]
pub fn builds_json(preferred: &[String], teams: &[TeamBuild]) -> String {
    let teams = teams
        .iter()
        .map(|t| {
            Out::Object(vec![
                ("name", Out::Str(&t.name)),
                ("ui_id", Out::Str(&t.ui_id)),
                ("show_numbers", Out::Bool(t.show_numbers)),
                (
                    "builds",
                    Out::Array(
                        t.builds
                            .iter()
                            .map(|b| {
                                Out::Object(vec![
                                    ("name", Out::Str(&b.name)),
                                    ("code", Out::Str(&b.code)),
                                    (
                                        "pcons",
                                        Out::Array(b.pcons.iter().map(|p| Out::Str(p)).collect()),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    text(&Out::Object(vec![
        (
            "preferred_skill_orders",
            Out::Array(preferred.iter().map(|c| Out::Str(c)).collect()),
        ),
        ("teambuilds", Out::Array(teams)),
    ]))
}

/// `HeroBuildsWindow::SaveToFile`: `herobuilds.json` with `teams` (hero
/// builds) and `groups`.
#[must_use]
pub fn hero_builds_json(teams: &[TeamBuild], groups: &[Group]) -> String {
    let teams = teams
        .iter()
        .map(|t| {
            Out::Object(vec![
                ("name", Out::Str(&t.name)),
                ("ui_id", Out::Str(&t.ui_id)),
                ("mode", Out::Num(u64::from(t.mode))),
                ("group", Out::Str(&t.group)),
                (
                    "builds",
                    Out::Array(
                        t.builds
                            .iter()
                            .map(|b| {
                                Out::Object(vec![
                                    ("name", Out::Str(&b.name)),
                                    ("code", Out::Str(&b.code)),
                                    ("hero_id", Out::Num(u64::from(b.hero))),
                                    ("show_panel", Out::Bool(b.show_panel)),
                                    ("behavior", Out::Num(u64::from(b.behavior))),
                                    ("disabled_skills", Out::Num(u64::from(b.disabled_skills))),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let groups = groups
        .iter()
        .map(|g| {
            Out::Object(vec![
                ("name", Out::Str(&g.name)),
                ("sort_order", Out::Num(u64::from(g.sort_order))),
            ])
        })
        .collect();
    text(&Out::Object(vec![
        ("teambuilds", Out::Array(teams)),
        ("groups", Out::Array(groups)),
    ]))
}

fn root(file: &str) -> Result<Value, BuildsError> {
    let root = json::parse(file)?;
    if matches!(root, Value::Object(_)) {
        Ok(root)
    } else {
        Err(BuildsError::NotAnObject)
    }
}

/// `LoadFromJson`'s `preferred_skill_orders` (the codes, in file order).
///
/// # Errors
///
/// [`BuildsError`]: not JSON, or not an object.
pub fn parse_preferred(file: &str) -> Result<Vec<String>, BuildsError> {
    Ok(root(file)?
        .get("preferred_skill_orders")
        .map_or_default(Value::items)
        .iter()
        .filter_map(Value::as_str)
        .take(super::MAX_TEAMS)
        .map(str::to_owned)
        .collect())
}

/// `herobuilds.json`'s `groups`.
///
/// # Errors
///
/// [`BuildsError`]: not JSON, or not an object.
pub fn parse_groups(file: &str) -> Result<Vec<Group>, BuildsError> {
    Ok(root(file)?
        .get("groups")
        .map_or_default(Value::items)
        .iter()
        .take(super::MAX_TEAMS)
        .map(|g| Group {
            name: g
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            sort_order: g.get("sort_order").and_then(Value::as_u32).unwrap_or(0),
        })
        .collect())
}

#[cfg(test)]
mod tests;
