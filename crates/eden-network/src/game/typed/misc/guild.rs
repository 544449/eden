//! Guild-block messages no Eden consumer reads yet, traced as
//! [`super::MiscMessage::Guild`].
//!
//! Assumed: names marked GWCA are its `GW::Guild` / `GuildPlayer` labels.
//! `eden_link::guild` keeps the table these feed (`280`, `281`, `288`, `289`,
//! `294`, `302`, `305`).
//!
//! | Opcode | What it is |
//! |---|---|
//! | 278 | guild `index` joins the alliance; rank 2 clears it first; an unknown guild is logged |
//! | 279 | the guild with `key` leaves the alliance (all of it goes if it is the local guild) |
//! | 280 | the local guild: index, key and rank |
//! | 281 / 305 | no guild (`305` also resets the sequence) |
//! | 285 | the player's rank |
//! | 286 / 290 / 293 / 294 / 304 | GWCA `qualifier_point` / faction / `rank` / level / `rating` |
//! | 287 | a history event `(a, text)` |
//! | 288 / 289 | a guild record `{index, key, name, tag,.., cape,..}` |
//! | 291 / 292 | an invitation added / the one for `(key, c)` removed |
//! | 295 / 296 | a roster member added / the member `name` removed |
//! | 297 / 299 / 300 / 301 → 298 | stage a member update (name / note / last logged / rank); |
//! | | `298` applies it to member `name` |
//! | 302 | the guild's mission (`0x382` when cleared) |
//! | 303 | MOTD (256 units), author (20); a non-empty one goes to chat (channel 10) |
//! | 306 | a response `{a, b}` |
//! | 307 | the sequence = `max(sequence, v)`, or 0 when `v` is 0 |
//! | 308 | the guild updated |
//!
//! Source: GWCA names, as labels only.

use super::super::wire::{Value, text, u};
use super::super::{EncodedText, Reader, TypedError};
use super::ints;
use crate::game::opcode::StocOpcode;

/// A guild key (`0x1005`, 16 bytes; GWCA `GHKey`): the guild's `Guid`.
///
/// `Debug` is redacting: a guild `Guid` is a correlating identifier. Storing it is allowed, never logging
/// it, and these messages are traced with `?` when nothing consumes them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GuildKey([u8; 16]);

impl GuildKey {
    /// Wraps the 16 wire bytes.
    #[must_use]
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The 16 wire bytes. Anything that logs them is the defect.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// All zero: no guild (the guild GUID after `281`/`305`).
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl core::fmt::Debug for GuildKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("[redacted guid]")
    }
}

/// A `GuildTabard` / cape: five bytes, a word, a byte (as `282`'s).
pub type GuildCape = ([u8; 5], u16, u8);

/// Which guild record update `286`/`290`/`293`/`294`/`304` carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GuildStat {
    /// `286 EntryPoints`.
    EntryPoints(u32),
    /// `290 GuildFaction`.
    Faction(u8, u32),
    /// `293 GuildLadderRank`.
    LadderRank(u32),
    /// `294 GuildLevel`.
    Level(u8),
    /// `304 GuildRating`.
    Rating(u32),
}

/// One staged roster update (`297`, `299`, `300`, `301`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MemberUpdate {
    /// `297 MemberUpdateCharName`: the current character name (`wstr[20]`).
    CharName(EncodedText),
    /// `299 MemberUpdateLastActivity`: an unused word, and the
    /// note (`wstr[64]`).
    LastActivity(u32, EncodedText),
    /// `300 MemberUpdateLastLogged`: two words.
    LastLogged([u32; 2]),
    /// `301 MemberUpdateRank`.
    Rank(u8),
}

/// One guild-block message without a consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GuildMisc {
    /// `278 AllianceMemberAdd`.
    AllianceMemberAdd {
        /// The guild index.
        guild: u16,
        /// Its key.
        key: GuildKey,
        /// The rank.
        rank: u8,
        /// The last word (meaning not known).
        value: u32,
    },
    /// `279 AllianceMemberRemove`.
    AllianceMemberRemove {
        /// The guild's key.
        key: GuildKey,
    },
    /// `280 GuildAssign`: the local player's guild.
    Assign {
        /// The guild index.
        guild: u16,
        /// Its key.
        key: GuildKey,
        /// The player's rank in it.
        rank: u8,
    },
    /// `281 GuildAssignNone`: no guild.
    AssignNone,
    /// `285 ClientRankUpdate`.
    ClientRank {
        /// The rank.
        rank: u8,
    },
    /// A guild record value: `286`, `290`, `293`, `294`, `304`.
    Stat {
        /// The guild index.
        guild: u16,
        /// The value.
        stat: GuildStat,
    },
    /// `287 EventAdd`: a guild history event.
    EventAdd {
        /// The first word.
        value: u32,
        /// The coded text (`wstr[64]`).
        text: EncodedText,
    },
    /// `288 GuildDataAlly` / `289 GuildDataFull`: a guild record.
    Data {
        /// The record.
        data: GuildData,
        /// `289`, else `288`.
        full: bool,
    },
    /// `291 InviteAdd`.
    InviteAdd {
        /// The inviting guild's key.
        key: GuildKey,
        /// Its coded name (`wstr[32]`).
        name: EncodedText,
        /// Its coded tag (`wstr[6]`).
        tag: EncodedText,
        /// The coded inviter (`wstr[20]`).
        inviter: EncodedText,
        /// The two words and the byte (meanings not known).
        values: [u32; 2],
        /// The byte (`292` matches on it).
        id: u8,
    },
    /// `292 InviteRemove`.
    InviteRemove {
        /// The guild's key.
        key: GuildKey,
        /// `291`'s byte.
        id: u8,
    },
    /// `295 MemberAdd` (guild block).
    MemberAdd {
        /// The coded names (`wstr[20]` ×3): invited, current (empty: the
        /// invited one), inviter (GWCA's labels).
        names: [EncodedText; 3],
        /// The coded note (`wstr[64]`).
        note: EncodedText,
        /// The four words (the first unused).
        values: [u32; 4],
        /// The last byte.
        byte: u8,
    },
    /// `296 MemberRemove` (guild block).
    MemberRemove {
        /// The coded name (`wstr[20]`).
        name: EncodedText,
    },
    /// `297`, `299`, `300`, `301`: a staged roster update.
    MemberUpdate(MemberUpdate),
    /// `298 MemberUpdateFinalize`: the staged update applied to `name`.
    MemberUpdateFinalize {
        /// The coded name (`wstr[20]`).
        name: EncodedText,
    },
    /// `302 GuildMission`: the guild's mission (`0x382` when none).
    Mission {
        /// The mission id.
        mission: u16,
    },
    /// `303 Motd`.
    Motd {
        /// The coded message (`wstr[256]`).
        text: EncodedText,
        /// The coded author (`wstr[20]`).
        author: EncodedText,
    },
    /// `305 GuildReset`.
    Reset,
    /// `306 Response`.
    Response {
        /// `a`.
        value: u32,
        /// `b`.
        code: u8,
    },
    /// `307 Sequence`.
    Sequence {
        /// The sequence number (0 resets it).
        sequence: u32,
    },
    /// `308 GuildUpdate`.
    Update,
}

/// A `288`/`289` guild record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildData {
    /// The guild index.
    pub guild: u16,
    /// Its key.
    pub key: GuildKey,
    /// The coded name (`wstr[32]`).
    pub name: EncodedText,
    /// The coded tag (`wstr[6]`).
    pub tag: EncodedText,
    /// The bytes before the cape: one in `288`, two in `289`. `[0]` is the
    /// level (`294` updates it); `289`'s `[1]` is the territory id.
    pub head: Vec<u8>,
    /// The cape.
    pub cape: GuildCape,
    /// The integers after it (`288`: `u8, u32, u8`; `289`: `u8, u32 ×4, u8`).
    /// `[0]` is the faction id; the last is a flag set (bits 0 and 1 are kept);
    /// `289`'s four words are the faction points, entry points, rating and
    /// ladder rank, `288`'s one the faction points.
    pub tail: Vec<u32>,
}

impl GuildMisc {
    /// The message `named` is, if it is one of these.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let stat =
            |r: &mut Reader<'_, '_>,
             f: fn(&mut Reader<'_, '_>) -> Result<GuildStat, TypedError>| {
                Ok::<_, TypedError>(Self::Stat {
                    guild: r.u16()?,
                    stat: f(r)?,
                })
            };
        Ok(Some(match named {
            S::AllianceMemberAdd => Self::AllianceMemberAdd {
                guild: r.u16()?,
                key: GuildKey(r.blob()?),
                rank: r.u8()?,
                value: r.u32()?,
            },
            S::AllianceMemberRemove => Self::AllianceMemberRemove {
                key: GuildKey(r.blob()?),
            },
            S::GuildAssign => Self::Assign {
                guild: r.u16()?,
                key: GuildKey(r.blob()?),
                rank: r.u8()?,
            },
            S::GuildAssignNone => Self::AssignNone,
            S::ClientRankUpdate => Self::ClientRank { rank: r.u8()? },
            S::EntryPoints => stat(r, |r| Ok(GuildStat::EntryPoints(r.u32()?)))?,
            S::GuildFaction => stat(r, |r| Ok(GuildStat::Faction(r.u8()?, r.u32()?)))?,
            S::GuildLadderRank => stat(r, |r| Ok(GuildStat::LadderRank(r.u32()?)))?,
            S::GuildLevel => stat(r, |r| Ok(GuildStat::Level(r.u8()?)))?,
            S::GuildRating => stat(r, |r| Ok(GuildStat::Rating(r.u32()?)))?,
            S::EventAdd => Self::EventAdd {
                value: r.u32()?,
                text: EncodedText(r.units()?),
            },
            S::GuildDataAlly | S::GuildDataFull => {
                let full = named == S::GuildDataFull;
                let guild = r.u16()?;
                let key = GuildKey(r.blob()?);
                let name = EncodedText(r.units()?);
                let tag = EncodedText(r.units()?);
                let head = if full {
                    vec![r.u8()?, r.u8()?]
                } else {
                    vec![r.u8()?]
                };
                let cape = cape(r)?;
                let tail = if full {
                    ints::<6>(r)?.to_vec()
                } else {
                    ints::<3>(r)?.to_vec()
                };
                Self::Data {
                    data: GuildData {
                        guild,
                        key,
                        name,
                        tag,
                        head,
                        cape,
                        tail,
                    },
                    full,
                }
            }
            S::InviteAdd => Self::InviteAdd {
                key: GuildKey(r.blob()?),
                name: EncodedText(r.units()?),
                tag: EncodedText(r.units()?),
                inviter: EncodedText(r.units()?),
                values: ints(r)?,
                id: r.u8()?,
            },
            S::InviteRemove => Self::InviteRemove {
                key: GuildKey(r.blob()?),
                id: r.u8()?,
            },
            S::GuildMemberAdd => Self::MemberAdd {
                names: [
                    EncodedText(r.units()?),
                    EncodedText(r.units()?),
                    EncodedText(r.units()?),
                ],
                note: EncodedText(r.units()?),
                values: ints(r)?,
                byte: r.u8()?,
            },
            S::GuildMemberRemove => Self::MemberRemove {
                name: EncodedText(r.units()?),
            },
            S::MemberUpdateCharName => {
                Self::MemberUpdate(MemberUpdate::CharName(EncodedText(r.units()?)))
            }
            S::MemberUpdateLastActivity => Self::MemberUpdate(MemberUpdate::LastActivity(
                r.u32()?,
                EncodedText(r.units()?),
            )),
            S::MemberUpdateLastLogged => Self::MemberUpdate(MemberUpdate::LastLogged(ints(r)?)),
            S::MemberUpdateRank => Self::MemberUpdate(MemberUpdate::Rank(r.u8()?)),
            S::MemberUpdateFinalize => Self::MemberUpdateFinalize {
                name: EncodedText(r.units()?),
            },
            S::GuildMission => Self::Mission { mission: r.u16()? },
            S::Motd => Self::Motd {
                text: EncodedText(r.units()?),
                author: EncodedText(r.units()?),
            },
            S::GuildReset => Self::Reset,
            S::Response => Self::Response {
                value: r.u32()?,
                code: r.u8()?,
            },
            S::Sequence => Self::Sequence { sequence: r.u32()? },
            S::GuildUpdate => Self::Update,
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order.
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let key = |k: &GuildKey| Value::Blob(k.0.to_vec());
        match self {
            Self::AllianceMemberAdd {
                guild,
                key: k,
                rank,
                value,
            } => (
                S::AllianceMemberAdd,
                vec![u(*guild), key(k), u(*rank), u(*value)],
            ),
            Self::AllianceMemberRemove { key: k } => (S::AllianceMemberRemove, vec![key(k)]),
            Self::Assign {
                guild,
                key: k,
                rank,
            } => (S::GuildAssign, vec![u(*guild), key(k), u(*rank)]),
            Self::AssignNone => (S::GuildAssignNone, vec![]),
            Self::ClientRank { rank } => (S::ClientRankUpdate, vec![u(*rank)]),
            Self::Stat { guild, stat } => {
                let (op, v) = match *stat {
                    GuildStat::EntryPoints(p) => (S::EntryPoints, vec![u(p)]),
                    GuildStat::Faction(f, p) => (S::GuildFaction, vec![u(f), u(p)]),
                    GuildStat::LadderRank(x) => (S::GuildLadderRank, vec![u(x)]),
                    GuildStat::Level(x) => (S::GuildLevel, vec![u(x)]),
                    GuildStat::Rating(x) => (S::GuildRating, vec![u(x)]),
                };
                let mut all = vec![u(*guild)];
                all.extend(v);
                (op, all)
            }
            Self::EventAdd { value, text: t } => (S::EventAdd, vec![u(*value), text(&t.0)]),
            Self::Data { data: d, full } => {
                let mut v = vec![u(d.guild), key(&d.key), text(&d.name.0), text(&d.tag.0)];
                v.extend(d.head.iter().map(|&b| u(b)));
                let (five, word, byte) = d.cape;
                v.extend(five.iter().map(|&b| u(b)));
                v.extend([u(word), u(byte)]);
                v.extend(d.tail.iter().map(|&w| u(w)));
                (
                    if *full {
                        S::GuildDataFull
                    } else {
                        S::GuildDataAlly
                    },
                    v,
                )
            }
            Self::InviteAdd {
                key: k,
                name,
                tag,
                inviter,
                values: [a, b],
                id,
            } => (
                S::InviteAdd,
                vec![
                    key(k),
                    text(&name.0),
                    text(&tag.0),
                    text(&inviter.0),
                    u(*a),
                    u(*b),
                    u(*id),
                ],
            ),
            Self::InviteRemove { key: k, id } => (S::InviteRemove, vec![key(k), u(*id)]),
            Self::MemberAdd {
                names,
                note,
                values,
                byte,
            } => {
                let mut v: Vec<Value> = names.iter().map(|n| text(&n.0)).collect();
                v.push(text(&note.0));
                v.extend(values.iter().map(|&w| u(w)));
                v.push(u(*byte));
                (S::GuildMemberAdd, v)
            }
            Self::MemberRemove { name } => (S::GuildMemberRemove, vec![text(&name.0)]),
            Self::MemberUpdate(update) => match update {
                MemberUpdate::CharName(n) => (S::MemberUpdateCharName, vec![text(&n.0)]),
                MemberUpdate::LastActivity(w, n) => {
                    (S::MemberUpdateLastActivity, vec![u(*w), text(&n.0)])
                }
                MemberUpdate::LastLogged([a, b]) => (S::MemberUpdateLastLogged, vec![u(*a), u(*b)]),
                MemberUpdate::Rank(rank) => (S::MemberUpdateRank, vec![u(*rank)]),
            },
            Self::MemberUpdateFinalize { name } => (S::MemberUpdateFinalize, vec![text(&name.0)]),
            Self::Mission { mission } => (S::GuildMission, vec![u(*mission)]),
            Self::Motd { text: t, author } => (S::Motd, vec![text(&t.0), text(&author.0)]),
            Self::Reset => (S::GuildReset, vec![]),
            Self::Response { value, code } => (S::Response, vec![u(*value), u(*code)]),
            Self::Sequence { sequence } => (S::Sequence, vec![u(*sequence)]),
            Self::Update => (S::GuildUpdate, vec![]),
        }
    }
}

/// A cape: five bytes, a word, a byte.
fn cape(r: &mut Reader<'_, '_>) -> Result<GuildCape, TypedError> {
    Ok((
        [r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?],
        r.u16()?,
        r.u8()?,
    ))
}
