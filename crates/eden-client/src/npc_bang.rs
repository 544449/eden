//! The "!" (and arrow) over a quest NPC's head: the NPC bang.
//! **A linked model, not a marker**: the client
//! the link adds the bang's model file on the agent at model point `0x8ebf`
//! (link type 3), so it draws and animates as an aura does; it is not a
//! the character bar's image.
//!
//! | here | client |
//! |---|---|
//! | [`notify::AVAILABLE`] / [`notify::UNAVAILABLE`] | Character notify `0x0B` / `0x0C` on `StoC 159` (available `(agent, bang)`, unavailable `(agent)`); `crate::casting::CastFeed` raises them as `CastView::Bang` |
//! | [`Bangs::available`] | Every type-3 link of another id goes, then link `(3, bang)` is added (never a second one); the quest status bit is set |
//! | [`Bangs::unavailable`] | Every type-3 link goes; the quest status bit is cleared |
//! | [`Bangs::status`] | The quest status bit, `agent_text::filter::status::QUEST`: the test type's mask `4` admits it, and the nearby-names masks (name flag `0x1000`; `0x404`, `0x0A00249F`) carry `4`. eden-cli `world_ui::char_type` ORs it for `WorldUi::set_quest_npcs`'s agents |
//! | [`file()`] | The bang table (eight rows; the index bounded by the row count) and the class-flag pick |
//! | [`LINK_POINT`] | the point a type-3 link is added at |
//!
//! The server picks which of the eight values shows. Class flags `0x40` /
//! `0x80` pick the two later-added file columns.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The two character notify ids.
pub mod notify {
    /// A bang is available, `(agent, bang)`.
    pub const AVAILABLE: u32 = 0x0B;
    /// A bang is unavailable, `(agent)`.
    pub const UNAVAILABLE: u32 = 0x0C;
}

/// The client's NPC bang table: per bang, its model files for the default
/// class, class flags `0x40` and class flags `0x80`.
const TABLE: [[u32; 3]; 8] = [
    [22568, 330_414, 330_418],
    [266_103, 330_415, 330_419],
    [266_104, 330_416, 330_420],
    [275_832, 330_417, 330_421],
    [275_832, 330_417, 330_421],
    [22568, 330_414, 330_418],
    [333_482, 333_484, 333_486],
    [333_483, 333_485, 333_487],
];

thread_local! {
    /// A test's made-up table ([`use_test_bangs`]), this thread only.
    static TEST_TABLE: Cell<Option<&'static [[u32; 3]]>> = const { Cell::new(None) };
}

/// The NPC bang table: this thread's test rows, else the client's.
fn table() -> &'static [[u32; 3]] {
    TEST_TABLE.get().unwrap_or(&TABLE)
}

/// Makes a made-up table this thread's: for tests (here and in other
/// crates), which read no exe. Not the client's rows: bang `k`'s files are
/// `1000 + 10k`, `+1` and `+2`, four bangs.
#[doc(hidden)]
pub fn use_test_bangs() {
    static MADE_UP: OnceLock<Vec<[u32; 3]>> = OnceLock::new();
    let made_up = MADE_UP.get_or_init(|| {
        (0..4_u32)
            .map(|k| {
                let base = 1000_u32.saturating_add(10_u32.saturating_mul(k));
                [base, base.saturating_add(1), base.saturating_add(2)]
            })
            .collect()
    });
    TEST_TABLE.set(Some(made_up));
}

/// The character class's bit that picks the second column; it wins over
/// [`THIRD_COLUMN_FLAG`].
pub const SECOND_COLUMN_FLAG: u32 = 0x40;
/// The bit that picks the third column.
pub const THIRD_COLUMN_FLAG: u32 = 0x80;

/// Link type 3's model point.
pub const LINK_POINT: u32 = 0x8ebf;

/// The bang's model file for an agent of `class_flags`
/// (`0x40` first, then `0x80`, else the default column); `None` past the
/// table, where the client asserts.
#[must_use]
pub fn file(bang: u32, class_flags: u32) -> Option<u32> {
    let row = table().get(usize::try_from(bang).ok()?)?;
    let column = if class_flags & SECOND_COLUMN_FLAG != 0 {
        1
    } else if class_flags & THIRD_COLUMN_FLAG != 0 {
        2
    } else {
        0
    };
    row.get(column).copied()
}

/// Every agent's bang (its type-3 link): at most one each, since `available`
/// removes every other id before adding its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bangs {
    by_agent: BTreeMap<u32, u32>,
}

impl Bangs {
    /// A bang is available, `(bang)`: `agent`'s bang becomes `bang`.
    pub fn available(&mut self, agent: u32, bang: u32) {
        self.by_agent.insert(agent, bang);
    }

    /// No bang is available: `agent` has none.
    pub fn unavailable(&mut self, agent: u32) {
        self.by_agent.remove(&agent);
    }

    /// `agent`'s bang, if it has one.
    #[must_use]
    pub fn get(&self, agent: u32) -> Option<u32> {
        self.by_agent.get(&agent).copied()
    }

    /// `agent`'s status bits the bang owns —
    /// [`status::QUEST`](crate::agent_text::filter::status::QUEST) from the
    /// available notice (set whatever the link does, a corpse's too) until the
    /// unavailable notice; else `0`. OR it into the agent's `CharType::status`.
    #[must_use]
    pub fn status(&self, agent: u32) -> u32 {
        if self.by_agent.contains_key(&agent) {
            crate::agent_text::filter::status::QUEST
        } else {
            0
        }
    }

    /// Every `(agent, bang)`, by agent.
    pub fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.by_agent.iter().map(|(&a, &b)| (a, b))
    }

    /// The links to drop and to make so that `held` (each agent's linked
    /// bang) matches: an agent whose bang changed or went is dropped, and
    /// one wanted and not held is made.
    #[must_use]
    pub fn changes(&self, held: &BTreeMap<u32, u32>) -> Changes {
        let drop = held
            .iter()
            .filter(|&(agent, bang)| self.get(*agent) != Some(*bang))
            .map(|(&agent, _)| agent)
            .collect();
        let make = self
            .iter()
            .filter(|(agent, bang)| held.get(agent) != Some(bang))
            .collect();
        Changes { drop, make }
    }
}

/// What [`Bangs::changes`] asks of the links.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Agents whose held link goes.
    pub drop: Vec<u32>,
    /// `(agent, bang)` links to make.
    pub make: Vec<(u32, u32)>,
}

#[cfg(test)]
mod tests;
