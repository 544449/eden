//! The guild window's rules: the
//! transactions and their sends, the client's rank gates, the member menu, the
//! confirms, the response texts, the roster's categories and status lines, the
//! invite box's table, and the coded strings the window shows. UI-neutral:
//! `eden-ui` draws, the composition root feeds and sends.
//!
//! | Here | What it is |
//! |---|---|
//! | [`Transaction`] | the guild requests, values 1…`0x12` |
//! | [`Transaction::rank_floor`] | the rank a request needs: below it, refused and not sent |
//! | [`member_menu`] | The member drop menu |
//! | [`Transaction::prompt`] | The confirm before a request |
//! | [`Transaction::ok_text`] | On success, a line on chat channel 10 |
//! | [`respond_error`] | The text of a refusal |
//! | [`INVITE_SPECS`] | the three invite boxes |
//! | [`category_order`], [`category_name`] | the roster's categories |
//! | [`member_status`] | The member's status line and the elapsed-time format |
//! | [`Ledger`] | The request counter and records (`{type, id, label}`) |
//! | [`GuildOrder`] | the 13 guild requests (`CtoS 179`–`191`) |
//! | [`coded`] | the encoding `(id, tag, value, …)` over the encoded-string grammar |
//!
//! **Sends**: the guild window's own user actions send these messages, each
//! from an explicit user action with one tracing line and no `Guid` or name in
//! it.
//!
//! **Personal data**: [`GuildOrder`] holds names and `Guid`s; its `Debug`
//! prints the variant and the transaction only.
//!
//! The generic sentinel ([`generic_text`]) is the "no string" id.

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use crate::chat::line::valid;
use crate::ui_strings::{StringKey, WireText, gold};

/// The bound action that toggles the window (`0xba`, `G`).
pub const TOGGLE_ACTION: u16 = 0xba;
/// The window's title.
pub const TITLE: u32 = 0x540;

/// The guild rank values the window tests.
pub mod rank {
    /// An invited member not yet joined.
    pub const INVITED: u8 = 1;
    /// A guest.
    pub const GUEST: u8 = 2;
    /// A member.
    pub const MEMBER: u8 = 3;
    /// An officer.
    pub const OFFICER: u8 = 4;
    /// The leader.
    pub const LEADER: u8 = 5;
}

/// The guild invite type.
pub mod invite_kind {
    /// A guild (the alliance).
    pub const GUILD: u8 = 0;
    /// A guest.
    pub const GUEST: u8 = 1;
    /// A member.
    pub const MEMBER: u8 = 2;
}

/// The local refusal code a wrapper posts below its rank floor (`0x19`).
pub const LOCAL_REFUSAL: u8 = 0x19;

/// A guild request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Transaction {
    /// 1: `179 Demote`.
    Demote = 1,
    /// 2: `180 DesignateLeader`.
    DesignateLeader = 2,
    /// 3: `187 LeaveGuild`, the leader's (the last member: the guild ends).
    Disband = 3,
    /// 4: `182 InviteAccept`, an alliance invitation.
    AcceptAlliance = 4,
    /// 5: `182 InviteAccept`, a member invitation.
    AcceptMember = 5,
    /// 6: `181 Invite`, type 0 (a guild).
    InviteGuild = 6,
    /// 7: `183 InviteDecline`, an alliance invitation. Assumed pairing.
    DeclineAlliance = 7,
    /// 8: `183 InviteDecline`, a member invitation. Assumed pairing.
    DeclineMember = 8,
    /// 9: `181 Invite`, type 1 (a guest).
    InviteGuest = 9,
    /// 10: `181 Invite`, type 2 (a member).
    InviteMember = 10,
    /// `0xb`: `184 KickGuest`.
    KickGuest = 0xb,
    /// `0xc`: `185 KickGuild`.
    KickGuild = 0xc,
    /// `0xd`: `186 KickMember`.
    KickMember = 0xd,
    /// `0xe`: `188 LeaveAlliance`.
    LeaveAlliance = 0xe,
    /// `0xf`: `187 LeaveGuild`.
    LeaveGuild = 0xf,
    /// `0x10`: `189 Promote`.
    Promote = 0x10,
    /// `0x11`: `191 Uninvite`, type 0.
    UninviteGuild = 0x11,
    /// `0x12`: `191 Uninvite`, type 2.
    UninviteMember = 0x12,
}

/// The member menu's whisper entry (`0x13`, no transaction).
pub const MENU_WHISPER: u32 = 0x13;

/// A confirm's text: the id, and whether it takes the member's name as
/// `%str1%` (the encoding `(id, 7, name)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The text id.
    pub text: u32,
    /// `%str1%` is the row's name.
    pub named: bool,
}

/// The confirm's buttons: `0x19` in slot 6, `0x1a` in slot 4
/// (the transaction and invite prompts).
pub const PROMPT_BUTTONS: [(u32, u32); 2] = [(6, 0x19), (4, 0x1a)];

/// The error box's one button, slot 5, `0x17`.
pub const ERROR_BUTTON: (u32, u32) = (5, 0x17);

impl Transaction {
    /// Every value, in id order.
    pub const ALL: [Self; 18] = [
        Self::Demote,
        Self::DesignateLeader,
        Self::Disband,
        Self::AcceptAlliance,
        Self::AcceptMember,
        Self::InviteGuild,
        Self::DeclineAlliance,
        Self::DeclineMember,
        Self::InviteGuest,
        Self::InviteMember,
        Self::KickGuest,
        Self::KickGuild,
        Self::KickMember,
        Self::LeaveAlliance,
        Self::LeaveGuild,
        Self::Promote,
        Self::UninviteGuild,
        Self::UninviteMember,
    ];

    /// The transaction's value.
    #[must_use]
    pub const fn id(self) -> u32 {
        self as u32
    }

    /// The transaction with value `id`.
    #[must_use]
    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// The send's rank test on the player's own rank: `(floor,
    /// exact)` — at least `floor`, or exactly it. `None`: no rank test.
    #[must_use]
    pub const fn rank_floor(self) -> Option<(u8, bool)> {
        match self {
            Self::Demote | Self::InviteGuild | Self::KickGuild => Some((rank::LEADER, false)),
            Self::DesignateLeader => Some((rank::LEADER, true)),
            Self::InviteGuest
            | Self::InviteMember
            | Self::KickGuest
            | Self::KickMember
            | Self::Promote
            | Self::UninviteGuild
            | Self::UninviteMember => Some((rank::OFFICER, false)),
            _ => None,
        }
    }

    /// Whether the client's own `rank` passes [`Self::rank_floor`].
    #[must_use]
    pub const fn allowed(self, rank: u8) -> bool {
        match self.rank_floor() {
            Some((floor, true)) => rank == floor,
            Some((floor, false)) => rank >= floor,
            None => true,
        }
    }

    /// The confirm of a member's or the alliance page's request; `None` runs at
    /// once.
    #[must_use]
    pub const fn prompt(self) -> Option<Prompt> {
        let (text, named) = match self {
            Self::Demote => (0x260, true),
            Self::DesignateLeader => (0x261, true),
            Self::Disband => (0x280, false),
            Self::KickGuest => (0x263, true),
            Self::KickGuild => (0x264, true),
            Self::KickMember => (0x265, true),
            Self::LeaveAlliance => (0x255, false),
            Self::LeaveGuild => (0x266, false),
            Self::Promote => (0x267, true),
            Self::UninviteGuild => (0x73a, true),
            Self::UninviteMember => (0x268, true),
            _ => return None,
        };
        Some(Prompt { text, named })
    }

    /// The ok response's chat line (the encoding `(id, 7, label)` when the label is
    /// not empty, else the bare id), channel 10.
    #[must_use]
    pub const fn ok_text(self) -> u32 {
        match self {
            Self::Demote => 0x72c,
            Self::DesignateLeader => 0x72d,
            Self::Disband => 0x6d1e,
            Self::AcceptAlliance => 0x736,
            Self::AcceptMember => 0x735,
            Self::InviteGuild => 0x6d1f,
            Self::DeclineAlliance => 0x6d1c,
            Self::DeclineMember => 0x6d1d,
            Self::InviteGuest => 0x730,
            Self::InviteMember => 0x731,
            Self::KickGuest => 0x737,
            Self::KickGuild => 0x738,
            Self::KickMember => 0x739,
            Self::LeaveAlliance => 0x6d20,
            Self::LeaveGuild => 0x6d21,
            Self::Promote => 0x73b,
            Self::UninviteGuild => 0x6d22,
            Self::UninviteMember => 0x6d23,
        }
    }

    /// The type's name in the generic error.
    #[must_use]
    pub const fn type_name(self) -> u32 {
        match self {
            Self::Demote => 0x253,
            Self::DesignateLeader => 0x254,
            Self::Disband => 0x25d,
            Self::AcceptAlliance => 0x251,
            Self::AcceptMember => 0x250,
            Self::InviteGuild => 0x257,
            Self::DeclineAlliance => 0x252,
            Self::DeclineMember => 0x25f,
            Self::InviteGuest => 0x256,
            Self::InviteMember => 0x258,
            Self::KickGuest => 0x25a,
            Self::KickGuild => 0x25b,
            Self::KickMember => 0x25c,
            Self::LeaveAlliance => 0x262,
            Self::LeaveGuild => 0x270,
            Self::Promote => 0x25e,
            Self::UninviteGuild => 0x6b8c,
            Self::UninviteMember => 0x6b8d,
        }
    }
}

/// The generic sentinel: the "no string" id,
/// [`crate::ui_strings::NO_STRING`].
#[must_use]
pub const fn generic_text() -> u32 {
    crate::ui_strings::NO_STRING
}
/// The generic error's outer template (the encoding `(0x269, 10, …)`).
pub const GENERIC_ERROR: u32 = 0x269;
/// The response code with a type-independent text.
pub const TYPELESS_CODE: u8 = 0xb;
/// Its text.
pub const TYPELESS_TEXT: u32 = 0x1167c;

/// What a refused transaction shows (the error response).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorText {
    /// The encoding `(id, 7, label)`.
    Labelled(u32),
    /// The encoding `(0x269, 10, encode(typeName, 8, label, 1, code))`.
    Generic {
        /// The type's name.
        type_name: u32,
        /// The response code.
        code: u8,
    },
}

/// The error response: the `(type, code)` table.
#[must_use]
pub const fn respond_error(t: Transaction, code: u8) -> ErrorText {
    use Transaction as T;
    let id: u32 = match (t, code) {
        (T::Demote, 0x19) => 0x26b,
        (T::Demote, 0x1a) => 0x26c,
        (T::Demote, 0x1d) => 0x26d,
        (T::DesignateLeader, 0x19) => 0x26e,
        (T::DesignateLeader, 0x1a) => 0x26f,
        (T::Disband, 10) => 0x73c,
        (T::Disband | T::KickGuest | T::KickMember | T::LeaveGuild, 0x13) => 0x283,
        (T::Disband, _) => 0x281,
        (T::AcceptAlliance | T::DeclineAlliance, 3) => 0x8644,
        (T::AcceptAlliance | T::DeclineAlliance, 0x11) => 0x282,
        (T::AcceptMember | T::DeclineMember, 0x11) => 0x72b,
        (T::InviteGuild, 3) => 0x732,
        (T::InviteGuild, 4) => 0x7de6,
        (T::InviteGuild, 5) => 0x733,
        (T::InviteGuild, 6) => 0x809e,
        (T::InviteGuild, 7) => 0x6e4c,
        (T::InviteGuild, 0xd) => 0x6e4a,
        (T::InviteGuild, 0xf) => 0x6e4b,
        (T::InviteGuild, 0x16) => 0x7bd2,
        (T::InviteGuild, 0x17) => 0x6e4d,
        (T::InviteGuild | T::InviteGuest | T::InviteMember, 0x19) => 0x278,
        (T::InviteGuest | T::InviteMember, 0xc) => 0x275,
        (T::InviteGuest | T::InviteMember, 0xe) => 0x271,
        (T::InviteGuest | T::InviteMember, 0xf) => 0x272,
        (T::InviteGuest | T::InviteMember, 0x10) => 0x274,
        (T::InviteGuest | T::InviteMember, 0x12) => 0x273,
        (T::InviteGuest | T::InviteMember, 0x15) => 0x276,
        (T::InviteGuest | T::InviteMember, 0x17) => 0x277,
        (T::InviteGuest | T::InviteMember, 0x1a) => 0x279,
        (T::KickGuest | T::KickMember, 0x19) => 0x27a,
        (T::KickGuest | T::KickMember, 0x1a) => 0x27b,
        (T::KickGuild, 0xd) => 0x6e4f,
        (T::KickGuild, 0x19) => 0x6e4e,
        (T::LeaveAlliance, 0x14) => 0x6e50,
        (T::LeaveGuild, 0x14) => 0x6e51,
        (T::Promote, 0x19) => 0x27d,
        (T::Promote, 0x1a) => 0x27e,
        (T::Promote, 0x1d) => 0x27f,
        (T::UninviteGuild, 0x11) => 0x72e,
        (T::UninviteGuild, 0x19) => 0x72f,
        (T::UninviteMember, 0x11) => 0x6d18,
        (T::UninviteMember, 0x19) => 0x6d19,
        (_, TYPELESS_CODE) => TYPELESS_TEXT,
        _ => {
            return ErrorText::Generic {
                type_name: t.type_name(),
                code,
            };
        }
    };
    ErrorText::Labelled(id)
}

/// One member-menu entry: its value (a [`Transaction`] id or
/// [`MENU_WHISPER`]), its text, and whether it is live (`0x56`) or shown
/// disabled (`0x57`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    /// The value a pick reports.
    pub value: u32,
    /// The text id.
    pub text: u32,
    /// What `%str1%` is.
    pub arg: MenuArg,
    /// Live.
    pub enabled: bool,
}

/// A menu text's `%str1%`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuArg {
    /// None.
    None,
    /// The row's name.
    Name,
    /// The player's guild's name.
    Guild,
}

/// The row a menu opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of one row"
)]
pub struct RowFacts {
    /// Its guild rank.
    pub rank: u8,
    /// Its guild status is not 0.
    pub online: bool,
    /// The player's own row (the character name is its current name).
    pub own: bool,
    /// The guild leads an alliance with another guild in it.
    pub leads_alliance: bool,
}

/// The menu for `row`, for the client's `my_rank` and `members` (the member
/// count).
#[must_use]
pub fn member_menu(my_rank: u8, row: RowFacts, members: usize) -> Vec<MenuEntry> {
    let entry = |t: Transaction, text, arg, enabled| MenuEntry {
        value: t.id(),
        text,
        arg,
        enabled,
    };
    let mut out = Vec::new();
    if row.own {
        // The self options.
        if my_rank < rank::MEMBER {
            return out;
        }
        if my_rank == rank::LEADER {
            out.push(if row.leads_alliance {
                entry(Transaction::Disband, 0x73c, MenuArg::Guild, false)
            } else if members > 1 {
                entry(Transaction::Disband, 0x281, MenuArg::Guild, false)
            } else {
                entry(Transaction::Disband, 0x237, MenuArg::None, true)
            });
        } else {
            out.push(entry(Transaction::LeaveGuild, 0x234, MenuArg::None, true));
        }
        return out;
    }
    // The common options: the whisper for an online member.
    if row.online {
        out.push(MenuEntry {
            value: MENU_WHISPER,
            text: 0x1bb,
            arg: MenuArg::Name,
            enabled: true,
        });
    }
    if row.rank == rank::INVITED {
        if my_rank >= rank::OFFICER {
            out.push(entry(
                Transaction::UninviteMember,
                0x224,
                MenuArg::Name,
                true,
            ));
        }
        return out;
    }
    // The member options.
    if my_rank < rank::OFFICER {
        return out;
    }
    if row.rank == rank::MEMBER {
        out.push(entry(Transaction::Promote, 0x238, MenuArg::None, true));
    }
    if row.rank < my_rank {
        if row.rank == rank::GUEST {
            out.push(entry(Transaction::KickGuest, 0x233, MenuArg::None, true));
        } else if row.rank == rank::MEMBER || row.rank == rank::OFFICER {
            out.push(entry(Transaction::KickMember, 0x232, MenuArg::None, true));
        }
    }
    if my_rank == rank::LEADER && row.rank >= rank::MEMBER {
        out.push(entry(
            Transaction::DesignateLeader,
            0x231,
            MenuArg::None,
            true,
        ));
    }
    if row.rank == rank::OFFICER {
        out.push(entry(Transaction::Demote, 0x230, MenuArg::None, true));
    }
    out
}

/// One invite box's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InviteSpec {
    /// The guild invite type.
    pub kind: u8,
    /// The gold it costs (the gold is checked first).
    pub gold: u32,
    /// The short-of-gold text (the encoding `(id, 10, gold, 8, name)`).
    pub gold_error: u32,
    /// The edit box's length.
    pub max_chars: u32,
    /// The transaction.
    pub transaction: Transaction,
    /// The confirm (the encoding `(id, 10, gold, 8, name)`).
    pub prompt: u32,
}

/// The three invite boxes, by guild invite type: a guild (0), a guest (1)
/// and a member (2).
pub const INVITE_SPECS: [InviteSpec; 3] = [
    InviteSpec {
        kind: 0,
        gold: 1_000,
        gold_error: 0x6e47,
        max_chars: 32,
        transaction: Transaction::InviteGuild,
        prompt: 0x20b,
    },
    InviteSpec {
        kind: 1,
        gold: 100,
        gold_error: 0x6e48,
        max_chars: 20,
        transaction: Transaction::InviteGuest,
        prompt: 0x20c,
    },
    InviteSpec {
        kind: 2,
        gold: 100,
        gold_error: 0x6e49,
        max_chars: 20,
        transaction: Transaction::InviteMember,
        prompt: 0x20d,
    },
];

/// The spec for `kind`.
#[must_use]
pub fn invite_spec(kind: u8) -> Option<InviteSpec> {
    INVITE_SPECS.into_iter().find(|s| s.kind == kind)
}

/// The category's sort key by rank (ascending: leader,
/// officers, members, invited, guests); 5 for any other rank.
#[must_use]
pub const fn category_order(rank: u8) -> u32 {
    match rank {
        1 => 3,
        2 => 4,
        3 => 2,
        4 => 1,
        5 => 0,
        _ => 5,
    }
}

/// The category's name by rank; the sentinel for any
/// other rank.
#[must_use]
pub fn category_name(rank: u8) -> u32 {
    match rank {
        1 => 0x8c29,
        2 => 0x8f54,
        3 => 0x8f58,
        4 => 0x8f5b,
        5 => 0x8f59,
        _ => generic_text(),
    }
}

/// The invited category's header: the encoding `(0x839c, 10 name, 1 count)`.
pub const HEADER_COUNT: u32 = 0x839c;
/// The others': the encoding `(0x8c28, 10 name, 1 online, 2 count)`.
pub const HEADER_ONLINE: u32 = 0x8c28;

/// The category's header text.
#[must_use]
pub fn category_header(rank: u8, online: u32, count: u32) -> Option<Vec<u16>> {
    let name = category_name(rank);
    if rank == rank::LEADER || count == 0 {
        return coded(name, &[]);
    }
    if rank == rank::INVITED {
        return coded(
            HEADER_COUNT,
            &[(10, Arg::Table(name)), (1, Arg::Num(count))],
        );
    }
    coded(
        HEADER_ONLINE,
        &[
            (10, Arg::Table(name)),
            (1, Arg::Num(online)),
            (2, Arg::Num(count)),
        ],
    )
}

/// The help line of the invited (rank 1) and guest
/// (rank 2) categories; `None` for the others or an observer.
#[must_use]
pub const fn category_help(category: u8, my_rank: u8, level: u32) -> Option<u32> {
    match category {
        rank::INVITED if my_rank >= rank::OFFICER => Some(0x204),
        rank::INVITED => Some(0x8f55),
        rank::GUEST if my_rank < rank::OFFICER => Some(0x8f56),
        rank::GUEST if level >= GUEST_LEVEL => Some(0x203),
        rank::GUEST => Some(0x8f57),
        _ => None,
    }
}

/// The guild level the guest invite box needs (`level > 0x27`).
pub const GUEST_LEVEL: u32 = 0x28;

/// The invite box's kind in `category`,
/// when it has one.
#[must_use]
pub const fn category_invite(category: u8, my_rank: u8, level: u32) -> Option<u8> {
    match category {
        rank::INVITED if my_rank >= rank::OFFICER => Some(invite_kind::MEMBER),
        rank::GUEST if my_rank >= rank::OFFICER && level >= GUEST_LEVEL => Some(invite_kind::GUEST),
        _ => None,
    }
}

/// The guild level an alliance needs of the guild that leads it.
pub const ALLIANCE_LEVEL: u32 = 20;

/// The alliance page's category header: "Leader", "Members" or "Invitees" by
/// the alliance rank (3, 2, 1), with the count from two guilds on.
#[must_use]
pub fn ally_header(rank: u8, count: u32) -> Option<Vec<u16>> {
    let name = 0x1fb_u32.saturating_sub(u32::from(rank));
    if count > 1 {
        coded(
            HEADER_COUNT,
            &[(10, Arg::Table(name)), (1, Arg::Num(count))],
        )
    } else {
        coded(name, &[])
    }
}

/// The help line above the guilds asked into the alliance: who may ask, by
/// whether the player leads the alliance, and the own guild's level and
/// faction.
#[must_use]
pub const fn ally_help(leads: bool, level: u32, faction: u32) -> u32 {
    if !leads {
        0x818c
    } else if level < ALLIANCE_LEVEL {
        0x818d
    } else if faction == NO_FACTION {
        0x818a
    } else {
        0x202
    }
}

/// Whether the player may ask a guild into the alliance.
#[must_use]
pub const fn ally_invite(leads: bool, level: u32, faction: u32) -> bool {
    leads && level >= ALLIANCE_LEVEL && faction != NO_FACTION
}

/// An allied guild's faction points.
#[must_use]
pub fn ally_points(points: u32) -> Option<crate::ui_strings::StringKey> {
    crate::ui_strings::StringKey::numbered(0x8698, &[points])
}

/// When an allied guild joined, or was asked in (`invited`); `None` without a
/// date.
#[must_use]
pub fn ally_joined(date: u32, invited: bool) -> Option<Vec<u16>> {
    if date == 0 {
        return None;
    }
    let short = short_date_units(date)?;
    let template = if invited { 0x7bbe } else { 0x236 };
    coded(template, &[(10, Arg::Coded(&short))])
}

/// The short date of `date` (a small date-time), coded.
fn short_date_units(date: u32) -> Option<Vec<u16>> {
    let (year, month, day) = small_date(date);
    coded(
        DATE_SHORT,
        &[
            (1, Arg::Num(0)),
            (2, Arg::Num(day)),
            (3, Arg::Num(month)),
            (4, Arg::Num(year)),
        ],
    )
}

/// An invitation's second line: who sent it, and when.
#[must_use]
pub fn invited_by(inviter: &[u16], date: u32) -> Option<Vec<u16>> {
    let short = short_date_units(date)?;
    coded(
        0x20a,
        &[(7, Arg::Literal(inviter)), (11, Arg::Coded(&short))],
    )
}

/// The chat line of a new invitation of the kind `kind`: an alliance's names
/// the guild, a guest's and a member's the inviter and the guild.
#[must_use]
pub fn invitation_line(kind: u8, guild: &[u16], inviter: &[u16]) -> Option<Vec<u16>> {
    let template = match kind {
        invite_kind::GUILD => return coded(0x8097, &[(7, Arg::Literal(guild))]),
        invite_kind::GUEST => 0x734,
        invite_kind::MEMBER => 0x8098,
        _ => return None,
    };
    coded(
        template,
        &[(7, Arg::Literal(inviter)), (8, Arg::Literal(guild))],
    )
}

/// The alliance page's buttons.
pub mod ally_button {
    /// Kick the chosen guild.
    pub const KICK: u32 = 3;
    /// Leave the alliance.
    pub const LEAVE: u32 = 4;
    /// Leave the own guild hall.
    pub const LEAVE_HALL: u32 = 5;
    /// Take the chosen guild's invitation back.
    pub const RESCIND: u32 = 6;
    /// Visit the chosen guild's hall.
    pub const VISIT_HALL: u32 = 7;
}

/// What the alliance page's buttons depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts")]
pub struct AllyFacts {
    /// The chosen guild is the player's own.
    pub own: bool,
    /// A guild is chosen.
    pub chosen: bool,
    /// It is asked into the alliance, not yet in.
    pub invited: bool,
    /// It leads the alliance.
    pub leader: bool,
    /// Its level.
    pub level: u32,
    /// The player leads the guild that leads the alliance.
    pub leads: bool,
    /// The player's guild rank.
    pub my_rank: u8,
    /// The player is in the own guild's hall.
    pub in_hall: bool,
    /// A guild hall can be travelled to from here.
    pub can_travel: bool,
    /// None of the page's requests waits for its answer.
    pub idle: bool,
}

/// The alliance page's buttons shown for a chosen guild, and whether each is
/// enabled.
#[must_use]
pub fn ally_buttons(f: AllyFacts) -> Vec<(u32, bool)> {
    let ready = f.idle && f.chosen;
    let hall = f.in_hall && f.own;
    [
        (
            ally_button::VISIT_HALL,
            f.can_travel && !hall,
            f.level >= GUEST_LEVEL && !f.invited,
        ),
        (ally_button::LEAVE_HALL, hall, true),
        (
            ally_button::LEAVE,
            f.own && f.my_rank == rank::LEADER,
            !f.leader,
        ),
        (ally_button::KICK, f.leads && !f.own && !f.invited, true),
        (ally_button::RESCIND, f.leads && f.invited, true),
    ]
    .into_iter()
    .filter(|(_, shown, _)| *shown)
    .map(|(code, _, enabled)| (code, enabled && ready))
    .collect()
}

/// A member's status line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberStatus {
    /// The text.
    pub text: StatusText,
    /// Online: the name and the status in `0xffffeab8`, else `0xffa0a0a0`.
    pub online: bool,
}

/// What the status line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusText {
    /// A table string.
    Id(u32),
    /// The encoding `(0x663, 1 n, 10 unit)`.
    Elapsed {
        /// The unit's name.
        unit: u32,
        /// How many.
        n: u32,
    },
}

impl StatusText {
    /// The string key.
    #[must_use]
    pub fn key(self) -> Option<StringKey> {
        match self {
            Self::Id(id) => Some(StringKey::Id(id)),
            Self::Elapsed { unit, n } => StringKey::nested_numbered(ELAPSED, &[unit], n),
        }
    }
}

/// The elapsed-time template ([`crate::elapsed_time::TEMPLATE`]).
pub use crate::elapsed_time::TEMPLATE as ELAPSED;
/// Its unit names, seconds … years ([`crate::elapsed_time::UNIT_NAMES`]).
pub use crate::elapsed_time::UNIT_NAMES as ELAPSED_UNITS;
/// An offline member whose message said 0 minutes.
pub const OFFLINE_UNKNOWN: u32 = 0x1ed;

/// The simple elapsed-time description: `(unit, n)` for `seconds`: the
/// largest unit from minute up whose length `seconds` reaches, `n` whole
/// units of it; under a minute, `(0, seconds)`.
#[must_use]
pub fn elapsed(seconds: u32) -> (usize, u32) {
    let units = crate::elapsed_time::UNIT_SECONDS;
    units
        .iter()
        .enumerate()
        .skip(1)
        .rfind(|&(_, &len)| seconds >= len)
        .map_or((0, seconds), |(unit, &len)| {
            (unit, seconds.checked_div(len).unwrap_or(0))
        })
}

/// The status line for guild status `status`, the message's minutes since the
/// last logon and the seconds since it arrived.
#[must_use]
pub fn member_status(status: u32, minutes: u32, since_secs: u32) -> MemberStatus {
    let text = match status {
        0 if minutes == 0 => StatusText::Id(OFFLINE_UNKNOWN),
        0 => {
            let (unit, n) = elapsed(minutes.saturating_mul(60).saturating_add(since_secs));
            StatusText::Elapsed {
                unit: ELAPSED_UNITS.get(unit).copied().unwrap_or(OFFLINE_UNKNOWN),
                n,
            }
        }
        1 => StatusText::Id(0x1ee),
        2 => StatusText::Id(0x1ec),
        3 => StatusText::Id(0x1eb),
        _ => StatusText::Id(generic_text()),
    };
    MemberStatus {
        text,
        online: status != 0,
    }
}

/// A guest invitation's time left: `480 − (age + minutes since arrival)`, under
/// an hour the encoding `(0x208, 1 minutes)`, else the encoding `(0x207, 1 hours)`
/// rounded up.
#[must_use]
pub fn guest_time_left(age_minutes: u32, since_ms: u64) -> Option<StringKey> {
    /// A guest invitation's life, minutes.
    const LIFE: u32 = 480;
    let since = u32::try_from(since_ms.checked_div(60_000).unwrap_or(0)).unwrap_or(u32::MAX);
    let left = LIFE.saturating_sub(since.saturating_add(age_minutes));
    if left < 60 {
        StringKey::numbered(0x208, &[left])
    } else {
        StringKey::numbered(
            0x207,
            &[left.saturating_add(59).checked_div(60).unwrap_or(0)],
        )
    }
}

/// The guild's standing line: `encode(0x7a0a, 1 rating, 2 faction points, 3
/// entry points, 10 territory, 11 ladder, 12 faction)`, the ladder the encoding
/// `(4, 1 n)` or `0x219` for none, the faction's name or `0x219` for faction 4.
#[must_use]
pub fn nav_status(
    rating: u32,
    faction_points: u32,
    entry_points: u32,
    territory: u32,
    ladder: u32,
    faction: Option<u32>,
) -> Option<Vec<u16>> {
    /// `0x219`: none.
    const NONE: u32 = 0x219;
    let ladder_units = if ladder == 0 {
        coded(NONE, &[])?
    } else {
        coded(4, &[(1, Arg::Num(ladder))])?
    };
    let ladder_units = strip_final(&ladder_units);
    coded(
        0x7a0a,
        &[
            (1, Arg::Num(rating)),
            (2, Arg::Num(faction_points)),
            (3, Arg::Num(entry_points)),
            (10, Arg::Table(territory)),
            (11, Arg::Coded(ladder_units)),
            (12, Arg::Table(faction.unwrap_or(NONE))),
        ],
    )
}

/// The faction's name; `None` past the table. Assumed: the last row's id is the
/// high id `0x17392`.
#[must_use]
pub const fn faction_name(faction: u32) -> Option<u32> {
    match faction {
        0 => Some(0x6c3d),
        1 => Some(0x6c3e),
        2 => Some(0x6c3f),
        3 => Some(0x17392),
        _ => None,
    }
}

/// The territory's name (table indexed by `territory + 2`); `None` outside
/// `−2..=6`.
#[must_use]
pub fn territory_name(territory: i32) -> Option<u32> {
    // Territory −1 holds the sentinel ([`generic_text`]).
    let names: [u32; 9] = [
        0xa0f,
        generic_text(),
        0xa10,
        0xa14,
        0xa12,
        0xa15,
        0xa13,
        0xa11,
        0xa11,
    ];
    let at = usize::try_from(territory.checked_add(2)?).ok()?;
    names.get(at).copied()
}

/// The faction id shown as none (4).
pub const NO_FACTION: u32 = 4;

/// The pending transactions: a counter and the
/// records `{type, id, label}`.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    next: u32,
    pending: Vec<Pending>,
}

/// One pending transaction.
#[derive(Clone, PartialEq, Eq)]
pub struct Pending {
    /// The type.
    pub transaction: Transaction,
    /// Its id.
    pub id: u32,
    /// The label (`wchar[32]`: the name or guild it is about). Personal data.
    pub label: Vec<u16>,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("transaction", &self.transaction)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The label's units at most (`wchar[32]` less the terminator).
const LABEL_UNITS: usize = 31;

impl Ledger {
    /// A new id (the counter, then `+1`) and the record. Assumed: the counter
    /// starts at 1; 0 is kept for the MOTD's send.
    pub fn begin(&mut self, transaction: Transaction, label: &[u16]) -> u32 {
        self.next = self.next.max(1);
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let label = label.iter().copied().take(LABEL_UNITS).collect();
        self.pending.push(Pending {
            transaction,
            id,
            label,
        });
        id
    }

    /// The record for `id`, removed; `None` for an unknown id, which the client
    /// drops silently.
    pub fn respond(&mut self, id: u32) -> Option<Pending> {
        let at = self.pending.iter().position(|p| p.id == id)?;
        Some(self.pending.remove(at))
    }

    /// Whether an alliance page's request waits for its answer.
    #[must_use]
    pub fn ally_pending(&self) -> bool {
        self.pending.iter().any(|p| {
            matches!(
                p.transaction,
                Transaction::KickGuild | Transaction::LeaveAlliance | Transaction::UninviteGuild
            )
        })
    }

    /// Whether `id` is still pending.
    #[must_use]
    pub fn is_pending(&self, id: u32) -> bool {
        self.pending.iter().any(|p| p.id == id)
    }
}

/// The response code that means success; any other is a refusal. Either way the
/// record is dropped.
pub const RESPONSE_OK: u8 = 0;

/// Up to `N` UTF-16 units, as a string cut to a fixed field
/// (`N` = the field less its terminator).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Units<const N: usize> {
    units: [u16; N],
    len: u8,
}

impl<const N: usize> Units<N> {
    /// The first `N` units of `text`, stopping at a NUL.
    #[must_use]
    pub fn new(text: &[u16]) -> Self {
        let mut units = [0; N];
        let mut len = 0u8;
        for (slot, &u) in units.iter_mut().zip(text.iter().take_while(|&&u| u != 0)) {
            *slot = u;
            len = len.saturating_add(1);
        }
        Self { units, len }
    }

    /// The buffer and the used length.
    #[must_use]
    pub const fn parts(&self) -> ([u16; N], u8) {
        (self.units, self.len)
    }

    /// The used units.
    #[must_use]
    pub fn used(&self) -> &[u16] {
        self.units.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

/// The length only: the units are a name or a message.
impl<const N: usize> std::fmt::Debug for Units<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Units([{} units])", self.len)
    }
}

/// A member name field (`wchar[20]`).
pub type MemberName = Units<19>;
/// A guild or invitee name field (`wchar[32]`).
pub type GuildName = Units<31>;
/// The MOTD field (`wchar[256]`).
pub type MotdText = Units<255>;

/// One guild window send (`CtoS 179`–`191`), `trans` the transaction's id.
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "a fixed MOTD buffer keeps the order Copy, as GameOrder does"
)]
pub enum GuildOrder {
    /// `179`.
    Demote {
        /// The transaction.
        trans: u32,
        /// The member.
        name: MemberName,
    },
    /// `180`.
    DesignateLeader {
        /// The transaction.
        trans: u32,
        /// The member.
        name: MemberName,
    },
    /// `181`.
    Invite {
        /// The transaction.
        trans: u32,
        /// The invitee (a character or a guild).
        name: GuildName,
        /// The guild invite type.
        kind: u8,
    },
    /// `182`.
    InviteAccept {
        /// The transaction.
        trans: u32,
        /// The inviting guild's `Guid`.
        guild: [u8; 16],
        /// The guild invite type.
        kind: u8,
    },
    /// `183`.
    InviteDecline {
        /// The transaction.
        trans: u32,
        /// The inviting guild's `Guid`.
        guild: [u8; 16],
        /// The guild invite type.
        kind: u8,
    },
    /// `184`.
    KickGuest {
        /// The transaction.
        trans: u32,
        /// The guest.
        name: MemberName,
    },
    /// `185`.
    KickGuild {
        /// The transaction.
        trans: u32,
        /// The allied guild's index.
        guild: u16,
    },
    /// `186`.
    KickMember {
        /// The transaction.
        trans: u32,
        /// The member.
        name: MemberName,
    },
    /// `187`.
    LeaveGuild {
        /// The transaction.
        trans: u32,
    },
    /// `188`.
    LeaveAlliance {
        /// The transaction.
        trans: u32,
    },
    /// `189`.
    Promote {
        /// The transaction.
        trans: u32,
        /// The member.
        name: MemberName,
    },
    /// `190` (transaction 0).
    SetMotd {
        /// The transaction.
        trans: u32,
        /// The message.
        text: MotdText,
    },
    /// `191`.
    Uninvite {
        /// The transaction.
        trans: u32,
        /// The guild invite type.
        kind: u8,
        /// The invitee.
        name: GuildName,
    },
}

impl GuildOrder {
    /// The `CtoS` opcode.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        match self {
            Self::Demote { .. } => 179,
            Self::DesignateLeader { .. } => 180,
            Self::Invite { .. } => 181,
            Self::InviteAccept { .. } => 182,
            Self::InviteDecline { .. } => 183,
            Self::KickGuest { .. } => 184,
            Self::KickGuild { .. } => 185,
            Self::KickMember { .. } => 186,
            Self::LeaveGuild { .. } => 187,
            Self::LeaveAlliance { .. } => 188,
            Self::Promote { .. } => 189,
            Self::SetMotd { .. } => 190,
            Self::Uninvite { .. } => 191,
        }
    }

    /// The transaction id.
    #[must_use]
    pub const fn trans(&self) -> u32 {
        match *self {
            Self::Demote { trans, .. }
            | Self::DesignateLeader { trans, .. }
            | Self::Invite { trans, .. }
            | Self::InviteAccept { trans, .. }
            | Self::InviteDecline { trans, .. }
            | Self::KickGuest { trans, .. }
            | Self::KickGuild { trans, .. }
            | Self::KickMember { trans, .. }
            | Self::LeaveGuild { trans }
            | Self::LeaveAlliance { trans }
            | Self::Promote { trans, .. }
            | Self::SetMotd { trans, .. }
            | Self::Uninvite { trans, .. } => trans,
        }
    }

    /// The shared order the link encodes, field for field.
    #[must_use]
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "the order is Copy; its MOTD buffer is the size of GameOrder's"
    )]
    pub const fn game_order(self) -> eden_orders::GameOrder {
        use eden_orders::{GameOrder as O, GuidBytes, WireText};
        const fn text<const N: usize>(units: Units<N>) -> WireText<N> {
            WireText {
                units: units.units,
                len: units.len,
            }
        }
        match self {
            Self::Demote { trans, name } => O::GuildDemote {
                value: trans,
                name: text(name),
            },
            Self::DesignateLeader { trans, name } => O::GuildDesignateLeader {
                value: trans,
                name: text(name),
            },
            Self::Invite { trans, name, kind } => O::GuildInvite {
                value: trans,
                name: text(name),
                kind,
            },
            Self::InviteAccept { trans, guild, kind } => O::GuildInviteAccept {
                value: trans,
                guild: GuidBytes(guild),
                kind,
            },
            Self::InviteDecline { trans, guild, kind } => O::GuildInviteDecline {
                value: trans,
                guild: GuidBytes(guild),
                kind,
            },
            Self::KickGuest { trans, name } => O::GuildKickGuest {
                value: trans,
                name: text(name),
            },
            Self::KickGuild { trans, guild } => O::GuildKickGuild {
                value: trans,
                guild,
            },
            Self::KickMember { trans, name } => O::GuildKickMember {
                value: trans,
                name: text(name),
            },
            Self::LeaveGuild { trans } => O::GuildLeave { value: trans },
            Self::LeaveAlliance { trans } => O::GuildLeaveAlliance { value: trans },
            Self::Promote { trans, name } => O::GuildPromote {
                value: trans,
                name: text(name),
            },
            Self::SetMotd { trans, text: motd } => O::GuildSetMotd {
                value: trans,
                text: text(motd),
            },
            Self::Uninvite { trans, kind, name } => O::GuildUninvite {
                value: trans,
                kind,
                name: text(name),
            },
        }
    }
}

/// No name, no `Guid`, no text: the opcode and the transaction.
impl std::fmt::Debug for GuildOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "GuildOrder {{ ctos: {}, trans: {} }}",
            self.opcode(),
            self.trans()
        )
    }
}

/// What the window's action becomes once confirmed: the send with the
/// operand it needs. `operand` is the transaction's target (a member name, an
/// invitee, an invitation's `(Guid, kind)`, an allied guild's index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand<'a> {
    /// A name (a member or an invitee).
    Name(&'a [u16]),
    /// An invitation: the inviting guild's `Guid` and the kind.
    Invitation([u8; 16], u8),
    /// An allied guild's index.
    Guild(u16),
    /// None.
    None,
}

/// The send for `t` with `operand` and transaction `trans`; `None` when the
/// operand does not fit the transaction.
#[must_use]
pub fn order(t: Transaction, operand: Operand<'_>, trans: u32) -> Option<GuildOrder> {
    use Transaction as T;
    Some(match (t, operand) {
        (T::Demote, Operand::Name(n)) => GuildOrder::Demote {
            trans,
            name: MemberName::new(n),
        },
        (T::DesignateLeader, Operand::Name(n)) => GuildOrder::DesignateLeader {
            trans,
            name: MemberName::new(n),
        },
        (T::KickGuest, Operand::Name(n)) => GuildOrder::KickGuest {
            trans,
            name: MemberName::new(n),
        },
        (T::KickMember, Operand::Name(n)) => GuildOrder::KickMember {
            trans,
            name: MemberName::new(n),
        },
        (T::Promote, Operand::Name(n)) => GuildOrder::Promote {
            trans,
            name: MemberName::new(n),
        },
        (T::Disband | T::LeaveGuild, _) => GuildOrder::LeaveGuild { trans },
        (T::LeaveAlliance, _) => GuildOrder::LeaveAlliance { trans },
        (T::InviteGuild | T::InviteGuest | T::InviteMember, Operand::Name(n)) => {
            let kind = match t {
                T::InviteGuild => invite_kind::GUILD,
                T::InviteGuest => invite_kind::GUEST,
                _ => invite_kind::MEMBER,
            };
            GuildOrder::Invite {
                trans,
                name: GuildName::new(n),
                kind,
            }
        }
        (T::UninviteGuild | T::UninviteMember, Operand::Name(n)) => GuildOrder::Uninvite {
            trans,
            kind: if t == T::UninviteGuild {
                invite_kind::GUILD
            } else {
                invite_kind::MEMBER
            },
            name: GuildName::new(n),
        },
        (T::AcceptAlliance | T::AcceptMember, Operand::Invitation(guild, kind)) => {
            GuildOrder::InviteAccept { trans, guild, kind }
        }
        (T::DeclineAlliance | T::DeclineMember, Operand::Invitation(guild, kind)) => {
            GuildOrder::InviteDecline { trans, guild, kind }
        }
        (T::KickGuild, Operand::Guild(guild)) => GuildOrder::KickGuild { trans, guild },
        _ => return None,
    })
}

/// One encoding argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg<'a> {
    /// A number (tags 1–6: `%num1%`…).
    Num(u32),
    /// A literal string (tags 7–9: `%str1%`… as text).
    Literal(&'a [u16]),
    /// A coded string, unterminated (tags 10–12: `%str1%`… as a segment).
    Coded(&'a [u16]),
    /// A table string as a segment (tags 10–12).
    Table(u32),
}

/// The encoding `(template, tag, value, …)` as coded units, terminated; `None`
/// for a tag outside its kind's range or when the result does not validate.
/// Tags are the client's: 1–6 numbers (`0x101`…), 7–9 literals (`0x107`…),
/// 10–12 segments (`0x10a`…).
#[must_use]
pub fn coded(template: u32, args: &[(u8, Arg<'_>)]) -> Option<Vec<u16>> {
    let mut units = encode_u32(template);
    for &(tag, arg) in args {
        let marker = 0x100u16.checked_add(u16::from(tag))?;
        match arg {
            Arg::Num(n) => {
                if !(1..=6).contains(&tag) {
                    return None;
                }
                units.push(marker);
                units.extend(encode_u32(n));
            }
            Arg::Literal(text) => {
                if !(7..=9).contains(&tag) {
                    return None;
                }
                units.push(marker);
                units.extend(text.iter().copied().take_while(|&u| u != 0));
                units.push(TERM_INTERMEDIATE);
            }
            Arg::Coded(inner) => {
                if !(10..=12).contains(&tag) {
                    return None;
                }
                units.push(marker);
                units.extend_from_slice(strip_final(inner));
                units.push(TERM_INTERMEDIATE);
            }
            Arg::Table(id) => {
                if !(10..=12).contains(&tag) {
                    return None;
                }
                units.push(marker);
                units.extend(encode_u32(id));
                units.push(TERM_INTERMEDIATE);
            }
        }
    }
    units.push(TERM_FINAL);
    valid(&units).then_some(units)
}

/// [`coded`] as a sealed [`WireText`] for the string service.
#[must_use]
pub fn coded_wire(template: u32, args: &[(u8, Arg<'_>)]) -> Option<WireText> {
    coded(template, args).map(WireText::from_wire)
}

/// Coded units (from [`coded`], or a coded string off the guild messages)
/// sealed for the string service; `None` when they do not validate.
#[must_use]
pub fn seal(units: Vec<u16>) -> Option<WireText> {
    valid(&units).then(|| WireText::from_wire(units))
}

/// Coded units without their final terminator (a segment's content).
#[must_use]
pub fn strip_final(units: &[u16]) -> &[u16] {
    match units.split_last() {
        Some((&TERM_FINAL, rest)) => rest,
        _ => units,
    }
}

/// The name of `amount` gold, as coded units.
#[must_use]
pub fn gold_coded(amount: u32) -> Option<Vec<u16>> {
    let (template, nums) = gold::coded(amount, false);
    let args: Vec<(u8, Arg<'_>)> = nums
        .into_iter()
        .zip(1u8..)
        .map(|(n, tag)| (tag, Arg::Num(n)))
        .collect();
    coded(template, &args)
}

/// An invite box's confirm or short-of-gold text: `encode(id, 10 gold,
/// 8 name)`.
#[must_use]
pub fn invite_text(id: u32, gold: u32, name: &[u16]) -> Option<Vec<u16>> {
    let gold = gold_coded(gold)?;
    coded(id, &[(10, Arg::Coded(&gold)), (8, Arg::Literal(name))])
}

/// A guild's name with its tag: the encoding `(0x1fe, 7 name, 8 tag)` (the nav
/// panel's and an invitation's guild line).
#[must_use]
pub fn guild_title(name: &[u16], tag: &[u16]) -> Option<Vec<u16>> {
    coded(0x1fe, &[(7, Arg::Literal(name)), (8, Arg::Literal(tag))])
}

/// The encoding `(id, 7, text)`, or the bare id for an empty `text`.
#[must_use]
pub fn labelled(id: u32, text: &[u16]) -> Option<Vec<u16>> {
    if text.first().is_none_or(|&u| u == 0) {
        coded(id, &[])
    } else {
        coded(id, &[(7, Arg::Literal(text))])
    }
}

/// [`ErrorText`] as coded units for `label`.
#[must_use]
pub fn error_units(error: ErrorText, label: &[u16]) -> Option<Vec<u16>> {
    match error {
        ErrorText::Labelled(id) => coded(id, &[(7, Arg::Literal(label))]),
        ErrorText::Generic { type_name, code } => {
            let inner = coded(
                type_name,
                &[(8, Arg::Literal(label)), (1, Arg::Num(u32::from(code)))],
            )?;
            coded(GENERIC_ERROR, &[(10, Arg::Coded(&inner))])
        }
    }
}

/// The short date's template (`0xf14e` is the other form): `%num2%` day,
/// `%num3%` month 1–12, `%num4%` year.
pub const DATE_SHORT: u32 = 0x65e;

/// The small date-time conversion of `t`: `t & 0xffff` days
/// since 1900-01-01, `t >> 16` minutes into it; the calendar date as
/// `(year, month, day)`. Eden drops the minutes and the local zone, so a time
/// near midnight may show the neighbouring day.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "Hinnant's civil_from_days on a 16-bit day count: bounded, floor division meant"
)]
pub fn small_date(t: u32) -> (u32, u32, u32) {
    // Days from 1970-01-01 (1900-01-01 is 25 567 days before it).
    let days = i64::from(t & 0xffff) - 25_567;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let u = |v: i64| u32::try_from(v).unwrap_or(0);
    (u(year), u(month), u(day))
}

/// The history row's date key: [`DATE_SHORT`] over `t`'s date.
#[must_use]
pub fn history_date(t: u32) -> Option<crate::ui_strings::StringKey> {
    let (year, month, day) = small_date(t);
    crate::ui_strings::StringKey::numbered(DATE_SHORT, &[0, day, month, year])
}

#[cfg(test)]
mod tests;
