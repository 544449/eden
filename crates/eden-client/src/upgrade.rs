//! The upgrade session: a component dropped
//! on an item ([`crate::inventory::use_tool::apply_component`]), the
//! server's round trip, and what the confirmation window's buttons send.
//! The game view keeps the order and answers the server.
//!
//! | Here | Client |
//! |---|---|
//! | [`UpgradeSession::order`] | Keeps `{target, slot, component}` and sends `CtoS 128` |
//! | [`UpgradeSession::on_begin`] | `StoC 362`: keeps `b`, sends `(slot, component)` (`CtoS 127`) |
//! | [`UpgradeSession::on_add`] | `StoC 361`: the confirmation window opens over `{target, slot, b, component}` |
//! | [`UpgradeSession::upgrade`] / [`UpgradeSession::close`] | The window's Upgrade sends `CtoS 130`; any other close `CtoS 129` |
//! | [`UpgradeSession::on_cancel`] | `StoC 363`: the window goes, nothing sent |

use crate::game_order::GameOrder;
use crate::inventory::use_tool::ComponentApply;

/// What the window shows (`{target, slot, b, component}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpgradeOpen {
    /// The item upgraded.
    pub target: u32,
    /// The upgrade-slot id.
    pub slot: u8,
    /// `362`'s `b`: the item the window names and describes. Assumed: the
    /// server's preview of the upgraded item.
    pub preview: u32,
    /// The component.
    pub component: u32,
}

/// The game view's upgrade state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpgradeSession {
    /// The last order.
    order: Option<ComponentApply>,
    /// `362`'s `b`.
    preview: Option<u32>,
    /// The window is open.
    open: bool,
}

impl UpgradeSession {
    /// Keeps the drop and sends `CtoS 128` with the target's `inventory`.
    pub fn order(&mut self, apply: ComponentApply, inventory: u16) -> GameOrder {
        self.order = Some(apply);
        self.preview = None;
        GameOrder::UpgradeBegin {
            inventory,
            item: apply.target,
        }
    }

    /// `362`: keeps `b` and answers `CtoS 127` with the kept slot and
    /// component. Assumed: nothing without a kept order (the client sends
    /// whatever it holds).
    pub fn on_begin(&mut self, b: u32) -> Option<GameOrder> {
        let order = self.order?;
        self.preview = Some(b);
        Some(GameOrder::UpgradeAdd {
            slot: order.slot,
            component: order.component,
        })
    }

    /// `361`: the window's param, when an order and `362`'s `b` are kept.
    pub fn on_add(&mut self) -> Option<UpgradeOpen> {
        let order = self.order?;
        let preview = self.preview?;
        self.open = true;
        Some(UpgradeOpen {
            target: order.target,
            slot: order.slot,
            preview,
            component: order.component,
        })
    }

    /// The window's Upgrade: `CtoS 130`; the window is destroyed and no `129`
    /// is sent.
    pub fn upgrade(&mut self) -> Option<GameOrder> {
        std::mem::take(&mut self.open).then_some(GameOrder::UpgradeEnd)
    }

    /// The window's Cancel or any other close: `CtoS 129` once.
    pub fn close(&mut self) -> Option<GameOrder> {
        std::mem::take(&mut self.open).then_some(GameOrder::UpgradeCancel)
    }

    /// `363`: `true` when the window was open and goes; nothing is sent.
    pub fn on_cancel(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }

    /// The window is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::use_tool::upgrade_slot;

    const TARGET: u32 = 7;
    const COMPONENT: u32 = 9;
    const PREVIEW: u32 = 0x55;
    const INV: u16 = 1;

    fn suffix() -> ComponentApply {
        ComponentApply {
            target: TARGET,
            component: COMPONENT,
            slot: upgrade_slot::SUFFIX,
            sound: crate::inventory::use_tool::UPGRADE_SOUND,
        }
    }

    /// The drop sends `128`; `362` exactly one `127` with the kept slot and
    /// component; `361` opens the window with `362`'s `b`.
    #[test]
    fn the_round_trip_follows_the_game_view() {
        let mut s = UpgradeSession::default();
        assert_eq!(s.on_begin(PREVIEW), None, "no order kept");
        assert_eq!(s.on_add(), None);
        assert_eq!(
            s.order(suffix(), INV),
            GameOrder::UpgradeBegin {
                inventory: INV,
                item: TARGET
            }
        );
        assert_eq!(
            s.on_begin(PREVIEW),
            Some(GameOrder::UpgradeAdd {
                slot: upgrade_slot::SUFFIX,
                component: COMPONENT
            })
        );
        assert_eq!(
            s.on_add(),
            Some(UpgradeOpen {
                target: TARGET,
                slot: upgrade_slot::SUFFIX,
                preview: PREVIEW,
                component: COMPONENT
            })
        );
        assert!(s.is_open());
    }

    /// Closing sends `129` once; Upgrade sends `130` and no `129`; `363`
    /// closes and sends nothing.
    #[test]
    fn the_window_sends_one_answer() {
        let open = |s: &mut UpgradeSession| {
            s.order(suffix(), INV);
            s.on_begin(PREVIEW);
            s.on_add().expect("opens");
        };
        let mut s = UpgradeSession::default();
        open(&mut s);
        assert_eq!(s.close(), Some(GameOrder::UpgradeCancel));
        assert_eq!(s.close(), None);
        open(&mut s);
        assert_eq!(s.upgrade(), Some(GameOrder::UpgradeEnd));
        assert_eq!(s.close(), None);
        open(&mut s);
        assert!(s.on_cancel());
        assert_eq!(s.close(), None);
        assert!(!s.on_cancel());
    }
}
