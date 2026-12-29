//! The Start menu's rules: its 17
//! items, the order the menu lists them in, what each is called and bound to,
//! and when an item exists, is enabled and runs. The menu, its button and the
//! placed icons are `eden_ui::game::start_menu`.
//!
//! | Here | Client |
//! |---|---|
//! | [`Item::description`] | a table of strings; item 2 in a costume mission `0x1345f` |
//! | [`can_create`] | whether the item exists, from the flag table |
//! | [`can_enable`] | whether it is enabled |
//! | [`can_execute`] | create, enable, and item 14 needs a party |
//! | [`Item::key_action`] | a table of actions; the first key bound |
//! | [`MENU_ORDER`] | a table (20 entries, `0x11` a separator), each item made when [`can_create`] |
//! | [`Item::icon_cell`] | `table[item] << 2`, four state cells per icon |
//! | [`Item::window`] | what running the item opens |
//!
//! The instance and mission inputs ([`Context`]): the map (0 an
//! outpost, 1 explorable; `crate::instance`), the type and
//! the flags (the map's mission data), the observer flag, the costume-mission
//! test, a score team and a party. Flag bits `0x1` and `0x2` belong to no item
//! in the client and are not modelled; bit `0x4000` (a handheld platform) is
//! `false` on a PC.

/// The number of items.
pub const ITEMS: usize = 17;

/// One start menu item id, `0..17`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item(u8);

/// One row of the menu: an item or a separator (`0x11` in the order table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// An item.
    Item(Item),
    /// A separator.
    Separator,
}

/// What [`Item::window`] opens: the client's window, or another action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// The Inventory Bags.
    InvAggregate,
    /// The Hero window.
    Attributes,
    /// Skills and Attributes.
    DeckBuilder,
    /// The logout dialog.
    LogoutDialog,
    /// Friends.
    Friends,
    /// Guild.
    Guild,
    /// The help guide.
    HelpGuide,
    /// The equipment dialog.
    Inventory,
    /// The world map.
    WorldMap,
    /// The mission map.
    MapWindow,
    /// Observe selection.
    ObserveSelect,
    /// The leave-observer prompt (text `0x33e`, buttons
    /// `0x19` / `0x1a`).
    LeaveObserve,
    /// The Options window.
    Options,
    /// The party window in an explorable instance.
    Party,
    /// Party search.
    PartySearch,
    /// The quest log.
    Quest,
    /// The score chart.
    ScoreChart,
}

/// The flag table, one word per item.
pub mod flag {
    /// Create: the instance type is 1 (explorable).
    pub const CREATE_EXPLORABLE: u32 = 0x10;
    /// Create: not observing.
    pub const CREATE_NOT_OBSERVER: u32 = 0x80;
    /// Create: observing.
    pub const CREATE_OBSERVER: u32 = 0x100;
    /// Create: the instance type is 0 (an outpost).
    pub const CREATE_OUTPOST: u32 = 0x200;
    /// Create: not a handheld platform.
    pub const CREATE_NOT_HANDHELD: u32 = 0x4000;
    /// Enable: the map type is not 4.
    pub const ENABLE_NOT_TYPE_4: u32 = 0x4;
    /// Enable: not in an explorable costume mission.
    pub const ENABLE_NOT_COSTUME: u32 = 0x8;
    /// Enable: not observing.
    pub const ENABLE_NOT_OBSERVER: u32 = 0x40;
    /// Enable: an outpost.
    pub const ENABLE_OUTPOST: u32 = 0x400;
    /// Enable: explorable with mission flag `0x40000`.
    pub const ENABLE_BATTLE: u32 = 0x800;
    /// Enable: mission flag `0x80000` clear.
    pub const ENABLE_NOT_FLAG_80000: u32 = 0x1000;
    /// Enable: explorable with mission flag `0x40000`, or a score team.
    pub const ENABLE_SCORE: u32 = 0x2000;
}

/// The mission flag [`flag::ENABLE_BATTLE`] and [`flag::ENABLE_SCORE`] test.
const MISSION_FLAG_BATTLE: u32 = 0x4_0000;
/// The mission flag [`flag::ENABLE_NOT_FLAG_80000`] tests.
const MISSION_FLAG_80000: u32 = 0x8_0000;
/// The map type [`flag::ENABLE_NOT_TYPE_4`] refuses.
const MAP_TYPE_4: u32 = 4;
/// The item [`can_execute`] also asks a party of.
const PARTY_SEARCH_ITEM: u8 = 0xe;

/// The items' description strings.
const DESCRIPTIONS: [u32; ITEMS] = [
    0x34b, 0x34c, 0x8c35, 0x34e, 0x34f, 0x350, 0x1_0dea, 0x351, 0x352, 0x353, 0x354, 0x355, 0x356,
    0x357, 0xba74, 0x358, 0x47f,
];
/// Item 2's text in a costume mission.
const COSTUME_DECK_DESCRIPTION: u32 = 0x1_345f;
/// The bound actions.
const KEY_ACTIONS: [u16; ITEMS] = [
    0xb8, 0x8a, 0x8f, 0x87, 0xb9, 0xba, 0xe4, 0x8b, 0x8c, 0xb6, 0xc2, 0xc2, 0x8d, 0xbf, 0xbf, 0x8e,
    0xbd,
];
/// The flag words.
const FLAGS: [u32; ITEMS] = [
    0x4048, 0x48, 0x40, 0, 0, 0, 0, 0x48, 0, 0x4, 0x480, 0x100, 0, 0x10, 0x1200, 0x40, 0x2000,
];
/// The icon numbers; four cells each.
const ICONS: [u32; ITEMS] = [2, 0, 3, 9, 8, 7, 17, 1, 6, 12, 14, 15, 11, 13, 13, 5, 10];
/// What each runs.
const WINDOWS: [Window; ITEMS] = [
    Window::InvAggregate,
    Window::Attributes,
    Window::DeckBuilder,
    Window::LogoutDialog,
    Window::Friends,
    Window::Guild,
    Window::HelpGuide,
    Window::Inventory,
    Window::WorldMap,
    Window::MapWindow,
    Window::ObserveSelect,
    Window::LeaveObserve,
    Window::Options,
    Window::Party,
    Window::PartySearch,
    Window::Quest,
    Window::ScoreChart,
];

/// The separator in [`MENU_ORDER`].
const SEP: Entry = Entry::Separator;

/// The menu's children in creation order. The menu's layout
/// stacks them from its client BOTTOM up (y-up), so the first entry, Log Out,
/// is the lowest row.
pub const MENU_ORDER: [Entry; 20] = [
    Entry::Item(Item(3)),
    Entry::Item(Item(12)),
    Entry::Item(Item(6)),
    SEP,
    Entry::Item(Item(16)),
    Entry::Item(Item(13)),
    Entry::Item(Item(14)),
    Entry::Item(Item(5)),
    Entry::Item(Item(4)),
    SEP,
    Entry::Item(Item(10)),
    Entry::Item(Item(11)),
    Entry::Item(Item(9)),
    Entry::Item(Item(8)),
    SEP,
    Entry::Item(Item(15)),
    Entry::Item(Item(2)),
    Entry::Item(Item(0)),
    Entry::Item(Item(7)),
    Entry::Item(Item(1)),
];

/// A drag out of the menu begins once the press has moved this far, squared
/// (`dist² >= 16`).
pub const ITEM_DRAG_START_SQ: f32 = 16.0;
/// A placed icon's move drag (`dist² >= 64`).
pub const ICON_DRAG_START_SQ: f32 = 64.0;

impl Item {
    /// Item `n`, if it is one.
    #[must_use]
    pub fn new(n: u8) -> Option<Self> {
        (usize::from(n) < ITEMS).then_some(Self(n))
    }

    /// Every item, in number order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0u8..).take(ITEMS).map(Self)
    }

    /// The item's number.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }

    /// The client string the menu row and the placed icon's tip show.
    #[must_use]
    pub fn description(self, costume_mission: bool) -> u32 {
        if costume_mission && self.0 == 2 {
            return COSTUME_DECK_DESCRIPTION;
        }
        DESCRIPTIONS
            .get(usize::from(self.0))
            .copied()
            .unwrap_or_default()
    }

    /// The bound action whose first key the row names.
    #[must_use]
    pub fn key_action(self) -> u16 {
        KEY_ACTIONS
            .get(usize::from(self.0))
            .copied()
            .unwrap_or_default()
    }

    /// The icon's first cell in the 24 × 24 icon sheet; `+ state` (0
    /// normal, 1 highlighted, 2 pressed, 3 both).
    #[must_use]
    pub fn icon_cell(self) -> u32 {
        ICONS
            .get(usize::from(self.0))
            .copied()
            .unwrap_or_default()
            .saturating_mul(4)
    }

    /// What it runs.
    #[must_use]
    pub fn window(self) -> Window {
        WINDOWS
            .get(usize::from(self.0))
            .copied()
            .unwrap_or(Window::HelpGuide)
    }

    fn flags(self) -> u32 {
        FLAGS.get(usize::from(self.0)).copied().unwrap_or_default()
    }
}

/// What the predicates read of the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent session predicates"
)]
pub struct Context {
    /// The map (`crate::instance`): 0 an outpost, 1 explorable.
    pub map: u32,
    /// The type.
    pub mission_type: u32,
    /// The flags.
    pub mission_flags: u32,
    /// The observer flag.
    pub observer: bool,
    /// The costume-mission test.
    pub costume_mission: bool,
    /// A score team was found.
    pub score_team: bool,
    /// In a party.
    pub party: bool,
}

impl Context {
    fn explorable(&self) -> bool {
        self.map == crate::instance::EXPLORABLE
    }

    fn outpost(&self) -> bool {
        self.map == crate::instance::OUTPOST
    }

    fn battle(&self) -> bool {
        self.explorable() && self.mission_flags & MISSION_FLAG_BATTLE != 0
    }
}

/// The item has a menu row (and may be placed).
#[must_use]
pub fn can_create(item: Item, ctx: &Context) -> bool {
    let f = item.flags();
    let refused = (f & flag::CREATE_EXPLORABLE != 0 && !ctx.explorable())
        || (f & flag::CREATE_OUTPOST != 0 && !ctx.outpost())
        || (f & flag::CREATE_OBSERVER != 0 && !ctx.observer)
        || (f & flag::CREATE_NOT_OBSERVER != 0 && ctx.observer);
    // `CREATE_NOT_HANDHELD`: a PC is never one (module docs).
    !refused
}

/// Enabled: the row is drawn in its colour and a click runs it; otherwise grey
/// and inert.
#[must_use]
pub fn can_enable(item: Item, ctx: &Context) -> bool {
    let f = item.flags();
    let refused = (f & flag::ENABLE_BATTLE != 0 && !ctx.battle())
        || (f & flag::ENABLE_OUTPOST != 0 && !ctx.outpost())
        || (f & flag::ENABLE_NOT_OBSERVER != 0 && ctx.observer)
        || (f & flag::ENABLE_NOT_TYPE_4 != 0 && ctx.mission_type == MAP_TYPE_4)
        || (f & flag::ENABLE_NOT_FLAG_80000 != 0 && ctx.mission_flags & MISSION_FLAG_80000 != 0)
        || (f & flag::ENABLE_SCORE != 0 && !ctx.battle() && !ctx.score_team)
        || (f & flag::ENABLE_NOT_COSTUME != 0 && ctx.explorable() && ctx.costume_mission);
    !refused
}

/// What is checked before the item runs.
#[must_use]
pub fn can_execute(item: Item, ctx: &Context) -> bool {
    can_create(item, ctx) && can_enable(item, ctx) && (item.0 != PARTY_SEARCH_ITEM || ctx.party)
}

/// The menu's rows for `ctx`, in creation order ([`MENU_ORDER`] with the
/// items [`can_create`] refuses left out).
pub fn rows(ctx: &Context) -> impl Iterator<Item = Entry> + '_ {
    MENU_ORDER.into_iter().filter(move |e| match e {
        Entry::Item(item) => can_create(*item, ctx),
        Entry::Separator => true,
    })
}
