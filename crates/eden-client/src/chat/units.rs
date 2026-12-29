//! [`ChatUnits`]: received chat text, a sender's name or a guild tag, as
//! UTF-16 units. **Content or a third party's identity**:
//! its `Debug` prints neither a unit nor a length, and no
//! reader leaves this crate. It reaches the screen only as a `WireText`
//! (`crate::ui_strings`), whose wire runs `eden-ui` draws through
//! `ParamText::as_str_for_glyph`.

/// Received chat units. See the module docs.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ChatUnits(Vec<u16>);

impl ChatUnits {
    /// Wraps units copied off the wire (the composition root's chat feed).
    pub fn from_wire(units: Vec<u16>) -> Self {
        Self(units)
    }

    /// The encoding `(id)`: a client string as a system line's body (the
    /// chat's own notices, e.g. the chat's add-text refusal).
    #[must_use]
    pub fn coded(id: u32) -> Self {
        Self(eden_text::encode_u32(id))
    }

    /// The units, inside this crate only.
    pub(crate) fn units(&self) -> &[u16] {
        &self.0
    }

    /// The unit count, inside this crate only (a bound check, never logged).
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}

impl std::fmt::Debug for ChatUnits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChatUnits([redacted])")
    }
}
