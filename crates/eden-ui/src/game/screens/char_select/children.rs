//! The select frame's children: codes, styles, the creation table and each
//! child's control.

use super::DESIGN;
use super::info_block::{INFO_NATIVE, InfoBlock};
use super::lines::{INFO_PITCH, SlotCount};
use super::sort::{SORT_ITEMS, SortOrder};
use super::territory::{TERRITORY_NAMES, territory_choice, territory_label};
use crate::game::card_ring::CardRing;
use crate::game::screens::PregameModel;
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::ui_art::RichText;
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::drop_list::DropList;
use crate::game::widgets::label::Label;
use crate::game::{Control, TextSource, Unit};
use std::sync::Arc;

/// Child codes, the client's.
pub mod code {
    /// `TxtAcctRestrict`: only when the account is restricted.
    pub const TXT_ACCT_RESTRICT: u32 = 1;
    /// `TxtCharRestrict`: the selected character's chapter is not owned.
    pub const TXT_CHAR_RESTRICT: u32 = 2;
    /// `Logout`.
    pub const LOGOUT: u32 = 6;
    /// `Play`.
    pub const PLAY: u32 = 7;
    /// `PlayNoChar`.
    pub const PLAY_NO_CHAR: u32 = 8;
    /// `Purchase` (the store button).
    pub const PURCHASE: u32 = 9;
    /// `CharCreate`.
    pub const CHAR_CREATE: u32 = 10;
    /// `CharCreateNoChar`.
    pub const CHAR_CREATE_NO_CHAR: u32 = 11;
    /// `CharDelete`.
    pub const CHAR_DELETE: u32 = 12;
    /// `EditAcct`.
    pub const EDIT_ACCT: u32 = 13;
    /// `Info`: the character info display.
    pub const INFO: u32 = 14;
    /// `CharRename`.
    pub const CHAR_RENAME: u32 = 16;
    /// `StatusOverride`.
    pub const STATUS_OVERRIDE: u32 = 17;
    /// `CurrTerritory`.
    pub const CURR_TERRITORY: u32 = 18;
    /// `Selector`: the card ring.
    pub const SELECTOR: u32 = 21;
    /// `SlotCount`.
    pub const SLOT_COUNT: u32 = 22;
    /// `Sort`.
    pub const SORT: u32 = 23;
}

/// The style bits this screen reads.
pub mod style {
    /// Skin A (primary), as is `0x4000`.
    pub const PRIMARY: u32 = 0x80_0000;
    /// Registers Enter: the window's default button.
    pub const DEFAULT: u32 = 0x4000;
    /// Registers Escape: the window's cancel button.
    pub const CANCEL: u32 = 0x2000;
    /// Skin B.
    pub const VARIANT: u32 = 0x8000;
    /// Created disabled. `CharDelete` and `CharRename` carry it.
    /// It is not the 100-unit width floor; every button here has a form width
    /// of 120.
    pub const CREATED_DISABLED: u32 = 0x2;
}

/// What a [`ChildDef`] creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildKind {
    /// An image button labelled by a client string.
    Button,
    /// A drop list.
    DropList,
    /// A static text frame.
    Text,
    /// The ring band.
    Selector,
}

/// One child of the select frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildDef {
    /// The frame name the form binds by.
    pub name: &'static str,
    /// The client's child code.
    pub code: u32,
    /// The client's style word.
    pub style: u32,
    /// The label's coded text id, if it has an authored one.
    pub text: Option<u32>,
    /// What it is.
    pub kind: ChildKind,
    /// Its layer (0 unless set).
    pub layer: i32,
}

const fn def(
    name: &'static str,
    code: u32,
    style: u32,
    text: Option<u32>,
    kind: ChildKind,
) -> ChildDef {
    ChildDef {
        name,
        code,
        style,
        text,
        kind,
        layer: 0,
    }
}

/// Eden's layer for the backdrop and the nav bar: under every child layer
/// (the lowest the client sets is `Selector`'s −1).
pub const UNDER_CHILDREN: i32 = -2;

impl ChildDef {
    /// On `layer`.
    const fn on_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }
}

/// The bottom row's buttons ([`CharSelectScreen::fit_bottom_row`]);
/// the hidden ones of each pair are skipped.
pub(super) const BOTTOM_ROW: [&str; 8] = [
    "Logout",
    "EditAcct",
    "CharRename",
    "Play",
    "PlayNoChar",
    "CharCreate",
    "CharCreateNoChar",
    "CharDelete",
];

/// The screen's children in the client's creation order with their layers. The
/// tree paints and hits siblings by layer, then creation order
/// (`Tree::set_layer`):
///
/// | Layer | Children |
/// |---|---|
/// | −1 | `Selector` |
/// | 0 | the buttons, drop lists, `SlotCount`, `Purchase` |
/// | 1 | `Info` (its panel art rises 36 over `Sort`'s row) |
/// | 2 | `Sort` and its label: over the info panel |
/// | 3 | `TxtAcctRestrict` |
///
/// `TxtAcctRestrict` shows only for a restricted account and `Purchase` only
/// with store bit 0 (`Restrictions`).
#[rustfmt::skip]
pub const CHILDREN: [ChildDef; 17] = [
    def("TxtAcctRestrict", code::TXT_ACCT_RESTRICT, 0, None, ChildKind::Text).on_layer(3),
    def("Logout", code::LOGOUT, 0x0044_2000, Some(0x1c2), ChildKind::Button),
    def("Play", code::PLAY, 0x00c4_0000, Some(0x1c3), ChildKind::Button),
    def("PlayNoChar", code::PLAY_NO_CHAR, 0x0044_0000, Some(0x1c3), ChildKind::Button),
    def("CharCreate", code::CHAR_CREATE, 0x0044_0000, Some(0x1bf), ChildKind::Button),
    def("CharCreateNoChar", code::CHAR_CREATE_NO_CHAR, 0x00c4_0000, Some(0x1bf), ChildKind::Button),
    def("CharDelete", code::CHAR_DELETE, 0x0044_0002, Some(0x1c0), ChildKind::Button),
    def("EditAcct", code::EDIT_ACCT, 0x0044_0000, Some(0x1c1), ChildKind::Button),
    def("CharRename", code::CHAR_RENAME, 0x0044_0002, Some(0x0001_55ed), ChildKind::Button),
    def("StatusOverride", code::STATUS_OVERRIDE, 0, None, ChildKind::DropList),
    def("CurrTerritory", code::CURR_TERRITORY, 0, None, ChildKind::DropList),
    def("Selector", code::SELECTOR, 0, None, ChildKind::Selector).on_layer(-1),
    def("Sort", code::SORT, 0x300, None, ChildKind::DropList).on_layer(2),
    def("SlotCount", code::SLOT_COUNT, 0x4000, None, ChildKind::Text),
    def("Info", code::INFO, 0, None, ChildKind::Text).on_layer(1),
    def("TxtCharRestrict", code::TXT_CHAR_RESTRICT, 0, None, ChildKind::Text).on_layer(1),
    def("Purchase", code::PURCHASE, 0, None, ChildKind::Button),
];

/// `StatusOverride`'s items as `(text id, online status value)`.
pub const STATUS_ITEMS: [(u32, u32); 4] = [(0x11923, 1), (0x11920, 3), (0x11921, 2), (0x11922, 0)];

/// A button's skin from its style word.
pub const fn button_skin(style_word: u32) -> ButtonSkin {
    if style_word & (style::PRIMARY | style::DEFAULT) != 0 {
        ButtonSkin::Primary
    } else if style_word & style::VARIANT != 0 {
        ButtonSkin::Variant
    } else {
        ButtonSkin::Standard
    }
}

pub(super) fn button(d: ChildDef) -> Box<dyn Control> {
    let (label, source) = match d.text {
        Some(id) => (LabelText::client(id), TextSource::Authored(id)),
        None => (LabelText::from(RichText::default()), TextSource::None),
    };
    // Style 0x2 is "created disabled" ([`style::CREATED_DISABLED`]), not a
    // width floor; the screen sets the enabled state from the selection.
    Box::new(Button::new(label, source, button_skin(d.style)).with_style(d.style))
}

/// A drop list over client-string items.
pub(super) fn drop_list(ids: &[u32], selected: usize) -> Box<dyn Control> {
    let items: Vec<LabelText> = ids.iter().map(|&id| LabelText::client(id)).collect();
    Box::new(DropList::new(
        items,
        TextSource::Authored(ids.first().copied().unwrap_or(0)),
        selected,
    ))
}

/// A drop list's native height at the default scale:
/// `drop_list::DROP_BAR_BORDER`'s top and bottom (9 + 11) around one Body
/// line (12), see `drop_list::drop_list_native`; the form's own drop lists
/// (`StatusOverride`, `CurrTerritory`) are 32 high.
pub const DROP_LIST_H: Unit = 32.0;

/// A label with no text yet.
fn empty_label(flags: u32) -> Box<dyn Control> {
    let text = RichText::default();
    Box::new(Label::new(
        text,
        TextSource::None,
        u32::MAX,
        0,
        LayoutFlags(flags),
    ))
}

/// The control for child `d` and its native size (for a zero form axis: the
/// button height, a bar's height, a text line).
pub(super) fn child_control(d: ChildDef, model: &PregameModel) -> (Box<dyn Control>, [Unit; 2]) {
    let roster = &model.roster;
    match d.kind {
        ChildKind::Button => (button(d), [120.0, 32.0]),
        ChildKind::DropList => match d.code {
            code::SORT => (
                drop_list(&SORT_ITEMS, SortOrder::default().index()),
                [217.0, DROP_LIST_H],
            ),
            code::STATUS_OVERRIDE => {
                let ids: Vec<u32> = STATUS_ITEMS.iter().map(|&(id, _)| id).collect();
                // Item 0 is selected at first.
                (drop_list(&ids, 0), [200.0, DROP_LIST_H])
            }
            _ => {
                // The territory pick: preference 4's territory, else
                // the closest; hidden with neither (`build_char_select`).
                let home = roster.territory();
                let choice =
                    territory_choice(home, model.district_territory, model.closest_territory);
                let (labels, selected) = choice.map_or((Vec::new(), 0), |c| {
                    let labels: Vec<LabelText> = c
                        .items
                        .iter()
                        .map(|&(t, closest)| territory_label(home, t, closest))
                        .collect();
                    (labels, c.selected.unwrap_or(0))
                });
                let source = TextSource::Authored(TERRITORY_NAMES[0]);
                (
                    Box::new(DropList::new(labels, source, selected)),
                    [160.0, DROP_LIST_H],
                )
            }
        },
        // No selection yet: the view starts at 0 and the build's selection
        // glides into view, as the client's.
        ChildKind::Selector => (
            Box::new(CardRing::new(Arc::clone(roster), None)),
            [DESIGN[0], 288.0],
        ),
        ChildKind::Text => match d.code {
            code::SLOT_COUNT => (
                Box::new(SlotCount::new(roster, model.capacity)),
                [DESIGN[0], INFO_PITCH],
            ),
            // Its text is set per card (`update_char_restrict`).
            code::TXT_CHAR_RESTRICT => (empty_label(0), [276.0, INFO_PITCH]),
            // Not built: `TxtAcctRestrict`'s text (runtime).
            code::TXT_ACCT_RESTRICT => (empty_label(LayoutFlags::H_CENTRE), [276.0, INFO_PITCH]),
            _ => (
                Box::new(InfoBlock::new(Arc::clone(roster), model.missions.clone())),
                INFO_NATIVE,
            ),
        },
    }
}
