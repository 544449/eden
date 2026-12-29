//! The roster's pet and ally sections: the roster's
//! lists 3 and 4.
//!
//! | Here | Client |
//! |---|---|
//! | [`Section`], [`Section::header`] | list 3 has the header [`text::PETS`], list 4 [`text::ALLIES`], each a group header, open at first, hidden until its list has a row; lists 0, 1, 2 and 5 have none |
//! | [`section`] | an agent with pet data joins list 3; else one whose class is a minion or a spirit ([`HIDDEN_CLASS`]) gets no row; else list 4 |
//! | the order | lists 0..5 top-down, each list's header first, a hidden frame taking no room |
//! | a header's press | shows or hides its list, then the roster re-sizes |
//! | a removal | the row goes from list 4, else list 3; an emptied list hides its header |

/// The headers' client strings.
pub mod text {
    /// List 4's header.
    pub const ALLIES: u32 = 0xdcef;
    /// List 3's header.
    pub const PETS: u32 = 0xca96;
}

/// The monster class bits that keep a team agent without pet data out of the
/// roster: the minion bit (`eden_client::target_bar::class_flag::MINION`) and the
/// spirit bit.
pub const HIDDEN_CLASS: u32 = MINION | SPIRIT;
/// The minion class bit (`0x100`).
pub const MINION: u32 = 0x100;
/// The spirit class bit (`0x4000`).
pub const SPIRIT: u32 = 0x4000;

/// A roster section a team agent's row joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// List 3: the pets.
    Pets,
    /// List 4: the allies.
    Allies,
}

impl Section {
    /// Both sections in the roster's order (list 3, then list 4).
    pub const ALL: [Self; 2] = [Self::Pets, Self::Allies];

    /// The header's client string.
    #[must_use]
    pub const fn header(self) -> u32 {
        match self {
            Self::Pets => text::PETS,
            Self::Allies => text::ALLIES,
        }
    }

    /// The index in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Pets => 0,
            Self::Allies => 1,
        }
    }

    /// This section's entry of a per-section pair (in [`Self::ALL`]'s order).
    #[must_use]
    pub const fn of<T>(self, pair: &[T; 2]) -> &T {
        let [pets, allies] = pair;
        match self {
            Self::Pets => pets,
            Self::Allies => allies,
        }
    }

    /// [`Self::of`], mutably.
    pub const fn of_mut<T>(self, pair: &mut [T; 2]) -> &mut T {
        let [pets, allies] = pair;
        match self {
            Self::Pets => pets,
            Self::Allies => allies,
        }
    }
}

/// The roster's sections below its players, in the roster's order (list 3, then
/// list 4), each with its rows; a section without rows is left out (its header
/// hidden, no room). The one rule the observed parties' HUD panels and the
/// observer's party window both lay their sections by.
pub fn shown_sections<T>(sections: &[Vec<T>; 2]) -> impl Iterator<Item = (Section, &[T])> {
    Section::ALL
        .into_iter()
        .zip(sections.iter())
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(s, rows)| (s, rows.as_slice()))
}

/// The section a team agent joins: `pet` its pet data exists, `class_flags` its
/// class's flags. `None`: no row.
#[must_use]
pub const fn section(pet: bool, class_flags: u32) -> Option<Section> {
    if pet {
        Some(Section::Pets)
    } else if class_flags & HIDDEN_CLASS != 0 {
        None
    } else {
        Some(Section::Allies)
    }
}
