//! GWToolbox's sections on a hovered ground item's
//! name tag (`ItemTooltipModule.cpp` `OnUIMessage`
//! `kSetAgentNameTagAttribs` 404–446, `e5189c58c`): the salvage materials
//! (`AppendSalvageInfo`), the trader prices (`AppendPriceInfo`), the
//! Nicholas line (`AppendNicholasInfo`) and the account recap
//! (`AppendAccountInventoryInfo`), in GWToolbox's order, as the tag's
//! title lines, each in its section's colour.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`Sections`] | the four `Append*` calls, each behind its switch |
//! | [`Colours`] | `salvage_color`, `price_color`, `nicholas_color`; the recap's character lines `Colors::Grey()` |
//! | [`lines`] | `tmp_item_name_tag` with the sections appended: literal runs (`EncodedLiteral`), the material names as their string ids, joined by `\x2` |
//!
//! **Eden's divergences:** GWToolbox starts each section with `<brx>` and wraps
//! it in `<c=…>`; Eden parses no markup in a literal, so each line is its own
//! coded text in its own colour (the tag stacks them). A price line is
//! `PrintPrice`'s subject, `": "` and the client's money string
//! (`EncodedCurrencyString`; above the threshold wrapped in the client's
//! `<c=@ItemRare>` template, which is markup Eden does parse).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `ItemTooltipModule.cpp`.

use eden_text::{CONCAT_CODED, TERM_FINAL, encode_u32};

use super::account_recap::RecapLine;
use super::lines::literal_body;
use super::salvage_info::SalvageInfo;
use crate::ui_strings::WireText;

/// `Colors::Grey()`, `RGB(158, 158, 158)`: the recap's character lines.
pub const RECAP_GREY: u32 = 0xFF9E_9E9E;

/// The sections a tag shows; each `None` / empty when its switch is off or
/// the item has none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sections<'a> {
    /// `AppendSalvageInfo`: the materials, with the "Common Materials: " /
    /// "Rare Materials: " labels in the UI language.
    pub salvage: Option<(&'a SalvageInfo, [&'a str; 2])>,
    /// `AppendPriceInfo`'s lines: each subject and its price (gold), at
    /// most two, each above 0.
    pub prices: &'a [(&'a str, u32)],
    /// `high_price_threshold`: a price above it is drawn in `ColorItemRare`.
    pub high_price: u32,
    /// `AppendNicholasInfo`'s text.
    pub nicholas: Option<&'a str>,
    /// `AppendAccountInventoryInfo`'s lines.
    pub account: &'a [RecapLine],
}

impl Sections<'_> {
    /// Whether no section has anything to show.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.salvage.is_none()
            && self.prices.is_empty()
            && self.nicholas.is_none()
            && self.account.is_empty()
    }
}

/// The sections' colours (`ItemTooltipSettings`), `0xAARRGGBB`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colours {
    /// `salvage_color`.
    pub salvage: u32,
    /// `price_color`: the prices and the recap's total line.
    pub price: u32,
    /// `nicholas_color`.
    pub nicholas: u32,
}

/// A run of coded pieces: literal text merged until a string id.
#[derive(Default)]
struct Pieces {
    units: Vec<u16>,
    text: String,
}

impl Pieces {
    fn concat(&mut self) {
        if !self.units.is_empty() {
            self.units.push(CONCAT_CODED);
        }
    }

    fn flush(&mut self) -> Option<()> {
        if !self.text.is_empty() {
            let body = literal_body(&std::mem::take(&mut self.text))?;
            self.concat();
            self.units.extend(body);
        }
        Some(())
    }

    fn text(&mut self, s: &str) {
        self.text.push_str(s);
    }

    fn id(&mut self, id: u32) -> Option<()> {
        self.coded(encode_u32(id))
    }

    /// A coded piece of its own (a string id with its arguments).
    fn coded(&mut self, units: Vec<u16>) -> Option<()> {
        self.flush()?;
        self.concat();
        self.units.extend(units);
        Some(())
    }

    /// The line as a coded text; `None` when the literal or the client's
    /// coded-text validation refuses it.
    fn finish(mut self) -> Option<WireText> {
        self.flush()?;
        let mut units = self.units;
        units.push(TERM_FINAL);
        crate::chat::line::valid(&units).then(|| WireText::from_wire(units))
    }
}

/// `sections` as the tag's title lines, top-down, each a coded text and its
/// colour: a salvage list's line takes its names as their string ids, joined
/// by `", "`. A line the client's validation refuses is left out
/// (GWToolbox keeps the text from before the section then).
#[must_use]
pub fn lines(sections: &Sections<'_>, colours: Colours) -> Vec<(WireText, u32)> {
    let mut out = Vec::new();
    if let Some((info, [common, rare])) = sections.salvage {
        for (label, names) in [(common, &info.common), (rare, &info.rare)] {
            if names.is_empty() {
                continue;
            }
            let mut p = Pieces::default();
            p.text(label);
            let built = names.iter().enumerate().try_for_each(|(i, &name)| {
                if i > 0 {
                    p.text(", ");
                }
                p.id(name)
            });
            if let Some(line) = built.and_then(|()| p.finish()) {
                out.push((line, colours.salvage));
            }
        }
    }
    for &(subject, price) in sections.prices {
        let mut p = Pieces::default();
        p.text(subject);
        p.text(super::trader_quotes::PRICE_SEPARATOR);
        if let Some(line) = p
            .coded(super::trader_quotes::currency_units_high(
                price,
                sections.high_price,
            ))
            .and_then(|()| p.finish())
        {
            out.push((line, colours.price));
        }
    }
    let literal = |text: &str| {
        let mut p = Pieces::default();
        p.text(text);
        p.finish()
    };
    if let Some(line) = sections.nicholas.and_then(literal) {
        out.push((line, colours.nicholas));
    }
    for l in sections.account {
        if let Some(line) = literal(&l.text) {
            out.push((line, if l.grey { RECAP_GREY } else { colours.price }));
        }
    }
    out
}

#[cfg(test)]
mod tests;
