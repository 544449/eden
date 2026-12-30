//! The titles (`StoC` 243–246, `CtoS 88`): the title tiers, the player's titles,
//! each player's displayed tier, and the rows of the Hero window's Titles page.
//!
//! | Here | What it is |
//! |---|---|
//! | [`TitleBook::apply`] | Takes in a title message (`245` changes only a row a `246` made) |
//! | [`TitleBook::selected`] | A player's displayed tier (0 unknown) |
//! | [`TitleBook::titles`] | The titles with points, in the list's order |
//! | [`TitleBook::row`] | What one title's row shows |
//! | [`TitleBook::skill_rank`] | The rank of skills that scale with a title |
//! | [`tier_name`] | A tier's coded name |
//! | [`display_number`] | A title number's coded form |
//!
//! The row's check: checked is "my displayed tier is this title's tier"; a
//! click that checks it sends `CtoS 88` with the title, one that clears it
//! `CtoS 89`. The server answers `244`. Shown and enabled when
//! `display_tier ≤ tier` (badges are not handled: Eden has none).
//!
//! `eden-client` has no `eden-network` edge: the composition root copies the
//! link's title messages into [`TitleUpdate`] field for field.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use eden_text::{CONCAT_CODED, TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use crate::chat::line::valid;
use crate::ui_strings::WireText;

/// `next_points` at the title's top tier.
pub const TOP: u32 = u32::MAX;

/// The highest rank a title gives its skills.
const SKILL_RANK_TOP: u32 = 15;
/// The scale of a title's rank over [`TitleInv::rank_divisor`], before the cap.
const SKILL_RANK_SCALE: u32 = 30;

/// The string ids the row and the tier name compose with.
pub mod text {
    /// The encoding `(0x809c, 1, points, 2, goal)`: an "x of y" count.
    pub const COUNT: u32 = 0x809c;
    /// The encoding `(0x8179, 1, n / 10, 2, n % 10)`: a tenths number.
    pub const TENTHS: u32 = 0x8179;
    /// The encoding `(4, 1, n)`: a plain number.
    pub const NUMBER: u32 = 4;
    /// The encoding `(0x817a, 10, name, 11, rank)`: a tier with its rank.
    pub const TIER_RANK: u32 = 0x817a;
    /// The encoding `(10)`, before [`TIER_RANK`] for sex 1.
    pub const SEX_ONE: u32 = 10;
    /// The encoding `(11)`, before it for sex 0.
    pub const SEX_ZERO: u32 = 11;
    /// The encoding `(0x78bd, 10, encode(titleName))`: a title with no rank.
    pub const UNRANKED: u32 = 0x78bd;
    /// The top tier's tip, "You have earned %str1%, which is the highest rank
    /// within the %str2%."
    pub const TIP_TOP: u32 = 0x6b8b;
    /// "You must earn %str1% before you can wear this title."
    pub const TIP_WEAR: u32 = 0x7f6b;
    /// The tip's paragraph join.
    pub const TIP_BREAK: u32 = 7;
}

/// One title's nine words (`eden_network`'s `TitleInv`, copied).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleInv {
    /// Bit 0 a per-mille track; `& 3 == 2` an "x of y" count.
    pub flags: u32,
    /// The points.
    pub points: u32,
    /// The current tier.
    pub tier: u32,
    /// The current tier's points.
    pub tier_points: u32,
    /// The row's list flags.
    pub list_flags: u32,
    /// The next tier.
    pub next_tier: u32,
    /// The next tier's points; [`TOP`] at the top.
    pub next_points: u32,
    /// What the tier's rank is divided by for the title's skills
    /// ([`TitleBook::skill_rank`]).
    pub rank_divisor: u32,
    /// The lowest tier that may be displayed.
    pub display_tier: u32,
}

/// One title message, as the link typed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TitleUpdate {
    /// `243`.
    Tier {
        /// The tier.
        tier: u32,
        /// Bit 0: a tenths rank.
        flags: u32,
        /// The rank (0: the title's own name).
        rank: u32,
        /// The coded name.
        name: Vec<u16>,
    },
    /// `244`.
    TierSelected {
        /// The player number.
        player: u16,
        /// The tier.
        tier: u32,
    },
    /// `245`.
    Fast {
        /// The title id.
        title: u32,
        /// The points.
        points: u32,
    },
    /// `246`.
    Full {
        /// The title id.
        title: u32,
        /// The nine words.
        inv: TitleInv,
        /// The coded progress text.
        progress: Vec<u16>,
        /// The tooltip text.
        name: Vec<u16>,
    },
}

/// One title tier's row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tier {
    flags: u32,
    rank: u32,
    name: Vec<u16>,
}

/// One of the player's title rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_field_names,
    reason = "`inv` is the client's TitleInv record"
)]
struct Inv {
    inv: TitleInv,
    progress: Vec<u16>,
    /// `246`'s tooltip text, the row's coded tooltip.
    tooltip: Vec<u16>,
}

/// The tables. Coded strings are names the server sends; `Debug` prints
/// counts only.
#[derive(Clone, Default)]
pub struct TitleBook {
    tiers: BTreeMap<u32, Tier>,
    inv: BTreeMap<u32, Inv>,
    selected: BTreeMap<u16, u32>,
}

impl std::fmt::Debug for TitleBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TitleBook")
            .field("tiers", &self.tiers.len())
            .field("titles", &self.inv.len())
            .field("players", &self.selected.len())
            .finish()
    }
}

/// What the row's name is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowName {
    /// A tier name composed with its rank ([`tier_name`]).
    Wire(WireText),
    /// [`text::UNRANKED`] around the title's name id.
    Unranked {
        /// The title's name id.
        name_id: u32,
    },
}

/// What one title's row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleRow {
    /// The title id.
    pub title: u32,
    /// The row's check: my displayed tier is this one.
    pub checked: bool,
    /// The check is shown and enabled.
    pub display: bool,
    /// The bar's max.
    pub max: u32,
    /// The bar's value.
    pub curr: u32,
    /// The bar's text: the progress text with the number as `%str1%`.
    pub progress: Option<WireText>,
    /// The row's name.
    pub name: Option<RowName>,
}

impl TitleBook {
    /// One message; `true` when the page may change.
    pub fn apply(&mut self, update: TitleUpdate) -> bool {
        match update {
            TitleUpdate::Tier {
                tier,
                flags,
                rank,
                name,
            } => {
                self.tiers.insert(tier, Tier { flags, rank, name });
            }
            TitleUpdate::TierSelected { player, tier } => {
                self.selected.insert(player, tier);
            }
            TitleUpdate::Fast { title, points } => match self.inv.get_mut(&title) {
                Some(row) => row.inv.points = points,
                None => return false,
            },
            TitleUpdate::Full {
                title,
                inv,
                progress,
                name,
            } => {
                self.inv.insert(
                    title,
                    Inv {
                        inv,
                        progress,
                        tooltip: name,
                    },
                );
            }
        }
        true
    }

    /// `90`: the player's row is emptied, its displayed tier with it. The
    /// server names no tier for a player without one, so the next player of
    /// this number has none until its own `244`.
    pub fn blank_player(&mut self, player: u16) {
        self.selected.remove(&player);
    }

    /// A new instance: no player of the last one keeps a displayed tier. The
    /// tiers and the player's own titles stay.
    pub fn new_instance(&mut self) {
        self.selected.clear();
    }

    /// `player`'s displayed tier (0: none or unknown).
    #[must_use]
    pub fn selected(&self, player: u16) -> u32 {
        self.selected.get(&player).copied().unwrap_or(0)
    }

    /// The tier's coded name from its `243` row ([`tier_name`]); `None` for a
    /// tier no row named (the name tag's title line, `crate::qol::name_title`).
    #[must_use]
    pub fn tier_title(&self, tier: u32, sex: u32) -> Option<WireText> {
        let row = self.tiers.get(&tier)?;
        tier_name(row.flags, row.rank, &row.name, sex)
    }

    /// `title`'s nine words and coded progress text
    /// (its `246` row), for `crate::title_track`.
    #[must_use]
    pub fn track(&self, title: u32) -> Option<(TitleInv, &[u16])> {
        self.inv.get(&title).map(|r| (r.inv, r.progress.as_slice()))
    }

    /// `tier`'s rank and coded name (its `243` row).
    #[must_use]
    pub fn tier(&self, tier: u32) -> Option<(u32, &[u16])> {
        self.tiers.get(&tier).map(|t| (t.rank, t.name.as_slice()))
    }

    /// The rank the player's title-scaled skills of `title` have: the current
    /// tier's rank times 30 over the title's [`TitleInv::rank_divisor`], at most
    /// 15; 0 for a title with no row or no points. A hero has none: its
    /// skills are at 0, for the caller to say.
    ///
    /// Also 0 where the client would stop (no tier row, a tenths tier, a zero
    /// divisor).
    #[must_use]
    pub fn skill_rank(&self, title: u32) -> u32 {
        self.inv.get(&title).map_or(0, |row| self.rank_of(row))
    }

    /// Every title's [`Self::skill_rank`] that is not 0.
    #[must_use]
    pub fn skill_ranks(&self) -> BTreeMap<u32, u32> {
        self.inv
            .iter()
            .map(|(&title, row)| (title, self.rank_of(row)))
            .filter(|&(_, rank)| rank != 0)
            .collect()
    }

    /// [`Self::skill_rank`] of a title's row.
    fn rank_of(&self, row: &Inv) -> u32 {
        if row.inv.points == 0 {
            return 0;
        }
        self.tiers
            .get(&row.inv.tier)
            .filter(|tier| tier.flags & 1 == 0)
            .and_then(|tier| {
                tier.rank
                    .wrapping_mul(SKILL_RANK_SCALE)
                    .checked_div(row.inv.rank_divisor)
            })
            .map_or(0, |rank| rank.min(SKILL_RANK_TOP))
    }

    /// The listed titles: those with points, ordered by a greater-than rule
    /// (Assumed: the list sorts descending by it; a tie keeps the id order).
    #[must_use]
    pub fn titles(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .inv
            .iter()
            .filter(|(_, row)| row.inv.points != 0)
            .map(|(&t, _)| t)
            .collect();
        out.sort_by(|&a, &b| self.order(a, b));
        out
    }

    /// The list order of two titles: greater-than both ways, ties by id.
    fn order(&self, a: u32, b: u32) -> Ordering {
        match (self.greater(a, b), self.greater(b, a)) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => Ordering::Equal,
        }
        .then(a.cmp(&b))
    }

    /// Whether title `a` is greater than title `b`.
    fn greater(&self, a: u32, b: u32) -> bool {
        let (Some(ra), Some(rb)) = (self.inv.get(&a), self.inv.get(&b)) else {
            return false;
        };
        let (ia, ib) = (ra.inv, rb.inv);
        // Exactly one at its top tier: the order is that alone.
        let b_top = ib.next_points == TOP;
        if (ia.next_points != TOP) == b_top {
            return b_top;
        }
        let rank = |t: u32| self.tiers.get(&t).map_or(0, |tier| tier.rank);
        let (rank_a, rank_b) = (rank(ia.tier), rank(ib.tier));
        let kind = |i: TitleInv, r: u32| if r == 0 { 2 } else { i.flags & 1 };
        let (ka, kb) = (kind(ia, rank_a), kind(ib, rank_b));
        if ka != kb {
            return kb <= ka;
        }
        if rank_a != rank_b {
            return rank_a <= rank_b;
        }
        let (ca, ma) = bar(&ia);
        let (cb, mb) = bar(&ib);
        // An empty span (`next_points == tier_points`) would be 0/0; Eden reads
        // it as 0 so the sort stays a total order (`sort_by` may panic on a
        // cycle).
        #[allow(clippy::cast_precision_loss, reason = "the client's own float compare")]
        let frac = |c: u32, m: u32| if m == 0 { 0.0 } else { c as f32 / m as f32 };
        frac(ca, ma) <= frac(cb, mb)
    }

    /// The row of `title`: `me` my player number, `sex` my appearance's sex
    /// field, `name_id` the title's client name id. `None` for a title with no
    /// row.
    #[must_use]
    pub fn row(
        &self,
        title: u32,
        me: Option<u16>,
        sex: u32,
        name_id: Option<u32>,
    ) -> Option<TitleRow> {
        let row = self.inv.get(&title)?;
        let inv = row.inv;
        let (curr, max) = bar(&inv);
        let number = if inv.flags & 3 == 2 {
            let goal = if inv.next_points == TOP {
                inv.tier_points
            } else {
                inv.next_points
            };
            numbers(text::COUNT, &[inv.points, goal])
        } else {
            display_number(inv.flags, inv.points)
        };
        let progress = append_str(&row.progress, eden_text::PARAM_SEGMENT_FIRST, &number);
        let tier = self.tiers.get(&inv.tier);
        let name = match tier {
            Some(t) if t.rank != 0 => tier_name(t.flags, t.rank, &t.name, sex).map(RowName::Wire),
            _ => name_id.map(|name_id| RowName::Unranked { name_id }),
        };
        Some(TitleRow {
            title,
            checked: me.is_some_and(|p| self.selected(p) == inv.tier),
            display: inv.display_tier <= inv.tier,
            max,
            curr,
            progress,
            name,
        })
    }
}

impl TitleBook {
    /// A row's tip; `title_name_id` is the title's client name id. At the top
    /// tier: [`text::TIP_TOP`] with the tier's coded name (the `243` name as
    /// sent) and the title's name; else the row's tooltip with the next tier's
    /// name as `%str1%` and the next tier's points ([`display_number`]) as
    /// `%str2%`, then, while the tier has points and is below the lowest
    /// wearable, a break and [`text::TIP_WEAR`] with that tier's name. `None`
    /// without the names it needs or when it does not validate.
    #[must_use]
    pub fn tip(&self, title: u32, title_name_id: Option<u32>) -> Option<WireText> {
        let row = self.inv.get(&title)?;
        let inv = row.inv;
        let name = |tier: u32| self.tiers.get(&tier).map(|t| t.name.as_slice());
        let mut units;
        if inv.next_points == TOP {
            units = encode_u32(text::TIP_TOP);
            units.push(eden_text::PARAM_SEGMENT_FIRST);
            units.extend_from_slice(open(name(inv.tier)?));
            units.push(TERM_INTERMEDIATE);
            units.push(STR2);
            units.extend(encode_u32(title_name_id?));
            units.push(TERM_INTERMEDIATE);
        } else {
            if row.tooltip.is_empty() {
                return None;
            }
            units = open(&row.tooltip).to_vec();
            units.push(eden_text::PARAM_SEGMENT_FIRST);
            units.extend_from_slice(open(name(inv.next_tier)?));
            units.push(TERM_INTERMEDIATE);
            units.push(STR2);
            units.extend(display_number(inv.flags, inv.next_points));
            units.push(TERM_INTERMEDIATE);
            if inv.tier_points != 0 && inv.tier < inv.display_tier {
                units.push(CONCAT_CODED);
                units.extend(encode_u32(text::TIP_BREAK));
                units.push(CONCAT_CODED);
                units.extend(encode_u32(text::TIP_WEAR));
                units.push(eden_text::PARAM_SEGMENT_FIRST);
                units.extend_from_slice(open(name(inv.display_tier)?));
                units.push(TERM_INTERMEDIATE);
            }
        }
        units.push(TERM_FINAL);
        valid(&units).then(|| WireText::from_wire(units))
    }
}

/// The bar's `(curr, max)`: a per-mille track `(min(points, 1000), 1000)`,
/// the top `(1, 1)`, else the points into the tier over its span.
fn bar(inv: &TitleInv) -> (u32, u32) {
    /// The per-mille track's scale.
    const MILLE: u32 = 1000;
    if inv.flags & 1 != 0 {
        (inv.points.min(MILLE), MILLE)
    } else if inv.next_points == TOP {
        (1, 1)
    } else {
        (
            inv.points.wrapping_sub(inv.tier_points),
            inv.next_points.wrapping_sub(inv.tier_points),
        )
    }
}

/// `%num1%`'s parameter unit (`%num2%` is the next).
const NUM1: u16 = 0x101;
/// `%str2%`.
const STR2: u16 = 0x10B;

/// `units` without its final terminator.
pub(crate) fn open(units: &[u16]) -> &[u16] {
    match units.split_last() {
        Some((&TERM_FINAL, rest)) => rest,
        _ => units,
    }
}

/// The encoding `(id, 1, n1, 2, n2, …)`, open (no terminator).
pub(crate) fn numbers(id: u32, nums: &[u32]) -> Vec<u16> {
    let mut units = encode_u32(id);
    for (slot, &n) in (NUM1..).zip(nums) {
        units.push(slot);
        units.extend(encode_u32(n));
    }
    units
}

/// `base` (a coded string) with `inner` as the `%str%` parameter `slot`,
/// terminated; `None` when the result does not validate.
pub(crate) fn append_str(base: &[u16], slot: u16, inner: &[u16]) -> Option<WireText> {
    let mut units = open(base).to_vec();
    units.push(slot);
    units.extend_from_slice(open(inner));
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

/// The coded form of the title number `n`: a tenths number when bit 0 of
/// `flags` is set, else a plain one; open.
#[must_use]
pub fn display_number(flags: u32, n: u32) -> Vec<u16> {
    /// Tenths.
    const TEN: u32 = 10;
    if flags & 1 != 0 {
        #[allow(clippy::integer_division, reason = "the tenths' whole part")]
        numbers(text::TENTHS, &[n / TEN, n % TEN])
    } else {
        numbers(text::NUMBER, &[n])
    }
}

/// A tier's coded name: the encoding `(sex ? 10 : 11)` concatenated with the
/// encoding `(0x817a, 10, name, 11, rank)`, the rank a [`display_number`] of
/// the tier's flags; `None` when it does not validate.
#[must_use]
pub fn tier_name(flags: u32, rank: u32, name: &[u16], sex: u32) -> Option<WireText> {
    let lead = if sex != 0 {
        text::SEX_ONE
    } else {
        text::SEX_ZERO
    };
    let mut units = encode_u32(lead);
    units.push(CONCAT_CODED);
    units.extend(encode_u32(text::TIER_RANK));
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend_from_slice(open(name));
    units.push(TERM_INTERMEDIATE);
    units.push(STR2);
    units.extend(display_number(flags, rank));
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

#[cfg(test)]
mod retail;

#[cfg(test)]
mod tests {
    use super::{TOP, TitleBook, TitleInv, TitleUpdate, bar};

    /// A `246` row: `points` into a tier spanning `tier_points..next_points`.
    fn full(title: u32, points: u32, tier_points: u32, next_points: u32) -> TitleUpdate {
        TitleUpdate::Full {
            title,
            inv: TitleInv {
                points,
                tier: title,
                tier_points,
                next_points,
                ..TitleInv::default()
            },
            progress: Vec::new(),
            name: Vec::new(),
        }
    }

    /// An empty span (`next == tier` points, 0/0) among others keeps the
    /// list order total: antisymmetric and transitive over every triple, so
    /// `sort_by` cannot panic and the order does not depend on the input's.
    #[test]
    fn the_list_order_is_total_with_an_empty_span() {
        let mut book = TitleBook::default();
        book.apply(full(1, 75, 0, 100));
        book.apply(full(2, 10, 10, 10));
        book.apply(full(3, 25, 0, 100));
        let ids = [1, 2, 3];
        for &a in &ids {
            for &b in &ids {
                assert_eq!(book.order(a, b), book.order(b, a).reverse(), "{a} {b}");
                for &c in &ids {
                    if book.order(a, b).is_lt() && book.order(b, c).is_lt() {
                        assert!(book.order(a, c).is_lt(), "{a} < {b} < {c}");
                    }
                }
            }
        }
        assert_eq!(book.titles(), [2, 3, 1], "smallest share of its tier first");
    }

    /// Only titles with points are listed, and a `245` for an unknown title
    /// changes nothing.
    #[test]
    fn the_list_holds_titles_with_points_and_fast_needs_a_row() {
        let mut book = TitleBook::default();
        book.apply(full(4, 0, 0, 100));
        book.apply(full(5, 30, 0, 100));
        assert_eq!(book.titles(), [5]);
        assert!(!book.apply(TitleUpdate::Fast {
            title: 9,
            points: 1
        }));
        assert!(book.apply(TitleUpdate::Fast {
            title: 4,
            points: 50
        }));
        assert_eq!(book.titles(), [5, 4]);
    }

    /// A title's skill rank: `min(15, rank * 30 / divisor)`, cut to a whole
    /// number; 0 without a row, points or a tier, and where the client stops.
    #[test]
    fn a_titles_skill_rank_is_its_tiers_share_capped_at_15() {
        let tier = |tier: u32, flags: u32, rank: u32| TitleUpdate::Tier {
            tier,
            flags,
            rank,
            name: Vec::new(),
        };
        let row = |title: u32, tier: u32, points: u32, divisor: u32| TitleUpdate::Full {
            title,
            inv: TitleInv {
                points,
                tier,
                rank_divisor: divisor,
                ..TitleInv::default()
            },
            progress: Vec::new(),
            name: Vec::new(),
        };
        let mut book = TitleBook::default();
        assert_eq!(book.skill_rank(1), 0, "no title");
        book.apply(row(1, 40, 500, 20));
        assert_eq!(book.skill_rank(1), 0, "no tier row yet");
        book.apply(tier(40, 0, 5));
        assert_eq!(book.skill_rank(1), 7, "5 * 30 / 20, cut");
        book.apply(tier(41, 0, 12));
        book.apply(row(1, 41, 900, 20));
        assert_eq!(book.skill_rank(1), 15, "18, capped");
        book.apply(row(2, 40, 0, 20));
        assert_eq!(book.skill_rank(2), 0, "no points");
        book.apply(row(3, 40, 500, 0));
        assert_eq!(book.skill_rank(3), 0, "a zero divisor");
        book.apply(tier(42, 1, 5));
        book.apply(row(4, 42, 500, 20));
        assert_eq!(book.skill_rank(4), 0, "a tenths tier");
        assert_eq!(
            book.skill_ranks().into_iter().collect::<Vec<_>>(),
            [(1, 15)]
        );
        book.apply(TitleUpdate::Fast {
            title: 2,
            points: 1,
        });
        assert_eq!(book.skill_rank(2), 7, "the first points");
    }

    /// The row's bar: per-mille, the top, else the span.
    #[test]
    fn the_bar_is_per_mille_top_or_span() {
        let mille = TitleInv {
            flags: 1,
            points: 1500,
            ..TitleInv::default()
        };
        assert_eq!(bar(&mille), (1000, 1000));
        let top = TitleInv {
            next_points: TOP,
            ..TitleInv::default()
        };
        assert_eq!(bar(&top), (1, 1));
        let span = TitleInv {
            points: 130,
            tier_points: 100,
            next_points: 200,
            ..TitleInv::default()
        };
        assert_eq!(bar(&span), (30, 100));
    }

    /// The row is checked when my displayed tier (`244`) is its tier.
    #[test]
    fn a_row_is_checked_by_my_selected_tier() {
        let mut book = TitleBook::default();
        book.apply(full(7, 30, 0, 100));
        let row = book.row(7, Some(3), 0, None).expect("a row");
        assert!(!row.checked);
        book.apply(TitleUpdate::TierSelected { player: 3, tier: 7 });
        assert!(book.row(7, Some(3), 0, None).expect("a row").checked);
        assert!(
            !book.row(7, Some(4), 0, None).expect("a row").checked,
            "another player's"
        );
        assert!(book.row(8, Some(3), 0, None).is_none());
    }

    /// A player number is used again after its player left (`90`) and in the
    /// next instance; its new player shows no title of the old one's. **Fails
    /// if** either keeps the tier.
    #[test]
    fn a_player_number_used_again_starts_without_a_title() {
        let mut book = TitleBook::default();
        for player in [3, 4] {
            book.apply(TitleUpdate::TierSelected { player, tier: 7 });
        }
        book.blank_player(3);
        assert_eq!((book.selected(3), book.selected(4)), (0, 7));
        book.new_instance();
        assert_eq!(book.selected(4), 0);
    }

    /// The greater-than rule: a title at its top tier against one that is not
    /// decides on that alone (the one below the top first); two below the top
    /// compare their shares.
    #[test]
    fn a_top_title_sorts_after_one_below_the_top() {
        let mut book = TitleBook::default();
        book.apply(full(1, 500, 400, TOP));
        book.apply(full(2, 90, 0, 100));
        book.apply(full(3, 10, 0, 100));
        assert!(!book.greater(1, 2) && book.greater(2, 1));
        assert!(book.greater(3, 2) && !book.greater(2, 3), "0.1 before 0.9");
        assert_eq!(book.titles(), [3, 2, 1]);
    }

    /// At the top tier the tip is `0x6b8b` over the tier's name and the
    /// title's; below it, the row's tooltip over the next tier's name and
    /// points, and the "must earn" line while a lower tier cannot be worn.
    #[test]
    fn a_row_tip_names_its_tiers() {
        use eden_text::{CONCAT_CODED, TERM_FINAL, encode_u32};
        let mut book = TitleBook::default();
        for (tier, id) in [(1u32, 0x111u32), (2, 0x222), (3, 0x333)] {
            book.apply(TitleUpdate::Tier {
                tier,
                flags: 0,
                rank: tier,
                name: encode_u32(id),
            });
        }
        let row = |next_points: u32, display_tier: u32| TitleUpdate::Full {
            title: 9,
            inv: TitleInv {
                points: 5,
                tier: 1,
                tier_points: 2,
                next_tier: 2,
                next_points,
                display_tier,
                ..TitleInv::default()
            },
            progress: Vec::new(),
            name: encode_u32(0x444),
        };
        book.apply(row(TOP, 0));
        let top = book.tip(9, Some(0x555)).expect("a top tip");
        let units = top.units();
        assert!(units.starts_with(&encode_u32(super::text::TIP_TOP)));
        assert_eq!(units.last(), Some(&TERM_FINAL));
        book.apply(row(10, 3));
        let next = book.tip(9, Some(0x555)).expect("a next tip");
        let units = next.units();
        assert!(units.starts_with(&encode_u32(0x444)), "the row's tooltip");
        assert!(units.contains(&CONCAT_CODED), "the must-earn line");
        book.apply(row(10, 1));
        let plain = book.tip(9, Some(0x555)).expect("no must-earn");
        assert!(!plain.units().contains(&CONCAT_CODED));
    }
}
