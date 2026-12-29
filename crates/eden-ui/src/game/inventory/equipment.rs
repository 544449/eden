//! The Inventory dialog (`I`): the floating dialog (style [`WINDOW_STYLE`],
//! key action `0x8b`, form rect 4,60 `lt`), titled [`TITLE`].
//!
//! The inventory stacks, top down: the posse roster (centred, then 2;
//! [`super::posse`]; Eden hides it without heroes, [`posse::shown`]), the
//! equipment pane (full width), 5, the bag strip (full width), 8, and the
//! docked bag (one carried bag at a time, centred; the same bag again closes
//! it).
//!
//! The equipment pane has the teal shelf art [`BACKGROUND_PLAYER`] /
//! [`BACKGROUND_HERO`], "Weapon Sets" [`text::WEAPON_SETS`], the doll, one slot
//! per equip slot (as [`SLOTS`] lists them, filled from the equipped item), the
//! gold, [`text::IDENTIFY_ALL`], all placed by the `Inventory-Equipment` form.
//! A drop on a slot equips (`CtoS 48`); an equipped item dragged away moves
//! (`CtoS 114`).
//!
//! The strip has `Slot1`–`Slot5` (the carried bags' items) and `Trash`, placed
//! by form [`BAGS_FORM`]; its buttons carry the `OpenBackpack`..`OpenBag2` keys
//! (the bags' keys changed: actions `0xb2`–`0xb5`), and a click toggles the
//! docked bag.
//!
//! The doll is a [`ViewportFrame`] on scene [`INVENTORY_DOLL`] (mechanism
//! A): the composition root draws the character there, from
//! [`EquipmentWindow::doll_request`].
//!
//! `SaveLoad` (shown for a `PvP` character only) is the equipment templates'
//! storage button: its menu's pick opens a template dialog
//! (`super::super::templates`).
//!
//! `Cape` is the slot that never holds an item: its silhouette is the plain or
//! the guild cape by the guild's level. `PvpItem` ("`PvP` Equipment") replaces
//! `IdentifyAll` for a `PvP` character in an outpost ([`pvp_button`]); it opens
//! `PvpItemCreate`, not the equipment templates (those are `SaveLoad`'s). The
//! equip slots' item images keep no background (the slot cells:
//! [`super::SlotArt`]); the shelf art shows through.
//!
//! Eden's divergences: the posse roster's portraits, the `PvpItemCreate` window
//! the `PvP` button opens, the slots' tips, the strip's key labels and the
//! Weapon Sets dialog are not done yet; the title is [`TITLE`] without the
//! character's name.
//!
//! An empty slot shows its silhouette: cell [`SLOT_SILHOUETTES`] /
//! [`STRIP_SILHOUETTES`] of [`SILHOUETTES`], the sheet by the player's sex.

use eden_client::ui_forms::UiForms;

use super::super::cursor::CursorKind;
use super::super::forms::{SafeZone, place_form};
use super::super::skills_window::menu;
use super::super::skills_window::parts::VerticalGap;
use super::super::text::LabelText;
use super::super::widgets::button::{Button, ButtonSkin, check_native_height};
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{
    Control, DeviceRect, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify,
    Rect, Resources, TextSource, Tree, Unit, ViewportFrame, ViewportId,
};
use super::gold::GoldDisplay;
use super::mobile::{self, ItemAction, ItemPanel};
use super::posse::{self, PosseRoster, PosseView};
use super::{
    BagAction, BagFrame, BagView, DRAG_START, SLOT_IMAGE_FLAGS, SlotArt, SlotItem, TrashFrame,
    bag_size, draw_slot,
};

/// The dialog's style: close box `0x1`, caption `0x40`, `0x100`.
pub const WINDOW_STYLE: u32 = 0x141;
/// The Inventory dialog's title string.
pub const TITLE: u32 = 0x351;
/// The form the equipment frame places its children with.
pub const FORM: &str = "Inventory-Equipment";
/// The form the bags places the strip with.
pub const BAGS_FORM: &str = "Inventory-Bags";
/// The form rect position.
pub const WINDOW_POS: [Unit; 2] = [4.0, 60.0];
/// The equip slots.
pub const EQUIP_SLOTS: usize = 9;
/// The strip's bag buttons (`Slot1`–`Slot5`).
pub const STRIP_BAGS: usize = 5;
/// The doll's scene (Eden's number, beside the card scenes' `0x200`).
pub const INVENTORY_DOLL: ViewportId = ViewportId(0x300);
/// The posse roster's doll scenes: cell `i` draws `INVENTORY_POSSE_DOLLS + i`
/// (`posse::doll_viewport`; Eden's number, after the doll's).
pub const INVENTORY_POSSE_DOLLS: ViewportId = ViewportId(0x310);
/// The gaps: 2 under the posse roster, 5 under the equipment pane, 8 above
/// the open bag.
const ROSTER_GAP: Unit = 2.0;
const PANE_GAP: Unit = 5.0;
const STRIP_GAP: Unit = 8.0;
/// The form whose width is the mobile page's own.
const MOBILE_FORM: &str = "InventoryMobile";
/// The mobile page's gold readout's height.
const MOBILE_GOLD_H: Unit = 24.0;
/// The storage's width on the mobile page, at the equipment's design height.
const MOBILE_STORAGE_W: Unit = 220.0;
/// The gold's stand-in width until the form sizes it
/// (`[Inventory-Equipment]` `Gold = 0,295,0,24,lt`; assumed).
const GOLD_W: Unit = 100.0;

/// The shelf art, native `256 × 256`: the teal shelves, for the controlled
/// character (path units `0x1164 0x0102`)…
pub const BACKGROUND_PLAYER: u32 = 134_757;
/// …and for a hero (`0x843f 0x0103`).
pub const BACKGROUND_HERO: u32 = 229_440;

/// The shelf art stretched over the pane, alpha-blended.
#[derive(Debug)]
pub struct EquipBackground {
    file: u32,
}

impl Control for EquipBackground {
    fn kind(&self) -> &'static str {
        "equip_background"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        super::super::skin::image(
            out,
            res,
            self.file,
            None,
            view.rect,
            view.scale,
            [0xff; 4],
            super::super::Blend::Alpha,
        );
    }
}

/// [`BACKGROUND_PLAYER`] while the pane shows the controlled character, else
/// [`BACKGROUND_HERO`].
#[must_use]
pub fn background_art(posse: &PosseView) -> u32 {
    if shows_controlled(posse) {
        BACKGROUND_PLAYER
    } else {
        BACKGROUND_HERO
    }
}

/// Whether the pane shows the controlled character (no posse selection,
/// or the controlled one selected), not a hero.
#[must_use]
pub fn shows_controlled(posse: &PosseView) -> bool {
    let player = posse.agents.first().copied();
    !matches!(posse.selected, Some(a) if Some(a) != player)
}

/// The parts the pane shows only for the controlled character: weapon sets,
/// the costume slots, gold, the cape and the four visibility buttons. A hero's
/// pane has none of them; the bag strip is the inventory's, not the pane's, and
/// stays the player's.
pub const CONTROLLED_ONLY: [u32; 9] = [0x1, 0xa, 0xb, 0xd, 0x10, 0x12, 0x13, 0x14, 0x15];

/// The silhouette lists, male then female (path units `0x6b1f` / `0x6b1d`
/// `0x0102`): 52 × 64 cells in 260 × 256.
pub const SILHOUETTES: [u32; 2] = [157_728, 157_726];
const SILHOUETTE_CELL: [u32; 2] = [52, 64];

/// The silhouette sheet for the player's sex.
#[must_use]
pub const fn silhouette_sheet(female: bool) -> u32 {
    let [male, female_sheet] = SILHOUETTES;
    if female { female_sheet } else { male }
}
const SILHOUETTE_SHEET: [u32; 2] = [260, 256];
/// An empty slot's cell by equipment slot id.
pub const SLOT_SILHOUETTES: [u32; EQUIP_SLOTS] = [6, 7, 1, 3, 0, 5, 2, 14, 9];
/// The strip's cells: backpack, belt pouch, bag, bag, equipment pack.
pub const STRIP_SILHOUETTES: [u32; STRIP_BAGS] = [10, 12, 11, 11, 12];

/// The client strings.
pub mod text {
    /// "Weapon Sets".
    pub const WEAPON_SETS: u32 = 0x488;
    /// "Identify All".
    pub const IDENTIFY_ALL: u32 = 0x1_3968;
    /// "`PvP` Equipment" (also `PvpItemCreate`'s title).
    pub const PVP_EQUIPMENT: u32 = 0xc553;
}

/// The slots: name and child code; the equipment slot id is the code − 3.
pub const SLOTS: [(&str, u32); EQUIP_SLOTS] = [
    ("PrimaryHand", 3),
    ("SecondaryHand", 4),
    ("ChestArmor", 5),
    ("LegArmor", 6),
    ("Helm", 7),
    ("Boots", 8),
    ("Gloves", 9),
    ("Costume1", 10),
    ("Costume2", 11),
];

/// The visibility buttons: name and child code.
pub const VIS: [(&str, u32); 4] = [
    ("VisCape", 0x12),
    ("VisHelm", 0x13),
    ("VisCostume1", 0x14),
    ("VisCostume2", 0x15),
];
/// Each button's bits in the visibility word.
pub const VIS_MASKS: [u32; 4] = [0x3, 0xc, 0x30, 0xc0];
/// Each button's four (visibility state, bits) entries: the first whose bits
/// match under the mask is shown, else the last.
pub const VIS_STATES: [[(u8, u32); 4]; 4] = [
    [(0, VIS_ALWAYS), (2, 0x1), (5, 0x2), (6, 0)],
    [(0, VIS_ALWAYS), (2, 0x4), (4, 0x8), (3, 0)],
    [(1, VIS_ALWAYS), (2, 0x10), (4, 0x20), (3, 0)],
    [(1, VIS_ALWAYS), (2, 0x40), (4, 0x80), (3, 0)],
];
/// A [`VIS_STATES`] bits entry that matches every visibility word.
const VIS_ALWAYS: u32 = u32::MAX;
/// Visibility states' strings: Always Show, Always Show (Except `PvP`), Hide
/// in Towns and Outposts, Always Hide, Hide in Combat Areas, Hide in Combat
/// Areas (Except `PvP`), Always Hide (Except `PvP`).
pub const VIS_TEXT: [u32; 7] = [0x32c, 0x1_5bde, 0x32d, 0x330, 0x32e, 0x32f, 0x331];
/// The visibility buttons' icon list (24×24 cells in 128×64, path units
/// `0x6b21 0x0102`).
pub const VIS_ICONS: u32 = 157_730;
const VIS_CELL: [u32; 2] = [24, 24];
const VIS_SHEET: [u32; 2] = [128, 64];
/// A visibility state's icon cell: the idle icon; the pushed one is `+ 1`, as
/// every such button.
pub const VIS_ICON_CELL: [u32; 7] = [0, 0, 2, 6, 4, 4, 6];

/// A visibility button's `(background, icon)`
/// cells for `status`, pushed or not.
#[must_use]
pub fn vis_cells(status: u8, pushed: bool) -> (u32, u32) {
    let icon = VIS_ICON_CELL.get(usize::from(status)).copied().unwrap_or(0);
    if pushed {
        (VIS_BACKGROUND_PUSHED, icon | 1)
    } else {
        (VIS_BACKGROUND_UP, icon)
    }
}
/// The button's background list (24×24 cells in 64×32, path units
/// `0x6b23 0x0102`): cell 1 is the **pushed** look and cell 0 the idle one, as
/// for every button of this kind (`skills_window::TEMPLATES_BACKGROUND`).
pub const VIS_BACKGROUND: u32 = 157_732;
const VIS_BACKGROUND_SHEET: [u32; 2] = [64, 32];
/// Idle.
pub const VIS_BACKGROUND_UP: u32 = 0;
/// Pushed.
pub const VIS_BACKGROUND_PUSHED: u32 = 1;
/// Its highlight (32×32, path units `0x573b 0x0102`), under the pointer.
pub const VIS_HIGHLIGHT: u32 = 152_636;
/// A visibility button's size.
const VIS_SIZE: Unit = 24.0;
/// The status menu: the button's four statuses.
fn vis_menu_items(button: usize) -> Vec<menu::MenuItem> {
    VIS_STATES.get(button).map_or_else(Vec::new, |states| {
        states
            .iter()
            .map(|&(status, _)| menu::MenuItem {
                value: u32::from(status),
                icon: VIS_ICON_CELL.get(usize::from(status)).copied().unwrap_or(0),
                text: eden_client::ui_strings::StringKey::Id(
                    VIS_TEXT.get(usize::from(status)).copied().unwrap_or(0),
                ),
                enabled: true,
            })
            .collect()
    })
}

/// The status menu's entry icons.
const VIS_MENU_ICONS: super::super::skills_window::parts::ImageList =
    super::super::skills_window::parts::ImageList {
        file: VIS_ICONS,
        cell: VIS_CELL,
        sheet: VIS_SHEET,
    };

/// Button `button`'s entry for `bits`.
#[must_use]
pub fn vis_entry(button: usize, bits: u32) -> usize {
    let (Some(states), Some(&mask)) = (VIS_STATES.get(button), VIS_MASKS.get(button)) else {
        return 0;
    };
    states
        .iter()
        .take(3)
        .position(|&(_, b)| (b ^ bits) & mask == 0)
        .unwrap_or(3)
}

/// A visibility button: background, status icon and hover highlight; a click
/// opens the status menu.
///
/// **Assumed**: the parts' layers (Eden draws background, icon, highlight) and
/// the highlight over the button's rect while hovered. The pushed look shows
/// only while held ([`vis_cells`]).
#[derive(Debug, Default)]
pub struct VisButton {
    status: u8,
    state: super::super::widgets::button::ButtonState,
}

impl Control for VisButton {
    fn kind(&self) -> &'static str {
        "vis_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::super::skin::{ImageCell, image};
        let (background, icon) = vis_cells(self.status, self.state.down());
        let parts = [
            (VIS_BACKGROUND, background, VIS_BACKGROUND_SHEET),
            (VIS_ICONS, icon, VIS_SHEET),
        ];
        for (file, index, sheet) in parts {
            let cell = ImageCell {
                index,
                cell: VIS_CELL,
                sheet,
            };
            image(
                out,
                res,
                file,
                Some(cell),
                view.rect,
                view.scale,
                [0xff; 4],
                super::super::Blend::Alpha,
            );
        }
        if view.hovered {
            image(
                out,
                res,
                VIS_HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                super::super::Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// The strip's names (`Inventory-Bags`).
const STRIP: [&str; STRIP_BAGS] = ["Slot1", "Slot2", "Slot3", "Slot4", "Slot5"];

/// Where on the mobile page an item lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemPlace {
    /// Worn, in this equipment slot id.
    Worn(usize),
    /// A bag of the strip, by its bag slot.
    Bag(usize),
    /// In this slot of the open bag.
    Docked(usize),
}

/// What the dialog shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts to show")]
pub struct EquipView {
    /// The equipped item per equipment slot id.
    pub slots: [Option<SlotItem>; EQUIP_SLOTS],
    /// The character carries a bundle: the hand items rest.
    pub bundle: bool,
    /// The character's gold.
    pub gold: u32,
    /// The carried bags' own items, by bag slot 0–4.
    pub bags: [Option<SlotItem>; STRIP_BAGS],
    /// The docked bag's page, when one is docked.
    pub docked: Option<BagView>,
    /// The mobile page shows the storage or the unclaimed items in the place
    /// of the posse and the equipment.
    pub storage: bool,
    /// The item chosen on the mobile page, lit where it lies.
    pub selected: Option<ItemPlace>,
    /// The player's visibility bits.
    pub stat_vis: u32,
    /// The posse roster: whose equipment the pane shows.
    pub posse: PosseView,
    /// The player is female: the silhouettes' sheet.
    pub female: bool,
    /// The player is prebuilt: the `SaveLoad` button shows.
    pub prebuilt: bool,
    /// The map (its menu's outpost-only entry).
    pub mission_map: Option<u32>,
    /// The level `(0)`: the player's guild's level, 0 unguilded (the
    /// cape slot).
    pub guild_level: u32,
}

/// `SaveLoad`'s child code in the equipment frame.
pub const SAVE_LOAD_CODE: u32 = 0x11;
/// `PvpItem`'s child code.
pub const PVP_ITEM_CODE: u32 = 0xf;
/// `Cape`'s child code.
pub const CAPE_CODE: u32 = 0x10;
/// The cape's silhouette cells: the plain cape, and the guild cape once the
/// guild may wear one.
pub const CAPE_CELL: u32 = 0x11;
/// See [`CAPE_CELL`].
pub const CAPE_CELL_GUILD: u32 = 0x12;
/// `guild_level(0) > 0x13`: the guild has a cape (the cell, and `VisCape`
/// shown). Its tip is string `0x324`, else `0x325` (not done yet: the
/// Inventory's tips are not registered).
pub const CAPE_LEVEL: u32 = 0x14;

/// Whether the player's guild (by its level) has a cape.
#[must_use]
pub const fn has_cape(guild_level: u32) -> bool {
    guild_level >= CAPE_LEVEL
}

/// The cape slot's silhouette cell for `guild_level`.
#[must_use]
pub const fn cape_cell(guild_level: u32) -> u32 {
    if has_cape(guild_level) {
        CAPE_CELL_GUILD
    } else {
        CAPE_CELL
    }
}

/// Whether `PvpItem` stands instead of `IdentifyAll`: a `PvP` character in an
/// outpost.
#[must_use]
pub fn pvp_button(view: &EquipView) -> bool {
    view.prebuilt && view.mission_map == Some(0)
}

/// What [`EquipmentWindow::doll_request`] asks the composition root for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DollRequest {
    /// The scene to draw (the doll's [`ViewportFrame`]).
    pub viewport: ViewportId,
    /// The doll's rect on the screen, frame units.
    pub rect: Rect,
    /// The same in device pixels.
    pub device: DeviceRect,
    /// The agent to draw (the posse roster's selection, else the
    /// controlled character).
    pub agent: Option<u32>,
    /// What it wears, per equipment slot id (model file, dye): the snapshot
    /// the slots show.
    pub equipment: [Option<SlotItem>; EQUIP_SLOTS],
}

/// One equip slot, the cape slot, or a strip bag button.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent control states")]
pub struct EquipSlotFrame {
    item: Option<SlotItem>,
    /// The empty slot's silhouette cell.
    silhouette: Option<u32>,
    /// Its sheet ([`SILHOUETTES`]).
    sheet: u32,
    /// An equip slot (or the cape): the item image never keeps its background
    /// ([`super::SlotArt`]). A strip button keeps its bag cell and shows the
    /// background under its bag.
    equipment: bool,
    press: Option<([Unit; 2], [Unit; 2])>,
    drop: Option<[Unit; 2]>,
    clicked: bool,
    /// The press moved past [`DRAG_START`] on an item: it is dragged
    /// ([`super::style::LIGHT`]).
    dragging: bool,
    /// A drag over the slot is accepted ([`super::style::LIT`];
    /// [`EquipmentWindow::set_lit`]).
    lit: bool,
    /// Its item is the mobile page's chosen one: lit too.
    selected: bool,
    /// Its hand item rests ([`eden_client::inventory::hands_at_rest`]).
    at_rest: bool,
}

impl EquipSlotFrame {
    /// The image style: [`SLOT_IMAGE_FLAGS`], light while dragged, lit
    /// while a drag over it is accepted, the red "no" sign over an item at rest
    /// that is not dragged.
    fn style(&self) -> u32 {
        let mut flags = SLOT_IMAGE_FLAGS;
        if self.dragging {
            flags |= super::style::LIGHT;
        } else if self.at_rest && self.item.is_some() {
            flags |= super::style::RED;
        }
        if self.lit || self.selected {
            flags |= super::style::LIT;
        }
        flags
    }
}

impl Control for EquipSlotFrame {
    fn kind(&self) -> &'static str {
        "equip_slot"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let art = self.silhouette.map(|index| SlotArt {
            cell: super::super::skin::ImageCell {
                index,
                cell: SILHOUETTE_CELL,
                sheet: SILHOUETTE_SHEET,
            },
            sheet: self.sheet,
            background_with_item: !self.equipment,
        });
        draw_slot(
            self.item.as_ref(),
            art,
            self.style(),
            view.rect,
            out,
            res,
            view.scale,
        );
    }

    /// A press on the item may become a drag; released past
    /// [`DRAG_START`] it drops where the pointer is, else it is a click.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = Some((abs, abs));
                self.dragging = false;
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.1 = abs;
                    self.dragging |= self.item.is_some()
                        && (abs[0] - p.0[0]).hypot(abs[1] - p.0[1]) >= DRAG_START;
                }
                None
            }
            FrameEvent::Release { inside } => {
                self.dragging = false;
                let (from, to) = self.press.take()?;
                if (to[0] - from[0]).hypot(to[1] - from[1]) >= DRAG_START {
                    self.item.map(|_| {
                        self.drop = Some(to);
                        Notify::Activated(view.id)
                    })
                } else {
                    inside.then(|| {
                        self.clicked = true;
                        Notify::Activated(view.id)
                    })
                }
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

/// A frame whose children draw (the pane, the strip).
#[derive(Debug)]
pub(super) struct Group;

impl Control for Group {
    fn kind(&self) -> &'static str {
        "group"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// What [`EquipmentWindow::notify`] made of a notify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EquipNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// The item in equipment slot id `slot` dropped at `point` (absolute).
    Drop {
        /// The equip slot.
        slot: usize,
        /// Where.
        point: [Unit; 2],
    },
    /// Equipment slot id `slot` clicked (no drag).
    SlotClick {
        /// The equip slot.
        slot: usize,
    },
    /// A button of the mobile page's action list.
    Action(ItemAction),
    /// The gold readout dragged and released at `point` (absolute): the gold
    /// drop's gesture.
    GoldDrop {
        /// Where.
        point: [Unit; 2],
    },
    /// Identify All.
    IdentifyAll,
    /// "`PvP` Equipment": toggles the `PvpItemCreate` dialog when [`pvp_button`]
    /// holds.
    PvpEquipment,
    /// Weapon Sets.
    WeaponSets,
    /// A strip button: dock bag slot `0`–`4`, or undock it.
    BagToggle(usize),
    /// A strip button's bag dragged and released at `point` (absolute): the bag
    /// drop's gesture.
    BagDrop {
        /// The strip slot (as [`Self::BagToggle`]'s).
        bag: usize,
        /// Where.
        point: [Unit; 2],
    },
    /// The docked bag's `slot` dropped at `point`.
    DockedDrop {
        /// The bag slot id.
        bag: usize,
        /// Its slot.
        slot: usize,
        /// Where (absolute).
        point: [Unit; 2],
    },
    /// A visibility menu's pick: button `button` to its entry `entry`
    /// (the menu's selection).
    SetVis {
        /// The button (0 cape, 1 helm, 2 costume, 3 costume headpiece).
        button: usize,
        /// Its entry in [`VIS_STATES`].
        entry: usize,
    },
    /// The docked bag's `slot` double-clicked.
    DockedUse {
        /// The bag slot.
        bag: usize,
        /// Its slot.
        slot: usize,
    },
    /// The docked bag's `slot` clicked (no drag).
    DockedClick {
        /// The bag slot.
        bag: usize,
        /// Its slot.
        slot: usize,
    },
    /// A posse doll clicked: its agent.
    Posse(u32),
    /// The `SaveLoad` menu's pick (`super::super::templates::Dialog::from_menu_value`).
    TemplatePicked(u32),
}

/// The open dialog.
#[derive(Debug)]
pub struct EquipmentWindow {
    /// The dialog.
    pub window: FrameId,
    pane: FrameId,
    background: FrameId,
    slots: Vec<FrameId>,
    doll: FrameId,
    gold: FrameId,
    identify: FrameId,
    /// `PvpItem` (code `0xf`): "`PvP` Equipment", in `IdentifyAll`'s place.
    pvp: FrameId,
    /// `Cape` (code `0x10`).
    cape: FrameId,
    weapon_sets: FrameId,
    strip: FrameId,
    bags: Vec<FrameId>,
    trash: FrameId,
    docked: FrameId,
    vis: Vec<FrameId>,
    /// `SaveLoad` (code `0x11`): the equipment templates' storage button.
    save_load: FrameId,
    /// The map for its menu's outpost-only entry.
    mission_map: Option<u32>,
    posse: PosseRoster,
    /// The docked bag slot.
    docked_bag: Option<usize>,
    /// The pane's and the strip's design sizes.
    pane_size: [Unit; 2],
    strip_size: [Unit; 2],
    /// The mobile page's own parts; `None`: the desktop's dialog.
    mobile: Option<MobileParts>,
}

/// What only the mobile page has.
#[derive(Debug)]
struct MobileParts {
    /// The line right of the posse.
    gap: FrameId,
    panel: ItemPanel,
    /// Where the storage or the unclaimed items stand.
    storage: Rect,
}

impl EquipmentWindow {
    /// Opens the dialog at its form rect; `None` without the forms.
    #[allow(clippy::too_many_lines, reason = "one window build, child by child")]
    pub fn open(tree: &mut Tree, forms: &UiForms, view: &EquipView) -> Option<Self> {
        let pane_size = forms.form(FORM)?.def_size.map(Unit::from);
        let strip_size = forms.form(BAGS_FORM)?.def_size.map(Unit::from);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let width = pane_size[0].max(strip_size[0]);
        let rect = Rect::new(
            WINDOW_POS[0],
            WINDOW_POS[1],
            width + left + right,
            top + bottom,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::super::window_styles::WindowKind::Dialog(0x24),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("Inventory"));
        // `Inventory` lock `lt`.
        tree.anchor_window(
            window,
            super::super::layout::WindowKey(0x42),
            super::super::layout::frame_flags::LEFT | super::super::layout::frame_flags::TOP,
        );
        let add = |tree: &mut Tree, parent: FrameId, size: [Unit; 2], control: Box<dyn Control>| {
            tree.add(
                parent,
                FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), control),
            )
        };
        let pane = add(tree, window, [width, pane_size[1]], Box::new(Group));
        tree.set_identity(pane, Some(7), Some("Equipment"));
        // Created first, so it draws under the doll and the slots.
        let background = add(
            tree,
            pane,
            [0.0; 2],
            Box::new(EquipBackground {
                file: background_art(&view.posse),
            }),
        );
        tree.set_identity(background, Some(0), Some("Background"));
        // The doll before the slots: a later sibling is the topmost, so a press on
        // a slot over the doll reaches the slot (its drag) and only the bare
        // doll orbits. Created after the slots, the doll would take the slots'
        // presses (an equipped weapon could not be dragged out; the camera
        // would turn instead).
        let doll = add(
            tree,
            pane,
            [0.0; 2],
            Box::new(ViewportFrame::new(INVENTORY_DOLL, true)),
        );
        tree.set_identity(doll, Some(2), Some("Doll"));
        let slot = |cell: u32, equipment: bool| EquipSlotFrame {
            silhouette: Some(cell),
            sheet: silhouette_sheet(view.female),
            equipment,
            ..EquipSlotFrame::default()
        };
        let slots = SLOTS
            .iter()
            .zip(SLOT_SILHOUETTES)
            .map(|(&(name, code), cell)| {
                let id = add(tree, pane, [0.0; 2], Box::new(slot(cell, true)));
                tree.set_identity(id, Some(code), Some(name));
                id
            })
            .collect();
        // `Cape`: never an item, only the cape silhouette by the guild's
        // level.
        let cape = add(
            tree,
            pane,
            [0.0; 2],
            Box::new(slot(cape_cell(view.guild_level), true)),
        );
        tree.set_identity(cape, Some(CAPE_CODE), Some("Cape"));
        // The mobile page has it under the item's panel.
        let is_mobile = tree.is_mobile();
        let mut readout = GoldDisplay::new(view.gold);
        if !is_mobile {
            // Its form's row stands at the left, as wide as the box: the Weapon
            // Sets button is just right of the widest amount.
            readout = readout.from_left();
        }
        let gold = add(
            tree,
            if is_mobile { window } else { pane },
            [GOLD_W, 0.0],
            Box::new(readout),
        );
        tree.set_identity(gold, Some(0xd), Some("Gold"));
        // `IdentifyAll`, `PvpItem` and `ConfigEquipSets` are check-style
        // buttons: the check skin, one default text line plus the check
        // border high (as high as the template icon at the default scale).
        let button = |tree: &mut Tree, code: u32, name: &'static str, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Check,
            );
            let h = check_native_height(tree.scale());
            let f = add(tree, pane, [0.0, h], Box::new(b));
            tree.set_identity(f, Some(code), Some(name));
            f
        };
        let identify = button(tree, 0xe, "IdentifyAll", text::IDENTIFY_ALL);
        // The same place holds `PvpItem` (code `0xf`, "PvP Equipment") instead
        // of `IdentifyAll` for a `PvP` character in an outpost ([`pvp_button`]).
        let pvp = button(tree, PVP_ITEM_CODE, "PvpItem", text::PVP_EQUIPMENT);
        let vis = VIS
            .iter()
            .map(|&(name, code)| {
                let id = add(tree, pane, [VIS_SIZE; 2], Box::<VisButton>::default());
                tree.set_identity(id, Some(code), Some(name));
                id
            })
            .collect();
        let weapon_sets = button(tree, 1, "ConfigEquipSets", text::WEAPON_SETS);
        // `SaveLoad`: the equipment templates' menu.
        let save_load = add(
            tree,
            pane,
            [menu::BUTTON; 2],
            Box::new(super::super::skills_window::parts::MenuButton {
                background: super::super::skills_window::TEMPLATES_BACKGROUND,
                icons: super::super::skills_window::TEMPLATES_ICONS,
                icon: super::super::skills_window::TEMPLATES_ICON,
                open: false,
            }),
        );
        tree.set_identity(save_load, Some(SAVE_LOAD_CODE), Some("SaveLoad"));
        tree.set_visible(save_load, view.prebuilt);
        let _ = place_form(tree, pane, forms, FORM, SafeZone::NONE);
        let strip = add(tree, window, [width, strip_size[1]], Box::new(Group));
        tree.set_identity(strip, Some(6), Some("Bags"));
        let bags = STRIP
            .iter()
            .zip(STRIP_SILHOUETTES)
            .map(|(&name, cell)| {
                let id = add(tree, strip, [0.0; 2], Box::new(slot(cell, false)));
                tree.set_identity(id, None, Some(name));
                id
            })
            .collect();
        let trash = add(tree, strip, [0.0; 2], Box::new(TrashFrame));
        tree.set_identity(trash, None, Some("Trash"));
        let docked = add(tree, window, [0.0; 2], Box::new(BagFrame::new(true)));
        tree.set_visible(docked, false);
        let posse = PosseRoster::open(tree, window);
        posse.set_dolls(tree, Some(INVENTORY_POSSE_DOLLS));
        let mobile = is_mobile.then(|| {
            if let Some(form) = forms.form(MOBILE_FORM) {
                tree.set_default_size(window, form.def_size.map(Unit::from));
            }
            let gap = add(tree, window, [0.0; 2], Box::new(VerticalGap));
            tree.set_mouse_enabled(gap, false);
            let panel = ItemPanel::open(tree, window);
            MobileParts {
                gap,
                panel,
                storage: Rect::default(),
            }
        });
        let mut out = Self {
            window,
            pane,
            background,
            slots,
            doll,
            gold,
            identify,
            pvp,
            cape,
            weapon_sets,
            strip,
            bags,
            trash,
            docked,
            vis,
            save_load,
            mission_map: view.mission_map,
            posse,
            docked_bag: None,
            pane_size,
            strip_size,
            mobile,
        };
        // The slots, the strip and the docked bag from `view` at once (they
        // were made empty above), then the layout.
        out.update(tree, view, forms);
        Some(out)
    }

    /// Sizes the dialog: the pane, the strip, the docked bag.
    fn layout(&mut self, tree: &mut Tree, view: &EquipView, forms: &UiForms) {
        if self.mobile.is_some() {
            self.layout_mobile(tree, view, forms);
            return;
        }
        let [left, top, _, bottom] = tree.content_inset(self.window);
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let width = self.pane_size[0].max(self.strip_size[0]);
        // The posse roster centred on top, then 2; none without heroes
        // (`posse::shown`, Eden's).
        let mut y = top;
        let roster = posse::shown(&view.posse);
        tree.set_visible(self.posse.frame, roster);
        if roster {
            let [rw, rh] = posse::size(width);
            let x = left + ((width - rw) * 0.5).trunc();
            self.posse.layout(tree, Rect::new(x, top, rw, rh));
            y += rh + ROSTER_GAP;
        }
        tree.set_rect(self.pane, Rect::new(left, y, width, self.pane_size[1]));
        y += self.pane_size[1] + PANE_GAP;
        tree.set_rect(self.strip, Rect::new(left, y, width, self.strip_size[1]));
        let _ = place_form(tree, self.strip, forms, BAGS_FORM, SafeZone::NONE);
        y += self.strip_size[1] + STRIP_GAP;
        let shown = view.docked.is_some();
        tree.set_visible(self.docked, shown);
        if let Some(bag) = &view.docked {
            let [w, h] = bag_size(super::MIN_COLUMNS, bag.slots.len());
            let x = left + ((width - w) * 0.5).trunc();
            tree.set_rect(self.docked, Rect::new(x, y, w, h));
            y += h;
        }
        tree.set_rect(
            self.window,
            Rect::new(frame.x, frame.y, frame.w, y + bottom),
        );
    }

    /// The mobile page: from the left the posse, a line and the equipment,
    /// all of the full height; on the right the bags over the open one; the
    /// item's panel over the gold between them. The equipment and the bags
    /// keep their shapes and grow with the height. The storage or the
    /// unclaimed items take the place of the posse and the equipment.
    fn layout_mobile(&mut self, tree: &mut Tree, view: &EquipView, forms: &UiForms) {
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let (Some(frame), Some(parts)) = (tree.rect(self.window), self.mobile.as_mut()) else {
            return;
        };
        let end = frame.w - right;
        let height = (frame.h - top - bottom).max(0.0);
        let scale = height / self.pane_size[1];
        let mut x = left;
        // None without heroes, as on the desktop (`posse::shown`, Eden's).
        let roster = posse::shown(&view.posse) && !view.storage;
        tree.set_visible(self.posse.frame, roster);
        tree.set_visible(parts.gap, roster);
        tree.set_visible(self.pane, !view.storage);
        parts.storage = Rect::new(left, top, MOBILE_STORAGE_W * scale, height);
        if roster {
            let w = posse::column_width(height);
            self.posse.layout_column(tree, Rect::new(x, top, w, height));
            x += w + ROSTER_GAP;
            tree.set_rect(parts.gap, Rect::new(x, top, VerticalGap::WIDTH, height));
            x += VerticalGap::WIDTH + ROSTER_GAP;
        }
        let pane = Rect::new(x, top, self.pane_size[0] * scale, height);
        tree.set_rect(self.pane, pane);
        let _ = place_form(tree, self.pane, forms, FORM, SafeZone::NONE);
        let [strip_w, strip_h] = self.strip_size.map(|v| v * scale);
        let bags_x = end - strip_w;
        tree.set_rect(self.strip, Rect::new(bags_x, top, strip_w, strip_h));
        let _ = place_form(tree, self.strip, forms, BAGS_FORM, SafeZone::NONE);
        tree.set_visible(self.docked, view.docked.is_some());
        if let Some(bag) = &view.docked {
            let [w, h] = bag_size(super::MIN_COLUMNS, bag.slots.len());
            let y = top + strip_h + STRIP_GAP;
            let room = (top + height - y).max(0.0);
            let fit = (strip_w / w).min(room / h);
            if let Some(page) = tree.control_mut::<BagFrame>(self.docked) {
                page.scale = fit;
            }
            tree.set_rect(self.docked, Rect::new(bags_x, y, w * fit, h * fit));
        }
        let side = if view.storage { parts.storage } else { pane };
        let x = side.right() + mobile::GAP;
        let w = (bags_x - mobile::GAP - x).max(0.0);
        let gold_y = top + height - MOBILE_GOLD_H;
        tree.set_rect(self.gold, Rect::new(x, gold_y, w, MOBILE_GOLD_H));
        let h = (gold_y - mobile::GAP - top).max(0.0);
        parts.panel.place(Rect::new(x, top, w, h));
    }

    /// Whether this is the mobile page.
    #[must_use]
    pub const fn is_mobile(&self) -> bool {
        self.mobile.is_some()
    }

    /// Where the mobile page has the storage or the unclaimed items.
    #[must_use]
    pub fn storage_place(&self) -> Option<Rect> {
        self.mobile.as_ref().map(|m| m.storage)
    }

    /// The mobile page's item panel.
    pub fn panel(&mut self) -> Option<&mut ItemPanel> {
        self.mobile.as_mut().map(|m| &mut m.panel)
    }

    /// Re-projects `view` (the docked bag may resize the dialog).
    pub fn update(&mut self, tree: &mut Tree, view: &EquipView, forms: &UiForms) {
        self.posse.update(tree, &view.posse);
        if let Some(b) = tree.control_mut::<EquipBackground>(self.background) {
            b.file = background_art(&view.posse);
        }
        let sheet = silhouette_sheet(view.female);
        let slots = (0..).map(ItemPlace::Worn).zip(&self.slots).zip(&view.slots);
        let bags = (0..).map(ItemPlace::Bag).zip(&self.bags).zip(&view.bags);
        for ((place, &id), item) in slots.chain(bags) {
            if let Some(f) = tree.control_mut::<EquipSlotFrame>(id) {
                f.item = *item;
                f.sheet = sheet;
                f.selected = view.selected == Some(place);
            }
        }
        let lead = view.slots.first().copied().flatten();
        let at_rest =
            eden_client::inventory::hands_at_rest(lead.map_or(0, |item| item.flags), view.bundle);
        for (&id, rests) in self.slots.iter().zip(at_rest) {
            if let Some(f) = tree.control_mut::<EquipSlotFrame>(id) {
                f.at_rest = rests;
            }
        }
        if let Some(g) = tree.control_mut::<GoldDisplay>(self.gold) {
            g.set_amount(view.gold);
        }
        for (i, &id) in self.vis.iter().enumerate() {
            let entry = vis_entry(i, view.stat_vis);
            let status = VIS_STATES
                .get(i)
                .and_then(|s| s.get(entry))
                .map_or(0, |e| e.0);
            if let Some(b) = tree.control_mut::<VisButton>(id) {
                b.status = status;
            }
        }
        if let (Some(bag), Some(f)) = (&view.docked, tree.control_mut::<BagFrame>(self.docked)) {
            f.bag = bag.clone();
            f.selected = match view.selected {
                Some(ItemPlace::Docked(slot)) => Some(slot),
                _ => None,
            };
        }
        // The cape's cell and `VisCape` by the guild's level.
        if let Some(f) = tree.control_mut::<EquipSlotFrame>(self.cape) {
            f.silhouette = Some(cape_cell(view.guild_level));
            f.sheet = sheet;
        }
        // A hero's pane hides the controlled-only parts; the controlled
        // character's shows them again.
        let controlled = shows_controlled(&view.posse);
        for code in CONTROLLED_ONLY {
            if let Some(id) = tree.child(self.pane, code) {
                tree.set_visible(id, controlled);
            }
        }
        if let Some(&vis_cape) = self.vis.first() {
            tree.set_visible(vis_cape, controlled && has_cape(view.guild_level));
        }
        let pvp = pvp_button(view);
        tree.set_visible(self.pvp, pvp);
        tree.set_visible(self.identify, !pvp);
        tree.set_visible(self.save_load, view.prebuilt);
        self.mission_map = view.mission_map;
        self.layout(tree, view, forms);
    }

    /// The docked bag slot.
    #[must_use]
    pub const fn docked_bag(&self) -> Option<usize> {
        self.docked_bag
    }

    /// Docks bag slot `bag`, or undocks it. The mobile page keeps the open one
    /// open.
    pub fn toggle_bag(&mut self, bag: usize) {
        self.docked_bag = if self.docked_bag == Some(bag) && self.mobile.is_none() {
            None
        } else {
            Some(bag)
        };
    }

    /// A notify from the tree.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> EquipNotify {
        if let Some(agent) = self.posse.pressed(n) {
            return EquipNotify::Posse(agent);
        }
        if let Some(action) = self.mobile.as_ref().and_then(|m| m.panel.pressed(n)) {
            return EquipNotify::Action(action);
        }
        let Notify::Activated(id) = n else {
            return EquipNotify::Pass(n);
        };
        if id == self.identify {
            return EquipNotify::IdentifyAll;
        }
        // The `PvP` Equipment button.
        if id == self.pvp {
            return EquipNotify::PvpEquipment;
        }
        if let Some(n) = self.save_load_notify(tree, id) {
            return n;
        }
        // The button's four statuses.
        if let Some(button) = self.vis.iter().position(|&v| v == id) {
            if let Some(open) = tree.popup_of(id) {
                tree.close_popup(open);
                return EquipNotify::Consumed;
            }
            let popup = menu::MenuPopup::new(
                menu::MenuKind::Visibility,
                id,
                vis_menu_items(button),
                VIS_MENU_ICONS,
                None,
            )
            .with_button(VIS_SIZE);
            let size = popup.size();
            let _ = tree.open_popup(id, size, Box::new(popup));
            return EquipNotify::Consumed;
        }
        let owner = tree.control_mut::<menu::MenuPopup>(id).map(|p| p.owner());
        if let Some(button) = owner.and_then(|o| self.vis.iter().position(|&v| v == o)) {
            let picked = tree
                .control_mut::<menu::MenuPopup>(id)
                .and_then(menu::MenuPopup::take_picked);
            tree.close_popup(id);
            // The entry's value is the status; Eden's `SetVis` names its entry in the
            // button's table.
            let entry = picked.and_then(|status| {
                VIS_STATES
                    .get(button)?
                    .iter()
                    .position(|&(s, _)| u32::from(s) == status)
            });
            return entry.map_or(EquipNotify::Consumed, |entry| EquipNotify::SetVis {
                button,
                entry,
            });
        }
        if id == self.weapon_sets {
            return EquipNotify::WeaponSets;
        }
        if id == self.gold {
            return tree
                .control_mut::<GoldDisplay>(id)
                .and_then(GoldDisplay::take_drop)
                .map_or(EquipNotify::Consumed, |point| EquipNotify::GoldDrop {
                    point,
                });
        }
        if let Some(slot) = self.slots.iter().position(|&s| s == id) {
            return match tree.control_mut::<EquipSlotFrame>(id).and_then(|f| {
                f.clicked = false;
                f.drop.take()
            }) {
                Some(point) => EquipNotify::Drop { slot, point },
                None => EquipNotify::SlotClick { slot },
            };
        }
        if let Some(bag) = self.bags.iter().position(|&s| s == id) {
            let (clicked, dropped) = tree
                .control_mut::<EquipSlotFrame>(id)
                .map_or((false, None), |f| {
                    (std::mem::take(&mut f.clicked), f.drop.take())
                });
            return match (clicked, dropped) {
                (true, _) => EquipNotify::BagToggle(bag),
                (false, Some(point)) => EquipNotify::BagDrop { bag, point },
                (false, None) => EquipNotify::Consumed,
            };
        }
        if id == self.docked {
            let Some(bag) = self.docked_bag else {
                return EquipNotify::Consumed;
            };
            return match tree
                .control_mut::<BagFrame>(id)
                .and_then(|f| f.action.take())
            {
                Some(BagAction::Drop(slot, point)) => EquipNotify::DockedDrop { bag, slot, point },
                Some(BagAction::Use(slot)) => EquipNotify::DockedUse { bag, slot },
                Some(BagAction::Click(slot)) => EquipNotify::DockedClick { bag, slot },
                _ => EquipNotify::Consumed,
            };
        }
        EquipNotify::Pass(n)
    }

    /// `SaveLoad`: the templates menu (the same four entries as the skills'),
    /// and its pick.
    fn save_load_notify(&self, tree: &mut Tree, id: FrameId) -> Option<EquipNotify> {
        if id == self.save_load {
            if let Some(open) = tree.popup_of(id) {
                tree.close_popup(open);
                return Some(EquipNotify::Consumed);
            }
            let items = menu::template_items(self.mission_map);
            let size = menu::popup_size(items.len());
            let popup = menu::MenuPopup::new(
                menu::MenuKind::Templates,
                id,
                items,
                super::super::skills_window::TEMPLATES_ICONS,
                None,
            );
            let _ = tree.open_popup(id, size, Box::new(popup));
            return Some(EquipNotify::Consumed);
        }
        if tree
            .control_mut::<menu::MenuPopup>(id)
            .is_none_or(|p| p.owner() != self.save_load)
        {
            return None;
        }
        let picked = tree
            .control_mut::<menu::MenuPopup>(id)
            .and_then(menu::MenuPopup::take_picked);
        tree.close_popup(id);
        Some(picked.map_or(EquipNotify::Consumed, EquipNotify::TemplatePicked))
    }

    /// The hovered equip slot holding an item, and its absolute rect.
    pub fn hovered_slot(&self, tree: &mut Tree) -> Option<(usize, Rect)> {
        let hovered = tree.hovered()?;
        let slot = self.slots.iter().position(|&id| id == hovered)?;
        tree.control_mut::<EquipSlotFrame>(hovered)?.item?;
        Some((slot, tree.abs_rect(hovered)?))
    }

    /// The docked bag's occupied slot under the pointer while it is the
    /// hovered frame: `(bag slot, slot)` and the slot's absolute rect.
    pub fn hovered_docked(&self, tree: &mut Tree) -> Option<(usize, usize, Rect)> {
        let bag = self.docked_bag?;
        if tree.hovered()? != self.docked {
            return None;
        }
        super::hovered_page_item(tree, self.docked).map(|(slot, rect)| (bag, slot, rect))
    }

    /// The equip slot under `point` (absolute), if any; none while the
    /// storage stands in their place.
    pub fn slot_under(&self, tree: &Tree, point: [Unit; 2]) -> Option<usize> {
        if !tree.visible(self.pane) {
            return None;
        }
        self.slots
            .iter()
            .position(|&id| tree.abs_rect(id).is_some_and(|r| r.hit(point)))
    }

    /// The equip slot whose item is being dragged, its frame and item.
    pub fn dragged(&self, tree: &mut Tree) -> Option<(usize, FrameId, SlotItem)> {
        self.slots.iter().enumerate().find_map(|(slot, &id)| {
            let f = tree.control_mut::<EquipSlotFrame>(id)?;
            f.dragging.then_some(())?;
            Some((slot, id, f.item?))
        })
    }

    /// Equip slot `lit` lights for the drag over it, every other goes
    /// dark.
    pub fn set_lit(&self, tree: &mut Tree, lit: Option<usize>) {
        for (slot, &id) in self.slots.iter().enumerate() {
            if let Some(f) = tree.control_mut::<EquipSlotFrame>(id) {
                f.lit = lit == Some(slot);
            }
        }
    }

    /// The equip slots' cursors: the dragged slot `source.0` takes the
    /// drag's (`source.1`); with no drag an occupied slot shows the open hand
    /// (as a bag slot's), an empty one the default.
    pub fn set_cursors(&self, tree: &mut Tree, source: Option<(usize, CursorKind)>) {
        for (slot, &id) in self.slots.iter().enumerate() {
            let occupied = tree
                .control_mut::<EquipSlotFrame>(id)
                .is_some_and(|f| f.item.is_some());
            let cursor = match source {
                Some((from, cursor)) if from == slot => Some(cursor),
                Some(_) => None,
                None => occupied.then_some(super::HOVER_CURSOR),
            };
            tree.set_cursor(id, cursor);
        }
    }

    /// Whether `point` (absolute) is on the strip's trash.
    #[must_use]
    pub fn trash_under(&self, tree: &Tree, point: [Unit; 2]) -> bool {
        tree.abs_rect(self.trash).is_some_and(|r| r.hit(point))
    }

    /// The strip's bag slot under `point` (absolute).
    #[must_use]
    pub fn strip_bag_under(&self, tree: &Tree, point: [Unit; 2]) -> Option<usize> {
        self.bags
            .iter()
            .position(|&id| tree.abs_rect(id).is_some_and(|r| r.hit(point)))
    }

    /// The docked bag's page, while a bag is docked and its page shows: a
    /// page hidden when the bag left its strip slot is no page to light or
    /// drop on.
    pub fn docked_page(&self, tree: &Tree) -> Option<FrameId> {
        self.docked_bag
            .filter(|_| tree.visible(self.docked))
            .map(|_| self.docked)
    }

    /// The docked bag's `(bag slot, slot)` under `point` (absolute), while
    /// its page shows: a page hidden when the bag left its strip slot keeps
    /// its old rect and slots, and takes nothing.
    pub fn docked_under(&self, tree: &mut Tree, point: [Unit; 2]) -> Option<(usize, usize)> {
        let bag = self.docked_bag?;
        if !tree.visible(self.docked) {
            return None;
        }
        let at = tree.abs_rect(self.docked)?;
        if !at.hit(point) {
            return None;
        }
        let local = [point[0] - at.x, point[1] - at.y];
        let slot = tree.control_mut::<BagFrame>(self.docked)?.slot_at(local)?;
        Some((bag, slot))
    }

    /// The doll's frame this frame, for the composition root, with the
    /// equipment the slots show.
    pub fn doll_request(&self, tree: &mut Tree, agent: Option<u32>) -> Option<DollRequest> {
        // Hidden while the storage stands there.
        tree.visible(self.pane).then_some(())?;
        let rect = tree.abs_rect(self.doll)?;
        let mut equipment = [None; EQUIP_SLOTS];
        for (out, &id) in equipment.iter_mut().zip(&self.slots) {
            *out = tree.control_mut::<EquipSlotFrame>(id).and_then(|f| f.item);
        }
        Some(DollRequest {
            viewport: INVENTORY_DOLL,
            rect,
            device: tree.scale().to_device(rect),
            agent,
            equipment,
        })
    }

    /// The part of the doll's frame no button covers, `[top, bottom]` as
    /// shares of its height: from the bottom of the row over the head
    /// (`IdentifyAll` or `PvpItem`, `SaveLoad`) to the top of the one over
    /// the feet (`ConfigEquipSets`, `Gold`), as they are placed now; a side
    /// without a button reaches the doll's edge. `None` while the doll is
    /// hidden, or when nothing is left between the rows.
    #[must_use]
    pub fn doll_room(&self, tree: &Tree) -> Option<[f32; 2]> {
        tree.visible(self.pane).then_some(())?;
        let doll = tree.abs_rect(self.doll)?;
        let over = |id: FrameId| {
            tree.abs_rect(id)
                .filter(|r| tree.visible(id) && r.x < doll.right() && r.right() > doll.x)
        };
        let top = [self.identify, self.pvp, self.save_load]
            .into_iter()
            .filter_map(over)
            .map(|r| r.bottom())
            .fold(doll.y, f32::max);
        let bottom = [self.weapon_sets, self.gold]
            .into_iter()
            .filter_map(over)
            .map(|r| r.y)
            .fold(doll.bottom(), f32::min);
        (bottom > top).then(|| [top, bottom].map(|y| (y - doll.y) / doll.h))
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod hero_pane_tests {
    use super::{
        BACKGROUND_HERO, BACKGROUND_PLAYER, CAPE_CODE, CONTROLLED_ONLY, PosseView, SLOTS, VIS,
        background_art, shows_controlled,
    };

    /// No selection, or the controlled one, is the player's pane; a hero
    /// selected is a hero's, with the hero shelf art.
    #[test]
    fn a_selected_hero_is_not_the_controlled_pane() {
        let posse = |selected| PosseView {
            agents: vec![13, 14, 15],
            selected,
        };
        assert!(shows_controlled(&posse(None)));
        assert!(shows_controlled(&posse(Some(13))));
        assert!(!shows_controlled(&posse(Some(14))));
        assert_eq!(background_art(&posse(Some(13))), BACKGROUND_PLAYER);
        assert_eq!(background_art(&posse(Some(15))), BACKGROUND_HERO);
    }

    /// The controlled-only list names the costume slots, the cape and every
    /// visibility button by the codes the pane builds them with.
    #[test]
    fn the_controlled_only_codes_are_the_panes_children() {
        let costume = SLOTS.iter().filter(|(n, _)| n.starts_with("Costume"));
        for (_, code) in costume.chain(VIS.iter()) {
            assert!(CONTROLLED_ONLY.contains(code), "{code:#x}");
        }
        assert!(CONTROLLED_ONLY.contains(&CAPE_CODE));
        assert!(!SLOTS[..7].iter().any(|(_, c)| CONTROLLED_ONLY.contains(c)));
    }
}

#[cfg(test)]
mod drag_tests {
    use super::super::style::{LIGHT, LIT};
    use super::{EquipSlotFrame, SLOT_IMAGE_FLAGS};

    /// **An equip slot shows its drag as a bag slot does**: the dragged slot
    /// takes the light cell, a slot taking the drag the white frame, an idle
    /// slot neither. Catches the equip slot's style fixed at `SLOT_IMAGE_FLAGS` (no
    /// indication that a drag is in progress).
    #[test]
    fn a_dragged_equip_slot_is_light_and_a_taking_one_lit() {
        let idle = EquipSlotFrame::default();
        assert_eq!(idle.style(), SLOT_IMAGE_FLAGS);
        let dragged = EquipSlotFrame {
            dragging: true,
            ..EquipSlotFrame::default()
        };
        assert_eq!(dragged.style(), SLOT_IMAGE_FLAGS | LIGHT);
        let lit = EquipSlotFrame {
            lit: true,
            ..EquipSlotFrame::default()
        };
        assert_eq!(lit.style(), SLOT_IMAGE_FLAGS | LIT);
    }

    /// The red "no" sign stands on a hand item at rest: the shield under a
    /// two-handed lead, both hands under a bundle; never on an empty slot, a
    /// one-hander's shield or a dragged item. **Fails if** the pane does not
    /// follow the rule, or the sign stays while the item is dragged.
    #[test]
    fn a_hand_item_at_rest_wears_the_no_sign() {
        use super::super::SlotItem;
        use super::super::style::RED;
        use eden_client::inventory::ITEM_FLAG_TWO_HANDED;
        let forms = eden_client::ui_forms::UiForms::parse(super::header_tests::FORMS.as_bytes())
            .expect("forms");
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let item = |flags| {
            Some(SlotItem {
                file_id: 1,
                quantity: 1,
                flags,
                color: 0,
                material: 0,
                highlight: None,
                rarity_border: false,
            })
        };
        let (staff, sword, shield) = (item(ITEM_FLAG_TWO_HANDED), item(0), item(0));
        let mut view = super::EquipView::default();
        let mut w = super::EquipmentWindow::open(&mut tree, &forms, &view).expect("open");
        for (lead, off, bundle, red) in [
            (staff, shield, false, [false, true]),
            (sword, shield, false, [false, false]),
            (staff, None, false, [false, false]),
            (None, shield, false, [false, false]),
            (sword, shield, true, [true, true]),
        ] {
            (view.slots[0], view.slots[1], view.bundle) = (lead, off, bundle);
            w.update(&mut tree, &view, &forms);
            let got = [0, 1].map(|slot| {
                let frame = tree.control_mut::<EquipSlotFrame>(w.slots[slot]);
                frame.expect("a slot").style() & RED != 0
            });
            assert_eq!(got, red, "lead {lead:?}, off-hand {off:?}, bundle {bundle}");
        }
        let dragged = EquipSlotFrame {
            item: shield,
            at_rest: true,
            dragging: true,
            ..EquipSlotFrame::default()
        };
        assert_eq!(dragged.style(), SLOT_IMAGE_FLAGS | LIGHT);
    }
}

#[cfg(test)]
mod header_tests {
    use super::{VIS_BACKGROUND_PUSHED, VIS_BACKGROUND_UP, vis_cells};
    use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};

    /// Made-up rows of the pane, its header, doll and gold, and of the bags.
    pub(super) const FORMS: &str = "[Inventory-Equipment]
DefSize=210,300
ScaleMode=contain
Doll=5,0,200,300,lt
VisHelm=150,30,0,0,lt
PvpItem=30,4,110,0,lt
IdentifyAll=30,4,110,0,lt
SaveLoad=4,4,0,0,lt
Gold=0,270,0,20,lt
ConfigEquipSets=90,275,100,0,rt
[Inventory-Bags]
DefSize=205,40
ScaleMode=contain
Slot1=0,0,30,40,lt
";

    /// A `PvP` character's header as the form places it: `SaveLoad` at its place
    /// at its own 23 × 23, `PvpItem` at its, as wide as its row, at every scale.
    /// The text buttons are check-style: the check skin, one text line plus the
    /// check border high, as high as the icon at the default scale.
    ///
    /// **Fails if** `SaveLoad` is created 24 × 24, or the text buttons keep the
    /// standard skin and its taller height.
    #[test]
    fn the_header_buttons_sit_where_the_form_puts_them() {
        let forms = eden_client::ui_forms::UiForms::parse(FORMS.as_bytes()).expect("forms");
        for level in [UiScaleLevel::Normal, UiScaleLevel::Larger] {
            let scale = UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::stepped_heights(),
                [1280, 800],
            );
            let native = crate::game::widgets::button::check_native_height(&scale);
            let mut tree = crate::game::Tree::new(scale);
            let view = super::EquipView {
                prebuilt: true,
                mission_map: Some(0),
                ..super::EquipView::default()
            };
            let w = super::EquipmentWindow::open(&mut tree, &forms, &view).expect("open");
            let (save, pvp) = (tree.rect(w.save_load).unwrap(), tree.rect(w.pvp).unwrap());
            assert!(tree.visible(w.save_load) && tree.visible(w.pvp));
            assert_eq!((save.w, save.h), (23.0, 23.0), "{level:?}");
            assert_eq!(
                (pvp.x - save.x, pvp.y, pvp.w),
                (26.0, 4.0, 110.0),
                "{level:?}"
            );
            assert_eq!((save.y, pvp.y), (4.0, 4.0), "{level:?}: the same top edge");
            assert_eq!(pvp.h, native, "{level:?}");
            if level == UiScaleLevel::Normal {
                assert_eq!(pvp.h, save.h, "as high as the icon at the default scale");
            }
            // The gold from the pane's left edge, clear of the button beside it.
            let gold = tree.rect(w.gold).unwrap();
            let readout = tree.control_mut::<super::GoldDisplay>(w.gold).unwrap();
            assert_eq!(readout.start_x(gold, 40.0), gold.x, "{level:?}");
            for id in [w.pvp, w.identify, w.weapon_sets] {
                let skin = tree
                    .control_mut::<crate::game::widgets::button::Button>(id)
                    .map(|b| b.skin());
                assert_eq!(skin, Some(crate::game::widgets::button::ButtonSkin::Check));
            }
        }
    }

    /// The doll's free part is what the buttons over it leave, wherever they
    /// stand: at two interface sizes, for a `PvP` character's buttons, for a
    /// hero (no button over the feet) and on the mobile page (its gold
    /// elsewhere). **Fails if** a covering button is left out, a hidden one
    /// counts, or the limits do not follow the frames.
    #[test]
    fn the_dolls_room_is_what_its_buttons_leave() {
        let forms = eden_client::ui_forms::UiForms::parse(FORMS.as_bytes()).expect("forms");
        for (level, mobile) in [
            (UiScaleLevel::Normal, false),
            (UiScaleLevel::Larger, false),
            (UiScaleLevel::Normal, true),
        ] {
            let scale = UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::stepped_heights(),
                [2400, 1080],
            );
            let mut tree = crate::game::Tree::new(scale);
            if mobile {
                tree.set_mobile_places(&[]);
            }
            let mut view = super::EquipView::default();
            let mut w = super::EquipmentWindow::open(&mut tree, &forms, &view).expect("open");
            if mobile {
                tree.set_rect(w.window, super::Rect::new(0.0, 0.0, 800.0, 420.0));
            }
            w.update(&mut tree, &view, &forms);
            let doll = w.doll;
            let share = |tree: &crate::game::Tree, y: f32| {
                let doll = tree.abs_rect(doll).unwrap();
                (y - doll.y) / doll.h
            };
            let rect = |tree: &crate::game::Tree, id| tree.abs_rect(id).unwrap();
            let bottom = if mobile {
                rect(&tree, w.weapon_sets).y
            } else {
                rect(&tree, w.gold).y.min(rect(&tree, w.weapon_sets).y)
            };
            let expected = [
                share(&tree, rect(&tree, w.identify).bottom()),
                share(&tree, bottom),
            ];
            assert!(expected[0] > 0.0 && expected[1] < 1.0, "{expected:?}");
            assert_eq!(w.doll_room(&tree), Some(expected), "{level:?} {mobile}");

            view.prebuilt = true;
            view.mission_map = Some(0);
            w.update(&mut tree, &view, &forms);
            let top = rect(&tree, w.pvp)
                .bottom()
                .max(rect(&tree, w.save_load).bottom());
            assert_eq!(
                w.doll_room(&tree),
                Some([share(&tree, top), expected[1]]),
                "{level:?} {mobile}"
            );

            view.posse.agents = vec![13, 14];
            view.posse.selected = Some(14);
            w.update(&mut tree, &view, &forms);
            let room = w.doll_room(&tree).expect("a hero's doll");
            assert!((room[1] - 1.0).abs() < 1e-6, "no button over a hero's feet");
            tree.set_visible(w.pane, false);
            assert_eq!(w.doll_room(&tree), None);
        }
    }

    /// The mobile page: the equipment, the item's panel with the gold under
    /// it and the bags stand side by side in the window's height, the second
    /// tap on a bag keeps it open, and a tap on a worn item says which.
    /// Fails if a column runs into the next or the bag closes.
    #[test]
    fn the_mobile_page_stands_in_columns() {
        use crate::game::inventory::equipment::{EquipNotify, EquipSlotFrame};
        let forms = eden_client::ui_forms::UiForms::parse(FORMS.as_bytes()).expect("forms");
        let mut tree = crate::game::test_support::stepped_tree([2400, 1080]);
        tree.set_mobile_places(&[]);
        let view = super::EquipView {
            docked: Some(crate::game::inventory::BagView {
                slots: vec![None; 20],
                title: None,
            }),
            ..super::EquipView::default()
        };
        let mut w = super::EquipmentWindow::open(&mut tree, &forms, &view).expect("open");
        let page = super::Rect::new(0.0, 0.0, 800.0, 420.0);
        tree.set_rect(w.window, page);
        w.update(&mut tree, &view, &forms);
        let [pane_rect, gold, strip, bag] =
            [w.pane, w.gold, w.strip, w.docked].map(|id| tree.rect(id).unwrap());
        assert!(pane_rect.right() < gold.x && gold.right() < strip.x);
        assert!(strip.bottom() < bag.y);
        for r in [pane_rect, gold, strip, bag] {
            assert!(
                r.x >= 0.0 && r.right() <= page.w && r.bottom() <= page.h,
                "{r:?}"
            );
        }
        w.toggle_bag(1);
        w.toggle_bag(1);
        assert_eq!(w.docked_bag(), Some(1));
        let worn = w.slots[2];
        tree.control_mut::<EquipSlotFrame>(worn).unwrap().clicked = true;
        assert_eq!(
            w.notify(&mut tree, super::Notify::Activated(worn)),
            EquipNotify::SlotClick { slot: 2 }
        );
    }

    /// A docked bag's page takes a drop on its slots while it shows; once
    /// the bag leaves its strip slot (no docked view) the hidden page takes
    /// none. Fails if the hidden page's old rect still answers.
    #[test]
    fn a_hidden_docked_page_takes_no_drop() {
        let forms = eden_client::ui_forms::UiForms::parse(FORMS.as_bytes()).expect("forms");
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let mut view = super::EquipView {
            docked: Some(crate::game::inventory::BagView {
                slots: vec![None; 10],
                title: None,
            }),
            ..super::EquipView::default()
        };
        let mut w = super::EquipmentWindow::open(&mut tree, &forms, &view).expect("open");
        w.toggle_bag(1);
        w.update(&mut tree, &view, &forms);
        let page = tree.abs_rect(w.docked).expect("the docked page");
        let point = (0..16u8)
            .flat_map(|i| (0..16u8).map(move |j| (i, j)))
            .map(|(i, j)| {
                [
                    page.x + page.w * (f32::from(i) + 0.5) / 16.0,
                    page.y + page.h * (f32::from(j) + 0.5) / 16.0,
                ]
            })
            .find(|&p| w.docked_under(&mut tree, p).is_some())
            .expect("a slot on the shown page");
        assert_eq!(
            w.docked_page(&tree),
            Some(w.docked),
            "the shown page lights"
        );
        view.docked = None;
        w.update(&mut tree, &view, &forms);
        assert_eq!(w.docked_under(&mut tree, point), None);
        assert_eq!(w.docked_page(&tree), None, "the hidden page lights nothing");
    }

    /// A visibility button at rest draws the idle background (cell 0) and the
    /// idle icon (the even cell); held, the pushed ones (cell 1, icon `+ 1`).
    ///
    /// Fails with `UP = 1` / `PUSHED = 0`.
    #[test]
    fn an_eye_at_rest_is_drawn_idle() {
        assert_eq!((VIS_BACKGROUND_UP, VIS_BACKGROUND_PUSHED), (0, 1));
        assert_eq!(vis_cells(0, false), (0, 0));
        assert_eq!(vis_cells(2, false), (0, 2));
        assert_eq!(vis_cells(2, true), (1, 3));
        assert_eq!(vis_cells(3, false), (0, 6));
    }
}
