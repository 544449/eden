//! Eden's Armory as a game-UI window (**OURS**):
//! GWToolbox's `ArmoryWindow::Draw` layout drawn with the client's own parts,
//! in three columns — the item sections left, the character in the centre, the
//! appearance rows right (the creation screen's controls, [`style`]). Nothing
//! here sends: the host previews.
//!
//! - The window: the `PvP` item window's frame ([`super::pvp_item::WINDOW_STYLE`]).
//! - Reset, "None": the button.
//! - "Use same colour", "Show labels": the check button ([`super::widgets::check_box::CheckBox`]).
//! - The campaign filter: the drop list ([`super::widgets::drop_list::DropList`]; routed by
//!   `drop_list::route`).
//! - The search: the edit ([`super::widgets::edit_box::EditBox`]).
//! - A section's tree: the group header ([`super::skills_window::parts::GroupHeader`]).
//! - A dye swatch and the picker: the colour button's art (`fileId 175123`, cell 3 recoloured;
//!   [`super::screens::char_create::body::stage_dye_swatches`]); the picker on the tooltip's skin.
//! - A piece tile: the item image ([`super::inventory::draw_slot`]) at the bag slot's size and
//!   pitch; the worn piece lit.
//! - The hover tip: the tooltip's skin ([`super::widgets::tooltip::SKIN`]) with the caption and its
//!   `/armory` command; "None", Reset and "Use same colour" carry GWToolbox's tips.
//! - The search hint: a label in the edit's disabled colour (the edit's prompt takes client strings
//!   only).
//! - The character: a doll scene ([`ARMORY_DOLL`]): the player in their equipment.
//! - The appearance rows: the creation screen's pickers, height slider, sex and profession
//!   ([`style`]).
//!
//! A right click on a tile opens GWToolbox's menu: "Copy chat command" (its
//! `/armory` command, [`ArmoryNotify::Copy`]) and "Guild Wars Wiki"
//! ([`ArmoryNotify::Wiki`]; not on an unnamed piece). The name and the
//! command at GWToolbox's menu's head are in the hover tip alone.
//!
//! Source: layout from GWToolbox++ `ArmoryWindow.cpp` (`gwdevhub` `1969f73fb`);
//! art and controls as above.

mod build;
mod layout;
mod matches;
pub mod style;
mod swatch;
mod tiles;
mod tip;

pub use swatch::stage_swatches;

use super::screens::char_create::body::SWATCH_TEXELS;
use super::strings::TextSlot;
use super::text::LabelText;
use super::ui_art::RichText;
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::EditBox;
use super::widgets::window_frame::client_border;
use super::{FrameId, Notify, Rect, Tree, UiSound, Unit, ViewportId};
use eden_client::armory::Caption;
use eden_client::eden_text::EdenText;
use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;
use layout::NONE_W;
use matches::{MatchPopup, MatchRows};
use std::cell::{Cell, RefCell};
use swatch::PickerFrame;
use tiles::TileMenu;

/// The character's doll scene (Eden's number, after the Skills window's).
pub const ARMORY_DOLL: ViewportId = ViewportId(0x1e00);

/// The window's style word: the `PvP` item window's.
pub const WINDOW_STYLE: u32 = super::pvp_item::WINDOW_STYLE;

/// The default rect at 1024 × 768 (**OURS**: three columns).
pub const DEFAULT_RECT: Rect = Rect::new(12.0, 40.0, 1060.0, 690.0);

/// The smallest size: the `PvP` item window's (600 × 500), widened to the three columns at their
/// narrowest: the sections re-flowed (`LEFT_MIN_W`), the doll at `DOLL_MIN_W`, the appearance
/// column at `RIGHT_MIN_W` (**OURS**).
pub const MIN_SIZE: [Unit; 2] = {
    let [left, _, right, _] = client_border(WINDOW_STYLE);
    let columns = left + LEFT_MIN_W + GAP + DOLL_MIN_W + GAP + RIGHT_MIN_W + right;
    let [w, h] = super::pvp_item::MIN_SIZE;
    [w.max(columns), h]
};

/// The frame name.
pub const FRAME_NAME: &str = "Armory";

/// A tile press (as the `PvP` window's rows).
pub const SOUND_PRESS: UiSound = super::pvp_item::SOUND_ROW_PRESS;

/// The status line's colour (the dialog dye's warning, `0xfffc423b`).
pub const WARNING_COLOUR: [u8; 4] = [0xfc, 0x42, 0x3b, 0xff];

/// The dye channels of a dye word.
pub const DYE_SLOTS: usize = 4;

/// Dye colour index 0: no dye.
pub const DYE_NONE: u8 = 0;

/// The picker's colours: none, then the twelve dyes (dye colour index 1 is
/// unused).
pub const PICKER_DYES: [u8; 13] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

/// Dye colour index count.
const ITEM_COLORS: u8 = 14;

/// Eden's image ids for the recoloured swatches, plus the dye colour index: past every
/// archive file id and after char-create's.
pub const SWATCH_IMAGE_BASE: u32 = 0xf000_0100;

/// Eden's image ids for the mix swatches, `+ colour word`: after the dye
/// swatches'.
pub const MIX_IMAGE_BASE: u32 = 0xf001_0000;

/// A dye's bits in a colour word, and its mask.
const DYE_BITS: u32 = 4;

const DYE_MASK: u8 = 0xf;

const ARROW_W: Unit = 22.0;

/// A swatch's side in a row: the creation swatch art's native side
/// ([`SWATCH_TEXELS`], 32 texels at one unit each).
#[allow(clippy::cast_precision_loss, reason = "32")]
const SWATCH: Unit = SWATCH_TEXELS as Unit;

/// The gap after a swatch.
const SWATCH_GAP: Unit = 2.0;

/// A tile: the bag slot's size (`{39, 48}`) and pitch (41 × 50).
const TILE: [Unit; 2] = super::inventory::SLOT_SIZE;

/// A label row's height ("Show labels").
const LABEL_ROW: Unit = 20.0;

/// A line of controls.
const LINE: Unit = 24.0;

/// The gaps.
const GAP: Unit = 6.0;

/// The columns (**OURS**): the sections, the character, the appearance.
const LEFT_W: Unit = 450.0;

const RIGHT_W: Unit = 280.0;

/// The doll column's narrowest (**OURS**).
const DOLL_MIN_W: Unit = 160.0;

/// A section's dye row (four swatches, the mix, "None"), which goes under its
/// caption when the caption does not fit beside it (**OURS**).
#[allow(clippy::cast_precision_loss, reason = "four")]
const DYE_ROW_W: Unit = DYE_SLOTS as Unit * (SWATCH + SWATCH_GAP) + ARROW_W + SWATCH + GAP + NONE_W;

/// The sections column's narrowest: the wrapped dye row beside the list's
/// scroll bar. The top rows wrap too ([`CHECK_MIN_W`], [`SEARCH_MIN_W`]);
/// the piece grids already take as many tiles per row as fit (**OURS**).
const LEFT_MIN_W: Unit =
    DYE_ROW_W + super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;

/// The appearance column's narrowest in a window too narrow
/// for the three columns (**OURS**).
const RIGHT_MIN_W: Unit = 160.0;

/// The doll column at [`DEFAULT_RECT`]'s width: past it a wider window
/// splits its extra between the sections and the doll (**OURS**).
const DOLL_W: Unit = {
    let [left, _, right, _] = client_border(WINDOW_STYLE);
    DEFAULT_RECT.w - left - right - LEFT_W - RIGHT_W - 2.0 * GAP
};

/// Whether `p` is in `r`.
fn inside(r: Rect, p: [Unit; 2]) -> bool {
    (r.x..r.x + r.w).contains(&p[0]) && (r.y..r.y + r.h).contains(&p[1])
}

/// Eden's string `text` with `%num1%` = `num`, in the client's language
/// (`StringKey::Eden`: a language switch re-resolves it).
fn eden_label(text: EdenText, num: Option<u32>) -> LabelText {
    LabelText::Client(TextSlot::new(StringKey::Eden { text, num }))
}

/// One section's frames (children of the scroll view).
#[derive(Debug)]
struct SectionFrames {
    caption: FrameId,
    dyes: [FrameId; DYE_SLOTS],
    /// The mix: `=>` and its swatch.
    arrow: FrameId,
    result: FrameId,
    none: FrameId,
    header: FrameId,
    grid: FrameId,
    guessed_header: FrameId,
    hint: FrameId,
    guessed_grid: FrameId,
    unnamed_header: FrameId,
    unnamed_grid: FrameId,
    /// The view last projected.
    view: ArmorySection,
}

impl SectionFrames {
    /// The grids with their lists.
    fn grids(&self) -> [(FrameId, PieceList); 3] {
        [
            (self.grid, PieceList::Known),
            (self.guessed_grid, PieceList::Guessed),
            (self.unnamed_grid, PieceList::Unnamed),
        ]
    }

    /// `list`'s tiles in the view last projected.
    fn tiles(&self, list: PieceList) -> &[ArmoryTile] {
        match list {
            PieceList::Known => &self.view.tiles,
            PieceList::Guessed => &self.view.guessed,
            PieceList::Unnamed => &self.view.unnamed,
        }
    }
}

/// The open window.
#[derive(Debug)]
pub struct ArmoryWindow {
    /// The window.
    pub window: FrameId,
    status: FrameId,
    status_text: Option<StringKey>,
    profession: FrameId,
    profession_text: Option<StringKey>,
    same_colour: FrameId,
    reset: FrameId,
    colours: FrameId,
    global: [FrameId; DYE_SLOTS],
    global_arrow: FrameId,
    global_result: FrameId,
    /// The open picker of every colour the mix makes (opened by a result
    /// swatch).
    match_popup: Cell<Option<MatchPopup>>,
    campaign: FrameId,
    search: FrameId,
    /// The search's hint, over the empty, unfocused box.
    search_hint: FrameId,
    labels: FrameId,
    list: FrameId,
    sections: Vec<SectionFrames>,
    preview: FrameId,
    /// The appearance column.
    pub style: style::StyleFrames,
    /// The appearance column's scroll view (a window too
    /// short for the column scrolls it rather than run past its bottom).
    style_view: FrameId,
    /// The dye picker's popup and the swatch it opened from.
    picker_popup: Cell<Option<(FrameId, FrameId)>>,
    open_picker: Option<DyeTarget>,
    /// The open tile menu.
    menu: RefCell<Option<TileMenu>>,
    /// The tile menu's last pick's text ([`Self::take_pick`]).
    picked: RefCell<Option<String>>,
    tip: FrameId,
    /// Whether the list shows labels.
    show_labels: bool,
    /// The window size [`Self::layout`] last laid out; a resize re-lays out.
    laid_out: Cell<[Unit; 2]>,
    /// The two check boxes' labels wrapped at their widths
    /// ("Use same colour", the labels toggle): their rows' least heights.
    wrapped: Cell<[Unit; 2]>,
}

/// One piece tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmoryTile {
    /// Its caption (GWToolbox's label, or an unnamed piece's `0x…`).
    pub name: String,
    /// Its `/armory` command in the section's dyes (the hover's second line).
    pub command: String,
    /// The model and the composite's dye, for the icon.
    pub icon: (u32, ItemDye),
    /// The character wears it.
    pub worn: bool,
}

/// One section: an armour slot or a weapon kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArmorySection {
    /// The kind's caption.
    pub caption: Caption,
    /// Its four dyes (dye colour index).
    pub dyes: [u8; DYE_SLOTS],
    /// The "None" button's tip: `/armory No…`.
    pub none_command: String,
    /// The tree is open.
    pub open: bool,
    /// The guessed-kind sub-tree is open.
    pub guessed_open: bool,
    /// The pieces of known kind.
    pub tiles: Vec<ArmoryTile>,
    /// GWToolbox's guessed kinds.
    pub guessed: Vec<ArmoryTile>,
    /// The unnamed-piece sub-tree is open.
    pub unnamed_open: bool,
    /// The archive's pieces GWToolbox does not name.
    pub unnamed: Vec<ArmoryTile>,
}

/// Which of a section's lists a tile is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceList {
    /// The named pieces of known kind.
    Known,
    /// GWToolbox's guessed kinds ("Type not confirmed").
    Guessed,
    /// The unnamed pieces ("Unnamed").
    Unnamed,
}

/// Which dye a swatch edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DyeTarget {
    /// "Use same colour for all pieces"' dye `i`.
    Global(usize),
    /// Section `s`'s dye `i`.
    Section(usize, usize),
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArmoryView {
    /// A warning line (red), when something is wrong.
    pub status: Option<StringKey>,
    /// "Profession: …".
    pub profession: Option<StringKey>,
    /// "Use same colour for all pieces", and its four dyes.
    pub same_colour: bool,
    /// The global dyes.
    pub global: [u8; DYE_SLOTS],
    /// Reset's state: a preview is on.
    pub previewing: bool,
    /// The campaign filter's choices and pick.
    pub campaigns: Vec<StringKey>,
    /// The picked campaign.
    pub campaign: usize,
    /// "Show labels".
    pub labels: bool,
    /// The sections in order; an empty one is hidden.
    pub sections: Vec<ArmorySection>,
    /// The swatch whose picker is open.
    pub picker: Option<DyeTarget>,
    /// The appearance column (`None`: no character to restyle).
    pub style: Option<style::StyleRows>,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmoryNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// "Use same colour" changed.
    SameColour(bool),
    /// Reset.
    Reset,
    /// A campaign picked.
    Campaign(usize),
    /// The search changed ([`ArmoryWindow::search`]).
    Search,
    /// "Show labels" changed.
    Labels(bool),
    /// A section's tree toggled.
    Section(usize),
    /// A section's guessed sub-tree toggled.
    Guessed(usize),
    /// A section's unnamed sub-tree toggled.
    Unnamed(usize),
    /// A swatch pressed: open (or close) its picker.
    Swatch(DyeTarget),
    /// A colour picked for the open picker's swatch.
    Dye {
        /// The swatch.
        target: DyeTarget,
        /// The colour (dye colour index).
        dye: u8,
    },
    /// A section's "None".
    Clear(usize),
    /// A match row clicked: each slot of a dye row takes its dye, as picking
    /// them one by one would.
    Mix {
        /// The row's four swatches.
        targets: [DyeTarget; DYE_SLOTS],
        /// Their dyes (`DYE_NONE` for an empty slot).
        dyes: [u8; DYE_SLOTS],
    },
    /// A tile pressed.
    Piece {
        /// The section.
        section: usize,
        /// Its list.
        list: PieceList,
        /// The tile.
        index: usize,
    },
    /// An appearance row.
    Style(style::StyleNotify),
    /// A tile menu's "Copy chat command": [`ArmoryWindow::take_pick`] is the
    /// command.
    Copy,
    /// A tile menu's "Guild Wars Wiki": [`ArmoryWindow::take_pick`] is the
    /// piece's name.
    Wiki,
    /// The close box.
    Close,
}

/// The section tree's caption: "Kind (count)".
fn tree_caption(caption: Caption, count: usize) -> LabelText {
    key_text(Some(
        caption.counted(u32::try_from(count).unwrap_or(u32::MAX)),
    ))
}

/// A string by key; none draws nothing.
fn key_text(key: Option<StringKey>) -> LabelText {
    key.map_or_else(
        || LabelText::Authored(RichText::default()),
        |key| LabelText::Client(TextSlot::new(key)),
    )
}

/// An Eden sub-tree's caption, its template's `%num1%` = `count`.
fn eden_caption(caption: EdenText, count: usize) -> LabelText {
    eden_label(caption, Some(u32::try_from(count).unwrap_or(u32::MAX)))
}

impl ArmoryWindow {
    /// The swatch frame of `target`.
    fn swatch_of(&self, target: DyeTarget) -> Option<FrameId> {
        match target {
            DyeTarget::Global(i) => self.global.get(i).copied(),
            DyeTarget::Section(s, i) => self.sections.get(s)?.dyes.get(i).copied(),
        }
    }

    /// The search box's text.
    pub fn search(&self, tree: &mut Tree) -> String {
        tree.control_mut::<EditBox>(self.search)
            .map_or_else(String::new, |e| String::from_utf16_lossy(e.typed_units()))
    }

    /// The character's scene and rect.
    pub fn preview(&self, tree: &Tree) -> Option<(ViewportId, Rect)> {
        tree.abs_rect(self.preview).map(|r| (ARMORY_DOLL, r))
    }

    /// A notify from the tree (after `drop_list::route`, which the window
    /// runs for its drop list).
    #[allow(
        clippy::too_many_lines,
        reason = "one match over every control's notify"
    )]
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> ArmoryNotify {
        // Before the drop lists: a tile menu belongs to no drop list.
        if let Some(pick) = self.menu_pick(tree, n) {
            return pick;
        }
        // The drop list's open / pick plumbing, and the match button's
        // picker.
        let Some(n) = super::widgets::drop_list::route(tree, n) else {
            return ArmoryNotify::Consumed;
        };
        match n {
            Notify::CloseClicked(id) if id == self.window => return ArmoryNotify::Close,
            // A grip drop / re-scale: the columns re-laid out and the tip
            // re-placed in the new size.
            Notify::Resized(id) if id == self.window => {
                self.frame(tree);
                return ArmoryNotify::Consumed;
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let on = matches!(n, Notify::CheckedOn(_));
                if id == self.same_colour {
                    return ArmoryNotify::SameColour(on);
                }
                if id == self.labels {
                    return ArmoryNotify::Labels(on);
                }
            }
            Notify::EditChanged(id) if id == self.search => return ArmoryNotify::Search,
            Notify::Selected { id, index } => {
                if self
                    .picker_popup
                    .get()
                    .is_some_and(|(_, popup)| popup == id)
                {
                    if let (Some(target), Ok(dye)) = (self.open_picker, u8::try_from(index)) {
                        return ArmoryNotify::Dye { target, dye };
                    }
                    return ArmoryNotify::Consumed;
                }
                if let Some(m) = self.match_popup.get() {
                    if id == m.rows {
                        let word = tree
                            .control_mut::<MatchRows>(id)
                            .and_then(|r| r.words.get(usize::try_from(index).ok()?).copied());
                        return word.map_or(ArmoryNotify::Consumed, |w| self.mix(w));
                    }
                    if id == m.field {
                        return self.match_pick(tree, index);
                    }
                }
                let index = usize::try_from(index).unwrap_or(usize::MAX);
                for (section, s) in self.sections.iter().enumerate() {
                    if let Some((_, list)) = s.grids().into_iter().find(|&(g, _)| g == id) {
                        return ArmoryNotify::Piece {
                            section,
                            list,
                            index,
                        };
                    }
                }
            }
            Notify::Activated(id) => {
                // A result swatch opens (or closes) the reverse-dye picker for
                // its row.
                let section = self.sections.iter().position(|s| s.result == id);
                if id == self.global_result || section.is_some() {
                    self.toggle_match(tree, id, section);
                    return ArmoryNotify::Consumed;
                }
                if id == self.campaign {
                    let at = tree.control_mut::<DropList>(id).map_or(0, |d| d.selected());
                    return ArmoryNotify::Campaign(at);
                }
                if id == self.reset {
                    return if tree.is_enabled(id) {
                        ArmoryNotify::Reset
                    } else {
                        ArmoryNotify::Consumed
                    };
                }
                if let Some(i) = self.global.iter().position(|&g| g == id) {
                    return ArmoryNotify::Swatch(DyeTarget::Global(i));
                }
                for (si, s) in self.sections.iter().enumerate() {
                    if let Some(i) = s.dyes.iter().position(|&d| d == id) {
                        return ArmoryNotify::Swatch(DyeTarget::Section(si, i));
                    }
                    if id == s.none {
                        return ArmoryNotify::Clear(si);
                    }
                    if id == s.header {
                        return ArmoryNotify::Section(si);
                    }
                    if id == s.guessed_header {
                        return ArmoryNotify::Guessed(si);
                    }
                    if id == s.unnamed_header {
                        return ArmoryNotify::Unnamed(si);
                    }
                }
            }
            _ => {}
        }
        if let Some(s) = self.style.notify(tree, n) {
            return ArmoryNotify::Style(s);
        }
        ArmoryNotify::Pass(n)
    }

    /// The dye picker as a tree popup under its swatch (`Tree::open_popup`:
    /// below, else above), its colour `picked`: opened, moved to another
    /// swatch or closed as [`Self::open_picker`] says. A press outside closes
    /// it (`Tree::popup_press`); the host learns it by
    /// [`Self::picker_closed`].
    fn sync_picker(&self, tree: &mut Tree, picked: u8) {
        let owner = self.open_picker.and_then(|t| self.swatch_of(t));
        if let Some((was, popup)) = self.picker_popup.get()
            && (Some(was) != owner || tree.popup_of(was) != Some(popup))
        {
            tree.close_popup(popup);
            self.picker_popup.set(None);
        }
        let Some(owner) = owner else {
            return;
        };
        if let Some((_, popup)) = self.picker_popup.get() {
            if let Some(p) = tree.control_mut::<PickerFrame>(popup) {
                p.picked = picked;
            }
        } else {
            let open =
                tree.open_popup(owner, PickerFrame::size(), Box::new(PickerFrame { picked }));
            self.picker_popup.set(open.map(|popup| (owner, popup)));
        }
    }

    /// Whether the open dye picker was closed by the tree (a press outside
    /// it, its swatch scrolled away): the host's picker state ends then.
    #[must_use]
    pub fn picker_closed(&self, tree: &Tree) -> bool {
        self.open_picker.is_some()
            && self
                .picker_popup
                .get()
                .is_none_or(|(owner, popup)| tree.popup_of(owner) != Some(popup))
    }

    /// The dye picker's popup, while open (tests).
    #[cfg(test)]
    fn picker_frame(&self, tree: &Tree) -> Option<FrameId> {
        self.picker_popup
            .get()
            .filter(|&(owner, popup)| tree.popup_of(owner) == Some(popup))
            .map(|(_, popup)| popup)
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// Whether section `s` shows: it has a piece in any list.
fn section_shown(s: &ArmorySection) -> bool {
    !(s.tiles.is_empty() && s.guessed.is_empty() && s.unnamed.is_empty())
}

#[cfg(test)]
mod tests;
