//! The Priest of Balthazar's hero unlock page: the heroes the server lists,
//! which the account has unlocked, the Balthazar faction cost, and the Unlock
//! order.
//!
//! | Here | Client |
//! |---|---|
//! | [`hero_data`] | per hero (`hero < 0x28`): cost, name, description |
//! | [`UnlockHeroPage::on_list`] | the hero list (`120 HeroList`): a flagged record sets the hero's unlocked bit; each record goes to the list |
//! | [`HeroEntry`] | the entry: hero, profession, two model files, flags; label string `0xdbc6` (10 name, 11 profession) |
//! | [`row_status`] | unlocked (`0x434`, `0xffa0a0a0`) / locked (string `4`, 1 cost; `0xfffc423b` over the balance, else `0xfff0f0f0`) |
//! | [`footer`] | shown with a selection; unlocked → string `0xd51f` (10 name) `0xffa0a0a0`, else string `0xd4f4` (1 cost) red / white by the balance |
//! | [`UnlockHeroPage::unlock_enabled`] | a selection, nothing pending, not unlocked, cost ≤ the Balthazar faction balance (stat `0xb`) |
//! | [`UnlockHeroPage::unlock`] | pending = hero, the interact response `hero \| 0x0e000000` |
//! | [`UnlockHeroPage::on_success`] | transaction 14 → the pending hero's bit set, its entry unlocked, the footer updated |
//! | [`UnlockHeroPage::on_error`] | the service-14 error text in a message box |
//!
//! Assumed: the list keeps arrival order (rows are keyed by hero id). No
//! success sound.

use std::collections::BTreeSet;

/// The hero unlock transaction.
pub const SERVICE: u8 = super::unlock_skill::UNLOCK_HERO;

/// The client strings.
pub mod text {
    /// The help, a multi-line text.
    pub const HELP: u32 = 0xd4f5;
    /// Unlock.
    pub const UNLOCK: u32 = 0x88e6;
    /// A row's label, string `0xdbc6` (10 name, 11 profession).
    pub const ENTRY: u32 = 0xdbc6;
    /// "(Unlocked)".
    pub const UNLOCKED: u32 = 0x434;
    /// The footer's cost, string `0xd4f4` (1 cost).
    pub const COST: u32 = 0xd4f4;
    /// The footer for an unlocked hero, string `0xd51f` (10 name).
    pub const ALREADY: u32 = 0xd51f;
    /// A row's locked cost, string `4` (1 cost).
    pub const NUMBER: u32 = 4;
}

/// The status colours.
pub mod colour {
    /// Unlocked (`0xffa0a0a0`).
    pub const UNLOCKED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
    /// A cost the balance covers (`0xfff0f0f0`).
    pub const AFFORDABLE: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
    /// A cost over the balance (`0xfffc423b`).
    pub const SHORT: [u8; 4] = [0xfc, 0x42, 0x3b, 0xff];
}

/// The interact response's hero-unlock bits.
const RESPONSE: u32 = 0x0e00_0000;

/// One hero's client data by hero id: the Balthazar faction cost and three
/// string ids (the name, a third the page does not show, the description).
#[derive(Clone, Copy)]
struct HeroData {
    cost: u32,
    name: u32,
    #[allow(dead_code, reason = "a column of the stated row the page never shows")]
    third: u32,
    description: u32,
}

/// A row with all three strings `id` (the heroes whose row repeats one id).
#[allow(clippy::unnecessary_wraps, reason = "an entry of the Option table")]
const fn same(cost: u32, id: u32) -> Option<HeroData> {
    row(cost, id, id, id)
}

#[allow(clippy::unnecessary_wraps, reason = "an entry of the Option table")]
const fn row(cost: u32, name: u32, third: u32, description: u32) -> Option<HeroData> {
    Some(HeroData {
        cost,
        name,
        third,
        description,
    })
}

/// The hero table by hero id; `None` is hero 0, no hero.
#[rustfmt::skip]
const HERO_DATA: [Option<HeroData>; 40] = [
    None,
    row(3000, 0xb6e1, 0xbefb, 0xdc5b),
    row(6000, 0xb6df, 0xbefa, 0xdc5a),
    row(6000, 0x8db2, 0xbef4, 0xdc54),
    row(6000, 0xb6dd, 0xbef9, 0xdc59),
    row(3000, 0xa4c3, 0xbef6, 0xdc56),
    row(3000, 0xb6a8, 0xbef1, 0xdc51),
    row(3000, 0xb6aa, 0xbef2, 0xdc52),
    row(3000, 0xa4c2, 0xbef5, 0xdc55),
    row(3000, 0xb6ac, 0xbef3, 0xdc53),
    row(6000, 0xb6b1, 0xbef7, 0xdc57),
    row(3000, 0xb6e3, 0xbefc, 0xdc5c),
    row(6000, 0xb6c7, 0xbef8, 0xdc58),
    row(3000, 0xb711, 0xbeff, 0xdc5e),
    row(3000, 0xb6fb, 0xbefe, 0xdc5d),
    row(6000, 0xb6fa, 0xb6f9, 0xb7ae),
    row(999_999, 0x1435b, 0x143cf, 0x132a6),
    row(7777, 0x16cdd, 0x16aa4, 0x16aa5),
    row(3000, 0x1035c, 0x37f, 0x380),
    row(3000, 0x10353, 0x311, 0x312),
    row(3000, 0x10358, 0x87bf, 0x9725),
    row(3000, 0xf5b0, 0x299, 0x29a),
    row(3000, 0x10351, 0x29b, 0x29c),
    row(3000, 0x1035e, 0x381, 0x382),
    row(3000, 0x10eaf, 0x9785, 0x97fd),
    row(3000, 0x10360, 0xa0b, 0x8704),
    row(3000, 0x1034f, 0x296, 0x297),
    row(3000, 0x10356, 0x316, 0x37e),
    same(3000, 0x16dd8),
    same(3000, 0x16dd9),
    same(3000, 0x16dda),
    same(3000, 0x16ddb),
    same(3000, 0x16ddc),
    same(3000, 0x16ddd),
    same(3000, 0x16dde),
    same(3000, 0x16ddf),
    row(6000, 0x17412, 0x17e9a, 0x17413),
    row(10_000, 0x18233, 0x18234, 0x18235),
    row(100_000, 0x13864, 0x13865, 0x13866),
    row(100_000, 0x1386c, 0x1386d, 0x1386e),
];

/// A hero's client data: `(cost, name, description)`; `None` for no hero
/// and past the table.
#[must_use]
pub fn hero_data(hero: u16) -> Option<(u32, u32, u32)> {
    HERO_DATA
        .get(usize::from(hero))
        .copied()
        .flatten()
        .map(|h| (h.cost, h.name, h.description))
}

/// One listed hero (`120`'s record as the entry keeps it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeroEntry {
    /// The hero id.
    pub hero: u16,
    /// The profession id.
    pub profession: u8,
    /// The model files (the card builds its model from both).
    pub model: [u32; 2],
}

/// A row's status: `(text id or the number template, number, colour)`:
/// unlocked "(Unlocked)" grey, else the cost red over `balance`.
#[must_use]
pub fn row_status(unlocked: bool, cost: u32, balance: u32) -> (u32, Option<u32>, [u8; 4]) {
    if unlocked {
        (text::UNLOCKED, None, colour::UNLOCKED)
    } else {
        (text::NUMBER, Some(cost), cost_colour(cost, balance))
    }
}

/// The cost's colour at `balance`.
#[must_use]
pub const fn cost_colour(cost: u32, balance: u32) -> [u8; 4] {
    if cost <= balance {
        colour::AFFORDABLE
    } else {
        colour::SHORT
    }
}

/// What the footer says for the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footer {
    /// String `0xd51f` (10 name), grey.
    Already {
        /// The hero's name id.
        name: u32,
    },
    /// String `0xd4f4` (1 cost) in [`cost_colour`].
    Cost {
        /// The cost.
        cost: u32,
        /// Its colour.
        colour: [u8; 4],
    },
}

/// The footer for `hero` at `balance`.
#[must_use]
pub fn footer(hero: u16, unlocked: bool, balance: u32) -> Option<Footer> {
    let (cost, name, _) = hero_data(hero)?;
    Some(if unlocked {
        Footer::Already { name }
    } else {
        Footer::Cost {
            cost,
            colour: cost_colour(cost, balance),
        }
    })
}

/// The page's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnlockHeroPage {
    heroes: Vec<HeroEntry>,
    unlocked: BTreeSet<u16>,
    selected: Option<u16>,
    pending: Option<u16>,
}

impl UnlockHeroPage {
    /// The listed heroes.
    #[must_use]
    pub fn heroes(&self) -> &[HeroEntry] {
        &self.heroes
    }

    /// Whether `hero` is unlocked.
    #[must_use]
    pub fn is_unlocked(&self, hero: u16) -> bool {
        self.unlocked.contains(&hero)
    }

    /// The selected hero.
    #[must_use]
    pub const fn selected(&self) -> Option<u16> {
        self.selected
    }

    /// `120 HeroList`: each record listed (one row per hero), flagged ones
    /// unlocked; the first row added is selected.
    pub fn on_list(&mut self, records: impl IntoIterator<Item = (HeroEntry, bool)>) {
        for (entry, unlocked) in records {
            if unlocked {
                self.unlocked.insert(entry.hero);
            }
            match self.heroes.iter_mut().find(|h| h.hero == entry.hero) {
                Some(h) => *h = entry,
                None => self.heroes.push(entry),
            }
        }
        if self.selected.is_none() {
            self.selected = self.heroes.first().map(|h| h.hero);
        }
    }

    /// A row picked.
    pub fn select(&mut self, hero: u16) {
        if self.heroes.iter().any(|h| h.hero == hero) {
            self.selected = Some(hero);
        }
    }

    /// Unlock's state at `balance`.
    #[must_use]
    pub fn unlock_enabled(&self, balance: u32) -> bool {
        let Some(hero) = self.selected else {
            return false;
        };
        self.pending.is_none()
            && !self.is_unlocked(hero)
            && hero_data(hero).is_some_and(|(cost, ..)| cost <= balance)
    }

    /// Unlock while enabled: the interact response option, and the page
    /// waits.
    pub fn unlock(&mut self, balance: u32) -> Option<u32> {
        if !self.unlock_enabled(balance) {
            return None;
        }
        let hero = self.selected?;
        self.pending = Some(hero);
        Some(RESPONSE | u32::from(hero))
    }

    /// Success for `transaction`: the pending hero is unlocked; `true` when
    /// one was.
    pub fn on_success(&mut self, transaction: u8) -> bool {
        if transaction != SERVICE {
            return false;
        }
        let Some(hero) = self.pending.take() else {
            return false;
        };
        self.unlocked.insert(hero);
        if self.selected == Some(hero) {
            let rows = self
                .heroes
                .iter()
                .map(|h| (h.hero, !self.is_unlocked(h.hero)));
            if let Some(next) = super::unlock_skill::next_locked(rows, hero) {
                self.selected = Some(next);
            }
        }
        true
    }

    /// An error for `transaction`: the error box's text.
    pub fn on_error(&mut self, transaction: u8, error: u32) -> Option<u32> {
        if transaction != SERVICE {
            return None;
        }
        self.pending = None;
        Some(super::error_text(SERVICE, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn entry(hero: u16, profession: u8) -> HeroEntry {
        HeroEntry {
            hero,
            profession,
            model: [0; 2],
        }
    }

    #[test]
    fn every_hero_row_has_a_cost_a_name_and_a_description() {
        assert!(hero_data(0).is_none(), "no hero");
        for hero in 1..40 {
            let (cost, name, desc) = hero_data(hero).unwrap();
            assert!(cost != 0 && name != 0 && desc != 0, "hero {hero}");
        }
        assert!(hero_data(40).is_none());
    }

    /// A flagged record is unlocked ("(Unlocked)", grey, the
    /// footer "already unlocked"); a locked one shows its cost, red over the
    /// balance. Unlock waits for a locked, affordable selection, sends
    /// `0x0e000000 | hero`, and the success unlocks it. The first row is
    /// selected at once, unlocked or not. **Fails if** the list opens with
    /// none selected.
    #[test]
    fn heroes_list_unlock_state_and_unlock_on_the_balance() {
        let mut p = UnlockHeroPage::default();
        p.on_list([(entry(3, 3), true), (entry(1, 5), false)]);
        assert_eq!(p.heroes().len(), 2);
        assert!(p.is_unlocked(3));
        assert!(!p.is_unlocked(1));
        assert_eq!(
            row_status(true, 6000, 0),
            (text::UNLOCKED, None, colour::UNLOCKED)
        );
        assert_eq!(
            row_status(false, 3000, 100),
            (text::NUMBER, Some(3000), colour::SHORT)
        );
        assert_eq!(footer(3, true, 0), Some(Footer::Already { name: 0x8db2 }));
        assert_eq!(p.selected(), Some(3), "the first row");
        assert!(!p.unlock_enabled(1_000_000), "already unlocked");
        p.select(1);
        assert!(!p.unlock_enabled(2_999));
        assert_eq!(p.unlock(3_000), Some(0x0e00_0001));
        assert!(!p.unlock_enabled(3_000), "pending");
        assert!(!p.on_success(15));
        assert!(p.on_success(SERVICE));
        assert!(p.is_unlocked(1));
        assert!(!p.unlock_enabled(3_000));
        assert_eq!(p.selected(), Some(1), "none left to go on to");
    }

    /// An unlocked hero hands the selection to the next locked one, from the
    /// end to the first; one picked meanwhile stays.
    #[test]
    fn an_unlocked_hero_hands_the_selection_on() {
        let mut p = UnlockHeroPage::default();
        p.on_list([1, 3, 2, 4].map(|h| (entry(h, 1), h == 3)));
        let mut unlock = |from: u16, picked: Option<u16>| {
            p.select(from);
            assert!(p.unlock(1_000_000).is_some());
            if let Some(h) = picked {
                p.select(h);
            }
            assert!(p.on_success(SERVICE));
            p.selected()
        };
        assert_eq!(unlock(4, None), Some(1), "round to the first");
        assert_eq!(unlock(1, Some(3)), Some(3), "the player's pick");
    }
}
