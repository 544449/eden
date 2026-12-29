//! The equipment templates' preview (`eden_ui::game::templates::equip`): the
//! client's `PvP` item tables, the pieces of the template shown, and the
//! hovered piece's item tip.
//!
//! | Client | Here |
//! |---|---|
//! | the summary's equipment: the profession's name from the can-apply test, red for another primary; one picture an item, its upgrades under it; an item 0 hides the piece and its upgrades; nothing when the data is the shown one | [`Preview::show`], [`Preview::place`] |
//! | a piece's tip: the item's (or the unlock's) name and stat lines | [`Preview::hover`], [`Preview::paint_tip`] |
//!
//! The tables are read from the game executable when an equipment dialog
//! first needs them; until then nothing is shown and nothing may apply.

use crate::wire_release::release_all;
use std::sync::Arc;

use eden_client::inventory::naming;
use eden_client::pvp_catalogue::PvpCatalogue;
use eden_client::skill::SkillData;
use eden_client::template::apply::{self, EquipTarget, PROFESSION_ANY};
use eden_client::template::{EQUIP_MODS, EquipItem, EquipTemplate};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::templates::TemplatesDialog;
use eden_ui::game::templates::equip::{EquipSummary, SummaryPiece};
use eden_ui::game::text::LabelText;
use eden_ui::game::widgets::item_tip::{ItemTip, ItemTipLayer};
use eden_ui::game::widgets::tooltip::TipPlacement;
use eden_ui::game::{DrawList, Rect, Resources, Tree};

/// The equip slots the preview has no picture for.
const NOT_SHOWN: std::ops::RangeInclusive<u32> = 7..=8;

/// A row of the two tables: `(unlock?, index)`.
type Row = (bool, u32);

/// The template shown and what the can-apply test said of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    /// The profession the armour names.
    profession: Option<u8>,
    /// It is not the character's primary.
    refused: bool,
    /// The pieces with a picture, in the code's order.
    pieces: Vec<EquipItem>,
}

/// A hovered row's composed name and description.
#[derive(Debug)]
struct TipTexts {
    row: Row,
    name: Option<WireHandle>,
    desc: Option<WireHandle>,
}

/// The preview's host.
#[derive(Debug, Default)]
pub(super) struct Preview {
    /// The client's `PvP` item tables, once read.
    tables: Option<Arc<PvpCatalogue>>,
    /// They were asked for (one that does not read is not read again).
    asked: bool,
    shown: Option<Shown>,
    /// [`Self::shown`] is not in the dialog yet.
    changed: bool,
    /// The last hovered piece's texts, kept until another one's.
    texts: Option<TipTexts>,
    /// The hovered piece's cell on the screen.
    hovered: Option<Rect>,
    tip: ItemTipLayer,
}

impl Preview {
    /// Whether the tables are still to be asked for.
    pub(super) const fn wants_tables(&self) -> bool {
        !self.asked
    }

    /// The tables, or that they would not read.
    pub(super) fn set_tables(&mut self, tables: Option<Arc<PvpCatalogue>>) {
        self.asked = true;
        self.tables = tables;
    }

    /// The tables, once read.
    pub(super) fn tables(&self) -> Option<&PvpCatalogue> {
        self.tables.as_deref()
    }

    /// The template the dialog shows on `target`; the one already shown
    /// changes nothing.
    pub(super) fn show(&mut self, t: Option<&EquipTemplate>, target: EquipTarget) {
        let shown = t.zip(self.tables()).map(|(t, tables)| {
            let (_, err, profession) = apply::equipment_can_apply(&target, t, tables);
            Shown {
                profession: (profession != PROFESSION_ANY).then_some(profession),
                refused: err & apply::error::PRIMARY != 0,
                pieces: t
                    .used()
                    .filter(|i| i.item != 0 && !NOT_SHOWN.contains(&i.slot))
                    .copied()
                    .collect(),
            }
        });
        self.set(shown);
    }

    /// No template shown.
    pub(super) fn clear(&mut self) {
        self.set(None);
    }

    fn set(&mut self, shown: Option<Shown>) {
        if shown != self.shown {
            self.shown = shown;
            self.changed = true;
        }
    }

    /// The dialog is gone; the next one starts empty.
    pub(super) fn reset(&mut self) {
        self.shown = None;
        self.changed = false;
        self.hovered = None;
    }

    /// Puts a changed preview into `d`, its refused profession in
    /// `warning`; `true` when there was one.
    pub(super) fn place(&mut self, tree: &mut Tree, d: &TemplatesDialog, warning: [u8; 4]) -> bool {
        if !std::mem::take(&mut self.changed) {
            return false;
        }
        let summary = self.summary(warning);
        let (profession, summary) = summary.map_or((None, None), |(p, s)| (p, Some(s)));
        d.set_equipment(tree, profession, summary);
        true
    }

    /// The shown template as the dialog draws it: the profession's name and
    /// the pictures.
    pub(super) fn summary(&self, warning: [u8; 4]) -> Option<(Option<StringKey>, EquipSummary)> {
        let (shown, tables) = self.shown.as_ref().zip(self.tables())?;
        let pieces = shown
            .pieces
            .iter()
            .map(|i| SummaryPiece {
                item: tables.item_icon(i.item, u16::try_from(i.color).unwrap_or(0)),
                upgrades: upgrades(i).map(|m| tables.unlock_icon(m)).collect(),
            })
            .collect();
        let profession = shown
            .profession
            .and_then(eden_client::labels::profession_string_id)
            .map(StringKey::Id);
        let refused = shown.refused.then_some(warning);
        Some((profession, EquipSummary { refused, pieces }))
    }

    /// The table row of piece `piece`'s cell `row` (0 the piece, then its
    /// upgrades); index 0 is no row.
    fn row(&self, piece: usize, row: usize) -> Option<Row> {
        let item = self.shown.as_ref()?.pieces.get(piece)?;
        let found = match row.checked_sub(1) {
            None => (false, item.item),
            Some(m) => (true, upgrades(item).nth(m)?),
        };
        (found.1 != 0).then_some(found)
    }

    /// Each frame: the piece under the pointer, its name and stat lines
    /// composed when it is another one.
    pub(super) fn hover(
        &mut self,
        tree: &mut Tree,
        d: &TemplatesDialog,
        data: &SkillData,
        service: &mut StringService,
    ) {
        let at = d
            .hovered_piece(tree)
            .and_then(|(piece, row, rect)| Some((self.row(piece, row)?, rect)));
        self.hovered = at.map(|a| a.1);
        let Some((row, _)) = at else {
            return;
        };
        if self.texts.as_ref().is_some_and(|t| t.row == row) {
            return;
        }
        self.release(service);
        let entry = self.tables().and_then(|t| match row {
            (false, i) => t.item_entry(i),
            (true, i) => t.unlock_entry(i),
        });
        let name = entry
            .as_ref()
            .and_then(|e| naming::coded_name_with(e, naming::flag::NONE, 0, data));
        let desc = entry
            .as_ref()
            .and_then(|e| naming::coded_description(e, naming::flag::NONE, 1, 0, data));
        self.texts = Some(TipTexts {
            row,
            name: name.map(|w| service.submit_wire(w)),
            desc: desc.map(|w| service.submit_wire(w)),
        });
    }

    /// Gives the tip's texts back.
    pub(super) fn release(&mut self, service: &mut StringService) {
        if let Some(t) = self.texts.take() {
            release_all(service, [t.name, t.desc].into_iter().flatten());
        }
    }

    /// The hovered piece's item tip.
    pub(super) fn paint_tip(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        let (Some(owner), Some(texts)) = (self.hovered, self.texts.as_ref()) else {
            return;
        };
        let Some(name) = texts.name else {
            return;
        };
        let wire = |h| LabelText::Client(TextSlot::new(StringKey::Wire(h)));
        let tip = ItemTip {
            name: wire(name),
            description: texts.desc.map(wire),
            salvage: Vec::new(),
            prices: Vec::new(),
            nicholas: None,
            account: Vec::new(),
        };
        self.tip.paint(
            &[tip],
            owner,
            &TipPlacement::default(),
            out,
            res,
            tree.scale(),
        );
    }
}

/// The error tags' colour (`<c=@Warning>`).
pub(super) fn warning(service: &StringService) -> [u8; 4] {
    let name: Vec<u16> = "Warning".encode_utf16().collect();
    service
        .palette()
        .named(&name)
        .map_or([0xff; 4], eden_client::chat::channel::colour::rgba)
}

/// `item`'s upgrades, top down.
fn upgrades(item: &EquipItem) -> impl Iterator<Item = u32> {
    let n = usize::try_from(item.mod_count).unwrap_or(0).min(EQUIP_MODS);
    item.mods.into_iter().take(n)
}

/// The tables from the game executable; `None` (logged) without it.
pub(in crate::skills_feed) fn load_tables() -> Option<Arc<PvpCatalogue>> {
    let exe = eden_base::game_exe::program()?;
    PvpCatalogue::open(&exe)
        .inspect_err(|error| tracing::warn!(%error, "templates: the PvP item tables did not read"))
        .ok()
        .map(Arc::new)
}

#[cfg(test)]
mod tests;
