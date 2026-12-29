//! The prefs file: its lines read into the model and written back.
use std::fmt::Write as _;

use super::{
    EdenPref, OptionsPrefs, PrefId, SPECS, breakout, clamp, current_key, save, specs,
    toolbox_window,
};

/// The prefs file's first line (shared with `eden-cli`'s chat state).
pub const HEADER: &str = "eden-prefs 1";

/// A per-character line's prefix: `@<character key> <Key> <value>`.
pub const CHARACTER_LINE: char = '@';

/// The hidden HUD windows' line: `HiddenWindows 4,7,34` (window pref ids,
/// decimal). Eden's key; the client keeps the bit in each window's ACCT pref
/// record.
pub const HIDDEN_WINDOWS_KEY: &str = "HiddenWindows";

/// The open dialog windows' line: `OpenWindows 70` ([`PrefId::WindowOpen`],
/// decimal). Eden's key, as [`HIDDEN_WINDOWS_KEY`].
pub const OPEN_WINDOWS_KEY: &str = "OpenWindows";

impl OptionsPrefs {
    /// The prefs a file's text sets, and a note per line it skipped (a
    /// known key with a value that will not parse). A text with another
    /// first line sets nothing and says so.
    #[must_use]
    pub fn decode(text: &str) -> (Self, Vec<String>) {
        let mut prefs = Self::new();
        let mut notes = Vec::new();
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some(HEADER) {
            notes.push(format!("not an `{HEADER}` file"));
            return (prefs, notes);
        }
        for line in lines.map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(rest) = line.strip_prefix(CHARACTER_LINE) {
                prefs.decode_character_line(rest, &mut notes);
                continue;
            }
            let (key, raw) = line.split_once(' ').unwrap_or((line, ""));
            if key == HIDDEN_WINDOWS_KEY || key == OPEN_WINDOWS_KEY {
                for window in raw.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    match window.parse::<u8>() {
                        Ok(w) if key == HIDDEN_WINDOWS_KEY => {
                            prefs.hidden.insert(w);
                        }
                        Ok(w) => {
                            prefs.open.insert(w);
                        }
                        Err(_) => notes.push(format!("{key} {window:?}")),
                    }
                }
                continue;
            }
            // Eden's earlier quest path width: whole pixels.
            if key == specs::OLD_QUEST_THICKNESS_KEY {
                match raw.trim().parse::<u16>() {
                    Ok(px) => {
                        let bits = f32::from(px).to_bits();
                        prefs.set(PrefId::Eden(EdenPref::QuestPathWidth), bits);
                        prefs.set(PrefId::Eden(EdenPref::QuestPathWidthPixels), 1);
                    }
                    Err(_) => notes.push(format!("{key} {raw:?}")),
                }
                continue;
            }
            let number = || raw.trim().parse::<u32>().ok();
            let mut key = key;
            let read = if key.starts_with(breakout::KEY_PREFIX) {
                breakout::parse(key, raw)
            } else if let Some(id @ PrefId::ToolboxWindow(..)) = toolbox_window::parse_key(key) {
                // A key per setting.
                number().map(|value| (id, value))
            } else if key == toolbox_window::KEY {
                // The first form, one key for all (still read).
                toolbox_window::parse(raw)
            } else {
                key = current_key(key);
                let Some(spec) = SPECS.iter().find(|s| s.key == key && saved(s.id)) else {
                    continue;
                };
                number().map(|value| (spec.id, value))
            };
            match read {
                Some((id, value)) => {
                    prefs.set(id, value);
                }
                None => notes.push(format!("{key} {raw:?}")),
            }
        }
        (prefs, notes)
    }

    /// `<character key> <Key> <value>`: a CHAR pref of one character. A key
    /// that is not a CHAR pref's, or a value that will not parse, is noted.
    fn decode_character_line(&mut self, rest: &str, notes: &mut Vec<String>) {
        let mut parts = rest.split_whitespace();
        let (Some(character), Some(key), Some(raw)) = (parts.next(), parts.next(), parts.next())
        else {
            notes.push(format!("{CHARACTER_LINE}{rest:?}"));
            return;
        };
        let key = current_key(key);
        let Some(spec) = SPECS
            .iter()
            .find(|s| s.key == key && save::is_char_pref(s.id))
        else {
            return;
        };
        match raw.parse::<u32>() {
            Ok(value) => {
                self.per_char
                    .entry(character.to_owned())
                    .or_default()
                    .insert(spec.id, clamp(spec.domain, value));
            }
            Err(_) => notes.push(format!("{CHARACTER_LINE} {key} {raw:?}")),
        }
    }

    /// `old`'s text with this model's set prefs written over it: the header
    /// first, every line it does not own kept in order, then one line per
    /// set pref, then each character's CHAR prefs as `@<key> <Key> <value>`.
    #[must_use]
    pub fn merge_into(&self, old: &str) -> String {
        let mut text = format!("{HEADER}\n");
        let mut lines = old.lines();
        if lines.next().map(str::trim) == Some(HEADER) {
            for line in lines.map(str::trim).filter(|l| !l.is_empty()) {
                let key = line.split_once(' ').map_or(line, |(k, _)| k);
                if key != HIDDEN_WINDOWS_KEY
                    && key != OPEN_WINDOWS_KEY
                    && key != toolbox_window::KEY
                    && !key.starts_with(breakout::KEY_PREFIX)
                    && toolbox_window::parse_key(key).is_none()
                    && !key.starts_with(CHARACTER_LINE)
                    && key != specs::OLD_QUEST_THICKNESS_KEY
                    && !specs::ERASED_KEYS.contains(&key)
                    && !SPECS.iter().any(|s| s.key == current_key(key))
                {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
        for spec in SPECS.iter().filter(|s| saved(s.id)) {
            if let Some(value) = self.set.get(&spec.id) {
                text.push_str(spec.key);
                text.push(' ');
                text.push_str(&value.to_string());
                text.push('\n');
            }
        }
        for (&id, value) in &self.set {
            if let PrefId::ToolboxWindow(slot, field) = id {
                let _ = writeln!(text, "{} {value}", toolbox_window::key_of(slot, field));
            }
            if let PrefId::Breakout(slot, field) = id {
                let _ = writeln!(text, "{} {value}", breakout::key(slot, field));
            }
        }
        for (key, set) in [
            (HIDDEN_WINDOWS_KEY, &self.hidden),
            (OPEN_WINDOWS_KEY, &self.open),
        ] {
            if !set.is_empty() {
                let list: Vec<String> = set.iter().map(u8::to_string).collect();
                text.push_str(key);
                text.push(' ');
                text.push_str(&list.join(","));
                text.push('\n');
            }
        }
        for (character, own) in &self.per_char {
            for spec in SPECS {
                if let Some(value) = own.get(&spec.id) {
                    let _ = writeln!(text, "{CHARACTER_LINE}{character} {} {value}", spec.key);
                }
            }
        }
        text
    }
}

/// Whether a pref goes to the file. The forced climate does not, as GWToolbox
/// d67747b9b keeps `auto_climate_override` at run time only
/// (`WeatherModule.cpp` 241: "not saved"); a session starts with none, and a
/// line an older file holds is neither read nor written back.
fn saved(id: PrefId) -> bool {
    id != PrefId::Eden(EdenPref::WeatherClimate)
}
