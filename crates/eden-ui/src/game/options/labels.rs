//! What an option is called and how its value reads.

use super::super::TextSource;
use super::super::strings::TextSlot;
use super::super::text::LabelText;
use super::pages::{PAGES, Row, Text};
use super::registry;
use eden_client::options::PrefId;
use eden_client::ui_strings::StringKey;

/// An option's name as the Options window labels it: an Eden row's label,
/// else the client page row's; `None` for an option no row shows (the
/// settings share names its changes so, never by a file's text).
#[must_use]
pub fn pref_label(id: PrefId) -> Option<LabelText> {
    edited(pref_row(id)?).map(|(text, _)| text.label())
}

/// The label and pref of a row that edits one pref.
pub(super) const fn edited(row: Row) -> Option<(Text, PrefId)> {
    match row {
        Row::Check { text, pref, .. }
        | Row::Drop { text, pref, .. }
        | Row::Slider { text, pref, .. }
        | Row::Number { text, pref, .. }
        | Row::Colour { text, pref, .. } => Some((text, pref)),
        _ => None,
    }
}

/// An option's value as its Options row shows it: "Off" / "On" as a box
/// shows (an inverted box the other way), a drop list's own row text, else
/// the number.
#[must_use]
pub fn pref_value_text(id: PrefId, value: u32) -> LabelText {
    let number =
        || LabelText::Authored(eden_client::ui_art::RichText::from_text(&value.to_string()));
    match pref_row(id) {
        Some(Row::Check { inverted, .. }) => {
            let on = (value != 0) != inverted;
            Text::Eden(if on {
                eden_client::eden_text::EdenText::ShareValueOn
            } else {
                eden_client::eden_text::EdenText::ShareValueOff
            })
            .label()
        }
        Some(Row::Drop { items, .. }) => items
            .iter()
            .find(|&&(_, v)| v == value)
            .map_or_else(number, |&(t, _)| t.label()),
        _ => number(),
    }
}

/// The Options row that shows `id`: an Eden row's, else a client page's.
fn pref_row(id: PrefId) -> Option<Row> {
    if let PrefId::Eden(p) = id
        && let Some(row) = registry::SETTINGS
            .iter()
            .find(|s| s.pref() == Some(p))
            .and_then(registry::Setting::row)
    {
        return Some(row);
    }
    PAGES
        .iter()
        .flat_map(|p| p.rows.iter())
        .copied()
        .find(|&r| edited(r).is_some_and(|(_, pref)| pref == id))
}

impl Text {
    /// The key it is resolved by.
    pub(super) fn key(self) -> StringKey {
        match self {
            Self::Client(id) => StringKey::Id(id),
            Self::ClientWith(id, with) => {
                StringKey::nested(id, &[with]).unwrap_or(StringKey::Id(id))
            }
            Self::Eden(text) => StringKey::Eden { text, num: None },
        }
    }

    /// The label it draws.
    pub(super) fn label(self) -> LabelText {
        match self {
            Self::Client(id) => LabelText::client(id),
            Self::ClientWith(..) => LabelText::Client(TextSlot::new(self.key())),
            Self::Eden(text) => LabelText::eden(text),
        }
    }

    /// What the probe says it is.
    pub(super) fn source(self) -> TextSource {
        match self {
            Self::Client(id) | Self::ClientWith(id, _) => TextSource::Authored(id),
            Self::Eden(_) => TextSource::None,
        }
    }
}
