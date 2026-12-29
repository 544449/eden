//! The teams' score history, the Score Chart's data.
//!
//! | Here | What it does |
//! |---|---|
//! | [`ScoreKeeper::on_data`] | `191`: the words appended to a pending buffer |
//! | [`ScoreKeeper::on_team_init`] | `193 {slices, mask}`: every team cleared; each team of `mask` (bit = team) gets `slices` samples of 3 words from the buffer; the slice count set; the buffer freed |
//! | [`ScoreKeeper::on_team_update`] | `194 {slice, mask}`: each team of `mask` grows (zero-filled) to `slice + 1` and takes 3 words at `slice`; the count becomes `slice + 1`; the buffer emptied |
//! | [`ScoreKeeper::teams`] | The next team with any samples, 0 for none |
//! | [`ScoreKeeper::history`] | One word of every sample |
//!
//! Eden's rule: a message whose buffer does not hold exactly 3 words per team
//! changes nothing.
//!
//! **Bounds (Eden's):** at most [`MAX_PENDING`] buffered words (4 MiB) and
//! [`MAX_SLICES`] samples per team, so a hostile `slices` / `slice` cannot
//! make the keeper allocate more than `32 × MAX_SLICES × 12` bytes (24 MiB)
//! for the history.

/// The words one sample holds (12 bytes).
pub const SAMPLE_WORDS: usize = 3;
/// One team's sample at one time slice.
pub type Sample = [u32; SAMPLE_WORDS];
/// The teams a `u32` mask can name.
pub const MAX_TEAMS: usize = 32;
/// Eden's bound on the pending buffer, words (a `191` carries at most 64; a
/// team-init's history arrives as many `191`s).
pub const MAX_PENDING: usize = 1 << 20;
/// Eden's bound on a team's samples (2 s each: over 36 hours).
pub const MAX_SLICES: u32 = 1 << 16;

/// What a keeper change tells the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreChange {
    /// The teams were set again (the history's init series).
    Init,
    /// A slice was added.
    Update {
        /// The slice count after it.
        slices: u32,
    },
}

/// The keeper.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScoreKeeper {
    pending: Vec<u32>,
    /// By team index: its samples.
    teams: Vec<Vec<Sample>>,
    /// The time slice count.
    slices: u32,
}

/// The team indices of `mask`, low bit first.
fn mask_teams(mask: u32) -> impl Iterator<Item = usize> {
    (0..MAX_TEAMS).filter(move |&t| mask >> t & 1 != 0)
}

impl ScoreKeeper {
    /// Team `team`'s samples, the table grown to hold it.
    fn team_mut(&mut self, team: usize) -> Option<&mut Vec<[u32; SAMPLE_WORDS]>> {
        if self.teams.len() <= team {
            self.teams.resize_with(team.checked_add(1)?, Vec::new);
        }
        self.teams.get_mut(team)
    }

    /// `191 ScoreData`: appends `words`. Past [`MAX_PENDING`] the message is
    /// dropped (Eden's bound).
    pub fn on_data(&mut self, words: &[u32]) {
        if self.pending.len().saturating_add(words.len()) <= MAX_PENDING {
            self.pending.extend_from_slice(words);
        }
    }

    /// The words `mask`'s teams take for `slices` samples each, if the
    /// buffer holds exactly that many.
    fn take_exact(&mut self, slices: u32, mask: u32) -> Option<Vec<u32>> {
        let teams = mask_teams(mask).count();
        let need = usize::try_from(slices)
            .ok()?
            .checked_mul(SAMPLE_WORDS)?
            .checked_mul(teams)?;
        let words = std::mem::take(&mut self.pending);
        (words.len() == need).then_some(words)
    }

    /// `193 ScoreTeamInit {slices, mask}`. `None` (nothing changed but the
    /// buffer, which is freed) for a buffer of the wrong size or past
    /// [`MAX_SLICES`].
    pub fn on_team_init(&mut self, slices: u32, mask: u32) -> Option<ScoreChange> {
        if slices > MAX_SLICES {
            self.pending.clear();
            return None;
        }
        let words = self.take_exact(slices, mask)?;
        self.teams.clear();
        let mut chunks = words.as_chunks::<SAMPLE_WORDS>().0.iter();
        for team in mask_teams(mask) {
            let samples = chunks
                .by_ref()
                .take(usize::try_from(slices).unwrap_or(0))
                .copied()
                .collect();
            if let Some(slot) = self.team_mut(team) {
                *slot = samples;
            }
        }
        self.slices = slices;
        Some(ScoreChange::Init)
    }

    /// `194 ScoreTeamUpdate {slice, mask}`. `None` (the buffer emptied) for
    /// a buffer of the wrong size or a slice past [`MAX_SLICES`].
    pub fn on_team_update(&mut self, slice: u32, mask: u32) -> Option<ScoreChange> {
        if slice >= MAX_SLICES {
            self.pending.clear();
            return None;
        }
        let words = self.take_exact(1, mask)?;
        let at = usize::try_from(slice).ok()?;
        for (team, c) in mask_teams(mask).zip(words.as_chunks::<SAMPLE_WORDS>().0) {
            let Some(samples) = self.team_mut(team) else {
                continue;
            };
            if samples.len() <= at {
                samples.resize(at.saturating_add(1), [0; SAMPLE_WORDS]);
            }
            if let Some(sample) = samples.get_mut(at) {
                *sample = *c;
            }
        }
        if slice != self.slices {
            // Expected: the next slice.
            tracing::debug!(slice, count = self.slices, "194: slice out of order");
        }
        self.slices = slice.saturating_add(1);
        Some(ScoreChange::Update {
            slices: self.slices,
        })
    }

    /// The teams with samples, in index order. Team 0 ends the walk (it reads
    /// as "none").
    pub fn teams(&self) -> Vec<u32> {
        self.teams
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map_while(|(t, _)| u32::try_from(t).ok().filter(|&t| t != 0))
            .collect()
    }

    /// Whether any team has samples.
    pub fn any_team(&self) -> bool {
        !self.teams().is_empty()
    }

    /// Word `field` of every sample of `team` (empty for an unknown team or
    /// field).
    pub fn history(&self, team: u32, field: usize) -> Vec<u32> {
        usize::try_from(team)
            .ok()
            .and_then(|t| self.teams.get(t))
            .map_or_else(Vec::new, |s| {
                s.iter().filter_map(|w| w.get(field).copied()).collect()
            })
    }

    /// The time slice count.
    pub const fn slices(&self) -> u32 {
        self.slices
    }

    /// A new instance: everything forgotten (Assumed: the client does the same
    /// at a join).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SLICES, ScoreChange, ScoreKeeper};

    /// `191 {6: 0xff, 0xdb, 0, 0xff, 0xdb, 0}` then `194 {95, 6}` (teams 1 and
    /// 2).
    #[test]
    fn an_update_takes_three_words_per_team() {
        let mut k = ScoreKeeper::default();
        assert_eq!(k.on_team_init(95, 0), Some(ScoreChange::Init));
        k.on_data(&[0xff, 0xdb, 0, 0xf4, 0xdb, 0]);
        assert_eq!(
            k.on_team_update(95, 6),
            Some(ScoreChange::Update { slices: 96 })
        );
        assert_eq!(k.teams(), [1, 2]);
        let h = k.history(2, 0);
        assert_eq!(h.len(), 96, "zero-filled up to the slice");
        assert_eq!(h[95], 0xf4);
        assert_eq!(k.history(1, 1)[95], 0xdb);
        assert!(k.any_team());
    }

    /// An init sets every team's history and replaces the old teams.
    #[test]
    fn an_init_replaces_the_history() {
        let mut k = ScoreKeeper::default();
        k.on_data(&[1, 0, 0, 2, 0, 0, 3, 0, 0, 4, 0, 0]);
        assert_eq!(k.on_team_init(2, 0b1010), Some(ScoreChange::Init));
        assert_eq!(k.teams(), [1, 3]);
        assert_eq!(k.history(1, 0), [1, 2]);
        assert_eq!(k.history(3, 0), [3, 4]);
        assert_eq!(k.slices(), 2);
    }

    /// Malformed: a buffer of the wrong size, a huge slice, a bad field.
    #[test]
    fn malformed_messages_change_nothing() {
        let mut k = ScoreKeeper::default();
        k.on_data(&[1, 2]);
        assert_eq!(k.on_team_update(0, 1), None, "two words for one team");
        assert_eq!(k.on_team_update(MAX_SLICES, 1), None, "past the bound");
        k.on_data(&[1, 2, 3]);
        assert_eq!(k.on_team_init(u32::MAX, 1), None, "no huge allocation");
        assert_eq!(k.teams().len(), 0);
        assert_eq!(k.history(1, 7), Vec::<u32>::new());
    }
}
