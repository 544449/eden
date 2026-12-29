//! The three beta modes a character was created with
//! (Reforged Mode, Dhuum's Covenant,
//! Melandru's Accord) as kept after creation.
//!
//! | here | from | GWToolbox |
//! |---|---|---|
//! | [`BetaModes::updated`] | `StoC 60` | — |
//! | [`Badge`] | each badge bit shows one mode icon | `ToolboxUtils.cpp` 543–547 (`& 0x2` = Melandru's Accord) |
//! | [`BetaModes::from_summary`] | the character list's summary | `ToolboxUtils.h` 130–140 (`props[7]` bits 15/16/17) |
//! | [`BadgeTable`] | the player row's badge flags; `90` zeroes the row; `89` leaves it | GWCA `Player::reforged_or_dhuums_flags` |
//!
//! Which bit is which mode: bit `0x1` is Dhuum's Covenant, `0x2` Melandru's
//! Accord, `0x4` Reforged Mode. That differs from the order sent at character
//! creation (Reforged `0x1`, Dhuum `0x2`, Melandru `0x4`).
//!
//! Nothing here sends.
//!
//! Source: GWToolbox++ `origin/dev` for the cross-check. GWCA names are labels only.

use std::collections::BTreeMap;

/// One beta mode as a badge, in the badge list's creation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Badge {
    /// Dhuum's Covenant: bit `0x1`.
    DhuumsCovenant,
    /// Melandru's Accord: bit `0x2` (badge id 1).
    MelandrusAccord,
    /// Reforged Mode: bit `0x4`.
    Reforged,
}

impl Badge {
    /// Every badge, left to right as the name tag lays them out.
    pub const ALL: [Self; 3] = [Self::DhuumsCovenant, Self::MelandrusAccord, Self::Reforged];

    /// Its bit in the player row's badge word.
    #[must_use]
    pub const fn bit(self) -> u32 {
        match self {
            Self::DhuumsCovenant => 0x1,
            Self::MelandrusAccord => 0x2,
            Self::Reforged => 0x4,
        }
    }

    /// Its mode icon id.
    #[must_use]
    pub const fn icon(self) -> u8 {
        match self {
            Self::DhuumsCovenant => 0,
            Self::MelandrusAccord => 1,
            Self::Reforged => 3,
        }
    }
}

/// A player row's badge word, whole: every bit the server sends is kept and
/// counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BetaModes(pub u32);

impl BetaModes {
    /// No mode.
    pub const NONE: Self = Self(0);

    /// The badge update: `(old & !clear) | set`.
    #[must_use]
    pub const fn updated(self, set: u32, clear: u32) -> Self {
        Self((self.0 & !clear) | set)
    }

    /// The word a character summary's three bits stand for.
    #[must_use]
    pub const fn from_summary(
        dhuums_covenant: bool,
        melandrus_accord: bool,
        reforged: bool,
    ) -> Self {
        let mut bits = 0;
        if dhuums_covenant {
            bits |= Badge::DhuumsCovenant.bit();
        }
        if melandrus_accord {
            bits |= Badge::MelandrusAccord.bit();
        }
        if reforged {
            bits |= Badge::Reforged.bit();
        }
        Self(bits)
    }

    /// Whether `badge`'s bit is set.
    #[must_use]
    pub const fn has(self, badge: Badge) -> bool {
        self.0 & badge.bit() != 0
    }

    /// GWToolbox's `IsMelandrusAccord` (`reforged_or_dhuums_flags & 0x2`).
    #[must_use]
    pub const fn melandrus_accord(self) -> bool {
        self.has(Badge::MelandrusAccord)
    }

    /// The badge list's count: the set bits of the whole word.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// The badges shown, left to right.
    pub fn shown(self) -> impl Iterator<Item = Badge> {
        Badge::ALL.into_iter().filter(move |b| self.has(*b))
    }
}

/// The player table's badge words by slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BadgeTable {
    rows: BTreeMap<u16, BetaModes>,
}

impl BadgeTable {
    /// `60 BadgeUpdate` for slot `player`.
    pub fn update(&mut self, player: u16, set: u32, clear: u32) {
        let row = self.rows.entry(player).or_default();
        *row = row.updated(set, clear);
        if *row == BetaModes::NONE {
            self.rows.remove(&player);
        }
    }

    /// `90 ClassPlayerBlank`: the row is zeroed.
    pub fn blank(&mut self, player: u16) {
        self.rows.remove(&player);
    }

    /// Slot `player`'s word (none: no mode).
    #[must_use]
    pub fn get(&self, player: u16) -> BetaModes {
        self.rows.get(&player).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Badge, BadgeTable, BetaModes};

    /// The badge update clears, then sets. Catches `set` and `clear` swapped,
    /// or the clear skipped (the server always clears `7`, so a dropped mode
    /// would stay).
    #[test]
    fn an_update_clears_then_sets() {
        let all = BetaModes(0x7);
        assert_eq!(all.updated(0x4, 0x7), BetaModes(0x4));
        assert_eq!(BetaModes(0x1).updated(0x2, 0), BetaModes(0x3));
        assert_eq!(all.updated(0, 0x7), BetaModes::NONE);
        assert_eq!(
            BetaModes(0x8).updated(0x1, 0x7),
            BetaModes(0x9),
            "other bits kept"
        );
    }

    /// Bit `0x2` is Melandru's Accord (GWToolbox's test, badge id 1), and
    /// the icons are mode icon ids 0/1/3 left to right. Catches the create
    /// wire's order (Reforged `0x1`) used for the badge word.
    #[test]
    fn the_bits_are_dhuum_melandru_reforged() {
        assert!(BetaModes(0x2).melandrus_accord());
        assert!(!BetaModes(0x5).melandrus_accord());
        let shown: Vec<(Badge, u8)> = BetaModes(0x7).shown().map(|b| (b, b.icon())).collect();
        assert_eq!(
            shown,
            [
                (Badge::DhuumsCovenant, 0),
                (Badge::MelandrusAccord, 1),
                (Badge::Reforged, 3)
            ]
        );
        assert_eq!(
            BetaModes(0x4).shown().collect::<Vec<_>>(),
            [Badge::Reforged]
        );
    }

    /// The summary's bits map back onto the word: Dhuum `0x1`, Melandru
    /// `0x2`, Reforged `0x4`. Catches the bits mapped in another order.
    #[test]
    fn a_summary_maps_back_onto_the_word() {
        assert_eq!(BetaModes::from_summary(true, false, false), BetaModes(0x1));
        assert_eq!(BetaModes::from_summary(false, true, false), BetaModes(0x2));
        assert_eq!(BetaModes::from_summary(false, false, true), BetaModes(0x4));
        assert_eq!(BetaModes::from_summary(true, true, true).count(), 3);
    }

    /// The table follows `60` per slot and `90` zeroes a row. Catches a blank
    /// that keeps the badges (a later player in the slot would show them).
    #[test]
    fn the_table_follows_updates_and_blanks() {
        let mut table = BadgeTable::default();
        table.update(2, 0x7, 0x7);
        table.update(5, 0x5, 0x7);
        assert_eq!(table.get(2), BetaModes(0x7));
        assert_eq!(table.get(5), BetaModes(0x5));
        table.blank(2);
        assert_eq!(table.get(2), BetaModes::NONE);
        table.update(5, 0, 0x7);
        assert_eq!(table, BadgeTable::default());
    }
}
