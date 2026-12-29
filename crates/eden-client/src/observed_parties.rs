//! The observer's parties HUD: the team-party table it names the parties by, the team
//! order sent to it, and its panel count.
//!
//! | Here | What it is |
//! |---|---|
//! | [`TeamPartyTable`] | the parties by team (`429`, `428`, `430`) |
//! | [`TeamPartyTable::header`] | a panel's title |
//! | [`hud_teams`] | the teams by interest, worked out every [`UPDATE_MS`] |
//! | [`panel_count`], [`native_width`] | how many panels show, and the width they ask for |
//!
//! Eden's divergences: a team's second party (`Get(token, 1)`) is the one
//! created after its first (assumed); the scored agents are the characters Eden
//! draws (assumed); the viewpoint marker as a focus is not built.

use std::collections::BTreeMap;

use crate::guild_window::{Arg, coded};
use crate::tabard::GuildTabard;

/// `428` named the party.
pub const FLAG_ACCOUNT: u32 = 0x1;
/// The guild flag: `430` named the party.
pub const FLAG_GUILD: u32 = 0x2;

/// The account party's name template (the encoding `(8, 7 literal)`).
pub const ACCOUNT_NAME: u32 = 8;
/// A guild party's name, the encoding `(0xa5e, 7 name, 8 tag)`.
pub const GUILD_NAME: u32 = 0xa5e;
/// A ranked name, the encoding `(0xa5f, 1 rank, 10 name)`.
pub const RANKED_NAME: u32 = 0xa5f;
/// Any other party's name, the encoding `(0xa60, 7 name)`.
pub const BASE_NAME: u32 = 0xa60;

/// The teams are ordered again every 5 s (`0x1388`).
pub const UPDATE_MS: u64 = 5_000;
/// The viewpoint agent's or the manual target's score.
pub const SCORE_FOCUS: f32 = 100.0;
/// Within 1250 units of the focus (`1.5625e6` squared).
pub const NEAR_SQ: f32 = 1_562_500.0;
/// Within 2000 units (`4e6` squared).
pub const MID_SQ: f32 = 4_000_000.0;
/// The three distance scores.
pub const SCORE_NEAR: f32 = 1.0;
/// Between [`NEAR_SQ`] and [`MID_SQ`].
pub const SCORE_MID: f32 = 0.5;
/// Farther.
pub const SCORE_FAR: f32 = 0.25;

/// One panel per 220 units of the HUD's width.
pub const PANEL_WIDTH: f32 = 220.0;
/// Each panel asks for 280.
pub const NATIVE_PANEL_WIDTH: f32 = 280.0;
/// The gap between panels.
pub const PANEL_GAP: f32 = 4.0;

/// One team-party message, as the composition root copies it off the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamPartyUpdate {
    /// `429 TeamPartyBase`: a new party.
    Create {
        /// The party id.
        party: u32,
        /// The team token.
        token: u32,
        /// [`FLAG_ACCOUNT`] / [`FLAG_GUILD`].
        flags: u32,
        /// The colour id (the party colour; 0 none).
        colour: u32,
        /// The literal name (20 units).
        name: Vec<u16>,
    },
    /// `428 TeamPartyAccount`.
    Account {
        /// The party id.
        party: u32,
        /// The rank (0 none).
        rank: u32,
        /// The literal name.
        name: Vec<u16>,
    },
    /// `430 TeamPartyGuild`.
    Guild {
        /// The party id.
        party: u32,
        /// The rank (0 none).
        rank: u32,
        /// The guild's name.
        name: Vec<u16>,
        /// Its tag.
        tag: Vec<u16>,
        /// Its cape (the party tabard).
        tabard: GuildTabard,
    },
}

/// One party's record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TeamParty {
    token: u32,
    flags: u32,
    colour: u32,
    name: Vec<u16>,
    account: Option<(u32, Vec<u16>)>,
    guild: Option<(u32, Vec<u16>, Vec<u16>)>,
    tabard: Option<GuildTabard>,
    /// Creation order, for [`TeamPartyTable::party_of`].
    order: u64,
}

/// The instance's parties by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamPartyTable {
    parties: BTreeMap<u32, TeamParty>,
    created: u64,
}

impl TeamPartyTable {
    /// Takes one message; an account or guild record for a party not
    /// created is dropped (the client asserts on it).
    pub fn apply(&mut self, update: TeamPartyUpdate) {
        match update {
            TeamPartyUpdate::Create {
                party,
                token,
                flags,
                colour,
                name,
            } => {
                self.created = self.created.saturating_add(1);
                self.parties.insert(
                    party,
                    TeamParty {
                        token,
                        flags,
                        colour,
                        name,
                        order: self.created,
                        ..TeamParty::default()
                    },
                );
            }
            TeamPartyUpdate::Account { party, rank, name } => {
                if let Some(p) = self.parties.get_mut(&party) {
                    p.account = Some((rank, name));
                }
            }
            TeamPartyUpdate::Guild {
                party,
                rank,
                name,
                tag,
                tabard,
            } => {
                if let Some(p) = self.parties.get_mut(&party) {
                    p.guild = Some((rank, name, tag));
                    p.tabard = Some(tabard);
                }
            }
        }
    }

    /// A new instance.
    pub fn clear(&mut self) {
        self.parties.clear();
    }

    /// The team's `index`th party.
    pub fn party_of(&self, token: u32, index: usize) -> Option<u32> {
        let mut team: Vec<(u64, u32)> = self
            .parties
            .iter()
            .filter(|(_, p)| p.token == token)
            .map(|(&id, p)| (p.order, id))
            .collect();
        team.sort_unstable();
        team.get(index).map(|&(_, id)| id)
    }

    /// The team's parties, first to last ([`Self::party_of`]'s order).
    pub fn parties_of(&self, token: u32) -> Vec<u32> {
        (0..)
            .map_while(|i| self.party_of(token, i))
            .collect::<Vec<_>>()
    }

    /// The party's colour: its `429` colour, 0 for none or an unknown party.
    #[must_use]
    pub fn colour(&self, party: u32) -> u32 {
        self.parties.get(&party).map_or(0, |p| p.colour)
    }

    /// The party's cape: its `430` cape, `None` before one (assumed: the guild record's).
    #[must_use]
    pub fn tabard(&self, party: u32) -> Option<GuildTabard> {
        self.parties.get(&party).and_then(|p| p.tabard)
    }

    /// The party's guild `(name, tag)` from `430`, when its
    /// record is a guild's (`FLAG_GUILD`); `None` otherwise.
    pub fn guild(&self, party: u32) -> Option<(&[u16], &[u16])> {
        let p = self.parties.get(&party)?;
        if p.flags & FLAG_GUILD == 0 {
            return None;
        }
        p.guild
            .as_ref()
            .map(|(_, name, tag)| (name.as_slice(), tag.as_slice()))
    }

    /// The party's header text: the account's or
    /// guild's name, else the party's, ranked `#n` when the record has a
    /// rank; `None` for a party the table does not hold.
    pub fn header(&self, party: u32) -> Option<Vec<u16>> {
        let p = self.parties.get(&party)?;
        let (name, rank) = if p.flags & FLAG_ACCOUNT != 0 {
            let (rank, name) = p.account.as_ref()?;
            (coded(ACCOUNT_NAME, &[(7, Arg::Literal(name))])?, *rank)
        } else if p.flags & FLAG_GUILD != 0 {
            let (rank, name, tag) = p.guild.as_ref()?;
            let args = [(7, Arg::Literal(name)), (8, Arg::Literal(tag))];
            (coded(GUILD_NAME, &args)?, *rank)
        } else {
            (coded(BASE_NAME, &[(7, Arg::Literal(&p.name))])?, 0)
        };
        if rank == 0 {
            return Some(name);
        }
        coded(RANKED_NAME, &[(1, Arg::Num(rank)), (10, Arg::Coded(&name))])
    }
}

/// One agent [`hud_teams`] scores.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScoredAgent {
    /// The agent.
    pub agent: u32,
    /// Its team token (0 none).
    pub token: u32,
    /// Its position.
    pub position: [f32; 2],
}

/// What [`hud_teams`] reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudInputs<'a> {
    /// The players' agents' team tokens (the table's teams: every valid
    /// player agent with a token).
    pub player_tokens: &'a [u32],
    /// The agents scored.
    pub agents: &'a [ScoredAgent],
    /// The observer's viewpoint agent and its position.
    pub viewpoint: Option<(u32, [f32; 2])>,
    /// The manual target.
    pub manual: Option<u32>,
}

/// The teams, most interesting first. Each scored agent adds to its team: [`SCORE_FOCUS`] for the
/// viewpoint agent or the manual target, else by its squared distance from the viewpoint
/// ([`NEAR_SQ`], [`MID_SQ`]). Equal scores keep the token order (assumed: the client's sort is not
/// stable).
pub fn hud_teams(inputs: &HudInputs<'_>) -> Vec<u32> {
    let mut teams: BTreeMap<u32, f32> = inputs
        .player_tokens
        .iter()
        .filter(|&&t| t != 0)
        .map(|&t| (t, 0.0))
        .collect();
    let (viewpoint, focus) = inputs
        .viewpoint
        .map_or((None, [0.0, 0.0]), |(a, p)| (Some(a), p));
    for a in inputs.agents {
        let Some(score) = teams.get_mut(&a.token) else {
            continue;
        };
        *score += if Some(a.agent) == viewpoint || Some(a.agent) == inputs.manual {
            SCORE_FOCUS
        } else {
            let [dx, dy] = [a.position[0] - focus[0], a.position[1] - focus[1]];
            let d = dx * dx + dy * dy;
            if d <= NEAR_SQ {
                SCORE_NEAR
            } else if d <= MID_SQ {
                SCORE_MID
            } else {
                SCORE_FAR
            }
        };
    }
    let mut order: Vec<(u32, f32)> = teams.into_iter().collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    order.into_iter().map(|(t, _)| t).collect()
}

/// The panels shown, `min(ceil(width / 220), parties)`.
pub fn panel_count(width: f32, parties: usize) -> usize {
    let fit = (width / PANEL_WIDTH).ceil();
    if fit.is_nan() || fit <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive panel count, saturating"
    )]
    let fit = fit as usize;
    fit.min(parties)
}

/// The width the HUD asks for: `min(available, parties × 280)`.
pub fn native_width(available: f32, parties: usize) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a handful of parties")]
    let wanted = parties as f32 * NATIVE_PANEL_WIDTH;
    available.min(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0x11;
    const BLUE: u32 = 0x22;

    fn create(party: u32, token: u32, flags: u32) -> TeamPartyUpdate {
        TeamPartyUpdate::Create {
            party,
            token,
            flags,
            colour: 0,
            name: "Base".encode_utf16().collect(),
        }
    }

    /// `429`'s colour, `430`'s cape; an unknown party has neither.
    #[test]
    fn a_party_keeps_its_colour_and_cape() {
        let mut t = TeamPartyTable::default();
        t.apply(TeamPartyUpdate::Create {
            party: 4,
            token: RED,
            flags: FLAG_GUILD,
            colour: 3,
            name: Vec::new(),
        });
        assert_eq!((t.colour(4), t.tabard(4)), (3, None));
        let cape = GuildTabard {
            emblem: 40,
            ..GuildTabard::default()
        };
        t.apply(TeamPartyUpdate::Guild {
            party: 4,
            rank: 0,
            name: Vec::new(),
            tag: Vec::new(),
            tabard: cape,
        });
        assert_eq!(t.tabard(4), Some(cape));
        assert_eq!((t.colour(9), t.tabard(9)), (0, None));
    }

    /// A team's parties by index; an unknown token or index is none.
    #[test]
    fn a_team_names_its_parties_in_order() {
        let mut t = TeamPartyTable::default();
        t.apply(create(7, RED, 0));
        t.apply(create(3, RED, 0));
        t.apply(create(5, BLUE, 0));
        assert_eq!(t.party_of(RED, 0), Some(7));
        assert_eq!(t.party_of(RED, 1), Some(3));
        assert_eq!(t.parties_of(RED), [7, 3]);
        assert_eq!(t.party_of(BLUE, 1), None);
        assert_eq!(t.party_of(0x33, 0), None);
    }

    /// The header: base `0xa60`, account `8`, guild `0xa5e`, a rank wraps it
    /// in `0xa5f`; a flag without its record is none.
    #[test]
    fn the_header_follows_the_flags_and_the_rank() {
        let lit = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut t = TeamPartyTable::default();
        t.apply(create(1, RED, 0));
        t.apply(create(2, RED, FLAG_ACCOUNT));
        t.apply(create(3, BLUE, FLAG_GUILD));
        assert_eq!(
            t.header(1),
            coded(BASE_NAME, &[(7, Arg::Literal(&lit("Base")))])
        );
        assert_eq!(t.header(2), None, "no account record yet");
        t.apply(TeamPartyUpdate::Account {
            party: 2,
            rank: 0,
            name: lit("Acct"),
        });
        assert_eq!(
            t.header(2),
            coded(ACCOUNT_NAME, &[(7, Arg::Literal(&lit("Acct")))])
        );
        t.apply(TeamPartyUpdate::Guild {
            party: 3,
            rank: 12,
            name: lit("Guild"),
            tag: lit("TAG"),
            tabard: GuildTabard::default(),
        });
        let guild = coded(
            GUILD_NAME,
            &[
                (7, Arg::Literal(&lit("Guild"))),
                (8, Arg::Literal(&lit("TAG"))),
            ],
        )
        .expect("valid");
        assert_eq!(
            t.header(3),
            coded(RANKED_NAME, &[(1, Arg::Num(12)), (10, Arg::Coded(&guild))])
        );
        assert_eq!(t.header(9), None);
    }

    /// The viewpoint's team first (+100), then by agents near the focus; a token no player holds is
    /// not a team.
    #[test]
    fn teams_order_by_interest() {
        let agent = |agent, token, x| ScoredAgent {
            agent,
            token,
            position: [x, 0.0],
        };
        let agents = [
            agent(1, RED, 3_000.0),
            agent(2, BLUE, 100.0),
            agent(3, BLUE, 200.0),
            agent(4, 0x33, 0.0),
        ];
        let mut inputs = HudInputs {
            player_tokens: &[RED, BLUE, 0],
            agents: &agents,
            viewpoint: None,
            manual: None,
        };
        assert_eq!(hud_teams(&inputs), [BLUE, RED], "two near beat one far");
        inputs.viewpoint = Some((1, [3_000.0, 0.0]));
        assert_eq!(hud_teams(&inputs), [RED, BLUE], "the viewpoint's team");
        inputs.viewpoint = None;
        inputs.manual = Some(1);
        assert_eq!(hud_teams(&inputs), [RED, BLUE], "the manual target's");
    }

    /// The bands: 1 within 1250, 0.5 within 2000, 0.25 beyond (BLUE holds
    /// `blue` from two agents; a tie keeps the token order, RED first).
    #[test]
    fn the_distance_bands() {
        let order = |x: f32, blue: [f32; 2]| {
            let at = |agent, token, x| ScoredAgent {
                agent,
                token,
                position: [x, 0.0],
            };
            let agents = [at(1, RED, x), at(2, BLUE, blue[0]), at(3, BLUE, blue[1])];
            hud_teams(&HudInputs {
                player_tokens: &[RED, BLUE],
                agents: &agents,
                viewpoint: Some((99, [0.0, 0.0])),
                manual: None,
            })
        };
        // BLUE 0.5 + 0.25 = 0.75.
        assert_eq!(order(1_250.0, [2_000.0, 5_000.0]), [RED, BLUE], "1 > 0.75");
        assert_eq!(
            order(1_251.0, [2_000.0, 5_000.0]),
            [BLUE, RED],
            "0.5 < 0.75"
        );
        // BLUE 0.25 + 0.25 = 0.5.
        assert_eq!(order(2_000.0, [5_000.0, 6_000.0]), [RED, BLUE], "0.5 ties");
        assert_eq!(
            order(2_001.0, [5_000.0, 6_000.0]),
            [BLUE, RED],
            "0.25 < 0.5"
        );
    }

    /// `ceil(width / 220)` panels, at most one per party; 280 each natively.
    #[test]
    fn the_panel_count_and_width() {
        assert_eq!(panel_count(400.0, 4), 2);
        assert_eq!(panel_count(441.0, 4), 3);
        assert_eq!(panel_count(400.0, 1), 1);
        assert_eq!(panel_count(0.0, 3), 0);
        assert!((native_width(1_000.0, 2) - 560.0).abs() < f32::EPSILON);
        assert!((native_width(400.0, 2) - 400.0).abs() < f32::EPSILON);
    }
}
