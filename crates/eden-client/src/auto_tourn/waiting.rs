//! The clock of a party that waits in a tournament: until the registration
//! ends, until its match starts, or until the round is over.
//!
//! The server sends no clock for it. The client goes through the tournaments
//! the party takes part in and shows the one that ends first, only where such
//! a tournament is played from: a guild's in the guild hall, a player's on the
//! hero battles' map.

use super::{Participation, TournBook, TournEntry};
use crate::guild_window::{Arg, coded};

/// The map types a guild's and a player's tournament are entered from.
const GUILD_HALL: u32 = 4;
const HERO_BATTLES: u32 = 15;
/// [`TournEntry::kind`]: players, guilds.
const KIND_PLAYERS: u32 = 0;
const KIND_GUILDS: u32 = 1;
/// The participation states with a clock, one bit each.
const CLOCK_STATES: u32 = 0x1fd2;
/// The participation state with a name to show: the next match is known.
const PART_PAIRED: u8 = 1;

/// [`TournEntry::state`]: registration, a match to come, a round running.
const STATE_REGISTRATION: u32 = 1;
const STATE_MATCH: u32 = 2;
const STATE_ROUND: u32 = 3;

/// The clock's texts.
const REGISTRATION: u32 = 0xe9ec;
const PAIRED: u32 = 0xf64d;
const TO_ENTER: u32 = 0xf156;
const ENTERED: u32 = 0xe9ed;
const ROUND: u32 = 0xe9fd;

/// What the clock depends on besides the tournaments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaitFacts {
    /// The map's type.
    pub map_type: Option<u32>,
    /// The party enters a tournament.
    pub entering: bool,
    /// The party waits to go somewhere, and the player leads it.
    pub may_cancel: bool,
}

/// The clock to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// The tournament.
    pub id: u32,
    /// The label, coded.
    pub text: Vec<u16>,
    /// The seconds left.
    pub seconds: u32,
    /// It has a button that enters the match.
    pub enter: bool,
    /// It has a Cancel button.
    pub cancel: bool,
}

impl TournBook {
    /// The clock of the tournament the party takes part in that ends first;
    /// at [`Self::set_now`]'s time.
    #[must_use]
    pub fn waiting(&self, facts: &WaitFacts) -> Option<Waiting> {
        let map = facts
            .map_type
            .filter(|t| [GUILD_HALL, HERO_BATTLES].contains(t))?;
        let mut first: Option<Waiting> = None;
        for (id, part) in &self.taking_part {
            let Some(entry) = self.catalog.get(id) else {
                continue;
            };
            let elsewhere = match entry.kind() {
                KIND_GUILDS => map != GUILD_HALL,
                KIND_PLAYERS => map != HERO_BATTLES,
                _ => false,
            };
            let clocked = 1_u32
                .checked_shl(u32::from(part.state))
                .is_some_and(|bit| bit & CLOCK_STATES != 0);
            let seconds = self.seconds_left(entry);
            if elsewhere || !clocked || first.as_ref().is_some_and(|f| f.seconds <= seconds) {
                continue;
            }
            if let Some(w) = entry.wait(part, facts, seconds) {
                first = Some(w);
            }
        }
        first
    }

    /// What is left until the tournament's next change. The record has the
    /// server's time then and now; Eden's clock counts from its arrival.
    fn seconds_left(&self, entry: &TournEntry) -> u32 {
        let since = self
            .heard
            .get(&entry.id)
            .map_or(0, |&at| self.now_ms.saturating_sub(at))
            .checked_div(1000)
            .unwrap_or(0);
        entry
            .until_change()
            .saturating_sub(u32::try_from(since).unwrap_or(u32::MAX))
    }
}

impl TournEntry {
    /// The seconds until its next change, as of the record: the change's time
    /// (`values[6]`) less the server's now (`values[3]`).
    const fn until_change(&self) -> u32 {
        self.values[6].saturating_sub(self.values[3])
    }

    /// The clock's label and buttons; `None` for a state without one.
    fn wait(&self, part: &Participation, facts: &WaitFacts, seconds: u32) -> Option<Waiting> {
        let name = (10, Arg::Table(self.name_id()));
        let (round, rounds) = self.round();
        let numbers = [(1, Arg::Num(round)), (2, Arg::Num(rounds))];
        let round = self.round_units();
        let round = round.iter().map(|r| (12, Arg::Coded(r)));
        let (mut enter, mut cancel) = (false, false);
        let text = match self.state() {
            STATE_REGISTRATION => coded(REGISTRATION, &[name]),
            STATE_MATCH => {
                let template = if part.state == PART_PAIRED {
                    PAIRED
                } else if facts.entering {
                    cancel = facts.may_cancel;
                    ENTERED
                } else {
                    enter = true;
                    TO_ENTER
                };
                let mut args = numbers.to_vec();
                args.extend([name, (8, Arg::Literal(&part.name))]);
                args.extend(round);
                coded(template, &args)
            }
            STATE_ROUND => {
                let mut args = vec![name];
                args.extend(round);
                args.extend(numbers);
                coded(ROUND, &args)
            }
            _ => None,
        }?;
        Some(Waiting {
            id: self.id,
            text,
            seconds,
            enter,
            cancel,
        })
    }
}

#[cfg(test)]
mod tests;
