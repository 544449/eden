//! Where each Eden widget was left. GWToolbox keeps every
//! window and widget's place in its layout file (`ToolboxUIElement::
//! SaveSettings`: `pos` and `size` per element, device px) and its widgets
//! start locked (`ToolboxWidget.h` 7: `lock_move = lock_size = true`) until
//! the global "Unlock move all" (`ToolboxSettings::move_all`,
//! `ToolboxUIElement::GetWinFlags` 248–251). A frozen widget takes no input
//! at all (`ToolboxWidget::GetWinFlags` 16–17: `NoInputs` while both locks
//! hold), so clicks pass through it to the game.
//!
//! Eden keeps the places in one local-data text file, a line per widget:
//! `<name> <x> <y> <width> <height>` (device px, as GWToolbox's file).
//!
//! **Parsing** (the file is the user's, so untrusted): the minimum valid
//! input is empty (no places); at most [`MAX_ENTRIES`] lines of at most
//! [`MAX_LINE`] bytes are read, so the largest allocation is bounded by
//! them; a line that is too long, has a name that is not `[A-Za-z0-9_]`,
//! or a number that does not parse or passes [`PLACE_MAX_PX`] is skipped,
//! not fatal; a later line for the same name wins.
//!
//! Source: behaviour transcribed from GWToolbox++ `ToolboxUIElement.cpp`
//! / `ToolboxWidget.{h,cpp}` (`origin/dev`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::options::PLACE_MAX_PX;

/// A widget's place, device px: `[x, y, width, height]`.
pub type WidgetPlace = [u32; 4];

/// The most widgets the file keeps: every widget, the main window and its
/// 24 breakout buttons, with room (was 64).
pub const MAX_ENTRIES: usize = 128;
/// The longest line read, bytes.
pub const MAX_LINE: usize = 96;
/// The longest widget name.
pub const MAX_NAME: usize = 48;

/// Every widget's saved place, by frame name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WidgetLayout {
    places: BTreeMap<String, WidgetPlace>,
}

/// A widget name the file can hold.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl WidgetLayout {
    /// The places in `text` (the file's contents); bad lines are skipped.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut places = BTreeMap::new();
        for line in text.lines().take(MAX_ENTRIES) {
            if line.len() > MAX_LINE {
                continue;
            }
            let mut parts = line.split_ascii_whitespace();
            let Some(name) = parts.next().filter(|n| valid_name(n)) else {
                continue;
            };
            let numbers: Vec<u32> = parts
                .map_while(|p| p.parse::<u32>().ok().filter(|&v| v <= PLACE_MAX_PX))
                .collect();
            if let [x, y, w, h] = numbers[..] {
                places.insert(name.to_owned(), [x, y, w, h]);
            }
        }
        Self { places }
    }

    /// The file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.places
            .iter()
            .fold(String::new(), |mut out, (name, [x, y, w, h])| {
                let _ = writeln!(out, "{name} {x} {y} {w} {h}");
                out
            })
    }

    /// `name`'s saved place.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<WidgetPlace> {
        self.places.get(name).copied()
    }

    /// Keeps `name` at `place`; `true` when that changed something (the
    /// host then writes the file). A name the file cannot hold, a place past
    /// [`PLACE_MAX_PX`], or a new name past [`MAX_ENTRIES`] is not kept.
    pub fn put(&mut self, name: &str, place: WidgetPlace) -> bool {
        if !valid_name(name) || place.iter().any(|&v| v > PLACE_MAX_PX) {
            return false;
        }
        if !self.places.contains_key(name) && self.places.len() >= MAX_ENTRIES {
            return false;
        }
        self.places.insert(name.to_owned(), place) != Some(place)
    }

    /// Forgets every record but those `keep` names; `true` when that changed
    /// something (the host then writes the file).
    pub fn forget(&mut self, keep: impl Fn(&str) -> bool) -> bool {
        let before = self.places.len();
        self.places.retain(|name, _| keep(name));
        self.places.len() != before
    }
}

#[cfg(test)]
mod tests;
