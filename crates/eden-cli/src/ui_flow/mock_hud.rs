//! The offline flow's HUD feed: what the mock game server would say about the
//! player once it is in the world, so the world host opens the windows a live
//! session opens — the party window, the skillbar, the effect monitor, the
//! experience bar, the weapon bar (the in-game composite shot opens the same
//! windows from invented views, `world_ui::ingame`). The upkeep monitor stays
//! shut, as the client's does with nothing maintained; the target bar follows
//! a selection.
//!
//! `MockGame` carries world messages only (`mock_world`): the session's link
//! feeds (party, skills, items) have no mock, so without this set nothing
//! reaches `PartyHost` / `SkillHost` / `XpBarHost` and the controlled agent is
//! never named (`409`), which keeps the skillbar and the effect monitor shut.
//! [`FlowHost::world_entered`](super::FlowHost::world_entered) queues this set
//! into the host's inboxes each time the world opens.
//!
//! **Invented**: the player is the mock world's (`MOCK_PLAYER_AGENT`, player
//! slot [`MOCK_PLAYER_ID`]) in a party of one; the bar holds the exe table's
//! first eight skill ids; the stats put it at level 20, 900 XP past
//! `LevelStart(20)` (a skill-point span, so the progress label shows); health
//! 480 and energy 25, part-full and regenerating (the HUD stat bars); the
//! player is in an invented guild ([`guild`]: name and tag invented, a plainly
//! fake `Guid`) whose hall is mission 4, so the world map keeps that guild
//! hall's tag and its travel sends `CtoS 176` (the mock answers with a `421`
//! there, `MockGameScript::guild_hall`). The player leads that guild, which has
//! an invented roster, MOTD, history, a guest and an alliance invitation and
//! one ally; [`guild_answer`] plays the server for the guild window's sends
//! (`FlowHost::send` applies it), and the player carries 5000 gold for its
//! invite box. Every location is unlocked and none is completed
//! ([`mission_bits`], the world map's `148`). An Observe (`CtoS 142`) is
//! answered with a `421` to [`MOCK_OBSERVED_MISSION`], and each join gets a
//! stand-in `409` ([`instance_info`]) whose observer byte is set there only, so
//! the observer's leave prompt and its `CtoA 41` run offline.
//!
//! Eden-original; no reference-project provenance.

use std::net::{Ipv4Addr, SocketAddrV4};

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::player_stats::{STAT_EXPERIENCE, STAT_LEVEL, STATS, level_start};
use eden_client::session::flow::mock::{MOCK_PLAYER_AGENT, MockRedirect};
use eden_client::session::flow::{GameRedirect, MapEntry};
use eden_link::game::{
    BuffAgentId, GuildData, GuildKey, GuildMisc, HOT_KEYS, HotKeyBar, ItemMessage, PartyEvent,
    PartyMessage, PvpSpecEntry, SkillId, SkillKey, SkillMessage,
};
use eden_link::guild::EncodedText;
use eden_link::guild::roster::ally_rank;

use crate::party_feed::PartyFeedItem;

/// The mock world's player slot (`mock::world`'s `PLAYER_SLOT`, the id in
/// its player tag).
pub(crate) const MOCK_PLAYER_ID: u16 = 1;
/// The mock party's id.
const MOCK_PARTY: u16 = 1;
/// The bar's skills: the exe table's first ids.
const MOCK_SKILLS: [u32; HOT_KEYS] = [1, 2, 3, 4, 5, 6, 7, 8];
/// The player's level.
const MOCK_LEVEL: u32 = 20;
/// XP into the level's span.
const MOCK_XP_INTO: u32 = 900;
/// The player's health: maximum, fraction, rate (fractions per second;
/// 0.0125 · 480 = 6 HP/s, three pips).
const MOCK_HEALTH: (u32, f32, f32) = (480, 0.6, 0.0125);
/// The player's energy: 25 at 0.4, 1.33 energy/s (four pips).
const MOCK_ENERGY: (u32, f32, f32) = (25, 0.4, 0.0533);
/// The player's inventory key (the weapon host reads only the set).
const MOCK_INVENTORY: u16 = 1;

/// The mock's `348` equipment: a `PvP` Ranger's armour after a template Load:
/// `{slot, item, mod count, mods ×3, colour}` (the third mod is unused).
const MOCK_SPEC: [(u8, u16, u8, [u16; 4]); 5] = [
    (2, 0x26, 2, [0x122, 0x9e, 0, 9]),
    (3, 0x6a, 2, [0x122, 0x12d, 0, 9]),
    (4, 0x58, 2, [0x122, 0x12f, 0, 9]),
    (5, 0x12, 2, [0x122, 0x161, 0, 9]),
    (6, 0x3b, 2, [0x122, 0x12c, 0, 9]),
];
/// The mock's new `PvP` items: this id plus the slot (**invented**).
const MOCK_PVP_ITEM: u32 = 0x7000;

/// What the mock server answers a template's orders with: `93` → `218` (the
/// whole bar); `133` → `348`; each `134` → `349 {new, 0}`; and a Skills window
/// drop's `92` → `217` ([`hot_key_echo`]). **Not answered**: `65` and `16`'s
/// `183` / `166` / `211` / `56` / `59` (the link types none of them; the Skills
/// window's sheet takes the Load itself), and `134`'s `333` (the mock has no
/// equipped items to replace).
pub(crate) fn answer(command: &ItemOrder) -> (Vec<SkillMessage>, Vec<ItemMessage>) {
    let ItemOrder::Game(order) = command else {
        return (Vec::new(), Vec::new());
    };
    match *order {
        GameOrder::SkillSetHotKeys { agent, skills, .. } => (
            vec![SkillMessage::HotKeys(HotKeyBar::full(
                BuffAgentId(agent),
                skills,
                [0; HOT_KEYS],
                1,
            ))],
            Vec::new(),
        ),
        GameOrder::SkillSetHotKey {
            agent,
            hot_key,
            skill,
            copy,
        } => (vec![hot_key_echo(agent, hot_key, skill, copy)], Vec::new()),
        GameOrder::PvpEquipSpecRequest { inventory } => (
            Vec::new(),
            vec![ItemMessage::PvpEquipSpec {
                inventory,
                entries: MOCK_SPEC
                    .iter()
                    .map(|&(a, b, c, words)| PvpSpecEntry { a, b, c, words })
                    .collect(),
            }],
        ),
        GameOrder::PvpItemCreate { slot, .. } => (
            Vec::new(),
            vec![ItemMessage::PvpItemReady {
                item: MOCK_PVP_ITEM.saturating_add(u32::from(slot)),
                old: 0,
            }],
        ),
        // `143` → `413` × n, `414`.
        GameOrder::ObserveGetList => (Vec::new(), observe_list()),
        _ => (Vec::new(), Vec::new()),
    }
}

/// The observable games the mock server lists (invented): a two-team game in
/// each of three categories, one with a single team, and a special event; team
/// names are literal coded strings of plainly fake guild names. Map ids are the
/// mock guild hall's.
fn observe_list() -> Vec<ItemMessage> {
    use eden_link::game::{ObserveGameEntry, ObserveTeam};
    let name = |s: &str| {
        let units: Vec<u16> = s.encode_utf16().collect();
        EncodedText(
            eden_client::guild_window::coded(
                8,
                &[(7, eden_client::guild_window::Arg::Literal(&units))],
            )
            .unwrap_or_default(),
        )
    };
    let team = |s: &str| ObserveTeam::new([0; 7], 0, 0, name(s));
    // `(game, sort key, observe category, event, teams)`.
    let games: [(u32, u16, u8, u8, &[&str]); 5] = [
        (0x0ED0_1001, 2, 1, 0, &["Eden Mock Red", "Eden Mock Blue"]),
        (0x0ED0_1002, 1, 1, 0, &["Eden Mock Gold", "Eden Mock Gray"]),
        (0x0ED0_1003, 1, 2, 0, &["Eden Mock Lone"]),
        (0x0ED0_1004, 1, 9, 0, &["Eden Mock East", "Eden Mock West"]),
        (
            0x0ED0_1005,
            1,
            0,
            3,
            &["Eden Mock North", "Eden Mock South"],
        ),
    ];
    let mut out: Vec<ItemMessage> = games
        .iter()
        .map(|&(game, sort, category, event, teams)| {
            ItemMessage::ObserveGameEntry(ObserveGameEntry::new(
                game,
                [MOCK_GUILD_HALL, sort],
                [category, event, 0],
                teams.iter().map(|t| team(t)).collect(),
            ))
        })
        .collect();
    out.push(ItemMessage::ObserveGameListFinalize);
    out
}

/// `217 SkillHotKey`: the server's echo of an accepted `92`.
fn hot_key_echo(agent: u32, hot_key: u8, skill: u32, copy: u32) -> SkillMessage {
    SkillMessage::HotKey {
        agent: BuffAgentId(agent),
        hot_key,
        key: SkillKey {
            skill: SkillId(skill),
            copy,
        },
    }
}

/// What the mock server answers a skill bar order with: a `92` sent as a
/// bar command (a drop on the world) echoed as a `217`. **Not answered**:
/// `94` / `95` (the server's reply to a swap is not known; the client's
/// optimistic write stands) and the casts.
pub(crate) fn answer_skill(command: &eden_client::skillbar::SkillbarCommand) -> Vec<SkillMessage> {
    match *command {
        eden_client::skillbar::SkillbarCommand::SetHotKey {
            agent,
            hot_key,
            skill,
            copy,
        } => vec![hot_key_echo(agent.0, hot_key, skill.0, copy)],
        _ => Vec::new(),
    }
}

/// The party feed: the player's agent, `34`'s controlled agent, and a
/// party of one.
pub(crate) fn party() -> Vec<PartyFeedItem> {
    let agent = MOCK_PLAYER_AGENT.0;
    let message = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    vec![
        PartyFeedItem::PlayerAgent {
            player: u32::from(MOCK_PLAYER_ID),
            agent,
        },
        PartyFeedItem::Event(PartyEvent::Controlled(agent)),
        message(PartyMessage::MembershipBegin { party: MOCK_PARTY }),
        message(PartyMessage::MemberAdd {
            party: MOCK_PARTY,
            player: MOCK_PLAYER_ID,
            flags: 1,
        }),
        message(PartyMessage::MembershipEnd { party: MOCK_PARTY }),
    ]
}

/// The skill feed: `218`, the player's whole bar.
pub(crate) fn skills() -> Vec<SkillMessage> {
    vec![SkillMessage::HotKeys(HotKeyBar::full(
        BuffAgentId(MOCK_PLAYER_AGENT.0),
        MOCK_SKILLS,
        [0; HOT_KEYS],
        1,
    ))]
}

/// Bits per word of `148`'s arrays.
const MISSION_WORD_BITS: usize = 32;

/// The map feed: `148 MissionBitsInit` for `zones` missions, the unlocked
/// array (the fifth) with every mission's bit set and no medals. A live
/// server sends it once per login at the first instance load; without it the
/// world map tags only what `153` named. **Invented**: every location unlocked,
/// none completed.
pub(crate) fn mission_bits(zones: usize) -> eden_link::game::MapMessage {
    let mut unlocked = vec![u32::MAX; zones.div_ceil(MISSION_WORD_BITS)];
    let tail = zones % MISSION_WORD_BITS;
    if let (Some(last), Ok(tail)) = (unlocked.last_mut(), u32::try_from(tail))
        && tail != 0
    {
        *last = 1u32
            .checked_shl(tail)
            .map_or(u32::MAX, |b| b.wrapping_sub(1));
    }
    eden_link::game::MapMessage::MissionBits {
        arrays: [Vec::new(), Vec::new(), Vec::new(), Vec::new(), unlocked],
    }
}

/// The mock guild's index. Invented.
const MOCK_GUILD_INDEX: u16 = 1;
/// The mock guild's `Guid`: invented and plainly fake.
const MOCK_GUILD_GUID: [u8; 16] = [0xED; 16];
/// Its name and tag, plain UTF-16.
const MOCK_GUILD_NAME: &str = "Eden Mock Guild";
const MOCK_GUILD_TAG: &str = "EDEN";
/// Its hall: mission 4.
pub(crate) const MOCK_GUILD_HALL: u16 = 4;
/// The guild's level: above `0x27`, which naming the hall (the world map's
/// guild-hall tag) needs. Invented.
const MOCK_GUILD_LEVEL: u8 = 0x28;
/// The player's guild rank in it: the leader, so the guild window offers
/// every action offline. Invented.
const MOCK_GUILD_RANK: u8 = 5;
/// The allied guild's index and `Guid` (invented, plainly fake).
const MOCK_ALLY_INDEX: u16 = 2;
const MOCK_ALLY_GUID: [u8; 16] = [0xEE; 16];
/// The guild inviting the player as a guest, and the one inviting the
/// guild into its alliance (invented, plainly fake `Guid`s).
const MOCK_HOST_GUID: [u8; 16] = [0xEF; 16];
const MOCK_SUITOR_GUID: [u8; 16] = [0xEC; 16];
/// The roster: `(name, rank, status, minutes since the last logon)`.
const MOCK_MEMBERS: [(&str, u8, u32, u32); 6] = [
    ("Eden Mock Leader", 5, 1, 0),
    ("Eden Mock Officer", 4, 1, 0),
    ("Eden Mock Member", 3, 0, 90),
    ("Eden Mock Member Two", 3, 2, 0),
    ("Eden Mock Guest", 2, 0, 4320),
    ("Eden Mock Invitee", 1, 0, 0),
];
/// Who the mock says did a thing.
const MOCK_SPEAKER: &str = "Eden Mock Leader";

/// Plain UTF-16.
fn text(s: &str) -> EncodedText {
    EncodedText(s.encode_utf16().collect())
}

/// `s` as a coded literal (text 8 with `s` as param 7), the history's text.
fn coded_literal(s: &str) -> EncodedText {
    let units: Vec<u16> = s.encode_utf16().collect();
    EncodedText(
        eden_client::guild_window::coded(
            8,
            &[(7, eden_client::guild_window::Arg::Literal(&units))],
        )
        .unwrap_or_default(),
    )
}

/// One `295 MemberAdd` for `name` at `rank`.
fn member(name: &str, rank: u8, status: u32, minutes: u32) -> GuildMisc {
    GuildMisc::MemberAdd {
        names: [text(name), EncodedText::default(), text(MOCK_SPEAKER)],
        note: EncodedText::default(),
        values: [0, minutes, 0, status],
        byte: rank,
    }
}

/// The guild feed: `289` the player's guild record, `302` its hall, `280`
/// the player assigned to it (`280` needs the record, so it comes first), then the guild window's
/// tables: the roster, the MOTD, two history lines, a guest invitation, an alliance invitation, and
/// an alliance the guild leads with one ally.
pub(crate) fn guild() -> Vec<GuildMisc> {
    let key = GuildKey::new(MOCK_GUILD_GUID);
    let ally = GuildKey::new(MOCK_ALLY_GUID);
    let mut out = vec![
        GuildMisc::Data {
            data: GuildData {
                guild: MOCK_GUILD_INDEX,
                key,
                name: text(MOCK_GUILD_NAME),
                tag: text(MOCK_GUILD_TAG),
                // The guild level, then territory 0.
                head: vec![MOCK_GUILD_LEVEL, 0],
                cape: ([0; 5], 0, 0),
                // Faction 0, faction points, entry points, rating, ladder
                // rank, the flag set.
                tail: vec![0, 5000, 10, 1200, 42, 0],
            },
            full: true,
        },
        GuildMisc::Mission {
            mission: MOCK_GUILD_HALL,
        },
        GuildMisc::Assign {
            guild: MOCK_GUILD_INDEX,
            key,
            rank: MOCK_GUILD_RANK,
        },
        GuildMisc::Data {
            data: GuildData {
                guild: MOCK_ALLY_INDEX,
                key: ally,
                name: text("Eden Mock Ally"),
                tag: text("ALLY"),
                head: vec![MOCK_GUILD_LEVEL],
                cape: ([0; 5], 0, 0),
                tail: vec![1, 0, 0],
            },
            full: false,
        },
        // The alliance: the own guild leads it (rank 3), one ally.
        GuildMisc::AllianceMemberAdd {
            guild: MOCK_GUILD_INDEX,
            key,
            rank: ally_rank::LEADER,
            value: 0,
        },
        GuildMisc::AllianceMemberAdd {
            guild: MOCK_ALLY_INDEX,
            key: ally,
            rank: ally_rank::MEMBER,
            value: 0,
        },
        GuildMisc::Motd {
            text: text("Welcome to the Eden mock guild. Everything here is invented."),
            author: text(MOCK_SPEAKER),
        },
        GuildMisc::EventAdd {
            value: 0,
            text: coded_literal("Eden Mock Officer was promoted (invented)."),
        },
        GuildMisc::EventAdd {
            value: 0,
            text: coded_literal("Eden Mock Member Two joined the guild (invented)."),
        },
        GuildMisc::InviteAdd {
            key: GuildKey::new(MOCK_HOST_GUID),
            name: text("Eden Mock Hosts"),
            tag: text("HOST"),
            inviter: text("Eden Mock Host"),
            values: [0, 30],
            id: eden_client::guild_window::invite_kind::GUEST,
        },
        GuildMisc::InviteAdd {
            key: GuildKey::new(MOCK_SUITOR_GUID),
            name: text("Eden Mock Suitors"),
            tag: text("SUIT"),
            inviter: text("Eden Mock Suitor"),
            values: [0, 0],
            id: eden_client::guild_window::invite_kind::GUILD,
        },
    ];
    out.extend(
        MOCK_MEMBERS
            .iter()
            .map(|&(name, rank, status, minutes)| member(name, rank, status, minutes)),
    );
    out
}

/// The mock server's answer to a guild window send (the outcome the request
/// asks for, then `306 Response {trans, 0}`; `190` has no transaction, so no
/// response). `table` is the guild table as it stands. `None`: not a guild
/// window send.
pub(crate) fn guild_answer(
    order: &eden_client::game_order::GameOrder,
    table: &eden_link::guild::GuildTable,
) -> Option<Vec<GuildMisc>> {
    use eden_client::game_order::GameOrder as G;
    use eden_client::guild_window::{invite_kind, rank};
    let trans = guild_trans(order)?;
    let units = |u: &[u16]| EncodedText(u.to_vec());
    let rank_of = |name: &[u16]| table.roster().member(name).map(|m| m.rank);
    let restage = |name: &[u16], r: u8| {
        vec![
            GuildMisc::MemberUpdate(eden_link::game::MemberUpdate::Rank(r)),
            GuildMisc::MemberUpdateFinalize { name: units(name) },
        ]
    };
    let mut out = match order {
        G::GuildPromote { name, .. } => restage(name.used(), rank::OFFICER),
        G::GuildDemote { name, .. } => restage(name.used(), rank::MEMBER),
        G::GuildDesignateLeader { name, .. } => {
            let mut v = restage(name.used(), rank::LEADER);
            v.push(GuildMisc::ClientRank {
                rank: rank::OFFICER,
            });
            v
        }
        G::GuildKickGuest { name, .. } | G::GuildKickMember { name, .. } => {
            if rank_of(name.used()).is_some() {
                vec![GuildMisc::MemberRemove {
                    name: units(name.used()),
                }]
            } else {
                Vec::new()
            }
        }
        G::GuildInvite { name, kind, .. } if *kind != invite_kind::GUILD => {
            let r = if *kind == invite_kind::GUEST {
                rank::GUEST
            } else {
                rank::INVITED
            };
            vec![GuildMisc::MemberAdd {
                names: [
                    units(name.used()),
                    EncodedText::default(),
                    text(MOCK_SPEAKER),
                ],
                note: EncodedText::default(),
                values: [0, 0, 0, 0],
                byte: r,
            }]
        }
        G::GuildUninvite { name, kind, .. } if *kind != invite_kind::GUILD => {
            vec![GuildMisc::MemberRemove {
                name: units(name.used()),
            }]
        }
        G::GuildInviteAccept { guild, kind, .. } | G::GuildInviteDecline { guild, kind, .. } => {
            let key = GuildKey::new(guild.0);
            let mut v = vec![GuildMisc::InviteRemove { key, id: *kind }];
            if matches!(order, G::GuildInviteAccept { .. }) && *kind == invite_kind::GUILD {
                v.push(GuildMisc::AllianceMemberAdd {
                    guild: 3,
                    key,
                    rank: ally_rank::MEMBER,
                    value: 0,
                });
            }
            v
        }
        G::GuildLeave { .. } => vec![GuildMisc::AssignNone],
        G::GuildLeaveAlliance { .. } => vec![GuildMisc::AllianceMemberRemove {
            key: GuildKey::new(MOCK_GUILD_GUID),
        }],
        G::GuildKickGuild { guild, .. } => table
            .roster()
            .alliance()
            .iter()
            .find(|a| a.guild == *guild)
            .map_or_default(|a| vec![GuildMisc::AllianceMemberRemove { key: a.key }]),
        G::GuildSetMotd { text: motd, .. } => {
            return Some(vec![GuildMisc::Motd {
                text: units(motd.used()),
                author: text(MOCK_SPEAKER),
            }]);
        }
        _ => Vec::new(),
    };
    out.push(GuildMisc::Response {
        value: trans,
        code: eden_client::guild_window::RESPONSE_OK,
    });
    Some(out)
}

/// The transaction of a guild window send (`CtoS 179`–`191`), `None` for
/// any other order.
pub(crate) const fn guild_trans(order: &eden_client::game_order::GameOrder) -> Option<u32> {
    use eden_client::game_order::GameOrder as G;
    Some(match *order {
        G::GuildDemote { value, .. }
        | G::GuildDesignateLeader { value, .. }
        | G::GuildInvite { value, .. }
        | G::GuildInviteAccept { value, .. }
        | G::GuildInviteDecline { value, .. }
        | G::GuildKickGuest { value, .. }
        | G::GuildKickGuild { value, .. }
        | G::GuildKickMember { value, .. }
        | G::GuildLeave { value }
        | G::GuildLeaveAlliance { value }
        | G::GuildPromote { value, .. }
        | G::GuildSetMotd { value, .. }
        | G::GuildUninvite { value, .. } => value,
        _ => return None,
    })
}

/// Where the mock's answer to `CtoS 176` sends the player: a `421` to
/// [`MOCK_GUILD_HALL`]. The map drawn is `map` again — Eden has no
/// mission → map-file table and the archive's file ids differ per install —
/// so the redirect, the leave and the reload run, on the same ground. The
/// tokens are invented; the address is TEST-NET-1 and nothing dials it.
pub(crate) fn guild_hall(map: MapEntry) -> MockRedirect {
    MockRedirect {
        to: GameRedirect {
            map_token: 0x0ED0_0001,
            map_id: u32::from(MOCK_GUILD_HALL),
            mission_map: 0,
            territory: 0,
            server: Some(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 4), 9112)),
            player_token: 0x0ED0_0002,
        },
        map,
    }
}

/// The observed game's instance the mock's answer to `CtoS 142` joins
/// (**invented**).
pub(crate) const MOCK_OBSERVED_MISSION: u16 = 5;

/// Where the mock's answer to `CtoS 142` sends the player: a `421` to
/// [`MOCK_OBSERVED_MISSION`] (`142` → `421 Redirect`),
/// drawn on `map` again as [`guild_hall`]'s. Tokens invented; the address is
/// TEST-NET-1 and nothing dials it.
pub(crate) fn observe(map: MapEntry) -> MockRedirect {
    MockRedirect {
        to: GameRedirect {
            map_token: 0x0ED0_0005,
            map_id: u32::from(MOCK_OBSERVED_MISSION),
            mission_map: 0,
            territory: 0,
            server: Some(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 6), 9112)),
            player_token: 0x0ED0_0006,
        },
        map,
    }
}

/// The stand-in `409 MapData` for a join to `mission` (the offline flow
/// sends none): the join's mission map kind `map` (`409`'s
/// is the instance type now), district 0, language 0, observing only in
/// [`MOCK_OBSERVED_MISSION`].
pub(crate) fn instance_info(mission: u32, map: u32) -> eden_link::game::MapMessage {
    let mission = u16::try_from(mission).unwrap_or(u16::MAX);
    eden_link::game::MapMessage::InstanceInfo {
        mission,
        map: u8::try_from(map).unwrap_or(u8::MAX),
        district: 0,
        language: 0,
        observer: u8::from(mission == MOCK_OBSERVED_MISSION),
        tail: None,
    }
}

/// Where the mock's answer to `CtoS 177` sends the player: a `421` whose
/// `map_id` the mock sets to the order's mission (`MockGame::with_travel`),
/// an outpost-type instance (mission map kind 0). The map drawn is `map` again,
/// as [`guild_hall`]'s, so the world map, compass and district list follow
/// the new mission on the same ground. Tokens invented; the address is
/// TEST-NET-1 and nothing dials it.
pub(crate) fn travel(map: MapEntry) -> MockRedirect {
    MockRedirect {
        to: GameRedirect {
            map_token: 0x0ED0_0003,
            map_id: 0,
            mission_map: 0,
            territory: 0,
            server: Some(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 5), 9112)),
            player_token: 0x0ED0_0004,
        },
        map,
    }
}

/// The friend feed the account link would carry (`AtoC 10` records, `11`
/// status pushes, a `32` location): an invented roster of
/// plainly fake names and `Guid`s that fills the friends window's groups —
/// present (one online at a map, one away under an alias, one busy), offline,
/// and ignored.
pub(crate) fn friends() -> Vec<eden_client::friends::FriendEvent> {
    use eden_client::friends::FriendEvent as F;
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let guid = |n: u8| [0xE0, 0xDE, 0x4E, n, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, n];
    let mut out = Vec::new();
    // `(friend, character, state, status)`: state 1 friend, 2 ignore.
    let roster: [(&str, &str, u32, u32); 5] = [
        ("Eden Mock Friend", "Eden Mock Friend", 1, 1),
        ("Eden Mock Alias", "Eden Mock Character", 1, 3),
        ("Eden Mock Busy", "Eden Mock Busy", 1, 2),
        ("Eden Mock Offline", "", 1, 0),
        ("Eden Mock Ignored", "", 2, 0),
    ];
    for (n, (friend, character, state, status)) in (1u8..).zip(roster) {
        out.push(F::Data {
            state,
            guid: guid(n),
            friend_name: u(friend),
        });
        if state == 1 {
            out.push(F::Notify {
                status,
                guid: guid(n),
                friend_name: u(friend),
                character_name: u(character),
            });
        }
    }
    // The first one is at the mock guild's hall (any map with a name).
    out.push(F::Location {
        friend_name: u("Eden Mock Friend"),
        mission: u32::from(MOCK_GUILD_HALL),
    });
    out
}

/// The item feed: `324` the player's inventory, `233` the player's stats.
pub(crate) fn items() -> Vec<ItemMessage> {
    use eden_client::agent_stats::notify as n;
    let mut values = [0; STATS];
    if let Some(xp) = values.get_mut(STAT_EXPERIENCE) {
        *xp = level_start(MOCK_LEVEL).saturating_add(MOCK_XP_INTO);
    }
    if let Some(level) = values.get_mut(STAT_LEVEL) {
        *level = MOCK_LEVEL;
    }
    let agent = MOCK_PLAYER_AGENT.0;
    let notify = |id: u32, value: u32, float: bool| ItemMessage::AgentNotify {
        id,
        agent,
        src: 0,
        value,
        float,
    };
    vec![
        // `324`: the player's inventory (kind 0), so the equipment
        // templates have one to name in `133` / `134`.
        ItemMessage::Create {
            inventory: MOCK_INVENTORY,
            kind: eden_client::inventory::PLAYER_INVENTORY_KIND,
        },
        ItemMessage::PlayerStatInit { values },
        // The HUD stat bars' records (`hud::stats`).
        notify(n::MAX_HEALTH, MOCK_HEALTH.0, false),
        notify(n::HEALTH, MOCK_HEALTH.1.to_bits(), true),
        notify(n::HEALTH_RATE, MOCK_HEALTH.2.to_bits(), true),
        notify(n::MAX_ENERGY, MOCK_ENERGY.0, false),
        notify(n::ENERGY, MOCK_ENERGY.1.to_bits(), true),
        notify(n::ENERGY_RATE, MOCK_ENERGY.2.to_bits(), true),
        // `EquipSetActivate`: set 1 active, no weapons (the bar shows).
        ItemMessage::EquipSetActivate {
            inventory: MOCK_INVENTORY,
            set: 0,
        },
        // The player's gold (the inventory is the `324` above), for the
        // guild window's invite box (the gold).
        ItemMessage::Gold {
            inventory: MOCK_INVENTORY,
            account: false,
            add: true,
            amount: MOCK_GOLD,
        },
    ]
}

/// The player's gold: enough for the guild window's invites.
const MOCK_GOLD: u32 = 5000;
