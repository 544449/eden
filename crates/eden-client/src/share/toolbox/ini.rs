//! `GWToolbox`'s older `.ini` files (`SimpleIni`'s format): `[section]` lines,
//! `key = value` lines, `;` and `#` comments. A section named twice is one; of
//! a key named twice the last counts.

/// The most lines read of one file.
const MAX_LINES: usize = 16_384;

/// A file's sections in their order, each with its keys in theirs.
#[derive(Clone, Debug, Default)]
pub(super) struct Ini {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    /// `text` read; a line that is neither a section, a key nor a comment is
    /// skipped.
    pub(super) fn parse(text: &str) -> Self {
        let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut at = None;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for line in text.lines().take(MAX_LINES) {
            let line = line.trim();
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                let name = name.trim();
                at = sections.iter().position(|(n, _)| n == name).or_else(|| {
                    sections.push((name.to_owned(), Vec::new()));
                    sections.len().checked_sub(1)
                });
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let Some((_, keys)) = at.and_then(|i| sections.get_mut(i)) else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match keys.iter_mut().find(|(k, _)| k == key) {
                Some((_, v)) => value.clone_into(v),
                None => keys.push((key.to_owned(), value.to_owned())),
            }
        }
        Self { sections }
    }

    /// Every section: its name and its keys.
    pub(super) fn sections(&self) -> impl Iterator<Item = (&str, Keys<'_>)> {
        self.sections
            .iter()
            .map(|(name, keys)| (name.as_str(), Keys(keys)))
    }

    /// The keys of `section` (none: empty).
    pub(super) fn keys(&self, section: &str) -> Keys<'_> {
        self.sections()
            .find(|(name, _)| *name == section)
            .map_or(Keys(&[]), |(_, keys)| keys)
    }
}

/// One section's keys and their values, in the file's order.
#[derive(Clone, Copy, Debug)]
pub(super) struct Keys<'a>(&'a [(String, String)]);

impl<'a> Keys<'a> {
    /// `key`'s value.
    pub(super) fn get(self, key: &str) -> Option<&'a str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// All of them.
    pub(super) const fn all(self) -> &'a [(String, String)] {
        self.0
    }
}
