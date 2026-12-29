//! A sealed mission's skill pool (the Codex Arena's), the same for everyone
//! on one day: drawn from the program's class lists with the number the
//! server sends. In such a mission the player equips from the pool, not from
//! the learned skills.
//!
//! The draw, per class: one skill of each short list first, then as many as
//! are missing out of the rest, each taken out of the list it came from. The
//! same generator as the foliage's ([`ClientRandom`]), so a pool is right to the
//! last skill or not at all.

use std::collections::BTreeSet;

use eden_compat::client_random::ClientRandom;
use eden_exedata::idiom::SEALED_PROFESSIONS;
pub use eden_exedata::idiom::SealedLists;

use super::SkillId;

/// In every pool: Resurrection Signet.
const ALWAYS: u32 = 2;

/// The skills of one day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealedDeck(BTreeSet<SkillId>);

impl SealedDeck {
    /// The pool `seed` draws from `lists`; `None` for no seed (0: the server
    /// has not sent one).
    #[must_use]
    pub fn draw(lists: &SealedLists, seed: u32) -> Option<Self> {
        if seed == 0 {
            return None;
        }
        let mut seeds = ClientRandom::new(seed);
        // Each class has one number for its skills and, ten later, one for
        // its elites.
        let normal: [u32; SEALED_PROFESSIONS] = std::array::from_fn(|_| seeds.next_u32());
        let elite: [u32; SEALED_PROFESSIONS] = std::array::from_fn(|_| seeds.next_u32());
        let mut deck = BTreeSet::from([ALWAYS]);
        for (class, (normal, elite)) in lists.classes.iter().zip(normal.into_iter().zip(elite)) {
            let fixed = u32::try_from(class.fixed.len()).unwrap_or(u32::MAX);
            deck.extend(&class.fixed);
            let amount = class.amount.saturating_sub(fixed);
            part(&mut deck, normal, &class.first, &class.skills, amount);
            part(&mut deck, elite, &[], &class.elites, class.elite_amount);
        }
        Some(deck.into_iter().map(SkillId).collect())
    }

    /// Whether `skill` is in the pool. An empty slot is.
    #[must_use]
    pub fn contains(&self, skill: SkillId) -> bool {
        skill.is_none() || self.0.contains(&skill)
    }

    /// The pool, by id.
    pub fn skills(&self) -> impl Iterator<Item = SkillId> + '_ {
        self.0.iter().copied()
    }
}

impl FromIterator<SkillId> for SealedDeck {
    fn from_iter<T: IntoIterator<Item = SkillId>>(skills: T) -> Self {
        Self(skills.into_iter().collect())
    }
}

/// `amount` skills into `deck`: one of each list in `first`, the others out
/// of what those left and `rest`.
fn part(deck: &mut BTreeSet<u32>, seed: u32, first: &[Vec<u32>], rest: &[u32], amount: u32) {
    let mut random = ClientRandom::new(seed);
    let mut pick = |from: &mut Vec<u32>| {
        let at = random
            .next_u32()
            .checked_rem(u32::try_from(from.len()).ok()?)?;
        Some(from.remove(usize::try_from(at).ok()?))
    };
    let mut pool = Vec::new();
    let mut left = amount;
    for list in first {
        let mut list = list.clone();
        deck.extend(pick(&mut list));
        left = left.saturating_sub(1);
        pool.append(&mut list);
    }
    pool.extend(rest);
    for _ in 0..left {
        let Some(skill) = pick(&mut pool) else { break };
        deck.insert(skill);
    }
}

/// The class lists in the game program at `exe`.
///
/// # Errors
///
/// Why the program or its lists did not read.
pub fn lists_from_exe(exe: &std::path::Path) -> Result<SealedLists, String> {
    let program = eden_exedata::program::open(exe).map_err(|e| e.to_string())?;
    eden_exedata::idiom::sealed_lists(program.image()).map_err(|e| e.to_string())
}
