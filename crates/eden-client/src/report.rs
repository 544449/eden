//! Reporting a player: the reasons the client's report window offers and the
//! order one report sends.
//!
//! Leeching can be picked only when whoever opened the window allows it (the
//! server's `253 VoteBegin`; the client's own buttons never do); Botting stands
//! in for it otherwise.

use eden_orders::{GUILD_NAME_UNITS, GameOrder, WireText};

/// Why a player is reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reason {
    /// "Verbal Abuse".
    #[default]
    VerbalAbuse,
    /// "Inappropriate Character Name".
    CharacterName,
    /// "Botting".
    Botting,
    /// "Leeching".
    Leeching,
    /// "Spamming".
    Spamming,
    /// "Scamming".
    Scamming,
}

impl Reason {
    /// The window's rows, from the top.
    pub const ROWS: [Self; 6] = [
        Self::Botting,
        Self::CharacterName,
        Self::Spamming,
        Self::VerbalAbuse,
        Self::Scamming,
        Self::Leeching,
    ];

    /// Its number in the report.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::VerbalAbuse => 0,
            Self::CharacterName => 1,
            Self::Botting => 2,
            Self::Leeching => 3,
            Self::Spamming => 4,
            Self::Scamming => 5,
        }
    }

    /// Its row's text.
    #[must_use]
    pub const fn label(self) -> u32 {
        match self {
            Self::VerbalAbuse => 0x12f28,
            Self::CharacterName => 0x12f2a,
            Self::Botting => 0x12f2d,
            Self::Leeching => 0x12f2f,
            Self::Spamming => 0x12f31,
            Self::Scamming => 0x1471c,
        }
    }

    /// What it means, with the warning against false reports.
    #[must_use]
    pub const fn explanation(self) -> u32 {
        match self {
            Self::VerbalAbuse => 0x12f29,
            Self::CharacterName => 0x12f2b,
            Self::Botting => 0x12f2e,
            Self::Leeching => 0x12f30,
            Self::Spamming => 0x12f32,
            Self::Scamming => 0x1471d,
        }
    }
}

/// The player the open window is about. The name is personal data: `Debug`
/// prints its length only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reported {
    name: WireText<GUILD_NAME_UNITS>,
    leeching: bool,
}

impl Reported {
    /// `name` up to its terminator; `None` when it is empty or does not fit
    /// the report. `leeching`: Leeching can be picked.
    #[must_use]
    pub fn new(name: &[u16], leeching: bool) -> Option<Self> {
        let name = name.split(|&u| u == 0).next()?;
        // The field's last unit is the terminator's.
        if name.is_empty() || name.len() >= GUILD_NAME_UNITS {
            return None;
        }
        let name = WireText::new(name)?;
        Some(Self { name, leeching })
    }

    /// The name's units.
    #[must_use]
    pub fn name(&self) -> &[u16] {
        self.name.used()
    }

    /// Whether Leeching can be picked.
    #[must_use]
    pub const fn leeching(&self) -> bool {
        self.leeching
    }

    /// The reason the window shows for the `picked` one.
    #[must_use]
    pub const fn shown(&self, picked: Reason) -> Reason {
        match picked {
            Reason::Leeching if !self.leeching => Reason::Botting,
            reason => reason,
        }
    }

    /// The report, for the reason the window shows.
    #[must_use]
    pub const fn order(&self, picked: Reason) -> GameOrder {
        GameOrder::VoteCast {
            name: self.name,
            vote: self.shown(picked).code(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// The six rows carry the six numbers, each once, in the window's order.
    #[test]
    fn the_rows_carry_their_numbers() {
        assert_eq!(Reason::ROWS.map(Reason::code), [2, 1, 4, 0, 5, 3]);
    }

    /// Leeching goes out only when it is allowed; Botting stands in for it.
    /// **Fails if** a report the window does not offer can be sent.
    #[test]
    fn leeching_needs_the_servers_leave() {
        let name = units("Invented Name");
        for (leeching, vote) in [(false, 2), (true, 3)] {
            let reported = Reported::new(&name, leeching).expect("a name");
            let order = reported.order(Reason::Leeching);
            let GameOrder::VoteCast {
                name: sent,
                vote: v,
            } = order
            else {
                panic!("a report");
            };
            assert_eq!((sent.used(), v), (&name[..], vote));
        }
    }

    /// A terminator ends the name; no name and one too long open nothing,
    /// and neither `Debug` shows it.
    #[test]
    fn the_name_is_checked_and_hidden() {
        let name = [units("Invented"), vec![0, 65]].concat();
        let reported = Reported::new(&name, false).expect("a name");
        assert_eq!(reported.name(), units("Invented"));
        assert_eq!(Reported::new(&[], false), None);
        assert_eq!(Reported::new(&[0, 65], false), None);
        assert_eq!(Reported::new(&[65; GUILD_NAME_UNITS], false), None);
        assert!(Reported::new(&[65; GUILD_NAME_UNITS - 1], false).is_some());
        // "I" is 73.
        for shown in [
            format!("{reported:?}"),
            format!("{:?}", reported.order(Reason::Botting)),
        ] {
            assert!(!shown.contains("73") && !shown.contains("Invented"));
        }
    }
}
