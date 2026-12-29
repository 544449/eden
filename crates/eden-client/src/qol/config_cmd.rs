//! GWToolbox's `/config` (`ChatCommands.cpp` `CmdConfig`
//! 1270–1346, `SlugifySection` 1073–1078, `SettingSlug`,
//! `SettingValueSyntax`, `SettingValueToString`, `SettingValueFromString`
//! 1080–1222) over Eden's own switches.
//!
//! **The registry** ([`entries`]): GWToolbox's `SettingsRegistry` holds
//! `(section, key, type, ptr)` per module setting; Eden's counterpart is
//! the Options model's `EdenPref` rows (`crate::options::SPECS`), each a
//! `(section, key)`: section `eden`, key the row's file key without its
//! `Eden` prefix (`EdenRetryMapTravel` → `RetryMapTravel`), a bool for a
//! `Domain::Bool` row, else a number. **OURS**: the one section (GWToolbox
//! names its modules); the client's own prefs are `/pref`'s; the Options
//! lists (multi-line) are not settings here.
//!
//! **`load`** reads Eden's prefs file (the saved value); **`toggle`**
//! flips between the given value and the saved one, as GWToolbox's.
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatCommands.cpp`.

use crate::options::{Domain, PrefId, SPECS};

/// `CmdConfig`'s syntax line.
pub const SYNTAX: &str = "/config set|get|toggle|load [section key [value]]...";
/// The one section Eden's switches sit in.
pub const SECTION: &str = "eden";
/// The file keys' prefix the key drops.
const KEY_PREFIX: &str = "Eden";

/// The four subcommands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// `set`.
    Set,
    /// `get`.
    Get,
    /// `toggle`.
    Toggle,
    /// `load`.
    Load,
}

/// One registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its section ([`SECTION`]).
    pub section: &'static str,
    /// Its key, as written (the file key without `Eden`).
    pub key: &'static str,
    /// The switch.
    pub id: PrefId,
    /// `SettingsRegistry::Type::Bool` (else `Uint`).
    pub boolean: bool,
}

impl Entry {
    /// `SettingSlug`: `section.key`, lowercase.
    #[must_use]
    pub fn slug(&self) -> String {
        format!(
            "{}.{}",
            slugify_section(self.section),
            self.key.to_lowercase()
        )
    }

    /// `SettingValueSyntax`.
    #[must_use]
    pub const fn syntax(&self) -> &'static str {
        if self.boolean {
            "[on|off|toggle]"
        } else {
            "<number>"
        }
    }

    /// `SettingValueToString` of `value`.
    #[must_use]
    pub fn show(&self, value: u32) -> String {
        if self.boolean {
            if value != 0 { "on" } else { "off" }.to_owned()
        } else {
            value.to_string()
        }
    }

    /// `SettingValueFromString(value)` over `current`: the new value, or
    /// `None` when the word does not parse.
    #[must_use]
    pub fn parse(&self, value: &str, current: u32) -> Option<u32> {
        if self.boolean {
            match value.to_lowercase().as_str() {
                "on" | "1" | "true" => Some(1),
                "off" | "0" | "false" => Some(0),
                "toggle" => Some(u32::from(current == 0)),
                _ => None,
            }
        } else {
            crate::qol::dialog::parse_uint(value, 10)
        }
    }
}

/// `SlugifySection`: lowercase, a space to `_`.
#[must_use]
pub fn slugify_section(section: &str) -> String {
    section.to_lowercase().replace(' ', "_")
}

/// Every Eden switch as a registry entry, in the model's order.
#[must_use]
pub fn entries() -> Vec<Entry> {
    SPECS
        .iter()
        .filter(|s| matches!(s.id, PrefId::Eden(_)))
        .map(|s| Entry {
            section: SECTION,
            key: s.key.strip_prefix(KEY_PREFIX).unwrap_or(s.key),
            id: s.id,
            boolean: matches!(s.domain, Domain::Bool),
        })
        .collect()
}

/// `FindSettingEntry(section_slug, key_lower)`.
#[must_use]
pub fn find(section: &str, key: &str) -> Option<Entry> {
    let (section, key) = (slugify_section(section), key.to_lowercase());
    entries()
        .into_iter()
        .find(|e| e.key.to_lowercase() == key && slugify_section(e.section) == section)
}

/// What `/config` did: the writes, in order, and its lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// `(switch, value)` to write.
    pub writes: Vec<(PrefId, u32)>,
    /// The lines (GWToolbox's `Log::Error` / `Warning` / `Info`).
    pub lines: Vec<String>,
}

/// `CmdConfig` over `args` (the words after the command): `current` reads
/// a switch's live value, `saved` its value in Eden's prefs file.
#[must_use]
pub fn run(
    args: &[String],
    current: &dyn Fn(PrefId) -> u32,
    saved: &dyn Fn(PrefId) -> u32,
) -> Outcome {
    let mut out = Outcome::default();
    // GWToolbox's `argc`: the words, the command itself counted.
    let word_count = args.len().saturating_add(1);
    let syntax = |mut out: Outcome| {
        out.lines.push(SYNTAX.to_owned());
        out
    };
    if word_count < 4 {
        return syntax(out);
    }
    let action = match args.first().map(|a| a.to_lowercase()).as_deref() {
        Some("set") => Action::Set,
        Some("get") => Action::Get,
        Some("toggle") => Action::Toggle,
        Some("load") => Action::Load,
        _ => return syntax(out),
    };
    let tuple = match action {
        Action::Set | Action::Toggle => {
            if word_count % 3 != 2 {
                return syntax(out);
            }
            3
        }
        Action::Get | Action::Load => {
            if !word_count.is_multiple_of(2) {
                return syntax(out);
            }
            2
        }
    };
    // Values written so far this command (a later tuple reads them).
    let mut live: Vec<(PrefId, u32)> = Vec::new();
    let now = |live: &[(PrefId, u32)], id: PrefId| {
        live.iter()
            .rev()
            .find(|(i, _)| *i == id)
            .map_or_else(|| current(id), |&(_, v)| v)
    };
    for chunk in args.get(1..).unwrap_or_default().chunks(tuple) {
        let (Some(section), Some(key)) = (chunk.first(), chunk.get(1)) else {
            continue;
        };
        let Some(entry) = find(section, key) else {
            out.lines.push(format!(
                "ignoring unknown setting '{} {}'",
                slugify_section(section),
                key.to_lowercase()
            ));
            continue;
        };
        let before = now(&live, entry.id);
        let value = match action {
            Action::Get => before,
            Action::Load => saved(entry.id),
            Action::Set => {
                let word = chunk.get(2).map_or("", String::as_str);
                let Some(v) = entry.parse(word, before) else {
                    out.lines.push(format!(
                        "invalid value for '{}', expected {}",
                        entry.slug(),
                        entry.syntax()
                    ));
                    continue;
                };
                v
            }
            // Between the given value and the saved one.
            Action::Toggle => {
                let stored = saved(entry.id);
                if stored == before {
                    let word = chunk.get(2).map_or("", String::as_str);
                    let Some(v) = entry.parse(word, stored) else {
                        out.lines.push(format!(
                            "invalid value for '{}', expected {}",
                            entry.slug(),
                            entry.syntax()
                        ));
                        continue;
                    };
                    v
                } else {
                    stored
                }
            }
        };
        if value != before {
            out.writes.push((entry.id, value));
            live.push((entry.id, value));
        }
        out.lines.push(format!(
            "[{}] {} = {}",
            entry.section,
            entry.key,
            entry.show(value)
        ));
    }
    out
}

/// `/tb_setting`'s command word
/// (`settings_via_chat_commands_cmd`, `ChatCommands.cpp` 1062).
pub const TB_SETTING: &str = "tb_setting";
/// `CmdSettingViaChatCommand`'s syntax line (1217).
pub const TB_SETTING_SYNTAX: &str = "Syntax: '/tb_setting <name> [value]'";
/// The help list's most lines for a filter (`max_shown`, 1720).
pub const HELP_MAX: usize = 100;

/// `ResolveSettingEntry(arg_lower)` (1117-1151): the entry whose slug is
/// `arg`, else the one whose key is, else the one slug containing it; the
/// warning lines when none or several match.
///
/// # Errors
///
/// GWToolbox's `Log::Warning` lines: none found, or the matches (at most
/// ten).
pub fn resolve(arg: &str) -> Result<Entry, Vec<String>> {
    let arg = arg.to_lowercase();
    let all = entries();
    if let Some(e) = all.iter().find(|e| e.slug() == arg) {
        return Ok(*e);
    }
    let keys: Vec<&Entry> = all.iter().filter(|e| e.key.to_lowercase() == arg).collect();
    if let [one] = keys.as_slice() {
        return Ok(**one);
    }
    let partial: Vec<&Entry> = all.iter().filter(|e| e.slug().contains(&arg)).collect();
    match partial.as_slice() {
        [one] => Ok(**one),
        [] => Err(vec![format!("No setting found matching '{arg}'")]),
        many => {
            let mut lines = vec![format!("'{arg}' matches {} settings:", many.len())];
            lines.extend(many.iter().take(10).map(|e| format!("  {}", e.slug())));
            Err(lines)
        }
    }
}

/// `CmdSettingViaChatCommand` (1214-1247) over `args` (the words after the
/// command): a switch without a value toggles, a value sets it; the line
/// `slug = value`.
#[must_use]
pub fn tb_setting(args: &[String], current: &dyn Fn(PrefId) -> u32) -> Outcome {
    let mut out = Outcome::default();
    let Some(name) = args.first() else {
        out.lines.push(TB_SETTING_SYNTAX.to_owned());
        return out;
    };
    let entry = match resolve(name) {
        Ok(e) => e,
        Err(lines) => {
            out.lines = lines;
            return out;
        }
    };
    let before = current(entry.id);
    let value = match args.get(1) {
        None if entry.boolean => u32::from(before == 0),
        None => before,
        Some(word) => {
            let Some(v) = entry.parse(word, before) else {
                out.lines.push(format!(
                    "Syntax: '/tb_setting {} {}'",
                    entry.slug(),
                    entry.syntax()
                ));
                return out;
            };
            v
        }
    };
    if value != before {
        out.writes.push((entry.id, value));
    }
    out.lines
        .push(format!("{} = {}", entry.slug(), entry.show(value)));
    out
}

/// `DrawToolboxSettingChatCommandsHelp`'s list for `filter` (1711-1736):
/// `'/tb_setting <slug> <syntax>'` for each entry whose slug or key holds
/// it (case aside), at most [`HELP_MAX`] then a "more" line; a line saying
/// none match; nothing for an empty filter (GWToolbox's sections then show
/// collapsed).
#[must_use]
pub fn help_lines(filter: &str) -> Vec<String> {
    let filter = filter.trim().to_lowercase();
    if filter.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for e in entries() {
        if !e.slug().contains(&filter) && !e.key.to_lowercase().contains(&filter) {
            continue;
        }
        if lines.len() >= HELP_MAX {
            lines.push("... more results hidden, refine the filter".to_owned());
            return lines;
        }
        lines.push(format!("'/{TB_SETTING} {} {}'", e.slug(), e.syntax()));
    }
    if lines.is_empty() {
        lines.push("No settings match the filter".to_owned());
    }
    lines
}

#[cfg(test)]
mod tests;
