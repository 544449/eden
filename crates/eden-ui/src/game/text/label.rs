//! A control label's text: an authored literal or a client string.

use super::{Resources, RichText, Shown, SlotValue, StringKey, TextSlot, UiText, shown};
use eden_client::eden_text::EdenText;
use std::sync::Arc;

/// What a control's label shows: an authored literal, or a client string
/// that draws nothing while pending and its id as
/// digits when it fails ([`crate::game::strings::shown`]).
#[derive(Debug)]
pub enum LabelText {
    /// An authored literal; generation 0, as it never changes.
    Authored(RichText),
    /// A client string, by key.
    Client(TextSlot),
    /// A piece of a resolved client string with its parameters (an answer in
    /// a dialog's text); generation 0, as it never changes.
    Piece(Arc<UiText>),
}

/// A clone of a client label is a fresh slot on the same key: it asks for the
/// string again and keeps its own generation (a drop list's open list).
impl Clone for LabelText {
    fn clone(&self) -> Self {
        match self {
            Self::Authored(text) => Self::Authored(text.clone()),
            Self::Client(slot) => Self::Client(TextSlot::new(slot.key())),
            Self::Piece(text) => Self::Piece(Arc::clone(text)),
        }
    }
}

impl From<RichText> for LabelText {
    fn from(text: RichText) -> Self {
        Self::Authored(text)
    }
}

impl LabelText {
    /// The client string `id` (`StringKey::Id`).
    pub fn client(id: u32) -> Self {
        Self::Client(TextSlot::new(StringKey::Id(id)))
    }

    /// Eden's own string `text`, with no number in it.
    pub fn eden(text: EdenText) -> Self {
        Self::Client(TextSlot::new(StringKey::Eden { text, num: None }))
    }

    /// Shows the client string `key`: a client label keeps its slot, so its
    /// text holds until `key` lands (the `strings` module doc's hold); an
    /// authored one becomes a fresh slot.
    pub fn set_client(&mut self, key: StringKey) {
        match self {
            Self::Client(slot) => slot.set_key(key),
            label => *label = Self::Client(TextSlot::new(key)),
        }
    }

    /// The authored text, if it is one.
    pub fn authored(&self) -> Option<&RichText> {
        match self {
            Self::Authored(text) => Some(text),
            Self::Client(_) | Self::Piece(_) => None,
        }
    }

    /// What to draw this frame and its generation; `None` while a
    /// client string is pending (draw nothing). The first ask queues the key.
    pub fn resolve(&self, res: &mut Resources) -> Option<(LabelNow<'_>, u32)> {
        match self {
            Self::Authored(text) => Some((LabelNow::Authored(text), 0)),
            Self::Client(slot) => {
                let (shown, generation) = shown(slot, res.strings())?;
                Some((LabelNow::Client(shown), generation))
            }
            Self::Piece(text) => Some((LabelNow::Client(Shown::Text(Arc::clone(text))), 0)),
        }
    }
}

/// A label's text for one frame ([`LabelText::resolve`]).
#[derive(Debug)]
pub enum LabelNow<'a> {
    /// The authored literal.
    Authored(&'a RichText),
    /// A resolved client string, or its id as digits.
    Client(Shown),
}

impl LabelNow<'_> {
    /// The runs for `TextRequest::text`.
    pub fn rich(&self) -> &RichText {
        match self {
            Self::Authored(text) => text,
            Self::Client(shown) => shown.rich(),
        }
    }

    /// What fills its `RunContent::Slot`s (`TextRequest::slots`): a
    /// resolved wire string's runs (a coded name, `strings::slot_values`);
    /// empty otherwise.
    pub fn slots(&self) -> Vec<SlotValue<'_>> {
        match self {
            Self::Client(Shown::Text(text)) => crate::game::strings::slot_values(text),
            Self::Authored(_) | Self::Client(Shown::Digits(_)) => Vec::new(),
        }
    }
}
