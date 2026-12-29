//! The message edit's sent log: the lines the chat frame's send message adds
//! with the chat history add, recalled by the edit's arrow
//! keys (Up the previous entry, Down the next; Escape and Enter reset).
//!
//! - **Add**: an empty line is refused; a line equal to the newest is not added
//!   again; at [`SENT_LOG_SIZE`] the oldest goes.
//! - **Recall**: the active entry starts past the newest; Up steps older
//!   (from none: the newest), Down steps newer. Past either end the edit keeps
//!   its text (Assumed).
//!
//! - **Whisper names** ([`RecentWhispers`]): the whisper add
//!   (for an `AtoC 12` whisper) keeps the senders, the newest last; the most
//!   recent whisper get is the reply name.
//!
//! The units are the player's and third parties': `Debug` prints counts only.

use std::collections::VecDeque;

/// The most entries: past it the oldest is deleted.
pub const SENT_LOG_SIZE: usize = 0x32;

/// The sent log and its active entry.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SentLog {
    /// Oldest first.
    entries: VecDeque<Vec<u16>>,
    /// The recalled entry's index, `None` past the newest.
    active: Option<usize>,
}

impl std::fmt::Debug for SentLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentLog")
            .field("entries", &self.entries.len())
            .field("active", &self.active)
            .finish()
    }
}

impl SentLog {
    /// The chat history add `(text)`: kept unless empty or the newest again.
    pub fn add(&mut self, text: &[u16]) {
        if text.is_empty() || self.entries.back().is_some_and(|n| n.as_slice() == text) {
            return;
        }
        if self.entries.len() >= SENT_LOG_SIZE {
            self.entries.pop_front();
        }
        self.entries.push_back(text.to_vec());
        self.active = None;
    }

    /// The chat history's previous entry: the next older entry, `None` past the oldest.
    pub fn older(&mut self) -> Option<&[u16]> {
        let at = match self.active {
            None => self.entries.len().checked_sub(1)?,
            Some(i) => i.checked_sub(1)?,
        };
        self.active = Some(at);
        self.entries.get(at).map(Vec::as_slice)
    }

    /// The chat history's next entry: the next newer entry, `None` past the newest.
    pub fn newer(&mut self) -> Option<&[u16]> {
        let at = self.active?.checked_add(1)?;
        let text = self.entries.get(at)?;
        self.active = Some(at);
        Some(text.as_slice())
    }

    /// The chat history reset: past the newest again.
    pub const fn reset(&mut self) {
        self.active = None;
    }

    /// The entries, oldest first.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &[u16]> {
        self.entries.iter().map(Vec::as_slice)
    }

    /// A log holding `entries` (oldest first; the newest [`SENT_LOG_SIZE`]
    /// kept), none active.
    pub fn from_entries(entries: impl IntoIterator<Item = Vec<u16>>) -> Self {
        let mut log = Self::default();
        for e in entries {
            log.add(&e);
        }
        log
    }
}

/// The whisper add's bound: past 8 the oldest is reused.
pub const RECENT_WHISPERS: usize = 8;

/// The units of a name the whisper add compares.
const WHISPER_NAME_COMPARE: usize = 0x14;

/// The whisper senders the reply key recalls (module docs), oldest first.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RecentWhispers {
    names: VecDeque<Vec<u16>>,
}

impl std::fmt::Debug for RecentWhispers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecentWhispers")
            .field("names", &self.names.len())
            .finish()
    }
}

impl RecentWhispers {
    /// The whisper add `(name)`: a name already kept (the first 20 units
    /// equal) moves to the newest end; else it is added there, the oldest
    /// going at [`RECENT_WHISPERS`]. An empty name is not kept (Eden's
    /// guard: the reply would fill nothing).
    pub fn add(&mut self, name: &[u16]) {
        if name.is_empty() {
            return;
        }
        let key = |n: &[u16]| {
            n.iter()
                .copied()
                .take(WHISPER_NAME_COMPARE)
                .collect::<Vec<_>>()
        };
        if let Some(at) = self.names.iter().position(|n| key(n) == key(name)) {
            self.names.remove(at);
        } else if self.names.len() >= RECENT_WHISPERS {
            self.names.pop_front();
        }
        self.names.push_back(name.to_vec());
    }

    /// The most recent whisper get: the newest name, `None` before any.
    #[must_use]
    pub fn most_recent(&self) -> Option<&[u16]> {
        self.names.back().map(Vec::as_slice)
    }

    /// The names, oldest first.
    pub fn names(&self) -> impl ExactSizeIterator<Item = &[u16]> {
        self.names.iter().map(Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whisper add: a repeat moves to the newest end, the ninth
    /// name drops the oldest, the reply name is the newest.
    #[test]
    fn whisper_names_keep_eight_newest_last() {
        let mut w = RecentWhispers::default();
        assert_eq!(w.most_recent(), None);
        w.add(&u("Ann"));
        w.add(&u("Bob"));
        w.add(&u("Ann"));
        w.add(&[]);
        assert_eq!(w.names().len(), 2);
        assert_eq!(w.most_recent(), Some(u("Ann").as_slice()));
        for i in 0..RECENT_WHISPERS {
            w.add(&u(&format!("P{i}")));
        }
        assert_eq!(w.names().len(), RECENT_WHISPERS);
        assert!(
            w.names()
                .all(|n| n != u("Bob").as_slice() && n != u("Ann").as_slice())
        );
        assert_eq!(w.most_recent(), Some(u("P7").as_slice()));
    }

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn recall_walks_older_and_newer_and_stops_at_the_ends() {
        let mut log = SentLog::default();
        assert_eq!(log.older(), None, "empty");
        log.add(&u("a"));
        log.add(&u("b"));
        log.add(&u("b"));
        log.add(&[]);
        assert_eq!(log.entries().len(), 2, "no repeat of the newest, no empty");
        assert_eq!(log.newer(), None, "nothing recalled yet");
        assert_eq!(log.older(), Some(u("b").as_slice()));
        assert_eq!(log.older(), Some(u("a").as_slice()));
        assert_eq!(log.older(), None, "past the oldest");
        assert_eq!(log.newer(), Some(u("b").as_slice()));
        assert_eq!(log.newer(), None, "past the newest");
        log.reset();
        assert_eq!(
            log.older(),
            Some(u("b").as_slice()),
            "reset: from the newest"
        );
    }

    #[test]
    fn the_oldest_goes_at_fifty() {
        let log = SentLog::from_entries((0..60).map(|i| u(&i.to_string())));
        assert_eq!(log.entries().len(), SENT_LOG_SIZE);
        assert_eq!(log.entries().next(), Some(u("10").as_slice()));
    }
}
