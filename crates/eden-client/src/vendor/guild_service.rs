//! The guild lord's Add Service page (service 5): the guild hall services the
//! lord offers, which the guild owns, and the Add order.
//!
//! | Here | Client |
//! |---|---|
//! | [`AddServicePage::new`] | `200 ServiceGuildAddService`: the offered and owned services |
//! | [`AddServicePage::services`] | the set bits of `offered`, lowest first |
//! | [`AddServicePage::add_enabled`] | a selection, nothing pending, not owned, gold ≥ cost |
//! | [`AddServicePage::add`] | pending = the selection, `CtoS 52` with the selection and its cost; no confirm |
//! | [`AddServicePage::on_success`] / [`AddServicePage::on_error`] | the service success / error: only while pending |
//! | [`COSTS`] | the guild service cost table |
//! | [`NAMES`] / [`DESCRIPTIONS`] / [`ICON_CELLS`] | three tables, indexed `service − 1` |

/// The page's transaction id.
pub const SERVICE: u8 = 5;

/// No service (the pending sentinel).
pub const NONE: u8 = 15;

/// The client strings.
pub mod text {
    /// The page's tab.
    pub const CAPTION: u32 = 0x3d4;
    /// The page's help line.
    pub const HELP: u32 = 0x3d9;
    /// The Add button.
    pub const ADD: u32 = 0x3d6;
    /// A row's or the card's "owned" mark.
    pub const OWNED: u32 = 0x3d5;
    /// The Add tip on an owned service (string `0x3d8`, 10 name).
    pub const TIP_OWNED: u32 = 0x3d8;
    /// The Add tip short of gold (string `0x3d7`, 10 name, `0xb` gold).
    pub const TIP_GOLD: u32 = 0x3d7;
    /// The success chat line (chat channel 10, string `0x72a` with 10
    /// name).
    pub const ADDED: u32 = 0x72a;
}

/// The gold each guild service costs, indexed by service number `0 … 14`.
pub const COSTS: [u32; 15] = [
    1_000,   // 0
    10_000,  // 1
    100_000, // 2
    50_000,  // 3
    100_000, // 4
    100_000, // 5
    25_000,  // 6
    50_000,  // 7
    100_000, // 8
    10_000,  // 9
    25_000,  // 10
    10_000,  // 11
    10_000,  // 12
    10_000,  // 13
    10_000,  // 14
];

/// A service's name, by guild service1 … 14.
pub const NAMES: [u32; 14] = [
    0x3da, 0x3dc, 0x3de, 0x3e0, 0x3e2, 0x3e4, 0x3e6, 0x3e8, 0x3ea, 0x3ec, 0x3ee, 0x1_3508,
    0x1_350a, 0x1_350c,
];

/// A service's description, by guild service1 … 14.
pub const DESCRIPTIONS: [u32; 14] = [
    0x3db, 0x3dd, 0x3df, 0x3e1, 0x3e3, 0x3e5, 0x3e7, 0x3e9, 0x3eb, 0x3ed, 0x3ef, 0x1_3509,
    0x1_350b, 0x1_350d,
];

/// A service's icon cell in the service atlas, by guild service1 … 14
/// (12 … 14 do not follow the order).
pub const ICON_CELLS: [u32; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 13, 11, 12];

/// The table row of `service` (the client guards `service − 1 < 14`).
fn row(service: u8) -> Option<usize> {
    usize::from(service)
        .checked_sub(1)
        .filter(|&i| i < NAMES.len())
}

/// `service`'s name; `None` out of range (the client shows the no-string id).
#[must_use]
pub fn name(service: u8) -> Option<u32> {
    row(service).and_then(|i| NAMES.get(i).copied())
}

/// `service`'s description.
#[must_use]
pub fn description(service: u8) -> Option<u32> {
    row(service).and_then(|i| DESCRIPTIONS.get(i).copied())
}

/// `service`'s icon cell; `None`: the icon hides.
#[must_use]
pub fn icon_cell(service: u8) -> Option<u32> {
    row(service).and_then(|i| ICON_CELLS.get(i).copied())
}

/// `service`'s gold cost.
#[must_use]
pub fn cost(service: u8) -> Option<u32> {
    COSTS.get(usize::from(service)).copied()
}

/// What Add sends (`CtoS 52`): the service and its cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddOrder {
    /// The guild service id.
    pub service: u8,
    /// The gold ([`cost`]).
    pub cost: u32,
}

/// The page's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddServicePage {
    /// The services the lord offers (a bit per guild service id).
    offered: u32,
    /// The services the guild owns.
    owned: u32,
    /// The service an Add waits on.
    pending: Option<u8>,
    /// The chosen row's service.
    selected: Option<u8>,
}

impl AddServicePage {
    /// A page for the `offered` and `owned` masks.
    #[must_use]
    pub const fn new(offered: u32, owned: u32) -> Self {
        Self {
            offered,
            owned,
            pending: None,
            selected: None,
        }
    }

    /// The listed services, lowest bit first.
    #[must_use]
    pub fn services(&self) -> Vec<u8> {
        (0u8..32)
            .filter(|&s| self.offered.checked_shr(u32::from(s)).unwrap_or(0) & 1 != 0)
            .collect()
    }

    /// Whether the guild owns `service`.
    #[must_use]
    pub fn owns(&self, service: u8) -> bool {
        self.owned.checked_shr(u32::from(service)).unwrap_or(0) & 1 != 0
    }

    /// The chosen row's service.
    #[must_use]
    pub const fn selected(&self) -> Option<u8> {
        self.selected
    }

    /// A list selection: `service` chosen.
    pub fn select(&mut self, service: u8) {
        self.selected = Some(service);
    }

    /// Add is enabled for `gold`.
    #[must_use]
    pub fn add_enabled(&self, gold: u32) -> bool {
        self.selected.is_some_and(|s| {
            s != NONE
                && self.pending.is_none()
                && !self.owns(s)
                && cost(s).is_some_and(|c| gold >= c)
        })
    }

    /// Add: the order, the selection now pending; `None` when Add is
    /// not enabled.
    pub fn add(&mut self, gold: u32) -> Option<AddOrder> {
        if !self.add_enabled(gold) {
            return None;
        }
        let service = self.selected?;
        let cost = cost(service)?;
        self.pending = Some(service);
        Some(AddOrder { service, cost })
    }

    /// Service success: the pending service is owned now; returns
    /// it (the chat line names it). Nothing while none is pending.
    pub fn on_success(&mut self) -> Option<u8> {
        let service = self.pending.take()?;
        let bit = 1u32.checked_shl(u32::from(service)).unwrap_or(0);
        self.owned |= bit;
        Some(service)
    }

    /// Service error: the pending Add dropped; `true` when one was
    /// pending (the error box shows).
    pub fn on_error(&mut self) -> bool {
        self.pending.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list shows the offered bits lowest first; Add is enabled
    /// enables Add only for an affordable, unowned, idle selection.
    #[test]
    fn add_is_gated_on_the_selection() {
        let mut page = AddServicePage::new(0b1010_0110, 0b0000_0100);
        assert_eq!(page.services(), vec![1, 2, 5, 7]);
        assert!(!page.add_enabled(u32::MAX), "no selection");
        page.select(2);
        assert!(!page.add_enabled(u32::MAX), "owned");
        page.select(1);
        assert!(!page.add_enabled(9_999));
        assert!(page.add_enabled(10_000));
        assert_eq!(
            page.add(10_000),
            Some(AddOrder {
                service: 1,
                cost: 10_000
            })
        );
        assert!(!page.add_enabled(u32::MAX), "pending");
        assert_eq!(page.on_success(), Some(1));
        assert!(page.owns(1));
        assert_eq!(page.on_success(), None, "nothing pending");
        page.select(5);
        assert!(page.add(u32::MAX).is_some());
        assert!(page.on_error());
        assert!(!page.owns(5));
        assert!(page.add_enabled(u32::MAX), "the error frees Add");
    }

    /// The service tables: `service − 1`, nothing out of range.
    #[test]
    fn the_tables_are_indexed_from_service_one() {
        assert_eq!(name(1), Some(0x3da));
        assert_eq!(description(14), Some(0x1_350d));
        assert_eq!(icon_cell(12), Some(13));
        assert_eq!(name(0), None);
        assert_eq!(name(NONE), None);
        assert_eq!(cost(2), Some(100_000));
        assert_eq!(cost(NONE), None);
    }

    /// Every service `0 … 14` costs whole thousands of gold, between 1 000
    /// and 100 000; the `NONE` sentinel has no cost.
    #[test]
    fn every_service_has_a_cost() {
        for s in 0..NONE {
            let c = cost(s).unwrap_or_default();
            assert!(
                (1_000..=100_000).contains(&c) && c.is_multiple_of(1_000),
                "service {s}: {c}"
            );
        }
        assert_eq!((cost(0), cost(14)), (Some(1_000), Some(10_000)));
        assert_eq!(cost(NONE), None);
    }
}
