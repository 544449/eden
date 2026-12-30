//! The channel model: fifteen receive channels (chat channel ids), six send
//! tabs (chat tab ids), and the explicit map between them, with
//! the client's colours, filter flags and the tab
//! and filter rows the frame builds.
//!
//! **The two enums are not collapsed**: they
//! have different cardinalities and the map is not the identity.
//!
//! Source: `CommType`'s variant names are GWCA's `Chat::Channel` labels except where the client's
//! number is known, and three GWCA placeholders stay numbered. Every number and colour is the
//! client's; what remains of GWCA is those variant names (identifiers).

/// `COMM_TYPES`: `commType < COMM_TYPES` (the client requires it).
pub const COMM_TYPES: u8 = 15;

/// `CHAT_TABS`: `tab < CHAT_TABS` (the client requires it).
pub const CHAT_TABS: u8 = 6;

/// A chat channel id: the channel a received line is on.
///
/// `7` is never logged, `14` is the whisper, `10` the client's own notices, and
/// `0/3/9/11/12` are the numbers the tabs map to. The rest of the names are
/// GWCA's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum CommType {
    /// `0`, tab 1's channel (`%`).
    Alliance = 0,
    /// `1`: shares filter flag 9 with [`CommType::Group`]; its player
    /// lines use template `0x8dd0`.
    Allies = 1,
    /// `2`: GWCA's `GWCA1`. One local producer, a 300 s timer.
    Type2 = 2,
    /// `3`, tab 0's channel (`!`).
    All = 3,
    /// `4`: GWCA's `GWCA2`. No local producer.
    Type4 = 4,
    /// `5`: GWCA's `MODERATOR`. No local producer.
    Moderator = 5,
    /// `6`: GWCA's `EMOTE`; one of the six filters.
    Emote = 6,
    /// `7`: the client's transient warnings; never written to the data log
    /// (the channel-logged test).
    Warning = 7,
    /// `8`: GWCA's `GWCA3`. No local producer.
    Type8 = 8,
    /// `9`, tab 2's channel (`@`).
    Guild = 9,
    /// `10`: the client's own notices and the auth server's system text.
    Global = 10,
    /// `11`, tab 3's channel (`#`), the party.
    Group = 11,
    /// `12`, tab 4's channel (`$`).
    Trade = 12,
    /// `13`: quoted whole (`0xe188`).
    Advisory = 13,
    /// `14`, tab 5's channel (`"`).
    Whisper = 14,
}

impl CommType {
    /// Every channel, by number.
    pub const ALL: [Self; COMM_TYPES as usize] = [
        Self::Alliance,
        Self::Allies,
        Self::Type2,
        Self::All,
        Self::Type4,
        Self::Moderator,
        Self::Emote,
        Self::Warning,
        Self::Type8,
        Self::Guild,
        Self::Global,
        Self::Group,
        Self::Trade,
        Self::Advisory,
        Self::Whisper,
    ];

    /// The channel a finalize's channel byte names; `None` at or past
    /// [`COMM_TYPES`] (retail asserts; Eden drops the line).
    pub fn from_wire(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }

    /// The channel's number.
    pub const fn wire(self) -> u8 {
        self as u8
    }

    /// The channel-logged test: `commType != 7`.
    pub const fn is_logged(self) -> bool {
        !matches!(self, Self::Warning)
    }

    /// The message colour:
    /// the line's base colour, ARGB.
    pub const fn message_colour(self) -> u32 {
        match self {
            Self::Type2 => colour::LAVENDER,
            Self::All | Self::Emote => colour::WHITE,
            Self::Type4 => colour::GREY_B0,
            Self::Moderator | Self::Type8 => colour::AQUA,
            Self::Warning => colour::GREY_CC,
            Self::Global => colour::LIGHT_GREEN,
            Self::Trade => colour::TRADE_MESSAGE,
            Self::Advisory => colour::ORANGE,
            Self::Alliance | Self::Allies | Self::Guild | Self::Group | Self::Whisper => {
                colour::GREY_E0
            }
        }
    }

    /// The sender-name colour: the
    /// sender anchor's colour, ARGB.
    pub const fn name_colour(self) -> u32 {
        match self {
            Self::Alliance => colour::GOLD,
            Self::Allies => colour::ALLY_BLUE,
            Self::Type2 => colour::LAVENDER,
            Self::All => colour::PALE_YELLOW,
            Self::Moderator => colour::AQUA,
            Self::Emote => colour::WHITE,
            Self::Guild => colour::GUILD_GREEN,
            Self::Global => colour::LIGHT_GREEN,
            Self::Group | Self::Whisper => colour::PARTY_BLUE,
            Self::Trade => colour::TRADE_NAME,
            Self::Advisory => colour::ORANGE,
            Self::Type4 | Self::Warning | Self::Type8 => colour::GREY_CC,
        }
    }

    /// The channel-to-filter-flag table: the pref flag that filters the
    /// channel, or `None` (`0x71`, "no filter").
    pub const fn filter_flag(self) -> Option<u32> {
        match self {
            Self::Alliance => Some(4),
            Self::Allies | Self::Group => Some(9),
            Self::All => Some(8),
            Self::Emote => Some(6),
            Self::Guild => Some(7),
            Self::Trade => Some(10),
            _ => None,
        }
    }
}

/// A chat tab id: the send channel the input is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum ChatTab {
    /// `0`.
    All = 0,
    /// `1`.
    Alliance = 1,
    /// `2`.
    Guild = 2,
    /// `3`, the party.
    Party = 3,
    /// `4`.
    Trade = 4,
    /// `5`: the whisper tab; the name edit is live.
    Whisper = 5,
}

impl ChatTab {
    /// Every tab, by number.
    pub const ALL: [Self; CHAT_TABS as usize] = [
        Self::All,
        Self::Alliance,
        Self::Guild,
        Self::Party,
        Self::Trade,
        Self::Whisper,
    ];

    /// The tab numbered `value`; `None` at or past [`CHAT_TABS`].
    pub fn from_index(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }

    /// The tab's number, as the `ChatTab` preference keeps it.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// The tab-to-channel map.
    pub const fn comm(self) -> CommType {
        match self {
            Self::All => CommType::All,
            Self::Alliance => CommType::Alliance,
            Self::Guild => CommType::Guild,
            Self::Party => CommType::Group,
            Self::Trade => CommType::Trade,
            Self::Whisper => CommType::Whisper,
        }
    }

    /// The designator the chat text build prefixes, one UTF-16 unit.
    pub const fn designator(self) -> u16 {
        match self {
            Self::All => designator::ALL,
            Self::Alliance => designator::ALLIANCE,
            Self::Guild => designator::GUILD,
            Self::Party => designator::PARTY,
            Self::Trade => designator::TRADE,
            Self::Whisper => designator::WHISPER,
        }
    }

    /// The input's text colour on this tab, ARGB.
    /// Text starting `/` is [`colour::WHITE`] on every tab.
    pub const fn input_colour(self) -> u32 {
        match self {
            Self::All => colour::WHITE,
            Self::Alliance => colour::GOLD,
            Self::Guild => colour::GUILD_GREEN,
            Self::Party => colour::PARTY_BLUE,
            Self::Trade => colour::TRADE_NAME,
            Self::Whisper => colour::GREY_E0,
        }
    }
}

/// The designator characters, UTF-16 units.
pub mod designator {
    /// `!`, tab 0.
    pub const ALL: u16 = 0x21;
    /// `%`, tab 1.
    pub const ALLIANCE: u16 = 0x25;
    /// `@`, tab 2.
    pub const GUILD: u16 = 0x40;
    /// `#`, tab 3.
    pub const PARTY: u16 = 0x23;
    /// `$`, tab 4.
    pub const TRADE: u16 = 0x24;
    /// `"`, tab 5.
    pub const WHISPER: u16 = 0x22;
    /// `/`: a command. In the bypass set; never prefixed.
    pub const COMMAND: u16 = 0x2f;
}

/// The client's chat colours, ARGB, named by look.
pub mod colour {
    /// `FFE0E0E0`.
    pub const GREY_E0: u32 = 0xFFE0_E0E0;
    /// `FFC0D0FF`.
    pub const LAVENDER: u32 = 0xFFC0_D0FF;
    /// `FFFFFFFF`.
    pub const WHITE: u32 = 0xFFFF_FFFF;
    /// `FFB0B0B0`.
    pub const GREY_B0: u32 = 0xFFB0_B0B0;
    /// `FF50FFDF`.
    pub const AQUA: u32 = 0xFF50_FFDF;
    /// `FFCCCCCC`.
    pub const GREY_CC: u32 = 0xFFCC_CCCC;
    /// `FF80FF80`.
    pub const LIGHT_GREEN: u32 = 0xFF80_FF80;
    /// `FFFFC4C0`: trade's message colour.
    pub const TRADE_MESSAGE: u32 = 0xFFFF_C4C0;
    /// `FFFF9020`.
    pub const ORANGE: u32 = 0xFFFF_9020;
    /// `FFFFC060`: alliance names (GWCA's scan pattern ends in it).
    pub const GOLD: u32 = 0xFFFF_C060;
    /// `FF60A0FF`.
    pub const ALLY_BLUE: u32 = 0xFF60_A0FF;
    /// `FFFFFF80`.
    pub const PALE_YELLOW: u32 = 0xFFFF_FF80;
    /// `FF00FF60`.
    pub const GUILD_GREEN: u32 = 0xFF00_FF60;
    /// `FF80C0FF`.
    pub const PARTY_BLUE: u32 = 0xFF80_C0FF;
    /// `FFFFC0C4`: trade's name colour.
    pub const TRADE_NAME: u32 = 0xFFFF_C0C4;
    /// `FF00FF00`, the client's `@Quest`: a template link's brackets.
    pub const QUEST: u32 = 0xFF00_FF00;

    /// ARGB to straight RGBA bytes.
    pub const fn rgba(argb: u32) -> [u8; 4] {
        let [a, r, g, b] = argb.to_be_bytes();
        [r, g, b, a]
    }
}

/// One `Tabs` page as the client adds it, from its table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabRow {
    /// The page.
    pub tab: ChatTab,
    /// [`tab_flags`] bits.
    pub flags: u32,
    /// The label's string id.
    pub label: u32,
    /// The label while observing, when it differs.
    pub observer_label: Option<u32>,
}

/// [`TabRow::flags`].
pub mod tab_flags {
    /// `1`: disabled while observing.
    pub const NOT_OBSERVING: u32 = 1;
    /// `2`: disabled once the server said the character has no guild.
    pub const NEEDS_GUILD: u32 = 2;
}

/// What shuts tabs. The default shuts none: until the server says that the
/// character has no guild, the guild tabs stay open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabGate {
    /// The player observes a game.
    pub observing: bool,
    /// The server said the character has no guild.
    pub guildless: bool,
}

impl TabRow {
    /// Whether the tab can be chosen under `gate`; a shut one stays visible,
    /// greyed.
    #[must_use]
    pub const fn enabled(&self, gate: TabGate) -> bool {
        let observing = gate.observing && self.flags & tab_flags::NOT_OBSERVING != 0;
        let guildless = gate.guildless && self.flags & tab_flags::NEEDS_GUILD != 0;
        !observing && !guildless
    }

    /// The label's string id now.
    #[must_use]
    pub const fn caption(&self, observing: bool) -> u32 {
        match self.observer_label {
            Some(label) if observing => label,
            _ => self.label,
        }
    }
}

/// Whether `tab` can be chosen under `gate`.
#[must_use]
pub fn tab_enabled(tab: ChatTab, gate: TabGate) -> bool {
    TAB_ROWS.iter().any(|r| r.tab == tab && r.enabled(gate))
}

/// `wanted` when it can be chosen, else the first tab by number that can. The
/// party's tab is never shut.
#[must_use]
pub fn available_tab(wanted: ChatTab, gate: TabGate) -> ChatTab {
    std::iter::once(wanted)
        .chain(ChatTab::ALL)
        .find(|&tab| tab_enabled(tab, gate))
        .unwrap_or(ChatTab::Party)
}

/// The six pages in display order.
pub const TAB_ROWS: [TabRow; CHAT_TABS as usize] = {
    use tab_flags::{NEEDS_GUILD, NOT_OBSERVING};
    const fn tab(tab: ChatTab, flags: u32, label: u32, observer_label: Option<u32>) -> TabRow {
        TabRow {
            tab,
            flags,
            label,
            observer_label,
        }
    }
    [
        tab(ChatTab::All, NOT_OBSERVING, 0x2d2, None),
        tab(ChatTab::Guild, NEEDS_GUILD, 0x2d3, None),
        tab(ChatTab::Party, 0, 0x2d5, Some(0x2d4)),
        tab(ChatTab::Trade, NOT_OBSERVING, 0x2d6, None),
        tab(ChatTab::Alliance, NEEDS_GUILD, 0x3f42, None),
        tab(ChatTab::Whisper, 0, 0x2d7, None),
    ]
};

/// One `Filters` checkbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterRow {
    /// The channel it filters.
    pub comm: CommType,
    /// The label's string id.
    pub label: u32,
    /// The label while observing.
    pub observer_label: u32,
}

impl FilterRow {
    /// The label's string id now.
    #[must_use]
    pub const fn caption(&self, observing: bool) -> u32 {
        if observing {
            self.observer_label
        } else {
            self.label
        }
    }
}

/// The six checkboxes, left to right. Only Group's label differs while
/// observing.
pub const FILTER_ROWS: [FilterRow; 6] = {
    const fn filter(comm: CommType, label: u32, observer_label: u32) -> FilterRow {
        FilterRow {
            comm,
            label,
            observer_label,
        }
    }
    [
        filter(CommType::All, 0x2ce, 0x2ce),
        filter(CommType::Guild, 0x2cd, 0x2cd),
        filter(CommType::Group, 0x2d0, 0x2cf),
        filter(CommType::Trade, 0x2d1, 0x2d1),
        filter(CommType::Alliance, 0x6b70, 0x6b70),
        filter(CommType::Emote, 0x2cc, 0x2cc),
    ]
};
